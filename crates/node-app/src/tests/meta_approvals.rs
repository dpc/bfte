use std::sync::Arc;

use async_trait::async_trait;
use bfte_consensus::consensus::Consensus;
use bfte_consensus_core::block::{BlockHeader, BlockPayloadRaw, BlockRound};
use bfte_consensus_core::citem::{CItem, CItemRaw, ModuleDyn};
use bfte_consensus_core::peer::{PeerPubkey, PeerSeckey};
use bfte_consensus_core::peer_set::PeerSet;
use bfte_consensus_core::ver::ConsensusVersion;
use bfte_db::Database;
use bfte_db::error::DbTxResult;
use bfte_module::effect::{CItemEffect, ModuleCItemEffect};
use bfte_module::module::config::ModuleConfig;
use bfte_module::module::db::{ModuleDatabase, ModuleWriteTransactionCtx};
use bfte_module::module::{DynModuleWithConfig, IModule, IModuleInit, ModuleInitArgs};
use bfte_module_meta::citem::MetaCitem;
use bfte_module_meta::{MetaModule, MetaModuleInit};
use bfte_node_shared_modules::SharedModules;
use bfte_util_db::def_table;
use bfte_util_error::Whatever;
use tokio::sync::watch;

use super::MODULE_ID;
use crate::NodeApp;
use crate::tables::BlockCItemIdx;

def_table! {
    /// Successful dispatches and emitted effects in the app transaction.
    meta_dispatches: () => (u32, u32)
}

/// Writes before calling the real module so rejection exercises app rollback.
struct RollbackProbe {
    /// Real metadata module, with unmodified validation and effect generation.
    inner: Arc<dyn IModule + Send + Sync>,
}

#[async_trait]
impl IModule for RollbackProbe {
    fn process_citem(
        &self,
        tx: &ModuleWriteTransactionCtx,
        round: BlockRound,
        peer: PeerPubkey,
        peers: &PeerSet,
        item: &CItemRaw,
    ) -> DbTxResult<Vec<CItemEffect>, Whatever> {
        {
            let mut table = tx.open_table(&meta_dispatches::TABLE)?;
            let (items, effects) = table.get(&())?.unwrap().value();
            table.insert(&(), &(items + 1, effects))?;
        }
        self.inner.process_citem(tx, round, peer, peers, item)
    }

