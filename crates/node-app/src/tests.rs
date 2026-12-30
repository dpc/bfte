use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use bfte_consensus::consensus::Consensus;
use bfte_consensus_core::block::{BlockHeader, BlockPayloadRaw, BlockRound};
use bfte_consensus_core::citem::{CItem, CItemRaw, ModuleDyn};
use bfte_consensus_core::consensus_params::ConsensusParams;
use bfte_consensus_core::module::ModuleId;
use bfte_consensus_core::msg::{
    FinalityVoteUpdate, WaitFinalityVoteResponse, WaitNotarizedBlockResponse,
};
use bfte_consensus_core::num_peers::MAX_PEERS;
use bfte_consensus_core::peer::{PeerIdx, PeerPubkey, PeerSeckey};
use bfte_consensus_core::peer_set::PeerSet;
use bfte_consensus_core::signed::{Notarized, Signable as _, Signed};
use bfte_consensus_core::timestamp::Timestamp;
use bfte_consensus_core::ver::ConsensusVersion;
use bfte_db::Database;
use bfte_db::error::{DbTxResult, TxSnafu};
use bfte_module::effect::{
    CItemEffect, EffectId, EffectKind as _, EffectKindExt as _, ModuleCItemEffect,
};
use bfte_module::module::config::ModuleConfig;
use bfte_module::module::db::{ModuleReadTransaction, ModuleWriteTransactionCtx};
use bfte_module::module::{DynModuleWithConfig, IModule};
use bfte_module_consensus_ctrl::effects::ConsensusParamsChange;
use bfte_node_app_core::INodeAppApi;
use bfte_node_shared_modules::SharedModules;
use bfte_util_db::def_table;
use bfte_util_error::Whatever;
use snafu::{OptionExt as _, ResultExt as _};
use tokio::sync::watch;

use crate::NodeApp;
use crate::tables::BlockCItemIdx;

mod malformed_blocks;
mod meta_approvals;
mod version_votes;

const MODULE_ID: ModuleId = ModuleId::new(1);

#[tokio::test(flavor = "multi_thread")]
async fn local_timeout_applies_without_items_and_survives_restart() {
    let directory =
        std::env::temp_dir().join(format!("bfte-timeout-{}", PeerSeckey::generate().pubkey()));
    let path = directory.join("db");
    let mut params = params();
    params.init_core_module_cons_version = ConsensusVersion::new(0, 1);
    let key = PeerSeckey::from([1; 32]);
    let app = malformed_blocks::open_app(&path, &params, key, true).await;
    assert_eq!(app.consensus.get_base_timeout_millis(), 200);
    {
        let modules = app.modules.read().await;
        let ctrl = NodeApp::consensus_ctrl_module_expect_static(&modules);
        ctrl.set_ui_value("base_timeout_millis", "321")
            .await
            .unwrap();
        assert_eq!(
            app.consensus.get_current_round_timeout().await.as_millis(),
            321
        );
        assert!(
            ctrl.set_ui_value("base_timeout_millis", "49")
                .await
                .is_err()
        );
        assert_eq!(app.consensus.get_base_timeout_millis(), 321);
    }
    drop(app);
    let app = malformed_blocks::open_app(&path, &params, key, false).await;
    assert_eq!(app.consensus.get_base_timeout_millis(), 321);
    drop(app);
    std::fs::remove_dir_all(directory).unwrap();
}

def_table! {
    /// Non-idempotent item and effect counts, plus the observed block round.
    restart_counts: u8 => (u32, u32, BlockRound)
}

/// Transactional test module; rejection occurs after item and effect writes.
struct CountingModule;

