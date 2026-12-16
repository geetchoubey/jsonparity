//! JSON Patch export tests (SPEC §13, §21): `apply(A, patch(A, B)) ≡ B`
//! under §9 using a small RFC 6902 applier, with and without key rules, over
//! the corpus pairs, under tolerance, for patience-matched large arrays, and
//! chunked output equal to single-shot output.

mod common;

use common::edits::{any_value, keyed_options, reshape};
use common::model::{self, Rng};
use common::rfc6902::apply;
use jsonparity_core::{DiffOptions, DocStatus, Document, PatchJob, Tolerance, diff, patch};
use proptest::prelude::*;
use std::path::PathBuf;

// ----- helpers ----------------------------------------------------------------------

fn doc(text: &str) -> Document {
    let d = Document::parse(text.as_bytes());
    assert_eq!(d.status, DocStatus::Ready, "{text:?}: {:?}", d.diagnostics);
    d
}

/// The patch of `a` → `b`, checked to be identical when produced in small
/// chunks of `chunk` bytes, each valid UTF-8 and at most `max(chunk, 4)`.
fn patch_text(ta: &str, tb: &str, options: DiffOptions, chunk: u32) -> String {
    let (a, b) = (doc(ta), doc(tb));
    let job = diff(&a, &b, options);
    let whole = patch(&job, &a, &b);
    let mut pj = PatchJob::new();
    pj.begin(&job, &a, &b);
    let mut pieces = String::new();
    loop {
        let piece = pj.step(&job, &a, &b, chunk);
        if piece.is_empty() {
            break;
        }
        assert!(
            piece.len() <= (chunk as usize).max(4),
            "{} > {chunk}",
            piece.len()
        );
        pieces.push_str(&piece);
    }
    assert!(pj.is_done());
    assert_eq!(pieces, whole, "chunked output differs");
    whole
}

/// `apply(A, patch(A, B))` parsed by the engine has B's root hash (≡ under
/// SPEC §9, since hash equality is semantic equality).
fn round_trip(ta: &str, tb: &str, options: DiffOptions, chunk: u32) -> Result<(), String> {
    let p = patch_text(ta, tb, options, chunk);
    let patched = apply(ta, &p).map_err(|e| format!("{e}\npatch: {p}"))?;
    let text = serde_json::to_string(&patched).unwrap();
    if doc(&text).root_hash() != doc(tb).root_hash() {
        return Err(format!("A: {ta}\nB: {tb}\npatch: {p}\nresult: {text}"));
    }
    Ok(())
}

// ----- properties ---------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig { cases: 1000, ..ProptestConfig::default() })]

    #[test]
    fn patch_round_trips(
        v in any_value(),
        seed in any::<u64>(),
        edits in 0u64..6,
        sel in any::<u8>(),
        chunk in 1u32..64,
    ) {
        let mut w = v.clone();
        for k in 0..edits {
            w = reshape(&w, seed.wrapping_mul(17).wrapping_add(k));
        }
        let ta = model::render_to_string(&v, seed);
        let tb = model::render_to_string(&w, seed ^ 3);
        let r = round_trip(&ta, &tb, keyed_options(sel), chunk);
        prop_assert!(r.is_ok(), "{}", r.unwrap_err());
    }

    #[test]
    fn patch_round_trips_between_unrelated_values(
        v in any_value(),
        w in any_value(),
        seed in any::<u64>(),
        sel in any::<u8>(),
    ) {
        let ta = model::render_to_string(&v, seed);
        let tb = model::render_to_string(&w, seed ^ 5);
        let r = round_trip(&ta, &tb, keyed_options(sel), 7);
        prop_assert!(r.is_ok(), "{}", r.unwrap_err());
    }
}

// ----- examples -------------------------------------------------------------------------

