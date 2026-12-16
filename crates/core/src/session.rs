//! A comparison session (SPEC §17): both documents, the diff options, the
//! resumable diff, the row model and the patch export. The WASM facade
//! (`crates/wasm`) is a thin wrapper that only converts arguments and
//! results; every rule lives here.
//!
//! **Invalidation.** Any change to a document (`reset`, `clear`, `swap`)
//! or to the diff options drops the diff result, the row model and any
//! running export. The caller (the worker) re-runs `diff_begin` when it
//! wants a new result.
//!
//! **Ignore rules** (SPEC §8.5). A change to the `ignore` option bumps the
//! rules' epoch; every `Ready` document whose hashes reflect another epoch
//! is re-hashed by [`Session::rehash_step`] (no re-parse), one document at a
//! time. `reset`, `clear` and `swap` drop a running re-hash, which restarts
//! safely. `diff_begin` finishes any pending re-hash first.

use crate::diag::{self, Code};
use crate::diff::{DiffJob, Status};
use crate::ignore::{IgnoreSet, RehashJob};
use crate::options::DiffOptions;
use crate::patch::PatchJob;
use crate::suggest;
use crate::tape::{DocStatus, Document};
use crate::view::{self, View, ViewInput, ViewOptions};
use std::fmt::Write as _;

/// The documents of a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doc {
    A = 0,
    B = 1,
}

impl Doc {
    /// `0` → A, anything else → B.
    pub fn from_index(index: u8) -> Doc {
        if index == 0 { Doc::A } else { Doc::B }
    }

    fn slot(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DiffState {
    /// No result for the current inputs and options.
    Stale,
    Running,
    Done,
}

/// Where the patch export reads from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PatchSource {
    /// The finished diff of the current documents.
    Diff,
    /// No finished diff: an empty patch (`[]`).
    Empty,
}

/// Both documents and everything derived from them.
#[derive(Debug)]
pub struct Session {
    docs: [Document; 2],
    options: DiffOptions,
    view_options: ViewOptions,
    job: DiffJob,
    state: DiffState,
    view: Option<View>,
    patch: PatchJob,
    patch_source: PatchSource,
    /// The compiled `ignore` option and its version (0: never set).
    ignore: IgnoreSet,
    ignore_epoch: u64,
    /// The running re-hash and the document it works on.
    rehash: Option<(Doc, RehashJob)>,
}

impl Default for Session {
    fn default() -> Self {
        Session::new()
    }
}

impl Session {
    pub fn new() -> Session {
        Session {
            docs: [Document::new(), Document::new()],
            options: DiffOptions::default(),
            view_options: ViewOptions::default(),
            job: DiffJob::new(DiffOptions::default()),
            state: DiffState::Stale,
            view: None,
            patch: PatchJob::new(),
            patch_source: PatchSource::Empty,
            ignore: IgnoreSet::default(),
            ignore_epoch: 0,
            rehash: None,
        }
    }

    pub fn doc(&self, doc: Doc) -> &Document {
        &self.docs[doc.slot()]
    }

    fn invalidate(&mut self) {
        if self.state != DiffState::Stale {
            // The old job refers to the old inputs; start from a clean one.
            self.job = DiffJob::new(self.options.clone());
        }
        self.state = DiffState::Stale;
        self.view = None;
        self.patch = PatchJob::new();
        self.patch_source = PatchSource::Empty;
    }

    // ----- documents --------------------------------------------------------------------

    /// Starts a new input for `doc`, reserving `size_hint` bytes of source
    /// buffer up front (SPEC §6.3; failures surface as E019 in `feed`).
    pub fn reset(&mut self, doc: Doc, size_hint: usize) {
        self.invalidate();
        self.rehash = None;
        self.docs[doc.slot()] = Document::with_capacity(size_hint);
    }

    /// Feeds the next bytes of `doc`'s UTF-8 input.
    pub fn feed(&mut self, doc: Doc, bytes: &[u8]) -> DocStatus {
        let status = self.docs[doc.slot()].feed(bytes);
        self.release_if_out_of_memory(doc);
        status
    }

