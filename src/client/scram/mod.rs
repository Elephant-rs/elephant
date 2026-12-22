//! SCRAM-SHA-256 and SCRAM-SHA-256-PLUS clients (RFC 5802, RFC 7677) as
//! used by PostgreSQL.
//!
//! PostgreSQL takes the user name from the startup message, so the SCRAM
//! user name is sent empty. Passwords are used as their UTF-8 bytes without
//! SASLprep normalization; a password that SASLprep would change cannot be
//! used.

mod base64;
#[cfg(feature = "tls")]
mod channel_binding;

#[cfg(feature = "tls")]
pub(crate) use channel_binding::server_end_point;

use crate::crypto::{hmac_sha256 as hmac, sha256};

use super::AuthenticationError;

pub(crate) const MECHANISM: &str = "SCRAM-SHA-256";
pub(crate) const MECHANISM_PLUS: &str = "SCRAM-SHA-256-PLUS";

/// The client's channel binding choice, announced in the GS2 header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Binding {
    /// `n`: the client does not bind, because there is no TLS or binding
    /// is disabled.
    None,
    /// `y`: the client could bind but the server did not offer
    /// SCRAM-SHA-256-PLUS. A server that does support it rejects this, which
    /// detects an attacker removing the offer.
    NotOffered,
    /// `p=tls-server-end-point` with the certificate hash.
    ServerEndPoint(Vec<u8>),
}

impl Binding {
    pub(crate) fn mechanism(&self) -> &'static str {
        match self {
            Self::ServerEndPoint(_) => MECHANISM_PLUS,
            Self::None | Self::NotOffered => MECHANISM,
        }
    }

    /// The GS2 header, with no authorization identity.
    fn header(&self) -> &'static str {
        match self {
            Self::None => "n,,",
            Self::NotOffered => "y,,",
            Self::ServerEndPoint(_) => "p=tls-server-end-point,,",
        }
    }

    /// The `c=` attribute of the final message: the header and binding data.
    fn attribute(&self) -> String {
        let mut input = self.header().as_bytes().to_vec();
        if let Self::ServerEndPoint(data) = self {
            input.extend_from_slice(data);
        }
        base64::encode(&input)
    }
}

/// `Hi()` from RFC 5802: PBKDF2 with HMAC-SHA-256 and one output block.
fn salted_password(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 32] {
    let mut block = hmac(password, &[salt, &1_u32.to_be_bytes()].concat());
    let mut result = block;
    for _ in 1..iterations {
        block = hmac(password, &block);
        for (output, byte) in result.iter_mut().zip(block) {
            *output ^= byte;
        }
    }
    result
}

/// The client side of one SCRAM exchange, before the server's first message.
pub(crate) struct ScramClient {
    nonce: String,
    client_first_bare: String,
    binding: Binding,
}

/// The client side of one SCRAM exchange, waiting for the server's signature.
pub(crate) struct ScramVerifier {
    server_signature: [u8; 32],
}

impl ScramClient {
    /// Starts an exchange with a fresh nonce from the operating system.
    pub(crate) fn new(binding: Binding) -> Result<Self, AuthenticationError> {
        let mut random = [0_u8; 18];
        getrandom::fill(&mut random).map_err(|_| AuthenticationError::RandomUnavailable)?;
        Ok(Self::with_nonce("", base64::encode(&random), binding))
    }

    fn with_nonce(user: &str, nonce: String, binding: Binding) -> Self {
        Self {
            client_first_bare: format!("n={user},r={nonce}"),
            nonce,
            binding,
        }
    }

    pub(crate) fn client_first_message(&self) -> String {
        format!("{}{}", self.binding.header(), self.client_first_bare)
    }

    /// Answers the server's first message with the client proof.
    pub(crate) fn client_final_message(
        self,
        password: &[u8],
        server_first: &[u8],
    ) -> Result<(String, ScramVerifier), AuthenticationError> {
        let server_first = std::str::from_utf8(server_first)
            .map_err(|_| AuthenticationError::InvalidServerMessage)?;
        let mut nonce = None;
        let mut salt = None;
        let mut iterations = None;
        for attribute in server_first.split(',') {
            match attribute.split_once('=') {
                Some(("r", value)) => nonce = Some(value),
                Some(("s", value)) => salt = Some(value),
                Some(("i", value)) => iterations = Some(value),
                Some(("e", _)) => return Err(AuthenticationError::ServerRejected),
                _ => {}
            }
        }
        let nonce = nonce.ok_or(AuthenticationError::InvalidServerMessage)?;
        if !nonce.starts_with(&self.nonce) || nonce.len() == self.nonce.len() {
            return Err(AuthenticationError::NonceMismatch);
        }
        let salt = salt
            .and_then(base64::decode)
            .ok_or(AuthenticationError::InvalidServerMessage)?;
        let iterations = iterations
            .and_then(|value| value.parse::<u32>().ok())
            .filter(|value| *value > 0)
            .ok_or(AuthenticationError::InvalidServerMessage)?;

        let salted_password = salted_password(password, &salt, iterations);
        let client_key = hmac(&salted_password, b"Client Key");
        let stored_key = sha256(&client_key);

        let client_final_without_proof = format!("c={},r={nonce}", self.binding.attribute());
        let auth_message = format!(
            "{},{server_first},{client_final_without_proof}",
            self.client_first_bare
        );

        let client_signature = hmac(&stored_key, auth_message.as_bytes());
        let mut proof = client_key;
        for (output, byte) in proof.iter_mut().zip(client_signature) {
            *output ^= byte;
        }

        let server_key = hmac(&salted_password, b"Server Key");
        let server_signature = hmac(&server_key, auth_message.as_bytes());

        Ok((
            format!("{client_final_without_proof},p={}", base64::encode(&proof)),
            ScramVerifier { server_signature },
        ))
    }
}