#[async_trait]
impl IModule for CountingModule {
    fn process_citem(
        &self,
        dbtx: &ModuleWriteTransactionCtx,
        round: BlockRound,
        _peer_pubkey: PeerPubkey,
        peer_set: &PeerSet,
        citem: &CItemRaw,
    ) -> DbTxResult<Vec<CItemEffect>, Whatever> {
        let mut table = dbtx.open_table(&restart_counts::TABLE)?;
        let (count, effects, _) = table
            .get(&citem[0])?
            .map(|entry| entry.value())
            .unwrap_or_default();
        table.insert(&citem[0], &(count + 1, effects, round))?;
        let mut effects = vec![
            CItemEffect {
                schema_kind: ConsensusParamsChange::MODULE_KIND,
                effect_id: EffectId::new(u32::MAX),
                raw: citem.0.clone(),
            },
            ConsensusParamsChange {
                peer_set: peer_set.clone(),
            }
            .encode(),
        ];
        if citem.get(2) == Some(&1) {
            let mut keys: Vec<_> = (0..=MAX_PEERS)
                .map(|idx| PeerSeckey::from([idx as u8; 32]).pubkey())
                .collect();
            keys.sort_unstable();
            assert!(keys.is_sorted_by(|a, b| a < b));
            effects.push(CItemEffect {
                schema_kind: ConsensusParamsChange::MODULE_KIND,
                effect_id: ConsensusParamsChange::EFFECT_ID,
                raw: bincode::encode_to_vec(keys, bincode::config::standard())
                    .unwrap()
                    .into(),
            });
        }
        Ok(effects)
    }

    fn process_effects(
        &self,
        dbtx: &ModuleWriteTransactionCtx,
        _peer_set: &PeerSet,
        effects: &[ModuleCItemEffect],
    ) -> DbTxResult<(), Whatever> {
        let raw = &effects[0].inner().raw;
        let mut table = dbtx.open_table(&restart_counts::TABLE)?;
        let (count, effects, round) = table.get(&raw[0])?.unwrap().value();
        table.insert(&raw[0], &(count, effects + 1, round))?;
        if raw[1] != 0 {
            return None
                .whatever_context("Reject after effect writes")
                .context(TxSnafu);
        }
        Ok(())
    }
}

/// Uses real activated consensus history and the node's acknowledgement check.
struct TestApi {
    /// Reopened consensus handle.
    consensus: Arc<Consensus>,
}

#[async_trait]
impl INodeAppApi for TestApi {
    async fn get_consensus(&self) -> Arc<Consensus> {
        self.consensus.clone()
    }

    async fn ack_and_wait_next_block<'f>(
        &self,
        round: BlockRound,
    ) -> (BlockHeader, PeerPubkey, BlockPayloadRaw) {
        assert!(round <= self.consensus.application_processed_frontier().await);
        let response = self
            .consensus
            .get_next_finalized_block(round)
            .await
            .unwrap();
        let params = self
            .consensus
            .get_consensus_params(response.block.round)
            .await;
        (
            response.block.inner,
            params.peers.as_slice()[response
                .block
                .round
                .leader_idx(params.num_peers())
                .as_usize()],
            response.payload,
        )
    }
}

fn params() -> ConsensusParams {
    ConsensusParams {
        prev_mid_block: None,
        peers: PeerSet::new([PeerSeckey::from([1; 32]).pubkey()]).unwrap(),
        consensus_params_format_version: ConsensusParams::FORMAT_VERSION,
        init_core_module_cons_version: ConsensusVersion::new(1, 0),
        timestamp: Timestamp::ZERO,
        schedule_round: BlockRound::ZERO,
        apply_round: BlockRound::ZERO,
    }
}

async fn app(path: &Path, initialize: Option<(u64, Option<usize>, usize)>) -> NodeApp {
    let db = Arc::new(Database::open(path).await.unwrap());
    let params = params();
    let key = PeerSeckey::from([1; 32]);
    let consensus = Arc::new(if let Some((round, reject, count)) = initialize {
        let consensus = Consensus::init(&params, db.clone(), None).await.unwrap();
        let items: Vec<_> = (0..count)
            .map(|idx| {
                CItem::PeerCItem(ModuleDyn::new(
                    MODULE_ID,
                    CItemRaw(vec![idx as u8, u8::from(reject == Some(idx))].into()),
                ))
            })
            .collect();
        let payload = BlockPayloadRaw::encode_citems(&items);
        let block = BlockHeader::builder()
            .round(BlockRound::from(round))
            .timestamp(Timestamp::ZERO)
            .consensus_params(&params)
            .payload(&payload)
            .build();
        consensus
            .process_notarized_block_response(
                PeerIdx::MIN,
                WaitNotarizedBlockResponse {
                    block: Notarized::new(
                        block,
                        [(
                            PeerIdx::MIN,
                            block.sign_with(consensus.federation_id(), key),
                        )],
                    ),
                    payload,
                },
            )
            .await
            .unwrap();
        consensus
            .process_finality_vote_update_response(
                key.pubkey(),
                WaitFinalityVoteResponse {
                    updates: vec![Signed::new_sign(
                        consensus.federation_id(),
                        FinalityVoteUpdate(block.round),
                        key,
                    )],
                    certificates: vec![],
                },
            )
            .await
            .unwrap();
        consensus
    } else {
        Consensus::open(db.clone()).await.unwrap()
    });
    db.write_with_expect(NodeApp::init_tables_dbtx).await;
    let modules = SharedModules::new();
    modules.write().await.insert(
        MODULE_ID,
        DynModuleWithConfig {
            config: ModuleConfig {
                kind: bfte_module_consensus_ctrl::KIND,
                version: ConsensusVersion::new(1, 0),
            },
            inner: Arc::new(CountingModule),
        },
    );
    db.write_with_expect(|dbtx| {
        ModuleWriteTransactionCtx::new(MODULE_ID, dbtx).open_table(&restart_counts::TABLE)?;
        Ok(())
    })
    .await;
    NodeApp {
        db,
        consensus: consensus.clone(),
        node_api: Arc::new(TestApi { consensus }),
        modules_inits: Default::default(),
        modules,
        pending_transactions_tx: watch::channel(vec![]).0,
        peer_pubkey: key.pubkey(),
        is_active: false,
    }
}

