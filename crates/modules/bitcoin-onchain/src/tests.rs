use std::collections::BTreeMap;
use std::sync::Arc;

use bfte_consensus_core::block::BlockRound;
use bfte_consensus_core::module::ModuleId;
use bfte_consensus_core::peer::{PeerPubkey, PeerSeckey};
use bfte_consensus_core::peer_set::PeerSet;
use bfte_db::Database;
use bfte_module::effect::{EffectKindExt as _, ModuleCItemEffect};
use bfte_module::module::{IModule, IModuleInit, ModuleInitArgs};
use bfte_module_consensus_ctrl::effects::ConsensusParamsChange;
use bitcoin::hashes::Hash as _;

use crate::citem::BitcoinOnchainCitem;
use crate::{
    BitcoinChainId, BitcoinHeight, BitcoinOnchainModule, BitcoinOnchainModuleInit, BlockHeightHash,
    tables,
};

/// An initialized module with explicit backend observations and membership.
struct TestSetup {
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
                db,
                init.max_supported_version(),
                BTreeMap::new(),
                peers[0],
            ))
            .await
            .unwrap();
        let module = Arc::downcast::<BitcoinOnchainModule>(module).unwrap();
        module.blockchain_task.lock().unwrap().take();
        Self {
            module,
            peer_set: peers.clone().into(),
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
        self.peer_set = members.iter().map(|i| self.peers[*i]).collect();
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
async fn returning_backend_cancels_unsubmitted_stale_proposal() {
    let setup = TestSetup::new().await;
    let agreed = tip(100, 1);
    for peer in [1, 2, 3] {
        setup.vote(peer, agreed).await;
    }
    assert!(!setup.observe(agreed).await);
    assert!(setup.observe(tip(102, 2)).await);
    assert_eq!(setup.proposals(), [tip(102, 2)]);
    assert!(setup.observe(agreed).await);
    assert!(setup.proposals().is_empty());
    assert!(!setup.observe(agreed).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn acceptance_preserves_a_different_local_pending_tip() {
    let setup = TestSetup::new().await;
    let pending = tip(103, 3);
    assert!(setup.observe(pending).await);
    for peer in [1, 2, 3] {
        setup.vote(peer, tip(100, 1)).await;
    }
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
