//! String scanning helpers and WTF-8 decoding (SPEC §7.4).

/// Result of checking a UTF-8 sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Utf8Err {
    /// The bytes can never form a valid sequence.
    Invalid,
    /// The bytes so far are a valid prefix but the buffer ends.
    Incomplete,
}

/// Validates the UTF-8 sequence starting at `src[i]` (a byte ≥ 0x80) and
/// returns its length. Surrogate code points (ED A0..BF ..) are invalid.
pub fn utf8_seq(src: &[u8], i: usize) -> Result<usize, Utf8Err> {
    let (len, lo, hi) = match src[i] {
        0xC2..=0xDF => (2, 0x80, 0xBF),
        0xE0 => (3, 0xA0, 0xBF),
        0xE1..=0xEC | 0xEE | 0xEF => (3, 0x80, 0xBF),
        0xED => (3, 0x80, 0x9F),
        0xF0 => (4, 0x90, 0xBF),
        0xF1..=0xF3 => (4, 0x80, 0xBF),
        0xF4 => (4, 0x80, 0x8F),
        _ => return Err(Utf8Err::Invalid),
    };
    for k in 1..len {
        let Some(&b) = src.get(i + k) else {
            return Err(Utf8Err::Incomplete);
        };
        let (min, max) = if k == 1 { (lo, hi) } else { (0x80, 0xBF) };
        if b < min || b > max {
            return Err(Utf8Err::Invalid);
        }
    }
    Ok(len)
}

const LO: u64 = 0x0101_0101_0101_0101;
const HI: u64 = 0x8080_8080_8080_8080;

#[inline]
fn is_special(b: u8) -> bool {
    b == b'"' || b == b'\\' || !(0x20..0x80).contains(&b)
}

/// Index of the first byte at or after `i` that is `"`, `\`, a control
/// character or non-ASCII; `src.len()` if none. Scans 8 bytes at a time.
#[inline]
pub fn find_special(src: &[u8], mut i: usize) -> usize {
    while let Some(chunk) = src.get(i..i + 8) {
        let w = u64::from_le_bytes(chunk.try_into().unwrap_or([0; 8]));
        let q = w ^ (LO * u64::from(b'"'));
        let s = w ^ (LO * u64::from(b'\\'));
        let mask = ((q.wrapping_sub(LO) & !q)
            | (s.wrapping_sub(LO) & !s)
            | (w.wrapping_sub(LO * 0x20) & !w)
            | w)
            & HI;
        if mask != 0 {
            return i + (mask.trailing_zeros() / 8) as usize;
        }
        i += 8;
    }
    while i < src.len() && !is_special(src[i]) {
        i += 1;
    }
    i
}

/// The decoded byte of a one-character escape (`\n` etc.), if valid.
#[inline]
pub fn simple_escape(c: u8) -> Option<u8> {
    match c {
        b'"' => Some(b'"'),
        b'\\' => Some(b'\\'),
        b'/' => Some(b'/'),
        b'b' => Some(0x08),
        b'f' => Some(0x0C),
        b'n' => Some(b'\n'),
        b'r' => Some(b'\r'),
        b't' => Some(b'\t'),
        _ => None,
    }
}

#[inline]
fn hex_val(b: u8) -> Option<u32> {
    (b as char).to_digit(16)
}

/// Outcome of reading four hex digits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hex {
    Ok(u32),
    Bad,
    More,
}

/// Reads four hex digits at `src[i..i + 4]`.
pub fn hex4(src: &[u8], i: usize) -> Hex {
    let mut cp = 0;
    for k in 0..4 {
        let Some(&b) = src.get(i + k) else {
            return Hex::More;
        };
        let Some(v) = hex_val(b) else {
            return Hex::Bad;
        };
        cp = (cp << 4) | v;
    }
    Hex::Ok(cp)
}

/// Outcome of looking for a low-surrogate escape after a high surrogate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Low {
    /// A `\uDC00`–`\uDFFF` escape follows; carries the code unit.
    Yes(u32),
    /// Something else follows.
    No,
    /// The buffer ends before this can be decided.
    More,
}

fn low_pattern_ok(k: usize, b: u8) -> bool {
    match k {
        0 => b == b'\\',
        1 => b == b'u',
        2 => b == b'd' || b == b'D',
        3 => matches!(b, b'c'..=b'f' | b'C'..=b'F'),
        _ => b.is_ascii_hexdigit(),
    }
}

/// Checks whether `src[i..]` starts with a low-surrogate `\uXXXX` escape.
pub fn low_surrogate(src: &[u8], i: usize) -> Low {
    for k in 0..6 {
        let Some(&b) = src.get(i + k) else {
            return Low::More;
        };
        if !low_pattern_ok(k, b) {
            return Low::No;
        }
    }
    match hex4(src, i + 2) {
        Hex::Ok(cp) => Low::Yes(cp),
        _ => Low::No,
    }
}