/// Drive the same pending-item enumeration and dispatch as `run`, stopping at
/// an exact transaction boundary without completing the block.
async fn process_prefix(app: &NodeApp, limit: usize) -> BlockRound {
    let cursor = app.load_cur_round_and_idx().await;
    let (header, peer, items) = app.node_api.ack_and_wait_next_block(cursor.0).await;
    let items = items.decode_citems().unwrap();
    for (idx, citem) in cursor.1.pending_items(&items).take(limit) {
        let mut peers = Some(params().peers);
        let mut configs = Some(Default::default());
        app.process_citem(
            (cursor.0, idx),
            &header,
            peer,
            &mut peers,
            &mut configs,
            citem,
        )
        .await;
        assert_eq!(app.load_cur_round_and_idx().await, (cursor.0, idx.next()));
        assert_eq!(
            app.consensus.application_processed_frontier().await,
            cursor.0
        );
    }
    header.round
}

async fn assert_counts(app: &NodeApp, round: u64, reject: Option<usize>, processed: usize) {
    app.db
        .read_with_expect(|dbtx| {
            let module = ModuleReadTransaction::new(MODULE_ID, dbtx);
            let table = module.open_table(&restart_counts::TABLE)?;
            for idx in 0..4 {
                let actual = table.get(&(idx as u8))?.map(|entry| entry.value());
                let expected = (idx < processed && reject != Some(idx)).then_some((
                    1,
                    1,
                    BlockRound::from(round),
                ));
                assert_eq!(actual, expected, "item {idx}");
            }
            Ok(())
        })
        .await;
}

