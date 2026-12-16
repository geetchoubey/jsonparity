//! A naive serde_json oracle of semantic equality (SPEC §9).

#![allow(dead_code)]

use serde_json::Value;

/// Independent canonicalization: `(negative, digits, exponent)`, zero as
/// `(false, "", 0)`.
pub fn oracle_number(text: &str) -> (bool, String, i64) {
    let negative = text.starts_with('-');
    let body = text.trim_start_matches('-');
    let (mantissa, exp) = match body.find(['e', 'E']) {
        Some(i) => (
            &body[..i],
            body[i + 1..]
                .trim_start_matches('+')
                .parse::<i64>()
                .unwrap(),
        ),
        None => (body, 0),
    };
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let all = format!("{int}{frac}");
    let significant = all.trim_start_matches('0');
    if significant.is_empty() {
        return (false, String::new(), 0);
    }
    let trimmed = significant.trim_end_matches('0');
    let exponent = exp - frac.len() as i64 + (significant.len() - trimmed.len()) as i64;
    (negative, trimmed.to_string(), exponent)
}

pub fn oracle_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Number(x), Value::Number(y)) => {
            oracle_number(&x.to_string()) == oracle_number(&y.to_string())
        }
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| oracle_equal(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| oracle_equal(v, w)))
        }
        _ => false,
    }
}
