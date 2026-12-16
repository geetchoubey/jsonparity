//! A small RFC 6902 (JSON Patch) applier over `serde_json::Value`, used by
//! the patch round-trip tests and the `diff` fuzz target.
#![allow(dead_code)]

use serde_json::Value;

fn unescape(token: &str) -> String {
    token.replace("~1", "/").replace("~0", "~")
}

/// Splits a pointer into its parent tokens and last token.
fn split(pointer: &str) -> Result<(Vec<String>, String), String> {
    let rest = pointer
        .strip_prefix('/')
        .ok_or_else(|| format!("bad pointer {pointer:?}"))?;
    let mut tokens: Vec<String> = rest.split('/').map(unescape).collect();
    let last = tokens.pop().unwrap_or_default();
    Ok((tokens, last))
}

fn index(token: &str, len: usize, inclusive: bool) -> Result<usize, String> {
    let ok = token == "0" || (!token.starts_with('0') && token.bytes().all(|b| b.is_ascii_digit()));
    let i: usize = token
        .parse()
        .ok()
        .filter(|_| ok)
        .ok_or_else(|| format!("bad index {token:?}"))?;
    let max = if inclusive {
        len
    } else {
        len.saturating_sub(1)
    };
    if (inclusive || len > 0) && i <= max {
        Ok(i)
    } else {
        Err(format!("index {i} out of range (len {len})"))
    }
}

fn walk<'v>(doc: &'v mut Value, tokens: &[String]) -> Result<&'v mut Value, String> {
    let mut cur = doc;
    for t in tokens {
        cur = match cur {
            Value::Object(map) => map.get_mut(t).ok_or_else(|| format!("no member {t:?}"))?,
            Value::Array(items) => {
                let i = index(t, items.len(), false)?;
                &mut items[i]
            }
            _ => return Err(format!("cannot descend into scalar at {t:?}")),
        };
    }
    Ok(cur)
}

fn add(doc: &mut Value, pointer: &str, value: Value) -> Result<(), String> {
    if pointer.is_empty() {
        *doc = value;
        return Ok(());
    }
    let (parent, last) = split(pointer)?;
    match walk(doc, &parent)? {
        Value::Object(map) => {
            map.insert(last, value);
        }
        Value::Array(items) => {
            let i = if last == "-" {
                items.len()
            } else {
                index(&last, items.len(), true)?
            };
            items.insert(i, value);
        }
        _ => return Err("add into scalar".into()),
    }
    Ok(())
}

fn remove(doc: &mut Value, pointer: &str) -> Result<Value, String> {
    let (parent, last) = split(pointer)?;
    match walk(doc, &parent)? {
        Value::Object(map) => map
            .remove(&last)
            .ok_or_else(|| format!("no member {last:?}")),
        Value::Array(items) => {
            let i = index(&last, items.len(), false)?;
            Ok(items.remove(i))
        }
        _ => Err("remove from scalar".into()),
    }
}

fn apply_op(doc: &mut Value, op: &Value) -> Result<(), String> {
    let path = op["path"].as_str().ok_or("missing path")?;
    match op["op"].as_str().ok_or("missing op")? {
        "add" => add(doc, path, op["value"].clone()),
        "remove" => remove(doc, path).map(drop),
        "replace" => {
            let target = walk(doc, &pointer_tokens(path)?)?;
            *target = op["value"].clone();
            Ok(())
        }
        "move" => {
            let from = op["from"].as_str().ok_or("missing from")?;
            if path.starts_with(&format!("{from}/")) {
                return Err("move into own child".into());
            }
            let value = remove(doc, from)?;
            add(doc, path, value)
        }
        other => Err(format!("unexpected op {other}")),
    }
}

fn pointer_tokens(pointer: &str) -> Result<Vec<String>, String> {
    if pointer.is_empty() {
        return Ok(Vec::new());
    }
    let (mut tokens, last) = split(pointer)?;
    tokens.push(last);
    Ok(tokens)
}

/// Applies an RFC 6902 patch (text) to a document (text).
pub fn apply(doc: &str, patch: &str) -> Result<Value, String> {
    let mut value: Value = serde_json::from_str(doc).map_err(|e| e.to_string())?;
    let ops: Value = serde_json::from_str(patch).map_err(|e| format!("patch: {e}: {patch}"))?;
    for op in ops.as_array().ok_or("patch is not an array")? {
        apply_op(&mut value, op).map_err(|e| format!("{e} at {op}"))?;
    }
    Ok(value)
}
