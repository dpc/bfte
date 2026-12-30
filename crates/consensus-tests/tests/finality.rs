use std::sync::atomic::{AtomicUsize, Ordering};

use bfte_consensus::consensus::{Consensus, ProcessVoteError};
use bfte_consensus_core::bincode::{RPC_MESSAGE_BYTES_LIMIT, rpc_encoded_len};
use bfte_consensus_core::block::{BlockHeader, BlockPayloadRaw, BlockRound};
use bfte_consensus_core::consensus_params::ConsensusParams;
use bfte_consensus_core::federation_id::FederationId;
use bfte_consensus_core::msg::{
    FINALITY_BATCH_LIMIT, FinalityVoteUpdate, HISTORY_BLOCK_LIMIT, HistoryBlockRequest,
    WaitFinalityVoteRequest, WaitFinalityVoteResponse, WaitNotarizedBlockRequest,
    WaitNotarizedBlockResponse, WaitVoteResponse,
};
use bfte_consensus_core::num_peers::MAX_PEERS;
use bfte_consensus_core::peer::{PeerIdx, PeerSeckey};
use bfte_consensus_core::peer_set::PeerSet;
use bfte_consensus_core::proposal::PROPOSAL_PAYLOAD_BYTES_LIMIT;
use bfte_consensus_core::signed::{Notarized, Signable as _, Signed};
use bfte_consensus_core::timestamp::Timestamp;
use bfte_consensus_core::ver::ConsensusVersion;
use bfte_db::Database;
use bfte_util_error::BoxedErrorResult;

/// Independent nodes use the same ordered committee.
struct Fixture {
    /// Round-zero authenticated parameters.
    params: ConsensusParams,
    /// Secrets indexed by committee position.
    keys: Vec<PeerSeckey>,
}

impl Fixture {
    fn new(count: usize) -> Self {
        let mut keys: Vec<_> = (0..count).map(|_| PeerSeckey::generate()).collect();
        keys.sort_by_key(|key| key.pubkey());
        Self {
            params: ConsensusParams {
                prev_mid_block: None,
                peers: PeerSet::new(keys.iter().map(|key| key.pubkey())).unwrap(),
                consensus_params_format_version: ConsensusParams::FORMAT_VERSION,
                init_core_module_cons_version: ConsensusVersion::new(1, 0),
                timestamp: Timestamp::ZERO,
                schedule_round: BlockRound::ZERO,
                apply_round: BlockRound::ZERO,
            },
            keys,
        }
    }

    async fn node(&self, own: Option<usize>) -> BoxedErrorResult<Consensus> {
        let node =
            Consensus::init(&self.params, Database::new_in_memory().await?.into(), None).await?;
        if let Some(own) = own {
            node.set_peer_pubkey(self.keys[own].pubkey()).await?;
        }
        Ok(node)
    }

    fn federation_id(&self) -> FederationId {
        self.params.hash().into()
    }

    fn certificate(&self, round: BlockRound) -> Notarized<FinalityVoteUpdate> {
        let vote = FinalityVoteUpdate(round);
        Notarized::new(
            vote,
            self.keys
                .iter()
                .enumerate()
                .take(self.params.num_peers().threshold())
                .map(|(idx, key)| {
                    (
                        PeerIdx::new(u8::try_from(idx).unwrap()),
                        vote.sign_with(self.federation_id(), *key),
                    )
                }),
        )
    }
}

fn request(
    after: Option<BlockRound>,
    certificates_after: Option<BlockRound>,
    before: u64,
) -> WaitFinalityVoteRequest {
    WaitFinalityVoteRequest {
        after,
        certificates_after,
        before: before.into(),
    }
}

fn vote(node: &Consensus, round: u64, key: PeerSeckey) -> WaitFinalityVoteResponse {
    WaitFinalityVoteResponse {
        updates: vec![Signed::new_sign(
            node.federation_id(),
            FinalityVoteUpdate(round.into()),
            key,
        )],
        certificates: Vec::new(),
    }
}

fn proof(certificate: Notarized<FinalityVoteUpdate>) -> WaitFinalityVoteResponse {
    WaitFinalityVoteResponse {
        updates: Vec::new(),
        certificates: vec![certificate],
    }
}

async fn sign(node: &Consensus, key: PeerSeckey) -> BoxedErrorResult<()> {
    node.sign_finality_votes(|vote| Signed::new_sign(node.federation_id(), vote, key))
        .await?;
    Ok(())
}

async fn apply(node: &Consensus, frontier: BlockRound) {
    node.db()
        .write_with_expect(|ctx| node.application_processed_tx(ctx, frontier))
        .await;
}

async fn notarize(node: &Consensus, keys: &[PeerSeckey]) -> BoxedErrorResult<BlockHeader> {
    let (round, params) = node.get_current_round_and_params().await;
    let payload = BlockPayloadRaw::empty();
    let previous = node.get_prev_notarized_block(round).await;
    let builder = BlockHeader::builder()
        .consensus_params(&params)
        .round(round)
        .payload(&payload)
        .timestamp(Timestamp::ZERO);
    let block = builder.maybe_prev(previous).build();
    let certificate = Notarized::new(
        block,
        keys.iter()
            .enumerate()
            .take(params.num_peers().threshold())
            .map(|(idx, key)| {
                (
                    PeerIdx::new(u8::try_from(idx).unwrap()),
                    block.sign_with(node.federation_id(), *key),
                )
            }),
    );
    node.process_notarized_block_response(
        PeerIdx::MIN,
        WaitNotarizedBlockResponse {
            block: certificate,
            payload,
        },
    )
    .await?;
    Ok(block)
}