    fn process_effects(
        &self,
        tx: &ModuleWriteTransactionCtx,
        peers: &PeerSet,
        effects: &[ModuleCItemEffect],
    ) -> DbTxResult<(), Whatever> {
        {
            let mut table = tx.open_table(&meta_dispatches::TABLE)?;
            let (items, count) = table.get(&())?.unwrap().value();
            table.insert(&(), &(items, count + effects.len() as u32))?;
        }
        self.inner.process_effects(tx, peers, effects)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn stale_meta_approval_rolls_back_advances_cursor_and_continues() {
    check_rejected_meta_item(false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn oversized_meta_claim_rolls_back_advances_cursor_and_continues() {
    check_rejected_meta_item(true).await;
}

async fn check_rejected_meta_item(oversized_claim: bool) {
    let db = Arc::new(Database::new_in_memory().await.unwrap());
    let [a, b, c, d] = [1, 2, 3, 4].map(|seed| PeerSeckey::from([seed; 32]).pubkey());
    let mut params = super::params();
    params.peers = PeerSet::new([a, b, c, d]).unwrap();
    let consensus = Arc::new(Consensus::init(&params, db.clone(), None).await.unwrap());
    db.write_with_expect(NodeApp::init_tables_dbtx).await;
    let version = ConsensusVersion::new(0, 0);
    let inner = MetaModuleInit
        .init(ModuleInitArgs::new(
            MODULE_ID,
            db.clone(),
            version,
            Default::default(),
            b,
        ))
        .await
        .unwrap();
    let meta = (inner.as_ref() as &dyn std::any::Any)
        .downcast_ref::<MetaModule>()
        .unwrap();
    let modules = SharedModules::new();
    modules.write().await.insert(
        MODULE_ID,
        DynModuleWithConfig {
            config: ModuleConfig {
                kind: bfte_module_meta::KIND,
                version,
            },
            inner: Arc::new(RollbackProbe {
                inner: inner.clone(),
            }),
        },
    );
    meta_db(&db)
        .write_with_expect(|tx| {
            tx.open_table(&meta_dispatches::TABLE)?
                .insert(&(), &(0, 0))?;
            Ok(())
        })
        .await;
    let app = NodeApp {
        db: db.clone(),
        consensus: consensus.clone(),
        node_api: Arc::new(super::TestApi { consensus }),
        modules_inits: Default::default(),
        modules,
        pending_transactions_tx: watch::channel(vec![]).0,
        peer_pubkey: b,
        is_active: false,
    };
    let payload = BlockPayloadRaw::encode_citems(&[]);
    let header = BlockHeader::builder()
        .round(BlockRound::ZERO)
        .timestamp(params.timestamp)
        .consensus_params(&params)
        .payload(&payload)
        .build();
    let propose = |value: &[u8]| MetaCitem::ProposeValue {
        key: 7,
        value: value.into(),
    };
    let mut peers = Some(params.peers.clone());
    let mut configs = Some(Default::default());

    dispatch(&app, &header, 0, a, &mut peers, &mut configs, propose(b"X")).await;
    meta.propose_key_value(7, b"X".as_slice().into())
        .await
        .unwrap();
    let stale =
        MetaCitem::decode_from_raw(&meta.propose_citems_rx().await.unwrap().borrow()[0]).unwrap();
    assert!(matches!(stale, MetaCitem::ApproveVote { .. }));
    dispatch(&app, &header, 1, a, &mut peers, &mut configs, propose(b"Y")).await;
    for (idx, peer) in [(2, b), (3, c)] {
        peers = Some(params.peers.clone());
        configs = Some(Default::default());
        if oversized_claim {
            use bfte_consensus_core::bincode::{CONSENSUS_BINCODE_CONFIG, STANDARD_LIMIT_16M};

            assert_eq!(STANDARD_LIMIT_16M, 16 * 1024 * 1024);
            let raw = CItemRaw(vec![0, 0, 252, 128, 0, 0, 0].into());
            let payload =
                BlockPayloadRaw::encode_citems(&[CItem::PeerCItem(ModuleDyn::new(MODULE_ID, raw))]);
            let items = payload.decode_citems().unwrap();
            let CItem::PeerCItem(item) = &items[0] else {
                panic!("Expected peer item");
            };
            assert!(matches!(
                bincode::decode_from_slice::<MetaCitem, _>(item.inner(), CONSENSUS_BINCODE_CONFIG),
                Err(bincode::error::DecodeError::LimitExceeded)
            ));
            app.process_citem(
                (BlockRound::ZERO, BlockCItemIdx::new(idx)),
                &header,
                peer,
                &mut peers,
                &mut configs,
                &items[0],
            )
            .await;
            assert_eq!(
                app.load_cur_round_and_idx().await,
                (BlockRound::ZERO, BlockCItemIdx::new(idx + 1))
            );
        } else {
            dispatch(
                &app,
                &header,
                idx,
                peer,
                &mut peers,
                &mut configs,
                stale.clone(),
            )
            .await;
        }
        assert!(peers.is_none());
        assert!(configs.is_none());
        assert_eq!(meta.get_votes_for_key(7).await.len(), 1);
        assert_eq!(&*meta.get_votes_for_key(7).await[&a], b"Y");
        assert!(meta.get_consensus_values().await.is_empty());
        assert_eq!(
            meta_db(&db)
                .read_with_expect(|tx| Ok(tx
                    .open_table(&meta_dispatches::TABLE)?
                    .get(&())?
                    .unwrap()
                    .value()))
                .await,
            (2, 0)
        );
    }
    let fresh =
        MetaCitem::decode_from_raw(&meta.propose_citems_rx().await.unwrap().borrow()[0]).unwrap();
    assert!(matches!(&fresh, MetaCitem::ProposeValue { value, .. } if &**value == b"X"));
    for (idx, peer) in [(4, b), (5, c), (6, a)] {
        peers = Some(params.peers.clone());
        configs = Some(Default::default());
        dispatch(
            &app,
            &header,
            idx,
            peer,
            &mut peers,
            &mut configs,
            fresh.clone(),
        )
        .await;
        assert!(peers.is_some());
    }
    assert_eq!(&*meta.get_consensus_values().await[&7], b"X");
    assert_eq!(
        meta_db(&db)
            .read_with_expect(|tx| Ok(tx
                .open_table(&meta_dispatches::TABLE)?
                .get(&())?
                .unwrap()
                .value()))
            .await,
        (5, 1)
    );
}

fn meta_db(db: &Arc<Database>) -> ModuleDatabase {
    ModuleDatabase::new(MODULE_ID, db.clone())
}

#[tokio::test(flavor = "multi_thread")]
async fn peer_removal_rechecks_meta_inside_app_transaction() {
    check_peer_removal(false).await;
    check_peer_removal(true).await;
}

async fn check_peer_removal(existing_value: bool) {
    use std::collections::BTreeMap;

    use bfte_module_consensus_ctrl::ConsensusCtrlModuleInit;
    use bfte_module_consensus_ctrl::citem::ConsensusCtrlCitem;

    let db = Arc::new(Database::new_in_memory().await.unwrap());
    let [a, b, c, d, removed] = [1, 2, 3, 4, 5].map(|seed| PeerSeckey::from([seed; 32]).pubkey());
    let mut params = super::params();
    params.init_core_module_cons_version = ConsensusVersion::new(0, 1);
    params.peers = PeerSet::new([a, b, c, d, removed]).unwrap();
    let consensus = Arc::new(Consensus::init(&params, db.clone(), None).await.unwrap());
    let mut app = NodeApp::new(
        db.clone(),
        Arc::new(super::TestApi { consensus }),
        d,
        BTreeMap::from([(
            bfte_module_consensus_ctrl::KIND,
            Arc::new(ConsensusCtrlModuleInit) as _,
        )]),
        SharedModules::new(),
        watch::channel(vec![]).0,
    )
    .await;
    let initial = app.init_consensus_ctrl(params.clone()).await.unwrap();
    app.setup_modules_to(&initial).await.unwrap();
    let version = ConsensusVersion::new(0, 0);
    let inner = MetaModuleInit
        .init(ModuleInitArgs::new(
            MODULE_ID,
            db.clone(),
            version,
            Default::default(),
            d,
        ))
        .await
        .unwrap();
    app.modules.write().await.insert(
        MODULE_ID,
        DynModuleWithConfig {
            config: ModuleConfig {
                kind: bfte_module_meta::KIND,
                version,
            },
            inner: inner.clone(),
        },
    );
    let meta = (inner.as_ref() as &dyn std::any::Any)
        .downcast_ref::<MetaModule>()
        .unwrap();
    let payload = BlockPayloadRaw::encode_citems(&[]);
    let header = BlockHeader::builder()
        .round(BlockRound::ZERO)
        .timestamp(params.timestamp)
        .consensus_params(&params)
        .payload(&payload)
        .build();
    let mut peers = Some(params.peers.clone());
    let mut configs = Some(initial);
    let mut offset = 0;
    if existing_value {
        for (idx, peer) in [a, b, c, d].into_iter().enumerate() {
            dispatch(
                &app,
                &header,
                idx as u32,
                peer,
                &mut peers,
                &mut configs,
                MetaCitem::ProposeValue {
                    key: 7,
                    value: b"old".as_slice().into(),
                },
            )
            .await;
        }
        assert_eq!(&*meta.get_consensus_values().await[&7], b"old");
        assert!(meta.get_votes_for_key(7).await.is_empty());
        offset = 4;
    }
    for (idx, peer) in [a, b, c].into_iter().enumerate() {
        dispatch(
            &app,
            &header,
            offset + idx as u32,
            peer,
            &mut peers,
            &mut configs,
            MetaCitem::ProposeValue {
                key: 7,
                value: b"X".as_slice().into(),
            },
        )
        .await;
    }
    for (idx, peer) in [a, b, c, d].into_iter().enumerate() {
        if existing_value {
            assert_eq!(&*meta.get_consensus_values().await[&7], b"old");
        } else {
            assert!(meta.get_consensus_values().await.is_empty());
        }
        app.process_citem(
            (
                BlockRound::ZERO,
                BlockCItemIdx::new(offset + 3 + idx as u32),
            ),
            &header,
            peer,
            &mut peers,
            &mut configs,
            &CItem::PeerCItem(ModuleDyn::new(
                crate::CONSENSUS_CTRL_MODULE_ID,
                ConsensusCtrlCitem::VoteRemovePeer(removed).encode_to_raw(),
            )),
        )
        .await;
    }
    assert_eq!(peers.unwrap(), PeerSet::new([a, b, c, d]).unwrap());
    assert_eq!(&*meta.get_consensus_values().await[&7], b"X");
    assert!(meta.get_votes_for_key(7).await.is_empty());
    assert_eq!(
        app.load_cur_round_and_idx().await,
        (BlockRound::ZERO, BlockCItemIdx::new(offset + 7))
    );
}

#[allow(clippy::too_many_arguments)]
async fn dispatch(
    app: &NodeApp,
    header: &BlockHeader,
    idx: u32,
    peer: PeerPubkey,
    peers: &mut Option<PeerSet>,
    configs: &mut Option<
        std::collections::BTreeMap<bfte_consensus_core::module::ModuleId, ModuleConfig>,
    >,
    item: MetaCitem,
) {
    app.process_citem(
        (BlockRound::ZERO, BlockCItemIdx::new(idx)),
        header,
        peer,
        peers,
        configs,
        &CItem::PeerCItem(ModuleDyn::new(MODULE_ID, item.encode_to_raw())),
    )
    .await;
    assert_eq!(
        app.load_cur_round_and_idx().await,
        (BlockRound::ZERO, BlockCItemIdx::new(idx + 1))
    );
}
