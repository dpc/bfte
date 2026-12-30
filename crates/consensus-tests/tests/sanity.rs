use bfte_consensus::consensus::Consensus;
use bfte_consensus_core::block::{BlockHeader, BlockPayloadRaw, BlockRound};
use bfte_consensus_core::consensus_params::ConsensusParams;
use bfte_consensus_core::msg::{
    FinalityVoteUpdate, WaitFinalityVoteResponse, WaitNotarizedBlockResponse, WaitVoteResponse,
};
use bfte_consensus_core::num_peers::NumPeers;
use bfte_consensus_core::peer::{PeerIdx, PeerPubkey, PeerSeckey};
use bfte_consensus_core::peer_set::PeerSet;
use bfte_consensus_core::signed::{Notarized, Signable as _, Signed};
use bfte_consensus_core::timestamp::Timestamp;
use bfte_consensus_core::ver::ConsensusVersion;
use bfte_db::Database;
use bfte_util_error::{BoxedErrorResult, WhateverResult};
use snafu::ResultExt as _;

struct Setup {
    pub consensus: Consensus,
    pub cons_params: ConsensusParams,
    pub seckeys: Vec<PeerSeckey>,
}

impl Setup {
    /// Creates a new test setup with the specified number of peers and
    /// consensus version. Generates secret keys for all peers, sorts them
    /// by public key for consistent peer ordering, and initializes
    /// consensus parameters with the current timestamp.
    async fn bootstrap(
        num_peers: NumPeers,
        init_core_module_cons_version: ConsensusVersion,
    ) -> WhateverResult<Self> {
        let mut seckeys: Vec<_> = (0..num_peers.total())
            .map(|_| PeerSeckey::generate())
            .collect();

        // PeerIdx's are assigned based on the pubkey, so sort the seckeys
        // identifying the peers for our convenience.
        seckeys.sort_unstable_by_key(|seckey1| seckey1.pubkey());

        let cons_params = ConsensusParams {
            prev_mid_block: None,
            peers: PeerSet::new(seckeys.iter().map(|s| s.pubkey())).unwrap(),
            consensus_params_format_version: ConsensusParams::FORMAT_VERSION,
            init_core_module_cons_version,
            timestamp: Timestamp::now().unwrap(),
            schedule_round: 0.into(),
            apply_round: 0.into(),
        };
        let consensus = temp_consensus(&cons_params, Some(seckeys[0].pubkey()))
            .await
            .whatever_context("Failed to create temporary consensus")?;

        Ok(Self {
            consensus,
            cons_params,
            seckeys,
        })
    }

    /// Returns the secret key of the first peer (peer 0) for signing
    /// operations.
    fn seckey(&self) -> PeerSeckey {
        self.seckeys[0]
    }
}

/// Creates a temporary consensus instance with an in-memory database for
/// testing. Used to initialize consensus with the given parameters without
/// persistent storage.
pub(crate) async fn temp_consensus(
    params: &ConsensusParams,
    our_peer_pubkey: Option<PeerPubkey>,
) -> BoxedErrorResult<Consensus> {
    let db = Database::new_in_memory().await?;
    let consensus = Consensus::init(params, db.into(), None).await?;

    if let Some(our_peer_pubkey) = our_peer_pubkey {
        consensus.set_peer_pubkey(our_peer_pubkey).await?;
    }

    Ok(consensus)
}

/// Rejects a different local peer key without replacing the established key.
#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn set_peer_pubkey_rejects_mismatch_without_panicking() -> BoxedErrorResult<()> {
    let setup = Setup::bootstrap(4.into(), ConsensusVersion::new(0, 0)).await?;
    let consensus = temp_consensus(&setup.cons_params, None).await?;
    let key_a = setup.seckeys[0].pubkey();
    let key_b = setup.seckeys[1].pubkey();
    assert_ne!(key_a, key_b);

    consensus.set_peer_pubkey(key_a).await?;
    consensus.set_peer_pubkey(key_a).await?;
    assert!(consensus.set_peer_pubkey(key_b).await.is_err());
    consensus.set_peer_pubkey(key_a).await?;
    assert!(consensus.set_peer_pubkey(key_b).await.is_err());

    Ok(())
}

