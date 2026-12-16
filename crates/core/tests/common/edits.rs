//! Structural edits and key-rule options shared by the diff and patch tests.
#![allow(dead_code)]

use super::model::{self, Rng, V};
use jsonparity_core::DiffOptions;
use proptest::prelude::*;

// ----- structural mutations for the symmetry test ----------------------------------

fn count_arrays(v: &V) -> usize {
    match v {
        V::Arr(items) => 1 + items.iter().map(count_arrays).sum::<usize>(),
        V::Obj(members) => members.iter().map(|(_, item)| count_arrays(item)).sum(),
        _ => 0,
    }
}

/// Inserts, removes or moves an item of a random array (or mutates a node).
pub fn reshape(v: &V, seed: u64) -> V {
    let mut rng = Rng::new(seed);
    let arrays = count_arrays(v);
    if arrays == 0 || rng.chance(4) {
        return model::mutate(v, seed);
    }
    let mut copy = v.clone();
    let mut index = rng.below(arrays as u64) as usize;
    edit_nth_array(&mut copy, &mut index, &mut rng);
    copy
}

fn edit_nth_array(v: &mut V, n: &mut usize, rng: &mut Rng) -> bool {
    match v {
        V::Arr(items) => {
            if *n == 0 {
                edit_items(items, rng);
                return true;
            }
            *n -= 1;
            items.iter_mut().any(|item| edit_nth_array(item, n, rng))
        }
        V::Obj(members) => members
            .iter_mut()
            .any(|(_, item)| edit_nth_array(item, n, rng)),
        _ => false,
    }
}

pub fn edit_items(items: &mut Vec<V>, rng: &mut Rng) {
    let len = items.len() as u64;
    match rng.below(3) {
        0 => {
            let at = rng.below(len + 1) as usize;
            items.insert(at, V::Str(vec!['n' as u32, rng.below(4) as u32 + 48]));
        }
        1 if len > 0 => {
            items.remove(rng.below(len) as usize);
        }
        _ if len > 1 => {
            let item = items.remove(rng.below(len) as usize);
            items.insert(rng.below(len) as usize, item);
        }
        _ => items.push(V::Null),
    }
}

/// Key rules for the property tests. Patterns use wildcards only (no `[n]`),
/// so they match the same arrays whichever side is A; together `$`, `$..*`
/// and `$..[*]` cover every array.
pub fn keyed_options(sel: u8) -> DiffOptions {
    let key = match sel % 4 {
        0 => return DiffOptions::default(),
        1 => r#"{"type":"field","fields":["a"]}"#,
        2 => r#"{"type":"firstOf","fields":["a","b"]}"#,
        _ => r#"{"type":"composite","fields":["a","b"]}"#,
    };
    let rules: Vec<String> = ["$", "$..*", "$..[*]"]
        .iter()
        .map(|p| format!(r#"{{"path":"{p}","key":{key}}}"#))
        .collect();
    DiffOptions::parse(&format!(r#"{{"arrayKeys":[{}]}}"#, rules.join(","))).unwrap()
}

pub fn small_num(n: u8) -> V {
    V::Num(model::Num {
        neg: false,
        digits: if n == 0 { Vec::new() } else { vec![n] },
        exp: 0,
    })
}

/// Arrays of records keyed by `a` and/or `b` (few distinct values, so
/// duplicates occur), mixed with arbitrary values.
pub fn keyed_value() -> impl Strategy<Value = V> {
    let item = prop_oneof![
        3 => (prop::option::of(0u8..4), prop::option::of(0u8..3), model::value(false)).prop_map(
            |(a, b, rest)| {
                let mut members = vec![(vec!['c' as u32], rest)];
                if let Some(a) = a {
                    members.push((vec!['a' as u32], small_num(a)));
                }
                if let Some(b) = b {
                    members.push((vec!['b' as u32], V::Str(vec!['x' as u32 + u32::from(b)])));
                }
                V::Obj(members)
            }
        ),
        1 => model::value(false),
    ];
    prop::collection::vec(item, 0..8).prop_map(|items| {
        V::Obj(vec![
            (vec!['l' as u32], V::Arr(items.clone())),
            (vec!['m' as u32], V::Arr(vec![V::Arr(items)])),
        ])
    })
}

pub fn any_value() -> impl Strategy<Value = V> {
    prop_oneof![model::value(false), keyed_value()]
}
