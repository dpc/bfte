use std::sync::Arc;

use bfte_consensus_core::Signature;
use bfte_consensus_core::bincode::RPC_BINCODE_CONFIG;
use bfte_consensus_core::block::{BlockHeader, BlockPayloadRaw, BlockRound};
use bfte_consensus_core::consensus_params::ConsensusParams;
use bfte_consensus_core::federation_id::FederationId;
use bfte_consensus_core::msg::{
    FinalityVoteUpdate, WaitFinalityVoteResponse, WaitNotarizedBlockResponse, WaitVoteResponse,
};
use bfte_consensus_core::peer::{PeerIdx, PeerSeckey};
use bfte_consensus_core::peer_set::PeerSet;
use bfte_consensus_core::signed::{Notarized, Signable, Signed};
use bfte_consensus_core::timestamp::Timestamp;
use bfte_db::Database;
use ed25519_dalek::Signer as _;

use super::handle_finality_vote::ProcessFinalityError;
use super::{Consensus, InitError, OpenError, ProcessNotarizedBlockError, ProcessVoteError};
use crate::tables;
use crate::vote_set::VoteSet;

fn committee() -> (ConsensusParams, [PeerSeckey; 4]) {
    let mut keys = [1, 2, 3, 4].map(|n| PeerSeckey::from([n; 32]));
    keys.sort_unstable_by_key(|key| key.pubkey());
    let mut params = ConsensusParams::new_test_dummy();
    params.peers = PeerSet::new(keys.map(|key| key.pubkey())).unwrap();
    (params, keys)
}

async fn init(params: &ConsensusParams) -> Consensus {
    Consensus::init(
        params,
        Database::new_in_memory().await.unwrap().into(),
        None,
    )
    .await
    .unwrap()
}

fn wire<T: bincode::Encode + bincode::Decode<()>>(message: T) -> T {
    let bytes = bincode::encode_to_vec(message, RPC_BINCODE_CONFIG).unwrap();
    let (decoded, len) = bincode::decode_from_slice(&bytes, RPC_BINCODE_CONFIG).unwrap();
    assert_eq!(len, bytes.len());
    decoded
}

fn header(params: &ConsensusParams) -> BlockHeader {
    BlockHeader::builder()
        .round(BlockRound::ZERO)
        .timestamp(Timestamp::ZERO)
        .consensus_params(params)
        .payload(&BlockPayloadRaw::empty())
        .build()
}

fn certify<T: Signable<Context = FederationId> + Copy>(
    value: T,
    id: FederationId,
    keys: &[PeerSeckey; 4],
) -> Notarized<T> {
    Notarized::new(
        value,
        (0..3_u8).map(|i| (PeerIdx::from(i), value.sign_with(id, keys[usize::from(i)]))),
    )
}

/// Independently construct legacy and wrong-kind signatures over identical
/// message bytes.
fn signature(key: PeerSeckey, tag: &[u8; 4], domain: &[u8], hash: blake3::Hash) -> Signature {
    let digest = blake3::Hasher::new()
        .update(b"bfte")
        .update(tag)
        .update(domain)
        .update(hash.as_bytes())
        .finalize();
    ed25519_dalek::SigningKey::from(key)
        .sign(digest.as_bytes())
        .into()
}