#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn proposal_rechecks_round_after_leaders_vote_was_buffered() -> BoxedErrorResult<()> {
    let Setup {
        cons_params: params,
        seckeys,
        ..
    } = Setup::bootstrap(4.into(), ConsensusVersion::new(0, 0)).await?;
    let round = BlockRound::ZERO;
    let leader = params.leader_idx(round);
    let payload = BlockPayloadRaw::empty();
    let header = BlockHeader::builder()
        .consensus_params(&params)
        .round(round)
        .timestamp(Timestamp::ZERO)
        .payload(&payload)
        .build();
    let proposal = Signed::new_sign(params.hash().into(), header, seckeys[leader.as_usize()]);

    for buffered_votes in [1, params.num_peers().threshold()] {
        let observer = temp_consensus(&params, None).await?;
        let round_rx = observer.current_round_with_timeout_rx();
        let peers = std::iter::once(leader).chain(
            params
                .num_peers()
                .peer_idx_iter()
                .filter(|&peer| peer != leader),
        );
        for peer in peers.take(buffered_votes) {
            observer
                .process_vote_response(
                    peer,
                    WaitVoteResponse::Vote {
                        block: if peer == leader {
                            proposal
                        } else {
                            Signed::new_sign(params.hash().into(), header, seckeys[peer.as_usize()])
                        },
                    },
                )
                .await?;
        }
        assert_eq!(*round_rx.borrow(), (round, false));

        observer
            .process_vote_response(
                leader,
                WaitVoteResponse::Proposal {
                    block: proposal,
                    payload: payload.clone(),
                },
            )
            .await?;

        if buffered_votes == 1 {
            assert_eq!(*round_rx.borrow(), (round, true));
        } else {
            let next_round = round.next_expect();
            assert_eq!(*round_rx.borrow(), (next_round, false));
            assert_eq!(
                observer.get_prev_notarized_block(next_round).await,
                Some(header)
            );
        }
    }
    Ok(())
}

