use std::sync::Arc;

use bfte_consensus_core::block::BlockRound;
use bfte_consensus_core::consensus_params::{ConsensusParams, ConsensusParamsDecodeError};
use bfte_consensus_core::num_peers::MAX_PEERS;
use bfte_consensus_core::peer::PeerSeckey;
use bfte_consensus_core::timestamp::Timestamp;
use bfte_db::Database;

use super::{Consensus, InitError, OpenError};

fn params(count: usize) -> ConsensusParams {
    let mut params = ConsensusParams::new_test_dummy();
    params.peers = (0..count)
        .map(|idx| {
            let mut bytes = [0; 32];
            bytes[..8].copy_from_slice(&(idx as u64).to_le_bytes());
            PeerSeckey::from(bytes).pubkey()
        })
        .collect();
    params
}

#[test]
fn decoded_membership_capacity() {
    let accepted = params(MAX_PEERS);
    assert_eq!(
        ConsensusParams::from_raw(&accepted.to_raw()).unwrap(),
        accepted
    );
    assert_eq!(accepted.num_peers().total(), MAX_PEERS);
    assert_eq!(accepted.iter_peers().count(), MAX_PEERS);
    for (idx, peer) in accepted.iter_peers() {
        assert_eq!(accepted.find_peer_idx(peer), Some(idx));
    }
    assert!(matches!(
        ConsensusParams::from_raw(&params(MAX_PEERS + 1).to_raw()),
        Err(ConsensusParamsDecodeError::InvalidMembership { source })
            if source.count == MAX_PEERS + 1
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn initialization_checks_membership_before_persistence() {
    let db = Arc::new(Database::new_in_memory().await.unwrap());
    assert!(matches!(
        Consensus::init(&params(MAX_PEERS + 1), db.clone(), None).await,
        Err(InitError::InvalidMembership { source }) if source.count == MAX_PEERS + 1
    ));
    assert!(matches!(
        Consensus::open(db.clone()).await,
        Err(OpenError::NotInitialized)
    ));
    let accepted = params(MAX_PEERS);
    let consensus = Consensus::init(&accepted, db, None).await.unwrap();
    assert_eq!(
        consensus.get_consensus_params(BlockRound::ZERO).await,
        accepted
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn scheduling_rejects_oversized_membership_as_a_logical_error() {
    let db = Arc::new(Database::new_in_memory().await.unwrap());
    let initial = params(MAX_PEERS - 1);
    let consensus = Consensus::init(&initial, db.clone(), None).await.unwrap();
    db.write_with_expect_falliable(|ctx| {
        consensus.consensus_params_change_tx(
            ctx,
            BlockRound::ZERO,
            Timestamp::ZERO,
            params(MAX_PEERS).peers,
        )
    })
    .await
    .unwrap();
    let scheduled = consensus.get_consensus_params(BlockRound::MAX).await;
    assert_eq!(scheduled.peers.len(), MAX_PEERS);
    assert_eq!(
        scheduled.apply_round,
        BlockRound::from(initial.consensus_params_schedulign_delay())
    );
    let rejected = db
        .write_with_expect_falliable(|ctx| {
            consensus.consensus_params_change_tx(
                ctx,
                BlockRound::from(1),
                Timestamp::ZERO,
                params(MAX_PEERS + 1).peers,
            )
        })
        .await
        .unwrap_err();
    assert_eq!(rejected.count, MAX_PEERS + 1);
    assert_eq!(
        consensus.get_consensus_params(BlockRound::MAX).await,
        scheduled
    );
    assert_eq!(
        consensus.get_consensus_params(BlockRound::ZERO).await,
        initial
    );
}
