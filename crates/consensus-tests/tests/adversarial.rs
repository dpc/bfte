mod support;

use bfte_consensus::consensus::ProcessNotarizedBlockError;
use bfte_consensus_core::block::{BlockHeader, BlockPayloadRaw, BlockRound};
use bfte_consensus_core::citem::{CItem, CItemRaw, ModuleDyn};
use bfte_consensus_core::consensus_params::ConsensusParams;
use bfte_consensus_core::msg::{
    FinalityVoteUpdate, HistoryBlockRequest, WaitFinalityVoteResponse, WaitVoteResponse,
};
use bfte_consensus_core::peer::PeerIdx;
use bfte_consensus_core::signed::Signed;
use bfte_consensus_core::timestamp::Timestamp;
use bfte_util_error::BoxedErrorResult;
use support::harness::{Harness, Message};
use support::trace::Action;

/// Resume under an explicit reliable, fixed-committee, non-dummy proposal
/// phase. Rotation changes delivery order; all honest signers still commit
/// locally first.
async fn reliable_round(
    h: &mut Harness,
    round: u64,
    parent: Option<BlockHeader>,
    work: &[CItem],
    rotation: usize,
) -> BoxedErrorResult<BlockHeader> {
    let payload = BlockPayloadRaw::encode_citems(work);
    let block = BlockHeader::builder()
        .consensus_params(&h.params)
        .round(round.into())
        .timestamp(Timestamp::ZERO)
        .payload(&payload)
        .maybe_prev(parent)
        .build();
    let leader = h.params.leader_idx(round.into()).as_usize();
    let proposal = h.release_with_payload(leader, block, Some(payload)).await?;
    let mut honest = h.honest();
    honest.rotate_left(rotation % 3);
    for &peer in &honest {
        if peer != leader {
            h.send(leader, peer, proposal.clone()).await?;
        }
    }
    let mut votes = Vec::new();
    for &peer in &honest {
        votes.push((peer, h.release(peer, block, false).await?));
    }
    for &to in &honest {
        for (from, vote) in &votes {
            if *from != to && h.node(to).get_current_round().await == round.into() {
                h.send(*from, to, vote.clone()).await?;
            }
        }
        assert_eq!(h.node(to).get_current_round().await, (round + 1).into());
    }
    let mut finality = Vec::new();
    for &peer in &honest {
        finality.push((peer, h.sign_finality(peer).await?));
    }
    for &to in &honest {
        for (from, vote) in &finality {
            if *from != to {
                h.send(*from, to, vote.clone()).await?;
            }
        }
        assert_eq!(h.outputs[to].last(), Some(&block));
    }
    Ok(block)
}

/// Let two honest peers and the selectively helpful Byzantine peer make
/// progress while the third honest peer remains partitioned.
async fn partitioned_round(
    h: &mut Harness,
    peers: [usize; 2],
    round: u64,
    parent: BlockHeader,
) -> BoxedErrorResult<Option<BlockHeader>> {
    let d = h.byzantine;
    let leader = h.params.leader_idx(round.into()).as_usize();
    if leader != d && !peers.contains(&leader) {
        let dummy = BlockHeader::new_dummy(round.into(), &h.params);
        let mut votes = Vec::new();
        for from in [peers[0], peers[1], d] {
            votes.push((from, h.release(from, dummy, false).await?));
        }
        for to in peers {
            for (from, vote) in &votes {
                if *from != to {
                    h.send(*from, to, vote.clone()).await?;
                }
            }
        }
        return Ok(None);
    }
    let block = h.block(round, Some(parent));
    let proposal = h.release(leader, block, true).await?;
    for to in peers {
        if to != leader {
            h.send(leader, to, proposal.clone()).await?;
        }
    }
    let mut votes = Vec::new();
    for from in [peers[0], peers[1], d] {
        votes.push((from, h.release(from, block, false).await?));
    }
    for to in peers {
        for (from, vote) in &votes {
            if *from != to && h.node(to).get_current_round().await == round.into() {
                h.send(*from, to, vote.clone()).await?;
            }
        }
    }
    let mut proofs = Vec::new();
    for from in peers {
        proofs.push((from, h.sign_finality(from).await?));
    }
    proofs.push((
        d,
        Message::Finality(WaitFinalityVoteResponse {
            updates: vec![Signed::new_sign(
                h.params.hash().into(),
                FinalityVoteUpdate(block.round),
                h.keys[d],
            )],
            certificates: Vec::new(),
        }),
    ));
    for to in peers {
        for (from, proof) in &proofs {
            if *from != to {
                h.send(*from, to, proof.clone()).await?;
            }
        }
    }
    Ok(Some(block))
}

