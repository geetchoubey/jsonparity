//! Concrete paths (the diff's path arena, SPEC §10.1) with their JSON Pointer
//! and display forms (SPEC §12.2), and path patterns (SPEC §11.2).

use crate::json;
use crate::tape::Document;
use std::fmt::Write as _;

// ----- concrete paths --------------------------------------------------------------

/// One step of a concrete path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Segment {
    /// The root sentinel (only entry 0 of an arena).
    Root,
    /// An object member; the index into that side's key table.
    Key(u32),
    /// A positional array item.
    Index(u32),
    /// An array item matched by a key rule (SPEC §10.7). `identity` indexes
    /// the arena's label table, which holds the display text inside the
    /// brackets (`id=1`).
    Keyed { index: u32, identity: u32 },
}

/// An arena entry: the parent entry and the last segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PathEntry {
    pub parent: u32,
    pub segment: Segment,
}

/// The id of the root path in every arena.
pub const ROOT_PATH: u32 = 0;

/// Paths of one side, as `(parent, segment)` entries. Grows only when the
/// diff descends into a differing pair or reports an op.
#[derive(Clone, Debug)]
pub struct PathArena {
    entries: Vec<PathEntry>,
    labels: Vec<String>,
}

impl Default for PathArena {
    fn default() -> Self {
        PathArena::new()
    }
}

impl PathArena {
    pub fn new() -> PathArena {
        PathArena {
            entries: vec![PathEntry {
                parent: u32::MAX,
                segment: Segment::Root,
            }],
            labels: Vec::new(),
        }
    }

    /// Appends a child path and returns its id.
    pub fn push(&mut self, parent: u32, segment: Segment) -> u32 {
        let id = self.entries.len() as u32;
        self.entries.push(PathEntry { parent, segment });
        id
    }

    /// Stores the display label of a keyed item and returns its id.
    pub fn add_label(&mut self, label: String) -> u32 {
        let id = self.labels.len() as u32;
        self.labels.push(label);
        id
    }

    pub fn entry(&self, id: u32) -> PathEntry {
        self.entries[id as usize]
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Segments from the root down to `id` (the root sentinel excluded).
    pub fn segments(&self, mut id: u32) -> Vec<Segment> {
        let mut out = Vec::new();
        while id != ROOT_PATH {
            let e = self.entries[id as usize];
            out.push(e.segment);
            id = e.parent;
        }
        out.reverse();
        out
    }

    /// RFC 6901 pointer of `id`, as WTF-8 bytes (`""` for the root).
    pub fn pointer(&self, id: u32, doc: &Document) -> Vec<u8> {
        let mut out = Vec::new();
        for seg in self.segments(id) {
            out.push(b'/');
            match seg {
                Segment::Key(k) => push_pointer_key(&mut out, &doc.key_decoded(k)),
                Segment::Index(index) | Segment::Keyed { index, .. } => {
                    out.extend_from_slice(index.to_string().as_bytes())
                }
                Segment::Root => {}
            }
        }
        out
    }

    /// Display path of `id` (SPEC §12.2), as WTF-8 bytes (`$` for the root).
    pub fn display(&self, id: u32, doc: &Document) -> Vec<u8> {
        let mut out = vec![b'$'];
        for seg in self.segments(id) {
            match seg {
                Segment::Key(k) => push_display_key(&mut out, &doc.key_decoded(k)),
                Segment::Index(index) => out.extend_from_slice(format!("[{index}]").as_bytes()),
                Segment::Keyed { identity, .. } => {
                    out.push(b'[');
                    out.extend_from_slice(self.labels[identity as usize].as_bytes());
                    out.push(b']');
                }
                Segment::Root => {}
            }
        }
        out
    }
}

fn push_pointer_key(out: &mut Vec<u8>, key: &[u8]) {
    for &b in key {
        match b {
            b'~' => out.extend_from_slice(b"~0"),
            b'/' => out.extend_from_slice(b"~1"),
            _ => out.push(b),
        }
    }
}

/// `name := [A-Za-z_$][A-Za-z0-9_$-]*` (SPEC §11.2).
pub fn is_name(key: &[u8]) -> bool {
    let Some((&first, rest)) = key.split_first() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == b'_' || first == b'$')
        && rest
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$' | b'-'))
}

pub(crate) fn push_display_key(out: &mut Vec<u8>, key: &[u8]) {
    if is_name(key) {
        out.push(b'.');
        out.extend_from_slice(key);
        return;
    }
    let mut literal = String::from("[");
    json::push_string(&mut literal, key);
    literal.push(']');
    out.extend_from_slice(literal.as_bytes());
}

