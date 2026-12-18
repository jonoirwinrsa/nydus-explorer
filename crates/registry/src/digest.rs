use anyhow::{bail, Result};
use sha2::{Digest, Sha256};
use std::io::Write;

pub fn to_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

pub fn sha256_digest(bytes: &[u8]) -> String {
    format!("sha256:{}", to_hex(&Sha256::digest(bytes)))
}

pub fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn validate_digest(digest: &str) -> Result<&str> {
    match digest.strip_prefix("sha256:") {
        Some(hex) if is_sha256_hex(hex) => Ok(hex),
        _ => bail!("invalid digest {digest:?}, expected sha256:<64 hex characters>"),
    }
}

pub fn validate_blob_id(blob_id: &str) -> Result<()> {
    if !is_sha256_hex(blob_id) {
        bail!("invalid blob id {blob_id:?}, expected 64 lowercase hex characters");
    }
    Ok(())
}

pub fn verify_digest(bytes: &[u8], expected: &str) -> Result<()> {
    validate_digest(expected)?;
    let actual = sha256_digest(bytes);
    if actual != expected {
        bail!("digest mismatch: expected {expected}, got {actual}");
    }
    Ok(())
}

pub struct HashingWriter<W> {
    inner: W,
    hasher: Sha256,
}

impl<W: Write> HashingWriter<W> {
    pub fn new(inner: W) -> Self {
        Self {
            inner,
            hasher: Sha256::new(),
        }
    }

    pub fn finish(self) -> (W, String) {
        let digest = format!("sha256:{}", to_hex(&self.hasher.finalize()));
        (self.inner, digest)
    }
}

impl<W: Write> Write for HashingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.hasher.update(&buf[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ABC: &str = "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn digest_of_known_bytes() {
        assert_eq!(sha256_digest(b"abc"), ABC);
    }

    #[test]
    fn validates_digest_shape() {
        assert!(validate_digest(ABC).is_ok());
        assert!(validate_digest("sha256:abc").is_err());
        assert!(validate_digest(&ABC.to_uppercase()).is_err());
        assert!(validate_digest(&format!("{ABC}/../x")).is_err());
        assert!(validate_digest("sha512:ba78").is_err());
        assert!(validate_digest(&ABC.replace("sha256:", "")).is_err());
    }

    #[test]
    fn validates_blob_id_shape() {
        assert!(validate_blob_id(&ABC["sha256:".len()..]).is_ok());
        assert!(validate_blob_id("abc").is_err());
        assert!(validate_blob_id(&format!("{}/x", &ABC["sha256:".len()..ABC.len() - 2])).is_err());
    }

    #[test]
    fn verify_detects_mismatch() {
        assert!(verify_digest(b"abc", ABC).is_ok());
        let err = verify_digest(b"abd", ABC).unwrap_err().to_string();
        assert!(err.contains("mismatch"), "{err}");
    }

    #[test]
    fn hashing_writer_matches_one_shot() {
        let mut w = HashingWriter::new(Vec::new());
        w.write_all(b"a").unwrap();
        w.write_all(b"bc").unwrap();
        let (buf, digest) = w.finish();
        assert_eq!(buf, b"abc");
        assert_eq!(digest, ABC);
    }
}
