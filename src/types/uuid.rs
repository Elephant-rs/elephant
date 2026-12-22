//! `uuid` as [`uuid::Uuid`], with the `uuid` feature.

use uuid::Uuid;

use crate::Value;
use crate::oid;
use crate::schema::SqlType;

scalar_type!(
    Uuid, "Uuid", SqlType::Uuid,
    element: oid::UUID, arrays: [oid::array::UUID],
    value: |uuid| Value::Uuid(uuid.into_bytes()),
    decode: [oid::UUID] => |bytes| Some(Uuid::from_bytes(bytes.try_into().ok()?)),
);

#[cfg(test)]
mod tests {
    use crate::decode::value::sealed::Decode;

    use super::*;

    #[test]
    fn uuids_round_trip_as_their_bytes() {
        let uuid = Uuid::from_u128(0x0123_4567_89ab_cdef_0123_4567_89ab_cdef);
        assert_eq!(Value::from(uuid), Value::Uuid(uuid.into_bytes()));
        assert_eq!(
            Uuid::decode(oid::UUID, true, Some(uuid.as_bytes())).ok(),
            Some(uuid)
        );
        assert_eq!(Value::from(uuid).to_string(), uuid.to_string());
    }
}
