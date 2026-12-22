//! `tls-server-end-point` channel binding data (RFC 5929, section 4.1): a
//! hash of the server's certificate, with the hash function of the
//! certificate's own signature, except that MD5 and SHA-1 become SHA-256.

use ring::digest;

use crate::crypto::sha256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hash {
    Sha256,
    Sha384,
    Sha512,
}

/// The hash of a DER certificate, or `None` when its signature algorithm
/// does not determine a single hash function (RSASSA-PSS, Ed25519), in
/// which case the binding is undefined.
pub(crate) fn server_end_point(certificate: &[u8]) -> Option<Vec<u8>> {
    Some(match signature_hash(certificate)? {
        Hash::Sha256 => sha256(certificate).to_vec(),
        Hash::Sha384 => digest::digest(&digest::SHA384, certificate)
            .as_ref()
            .to_vec(),
        Hash::Sha512 => digest::digest(&digest::SHA512, certificate)
            .as_ref()
            .to_vec(),
    })
}

/// `Certificate ::= SEQUENCE { tbsCertificate, signatureAlgorithm, signature }`,
/// where `signatureAlgorithm` starts with the algorithm's OID.
fn signature_hash(certificate: &[u8]) -> Option<Hash> {
    const SEQUENCE: u8 = 0x30;
    const OID: u8 = 0x06;
    let (certificate, _) = element(certificate, SEQUENCE)?;
    let (_, rest) = element(certificate, SEQUENCE)?;
    let (algorithm, _) = element(rest, SEQUENCE)?;
    let (oid, _) = element(algorithm, OID)?;
    hash_of(oid)
}

fn hash_of(oid: &[u8]) -> Option<Hash> {
    const RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01];
    const ECDSA_SHA1: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x01];
    const ECDSA_SHA2: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03];
    if oid == ECDSA_SHA1 {
        return Some(Hash::Sha256);
    }
    if let Some(suffix) = oid.strip_prefix(RSA) {
        return match suffix {
            // md5WithRSAEncryption, sha1WithRSAEncryption, sha256WithRSAEncryption
            [0x04] | [0x05] | [0x0b] => Some(Hash::Sha256),
            [0x0c] => Some(Hash::Sha384),
            [0x0d] => Some(Hash::Sha512),
            _ => None,
        };
    }
    match oid.strip_prefix(ECDSA_SHA2)? {
        [0x02] => Some(Hash::Sha256),
        [0x03] => Some(Hash::Sha384),
        [0x04] => Some(Hash::Sha512),
        _ => None,
    }
}

/// One DER element with the expected tag: its contents and what follows.
fn element(bytes: &[u8], tag: u8) -> Option<(&[u8], &[u8])> {
    let (&actual, rest) = bytes.split_first()?;
    if actual != tag {
        return None;
    }
    let (&first, rest) = rest.split_first()?;
    let (length, rest) = if first < 0x80 {
        (usize::from(first), rest)
    } else {
        let count = usize::from(first & 0x7f);
        if count == 0 || count > std::mem::size_of::<usize>() || rest.len() < count {
            return None;
        }
        let (length, rest) = rest.split_at(count);
        let length = length
            .iter()
            .fold(0_usize, |length, byte| (length << 8) | usize::from(*byte));
        (length, rest)
    };
    if rest.len() < length {
        return None;
    }
    Some(rest.split_at(length))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A certificate skeleton with the given signature algorithm OID.
    fn certificate(oid: &[u8]) -> Vec<u8> {
        let tbs = [0x30, 0x03, 0x02, 0x01, 0x02];
        let mut algorithm = vec![0x06, u8::try_from(oid.len()).unwrap()];
        algorithm.extend_from_slice(oid);
        let mut body = tbs.to_vec();
        body.push(0x30);
        body.push(u8::try_from(algorithm.len()).unwrap());
        body.extend_from_slice(&algorithm);
        body.extend_from_slice(&[0x03, 0x01, 0x00]);
        let mut certificate = vec![0x30, 0x81, u8::try_from(body.len()).unwrap()];
        certificate.extend_from_slice(&body);
        certificate
    }

    const RSA_SHA256: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0b];
    const RSA_SHA1: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x05];
    const RSA_PSS: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0a];
    const ECDSA_SHA384: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x03];
    const ED25519: &[u8] = &[0x2b, 0x65, 0x70];

    #[test]
    fn the_signature_hash_is_used_and_weak_hashes_become_sha256() {
        assert_eq!(signature_hash(&certificate(RSA_SHA256)), Some(Hash::Sha256));
        assert_eq!(signature_hash(&certificate(RSA_SHA1)), Some(Hash::Sha256));
        assert_eq!(
            signature_hash(&certificate(ECDSA_SHA384)),
            Some(Hash::Sha384)
        );
    }

    #[test]
    fn algorithms_without_a_single_hash_have_no_binding() {
        assert_eq!(server_end_point(&certificate(RSA_PSS)), None);
        assert_eq!(server_end_point(&certificate(ED25519)), None);
        assert_eq!(server_end_point(&[0x30, 0x05, 0x00]), None);
    }

    #[test]
    fn the_whole_certificate_is_hashed() {
        let der = certificate(ECDSA_SHA384);
        let expected = digest::digest(&digest::SHA384, &der);
        assert_eq!(server_end_point(&der).as_deref(), Some(expected.as_ref()));
        let der = certificate(RSA_SHA256);
        assert_eq!(server_end_point(&der), Some(sha256(&der).to_vec()));
    }
}
