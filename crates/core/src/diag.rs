//! Diagnostics (SPEC §18) and line/column computation (SPEC §7.8).

use std::fmt::Write as _;

/// Maximum number of warnings kept per document; the next one becomes W000.
pub const MAX_WARNINGS: usize = 100;

/// Diagnostic codes (SPEC §18).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Code {
    E001,
    E002,
    E003,
    E004,
    E005,
    E006,
    E007,
    E008,
    E009,
    E010,
    E011,
    E012,
    E013,
    E014,
    E015,
    E016,
    E017,
    E018,
    E019,
    E020,
    E021,
    E022,
    E023,
    E030,
    E900,
    W000,
    W001,
    W002,
    W003,
    W004,
    W005,
    O001,
    O002,
    O003,
    O004,
    O005,
}

/// Severity of a diagnostic.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Severity {
    Error,
    Warning,
    Options,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Options => "options",
        }
    }
}

const ALL_CODES: [Code; 36] = [
    Code::E001,
    Code::E002,
    Code::E003,
    Code::E004,
    Code::E005,
    Code::E006,
    Code::E007,
    Code::E008,
    Code::E009,
    Code::E010,
    Code::E011,
    Code::E012,
    Code::E013,
    Code::E014,
    Code::E015,
    Code::E016,
    Code::E017,
    Code::E018,
    Code::E019,
    Code::E020,
    Code::E021,
    Code::E022,
    Code::E023,
    Code::E030,
    Code::E900,
    Code::W000,
    Code::W001,
    Code::W002,
    Code::W003,
    Code::W004,
    Code::W005,
    Code::O001,
    Code::O002,
    Code::O003,
    Code::O004,
    Code::O005,
];

const CODE_NAMES: [&str; 36] = [
    "E001", "E002", "E003", "E004", "E005", "E006", "E007", "E008", "E009", "E010", "E011", "E012",
    "E013", "E014", "E015", "E016", "E017", "E018", "E019", "E020", "E021", "E022", "E023", "E030",
    "E900", "W000", "W001", "W002", "W003", "W004", "W005", "O001", "O002", "O003", "O004", "O005",
];

impl Code {
    /// The code as written in the spec, e.g. `"E001"`.
    pub fn as_str(self) -> &'static str {
        CODE_NAMES[self as usize]
    }

    /// The code named `name` (e.g. `"E008"`), if any.
    pub fn parse(name: &str) -> Option<Code> {
        ALL_CODES.iter().copied().find(|c| c.as_str() == name)
    }

    pub fn severity(self) -> Severity {
        match self.as_str().as_bytes()[0] {
            b'E' => Severity::Error,
            b'W' => Severity::Warning,
            _ => Severity::Options,
        }
    }

    /// The fixed message for codes whose message has no parameters.
    pub fn default_message(self) -> &'static str {
        match self {
            Code::E001 => "Unexpected end of input",
            Code::E003 => "Invalid number",
            Code::E004 => "Number exponent out of range (|exp| > 10^15)",
            Code::E006 => "Invalid \\u escape (needs 4 hex digits)",
            Code::E008 => "Invalid UTF-8 / UTF-16 byte sequence",
            Code::E009 => "Trailing comma is not allowed",
            Code::E010 => "Comments are not allowed",
            Code::E011 => "Unexpected content after the JSON value",
            Code::E012 => "Input is empty",
            Code::E013 => "Nesting deeper than 10,000 levels",
            Code::E014 => "Expected ':' after object key",
            Code::E015 => "Expected ',' or '}'",
            Code::E016 => "Expected ',' or ']'",
            Code::E017 => "Expected a value",
            Code::E018 => "Object keys must be double-quoted strings",
            Code::E019 => "Out of memory: this input is too large for browser memory",
            Code::E020 => "Input exceeds 4 GiB",
            Code::E021 => "Unsupported encoding (UTF-32)",
            Code::E022 => "Number longer than 100,000 characters",
            Code::E023 => "Could not read the file",
            Code::E030 => "Export cancelled: inputs changed",
            Code::E900 => "Internal engine error",
            Code::W000 => "Further warnings suppressed",
            Code::O005 => "At most 64 ignore patterns",
            Code::W005 => "Number out of floating-point range; compared exactly despite tolerance",
            _ => "",
        }
    }
}