/// Every item boundary, including all committed but not yet acknowledged, must
/// survive dropping all handles and reopening the file without replay.
#[tokio::test(flavor = "multi_thread")]
async fn durable_restart_at_every_item_boundary() {
    let directory = std::env::temp_dir().join(format!(
        "bfte-app-restart-{}",
        PeerSeckey::generate().pubkey()
    ));
    for round in [0, 3] {
        for reject in [None, Some(0), Some(1), Some(2), Some(3)] {
            for boundary in 0..=4 {
                let path = directory.join(format!("{round}-{reject:?}-{boundary}.redb"));
                let first = app(&path, Some((round, reject, 4))).await;
                process_prefix(&first, boundary).await;
                assert_counts(&first, round, reject, boundary).await;
                assert_eq!(
                    first.load_cur_round_and_idx().await,
                    (BlockRound::ZERO, BlockCItemIdx::new(boundary as u32))
                );
                drop(first);

                let restarted = app(&path, None).await;
                assert_eq!(
                    restarted.load_cur_round_and_idx().await,
                    (BlockRound::ZERO, BlockCItemIdx::new(boundary as u32))
                );
                let actual_round = process_prefix(&restarted, usize::MAX).await;
                assert_counts(&restarted, round, reject, 4).await;
                let scheduled = restarted
                    .consensus
                    .get_consensus_params(BlockRound::MAX)
                    .await;
                assert_eq!(scheduled.schedule_round, actual_round);
                let next = restarted.complete_block(actual_round).await;
                assert_eq!(next, (BlockRound::from(round + 1), BlockCItemIdx::new(0)));
                drop(restarted);

                let completed = app(&path, None).await;
                assert_eq!(completed.load_cur_round_and_idx().await, next);
                assert_eq!(
                    completed.consensus.application_processed_frontier().await,
                    next.0
                );
                assert_counts(&completed, round, reject, 4).await;
                drop(completed);
            }
        }
    }
    std::fs::remove_dir_all(directory).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn empty_block_advances_to_actual_round_successor() {
    let directory = std::env::temp_dir().join(format!(
        "bfte-app-empty-{}",
        PeerSeckey::generate().pubkey()
    ));
    let first = app(&directory.join("db"), Some((3, None, 0))).await;
    let round = process_prefix(&first, usize::MAX).await;
    let next = first.complete_block(round).await;
    assert_eq!(next, (BlockRound::from(4), BlockCItemIdx::new(0)));
    assert_eq!(
        first.consensus.application_processed_frontier().await,
        next.0
    );
    drop(first);
    std::fs::remove_dir_all(directory).unwrap();
}

/// A crash after rejection rollback but before its separate progress commit
/// may retry the rejected item, but must not retain any of its writes.
#[tokio::test(flavor = "multi_thread")]
async fn restart_between_rejection_and_progress_commit() {
    let directory = std::env::temp_dir().join(format!(
        "bfte-app-reject-{}",
        PeerSeckey::generate().pubkey()
    ));
    let path = directory.join("db");
    let first = app(&path, Some((3, Some(2), 4))).await;
    process_prefix(&first, 2).await;
    let cursor = first.load_cur_round_and_idx().await;
    let (header, peer, items) = first.node_api.ack_and_wait_next_block(cursor.0).await;
    let items = items.decode_citems().unwrap();
    assert!(
        first
            .process_citem_try(
                cursor,
                header.round,
                header.timestamp,
                peer,
                &mut params().peers,
                &mut Some(Default::default()),
                &items[2],
            )
            .await
            .is_err()
    );
    assert_eq!(first.load_cur_round_and_idx().await, cursor);
    assert_counts(&first, 3, Some(2), 2).await;
    drop(first);

    let restarted = app(&path, None).await;
    process_prefix(&restarted, usize::MAX).await;
    assert_counts(&restarted, 3, Some(2), 4).await;
    assert_eq!(
        restarted.load_cur_round_and_idx().await,
        (BlockRound::ZERO, BlockCItemIdx::new(4))
    );
    drop(restarted);
    std::fs::remove_dir_all(directory).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn oversized_membership_effect_rolls_back_the_entire_item() {
    let directory = std::env::temp_dir().join(format!(
        "bfte-app-capacity-{}",
        PeerSeckey::generate().pubkey()
    ));
    let app = app(&directory.join("db"), Some((3, None, 1))).await;
    let cursor = app.load_cur_round_and_idx().await;
    let (header, peer, _) = app.node_api.ack_and_wait_next_block(cursor.0).await;
    let invalid = CItem::PeerCItem(ModuleDyn::new(MODULE_ID, CItemRaw(vec![0, 0, 1].into())));
    let error = app
        .process_citem_try(
            cursor,
            header.round,
            header.timestamp,
            peer,
            &mut params().peers,
            &mut Some(Default::default()),
            &invalid,
        )
        .await
        .unwrap_err();
    assert!(matches!(
        error,
        crate::process_citem::ProcessCItemError::InvalidMembership { .. }
    ));
    assert_eq!(app.load_cur_round_and_idx().await, cursor);
    assert_counts(&app, 3, None, 0).await;
    assert_eq!(
        app.consensus.get_consensus_params(BlockRound::MAX).await,
        params()
    );

    let mut peers = Some(params().peers);
    let mut configs = Some(Default::default());
    app.process_citem(cursor, &header, peer, &mut peers, &mut configs, &invalid)
        .await;
    assert!(peers.is_none());
    assert!(configs.is_none());
    assert_eq!(
        app.load_cur_round_and_idx().await,
        (cursor.0, cursor.1.next())
    );
    assert_counts(&app, 3, None, 0).await;
    assert_eq!(
        app.consensus.get_consensus_params(BlockRound::MAX).await,
        params()
    );
    drop(app);
    std::fs::remove_dir_all(directory).unwrap();
}
