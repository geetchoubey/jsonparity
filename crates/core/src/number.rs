//! Number grammar and canonical form (SPEC §7.5).

/// Numbers longer than this many bytes are rejected with E022.
pub const MAX_NUMBER_LEN: usize = 100_000;
/// Largest accepted absolute exponent `|X|` (E004 beyond).
pub const MAX_EXPONENT: u64 = 1_000_000_000_000_000;

/// Why a number scan stopped without a result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumStop {
    /// More input is needed to finish the token.
    More,
    /// The grammar was violated (E003).
    Invalid,
    /// `|X| > 10^15` (E004).
    ExponentRange,
    /// Longer than [`MAX_NUMBER_LEN`] (E022).
    TooLong,
}

/// The parts of a validated number, as offsets into the scanned buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NumParts {
    pub start: usize,
    pub end: usize,
    pub negative: bool,
    pub int: (usize, usize),
    pub frac: (usize, usize),
    pub exponent: i64,
}

struct Scanner<'a> {
    src: &'a [u8],
    start: usize,
    eof: bool,
}

impl Scanner<'_> {
    /// Byte at `i`, `None` at the end of a complete input, or `More`.
    #[inline]
    fn peek(&self, i: usize) -> Result<Option<u8>, NumStop> {
        if i > self.start + MAX_NUMBER_LEN {
            return Err(NumStop::TooLong);
        }
        match self.src.get(i) {
            Some(&b) => Ok(Some(b)),
            None if self.eof => Ok(None),
            None => Err(NumStop::More),
        }
    }

    #[inline]
    fn digits(&self, mut i: usize) -> Result<usize, NumStop> {
        while let Some(b) = self.peek(i)? {
            if !b.is_ascii_digit() {
                break;
            }
            i += 1;
        }
        Ok(i)
    }

    fn integer(&self, i: usize) -> Result<usize, NumStop> {
        match self.peek(i)? {
            Some(b'0') => match self.peek(i + 1)? {
                Some(b) if b.is_ascii_digit() => Err(NumStop::Invalid),
                _ => Ok(i + 1),
            },
            Some(b'1'..=b'9') => self.digits(i + 1),
            _ => Err(NumStop::Invalid),
        }
    }

    /// Returns the end of the fraction digits; `(i, i)` when absent.
    fn fraction(&self, i: usize) -> Result<(usize, usize), NumStop> {
        if self.peek(i)? != Some(b'.') {
            return Ok((i, i));
        }
        let end = self.digits(i + 1)?;
        if end == i + 1 {
            return Err(NumStop::Invalid);
        }
        Ok((i + 1, end))
    }

    /// Returns `(end, exponent)`.
    fn exponent(&self, i: usize) -> Result<(usize, i64), NumStop> {
        if !matches!(self.peek(i)?, Some(b'e' | b'E')) {
            return Ok((i, 0));
        }
        let mut j = i + 1;
        let negative = match self.peek(j)? {
            Some(b'-') => true,
            Some(b'+') => false,
            _ => {
                j -= 1;
                false
            }
        };
        j += 1;
        let end = self.digits(j)?;
        if end == j {
            return Err(NumStop::Invalid);
        }
        let value = exponent_value(&self.src[j..end]).ok_or(NumStop::ExponentRange)?;
        Ok((end, if negative { -value } else { value }))
    }
}

/// Parses decimal exponent digits; `None` if the value exceeds 10^15.
fn exponent_value(digits: &[u8]) -> Option<i64> {
    let mut value: u64 = 0;
    for &d in digits {
        value = value * 10 + u64::from(d - b'0');
        if value > MAX_EXPONENT {
            return None;
        }
    }
    Some(value as i64)
}

/// Scans a number starting at `start`. With `eof == false`, reaching the end of
/// `src` yields [`NumStop::More`] because the token might continue.
pub fn scan(src: &[u8], start: usize, eof: bool) -> Result<NumParts, NumStop> {
    let s = Scanner { src, start, eof };
    let negative = s.peek(start)? == Some(b'-');
    let int_start = start + usize::from(negative);
    let int_end = s.integer(int_start)?;
    let frac = s.fraction(int_end)?;
    let (end, exponent) = s.exponent(frac.1)?;
    if end - start > MAX_NUMBER_LEN {
        return Err(NumStop::TooLong);
    }
    Ok(NumParts {
        start,
        end,
        negative,
        int: (int_start, int_end),
        frac,
        exponent,
    })
}

/// Appends the canonical form of a scanned number to `out` (SPEC §7.5).
pub fn write_canonical(src: &[u8], parts: &NumParts, out: &mut Vec<u8>) {
    let int = &src[parts.int.0..parts.int.1];
    let frac = &src[parts.frac.0..parts.frac.1];
    let digit = |k: usize| {
        if k < int.len() {
            int[k]
        } else {
            frac[k - int.len()]
        }
    };
    let total = int.len() + frac.len();
    let Some(first) = (0..total).find(|&k| digit(k) != b'0') else {
        out.push(b'0');
        return;
    };
    let last = (0..total).rfind(|&k| digit(k) != b'0').unwrap_or(first);
    let exponent = parts.exponent - frac.len() as i64 + (total - 1 - last) as i64;
    if parts.negative {
        out.push(b'-');
    }
    push_digit_range(int, frac, first, last + 1, out);
    out.push(b'e');
    push_i64(exponent, out);
}

/// Pushes the digits `[from, to)` of the virtual concatenation `int ++ frac`.
fn push_digit_range(int: &[u8], frac: &[u8], from: usize, to: usize, out: &mut Vec<u8>) {
    let split = int.len();
    if from < split {
        out.extend_from_slice(&int[from..to.min(split)]);
    }
    if to > split {
        out.extend_from_slice(&frac[from.max(split) - split..to - split]);
    }
}

fn push_i64(value: i64, out: &mut Vec<u8>) {
    if value < 0 {
        out.push(b'-');
    }
    let mut digits = [0u8; 20];
    let mut n = value.unsigned_abs();
    let mut i = digits.len();
    loop {
        i -= 1;
        digits[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    out.extend_from_slice(&digits[i..]);
}

/// Canonical form of a complete number literal. Fails if `raw` is not exactly
/// one valid number.
pub fn canonical(raw: &[u8]) -> Result<Vec<u8>, NumStop> {
    let parts = scan(raw, 0, true)?;
    if parts.end != raw.len() {
        return Err(NumStop::Invalid);
    }
    let mut out = Vec::with_capacity(raw.len() + 4);
    write_canonical(raw, &parts, &mut out);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canon(s: &str) -> Result<String, NumStop> {
        canonical(s.as_bytes()).map(|v| String::from_utf8(v).unwrap())
    }

    #[test]
    fn examples_from_spec() {
        assert_eq!(canon("100").unwrap(), "1e2");
        assert_eq!(canon("1.50").unwrap(), "15e-1");
        assert_eq!(canon("-0.0").unwrap(), "0");
        assert_eq!(canon("0e5").unwrap(), "0");
        assert_eq!(canon("-0").unwrap(), "0");
    }

    #[test]
    fn needs_more_at_chunk_end() {
        assert_eq!(scan(b"12", 0, false), Err(NumStop::More));
        assert_eq!(scan(b"12,", 0, false).unwrap().end, 2);
        assert_eq!(scan(b"1e", 0, true), Err(NumStop::Invalid));
    }
}