#[tokio::test(flavor = "multi_thread")]
async fn round_timings_survive_retry_and_history_replay() -> BoxedErrorResult<()> {
    let f = Fixture::new(1);
    let round = BlockRound::ZERO;
    let header = |timestamp| {
        BlockHeader::builder()
            .consensus_params(&f.params)
            .round(round)
            .payload(&BlockPayloadRaw::empty())
            .timestamp(timestamp)
            .build()
    };
    let first = header(Timestamp::ZERO);
    let node = Consensus::init(
        &f.params,
        Database::new_in_memory().await?.into(),
        Some((round, first.hash())),
    )
    .await?;
    let proposal = |block| WaitVoteResponse::Proposal {
        block: Signed::new_sign(f.federation_id(), block, f.keys[0]),
        payload: BlockPayloadRaw::empty(),
    };
    assert!(matches!(
        node.process_vote_response(PeerIdx::MIN, proposal(header(1.into())))
            .await,
        Err(ProcessVoteError::RoundInvariant { .. })
    ));
    assert!(node.get_round_timestamps(round).is_none());
    node.process_vote_response(PeerIdx::MIN, proposal(first))
        .await?;
    let before = node.get_round_timestamps(round).unwrap();
    assert!(before.proposed.is_some() && before.notarized.is_some());
    assert!(before.finalized.is_none());

    let second = f.child(1, first);
    node.install_tentative_history(vec![f.certified_block(first), f.certified_block(second)])
        .await?;
    let third = notarize(&node, &f.keys).await?;
    let mut proofs = proof(f.certificate(second.round));
    proofs.certificates.push(f.certificate(third.round));
    node.process_finality_vote_update_response(f.keys[0].pubkey(), proofs)
        .await?;
    let after = node.get_round_timestamps(round).unwrap();
    assert_eq!(after.proposed, before.proposed);
    assert_eq!(after.notarized, before.notarized);
    assert!(after.finalized.is_some());
    for block in [second, third] {
        assert_eq!(
            node.get_round_timestamps(block.round).unwrap().finalized,
            after.finalized
        );
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn finalized_block_lookup_does_not_cross_dummy_rounds() -> BoxedErrorResult<()> {
    let fixture = Fixture::new(1);
    let node = fixture.node(None).await?;
    let first = notarize(&node, &fixture.keys).await?;
    let skipped = first.round.next_expect();
    let dummy = BlockHeader::new_dummy(skipped, &fixture.params);
    node.process_notarized_block_response(PeerIdx::MIN, fixture.certified_block(dummy))
        .await?;
    let last = notarize(&node, &fixture.keys).await?;
    assert_eq!(first.round, BlockRound::ZERO);
    assert_eq!(last.round, skipped.next_expect());
    node.process_finality_vote_update_response(
        fixture.keys[0].pubkey(),
        proof(fixture.certificate(last.round)),
    )
    .await?;
    assert_eq!(
        node.get_finality_consensus().await,
        Some(last.round.next_expect())
    );

    for block in [first, last] {
        assert_eq!(
            node.get_finalized_block(block.round).await.unwrap().inner,
            block
        );
    }
    assert!(node.get_finalized_block(skipped).await.is_none());
    assert!(node.get_round_timestamps(skipped).is_none());
    Ok(())
}

/// A proposal must leave room for certification and the history response tag.
/// This is a pre-vote rule, not a reason to discard existing certificates.
#[tokio::test(flavor = "multi_thread")]
async fn proposal_admission_reserves_history_frame() -> BoxedErrorResult<()> {
    let limit = PROPOSAL_PAYLOAD_BYTES_LIMIT;
    for (peers, signatures, bytes) in [
        (MAX_PEERS, MAX_PEERS, limit - 1),
        (MAX_PEERS, MAX_PEERS, limit),
        (MAX_PEERS, MAX_PEERS, limit + 1),
        (4, 3, 999_800),
    ] {
        let f = Fixture::new(peers);
        let node = f.node(None).await?;
        let round = BlockRound::ZERO;
        let leader = f.params.leader_idx(round);
        let payload = BlockPayloadRaw::from(vec![0xff; bytes]);
        let header = BlockHeader::builder()
            .consensus_params(&f.params)
            .round(round)
            .payload(&payload)
            .timestamp(Timestamp::ZERO)
            .build();
        let proposal = WaitVoteResponse::Proposal {
            block: Signed::new_sign(node.federation_id(), header, f.keys[leader.as_usize()]),
            payload: payload.clone(),
        };
        assert!(rpc_encoded_len(&proposal) <= RPC_MESSAGE_BYTES_LIMIT);
        let result = node.process_vote_response(leader, proposal).await;
        if bytes <= limit {
            result?;
            assert_eq!(node.get_proposal(round).await, Some(header));
        } else {
            assert!(matches!(
                result,
                Err(ProcessVoteError::ProposalTooLarge { .. })
            ));
            assert!(node.get_proposal(round).await.is_none());
            assert!(node.get_peers_with_proposal_votes(round).await.is_empty());
        }

        let certified = WaitNotarizedBlockResponse {
            block: Notarized::new(
                header,
                f.params
                    .num_peers()
                    .peer_idx_iter()
                    .take(signatures)
                    .map(|idx| {
                        (
                            idx,
                            header.sign_with(node.federation_id(), f.keys[idx.as_usize()]),
                        )
                    }),
            ),
            payload,
        };
        node.process_notarized_block_response(leader, certified)
            .await?;
        let history = node
            .get_history_block(HistoryBlockRequest::Hash(header.hash()))
            .await;
        let notarized_bytes = rpc_encoded_len(history.as_ref().unwrap());
        let history_bytes = rpc_encoded_len(&history);
        assert_eq!(history_bytes, notarized_bytes + 1);
        if peers == MAX_PEERS {
            assert_eq!(history_bytes, RPC_MESSAGE_BYTES_LIMIT - limit + bytes);
        } else {
            assert!(RPC_MESSAGE_BYTES_LIMIT < notarized_bytes);
        }
        assert_eq!(history_bytes <= RPC_MESSAGE_BYTES_LIMIT, bytes <= limit);
    }
    Ok(())
}

/// Missing, corrupt and over-budget suffixes leave canonical history untouched;
/// the full authenticated horizon still installs in one transaction.
#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn bounded_atomic_history_recovery() -> BoxedErrorResult<()> {
    let fixture = Fixture::new(1);
    let server = fixture.node(None).await?;
    let client = fixture.node(None).await?;
    let mut history = Vec::new();
    for _ in 0..HISTORY_BLOCK_LIMIT {
        let block = notarize(&server, &fixture.keys).await?;
        history.push(
            server
                .get_history_block(HistoryBlockRequest::Hash(block.hash()))
                .await
                .unwrap(),
        );
    }
    let target = history.last().unwrap().block.round;
    assert!(
        client
            .install_finality_history(history.clone())
            .await
            .is_err()
    );
    client
        .process_finality_vote_update_response(
            fixture.keys[0].pubkey(),
            proof(fixture.certificate(target)),
        )
        .await?;
    let mut oversized = history.clone();
    oversized.push(history.last().unwrap().clone());
    let mut corrupt = history.clone();
    corrupt[HISTORY_BLOCK_LIMIT / 2].block.sigs.clear();
    let mut bad_payload = history.clone();
    bad_payload[0].payload = BlockPayloadRaw::encode_citems(&[]);
    let mut reversed = history.clone();
    reversed.reverse();
    for invalid in [
        oversized,
        Vec::new(),
        history[1..].to_vec(),
        corrupt,
        bad_payload,
        reversed,
    ] {
        assert!(
            client
                .install_finality_history(invalid.clone())
                .await
                .is_err()
        );
        assert!(client.install_tentative_history(invalid).await.is_err());
        assert!(client.get_all_round_timestamps().is_empty());
    }
    assert!(
        client
            .get_prev_notarized_block(BlockRound::MAX)
            .await
            .is_none()
    );
    assert!(
        client
            .get_next_finalized_block(BlockRound::ZERO)
            .await
            .is_none()
    );
    assert_eq!(client.get_current_round().await, BlockRound::ZERO);
    assert_eq!(client.pending_finality_history_target().await, Some(target));
    client.install_finality_history(history.clone()).await?;
    assert_eq!(
        client.get_finality_consensus().await,
        Some(target.next_expect())
    );
    for expected in &history {
        let actual = client
            .get_next_finalized_block(expected.block.round)
            .await
            .unwrap();
        assert_eq!(actual.block.inner, expected.block.inner);
    }
    assert!(
        client
            .get_next_finalized_block(target.next_expect())
            .await
            .is_none()
    );
    // A duplicate stage fetched before activation is harmless.
    client.install_finality_history(history).await?;
    let future = BlockHeader::builder()
        .consensus_params(&fixture.params)
        .round(target.next_expect())
        .payload(&BlockPayloadRaw::empty())
        .timestamp(Timestamp::ZERO)
        .build();
    let future = WaitNotarizedBlockResponse {
        block: Notarized::new(
            future,
            [(
                PeerIdx::MIN,
                future.sign_with(fixture.federation_id(), fixture.keys[0]),
            )],
        ),
        payload: BlockPayloadRaw::empty(),
    };
    assert!(client.verify_history_block(&future).await.is_err());
    Ok(())
}

/// A stale or malicious suffix cannot cross an activated anchor, even when its
/// injected signatures pass cryptographic verification.
#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn recovery_rechecks_activated_anchor_and_pins() -> BoxedErrorResult<()> {
    let fixture = Fixture::new(1);
    let server = fixture.node(None).await?;
    let first = notarize(&server, &fixture.keys).await?;
    let second = notarize(&server, &fixture.keys).await?;
    let client = Consensus::init(
        &fixture.params,
        Database::new_in_memory().await?.into(),
        Some((BlockRound::ZERO, first.hash())),
    )
    .await?;
    let detached = BlockHeader::builder()
        .consensus_params(&fixture.params)
        .round(second.round)
        .payload(&BlockPayloadRaw::empty())
        .timestamp(Timestamp::ZERO)
        .build();
    let detached = WaitNotarizedBlockResponse {
        block: Notarized::new(
            detached,
            [(
                PeerIdx::MIN,
                detached.sign_with(fixture.federation_id(), fixture.keys[0]),
            )],
        ),
        payload: BlockPayloadRaw::empty(),
    };
    client
        .process_finality_vote_update_response(
            fixture.keys[0].pubkey(),
            proof(fixture.certificate(second.round)),
        )
        .await?;
    assert!(
        client
            .install_finality_history(vec![detached.clone()])
            .await
            .is_err()
    );
    assert!(
        client
            .get_prev_notarized_block(BlockRound::MAX)
            .await
            .is_none()
    );
    client
        .process_notarized_block_response(
            PeerIdx::MIN,
            server
                .get_history_block(HistoryBlockRequest::Hash(first.hash()))
                .await
                .unwrap(),
        )
        .await?;
    client
        .process_finality_vote_update_response(
            fixture.keys[0].pubkey(),
            proof(fixture.certificate(first.round)),
        )
        .await?;
    assert_eq!(client.finalized_history_anchor().await, Some(first));
    assert!(
        client
            .install_finality_history(vec![detached])
            .await
            .is_err()
    );
    client
        .install_finality_history(vec![
            server
                .get_history_block(HistoryBlockRequest::Hash(second.hash()))
                .await
                .unwrap(),
        ])
        .await?;
    assert_eq!(client.finalized_history_anchor().await, Some(second));
    assert_eq!(
        client
            .get_next_finalized_block(BlockRound::ZERO)
            .await
            .unwrap()
            .block
            .inner,
        first
    );
    Ok(())
}

