//! Streaming, resumable tokenizer and tape builder (SPEC §7, §8.3).
//!
//! `feed` appends bytes to `src` and scans forward from the saved position.
//! A token that is cut by the end of the buffer is either resumed exactly
//! (strings: the hasher holds everything decoded so far and the position is
//! the first unconsumed byte) or re-scanned from its start (numbers and
//! literals). Every decision depends only on bytes that are present, so any
//! split of the input yields the same tape, hashes and diagnostics.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use crate::diag::{self, Code, Diagnostic, MAX_WARNINGS, Position, hints};
use crate::hash::{self, ChunkedHasher};
use crate::number::{self, NumStop};
use crate::strings::{self, Hex, Low, Utf8Err};
use crate::tape::{DocStatus, Document, KeyEntry, Kind, NO_KEY, Node, flags};

/// Maximum nesting depth; the root is depth 1 (SPEC §7.3).
pub const MAX_DEPTH: usize = 10_000;
/// Objects with more members than this use a hash map for duplicate checks.
const SMALL_OBJECT: usize = 8;
/// Words longer than this are not looked up for hints.
const HINT_WORD_MAX: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lex {
    /// A value is required (top level, after `:`, after `,` in an array).
    Value,
    /// After `[`: a value or `]`.
    ValueOrClose,
    /// After `{`: a key or `}`.
    KeyOrClose,
    /// After `,` in an object: a key.
    Key,
    /// After a key: `:`.
    Colon,
    /// After a value inside a container: `,` or the closer.
    AfterValue,
    /// The top-level value is complete; only whitespace may follow.
    Done,
    /// Inside a string; see [`StringCtx`].
    InString,
    Failed,
}

#[derive(Default)]
struct IdHasher(u64);

impl Hasher for IdHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = self.0.rotate_left(8) ^ u64::from(b);
        }
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = n;
    }
}

type MemberMap = HashMap<u64, u32, BuildHasherDefault<IdHasher>>;

/// One member of an open object, for duplicate detection.
#[derive(Clone, Copy, Debug)]
struct Member {
    key_hash: u128,
    pair: u128,
    node: u32,
    key: u32,
}

/// One open container.
#[derive(Debug)]
struct Frame {
    acc: u128,
    map: Option<Box<MemberMap>>,
    node: u32,
    count: u32,
    lines: u32,
    members_start: u32,
    pending_entry: u32,
    pending_key: u32,
    is_obj: bool,
    pending_key_esc: bool,
}

