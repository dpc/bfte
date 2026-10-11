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
    let db = Arc::new(Database::new_in_memory().await.unwrap());
    let [a, b, c, d] = [1, 2, 3, 4].map(|seed| PeerSeckey::from([seed; 32]).pubkey());
    let mut params = super::params();
    params.peers = [a, b, c, d].into_iter().collect();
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
    let meta = MetaModule::new(version, ModuleDatabase::new(MODULE_ID, db.clone()), b);
    let modules = SharedModules::new();
    modules.write().await.insert(
        MODULE_ID,
        DynModuleWithConfig {
            config: ModuleConfig {
                kind: bfte_module_meta::KIND,
                version,
            },
            inner: Arc::new(RollbackProbe { inner }),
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