/// Encode the original legal timeout fork, then vary restart/delivery
/// boundaries. The faulty leader reveals just enough signatures to notarize X
/// at A, while B/C time out and notarize parentless Y. Only Y can obtain exact
/// finality.
#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn selective_revelation_restart_and_reliable_recovery() -> BoxedErrorResult<()> {
    for schedule in 0..7 {
        let mut h = Harness::new().await?;
        h.start_trace(format!("timeout-{schedule}"));
        let d = h.byzantine;
        let next_leader = h.params.leader_idx(1.into()).as_usize();
        let a = h.honest().into_iter().find(|p| *p != next_leader).unwrap();
        let others: Vec<_> = h.honest().into_iter().filter(|p| *p != a).collect();
        let [b, c] = [others[0], others[1]];
        let x = h.block(0, None);
        let proposal = h.release(d, x, true).await?;
        h.send(d, a, proposal.clone()).await?;
        h.send(d, b, proposal).await?;
        let av = h.release(a, x, false).await?;
        let bv = h.release(b, x, false).await?;
        let lost = h.enqueue(a, b, av);
        h.lose(lost);
        h.send(b, a, bv).await?;
        assert_eq!(h.node(a).get_current_round().await, 1.into());
        if schedule % 2 == 0 {
            h.restart(a).await?;
        }
        let dummy = BlockHeader::new_dummy(BlockRound::ZERO, &h.params);
        let bt = h.release(b, dummy, false).await?;
        let ct = h.release(c, dummy, false).await?;
        let dt = h.release(d, dummy, false).await?;
        h.restart(b).await?;
        h.send(d, b, dt.clone()).await?;
        h.send(c, b, ct).await?;
        h.send(d, c, dt).await?;
        h.send(b, c, bt).await?;

        let y = h.block(1, None);
        let proposal = h.release(next_leader, y, true).await?;
        for peer in [b, c] {
            if peer != next_leader {
                h.send(next_leader, peer, proposal.clone()).await?;
            }
        }
        let bv = h.release(b, y, false).await?;
        let cv = h.release(c, y, false).await?;
        let dv = h.release(d, y, false).await?;
        h.send(c, b, cv).await?;
        h.send(b, c, bv).await?;
        h.send(d, b, dv.clone()).await?;
        h.send(d, c, dv).await?;
        let ax = h.sign_finality(a).await?;
        let by = h.sign_finality(b).await?;
        let cy = h.sign_finality(c).await?;
        h.send(a, b, ax).await?;
        h.send(c, b, cy).await?;
        h.send(b, c, by).await?;
        let dy = Message::Finality(WaitFinalityVoteResponse {
            updates: vec![Signed::new_sign(
                h.params.hash().into(),
                FinalityVoteUpdate(y.round),
                h.keys[d],
            )],
            certificates: Vec::new(),
        });
        h.send(d, b, dy.clone()).await?;
        h.send(d, c, dy).await?;
        assert!(h.outputs[a].is_empty());
        assert_eq!(h.outputs[b], vec![y]);

        if schedule == 6 {
            let mut parent = y;
            let mut round = 2;
            while h.outputs[b].len() < 4 {
                if let Some(block) = partitioned_round(&mut h, [b, c], round, parent).await? {
                    parent = block;
                }
                round += 1;
            }
            let Message::Finality(mut proof) = h.evidence(b).await else {
                unreachable!()
            };
            proof.updates.clear();
            proof
                .certificates
                .retain(|certificate| certificate.inner.0 == parent.round);
            h.send(b, a, Message::Finality(proof)).await?;
            assert!(h.outputs[a].is_empty());
            // A still has X; the certified target has three missing ancestors.
            // A single ordinary tip import cannot connect this history.
            let Message::History(target) = h.history(b, parent.round.to_number()).await else {
                unreachable!()
            };
            assert!(matches!(
                h.node(a)
                    .process_notarized_block_response(PeerIdx::new(b.try_into()?), target.clone())
                    .await,
                Err(ProcessNotarizedBlockError::WrongParent)
            ));
            h.record(b, a, Action::WrongParent(&target)).await;
            assert_eq!(h.recover_history(b, a, true).await?, 4);
            h.restart(a).await?;
            let abandoned = h
                .node(a)
                .get_history_block(HistoryBlockRequest::Hash(x.hash()))
                .await
                .unwrap();
            assert_eq!(abandoned.block.inner, x);
            assert_eq!(h.outputs[a], h.outputs[b]);
            for _ in 0..3 {
                parent = reliable_round(&mut h, round, Some(parent), &[], 0).await?;
                round += 1;
            }
            h.finish_trace();
            continue;
        }

        let proof = h.evidence(b).await;
        let history = h.history(b, 1).await;
        let cert = h.enqueue(b, a, proof);
        h.duplicate(cert);
        h.enqueue(b, a, history);
        if schedule < 3 {
            h.deliver(0).await?;
            assert!(
                h.outputs[a].is_empty(),
                "certificate is not available history"
            );
            h.restart(a).await?;
            h.deliver(1).await?;
            h.deliver(0).await?;
        } else {
            h.deliver(2).await?;
            assert!(h.outputs[a].is_empty(), "notarization is not finality");
            h.restart(a).await?;
            h.deliver(0).await?;
            h.deliver(0).await?;
        }
        h.restart(c).await?;
        for peer in h.honest() {
            assert_eq!(h.outputs[peer], vec![y]);
        }
        let mut parent = y;
        for round in 2..5 {
            parent = reliable_round(&mut h, round, Some(parent), &[], schedule).await?;
            h.restart(h.honest()[schedule % 3]).await?;
        }
        for peer in h.honest() {
            assert_eq!(h.outputs[peer].len(), 4);
            assert_eq!(h.outputs[peer].last(), Some(&parent));
        }
        h.finish_trace();
    }
    Ok(())
}

