//! Frontend (client to server) message encoding.

use super::ProtocolError;

const PROTOCOL_VERSION_3_0: i32 = 196_608;
/// The request codes PostgreSQL reserves for these untyped messages.
#[cfg_attr(not(feature = "tls"), allow(dead_code))]
const SSL_REQUEST_CODE: i32 = 80_877_103;
const CANCEL_REQUEST_CODE: i32 = 80_877_102;

/// One `Bind` parameter: its format and its bytes, `None` being SQL NULL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BindParameter<'a> {
    pub(crate) binary: bool,
    pub(crate) value: Option<&'a [u8]>,
}

/// Appends a message with a type byte, reserving and then filling its length.
fn message(
    buffer: &mut Vec<u8>,
    tag: u8,
    body: impl FnOnce(&mut Vec<u8>) -> Result<(), ProtocolError>,
) -> Result<(), ProtocolError> {
    buffer.push(tag);
    framed(buffer, body)
}

fn framed(
    buffer: &mut Vec<u8>,
    body: impl FnOnce(&mut Vec<u8>) -> Result<(), ProtocolError>,
) -> Result<(), ProtocolError> {
    let start = buffer.len();
    buffer.extend_from_slice(&[0; 4]);
    body(buffer)?;
    let length = i32::try_from(buffer.len() - start).map_err(|_| ProtocolError::MessageTooLarge)?;
    buffer[start..start + 4].copy_from_slice(&length.to_be_bytes());
    Ok(())
}

fn cstring(buffer: &mut Vec<u8>, value: &str) -> Result<(), ProtocolError> {
    if value.as_bytes().contains(&0) {
        return Err(ProtocolError::NulInString);
    }
    buffer.extend_from_slice(value.as_bytes());
    buffer.push(0);
    Ok(())
}

fn length_prefixed(buffer: &mut Vec<u8>, value: &[u8]) -> Result<(), ProtocolError> {
    let length = i32::try_from(value.len()).map_err(|_| ProtocolError::MessageTooLarge)?;
    buffer.extend_from_slice(&length.to_be_bytes());
    buffer.extend_from_slice(value);
    Ok(())
}

/// `StartupMessage`, which has no type byte.
pub(crate) fn startup(
    buffer: &mut Vec<u8>,
    parameters: &[(&str, &str)],
) -> Result<(), ProtocolError> {
    framed(buffer, |buffer| {
        buffer.extend_from_slice(&PROTOCOL_VERSION_3_0.to_be_bytes());
        for (name, value) in parameters {
            cstring(buffer, name)?;
            cstring(buffer, value)?;
        }
        buffer.push(0);
        Ok(())
    })
}

/// `PasswordMessage`, used for cleartext and MD5 authentication.
pub(crate) fn password(buffer: &mut Vec<u8>, password: &str) -> Result<(), ProtocolError> {
    message(buffer, b'p', |buffer| cstring(buffer, password))
}

pub(crate) fn sasl_initial_response(
    buffer: &mut Vec<u8>,
    mechanism: &str,
    data: &[u8],
) -> Result<(), ProtocolError> {
    message(buffer, b'p', |buffer| {
        cstring(buffer, mechanism)?;
        length_prefixed(buffer, data)
    })
}

pub(crate) fn sasl_response(buffer: &mut Vec<u8>, data: &[u8]) -> Result<(), ProtocolError> {
    message(buffer, b'p', |buffer| {
        buffer.extend_from_slice(data);
        Ok(())
    })
}

/// `Parse` into a statement (`""` is the unnamed one). A type OID of 0
/// leaves that parameter's type for the server to infer.
pub(crate) fn parse(
    buffer: &mut Vec<u8>,
    statement: &str,
    sql: &str,
    parameter_types: &[u32],
) -> Result<(), ProtocolError> {
    let count = parameter_count(parameter_types.len())?;
    message(buffer, b'P', |buffer| {
        cstring(buffer, statement)?;
        cstring(buffer, sql)?;
        buffer.extend_from_slice(&count.to_be_bytes());
        for type_oid in parameter_types {
            buffer.extend_from_slice(&type_oid.to_be_bytes());
        }
        Ok(())
    })
}