/// Tentative pins survive failed replacement, and concurrent normal history
/// progress is preserved when an older fetched stage finally arrives.
#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn recovery_preserves_pinned_and_newer_tails() -> BoxedErrorResult<()> {
    let fixture = Fixture::new(1);
    let node = fixture.node(None).await?;
    let first = notarize(&node, &fixture.keys).await?;
    let dummy = BlockHeader::new_dummy(1.into(), &fixture.params);
    node.process_notarized_block_response(
        PeerIdx::MIN,
        WaitNotarizedBlockResponse {
            block: Notarized::new(
                dummy,
                [(
                    PeerIdx::MIN,
                    dummy.sign_with(fixture.federation_id(), fixture.keys[0]),
                )],
            ),
            payload: BlockPayloadRaw::empty(),
        },
    )
    .await?;
    let tail = notarize(&node, &fixture.keys).await?;
    let db = node.db().clone();
    drop(node);
    let node = Consensus::init(&fixture.params, db, Some((tail.round, tail.hash()))).await?;
    let replacement = BlockHeader::builder()
        .consensus_params(&fixture.params)
        .round(1.into())
        .payload(&BlockPayloadRaw::empty())
        .timestamp(Timestamp::ZERO)
        .build();
    node.process_finality_vote_update_response(
        fixture.keys[0].pubkey(),
        proof(fixture.certificate(replacement.round)),
    )
    .await?;
    assert!(
        node.install_finality_history(vec![WaitNotarizedBlockResponse {
            block: Notarized::new(
                replacement,
                [(
                    PeerIdx::MIN,
                    replacement.sign_with(fixture.federation_id(), fixture.keys[0])
                )]
            ),
            payload: BlockPayloadRaw::empty(),
        }])
        .await
        .is_err()
    );
    assert_eq!(
        node.get_prev_notarized_block(BlockRound::MAX).await,
        Some(tail)
    );
    assert_eq!(
        node.get_next_notarized_block(BlockRound::ZERO).await,
        Some(first)
    );
    assert!(
        node.get_next_finalized_block(BlockRound::ZERO)
            .await
            .is_none()
    );

    let server = fixture.node(None).await?;
    let first = notarize(&server, &fixture.keys).await?;
    let first_response = server
        .get_history_block(HistoryBlockRequest::Hash(first.hash()))
        .await
        .unwrap();
    let client = fixture.node(None).await?;
    client
        .process_finality_vote_update_response(
            fixture.keys[0].pubkey(),
            proof(fixture.certificate(first.round)),
        )
        .await?;
    let staged = vec![first_response.clone()];
    client
        .process_notarized_block_response(PeerIdx::MIN, first_response)
        .await?;
    let newer = notarize(&client, &fixture.keys).await?;
    client.install_finality_history(staged).await?;
    assert_eq!(
        client.get_prev_notarized_block(BlockRound::MAX).await,
        Some(newer)
    );
    assert_eq!(client.finalized_history_anchor().await, Some(first));
    Ok(())
}