#[inline]
pub fn is_surrogate(cp: u32) -> bool {
    (0xD800..0xE000).contains(&cp)
}

#[inline]
pub fn is_high_surrogate(cp: u32) -> bool {
    (0xD800..0xDC00).contains(&cp)
}

/// Combines a surrogate pair into a code point.
#[inline]
pub fn combine_surrogates(hi: u32, lo: u32) -> u32 {
    0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)
}

/// Encodes a code point (surrogates included) as WTF-8.
pub fn encode_wtf8(cp: u32, buf: &mut [u8; 4]) -> &[u8] {
    if cp < 0x80 {
        buf[0] = cp as u8;
        return &buf[..1];
    }
    if cp < 0x800 {
        buf[0] = 0xC0 | (cp >> 6) as u8;
        buf[1] = 0x80 | (cp & 0x3F) as u8;
        return &buf[..2];
    }
    if cp < 0x10000 {
        buf[0] = 0xE0 | (cp >> 12) as u8;
        buf[1] = 0x80 | ((cp >> 6) & 0x3F) as u8;
        buf[2] = 0x80 | (cp & 0x3F) as u8;
        return &buf[..3];
    }
    buf[0] = 0xF0 | (cp >> 18) as u8;
    buf[1] = 0x80 | ((cp >> 12) & 0x3F) as u8;
    buf[2] = 0x80 | ((cp >> 6) & 0x3F) as u8;
    buf[3] = 0x80 | (cp & 0x3F) as u8;
    &buf[..4]
}

/// Decodes the raw text between the quotes of an already validated string
/// into WTF-8, appending to `out`.
pub fn decode_into(raw: &[u8], out: &mut Vec<u8>) {
    let mut i = 0;
    while i < raw.len() {
        let j = raw[i..]
            .iter()
            .position(|&b| b == b'\\')
            .map_or(raw.len(), |p| i + p);
        out.extend_from_slice(&raw[i..j]);
        if j == raw.len() {
            break;
        }
        i = decode_escape(raw, j, out);
    }
}

/// Decodes the escape at `raw[j]` (a backslash); returns the next index.
fn decode_escape(raw: &[u8], j: usize, out: &mut Vec<u8>) -> usize {
    let c = raw.get(j + 1).copied().unwrap_or(b'\\');
    if c != b'u' {
        out.push(simple_escape(c).unwrap_or(c));
        return j + 2;
    }
    let Hex::Ok(cp) = hex4(raw, j + 2) else {
        return j + 2;
    };
    let mut buf = [0u8; 4];
    if is_high_surrogate(cp)
        && let Low::Yes(lo) = low_surrogate(raw, j + 6)
    {
        out.extend_from_slice(encode_wtf8(combine_surrogates(cp, lo), &mut buf));
        return j + 12;
    }
    out.extend_from_slice(encode_wtf8(cp, &mut buf));
    j + 6
}

/// Decodes a validated raw string body into a new WTF-8 buffer.
pub fn decode(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    decode_into(raw, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_special_matches_scalar_scan() {
        let samples: [&[u8]; 6] = [
            b"abcdefghijklmnop\"",
            b"abcdefgh\\",
            b"0123456\x01xyz",
            "héllo".as_bytes(),
            b"plain ascii without specials at all..",
            b"\"",
        ];
        for s in samples {
            for start in 0..s.len() {
                let want = (start..s.len())
                    .find(|&i| is_special(s[i]))
                    .unwrap_or(s.len());
                assert_eq!(find_special(s, start), want);
            }
        }
    }

    #[test]
    fn decode_handles_pairs_and_lone_surrogates() {
        assert_eq!(decode(b"\\ud83d\\ude00"), "😀".as_bytes());
        assert_eq!(decode(br"\uD800"), vec![0xED, 0xA0, 0x80]);
        assert_eq!(decode(br"a\nb\/\u0041"), b"a\nb/A");
        assert_eq!(decode(br"\uD800\u0041"), vec![0xED, 0xA0, 0x80, b'A']);
    }

    #[test]
    fn utf8_validation() {
        assert_eq!(utf8_seq("é".as_bytes(), 0), Ok(2));
        assert_eq!(utf8_seq(&[0xED, 0xA0, 0x80], 0), Err(Utf8Err::Invalid));
        assert_eq!(utf8_seq(&[0xE2, 0x82], 0), Err(Utf8Err::Incomplete));
        assert_eq!(utf8_seq(&[0xC0, 0xAF], 0), Err(Utf8Err::Invalid));
        assert_eq!(
            utf8_seq(&[0xF4, 0x90, 0x80, 0x80], 0),
            Err(Utf8Err::Invalid)
        );
    }
}
