//! Diff and patch fuzzing (SPEC §21): no panic, and the patch round trip
//! `apply(A, patch(A, B)) ≡ B` (tolerance off), with key rules on or off,
//! and chunked patch output equal to single-shot output.
//!
//! Input: the first byte selects the options and the mode. In raw mode the
//! rest is split at the first `0xFF` byte into the texts of A and B. In
//! structured mode the bytes drive a small generator for A and a series of
//! edits (inserts, removes, moves, changes) that turn it into B.
#![no_main]

#[path = "../../tests/common/rfc6902.rs"]
mod rfc6902;

use jsonparity_core::{DiffOptions, DocStatus, Document, PatchJob, diff, patch};
use libfuzzer_sys::fuzz_target;

/// Reads choices from the input; `None` once it is used up.
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn next(&mut self) -> Option<u8> {
        let (&b, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(b)
    }

    fn pick<'s>(&mut self, items: &[&'s str]) -> &'s str {
        items[usize::from(self.next().unwrap_or(0)) % items.len()]
    }
}

#[derive(Clone)]
enum J {
    Lit(&'static str),
    Arr(Vec<J>),
    Obj(Vec<(&'static str, J)>),
}

const LITERALS: [&str; 16] = [
    "null", "true", "false", "0", "-0", "1", "1.0", "1e2", "100", "0.5",
    "12345678901234567890123", "\"a\"", "\"\\u0061\"", "\"é\"", "\"a/b\"", "\"\"",
];
const KEYS: [&str; 7] = ["a", "b", "c", "id", "a/b", "~x", "\\u0061"];

fn generate(r: &mut Reader<'_>, depth: u32) -> J {
    let choice = r.next().unwrap_or(0) % 8;
    if depth >= 4 || choice < 4 {
        return J::Lit(r.pick(&LITERALS));
    }
    let len = r.next().unwrap_or(0) % 6;
    if choice < 6 {
        return J::Arr((0..len).map(|_| generate(r, depth + 1)).collect());
    }
    J::Obj((0..len).map(|_| (r.pick(&KEYS), generate(r, depth + 1))).collect())
}

/// Applies edits read from `r` to `j` and (some of) its descendants.
fn mutate(j: &mut J, r: &mut Reader<'_>, depth: u32) {
    let Some(choice) = r.next() else {
        return;
    };
    match j {
        _ if choice % 8 == 0 => *j = generate(r, depth),
        J::Lit(_) => {}
        J::Arr(items) => edit_array(items, choice, r, depth),
        J::Obj(members) => edit_object(members, choice, r, depth),
    }
}

fn index(r: &mut Reader<'_>, len: usize) -> usize {
    usize::from(r.next().unwrap_or(0)) % len.max(1)
}

fn edit_array(items: &mut Vec<J>, choice: u8, r: &mut Reader<'_>, depth: u32) {
    match choice % 8 {
        1 => {
            let at = index(r, items.len() + 1);
            items.insert(at.min(items.len()), generate(r, depth + 1));
        }
        2 if !items.is_empty() => {
            items.remove(index(r, items.len()));
        }
        3 if items.len() > 1 => {
            let item = items.remove(index(r, items.len()));
            let at = index(r, items.len() + 1);
            items.insert(at.min(items.len()), item);
        }
        _ => {}
    }
    let n = items.len();
    if n > 0 {
        let at = index(r, n);
        mutate(&mut items[at], r, depth + 1);
    }
}

fn edit_object(members: &mut Vec<(&'static str, J)>, choice: u8, r: &mut Reader<'_>, depth: u32) {
    match choice % 8 {
        1 => members.push((r.pick(&KEYS), generate(r, depth + 1))),
        2 if !members.is_empty() => {
            members.remove(index(r, members.len()));
        }
        _ => {}
    }
    let n = members.len();
    if n > 0 {
        let at = index(r, n);
        mutate(&mut members[at].1, r, depth + 1);
    }
}

fn render(j: &J, out: &mut String) {
    match j {
        J::Lit(s) => out.push_str(s),
        J::Arr(items) => {
            out.push('[');
            for (k, item) in items.iter().enumerate() {
                if k > 0 {
                    out.push(',');
                }
                render(item, out);
            }
            out.push(']');
        }
        J::Obj(members) => {
            out.push('{');
            for (k, (key, value)) in members.iter().enumerate() {
                if k > 0 {
                    out.push(',');
                }
                out.push('"');
                out.push_str(key);
                out.push_str("\":");
                render(value, out);
            }
            out.push('}');
        }
    }
}

fn options(sel: u8) -> DiffOptions {
    let key = match sel % 4 {
        0 => return DiffOptions::default(),
        1 => r#"{"type":"field","fields":["a"]}"#,
        2 => r#"{"type":"firstOf","fields":["a","id"]}"#,
        _ => r#"{"type":"composite","fields":["a","b"]}"#,
    };
    let rules: Vec<String> = ["$", "$..*", "$..[*]"]
        .iter()
        .map(|p| format!(r#"{{"path":"{p}","key":{key}}}"#))
        .collect();
    DiffOptions::parse(&format!(r#"{{"arrayKeys":[{}]}}"#, rules.join(","))).unwrap()
}

fn chunked(job: &jsonparity_core::DiffJob, a: &Document, b: &Document, size: u32) -> String {
    let mut pj = PatchJob::new();
    pj.begin(job, a, b);
    let mut out = String::new();
    loop {
        let piece = pj.step(job, a, b, size);
        if piece.is_empty() {
            return out;
        }
        assert!(piece.len() <= (size as usize).max(4));
        out.push_str(&piece);
    }
}

fn check(ta: &[u8], tb: &[u8], sel: u8) {
    let (a, b) = (Document::parse(ta), Document::parse(tb));
    let job = diff(&a, &b, options(sel));
    let whole = patch(&job, &a, &b);
    assert_eq!(chunked(&job, &a, &b, u32::from(sel % 37) + 1), whole);
    if a.status != DocStatus::Ready || b.status != DocStatus::Ready {
        return;
    }
    // serde_json rejects lone surrogates and deep nesting: skip those.
    let (Ok(ta), Ok(tb)) = (std::str::from_utf8(ta), std::str::from_utf8(tb)) else {
        return;
    };
    if serde_json::from_str::<serde_json::Value>(ta).is_err()
        || serde_json::from_str::<serde_json::Value>(tb).is_err()
    {
        return;
    }
    let patched = rfc6902::apply(ta, &whole).unwrap_or_else(|e| panic!("{e}\n{whole}"));
    let text = serde_json::to_string(&patched).unwrap();
    let result = Document::parse(text.as_bytes());
    assert_eq!(
        result.root_hash(),
        b.root_hash(),
        "A: {ta}\nB: {tb}\npatch: {whole}\nresult: {text}"
    );
}

fuzz_target!(|data: &[u8]| {
    let Some((&sel, rest)) = data.split_first() else {
        return;
    };
    if sel & 0x80 != 0 {
        let cut = rest.iter().position(|&b| b == 0xFF).unwrap_or(rest.len());
        let tb = rest.get(cut + 1..).unwrap_or(&[]);
        check(&rest[..cut], tb, sel);
        return;
    }
    let mut r = Reader(rest);
    let a = generate(&mut r, 0);
    let mut b = a.clone();
    while !r.0.is_empty() {
        mutate(&mut b, &mut r, 0);
    }
    let (mut ta, mut tb) = (String::new(), String::new());
    render(&a, &mut ta);
    render(&b, &mut tb);
    check(ta.as_bytes(), tb.as_bytes(), sel);
});
