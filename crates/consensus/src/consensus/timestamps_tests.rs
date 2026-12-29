use bfte_consensus_core::timestamp::Timestamp;

use super::BlockTimestamps;

#[test]
fn round_timings_are_unavailable_if_the_clock_moves_backward() {
    let timestamps = BlockTimestamps {
        proposed: Some(Timestamp::from(2)),
        notarized: Some(Timestamp::from(1)),
        finalized: Some(Timestamp::from(1)),
    };
    assert_eq!(timestamps.notarization_time_micros(), None);
    assert_eq!(timestamps.finalization_time_micros(), None);
}
