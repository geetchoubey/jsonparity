//! A semantic JSON model, proptest strategies and a randomizing renderer that
//! spells the same value in many ways (key order, number spelling, escapes,
//! whitespace, shadowed duplicate keys).
#![allow(dead_code)]

use proptest::prelude::*;

/// A number as `(-1)^neg × digits × 10^exp`; `digits` has no leading or
/// trailing zeros and is empty for zero.
#[derive(Clone, Debug)]
pub struct Num {
    pub neg: bool,
    pub digits: Vec<u8>,
    pub exp: i64,
}

#[derive(Clone, Debug)]
pub enum V {
    Null,
    Bool(bool),
    Num(Num),
    /// Code points (lone surrogates only when the strategy allows them).
    Str(Vec<u32>),
    Arr(Vec<V>),
    /// Members with unique keys.
    Obj(Vec<(Vec<u32>, V)>),
}

/// Small deterministic PRNG for rendering choices.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed ^ 0x9E37_79B9_7F4A_7C15)
    }
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
    pub fn chance(&mut self, one_in: u64) -> bool {
        self.below(one_in) == 0
    }
}

const KEY_ALPHABET: [u32; 9] = [
    'a' as u32,
    'b' as u32,
    'A' as u32,
    '/' as u32,
    '"' as u32,
    '\\' as u32,
    '\n' as u32,
    0xE9,
    0x1F600,
];

fn code_point(allow_lone: bool) -> BoxedStrategy<u32> {
    let base = prop_oneof![
        4 => 0x20u32..0x7F,
        1 => 0u32..0x20,
        1 => 0x80u32..0xD800,
        1 => 0xE000u32..0x10000,
        1 => 0x10000u32..0x110000,
    ];
    if allow_lone {
        prop_oneof![8 => base, 1 => 0xD800u32..0xE000].boxed()
    } else {
        base.boxed()
    }
}

fn key() -> impl Strategy<Value = Vec<u32>> {
    prop::collection::vec(prop::sample::select(&KEY_ALPHABET[..]), 0..3)
}

fn num() -> impl Strategy<Value = Num> {
    let digits = prop_oneof![
        1 => Just(Vec::new()),
        6 => prop::collection::vec(0u8..10, 1..5),
        1 => prop::collection::vec(0u8..10, 20..60),
    ];
    (any::<bool>(), digits, -6i64..6).prop_map(|(neg, mut digits, exp)| {
        while digits.first() == Some(&0) {
            digits.remove(0);
        }
        let mut exp = exp;
        while digits.last() == Some(&0) {
            digits.pop();
            exp += 1;
        }
        Num { neg, digits, exp }
    })
}

fn leaf(allow_lone: bool) -> impl Strategy<Value = V> {
    prop_oneof![
        1 => Just(V::Null),
        1 => any::<bool>().prop_map(V::Bool),
        3 => num().prop_map(V::Num),
        2 => prop::collection::vec(code_point(allow_lone), 0..6).prop_map(V::Str),
        1 => key().prop_map(V::Str),
    ]
}

/// Strategy for semantic values.
pub fn value(allow_lone: bool) -> impl Strategy<Value = V> {
    leaf(allow_lone).prop_recursive(4, 48, 5, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..5).prop_map(V::Arr),
            prop::collection::vec((key(), inner), 0..5).prop_map(|members| {
                let mut seen: Vec<Vec<u32>> = Vec::new();
                let unique = members
                    .into_iter()
                    .filter(|(k, _)| {
                        let fresh = !seen.contains(k);
                        seen.push(k.clone());
                        fresh
                    })
                    .collect();
                V::Obj(unique)
            }),
        ]
    })
}

// ----- rendering ---------------------------------------------------------------

fn ws(rng: &mut Rng, out: &mut String) {
    if rng.chance(4) {
        for _ in 0..=rng.below(2) {
            out.push([' ', '\t', '\n', '\r'][rng.below(4) as usize]);
        }
    }
}

fn hex4(cp: u32, rng: &mut Rng, out: &mut String) {
    out.push('\\');
    out.push('u');
    for shift in [12, 8, 4, 0] {
        let d = char::from_digit((cp >> shift) & 0xF, 16).unwrap_or('0');
        out.push(if rng.chance(2) {
            d.to_ascii_uppercase()
        } else {
            d
        });
    }
}

fn escape_unicode(cp: u32, rng: &mut Rng, out: &mut String) {
    if cp >= 0x10000 {
        let v = cp - 0x10000;
        hex4(0xD800 + (v >> 10), rng, out);
        hex4(0xDC00 + (v & 0x3FF), rng, out);
    } else {
        hex4(cp, rng, out);
    }
}

fn short_escape(cp: u32) -> Option<&'static str> {
    let s = match cp {
        0x22 => "\\\"",
        0x5C => "\\\\",
        0x2F => "\\/",
        0x08 => "\\b",
        0x0C => "\\f",
        0x0A => "\\n",
        0x0D => "\\r",
        0x09 => "\\t",
        _ => return None,
    };
    Some(s)
}

fn render_char(cp: u32, rng: &mut Rng, out: &mut String) {
    let must_escape = cp < 0x20 || cp == 0x22 || cp == 0x5C || (0xD800..0xE000).contains(&cp);
    if !must_escape && rng.below(3) != 0 {
        out.push(char::from_u32(cp).unwrap_or('?'));
        return;
    }
    match short_escape(cp) {
        Some(s) if rng.chance(2) => out.push_str(s),
        _ => escape_unicode(cp, rng, out),
    }
}

pub fn render_str(s: &[u32], rng: &mut Rng, out: &mut String) {
    out.push('"');
    for &cp in s {
        render_char(cp, rng, out);
    }
    out.push('"');
}