    /// After E019 the document's buffers are freed right away (SPEC §6.3);
    /// only its diagnostics are kept. The other document is untouched.
    fn release_if_out_of_memory(&mut self, doc: Doc) {
        let d = &mut self.docs[doc.slot()];
        if d.status != DocStatus::Failed || d.error().is_none_or(|e| e.code != Code::E019) {
            return;
        }
        d.src = Vec::new();
        d.nodes = Vec::new();
        d.keys = Vec::new();
        d.lines = diag::LineIndex::default();
    }

    /// Records that a byte order mark was stripped (W001); `label` names
    /// the input encoding.
    pub fn note_bom(&mut self, doc: Doc, label: &str) {
        self.docs[doc.slot()].report_bom(label);
    }

    /// Fails `doc` with an error found outside the tokenizer: E008
    /// (transcoding), E019, E020, E021 or E023. Other codes become E900.
    pub fn reject(&mut self, doc: Doc, code: Code, offset: usize) {
        let code = match code {
            Code::E008 | Code::E019 | Code::E020 | Code::E021 | Code::E023 => code,
            _ => Code::E900,
        };
        self.docs[doc.slot()].reject(code, offset);
        self.release_if_out_of_memory(doc);
    }

    /// Ends `doc`'s input. Returns the `ready` payload:
    /// `{ok, diagnostics, nodes, bytes, rootHash, suggestions}`.
    pub fn finish(&mut self, doc: Doc) -> String {
        let d = &mut self.docs[doc.slot()];
        d.finish();
        ready_json(d)
    }

    /// Back to an empty document.
    pub fn clear(&mut self, doc: Doc) {
        self.invalidate();
        self.rehash = None;
        self.docs[doc.slot()] = Document::new();
    }

    /// Swaps the documents without re-parsing.
    pub fn swap(&mut self) {
        self.invalidate();
        self.rehash = None;
        self.docs.swap(0, 1);
    }

    /// Both documents are ready and their root hashes (under the current
    /// ignore rules once re-hashed) are equal.
    pub fn roots_equal(&self) -> bool {
        match (self.docs[0].root_hash(), self.docs[1].root_hash()) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        }
    }

