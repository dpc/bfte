use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use bfte_consensus::consensus::Consensus;
use bfte_consensus_core::block::BlockRound;
use bfte_consensus_core::citem::{CItem, CItemRaw, ModuleDyn};
use bfte_consensus_core::module::{ModuleId, ModuleKind};
use bfte_consensus_core::peer::{PeerPubkey, PeerSeckey};
use bfte_consensus_core::peer_set::PeerSet;
use bfte_consensus_core::ver::{ConsensusVersion, ConsensusVersionMajor, ConsensusVersionMinor};
use bfte_db::Database;
use bfte_module::module::config::ModuleConfig;
use bfte_module::module::{IModule, IModuleInit, ModuleInitArgs, ModuleInitResult};
use bfte_module_consensus_ctrl::ConsensusCtrlModuleInit;
use bfte_module_consensus_ctrl::citem::ConsensusCtrlCitem;
use bfte_node_shared_modules::SharedModules;
use tokio::sync::watch;

use crate::{CONSENSUS_CTRL_MODULE_ID, NodeApp};

const KIND: ModuleKind = ModuleKind::new(12345);
const ID: ModuleId = ModuleId::new(1);

/// Inert module whose binary supports a newer minor than its initial config.
struct VersionedModule;

#[async_trait]
impl IModule for VersionedModule {}

/// Counts capability queries to distinguish setup from unchanged reloads.
struct VersionedInit {
    /// Number of supported-version queries.
    queries: AtomicUsize,
    /// One-shot observer for the runtime add notification.
    add_notification: Mutex<Option<watch::Receiver<()>>>,
}

#[async_trait]
impl IModuleInit for VersionedInit {
    fn kind(&self) -> ModuleKind {
        KIND
    }

    fn singleton(&self) -> bool {
        false
    }

    fn display_name(&self) -> &str {
        "Version vote test"
    }

    fn supported_versions(&self) -> BTreeMap<ConsensusVersionMajor, ConsensusVersionMinor> {
        if let Some(rx) = self.add_notification.lock().unwrap().take() {
            assert!(!rx.has_changed().unwrap());
        }
        self.queries.fetch_add(1, Ordering::SeqCst);
        BTreeMap::from([(ConsensusVersionMajor::new(1), ConsensusVersionMinor::new(1))])
    }

    async fn init(
        &self,
        _args: ModuleInitArgs,
    ) -> ModuleInitResult<Arc<dyn IModule + Send + Sync>> {
        Ok(Arc::new(VersionedModule))
    }
}

async fn setup() -> (NodeApp, Arc<VersionedInit>, PeerPubkey) {
    let db = Arc::new(Database::new_in_memory().await.unwrap());
    let mut params = super::params();
    params.init_core_module_cons_version = ConsensusVersion::new(0, 1);
    let other = PeerSeckey::from([2; 32]).pubkey();
    params.peers = PeerSet::new([PeerSeckey::from([1; 32]).pubkey(), other]).unwrap();
    let consensus = Arc::new(Consensus::init(&params, db.clone(), None).await.unwrap());
    let init = Arc::new(VersionedInit {
        queries: AtomicUsize::new(0),
        add_notification: Mutex::new(None),
    });
    let mut app = NodeApp::new(
        db,
        Arc::new(super::TestApi { consensus }),
        PeerSeckey::from([1; 32]).pubkey(),
        BTreeMap::from([
            (
                bfte_module_consensus_ctrl::KIND,
                Arc::new(ConsensusCtrlModuleInit) as _,
            ),
            (KIND, init.clone() as _),
        ]),
        SharedModules::new(),
        watch::channel(vec![]).0,
    )
    .await;
    let configs = app.init_consensus_ctrl(params).await.unwrap();
    assert!(app.setup_modules_to(&configs).await.unwrap());
    (app, init, other)
}

async fn proposals(app: &NodeApp) -> Vec<CItemRaw> {
    let modules = app.modules.read().await;
    NodeApp::consensus_ctrl_module_expect_static(&modules)
        .propose_citems_rx()
        .await
        .unwrap()
        .borrow()
        .clone()
}

