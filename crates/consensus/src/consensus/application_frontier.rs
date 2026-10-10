use bfte_consensus_core::block::BlockRound;
use bfte_consensus_core::consensus_params::ConsensusParams;
use bfte_db::ctx::WriteTransactionCtx;
use bfte_db::error::DbResult;

use super::Consensus;
use super::ctx::ConsensusReadDbOps as _;
use crate::tables;

impl Consensus {
    /// Durable application acknowledgement, never a tentative synchronization
    /// hint.
    pub async fn application_processed_frontier(&self) -> BlockRound {
        self.db
            .read_with_expect(|ctx| ctx.get_application_frontier())
            .await
    }

    /// Mirror the application's completed prefix in its completion transaction.
    ///
    /// Only the application may advance this frontier, after committing every
    /// effect below it. The frontier is not a synchronization or round hint.
    pub fn application_processed_tx(
        &self,
        ctx: &WriteTransactionCtx,
        frontier: BlockRound,
    ) -> DbResult<()> {
        let previous = ctx.get_application_frontier()?;
        assert!(previous <= frontier, "application frontier cannot regress");
        assert!(
            frontier <= ctx.get_finality_consensus()?.unwrap_or_default(),
            "application may only process activated finality"
        );
        ctx.open_table(&tables::cons_application_frontier::TABLE)?
            .insert(&(), &frontier)?;
        self.notify_new_votes(ctx);
        Ok(())
    }

    /// Exclusive limit of rounds with committees authenticated by applied
    /// history.
    pub async fn authenticated_round_limit(&self) -> BlockRound {
        self.db
            .read_with_expect(|ctx| {
                Ok(ctx
                    .get_application_frontier()?
                    .checked_add(ConsensusParams::CONSENSUS_PARAMS_CORE_APPLY_DELAY_BASE)
                    .unwrap_or(BlockRound::MAX))
            })
            .await
    }
}
