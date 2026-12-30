use std::time::{Duration, UNIX_EPOCH};

use time::UtcDateTime;

use super::{Timestamp, TimestampError};

#[test]
fn zero_is_the_unix_epoch() {
    assert_eq!(
        Timestamp::from(0).to_datetime(),
        Some(UtcDateTime::UNIX_EPOCH)
    );
}

#[test]
fn normal_timestamp_preserves_exact_microseconds() {
    let micros = 1_700_000_000_123_456;
    let datetime = Timestamp::from(micros).to_datetime().unwrap();

    assert_eq!(datetime.unix_timestamp_nanos(), 1_700_000_000_123_456_000);
}

#[test]
fn last_safe_u64_product_preserves_exact_nanoseconds() {
    let datetime = Timestamp::from(u64::MAX / 1000).to_datetime().unwrap();

    assert_eq!(datetime.unix_timestamp_nanos(), 18_446_744_073_709_551_000);
}

#[test]
fn first_overflowing_u64_product_preserves_exact_nanoseconds() {
    let datetime = Timestamp::from(u64::MAX / 1000 + 1).to_datetime().unwrap();

    assert_eq!(datetime.unix_timestamp_nanos(), 18_446_744_073_709_552_000);
}

#[test]
fn maximum_timestamp_uses_the_configured_datetime_range() {
    let nanos = i128::from(u64::MAX) * 1000;
    let expected = UtcDateTime::from_unix_timestamp_nanos(nanos).ok();
    let actual = Timestamp::from(u64::MAX).to_datetime();

    assert_eq!(actual, expected);
    if let Some(datetime) = actual {
        assert_eq!(datetime.unix_timestamp_nanos(), nanos);
    }
}

#[test]
fn datetime_range_boundary_is_preserved() {
    let last_micros = UtcDateTime::MAX.unix_timestamp_nanos() / 1000;
    if let Ok(last_micros) = u64::try_from(last_micros) {
        let datetime = Timestamp::from(last_micros).to_datetime().unwrap();
        assert_eq!(
            datetime.unix_timestamp_nanos(),
            i128::from(last_micros) * 1000
        );
        assert_eq!(Timestamp::from(last_micros + 1).to_datetime(), None);
    } else {
        let datetime = Timestamp::from(u64::MAX).to_datetime().unwrap();
        assert_eq!(datetime.unix_timestamp_nanos(), i128::from(u64::MAX) * 1000);
    }
}

#[test]
fn system_time_checks_range_before_truncating() {
    for delta in [Duration::from_nanos(1), Duration::from_micros(1)] {
        if let Some(time) = UNIX_EPOCH.checked_sub(delta).filter(|t| *t < UNIX_EPOCH) {
            assert!(matches!(
                Timestamp::from_system_time(time),
                Err(TimestampError::BeforeEpoch)
            ));
        }
    }
    assert_eq!(
        Timestamp::from_system_time(UNIX_EPOCH).unwrap(),
        Timestamp::ZERO
    );
    let time = UNIX_EPOCH + Duration::from_nanos(1_234_500);
    assert_eq!(
        Timestamp::from_system_time(time).unwrap(),
        Timestamp::from(1234)
    );

    let max = Duration::from_micros(u64::MAX);
    if let Some(time) = UNIX_EPOCH.checked_add(max) {
        assert_eq!(
            Timestamp::from_system_time(time).unwrap(),
            Timestamp::from(u64::MAX)
        );
    }
    if let Some(time) = UNIX_EPOCH.checked_add(max + Duration::from_micros(1)) {
        assert!(matches!(
            Timestamp::from_system_time(time),
            Err(TimestampError::Overflow)
        ));
    }
}
