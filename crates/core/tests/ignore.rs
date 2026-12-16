//! Ignore rules (SPEC §8.5, §21): hashes equal semantics after stripping
//! ignored members, history independence, resumability, the incremental
//! NFA against the DP matcher, no op inside an ignored member, the patch
//! round trip modulo ignored members, and order independence in a session.

mod common;

use std::borrow::Cow;

use common::model::{self, V};
use common::oracle::oracle_equal;
use common::rfc6902;
use jsonparity_core::ignore::{self, IgnoreSet, RehashJob};
use jsonparity_core::path::{ConcreteStep, PathArena, PathPattern};
use jsonparity_core::{DiffOptions, Doc, DocStatus, Document, Kind, Session, Status, diff, patch};
use proptest::prelude::*;
use serde_json::Value;

// ----- generators ---------------------------------------------------------------------

/// Key steps over the generator's key alphabet (single characters, the
/// empty key) and wildcards.
fn key_step() -> impl Strategy<Value = String> {
    let name = prop::sample::select(vec![r#""a""#, r#""b""#, r#""A""#, r#""""#, r#""\\""#]);
    (
        any::<bool>(),
        prop_oneof![1 => Just(None), 3 => name.prop_map(Some)],
    )
        .prop_map(|(descendant, name)| {
            let dots = if descendant { ".." } else { "" };
            match name {
                None if descendant => "..*".to_string(),
                None => ".*".to_string(),
                Some(n) => format!("{dots}[{n}]"),
            }
        })
}

fn any_step() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => key_step(),
        1 => prop::sample::select(vec!["[*]", "..[*]", "[0]", "[1]"]).prop_map(String::from),
    ]
}

/// An ignore pattern: up to 2 steps of any kind, then a key step.
fn pattern() -> impl Strategy<Value = String> {
    (prop::collection::vec(any_step(), 0..3), key_step())
        .prop_map(|(steps, last)| format!("${}{last}", steps.concat()))
}

fn patterns() -> impl Strategy<Value = Vec<String>> {
    prop::collection::vec(pattern(), 0..4)
}

/// Values with objects keyed from the pattern alphabet at several depths,
/// so patterns match often.
fn value() -> impl Strategy<Value = V> {
    let k = |c: char| vec![c as u32];
    (
        model::value(false),
        model::value(false),
        model::value(false),
    )
        .prop_map(move |(x, y, z)| {
            let inner = V::Obj(vec![(k('a'), z), (k('b'), x.clone())]);
            V::Obj(vec![
                (k('a'), x),
                (k('b'), V::Arr(vec![y.clone(), inner])),
                (k('A'), V::Obj(vec![(k('a'), y)])),
            ])
        })
}

fn compile(srcs: &[String]) -> Vec<PathPattern> {
    srcs.iter()
        .map(|s| PathPattern::parse(s.as_bytes()).unwrap())
        .collect()
}

fn options(srcs: &[String]) -> DiffOptions {
    DiffOptions::parse(&serde_json::json!({ "ignore": srcs }).to_string()).unwrap()
}

// ----- helpers ------------------------------------------------------------------------

fn doc(text: &str) -> Document {
    let d = Document::parse(text.as_bytes());
    assert_eq!(d.status, DocStatus::Ready, "{text:?}");
    d
}

fn doc_under(text: &str, rules: &[PathPattern]) -> Document {
    let mut d = doc(text);
    ignore::apply(&mut d, rules);
    d
}

