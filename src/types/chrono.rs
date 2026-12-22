//! Date and time types as [`chrono`] types, with the `chrono` feature.
//!
//! | PostgreSQL | Rust |
//! |---|---|
//! | `date` | `NaiveDate` |
//! | `time` | `NaiveTime` |
//! | `timestamp` | `NaiveDateTime` |
//! | `timestamptz` | `DateTime<Utc>` |
//!
//! PostgreSQL stores microseconds, so sub-microsecond precision is
//! truncated when sending. `infinity`, `-infinity`, `24:00:00` and dates
//! outside chrono's range are decode errors.

use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, Utc};

use crate::Value;
use crate::oid;
use crate::schema::SqlType;

/// PostgreSQL's epoch for dates and timestamps.
fn epoch() -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2000, 1, 1)
        .unwrap_or_default()
        .and_time(NaiveTime::MIN)
}

/// Microseconds from PostgreSQL's epoch. chrono's range fits in `i64`
/// microseconds, so the saturation never applies in practice.
fn microseconds_since_epoch(value: NaiveDateTime) -> i64 {
    (value - epoch()).num_microseconds().unwrap_or(i64::MAX)
}

fn from_microseconds(bytes: &[u8]) -> Option<NaiveDateTime> {
    let microseconds = i64::from_be_bytes(bytes.try_into().ok()?);
    if microseconds == i64::MAX || microseconds == i64::MIN {
        return None;
    }
    epoch().checked_add_signed(TimeDelta::microseconds(microseconds))
}

scalar_type!(
    NaiveDate, "NaiveDate", SqlType::Date,
    element: oid::DATE, arrays: [oid::array::DATE],
    value: |date| {
        let days = (date - epoch().date()).num_days();
        Value::Date(i32::try_from(days).unwrap_or(if days < 0 { i32::MIN } else { i32::MAX }))
    },
    decode: [oid::DATE] => |bytes| {
        let days = i32::from_be_bytes(bytes.try_into().ok()?);
        if days == i32::MAX || days == i32::MIN {
            return None;
        }
        epoch().date().checked_add_signed(TimeDelta::days(i64::from(days)))
    },
);

scalar_type!(
    NaiveTime, "NaiveTime", SqlType::Time,
    element: oid::TIME, arrays: [oid::array::TIME],
    value: |time| Value::Time((time - NaiveTime::MIN).num_microseconds().unwrap_or(0)),
    decode: [oid::TIME] => |bytes| {
        let microseconds = i64::from_be_bytes(bytes.try_into().ok()?);
        let seconds = u32::try_from(microseconds.div_euclid(1_000_000)).ok()?;
        let nanoseconds = u32::try_from(microseconds.rem_euclid(1_000_000) * 1_000).ok()?;
        NaiveTime::from_num_seconds_from_midnight_opt(seconds, nanoseconds)
    },
);

scalar_type!(
    NaiveDateTime, "NaiveDateTime", SqlType::Timestamp,
    element: oid::TIMESTAMP, arrays: [oid::array::TIMESTAMP],
    value: |timestamp| Value::Timestamp(microseconds_since_epoch(timestamp)),
    decode: [oid::TIMESTAMP] => from_microseconds,
);

scalar_type!(
    DateTime<Utc>, "DateTime<Utc>", SqlType::TimestampTz,
    element: oid::TIMESTAMPTZ, arrays: [oid::array::TIMESTAMPTZ],
    value: |instant| Value::TimestampTz(microseconds_since_epoch(instant.naive_utc())),
    decode: [oid::TIMESTAMPTZ] => |bytes| Some(from_microseconds(bytes)?.and_utc()),
);

#[cfg(test)]
mod tests {
    use crate::decode::value::sealed::Decode;

    use super::*;

    #[test]
    fn dates_and_times_count_from_the_postgresql_epoch() {
        let date = NaiveDate::from_ymd_opt(1999, 12, 31).unwrap();
        assert_eq!(Value::from(date), Value::Date(-1));
        assert_eq!(
            NaiveDate::decode(oid::DATE, true, Some(&(-1_i32).to_be_bytes())).ok(),
            Some(date)
        );

        let time = NaiveTime::from_hms_micro_opt(1, 2, 3, 4).unwrap();
        assert_eq!(Value::from(time), Value::Time(3_723_000_004));
        assert_eq!(
            NaiveTime::decode(oid::TIME, true, Some(&3_723_000_004_i64.to_be_bytes())).ok(),
            Some(time)
        );

        let timestamp = date.and_hms_micro_opt(23, 59, 59, 999_999).unwrap();
        assert_eq!(Value::from(timestamp), Value::Timestamp(-1));
        assert_eq!(Value::from(timestamp.and_utc()), Value::TimestampTz(-1));
        assert_eq!(
            DateTime::<Utc>::decode(oid::TIMESTAMPTZ, true, Some(&(-1_i64).to_be_bytes())).ok(),
            Some(timestamp.and_utc())
        );
    }

    #[test]
    fn infinities_and_24_00_are_not_representable() {
        assert!(NaiveDate::decode(oid::DATE, true, Some(&i32::MAX.to_be_bytes())).is_err());
        assert!(
            NaiveDateTime::decode(oid::TIMESTAMP, true, Some(&i64::MIN.to_be_bytes())).is_err()
        );
        assert!(
            NaiveTime::decode(oid::TIME, true, Some(&86_400_000_000_i64.to_be_bytes())).is_err()
        );
    }

    #[test]
    fn timestamp_and_timestamptz_are_distinct() {
        assert!(NaiveDateTime::decode(oid::TIMESTAMPTZ, true, Some(&0_i64.to_be_bytes())).is_err());
        assert!(DateTime::<Utc>::decode(oid::TIMESTAMP, true, Some(&0_i64.to_be_bytes())).is_err());
    }
}