/// Reproduces a legal timeout fork without forging a notarization: A learns X,
/// B times out after voting X, and B/C subsequently notarize Y without X.
#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn timeout_fork_must_not_finalize_incompatible_prefixes() -> BoxedErrorResult<()> {
    let setup = Setup::bootstrap(4.into(), ConsensusVersion::new(0, 0)).await?;
    let params = &setup.cons_params;
    let keys = &setup.seckeys;
    let r = BlockRound::ZERO;
    let d = params.leader_idx(r);
    let next_leader = params.leader_idx(r.next_expect());
    let a = (0..4)
        .map(PeerIdx::new)
        .find(|i| *i != d && *i != next_leader)
        .unwrap();
    let mut others = (0..4).map(PeerIdx::new).filter(|i| *i != a && *i != d);
    let b = others.next().unwrap();
    let c = others.next().unwrap();
    let ca = temp_consensus(params, Some(keys[a.as_usize()].pubkey())).await?;
    let cb = temp_consensus(params, Some(keys[b.as_usize()].pubkey())).await?;
    let cc = temp_consensus(params, Some(keys[c.as_usize()].pubkey())).await?;
    let payload = BlockPayloadRaw::empty();
    let x = BlockHeader::builder()
        .consensus_params(params)
        .round(r)
        .payload(&payload)
        .timestamp(Timestamp::ZERO)
        .build();
    for peer in [&ca, &cb] {
        peer.process_vote_response(
            d,
            WaitVoteResponse::Proposal {
                block: Signed::new_sign(setup.consensus.federation_id(), x, keys[d.as_usize()]),
                payload: payload.clone(),
            },
        )
        .await?;
    }
    // B releases its X vote, but receives no third vote before its timeout.
    cb.process_vote_response(
        b,
        WaitVoteResponse::Vote {
            block: Signed::new_sign(setup.consensus.federation_id(), x, keys[b.as_usize()]),
        },
    )
    .await?;
    for voter in [a, b] {
        ca.process_vote_response(
            voter,
            WaitVoteResponse::Vote {
                block: Signed::new_sign(setup.consensus.federation_id(), x, keys[voter.as_usize()]),
            },
        )
        .await?;
    }
    assert_eq!(ca.get_current_round().await, r.next_expect());
    assert_eq!(cb.get_current_round().await, r);
    let dummy = BlockHeader::new_dummy(r, params);
    for peer in [&cb, &cc] {
        for voter in [b, c, d] {
            peer.process_vote_response(
                voter,
                WaitVoteResponse::Vote {
                    block: Signed::new_sign(
                        setup.consensus.federation_id(),
                        dummy,
                        keys[voter.as_usize()],
                    ),
                },
            )
            .await?;
        }
    }
    let y = BlockHeader::builder()
        .consensus_params(params)
        .round(r.next_expect())
        .payload(&payload)
        .timestamp(Timestamp::ZERO)
        .build();
    for peer in [&cb, &cc] {
        peer.process_vote_response(
            next_leader,
            WaitVoteResponse::Proposal {
                block: Signed::new_sign(
                    setup.consensus.federation_id(),
                    y,
                    keys[next_leader.as_usize()],
                ),
                payload: payload.clone(),
            },
        )
        .await?;
        for voter in [b, c, d].into_iter().filter(|i| *i != next_leader) {
            peer.process_vote_response(
                voter,
                WaitVoteResponse::Vote {
                    block: Signed::new_sign(
                        setup.consensus.federation_id(),
                        y,
                        keys[voter.as_usize()],
                    ),
                },
            )
            .await?;
        }
    }
    for (voter, peer) in [(a, &ca), (b, &cb), (c, &cc)] {
        peer.sign_finality_votes(|vote| {
            Signed::new_sign(
                setup.consensus.federation_id(),
                vote,
                keys[voter.as_usize()],
            )
        })
        .await?;
    }
    for voter in [c, d] {
        cb.process_finality_vote_update_response(
            keys[voter.as_usize()].pubkey(),
            WaitFinalityVoteResponse {
                updates: vec![Signed::new_sign(
                    setup.consensus.federation_id(),
                    FinalityVoteUpdate(y.round),
                    keys[voter.as_usize()],
                )],
                certificates: Vec::new(),
            },
        )
        .await?;
    }
    let (proof, _) = cb
        .finality_evidence(bfte_consensus_core::msg::WaitFinalityVoteRequest {
            after: None,
            certificates_after: None,
            before: 32.into(),
        })
        .await;
    assert_eq!(proof.certificates.len(), 1);
    assert!(proof.updates.is_empty(), "duplicate votes should be pruned");
    ca.process_finality_vote_update_response(keys[b.as_usize()].pubkey(), proof)
        .await?;
    assert_eq!(cb.get_finalized_block(y.round).await.unwrap().inner, y);
    assert!(
        ca.get_finalized_block(x.round).await.is_none(),
        "A must not expose X while B exposes the incompatible successor Y"
    );
    ca.process_notarized_block_response(
        b,
        WaitNotarizedBlockResponse {
            block: Notarized::new(
                y,
                [b, c, d].map(|idx| {
                    (
                        idx,
                        y.sign_with(setup.consensus.federation_id(), keys[idx.as_usize()]),
                    )
                }),
            ),
            payload,
        },
    )
    .await?;
    assert_eq!(ca.get_finalized_block(y.round).await.unwrap().inner, y);
    Ok(())
}

/// Tests the basic consensus workflow with a single peer creating the first
/// block via vote. Verifies that:
/// - Initial round is 0
/// - Processing a vote proposal advances the round to 1
/// - Finality consensus is updated to round 1
#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn starting_consensus_and_generating_first_block_via_vote() -> BoxedErrorResult<()> {
    let setup = Setup::bootstrap(1.into(), ConsensusVersion::new(0, 0)).await?;
    let payload = BlockPayloadRaw::empty();

    assert_eq!(
        BlockRound::from(0),
        setup.consensus.get_current_round().await
    );

    let block = BlockHeader::builder()
        .consensus_params(&setup.cons_params)
        .round(0.into())
        .payload(&BlockPayloadRaw::empty())
        .timestamp(Timestamp::ZERO)
        .build();

    setup
        .consensus
        .process_vote_response(
            PeerIdx::from(0),
            WaitVoteResponse::Proposal {
                block: Signed::new_sign(setup.consensus.federation_id(), block, setup.seckey()),
                payload,
            },
        )
        .await?;

    assert_eq!(
        BlockRound::from(1),
        setup.consensus.get_current_round().await
    );

    setup
        .consensus
        .sign_finality_votes(|vote| {
            Signed::new_sign(setup.consensus.federation_id(), vote, setup.seckey())
        })
        .await?;
    assert_eq!(
        BlockRound::from(1),
        *setup.consensus.finality_consensus_rx().borrow()
    );

    Ok(())
}