// ----- path patterns (SPEC §11.2) ----------------------------------------------------

/// What one pattern step matches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StepMatch {
    /// `.name` or `["s"]`: the key with these decoded (WTF-8) bytes.
    Key(Vec<u8>),
    /// `.*`
    AnyKey,
    /// `[n]` (A-side position).
    Index(u32),
    /// `[*]`
    AnyIndex,
}

/// One pattern step; `descendant` is set for the `..X` forms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatternStep {
    pub descendant: bool,
    pub matcher: StepMatch,
}

/// A compiled path pattern, matched against concrete paths with
/// [`PathPattern::matches`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathPattern {
    pub source: Vec<u8>,
    pub steps: Vec<PatternStep>,
}

/// A pattern syntax error: 1-based character position and reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatternError {
    pub at: usize,
    pub reason: &'static str,
}

impl PatternError {
    /// The O001 message (SPEC §18).
    pub fn message(&self) -> String {
        let mut s = String::new();
        let _ = write!(
            s,
            "Invalid path pattern at character {}: {}",
            self.at, self.reason
        );
        s
    }
}

struct PatternParser<'a> {
    s: &'a [u8],
    i: usize,
}

impl PatternParser<'_> {
    fn err(&self, reason: &'static str) -> PatternError {
        let chars = self.s[..self.i.min(self.s.len())]
            .iter()
            .filter(|&&b| b & 0xC0 != 0x80)
            .count();
        PatternError {
            at: chars + 1,
            reason,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn eat(&mut self, b: u8) -> bool {
        let hit = self.peek() == Some(b);
        self.i += usize::from(hit);
        hit
    }

    fn expect(&mut self, b: u8, reason: &'static str) -> Result<(), PatternError> {
        if self.eat(b) {
            Ok(())
        } else {
            Err(self.err(reason))
        }
    }

    fn step(&mut self) -> Result<PatternStep, PatternError> {
        match self.peek() {
            Some(b'.') => {
                self.i += 1;
                let descendant = self.eat(b'.');
                if descendant && self.peek() == Some(b'[') {
                    return self.bracket(true);
                }
                let matcher = self.dot_body()?;
                Ok(PatternStep {
                    descendant,
                    matcher,
                })
            }
            Some(b'[') => self.bracket(false),
            _ => Err(self.err("expected '.' or '['")),
        }
    }

    fn dot_body(&mut self) -> Result<StepMatch, PatternError> {
        if self.eat(b'*') {
            return Ok(StepMatch::AnyKey);
        }
        let start = self.i;
        let first_ok = self
            .peek()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_' || b == b'$');
        if !first_ok {
            return Err(self.err("expected a name or '*'"));
        }
        while self
            .peek()
            .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$' | b'-'))
        {
            self.i += 1;
        }
        Ok(StepMatch::Key(self.s[start..self.i].to_vec()))
    }

    fn bracket(&mut self, descendant: bool) -> Result<PatternStep, PatternError> {
        self.i += 1;
        let matcher = match self.peek() {
            Some(b'*') => {
                self.i += 1;
                StepMatch::AnyIndex
            }
            Some(b'"') => StepMatch::Key(self.string()?),
            Some(b'0'..=b'9') if descendant => {
                return Err(self.err("an index cannot follow '..'"));
            }
            Some(b'0'..=b'9') => StepMatch::Index(self.index()?),
            _ => return Err(self.err("expected '*', a string or an index")),
        };
        self.expect(b']', "expected ']'")?;
        Ok(PatternStep {
            descendant,
            matcher,
        })
    }

    fn string(&mut self) -> Result<Vec<u8>, PatternError> {
        let start = self.i;
        let mut j = start + 1;
        while j < self.s.len() && self.s[j] != b'"' {
            j += if self.s[j] == b'\\' { 2 } else { 1 };
        }
        if j >= self.s.len() {
            return Err(self.err("unterminated string"));
        }
        let literal = &self.s[start..=j];
        let doc = Document::parse(literal);
        if doc.root().is_none() {
            return Err(self.err("invalid string literal"));
        }
        self.i = j + 1;
        Ok(crate::strings::decode(&literal[1..literal.len() - 1]))
    }

    fn index(&mut self) -> Result<u32, PatternError> {
        let start = self.i;
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.i += 1;
        }
        let digits = &self.s[start..self.i];
        if digits.len() > 1 && digits[0] == b'0' {
            self.i = start;
            return Err(self.err("index has a leading zero"));
        }
        std::str::from_utf8(digits)
            .ok()
            .and_then(|d| d.parse::<u32>().ok())
            .ok_or_else(|| {
                self.i = start;
                self.err("index out of range")
            })
    }
}

