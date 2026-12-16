//! One or more unit tests per diagnostic code produced by parsing (SPEC §18),
//! plus tape structure checks (SPEC §7.6, §7.7, §14.2).

mod common;

use common::{codes, esc};
use jsonparity_core::diag::hints;
use jsonparity_core::{Code, DocStatus, Document, Kind, Severity, flags};

fn parse(s: &str) -> Document {
    Document::parse(s.as_bytes())
}

/// Asserts that `input` fails with `code` at byte `offset`.
fn fails(input: &str, code: Code, offset: u32) {
    let doc = parse(input);
    assert_eq!(doc.status, DocStatus::Failed, "{input:?} should fail");
    let err = doc.error().expect("an error diagnostic");
    assert_eq!((err.code, err.offset), (code, offset), "{input:?}: {err:?}");
    assert_eq!(err.severity, Severity::Error);
}

fn accepts(input: &str) -> Document {
    let doc = parse(input);
    assert_eq!(
        doc.status,
        DocStatus::Ready,
        "{input:?}: {:?}",
        doc.diagnostics
    );
    doc
}

#[test]
fn e001_unexpected_end() {
    fails("[1,", Code::E001, 3);
    fails("\"abc", Code::E001, 4);
    fails("tru", Code::E001, 3);
    fails("{\"a\"", Code::E001, 4);
    fails(&esc("\"`u12"), Code::E001, 5);
}

#[test]
fn e002_unexpected_character_with_hints() {
    fails("[x]", Code::E002, 1);
    let doc = parse("'a'");
    let err = doc.error().unwrap();
    assert_eq!(
        (err.code, err.hint),
        (Code::E002, Some(hints::DOUBLE_QUOTES))
    );
    assert_eq!(err.message, "Unexpected character '''");
    assert_eq!(parse("NaN").error().unwrap().hint, Some(hints::NAN));
    let doc = parse("[-Infinity]");
    let err = doc.error().unwrap();
    assert_eq!(
        (err.code, err.offset, err.hint),
        (Code::E002, 2, Some(hints::INFINITY))
    );
    assert_eq!(parse("True").error().unwrap().hint, Some(hints::LOWERCASE));
    assert_eq!(parse("[nil]").error().unwrap().hint, Some(hints::USE_NULL));
    assert_eq!(
        parse("[é]").error().unwrap().message,
        "Unexpected character 'é'"
    );
    fails("[1,+1]", Code::E002, 3);
}

#[test]
fn e003_invalid_number() {
    for input in ["[01]", "[1.]", "[-]", "[1e+]", "[-01]", "[1.e5]", "-"] {
        fails(input, Code::E003, u32::from(input.starts_with('[')));
    }
}

#[test]
fn e004_exponent_range() {
    accepts("1e1000000000000000");
    accepts("1e-1000000000000000");
    fails("1e1000000000000001", Code::E004, 0);
    fails("[0, -2.5E-0001000000000000001]", Code::E004, 4);
}