/// Tests the basic consensus workflow with a single peer creating the first
/// block via notarization. Similar to the vote test but uses a notarized block
/// instead of a proposal. Verifies that:
/// - Initial round is 0
/// - Processing a notarized block advances the round to 1
/// - Finality consensus is updated to round 1
#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn starting_consensus_and_generating_first_block_via_notarization() -> BoxedErrorResult<()> {
    let setup = Setup::bootstrap(1.into(), ConsensusVersion::new(0, 0)).await?;
    let payload = BlockPayloadRaw::empty();

    assert_eq!(
        BlockRound::from(0),
        setup.consensus.get_current_round().await
    );

    let block = BlockHeader::builder()
        .payload(&BlockPayloadRaw::empty())
        .consensus_params(&setup.cons_params)
        .round(0.into())
        .timestamp(Timestamp::ZERO)
        .build();

    setup
        .consensus
        .process_notarized_block_response(
            PeerIdx::from(0),
            WaitNotarizedBlockResponse {
                block: Notarized::new(
                    block,
                    [(
                        PeerIdx::from(0),
                        block.sign_with(setup.consensus.federation_id(), setup.seckey()),
                    )],
                ),
                payload,
            },
        )
        .await?;

    assert_eq!(
        BlockRound::from(1),
        setup.consensus.get_current_round().await
    );

    setup
        .consensus
        .sign_finality_votes(|vote| {
            Signed::new_sign(setup.consensus.federation_id(), vote, setup.seckey())
        })
        .await?;
    assert_eq!(
        BlockRound::from(1),
        *setup.consensus.finality_consensus_rx().borrow()
    );

    Ok(())
}

/// Tests a more complex consensus scenario with two peers in the first round.
/// Demonstrates the full consensus flow:
/// 1. Peer 1 (leader) proposes a block
/// 2. Peer 0 votes on the proposal
/// 3. Block becomes notarized and round advances
/// 4. The block becomes final only after both peers vote for finality
/// Verifies proper round progression and finality consensus updates.
#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn two_peers_first_round() -> WhateverResult<()> {
    let num_peers: NumPeers = 2.into();
    let setup = Setup::bootstrap(num_peers, ConsensusVersion::new(0, 0)).await?;
    let payload = BlockPayloadRaw::empty();

    assert_eq!(BlockRound::ZERO.leader_idx(num_peers), 1.into());

    let block = BlockHeader::builder()
        .consensus_params(&setup.cons_params)
        .round(0.into())
        .payload(&BlockPayloadRaw::empty())
        .timestamp(Timestamp::ZERO)
        .build();

    setup
        .consensus
        .process_vote_response(
            PeerIdx::from(1),
            WaitVoteResponse::Proposal {
                block: Signed::new_sign(setup.consensus.federation_id(), block, setup.seckeys[1]),
                payload,
            },
        )
        .await
        .whatever_context("Failed to process first proposal from peer 1")?;

    assert_eq!(
        BlockRound::from(0),
        setup.consensus.get_current_round().await
    );

    assert_eq!(
        BlockRound::from(0),
        *setup.consensus.finality_consensus_rx().borrow()
    );

    setup
        .consensus
        .process_vote_response(
            PeerIdx::from(0),
            WaitVoteResponse::Vote {
                block: Signed::new_sign(setup.consensus.federation_id(), block, setup.seckeys[0]),
            },
        )
        .await
        .whatever_context("Failed to process first vote from peer 0")?;

    assert_eq!(
        BlockRound::from(1),
        setup.consensus.get_current_round().await
    );

    setup
        .consensus
        .sign_finality_votes(|vote| {
            Signed::new_sign(setup.consensus.federation_id(), vote, setup.seckey())
        })
        .await
        .whatever_context("Failed to sign local finality")?;

    assert_eq!(
        BlockRound::from(0),
        *setup.consensus.finality_consensus_rx().borrow()
    );

    setup
        .consensus
        .process_finality_vote_update_response(
            setup.seckeys[1].pubkey(),
            WaitFinalityVoteResponse {
                updates: vec![Signed::new_sign(
                    setup.consensus.federation_id(),
                    FinalityVoteUpdate::new(0.into()),
                    setup.seckeys[1],
                )],
                certificates: Vec::new(),
            },
        )
        .await
        .whatever_context("Failed to process finality vote from peer 1")?;

    assert_eq!(
        BlockRound::from(1),
        *setup.consensus.finality_consensus_rx().borrow()
    );
    assert_eq!(
        block,
        setup
            .consensus
            .get_finalized_block(block.round)
            .await
            .unwrap()
            .inner
    );

    Ok(())
}

