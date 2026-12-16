//! Diff options (SPEC §11.1), read from JSON with the engine's own parser.
//!
//! Wire format (all members optional, unknown members ignored; `""` means
//! the defaults):
//!
//! ```json
//! {
//!   "arrayKeys": [
//!     { "path": "$.items", "key": { "type": "field", "fields": ["id"] } },
//!     { "path": "$..users", "key": { "type": "firstOf", "fields": ["id", "_id"] } }
//!   ],
//!   "numberTolerance": { "mode": "abs", "epsilon": 1e-9 },
//!   "ignore": ["$..updatedAt", "$.meta.requestId"]
//! }
//! ```

use crate::diag::{Code, Diagnostic, LineIndex};
pub use crate::ignore::MAX_IGNORE;
use crate::path::{PathPattern, PatternError};
use crate::strings;
use crate::tape::{Document, Kind};

/// Maximum number of key rules (O004).
pub const MAX_RULES: usize = 64;

/// Number tolerance (SPEC §10.6).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tolerance {
    Abs(f64),
    Rel(f64),
}

/// How keyed array items are identified (SPEC §10.7). Field names are
/// decoded WTF-8 bytes, so any JSON key can be named.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeySpec {
    Field(Vec<u8>),
    Composite(Vec<Vec<u8>>),
    FirstOf(Vec<Vec<u8>>),
}

/// One array key rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyRule {
    pub path: PathPattern,
    pub key: KeySpec,
}

/// Options for one diff.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiffOptions {
    /// First matching rule wins; at most [`MAX_RULES`].
    pub array_keys: Vec<KeyRule>,
    pub number_tolerance: Option<Tolerance>,
    /// Ignore patterns (SPEC §11.1), each ending with a key step; at most
    /// [`MAX_IGNORE`].
    pub ignore: Vec<PathPattern>,
}

/// The O001 reason for an ignore pattern that ends with an index step.
pub const IGNORE_END_REASON: &str = "an ignore pattern must end with a key step";

/// The O001 error for ignore pattern `src` (decoded), if it is invalid.
pub fn ignore_pattern(src: &[u8]) -> Result<PathPattern, PatternError> {
    let pattern = PathPattern::parse(src)?;
    if pattern.ends_with_key() {
        return Ok(pattern);
    }
    let chars = src.iter().filter(|&&b| b & 0xC0 != 0x80).count();
    Err(PatternError {
        at: chars + 1,
        reason: IGNORE_END_REASON,
    })
}

struct Reader<'a> {
    doc: &'a Document,
    lines: LineIndex,
    errors: Vec<Diagnostic>,
}