fn render_exponent(x: i64, rng: &mut Rng, out: &mut String) {
    if x == 0 && rng.chance(2) {
        return;
    }
    out.push(if rng.chance(2) { 'e' } else { 'E' });
    if x < 0 {
        out.push('-');
    } else if rng.chance(2) {
        out.push('+');
    }
    for _ in 0..rng.below(3) {
        out.push('0');
    }
    out.push_str(&x.unsigned_abs().to_string());
}

const ZEROS: [&str; 7] = ["0", "-0", "0.0", "0e5", "-0.00E-2", "0E+0", "0.000e-0"];

pub fn render_num(n: &Num, rng: &mut Rng, out: &mut String) {
    if n.digits.is_empty() {
        out.push_str(ZEROS[rng.below(ZEROS.len() as u64) as usize]);
        return;
    }
    if n.neg {
        out.push('-');
    }
    let trailing = rng.below(3) as usize;
    let mut d: String = n.digits.iter().map(|&x| char::from(b'0' + x)).collect();
    d.push_str(&"0".repeat(trailing));
    let e = n.exp - trailing as i64;
    match rng.below(3) {
        0 if d.len() >= 2 => {
            let f = 1 + rng.below(d.len() as u64 - 1) as usize;
            out.push_str(&d[..d.len() - f]);
            out.push('.');
            out.push_str(&d[d.len() - f..]);
            render_exponent(e + f as i64, rng, out);
        }
        1 => {
            let z = rng.below(3) as usize;
            out.push_str("0.");
            out.push_str(&"0".repeat(z));
            out.push_str(&d);
            render_exponent(e + (z + d.len()) as i64, rng, out);
        }
        _ => {
            out.push_str(&d);
            render_exponent(e, rng, out);
        }
    }
}

fn junk_leaf(rng: &mut Rng) -> V {
    match rng.below(4) {
        0 => V::Null,
        1 => V::Bool(rng.chance(2)),
        2 => V::Num(Num {
            neg: false,
            digits: vec![1 + rng.below(9) as u8],
            exp: 0,
        }),
        _ => V::Str(vec!['j' as u32]),
    }
}

fn render_members(members: &[(Vec<u32>, V)], rng: &mut Rng, out: &mut String) {
    let mut order: Vec<usize> = (0..members.len()).collect();
    for i in (1..order.len()).rev() {
        order.swap(i, rng.below(i as u64 + 1) as usize);
    }
    let mut first = true;
    for i in order {
        let (k, v) = &members[i];
        let shadow = rng.chance(6).then(|| junk_leaf(rng));
        for value in shadow.iter().chain(std::iter::once(v)) {
            if !first {
                out.push(',');
            }
            first = false;
            ws(rng, out);
            render_str(k, rng, out);
            ws(rng, out);
            out.push(':');
            render(value, rng, out);
        }
    }
}

/// Renders `v` with random but semantics-preserving choices.
pub fn render(v: &V, rng: &mut Rng, out: &mut String) {
    ws(rng, out);
    match v {
        V::Null => out.push_str("null"),
        V::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        V::Num(n) => render_num(n, rng, out),
        V::Str(s) => render_str(s, rng, out),
        V::Arr(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                render(item, rng, out);
            }
            ws(rng, out);
            out.push(']');
        }
        V::Obj(members) => {
            out.push('{');
            render_members(members, rng, out);
            ws(rng, out);
            out.push('}');
        }
    }
    ws(rng, out);
}

pub fn render_to_string(v: &V, seed: u64) -> String {
    let mut out = String::new();
    render(v, &mut Rng::new(seed), &mut out);
    out
}

// ----- mutation ------------------------------------------------------------------

fn count(v: &V) -> u64 {
    match v {
        V::Arr(items) => 1 + items.iter().map(count).sum::<u64>(),
        V::Obj(members) => 1 + members.iter().map(|(_, v)| count(v)).sum::<u64>(),
        _ => 1,
    }
}

fn mutate_here(v: &mut V, rng: &mut Rng) {
    match v {
        V::Null => *v = V::Bool(false),
        V::Bool(b) => *b = !*b,
        V::Num(n) if n.digits.is_empty() => n.digits.push(1),
        V::Num(n) => match rng.below(3) {
            0 => n.exp += 1,
            1 => n.neg = !n.neg,
            _ => {
                let last = n.digits.len() - 1;
                n.digits[last] = if n.digits[last] == 9 {
                    1
                } else {
                    n.digits[last] + 1
                };
            }
        },
        V::Str(s) => s.push('z' as u32),
        V::Arr(items) if items.len() >= 2 && rng.chance(2) => items.swap(0, 1),
        V::Arr(items) => {
            if items.pop().is_none() {
                items.push(V::Null);
            }
        }
        V::Obj(members) if !members.is_empty() && rng.chance(2) => {
            members.remove(0);
        }
        V::Obj(members) => {
            if !members.iter().any(|(k, _)| k == &vec!['q' as u32]) {
                members.push((vec!['q' as u32], V::Null));
            }
        }
    }
}

fn mutate_at(v: &mut V, target: &mut u64, rng: &mut Rng) -> bool {
    if *target == 0 {
        mutate_here(v, rng);
        return true;
    }
    *target -= 1;
    match v {
        V::Arr(items) => items.iter_mut().any(|item| mutate_at(item, target, rng)),
        V::Obj(members) => members
            .iter_mut()
            .any(|(_, item)| mutate_at(item, target, rng)),
        _ => false,
    }
}

/// A copy of `v` with one random node changed.
pub fn mutate(v: &V, seed: u64) -> V {
    let mut rng = Rng::new(seed);
    let mut copy = v.clone();
    let mut target = rng.below(count(v));
    mutate_at(&mut copy, &mut target, &mut rng);
    copy
}