/// Tests consensus with four peers, requiring 3-of-4 threshold for
/// notarization. With n=4, max_faulty=1, so threshold=3.
/// This exercises proper BFT threshold voting.
#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn four_peers_threshold_voting() -> WhateverResult<()> {
    let num_peers: NumPeers = 4.into();
    let setup = Setup::bootstrap(num_peers, ConsensusVersion::new(0, 0)).await?;

    // Verify threshold is 3 for 4 peers
    assert_eq!(num_peers.max_faulty(), 1);
    assert_eq!(num_peers.threshold(), 3);

    // Find the leader for round 0
    let leader_idx = BlockRound::ZERO.leader_idx(num_peers);

    let block = BlockHeader::builder()
        .consensus_params(&setup.cons_params)
        .round(0.into())
        .payload(&BlockPayloadRaw::empty())
        .timestamp(Timestamp::ZERO)
        .build();

    // Leader proposes (vote 1)
    setup
        .consensus
        .process_vote_response(
            leader_idx,
            WaitVoteResponse::Proposal {
                block: Signed::new_sign(
                    setup.consensus.federation_id(),
                    block,
                    setup.seckeys[usize::from(leader_idx)],
                ),
                payload: BlockPayloadRaw::empty(),
            },
        )
        .await
        .whatever_context("Failed to process proposal")?;

    // Still round 0 - need 3 votes for threshold
    assert_eq!(
        BlockRound::from(0),
        setup.consensus.get_current_round().await
    );

    // Find two non-leader peers to vote
    let mut voters: Vec<PeerIdx> = (0u8..4)
        .map(PeerIdx::from)
        .filter(|&idx| idx != leader_idx)
        .take(2)
        .collect();

    // Second vote - still not enough (2 of 4)
    let voter1 = voters.pop().unwrap();
    setup
        .consensus
        .process_vote_response(
            voter1,
            WaitVoteResponse::Vote {
                block: Signed::new_sign(
                    setup.consensus.federation_id(),
                    block,
                    setup.seckeys[usize::from(voter1)],
                ),
            },
        )
        .await
        .whatever_context("Failed to process second vote")?;

    assert_eq!(
        BlockRound::from(0),
        setup.consensus.get_current_round().await
    );

    // Third vote reaches threshold (3 of 4)
    let voter2 = voters.pop().unwrap();
    setup
        .consensus
        .process_vote_response(
            voter2,
            WaitVoteResponse::Vote {
                block: Signed::new_sign(
                    setup.consensus.federation_id(),
                    block,
                    setup.seckeys[usize::from(voter2)],
                ),
            },
        )
        .await
        .whatever_context("Failed to process third vote")?;

    // Now round should advance
    assert_eq!(
        BlockRound::from(1),
        setup.consensus.get_current_round().await
    );

    Ok(())
}