/// Dummy release and finality authorization remain exclusive across restart,
/// late certificates, and queued timeout delivery.
#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn durable_timeout_exclusion_and_queued_timeout() -> BoxedErrorResult<()> {
    let fixture = Fixture::new(1);
    let node = fixture.node(Some(0)).await?;
    let dummy = BlockHeader::new_dummy(BlockRound::ZERO, &fixture.params);
    node.process_vote_response(
        PeerIdx::MIN,
        WaitVoteResponse::Vote {
            block: Signed::new_sign(fixture.federation_id(), dummy, fixture.keys[0]),
        },
    )
    .await?;
    let db = node.db().clone();
    drop(node);
    let node = Consensus::open(db).await?;
    node.set_peer_pubkey(fixture.keys[0].pubkey()).await?;
    let block = BlockHeader::builder()
        .consensus_params(&fixture.params)
        .round(BlockRound::ZERO)
        .payload(&BlockPayloadRaw::empty())
        .timestamp(Timestamp::ZERO)
        .build();
    node.process_notarized_block_response(
        PeerIdx::MIN,
        WaitNotarizedBlockResponse {
            block: Notarized::new(
                block,
                [(
                    PeerIdx::MIN,
                    block.sign_with(fixture.federation_id(), fixture.keys[0]),
                )],
            ),
            payload: BlockPayloadRaw::empty(),
        },
    )
    .await?;
    let signed = AtomicUsize::new(0);
    node.sign_finality_votes(|vote| {
        signed.fetch_add(1, Ordering::Relaxed);
        Signed::new_sign(fixture.federation_id(), vote, fixture.keys[0])
    })
    .await?;
    assert_eq!(signed.load(Ordering::Relaxed), 0);
    assert!(node.get_finalized_block(BlockRound::ZERO).await.is_none());

    let node = fixture.node(Some(0)).await?;
    notarize(&node, &fixture.keys).await?;
    let db = node.db().clone();
    drop(node);
    let node = Consensus::open(db).await?;
    node.set_peer_pubkey(fixture.keys[0].pubkey()).await?;
    assert!(
        node.process_vote_response(
            PeerIdx::MIN,
            WaitVoteResponse::Vote {
                block: Signed::new_sign(fixture.federation_id(), dummy, fixture.keys[0]),
            }
        )
        .await
        .is_err()
    );
    sign(&node, fixture.keys[0]).await?;
    assert!(node.get_finalized_block(BlockRound::ZERO).await.is_some());
    let db = node.db().clone();
    drop(node);
    let node = Consensus::open(db).await?;
    node.set_peer_pubkey(fixture.keys[0].pubkey()).await?;
    node.sign_finality_votes(|_| panic!("pruned finalized decisions must never be signed again"))
        .await?;
    assert!(node.get_finalized_block(BlockRound::ZERO).await.is_some());
    Ok(())
}

