//! Key rules (SPEC §10.7): rules compiled once per options change, item
//! identities, display labels (§12.2) and the keyed/unkeyed split with
//! duplicate detection (W004).

use super::hasher::{FixedMap, fixed_map};
use crate::diag;
use crate::hash;
use crate::options::{KeyRule, KeySpec};
use crate::path::{ConcreteStep, PathPattern};
use crate::tape::{Document, Kind};

/// Characters of a key value shown in a display label (SPEC §12.2).
pub(crate) const LABEL_VALUE_CHARS: usize = 40;

/// A key field name with its precomputed hashes.
#[derive(Clone, Debug)]
struct FieldName {
    name: Vec<u8>,
    /// Low 64 bits of `key_hash`, compared with `KeyEntry::hash64` first.
    hash64: u64,
    /// `H('S' ‖ name)` (SPEC §8.2).
    key_hash: u128,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Field,
    Composite,
    FirstOf,
}

/// A key rule ready for matching.
#[derive(Clone, Debug)]
pub(crate) struct CompiledRule {
    pattern: PathPattern,
    mode: Mode,
    fields: Vec<FieldName>,
}

/// Compiles the rules of a [`crate::DiffOptions`].
pub(crate) fn compile(rules: &[KeyRule]) -> Vec<CompiledRule> {
    rules.iter().map(compile_rule).collect()
}

fn compile_rule(rule: &KeyRule) -> CompiledRule {
    let (mode, names): (Mode, Vec<&[u8]>) = match &rule.key {
        KeySpec::Field(f) => (Mode::Field, vec![f.as_slice()]),
        KeySpec::Composite(fs) => (Mode::Composite, fs.iter().map(Vec::as_slice).collect()),
        KeySpec::FirstOf(fs) => (Mode::FirstOf, fs.iter().map(Vec::as_slice).collect()),
    };
    let fields = names
        .into_iter()
        .map(|name| {
            let key_hash = hash::string_hash(name);
            FieldName {
                name: name.to_vec(),
                hash64: key_hash as u64,
                key_hash,
            }
        })
        .collect();
    CompiledRule {
        pattern: rule.path.clone(),
        mode,
        fields,
    }
}

