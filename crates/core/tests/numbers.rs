//! Number canonicalization table tests (SPEC §7.5, §21).

use jsonparity_core::number::{NumStop, canonical};
use jsonparity_core::{Code, DocStatus, Document};

fn canon(s: &str) -> String {
    String::from_utf8(canonical(s.as_bytes()).unwrap_or_else(|e| panic!("{s}: {e:?}"))).unwrap()
}

#[test]
fn canonical_table() {
    let table = [
        ("0", "0"),
        ("-0", "0"),
        ("0.0", "0"),
        ("-0.0", "0"),
        ("0e5", "0"),
        ("-0E-5", "0"),
        ("0.000", "0"),
        ("1", "1e0"),
        ("-1", "-1e0"),
        ("10", "1e1"),
        ("100", "1e2"),
        ("100.0", "1e2"),
        ("1e2", "1e2"),
        ("1E+2", "1e2"),
        ("1e02", "1e2"),
        ("0.01e4", "1e2"),
        ("1.50", "15e-1"),
        ("1.5", "15e-1"),
        ("15e-1", "15e-1"),
        ("0.15e1", "15e-1"),
        ("0.001", "1e-3"),
        ("-0.00120", "-12e-4"),
        ("123.456e-789", "123456e-792"),
        ("1.000000000000000000001", "1000000000000000000001e-21"),
        ("9007199254740993", "9007199254740993e0"),
        ("1e1000000000000000", "1e1000000000000000"),
        ("1e-1000000000000000", "1e-1000000000000000"),
        ("0.1e-1000000000000000", "1e-1000000000000001"),
        ("10e1000000000000000", "1e1000000000000001"),
    ];
    for (input, want) in table {
        assert_eq!(canon(input), want, "{input}");
    }
}

#[test]
fn exponent_boundaries() {
    assert_eq!(
        canonical(b"1e1000000000000001"),
        Err(NumStop::ExponentRange)
    );
    assert_eq!(
        canonical(b"1e-1000000000000001"),
        Err(NumStop::ExponentRange)
    );
    assert_eq!(
        canonical(b"1e0001000000000000000"),
        Ok(b"1e1000000000000000".to_vec())
    );
    assert_eq!(
        canonical(b"1e99999999999999999999"),
        Err(NumStop::ExponentRange)
    );
}

#[test]
fn four_hundred_digit_integers() {
    let digits: String = (0..400).map(|i| char::from(b'1' + (i % 9) as u8)).collect();
    assert_eq!(canon(&digits), format!("{digits}e0"));
    let with_zeros = format!("{}{}", &digits[..399], "0");
    assert_eq!(canon(&with_zeros), format!("{}e1", &digits[..399]));
    let negative = format!("-{digits}.000");
    assert_eq!(canon(&negative), format!("-{digits}e0"));
    let doc = Document::parse(format!("[{digits}, {digits}.0]").as_bytes());
    assert_eq!(doc.status, DocStatus::Ready);
    assert_eq!(doc.nodes[1].hash, doc.nodes[2].hash);
    let other = format!("{}2", &digits[..399]);
    let doc2 = Document::parse(other.as_bytes());
    assert_ne!(doc2.nodes[0].hash, doc.nodes[1].hash);
}

#[test]
fn invalid_spellings() {
    for bad in [
        "", "-", "01", "-01", "1.", ".1", "1e", "1e+", "+1", "1.e1", "0x1", "1 ", "--1",
    ] {
        assert!(canonical(bad.as_bytes()).is_err(), "{bad:?}");
    }
}

#[test]
fn equal_values_hash_equal() {
    let groups = [
        &["0", "-0", "0.0", "0e10", "-0.0E-3"][..],
        &["1", "1.0", "10e-1", "0.1e1", "1E0", "100e-2"][..],
        &["-25", "-2.5e1", "-250E-1", "-0.025e3"][..],
    ];
    for group in groups {
        let hashes: Vec<_> = group
            .iter()
            .map(|s| Document::parse(s.as_bytes()).root_hash().unwrap())
            .collect();
        assert!(hashes.windows(2).all(|w| w[0] == w[1]), "{group:?}");
    }
    let a = Document::parse(b"1").root_hash();
    let b = Document::parse(b"-1").root_hash();
    assert_ne!(a, b);
}

#[test]
fn errors_in_documents() {
    let doc = Document::parse(b"[1e1000000000000001]");
    assert_eq!(doc.error().map(|e| e.code), Some(Code::E004));
}

#[test]
fn all_fixture_kinds_parse() {
    for kind in jsonparity_fixtures::Kind::ALL {
        for pretty in [false, true] {
            let text = jsonparity_fixtures::generate(kind, 3, 50_000, pretty);
            let doc = Document::parse(text.as_bytes());
            assert_eq!(
                doc.status,
                DocStatus::Ready,
                "{}: {:?}",
                kind.name(),
                doc.diagnostics
            );
            let mut chunked = Document::new();
            for piece in text.as_bytes().chunks(4093) {
                chunked.feed(piece);
            }
            chunked.finish();
            assert_eq!(doc.nodes, chunked.nodes);
        }
    }
}
