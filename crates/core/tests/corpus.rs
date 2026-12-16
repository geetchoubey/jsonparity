//! Runs every pair in `corpus/pairs/` (SPEC §21): each directory holds
//! `a.json`, `b.json`, `expected.ops.json` and optionally `options.json` and
//! `expected.warnings.json` (the summary's `warnings`; none when absent).
//! Ignore rules in `options.json` re-hash both documents before the diff.
//! Ops must match exactly, except the `row` field, which the row model
//! assigns; `tests/view.rs` checks rows against `expected.rows.txt`.

use std::path::{Path, PathBuf};

use jsonparity_core::{DiffOptions, DocStatus, Document, diff, ignore};
use serde_json::Value;

fn pairs_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/pairs")
}

fn parse(path: &Path) -> Document {
    let doc = Document::parse(&std::fs::read(path).unwrap());
    assert_eq!(doc.status, DocStatus::Ready, "{}", path.display());
    doc
}

fn strip_rows(ops: &mut Value) {
    for op in ops.as_array_mut().unwrap() {
        for side in ["a", "b"] {
            if let Some(obj) = op[side].as_object_mut() {
                obj.remove("row");
            }
        }
    }
}

fn run_case(dir: &Path) -> Result<(), String> {
    let mut a = parse(&dir.join("a.json"));
    let mut b = parse(&dir.join("b.json"));
    let options = match std::fs::read_to_string(dir.join("options.json")) {
        Ok(text) => DiffOptions::parse(&text).map_err(|e| format!("options: {e:?}"))?,
        Err(_) => DiffOptions::default(),
    };
    ignore::apply(&mut a, &options.ignore);
    ignore::apply(&mut b, &options.ignore);
    let job = diff(&a, &b, options);
    let mut actual: Value = serde_json::from_str(&job.ops_json(&a, &b, 0, usize::MAX)).unwrap();
    strip_rows(&mut actual);
    let expected: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("expected.ops.json")).unwrap())
            .unwrap();
    if actual != expected {
        return Err(mismatch(&expected, &actual));
    }
    let summary: Value = serde_json::from_str(&job.summary_json()).unwrap();
    let expected = match std::fs::read_to_string(dir.join("expected.warnings.json")) {
        Ok(text) => serde_json::from_str(&text).unwrap(),
        Err(_) => Value::Array(Vec::new()),
    };
    if summary["warnings"] != expected {
        return Err(format!(
            "warnings: {}",
            mismatch(&expected, &summary["warnings"])
        ));
    }
    Ok(())
}

fn mismatch(expected: &Value, actual: &Value) -> String {
    format!(
        "expected:\n{}\nactual:\n{}",
        serde_json::to_string_pretty(expected).unwrap(),
        serde_json::to_string_pretty(actual).unwrap()
    )
}

#[test]
fn corpus_pairs_match_expected_ops() {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(pairs_dir())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    assert!(dirs.len() >= 15, "only {} corpus pairs", dirs.len());
    let failures: Vec<String> = dirs
        .iter()
        .filter_map(|d| {
            run_case(d)
                .err()
                .map(|e| format!("{}: {e}", d.file_name().unwrap().to_string_lossy()))
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
