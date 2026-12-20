//! Signature verification shared by the catalogue bot and the independent Pages verifier.
use std::{fs, io::Read, path::Path};

use minisign_verify::{PublicKey, Signature};

pub const MAX_INDEX: u64 = 16 << 20;
pub const MAX_SIGNATURE: u64 = 16 << 10;

#[allow(dead_code)]
pub const TRUSTED_COMMENT_V3: &str = "Sunrise mod registry v3";

pub fn verified_bytes(path: &Path, sig: &Path, key: &Path) -> Result<Vec<u8>, String> {
    verified_bytes_with_comment(path, sig, key, |_| true)
}

#[allow(dead_code)]
pub fn verified_bytes_with_comment(
    path: &Path,
    sig: &Path,
    key: &Path,
    comment_ok: impl FnOnce(&str) -> bool,
) -> Result<Vec<u8>, String> {
    let bytes = read_bounded(path, MAX_INDEX, "index")?;
    let sig_bytes = read_bounded(sig, MAX_SIGNATURE, "index signature")?;
    if !sig_bytes.ends_with(b"\n")
        || sig_bytes.contains(&b'\r')
        || sig_bytes[..sig_bytes.len() - 1]
            .split(|&b| b == b'\n')
            .count()
            != 4
    {
        return Err("invalid index signature file: expected 4 LF-terminated lines".into());
    }
    let sig_text = std::str::from_utf8(&sig_bytes)
        .map_err(|e| format!("invalid index signature file: {e}"))?;
    let signature =
        Signature::decode(sig_text).map_err(|e| format!("invalid index signature file: {e}"))?;
    let key = PublicKey::from_file(key).map_err(|e| format!("invalid index public key: {e}"))?;
    if !comment_ok(signature.trusted_comment()) {
        return Err(
            "index signature verification failed: trusted comment does not match expected registry schema"
                .into(),
        );
    }
    key.verify(&bytes, &signature, false)
        .map_err(|e| format!("index signature verification failed: {e}"))?;
    Ok(bytes)
}

fn read_bounded(path: &Path, limit: u64, label: &str) -> Result<Vec<u8>, String> {
    let file = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() as u64 > limit {
        return Err(format!("{label} exceeds {limit} bytes"));
    }
    Ok(bytes)
}