/// Dummy-only bootstrap reaches the existing application-ack horizon, not
/// universal liveness. No finalized non-dummy block can advance the
/// application. This records the limitation without changing pacing or
/// inventing membership.
#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn dummy_only_bootstrap_stops_at_existing_horizon() -> BoxedErrorResult<()> {
    let mut h = Harness::new().await?;
    h.start_trace("dummy".into());
    let limit = ConsensusParams::CONSENSUS_PARAMS_CORE_APPLY_DELAY_BASE;
    for round in 0..limit {
        let dummy = BlockHeader::new_dummy(round.into(), &h.params);
        let mut votes = Vec::new();
        for peer in h.honest() {
            votes.push((peer, h.release(peer, dummy, false).await?));
        }
        for to in h.honest() {
            for (from, vote) in &votes {
                if *from != to {
                    h.send(*from, to, vote.clone()).await?;
                }
            }
        }
    }
    check_horizon(&mut h, limit).await
}

async fn check_horizon(h: &mut Harness, limit: u64) -> BoxedErrorResult<()> {
    assert_eq!(limit, 32);
    for peer in h.honest() {
        h.restart(peer).await?;
        assert_eq!(h.node(peer).get_current_round().await, limit.into());
        assert_eq!(h.node(peer).authenticated_round_limit().await, limit.into());
        assert_eq!(
            h.node(peer).application_processed_frontier().await,
            BlockRound::ZERO
        );
        assert!(h.outputs[peer].is_empty());
        assert!(
            h.node(peer)
                .pending_finality_history_target()
                .await
                .is_none()
        );
        let dummy = BlockHeader::new_dummy(limit.into(), &h.params);
        let error = h
            .node(peer)
            .process_vote_response(
                PeerIdx::new(peer.try_into()?),
                WaitVoteResponse::Vote {
                    block: Signed::new_sign(h.params.hash().into(), dummy, h.keys[peer]),
                },
            )
            .await
            .unwrap_err();
        assert_eq!(format!("{error:?}"), "UnauthenticatedRound");
        h.record(peer, peer, Action::Unauthenticated(limit.into()))
            .await;
    }
    h.finish_trace();
    Ok(())
}

