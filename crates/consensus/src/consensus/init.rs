use std::collections::BTreeMap;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex, OnceLock};

use bfte_consensus_core::block::{BlockHash, BlockRound};
use bfte_consensus_core::consensus_params::{ConsensusParams, ConsensusParamsHash};
use bfte_consensus_core::peer::PeerPubkey;
use bfte_db::Database;
use bfte_db::ctx::WriteTransactionCtx;
use bfte_db::error::{DbError, DbResult, DbTxError, TxSnafu};
use bfte_util_error::{WhateverResult, whatever2};
use snafu::{ResultExt as _, Snafu};

use super::Consensus;
use super::ctx::{ConsensusReadDbOps as _, ConsensusWriteDbOps as _, InsertOutcome};
use crate::tables::{
    self, cons_blocks_notarized, cons_blocks_pinned, cons_blocks_proposals,
    cons_finality_consensus, cons_finality_votes, cons_votes_block, cons_votes_dummy,
};

#[derive(Debug, Snafu)]
pub enum InitError {
    StoredValidation {
        source: OpenError,
    },
    AlreadyInitialized,
    /// Initialization cannot replace an existing same-round trust constraint.
    #[snafu(display(
        "Conflicting pin at round {round}: existing {existing}, requested {requested}"
    ))]
    ConflictingPin {
        /// Round constrained by both pins.
        round: BlockRound,
        /// Hash already trusted by the database.
        existing: BlockHash,
        /// Hash supplied by this initialization request.
        requested: BlockHash,
    },
    /// A past pin must already be satisfied by the local notarized chain.
    #[snafu(display(
        "Pin {requested} at past round {round} does not match local notarized history ({notarized:?})"
    ))]
    PastPinMismatch {
        /// Round constrained by the requested pin.
        round: BlockRound,
        /// Hash supplied by this initialization request.
        requested: BlockHash,
        /// Locally notarized block hash, if the chain has a block at this
        /// round.
        notarized: Option<BlockHash>,
    },
    UnsupportedInitDatabase,
}

type InitResult<T> = Result<T, InitError>;

#[derive(Debug, Snafu)]
pub enum OpenError {
    NotInitialized,
    UnsupportedOpenDatabase,
    #[snafu(display("Invalid stored consensus parameters {hash}: {source}"))]
    InvalidStoredParams {
        hash: ConsensusParamsHash,
        source: bincode::error::DecodeError,
    },
}
type OpenResult<T> = Result<T, OpenError>;

const DB_VERSION: u64 = 2;

impl Consensus {
    /// Initialize the database with the federation's starting
    /// [`ConsensusParams`].
    ///
    /// A pin for a past round must match the local notarized block for that
    /// exact round. Pins for the current or a future round can be registered
    /// before notarization.
    pub async fn init(
        params: &ConsensusParams,
        db: Arc<Database>,
        pinned_block: Option<(BlockRound, BlockHash)>,
    ) -> InitResult<Self> {
        Self::init_with(params, db, pinned_block, |_| Ok(())).await
    }

    /// Initialize as in [Self::init], committing additional writes in the same
    /// transaction only after the parameters and pin have been accepted.
    pub async fn init_with(
        params: &ConsensusParams,
        db: Arc<Database>,
        pinned_block: Option<(BlockRound, BlockHash)>,
        write: impl FnOnce(&WriteTransactionCtx) -> DbResult<()>,
    ) -> InitResult<Self> {
        let current_round = db
            .write_with_expect_falliable(|ctx| {
                let round = Self::init_tx(ctx, params, pinned_block)?;
                write(ctx)?;
                Ok::<_, DbTxError<InitError>>(round)
            })
            .await?;

        Ok(Self::open_internal(current_round, db).await)
    }

    pub async fn open(db: Arc<Database>) -> OpenResult<Self> {
        let cur_round = db.write_with_expect_falliable(Self::open_tx).await?;

        Ok(Self::open_internal(cur_round, db).await)
    }

    async fn open_internal(cur_round: BlockRound, db: Arc<Database>) -> Self {
        let (round_timeout_tx, round_timeout_rx) = tokio::sync::watch::channel((cur_round, false));
        let (new_votes_tx, new_votes_rx) = tokio::sync::watch::channel(());
        let (new_proposal_tx, new_proposal_rx) = tokio::sync::watch::channel(());
        let (federation_id, finality_consensus, finality_self) = db
            .read_with_expect(|ctx| {
                Ok((
                    ctx.get_consensus_params(BlockRound::ZERO)?.hash().into(),
                    ctx.get_finality_consensus()?.unwrap_or_default(),
                    ctx.get_prev_notarized_block(cur_round)?
                        .map(|h| h.round.next_expect())
                        .unwrap_or_default(),
                ))
            })
            .await;
        let (finality_consensus_tx, finality_consensus_rx) =
            tokio::sync::watch::channel(finality_consensus);
        let (finality_self_tx, finality_self_rx) = tokio::sync::watch::channel(finality_self);

        let s = Self {
            federation_id,
            db,
            current_round_with_timeout_rx: round_timeout_rx,
            current_round_with_timeout_tx: round_timeout_tx,
            finality_consensus_tx,
            finality_consensus_rx,
            finality_self_vote_tx: finality_self_tx,
            finality_self_vote_rx: finality_self_rx,
            our_peer_pubkey: OnceLock::new(),
            new_votes_tx,
            new_votes_rx,
            new_proposal_tx,
            new_proposal_rx,
            round_timestamps: Arc::new(Mutex::new(BTreeMap::new())),
            base_timeout_millis: AtomicU64::new(200),
        };

        s.db.write_with_expect_falliable(|ctx| s.check_round_end(ctx, cur_round))
            .await
            .expect("Database should be consistent on consensus init");

        s
    }

