//! Key-rule suggestions (SPEC §15.3), computed after parsing.
//!
//! For each array among the first [`MAX_ARRAYS`] arrays in document order
//! with at least 2 items: if at least 80% of its items are objects and one
//! of [`FIELDS`] is present in all of those objects with pairwise distinct
//! values, the array's *generalized* path (indices replaced by `[*]`) is
//! suggested with that field. One suggestion per generalized path, in
//! document order. Shadowed members are ignored, as by the diff.

use crate::diff::{FixedMap, fixed_map};
use crate::json;
use crate::path::push_display_key;
use crate::tape::{Document, Kind};

/// Arrays inspected per document.
pub const MAX_ARRAYS: usize = 1_000;

/// Candidate key fields, in order of preference.
pub const FIELDS: [&str; 4] = ["id", "_id", "uuid", "key"];

/// One suggestion: match the array at `path` by `field`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    /// Generalized path pattern (SPEC §11.2), e.g. `$.items[*].tags`.
    pub path: String,
    pub field: &'static str,
}

/// An open container on the walk: where its subtree ends and the length
/// of its path text.
struct Open {
    end: usize,
    path_len: usize,
}

/// The suggestions for a ready document (empty otherwise).
pub fn suggestions(doc: &Document) -> Vec<Suggestion> {
    let mut out: Vec<Suggestion> = Vec::new();
    if doc.root().is_none() {
        return out;
    }
    let mut path: Vec<u8> = b"$".to_vec();
    let mut stack: Vec<Open> = Vec::new();
    let mut arrays = 0usize;
    let mut i = 0usize;
    while i < doc.nodes.len() && arrays < MAX_ARRAYS {
        let node = &doc.nodes[i];
        if node.is_shadowed() {
            i += node.subtree_len as usize;
            continue;
        }
        if !node.kind.is_container() {
            i += 1;
            continue;
        }
        while stack.last().is_some_and(|o| o.end <= i) {
            stack.pop();
        }
        path.truncate(stack.last().map_or(1, |o| o.path_len));
        push_segment(&mut path, doc, i, &stack);
        stack.push(Open {
            end: i + node.subtree_len as usize,
            path_len: path.len(),
        });
        if node.kind == Kind::Array {
            arrays += 1;
            consider(&mut out, doc, i, &path);
        }
        i += 1;
    }
    out
}

/// Appends node `i`'s step: `.key`/`["key"]` for a member, `[*]` for an
/// item, nothing for the root.
fn push_segment(path: &mut Vec<u8>, doc: &Document, i: usize, stack: &[Open]) {
    if stack.is_empty() {
        return;
    }
    let node = &doc.nodes[i];
    if node.key == crate::tape::NO_KEY {
        path.extend_from_slice(b"[*]");
    } else {
        push_display_key(path, &doc.key_decoded(node.key));
    }
}

fn consider(out: &mut Vec<Suggestion>, doc: &Document, array: usize, path: &[u8]) {
    let items: Vec<usize> = doc.live_children(array).collect();
    if items.len() < 2 {
        return;
    }
    let objects: Vec<usize> = items
        .iter()
        .copied()
        .filter(|&c| doc.nodes[c].kind == Kind::Object)
        .collect();
    if objects.len() * 5 < items.len() * 4 {
        return;
    }
    let Some(field) = FIELDS
        .iter()
        .copied()
        .find(|f| unique_field(doc, &objects, f))
    else {
        return;
    };
    let path = String::from_utf8_lossy(path).into_owned();
    if !out.iter().any(|s| s.path == path) {
        out.push(Suggestion { path, field });
    }
}

/// Whether every object has a live member `field` and their values are
/// pairwise distinct (by semantic hash). Keys are compared by their stored
/// 64-bit hash first, so most members are rejected without decoding.
fn unique_field(doc: &Document, objects: &[usize], field: &str) -> bool {
    let want = crate::hash::string_hash(field.as_bytes()) as u64;
    let is_field = |m: usize| {
        let key = doc.nodes[m].key;
        doc.keys[key as usize].hash64 == want && doc.key_decoded(key).as_ref() == field.as_bytes()
    };
    let mut seen: FixedMap<u128, ()> = fixed_map(objects.len());
    for &o in objects {
        let Some(member) = doc.live_children(o).find(|&m| is_field(m)) else {
            return false;
        };
        if seen.insert(doc.nodes[member].hash128(), ()).is_some() {
            return false;
        }
    }
    true
}

/// `[{"path": "...", "field": "..."}, …]`.
pub fn to_json(list: &[Suggestion]) -> String {
    let mut out = String::from("[");
    for (k, s) in list.iter().enumerate() {
        if k > 0 {
            out.push(',');
        }
        out.push_str("{\"path\":");
        json::push_string(&mut out, s.path.as_bytes());
        out.push_str(",\"field\":");
        json::push_string(&mut out, s.field.as_bytes());
        out.push('}');
    }
    out.push(']');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn suggest(src: &str) -> Vec<(String, &'static str)> {
        suggestions(&Document::parse(src.as_bytes()))
            .into_iter()
            .map(|s| (s.path, s.field))
            .collect()
    }

    #[test]
    fn keyed_arrays_are_suggested_once_per_generalized_path() {
        let src = r#"{"items":[{"id":1},{"id":2}],
            "groups":[{"members":[{"_id":"a","id":1},{"_id":"b","id":1}]},
                      {"members":[{"_id":"c"},{"_id":"d"}]}],
            "weird key":[{"uuid":"x"},{"uuid":"y"},5,{"uuid":"z"},{"uuid":"w"}]}"#;
        assert_eq!(
            suggest(src),
            vec![
                ("$.items".into(), "id"),
                ("$.groups[*].members".into(), "_id"),
                ("$[\"weird key\"]".into(), "uuid"),
            ]
        );
    }

    #[test]
    fn rejects_duplicates_missing_fields_and_mostly_scalars() {
        assert!(suggest(r#"[{"id":1},{"id":1}]"#).is_empty());
        assert!(suggest(r#"[{"id":1},{"x":1}]"#).is_empty());
        assert!(suggest(r#"[{"id":1},{"id":2},3]"#).is_empty());
        assert!(suggest(r#"[{"id":1}]"#).is_empty());
        assert!(suggest(r#"{"a":"#).is_empty());
        // Respelled numbers are the same value.
        assert!(suggest(r#"[{"id":1},{"id":1.0}]"#).is_empty());
        // A shadowed duplicate id is ignored; the last one counts.
        assert_eq!(
            suggest(r#"[{"id":1,"id":2},{"id":1}]"#),
            vec![("$".into(), "id")]
        );
    }

    #[test]
    fn json_output() {
        let list = vec![Suggestion {
            path: "$[\"a\"]".into(),
            field: "id",
        }];
        assert_eq!(to_json(&list), r#"[{"path":"$[\"a\"]","field":"id"}]"#);
    }
}
