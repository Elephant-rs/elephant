//! Backend (server to client) message decoding.

use super::ProtocolError;

/// Every backend message starts with a type byte and a 4-byte length.
pub(crate) const HEADER_LENGTH: usize = 5;

/// The largest message body accepted from the server. PostgreSQL limits a
/// single field value to 1 GiB; the extra room covers the rest of a row.
const MAX_BODY_LENGTH: usize = (1 << 30) + (1 << 20);

/// Reads a message header, returning the message type and body length.
pub(crate) fn header(bytes: [u8; HEADER_LENGTH]) -> Result<(u8, usize), ProtocolError> {
    let tag = bytes[0];
    let length = i32::from_be_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]);
    let invalid = ProtocolError::InvalidLength {
        message: tag,
        length: i64::from(length),
    };
    let body = usize::try_from(length)
        .ok()
        .and_then(|length| length.checked_sub(4))
        .ok_or(invalid.clone())?;
    if body > MAX_BODY_LENGTH {
        return Err(invalid);
    }
    Ok((tag, body))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Authentication {
    Ok,
    CleartextPassword,
    Md5Password {
        salt: [u8; 4],
    },
    Sasl {
        mechanisms: Vec<String>,
    },
    SaslContinue(Vec<u8>),
    SaslFinal(Vec<u8>),
    /// A method this client does not implement, by its protocol code.
    Unsupported(i32),
}

/// The fields of an `ErrorResponse` or `NoticeResponse`, by field type byte.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(crate) struct ErrorFields(pub(crate) Vec<(u8, String)>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FieldDescription {
    pub(crate) name: String,
    pub(crate) type_oid: u32,
    pub(crate) binary: bool,
}

/// The session's transaction state, reported by every `ReadyForQuery`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TransactionStatus {
    Idle,
    InTransaction,
    Failed,
}

/// An asynchronous `NotificationResponse`, sent by `NOTIFY`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Notification {
    pub(crate) process_id: i32,
    pub(crate) channel: String,
    pub(crate) payload: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BackendMessage {
    Authentication(Authentication),
    ParameterStatus {
        name: String,
        value: String,
    },
    BackendKeyData {
        process_id: i32,
        secret_key: Vec<u8>,
    },
    ReadyForQuery(TransactionStatus),
    ParseComplete,
    BindComplete,
    CloseComplete,
    ParameterDescription,
    RowDescription(Vec<FieldDescription>),
    NoData,
    DataRow(Vec<Option<Vec<u8>>>),
    CommandComplete {
        tag: String,
    },
    EmptyQueryResponse,
    /// `Execute` stopped at its row limit; the portal has more rows.
    PortalSuspended,
    ErrorResponse(ErrorFields),
    NoticeResponse(ErrorFields),
    NotificationResponse(Notification),
    /// The server is ready to receive `CopyData`.
    CopyInResponse,
    /// `CopyData` messages follow, then `CopyDone`.
    CopyOutResponse,
    CopyData(Vec<u8>),
    CopyDone,
}

/// Decodes the body of one backend message.
pub(crate) fn decode(tag: u8, body: &[u8]) -> Result<BackendMessage, ProtocolError> {
    let mut reader = Reader { tag, bytes: body };
    let message = match tag {
        b'R' => BackendMessage::Authentication(authentication(&mut reader)?),
        b'S' => BackendMessage::ParameterStatus {
            name: reader.cstring()?.to_owned(),
            value: reader.cstring()?.to_owned(),
        },
        b'K' => BackendMessage::BackendKeyData {
            process_id: reader.i32()?,
            secret_key: reader.rest().to_vec(),
        },
        b'Z' => BackendMessage::ReadyForQuery(match reader.u8()? {
            b'I' => TransactionStatus::Idle,
            b'T' => TransactionStatus::InTransaction,
            b'E' => TransactionStatus::Failed,
            _ => return Err(reader.invalid("transaction status")),
        }),
        b'1' => BackendMessage::ParseComplete,
        b'2' => BackendMessage::BindComplete,
        b'3' => BackendMessage::CloseComplete,
        b't' => {
            let count = reader.u16()?;
            for _ in 0..count {
                reader.u32()?;
            }
            BackendMessage::ParameterDescription
        }
        b'T' => BackendMessage::RowDescription(row_description(&mut reader)?),
        b'n' => BackendMessage::NoData,
        b'D' => BackendMessage::DataRow(data_row(&mut reader)?),
        b'C' => BackendMessage::CommandComplete {
            tag: reader.cstring()?.to_owned(),
        },
        b'I' => BackendMessage::EmptyQueryResponse,
        b's' => BackendMessage::PortalSuspended,
        b'E' => BackendMessage::ErrorResponse(error_fields(&mut reader)?),
        b'N' => BackendMessage::NoticeResponse(error_fields(&mut reader)?),
        b'A' => BackendMessage::NotificationResponse(Notification {
            process_id: reader.i32()?,
            channel: reader.cstring()?.to_owned(),
            payload: reader.cstring()?.to_owned(),
        }),
        b'G' => {
            copy_response(&mut reader)?;
            BackendMessage::CopyInResponse
        }
        b'H' => {
            copy_response(&mut reader)?;
            BackendMessage::CopyOutResponse
        }
        b'd' => BackendMessage::CopyData(reader.rest().to_vec()),
        b'c' => BackendMessage::CopyDone,
        _ => return Err(ProtocolError::UnknownMessage { message: tag }),
    };
    reader.finish()?;
    Ok(message)
}