/// A nonleader is the only peer to time out each round. Rotate that role
/// when necessary so all proposals still originate at the real leader.
/// In the control, withhold the final two QCs from the same peer until the
/// others saturate.
#[tokio::test(flavor = "multi_thread")]
async fn notarized_horizon_and_unlocked_catch_up() -> BoxedErrorResult<()> {
    let limit = ConsensusParams::CONSENSUS_PARAMS_CORE_APPLY_DELAY_BASE;
    assert_eq!(limit, 32);
    for locked in [true, false] {
        let mut h = Harness::new().await?;
        h.start_trace(if locked { "locked" } else { "catch-up" }.into());
        let d = h.byzantine;
        let lag = h
            .honest()
            .into_iter()
            .find(|p| (limit - 2..limit).all(|r| h.params.leader_idx(r.into()).as_usize() != *p))
            .unwrap();
        let mut parent = None;
        let mut pending = vec![];
        for r in 0..limit {
            let leader = h.params.leader_idx(r.into()).as_usize();
            let late = if r >= limit - 2 {
                lag
            } else {
                h.honest().into_iter().find(|p| *p != leader).unwrap()
            };
            let active: Vec<_> = h.honest().into_iter().filter(|p| *p != late).collect();
            let b = h.block(r, parent);
            let proposal = h.release(leader, b, true).await?;
            let mut votes = vec![];
            for p in [active[0], active[1], d] {
                if p != leader {
                    if p != d {
                        h.send(leader, p, proposal.clone()).await?;
                    }
                    votes.push((p, h.release(p, b, false).await?));
                }
            }
            let timeout = locked || r < limit - 2;
            if timeout {
                h.send(leader, late, proposal).await?;
                h.release(late, b, false).await?;
                h.release(late, BlockHeader::new_dummy(r.into(), &h.params), false)
                    .await?;
            }
            let mut finals = vec![];
            for &p in &active {
                for (src, v) in &votes {
                    if p != *src {
                        h.send(*src, p, v.clone()).await?;
                    }
                }
                assert_eq!(h.node(p).get_current_round().await, b.round.next_expect());
                let f = h.sign_finality(p).await?;
                assert!(
                    matches!(&f, Message::Finality(m) if m.updates.len() == 1 && m.updates[0].inner.0 == b.round)
                );
                finals.push((p, f));
            }
            if timeout {
                let history = h.history(active[0], r).await;
                h.send(active[0], late, history).await?;
                assert!(
                    matches!(h.sign_finality(late).await?, Message::Finality(m) if m.updates.is_empty())
                );
            } else {
                pending.push((b, finals));
            }
            assert!(h.outputs.iter().all(Vec::is_empty));
            parent = Some(b);
        }
        if locked {
            check_horizon(&mut h, limit).await?;
            continue;
        }
        assert_eq!(h.node(lag).get_current_round().await, (limit - 2).into());
        for (b, mut finals) in pending {
            let source = finals[0].0;
            let Message::History(history) = h.history(source, b.round.to_number()).await else {
                unreachable!()
            };
            assert_eq!(history.block.inner, b);
            h.send(source, lag, Message::History(history)).await?;
            finals.push((lag, h.sign_finality(lag).await?));
            for p in h.honest() {
                for (src, f) in &finals {
                    if *src != p {
                        h.send(*src, p, f.clone()).await?;
                    }
                }
                assert_eq!(h.outputs[p].last(), Some(&b));
            }
        }
        reliable_round(&mut h, limit, parent, &[], 0).await?;
        h.finish_trace();
    }
    Ok(())
}

