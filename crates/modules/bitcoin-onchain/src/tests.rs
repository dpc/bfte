mod backend;

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::task::{Context, Waker};
use std::time::Duration;

use bfte_consensus_core::block::BlockRound;
use bfte_consensus_core::module::ModuleId;
use bfte_consensus_core::peer::{PeerPubkey, PeerSeckey};
use bfte_consensus_core::peer_set::PeerSet;
use bfte_db::Database;
use bfte_module::effect::{EffectKindExt as _, ModuleCItemEffect};
use bfte_module::module::db::ModuleDatabase;
use bfte_module::module::{IModule, IModuleInit, ModuleInitArgs};
use bfte_module_bitcoin_bitcoind::{IBitcoinBackend, StubBitcoinBackend};
use bfte_module_consensus_ctrl::effects::ConsensusParamsChange;
use bitcoin::hashes::Hash as _;
use tokio::sync::oneshot;
use tokio_stream::StreamExt as _;
use tokio_stream::wrappers::WatchStream;

use crate::citem::BitcoinOnchainCitem;
use crate::{
    BitcoinChainId, BitcoinHeight, BitcoinOnchainModule, BitcoinOnchainModuleInit, BlockHeightHash,
    UserConfig, tables,
};

/// Poll once so a blocked operation is observed without timing assumptions.
fn assert_pending(future: Pin<&mut impl Future>) {
    assert!(
        future
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );
}

/// Check live state, the durable singleton, and construction from that
/// singleton.
async fn assert_config(setup: &TestSetup, expected: &UserConfig) {
    let module = &setup.module;
    assert_eq!(&*module.user_config.read().unwrap(), expected);
    let stored = module
        .db
        .read_with_expect(|dbtx| {
            Ok(dbtx
                .open_table(&tables::user_config::TABLE)?
                .get(&())?
                .map(|entry| entry.value()))
        })
        .await;
    assert_eq!(stored.as_ref(), Some(expected));

    let stub: Arc<dyn IBitcoinBackend + Send + Sync> = Arc::new(StubBitcoinBackend);
    let reloaded = BitcoinOnchainModule::new(
        module.version,
        ModuleDatabase::new(ModuleId::new(1), setup.db.clone()),
        module.peer_pubkey,
        Arc::new(RwLock::new(stub.clone())),
        module.chain_id,
    )
    .await;
    reloaded.blockchain_task.lock().unwrap().take();
    assert_eq!(&*reloaded.user_config.read().unwrap(), expected);
    assert!(!Arc::ptr_eq(&stub, &reloaded.bitcoind.read().unwrap()));
}

#[tokio::test(flavor = "multi_thread")]
async fn local_config_updates_serialize_before_mutation() {
    let setup = TestSetup::new().await;
    let module = &setup.module;
    let backend = module.bitcoind.read().unwrap().clone();
    let (resume, pause) = oneshot::channel();
    *module.config_before_persist.lock().unwrap() = Some(pause);
    let mut first = std::pin::pin!(module.set_ui_value("backend_user", "local-test"));
    assert_pending(first.as_mut());
    assert!(module.config_before_persist.lock().unwrap().is_none());

    let mut second = std::pin::pin!(module.set_ui_value("backend_password", "test-only"));
    assert_pending(second.as_mut());
    assert_eq!(*module.user_config.read().unwrap(), UserConfig::default());
    assert!(Arc::ptr_eq(&backend, &module.bitcoind.read().unwrap()));

    resume.send(()).unwrap();
    first.await.unwrap();
    second.await.unwrap();
    let mut expected = UserConfig::default();
    expected.backend_config.user = Some("local-test".to_string());
    expected.backend_config.password = Some("test-only".to_string());
    assert_config(&setup, &expected).await;
    assert!(!Arc::ptr_eq(&backend, &module.bitcoind.read().unwrap()));
}