/// The body of `CopyInResponse` and `CopyOutResponse`: the overall format
/// and one format per column. Elephant only starts text and CSV copies, so
/// the formats are read for validation only.
fn copy_response(reader: &mut Reader<'_>) -> Result<(), ProtocolError> {
    reader.u8()?;
    let columns = reader.i16()?;
    for _ in 0..columns {
        reader.i16()?;
    }
    Ok(())
}

fn authentication(reader: &mut Reader<'_>) -> Result<Authentication, ProtocolError> {
    Ok(match reader.i32()? {
        0 => Authentication::Ok,
        3 => Authentication::CleartextPassword,
        5 => {
            let salt = reader.bytes(4)?;
            Authentication::Md5Password {
                salt: [salt[0], salt[1], salt[2], salt[3]],
            }
        }
        10 => {
            let mut mechanisms = Vec::new();
            loop {
                let mechanism = reader.cstring()?;
                if mechanism.is_empty() {
                    break;
                }
                mechanisms.push(mechanism.to_owned());
            }
            Authentication::Sasl { mechanisms }
        }
        11 => Authentication::SaslContinue(reader.rest().to_vec()),
        12 => Authentication::SaslFinal(reader.rest().to_vec()),
        code => {
            reader.rest();
            Authentication::Unsupported(code)
        }
    })
}

fn row_description(reader: &mut Reader<'_>) -> Result<Vec<FieldDescription>, ProtocolError> {
    let count = reader.u16()?;
    let mut fields = Vec::with_capacity(usize::from(count).min(reader.bytes.len()));
    for _ in 0..count {
        let name = reader.cstring()?.to_owned();
        reader.u32()?;
        reader.i16()?;
        let type_oid = reader.u32()?;
        reader.i16()?;
        reader.i32()?;
        let binary = match reader.i16()? {
            0 => false,
            1 => true,
            _ => return Err(reader.invalid("format code")),
        };
        fields.push(FieldDescription {
            name,
            type_oid,
            binary,
        });
    }
    Ok(fields)
}

fn data_row(reader: &mut Reader<'_>) -> Result<Vec<Option<Vec<u8>>>, ProtocolError> {
    let count = reader.u16()?;
    let mut values = Vec::with_capacity(usize::from(count).min(reader.bytes.len()));
    for _ in 0..count {
        let length = reader.i32()?;
        if length == -1 {
            values.push(None);
            continue;
        }
        let length = usize::try_from(length).map_err(|_| reader.invalid("value length"))?;
        values.push(Some(reader.bytes(length)?.to_vec()));
    }
    Ok(values)
}

fn error_fields(reader: &mut Reader<'_>) -> Result<ErrorFields, ProtocolError> {
    let mut fields = Vec::new();
    loop {
        let code = reader.u8()?;
        if code == 0 {
            break;
        }
        fields.push((code, reader.cstring()?.to_owned()));
    }
    Ok(ErrorFields(fields))
}

