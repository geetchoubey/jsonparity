//! The session facade (SPEC §17): documents, options, diff, rows, patch.

use jsonparity_core::diag::Code;
use jsonparity_core::{Doc, DocStatus, Session, Status};
use serde_json::Value;

fn json(s: &str) -> Value {
    serde_json::from_str(s).unwrap_or_else(|e| panic!("{e}: {s}"))
}

fn load(s: &mut Session, doc: Doc, text: &str) -> Value {
    s.reset(doc, text.len());
    for chunk in text.as_bytes().chunks(3) {
        s.feed(doc, chunk);
    }
    json(&s.finish(doc))
}

fn run(s: &mut Session) {
    s.diff_begin();
    while s.diff_step(7) == Status::Running {}
}

fn patch(s: &mut Session) -> String {
    s.patch_begin();
    let mut out = String::new();
    loop {
        let chunk = s.patch_step(16);
        if chunk.is_empty() {
            return out;
        }
        out.push_str(&chunk);
    }
}

#[test]
fn ready_payload_and_suggestions() {
    let mut s = Session::new();
    let ready = load(&mut s, Doc::A, r#"{"items":[{"id":1},{"id":2}]}"#);
    assert_eq!(ready["ok"], true);
    assert_eq!(ready["nodes"], 6);
    assert_eq!(ready["bytes"], 29);
    assert_eq!(ready["rootHash"].as_str().unwrap().len(), 32);
    assert_eq!(
        ready["suggestions"],
        json(r#"[{"path":"$.items","field":"id"}]"#)
    );
    let bad = load(&mut s, Doc::B, "[1,]");
    assert_eq!(bad["ok"], false);
    assert_eq!(bad["rootHash"], Value::Null);
    assert_eq!(bad["diagnostics"][0]["code"], "E009");
}

#[test]
fn diff_rows_locate_and_patch() {
    let mut s = Session::new();
    load(&mut s, Doc::A, r#"{"a":1,"big":{"x":[1,2,3]},"b":[1,2]}"#);
    load(&mut s, Doc::B, r#"{"a":2,"big":{"x":[1,2,3]},"b":[1,2,3]}"#);
    assert!(!s.roots_equal());
    assert_eq!(s.summary(), "null");
    run(&mut s);
    assert!(s.has_result());
    let summary = json(&s.summary());
    assert_eq!(summary["counts"]["change"], 1);
    assert_eq!(summary["counts"]["add"], 1);
    let total = s.total_rows();
    assert_eq!(summary["totalRows"], total);
    let rows = json(&s.rows(0, total));
    let fold = rows
        .as_array()
        .unwrap()
        .iter()
        .find_map(|r| r["fold"]["id"].as_u64())
        .unwrap() as u32;
    let expanded = s.expand(fold);
    assert!(expanded > total);
    assert_eq!(s.collapse(fold), total);
    assert_eq!(s.expand_all(), s.total_rows());
    assert_eq!(s.collapse_unchanged(), total);
    let ops = json(&s.ops(0, 10));
    for (k, op) in ops.as_array().unwrap().iter().enumerate() {
        let row = s.locate(k as u32).unwrap();
        let rows = json(&s.rows(row, 1));
        assert_eq!(rows[0]["op"], k as u64, "{op}");
    }
    assert_eq!(
        json(&patch(&mut s)),
        json(r#"[{"op":"replace","path":"/a","value":2},{"op":"add","path":"/b/2","value":3}]"#)
    );
    // Sort keys rebuilds the view.
    assert_eq!(s.set_sort_keys(true), total);
}

#[test]
fn changes_invalidate_the_result() {
    let mut s = Session::new();
    load(&mut s, Doc::A, "[1,2]");
    load(&mut s, Doc::B, "[2,1,3]");
    run(&mut s);
    assert_eq!(json(&s.summary())["counts"]["add"], 1);
    s.swap();
    assert!(!s.has_result());
    assert_eq!(s.rows(0, 10), "[]");
    assert_eq!(patch(&mut s), "[]");
    run(&mut s);
    assert_eq!(json(&s.summary())["counts"]["remove"], 1);
    let bad = s.set_options(r#"{"numberTolerance":{"mode":"abs","epsilon":-1}}"#);
    assert_eq!(json(&bad)[0]["code"], "O003");
    assert!(s.has_result(), "invalid options keep the result");
    assert_eq!(s.set_options(""), "");
    assert!(!s.has_result());
    s.clear(Doc::A);
    assert_eq!(s.doc(Doc::A).status, DocStatus::Empty);
    run(&mut s);
    assert_eq!(s.total_rows(), 0);
}

#[test]
fn identical_roots_and_external_errors() {
    let mut s = Session::new();
    load(&mut s, Doc::A, r#"{"a":1,"b":[1e2]}"#);
    load(&mut s, Doc::B, r#"{"b":[100],"a":1.0}"#);
    assert!(s.roots_equal());
    s.reset(Doc::B, 0);
    s.note_bom(Doc::B, "UTF-16 LE");
    s.feed(Doc::B, b"[1");
    s.reject(Doc::B, Code::E008, 2);
    let ready = json(&s.finish(Doc::B));
    assert_eq!(ready["ok"], false);
    let codes: Vec<&str> = ready["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["code"].as_str().unwrap())
        .collect();
    assert_eq!(codes, ["W001", "E008"]);
    s.reset(Doc::B, 0);
    s.reject(Doc::B, Code::E002, 0);
    assert_eq!(json(&s.finish(Doc::B))["diagnostics"][0]["code"], "E900");
}

#[test]
fn format_pane_and_full_text() {
    let mut s = Session::new();
    load(&mut s, Doc::A, r#"{"a":[1,"x"]}"#);
    assert_eq!(
        s.format(Doc::A),
        "{\n  \"a\": [\n    1,\n    \"x\"\n  ]\n}\n"
    );
    assert_eq!(s.pane_total(Doc::A), 6);
    let rows = json(&s.pane_rows(Doc::A, 1, 2));
    assert_eq!(rows[0]["l"]["text"], "\"a\": [");
    assert_eq!(rows[1]["r"], Value::Null);
    assert_eq!(json(&s.full_text(Doc::A, 3, 0))["text"], "\"x\"");
    assert_eq!(s.pane_total(Doc::B), 0);
    assert_eq!(s.format(Doc::B), "");
}

#[test]
fn out_of_memory_frees_the_document_only() {
    let mut s = Session::new();
    load(&mut s, Doc::A, "[1,2,3]");
    s.reset(Doc::B, 16);
    s.feed(Doc::B, b"[1,2");
    s.reject(Doc::B, Code::E019, 4);
    let ready = json(&s.finish(Doc::B));
    assert_eq!(ready["ok"], false);
    assert_eq!(ready["diagnostics"][0]["code"], "E019");
    assert_eq!(ready["bytes"], 0);
    assert!(s.doc(Doc::B).src.capacity() == 0 && s.doc(Doc::B).nodes.capacity() == 0);
    assert_eq!(s.doc(Doc::A).status, DocStatus::Ready);
    assert_eq!(&s.doc(Doc::A).src[..], b"[1,2,3]");
}
