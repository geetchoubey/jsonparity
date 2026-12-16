//! Property tests (SPEC §21): chunk invariance, and hash equality ⇔ semantic
//! equality against a naive serde_json oracle implementing SPEC §9.

mod common;

use common::model::{self, Rng, V};
use common::oracle::{oracle_equal, oracle_number};
use common::{parse_split, snapshot};
use jsonparity_core::{DocStatus, Document};
use proptest::prelude::*;
use serde_json::Value;

// ----- oracle (SPEC §9, in common/oracle.rs) ----------------------------------------

fn root_hash(text: &str) -> u128 {
    let doc = Document::parse(text.as_bytes());
    assert_eq!(
        doc.status,
        DocStatus::Ready,
        "{text:?}: {:?}",
        doc.diagnostics
    );
    doc.root_hash().unwrap()
}

fn oracle(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("oracle rejects {text:?}: {e}"))
}

// ----- input corruption for the invariance test ----------------------------------

const NOISE: [u8; 18] = [
    b'[', b']', b'{', b'}', b',', b':', b'"', b'\\', b'a', b'0', b'-', b'.', b'e', b'/', 0xFF,
    0xC3, 0x00, b'u',
];

fn corrupt(text: &str, seed: u64) -> Vec<u8> {
    let mut bytes = text.as_bytes().to_vec();
    let mut rng = Rng::new(seed);
    let at = rng.below(bytes.len() as u64 + 1) as usize;
    match rng.below(4) {
        0 => bytes.insert(at, NOISE[rng.below(NOISE.len() as u64) as usize]),
        1 if at < bytes.len() => {
            bytes.remove(at);
        }
        2 => bytes.truncate(at),
        _ => {}
    }
    bytes
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 1000, ..ProptestConfig::default() })]

    #[test]
    fn chunk_invariance(
        v in model::value(true),
        seed in any::<u64>(),
        corrupt_seed in prop::option::weighted(0.5, any::<u64>()),
        cuts in prop::collection::vec(any::<prop::sample::Index>(), 0..10),
    ) {
        let text = model::render_to_string(&v, seed);
        let bytes = match corrupt_seed {
            Some(s) => corrupt(&text, s),
            None => text.into_bytes(),
        };
        let whole = snapshot(&Document::parse(&bytes));
        let points: Vec<usize> = cuts.iter().map(|i| i.index(bytes.len() + 1)).collect();
        prop_assert_eq!(&snapshot(&parse_split(&bytes, &points)), &whole);
        let bytewise = common::parse_chunked(&bytes, 1);
        prop_assert_eq!(&snapshot(&bytewise), &whole);
    }

    #[test]
    fn hash_equality_matches_semantic_equality(
        v in model::value(false),
        seed_a in any::<u64>(),
        seed_b in any::<u64>(),
        mutation in prop::option::weighted(0.5, any::<u64>()),
    ) {
        let w: V = match mutation {
            Some(m) => model::mutate(&v, m),
            None => v.clone(),
        };
        let a = model::render_to_string(&v, seed_a);
        let b = model::render_to_string(&w, seed_b);
        let same_hash = root_hash(&a) == root_hash(&b);
        let same_value = oracle_equal(&oracle(&a), &oracle(&b));
        prop_assert_eq!(same_hash, same_value, "a = {:?}\nb = {:?}", a, b);
    }
}

#[test]
fn oracle_number_canonicalization() {
    assert_eq!(oracle_number("100"), (false, "1".into(), 2));
    assert_eq!(oracle_number("-0.0e5"), (false, String::new(), 0));
    assert_eq!(oracle_number("1.50E+1"), (false, "15".into(), 0));
}

#[test]
fn renderer_produces_equal_spellings() {
    // Sanity check that the generator really varies spellings.
    let v = V::Obj(vec![
        (
            vec!['a' as u32],
            V::Num(model::Num {
                neg: false,
                digits: vec![1],
                exp: 2,
            }),
        ),
        (vec!['b' as u32], V::Str(vec!['\n' as u32, 0x1F600])),
    ]);
    let spellings: std::collections::HashSet<String> =
        (0..50).map(|s| model::render_to_string(&v, s)).collect();
    assert!(spellings.len() > 10);
    let hashes: std::collections::HashSet<u128> = spellings.iter().map(|s| root_hash(s)).collect();
    assert_eq!(hashes.len(), 1);
}

#[test]
fn long_strings_are_chunk_invariant() {
    let mut text = String::from("[\"");
    for i in 0..30_000 {
        text.push_str(match i % 4 {
            0 => "abc",
            1 => "\\n\\\"",
            2 => "日本",
            _ => "\\uD83D\\uDE00",
        });
    }
    text.push_str("\"]");
    let whole = Document::parse(text.as_bytes());
    assert_eq!(whole.status, DocStatus::Ready);
    for size in [1, 3, 4096, 65_537] {
        assert_eq!(
            snapshot(&common::parse_chunked(text.as_bytes(), size)),
            snapshot(&whole)
        );
    }
}
