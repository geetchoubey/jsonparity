//! Results view (SPEC §14): row snapshots of every corpus pair, folds,
//! locate, "Sort keys", one-pane mode, full-text pieces and `format`.
//!
//! Snapshots live in `corpus/pairs/<case>/expected.rows.txt`. Run with
//! `UPDATE_ROWS=1` to rewrite them after an intended change, then review
//! the diff by hand.

mod common;

use std::path::{Path, PathBuf};

use common::edits::{any_value, keyed_options, reshape};
use common::model;
use jsonparity_core::view::{self, PIECE_BYTES};
use jsonparity_core::{
    DiffJob, DiffOptions, DocStatus, Document, View, ViewInput, ViewOptions, diff,
};
use proptest::prelude::*;
use serde_json::Value;

fn pairs_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/pairs")
}

fn parse(bytes: &[u8]) -> Document {
    let doc = Document::parse(bytes);
    assert_eq!(doc.status, DocStatus::Ready);
    doc
}

struct Case {
    a: Document,
    b: Document,
    job: DiffJob,
}

impl Case {
    fn new(a: &str, b: &str) -> Case {
        Case::with_options(a.as_bytes(), b.as_bytes(), DiffOptions::default())
    }

    fn with_options(a: &[u8], b: &[u8], options: DiffOptions) -> Case {
        let (mut a, mut b) = (parse(a), parse(b));
        jsonparity_core::ignore::apply(&mut a, &options.ignore);
        jsonparity_core::ignore::apply(&mut b, &options.ignore);
        let job = diff(&a, &b, options);
        Case { a, b, job }
    }

    fn load(dir: &Path) -> Case {
        let read = |name: &str| std::fs::read(dir.join(name)).unwrap();
        let options = match std::fs::read_to_string(dir.join("options.json")) {
            Ok(text) => DiffOptions::parse(&text).unwrap(),
            Err(_) => DiffOptions::default(),
        };
        Case::with_options(&read("a.json"), &read("b.json"), options)
    }

    fn input(&self) -> ViewInput<'_> {
        ViewInput {
            a: &self.a,
            b: &self.b,
            job: &self.job,
        }
    }

    fn view(&self, options: ViewOptions) -> View {
        View::new(self.input(), options)
    }
}

fn rows(view: &mut View, input: ViewInput<'_>, start: u64, count: u64) -> Vec<Value> {
    let json = view.rows_json(input, start, count);
    serde_json::from_str::<Value>(&json)
        .unwrap_or_else(|e| panic!("{e}: {json}"))
        .as_array()
        .unwrap()
        .clone()
}

fn all_rows(view: &mut View, input: ViewInput<'_>) -> Vec<Value> {
    let total = view.total_rows();
    let out = rows(view, input, 0, total);
    assert_eq!(out.len() as u64, total);
    out
}

// ----- snapshot format -------------------------------------------------------------------

fn mark(kind: &str) -> char {
    match kind {
        "same" => ' ',
        "add" => '+',
        "remove" => '-',
        "change" => '~',
        "replace" => '!',
        "move" => '>',
        "shadowed" => '#',
        "ignored" => '/',
        other => panic!("unknown kind {other}"),
    }
}

/// `   3 ~  "name": "Ann",` or blank for a filler.
fn side_text(line: &Value) -> String {
    if line.is_null() {
        return String::new();
    }
    let depth = line["depth"].as_u64().unwrap() as usize;
    format!(
        "{:>4} {}{}{}",
        line["n"].as_u64().unwrap(),
        mark(line["kind"].as_str().unwrap()),
        "  ".repeat(depth),
        line["text"].as_str().unwrap()
    )
}

fn notes(row: &Value) -> String {
    let mut out = String::new();
    if let Some(op) = row["op"].as_u64() {
        out.push_str(&format!("  op#{op}"));
    }
    if let Some(fold) = row["fold"].as_object() {
        out.push_str(&format!(
            "  fold#{} {} ({}/{})",
            fold["id"],
            fold["text"].as_str().unwrap(),
            fold["linesA"],
            fold["linesB"]
        ));
    }
    if let Some(badge) = row["badge"].as_object() {
        out.push_str(&format!(
            "  [{} | {}]",
            badge["l"].as_str().unwrap(),
            badge["r"].as_str().unwrap()
        ));
    }
    out
}