#[test]
fn exact_output_for_a_small_case() {
    let p = patch_text(
        r#"{"a":1,"b":[1,2,3],"c":{"x":true},"d":null}"#,
        r#"{"b":[3,1,"n",2],"a":2,"c":{"x":false},"e/~":"new"}"#,
        DiffOptions::default(),
        3,
    );
    let expected = concat!(
        "[\n",
        r#"{"op":"replace","path":"/a","value":2},"#,
        "\n",
        r#"{"op":"move","from":"/b/2","path":"/b/0"},"#,
        "\n",
        r#"{"op":"add","path":"/b/2","value":"n"},"#,
        "\n",
        r#"{"op":"replace","path":"/c/x","value":false},"#,
        "\n",
        r#"{"op":"remove","path":"/d"},"#,
        "\n",
        r#"{"op":"add","path":"/e~1~0","value":"new"}"#,
        "\n]"
    );
    assert_eq!(p, expected);
}

#[test]
fn identical_and_root_cases() {
    let none = DiffOptions::default;
    assert_eq!(patch_text("[1, 2]", "[1,2.0]", none(), 1), "[]");
    assert_eq!(
        patch_text("[1]", "{\"a\": [1]}", none(), 5),
        "[\n{\"op\":\"replace\",\"path\":\"\",\"value\":{\"a\": [1]}}\n]"
    );
    assert_eq!(
        patch_text("\"x\"", "\"y\"", none(), 100),
        "[\n{\"op\":\"replace\",\"path\":\"\",\"value\":\"y\"}\n]"
    );
    round_trip("1", "true", none(), 2).unwrap();
}

#[test]
fn array_simulation_orders_removes_nested_moves_adds() {
    // Removes descending, nested changes at current positions, moves to B
    // order, adds ascending.
    let a = r#"[{"k":0},1,{"k":2,"v":0},3,4,{"k":5}]"#;
    let b = r#"[4,{"k":2,"v":1},"x",{"k":5},1,"y"]"#;
    round_trip(a, b, DiffOptions::default(), 4).unwrap();
    let keyed = keyed_options(1);
    let a = r#"[{"a":1,"v":0},{"a":2},{"a":3,"v":[1]},7,{"a":0}]"#;
    let b = r#"[{"a":3,"v":[2]},8,{"a":1,"v":0},{"a":4},7]"#;
    round_trip(a, b, keyed, 9).unwrap();
}

