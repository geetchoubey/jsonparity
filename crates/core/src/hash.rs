//! Semantic hashing (SPEC §8): xxh3-128 with seed 0 and one-byte kind tags.

use xxhash_rust::xxh3::{Xxh3, xxh3_128};

pub const TAG_NULL: u8 = b'Z';
pub const TAG_TRUE: u8 = b'T';
pub const TAG_FALSE: u8 = b'F';
pub const TAG_NUMBER: u8 = b'N';
pub const TAG_STRING: u8 = b'S';
pub const TAG_ARRAY: u8 = b'A';
pub const TAG_OBJECT: u8 = b'O';
pub const TAG_PAIR: u8 = b'P';

/// `H(bytes)`: xxh3-128, seed 0.
#[inline]
pub fn h(bytes: &[u8]) -> u128 {
    xxh3_128(bytes)
}

/// Splits a 128-bit hash into the `[lo, hi]` pair stored in nodes.
#[inline]
pub fn split(hash: u128) -> [u64; 2] {
    [hash as u64, (hash >> 64) as u64]
}

/// Inverse of [`split`].
#[inline]
pub fn join(parts: [u64; 2]) -> u128 {
    (parts[0] as u128) | ((parts[1] as u128) << 64)
}

/// `H('P' ‖ key_hash ‖ value_hash)` (SPEC §8.2).
#[inline]
pub fn pair_hash(key_hash: u128, value_hash: u128) -> u128 {
    let mut buf = [0u8; 33];
    buf[0] = TAG_PAIR;
    buf[1..17].copy_from_slice(&key_hash.to_le_bytes());
    buf[17..33].copy_from_slice(&value_hash.to_le_bytes());
    h(&buf)
}

/// `H('O' ‖ n as u64 LE ‖ acc as u128 LE)` (SPEC §8.1).
#[inline]
pub fn object_hash(n: u64, acc: u128) -> u128 {
    let mut buf = [0u8; 25];
    buf[0] = TAG_OBJECT;
    buf[1..9].copy_from_slice(&n.to_le_bytes());
    buf[9..25].copy_from_slice(&acc.to_le_bytes());
    h(&buf)
}

/// `H('S' ‖ decoded)`: the hash of a string value or key.
pub fn string_hash(decoded: &[u8]) -> u128 {
    let mut hasher = ChunkedHasher::default();
    hasher.begin(TAG_STRING);
    hasher.push(decoded);
    hasher.finish()
}

/// Hash of `null`, `true` or `false`.
pub fn literal_hash(tag: u8) -> u128 {
    h(&[tag])
}

const FLUSH_AT: usize = 64 * 1024;

/// A hasher that buffers small inputs and hashes them one-shot, switching to
/// the streaming xxh3 state for large inputs. Both paths give the same digest
/// for the same byte sequence, however it is pushed.
#[derive(Clone, Default)]
pub struct ChunkedHasher {
    buf: Vec<u8>,
    stream: Option<Box<Xxh3>>,
}

impl ChunkedHasher {
    /// Starts a new input with the given kind tag.
    #[inline]
    pub fn begin(&mut self, tag: u8) {
        self.buf.clear();
        self.stream = None;
        self.buf.push(tag);
    }

    #[inline]
    pub fn push(&mut self, bytes: &[u8]) {
        if self.buf.len() + bytes.len() <= FLUSH_AT {
            self.buf.extend_from_slice(bytes);
            return;
        }
        self.push_large(bytes);
    }

    fn push_large(&mut self, bytes: &[u8]) {
        let stream = self.stream.get_or_insert_with(|| Box::new(Xxh3::new()));
        stream.update(&self.buf);
        self.buf.clear();
        if bytes.len() >= FLUSH_AT {
            stream.update(bytes);
        } else {
            self.buf.extend_from_slice(bytes);
        }
    }

    #[inline]
    pub fn finish(&mut self) -> u128 {
        match self.stream.take() {
            None => h(&self.buf),
            Some(mut stream) => {
                stream.update(&self.buf);
                self.buf.clear();
                stream.digest128()
            }
        }
    }
}

impl std::fmt::Debug for ChunkedHasher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChunkedHasher")
            .field("buffered", &self.buf.len())
            .field("streaming", &self.stream.is_some())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunked_matches_one_shot() {
        let data: Vec<u8> = (0..300_000u32).map(|i| (i * 31 % 251) as u8).collect();
        let mut expected = vec![TAG_STRING];
        expected.extend_from_slice(&data);
        let want = h(&expected);
        for step in [1usize, 7, 4096, 70_000, 300_000] {
            let mut hasher = ChunkedHasher::default();
            hasher.begin(TAG_STRING);
            for chunk in data.chunks(step) {
                hasher.push(chunk);
            }
            assert_eq!(hasher.finish(), want, "step {step}");
        }
    }

    #[test]
    fn split_join_round_trip() {
        let x = 0x0123_4567_89ab_cdef_fedc_ba98_7654_3210u128;
        assert_eq!(join(split(x)), x);
        assert_eq!(split(x)[0], 0xfedc_ba98_7654_3210);
    }
}