/// One text line per row: left side padded, `│`, right side, notes.
fn render(rows: &[Value]) -> String {
    let left: Vec<String> = rows.iter().map(|r| side_text(&r["l"])).collect();
    let width = left.iter().map(|l| l.chars().count()).max().unwrap_or(0);
    let mut out = String::new();
    for (k, row) in rows.iter().enumerate() {
        let pad = width - left[k].chars().count();
        let line = format!(
            "{}{} │ {}{}",
            left[k],
            " ".repeat(pad),
            side_text(&row["r"]),
            notes(row)
        );
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

// ----- invariants ------------------------------------------------------------------------

/// Every op's `row` (from `ops_json`) is the row whose `op` field names it,
/// ops are in row order, and with default options in diff order.
fn check_ops(case: &Case, view: &View, rows: &[Value], default_order: bool) {
    let ops: Value = serde_json::from_str(&view.ops_json(case.input(), 0, usize::MAX)).unwrap();
    let ops = ops.as_array().unwrap();
    assert_eq!(ops.len(), case.job.ops().len());
    let mut last = 0;
    let mut shared = 0;
    for (i, op) in ops.iter().enumerate() {
        assert_eq!(op["i"], i as u64);
        let side = if op["a"].is_null() {
            &op["b"]
        } else {
            &op["a"]
        };
        let row = side["row"].as_u64().expect("row filled");
        if !op["a"].is_null() && !op["b"].is_null() {
            assert_eq!(op["a"]["row"], op["b"]["row"]);
        }
        // A moved scalar that also differs: its move shares the row of the
        // change or replace that follows it.
        if shares_next_row(ops, i, &rows[row as usize]) {
            shared += 1;
        } else {
            assert_eq!(rows[row as usize]["op"], i as u64, "op {i} at row {row}");
        }
        assert!(row >= last, "ops out of row order at {i}");
        last = row;
        if default_order {
            assert_eq!(view.diff_op(i as u32), Some(i as u32));
        }
    }
    let marked = rows.iter().filter(|r| !r["op"].is_null()).count();
    assert_eq!(marked + shared, ops.len(), "rows carrying an op");
}

/// Whether op `i` is a `move` drawn on the row of op `i + 1` on the same
/// pair (a moved scalar that also differs).
fn shares_next_row(ops: &[Value], i: usize, row: &Value) -> bool {
    let Some(next) = ops.get(i + 1) else {
        return false;
    };
    ops[i]["kind"] == "move"
        && row["op"] == (i + 1) as u64
        && next["b"]["ptr"] == ops[i]["b"]["ptr"]
}

/// With everything expanded, each side's lines appear exactly once, and in
/// line-number order they are exactly `format(doc)` (strings cut).
fn check_complete(rows: &[Value], doc: &Document, side: &str) {
    let mut lines: Vec<(u64, String)> = rows
        .iter()
        .filter(|r| !r[side].is_null())
        .map(|r| {
            let l = &r[side];
            let text = format!(
                "{}{}",
                "  ".repeat(l["depth"].as_u64().unwrap() as usize),
                l["text"].as_str().unwrap()
            );
            (l["n"].as_u64().unwrap(), text)
        })
        .collect();
    lines.sort_by_key(|l| l.0);
    let numbers: Vec<u64> = lines.iter().map(|l| l.0).collect();
    let expected: Vec<u64> = (1..=u64::from(doc.nodes[0].subtree_lines)).collect();
    assert_eq!(numbers, expected, "side {side} line numbers");
    let formatted = view::format(doc);
    let texts: Vec<&str> = lines.iter().map(|l| l.1.as_str()).collect();
    if !formatted.contains(&"x".repeat(view::DISPLAY_CHARS)) {
        assert_eq!(
            texts,
            formatted.lines().collect::<Vec<_>>(),
            "side {side} text"
        );
    }
}

/// Rows fetched in small chunks equal one big request.
fn check_chunks(view: &mut View, input: ViewInput<'_>, all: &[Value]) {
    for chunk in [1u64, 3, 7] {
        let mut got = Vec::new();
        let mut start = 0;
        while start < view.total_rows() {
            got.extend(rows(view, input, start, chunk));
            start += chunk;
        }
        assert_eq!(got, all, "chunk {chunk}");
    }
}

fn snapshot_case(dir: &Path) -> Result<(), String> {
    let case = Case::load(dir);
    let input = case.input();
    let mut view = case.view(ViewOptions::default());
    let collapsed = all_rows(&mut view, input);
    check_ops(&case, &view, &collapsed, true);
    check_chunks(&mut view, input, &collapsed);
    view.expand_all(input);
    let expanded = all_rows(&mut view, input);
    check_ops(&case, &view, &expanded, true);
    check_complete(&expanded, &case.a, "l");
    check_complete(&expanded, &case.b, "r");
    check_chunks(&mut view, input, &expanded);
    view.collapse_unchanged(input);
    assert_eq!(all_rows(&mut view, input), collapsed);

    let mut sorted = case.view(ViewOptions { sort_keys: true });
    let sorted_rows = all_rows(&mut sorted, input);
    check_ops(&case, &sorted, &sorted_rows, false);
    sorted.expand_all(input);
    let sorted_expanded = all_rows(&mut sorted, input);
    check_complete(&sorted_expanded, &case.a, "l");
    check_complete(&sorted_expanded, &case.b, "r");

    let text = format!(
        "# initial ({} rows)\n{}\n# expand all ({} rows)\n{}",
        collapsed.len(),
        render(&collapsed),
        expanded.len(),
        render(&expanded)
    );
    let path = dir.join("expected.rows.txt");
    if std::env::var_os("UPDATE_ROWS").is_some() {
        std::fs::write(&path, &text).unwrap();
        return Ok(());
    }
    let expected = std::fs::read_to_string(&path).map_err(|e| format!("{e}"))?;
    if expected != text {
        return Err(format!("rows differ:\n{text}"));
    }
    Ok(())
}

#[test]
fn corpus_row_snapshots() {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(pairs_dir())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    let failures: Vec<String> = dirs
        .iter()
        .filter_map(|d| {
            snapshot_case(d)
                .err()
                .map(|e| format!("{}: {e}", d.file_name().unwrap().to_string_lossy()))
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// All view invariants for one pair: op rows, chunked requests, complete
/// line coverage when expanded, and the same with "Sort keys".
fn check_pair(case: &Case) {
    let input = case.input();
    for sort_keys in [false, true] {
        let mut view = case.view(ViewOptions { sort_keys });
        let collapsed = all_rows(&mut view, input);
        check_ops(case, &view, &collapsed, !sort_keys);
        // Expand the first few folds one level, then everything.
        for id in fold_ids(&collapsed).into_iter().take(3) {
            view.expand(input, id as u32);
        }
        let partly = all_rows(&mut view, input);
        check_ops(case, &view, &partly, !sort_keys);
        view.expand_all(input);
        let expanded = all_rows(&mut view, input);
        check_ops(case, &view, &expanded, !sort_keys);
        check_complete(&expanded, &case.a, "l");
        check_complete(&expanded, &case.b, "r");
        check_chunks(&mut view, input, &expanded);
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 300, ..ProptestConfig::default() })]

    #[test]
    fn view_invariants_hold(
        v in any_value(),
        seed in any::<u64>(),
        edits in 0u64..6,
        sel in any::<u8>(),
    ) {
        let mut w = v.clone();
        for k in 0..edits {
            w = reshape(&w, seed.wrapping_mul(31).wrapping_add(k));
        }
        let ta = model::render_to_string(&v, seed);
        let tb = model::render_to_string(&w, seed ^ 9);
        let case = Case::with_options(ta.as_bytes(), tb.as_bytes(), keyed_options(sel));
        check_pair(&case);
    }

    #[test]
    fn view_invariants_hold_for_unrelated_values(
        v in any_value(),
        w in any_value(),
        seed in any::<u64>(),
    ) {
        let ta = model::render_to_string(&v, seed);
        let tb = model::render_to_string(&w, seed ^ 5);
        let case = Case::with_options(ta.as_bytes(), tb.as_bytes(), DiffOptions::default());
        check_pair(&case);
    }
}

// ----- folds and locate ------------------------------------------------------------------

fn fold_ids(rows: &[Value]) -> Vec<u64> {
    rows.iter()
        .filter_map(|r| r["fold"]["id"].as_u64())
        .collect()
}

const NESTED_A: &str = r#"{"big":{"x":{"p":1,"q":2},"y":[1,2,3]},"n":1}"#;
const NESTED_B: &str = r#"{"big":{"x":{"p":1,"q":2},"y":[1,2,3]},"n":2}"#;

#[test]
fn initial_folds_and_one_level_expansion() {
    let case = Case::new(NESTED_A, NESTED_B);
    let input = case.input();
    let mut view = case.view(ViewOptions::default());
    // {, big fold, "n" change, }
    let initial = all_rows(&mut view, input);
    assert_eq!(initial.len(), 4);
    assert_eq!(initial[1]["fold"]["linesA"], 11);
    assert_eq!(
        initial[1]["l"]["text"],
        "\"big\": { … 11 unchanged lines },"
    );
    assert_eq!(initial[1]["fold"]["text"], "▸ { … 11 unchanged lines }");
    assert_eq!(view.op_row(0), Some(2));

    let fold = fold_ids(&initial)[0] as u32;
    let total = view.expand(input, fold);
    // `big` open: {, x fold, y fold, } = 4 rows instead of 1.
    assert_eq!(total, 7);
    assert_eq!(view.op_row(0), Some(5), "op rows follow expansions");
    let after = all_rows(&mut view, input);
    assert_eq!(after[2]["l"]["text"], "\"x\": { … 4 unchanged lines },");
    assert_eq!(after[3]["l"]["text"], "\"y\": [ … 5 unchanged lines ]");
    // Expanding again is a no-op.
    assert_eq!(view.expand(input, fold), 7);
    assert_eq!(view.expand(input, 999), 7);
}

#[test]
fn expand_all_locate_and_collapse() {
    let case = Case::new(NESTED_A, NESTED_B);
    let input = case.input();
    let mut view = case.view(ViewOptions::default());
    view.expand(input, 0);
    let after = all_rows(&mut view, input);
    let inner = fold_ids(&after)[0] as u32;
    assert_eq!(view.expand(input, inner), 10);
    assert_eq!(view.expand_all(input), 14);
    assert_eq!(view.locate(0), Some(12));
    assert_eq!(view.collapse_unchanged(input), 4);
    assert_eq!(view.locate(0), Some(2));
    let ops: Value = serde_json::from_str(&view.ops_json(input, 0, 10)).unwrap();
    assert_eq!(ops[0]["a"]["row"], 2);
    let summary: Value = serde_json::from_str(&view.summary_json(input)).unwrap();
    assert_eq!(summary["totalRows"], 4);
}

#[test]
fn moves_show_at_b_position_with_badges() {
    let case = Case::new(
        r#"[{"k":1,"v":[1,2]},"m",{"k":2}]"#,
        r#"["m",{"k":2},{"k":1,"v":[1,2]}]"#,
    );
    let input = case.input();
    let mut view = case.view(ViewOptions::default());
    let rows = all_rows(&mut view, input);
    let text = render(&rows);
    let moved: Vec<&Value> = rows.iter().filter(|r| !r["badge"].is_null()).collect();
    assert_eq!(moved.len(), 1, "{text}");
    assert_eq!(moved[0]["badge"]["r"], "moved from [0]");
    assert_eq!(moved[0]["badge"]["l"], "moved to [2]");
    assert_eq!(moved[0]["l"]["kind"], "move");
    // The moved item is unchanged: a fold row carrying the op.
    assert!(!moved[0]["fold"].is_null(), "{text}");
    assert_eq!(rows.last().unwrap()["r"]["text"], "]");
    let row = view.locate(0).unwrap();
    assert!(!rows[row as usize]["badge"].is_null());
    // Expanding the moved fold keeps the op and badge on its first row.
    let id = moved[0]["fold"]["id"].as_u64().unwrap() as u32;
    view.expand(input, id);
    let rows = all_rows(&mut view, input);
    let row = view.locate(0).unwrap() as usize;
    assert_eq!(rows[row]["op"], 0);
    assert_eq!(rows[row]["badge"]["r"], "moved from [0]");
    assert_eq!(rows[row]["r"]["text"], "{");
}

#[test]
fn replace_is_padded_to_the_taller_side() {
    let case = Case::new(r#"{"v":[1,2,3],"w":0}"#, r#"{"v":"s","w":0}"#);
    let input = case.input();
    let mut view = case.view(ViewOptions::default());
    let rows = all_rows(&mut view, input);
    // {, 5 replace rows, "w", }
    assert_eq!(rows.len(), 8, "{}", render(&rows));
    assert_eq!(rows[1]["r"]["text"], "\"v\": \"s\",");
    assert_eq!(rows[1]["op"], 0);
    for row in &rows[2..6] {
        assert!(row["r"].is_null());
        assert_eq!(row["l"]["kind"], "replace");
    }
    assert_eq!(rows[5]["l"]["text"], "],");
}

#[test]
fn shadowed_members_on_their_own_side() {
    let case = Case::new(
        r#"{"a":1,"a":2,"b":{"x":1}}"#,
        r#"{"b":{"x":1},"c":0,"c":3}"#,
    );
    let input = case.input();
    let mut view = case.view(ViewOptions::default());
    let rows = all_rows(&mut view, input);
    let text = render(&rows);
    let shadowed: Vec<&Value> = rows
        .iter()
        .filter(|r| r["l"]["kind"] == "shadowed" || r["r"]["kind"] == "shadowed")
        .collect();
    assert_eq!(shadowed.len(), 2, "{text}");
    assert!(shadowed[0]["r"].is_null() && shadowed[0]["l"]["text"] == "\"a\": 1,");
    assert!(shadowed[1]["l"].is_null() && shadowed[1]["r"]["text"] == "\"c\": 0,");
    // The B shadowed member sits right before the member overriding it.
    let pos = rows
        .iter()
        .position(|r| r["r"]["text"] == "\"c\": 0,")
        .unwrap();
    assert_eq!(rows[pos + 1]["r"]["text"], "\"c\": 3");
}

#[test]
fn shadowed_members_inside_unchanged_pairs_expand_consistently() {
    // Equal hashes, but the shadowed duplicate adds a line on the left.
    let a = r#"{"o":{"k":1,"k":2,"z":[1]},"n":1}"#;
    let b = r#"{"o":{"z":[1],"k":2},"n":2}"#;
    let case = Case::new(a, b);
    let input = case.input();
    let mut view = case.view(ViewOptions::default());
    let total = view.expand_all(input);
    let rows = all_rows(&mut view, input);
    assert_eq!(rows.len() as u64, total);
    check_complete(&rows, &case.a, "l");
    check_complete(&rows, &case.b, "r");
    check_ops(&case, &view, &rows, true);
}

#[test]
fn sort_keys_orders_members_on_both_sides() {
    let case = Case::new(r#"{"b":1,"c":2,"a":3}"#, r#"{"d":4,"a":3,"b":5}"#);
    let input = case.input();
    let mut view = case.view(ViewOptions::default());
    let keys = |rows: &[Value]| -> Vec<String> {
        rows.iter()
            .map(|r| {
                let side = if r["l"].is_null() { &r["r"] } else { &r["l"] };
                side["text"].as_str().unwrap().to_string()
            })
            .collect()
    };
    let plain = all_rows(&mut view, input);
    assert_eq!(
        keys(&plain),
        ["{", "\"b\": 1,", "\"c\": 2,", "\"a\": 3", "\"d\": 4,", "}"]
    );
    // Diff order: change b, remove c, add d.
    let total = view.set_options(input, ViewOptions { sort_keys: true });
    let sorted = all_rows(&mut view, input);
    assert_eq!(total, 6);
    assert_eq!(
        keys(&sorted),
        ["{", "\"a\": 3", "\"b\": 1,", "\"c\": 2,", "\"d\": 4,", "}"]
    );
    // Line numbers stay those of each document's own order.
    assert_eq!(sorted[1]["l"]["n"], 4);
    assert_eq!(sorted[1]["r"]["n"], 3);
    check_ops(&case, &view, &sorted, false);
    let ops: Value = serde_json::from_str(&view.ops_json(input, 0, 10)).unwrap();
    let kinds: Vec<&str> = ops
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["change", "remove", "add"]);
}

#[test]
fn sort_keys_reorders_ops_into_row_order() {
    let case = Case::new(r#"{"z":1,"a":1}"#, r#"{"z":2,"a":2}"#);
    let input = case.input();
    let mut view = case.view(ViewOptions { sort_keys: true });
    let rows = all_rows(&mut view, input);
    check_ops(&case, &view, &rows, false);
    // View op 0 is `a` (diff op 1).
    assert_eq!(view.diff_op(0), Some(1));
    assert_eq!(view.view_op(0), Some(1));
    assert_eq!(rows[1]["l"]["text"], "\"a\": 1");
}

#[test]
fn identical_documents_are_one_fold() {
    let case = Case::new(r#"{"a":[1,2],"b":null}"#, r#"{"b":null,"a":[1,2]}"#);
    let input = case.input();
    let mut view = case.view(ViewOptions::default());
    let rows = all_rows(&mut view, input);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["fold"]["linesA"], 7);
    view.expand_all(input);
    let rows = all_rows(&mut view, input);
    // Rows follow A's member order; B's line numbers jump.
    assert_eq!(rows[1]["r"]["n"], 3);
    check_complete(&rows, &case.a, "l");
    check_complete(&rows, &case.b, "r");
}

#[test]
fn tolerance_counts_as_unchanged_for_folding() {
    let options =
        DiffOptions::parse(r#"{"numberTolerance":{"mode":"abs","epsilon":0.01}}"#).unwrap();
    let case = Case::with_options(
        br#"{"p":{"x":1.000,"y":[2.0]},"q":1}"#,
        br#"{"p":{"x":1.001,"y":[2.001]},"q":5}"#,
        options,
    );
    let input = case.input();
    let mut view = case.view(ViewOptions::default());
    let rows = all_rows(&mut view, input);
    assert_eq!(rows.len(), 4, "{}", render(&rows));
    assert_eq!(rows[1]["fold"]["linesA"], 6);
    view.expand_all(input);
    let rows = all_rows(&mut view, input);
    assert_eq!(rows[2]["l"]["text"], "\"x\": 1.000,");
    assert_eq!(rows[2]["r"]["text"], "\"x\": 1.001,");
    assert_eq!(rows[2]["l"]["kind"], "same");
}

#[test]
fn empty_view_when_a_document_failed() {
    let a = parse(b"[1]");
    let b = Document::parse(b"[1,");
    let job = diff(&a, &b, DiffOptions::default());
    let input = ViewInput {
        a: &a,
        b: &b,
        job: &job,
    };
    let mut view = View::new(input, ViewOptions::default());
    assert_eq!(view.total_rows(), 0);
    assert_eq!(view.rows_json(input, 0, 10), "[]");
}

// ----- one pane, full text, format ---------------------------------------------------------

#[test]
fn one_pane_rows() {
    let doc = parse(br#"{"a":[1,{}],"a":"x","b":true}"#);
    assert_eq!(view::pane_total(&doc), 8);
    let rows: Value = serde_json::from_str(&view::pane_rows_json(&doc, 0, 100)).unwrap();
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 8);
    let texts: Vec<String> = rows.iter().map(|r| side_text(&r["l"])).collect();
    assert_eq!(
        texts,
        [
            "   1  {",
            "   2 #  \"a\": [",
            "   3 #    1,",
            "   4 #    {}",
            "   5 #  ],",
            "   6    \"a\": \"x\",",
            "   7    \"b\": true",
            "   8  }",
        ]
    );
    assert!(rows.iter().all(|r| r["r"].is_null() && r["op"].is_null()));
    let mid: Value = serde_json::from_str(&view::pane_rows_json(&doc, 5, 2)).unwrap();
    assert_eq!(mid.as_array().unwrap()[..], rows[5..7]);
    assert_eq!(view::pane_rows_json(&doc, 8, 5), "[]");
}

#[test]
fn long_strings_are_cut_and_full_text_comes_in_pieces() {
    let long: String = "ab€".repeat(700_000); // 3.5 MiB, 2.1M chars
    let text = format!(r#"{{"s":"{long}"}}"#);
    let doc = parse(text.as_bytes());
    let rows: Value = serde_json::from_str(&view::pane_rows_json(&doc, 1, 1)).unwrap();
    let line = rows[0]["l"]["text"].as_str().unwrap();
    assert!(line.starts_with("\"s\": \"ab€"));
    assert_eq!(
        rows[0]["l"]["cut"], 1,
        "the cut value's node, for full_text"
    );
    let first: Value = serde_json::from_str(&view::pane_rows_json(&doc, 0, 1)).unwrap();
    assert_eq!(first[0]["l"]["cut"], Value::Null);
    // 2,000 characters shown (including the opening quote), the rest counted.
    assert!(
        line.ends_with("… (+2,098,002 chars)"),
        "{}",
        &line[line.len() - 40..]
    );

    let mut offset = 0u64;
    let mut whole = String::new();
    let mut pieces = 0;
    loop {
        let piece: Value = serde_json::from_str(&view::full_text(&doc, 1, offset)).unwrap();
        assert_eq!(piece["offset"], offset);
        assert_eq!(piece["total"], long.len() as u64 + 2);
        let t = piece["text"].as_str().unwrap();
        assert!(t.len() <= PIECE_BYTES);
        whole.push_str(t);
        pieces += 1;
        match piece["next"].as_u64() {
            Some(next) => offset = next,
            None => break,
        }
    }
    assert_eq!(pieces, 4);
    assert_eq!(whole, format!("\"{long}\""));
    // An offset inside a character moves to the next boundary.
    let piece: Value = serde_json::from_str(&view::full_text(&doc, 1, 4)).unwrap();
    assert_eq!(piece["offset"], 6);
    assert_eq!(view::full_text(&doc, 99, 0), "null");
}

#[test]
fn format_reparses_to_the_same_hash() {
    let mut inputs: Vec<Vec<u8>> = vec![
        r#"{"a":[1,{"b":null},[]],"c":{},"d":"x\u00e9é","a":-0.0e5}"#
            .as_bytes()
            .to_vec(),
        b"  [ ]  ".to_vec(),
        b"\"s\"".to_vec(),
        br#"[[[[{"deep":[true,false]}]]]]"#.to_vec(),
    ];
    for entry in std::fs::read_dir(pairs_dir()).unwrap() {
        let dir = entry.unwrap().path();
        for name in ["a.json", "b.json"] {
            inputs.push(std::fs::read(dir.join(name)).unwrap());
        }
    }
    for bytes in inputs {
        let doc = parse(&bytes);
        let text = view::format(&doc);
        let again = parse(text.as_bytes());
        assert_eq!(again.root_hash(), doc.root_hash(), "{text}");
        assert_eq!(again.nodes.len(), doc.nodes.len());
        assert_eq!(view::format(&again), text, "format is idempotent");
        assert_eq!(text.lines().count() as u32, doc.nodes[0].subtree_lines);
    }
    assert_eq!(
        view::format(&parse(br#"{"a":[1,{}]}"#)),
        "{\n  \"a\": [\n    1,\n    {}\n  ]\n}\n"
    );
    // Where the raw spelling is canonical (sorted keys, no escapes, plain
    // numbers), the output is a standard 2-space pretty print.
    for src in [
        r#"{"a":[1,2.5,-30,{"b":null,"c":[]}],"d":{},"e":"x é","f":[[true],[false]]}"#,
        r#"[[],{},[{"k":"v"}],"s",0]"#,
        "42",
    ] {
        let value: Value = serde_json::from_str(src).unwrap();
        let expected = serde_json::to_string_pretty(&value).unwrap() + "\n";
        assert_eq!(view::format(&parse(src.as_bytes())), expected, "{src}");
    }
}

// ----- size ------------------------------------------------------------------------------

/// About `items` records of ~100 bytes, with every 10,000th changed in B.
fn big_pair(items: usize) -> (String, String) {
    let mut a = String::from("{\"items\":[");
    let mut b = a.clone();
    for i in 0..items {
        let sep = if i > 0 { "," } else { "" };
        let rec = |v: usize| {
            format!(
                r#"{sep}{{"id":{i},"name":"item number {i}","tags":["x","y"],"value":{v},"ok":true}}"#
            )
        };
        a.push_str(&rec(i));
        b.push_str(&rec(if i % 10_000 == 7 { i + 1 } else { i }));
    }
    a.push_str("]}");
    b.push_str("]}");
    (a, b)
}

#[test]
fn large_documents_stay_fast() {
    let (a, b) = big_pair(125_000); // ~10 MB each
    assert!(a.len() > 10_000_000);
    let case = Case::new(&a, &b);
    let input = case.input();
    let t = std::time::Instant::now();
    let mut view = case.view(ViewOptions::default());
    let build = t.elapsed();
    let total = view.total_rows();
    assert_eq!(case.job.ops().len(), 13);

    let t = std::time::Instant::now();
    let page = rows(&mut view, input, total / 2, 200);
    let first_page = t.elapsed();
    assert_eq!(page.len(), 200);

    let t = std::time::Instant::now();
    let expanded = view.expand_all(input);
    let expand = t.elapsed();
    assert_eq!(expanded, u64::from(case.a.nodes[0].subtree_lines));
    let t = std::time::Instant::now();
    for k in 0..20u64 {
        let start = expanded / 20 * k + 13;
        assert_eq!(rows(&mut view, input, start, 100).len(), 100);
    }
    let pages = t.elapsed();
    let ops: Value = serde_json::from_str(&view.ops_json(input, 0, 100)).unwrap();
    let last = ops[12]["a"]["row"].as_u64().unwrap();
    let row = rows(&mut view, input, last, 1);
    assert_eq!(row[0]["op"], 12);
    eprintln!("build {build:?}, rows {first_page:?}, expand_all {expand:?}, 20 pages {pages:?}");
    if cfg!(not(debug_assertions)) {
        assert!(build.as_millis() < 200, "build {build:?}");
        assert!(first_page.as_millis() < 20, "rows {first_page:?}");
        assert!(expand.as_millis() < 100, "expand_all {expand:?}");
        assert!(pages.as_millis() < 200, "pages {pages:?}");
    }
}

#[test]
fn collapse_one_fold_back_and_open_markers() {
    let case = Case::new(NESTED_A, NESTED_B);
    let input = case.input();
    let mut view = case.view(ViewOptions::default());
    let initial = all_rows(&mut view, input);
    assert!(initial.iter().all(|r| r["open"].is_null()));
    let big = fold_ids(&initial)[0] as u32;
    assert_eq!(view.expand(input, big), 7);
    let open = all_rows(&mut view, input);
    // The expanded fold's opening row names it; nothing else does.
    assert_eq!(open[1]["open"], u64::from(big));
    assert_eq!(open.iter().filter(|r| !r["open"].is_null()).count(), 1);
    let inner = fold_ids(&open)[0] as u32;
    assert_eq!(view.expand(input, inner), 10);
    // Collapsing the outer fold hides the inner expansion as well.
    assert_eq!(view.collapse(big), 4);
    assert_eq!(all_rows(&mut view, input), initial);
    assert_eq!(view.op_row(0), Some(2));
    // Hidden, collapsed and unknown folds change nothing.
    assert_eq!(view.collapse(inner), 4);
    assert_eq!(view.expand(input, inner), 4);
    assert_eq!(view.collapse(big), 4);
    assert_eq!(view.collapse(999), 4);
    // Expanding again builds a fresh level.
    assert_eq!(view.expand(input, big), 7);
}

#[test]
fn collapse_after_expand_all() {
    let case = Case::new(NESTED_A, NESTED_B);
    let input = case.input();
    let mut view = case.view(ViewOptions::default());
    let big = fold_ids(&all_rows(&mut view, input))[0] as u32;
    assert_eq!(view.expand_all(input), 14);
    let all = all_rows(&mut view, input);
    let opened: Vec<u64> = all.iter().filter_map(|r| r["open"].as_u64()).collect();
    assert_eq!(opened[0], u64::from(big));
    assert_eq!(view.collapse(big), 4);
    assert_eq!(view.locate(0), Some(2));
}
