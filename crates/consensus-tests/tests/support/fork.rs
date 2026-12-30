//! Execute the Fork.tla witness through the public core API. Only the
//! instruction stream is input; produce observations from fresh disk reads.
use std::collections::BTreeMap;
use std::path::PathBuf;

use bfte_consensus::consensus::ProcessNotarizedBlockError;
use bfte_consensus_core::block::{BlockHeader, BlockPayloadRaw, BlockRound};
use bfte_consensus_core::citem::{CItem, CItemRaw, ModuleDyn};
use bfte_consensus_core::msg::{FinalityVoteUpdate, HistoryBlockRequest, WaitFinalityVoteResponse};
use bfte_consensus_core::peer::PeerIdx;
use bfte_consensus_core::signed::Signed;
use bfte_consensus_core::timestamp::Timestamp;
use bfte_util_error::BoxedErrorResult;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::harness::{Harness, Message};
use crate::reliable_round;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Action {
    Proposal,
    Vote,
    Sign,
    Release,
    Send,
    Pull,
    Tentative,
    Certified,
    Reopen,
    Gst,
    Ack,
}

#[derive(Deserialize)]
struct Input {
    /// Operation at the core or scheduler seam.
    action: Action,
    /// Signer or serving peer.
    src: usize,
    /// Database receiving the transaction.
    dst: usize,
    /// Symbolic object in the fixed fixture.
    block: String,
}

type Packets = BTreeMap<(usize, String), Message>;

async fn observe(
    h: &Harness,
    blocks: &[BlockHeader],
    payloads: &[BlockPayloadRaw],
    released: &Packets,
) -> Vec<Value> {
    let block_index = |b: &BlockHeader| blocks.iter().position(|candidate| candidate == b).unwrap();
    let identify = |b: &BlockHeader| {
        let i = block_index(b);
        ["G0", "X1", "Y2", "X3", "Y4", "W5", "W6", "W7"][i]
    };
    let mut peers = vec![];
    for p in h.honest() {
        let node = h.node(p);
        let mut before = BlockRound::MAX;
        let mut chain = vec![];
        while let Some(block) = node.get_prev_notarized_block(before).await {
            chain.push(identify(&block));
            before = block.round;
        }
        chain.reverse();
        let Message::Finality(evidence) = h.evidence(p).await else {
            unreachable!()
        };
        let end = node.get_finality_consensus().await.unwrap();
        assert_eq!(end, h.outputs[p].last().unwrap().round.next_expect());
        for block in &h.outputs[p] {
            assert_eq!(
                node.get_finalized_block(block.round).await.unwrap().inner,
                *block
            );
            let i = block_index(block);
            if i != 0 {
                let delivered = node.get_next_finalized_block(block.round).await.unwrap();
                assert_eq!(delivered.block.inner, *block);
                assert_eq!(delivered.payload, payloads[i]);
            }
        }
        peers.push(json!({
            "peer": p,
            "round": node.get_current_round().await.to_number(),
            "chain": chain,
            "output": h.outputs[p].iter().map(identify).collect::<Vec<_>>(),
            "processed": node.application_processed_frontier().await.to_number(),
            "released": released.keys().filter_map(|(i,b)| (*i==p).then_some(b)).collect::<Vec<_>>(),
            "updates": evidence.updates.iter().map(|u|u.inner.0.to_number()).collect::<Vec<_>>(),
            "certs": evidence.certificates.iter().map(|c|c.inner.0.to_number()).filter(|r|*r!=0).collect::<Vec<_>>(),
        }));
    }
    peers
}