/// A resolved source position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub offset: u32,
    pub line: u32,
    pub col: u32,
}

/// One diagnostic (SPEC §18).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: Code,
    pub severity: Severity,
    pub message: String,
    pub offset: u32,
    pub line: u32,
    pub col: u32,
    pub related: Option<Position>,
    pub hint: Option<&'static str>,
}

/// Hints attached to common mistakes (SPEC §18, last paragraph).
pub mod hints {
    pub const DOUBLE_QUOTES: &str = "JSON requires double quotes";
    pub const NAN: &str = "NaN is not valid JSON; use null or a string";
    pub const INFINITY: &str = "Infinity is not valid JSON; use null or a string";
    pub const LOWERCASE: &str = "JSON literals are lowercase: true, false, null";
    pub const USE_NULL: &str = "Not valid JSON; use null";
    pub const QUOTE_KEY: &str = "Wrap the key in double quotes";
}

/// Returns the hint for a word that starts at a value position, if any.
pub fn hint_for_word(word: &[u8]) -> Option<&'static str> {
    match word {
        b"NaN" | b"nan" | b"NAN" => Some(hints::NAN),
        b"Infinity" | b"infinity" | b"INFINITY" | b"inf" | b"Inf" => Some(hints::INFINITY),
        b"True" | b"False" | b"Null" | b"TRUE" | b"FALSE" | b"NULL" => Some(hints::LOWERCASE),
        b"None" | b"nil" | b"undefined" | b"Nil" | b"NONE" => Some(hints::USE_NULL),
        _ => None,
    }
}

/// Human-readable form of a character for messages: printable characters as
/// themselves, control characters as `U+XXXX`.
pub fn display_char(c: char) -> String {
    if c.is_control() {
        format!("U+{:04X}", c as u32)
    } else {
        c.to_string()
    }
}

pub fn msg_unexpected_char(c: char) -> String {
    format!("Unexpected character '{}'", display_char(c))
}

pub fn msg_invalid_escape(b: u8) -> String {
    if b.is_ascii_graphic() || b == b' ' {
        format!("Invalid escape sequence '\\{}'", b as char)
    } else {
        format!("Invalid escape sequence '\\' followed by byte 0x{b:02X}")
    }
}

pub fn msg_control_char(b: u8) -> String {
    format!("Unescaped control character U+{:04X} in string", b)
}

pub fn msg_duplicate_key(raw_inner: &[u8]) -> String {
    format!(
        "Duplicate key '{}'; the last occurrence is used",
        truncate_display(raw_inner, 40)
    )
}

pub fn msg_lone_surrogate(cp: u32) -> String {
    format!("Lone surrogate escape '\\u{cp:04X}'")
}

pub fn msg_bom(label: &str) -> String {
    format!("Byte order mark removed (input: {label})")
}

/// Appends a diagnostic as JSON: `{code, severity, [doc,] message, offset,
/// line, col, related, hint?}` (SPEC §18). `doc` (`"A"`/`"B"`) and `hint`
/// are written only when present.
pub fn push_json(out: &mut String, d: &Diagnostic, doc: Option<&str>) {
    let _ = write!(
        out,
        "{{\"code\":\"{}\",\"severity\":\"{}\",",
        d.code.as_str(),
        d.severity.as_str()
    );
    if let Some(doc) = doc {
        let _ = write!(out, "\"doc\":\"{doc}\",");
    }
    out.push_str("\"message\":");
    crate::json::push_string(out, d.message.as_bytes());
    let _ = write!(
        out,
        ",\"offset\":{},\"line\":{},\"col\":{},\"related\":",
        d.offset, d.line, d.col
    );
    match d.related {
        Some(r) => {
            let _ = write!(
                out,
                "{{\"offset\":{},\"line\":{},\"col\":{}}}",
                r.offset, r.line, r.col
            );
        }
        None => out.push_str("null"),
    }
    if let Some(hint) = d.hint {
        out.push_str(",\"hint\":");
        crate::json::push_string(out, hint.as_bytes());
    }
    out.push('}');
}

