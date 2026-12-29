use std::sync::Arc;

use bfte_consensus::consensus::{Consensus, OpenError};
use bfte_consensus_core::block::BlockRound;
use bfte_consensus_core::num_peers::MAX_PEERS;
use bfte_consensus_core::peer::PeerSeckey;
use bfte_consensus_core::ver::ConsensusVersion;
use bfte_db::Database;
use bfte_derive_secret::DeriveableSecret;

use crate::Node;
use crate::derive_secret_ext::DeriveSecretExt as _;
use crate::node::NodeInitError;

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
