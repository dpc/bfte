use std::sync::Arc;

use bfte_consensus_core::block::{
    BlockHash, BlockHeader, BlockPayloadHash, BlockPayloadRaw, BlockRound,
};
use bfte_consensus_core::consensus_params::ConsensusParams;
use bfte_consensus_core::msg::WaitVoteResponse;
use bfte_consensus_core::peer::PeerSeckey;
use bfte_consensus_core::signed::Signed;
use bfte_consensus_core::timestamp::Timestamp;
use bfte_db::Database;

use super::ctx::ConsensusReadDbOps as _;
use super::{Consensus, InitError};

#[tokio::test(flavor = "multi_thread")]
async fn fresh_consensus_has_no_block_payloads() {
    let db = Arc::new(Database::new_in_memory().await.unwrap());
    let params = ConsensusParams::new_test_dummy();
    let consensus = Consensus::init(&params, db, None).await.unwrap();

    assert_eq!(
        consensus.get_block_payload(BlockPayloadHash::ZERO).await,
        None
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn past_initialization_pins_must_match_notarized_history() {
    let db = Arc::new(Database::new_in_memory().await.unwrap());
    let params = ConsensusParams::new_test_dummy();
    let consensus = Consensus::init(&params, db.clone(), None).await.unwrap();
    let peer = params.leader_idx(BlockRound::ZERO);
    let key = PeerSeckey::from([1; 32]);
    let skipped = BlockRound::ZERO;
    let notarized = skipped.next_expect();
    let payload = BlockPayloadRaw::empty();
    let header = BlockHeader::builder()
        .consensus_params(&params)
        .round(notarized)
        .timestamp(Timestamp::ZERO)
        .payload(&payload)
        .build();
    consensus
        .process_vote_response(
            peer,
            WaitVoteResponse::Vote {
                block: Signed::new_sign(
                    consensus.federation_id(),
                    BlockHeader::new_dummy(skipped, &params),
                    key,
                ),
            },
        )
        .await
        .unwrap();
    consensus
        .process_vote_response(
            peer,
            WaitVoteResponse::Proposal {
                block: Signed::new_sign(consensus.federation_id(), header, key),
                payload,
            },
        )
        .await
        .unwrap();
    assert_eq!(consensus.get_current_round().await, notarized.next_expect());

    let wrong_hash = BlockHash::from(blake3::hash(b"not the notarized block"));
    for (round, expected_local) in [(skipped, None), (notarized, Some(header.hash()))] {
        assert!(matches!(
            Consensus::init(&params, db.clone(), Some((round, wrong_hash))).await,
            Err(InitError::PastPinMismatch { round: received, requested, notarized })
                if (received, requested, notarized) == (round, wrong_hash, expected_local)
        ));
    }
    let matching = Consensus::init(&params, db.clone(), Some((notarized, header.hash())))
        .await
        .unwrap();
    assert_eq!(matching.get_current_round().await, notarized.next_expect());
    db.read_with_expect(|ctx| {
        assert_eq!(ctx.get_pinned_block(skipped)?, None);
        assert_eq!(ctx.get_pinned_block(notarized)?, Some(header.hash()));
        Ok(())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn conflicting_initialization_pin_preserves_state() {
    let db = Arc::new(Database::new_in_memory().await.unwrap());
    let params = ConsensusParams::new_test_dummy();
    let round = BlockRound::from(100);
    let existing = BlockHash::from(blake3::hash(b"existing"));
    let requested = BlockHash::from(blake3::hash(b"requested"));
    let consensus = Consensus::init(&params, db.clone(), Some((round, existing)))
        .await
        .unwrap();
    let current_round = consensus.get_current_round().await;

    assert!(matches!(
        Consensus::init(&params, db.clone(), Some((round, requested))).await,
        Err(InitError::ConflictingPin {
            round: conflict_round,
            existing: conflict_existing,
            requested: conflict_requested,
        }) if (conflict_round, conflict_existing, conflict_requested)
            == (round, existing, requested)
    ));
    db.read_with_expect(|ctx| {
        assert_eq!(ctx.get_pinned_block(round)?, Some(existing));
        assert_eq!(ctx.get_current_round()?, current_round);
        assert_eq!(
            ctx.get_consensus_params_opt(BlockRound::ZERO)?
                .unwrap()
                .hash(),
            params.hash()
        );
        Ok(())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn compatible_initialization_pins_are_additive() {
    let db = Arc::new(Database::new_in_memory().await.unwrap());
    let params = ConsensusParams::new_test_dummy();
    let round = BlockRound::from(100);
    let hash = BlockHash::from(blake3::hash(b"existing"));
    let later_round = BlockRound::from(200);
    let later_hash = BlockHash::from(blake3::hash(b"later"));

    for pin in [
        Some((round, hash)),
        Some((round, hash)),
        None,
        Some((later_round, later_hash)),
    ] {
        Consensus::init(&params, db.clone(), pin).await.unwrap();
        db.read_with_expect(|ctx| {
            assert_eq!(ctx.get_pinned_block(round)?, Some(hash));
            if pin == Some((later_round, later_hash)) {
                assert_eq!(ctx.get_pinned_block(later_round)?, Some(later_hash));
            }
            Ok(())
        })
        .await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn conflicting_initialization_params_preserve_state_and_pins() {
    let db = Arc::new(Database::new_in_memory().await.unwrap());
    let params = ConsensusParams::new_test_dummy();
    let round = BlockRound::from(100);
    let hash = BlockHash::from(blake3::hash(b"existing"));
    let consensus = Consensus::init(&params, db.clone(), Some((round, hash)))
        .await
        .unwrap();
    let current_round = consensus.get_current_round().await;
    let mut conflicting = params.clone();
    conflicting.timestamp = Timestamp::from(params.timestamp.to_number() + 1);
    let later_round = BlockRound::from(200);

    assert!(matches!(
        Consensus::init(
            &conflicting,
            db.clone(),
            Some((later_round, BlockHash::from(blake3::hash(b"later"))))
        )
        .await,
        Err(InitError::AlreadyInitialized)
    ));
    db.read_with_expect(|ctx| {
        assert_eq!(ctx.get_pinned_block(round)?, Some(hash));
        assert_eq!(ctx.get_pinned_block(later_round)?, None);
        assert_eq!(ctx.get_current_round()?, current_round);
        assert_eq!(
            ctx.get_consensus_params_opt(BlockRound::ZERO)?
                .unwrap()
                .hash(),
            params.hash()
        );
        Ok(())
    })
    .await;
}