/// One step of a concrete path as seen by pattern matching: an object key
/// (decoded bytes) or an array position. Keyed items count as positions
/// (SPEC §11.2: `[n]` is the A-side position).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConcreteStep<'a> {
    Key(std::borrow::Cow<'a, [u8]>),
    Index(u32),
}

impl PathArena {
    /// The concrete steps of `id`, keys decoded from `doc`.
    pub fn concrete<'d>(&self, id: u32, doc: &'d Document) -> Vec<ConcreteStep<'d>> {
        self.segments(id)
            .into_iter()
            .filter_map(|seg| match seg {
                Segment::Key(k) => Some(ConcreteStep::Key(doc.key_decoded(k))),
                Segment::Index(index) | Segment::Keyed { index, .. } => {
                    Some(ConcreteStep::Index(index))
                }
                Segment::Root => None,
            })
            .collect()
    }
}

impl StepMatch {
    fn accepts(&self, step: &ConcreteStep<'_>) -> bool {
        match (self, step) {
            (StepMatch::Key(name), ConcreteStep::Key(key)) => name.as_slice() == key.as_ref(),
            (StepMatch::AnyKey, ConcreteStep::Key(_))
            | (StepMatch::AnyIndex, ConcreteStep::Index(_)) => true,
            (StepMatch::Index(n), ConcreteStep::Index(i)) => n == i,
            _ => false,
        }
    }
}

impl PathPattern {
    /// Parses a pattern (decoded WTF-8 text).
    pub fn parse(src: &[u8]) -> Result<PathPattern, PatternError> {
        let mut p = PatternParser { s: src, i: 0 };
        p.expect(b'$', "a pattern starts with '$'")?;
        let mut steps = Vec::new();
        while p.i < src.len() {
            steps.push(p.step()?);
        }
        Ok(PathPattern {
            source: src.to_vec(),
            steps,
        })
    }

    /// Whether the last step names object keys (`.name`, `["s"]`, `.*` or
    /// their `..` forms), as ignore patterns require (SPEC §11.1).
    pub fn ends_with_key(&self) -> bool {
        self.steps
            .last()
            .is_some_and(|s| matches!(s.matcher, StepMatch::Key(_) | StepMatch::AnyKey))
    }

