//! Tokenizer fuzzing (SPEC §21): no panic on any input, and chunk
//! invariance: feeding the input in pieces (at split points derived from the
//! input, and byte by byte) gives the same tape, keys, diagnostics and
//! status as one feed.
#![no_main]

use jsonparity_core::{DocStatus, Document};
use libfuzzer_sys::fuzz_target;

fn parse_at(data: &[u8], cuts: &[usize]) -> Document {
    let mut doc = Document::new();
    let mut prev = 0;
    for &c in cuts {
        doc.feed(&data[prev..c]);
        prev = c;
    }
    doc.feed(&data[prev..]);
    doc.finish();
    doc
}

fn assert_same(whole: &Document, other: &Document, how: &str) {
    assert_eq!(whole.status, other.status, "status ({how})");
    assert_eq!(whole.nodes, other.nodes, "nodes ({how})");
    assert_eq!(whole.keys, other.keys, "keys ({how})");
    assert_eq!(whole.diagnostics, other.diagnostics, "diagnostics ({how})");
    if whole.status == DocStatus::Ready {
        assert_eq!(whole.src, other.src, "src ({how})");
    }
}

/// Up to four sorted split points chosen from the input's own bytes.
fn cuts(data: &[u8]) -> Vec<usize> {
    let mut seed = data
        .iter()
        .fold(0x9E37_79B9_7F4A_7C15u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01B3));
    let mut out: Vec<usize> = (0..(seed % 5))
        .map(|_| {
            seed = seed.rotate_left(17).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            (seed % (data.len() as u64 + 1)) as usize
        })
        .collect();
    out.sort_unstable();
    out
}

fuzz_target!(|data: &[u8]| {
    let whole = Document::parse(data);
    assert_same(&whole, &parse_at(data, &cuts(data)), "split");
    let bytewise: Vec<usize> = (1..data.len()).collect();
    assert_same(&whole, &parse_at(data, &bytewise), "bytewise");
});