impl Frame {
    fn new(node: u32, is_obj: bool, members_start: usize) -> Frame {
        Frame {
            acc: 0,
            map: None,
            node,
            count: 0,
            lines: 0,
            members_start: members_start as u32,
            pending_entry: 0,
            pending_key: NO_KEY,
            is_obj,
            pending_key_esc: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct StringCtx {
    start: usize,
    is_key: bool,
    has_escapes: bool,
}

/// Saved tokenizer state; everything needed to resume.
#[derive(Debug)]
pub(crate) struct ParseState {
    pos: usize,
    lex: Lex,
    stack: Vec<Frame>,
    members: Vec<Member>,
    string: StringCtx,
    string_hasher: ChunkedHasher,
    /// One streaming hasher per open array, innermost last (SPEC §8.3):
    /// each finished child's hash is fed in, so closing an array costs
    /// O(1) however many items it has. Kept for reuse when arrays close.
    array_hashers: Vec<ChunkedHasher>,
    open_arrays: usize,
    scratch: Vec<u8>,
    /// Nodes marked shadowed so far, in the order found (SPEC §7.6).
    pub(crate) shadowed: Vec<u32>,
    last_comma: usize,
    warnings: usize,
    lone_reported: bool,
    limit: usize,
    literals: [u128; 3],
}

impl ParseState {
    pub(crate) fn new() -> ParseState {
        ParseState {
            pos: 0,
            lex: Lex::Value,
            stack: Vec::new(),
            members: Vec::new(),
            string: StringCtx::default(),
            string_hasher: ChunkedHasher::default(),
            array_hashers: Vec::new(),
            open_arrays: 0,
            scratch: Vec::new(),
            shadowed: Vec::new(),
            last_comma: 0,
            warnings: 0,
            lone_reported: false,
            limit: u32::MAX as usize - 1,
            literals: [
                hash::literal_hash(hash::TAG_TRUE),
                hash::literal_hash(hash::TAG_FALSE),
                hash::literal_hash(hash::TAG_NULL),
            ],
        }
    }
}

/// A terminal parse error, before line/col resolution.
#[derive(Debug)]
struct Fault {
    code: Code,
    offset: usize,
    message: Option<String>,
    hint: Option<&'static str>,
}

enum Stop {
    /// Out of input: resume on the next `feed` (or report E001 at `finish`).
    More,
    Fail(Box<Fault>),
}

fn fault(code: Code, offset: usize) -> Stop {
    fault_with(code, offset, None, None)
}

fn fault_with(
    code: Code,
    offset: usize,
    message: Option<String>,
    hint: Option<&'static str>,
) -> Stop {
    Stop::Fail(Box::new(Fault {
        code,
        offset,
        message,
        hint,
    }))
}

type Step = Result<(), Stop>;

impl Document {
    /// Appends `bytes` to the source and parses as far as possible.
    pub fn feed(&mut self, bytes: &[u8]) -> DocStatus {
        if matches!(self.status, DocStatus::Failed | DocStatus::Ready) {
            return self.status;
        }
        self.status = DocStatus::Parsing;
        if self.src.len() + bytes.len() > self.state.limit {
            self.fail(Fault {
                code: Code::E020,
                offset: 0,
                message: None,
                hint: None,
            });
            return self.status;
        }
        if self.src.try_reserve(bytes.len()).is_err() || !self.reserve_headroom(bytes.len()) {
            self.fail(Fault {
                code: Code::E019,
                offset: self.src.len(),
                message: None,
                hint: None,
            });
            return self.status;
        }
        self.src.extend_from_slice(bytes);
        self.run(false);
        self.status
    }

    /// Reserves room in the node and key tables for the most `n` new bytes
    /// can add (one node per 2 bytes, one key per 5), so that running out of
    /// WASM memory surfaces as E019 here instead of aborting inside a push
    /// (SPEC §6.3). `try_reserve` grows geometrically, so this costs no more
    /// than the pushes would.
    fn reserve_headroom(&mut self, n: usize) -> bool {
        self.nodes.try_reserve(n / 2 + 1).is_ok() && self.keys.try_reserve(n / 5 + 1).is_ok()
    }

    /// Ends the input. Reports E012 or E001 if the value is incomplete.
    pub fn finish(&mut self) -> DocStatus {
        if matches!(self.status, DocStatus::Failed | DocStatus::Ready) {
            return self.status;
        }
        self.run(true);
        match self.state.lex {
            Lex::Failed => {}
            Lex::Done => {
                self.status = DocStatus::Ready;
                self.raw_root = self.nodes[0].hash;
            }
            Lex::Value if self.nodes.is_empty() && self.state.pos >= self.src.len() => {
                self.fail_code(Code::E012, 0)
            }
            _ => self.fail_code(Code::E001, self.src.len()),
        }
        self.status
    }

    /// Records that a byte order mark was stripped before feeding (W001).
    pub fn report_bom(&mut self, label: &str) {
        self.warn(Code::W001, 0, diag::msg_bom(label), None);
    }

    /// Fails the document with an error detected outside the tokenizer
    /// (E008 transcoding, E019, E021).
    pub fn reject(&mut self, code: Code, offset: usize) {
        if self.status != DocStatus::Failed {
            self.fail_code(code, offset);
        }
    }

    /// Lowers the maximum accepted input size (tests of E020).
    #[doc(hidden)]
    pub fn set_size_limit(&mut self, limit: usize) {
        self.state.limit = limit;
    }

    /// Resolves an offset to a position (line/col cached per document).
    pub fn position(&mut self, offset: usize) -> Position {
        let (line, col) = self.lines.locate(&self.src, offset);
        Position {
            offset: offset as u32,
            line,
            col,
        }
    }

    fn make_diag(&mut self, f: Fault, related: Option<Position>) -> Diagnostic {
        let p = self.position(f.offset);
        Diagnostic {
            code: f.code,
            severity: f.code.severity(),
            message: f
                .message
                .unwrap_or_else(|| f.code.default_message().to_string()),
            offset: p.offset,
            line: p.line,
            col: p.col,
            related,
            hint: f.hint,
        }
    }

    fn fail(&mut self, f: Fault) {
        let d = self.make_diag(f, None);
        self.diagnostics.push(d);
        self.status = DocStatus::Failed;
        self.state.lex = Lex::Failed;
    }

    fn fail_code(&mut self, code: Code, offset: usize) {
        self.fail(Fault {
            code,
            offset,
            message: None,
            hint: None,
        });
    }

    fn warn(&mut self, code: Code, offset: usize, message: String, related: Option<Position>) {
        let n = self.state.warnings;
        self.state.warnings += 1;
        if n > MAX_WARNINGS {
            return;
        }
        let f = if n == MAX_WARNINGS {
            Fault {
                code: Code::W000,
                offset,
                message: None,
                hint: None,
            }
        } else {
            Fault {
                code,
                offset,
                message: Some(message),
                hint: None,
            }
        };
        let related = if n == MAX_WARNINGS { None } else { related };
        let d = self.make_diag(f, related);
        self.diagnostics.push(d);
    }

    fn run(&mut self, eof: bool) {
        loop {
            let step = match self.state.lex {
                Lex::Value | Lex::ValueOrClose => self.on_value(eof),
                Lex::Key | Lex::KeyOrClose => self.on_key(),
                Lex::Colon => self.on_colon(),
                Lex::AfterValue => self.on_after_value(),
                Lex::Done => self.on_done(),
                Lex::InString => self.on_string(),
                Lex::Failed => return,
            };
            match step {
                Ok(()) => {}
                Err(Stop::More) => return,
                Err(Stop::Fail(f)) => {
                    self.fail(*f);
                    return;
                }
            }
        }
    }

    /// Skips whitespace and returns the next byte, or `More`.
    #[inline]
    fn skip_ws(&mut self) -> Result<u8, Stop> {
        let mut i = self.state.pos;
        while let Some(&b) = self.src.get(i) {
            if !matches!(b, b' ' | b'\t' | b'\n' | b'\r') {
                self.state.pos = i;
                return Ok(b);
            }
            i += 1;
        }
        self.state.pos = i;
        Err(Stop::More)
    }

    // ----- structural states -------------------------------------------------

    fn on_value(&mut self, eof: bool) -> Step {
        let b = self.skip_ws()?;
        if b == b']' && self.state.lex == Lex::ValueOrClose {
            return self.close();
        }
        match b {
            b'{' => self.open(Kind::Object),
            b'[' => self.open(Kind::Array),
            b'"' => {
                self.begin_string(false);
                Ok(())
            }
            b'-' | b'0'..=b'9' => self.number(eof),
            b't' => self.literal(b"true", Kind::True, 0, eof),
            b'f' => self.literal(b"false", Kind::False, 1, eof),
            b'n' => self.literal(b"null", Kind::Null, 2, eof),
            _ => Err(self.value_error(b, eof)),
        }
    }

    fn value_error(&self, b: u8, eof: bool) -> Stop {
        let pos = self.state.pos;
        match b {
            b']' if self.in_array() => fault(Code::E009, self.state.last_comma),
            b',' | b':' | b']' | b'}' => fault(Code::E017, pos),
            b'/' => fault(Code::E010, pos),
            b'\'' => fault_with(
                Code::E002,
                pos,
                Some(diag::msg_unexpected_char('\'')),
                Some(hints::DOUBLE_QUOTES),
            ),
            _ => self.unexpected(pos, pos, eof),
        }
    }

    fn in_array(&self) -> bool {
        self.state.stack.last().is_some_and(|f| !f.is_obj)
    }

    fn on_key(&mut self) -> Step {
        let b = self.skip_ws()?;
        let pos = self.state.pos;
        match b {
            b'"' => {
                self.begin_string(true);
                Ok(())
            }
            b'}' if self.state.lex == Lex::KeyOrClose => self.close(),
            b'}' => Err(fault(Code::E009, self.state.last_comma)),
            b'/' => Err(fault(Code::E010, pos)),
            b'\'' => Err(fault_with(
                Code::E018,
                pos,
                None,
                Some(hints::DOUBLE_QUOTES),
            )),
            _ => Err(fault_with(Code::E018, pos, None, Some(hints::QUOTE_KEY))),
        }
    }

    fn on_colon(&mut self) -> Step {
        let b = self.skip_ws()?;
        let pos = self.state.pos;
        match b {
            b':' => {
                self.state.pos = pos + 1;
                self.state.lex = Lex::Value;
                Ok(())
            }
            b'/' => Err(fault(Code::E010, pos)),
            _ => Err(fault(Code::E014, pos)),
        }
    }

    fn on_after_value(&mut self) -> Step {
        let b = self.skip_ws()?;
        let pos = self.state.pos;
        let is_obj = !self.in_array();
        match b {
            b',' => {
                self.state.last_comma = pos;
                self.state.pos = pos + 1;
                self.state.lex = if is_obj { Lex::Key } else { Lex::Value };
                Ok(())
            }
            b']' if !is_obj => self.close(),
            b'}' if is_obj => self.close(),
            b'/' => Err(fault(Code::E010, pos)),
            _ if is_obj => Err(fault(Code::E015, pos)),
            _ => Err(fault(Code::E016, pos)),
        }
    }

    fn on_done(&mut self) -> Step {
        let b = self.skip_ws()?;
        let code = if b == b'/' { Code::E010 } else { Code::E011 };
        Err(fault(code, self.state.pos))
    }

    /// E002 for the character at `at`, with a hint for the word at `word`.
    fn unexpected(&self, at: usize, word: usize, eof: bool) -> Stop {
        let c = match self.char_at(at, eof) {
            Ok(c) => c,
            Err(stop) => return stop,
        };
        let hint = match self.word_at(word, eof) {
            Ok(w) => diag::hint_for_word(w),
            Err(stop) => return stop,
        };
        fault_with(Code::E002, at, Some(diag::msg_unexpected_char(c)), hint)
    }

    /// Decodes the character at `at` for an error message.
    fn char_at(&self, at: usize, eof: bool) -> Result<char, Stop> {
        let b = self.src[at];
        if b < 0x80 {
            return Ok(b as char);
        }
        match strings::utf8_seq(&self.src, at) {
            Ok(len) => Ok(std::str::from_utf8(&self.src[at..at + len])
                .ok()
                .and_then(|s| s.chars().next())
                .unwrap_or(char::REPLACEMENT_CHARACTER)),
            Err(Utf8Err::Incomplete) if !eof => Err(Stop::More),
            Err(_) => Err(fault(Code::E008, at)),
        }
    }

    /// The ASCII alphanumeric word at `start` (for hints).
    fn word_at(&self, start: usize, eof: bool) -> Result<&[u8], Stop> {
        let src = &self.src;
        let mut i = start;
        while i < src.len() && i - start < HINT_WORD_MAX && src[i].is_ascii_alphanumeric() {
            i += 1;
        }
        if i == src.len() && !eof && i - start < HINT_WORD_MAX {
            return Err(Stop::More);
        }
        Ok(&src[start..i])
    }

    // ----- tape building -----------------------------------------------------

    /// Pushes a node, attaching the pending key of the enclosing object.
    fn push_node(
        &mut self,
        kind: Kind,
        start: usize,
        len: usize,
        hash: u128,
        node_flags: u8,
    ) -> usize {
        let (key, key_flags) = match self.state.stack.last() {
            Some(f) if f.is_obj => (
                f.pending_key,
                if f.pending_key_esc {
                    flags::KEY_HAS_ESCAPES
                } else {
                    0
                },
            ),
            _ => (NO_KEY, 0),
        };
        let idx = self.nodes.len();
        self.nodes.push(Node::new(
            kind,
            start as u32,
            len as u32,
            hash,
            key,
            node_flags | key_flags,
        ));
        idx
    }

    fn finish_scalar(&mut self, kind: Kind, start: usize, end: usize, hash: u128, node_flags: u8) {
        let idx = self.push_node(kind, start, end - start, hash, node_flags);
        self.state.pos = end;
        self.child_done(idx);
    }

    /// Accounts a completed child in its parent (or completes the document).
    fn child_done(&mut self, idx: usize) {
        let node = self.nodes[idx];
        let st = &mut self.state;
        let Some(frame) = st.stack.last_mut() else {
            st.lex = Lex::Done;
            return;
        };
        st.lex = Lex::AfterValue;
        frame.lines = frame.lines.saturating_add(node.subtree_lines);
        frame.count += 1;
        if frame.is_obj {
            let member = &mut st.members[frame.pending_entry as usize];
            member.pair = hash::pair_hash(member.key_hash, node.hash128());
            frame.acc = frame.acc.wrapping_add(member.pair);
        } else {
            st.array_hashers[st.open_arrays - 1].push(&node.hash128().to_le_bytes());
        }
    }

    fn open(&mut self, kind: Kind) -> Step {
        let pos = self.state.pos;
        if self.state.stack.len() >= MAX_DEPTH {
            return Err(fault(Code::E013, pos));
        }
        let idx = self.push_node(kind, pos, 1, 0, 0);
        let is_obj = kind == Kind::Object;
        if !is_obj {
            let st = &mut self.state;
            if st.array_hashers.len() == st.open_arrays {
                st.array_hashers.push(ChunkedHasher::default());
            }
            st.array_hashers[st.open_arrays].begin(hash::TAG_ARRAY);
            st.open_arrays += 1;
        }
        let frame = Frame::new(idx as u32, is_obj, self.state.members.len());
        self.state.stack.push(frame);
        self.state.pos = pos + 1;
        self.state.lex = if is_obj {
            Lex::KeyOrClose
        } else {
            Lex::ValueOrClose
        };
        Ok(())
    }

    fn close(&mut self) -> Step {
        let pos = self.state.pos;
        let Some(frame) = self.state.stack.pop() else {
            return Err(fault(Code::E900, pos));
        };
        let idx = frame.node as usize;
        let subtree_len = self.nodes.len() - idx;
        self.nodes[idx].subtree_len = subtree_len as u32;
        let hash = if frame.is_obj {
            hash::object_hash(u64::from(frame.count), frame.acc)
        } else {
            self.array_hash(frame.count)
        };
        let node = &mut self.nodes[idx];
        node.hash = hash::split(hash);
        node.span_len = (pos + 1) as u32 - node.span_start;
        node.subtree_lines = if subtree_len == 1 {
            1
        } else {
            frame.lines.saturating_add(2)
        };
        node.child_count = frame.count;
        self.state.members.truncate(frame.members_start as usize);
        self.state.pos = pos + 1;
        self.child_done(idx);
        Ok(())
    }

    /// Finishes the innermost open array's hash (its children are in).
    fn array_hash(&mut self, count: u32) -> u128 {
        let st = &mut self.state;
        st.open_arrays -= 1;
        let hasher = &mut st.array_hashers[st.open_arrays];
        hasher.push(&u64::from(count).to_le_bytes());
        hasher.finish()
    }

    // ----- scalars -------------------------------------------------------------

    fn number(&mut self, eof: bool) -> Step {
        let pos = self.state.pos;
        let parts = match number::scan(&self.src, pos, eof) {
            Ok(parts) => parts,
            Err(NumStop::More) => return Err(Stop::More),
            Err(NumStop::Invalid) => return Err(self.invalid_number(pos, eof)),
            Err(NumStop::ExponentRange) => return Err(fault(Code::E004, pos)),
            Err(NumStop::TooLong) => return Err(fault(Code::E022, pos)),
        };
        let scratch = &mut self.state.scratch;
        scratch.clear();
        scratch.push(hash::TAG_NUMBER);
        number::write_canonical(&self.src, &parts, scratch);
        let hash = hash::h(scratch);
        self.finish_scalar(Kind::Number, pos, parts.end, hash, 0);
        Ok(())
    }

    fn invalid_number(&self, pos: usize, eof: bool) -> Stop {
        let next = self.src.get(pos + 1).copied().unwrap_or(b'0');
        if self.src[pos] == b'-' && next.is_ascii_alphabetic() {
            return self.unexpected(pos + 1, pos + 1, eof);
        }
        fault(Code::E003, pos)
    }

    fn literal(&mut self, word: &[u8], kind: Kind, which: usize, eof: bool) -> Step {
        let pos = self.state.pos;
        for (k, &expected) in word.iter().enumerate() {
            match self.src.get(pos + k) {
                None => return Err(Stop::More),
                Some(&b) if b == expected => {}
                Some(_) => return Err(self.unexpected(pos + k, pos, eof)),
            }
        }
        let hash = self.state.literals[which];
        self.finish_scalar(kind, pos, pos + word.len(), hash, 0);
        Ok(())
    }

    // ----- strings -------------------------------------------------------------

    fn begin_string(&mut self, is_key: bool) {
        let st = &mut self.state;
        st.string = StringCtx {
            start: st.pos,
            is_key,
            has_escapes: false,
        };
        st.string_hasher.begin(hash::TAG_STRING);
        st.pos += 1;
        st.lex = Lex::InString;
    }

    fn on_string(&mut self) -> Step {
        loop {
            let st = &mut self.state;
            let start = st.pos;
            let j = strings::find_special(&self.src, start);
            st.string_hasher.push(&self.src[start..j]);
            st.pos = j;
            let Some(&b) = self.src.get(j) else {
                return Err(Stop::More);
            };
            match b {
                b'"' => return self.end_string(j),
                b'\\' => self.escape(j)?,
                0x00..=0x1F => {
                    return Err(fault_with(
                        Code::E007,
                        j,
                        Some(diag::msg_control_char(b)),
                        None,
                    ));
                }
                _ => self.utf8_run(j)?,
            }
        }
    }

    /// Consumes a run of non-ASCII UTF-8 sequences starting at `j`.
    fn utf8_run(&mut self, j: usize) -> Step {
        let src = &self.src;
        let mut k = j;
        let mut outcome = Ok(());
        while k < src.len() && src[k] >= 0x80 {
            match strings::utf8_seq(src, k) {
                Ok(len) => k += len,
                Err(Utf8Err::Incomplete) => {
                    outcome = Err(Stop::More);
                    break;
                }
                Err(Utf8Err::Invalid) => {
                    outcome = Err(fault(Code::E008, k));
                    break;
                }
            }
        }
        self.state.string_hasher.push(&src[j..k]);
        self.state.pos = k;
        outcome
    }

    fn escape(&mut self, j: usize) -> Step {
        let Some(&c) = self.src.get(j + 1) else {
            return Err(Stop::More);
        };
        self.state.string.has_escapes = true;
        if c == b'u' {
            return self.unicode_escape(j);
        }
        let Some(decoded) = strings::simple_escape(c) else {
            return Err(fault_with(
                Code::E005,
                j,
                Some(diag::msg_invalid_escape(c)),
                None,
            ));
        };
        self.state.string_hasher.push(&[decoded]);
        self.state.pos = j + 2;
        Ok(())
    }

    fn unicode_escape(&mut self, j: usize) -> Step {
        let cp = match strings::hex4(&self.src, j + 2) {
            Hex::Ok(cp) => cp,
            Hex::More => return Err(Stop::More),
            Hex::Bad => return Err(fault(Code::E006, j)),
        };
        let mut buf = [0u8; 4];
        if strings::is_high_surrogate(cp) {
            match strings::low_surrogate(&self.src, j + 6) {
                Low::More => return Err(Stop::More),
                Low::Yes(lo) => {
                    let combined = strings::combine_surrogates(cp, lo);
                    self.state
                        .string_hasher
                        .push(strings::encode_wtf8(combined, &mut buf));
                    self.state.pos = j + 12;
                    return Ok(());
                }
                Low::No => {}
            }
        }
        if strings::is_surrogate(cp) && !self.state.lone_reported {
            self.state.lone_reported = true;
            self.warn(Code::W003, j, diag::msg_lone_surrogate(cp), None);
        }
        self.state
            .string_hasher
            .push(strings::encode_wtf8(cp, &mut buf));
        self.state.pos = j + 6;
        Ok(())
    }

    fn end_string(&mut self, j: usize) -> Step {
        let hash = self.state.string_hasher.finish();
        let ctx = self.state.string;
        let end = j + 1;
        if !ctx.is_key {
            let node_flags = if ctx.has_escapes {
                flags::HAS_ESCAPES
            } else {
                0
            };
            self.finish_scalar(Kind::String, ctx.start, end, hash, node_flags);
            return Ok(());
        }
        let key = self.keys.len() as u32;
        self.keys.push(KeyEntry {
            span_start: ctx.start as u32,
            span_len: (end - ctx.start) as u32,
            hash64: hash as u64,
        });
        self.state.pos = end;
        self.state.lex = Lex::Colon;
        self.register_key(key, hash, ctx.has_escapes);
        Ok(())
    }

    // ----- duplicate keys (SPEC §7.6) -------------------------------------------

    fn register_key(&mut self, key: u32, key_hash: u128, has_escapes: bool) {
        let entry = match self.find_duplicate(key, key_hash) {
            Some(e) => {
                self.shadow(e, key);
                e
            }
            None => self.add_member(key_hash),
        };
        let node = self.nodes.len() as u32;
        let st = &mut self.state;
        st.members[entry] = Member {
            key_hash,
            pair: 0,
            node,
            key,
        };
        if let Some(frame) = st.stack.last_mut() {
            frame.pending_entry = entry as u32;
            frame.pending_key = key;
            frame.pending_key_esc = has_escapes;
        }
    }

    fn find_duplicate(&self, key: u32, key_hash: u128) -> Option<usize> {
        let st = &self.state;
        let frame = st.stack.last()?;
        let h64 = key_hash as u64;
        if let Some(map) = &frame.map {
            match map.get(&h64) {
                None => return None,
                Some(&e) if self.same_key(st.members[e as usize].key, key) => {
                    return Some(e as usize);
                }
                Some(_) => {}
            }
        }
        (frame.members_start as usize..st.members.len()).find(|&e| {
            st.members[e].key_hash as u64 == h64 && self.same_key(st.members[e].key, key)
        })
    }

    /// Compares two keys by decoded bytes.
    fn same_key(&self, a: u32, b: u32) -> bool {
        let ra = self.key_raw(&self.keys[a as usize]);
        let rb = self.key_raw(&self.keys[b as usize]);
        if ra == rb {
            return true;
        }
        if !ra.contains(&b'\\') && !rb.contains(&b'\\') {
            return false;
        }
        strings::decode(ra) == strings::decode(rb)
    }

    fn add_member(&mut self, key_hash: u128) -> usize {
        let st = &mut self.state;
        let entry = st.members.len();
        st.members.push(Member {
            key_hash,
            pair: 0,
            node: 0,
            key: 0,
        });
        let Some(frame) = st.stack.last_mut() else {
            return entry;
        };
        let start = frame.members_start as usize;
        match &mut frame.map {
            Some(map) => {
                map.insert(key_hash as u64, entry as u32);
            }
            None if entry + 1 - start > SMALL_OBJECT => {
                let map = (start..=entry)
                    .map(|e| (st.members[e].key_hash as u64, e as u32))
                    .collect();
                frame.map = Some(Box::new(map));
            }
            None => {}
        }
        entry
    }

    fn shadow(&mut self, entry: usize, new_key: u32) {
        let old = self.state.members[entry];
        self.nodes[old.node as usize].flags |= flags::SHADOWED;
        self.state.shadowed.push(old.node);
        if let Some(frame) = self.state.stack.last_mut() {
            frame.acc = frame.acc.wrapping_sub(old.pair);
            frame.count -= 1;
        }
        let new_entry = self.keys[new_key as usize];
        let old_start = self.keys[old.key as usize].span_start as usize;
        let message = diag::msg_duplicate_key(self.key_raw(&new_entry));
        let related = self.position(old_start);
        self.warn(
            Code::W002,
            new_entry.span_start as usize,
            message,
            Some(related),
        );
    }
}