    /// Whether the pattern consumes the whole of `path` (SPEC §11.2): a
    /// dynamic program over (pattern step, path step), O(|pattern| · |path|).
    /// `row[j]` says whether the steps seen so far match the first `j` path
    /// steps.
    pub fn matches(&self, path: &[ConcreteStep<'_>]) -> bool {
        let mut row = vec![false; path.len() + 1];
        row[0] = true;
        let mut next = vec![false; path.len() + 1];
        for step in &self.steps {
            next[0] = false;
            // For `..X`: some prefix `k <= j` was matched by the steps before.
            let mut reach = false;
            for (j, concrete) in path.iter().enumerate() {
                reach |= row[j];
                let before = if step.descendant { reach } else { row[j] };
                next[j + 1] = before && step.matcher.accepts(concrete);
            }
            std::mem::swap(&mut row, &mut next);
            if !row.contains(&true) {
                return false;
            }
        }
        row[path.len()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_and_display() {
        let doc = Document::parse(br#"{"a/b~":{"x":[0,{"ok":1}]},"n m":1}"#);
        let mut arena = PathArena::new();
        let k_ab = 0;
        let k_x = 1;
        let p1 = arena.push(ROOT_PATH, Segment::Key(k_ab));
        let p2 = arena.push(p1, Segment::Key(k_x));
        let p3 = arena.push(p2, Segment::Index(1));
        assert_eq!(arena.pointer(p3, &doc), b"/a~1b~0/x/1");
        assert_eq!(arena.display(p3, &doc), br#"$["a/b~"].x[1]"#);
        assert_eq!(arena.pointer(ROOT_PATH, &doc), b"");
        assert_eq!(arena.display(ROOT_PATH, &doc), b"$");
        let label = arena.add_label("id=1".into());
        let p4 = arena.push(
            p2,
            Segment::Keyed {
                index: 0,
                identity: label,
            },
        );
        assert_eq!(arena.display(p4, &doc), br#"$["a/b~"].x[id=1]"#);
        assert_eq!(arena.pointer(p4, &doc), b"/a~1b~0/x/0");
    }

    #[test]
    fn patterns_parse() {
        let p = PathPattern::parse(br#"$.data[*].children..users["a.b"][3]..*..[*]"#).unwrap();
        assert_eq!(p.steps.len(), 8);
        assert_eq!(p.steps[4].matcher, StepMatch::Key(b"a.b".to_vec()));
        assert!(p.steps[3].descendant);
        assert_eq!(p.steps[5].matcher, StepMatch::Index(3));
        assert!(PathPattern::parse(b"$").unwrap().steps.is_empty());
        for (bad, at) in [
            (&b"items"[..], 1),
            (b"$.", 3),
            (b"$[01]", 3),
            (b"$..[0]", 5),
            (b"$[\"x]", 3),
            (b"$.a b", 4),
            (b"$[*", 4),
        ] {
            let e = PathPattern::parse(bad).unwrap_err();
            assert_eq!(e.at, at, "{:?}: {e:?}", String::from_utf8_lossy(bad));
        }
    }

    fn k(s: &str) -> ConcreteStep<'static> {
        ConcreteStep::Key(std::borrow::Cow::Owned(s.as_bytes().to_vec()))
    }

    fn i(n: u32) -> ConcreteStep<'static> {
        ConcreteStep::Index(n)
    }

    fn matches(pattern: &str, path: &[ConcreteStep<'_>]) -> bool {
        PathPattern::parse(pattern.as_bytes())
            .unwrap()
            .matches(path)
    }

    fn check(cases: &[(&str, Vec<ConcreteStep<'_>>, bool)]) {
        for (pattern, path, expected) in cases {
            assert_eq!(matches(pattern, path), *expected, "{pattern} vs {path:?}");
        }
    }

    #[test]
    fn exact_steps_match_whole_paths_only() {
        let cases: Vec<(&str, Vec<ConcreteStep<'_>>, bool)> = vec![
            ("$", vec![], true),
            ("$", vec![k("items")], false),
            ("$.items", vec![k("items")], true),
            ("$.items", vec![], false),
            ("$.items", vec![k("items"), i(0)], false),
            ("$.items[0]", vec![k("items")], false),
            ("$.a", vec![k("b")], false),
            (r#"$["a.b"]"#, vec![k("a.b")], true),
            (
                "$.data[*].children",
                vec![k("data"), i(7), k("children")],
                true,
            ),
            (
                "$.data[*].children",
                vec![k("data"), k("x"), k("children")],
                false,
            ),
            ("$.*", vec![k("anything")], true),
            ("$.*", vec![i(0)], false),
            ("$[*]", vec![k("x")], false),
            ("$[2]", vec![i(2)], true),
            ("$[2]", vec![i(3)], false),
        ];
        check(&cases);
    }

    #[test]
    fn descendant_steps() {
        // `..X`: zero or more steps of any kind, then a step matching X.
        let cases: Vec<(&str, Vec<ConcreteStep<'_>>, bool)> = vec![
            ("$..users", vec![k("users")], true),
            ("$..users", vec![k("a"), i(3), k("users")], true),
            ("$..users", vec![k("users"), k("x")], false),
            ("$..users", vec![], false),
            (r#"$..["x y"].z"#, vec![k("q"), k("x y"), k("z")], true),
            (r#"$..["x y"].z"#, vec![k("x y"), k("q"), k("z")], false),
            ("$..users..users", vec![k("users"), k("users")], true),
            ("$..users..users", vec![k("users"), i(1), k("users")], true),
            ("$..users..users", vec![k("users")], false),
            ("$..[*]", vec![k("a"), i(0)], true),
            ("$..[*]", vec![k("a")], false),
            ("$..*", vec![i(0), k("a")], true),
            ("$.a..b[*]", vec![k("a"), k("c"), k("b"), i(4)], true),
            ("$.a..b[*]", vec![k("c"), k("a"), k("b"), i(4)], false),
        ];
        check(&cases);
    }

    #[test]
    fn concrete_paths_use_a_positions_for_keyed_items() {
        let doc = Document::parse(br#"{"items":[{"tags":[]}]}"#);
        let mut arena = PathArena::new();
        let items = arena.push(ROOT_PATH, Segment::Key(0));
        let label = arena.add_label("id=1".into());
        let item = arena.push(
            items,
            Segment::Keyed {
                index: 5,
                identity: label,
            },
        );
        let tags = arena.push(item, Segment::Key(1));
        let path = arena.concrete(tags, &doc);
        assert_eq!(path, vec![k("items"), i(5), k("tags")]);
        assert!(matches("$.items[5].tags", &path));
        assert!(matches("$.items[*].tags", &path));
    }
}