    /// Both documents are ready and their raw root hashes (without ignore
    /// rules) are equal.
    pub fn roots_equal_raw(&self) -> bool {
        match (self.docs[0].raw_root_hash(), self.docs[1].raw_root_hash()) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        }
    }

    /// `doc`'s current root hash, once it is ready.
    pub fn root_hash(&self, doc: Doc) -> Option<u128> {
        self.doc(doc).root_hash()
    }

    // ----- ignore rules -----------------------------------------------------------------

    /// The first ready document whose hashes don't reflect the current
    /// ignore rules.
    fn stale_doc(&self) -> Option<Doc> {
        [Doc::A, Doc::B].into_iter().find(|&d| {
            let doc = self.doc(d);
            doc.status == DocStatus::Ready && doc.ignore_epoch != self.ignore_epoch
        })
    }

    /// Whether some ready document still needs re-hashing (SPEC §8.5).
    pub fn rehash_pending(&self) -> bool {
        self.stale_doc().is_some()
    }

    /// Re-hashes up to about `budget` units; `Done` once every ready
    /// document reflects the current ignore rules.
    pub fn rehash_step(&mut self, budget: u32) -> Status {
        let Some(target) = self.stale_doc() else {
            self.rehash = None;
            return Status::Done;
        };
        let (doc, mut job) = match self.rehash.take() {
            Some((d, job)) if d == target => (d, job),
            _ => (target, RehashJob::new(self.ignore_epoch)),
        };
        if job.step(&mut self.docs[doc.slot()], &self.ignore, budget) == Status::Running {
            self.rehash = Some((doc, job));
            return Status::Running;
        }
        if self.rehash_pending() {
            Status::Running
        } else {
            Status::Done
        }
    }

    // ----- options ----------------------------------------------------------------------

    /// Parses and applies diff options (SPEC §11.1). Returns `""` on success,
    /// else a JSON array of diagnostics (the options stay unchanged).
    pub fn set_options(&mut self, json: &str) -> String {
        match DiffOptions::parse(json) {
            Ok(options) => {
                if options.ignore != self.options.ignore {
                    self.ignore = IgnoreSet::new(&options.ignore);
                    self.ignore_epoch += 1;
                    self.rehash = None;
                }
                self.options = options;
                self.state = DiffState::Running; // makes `invalidate` rebuild the job
                self.invalidate();
                String::new()
            }
            Err(diagnostics) => diag::to_json(&diagnostics),
        }
    }

    /// "Sort keys" (SPEC §14.4). Rebuilds the row model if there is one and
    /// returns its new total row count.
    pub fn set_sort_keys(&mut self, on: bool) -> u64 {
        self.view_options.sort_keys = on;
        let options = self.view_options;
        let [a, b] = &self.docs;
        let input = ViewInput {
            a,
            b,
            job: &self.job,
        };
        self.view
            .as_mut()
            .map_or(0, |v| v.set_options(input, options))
    }

    // ----- diff -------------------------------------------------------------------------

    /// Starts the diff of the current documents, finishing any pending
    /// re-hash first (the worker re-hashes in steps before this).
    pub fn diff_begin(&mut self) {
        while self.rehash_step(crate::ignore::STEP_BUDGET) == Status::Running {}
        self.view = None;
        self.patch = PatchJob::new();
        self.patch_source = PatchSource::Empty;
        let [a, b] = &self.docs;
        self.job.begin(a, b);
        self.state = DiffState::Running;
    }

    /// Runs up to `budget` units. When the diff completes, builds the row
    /// model. A session without a running diff reports `Done`.
    pub fn diff_step(&mut self, budget: u32) -> Status {
        if self.state != DiffState::Running {
            return Status::Done;
        }
        let [a, b] = &self.docs;
        if self.job.step(a, b, budget) == Status::Running {
            return Status::Running;
        }
        let input = ViewInput {
            a,
            b,
            job: &self.job,
        };
        self.view = Some(View::new(input, self.view_options));
        self.state = DiffState::Done;
        Status::Done
    }

    /// Work units done by the current diff (progress display).
    pub fn diff_units(&self) -> u64 {
        self.job.stats().units
    }

    /// Whether a finished diff (and row model) exists for the current inputs.
    pub fn has_result(&self) -> bool {
        self.state == DiffState::Done
    }

    fn input(&self) -> ViewInput<'_> {
        ViewInput {
            a: &self.docs[0],
            b: &self.docs[1],
            job: &self.job,
        }
    }

    /// Splits the borrow: the row model and its input.
    fn view_and_input(&mut self) -> Option<(&mut View, ViewInput<'_>)> {
        let [a, b] = &self.docs;
        let input = ViewInput {
            a,
            b,
            job: &self.job,
        };
        self.view.as_mut().map(|v| (v, input))
    }

    /// The summary `{counts, total, truncated, totalRows, identical,
    /// equivalent, warnings}`, or `null` without a result.
    pub fn summary(&self) -> String {
        match &self.view {
            Some(v) => v.summary_json(self.input()),
            None => "null".into(),
        }
    }

    /// Ops `[start, start + count)` in row order (SPEC §12.2).
    pub fn ops(&self, start: usize, count: usize) -> String {
        match &self.view {
            Some(v) => v.ops_json(self.input(), start, count),
            None => "[]".into(),
        }
    }

    // ----- rows -------------------------------------------------------------------------

    pub fn total_rows(&self) -> u64 {
        self.view.as_ref().map_or(0, View::total_rows)
    }

    /// Rows `[start, start + count)` (SPEC §14.3).
    pub fn rows(&mut self, start: u64, count: u64) -> String {
        match self.view_and_input() {
            Some((v, input)) => v.rows_json(input, start, count),
            None => "[]".into(),
        }
    }

    /// Expands fold `fold` one level; returns the new total row count.
    pub fn expand(&mut self, fold: u32) -> u64 {
        self.view_and_input()
            .map_or(0, |(v, input)| v.expand(input, fold))
    }

    pub fn expand_all(&mut self) -> u64 {
        self.view_and_input()
            .map_or(0, |(v, input)| v.expand_all(input))
    }

    /// Collapses the expanded fold `fold` (the `open` field of its opening
    /// row); returns the new total row count.
    pub fn collapse(&mut self, fold: u32) -> u64 {
        self.view.as_mut().map_or(0, |v| v.collapse(fold))
    }

    pub fn collapse_unchanged(&mut self) -> u64 {
        self.view_and_input()
            .map_or(0, |(v, input)| v.collapse_unchanged(input))
    }

    /// Row of op `op` (row order), if it has one.
    pub fn locate(&mut self, op: u32) -> Option<u64> {
        self.view.as_mut().and_then(|v| v.locate(op))
    }

    /// One piece of a node's raw text (SPEC §14.1).
    pub fn full_text(&self, doc: Doc, node: u32, offset: u64) -> String {
        view::full_text(self.doc(doc), node, offset)
    }

    /// The pretty-printed document, or `""` if it isn't ready or is larger
    /// than [`view::FORMAT_MAX_BYTES`].
    pub fn format(&self, doc: Doc) -> String {
        let d = self.doc(doc);
        if d.src.len() > view::FORMAT_MAX_BYTES {
            return String::new();
        }
        view::format(d)
    }

    /// Row count of `doc`'s one-pane view (SPEC §14.7).
    pub fn pane_total(&self, doc: Doc) -> u64 {
        view::pane_total(self.doc(doc))
    }

    /// Rows of `doc`'s one-pane view.
    pub fn pane_rows(&self, doc: Doc, start: u64, count: u64) -> String {
        view::pane_rows_json(self.doc(doc), start, count)
    }

    // ----- patch ------------------------------------------------------------------------

    /// Starts the JSON Patch export of the current result (an empty patch
    /// without one).
    pub fn patch_begin(&mut self) {
        if self.state == DiffState::Done {
            let [a, b] = &self.docs;
            self.patch.begin(&self.job, a, b);
            self.patch_source = PatchSource::Diff;
            return;
        }
        let empty = Document::new();
        self.patch.begin(&self.job, &empty, &empty);
        self.patch_source = PatchSource::Empty;
    }

    /// The next chunk of patch text (about `max_bytes`), `""` when done.
    pub fn patch_step(&mut self, max_bytes: u32) -> String {
        match self.patch_source {
            PatchSource::Diff => {
                let [a, b] = &self.docs;
                self.patch.step(&self.job, a, b, max_bytes)
            }
            PatchSource::Empty => {
                let empty = Document::new();
                self.patch.step(&self.job, &empty, &empty, max_bytes)
            }
        }
    }
}

/// `{ok, diagnostics, nodes, bytes, rootHash, suggestions}` for a finished
/// document. `rootHash` is 32 lowercase hex digits, or `null`.
fn ready_json(d: &Document) -> String {
    let ok = d.status == DocStatus::Ready;
    let mut out = format!("{{\"ok\":{ok},\"diagnostics\":");
    out.push_str(&diag::to_json(&d.diagnostics));
    let nodes = if ok { d.nodes.len() } else { 0 };
    let _ = write!(
        out,
        ",\"nodes\":{nodes},\"bytes\":{},\"rootHash\":",
        d.src.len()
    );
    match d.root_hash() {
        Some(h) => {
            let _ = write!(out, "\"{h:032x}\"");
        }
        None => out.push_str("null"),
    }
    out.push_str(",\"suggestions\":");
    out.push_str(&suggest::to_json(&suggest::suggestions(d)));
    out.push('}');
    out
}
