//! The authentication exchange of the startup phase.

use crate::error::Error;
use crate::protocol::{self, Authentication, BackendMessage, ProtocolError};

use super::super::scram::{self, Binding, ScramClient, ScramVerifier};
use super::super::{ChannelBinding, ConnectOptions, ConnectionError, DatabaseError, md5};
use super::{Connection, unexpected};

impl Connection {
    pub(super) async fn authenticate(
        &mut self,
        options: &ConnectOptions,
        user: &str,
    ) -> Result<(), Error> {
        let binding_required = options.channel_binding_value() == ChannelBinding::Require;
        let mut bound = false;
        let mut scram: Option<ScramClient> = None;
        let mut verifier: Option<ScramVerifier> = None;
        loop {
            let authentication = match self.receive().await? {
                BackendMessage::Authentication(authentication) => authentication,
                BackendMessage::ErrorResponse(fields) => {
                    return Err(DatabaseError::from_fields(fields).into());
                }
                BackendMessage::NoticeResponse(fields) => {
                    crate::observability::notice(&fields);
                    continue;
                }
                other => return Err(unexpected(&other).into()),
            };
            let password = || {
                options
                    .password_value()
                    .ok_or(ConnectionError::PasswordRequired)
            };
            self.buffer.clear();
            match authentication {
                Authentication::Ok if binding_required && !bound => {
                    return Err(ConnectionError::ChannelBindingUnavailable.into());
                }
                Authentication::Ok => return Ok(()),
                // A password is never sent in a form channel binding cannot
                // protect when binding is required.
                Authentication::CleartextPassword | Authentication::Md5Password { .. }
                    if binding_required =>
                {
                    return Err(ConnectionError::ChannelBindingUnavailable.into());
                }
                Authentication::CleartextPassword => {
                    protocol::password(&mut self.buffer, password()?)?;
                }
                Authentication::Md5Password { salt } => {
                    let hash = md5::password_hash(user, password()?, salt);
                    protocol::password(&mut self.buffer, &hash)?;
                }
                Authentication::Sasl { mechanisms } => {
                    let binding = self.binding(options, &mechanisms)?;
                    if !mechanisms
                        .iter()
                        .any(|mechanism| mechanism == binding.mechanism())
                    {
                        return Err(ConnectionError::UnsupportedAuthentication {
                            method: format!("SASL ({})", mechanisms.join(", ")),
                        }
                        .into());
                    }
                    password()?;
                    bound = matches!(binding, Binding::ServerEndPoint(_));
                    let mechanism = binding.mechanism();
                    let client =
                        ScramClient::new(binding).map_err(ConnectionError::Authentication)?;
                    protocol::sasl_initial_response(
                        &mut self.buffer,
                        mechanism,
                        client.client_first_message().as_bytes(),
                    )?;
                    scram = Some(client);
                }
                Authentication::SaslContinue(server_first) => {
                    let client = scram
                        .take()
                        .ok_or(ProtocolError::UnexpectedMessage { message: b'R' })?;
                    let (client_final, server_verifier) = client
                        .client_final_message(password()?.as_bytes(), &server_first)
                        .map_err(ConnectionError::Authentication)?;
                    protocol::sasl_response(&mut self.buffer, client_final.as_bytes())?;
                    verifier = Some(server_verifier);
                }
                Authentication::SaslFinal(server_final) => {
                    verifier
                        .take()
                        .ok_or(ProtocolError::UnexpectedMessage { message: b'R' })?
                        .verify(&server_final)
                        .map_err(ConnectionError::Authentication)?;
                    continue;
                }
                Authentication::Unsupported(code) => {
                    return Err(ConnectionError::UnsupportedAuthentication {
                        method: authentication_method_name(code),
                    }
                    .into());
                }
            }
            self.flush().await?;
        }
    }

    /// Chooses the SCRAM channel binding from the settings, the TLS state
    /// and the mechanisms the server offers.
    fn binding(
        &self,
        options: &ConnectOptions,
        mechanisms: &[String],
    ) -> Result<Binding, ConnectionError> {
        let mode = options.channel_binding_value();
        if mode == ChannelBinding::Disable || !self.transport.is_tls() {
            return match mode {
                ChannelBinding::Require => Err(ConnectionError::ChannelBindingUnavailable),
                ChannelBinding::Disable | ChannelBinding::Prefer => Ok(Binding::None),
            };
        }
        let offered = mechanisms
            .iter()
            .any(|mechanism| mechanism == scram::MECHANISM_PLUS);
        match (offered, self.server_end_point()) {
            (true, Some(data)) => Ok(Binding::ServerEndPoint(data)),
            _ if mode == ChannelBinding::Require => Err(ConnectionError::ChannelBindingUnavailable),
            (false, _) => Ok(Binding::NotOffered),
            // The server's certificate defines no binding hash, so the
            // client cannot bind.
            (true, None) => Ok(Binding::None),
        }
    }

    #[cfg(feature = "tls")]
    fn server_end_point(&self) -> Option<Vec<u8>> {
        scram::server_end_point(self.transport.server_certificate()?)
    }

    #[cfg(not(feature = "tls"))]
    fn server_end_point(&self) -> Option<Vec<u8>> {
        None
    }
}

fn authentication_method_name(code: i32) -> String {
    match code {
        2 => "Kerberos V5".to_owned(),
        6 => "SCM credentials".to_owned(),
        7 | 8 => "GSSAPI".to_owned(),
        9 => "SSPI".to_owned(),
        code => format!("authentication request code {code}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_methods_are_named() {
        assert_eq!(authentication_method_name(7), "GSSAPI");
        assert_eq!(authentication_method_name(9), "SSPI");
        assert_eq!(
            authentication_method_name(42),
            "authentication request code 42"
        );
    }
}