/// Two alternating real and dummy quorums leave A on X1/X3, B and C on
/// Y2/Y4. D withholds finality and stops participating before recovery.
#[tokio::test(flavor = "multi_thread")]
async fn recover_alternating_tentative_forks() -> BoxedErrorResult<()> {
    let mut h = Harness::new().await?;
    let [a, d, b, c] = [0, 1, 2, 3];
    h.byzantine = d;
    let genesis = reliable_round(&mut h, 0, None, &[], 0).await?;
    let x1 = h.block(1, Some(genesis));
    let y2 = h.block(2, Some(genesis));
    let x3 = h.block(3, Some(x1));
    let y4 = h.block(4, Some(y2));
    for (block, winner, other) in [(x1, a, c), (y2, c, a), (x3, a, c), (y4, c, a)] {
        if block == x3 {
            h.send(a, b, h.history(a, 1).await).await?;
        } else if block == y4 {
            h.send(c, b, h.history(c, 2).await).await?;
        }
        let leader = h.params.leader_idx(block.round).as_usize();
        let proposal = h.release(leader, block, true).await?;
        for to in [winner, b] {
            if leader != to {
                h.send(leader, to, proposal.clone()).await?;
            }
        }
        if winner != leader {
            h.release(winner, block, false).await?;
        }
        let bv = h.release(b, block, false).await?;
        let dv = h.release(d, block, false).await?;
        h.send(b, winner, bv).await?;
        if leader != d {
            h.send(d, winner, dv.clone()).await?;
        }
        if block == y4 {
            h.send(d, b, dv).await?;
            assert_eq!(leader, c);
            continue;
        }
        let dummy = BlockHeader::new_dummy(block.round, &h.params);
        let bt = h.release(b, dummy, false).await?;
        let dt = h.release(d, dummy, false).await?;
        h.send(b, other, bt).await?;
        h.send(d, other, dt.clone()).await?;
        let timeout = h.release(other, dummy, false).await?;
        h.send(other, b, timeout).await?;
        h.send(d, b, dt).await?;
    }
    let local = h.node(a);
    assert_eq!(local.get_current_round().await, 4.into());
    assert_eq!(
        local.get_prev_notarized_block(BlockRound::MAX).await,
        Some(x3)
    );
    assert_eq!(local.get_prev_notarized_block(x3.round).await, Some(x1));
    for peer in [b, c] {
        assert_eq!(h.node(peer).get_current_round().await, 5.into());
    }
    let Message::History(tip) = h.history(b, 4).await else {
        unreachable!()
    };
    let parent = h
        .node(b)
        .get_history_block(HistoryBlockRequest::Hash(tip.block.prev_block_hash))
        .await
        .unwrap();
    let sender = PeerIdx::new(2);
    assert!(matches!(
        local
            .process_notarized_block_response(sender, tip.clone())
            .await,
        Err(ProcessNotarizedBlockError::WrongParent)
    ));
    assert!(matches!(
        local
            .process_notarized_block_response(sender, parent.clone())
            .await,
        Err(ProcessNotarizedBlockError::WrongRoundBlock { .. })
    ));
    let stage = vec![parent, tip];
    assert!(matches!(
        local.install_finality_history(stage.clone()).await,
        Err(ProcessNotarizedBlockError::MissingCertificate)
    ));
    local.install_tentative_history(stage.clone()).await?;
    assert!(local.install_tentative_history(stage).await.is_err());
    h.restart(a).await?;
    assert_eq!(h.outputs[a], [genesis]);
    assert_eq!(h.node(a).get_current_round().await, 5.into());
    assert_eq!(
        h.node(a).get_prev_notarized_block(BlockRound::MAX).await,
        Some(y4)
    );
    assert_eq!(h.node(a).get_prev_notarized_block(y4.round).await, Some(y2));
    assert_eq!(h.params.leader_idx(5.into()), sender);
    let work = CItem::PeerCItem(ModuleDyn::new(0.into(), CItemRaw([42].into())));
    let next = reliable_round(&mut h, 5, Some(y4), &[work], 0).await?;
    for peer in h.honest() {
        assert_eq!(h.outputs[peer], [genesis, y2, y4, next]);
    }
    Ok(())
}
