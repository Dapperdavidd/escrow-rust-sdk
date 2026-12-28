//! Hashing the paperwork behind a delivery.
//!
//! The program stores 32 bytes and never looks at what they are of. What the
//! hash covers is between the buyer and the seller; this hashes a file's bytes
//! with SHA-256, which is the obvious reading of "the hash of the invoice" and
//! is what both sides can reproduce with `sha256sum`.

use std::path::Path;

use anyhow::{Context, Result};
use sha2::{Digest, Sha256};

/// The SHA-256 of a file's contents.
pub fn hash_file(path: &Path) -> Result<[u8; 32]> {
    let bytes = std::fs::read(path)
        .with_context(|| format!("reading the evidence file at {}", path.display()))?;
    Ok(Sha256::digest(bytes).into())
}

/// Reads a 32-byte hash written as hex.
///
/// For a caller who hashed the document themselves, or who is anchoring
/// something that is not a local file.
pub fn parse_hex(input: &str) -> Result<[u8; 32]> {
    let trimmed = input.trim().trim_start_matches("0x");
    anyhow::ensure!(
        trimmed.len() == 64,
        "a hash is 64 hex characters, got {}",
        trimmed.len()
    );

    let mut out = [0u8; 32];
    for (index, byte) in out.iter_mut().enumerate() {
        let pair = &trimmed[index * 2..index * 2 + 2];
        *byte = u8::from_str_radix(pair, 16)
            .with_context(|| format!("{pair:?} is not a pair of hex digits"))?;
    }
    Ok(out)
}

/// Writes a hash as lowercase hex, which is how `sha256sum` prints one.
pub fn to_hex(hash: &[u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for byte in hash {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trips() {
        let hash = [7u8; 32];
        assert_eq!(parse_hex(&to_hex(&hash)).unwrap(), hash);
    }

    #[test]
    fn a_known_digest_is_what_sha256sum_prints() {
        // `printf '' | sha256sum`
        let empty: [u8; 32] = Sha256::digest(b"").into();
        assert_eq!(
            to_hex(&empty),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn a_0x_prefix_is_accepted_and_bad_input_is_not() {
        assert_eq!(
            parse_hex(&format!("0x{}", "00".repeat(32))).unwrap(),
            [0; 32]
        );
        assert!(parse_hex("deadbeef").is_err());
        assert!(parse_hex(&"zz".repeat(32)).is_err());
    }
}
