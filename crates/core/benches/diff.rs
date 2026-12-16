//! Diff time after both documents are ready (SPEC §20, scaled down from
//! 100 MB): seeded fixture pairs where 1% of the scalar leaves are changed
//! (`generate_changed`), for every fixture family, plus arrays of records
//! matched by key and the identical case (root hash comparison only).

use std::hint::black_box;

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use jsonparity_core::{DiffOptions, Document, diff};
use jsonparity_fixtures::{Kind as Fixture, generate, generate_changed};

const FIXTURE_BYTES: usize = 10 << 20;

fn bench_pair(c: &mut Criterion, name: &str, a: &Document, b: &Document, opts: &DiffOptions) {
    let mut group = c.benchmark_group("diff");
    group.throughput(Throughput::Bytes(a.src.len() as u64));
    group.sample_size(10);
    group.bench_function(name, |bench| {
        bench.iter(|| diff(black_box(a), black_box(b), opts.clone()))
    });
    group.finish();
}

fn pair(fixture: Fixture) -> (Document, Document) {
    let a = Document::parse(generate(fixture, 7, FIXTURE_BYTES, false).as_bytes());
    let b = Document::parse(generate_changed(fixture, 7, FIXTURE_BYTES, false, 100).as_bytes());
    assert!(a.root().is_some() && b.root().is_some());
    (a, b)
}

fn report(name: &str, a: &Document, b: &Document, opts: &DiffOptions) {
    let job = diff(a, b, opts.clone());
    eprintln!(
        "{name}: {} MB, {} nodes, {} ops",
        a.src.len() >> 20,
        a.nodes.len(),
        job.ops().len()
    );
}

fn one_percent(c: &mut Criterion) {
    let opts = DiffOptions::default();
    for fixture in Fixture::ALL {
        let (a, b) = pair(fixture);
        let name = format!("{}-10MB-1pct", fixture.name());
        report(&name, &a, &b, &opts);
        bench_pair(c, &name, &a, &b, &opts);
    }
}

fn keyed(c: &mut Criterion) {
    let opts = DiffOptions::parse(
        r#"{"arrayKeys":[{"path":"$","key":{"type":"field","fields":["id"]}}]}"#,
    )
    .expect("valid options");
    let (a, b) = pair(Fixture::Records);
    let name = "records-keyed-10MB-1pct";
    report(name, &a, &b, &opts);
    bench_pair(c, name, &a, &b, &opts);
}

fn identical(c: &mut Criterion) {
    let text = generate(Fixture::Twitter, 7, FIXTURE_BYTES, false);
    let a = Document::parse(text.as_bytes());
    let b = Document::parse(text.as_bytes());
    bench_pair(c, "twitter-10MB-identical", &a, &b, &DiffOptions::default());
}

criterion_group!(benches, one_percent, keyed, identical);
criterion_main!(benches);