fn matches_any(rules: &[PathPattern], path: &[ConcreteStep<'_>]) -> bool {
    rules.iter().any(|p| p.matches(path))
}

/// `v` without the members whose own path matches a rule (topmost ones).
fn strip(v: &Value, rules: &[PathPattern], path: &mut Vec<ConcreteStep<'static>>) -> Value {
    match v {
        Value::Array(items) => Value::Array(
            items
                .iter()
                .enumerate()
                .map(|(i, item)| {
                    path.push(ConcreteStep::Index(i as u32));
                    let out = strip(item, rules, path);
                    path.pop();
                    out
                })
                .collect(),
        ),
        Value::Object(members) => {
            let mut out = serde_json::Map::new();
            for (k, item) in members {
                path.push(ConcreteStep::Key(Cow::Owned(k.as_bytes().to_vec())));
                if !matches_any(rules, path) {
                    out.insert(k.clone(), strip(item, rules, path));
                }
                path.pop();
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

fn stripped(text: &str, rules: &[PathPattern]) -> Value {
    let v: Value = serde_json::from_str(text).unwrap();
    strip(&v, rules, &mut Vec::new())
}

/// `v` with every ignored member's value replaced (only ignored parts change).
fn mutate_ignored(
    v: &Value,
    rules: &[PathPattern],
    path: &mut Vec<ConcreteStep<'static>>,
) -> Value {
    match v {
        Value::Array(items) => Value::Array(
            items
                .iter()
                .enumerate()
                .map(|(i, item)| {
                    path.push(ConcreteStep::Index(i as u32));
                    let out = mutate_ignored(item, rules, path);
                    path.pop();
                    out
                })
                .collect(),
        ),
        Value::Object(members) => {
            let mut out = serde_json::Map::new();
            for (k, item) in members {
                path.push(ConcreteStep::Key(Cow::Owned(k.as_bytes().to_vec())));
                let value = if matches_any(rules, path) {
                    serde_json::json!(["changed", item])
                } else {
                    mutate_ignored(item, rules, path)
                };
                out.insert(k.clone(), value);
                path.pop();
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

/// The topmost non-shadowed members of a raw tape whose own path matches.
fn dp_ignored(d: &Document, rules: &[PathPattern]) -> Vec<u32> {
    let mut out = Vec::new();
    let mut stack: Vec<(usize, Vec<ConcreteStep<'_>>)> = vec![(0, Vec::new())];
    while let Some((node, path)) = stack.pop() {
        let is_obj = d.nodes[node].kind == Kind::Object;
        for (pos, c) in d.children(node).enumerate() {
            if d.nodes[c].is_shadowed() {
                continue;
            }
            let mut p = path.clone();
            if is_obj {
                p.push(ConcreteStep::Key(d.key_decoded(d.nodes[c].key)));
                if matches_any(rules, &p) {
                    out.push(c as u32);
                    continue;
                }
            } else {
                p.push(ConcreteStep::Index(pos as u32));
            }
            stack.push((c, p));
        }
    }
    out.sort_unstable();
    out
}

fn texts(v: &V, w: &V, seed: u64) -> (String, String) {
    (
        model::render_to_string(v, seed),
        model::render_to_string(w, seed ^ 7),
    )
}

/// Every prefix of an op side's concrete path, checked against the rules.
fn inside_ignored(rules: &[PathPattern], arena: &PathArena, path: u32, d: &Document) -> bool {
    let steps = arena.concrete(path, d);
    (1..=steps.len()).any(|k| matches_any(rules, &steps[..k]))
}

// ----- properties ---------------------------------------------------------------------

proptest! {
    #[test]
    fn hash_equality_matches_semantics_under_ignore(
        v in value(),
        m in any::<u64>(),
        mutate in any::<bool>(),
        seed in any::<u64>(),
        rules in patterns(),
    ) {
        let w = if mutate { model::mutate(&v, m) } else { v.clone() };
        let (ta, tb) = texts(&v, &w, seed);
        let rules = compile(&rules);
        let same_hash = doc_under(&ta, &rules).root_hash() == doc_under(&tb, &rules).root_hash();
        let same_value = oracle_equal(&stripped(&ta, &rules), &stripped(&tb, &rules));
        prop_assert_eq!(same_hash, same_value, "a = {:?}\nb = {:?}", ta, tb);
    }

    #[test]
    fn rehash_is_history_independent(
        v in value(),
        seed in any::<u64>(),
        r1 in patterns(),
        r2 in patterns(),
    ) {
        let text = model::render_to_string(&v, seed);
        let (r1, r2) = (compile(&r1), compile(&r2));
        let mut twice = doc_under(&text, &r1);
        ignore::apply(&mut twice, &r2);
        let direct = doc_under(&text, &r2);
        prop_assert_eq!(&twice.nodes, &direct.nodes);
        prop_assert_eq!(twice.ignored_nodes(), direct.ignored_nodes());
        ignore::apply(&mut twice, &[]);
        prop_assert_eq!(&twice.nodes, &doc(&text).nodes);
    }

    #[test]
    fn rehash_is_resumable(
        v in value(),
        seed in any::<u64>(),
        r1 in patterns(),
        r2 in patterns(),
        budgets in prop::collection::vec(1u32..20, 1..8),
    ) {
        let text = model::render_to_string(&v, seed);
        let (r1, r2) = (compile(&r1), compile(&r2));
        let one_shot = doc_under(&text, &r2);
        let mut d = doc_under(&text, &r1);
        let set = IgnoreSet::new(&r2);
        let mut job = RehashJob::new(42);
        let mut k = 0;
        while job.step(&mut d, &set, budgets[k % budgets.len()]) == Status::Running {
            k += 1;
        }
        prop_assert_eq!(&d.nodes, &one_shot.nodes);
    }

    #[test]
    fn nfa_matches_the_dp(
        v in value(),
        seed in any::<u64>(),
        rules in patterns(),
    ) {
        let text = model::render_to_string(&v, seed);
        let rules = compile(&rules);
        let d = doc_under(&text, &rules);
        prop_assert_eq!(d.ignored_nodes(), &dp_ignored(&doc(&text), &rules)[..]);
    }

    #[test]
    fn diffs_skip_ignored_members(
        v in value(),
        m in any::<u64>(),
        seed in any::<u64>(),
        rules in patterns(),
    ) {
        let w = model::mutate(&v, m);
        let (ta, tb) = texts(&v, &w, seed);
        let compiled = compile(&rules);
        let (a, b) = (doc_under(&ta, &compiled), doc_under(&tb, &compiled));
        let job = diff(&a, &b, options(&rules));
        for op in job.ops() {
            if let Some(s) = op.a {
                prop_assert!(!inside_ignored(&compiled, job.paths_a(), s.path, &a));
            }
            if let Some(s) = op.b {
                prop_assert!(!inside_ignored(&compiled, job.paths_b(), s.path, &b));
            }
        }
        // Patch round trip modulo ignored members.
        let p = patch(&job, &a, &b);
        let patched = rfc6902::apply(&ta, &p).map_err(|e| TestCaseError::fail(format!("{e}: {p}")))?;
        let text = serde_json::to_string(&patched).unwrap();
        prop_assert!(
            oracle_equal(&stripped(&text, &compiled), &stripped(&tb, &compiled)),
            "A: {}\nB: {}\npatch: {}\nresult: {}", ta, tb, p, text
        );
    }

    #[test]
    fn changes_only_in_ignored_members_are_identical(
        v in value(),
        seed in any::<u64>(),
        rules in patterns(),
    ) {
        let ta = model::render_to_string(&v, seed);
        let compiled = compile(&rules);
        let raw: Value = serde_json::from_str(&ta).unwrap();
        let tb = serde_json::to_string(&mutate_ignored(&raw, &compiled, &mut Vec::new())).unwrap();
        let (a, b) = (doc_under(&ta, &compiled), doc_under(&tb, &compiled));
        let job = diff(&a, &b, options(&rules));
        prop_assert!(job.summary().identical, "A: {}\nB: {}", ta, tb);
        prop_assert!(job.ops().is_empty());
    }

    #[test]
    fn session_order_does_not_matter(
        v in value(),
        m in any::<u64>(),
        seed in any::<u64>(),
        rules in patterns(),
    ) {
        let w = model::mutate(&v, m);
        let (ta, tb) = texts(&v, &w, seed);
        let opts = serde_json::json!({ "ignore": rules }).to_string();
        let run = |before: bool| {
            let mut s = Session::new();
            if before {
                assert_eq!(s.set_options(&opts), "");
            }
            load(&mut s, Doc::A, &ta);
            load(&mut s, Doc::B, &tb);
            if !before {
                assert_eq!(s.set_options(&opts), "");
            }
            rehash_all(&mut s, 5);
            assert!(!s.rehash_pending());
            s.diff_begin();
            while s.diff_step(1 << 16) == Status::Running {}
            let mut summary: Value = serde_json::from_str(&s.summary()).unwrap();
            summary.as_object_mut().unwrap().remove("stats");
            (summary, s.ops(0, usize::MAX), s.roots_equal())
        };
        prop_assert_eq!(run(true), run(false));
    }
}

// ----- examples -------------------------------------------------------------------------

fn load(s: &mut Session, d: Doc, text: &str) {
    s.reset(d, text.len());
    s.feed(d, text.as_bytes());
    s.finish(d);
}

fn rehash_all(s: &mut Session, budget: u32) {
    while s.rehash_step(budget) == Status::Running {}
}

#[test]
fn session_reports_identical_except_ignored() {
    let mut s = Session::new();
    load(&mut s, Doc::A, "{}");
    load(&mut s, Doc::B, r#"{"ts":1}"#);
    assert!(!s.roots_equal());
    assert!(!s.rehash_pending());
    assert_eq!(s.set_options(r#"{"ignore":["$.ts"]}"#), "");
    assert!(s.rehash_pending());
    rehash_all(&mut s, 1);
    assert!(s.roots_equal());
    assert!(!s.roots_equal_raw());
    assert_eq!(s.root_hash(Doc::A), s.root_hash(Doc::B));
}

#[test]
fn session_rehash_restarts_and_diff_begin_finishes_it() {
    let mut s = Session::new();
    load(&mut s, Doc::A, "{}");
    load(&mut s, Doc::B, r#"{"ts":1}"#);
    // A new input during a rehash restarts it safely.
    assert_eq!(s.set_options(r#"{"ignore":["$.x"]}"#), "");
    assert_eq!(s.rehash_step(1), Status::Running);
    load(&mut s, Doc::B, r#"{"ts":2}"#);
    rehash_all(&mut s, 1);
    assert!(!s.roots_equal());
    // diff_begin finishes a pending rehash itself.
    assert_eq!(s.set_options(r#"{"ignore":["$.ts"]}"#), "");
    s.diff_begin();
    while s.diff_step(100) == Status::Running {}
    let summary: Value = serde_json::from_str(&s.summary()).unwrap();
    assert_eq!(summary["identical"], true);
    assert_eq!(summary["ignored"], serde_json::json!({"A": 0, "B": 1}));
}