/// `Bind` of a statement to the unnamed portal. Result columns are all
/// requested in binary or all in text.
pub(crate) fn bind(
    buffer: &mut Vec<u8>,
    statement: &str,
    parameters: &[BindParameter<'_>],
    binary_results: bool,
) -> Result<(), ProtocolError> {
    let count = parameter_count(parameters.len())?;
    message(buffer, b'B', |buffer| {
        cstring(buffer, "")?;
        cstring(buffer, statement)?;
        buffer.extend_from_slice(&count.to_be_bytes());
        for parameter in parameters {
            buffer.extend_from_slice(&i16::from(parameter.binary).to_be_bytes());
        }
        buffer.extend_from_slice(&count.to_be_bytes());
        for parameter in parameters {
            match parameter.value {
                None => buffer.extend_from_slice(&(-1_i32).to_be_bytes()),
                Some(value) => length_prefixed(buffer, value)?,
            }
        }
        buffer.extend_from_slice(&1_i16.to_be_bytes());
        buffer.extend_from_slice(&i16::from(binary_results).to_be_bytes());
        Ok(())
    })
}

fn parameter_count(count: usize) -> Result<u16, ProtocolError> {
    u16::try_from(count).map_err(|_| ProtocolError::TooManyParameters { count })
}

/// `Close` of a prepared statement.
pub(crate) fn close_statement(buffer: &mut Vec<u8>, statement: &str) -> Result<(), ProtocolError> {
    message(buffer, b'C', |buffer| {
        buffer.push(b'S');
        cstring(buffer, statement)
    })
}

/// `SSLRequest`, sent before the startup message to ask for TLS.
#[cfg_attr(not(feature = "tls"), allow(dead_code))]
pub(crate) fn ssl_request(buffer: &mut Vec<u8>) -> Result<(), ProtocolError> {
    framed(buffer, |buffer| {
        buffer.extend_from_slice(&SSL_REQUEST_CODE.to_be_bytes());
        Ok(())
    })
}

/// `CancelRequest`, sent on a new connection to interrupt a running query.
pub(crate) fn cancel_request(
    buffer: &mut Vec<u8>,
    process_id: i32,
    secret_key: &[u8],
) -> Result<(), ProtocolError> {
    framed(buffer, |buffer| {
        buffer.extend_from_slice(&CANCEL_REQUEST_CODE.to_be_bytes());
        buffer.extend_from_slice(&process_id.to_be_bytes());
        buffer.extend_from_slice(secret_key);
        Ok(())
    })
}

pub(crate) fn describe_portal(buffer: &mut Vec<u8>) -> Result<(), ProtocolError> {
    message(buffer, b'D', |buffer| {
        buffer.push(b'P');
        cstring(buffer, "")
    })
}

/// `Execute` of the unnamed portal, fetching all rows.
/// Executes the unnamed portal. With `max_rows` above zero, the server
/// stops after that many rows with `PortalSuspended`.
pub(crate) fn execute(buffer: &mut Vec<u8>, max_rows: u32) -> Result<(), ProtocolError> {
    let max_rows = i32::try_from(max_rows).unwrap_or(i32::MAX);
    message(buffer, b'E', |buffer| {
        cstring(buffer, "")?;
        buffer.extend_from_slice(&max_rows.to_be_bytes());
        Ok(())
    })
}

pub(crate) fn sync(buffer: &mut Vec<u8>) -> Result<(), ProtocolError> {
    message(buffer, b'S', |_| Ok(()))
}

pub(crate) fn terminate(buffer: &mut Vec<u8>) -> Result<(), ProtocolError> {
    message(buffer, b'X', |_| Ok(()))
}

/// `Query`, the simple query protocol. Used only for `COPY`, whose data
/// flows between the statement and its completion.
pub(crate) fn query(buffer: &mut Vec<u8>, sql: &str) -> Result<(), ProtocolError> {
    message(buffer, b'Q', |buffer| cstring(buffer, sql))
}

pub(crate) fn copy_data(buffer: &mut Vec<u8>, data: &[u8]) -> Result<(), ProtocolError> {
    message(buffer, b'd', |buffer| {
        buffer.extend_from_slice(data);
        Ok(())
    })
}

pub(crate) fn copy_done(buffer: &mut Vec<u8>) -> Result<(), ProtocolError> {
    message(buffer, b'c', |_| Ok(()))
}

/// `CopyFail`: aborts a `COPY FROM STDIN` with an error message.
pub(crate) fn copy_fail(buffer: &mut Vec<u8>, reason: &str) -> Result<(), ProtocolError> {
    message(buffer, b'f', |buffer| cstring(buffer, reason))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encoded(encode: impl FnOnce(&mut Vec<u8>) -> Result<(), ProtocolError>) -> Vec<u8> {
        let mut buffer = Vec::new();
        assert_eq!(encode(&mut buffer), Ok(()));
        buffer
    }

    #[test]
    fn copy_messages() {
        assert_eq!(
            encoded(|buffer| query(buffer, "COPY t FROM STDIN")),
            [&b"Q\0\0\0\x16"[..], b"COPY t FROM STDIN\0"].concat()
        );
        assert_eq!(
            encoded(|buffer| copy_data(buffer, b"1\n")),
            b"d\0\0\0\x061\n"
        );
        assert_eq!(encoded(copy_done), b"c\0\0\0\x04");
        assert_eq!(
            encoded(|buffer| copy_fail(buffer, "no")),
            b"f\0\0\0\x07no\0"
        );
    }

    #[test]
    fn startup_message_has_version_parameters_and_terminator() {
        let bytes = encoded(|buffer| startup(buffer, &[("user", "app")]));

        let mut expected = Vec::new();
        expected.extend_from_slice(&18_i32.to_be_bytes());
        expected.extend_from_slice(&196_608_i32.to_be_bytes());
        expected.extend_from_slice(b"user\0app\0\0");
        assert_eq!(bytes, expected);
    }

    #[test]
    fn password_message() {
        assert_eq!(
            encoded(|buffer| password(buffer, "secret")),
            [b"p".as_slice(), &11_i32.to_be_bytes(), b"secret\0"].concat()
        );
    }

    #[test]
    fn sasl_messages() {
        assert_eq!(
            encoded(|buffer| sasl_initial_response(buffer, "SCRAM-SHA-256", b"n,,x")),
            [
                b"p".as_slice(),
                &26_i32.to_be_bytes(),
                b"SCRAM-SHA-256\0",
                &4_i32.to_be_bytes(),
                b"n,,x"
            ]
            .concat()
        );
        assert_eq!(
            encoded(|buffer| sasl_response(buffer, b"c=biws")),
            [b"p".as_slice(), &10_i32.to_be_bytes(), b"c=biws"].concat()
        );
    }

    #[test]
    fn parse_message_names_the_statement_and_declares_types() {
        assert_eq!(
            encoded(|buffer| parse(buffer, "s1", "SELECT $1, $2", &[23, 0])),
            [
                b"P".as_slice(),
                &31_i32.to_be_bytes(),
                b"s1\0SELECT $1, $2\0",
                &2_i16.to_be_bytes(),
                &23_u32.to_be_bytes(),
                &0_u32.to_be_bytes(),
            ]
            .concat()
        );
    }

    #[test]
    fn bind_message_encodes_formats_values_and_nulls() {
        let parameters = [
            BindParameter {
                binary: true,
                value: Some(&[0, 0, 0, 42]),
            },
            BindParameter {
                binary: false,
                value: None,
            },
        ];
        let bytes = encoded(|buffer| bind(buffer, "s1", &parameters, true));

        let expected = [
            b"B".as_slice(),
            &32_i32.to_be_bytes(),
            b"\0s1\0",
            &2_u16.to_be_bytes(),
            &1_i16.to_be_bytes(),
            &0_i16.to_be_bytes(),
            &2_u16.to_be_bytes(),
            &4_i32.to_be_bytes(),
            &[0, 0, 0, 42],
            &(-1_i32).to_be_bytes(),
            &1_i16.to_be_bytes(),
            &1_i16.to_be_bytes(),
        ]
        .concat();
        assert_eq!(bytes, expected);
    }

    #[test]
    fn close_ssl_and_cancel_requests() {
        assert_eq!(
            encoded(|buffer| close_statement(buffer, "s1")),
            [b"C".as_slice(), &8_i32.to_be_bytes(), b"Ss1\0"].concat()
        );
        assert_eq!(
            encoded(ssl_request),
            [8_i32.to_be_bytes(), 80_877_103_i32.to_be_bytes()].concat()
        );
        assert_eq!(
            encoded(|buffer| cancel_request(buffer, 1234, &[9, 8, 7, 6])),
            [
                16_i32.to_be_bytes(),
                80_877_102_i32.to_be_bytes(),
                1234_i32.to_be_bytes(),
                [9, 8, 7, 6]
            ]
            .concat()
        );
    }

    #[test]
    fn describe_execute_sync_and_terminate() {
        assert_eq!(
            encoded(describe_portal),
            [b"D".as_slice(), &6_i32.to_be_bytes(), b"P\0"].concat()
        );
        assert_eq!(
            encoded(|buffer| execute(buffer, 0)),
            [
                b"E".as_slice(),
                &9_i32.to_be_bytes(),
                b"\0",
                &0_i32.to_be_bytes()
            ]
            .concat()
        );
        assert_eq!(
            encoded(|buffer| execute(buffer, 500)),
            [
                b"E".as_slice(),
                &9_i32.to_be_bytes(),
                b"\0",
                &500_i32.to_be_bytes()
            ]
            .concat()
        );
        assert_eq!(
            encoded(sync),
            [b"S".as_slice(), &4_i32.to_be_bytes()].concat()
        );
        assert_eq!(
            encoded(terminate),
            [b"X".as_slice(), &4_i32.to_be_bytes()].concat()
        );
    }

    #[test]
    fn strings_with_nul_bytes_are_rejected() {
        let mut buffer = Vec::new();
        assert_eq!(
            parse(&mut buffer, "", "SELECT '\0'", &[]),
            Err(ProtocolError::NulInString)
        );
    }

    #[test]
    fn too_many_parameters_are_rejected() {
        let parameters = vec![
            BindParameter {
                binary: false,
                value: None
            };
            65_536
        ];
        let mut buffer = Vec::new();
        assert_eq!(
            bind(&mut buffer, "", &parameters, false),
            Err(ProtocolError::TooManyParameters { count: 65_536 })
        );
    }
}
