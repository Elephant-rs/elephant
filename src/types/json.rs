//! `json` and `jsonb` as [`serde_json::Value`] or [`Json<T>`] for any
//! serializable type, with the `serde_json` feature.
//!
//! Values are sent as `jsonb`; PostgreSQL converts them for `json` columns.
//! Both `json` and `jsonb` results decode.

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::Value;
use crate::decode::value::{Failure, binary_value, sealed::Decode as DecodeSealed};
use crate::oid;
use crate::schema::{PostgresType, SqlType};
use crate::value::{ColumnValue, sealed::Sealed};

/// A value stored as `jsonb`, serialized and deserialized with serde.
///
/// A value that serde cannot serialize, such as a map with non-string keys,
/// fails when the statement is sent, with
/// [`ProtocolError::InvalidParameter`](crate::ProtocolError::InvalidParameter).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Json<T>(pub T);

/// The JSON text of a `json` or `jsonb` binary value.
fn json_text(type_oid: u32, bytes: &[u8]) -> Option<&[u8]> {
    match type_oid {
        // jsonb's binary format is a version byte, 1, then the text.
        oid::JSONB => bytes.strip_prefix(&[1]),
        _ => Some(bytes),
    }
}

/// An empty text marks a value serde could not serialize; the client
/// rejects it before sending.
fn json_value(value: &impl Serialize) -> Value {
    Value::Json(serde_json::to_string(value).unwrap_or_default())
}

scalar_type!(
    serde_json::Value, "serde_json::Value", SqlType::Jsonb,
    element: oid::JSONB, arrays: [oid::array::JSONB, oid::array::JSON],
    value: |value| json_value(&value),
    decode_by_type: [oid::JSON, oid::JSONB] => |type_oid, bytes| {
        serde_json::from_slice(json_text(type_oid, bytes)?).ok()
    },
);

impl<T: Serialize> Sealed for Json<T> {}

impl<T: Serialize> ColumnValue<Json<T>> for Json<T> {
    fn into_value(self) -> Value {
        json_value(&self.0)
    }
}

impl<T: Serialize> ColumnValue<Option<Json<T>>> for Json<T> {
    fn into_value(self) -> Value {
        json_value(&self.0)
    }
}

impl<T: Serialize> From<Json<T>> for Value {
    fn from(value: Json<T>) -> Self {
        json_value(&value.0)
    }
}

impl<T> crate::schema::sql_type::sealed::PostgresType for Json<T> {}

impl<T> PostgresType for Json<T> {
    const SQL_TYPE: SqlType = SqlType::Jsonb;
    const NULLABLE: bool = false;
    type Nullable = Option<Self>;
}

impl<T: DeserializeOwned> DecodeSealed for Json<T> {
    const RUST_TYPE: &'static str = "Json<_>";

    fn decode(type_oid: u32, binary: bool, value: Option<&[u8]>) -> Result<Self, Failure> {
        binary_value(type_oid, binary, value, &[oid::JSON, oid::JSONB], |bytes| {
            serde_json::from_slice(json_text(type_oid, bytes)?)
                .ok()
                .map(Json)
        })
    }
}

impl<T: DeserializeOwned> crate::decode::Decode for Json<T> {}

impl<T: Serialize> crate::types::array::sealed::ArrayElement for Json<T> {}

impl<T: Serialize> crate::types::ArrayElement for Json<T> {
    const ELEMENT_TYPE: u32 = oid::JSONB;
    const ARRAY_TYPES: &'static [u32] = &[oid::array::JSONB, oid::array::JSON];

    fn into_element(self) -> Value {
        json_value(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn json_values_are_sent_as_jsonb_text() {
        let value = serde_json::json!({"a": [1, true]});
        assert_eq!(
            Value::from(value.clone()),
            Value::Json(r#"{"a":[1,true]}"#.to_owned())
        );
        assert_eq!(
            serde_json::Value::decode(oid::JSONB, true, Some(b"\x01{\"a\":[1,true]}")).ok(),
            Some(value)
        );
    }

    #[test]
    fn typed_json_decodes_from_json_and_jsonb() {
        let decoded = Json::<Vec<i32>>::decode(oid::JSON, true, Some(b"[1,2]")).ok();
        assert_eq!(decoded, Some(Json(vec![1, 2])));
        let decoded = Json::<Vec<i32>>::decode(oid::JSONB, true, Some(b"\x01[3]")).ok();
        assert_eq!(decoded, Some(Json(vec![3])));
        assert!(Json::<Vec<i32>>::decode(oid::JSONB, true, Some(b"\x01{}")).is_err());
    }

    #[test]
    fn unserializable_values_become_empty_text() {
        let map = BTreeMap::from([((1, 2), 3)]);
        assert_eq!(Value::from(Json(map)), Value::Json(String::new()));
    }
}
