//! Diff engine tests (SPEC §21): diff(A, A) is empty, symmetry, determinism,
//! the Myers → patience fallback, tolerance, key rules and the UI op cap.

mod common;

use common::edits::{any_value, keyed_options, reshape};
use common::model::{self, Rng};
use jsonparity_core::diff::{OpKind, Status, UI_OP_LIMIT};
use jsonparity_core::{Code, DiffJob, DiffOptions, DocStatus, Document, Tolerance, diff};
use proptest::prelude::*;

/// The summary without `stats`, whose work counters depend on the budget.
fn stable_summary(job: &DiffJob) -> String {
    let mut v: serde_json::Value = serde_json::from_str(&job.summary_json()).unwrap();
    v.as_object_mut().unwrap().remove("stats");
    v.to_string()
}

fn doc(text: &str) -> Document {
    let d = Document::parse(text.as_bytes());
    assert_eq!(d.status, DocStatus::Ready, "{text:?}: {:?}", d.diagnostics);
    d
}

fn counts(a: &Document, b: &Document) -> [u64; 5] {
    counts_with(a, b, DiffOptions::default())
}

fn counts_with(a: &Document, b: &Document, options: DiffOptions) -> [u64; 5] {
    diff(a, b, options).counts().0
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 500, ..ProptestConfig::default() })]

    #[test]
    fn diff_of_equal_documents_is_empty(v in model::value(true), s1 in any::<u64>(), s2 in any::<u64>(), sel in any::<u8>()) {
        let a = doc(&model::render_to_string(&v, s1));
        let b = doc(&model::render_to_string(&v, s2));
        let job = diff(&a, &b, keyed_options(sel));
        prop_assert!(job.ops().is_empty());
        prop_assert!(job.summary().identical);
        let same = diff(&a, &a, keyed_options(sel));
        prop_assert!(same.ops().is_empty());
    }

    #[test]
    fn differing_documents_have_ops(v in any_value(), seed in any::<u64>(), edits in 1u64..4, sel in any::<u8>()) {
        let mut w = v.clone();
        for k in 0..edits {
            w = reshape(&w, seed.wrapping_add(k));
        }
        let a = doc(&model::render_to_string(&v, seed));
        let b = doc(&model::render_to_string(&w, seed ^ 1));
        let job = diff(&a, &b, keyed_options(sel));
        prop_assert_eq!(job.ops().is_empty(), a.root_hash() == b.root_hash());
    }

    #[test]
    fn swapping_sides_swaps_adds_and_removes(v in any_value(), seed in any::<u64>(), edits in 1u64..5, sel in any::<u8>()) {
        let mut w = v.clone();
        for k in 0..edits {
            w = reshape(&w, seed.wrapping_mul(31).wrapping_add(k));
        }
        let a = doc(&model::render_to_string(&v, seed));
        let b = doc(&model::render_to_string(&w, seed ^ 7));
        let ab = counts_with(&a, &b, keyed_options(sel));
        let ba = counts_with(&b, &a, keyed_options(sel));
        let (add, remove) = (OpKind::Add as usize, OpKind::Remove as usize);
        prop_assert_eq!(ab[add], ba[remove]);
        prop_assert_eq!(ab[remove], ba[add]);
        for k in [OpKind::Change, OpKind::Replace, OpKind::Move] {
            prop_assert_eq!(ab[k as usize], ba[k as usize], "{:?}", k);
        }
    }
}

// ----- determinism ---------------------------------------------------------------------

fn run_with_budget(a: &Document, b: &Document, budget: u32) -> (String, String) {
    let mut job = DiffJob::new(DiffOptions::default());
    job.begin(a, b);
    let mut steps = 0;
    while job.step(a, b, budget) == Status::Running {
        steps += 1;
    }
    assert!(budget > 1000 || steps > 0 || job.ops().len() < 2);
    (job.ops_json(a, b, 0, usize::MAX), stable_summary(&job))
}

#[test]
fn output_is_deterministic_and_budget_independent() {
    let text_a =
        jsonparity_fixtures::generate(jsonparity_fixtures::Kind::MixedArray, 3, 64 << 10, false);
    let va: serde_json::Value = serde_json::from_str(&text_a).unwrap();
    let mut vb = va.clone();
    if let serde_json::Value::Array(items) = &mut vb {
        items.swap(1, 7);
        items.remove(20);
        items.insert(40, serde_json::json!({"inserted": [1, 2, 3]}));
        items[60] = serde_json::json!("changed");
        items.reverse();
        items.truncate(items.len() - 3);
    }
    let a = doc(&text_a);
    let b = doc(&vb.to_string());
    let reference = run_with_budget(&a, &b, 50_000);
    assert!(reference.0.len() > 2);
    for budget in [1, 7, 1000, 50_000] {
        assert_eq!(
            run_with_budget(&a, &b, budget),
            reference,
            "budget {budget}"
        );
    }
}

