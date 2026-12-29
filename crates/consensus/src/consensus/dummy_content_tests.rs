use bfte_consensus_core::bincode::CONSENSUS_BINCODE_CONFIG;
use bfte_consensus_core::block::{
    BlockHeader, BlockPayloadRaw, BlockRound, VerifyWithContentError,
};
use bfte_consensus_core::consensus_params::ConsensusParams;
use bfte_consensus_core::msg::{
    WaitNotarizedBlockRequest, WaitNotarizedBlockResponse, WaitVoteResponse,
};
use bfte_consensus_core::peer::{PeerIdx, PeerSeckey};
use bfte_consensus_core::peer_set::PeerSet;
use bfte_consensus_core::signed::{Notarized, Signable as _, Signed};
use bfte_consensus_core::timestamp::Timestamp;
use bfte_db::Database;

use super::Consensus;
use super::handle_notarized_block::ProcessNotarizedBlockError;
use super::handle_vote::ProcessVoteError;
use crate::tables;

/// Make network-decodable noncanonical dummies without exposing private
/// padding.
fn malformed_dummy(mut header: BlockHeader, field: usize) -> BlockHeader {
    if field == 0 {
        header.timestamp = Timestamp::from(1);
        return header;
    }
    let mut bytes = bincode::encode_to_vec(header, CONSENSUS_BINCODE_CONFIG).unwrap();
    assert_eq!(&bytes[..4], &[0; 4]);
    bytes[field] = 1;
    let (decoded, consumed) = bincode::decode_from_slice(&bytes, CONSENSUS_BINCODE_CONFIG).unwrap();
    assert_eq!(consumed, bytes.len());
    decoded
}

/// Four deterministic members give a three-vote threshold.
async fn setup() -> (Consensus, ConsensusParams, Vec<PeerSeckey>) {
    let mut keys: Vec<_> = (1..=4).map(|byte| PeerSeckey::from([byte; 32])).collect();
    keys.sort_unstable_by_key(|key| key.pubkey());
    let mut params = ConsensusParams::new_test_dummy();
    params.peers = PeerSet::new(keys.iter().map(|key| key.pubkey())).unwrap();
    let consensus = Consensus::init(
        &params,
        Database::new_in_memory().await.unwrap().into(),
        None,
    )
    .await
    .unwrap();
    consensus.set_peer_pubkey(keys[2].pubkey()).await.unwrap();
    (consensus, params, keys)
}

#[tokio::test(flavor = "multi_thread")]
async fn malformed_dummy_votes_do_not_pollute_threshold_or_exports() {
    for field in 0..4 {
        let (consensus, params, keys) = setup().await;
        let round = BlockRound::ZERO;
        let canonical = BlockHeader::new_dummy(round, &params);
        let voter = PeerIdx::from(2);
        for idx in 0..2 {
            consensus
                .process_vote_response(
                    PeerIdx::from(idx),
                    WaitVoteResponse::Vote {
                        block: Signed::new_sign(
                            consensus.federation_id(),
                            canonical,
                            keys[usize::from(idx)],
                        ),
                    },
                )
                .await
                .unwrap();
        }
        let malformed = malformed_dummy(canonical, field);
        assert!(malformed.is_dummy());
        let signed = Signed::new_sign(consensus.federation_id(), malformed, keys[2]);
        signed
            .verify_sig_peer_idx(consensus.federation_id(), voter, &params.peers)
            .unwrap();
        assert!(matches!(
            consensus
                .process_vote_response(voter, WaitVoteResponse::Vote { block: signed })
                .await,
            Err(ProcessVoteError::InvalidContent {
                source: VerifyWithContentError::NoncanonicalDummy
            })
        ));
        assert_eq!(consensus.get_current_round().await, round);
        assert_eq!(consensus.get_peers_with_dummy_votes(round).await.len(), 2);
        assert!(consensus.get_vote(round, &params, voter).await.is_none());
        consensus
            .db
            .read_with_expect(|ctx| {
                assert!(
                    ctx.open_table(&tables::cons_local_dummy::TABLE)?
                        .get(&round)?
                        .is_none()
                );
                assert!(
                    ctx.open_table(&tables::cons_votes_dummy::TABLE)?
                        .get(&(round, voter))?
                        .is_none()
                );
                Ok(())
            })
            .await;
        assert!(
            consensus
                .get_notarized_block_resp(WaitNotarizedBlockRequest {
                    min_notarized_round: round,
                    cur_round: round,
                })
                .await
                .is_none()
        );

        consensus
            .process_vote_response(
                voter,
                WaitVoteResponse::Vote {
                    block: Signed::new_sign(consensus.federation_id(), canonical, keys[2]),
                },
            )
            .await
            .unwrap();
        assert_eq!(consensus.get_current_round().await, round.next_expect());
        for idx in 0..3 {
            let idx = PeerIdx::from(idx);
            let vote = consensus.get_vote(round, &params, idx).await.unwrap();
            assert_eq!(vote.block().inner, canonical);
            vote.block()
                .verify_sig_peer_idx(consensus.federation_id(), idx, &params.peers)
                .unwrap();
        }
        let certificate = consensus
            .get_notarized_block_resp(WaitNotarizedBlockRequest {
                min_notarized_round: round,
                cur_round: round,
            })
            .await
            .unwrap();
        assert_eq!(certificate.block.inner, canonical);
        certificate
            .block
            .verify_sigs(consensus.federation_id(), &params)
            .unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn sufficiently_signed_malformed_dummy_reaches_notarized_content_gate() {
    for field in 0..4 {
        let (consensus, params, keys) = setup().await;
        let round = BlockRound::ZERO;
        let canonical = BlockHeader::new_dummy(round, &params);
        for header in [malformed_dummy(canonical, field), canonical] {
            let block = Notarized::new(
                header,
                (0..3).map(|idx| {
                    (
                        PeerIdx::from(idx),
                        header.sign_with(consensus.federation_id(), keys[usize::from(idx)]),
                    )
                }),
            );
            block
                .verify_sigs(consensus.federation_id(), &params)
                .unwrap();
            let result = consensus
                .process_notarized_block_response(
                    PeerIdx::MIN,
                    WaitNotarizedBlockResponse {
                        block,
                        payload: BlockPayloadRaw::empty(),
                    },
                )
                .await;
            if header != canonical {
                assert!(matches!(
                    result,
                    Err(ProcessNotarizedBlockError::InvalidNotarizedContent {
                        source: VerifyWithContentError::NoncanonicalDummy
                    })
                ));
                assert_eq!(consensus.get_current_round().await, round);
                assert!(consensus.get_peers_with_dummy_votes(round).await.is_empty());
            } else {
                result.unwrap();
                assert_eq!(consensus.get_current_round().await, round.next_expect());
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn invalid_local_peer_index_rejects_vote_without_recording_it() {
    let (consensus, params, keys) = setup().await;
    let round = BlockRound::ZERO;
    let block = Signed::new_sign(
        consensus.federation_id(),
        BlockHeader::new_dummy(round, &params),
        keys[0],
    );
    for idx in [PeerIdx::new(4), PeerIdx::MAX] {
        assert!(matches!(
            consensus
                .process_vote_response(idx, WaitVoteResponse::Vote { block })
                .await,
            Err(ProcessVoteError::InvalidSignature)
        ));
    }
    assert_eq!(consensus.get_peers_with_dummy_votes(round).await.len(), 0);
}
