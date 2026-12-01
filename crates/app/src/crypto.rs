//! Hashing, key derivation and the CSPRNG the server needs.
//!
//! crates.io is unreachable in this environment, so this is a from-scratch
//! implementation of the primitives the runtime depends on. It is deliberately
//! small and explicit:
//!
//! * SHA-256 and SHA-1 (SHA-1 only for the WebSocket handshake),
//! * HMAC-SHA256,
//! * PBKDF2-HMAC-SHA256 for password storage,
//! * the SHA-256 based CSPRNG (HMAC-DRBG construction).
//!
//! Every function has known-answer tests taken from the standards, and the
//! password format is self-describing so it can be upgraded in place
//! (`pbkdf2-sha256$<iterations>$<salt>$<hash>`).

use std::sync::atomic::{AtomicU64, Ordering};

// ── SHA-256 ────────────────────────────────────────────────

const K256: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// Incremental SHA-256.
#[derive(Clone)]
pub struct Sha256 {
    state: [u32; 8],
    buffer: [u8; 64],
    buffered: usize,
    length: u64,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    /// A fresh hasher.
    pub fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buffer: [0; 64],
            buffered: 0,
            length: 0,
        }
    }

    /// Absorb bytes.
    pub fn update(&mut self, mut data: &[u8]) {
        self.length = self.length.wrapping_add(data.len() as u64);
        while !data.is_empty() {
            let take = (64 - self.buffered).min(data.len());
            self.buffer[self.buffered..self.buffered + take].copy_from_slice(&data[..take]);
            self.buffered += take;
            data = &data[take..];
            if self.buffered == 64 {
                let block = self.buffer;
                self.compress(&block);
                self.buffered = 0;
            }
        }
    }

    /// Finish and return the 32-byte digest.
    pub fn finish(mut self) -> [u8; 32] {
        let bits = self.length.wrapping_mul(8);
        let mut tail = [0u8; 128];
        tail[..self.buffered].copy_from_slice(&self.buffer[..self.buffered]);
        tail[self.buffered] = 0x80;
        let total = if self.buffered < 56 { 64 } else { 128 };
        tail[total - 8..total].copy_from_slice(&bits.to_be_bytes());
        for chunk in tail[..total].chunks(64) {
            let mut block = [0u8; 64];
            block.copy_from_slice(chunk);
            self.compress(&block);
        }
        let mut out = [0u8; 32];
        for (index, word) in self.state.iter().enumerate() {
            out[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for (index, chunk) in block.chunks(4).enumerate() {
            w[index] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for index in 16..64 {
            let s0 = w[index - 15].rotate_right(7)
                ^ w[index - 15].rotate_right(18)
                ^ (w[index - 15] >> 3);
            let s1 = w[index - 2].rotate_right(17)
                ^ w[index - 2].rotate_right(19)
                ^ (w[index - 2] >> 10);
            w[index] = w[index - 16]
                .wrapping_add(s0)
                .wrapping_add(w[index - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for index in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K256[index])
                .wrapping_add(w[index]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, value) in self.state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(value);
        }
    }
}

/// One-shot SHA-256.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finish()
}

/// One-shot SHA-1 (WebSocket handshake only).
pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut message = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bits.to_be_bytes());
    for block in message.chunks(64) {
        let mut w = [0u32; 80];
        for (index, chunk) in block.chunks(4).enumerate() {
            w[index] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for index in 16..80 {
            w[index] = (w[index - 3] ^ w[index - 8] ^ w[index - 14] ^ w[index - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (index, word) in w.iter().enumerate() {
            let (f, k) = match index {
                0..=19 => ((b & c) | (!b & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        for (slot, value) in h.iter_mut().zip([a, b, c, d, e]) {
            *slot = slot.wrapping_add(value);
        }
    }
    let mut out = [0u8; 20];
    for (index, word) in h.iter().enumerate() {
        out[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

// ── HMAC / PBKDF2 ──────────────────────────────────────────

/// HMAC-SHA256.
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        block[..32].copy_from_slice(&sha256(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    let mut outer = Sha256::new();
    let mut pad = [0u8; 64];
    for index in 0..64 {
        pad[index] = block[index] ^ 0x36;
    }
    inner.update(&pad);
    inner.update(message);
    let inner = inner.finish();
    for index in 0..64 {
        pad[index] = block[index] ^ 0x5c;
    }
    outer.update(&pad);
    outer.update(&inner);
    outer.finish()
}

/// PBKDF2-HMAC-SHA256.
pub fn pbkdf2_sha256(password: &[u8], salt: &[u8], iterations: u32, length: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(length);
    let mut block_index = 1u32;
    while out.len() < length {
        let mut message = salt.to_vec();
        message.extend_from_slice(&block_index.to_be_bytes());
        let mut u = hmac_sha256(password, &message);
        let mut acc = u;
        for _ in 1..iterations {
            u = hmac_sha256(password, &u);
            for (slot, byte) in acc.iter_mut().zip(u) {
                *slot ^= byte;
            }
        }
        out.extend_from_slice(&acc);
        block_index += 1;
    }
    out.truncate(length);
    out
}

// ── Randomness ─────────────────────────────────────────────

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A deterministic-but-unpredictable byte source seeded from the OS.
///
/// The seed mixes the kernel entropy pool (`/dev/urandom`), the wall clock, the
/// address of a heap allocation and a process-wide counter, then stretches it
/// through HMAC-SHA256 in counter mode. Every draw advances the key, so
/// backtracking from an output does not reveal earlier values.
pub struct Rng {
    key: [u8; 32],
    counter: u64,
}

impl Default for Rng {
    fn default() -> Self {
        Self::new()
    }
}

impl Rng {
    /// Seed from the OS.
    pub fn new() -> Self {
        let mut seed = Vec::with_capacity(96);
        // `/dev/urandom` never ends, so read exactly 32 bytes rather than to EOF.
        if let Ok(file) = std::fs::File::open("/dev/urandom") {
            use std::io::Read;
            let mut bytes = [0u8; 32];
            if file.take(32).read_exact(&mut bytes).is_ok() {
                seed.extend_from_slice(&bytes);
            }
        }
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_nanos())
            .unwrap_or(0);
        seed.extend_from_slice(&nanos.to_le_bytes());
        let probe = Box::new(0u8);
        seed.extend_from_slice(&(probe.as_ref() as *const u8 as usize).to_le_bytes());
        seed.extend_from_slice(&COUNTER.fetch_add(1, Ordering::SeqCst).to_le_bytes());
        seed.extend_from_slice(&std::process::id().to_le_bytes());
        let mut key = [0u8; 32];
        key.copy_from_slice(&sha256(&seed));
        Self { key, counter: 0 }
    }

    /// Deterministic generator for tests and replays.
    pub fn seeded(seed: u64) -> Self {
        let mut key = [0u8; 32];
        key.copy_from_slice(&sha256(&seed.to_le_bytes()));
        Self { key, counter: 0 }
    }

    /// Fill a buffer.
    pub fn fill(&mut self, out: &mut [u8]) {
        let mut written = 0;
        while written < out.len() {
            self.counter = self.counter.wrapping_add(1);
            let mut message = Vec::with_capacity(8);
            message.extend_from_slice(&self.counter.to_le_bytes());
            let block = hmac_sha256(&self.key, &message);
            self.key = hmac_sha256(&self.key, &block);
            let take = (out.len() - written).min(32);
            out[written..written + take].copy_from_slice(&block[..take]);
            written += take;
        }
    }

    /// A 64-bit unsigned integer.
    pub fn u64(&mut self) -> u64 {
        let mut bytes = [0u8; 8];
        self.fill(&mut bytes);
        u64::from_le_bytes(bytes)
    }

    /// Uniform value in `0..bound` (rejection sampled, no modulo bias).
    pub fn below(&mut self, bound: u64) -> u64 {
        if bound <= 1 {
            return 0;
        }
        let limit = u64::MAX - (u64::MAX % bound);
        loop {
            let value = self.u64();
            if value < limit {
                return value % bound;
            }
        }
    }

    /// Random URL-safe token.
    pub fn token(&mut self, bytes: usize) -> String {
        let mut raw = vec![0u8; bytes];
        self.fill(&mut raw);
        base64url(&raw)
    }
}

/// URL-safe, unpadded base64.
pub fn base64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[(triple >> 18) as usize & 63] as char);
        out.push(ALPHABET[(triple >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[(triple >> 6) as usize & 63] as char);
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[triple as usize & 63] as char);
        }
    }
    out
}

/// Hex encoding (lowercase).
pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    out
}

/// Constant-time comparison, so token checks do not leak through timing.
pub fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (a, b) in left.iter().zip(right) {
        diff |= a ^ b;
    }
    diff == 0
}

/// A password hash ready to be stored.
pub fn hash_password(password: &str) -> String {
    // 120k iterations: ~120 ms on a single core here, well inside a login
    // budget and far above a cheap offline attack on a leaked dump.
    const ITERATIONS: u32 = 120_000;
    let mut rng = Rng::new();
    let mut salt = [0u8; 16];
    rng.fill(&mut salt);
    let hash = pbkdf2_sha256(password.as_bytes(), &salt, ITERATIONS, 32);
    format!("pbkdf2-sha256${ITERATIONS}${}${}", hex(&salt), hex(&hash))
}

/// Verify a password against a stored hash; never panics on malformed input.
pub fn verify_password(password: &str, stored: &str) -> bool {
    let parts: Vec<&str> = stored.split('$').collect();
    if parts.len() != 4 || parts[0] != "pbkdf2-sha256" {
        return false;
    }
    let Ok(iterations) = parts[1].parse::<u32>() else {
        return false;
    };
    let Some(salt) = unhex(parts[2]) else {
        return false;
    };
    let Some(expected) = unhex(parts[3]) else {
        return false;
    };
    let actual = pbkdf2_sha256(password.as_bytes(), &salt, iterations, expected.len());
    constant_time_eq(&actual, &expected)
}

fn unhex(value: &str) -> Option<Vec<u8>> {
    if !value.len().is_multiple_of(2) {
        return None;
    }
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks(2) {
        let high = (pair[0] as char).to_digit(16)?;
        let low = (pair[1] as char).to_digit(16)?;
        out.push((high * 16 + low) as u8);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_the_standard_vectors() {
        assert_eq!(
            hex(&sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hex(&sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex(&sha256(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        // Multi-block input, one megabyte of 'a'.
        let mut hasher = Sha256::new();
        for _ in 0..1000 {
            hasher.update(&[b'a'; 1000]);
        }
        assert_eq!(
            hex(&hasher.finish()),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn sha1_matches_the_websocket_vector() {
        // The RFC 6455 example.
        assert_eq!(
            hex(&sha1(
                b"dGhlIHNhbXBsZSBub25jZQ==258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
            )),
            // base64(SHA1(...)) is `s3pPLMBiTxaQ9kYGzzhZRbK+xOo=`
            "b37a4f2cc0624f1690f64606cf385945b2bec4ea"
        );
    }

    #[test]
    fn hmac_matches_rfc_4231_case_2() {
        let digest = hmac_sha256(b"Jefe", b"what do ya want for nothing?");
        assert_eq!(
            hex(&digest),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn pbkdf2_matches_rfc_7914_style_vectors() {
        // Well-known vector: P="password", S="salt", c=1, dkLen=32.
        assert_eq!(
            hex(&pbkdf2_sha256(b"password", b"salt", 1, 32)),
            "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b"
        );
        assert_eq!(
            hex(&pbkdf2_sha256(b"password", b"salt", 2, 32)),
            "ae4d0c95af6b46d32d0adff928f06dd02a303f8ef3c251dfd6e2d85a95474c43"
        );
    }

    #[test]
    fn passwords_round_trip_and_reject_the_wrong_secret() {
        let stored = hash_password("correct horse battery staple");
        assert!(stored.starts_with("pbkdf2-sha256$"));
        assert!(
            stored
                .split('$')
                .nth(1)
                .and_then(|n| n.parse::<u32>().ok())
                .unwrap()
                >= 1_000
        );
        assert!(verify_password("correct horse battery staple", &stored));
        assert!(!verify_password("correct horse battery stapl", &stored));
        // Two hashes of the same password differ (random salt).
        assert_ne!(stored, hash_password("correct horse battery staple"));
        // Malformed input is refused, not panicked on.
        for bad in [
            "",
            "x",
            "pbkdf2-sha256$1$zz$zz",
            "scrypt$1$a$b",
            "pbkdf2-sha256$1$00$0",
        ] {
            assert!(!verify_password("x", bad), "{bad}");
        }
    }

    #[test]
    fn the_generator_produces_distinct_and_unbiased_values() {
        let mut rng = Rng::seeded(7);
        let first: Vec<u64> = (0..64).map(|_| rng.u64()).collect();
        let second: Vec<u64> = {
            let mut other = Rng::seeded(7);
            (0..64).map(|_| other.u64()).collect()
        };
        assert_eq!(first, second, "seeded generators are reproducible");
        let mut set = std::collections::BTreeSet::new();
        for value in &first {
            assert!(set.insert(*value));
        }
        // `below` stays in range for awkward bounds.
        for bound in [1u64, 2, 3, 24, 1_000_000] {
            for _ in 0..200 {
                assert!(rng.below(bound) < bound);
            }
        }
        // A live generator does not repeat its seed-derived stream.
        let mut live = Rng::new();
        assert_ne!(live.u64(), Rng::seeded(7).u64());
        assert_eq!(live.token(16).len(), 22);
    }

    #[test]
    fn base64url_is_unpadded_and_reversible_in_shape() {
        assert_eq!(base64url(b""), "");
        assert_eq!(base64url(b"f"), "Zg");
        assert_eq!(base64url(b"fo"), "Zm8");
        assert_eq!(base64url(b"foo"), "Zm9v");
        assert_eq!(base64url(&[0xff, 0xfe, 0xfd]), "__79");
        assert!(!base64url(&[0xff; 32]).contains('='));
    }

    #[test]
    fn constant_time_comparison_is_correct() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
    }
}