fn check_domains<T: Signable<Context = FederationId> + Copy>(
    value: T,
    params: &ConsensusParams,
    keys: &[PeerSeckey; 4],
    expected: &[u8; 4],
    legacy: &[u8; 4],
    wrong: &[u8; 4],
) {
    let id = FederationId::from(params.hash());
    let mut other = params.clone();
    other.timestamp = Timestamp::from(1);
    let foreign = FederationId::from(other.hash());
    let local = certify(value, id, keys);
    local.verify_sigs(id, params).unwrap();
    let bytes = params.hash().to_bytes();
    assert_eq!(
        local.sigs[&PeerIdx::MIN],
        signature(keys[0], expected, &bytes, value.hash())
    );
    for invalid in [
        certify(value, foreign, keys),
        Notarized::new(
            value,
            (0..3_u8).map(|i| {
                (
                    PeerIdx::from(i),
                    signature(keys[usize::from(i)], legacy, &[], value.hash()),
                )
            }),
        ),
        Notarized::new(
            value,
            (0..3_u8).map(|i| {
                (
                    PeerIdx::from(i),
                    signature(keys[usize::from(i)], wrong, &bytes, value.hash()),
                )
            }),
        ),
    ] {
        let bad = invalid.sigs[&PeerIdx::MIN];
        assert!(value.verify_signature(id, keys[0].pubkey(), bad).is_err());
        assert!(invalid.verify_sigs(id, params).is_err());
        let mut mixed = local.clone();
        mixed.sigs.insert(PeerIdx::MIN, bad);
        assert!(mixed.verify_sigs(id, params).is_err());
    }
}