impl Reader<'_> {
    fn report(&mut self, code: Code, node: usize, message: String) {
        let offset = self.doc.nodes[node].span_start as usize;
        let (line, col) = self.lines.locate(&self.doc.src, offset);
        self.errors.push(Diagnostic {
            code,
            severity: code.severity(),
            message,
            offset: offset as u32,
            line,
            col,
            related: None,
            hint: None,
        });
    }

    fn kind(&self, node: usize) -> Kind {
        self.doc.nodes[node].kind
    }

    /// The member `name` of object `node`, if present.
    fn member(&self, node: usize, name: &[u8]) -> Option<usize> {
        self.doc
            .live_children(node)
            .find(|&c| *self.doc.key_decoded(self.doc.nodes[c].key) == *name)
    }

    fn string(&self, node: usize) -> Option<Vec<u8>> {
        if self.kind(node) != Kind::String {
            return None;
        }
        let raw = self.doc.raw(&self.doc.nodes[node]);
        Some(strings::decode(&raw[1..raw.len() - 1]))
    }

    fn number(&self, node: usize) -> Option<f64> {
        if self.kind(node) != Kind::Number {
            return None;
        }
        std::str::from_utf8(self.doc.raw(&self.doc.nodes[node]))
            .ok()?
            .parse()
            .ok()
    }

    fn tolerance(&mut self, node: usize) -> Option<Tolerance> {
        if self.kind(node) == Kind::Null {
            return None;
        }
        let parsed = self.try_tolerance(node);
        if parsed.is_none() {
            self.report(Code::O003, node, o003());
        }
        parsed
    }

    fn try_tolerance(&self, node: usize) -> Option<Tolerance> {
        if self.kind(node) != Kind::Object {
            return None;
        }
        let mode = self.string(self.member(node, b"mode")?)?;
        let eps = self.number(self.member(node, b"epsilon")?)?;
        if !eps.is_finite() || eps <= 0.0 {
            return None;
        }
        match mode.as_slice() {
            b"abs" => Some(Tolerance::Abs(eps)),
            b"rel" => Some(Tolerance::Rel(eps)),
            _ => None,
        }
    }

    fn rules(&mut self, node: usize) -> Vec<KeyRule> {
        if self.kind(node) != Kind::Array {
            self.report(Code::O002, node, o002());
            return Vec::new();
        }
        let items: Vec<usize> = self.doc.live_children(node).collect();
        if items.len() > MAX_RULES {
            self.report(Code::O004, node, o004());
        }
        items.into_iter().filter_map(|i| self.rule(i)).collect()
    }

    fn ignore(&mut self, node: usize) -> Vec<PathPattern> {
        if self.kind(node) != Kind::Array {
            self.report(Code::O001, node, o001_ignore());
            return Vec::new();
        }
        let items: Vec<usize> = self.doc.live_children(node).collect();
        if items.len() > MAX_IGNORE {
            self.report(Code::O005, node, o005());
        }
        items
            .into_iter()
            .filter_map(|i| self.ignore_item(i))
            .collect()
    }

    fn ignore_item(&mut self, node: usize) -> Option<PathPattern> {
        let Some(text) = self.string(node) else {
            self.report(Code::O001, node, o001_ignore());
            return None;
        };
        match ignore_pattern(&text) {
            Ok(pattern) => Some(pattern),
            Err(e) => {
                self.report(Code::O001, node, e.message());
                None
            }
        }
    }

    fn rule(&mut self, node: usize) -> Option<KeyRule> {
        if self.kind(node) != Kind::Object {
            self.report(Code::O002, node, o002());
            return None;
        }
        let path = self.rule_path(node);
        let key = self.rule_key(node);
        Some(KeyRule {
            path: path?,
            key: key?,
        })
    }

    fn rule_path(&mut self, node: usize) -> Option<PathPattern> {
        let Some(p) = self.member(node, b"path") else {
            let e = PatternError {
                at: 1,
                reason: "missing \"path\"",
            };
            self.report(Code::O001, node, e.message());
            return None;
        };
        let Some(text) = self.string(p) else {
            let e = PatternError {
                at: 1,
                reason: "\"path\" must be a string",
            };
            self.report(Code::O001, p, e.message());
            return None;
        };
        match PathPattern::parse(&text) {
            Ok(pattern) => Some(pattern),
            Err(e) => {
                self.report(Code::O001, p, e.message());
                None
            }
        }
    }

    fn rule_key(&mut self, node: usize) -> Option<KeySpec> {
        let Some(target) = self.member(node, b"key") else {
            self.report(Code::O002, node, o002());
            return None;
        };
        let spec = self.try_key(target);
        if spec.is_none() {
            self.report(Code::O002, target, o002());
        }
        spec
    }

    fn try_key(&self, node: usize) -> Option<KeySpec> {
        if self.kind(node) != Kind::Object {
            return None;
        }
        let ty = self.string(self.member(node, b"type")?)?;
        let list = self.member(node, b"fields")?;
        if self.kind(list) != Kind::Array {
            return None;
        }
        let fields: Option<Vec<Vec<u8>>> = self
            .doc
            .live_children(list)
            .map(|f| self.string(f).filter(|s| !s.is_empty()))
            .collect();
        build_spec(&ty, fields?)
    }
}

fn build_spec(ty: &[u8], mut fields: Vec<Vec<u8>>) -> Option<KeySpec> {
    let multi = (2..=8).contains(&fields.len());
    match ty {
        b"field" if fields.len() == 1 => fields.pop().map(KeySpec::Field),
        b"composite" if multi => Some(KeySpec::Composite(fields)),
        b"firstOf" if multi => Some(KeySpec::FirstOf(fields)),
        _ => None,
    }
}

fn o001_ignore() -> String {
    PatternError {
        at: 1,
        reason: "\"ignore\" must be an array of strings",
    }
    .message()
}

fn o005() -> String {
    "At most 64 ignore patterns".into()
}

fn o002() -> String {
    "Key spec must name 1 field (Field) or 2–8 fields (Composite/FirstOf), each non-empty".into()
}

fn o003() -> String {
    "Tolerance must be a finite number > 0".into()
}

fn o004() -> String {
    "At most 64 array key rules".into()
}