/// The first rule whose pattern matches `path` (first matching rule wins).
pub(crate) fn find_rule(rules: &[CompiledRule], path: &[ConcreteStep<'_>]) -> Option<usize> {
    rules.iter().position(|r| r.pattern.matches(path))
}

/// The non-shadowed member of object `obj` named `field`. Ignored members
/// count on purpose (SPEC §11.1): an ignored key field still identifies its
/// item, and its subtree keeps its raw hash because Apply never enters it.
fn member(doc: &Document, obj: usize, field: &FieldName) -> Option<usize> {
    doc.live_children(obj).find(|&c| {
        let key = doc.nodes[c].key;
        doc.keys[key as usize].hash64 == field.hash64 && *doc.key_decoded(key) == *field.name
    })
}

impl CompiledRule {
    /// The identity of array item `node`, or `None` if it is unkeyed: not an
    /// object, or missing the required field(s). Identities come from value
    /// hashes, never from tolerance (SPEC §10.7).
    pub(crate) fn identity(&self, doc: &Document, node: usize) -> Option<u128> {
        if doc.nodes[node].kind != Kind::Object {
            return None;
        }
        match self.mode {
            Mode::Field => member(doc, node, &self.fields[0]).map(|v| doc.nodes[v].hash128()),
            Mode::Composite => self.composite(doc, node),
            Mode::FirstOf => {
                let (field, v) = self.first_present(doc, node)?;
                Some(first_of_identity(field.key_hash, doc.nodes[v].hash128()))
            }
        }
    }

    /// `H('C' ‖ k as u64 LE ‖ v₁.hash ‖ … ‖ vₖ.hash)`, hashes as 16 bytes LE.
    fn composite(&self, doc: &Document, node: usize) -> Option<u128> {
        let mut buf = Vec::with_capacity(9 + 16 * self.fields.len());
        buf.push(b'C');
        buf.extend_from_slice(&(self.fields.len() as u64).to_le_bytes());
        for field in &self.fields {
            let v = member(doc, node, field)?;
            buf.extend_from_slice(&doc.nodes[v].hash128().to_le_bytes());
        }
        Some(hash::h(&buf))
    }

    fn first_present(&self, doc: &Document, node: usize) -> Option<(&FieldName, usize)> {
        self.fields
            .iter()
            .find_map(|f| member(doc, node, f).map(|v| (f, v)))
    }

    /// The display label of keyed item `node` (the text inside the brackets,
    /// SPEC §12.2): `id=1`, `type="a",id=1` or, for `FirstOf`, the field
    /// that is present.
    pub(crate) fn label(&self, doc: &Document, node: usize) -> String {
        let shown: Vec<(&FieldName, usize)> = match self.mode {
            Mode::FirstOf => self.first_present(doc, node).into_iter().collect(),
            Mode::Field | Mode::Composite => self
                .fields
                .iter()
                .filter_map(|f| member(doc, node, f).map(|v| (f, v)))
                .collect(),
        };
        let mut out = String::new();
        for (k, (field, v)) in shown.into_iter().enumerate() {
            if k > 0 {
                out.push(',');
            }
            out.push_str(&String::from_utf8_lossy(&field.name));
            out.push('=');
            let raw = doc.raw(&doc.nodes[v]);
            // A character takes at most 4 bytes: keep huge values O(1).
            let head = &raw[..raw.len().min((LABEL_VALUE_CHARS + 1) * 4)];
            out.push_str(&diag::truncate_display(head, LABEL_VALUE_CHARS));
        }
        out
    }
}

/// `H('F' ‖ key_hash(16 bytes LE) ‖ value.hash(16 bytes LE))`.
fn first_of_identity(key_hash: u128, value_hash: u128) -> u128 {
    let mut buf = [0u8; 33];
    buf[0] = b'F';
    buf[1..17].copy_from_slice(&key_hash.to_le_bytes());
    buf[17..33].copy_from_slice(&value_hash.to_le_bytes());
    hash::h(&buf)
}

/// One side of a keyed array, split into keyed and unkeyed items.
pub(crate) struct Split {
    /// Per item: whether it is keyed (duplicates are not).
    pub keyed: Vec<bool>,
    /// Identity → position of its (first) keyed item.
    pub first: FixedMap<u128, u32>,
    /// Positions of each duplicated identity (first occurrence first), in
    /// the order the duplicates were found.
    pub duplicates: Vec<Vec<u32>>,
}

/// Splits `items` (node indices) by `rule` (SPEC §10.7 steps 1–2).
pub(crate) fn split(rule: &CompiledRule, doc: &Document, items: &[u32]) -> Split {
    let mut keyed = vec![false; items.len()];
    let mut first = fixed_map::<u128, u32>(items.len());
    let mut groups = fixed_map::<u128, usize>(0);
    let mut duplicates: Vec<Vec<u32>> = Vec::new();
    for (pos, &node) in items.iter().enumerate() {
        let Some(id) = rule.identity(doc, node as usize) else {
            continue;
        };
        let pos = pos as u32;
        let Some(&at) = first.get(&id) else {
            first.insert(id, pos);
            keyed[pos as usize] = true;
            continue;
        };
        match groups.get(&id) {
            Some(&g) => duplicates[g].push(pos),
            None => {
                groups.insert(id, duplicates.len());
                duplicates.push(vec![at, pos]);
            }
        }
    }
    Split {
        keyed,
        first,
        duplicates,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DiffOptions;

    fn rule(key: &str) -> CompiledRule {
        let opts = DiffOptions::parse(&format!(r#"{{"arrayKeys":[{{"path":"$","key":{key}}}]}}"#))
            .unwrap();
        compile(&opts.array_keys).remove(0)
    }

    fn ids(rule: &CompiledRule, text: &str) -> Vec<Option<u128>> {
        let doc = Document::parse(text.as_bytes());
        doc.children(0).map(|c| rule.identity(&doc, c)).collect()
    }

    #[test]
    fn field_identities_follow_value_hashes() {
        let r = rule(r#"{"type":"field","fields":["id"]}"#);
        let v = ids(
            &r,
            r#"[{"id":1},{"id":1.0},{"id":"1"},{"x":1},1,[1],{"id":true},{"id":null},{"id":{"a":[1]}},{"id":[1]}]"#,
        );
        assert_eq!(v[0], v[1]);
        assert_ne!(v[0], v[2]);
        assert_eq!(v[3], None);
        assert_eq!(v[4], None);
        assert_eq!(v[5], None);
        assert!(v[6..].iter().all(Option::is_some));
        assert_ne!(v[8], v[9]);
    }

    #[test]
    fn composite_and_first_of_identities() {
        let c = rule(r#"{"type":"composite","fields":["t","id"]}"#);
        let v = ids(
            &c,
            r#"[{"t":"a","id":1},{"id":1,"t":"a"},{"t":"b","id":1},{"t":"a"}]"#,
        );
        assert_eq!(v[0], v[1]);
        assert_ne!(v[0], v[2]);
        assert_eq!(v[3], None);
        let f = rule(r#"{"type":"firstOf","fields":["id","_id"]}"#);
        let v = ids(&f, r#"[{"id":1},{"_id":1},{"_id":1,"id":1},{"x":1}]"#);
        assert_ne!(v[0], v[1]);
        assert_eq!(v[0], v[2]);
        assert_eq!(v[3], None);
    }

    #[test]
    fn shadowed_key_fields_are_not_used() {
        let r = rule(r#"{"type":"field","fields":["id"]}"#);
        let v = ids(&r, r#"[{"id":1,"id":2},{"id":2}]"#);
        assert_eq!(v[0], v[1]);
    }

    #[test]
    fn labels() {
        let doc = Document::parse(
            br#"[{"id":"0123456789012345678901234567890123456789X"},{"t":"a","id":1},{"_id":7}]"#,
        );
        let items: Vec<usize> = doc.children(0).collect();
        let r = rule(r#"{"type":"field","fields":["id"]}"#);
        assert_eq!(
            r.label(&doc, items[0]),
            "id=\"012345678901234567890123456789012345678…"
        );
        let c = rule(r#"{"type":"composite","fields":["t","id"]}"#);
        assert_eq!(c.label(&doc, items[1]), "t=\"a\",id=1");
        let f = rule(r#"{"type":"firstOf","fields":["id","_id"]}"#);
        assert_eq!(f.label(&doc, items[2]), "_id=7");
    }

    #[test]
    fn split_marks_later_duplicates_unkeyed() {
        let r = rule(r#"{"type":"field","fields":["id"]}"#);
        let doc = Document::parse(br#"[{"id":1},{"id":2},{"id":1.0},3,{"id":1},{"id":2}]"#);
        let items: Vec<u32> = doc.children(0).map(|c| c as u32).collect();
        let s = split(&r, &doc, &items);
        assert_eq!(s.keyed, vec![true, true, false, false, false, false]);
        assert_eq!(s.duplicates, vec![vec![0, 2, 4], vec![1, 5]]);
    }
}
