//! Input encoding detection from the first bytes (SPEC §6.2).
//!
//! The worker performs the actual transcoding; this helper exists so the
//! detection rules are defined (and tested) in one place.

/// The encoding detected from the first bytes of an input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    /// Plain UTF-8, no BOM.
    Utf8,
    /// UTF-8 with a 3-byte BOM (strip it, W001).
    Utf8Bom,
    /// UTF-16 little endian; `bom` tells whether a 2-byte BOM is present.
    Utf16Le { bom: bool },
    /// UTF-16 big endian; `bom` tells whether a 2-byte BOM is present.
    Utf16Be { bom: bool },
    /// UTF-32 (rejected with E021).
    Utf32,
}

impl Encoding {
    /// Length of the byte order mark to strip.
    pub fn bom_len(self) -> usize {
        match self {
            Encoding::Utf8Bom => 3,
            Encoding::Utf16Le { bom: true } | Encoding::Utf16Be { bom: true } => 2,
            _ => 0,
        }
    }

    /// Label used in the W001 message.
    pub fn label(self) -> &'static str {
        match self {
            Encoding::Utf8 | Encoding::Utf8Bom => "UTF-8",
            Encoding::Utf16Le { .. } => "UTF-16 LE",
            Encoding::Utf16Be { .. } => "UTF-16 BE",
            Encoding::Utf32 => "UTF-32",
        }
    }
}

/// Detects the encoding from up to the first four bytes of the input.
pub fn detect(first: &[u8]) -> Encoding {
    match first {
        [0x00, 0x00, 0xFE, 0xFF, ..] | [0xFF, 0xFE, 0x00, 0x00, ..] => Encoding::Utf32,
        [0x00, 0x00, 0x00, _, ..] | [_, 0x00, 0x00, 0x00, ..] => Encoding::Utf32,
        [0xEF, 0xBB, 0xBF, ..] => Encoding::Utf8Bom,
        [0xFE, 0xFF, ..] => Encoding::Utf16Be { bom: true },
        [0xFF, 0xFE, ..] => Encoding::Utf16Le { bom: true },
        [0x00, _, ..] => Encoding::Utf16Be { bom: false },
        [_, 0x00, ..] => Encoding::Utf16Le { bom: false },
        _ => Encoding::Utf8,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detection_table() {
        assert_eq!(detect(&[0xEF, 0xBB, 0xBF, b'{']), Encoding::Utf8Bom);
        assert_eq!(
            detect(&[0xFF, 0xFE, b'[', 0]),
            Encoding::Utf16Le { bom: true }
        );
        assert_eq!(
            detect(&[0xFE, 0xFF, 0, b'[']),
            Encoding::Utf16Be { bom: true }
        );
        assert_eq!(detect(&[0xFF, 0xFE, 0, 0]), Encoding::Utf32);
        assert_eq!(detect(&[0, 0, 0xFE, 0xFF]), Encoding::Utf32);
        assert_eq!(detect(&[0, 0, 0, b'[']), Encoding::Utf32);
        assert_eq!(detect(&[b'[', 0, 0, 0]), Encoding::Utf32);
        assert_eq!(
            detect(&[0, b'[', 0, b'1']),
            Encoding::Utf16Be { bom: false }
        );
        assert_eq!(
            detect(&[b'[', 0, b'1', 0]),
            Encoding::Utf16Le { bom: false }
        );
        assert_eq!(detect(b"[1]"), Encoding::Utf8);
        assert_eq!(detect(b""), Encoding::Utf8);
        assert_eq!(detect(b"1"), Encoding::Utf8);
    }
}