// ----- Myers fallback ------------------------------------------------------------------

fn lis_len(seq: &[u32]) -> usize {
    let mut tails: Vec<u32> = Vec::new();
    for &x in seq {
        match tails.binary_search(&x) {
            Ok(_) => {}
            Err(p) if p == tails.len() => tails.push(x),
            Err(p) => tails[p] = x,
        }
    }
    tails.len()
}

#[test]
fn myers_over_budget_falls_back_to_patience() {
    let n = 12_000u32;
    let mut rng = Rng::new(99);
    let mut perm: Vec<u32> = (0..n).collect();
    for i in (1..perm.len()).rev() {
        perm.swap(i, rng.below(i as u64 + 1) as usize);
    }
    let text_a = format!(
        "[{}]",
        (0..n).map(|i| i.to_string()).collect::<Vec<_>>().join(",")
    );
    let text_b = format!(
        "[{}]",
        perm.iter()
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(",")
    );
    let (a, b) = (doc(&text_a), doc(&text_b));
    let job = diff(&a, &b, DiffOptions::default());
    assert_eq!(job.stats().patience_fallbacks, 1);
    let c = job.counts();
    assert_eq!(
        c.get(OpKind::Add) + c.get(OpKind::Remove) + c.get(OpKind::Change),
        0
    );
    // Every item is paired; the ones off the longest increasing run move.
    let pos_in_a: Vec<u32> = perm.clone();
    assert_eq!(
        c.get(OpKind::Move) as usize,
        n as usize - lis_len(&pos_in_a)
    );
    for op in job.ops() {
        let (from, to) = (op.from.unwrap(), op.to.unwrap());
        assert_eq!(perm[to as usize], from);
    }
    // The same array with a few replaced values: still valid, with changes.
    let mut edited = perm.clone();
    for k in (0..n as usize).step_by(1000) {
        edited[k] = 1_000_000 + k as u32;
    }
    let text_c = format!(
        "[{}]",
        edited
            .iter()
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(",")
    );
    let c_doc = doc(&text_c);
    let job = diff(&a, &c_doc, DiffOptions::default());
    assert_eq!(job.stats().patience_fallbacks, 1);
    let cc = job.counts();
    assert_eq!(cc.get(OpKind::Add), cc.get(OpKind::Remove));
    assert_eq!(cc.get(OpKind::Change) + cc.get(OpKind::Add), 12);
}