/// Run only via formal/fork.py, which supplies the generated TLC trace.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires TLC witness"]
async fn replay_fork() -> BoxedErrorResult<()> {
    let dir = PathBuf::from(std::env::var("BFTE_TRACE_DIR")?);
    let trace: Value = serde_json::from_slice(&std::fs::read(dir.join("model.json"))?)?;
    let mut h = Harness::new().await?;
    h.byzantine = 1;
    let leaders: Vec<_> = (0..=7)
        .map(|r| h.params.leader_idx(r.into()).as_usize())
        .collect();
    assert_eq!(trace["header"]["leaders"], json!(leaders));
    assert_eq!(h.node(0).authenticated_round_limit().await, 32.into());
    let genesis = reliable_round(&mut h, 0, None, &[], 0).await?;
    h.manual_ack = true;
    let work = CItem::PeerCItem(ModuleDyn::new(0.into(), CItemRaw([42].into())));
    let names = ["G0", "X1", "Y2", "X3", "Y4", "W5", "W6", "W7"];
    let mut blocks = vec![genesis];
    let mut payloads = vec![BlockPayloadRaw::empty()];
    let parents = [0, 0, 0, 1, 2, 4, 5, 6];
    for (r, &parent) in parents.iter().enumerate().skip(1) {
        let payload = if r == 5 {
            BlockPayloadRaw::encode_citems(std::slice::from_ref(&work))
        } else {
            BlockPayloadRaw::empty()
        };
        blocks.push(
            BlockHeader::builder()
                .consensus_params(&h.params)
                .round((r as u64).into())
                .timestamp(Timestamp::ZERO)
                .payload(&payload)
                .maybe_prev(Some(blocks[parent]))
                .build(),
        );
        payloads.push(payload);
    }
    let mut pending = Packets::new();
    let mut released = Packets::new();
    let mut events = vec![];
    for row in trace["events"].as_array().unwrap() {
        let Input {
            action,
            src: i,
            dst: p,
            block: id,
        } = serde_json::from_value(row["event"].clone())?;
        let step = events.len() + 1;
        let r: usize = id[1..].parse()?;
        let real = names[r] == id;
        let block = if real {
            blocks[r]
        } else {
            BlockHeader::new_dummy((r as u64).into(), &h.params)
        };
        let mut signers = vec![i];
        let mut result = "ok";
        let key = (i, id.clone());
        match action {
            Action::Gst => {
                released.retain(|(source, _), _| *source != h.byzantine);
                signers.clear();
            }
            Action::Proposal | Action::Vote => {
                let payload = matches!(action, Action::Proposal).then(|| payloads[r].clone());
                let packet = h.release_with_payload(i, block, payload).await?;
                assert!(pending.insert(key, packet).is_none());
            }
            Action::Sign => {
                let packet = h.sign_finality(i).await?;
                assert!(pending.insert(key, packet).is_none());
            }
            Action::Release => {
                let packet = if i != h.byzantine {
                    pending.remove(&key).unwrap()
                } else if id.starts_with('F') {
                    Message::Finality(WaitFinalityVoteResponse {
                        updates: vec![Signed::new_sign(
                            h.params.hash().into(),
                            FinalityVoteUpdate((r as u64).into()),
                            h.keys[i],
                        )],
                        certificates: vec![],
                    })
                } else {
                    h.release(i, block, real && leaders[r] == i).await?
                };
                match &packet {
                    Message::Vote(v) => {
                        assert_eq!(v.block().inner, block);
                        v.block()
                            .verify_sig_peer_pubkey(h.params.hash().into(), h.keys[i].pubkey())?;
                    }
                    Message::Finality(f) => {
                        assert_eq!(f.updates.len(), 1);
                        assert_eq!(f.updates[0].inner.0, (r as u64).into());
                        f.updates[0]
                            .verify_sig_peer_pubkey(h.params.hash().into(), h.keys[i].pubkey())?;
                    }
                    Message::History(_) => unreachable!(),
                }
                assert!(released.insert(key, packet).is_none());
            }
            Action::Send => h.send(i, p, released[&key].clone()).await?,
            Action::Pull | Action::Certified | Action::Tentative => {
                let tip = h
                    .node(i)
                    .get_history_block(HistoryBlockRequest::Round(block.round))
                    .await
                    .unwrap();
                assert_eq!(tip.block.inner, block);
                signers = tip.block.sigs.keys().map(|s| s.as_usize()).collect();
                let receiver = h.node(p);
                let outcome = if matches!(action, Action::Pull) {
                    receiver
                        .process_notarized_block_response(PeerIdx::new(i.try_into()?), tip)
                        .await
                } else {
                    let parent = h
                        .node(i)
                        .get_history_block(HistoryBlockRequest::Hash(tip.block.prev_block_hash))
                        .await
                        .unwrap();
                    assert_eq!(parent.block.inner, blocks[2]);
                    assert!(
                        parent
                            .block
                            .sigs
                            .keys()
                            .map(|s| s.as_usize())
                            .eq(signers.iter().copied())
                    );
                    let stage = vec![parent, tip];
                    if matches!(action, Action::Tentative) {
                        receiver.install_tentative_history(stage).await
                    } else {
                        receiver.install_finality_history(stage).await
                    }
                };
                result = match outcome {
                    Ok(()) => "ok",
                    Err(ProcessNotarizedBlockError::WrongParent) => "wrong-parent",
                    Err(ProcessNotarizedBlockError::WrongRoundBlock { .. }) => "stale",
                    Err(ProcessNotarizedBlockError::MissingCertificate) => "missing-certificate",
                    Err(e) => return Err(e.into()),
                };
                h.observe().await;
            }
            Action::Reopen => {
                h.restart(p).await?;
                signers.clear();
            }
            Action::Ack => {
                let node = h.node(p);
                node.db()
                    .write_with_expect(|ctx| {
                        node.application_processed_tx(ctx, block.round.next_expect())
                    })
                    .await;
                signers.clear();
            }
        }
        let parent = if real { names[parents[r]] } else { "-" };
        let payload = if !real {
            "-"
        } else if payloads[r] == BlockPayloadRaw::empty() {
            "empty"
        } else {
            "work"
        };
        let event = json!({"step":step,"action":action,"src":i,"dst":p,"block":id,"round":r,"parent":parent,"payload":payload,"result":result,"signers":signers});
        let observations = observe(&h, &blocks, &payloads, &released).await;
        events.push(json!({"event":event,"observations":observations}));
    }
    assert!(pending.is_empty());
    std::fs::write(
        dir.join("rust.json"),
        serde_json::to_vec(&json!({"header":trace["header"],"events":events}))?,
    )?;
    Ok(())
}