impl ScramVerifier {
    /// Checks that the server proved knowledge of the password.
    pub(crate) fn verify(&self, server_final: &[u8]) -> Result<(), AuthenticationError> {
        let server_final = std::str::from_utf8(server_final)
            .map_err(|_| AuthenticationError::InvalidServerMessage)?;
        if server_final.starts_with("e=") {
            return Err(AuthenticationError::ServerRejected);
        }
        let signature = server_final
            .split(',')
            .find_map(|attribute| attribute.strip_prefix("v="))
            .and_then(base64::decode)
            .ok_or(AuthenticationError::InvalidServerMessage)?;
        if signature == self.server_signature {
            Ok(())
        } else {
            Err(AuthenticationError::InvalidServerSignature)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLIENT_NONCE: &str = "rOprNGfwEbeRWgbNEkqO";
    const SERVER_FIRST: &str =
        "r=rOprNGfwEbeRWgbNEkqO%hvYDpWUa2RaTCAfuxFIlj)hNlF$k0,s=W22ZaJ0SNY7soEsUEjb6gQ==,i=4096";

    fn rfc_7677_client() -> ScramClient {
        ScramClient::with_nonce("user", CLIENT_NONCE.to_owned(), Binding::None)
    }

    #[test]
    fn rfc_7677_test_vector() {
        let client = rfc_7677_client();
        assert_eq!(
            client.client_first_message(),
            "n,,n=user,r=rOprNGfwEbeRWgbNEkqO"
        );

        let (client_final, verifier) = client
            .client_final_message(b"pencil", SERVER_FIRST.as_bytes())
            .unwrap();
        assert_eq!(
            client_final,
            "c=biws,r=rOprNGfwEbeRWgbNEkqO%hvYDpWUa2RaTCAfuxFIlj)hNlF$k0,p=dHzbZapWIk4jUhN+Ute9ytag9zjfMHgsqmmiz7AndVQ="
        );
        assert_eq!(
            verifier.verify(b"v=6rriTRBi23WpRR/wtup+mMhUZUn/dB5nLTJRsjl95G4="),
            Ok(())
        );
    }

    #[test]
    fn invalid_server_signature_is_rejected() {
        let (_, verifier) = rfc_7677_client()
            .client_final_message(b"pencil", SERVER_FIRST.as_bytes())
            .unwrap();

        assert_eq!(
            verifier.verify(b"v=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="),
            Err(AuthenticationError::InvalidServerSignature)
        );
        assert_eq!(
            verifier.verify(b"e=invalid-proof"),
            Err(AuthenticationError::ServerRejected)
        );
        assert_eq!(
            verifier.verify(b"x=1"),
            Err(AuthenticationError::InvalidServerMessage)
        );
    }

    #[test]
    fn server_nonce_must_extend_the_client_nonce() {
        for server_first in [
            "r=someoneElsesNonce,s=W22ZaJ0SNY7soEsUEjb6gQ==,i=4096",
            "r=rOprNGfwEbeRWgbNEkqO,s=W22ZaJ0SNY7soEsUEjb6gQ==,i=4096",
        ] {
            assert!(matches!(
                rfc_7677_client().client_final_message(b"pencil", server_first.as_bytes()),
                Err(AuthenticationError::NonceMismatch)
            ));
        }
    }

    #[test]
    fn malformed_server_first_messages_are_rejected() {
        for server_first in [
            "r=rOprNGfwEbeRWgbNEkqOxyz,i=4096",
            "r=rOprNGfwEbeRWgbNEkqOxyz,s=!!!!,i=4096",
            "r=rOprNGfwEbeRWgbNEkqOxyz,s=W22ZaJ0SNY7soEsUEjb6gQ==,i=0",
            "r=rOprNGfwEbeRWgbNEkqOxyz,s=W22ZaJ0SNY7soEsUEjb6gQ==",
            "s=W22ZaJ0SNY7soEsUEjb6gQ==,i=4096",
        ] {
            assert!(matches!(
                rfc_7677_client().client_final_message(b"pencil", server_first.as_bytes()),
                Err(AuthenticationError::InvalidServerMessage)
            ));
        }
    }

    #[test]
    fn channel_binding_changes_the_header_and_the_final_message() {
        let data = vec![0xde, 0xad, 0xbe, 0xef];
        let client = ScramClient::with_nonce(
            "",
            CLIENT_NONCE.to_owned(),
            Binding::ServerEndPoint(data.clone()),
        );
        assert_eq!(client.binding.mechanism(), MECHANISM_PLUS);
        assert_eq!(
            client.client_first_message(),
            "p=tls-server-end-point,,n=,r=rOprNGfwEbeRWgbNEkqO"
        );
        let (client_final, _) = client
            .client_final_message(b"pencil", SERVER_FIRST.as_bytes())
            .unwrap();
        let expected = base64::encode(&[b"p=tls-server-end-point,,".as_slice(), &data].concat());
        assert!(client_final.starts_with(&format!("c={expected},")));

        let client = ScramClient::with_nonce("", CLIENT_NONCE.to_owned(), Binding::NotOffered);
        assert_eq!(client.binding.mechanism(), MECHANISM);
        assert!(client.client_first_message().starts_with("y,,"));
        let (client_final, _) = client
            .client_final_message(b"pencil", SERVER_FIRST.as_bytes())
            .unwrap();
        assert!(client_final.starts_with("c=eSws,"));
    }

    #[test]
    fn fresh_nonces_differ() {
        let first = ScramClient::new(Binding::None).unwrap();
        let second = ScramClient::new(Binding::None).unwrap();
        assert_ne!(first.nonce, second.nonce);
        assert_eq!(first.nonce.len(), 24);
    }
}
