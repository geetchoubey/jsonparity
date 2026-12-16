//! Minimal JSON output helpers (the engine has no serde).

use std::fmt::Write as _;

/// Decodes the WTF-8 sequence at `bytes[i]`; returns the code point (lone
/// surrogates included) and its length. Malformed input yields U+FFFD.
fn next_code_point(bytes: &[u8], i: usize) -> (u32, usize) {
    let b0 = bytes[i];
    let (len, init) = match b0 {
        0x00..=0x7F => return (u32::from(b0), 1),
        0xC0..=0xDF => (2, u32::from(b0 & 0x1F)),
        0xE0..=0xEF => (3, u32::from(b0 & 0x0F)),
        0xF0..=0xF7 => (4, u32::from(b0 & 0x07)),
        _ => return (0xFFFD, 1),
    };
    let Some(tail) = bytes.get(i + 1..i + len) else {
        return (0xFFFD, 1);
    };
    if tail.iter().any(|&b| b & 0xC0 != 0x80) {
        return (0xFFFD, 1);
    }
    let cp = tail
        .iter()
        .fold(init, |acc, &b| (acc << 6) | u32::from(b & 0x3F));
    (cp, len)
}

fn push_escape(out: &mut String, cp: u32) -> bool {
    let short = match cp {
        0x22 => "\\\"",
        0x5C => "\\\\",
        0x0A => "\\n",
        0x0D => "\\r",
        0x09 => "\\t",
        0x08 => "\\b",
        0x0C => "\\f",
        _ => "",
    };
    if !short.is_empty() {
        out.push_str(short);
        return true;
    }
    if cp < 0x20 || (0xD800..0xE000).contains(&cp) {
        let _ = write!(out, "\\u{cp:04x}");
        return true;
    }
    false
}

/// Appends the JSON-escaped form of WTF-8 `bytes` (without quotes). Lone
/// surrogates become `\uXXXX` escapes, so the output is valid UTF-8 and a
/// JSON parser recovers the exact code units.
pub fn escape_into(out: &mut String, bytes: &[u8]) {
    let mut i = 0;
    while i < bytes.len() {
        let (cp, len) = next_code_point(bytes, i);
        i += len;
        if !push_escape(out, cp) {
            out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
        }
    }
}

/// Appends `bytes` as a quoted JSON string.
pub fn push_string(out: &mut String, bytes: &[u8]) {
    out.push('"');
    escape_into(out, bytes);
    out.push('"');
}

/// Appends a quoted JSON string, or `null`.
pub fn push_opt_string(out: &mut String, bytes: Option<&[u8]>) {
    match bytes {
        Some(b) => push_string(out, b),
        None => out.push_str("null"),
    }
}

/// Appends a number, or `null`.
pub fn push_opt_u64(out: &mut String, v: Option<u64>) {
    match v {
        Some(v) => {
            let _ = write!(out, "{v}");
        }
        None => out.push_str("null"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_controls_quotes_and_lone_surrogates() {
        let mut out = String::new();
        let mut bytes = b"a\"\\\n\x01".to_vec();
        bytes.extend_from_slice(&[0xED, 0xA0, 0x80]);
        bytes.extend_from_slice("é😀".as_bytes());
        push_string(&mut out, &bytes);
        assert_eq!(out, "\"a\\\"\\\\\\n\\u0001\\ud800é😀\"");
    }
}