#[test]
fn signature_domains_are_disjoint_even_with_identical_messages_and_committee() {
    let (params, keys) = committee();
    for block in [
        header(&params),
        BlockHeader::new_dummy(BlockRound::ZERO, &params),
    ] {
        check_domains(block, &params, &keys, b"blk2", b"blhd", b"fin2");
    }
    check_domains(
        FinalityVoteUpdate(BlockRound::ZERO),
        &params,
        &keys,
        b"fin2",
        b"fin1",
        b"blk2",
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn only_local_proposals_votes_and_certified_history_are_accepted() {
    let (params, keys) = committee();
    let block = header(&params);
    let leader = params.leader_idx(block.round);
    let non_leader = params
        .num_peers()
        .peer_idx_iter()
        .find(|&peer| peer != leader)
        .unwrap();
    let clone_id = init(&params).await.federation_id();
    let mut other = params.clone();
    other.timestamp = Timestamp::from(1);
    let foreign = init(&other).await.federation_id();
    assert_ne!(foreign, clone_id);

    for (value, proposal) in [
        (block, true),
        (block, false),
        (BlockHeader::new_dummy(block.round, &params), false),
    ] {
        let node = init(&params).await;
        let voter = if proposal { leader } else { non_leader };
        let key = keys[voter.as_usize()];
        let response = |id| {
            let block = Signed::new_sign(id, value, key);
            wire(if proposal {
                WaitVoteResponse::Proposal {
                    block,
                    payload: BlockPayloadRaw::empty(),
                }
            } else {
                WaitVoteResponse::Vote { block }
            })
        };
        assert!(matches!(
            node.process_vote_response(voter, response(foreign)).await,
            Err(ProcessVoteError::InvalidSignature)
        ));
        assert!(node.get_proposal(block.round).await.is_none());
        assert!(node.get_vote(block.round, &params, voter).await.is_none());
        assert_eq!(
            node.get_peers_with_proposal_votes(block.round).await,
            VoteSet::ZERO
        );
        assert_eq!(
            node.get_peers_with_dummy_votes(block.round).await,
            VoteSet::ZERO
        );

        let assert_local_vote = || async {
            assert_eq!(
                node.get_proposal(block.round).await,
                proposal.then_some(value)
            );
            let saved = node.get_vote(block.round, &params, voter).await.unwrap();
            match &saved {
                WaitVoteResponse::Proposal { payload, .. } if proposal => {
                    assert_eq!(*payload, BlockPayloadRaw::empty());
                }
                WaitVoteResponse::Vote { .. } if !proposal => {}
                other => panic!("unexpected stored vote: {other:?}"),
            }
            let signed = saved.block();
            assert_eq!(signed.inner, value);
            assert_eq!(signed.sig, value.sign_with(clone_id, key));
        };
        node.process_vote_response(voter, response(clone_id))
            .await
            .unwrap();
        assert_local_vote().await;
        assert!(matches!(
            node.process_vote_response(voter, response(foreign)).await,
            Err(ProcessVoteError::InvalidSignature)
        ));
        assert_local_vote().await;
    }

    let node = init(&params).await;
    let history = |id| {
        wire(WaitNotarizedBlockResponse {
            block: certify(block, id, &keys),
            payload: BlockPayloadRaw::empty(),
        })
    };
    assert!(matches!(
        node.verify_history_block(&history(foreign)).await,
        Err(ProcessNotarizedBlockError::InvalidSignatures { .. })
    ));
    assert!(matches!(
        node.process_notarized_block_response(leader, history(foreign))
            .await,
        Err(ProcessNotarizedBlockError::InvalidSignatures { .. })
    ));
    assert_eq!(node.get_current_round().await, block.round);
    node.verify_history_block(&history(clone_id)).await.unwrap();
    node.process_notarized_block_response(leader, history(clone_id))
        .await
        .unwrap();
    assert_eq!(node.get_current_round().await, block.round.next_expect());
}

#[tokio::test(flavor = "multi_thread")]
async fn foreign_finality_rolls_back_the_entire_batch() {
    let (params, keys) = committee();
    let node = init(&params).await;
    let id = node.federation_id();
    let block = header(&params);
    node.process_notarized_block_response(
        PeerIdx::MIN,
        wire(WaitNotarizedBlockResponse {
            block: certify(block, id, &keys),
            payload: BlockPayloadRaw::empty(),
        }),
    )
    .await
    .unwrap();
    let mut other = params.clone();
    other.timestamp = Timestamp::from(1);
    let foreign = init(&other).await.federation_id();
    let peer = keys[0].pubkey();
    let vote = FinalityVoteUpdate(block.round);
    let update = |domain| Signed::new_sign(domain, vote, keys[0]);
    let proof = |domain| certify(vote, domain, &keys);
    for (updates, certificates) in [
        (vec![update(foreign)], vec![]),
        (vec![], vec![proof(foreign)]),
        (
            vec![update(id)],
            vec![
                proof(id),
                certify(FinalityVoteUpdate(1.into()), foreign, &keys),
            ],
        ),
    ] {
        assert!(matches!(
            node.process_finality_vote_update_response(
                peer,
                wire(WaitFinalityVoteResponse {
                    updates,
                    certificates
                })
            )
            .await,
            Err(ProcessFinalityError::InvalidEvidence)
        ));
        assert_eq!(node.get_finality_vote(peer).await, None);
        assert_eq!(node.get_finality_certificate_cursor(peer).await, None);
        assert_eq!(node.get_finality_consensus().await, None);
        node.db()
            .read_with_expect(|ctx| {
                assert!(
                    ctx.open_table(&tables::cons_finality_votes::TABLE)?
                        .get(&(block.round, peer))?
                        .is_none()
                );
                assert!(
                    ctx.open_table(&tables::cons_finality_certificates::TABLE)?
                        .get(&block.round)?
                        .is_none()
                );
                Ok(())
            })
            .await;
    }
    node.process_finality_vote_update_response(
        peer,
        wire(WaitFinalityVoteResponse {
            updates: vec![update(id)],
            certificates: vec![proof(id)],
        }),
    )
    .await
    .unwrap();
    assert_eq!(
        node.get_finality_consensus().await,
        Some(block.round.next_expect())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn version_one_evidence_cannot_be_opened_or_reinitialized() {
    let params = ConsensusParams::new_test_dummy();
    let db = Arc::new(Database::new_in_memory().await.unwrap());
    Consensus::init(&params, db.clone(), None).await.unwrap();
    db.write_with_expect(|ctx| {
        ctx.open_table(&tables::cons_db_version::TABLE)?
            .insert(&(), &1)?;
        Ok(())
    })
    .await;
    assert!(matches!(
        Consensus::open(db.clone()).await,
        Err(OpenError::UnsupportedOpenDatabase)
    ));
    assert!(matches!(
        Consensus::init(&params, db, None).await,
        Err(InitError::UnsupportedInitDatabase)
    ));
}
