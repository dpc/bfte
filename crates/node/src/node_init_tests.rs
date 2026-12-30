use std::sync::Arc;

use bfte_consensus::consensus::{Consensus, OpenError};
use bfte_consensus_core::block::BlockRound;
use bfte_consensus_core::num_peers::MAX_PEERS;
use bfte_consensus_core::peer::{PeerPubkey, PeerSeckey};
use bfte_consensus_core::peer_set::InvalidPeerSet;
use bfte_consensus_core::ver::ConsensusVersion;
use bfte_db::Database;
use bfte_derive_secret::DeriveableSecret;

use crate::Node;
use crate::derive_secret_ext::DeriveSecretExt as _;
use crate::node::NodeInitError;

#[tokio::test(flavor = "multi_thread")]
async fn unusable_extra_peer_leaves_genesis_uninitialized() {
    let secret = DeriveableSecret::generate();
    let db = Arc::new(Database::new_in_memory().await.unwrap());
    let version = ConsensusVersion::new(1, 0);
    for key in [PeerPubkey::from_bytes([2; 32]), PeerPubkey::ZERO] {
        assert!(matches!(
            Node::consensus_init_static(db.clone(), secret, vec![key], version).await,
            Err(NodeInitError::InvalidCommittee {
                source: InvalidPeerSet::InvalidKey { key: rejected, .. }
            }) if rejected == key
        ));
        assert!(matches!(
            Consensus::open(db.clone()).await,
            Err(OpenError::NotInitialized)
        ));
    }
    let valid = PeerSeckey::generate().pubkey();
    let consensus = Node::consensus_init_static(db, secret, vec![valid], version)
        .await
        .unwrap();
    let peers = consensus.get_consensus_params(BlockRound::ZERO).await.peers;
    assert_eq!(peers.len(), 2);
    assert!(peers.contains(&valid));
}

#[tokio::test(flavor = "multi_thread")]
async fn initial_capacity_includes_local_peer_and_extras() {
    let secret = DeriveableSecret::generate();
    let local = secret.get_peer_seckey().unwrap().pubkey();
    let extras: Vec<_> = (0..MAX_PEERS)
        .map(|_| PeerSeckey::generate().pubkey())
        .collect();
    assert!(!extras.contains(&local));
    let db = Arc::new(Database::new_in_memory().await.unwrap());
    assert!(matches!(
        Node::consensus_init_static(
            db.clone(),
            secret,
            extras.clone(),
            ConsensusVersion::new(1, 0)
        )
        .await,
        Err(NodeInitError::InvalidCommittee {
            source: bfte_consensus_core::peer_set::InvalidPeerSet::Capacity { source }
        }) if source.count == MAX_PEERS + 1
    ));
    assert!(matches!(
        Consensus::open(db.clone()).await,
        Err(OpenError::NotInitialized)
    ));
    let consensus = Node::consensus_init_static(
        db,
        secret,
        [extras[..MAX_PEERS - 1].to_vec(), vec![local, extras[0]]].concat(),
        ConsensusVersion::new(1, 0),
    )
    .await
    .unwrap();
    let peers = consensus.get_consensus_params(BlockRound::ZERO).await.peers;
    assert_eq!(peers.len(), MAX_PEERS);
    assert!(peers.contains(&local));
}

#[tokio::test(flavor = "multi_thread")]
async fn unlock_records_the_peer_identity_for_the_ui() {
    let (node, secret) = locked_node(None).await;
    let ui = node.node_ui_api();
    let initial = node.connection_pool().read().await.clone();
    assert!(!ui.has_recorded_peer_pubkey().await.unwrap());
    node.unlock_secret(secret).await.unwrap();
    assert!(ui.has_recorded_peer_pubkey().await.unwrap());
    assert!(Arc::ptr_eq(&initial, &*node.connection_pool().read().await));
}

#[tokio::test(flavor = "multi_thread")]
async fn idle_app_does_not_keep_unlocked_node_alive() {
    use std::time::Duration;

    let app: bfte_node_app_core::RunNodeAppFn = Box::new(|_, _, api, _, _| {
        Box::pin(async move {
            api.ack_and_wait_next_block(BlockRound::ZERO).await;
            panic!("no blocks have finalized")
        })
    });
    let (node, secret) = locked_node(Some(app)).await;
    let mut ack = node.node_app_ack_tx.subscribe();
    node.unlock_secret(secret).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), ack.changed())
        .await
        .unwrap()
        .unwrap();

    let weak = Arc::downgrade(&node);
    drop(node);
    assert!(weak.upgrade().is_none());
}

async fn locked_node(
    app: Option<bfte_node_app_core::RunNodeAppFn>,
) -> (Arc<Node>, DeriveableSecret) {
    use iroh::{Endpoint, RelayMode};

    use crate::connection_pool::ConnectionPool;

    let secret = DeriveableSecret::generate();
    let db = Arc::new(Database::new_in_memory().await.unwrap());
    let consensus =
        Node::consensus_init_static(db.clone(), secret, vec![], ConsensusVersion::new(1, 0))
            .await
            .unwrap();
    Node::init_static(&db).await;
    let endpoint = Endpoint::builder(iroh::endpoint::presets::Minimal)
        .relay_mode(RelayMode::Disabled)
        .bind()
        .await
        .unwrap();
    let pool = ConnectionPool::new(db, endpoint, consensus.federation_id()).await;
    (
        Node::with_connection_pool(consensus, app, true, pool, true),
        secret,
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_driver_releases_finality_workers() {
    let (node, _) = locked_node(None).await;
    // Block all dials. On a locked node the finality worker is the first
    // task to acquire another strong reference beyond the driver itself.
    let pool = node.connection_pool().clone();
    let _guard = pool.write().await;
    let driver = tokio::spawn(node.clone().run_consensus());
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while Arc::strong_count(&node) < 3 {
            tokio::task::yield_now().await;
        }
        let weak = Arc::downgrade(&node);
        drop(node);
        driver.abort();
        assert!(driver.await.unwrap_err().is_cancelled());
        while weak.upgrade().is_some() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}
