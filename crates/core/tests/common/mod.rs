//! Shared helpers for integration tests.
#![allow(dead_code)]

use jsonparity_core::encoding::{self, Encoding};
use jsonparity_core::{Code, DocStatus, Document, KeyEntry, Node};

/// Everything observable about a parsed document.
#[derive(Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub status: DocStatus,
    pub src: Vec<u8>,
    pub nodes: Vec<Node>,
    pub keys: Vec<KeyEntry>,
    pub diagnostics: Vec<jsonparity_core::Diagnostic>,
}

pub fn snapshot(doc: &Document) -> Snapshot {
    Snapshot {
        status: doc.status,
        // After a failure the rest of the input is not stored, so `src`
        // depends on how much was fed; it is compared only for success.
        src: if doc.status == DocStatus::Ready {
            doc.src.clone()
        } else {
            Vec::new()
        },
        nodes: doc.nodes.clone(),
        keys: doc.keys.clone(),
        diagnostics: doc.diagnostics.clone(),
    }
}

/// Parses `bytes` fed in pieces cut at `cuts` (sorted or not, any values).
pub fn parse_split(bytes: &[u8], cuts: &[usize]) -> Document {
    let mut points: Vec<usize> = cuts.iter().map(|&c| c.min(bytes.len())).collect();
    points.sort_unstable();
    let mut doc = Document::new();
    let mut prev = 0;
    for p in points {
        doc.feed(&bytes[prev..p]);
        prev = p;
    }
    doc.feed(&bytes[prev..]);
    doc.finish();
    doc
}

/// Parses `bytes` fed in fixed-size chunks.
pub fn parse_chunked(bytes: &[u8], size: usize) -> Document {
    let mut doc = Document::new();
    for chunk in bytes.chunks(size.max(1)) {
        doc.feed(chunk);
    }
    doc.finish();
    doc
}

fn transcode_utf16(bytes: &[u8], big_endian: bool) -> Option<Vec<u8>> {
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let units = bytes.as_chunks::<2>().0.iter().map(|c| {
        if big_endian {
            u16::from_be_bytes([c[0], c[1]])
        } else {
            u16::from_le_bytes([c[0], c[1]])
        }
    });
    let text: Result<String, _> = char::decode_utf16(units).collect();
    text.ok().map(String::into_bytes)
}

/// The worker's input pipeline (SPEC §6.2) followed by a parse, with the
/// UTF-8 payload fed in `chunk`-byte pieces.
pub fn parse_input(bytes: &[u8], chunk: usize) -> Document {
    let enc = encoding::detect(&bytes[..bytes.len().min(4)]);
    let body = &bytes[enc.bom_len()..];
    let mut doc = Document::new();
    let utf8 = match enc {
        Encoding::Utf32 => {
            doc.reject(Code::E021, 0);
            return doc;
        }
        Encoding::Utf8 | Encoding::Utf8Bom => body.to_vec(),
        Encoding::Utf16Le { .. } => match transcode_utf16(body, false) {
            Some(v) => v,
            None => {
                doc.reject(Code::E008, 0);
                return doc;
            }
        },
        Encoding::Utf16Be { .. } => match transcode_utf16(body, true) {
            Some(v) => v,
            None => {
                doc.reject(Code::E008, 0);
                return doc;
            }
        },
    };
    if enc.bom_len() > 0 {
        doc.report_bom(enc.label());
    }
    for piece in utf8.chunks(chunk.max(1)) {
        doc.feed(piece);
    }
    doc.finish();
    doc
}

/// Replaces '`' by a backslash, so test sources can spell JSON escapes
/// without fighting Rust string escapes.
pub fn esc(s: &str) -> String {
    s.replace('`', "\\")
}

/// Codes of all diagnostics.
pub fn codes(doc: &Document) -> Vec<Code> {
    doc.diagnostics.iter().map(|d| d.code).collect()
}

pub mod edits;
pub mod model;
pub mod oracle;
pub mod rfc6902;
