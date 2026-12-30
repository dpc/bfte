use std::collections::BTreeMap;

use bfte_consensus_core::block::BlockRound;
use bfte_consensus_core::timestamp::Timestamp;
use bfte_db::ctx::WriteTransactionCtx;

use super::{BlockTimestamps, Consensus};

impl Consensus {
    /// Record the first committed proposal for this round.
    pub(crate) fn record_ts_proposal(&self, ctx: &WriteTransactionCtx, round: BlockRound) {
        self.record_timestamp(ctx, [round], |ts| &mut ts.proposed);
    }

    /// Preserve the first notarization even when history replays the round.
    pub(crate) fn record_ts_round_notarized(&self, ctx: &WriteTransactionCtx, round: BlockRound) {
        self.record_timestamp(ctx, [round], |ts| &mut ts.notarized);
    }

    /// All blocks activated together share a finalization time.
    pub(crate) fn record_ts_finality_cons(
        &self,
        ctx: &WriteTransactionCtx,
        rounds: Vec<BlockRound>,
    ) {
        self.record_timestamp(ctx, rounds, |ts| &mut ts.finalized);
    }

    /// Measure at observation but publish and evict only on successful commit.
    fn record_timestamp(
        &self,
        ctx: &WriteTransactionCtx,
        rounds: impl IntoIterator<Item = BlockRound> + 'static,
        field: fn(&mut BlockTimestamps) -> &mut Option<Timestamp>,
    ) {
        const MAX_ROUNDS: usize = 1000;
        let Ok(now) = Timestamp::now() else { return };
        let timestamps = self.round_timestamps.clone();
        ctx.on_commit(move || {
            let mut map = timestamps.lock().expect("Mutex poisoned");
            for round in rounds {
                field(map.entry(round).or_default()).get_or_insert(now);
                if map.len() > MAX_ROUNDS {
                    map.pop_first();
                }
            }
        });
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
