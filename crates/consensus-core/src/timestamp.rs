use std::time::{SystemTime, UNIX_EPOCH};

use bfte_util_array_type::array_type_fixed_size_define;
use bincode::{Decode, Encode};
use time::UtcDateTime;

#[cfg(test)]
mod tests;

array_type_fixed_size_define! {
    /// Microsecond-precision absolute timestamp, UTC
    #[derive(Encode, Decode, Clone, Copy)]
    pub struct Timestamp(u64);
}

/// The system clock is outside the range of unsigned Unix microseconds.
#[derive(Debug, snafu::Snafu)]
pub enum TimestampError {
    #[snafu(display("System time is before the Unix epoch"))]
    BeforeEpoch,
    #[snafu(display("System time exceeds u64 microseconds since the Unix epoch"))]
    Overflow,
}

impl Timestamp {
    /// Read the system clock as unsigned Unix microseconds.
    pub fn now() -> Result<Self, TimestampError> {
        Self::from_system_time(SystemTime::now())
    }

    fn from_system_time(time: SystemTime) -> Result<Self, TimestampError> {
        let elapsed = time
            .duration_since(UNIX_EPOCH)
            .map_err(|_| TimestampError::BeforeEpoch)?;
        let micros = u64::try_from(elapsed.as_micros()).map_err(|_| TimestampError::Overflow)?;
        Ok(Self::from(micros))
    }

    /// Convert to datetime, if in range
    pub fn to_datetime(self) -> Option<UtcDateTime> {
        UtcDateTime::from_unix_timestamp_nanos(i128::from(self.to_number()) * 1000).ok()
    }
}