/// Equality buckets, member validation and deduplication replace scalar
/// ordering.
#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn exact_round_quorum_and_invalid_members() -> BoxedErrorResult<()> {
    let fixture = Fixture::new(4);
    let node = fixture.node(None).await?;
    for idx in 0..3 {
        node.process_finality_vote_update_response(
            fixture.keys[idx].pubkey(),
            vote(&node, u64::try_from(idx).unwrap(), fixture.keys[idx]),
        )
        .await?;
    }
    assert!(
        node.finality_evidence(request(None, None, 32))
            .await
            .0
            .certificates
            .is_empty()
    );
    for _ in 0..3 {
        node.process_finality_vote_update_response(
            fixture.keys[0].pubkey(),
            vote(&node, 0, fixture.keys[0]),
        )
        .await?;
    }
    assert!(
        node.finality_evidence(request(None, None, 32))
            .await
            .0
            .certificates
            .is_empty()
    );
    for idx in 1..3 {
        node.process_finality_vote_update_response(
            fixture.keys[idx].pubkey(),
            vote(&node, 0, fixture.keys[idx]),
        )
        .await?;
    }
    assert_eq!(
        node.finality_evidence(request(None, None, 32))
            .await
            .0
            .certificates
            .len(),
        1
    );
    assert!(node.get_finalized_block(BlockRound::ZERO).await.is_none());
    let outsider = PeerSeckey::generate();
    assert!(
        node.process_finality_vote_update_response(outsider.pubkey(), vote(&node, 0, outsider))
            .await
            .is_err()
    );
    let mut malformed = fixture.certificate(BlockRound::ZERO);
    malformed.sigs.insert(
        PeerIdx::MAX,
        FinalityVoteUpdate(BlockRound::ZERO).sign_with(fixture.federation_id(), outsider),
    );
    assert!(
        node.process_finality_vote_update_response(outsider.pubkey(), proof(malformed))
            .await
            .is_err()
    );
    Ok(())
}

/// A later local vote must not hide a lower certificate discovered afterward.
#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn delayed_certificate_has_independent_cursor() -> BoxedErrorResult<()> {
    let fixture = Fixture::new(4);
    let server = fixture.node(Some(0)).await?;
    for _ in 0..2 {
        notarize(&server, &fixture.keys).await?;
        sign(&server, fixture.keys[0]).await?;
    }
    let client = fixture.node(None).await?;
    let (page, _) = server.finality_evidence(request(None, None, 32)).await;
    assert_eq!(page.updates.len(), 2);
    let (empty, missing_bridge) = server
        .finality_evidence(request(Some(BlockRound::ZERO), None, 1))
        .await;
    assert!(empty.updates.is_empty());
    assert!(empty.certificates.is_empty());
    assert!(!missing_bridge);
    client
        .process_finality_vote_update_response(fixture.keys[0].pubkey(), page)
        .await?;
    assert_eq!(
        client.get_finality_vote(fixture.keys[0].pubkey()).await,
        Some(1.into())
    );
    server
        .process_finality_vote_update_response(
            fixture.keys[1].pubkey(),
            proof(fixture.certificate(BlockRound::ZERO)),
        )
        .await?;
    let (page, _) = server
        .finality_evidence(request(
            client.get_finality_vote(fixture.keys[0].pubkey()).await,
            client
                .get_finality_certificate_cursor(fixture.keys[0].pubkey())
                .await,
            32,
        ))
        .await;
    assert_eq!(page.certificates[0].inner.0, BlockRound::ZERO);
    client
        .process_finality_vote_update_response(fixture.keys[0].pubkey(), page)
        .await?;
    let block = server
        .get_notarized_block_resp(WaitNotarizedBlockRequest {
            min_notarized_round: BlockRound::ZERO,
            cur_round: BlockRound::ZERO,
        })
        .await
        .unwrap();
    client
        .process_notarized_block_response(PeerIdx::MIN, block)
        .await?;
    assert!(client.get_finalized_block(BlockRound::ZERO).await.is_some());
    Ok(())
}