/// A cursor over a message body that reports protocol errors instead of panicking.
struct Reader<'a> {
    tag: u8,
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    fn invalid(&self, field: &'static str) -> ProtocolError {
        ProtocolError::InvalidField {
            message: self.tag,
            field,
        }
    }

    fn bytes(&mut self, length: usize) -> Result<&'a [u8], ProtocolError> {
        if self.bytes.len() < length {
            return Err(ProtocolError::Truncated { message: self.tag });
        }
        let (taken, rest) = self.bytes.split_at(length);
        self.bytes = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], ProtocolError> {
        let mut array = [0; N];
        array.copy_from_slice(self.bytes(N)?);
        Ok(array)
    }

    fn u8(&mut self) -> Result<u8, ProtocolError> {
        Ok(self.array::<1>()?[0])
    }

    fn i16(&mut self) -> Result<i16, ProtocolError> {
        self.array().map(i16::from_be_bytes)
    }

    fn u16(&mut self) -> Result<u16, ProtocolError> {
        self.array().map(u16::from_be_bytes)
    }

    fn i32(&mut self) -> Result<i32, ProtocolError> {
        self.array().map(i32::from_be_bytes)
    }

    fn u32(&mut self) -> Result<u32, ProtocolError> {
        self.array().map(u32::from_be_bytes)
    }

    fn cstring(&mut self) -> Result<&'a str, ProtocolError> {
        let end = self
            .bytes
            .iter()
            .position(|byte| *byte == 0)
            .ok_or(ProtocolError::Truncated { message: self.tag })?;
        let value = std::str::from_utf8(&self.bytes[..end])
            .map_err(|_| ProtocolError::InvalidUtf8 { message: self.tag })?;
        self.bytes = &self.bytes[end + 1..];
        Ok(value)
    }

    fn rest(&mut self) -> &'a [u8] {
        std::mem::take(&mut self.bytes)
    }

    fn finish(&self) -> Result<(), ProtocolError> {
        if self.bytes.is_empty() {
            Ok(())
        } else {
            Err(ProtocolError::TrailingBytes { message: self.tag })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notifications_and_copy_messages() {
        assert_eq!(
            decode(b'A', &[&7_i32.to_be_bytes()[..], b"jobs\0ready\0"].concat()),
            Ok(BackendMessage::NotificationResponse(Notification {
                process_id: 7,
                channel: "jobs".to_owned(),
                payload: "ready".to_owned(),
            }))
        );
        let text_format = [&[0_u8][..], &2_i16.to_be_bytes(), &[0, 0, 0, 0]].concat();
        assert_eq!(
            decode(b'G', &text_format),
            Ok(BackendMessage::CopyInResponse)
        );
        assert_eq!(
            decode(b'H', &text_format),
            Ok(BackendMessage::CopyOutResponse)
        );
        assert!(decode(b'G', &[0, 0, 1]).is_err());
        assert_eq!(
            decode(b'd', b"1\tx\n"),
            Ok(BackendMessage::CopyData(b"1\tx\n".to_vec()))
        );
        assert_eq!(decode(b'c', b""), Ok(BackendMessage::CopyDone));
    }

    #[test]
    fn header_reads_tag_and_body_length() {
        assert_eq!(header([b'Z', 0, 0, 0, 5]), Ok((b'Z', 1)));
    }

    #[test]
    fn header_rejects_lengths_below_four_and_above_the_limit() {
        assert_eq!(
            header([b'Z', 0, 0, 0, 3]),
            Err(ProtocolError::InvalidLength {
                message: b'Z',
                length: 3
            })
        );
        assert!(header([b'D', 0x7f, 0xff, 0xff, 0xff]).is_err());
        assert!(header([b'D', 0xff, 0xff, 0xff, 0xff]).is_err());
    }

    #[test]
    fn authentication_messages() {
        assert_eq!(
            decode(b'R', &0_i32.to_be_bytes()),
            Ok(BackendMessage::Authentication(Authentication::Ok))
        );
        assert_eq!(
            decode(b'R', &3_i32.to_be_bytes()),
            Ok(BackendMessage::Authentication(
                Authentication::CleartextPassword
            ))
        );
        assert_eq!(
            decode(b'R', &[&5_i32.to_be_bytes()[..], &[1, 2, 3, 4]].concat()),
            Ok(BackendMessage::Authentication(
                Authentication::Md5Password { salt: [1, 2, 3, 4] }
            ))
        );
        assert_eq!(
            decode(
                b'R',
                &[
                    &10_i32.to_be_bytes()[..],
                    b"SCRAM-SHA-256-PLUS\0SCRAM-SHA-256\0\0"
                ]
                .concat()
            ),
            Ok(BackendMessage::Authentication(Authentication::Sasl {
                mechanisms: vec!["SCRAM-SHA-256-PLUS".to_owned(), "SCRAM-SHA-256".to_owned()]
            }))
        );
        assert_eq!(
            decode(b'R', &[&11_i32.to_be_bytes()[..], b"r=abc"].concat()),
            Ok(BackendMessage::Authentication(
                Authentication::SaslContinue(b"r=abc".to_vec())
            ))
        );
        assert_eq!(
            decode(b'R', &[&12_i32.to_be_bytes()[..], b"v=xyz"].concat()),
            Ok(BackendMessage::Authentication(Authentication::SaslFinal(
                b"v=xyz".to_vec()
            )))
        );
        assert_eq!(
            decode(b'R', &7_i32.to_be_bytes()),
            Ok(BackendMessage::Authentication(Authentication::Unsupported(
                7
            )))
        );
    }

    #[test]
    fn session_messages() {
        assert_eq!(
            decode(b'S', b"server_version\x0018.1\0"),
            Ok(BackendMessage::ParameterStatus {
                name: "server_version".to_owned(),
                value: "18.1".to_owned()
            })
        );
        assert_eq!(
            decode(b'K', &[&42_i32.to_be_bytes()[..], &[9, 9, 9, 9]].concat()),
            Ok(BackendMessage::BackendKeyData {
                process_id: 42,
                secret_key: vec![9, 9, 9, 9]
            })
        );
        assert_eq!(
            decode(b'Z', b"I"),
            Ok(BackendMessage::ReadyForQuery(TransactionStatus::Idle))
        );
        assert_eq!(
            decode(b'Z', b"T"),
            Ok(BackendMessage::ReadyForQuery(
                TransactionStatus::InTransaction
            ))
        );
        assert_eq!(
            decode(b'Z', b"E"),
            Ok(BackendMessage::ReadyForQuery(TransactionStatus::Failed))
        );
        assert!(decode(b'Z', b"?").is_err());
    }

    #[test]
    fn extended_query_responses() {
        assert_eq!(decode(b'1', b""), Ok(BackendMessage::ParseComplete));
        assert_eq!(decode(b'2', b""), Ok(BackendMessage::BindComplete));
        assert_eq!(decode(b'n', b""), Ok(BackendMessage::NoData));
        assert_eq!(decode(b'I', b""), Ok(BackendMessage::EmptyQueryResponse));
        assert_eq!(decode(b's', b""), Ok(BackendMessage::PortalSuspended));
        assert_eq!(
            decode(
                b't',
                &[&1_u16.to_be_bytes()[..], &23_u32.to_be_bytes()].concat()
            ),
            Ok(BackendMessage::ParameterDescription)
        );
        assert_eq!(
            decode(b'C', b"UPDATE 3\0"),
            Ok(BackendMessage::CommandComplete {
                tag: "UPDATE 3".to_owned()
            })
        );
    }

    #[test]
    fn row_description_and_data_row() {
        let description = [
            &1_u16.to_be_bytes()[..],
            b"id\0",
            &16_384_u32.to_be_bytes(),
            &1_i16.to_be_bytes(),
            &23_u32.to_be_bytes(),
            &4_i16.to_be_bytes(),
            &(-1_i32).to_be_bytes(),
            &0_i16.to_be_bytes(),
        ]
        .concat();
        assert_eq!(
            decode(b'T', &description),
            Ok(BackendMessage::RowDescription(vec![FieldDescription {
                name: "id".to_owned(),
                type_oid: 23,
                binary: false
            }]))
        );

        let row = [
            &2_u16.to_be_bytes()[..],
            &2_i32.to_be_bytes(),
            b"42",
            &(-1_i32).to_be_bytes(),
        ]
        .concat();
        assert_eq!(
            decode(b'D', &row),
            Ok(BackendMessage::DataRow(vec![Some(b"42".to_vec()), None]))
        );
    }

    #[test]
    fn error_and_notice_fields() {
        let fields = b"SERROR\0C23505\0Mduplicate key\0\0";
        let expected = ErrorFields(vec![
            (b'S', "ERROR".to_owned()),
            (b'C', "23505".to_owned()),
            (b'M', "duplicate key".to_owned()),
        ]);
        assert_eq!(
            decode(b'E', fields),
            Ok(BackendMessage::ErrorResponse(expected.clone()))
        );
        assert_eq!(
            decode(b'N', fields),
            Ok(BackendMessage::NoticeResponse(expected))
        );
    }

    #[test]
    fn malformed_messages_are_errors() {
        assert_eq!(
            decode(
                b'D',
                &[&1_u16.to_be_bytes()[..], &10_i32.to_be_bytes(), b"abc"].concat()
            ),
            Err(ProtocolError::Truncated { message: b'D' })
        );
        assert_eq!(
            decode(
                b'D',
                &[&1_u16.to_be_bytes()[..], &(-2_i32).to_be_bytes()].concat()
            ),
            Err(ProtocolError::InvalidField {
                message: b'D',
                field: "value length"
            })
        );
        assert_eq!(
            decode(b'C', b"SELECT 1"),
            Err(ProtocolError::Truncated { message: b'C' })
        );
        assert_eq!(
            decode(b'1', b"x"),
            Err(ProtocolError::TrailingBytes { message: b'1' })
        );
        assert_eq!(
            decode(b'S', b"\xff\0x\0"),
            Err(ProtocolError::InvalidUtf8 { message: b'S' })
        );
        assert_eq!(
            decode(b'?', b""),
            Err(ProtocolError::UnknownMessage { message: b'?' })
        );
        assert_eq!(
            decode(b'R', &[&5_i32.to_be_bytes()[..], &[1, 2]].concat()),
            Err(ProtocolError::Truncated { message: b'R' })
        );
    }
}