async fn apply(
    app: &NodeApp,
    configs: &mut Option<BTreeMap<ModuleId, ModuleConfig>>,
    peer: PeerPubkey,
    item: ConsensusCtrlCitem,
) {
    let mut peers = {
        let modules = app.modules.read().await;
        NodeApp::consensus_ctrl_module_expect_static(&modules)
            .get_peer_set()
            .await
    };
    app.process_citem_try(
        (BlockRound::ZERO, crate::tables::BlockCItemIdx::new(0)),
        BlockRound::ZERO,
        bfte_consensus_core::timestamp::Timestamp::ZERO,
        peer,
        &mut peers,
        configs,
        &CItem::PeerCItem(ModuleDyn::new(
            CONSENSUS_CTRL_MODULE_ID,
            item.encode_to_raw(),
        )),
    )
    .await
    .unwrap();
}

async fn reload(app: &NodeApp, configs: &mut Option<BTreeMap<ModuleId, ModuleConfig>>) {
    app.reload_modules_and_configs(configs, &mut None)
        .await
        .unwrap();
}

fn vote(id: ModuleId, minor: u16) -> ConsensusCtrlCitem {
    ConsensusCtrlCitem::VoteModuleVersion {
        module_id: id,
        minor_consensus_version: ConsensusVersionMinor::new(minor),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn runtime_add_queries_versions_before_notifying_collector_and_unblocks_upgrade() {
    tokio::time::timeout(Duration::from_secs(10), async {
        let (app, init, other) = setup().await;
        let mut configs = None;
        reload(&app, &mut configs).await;
        let startup = proposals(&app).await;
        assert_eq!(startup.len(), 1);
        apply(&app, &mut configs, app.peer_pubkey, ConsensusCtrlCitem::decode_from_raw(&startup[0]).unwrap()).await;
        assert!(proposals(&app).await.is_empty());

        let queries = init.queries.load(Ordering::SeqCst);
        reload(&app, &mut None).await;
        assert_eq!(init.queries.load(Ordering::SeqCst), queries);

        for (peer, minor) in [(app.peer_pubkey, 1), (other, 0)] {
            apply(&app, &mut configs, peer, ConsensusCtrlCitem::VoteAddModule {
                module_kind: KIND,
                consensus_version: ConsensusVersion::new(1, minor),
            }).await;
        }

        let weak = app.modules.downgrade();
        let (_finality_tx, finality_rx) = watch::channel(BlockRound::ZERO);
        let (_ack_tx, ack_rx) = watch::channel(BlockRound::ZERO);
        let waiting = weak.wait_fresh_consensus_proposal(finality_rx, ack_rx, None);
        tokio::pin!(waiting);
        assert!(std::future::poll_fn(|cx| std::task::Poll::Ready(waiting.as_mut().poll(cx))).await.is_pending());
        let mut add_notification = weak.get_update_rx();
        add_notification.mark_unchanged();
        *init.add_notification.lock().unwrap() = Some(add_notification.clone());
        reload(&app, &mut configs).await;
        assert!(init.add_notification.lock().unwrap().is_none());
        assert!(add_notification.has_changed().unwrap());
        let items = waiting.await;
        let expected = vote(ID, 1).encode_to_raw();
        assert!(items.iter().any(|item| matches!(item, CItem::PeerCItem(item) if item.module_id() == CONSENSUS_CTRL_MODULE_ID && item.inner().0 == expected.0)));
        assert_eq!(app.modules.read().await.get(&ID).unwrap().config.version, ConsensusVersion::new(1, 0));

        apply(&app, &mut configs, app.peer_pubkey, vote(ID, 1)).await;
        apply(&app, &mut configs, other, vote(ID, 0)).await;
        reload(&app, &mut configs).await;
        assert_eq!(app.modules.read().await.get(&ID).unwrap().config.version, ConsensusVersion::new(1, 0));
        assert!(proposals(&app).await.is_empty());

        // The other peer's upgraded binary advertises 1.1; this app never restarts.
        apply(&app, &mut configs, other, vote(ID, 1)).await;
        reload(&app, &mut configs).await;
        assert_eq!(app.modules.read().await.get(&ID).unwrap().config.version, ConsensusVersion::new(1, 1));
        assert!(proposals(&app).await.is_empty());
        let queries = init.queries.load(Ordering::SeqCst);
        for _ in 0..3 {
            reload(&app, &mut None).await;
            assert!(proposals(&app).await.is_empty());
        }
        assert_eq!(init.queries.load(Ordering::SeqCst), queries);
    }).await.unwrap();
}