impl DiffOptions {
    /// Parses options JSON. Errors are the parser's diagnostic for malformed
    /// JSON, otherwise O001–O004 (SPEC §11.1).
    pub fn parse(json: &str) -> Result<DiffOptions, Vec<Diagnostic>> {
        if json.trim().is_empty() {
            return Ok(DiffOptions::default());
        }
        let doc = Document::parse(json.as_bytes());
        if doc.root().is_none() {
            return Err(doc.diagnostics);
        }
        let mut r = Reader {
            doc: &doc,
            lines: LineIndex::default(),
            errors: Vec::new(),
        };
        if r.kind(0) != Kind::Object {
            r.report(Code::O002, 0, o002());
            return Err(r.errors);
        }
        let mut opts = DiffOptions::default();
        if let Some(n) = r.member(0, b"arrayKeys") {
            opts.array_keys = r.rules(n);
        }
        if let Some(n) = r.member(0, b"numberTolerance") {
            opts.number_tolerance = r.tolerance(n);
        }
        if let Some(n) = r.member(0, b"ignore") {
            opts.ignore = r.ignore(n);
        }
        if r.errors.is_empty() {
            Ok(opts)
        } else {
            Err(r.errors)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(json: &str) -> Vec<Code> {
        DiffOptions::parse(json)
            .unwrap_err()
            .iter()
            .map(|d| d.code)
            .collect()
    }

    #[test]
    fn parses_full_options() {
        let o = DiffOptions::parse(
            r#"{"arrayKeys":[{"path":"$.items","key":{"type":"field","fields":["id"]}},
                {"path":"$..u","key":{"type":"composite","fields":["t","id"]}}],
                "numberTolerance":{"mode":"rel","epsilon":0.01},"other":1}"#,
        )
        .unwrap();
        assert_eq!(o.array_keys.len(), 2);
        assert_eq!(o.array_keys[0].key, KeySpec::Field(b"id".to_vec()));
        assert_eq!(o.number_tolerance, Some(Tolerance::Rel(0.01)));
        let o = DiffOptions::parse(r#"{"ignore":["$..ts","$[\"\"]","$.items[*].etag","$..*"]}"#)
            .unwrap();
        assert_eq!(o.ignore.len(), 4);
        let e = ignore_pattern(b"$.a[0]").unwrap_err();
        assert_eq!(
            e.message(),
            "Invalid path pattern at character 7: an ignore pattern must end with a key step"
        );
        assert_eq!(DiffOptions::parse("").unwrap(), DiffOptions::default());
        assert_eq!(
            DiffOptions::parse(r#"{"numberTolerance":null}"#).unwrap(),
            DiffOptions::default()
        );
    }

    #[test]
    fn reports_option_codes() {
        assert_eq!(
            codes(r#"{"numberTolerance":{"mode":"abs","epsilon":0}}"#),
            [Code::O003]
        );
        assert_eq!(
            codes(r#"{"numberTolerance":{"mode":"abs","epsilon":1e400}}"#),
            [Code::O003]
        );
        assert_eq!(
            codes(r#"{"numberTolerance":{"mode":"pct","epsilon":1}}"#),
            [Code::O003]
        );
        assert_eq!(
            codes(r#"{"arrayKeys":[{"path":"items","key":{"type":"field","fields":["id"]}}]}"#),
            [Code::O001]
        );
        assert_eq!(
            codes(r#"{"arrayKeys":[{"path":"$","key":{"type":"composite","fields":["id"]}}]}"#),
            [Code::O002]
        );
        assert_eq!(
            codes(r#"{"arrayKeys":[{"path":"$","key":{"type":"field","fields":[""]}}]}"#),
            [Code::O002]
        );
        let rule = r#"{"path":"$","key":{"type":"field","fields":["id"]}}"#;
        let many = vec![rule; 65].join(",");
        assert_eq!(codes(&format!(r#"{{"arrayKeys":[{many}]}}"#)), [Code::O004]);
        assert_eq!(codes("[1]"), [Code::O002]);
        assert_eq!(codes(r#"{"ignore":"$.a"}"#), [Code::O001]);
        assert_eq!(codes(r#"{"ignore":[1]}"#), [Code::O001]);
        assert_eq!(codes(r#"{"ignore":["$"]}"#), [Code::O001]);
        assert_eq!(
            codes(r#"{"ignore":["$.a[0]","$..[*]","$.a[*].b"]}"#),
            [Code::O001, Code::O001]
        );
        let many = vec![r#""$.a""#; 65].join(",");
        assert_eq!(codes(&format!(r#"{{"ignore":[{many}]}}"#)), [Code::O005]);
        assert_eq!(codes("{"), [Code::E001]);
    }
}
