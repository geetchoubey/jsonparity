//! Parse + hash throughput on seeded fixtures (SPEC §20). Also benchmarks the
//! nativejson-benchmark files when `scripts/fetch-bench-data.sh` has fetched
//! them into `bench-data/`.

use std::hint::black_box;
use std::path::PathBuf;

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use jsonparity_core::{DocStatus, Document};
use jsonparity_fixtures::{Kind, generate};

const FIXTURE_BYTES: usize = 4 << 20;

fn bench_input(c: &mut Criterion, name: &str, bytes: &[u8]) {
    assert_eq!(
        Document::parse(bytes).status,
        DocStatus::Ready,
        "{name} must parse"
    );
    let mut group = c.benchmark_group("parse");
    group.throughput(Throughput::Bytes(bytes.len() as u64));
    group.bench_function(name, |b| b.iter(|| Document::parse(black_box(bytes))));
    group.finish();
}

fn fixtures(c: &mut Criterion) {
    for kind in Kind::ALL {
        let text = generate(kind, 42, FIXTURE_BYTES, false);
        bench_input(c, kind.name(), text.as_bytes());
    }
    let pretty = generate(Kind::Twitter, 42, FIXTURE_BYTES, true);
    bench_input(c, "twitter-pretty", pretty.as_bytes());
    let text = generate(Kind::Twitter, 42, FIXTURE_BYTES, false);
    let mut group = c.benchmark_group("parse");
    group.throughput(Throughput::Bytes(text.len() as u64));
    group.bench_function("twitter-1MiB-chunks", |b| {
        b.iter(|| {
            let mut doc = Document::with_capacity(text.len());
            for chunk in text.as_bytes().chunks(1 << 20) {
                doc.feed(chunk);
            }
            doc.finish();
            doc
        })
    });
    group.finish();
}

fn bench_data(c: &mut Criterion) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../bench-data");
    for name in ["twitter.json", "citm_catalog.json", "canada.json"] {
        if let Ok(bytes) = std::fs::read(dir.join(name)) {
            bench_input(c, name, &bytes);
        }
    }
}

criterion_group!(benches, fixtures, bench_data);
criterion_main!(benches);