#[tokio::test(flavor = "multi_thread")]
async fn local_config_load_waits_for_pending_update() {
    let setup = TestSetup::new().await;
    let module = &setup.module;
    module
        .set_ui_value("refresh_rate_millis", "2000")
        .await
        .unwrap();
    let (resume, pause) = oneshot::channel();
    *module.config_before_persist.lock().unwrap() = Some(pause);
    let mut update = std::pin::pin!(module.set_ui_value("refresh_rate_millis", "3000"));
    assert_pending(update.as_mut());
    assert!(module.config_before_persist.lock().unwrap().is_none());
    let mut load = std::pin::pin!(module.load_config());
    assert_pending(load.as_mut());
    assert_eq!(module.user_config.read().unwrap().refresh_rate_millis, 2000);

    resume.send(()).unwrap();
    update.await.unwrap();
    load.await;
    let expected = UserConfig {
        refresh_rate_millis: 3000,
        ..Default::default()
    };
    assert_config(&setup, &expected).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn local_config_validation_and_refresh_preserve_backend() {
    let setup = TestSetup::new().await;
    let module = &setup.module;
    let backend = module.bitcoind.read().unwrap().clone();
    module
        .set_ui_value("refresh_rate_millis", "2000")
        .await
        .unwrap();
    let expected = UserConfig {
        refresh_rate_millis: 2000,
        ..Default::default()
    };
    for (name, value) in [
        ("backend_type", "unknown"),
        ("backend_hostname", " "),
        ("refresh_rate_millis", "invalid"),
        ("refresh_rate_millis", "999"),
        ("unknown", "value"),
    ] {
        assert!(module.set_ui_value(name, value).await.is_err());
        assert_config(&setup, &expected).await;
    }
    assert!(Arc::ptr_eq(&backend, &module.bitcoind.read().unwrap()));
}

#[tokio::test(flavor = "multi_thread")]
async fn local_config_rejects_unconstructable_backend() {
    let setup = TestSetup::new().await;
    let module = &setup.module;
    module
        .set_ui_value("backend_hostname", "127.0.0.1:18443")
        .await
        .unwrap();
    let backend = module.bitcoind.read().unwrap().clone();
    assert!(
        module
            .set_ui_value("backend_hostname", "localhost:invalid-port")
            .await
            .is_err()
    );
    assert!(Arc::ptr_eq(&backend, &module.bitcoind.read().unwrap()));
    let mut expected = UserConfig::default();
    expected.backend_config.hostname = "127.0.0.1:18443".to_string();
    assert_config(&setup, &expected).await;
}

/// An initialized module with explicit backend observations and membership.
struct TestSetup {
    /// Shared storage for reconstructing the module after configuration
    /// updates.
    db: Arc<Database>,
    /// Real module and its transactional storage.
    module: Arc<BitcoinOnchainModule>,
    /// Stable identities, with index zero representing this node.
    peers: Vec<PeerPubkey>,
    /// Membership supplied to production dispatch.
    peer_set: PeerSet,
}

impl TestSetup {
    async fn new() -> Self {
        let peers: Vec<_> = (0..4).map(|_| PeerSeckey::generate().pubkey()).collect();
        let db = Arc::new(Database::new_in_memory().await.unwrap());
        let init = BitcoinOnchainModuleInit::new(BitcoinChainId::Regtest);
        let module = init
            .init(ModuleInitArgs::new(
                ModuleId::new(1),
                db.clone(),
                init.max_supported_version(),
                BTreeMap::new(),
                peers[0],
            ))
            .await
            .unwrap();
        let module = Arc::downcast::<BitcoinOnchainModule>(module).unwrap();
        module.blockchain_task.lock().unwrap().take();
        Self {
            db,
            module,
            peer_set: PeerSet::new(peers.clone()).unwrap(),
            peers,
        }
    }

    async fn vote(&self, peer: usize, tip: BlockHeightHash) {
        let citem = BitcoinOnchainCitem::VoteBlock {
            height: tip.height,
            block_hash: tip.hash,
        }
        .encode_to_raw();
        self.module
            .db
            .write_with_expect_falliable(|dbtx| {
                self.module.process_citem(
                    dbtx,
                    BlockRound::new(0),
                    self.peers[peer],
                    &self.peer_set,
                    &citem,
                )
            })
            .await
            .unwrap();
    }

    async fn membership(&mut self, members: &[usize]) {
        self.peer_set = PeerSet::new(members.iter().map(|i| self.peers[*i])).unwrap();
        let effect = ModuleCItemEffect::new(
            bfte_module_consensus_ctrl::KIND,
            ConsensusParamsChange {
                peer_set: self.peer_set.clone(),
            }
            .encode(),
        );
        self.module
            .db
            .write_with_expect_falliable(|dbtx| {
                self.module.process_effects(dbtx, &self.peer_set, &[effect])
            })
            .await
            .unwrap();
    }

    async fn observe(&self, tip: BlockHeightHash) -> bool {
        let changed = self.module.record_current_pending_vote(tip).await;
        if changed {
            self.module.refresh_consensus_proposals().await;
        }
        changed
    }

    fn proposals(&self) -> Vec<BlockHeightHash> {
        self.module
            .propose_citems_rx
            .borrow()
            .iter()
            .map(
                |raw| match BitcoinOnchainCitem::decode_from_raw(raw).unwrap() {
                    BitcoinOnchainCitem::VoteBlock { height, block_hash } => {
                        BlockHeightHash::new(height, block_hash)
                    }
                },
            )
            .collect()
    }
}

fn tip(height: u32, hash: u8) -> BlockHeightHash {
    BlockHeightHash::new(
        BitcoinHeight::from(height),
        bitcoin::BlockHash::from_byte_array([hash; 32]).into(),
    )
}

/// A one-shot checkpoint with a bounded wait to turn deadlocks into failures.
struct RefreshPause {
    /// Notification that the refresh reached the checkpoint.
    reached: oneshot::Receiver<()>,
    /// Permission for the refresh to leave the checkpoint.
    resume: mpsc::Sender<()>,
}

impl RefreshPause {
    fn install(slot: &Mutex<Option<Box<dyn FnOnce() + Send>>>) -> Self {
        let (reached, receiver) = oneshot::channel();
        let (resume, paused) = mpsc::channel();
        *slot.lock().unwrap() = Some(Box::new(move || {
            reached.send(()).unwrap();
            paused.recv_timeout(Duration::from_secs(10)).unwrap();
        }));
        Self {
            reached: receiver,
            resume,
        }
    }
}

/// Every competing production publisher changes the paused refresh's result.
#[derive(Clone, Copy)]
enum CompetingPublisher {
    /// An empty snapshot competes with a newly observed backend tip.
    Monitor,
    /// A pending tip is suppressed by this node's committed vote.
    Citem,
    /// A pending tip becomes agreed after membership lowers the threshold.
    Effect,
}

/// Hold the old snapshot, start a competitor, then let it finish before the
/// old collector returns. Never wait for a second writer while holding the
/// first transaction: only the post-transaction checkpoint waits for
/// completion.
async fn competing_proposal_publication(publisher: CompetingPublisher) {
    let mut setup = TestSetup::new().await;
    let candidate = tip(123_456, 1);
    if !matches!(publisher, CompetingPublisher::Monitor) {
        assert!(setup.observe(candidate).await);
    }
    if matches!(publisher, CompetingPublisher::Effect) {
        setup.vote(1, candidate).await;
        setup.vote(2, candidate).await;
    }

    let snapshot = RefreshPause::install(&setup.module.proposals_after_snapshot);
    let transaction = RefreshPause::install(&setup.module.proposals_after_transaction);
    let module = setup.module.clone();
    let collector = tokio::spawn(async move { module.propose_citems_rx().await.unwrap() });
    tokio::time::timeout(Duration::from_secs(10), snapshot.reached)
        .await
        .expect("collector did not reach the snapshot checkpoint")
        .unwrap();

    let module = setup.module.clone();
    let (attempting, attempted) = oneshot::channel();
    let competitor = tokio::spawn(async move {
        attempting.send(()).unwrap();
        match publisher {
            CompetingPublisher::Monitor => setup.module.record_backend_result(Ok(candidate)).await,
            CompetingPublisher::Citem => setup.vote(0, candidate).await,
            CompetingPublisher::Effect => setup.membership(&[1, 2]).await,
        }
        setup
    });
    attempted.await.unwrap();
    snapshot.resume.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(10), transaction.reached)
        .await
        .expect("collector did not reach the transaction checkpoint")
        .unwrap();
    let setup = tokio::time::timeout(Duration::from_secs(10), competitor)
        .await
        .unwrap()
        .unwrap();
    transaction.resume.send(()).unwrap();
    let receiver = collector.await.unwrap();

    let committed = module
        .db
        .read_with_expect(|dbtx| {
            Ok(module
                .refresh_consensus_proposals_dbtx(dbtx)?
                .into_iter()
                .map(|item| item.0)
                .collect::<Vec<_>>())
        })
        .await;
    assert_eq!(
        receiver
            .borrow()
            .iter()
            .map(|item| item.0.clone())
            .collect::<Vec<_>>(),
        committed
    );
    match publisher {
        CompetingPublisher::Monitor => {
            assert_eq!(setup.proposals(), [candidate]);
            let pending = module
                .db
                .read_with_expect(|dbtx| {
                    Ok(dbtx
                        .open_table(&tables::pending_block_proposal::TABLE)?
                        .get(&())?
                        .unwrap()
                        .value())
                })
                .await;
            assert_eq!(pending, candidate);
            let mut stream = WatchStream::new(receiver).filter(|items| !items.is_empty());
            let collected = tokio::time::timeout(Duration::from_secs(10), stream.next())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                collected.into_iter().map(|item| item.0).collect::<Vec<_>>(),
                committed
            );
            assert!(!setup.observe(candidate).await);
            assert_eq!(setup.proposals(), [candidate]);
        }
        CompetingPublisher::Citem | CompetingPublisher::Effect => {
            assert!(committed.is_empty());
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn collector_refresh_cannot_erase_a_new_monitor_proposal() {
    competing_proposal_publication(CompetingPublisher::Monitor).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn collector_refresh_cannot_revive_a_committed_own_vote() {
    competing_proposal_publication(CompetingPublisher::Citem).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn collector_refresh_cannot_revive_a_tip_agreed_by_effects() {
    competing_proposal_publication(CompetingPublisher::Effect).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quorum_replaces_single_tip_without_height_or_ancestry_restrictions() {
    let setup = TestSetup::new().await;
    let mut previous = None;
    for candidate in [
        tip(800_000, 1),
        tip(800_002, 2),
        tip(800_002, 3),
        tip(799_999, 4),
    ] {
        for peer in [0, 1] {
            setup.vote(peer, candidate).await;
            assert_eq!(setup.module.get_consensus_tip().await, previous);
        }
        setup.vote(1, candidate).await;
        assert_eq!(setup.module.get_consensus_tip().await, previous);
        setup.vote(2, candidate).await;
        assert_eq!(setup.module.get_consensus_tip().await, Some(candidate));
        let entries = setup
            .module
            .db
            .read_with_expect(|dbtx| {
                Ok(dbtx
                    .open_table(&tables::consensus_tip::TABLE)?
                    .range(..)?
                    .count())
            })
            .await;
        assert_eq!(entries, 1);
        assert_eq!(setup.module.get_block_votes().await.len(), 3);
        previous = Some(candidate);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unchanged_observations_and_votes_do_not_repeat_proposals() {
    let setup = TestSetup::new().await;
    let candidate = tip(123_456, 1);
    assert!(setup.observe(candidate).await);
    assert_eq!(setup.proposals(), [candidate]);
    assert!(!setup.observe(candidate).await);
    setup.vote(0, candidate).await;
    assert!(setup.proposals().is_empty());
    setup.vote(1, candidate).await;
    setup.vote(2, candidate).await;
    assert!(setup.proposals().is_empty());
    setup.observe(candidate).await;
    assert!(!setup.observe(candidate).await);
    assert!(setup.proposals().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn return_to_agreed_tip_replaces_stale_dissent() {
    let mut setup = TestSetup::new().await;
    let agreed = tip(100, 1);
    let dissent = tip(102, 2);
    for peer in [0, 1, 2] {
        setup.vote(peer, agreed).await;
    }
    setup.vote(0, dissent).await;
    setup.vote(3, dissent).await;
    assert!(setup.observe(agreed).await);
    assert_eq!(setup.proposals(), [agreed]);
    setup.vote(0, setup.proposals()[0]).await;
    assert!(setup.proposals().is_empty());
    assert_eq!(
        setup.module.get_block_votes().await[&setup.peers[0]],
        agreed
    );
    setup.membership(&[0, 3]).await;
    assert_eq!(setup.module.get_consensus_tip().await, Some(agreed));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn returning_backend_cancels_and_corrects_a_stale_vote() {
    let setup = TestSetup::new().await;
    let agreed = tip(100, 1);
    let dissent = tip(102, 2);
    for peer in [1, 2, 3] {
        setup.vote(peer, agreed).await;
    }
    assert!(!setup.observe(agreed).await);
    assert!(setup.observe(dissent).await);
    assert_eq!(setup.proposals(), [dissent]);
    assert!(setup.observe(agreed).await);
    assert!(setup.proposals().is_empty());
    assert!(!setup.observe(agreed).await);

    setup.vote(0, dissent).await;
    assert_eq!(setup.proposals(), [agreed]);
    setup.vote(0, agreed).await;
    assert!(setup.proposals().is_empty());

    setup.vote(0, dissent).await;
    assert_eq!(setup.proposals(), [agreed]);
    assert!(setup.observe(dissent).await);
    assert!(setup.proposals().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn acceptance_preserves_a_different_local_pending_tip() {
    let setup = TestSetup::new().await;
    let pending = tip(103, 3);
    assert!(setup.observe(pending).await);
    for peer in [1, 2, 3] {
        setup.vote(peer, tip(100, 1)).await;
    }
    assert_eq!(setup.module.get_consensus_tip().await, Some(tip(100, 1)));
    assert_eq!(setup.proposals(), [pending]);
    assert!(!setup.observe(pending).await);
    assert_eq!(setup.proposals(), [pending]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn membership_rechecks_all_tip_candidates_and_refreshes_proposals() {
    for candidate in [tip(800_000, 1), tip(102, 2), tip(100, 3), tip(99, 4)] {
        let mut setup = TestSetup::new().await;
        for peer in [1, 2, 3] {
            setup.vote(peer, tip(100, 1)).await;
        }
        setup.vote(1, candidate).await;
        setup.vote(2, candidate).await;
        assert!(setup.observe(candidate).await);
        assert_eq!(setup.proposals(), [candidate]);
        setup.membership(&[0, 1, 2]).await;
        assert_eq!(setup.module.get_consensus_tip().await, Some(tip(100, 1)));
        setup.membership(&[1, 2]).await;
        assert_eq!(setup.module.get_consensus_tip().await, Some(candidate));
        assert!(setup.proposals().is_empty());
        setup.membership(&[0, 1, 2, 3]).await;
        assert_eq!(setup.module.get_consensus_tip().await, Some(candidate));
        assert_eq!(setup.module.get_block_votes().await.len(), 2);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn removing_and_readding_peers_never_revives_their_old_votes() {
    let mut setup = TestSetup::new().await;
    let candidate = tip(500, 1);
    setup.vote(0, candidate).await;
    setup.vote(1, candidate).await;
    setup.membership(&[1, 2, 3]).await;
    assert!(
        !setup
            .module
            .get_block_votes()
            .await
            .contains_key(&setup.peers[0])
    );
    setup.membership(&[0, 1, 2, 3]).await;
    setup.vote(2, candidate).await;
    assert_eq!(setup.module.get_consensus_tip().await, None);
    setup.vote(0, candidate).await;
    assert_eq!(setup.module.get_consensus_tip().await, Some(candidate));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn membership_growth_requires_the_new_threshold_for_replacement() {
    let mut setup = TestSetup::new().await;
    setup.membership(&[0]).await;
    setup.vote(0, tip(100, 1)).await;
    setup.membership(&[0, 1, 2, 3]).await;
    setup.vote(0, tip(99, 2)).await;
    setup.vote(1, tip(99, 2)).await;
    assert_eq!(setup.module.get_consensus_tip().await, Some(tip(100, 1)));
    setup.vote(2, tip(99, 2)).await;
    assert_eq!(setup.module.get_consensus_tip().await, Some(tip(99, 2)));
}