/// A JSON array of diagnostics.
pub fn to_json(diagnostics: &[Diagnostic]) -> String {
    let mut out = String::from("[");
    for (k, d) in diagnostics.iter().enumerate() {
        if k > 0 {
            out.push(',');
        }
        push_json(&mut out, d, None);
    }
    out.push(']');
    out
}

/// Lossy display of raw bytes truncated to `max` characters with `…`.
pub fn truncate_display(raw: &[u8], max: usize) -> String {
    let text = String::from_utf8_lossy(raw);
    let mut out = String::new();
    for (count, c) in text.chars().enumerate() {
        if count == max {
            out.push('…');
            return out;
        }
        let _ = write!(out, "{c}");
    }
    out
}

/// Incremental line/column resolver. Line breaks are `\n`, `\r\n` and lone
/// `\r`; columns are 1-based and count Unicode code points (SPEC §7.8).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineIndex {
    scanned: usize,
    line: u32,
    /// Code points between the start of the current line and `scanned`.
    col: u32,
    prev_cr: bool,
}

impl LineIndex {
    /// Returns `(line, col)` for `offset` (clamped to `src.len()`). Offsets are
    /// usually increasing, so each byte is scanned once; going backwards
    /// rescans from the start.
    pub fn locate(&mut self, src: &[u8], offset: usize) -> (u32, u32) {
        let offset = offset.min(src.len());
        if offset < self.scanned {
            *self = LineIndex::default();
        }
        for &b in &src[self.scanned..offset] {
            self.advance(b);
        }
        self.scanned = offset;
        (self.line + 1, self.col + 1)
    }

    fn advance(&mut self, b: u8) {
        match b {
            b'\n' if self.prev_cr => self.col = 0,
            b'\r' | b'\n' => {
                self.line += 1;
                self.col = 0;
            }
            // Count lead bytes only: continuation bytes are 0x80..=0xBF.
            _ if (b as i8) >= -0x40 => self.col += 1,
            _ => {}
        }
        self.prev_cr = b == b'\r';
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_col_handles_all_breaks_and_code_points() {
        let src = "a\nb\r\nc\rdé x".as_bytes();
        let mut idx = LineIndex::default();
        assert_eq!(idx.locate(src, 0), (1, 1));
        assert_eq!(idx.locate(src, 2), (2, 1));
        assert_eq!(idx.locate(src, 5), (3, 1));
        assert_eq!(idx.locate(src, 7), (4, 1));
        // 'x' is after "dé " => 4th code point on the line.
        let x = src.iter().position(|&b| b == b'x').unwrap();
        assert_eq!(idx.locate(src, x), (4, 4));
        // Going backwards resets the cache.
        assert_eq!(idx.locate(src, 1), (1, 2));
    }

    #[test]
    fn code_names_line_up() {
        assert_eq!(Code::E030.as_str(), "E030");
        assert_eq!(Code::E900.as_str(), "E900");
        assert_eq!(Code::W000.as_str(), "W000");
        assert_eq!(Code::O004.as_str(), "O004");
        assert_eq!(Code::W003.severity(), Severity::Warning);
        assert_eq!(Code::O001.severity(), Severity::Options);
        for (k, name) in CODE_NAMES.iter().enumerate() {
            assert_eq!(ALL_CODES[k].as_str(), *name);
            assert_eq!(Code::parse(name), Some(ALL_CODES[k]));
        }
        assert_eq!(Code::parse("E999"), None);
    }
}