/// A permutation of `0..n` with every 20th value turned into a string:
/// patience matching leaves the edited items to hash moves and zip pairing.
fn permuted_with_kind_changes(n: u32) -> (String, String) {
    let mut rng = Rng::new(7);
    let mut perm: Vec<u32> = (0..n).collect();
    for i in (1..perm.len()).rev() {
        perm.swap(i, rng.below(i as u64 + 1) as usize);
    }
    let a = (0..n).map(|i| i.to_string()).collect::<Vec<_>>().join(",");
    let b = perm
        .iter()
        .enumerate()
        .map(|(k, i)| {
            if k % 20 == 0 {
                format!("\"s{i}\"")
            } else {
                i.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(",");
    (format!("[{a}]"), format!("[{b}]"))
}

#[test]
fn zipped_items_of_different_kinds_are_replaced_never_moved() {
    let (text_a, text_b) = permuted_with_kind_changes(12_000);
    let (a, b) = (doc(&text_a), doc(&text_b));
    let job = diff(&a, &b, DiffOptions::default());
    assert_eq!(job.stats().patience_fallbacks, 1);
    assert!(job.counts().get(OpKind::Replace) > 0);
    let ops: Vec<serde_json::Value> =
        serde_json::from_str(&job.ops_json(&a, &b, 0, usize::MAX)).unwrap();
    for op in &ops {
        if op["kind"] == "move" {
            assert_eq!(op["kindA"], op["kindB"], "{op}");
        }
    }
    for w in ops.windows(2) {
        let same_node = w[0]["a"]["node"] == w[1]["a"]["node"];
        assert!(!(w[0]["kind"] == "move" && w[1]["kind"] == "replace" && same_node));
    }
}

#[test]
fn myers_matching_spreads_over_steps() {
    // The 2×10⁷-step Myers budget is 312,500 units: at 50,000 units per
    // call the array takes at least 6 calls, and the result is unchanged.
    let (text_a, text_b) = permuted_with_kind_changes(12_000);
    let (a, b) = (doc(&text_a), doc(&text_b));
    let mut job = DiffJob::new(DiffOptions::default());
    job.begin(&a, &b);
    let mut calls = 1;
    while job.step(&a, &b, 50_000) == Status::Running {
        calls += 1;
    }
    assert!(calls >= 6, "{calls} calls");
    let whole = diff(&a, &b, DiffOptions::default());
    assert_eq!(job.ops(), whole.ops());
}

#[test]
fn previews_truncate_by_characters() {
    let long: String = "é😀".repeat(150);
    let a = doc(&format!("[\"{long}\"]"));
    let b = doc("[1]");
    let job = diff(&a, &b, DiffOptions::default());
    let ops: serde_json::Value =
        serde_json::from_str(&job.ops_json(&a, &b, 0, usize::MAX)).unwrap();
    let preview = ops[0]["preview"]["a"].as_str().unwrap();
    let expected: String = format!("\"{long}").chars().take(200).collect::<String>() + "…";
    assert_eq!(preview, expected);
    assert_eq!(preview.chars().count(), 201);
}

#[test]
fn small_arrays_use_myers() {
    let a = doc("[1,2,3,4,5,6,7,8]");
    let b = doc("[8,1,2,4,5,9,6,7]");
    let job = diff(&a, &b, DiffOptions::default());
    assert_eq!(job.stats().patience_fallbacks, 0);
}

// ----- tolerance -------------------------------------------------------------------------

fn tol(t: Tolerance) -> DiffOptions {
    DiffOptions {
        number_tolerance: Some(t),
        ..DiffOptions::default()
    }
}

#[test]
fn tolerance_abs_and_rel() {
    let a = doc("[1, 100, 1e-12, -5]");
    let b = doc("[1.0000000001, 101, 2e-12, 5]");
    let job = diff(&a, &b, tol(Tolerance::Abs(1e-9)));
    // 100→101 and -5→5 differ; the small ones are within 1e-9.
    assert_eq!(job.counts().get(OpKind::Change), 2);
    let job = diff(&a, &b, tol(Tolerance::Rel(0.02)));
    // Rel: 1e-12 vs 2e-12 differs by 50 %; -5 vs 5 by 200 %.
    assert_eq!(job.counts().get(OpKind::Change), 2);
    let job = diff(&a, &b, DiffOptions::default());
    assert_eq!(job.counts().get(OpKind::Change), 4);
}

#[test]
fn tolerance_never_affects_matching() {
    // 1 and 1.0000001 are within tolerance once paired, but are not equal
    // for matching: the array diff still pairs by hash.
    let a = doc("[1, 2, 3]");
    let b = doc("[2, 3, 1.0000001]");
    let job = diff(&a, &b, tol(Tolerance::Abs(0.001)));
    let c = job.counts();
    assert_eq!((c.get(OpKind::Remove), c.get(OpKind::Add)), (1, 1));
}

#[test]
fn equivalent_under_tolerance() {
    let a = doc(r#"{"a": 1, "b": [2.5]}"#);
    let b = doc(r#"{"b": [2.5000001], "a": 1.0000001}"#);
    let job = diff(&a, &b, tol(Tolerance::Abs(1e-3)));
    let s = job.summary();
    assert!(s.equivalent && !s.identical);
    assert!(job.summary_json().contains("\"equivalent\":true"));
}

#[test]
fn out_of_range_numbers_compare_exactly_with_w005_once() {
    let a = doc("[1e400, 2e400, 1]");
    let b = doc("[3e400, 4e400, 1.0000001]");
    let job = diff(&a, &b, tol(Tolerance::Abs(0.1)));
    assert_eq!(job.counts().get(OpKind::Change), 2);
    assert_eq!(job.warnings().len(), 1);
    assert_eq!(job.warnings()[0].diagnostic.code, Code::W005);
    assert_eq!(job.warnings()[0].diagnostic.offset, 1);
    assert!(job.summary_json().contains("\"W005\""));
}

// ----- limits -----------------------------------------------------------------------------

#[test]
fn ui_receives_at_most_the_op_limit() {
    let n = UI_OP_LIMIT + 5;
    let mut ta = String::from("{");
    let mut tb = String::from("{");
    for i in 0..n {
        let sep = if i == 0 { "" } else { "," };
        ta.push_str(&format!("{sep}\"k{i}\":{i}"));
        tb.push_str(&format!("{sep}\"k{i}\":{}", i + 1));
    }
    ta.push('}');
    tb.push('}');
    let (a, b) = (doc(&ta), doc(&tb));
    let job = diff(&a, &b, DiffOptions::default());
    assert_eq!(job.ops().len(), n);
    let s = job.summary();
    assert!(s.truncated);
    assert_eq!(s.counts.get(OpKind::Change), n as u64);
    assert_eq!(job.ops_json(&a, &b, UI_OP_LIMIT, 10), "[]");
    let last: serde_json::Value =
        serde_json::from_str(&job.ops_json(&a, &b, UI_OP_LIMIT - 1, 10)).unwrap();
    assert_eq!(last.as_array().unwrap().len(), 1);
    assert_eq!(last[0]["i"], UI_OP_LIMIT - 1);
}

#[test]
fn root_rules() {
    assert_eq!(counts(&doc("1"), &doc("1.0")), [0; 5]);
    assert_eq!(counts(&doc("1"), &doc("\"1\"")), [0, 0, 0, 1, 0]);
    assert_eq!(counts(&doc("null"), &doc("false")), [0, 0, 0, 1, 0]);
    assert_eq!(counts(&doc("[]"), &doc("{}")), [0, 0, 0, 1, 0]);
    assert_eq!(counts(&doc("\"a\""), &doc("\"b\"")), [0, 0, 1, 0, 0]);
}

#[test]
fn whole_subtree_ops_are_single() {
    let a = doc(r#"{"keep": 1}"#);
    let b = doc(r#"{"keep": 1, "big": {"x": [1, 2, {"y": [3, 4]}]}}"#);
    let job = diff(&a, &b, DiffOptions::default());
    assert_eq!(job.ops().len(), 1);
    let ops: serde_json::Value = serde_json::from_str(&job.ops_json(&a, &b, 0, 10)).unwrap();
    assert_eq!(ops[0]["size"]["b"], 8);
    assert_eq!(ops[0]["kind"], "add");
}

// ----- key rules ----------------------------------------------------------------------------

fn keyed(path: &str, tolerance: &str) -> DiffOptions {
    DiffOptions::parse(&format!(
        r#"{{"arrayKeys":[{{"path":"{path}","key":{{"type":"field","fields":["id"]}}}}]{tolerance}}}"#
    ))
    .unwrap()
}

#[test]
fn tolerance_never_applies_to_identity() {
    let a = doc(r#"[{"id":1,"v":1}]"#);
    let b = doc(r#"[{"id":1.0000001,"v":1.0000001}]"#);
    let tol = r#","numberTolerance":{"mode":"abs","epsilon":0.001}"#;
    let c = diff(&a, &b, keyed("$", tol)).counts();
    assert_eq!((c.get(OpKind::Remove), c.get(OpKind::Add)), (1, 1));
    // Same identity: the values compare under tolerance once paired.
    let b = doc(r#"[{"id":1.0,"v":1.0000001}]"#);
    let job = diff(&a, &b, keyed("$", tol));
    assert!(job.ops().is_empty() && job.summary().equivalent);
}

#[test]
fn keyed_arrays_are_budget_independent() {
    // Keyed records interleaved with many unkeyed scalars, so the unkeyed
    // leftovers go through resumable Myers matching.
    let mut rng = Rng::new(5);
    let item = |k: u32, edit: bool| {
        if k.is_multiple_of(3) {
            format!(r#"{{"id":{},"v":{}}}"#, k / 3, u32::from(edit))
        } else {
            k.to_string()
        }
    };
    let n = 3000u32;
    let mut order: Vec<u32> = (0..n).collect();
    for _ in 0..200 {
        let (x, y) = (rng.below(n as u64) as usize, rng.below(n as u64) as usize);
        order.swap(x, y);
    }
    let text_a: Vec<String> = (0..n).map(|k| item(k, false)).collect();
    let text_b: Vec<String> = order
        .iter()
        .map(|&k| item(k, k.is_multiple_of(17)))
        .collect();
    let a = doc(&format!("{{\"x\":[{}]}}", text_a.join(",")));
    let b = doc(&format!("{{\"x\":[{}]}}", text_b[50..].join(",")));
    let run = |budget: u32| {
        let mut job = DiffJob::new(keyed("$.x", ""));
        job.begin(&a, &b);
        while job.step(&a, &b, budget) == Status::Running {}
        (job.ops_json(&a, &b, 0, usize::MAX), stable_summary(&job))
    };
    let reference = run(50_000);
    assert!(reference.0.contains("[id="));
    for budget in [1, 13, 4096] {
        assert_eq!(run(budget), reference, "budget {budget}");
    }
}

#[test]
fn huge_arrays_collected_across_steps_are_budget_independent() {
    // More items than one step collects inline, nested so the array is
    // reached mid-walk, with edits, moves, inserts and removals; default
    // and keyed strategies.
    let mut rng = Rng::new(11);
    let n = 12_000u32;
    let item = |k: u32, v: u32| format!(r#"{{"id":{k},"v":[{v},{{"w":{k}}}]}}"#);
    let mut order: Vec<u32> = (0..n).collect();
    for _ in 0..300 {
        let (x, y) = (rng.below(n as u64) as usize, rng.below(n as u64) as usize);
        order.swap(x, y);
    }
    let text_a: Vec<String> = (0..n).map(|k| item(k, 0)).collect();
    let mut text_b: Vec<String> = order
        .iter()
        .map(|&k| item(k, u32::from(k.is_multiple_of(29))))
        .collect();
    text_b.drain(100..400);
    text_b.insert(5000, "\"new\"".to_string());
    let a = doc(&format!(
        r#"{{"m":1,"x":{{"y":[{}]}},"z":[1]}}"#,
        text_a.join(",")
    ));
    let b = doc(&format!(
        r#"{{"m":2,"x":{{"y":[{}]}},"z":[2]}}"#,
        text_b.join(",")
    ));
    for options in [DiffOptions::default(), keyed("$.x.y", "")] {
        let run = |budget: u32| {
            let mut job = DiffJob::new(options.clone());
            job.begin(&a, &b);
            while job.step(&a, &b, budget) == Status::Running {}
            (job.ops_json(&a, &b, 0, usize::MAX), stable_summary(&job))
        };
        let reference = run(u32::MAX);
        assert!(reference.0.contains("\"move\""));
        for budget in [1, 777, 4096, 50_000] {
            assert_eq!(run(budget), reference, "budget {budget}");
        }
    }
}

#[test]
fn duplicate_identities_warn_with_cap() {
    // 102 duplicated identities on A: 100 W004s, then one W000.
    let items: Vec<String> = (0..102)
        .flat_map(|k| [format!(r#"{{"id":{k}}}"#), format!(r#"{{"id":{k},"d":1}}"#)])
        .collect();
    let a = doc(&format!("[{}]", items.join(",")));
    let b = doc("[]");
    let job = diff(&a, &b, keyed("$", ""));
    let w = job.warnings();
    assert_eq!(w.len(), 101);
    assert!(w[..100].iter().all(|w| w.diagnostic.code == Code::W004));
    assert_eq!(w[100].diagnostic.code, Code::W000);
    assert_eq!(
        w[0].diagnostic.message,
        "Duplicate array key '[id=0]' at positions 0, 1; the later items are matched by content"
    );
    assert_eq!(w[0].diagnostic.offset, 10);
    assert_eq!(w[0].diagnostic.related.unwrap().offset, 1);
    assert_eq!(job.counts().get(OpKind::Remove), 204);
}

#[test]
fn w004_lists_at_most_ten_positions() {
    let items = [r#"{"id":"x"}"#; 12].join(",");
    let a = doc(&format!("[{items},1]"));
    let b = doc("[1]");
    let job = diff(&a, &b, keyed("$", ""));
    assert_eq!(
        job.warnings()[0].diagnostic.message,
        "Duplicate array key '[id=\"x\"]' at positions 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, …; the later items are matched by content"
    );
    assert!(job.summary_json().contains("\"related\":{\"offset\":1,"));
}

#[test]
fn rules_compile_once_and_survive_restarts() {
    let a = doc(r#"[{"id":1},{"id":2}]"#);
    let b = doc(r#"[{"id":2},{"id":1,"x":0}]"#);
    let mut job = DiffJob::new(keyed("$", ""));
    for _ in 0..2 {
        job.begin(&a, &b);
        job.run(&a, &b);
        let ops = job.ops_json(&a, &b, 0, usize::MAX);
        assert!(ops.contains("$[id=1].x"), "{ops}");
    }
}
