//! JSONTestSuite (vendored in corpus/JSONTestSuite): y_ accepted, n_
//! rejected, i_ per SPEC §21. Every file is also parsed byte by byte and
//! must give exactly the same result as a single feed.

mod common;

use std::path::PathBuf;

use common::{codes, parse_input, snapshot};
use jsonparity_core::{Code, DocStatus};

#[derive(Debug, Clone, Copy)]
enum Expect {
    Accept(Option<Code>),
    Reject(Code),
}

fn implementation_defined(name: &str) -> Option<Expect> {
    use Expect::{Accept, Reject};
    let e = match name {
        "i_number_double_huge_neg_exp.json"
        | "i_number_neg_int_huge_exp.json"
        | "i_number_pos_double_huge_exp.json"
        | "i_number_real_neg_overflow.json"
        | "i_number_real_pos_overflow.json"
        | "i_number_real_underflow.json"
        | "i_number_too_big_neg_int.json"
        | "i_number_too_big_pos_int.json"
        | "i_number_very_big_negative_int.json"
        | "i_structure_500_nested_arrays.json"
        | "i_string_utf16BE_no_BOM.json"
        | "i_string_utf16LE_no_BOM.json" => Accept(None),
        "i_number_huge_exp.json" => Reject(Code::E004),
        "i_object_key_lone_2nd_surrogate.json"
        | "i_string_1st_surrogate_but_2nd_missing.json"
        | "i_string_1st_valid_surrogate_2nd_invalid.json"
        | "i_string_incomplete_surrogate_and_escape_valid.json"
        | "i_string_incomplete_surrogate_pair.json"
        | "i_string_incomplete_surrogates_escape_valid.json"
        | "i_string_invalid_lonely_surrogate.json"
        | "i_string_invalid_surrogate.json"
        | "i_string_inverted_surrogates_U+1D11E.json"
        | "i_string_lone_second_surrogate.json" => Accept(Some(Code::W003)),
        "i_string_invalid_utf-8.json"
        | "i_string_iso_latin_1.json"
        | "i_string_lone_utf8_continuation_byte.json"
        | "i_string_not_in_unicode_range.json"
        | "i_string_overlong_sequence_2_bytes.json"
        | "i_string_overlong_sequence_6_bytes_null.json"
        | "i_string_overlong_sequence_6_bytes.json"
        | "i_string_truncated-utf-8.json"
        | "i_string_UTF-8_invalid_sequence.json"
        | "i_string_UTF8_surrogate_U+D800.json" => Reject(Code::E008),
        "i_string_UTF-16LE_with_BOM.json" | "i_structure_UTF-8_BOM_empty_object.json" => {
            Accept(Some(Code::W001))
        }
        _ => return None,
    };
    Some(e)
}

fn suite_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/JSONTestSuite/test_parsing")
}

fn expectation(name: &str) -> Expect {
    match name.as_bytes()[0] {
        b'y' => Expect::Accept(None),
        b'n' => Expect::Reject(Code::E900),
        _ => implementation_defined(name).unwrap_or_else(|| panic!("no expectation for {name}")),
    }
}

fn check(name: &str, bytes: &[u8]) -> Result<(), String> {
    let doc = parse_input(bytes, usize::MAX);
    let got = codes(&doc);
    match expectation(name) {
        Expect::Accept(warning) => {
            if doc.status != DocStatus::Ready {
                return Err(format!("{name}: expected accept, got {got:?}"));
            }
            // y_ files may contain duplicate keys, which are valid JSON (W002).
            let got: Vec<Code> = got
                .into_iter()
                .filter(|&c| c != Code::W002 || !name.starts_with('y'))
                .collect();
            if got != warning.into_iter().collect::<Vec<_>>() {
                return Err(format!("{name}: expected warning {warning:?}, got {got:?}"));
            }
        }
        Expect::Reject(code) => {
            if doc.status != DocStatus::Failed {
                return Err(format!("{name}: expected reject, got {got:?}"));
            }
            if code != Code::E900 && !got.contains(&code) {
                return Err(format!("{name}: expected {code:?}, got {got:?}"));
            }
        }
    }
    let bytewise = parse_input(bytes, 1);
    if snapshot(&bytewise) != snapshot(&doc) {
        return Err(format!(
            "{name}: byte-by-byte feed differs from a single feed"
        ));
    }
    Ok(())
}

#[test]
fn json_test_suite() {
    let mut entries: Vec<_> = std::fs::read_dir(suite_dir())
        .expect("corpus/JSONTestSuite/test_parsing")
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    entries.sort();
    assert!(
        entries.len() > 300,
        "suite looks incomplete: {}",
        entries.len()
    );
    let failures: Vec<String> = entries
        .iter()
        .filter_map(|path| {
            let name = path.file_name().unwrap().to_str().unwrap();
            check(name, &std::fs::read(path).unwrap()).err()
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
