//! One-dimensional arrays as `Vec<T>`. `Vec<u8>` stays `bytea`.

use crate::decode::Decode;
use crate::decode::value::{Failure, sealed::Decode as DecodeSealed};
use crate::oid;
use crate::schema::{PostgresType, SqlType};
use crate::value::{Array, ColumnValue, Value};

pub(crate) mod sealed {
    pub trait ArrayElement {}
}

/// A type that can be the element of a PostgreSQL array, including
/// `Option<T>` for arrays that contain NULL.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be a PostgreSQL array element in Elephant"
)]
pub trait ArrayElement: sealed::ArrayElement {
    /// The element type's OID.
    #[doc(hidden)]
    const ELEMENT_TYPE: u32;
    /// The OIDs of the array types whose elements decode into this type.
    #[doc(hidden)]
    const ARRAY_TYPES: &'static [u32];

    #[doc(hidden)]
    fn into_element(self) -> Value;
}

macro_rules! array_element {
    ($($type:ty => $element:expr, [$($array:expr),+]);+ $(;)?) => {
        $(
            impl sealed::ArrayElement for $type {}

            impl ArrayElement for $type {
                const ELEMENT_TYPE: u32 = $element;
                const ARRAY_TYPES: &'static [u32] = &[$($array),+];

                fn into_element(self) -> Value {
                    <Self as ColumnValue<$type>>::into_value(self)
                }
            }
        )+
    };
}

array_element!(
    bool => oid::BOOL, [oid::array::BOOL];
    i16 => oid::INT2, [oid::array::INT2];
    i32 => oid::INT4, [oid::array::INT4];
    i64 => oid::INT8, [oid::array::INT8];
    f32 => oid::FLOAT4, [oid::array::FLOAT4];
    f64 => oid::FLOAT8, [oid::array::FLOAT8];
    String => oid::TEXT, [oid::array::TEXT, oid::array::VARCHAR, oid::array::BPCHAR, oid::array::NAME];
    Vec<u8> => oid::BYTEA, [oid::array::BYTEA];
);

impl<T: ArrayElement> sealed::ArrayElement for Option<T> {}

impl<T: ArrayElement> ArrayElement for Option<T> {
    const ELEMENT_TYPE: u32 = T::ELEMENT_TYPE;
    const ARRAY_TYPES: &'static [u32] = T::ARRAY_TYPES;

    fn into_element(self) -> Value {
        self.map_or(Value::Null, T::into_element)
    }
}

/// Builds the array parameter of a list of elements.
fn array_value<T: ArrayElement>(elements: impl IntoIterator<Item = T>) -> Value {
    Value::Array(Array::new(
        T::ELEMENT_TYPE,
        elements.into_iter().map(T::into_element).collect(),
    ))
}

impl<T: ArrayElement> crate::value::sealed::Sealed for Vec<T> {}

impl<T: ArrayElement> ColumnValue<Vec<T>> for Vec<T> {
    fn into_value(self) -> Value {
        array_value(self)
    }
}

impl<T: ArrayElement> ColumnValue<Option<Vec<T>>> for Vec<T> {
    fn into_value(self) -> Value {
        array_value(self)
    }
}

impl<T: ArrayElement> From<Vec<T>> for Value {
    fn from(elements: Vec<T>) -> Self {
        array_value(elements)
    }
}

impl<T: ArrayElement + PostgresType> crate::schema::sql_type::sealed::PostgresType for Vec<T> {}

impl<T: ArrayElement + PostgresType> PostgresType for Vec<T> {
    const SQL_TYPE: SqlType = SqlType::Array(&T::SQL_TYPE);
    const NULLABLE: bool = false;
    type Nullable = Option<Self>;
}

impl<T: ArrayElement + Decode> DecodeSealed for Vec<T> {
    const RUST_TYPE: &'static str = "Vec<_>";

    fn decode(type_oid: u32, binary: bool, value: Option<&[u8]>) -> Result<Self, Failure> {
        if !T::ARRAY_TYPES.contains(&type_oid) {
            return Err(Failure::TypeMismatch);
        }
        let value = value.ok_or(Failure::UnexpectedNull)?;
        if !binary {
            return Err(Failure::InvalidValue);
        }
        decode_array(value)?
            .into_iter()
            .map(|(element_type, element)| T::decode(element_type, true, element))
            .collect()
    }
}

impl<T: ArrayElement + Decode> Decode for Vec<T> {}

