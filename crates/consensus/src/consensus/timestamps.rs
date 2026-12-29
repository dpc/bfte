use std::collections::BTreeMap;

use bfte_consensus_core::block::BlockRound;
use bfte_consensus_core::timestamp::Timestamp;

use super::{BlockTimestamps, Consensus};

impl Consensus {
    /// Record when a block round was proposed
    pub(crate) fn record_ts_proposal(&self, round: BlockRound) {
        self.record_timestamp(round, |timestamps| {
            if timestamps.proposed.is_none() {
                timestamps.proposed = Some(Timestamp::now());
            }
        });
    }

    /// Record when a block round was notarized
    pub(crate) fn record_ts_round_notarized(&self, round: BlockRound) {
        self.record_timestamp(round, |timestamps| {
            timestamps.notarized = Some(Timestamp::now());
        });
    }

    /// Record when a block round was finalized
    pub(crate) fn record_ts_finality_cons(&self, finalization_consensus: BlockRound) {
        // Finalization consensus means the previous block got finalized
        if let Some(round) = finalization_consensus.prev() {
            self.record_timestamp(round, |timestamps| {
                timestamps.finalized = Some(Timestamp::now());
            });
        }
    }

    /// Internal helper to record timestamps and maintain the 1000 round limit
    fn record_timestamp<F>(&self, round: BlockRound, update_fn: F)
    where
        F: FnOnce(&mut BlockTimestamps),
    {
        let mut timestamps_map = self.round_timestamps.lock().expect("Mutex poisoned");

        // Get or create timestamps for this round
        let timestamps = timestamps_map.entry(round).or_default();

        // Apply the timestamp update
        update_fn(timestamps);

        // Maintain the 1000 round limit by removing oldest entries
        const MAX_ROUNDS: usize = 1000;
        while timestamps_map.len() > MAX_ROUNDS {
            if let Some((oldest_round, _)) = timestamps_map.iter().next() {
                let oldest_round = *oldest_round;
                timestamps_map.remove(&oldest_round);
            } else {
                break;
            }
        }
    }

    /// Get timestamps for a specific round
    pub fn get_round_timestamps(&self, round: BlockRound) -> Option<BlockTimestamps> {
        let timestamps_map = self.round_timestamps.lock().expect("Mutex poisoned");
        timestamps_map.get(&round).cloned()
    }

    /// Get all tracked round timestamps (for UI/debugging)
    pub fn get_all_round_timestamps(&self) -> BTreeMap<BlockRound, BlockTimestamps> {
        let timestamps_map = self.round_timestamps.lock().expect("Mutex poisoned");
        timestamps_map.clone()
    }
}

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