#[test]
fn values_are_raw_text_from_b_and_shadowed_keys_take_the_last_value() {
    let p = patch_text(
        r#"{"a": 1}"#,
        r#"{"a": 1, "b": {"x": 1, "x": 2,  "big": 1E400}}"#,
        DiffOptions::default(),
        64,
    );
    assert!(
        p.contains(r#""value":{"x": 1, "x": 2,  "big": 1E400}"#),
        "{p}"
    );
    let patched = apply(r#"{"a": 1}"#, &p).unwrap();
    assert_eq!(patched["b"]["x"], serde_json::json!(2));
}

#[test]
fn chunks_never_split_characters() {
    let b = format!("[\"{}\"]", "é😀€".repeat(50));
    for chunk in 1..12 {
        round_trip("[1]", &b, DiffOptions::default(), chunk).unwrap();
    }
}

#[test]
fn tolerance_leaves_out_equivalent_numbers() {
    let options = || DiffOptions {
        number_tolerance: Some(Tolerance::Abs(1e-6)),
        ..DiffOptions::default()
    };
    let ta = r#"{"a": 1, "b": [2.5, 3, 4], "c": 1e400}"#;
    let tb = r#"{"a": 1.0000001, "b": [2.5000001, 3.5, 4], "c": 2e400}"#;
    let p = patch_text(ta, tb, options(), 6);
    assert!(!p.contains("\"/a\"") && !p.contains("\"/b/0\""), "{p}");
    let patched = serde_json::to_string(&apply(ta, &p).unwrap()).unwrap();
    let (pa, b) = (doc(&patched), doc(tb));
    let job = diff(&pa, &b, options());
    assert!(job.ops().is_empty(), "{patched}");
    assert!(pa.root_hash() != b.root_hash());
}

// ----- large arrays ---------------------------------------------------------------------

fn shuffled(n: u32, seed: u64) -> Vec<u32> {
    let mut rng = Rng::new(seed);
    let mut perm: Vec<u32> = (0..n).collect();
    for i in (1..perm.len()).rev() {
        perm.swap(i, rng.below(i as u64 + 1) as usize);
    }
    perm
}

fn join(items: impl Iterator<Item = String>) -> String {
    format!("[{}]", items.collect::<Vec<_>>().join(","))
}

#[test]
fn patience_fallback_round_trips() {
    let n = 12_000;
    let perm = shuffled(n, 99);
    let ta = join((0..n).map(|i| i.to_string()));
    let tb = join(perm.iter().enumerate().map(|(k, &i)| match k % 500 {
        0 => format!("\"s{i}\""),
        1 => format!("{{\"o\":{i}}}"),
        2 => (i + 1_000_000).to_string(),
        _ => i.to_string(),
    }));
    let (a, b) = (doc(&ta), doc(&tb));
    assert_eq!(
        diff(&a, &b, DiffOptions::default())
            .stats()
            .patience_fallbacks,
        1
    );
    round_trip(&ta, &tb, DiffOptions::default(), 1 << 16).unwrap();
}

#[test]
fn hundred_thousand_item_array_round_trips_quickly() {
    // Records keyed by id (and the same array without a key rule): local
    // moves, inserts, removes and edits spread over 100k items.
    let n = 100_000u32;
    let mut rng = Rng::new(3);
    let mut order: Vec<u32> = (0..n).collect();
    for _ in 0..2000 {
        let (x, y) = (
            rng.below(u64::from(n)) as usize,
            rng.below(u64::from(n)) as usize,
        );
        order.swap(x, y);
    }
    let item = |i: u32, edited: bool| format!(r#"{{"id":{i},"v":{}}}"#, u32::from(edited));
    let ta = join((0..n).map(|i| item(i, false)));
    let tb = join(
        order
            .iter()
            .filter(|&&i| i % 97 != 5)
            .map(|&i| item(i, i % 89 == 1))
            .chain((0..500).map(|k| item(n + k, false))),
    );
    let keyed = DiffOptions::parse(
        r#"{"arrayKeys":[{"path":"$","key":{"type":"field","fields":["id"]}}]}"#,
    )
    .unwrap();
    let start = std::time::Instant::now();
    round_trip(&ta, &tb, keyed, 1 << 16).unwrap();
    round_trip(&ta, &tb, DiffOptions::default(), 1 << 16).unwrap();
    // Generous: the simulation is O(n log n); a quadratic one would take
    // minutes here in debug builds.
    assert!(start.elapsed().as_secs() < 120, "{:?}", start.elapsed());
}

// ----- corpus -----------------------------------------------------------------------------

#[test]
fn corpus_pairs_round_trip() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/pairs");
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    for d in dirs {
        let ta = std::fs::read_to_string(d.join("a.json")).unwrap();
        let tb = std::fs::read_to_string(d.join("b.json")).unwrap();
        let options = std::fs::read_to_string(d.join("options.json"))
            .map(|t| DiffOptions::parse(&t).unwrap())
            .unwrap_or_default();
        let name = d.file_name().unwrap().to_string_lossy().into_owned();
        if options.number_tolerance.is_none() {
            round_trip(&ta, &tb, options, 13).unwrap_or_else(|e| panic!("{name}: {e}"));
            continue;
        }
        let p = patch_text(&ta, &tb, options.clone(), 13);
        let patched = serde_json::to_string(&apply(&ta, &p).unwrap()).unwrap();
        let job = diff(&doc(&patched), &doc(&tb), options);
        assert!(job.ops().is_empty(), "{name}: {patched}");
    }
}