/// Archived certificates and their retained notarizations support bounded
/// catch-up after individual evidence is pruned, without running new consensus
/// rounds.
#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn bounded_archive_catchup_after_pruning_and_restart() -> BoxedErrorResult<()> {
    let fixture = Fixture::new(1);
    let server = fixture.node(Some(0)).await?;
    for round in 0..70_u64 {
        notarize(&server, &fixture.keys).await?;
        sign(&server, fixture.keys[0]).await?;
        apply(&server, (round + 1).into()).await;
    }
    let (page, _) = server.finality_evidence(request(None, None, 100)).await;
    assert_eq!(page.certificates.len(), FINALITY_BATCH_LIMIT);
    assert!(page.updates.is_empty());
    let (tail, _) = server
        .finality_evidence(request(None, Some(63.into()), 100))
        .await;
    assert_eq!(tail.certificates.len(), 6);
    let (missing_page, missing_bridge) = server
        .finality_evidence(request(None, Some(31.into()), 32))
        .await;
    assert!(missing_page.certificates.is_empty());
    assert!(missing_bridge);
    let client = fixture.node(None).await?;
    assert!(
        client
            .process_finality_vote_update_response(fixture.keys[0].pubkey(), page)
            .await
            .is_err()
    );
    assert!(
        client
            .get_finality_certificate_cursor(fixture.keys[0].pubkey())
            .await
            .is_none()
    );
    let mut next = 0_u64;
    while next < 70 {
        let limit = client.authenticated_round_limit().await;
        let (page, missing) = server
            .finality_evidence(WaitFinalityVoteRequest {
                after: None,
                certificates_after: client
                    .get_finality_certificate_cursor(fixture.keys[0].pubkey())
                    .await,
                before: limit,
            })
            .await;
        assert!(!missing);
        let last = page.certificates.last().unwrap().inner.0.to_number();
        client
            .process_finality_vote_update_response(fixture.keys[0].pubkey(), page)
            .await?;
        assert_eq!(
            client.get_finality_consensus().await.unwrap_or_default(),
            next.into()
        );
        while next <= last {
            let target = client.pending_finality_history_target().await.unwrap();
            let block = server
                .get_history_block(HistoryBlockRequest::Round(target))
                .await
                .unwrap();
            client.install_finality_history(vec![block]).await?;
            next += 1;
        }
        apply(&client, next.into()).await;
    }
    let db = client.db().clone();
    drop(client);
    let client = Consensus::open(db).await?;
    assert_eq!(client.application_processed_frontier().await, 70.into());
    assert_eq!(client.get_finality_consensus().await, Some(70.into()));
    assert_eq!(
        client.get_finalized_block(69.into()).await.unwrap().round,
        69.into()
    );
    Ok(())
}

/// Transaction ordering, not task cancellation, decides the timeout/finalize
/// race.
#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn concurrent_notarization_and_timeout_are_exclusive() -> BoxedErrorResult<()> {
    let fixture = Fixture::new(1);
    for _ in 0..12 {
        let node = std::sync::Arc::new(fixture.node(Some(0)).await?);
        let barrier = std::sync::Arc::new(tokio::sync::Barrier::new(2));
        let timeout = {
            let node = node.clone();
            let barrier = barrier.clone();
            let signed = Signed::new_sign(
                node.federation_id(),
                BlockHeader::new_dummy(BlockRound::ZERO, &fixture.params),
                fixture.keys[0],
            );
            tokio::spawn(async move {
                barrier.wait().await;
                node.process_vote_response(PeerIdx::MIN, WaitVoteResponse::Vote { block: signed })
                    .await
            })
        };
        let notarization = {
            let node = node.clone();
            let keys = fixture.keys.clone();
            tokio::spawn(async move {
                barrier.wait().await;
                // Capture round zero even if the timeout wins the transaction.
                let params = node.get_round_params(BlockRound::ZERO).await;
                let block = BlockHeader::builder()
                    .consensus_params(&params)
                    .round(BlockRound::ZERO)
                    .payload(&BlockPayloadRaw::empty())
                    .timestamp(Timestamp::ZERO)
                    .build();
                node.process_notarized_block_response(
                    PeerIdx::MIN,
                    WaitNotarizedBlockResponse {
                        block: Notarized::new(
                            block,
                            [(PeerIdx::MIN, block.sign_with(node.federation_id(), keys[0]))],
                        ),
                        payload: BlockPayloadRaw::empty(),
                    },
                )
                .await
            })
        };
        let timed_out = timeout.await?.is_ok();
        notarization.await??;
        sign(&node, fixture.keys[0]).await?;
        assert_eq!(
            node.get_finalized_block(BlockRound::ZERO).await.is_none(),
            timed_out
        );
    }
    Ok(())
}