#[test]
fn e005_invalid_escape() {
    fails(r#""a\x""#, Code::E005, 2);
    let doc = parse(r#""\q""#);
    assert_eq!(
        doc.error().unwrap().message,
        "Invalid escape sequence '\\q'"
    );
}

#[test]
fn e006_invalid_unicode_escape() {
    fails(&esc("\"`u12G4\""), Code::E006, 1);
    fails(&esc("\"`u12\""), Code::E006, 1);
}

#[test]
fn e007_control_character() {
    fails("\"a\tb\"", Code::E007, 2);
    let doc = parse("[\"\u{1}\"]");
    assert_eq!(
        doc.error().unwrap().message,
        "Unescaped control character U+0001 in string"
    );
}

#[test]
fn e008_invalid_utf8() {
    let doc = Document::parse(b"[\"a\xFFb\"]");
    assert_eq!(
        doc.error().map(|e| (e.code, e.offset)),
        Some((Code::E008, 3))
    );
    let doc = Document::parse(b"[\xC3\x28]");
    assert_eq!(doc.error().map(|e| e.code), Some(Code::E008));
    // A surrogate encoded directly in UTF-8 is invalid.
    let doc = Document::parse(b"\"\xED\xA0\x80\"");
    assert_eq!(doc.error().map(|e| e.code), Some(Code::E008));
}

#[test]
fn e009_trailing_comma_points_at_comma() {
    fails("[1,]", Code::E009, 2);
    fails("{\"a\":1 , }", Code::E009, 7);
}

#[test]
fn e010_comments() {
    fails("[1]//x", Code::E010, 3);
    fails("/*c*/1", Code::E010, 0);
    fails("[1,/*", Code::E010, 3);
    fails("{\"a\"/**/:1}", Code::E010, 4);
}

#[test]
fn e011_trailing_content() {
    fails("1 2", Code::E011, 2);
    fails("{} x", Code::E011, 3);
}

#[test]
fn e012_empty() {
    fails("", Code::E012, 0);
    fails(" \n\t ", Code::E012, 0);
}

#[test]
fn e013_depth_limit() {
    let ok = format!("{}{}", "[".repeat(10_000), "]".repeat(10_000));
    let doc = accepts(&ok);
    assert_eq!(doc.nodes.len(), 10_000);
    let too_deep = "[".repeat(10_001);
    fails(&too_deep, Code::E013, 10_000);
    let mixed = format!("{}{{\"a\":[", "[".repeat(9_999));
    fails(&mixed, Code::E013, 10_004);
}

#[test]
fn e014_missing_colon() {
    fails("{\"a\" 1}", Code::E014, 5);
}

#[test]
fn e015_e016_missing_separator() {
    fails("{\"a\":1 \"b\":2}", Code::E015, 7);
    fails("{\"a\":1]", Code::E015, 6);
    fails("[1 2]", Code::E016, 3);
    fails("[1}", Code::E016, 2);
}

#[test]
fn e017_expected_value() {
    fails("[,1]", Code::E017, 1);
    fails("{\"a\":}", Code::E017, 5);
    fails("]", Code::E017, 0);
}

#[test]
fn e018_unquoted_keys() {
    let doc = parse("{a:1}");
    let err = doc.error().unwrap();
    assert_eq!((err.code, err.hint), (Code::E018, Some(hints::QUOTE_KEY)));
    let doc = parse("{'a':1}");
    assert_eq!(doc.error().unwrap().hint, Some(hints::DOUBLE_QUOTES));
}

#[test]
fn e020_size_limit() {
    let mut doc = Document::new();
    doc.set_size_limit(4);
    assert_eq!(doc.feed(b"[1,2]"), DocStatus::Failed);
    assert_eq!(codes(&doc), vec![Code::E020]);
}

#[test]
fn e008_e019_e021_e023_reported_by_the_input_pipeline() {
    for code in [Code::E008, Code::E019, Code::E021, Code::E023] {
        let mut doc = Document::new();
        doc.reject(code, 0);
        assert_eq!(doc.status, DocStatus::Failed);
        assert_eq!(codes(&doc), vec![code]);
        assert_eq!(doc.feed(b"1"), DocStatus::Failed);
    }
    let doc = common::parse_input(&[0, 0, 0, b'1'], usize::MAX);
    assert_eq!(codes(&doc), vec![Code::E021]);
}

#[test]
fn e022_number_length() {
    let ok = format!("1{}", "0".repeat(99_999));
    accepts(&ok);
    let long = format!("1{}", "0".repeat(100_000));
    fails(&long, Code::E022, 0);
    let long_frac = format!("[0.{}]", "5".repeat(100_000));
    fails(&long_frac, Code::E022, 1);
}

#[test]
fn w000_caps_warnings_at_100() {
    let mut s = String::from("{");
    for i in 0..150 {
        s.push_str(&format!("\"k\":{i},"));
    }
    s.push_str("\"k\":0}");
    let doc = accepts(&s);
    let warnings: Vec<Code> = codes(&doc);
    assert_eq!(warnings.len(), 101);
    assert!(warnings[..100].iter().all(|&c| c == Code::W002));
    assert_eq!(warnings[100], Code::W000);
}

#[test]
fn w001_bom() {
    let doc = common::parse_input(b"\xEF\xBB\xBF{}", usize::MAX);
    assert_eq!(doc.status, DocStatus::Ready);
    assert_eq!(codes(&doc), vec![Code::W001]);
    assert_eq!(
        doc.diagnostics[0].message,
        "Byte order mark removed (input: UTF-8)"
    );
}

#[test]
fn w002_duplicate_keys_last_wins() {
    let doc = accepts("{\"a\":1,\"b\":2,\"a\":3}");
    let w = &doc.diagnostics[0];
    assert_eq!((w.code, w.offset), (Code::W002, 13));
    assert_eq!(w.related.map(|r| r.offset), Some(1));
    assert_eq!(w.message, "Duplicate key 'a'; the last occurrence is used");
    let root = doc.root().unwrap();
    assert_eq!(root.child_count, 2);
    assert_eq!(root.subtree_len, 4);
    assert_eq!(root.subtree_lines, 5);
    assert!(doc.nodes[1].is_shadowed());
    assert!(!doc.nodes[3].is_shadowed());
    let effective = accepts("{\"b\":2,\"a\":3}");
    assert_eq!(doc.root_hash(), effective.root_hash());
}

#[test]
fn w002_compares_decoded_keys() {
    let doc = accepts(&esc("{\"a\":1,\"`u0061\":2}"));
    assert_eq!(codes(&doc), vec![Code::W002]);
    assert_eq!(doc.root_hash(), accepts("{\"a\":2}").root_hash());
    // Large objects use the map path.
    let mut s = String::from("{");
    for i in 0..40 {
        s.push_str(&format!("\"k{i}\":{i},"));
    }
    s.push_str(&esc("\"k`u0031\":\"x\"}"));
    let doc = accepts(&s);
    assert_eq!(codes(&doc), vec![Code::W002]);
    assert_eq!(doc.root().unwrap().child_count, 40);
}

#[test]
fn w002_triple_duplicate() {
    let doc = accepts("{\"a\":1,\"a\":2,\"a\":3}");
    assert_eq!(codes(&doc), vec![Code::W002, Code::W002]);
    assert_eq!(doc.root().unwrap().child_count, 1);
    assert_eq!(doc.root_hash(), accepts("{\"a\":3}").root_hash());
}

#[test]
fn w003_lone_surrogate_once() {
    let doc = accepts(&esc("[\"`uD800\", \"`uDC00x\"]"));
    assert_eq!(codes(&doc), vec![Code::W003]);
    assert_eq!(doc.diagnostics[0].offset, 2);
    assert_eq!(
        doc.diagnostics[0].message,
        esc("Lone surrogate escape '`uD800'")
    );
    // A lone surrogate differs from U+FFFD.
    let lone = accepts(&esc("\"`uD800\""));
    let replacement = accepts("\"\u{FFFD}\"");
    assert_ne!(lone.root_hash(), replacement.root_hash());
    // A valid pair is one code point.
    let pair = accepts(&esc("\"`uD83D`uDE00\""));
    assert!(pair.diagnostics.is_empty());
    assert_eq!(pair.root_hash(), accepts("\"\u{1F600}\"").root_hash());
}

#[test]
fn diagnostics_have_line_and_column() {
    let doc = parse("{\n  \"é\": x\n}");
    let err = doc.error().unwrap();
    assert_eq!((err.line, err.col), (2, 8));
    let doc = parse("[1,\r\n\r 2,]");
    let err = doc.error().unwrap();
    assert_eq!((err.code, err.line, err.col), (Code::E009, 3, 3));
}

#[test]
fn tape_layout() {
    let doc = accepts(&esc(" {\"a\": [1, \"x`n\"], \"b`t\": {}, \"c\": null} "));
    let kinds: Vec<Kind> = doc.nodes.iter().map(|n| n.kind).collect();
    use Kind::*;
    assert_eq!(kinds, vec![Object, Array, Number, String, Object, Null]);
    let root = &doc.nodes[0];
    assert_eq!(
        (root.span_start, root.span_len),
        (1, doc.src.len() as u32 - 2)
    );
    assert_eq!(
        (root.subtree_len, root.child_count, root.subtree_lines),
        (6, 3, 8)
    );
    let arr = &doc.nodes[1];
    assert_eq!(
        (arr.subtree_len, arr.child_count, arr.subtree_lines),
        (3, 2, 4)
    );
    assert_eq!(doc.raw(arr), b"[1, \"x\\n\"]");
    assert_eq!(doc.nodes[3].flags, flags::HAS_ESCAPES);
    assert_eq!(doc.nodes[4].flags, flags::KEY_HAS_ESCAPES);
    assert_eq!(doc.nodes[4].subtree_lines, 1);
    assert_eq!(doc.nodes[2].key, u32::MAX);
    let keys: Vec<&[u8]> = doc.keys.iter().map(|k| doc.key_raw(k)).collect();
    assert_eq!(keys, vec![&b"a"[..], b"b\\t", b"c"]);
    assert_eq!(
        (doc.nodes[1].key, doc.nodes[4].key, doc.nodes[5].key),
        (0, 1, 2)
    );
    assert_eq!(doc.keys[0].span_start, 2);
    assert_eq!(doc.keys[0].span_len, 3);
    let children: Vec<usize> = doc.children(0).collect();
    assert_eq!(children, vec![1, 4, 5]);
}

#[test]
fn hashes_follow_semantics() {
    let h = |s: &str| accepts(&esc(s)).root_hash().unwrap();
    assert_eq!(
        h("{\"a\":1,\"b\":[true,null]}"),
        h("{ \"b\" : [ true , null ] , \"a\" : 1 }")
    );
    assert_eq!(h("100"), h("1e2"));
    assert_eq!(h("100"), h("100.000"));
    assert_eq!(h("-0"), h("0.0e7"));
    assert_eq!(h("\"A/\""), h("\"`u0041`/\""));
    assert_ne!(h("[1,2]"), h("[2,1]"));
    assert_ne!(h("{}"), h("[]"));
    assert_ne!(h("1"), h("\"1\""));
    assert_ne!(h("null"), h("false"));
    assert_ne!(h("{\"a\":1,\"b\":1}"), h("{\"a\":1}"));
    assert_ne!(h("[[]]"), h("[]"));
    assert_ne!(h("{\"a\":\"b\"}"), h("{\"b\":\"a\"}"));
}