/// Tests that dummy votes can advance the round without producing a block.
/// When threshold peers vote dummy, round advances but no block is notarized.
#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn dummy_votes_advance_round() -> WhateverResult<()> {
    let num_peers: NumPeers = 2.into();
    let setup = Setup::bootstrap(num_peers, ConsensusVersion::new(0, 0)).await?;

    assert_eq!(
        BlockRound::from(0),
        setup.consensus.get_current_round().await
    );

    // Create dummy block for round 0
    let dummy_block = BlockHeader::new_dummy(0.into(), &setup.cons_params);
    assert!(dummy_block.is_dummy());

    // Both peers vote dummy
    for (idx, seckey) in setup.seckeys.iter().enumerate() {
        setup
            .consensus
            .process_vote_response(
                PeerIdx::from(idx as u8),
                WaitVoteResponse::Vote {
                    block: Signed::new_sign(setup.consensus.federation_id(), dummy_block, *seckey),
                },
            )
            .await
            .whatever_context("Failed to process dummy vote")?;
    }

    // Round should advance even without a real block
    assert_eq!(
        BlockRound::from(1),
        setup.consensus.get_current_round().await
    );

    // Dummy blocks don't count as notarized blocks - check no real block exists
    // get_next_notarized_block will return None if only dummy votes exist
    let next_block = setup.consensus.get_next_notarized_block(0.into()).await;
    assert!(
        next_block.is_none() || next_block.as_ref().is_some_and(|b| b.is_dummy()),
        "Round 0 should have no real notarized block after dummy votes"
    );

    Ok(())
}

/// Tests that non-leaders cannot propose blocks.
#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn non_leader_proposal_rejected() -> WhateverResult<()> {
    let num_peers: NumPeers = 3.into();
    let setup = Setup::bootstrap(num_peers, ConsensusVersion::new(0, 0)).await?;

    let leader_idx = BlockRound::ZERO.leader_idx(num_peers);

    // Find a non-leader
    let non_leader_idx = if leader_idx == PeerIdx::from(0) {
        PeerIdx::from(1)
    } else {
        PeerIdx::from(0)
    };

    let block = BlockHeader::builder()
        .consensus_params(&setup.cons_params)
        .round(0.into())
        .payload(&BlockPayloadRaw::empty())
        .timestamp(Timestamp::ZERO)
        .build();

    // Non-leader tries to propose - should fail
    let result = setup
        .consensus
        .process_vote_response(
            non_leader_idx,
            WaitVoteResponse::Proposal {
                block: Signed::new_sign(
                    setup.consensus.federation_id(),
                    block,
                    setup.seckeys[usize::from(non_leader_idx)],
                ),
                payload: BlockPayloadRaw::empty(),
            },
        )
        .await;

    assert!(result.is_err(), "Non-leader proposal should be rejected");

    Ok(())
}

/// Tests multi-round progression with consecutive blocks.
/// Verifies chain extension works correctly across multiple rounds.
#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn multi_round_block_chain() -> WhateverResult<()> {
    let setup = Setup::bootstrap(1.into(), ConsensusVersion::new(0, 0)).await?;

    // Produce 3 consecutive blocks
    for round in 0u64..3 {
        let round = BlockRound::from(round);
        assert_eq!(round, setup.consensus.get_current_round().await);

        // Get the previous block for chain extension
        let prev_block = if round == BlockRound::ZERO {
            None
        } else {
            setup.consensus.get_prev_notarized_block(round).await
        };

        let block = BlockHeader::builder()
            .consensus_params(&setup.cons_params)
            .round(round)
            .payload(&BlockPayloadRaw::empty())
            .timestamp(Timestamp::ZERO)
            .maybe_prev(prev_block)
            .build();

        setup
            .consensus
            .process_vote_response(
                PeerIdx::from(0),
                WaitVoteResponse::Proposal {
                    block: Signed::new_sign(setup.consensus.federation_id(), block, setup.seckey()),
                    payload: BlockPayloadRaw::empty(),
                },
            )
            .await
            .whatever_context(format!("Failed to process block for round {round}"))?;
    }

    // Verify we're at round 3
    assert_eq!(
        BlockRound::from(3),
        setup.consensus.get_current_round().await
    );

    // Verify all 3 blocks are notarized
    for round in 0u64..3 {
        let notarized = setup.consensus.get_next_notarized_block(round.into()).await;
        assert!(
            notarized.is_some_and(|b| b.round == BlockRound::from(round)),
            "Block at round {round} should be notarized"
        );
    }

    Ok(())
}

