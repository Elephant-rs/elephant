/// A PostgreSQL `interval`: months, days and microseconds, kept separate as
/// PostgreSQL keeps them, because a month has no fixed number of days and a
/// day has no fixed number of seconds across daylight-saving changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Interval {
    pub months: i32,
    pub days: i32,
    pub microseconds: i64,
}

impl Interval {
    pub const fn new(months: i32, days: i32, microseconds: i64) -> Self {
        Self {
            months,
            days,
            microseconds,
        }
    }
}

scalar_type!(
    Interval, "Interval", crate::schema::SqlType::Interval,
    element: crate::oid::INTERVAL, arrays: [crate::oid::array::INTERVAL],
    value: crate::Value::Interval,
    decode: [crate::oid::INTERVAL] => |bytes| {
        let (microseconds, rest) = bytes.split_first_chunk::<8>()?;
        let (days, months) = rest.split_first_chunk::<4>()?;
        let months: [u8; 4] = months.try_into().ok()?;
        Some(Interval {
            microseconds: i64::from_be_bytes(*microseconds),
            days: i32::from_be_bytes(*days),
            months: i32::from_be_bytes(months),
        })
    },
);