/// One array element: its type OID and its bytes, `None` for NULL.
type Element<'a> = (u32, Option<&'a [u8]>);

/// Splits a binary array into its elements. Only one-dimensional arrays
/// (or empty ones) are accepted.
fn decode_array(bytes: &[u8]) -> Result<Vec<Element<'_>>, Failure> {
    let mut reader = Reader(bytes);
    let dimensions = reader.i32()?;
    let _has_nulls = reader.i32()?;
    let element_type = reader.u32()?;
    let length = match dimensions {
        0 => 0,
        1 => {
            let length = usize::try_from(reader.i32()?).map_err(|_| Failure::InvalidValue)?;
            let _lower_bound = reader.i32()?;
            length
        }
        _ => return Err(Failure::InvalidValue),
    };
    let mut elements = Vec::with_capacity(length.min(bytes.len()));
    for _ in 0..length {
        let element = match reader.i32()? {
            -1 => None,
            size => {
                let size = usize::try_from(size).map_err(|_| Failure::InvalidValue)?;
                Some(reader.take(size)?)
            }
        };
        elements.push((element_type, element));
    }
    if reader.0.is_empty() {
        Ok(elements)
    } else {
        Err(Failure::InvalidValue)
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], Failure> {
        if self.0.len() < count {
            return Err(Failure::InvalidValue);
        }
        let (taken, rest) = self.0.split_at(count);
        self.0 = rest;
        Ok(taken)
    }

    fn i32(&mut self) -> Result<i32, Failure> {
        let bytes = self.take(4)?;
        Ok(i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn u32(&mut self) -> Result<u32, Failure> {
        self.i32().map(|value| value.cast_unsigned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn array_bytes(element_type: u32, elements: &[Option<&[u8]>]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&i32::from(!elements.is_empty()).to_be_bytes());
        bytes.extend_from_slice(&0_i32.to_be_bytes());
        bytes.extend_from_slice(&element_type.to_be_bytes());
        if !elements.is_empty() {
            bytes.extend_from_slice(&i32::try_from(elements.len()).unwrap().to_be_bytes());
            bytes.extend_from_slice(&1_i32.to_be_bytes());
        }
        for element in elements {
            match element {
                None => bytes.extend_from_slice(&(-1_i32).to_be_bytes()),
                Some(element) => {
                    bytes.extend_from_slice(&i32::try_from(element.len()).unwrap().to_be_bytes());
                    bytes.extend_from_slice(element);
                }
            }
        }
        bytes
    }

    #[test]
    fn arrays_decode_into_vectors() {
        let bytes = array_bytes(oid::INT4, &[Some(&[0, 0, 0, 1]), Some(&[0, 0, 0, 2])]);
        assert_eq!(
            Vec::<i32>::decode(oid::array::INT4, true, Some(&bytes)).ok(),
            Some(vec![1, 2])
        );
        let bytes = array_bytes(oid::TEXT, &[Some(b"a"), None]);
        assert_eq!(
            Vec::<Option<String>>::decode(oid::array::TEXT, true, Some(&bytes)).ok(),
            Some(vec![Some("a".to_owned()), None])
        );
        let empty = array_bytes(oid::INT8, &[]);
        assert_eq!(
            Vec::<i64>::decode(oid::array::INT8, true, Some(&empty)).ok(),
            Some(vec![])
        );
    }

    #[test]
    fn element_types_and_nulls_are_checked() {
        let bytes = array_bytes(oid::INT4, &[None]);
        assert!(matches!(
            Vec::<i32>::decode(oid::array::INT4, true, Some(&bytes)),
            Err(Failure::UnexpectedNull)
        ));
        assert!(matches!(
            Vec::<i64>::decode(oid::array::INT4, true, Some(&bytes)),
            Err(Failure::TypeMismatch)
        ));
        assert!(matches!(
            Vec::<i32>::decode(oid::array::INT4, true, Some(&[0, 0, 0, 2])),
            Err(Failure::InvalidValue)
        ));
    }

    #[test]
    fn vectors_become_typed_array_parameters() {
        assert_eq!(
            Value::from(vec![Some(1_i16), None]),
            Value::Array(Array::new(oid::INT2, vec![Value::Int2(1), Value::Null]))
        );
        assert_eq!(
            <Vec<u8> as ColumnValue<Vec<u8>>>::into_value(vec![1, 2]),
            Value::Bytes(vec![1, 2])
        );
    }
}