/// Tests that voting for a wrong round is rejected.
#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn wrong_round_vote_rejected() -> WhateverResult<()> {
    let setup = Setup::bootstrap(1.into(), ConsensusVersion::new(0, 0)).await?;

    assert_eq!(
        BlockRound::from(0),
        setup.consensus.get_current_round().await
    );

    // Try to vote for round 1 when we're at round 0
    let block = BlockHeader::builder()
        .consensus_params(&setup.cons_params)
        .round(1.into()) // Wrong round!
        .payload(&BlockPayloadRaw::empty())
        .timestamp(Timestamp::ZERO)
        .build();

    let result = setup
        .consensus
        .process_vote_response(
            PeerIdx::from(0),
            WaitVoteResponse::Proposal {
                block: Signed::new_sign(setup.consensus.federation_id(), block, setup.seckey()),
                payload: BlockPayloadRaw::empty(),
            },
        )
        .await;

    assert!(result.is_err(), "Vote for wrong round should be rejected");

    Ok(())
}

/// Tests finality consensus progression with multiple peers.
#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn finality_consensus_progression() -> WhateverResult<()> {
    let num_peers: NumPeers = 3.into();
    let setup = Setup::bootstrap(num_peers, ConsensusVersion::new(0, 0)).await?;

    // Initial finality should be 0
    assert_eq!(
        BlockRound::from(0),
        *setup.consensus.finality_consensus_rx().borrow()
    );

    let leader_idx = BlockRound::ZERO.leader_idx(num_peers);

    // Create and notarize block for round 0
    let block = BlockHeader::builder()
        .consensus_params(&setup.cons_params)
        .round(0.into())
        .payload(&BlockPayloadRaw::empty())
        .timestamp(Timestamp::ZERO)
        .build();

    // Leader proposes
    setup
        .consensus
        .process_vote_response(
            leader_idx,
            WaitVoteResponse::Proposal {
                block: Signed::new_sign(
                    setup.consensus.federation_id(),
                    block,
                    setup.seckeys[usize::from(leader_idx)],
                ),
                payload: BlockPayloadRaw::empty(),
            },
        )
        .await
        .whatever_context("Failed to process leader proposal")?;

    // Get enough votes to notarize
    for idx in 0..num_peers.total() {
        let idx = PeerIdx::from(idx as u8);
        if idx == leader_idx {
            continue; // Already voted via proposal
        }
        setup
            .consensus
            .process_vote_response(
                idx,
                WaitVoteResponse::Vote {
                    block: Signed::new_sign(
                        setup.consensus.federation_id(),
                        block,
                        setup.seckeys[usize::from(idx)],
                    ),
                },
            )
            .await
            .whatever_context("Failed to process vote")?;
    }

    // Round should advance
    assert_eq!(
        BlockRound::from(1),
        setup.consensus.get_current_round().await
    );

    setup
        .consensus
        .sign_finality_votes(|vote| {
            Signed::new_sign(setup.consensus.federation_id(), vote, setup.seckey())
        })
        .await
        .whatever_context("Failed to sign local finality")?;
    // Collect attestations for exactly round zero.
    for idx in 1..num_peers.total() {
        setup
            .consensus
            .process_finality_vote_update_response(
                setup.seckeys[idx].pubkey(),
                WaitFinalityVoteResponse {
                    updates: vec![Signed::new_sign(
                        setup.consensus.federation_id(),
                        FinalityVoteUpdate::new(0.into()),
                        setup.seckeys[idx],
                    )],
                    certificates: Vec::new(),
                },
            )
            .await
            .whatever_context("Failed to process finality vote")?;
    }

    // Finality should now be at round 1 (all rounds < 1 are final)
    assert_eq!(
        BlockRound::from(1),
        *setup.consensus.finality_consensus_rx().borrow()
    );

    Ok(())
}

#[test]
fn serde_preserves_peer_indices_or_rejects_the_committee() {
    let mut keys = [1, 2].map(|n| PeerSeckey::from([n; 32]).pubkey());
    keys.sort_unstable();
    let [a, b] = keys;
    let peers = PeerSet::new(keys).unwrap();
    let encoded = serde_json::to_string(&peers).unwrap();
    assert_eq!(serde_json::from_str::<PeerSet>(&encoded).unwrap(), peers);
    for malformed in [vec![], vec![a, a], vec![b, a]] {
        let encoded = serde_json::to_string(&malformed).unwrap();
        assert!(serde_json::from_str::<PeerSet>(&encoded).is_err());
    }
}
