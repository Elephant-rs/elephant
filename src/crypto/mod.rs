//! The hash functions PostgreSQL authentication needs: SHA-256 and
//! HMAC-SHA-256 for SCRAM, MD5 for the legacy `md5` method.
//!
//! They are implemented here, instead of depending on external crates, to
//! keep Elephant's dependency tree minimal (see `docs/architecture.md`,
//! section 27). They are verified against the official test vectors and are
//! only used to compute client-side authentication proofs.

mod hmac;
mod md5;
mod sha256;

pub(crate) use hmac::hmac_sha256;
pub(crate) use md5::md5;
pub(crate) use sha256::sha256;

#[cfg(any(test, feature = "migrate"))]
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