    pub async fn set_peer_pubkey(&self, peer_pubkey: PeerPubkey) -> WhateverResult<()> {
        // This will mostly calculate a correct timeout again, based on the
        // state of the database.
        self.db
            .write_with_expect_falliable(|_ctx| {
                if self.our_peer_pubkey.set(peer_pubkey).is_err() {
                    let existing = self.our_peer_pubkey.get().expect("Just checked it's set");
                    if peer_pubkey == *existing {
                        return Ok(());
                    }
                    whatever2!("Already initialized").context(TxSnafu)?;
                }
                Ok(())
            })
            .await?;

        Ok(())
    }

    fn init_tx(
        ctx: &WriteTransactionCtx,
        params: &ConsensusParams,
        pinned: Option<(BlockRound, BlockHash)>,
    ) -> Result<BlockRound, DbTxError<InitError>> {
        Self::validate_stored_params(ctx)
            .map_err(|err| err.map(|source| InitError::StoredValidation { source }))?;
        if ctx.get_consensus_params_opt(BlockRound::ZERO)?.is_some()
            && ctx
                .open_table(&crate::tables::cons_db_version::TABLE)?
                .get(&())?
                .map(|v| v.value())
                != Some(DB_VERSION)
        {
            return Err(InitError::UnsupportedInitDatabase).context(TxSnafu);
        }
        if let InsertOutcome::AlreadyPresent(existing) =
            ctx.insert_consensus_params(BlockRound::ZERO, params)?
        {
            if existing != params.hash() {
                return AlreadyInitializedSnafu.fail().context(TxSnafu);
            }
        }
        let current_round = ctx.get_current_round()?;
        if let Some((round, hash)) = pinned {
            let mut tbl = ctx
                .open_table(&cons_blocks_pinned::TABLE)
                .map_err(DbError::from)?;
            let existing = tbl.get(&round).map_err(DbError::from)?.map(|v| v.value());
            if let Some(existing) = existing
                && existing != hash
            {
                return ConflictingPinSnafu {
                    round,
                    existing,
                    requested: hash,
                }
                .fail()
                .context(TxSnafu);
            }
            if round < current_round {
                let notarized = ctx.get_notarized_block(round)?.map(|block| block.hash());
                if notarized != Some(hash) {
                    return PastPinMismatchSnafu {
                        round,
                        requested: hash,
                        notarized,
                    }
                    .fail()
                    .context(TxSnafu);
                }
            }
            if existing.is_none() {
                tbl.insert(&round, &hash).map_err(DbError::from)?;
            }
        }

        Self::init_tables_tx(ctx)?;
        ctx.open_table(&crate::tables::cons_db_version::TABLE)?
            .insert(&(), &DB_VERSION)?;

        Ok(current_round)
    }

    // Check future committees too, before any infallible table reads.
    fn validate_stored_params(ctx: &WriteTransactionCtx) -> Result<(), DbTxError<OpenError>> {
        for entry in ctx.open_table(&tables::cons_params::TABLE)?.range(..)? {
            let (hash, params) = entry?;
            params
                .value_try()
                .context(InvalidStoredParamsSnafu { hash: hash.value() })
                .context(TxSnafu)?;
        }
        Ok(())
    }

    fn open_tx(ctx: &WriteTransactionCtx) -> Result<BlockRound, DbTxError<OpenError>> {
        Self::validate_stored_params(ctx)?;
        let Some(_) = ctx.get_consensus_params_opt(BlockRound::ZERO)? else {
            return NotInitializedSnafu.fail().context(TxSnafu);
        };
        if ctx
            .open_table(&crate::tables::cons_db_version::TABLE)?
            .get(&())?
            .map(|v| v.value())
            != Some(DB_VERSION)
        {
            return Err(OpenError::UnsupportedOpenDatabase).context(TxSnafu);
        }

        Self::init_tables_tx(ctx)?;

        Ok(ctx.get_current_round()?)
    }

    fn init_tables_tx(tx: &WriteTransactionCtx) -> DbResult<()> {
        tx.open_table(&cons_blocks_proposals::TABLE)?;
        tx.open_table(&tables::cons_blocks_payloads::TABLE)?;
        tx.open_table(&cons_blocks_notarized::TABLE)?;
        tx.open_table(&cons_votes_dummy::TABLE)?;
        tx.open_table(&cons_votes_block::TABLE)?;
        tx.open_table(&cons_finality_consensus::TABLE)?;
        tx.open_table(&cons_finality_votes::TABLE)?;
        tx.open_table(&crate::tables::cons_finality_certificates::TABLE)?;
        tx.open_table(&crate::tables::cons_local_finality::TABLE)?;
        tx.open_table(&crate::tables::cons_local_dummy::TABLE)?;
        tx.open_table(&crate::tables::cons_finality_anchor::TABLE)?;
        tx.open_table(&crate::tables::cons_finality_cursor::TABLE)?;
        tx.open_table(&crate::tables::cons_finality_certificate_cursor::TABLE)?;
        tx.open_table(&crate::tables::cons_finality_self_votes::TABLE)?;
        tx.open_table(&crate::tables::cons_application_frontier::TABLE)?;
        tx.open_table(&tables::cons_history_archive::TABLE)?;
        tx.open_table(&tables::cons_history_rounds::TABLE)?;
        let mut ready = tx.open_table(&tables::cons_history_archive_ready::TABLE)?;
        if ready.get(&())?.is_none() {
            for entry in tx.open_table(&cons_blocks_notarized::TABLE)?.range(..)? {
                let (_, block) = entry?;
                tx.archive_notarized_block(block.value())?;
            }
            ready.insert(&(), &())?;
        }
        Ok(())
    }
}