/// Activation protects the application prefix even against an injected
/// conflicting QC.
#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn activated_prefix_rejects_certified_replacement() -> BoxedErrorResult<()> {
    let fixture = Fixture::new(1);
    let node = fixture.node(Some(0)).await?;
    let original = notarize(&node, &fixture.keys).await?;
    sign(&node, fixture.keys[0]).await?;
    let conflicting = BlockHeader::builder()
        .consensus_params(&fixture.params)
        .round(1.into())
        .payload(&BlockPayloadRaw::empty())
        .timestamp(Timestamp::ZERO)
        .build();
    let error = node
        .process_notarized_block_response(
            PeerIdx::MIN,
            WaitNotarizedBlockResponse {
                block: Notarized::new(
                    conflicting,
                    [(
                        PeerIdx::MIN,
                        conflicting.sign_with(node.federation_id(), fixture.keys[0]),
                    )],
                ),
                payload: BlockPayloadRaw::empty(),
            },
        )
        .await
        .unwrap_err();
    assert!(error.is_fatal());
    assert_eq!(
        node.get_finalized_block(BlockRound::ZERO)
            .await
            .unwrap()
            .inner,
        original
    );
    Ok(())
}

/// Frontier notifications include queued commits without replaying every old
/// vote when an independent history query subscribes again.
#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn durable_frontier_and_queued_catchup_wakeups() -> BoxedErrorResult<()> {
    let fixture = Fixture::new(1);
    let node = fixture.node(Some(0)).await?;
    notarize(&node, &fixture.keys).await?;
    sign(&node, fixture.keys[0]).await?;
    let mut changed = node.new_votes_rx();
    changed.mark_unchanged();
    assert!(!changed.has_changed()?);
    assert_eq!(
        node.application_processed_frontier().await,
        BlockRound::ZERO
    );
    apply(&node, 1.into()).await;
    assert!(changed.has_changed()?);
    changed.changed().await?;
    assert_eq!(node.application_processed_frontier().await, 1.into());
    assert_eq!(node.authenticated_round_limit().await, 33.into());
    let db = node.db().clone();
    drop(node);
    let node = Consensus::open(db).await?;
    assert_eq!(node.application_processed_frontier().await, 1.into());
    assert_eq!(node.authenticated_round_limit().await, 33.into());
    Ok(())
}

/// Signing authorization, finalized anchors and application acknowledgement
/// survive closing and reopening the backing database, not just the handle.
#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn finality_survives_database_reopen() -> BoxedErrorResult<()> {
    let fixture = Fixture::new(1);
    let path =
        std::env::temp_dir().join(format!("bfte-finality-{}.redb", fixture.keys[0].pubkey()));
    let node = Consensus::init(&fixture.params, Database::open(&path).await?.into(), None).await?;
    node.set_peer_pubkey(fixture.keys[0].pubkey()).await?;
    notarize(&node, &fixture.keys).await?;
    drop(node);
    let node = Consensus::open(Database::open(&path).await?.into()).await?;
    node.set_peer_pubkey(fixture.keys[0].pubkey()).await?;
    sign(&node, fixture.keys[0]).await?;
    apply(&node, 1.into()).await;
    drop(node);
    let node = Consensus::open(Database::open(&path).await?.into()).await?;
    node.set_peer_pubkey(fixture.keys[0].pubkey()).await?;
    node.sign_finality_votes(|_| panic!("restart must not authorize old signing"))
        .await?;
    assert_eq!(node.get_finality_consensus().await, Some(1.into()));
    assert_eq!(node.application_processed_frontier().await, 1.into());
    assert_eq!(
        node.finality_evidence(request(None, None, 32))
            .await
            .0
            .certificates
            .len(),
        1
    );
    drop(node);
    tokio::fs::remove_file(path).await?;
    Ok(())
}

/// A historical round keeps its old committee even after a scheduled
/// replacement.
#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn certificates_use_round_specific_authenticated_membership() -> BoxedErrorResult<()> {
    let fixture = Fixture::new(1);
    let node = fixture.node(Some(0)).await?;
    notarize(&node, &fixture.keys).await?;
    sign(&node, fixture.keys[0]).await?;
    let replacement = PeerSeckey::generate();
    let original = node.federation_id();
    node.db()
        .write_with_expect(|ctx| {
            node.consensus_params_change_tx(
                ctx,
                BlockRound::ZERO,
                Timestamp::ZERO,
                PeerSet::new([replacement.pubkey()]).unwrap(),
            )?;
            node.application_processed_tx(ctx, 1.into())
        })
        .await;
    for round in 1..33_u64 {
        notarize(&node, &fixture.keys).await?;
        sign(&node, fixture.keys[0]).await?;
        apply(&node, (round + 1).into()).await;
    }
    let db = node.db().clone();
    drop(node);
    let node = Consensus::open(db).await?;
    assert_eq!(original, node.federation_id());
    assert_eq!(
        node.get_round_params(33.into()).await.peers[0],
        replacement.pubkey()
    );
    node.process_finality_vote_update_response(
        replacement.pubkey(),
        proof(fixture.certificate(BlockRound::ZERO)),
    )
    .await?;
    assert!(
        node.process_finality_vote_update_response(
            fixture.keys[0].pubkey(),
            vote(&node, 33, fixture.keys[0])
        )
        .await
        .is_err()
    );
    node.process_finality_vote_update_response(replacement.pubkey(), vote(&node, 33, replacement))
        .await?;
    assert!(node.get_finalized_block(33.into()).await.is_none());
    notarize(&node, &[replacement]).await?;
    assert!(node.get_finalized_block(33.into()).await.is_some());
    Ok(())
}

impl Fixture {
    fn certified_block(&self, block: BlockHeader) -> WaitNotarizedBlockResponse {
        WaitNotarizedBlockResponse {
            block: Notarized::new(
                block,
                self.keys
                    .iter()
                    .enumerate()
                    .take(self.params.num_peers().threshold())
                    .map(|(i, key)| {
                        (
                            PeerIdx::new(i.try_into().unwrap()),
                            block.sign_with(self.federation_id(), *key),
                        )
                    }),
            ),
            payload: BlockPayloadRaw::empty(),
        }
    }

    fn child(&self, round: u64, parent: BlockHeader) -> BlockHeader {
        BlockHeader::builder()
            .consensus_params(&self.params)
            .round(round.into())
            .payload(&BlockPayloadRaw::empty())
            .timestamp(Timestamp::ZERO)
            .maybe_prev(Some(parent))
            .build()
    }
}

/// At threshold the accepted parent can be behind a late block or no
/// longer canonical at all. Neither case permits replacing the proposal.
#[tokio::test(flavor = "multi_thread")]
async fn proposal_threshold_restores_accepted_ancestry() -> BoxedErrorResult<()> {
    let f = Fixture::new(4);
    for (round, pinned) in [(2, false), (2, true), (5, false)] {
        let node = f.node(None).await?;
        let g = notarize(&node, &f.keys).await?;
        node.process_finality_vote_update_response(
            f.keys[0].pubkey(),
            proof(f.certificate(g.round)),
        )
        .await?;
        let x1 = f.child(1, g);
        let x3 = f.child(3, x1);
        let parent = if round == 5 {
            for block in [x1, x3] {
                node.process_notarized_block_response(PeerIdx::MIN, f.certified_block(block))
                    .await?;
            }
            x3
        } else {
            g
        };
        let dummy = BlockHeader::new_dummy((round - 1).into(), &f.params);
        node.process_notarized_block_response(PeerIdx::MIN, f.certified_block(dummy))
            .await?;
        let proposal = f.child(round, parent);
        let leader = f.params.leader_idx(proposal.round);
        node.process_vote_response(
            leader,
            WaitVoteResponse::Proposal {
                block: Signed::new_sign(node.federation_id(), proposal, f.keys[leader.as_usize()]),
                payload: BlockPayloadRaw::empty(),
            },
        )
        .await?;
        if round == 5 {
            let y2 = f.child(2, g);
            let y4 = f.child(4, y2);
            node.install_tentative_history(vec![f.certified_block(y2), f.certified_block(y4)])
                .await?;
            assert_eq!(
                node.get_prev_notarized_block(proposal.round).await,
                Some(y4)
            );
        } else {
            node.process_notarized_block_response(PeerIdx::MIN, f.certified_block(x1))
                .await?;
        }
        let db = node.db().clone();
        drop(node);
        let node = Consensus::init(&f.params, db, pinned.then_some((x1.round, x1.hash()))).await?;
        assert_eq!(node.get_proposal(proposal.round).await, Some(proposal));
        for (i, peer) in f
            .params
            .num_peers()
            .peer_idx_iter()
            .filter(|&p| p != leader)
            .take(2)
            .enumerate()
        {
            let result = node
                .process_vote_response(
                    peer,
                    WaitVoteResponse::Vote {
                        block: Signed::new_sign(
                            node.federation_id(),
                            proposal,
                            f.keys[peer.as_usize()],
                        ),
                    },
                )
                .await;
            if pinned && i == 1 {
                assert!(result.is_err());
            } else {
                result?;
            }
        }
        let db = node.db().clone();
        drop(node);
        let node = Consensus::open(db).await?;
        assert_eq!(node.finalized_history_anchor().await, Some(g));
        if pinned {
            assert_eq!(node.get_current_round().await, proposal.round);
            assert_eq!(
                node.get_prev_notarized_block(BlockRound::MAX).await,
                Some(x1)
            );
        } else {
            assert_eq!(
                node.get_prev_notarized_block(BlockRound::MAX).await,
                Some(proposal)
            );
            assert_eq!(
                node.get_prev_notarized_block(proposal.round).await,
                Some(parent)
            );
            if round == 5 {
                assert_eq!(node.get_prev_notarized_block(x3.round).await, Some(x1));
            }
        }
    }
    Ok(())
}

/// Late blocks need pin checks even when no round advancement would run
/// the ordinary per-round pin guard.
#[tokio::test(flavor = "multi_thread")]
async fn late_rewind_cannot_skip_a_pin() -> BoxedErrorResult<()> {
    let f = Fixture::new(1);
    let node = f.node(None).await?;
    let g = notarize(&node, &f.keys).await?;
    let pinned = notarize(&node, &f.keys).await?;
    let dummy = BlockHeader::new_dummy(2.into(), &f.params);
    node.process_notarized_block_response(PeerIdx::MIN, f.certified_block(dummy))
        .await?;
    let db = node.db().clone();
    drop(node);
    let node = Consensus::init(&f.params, db, Some((pinned.round, pinned.hash()))).await?;
    let replacement = f.certified_block(f.child(2, g));
    assert!(
        node.process_notarized_block_response(PeerIdx::MIN, replacement.clone())
            .await
            .is_err()
    );
    assert!(
        node.install_tentative_history(vec![f.certified_block(g), replacement])
            .await
            .is_err()
    );
    assert_eq!(
        node.get_prev_notarized_block(BlockRound::MAX).await,
        Some(pinned)
    );
    Ok(())
}
