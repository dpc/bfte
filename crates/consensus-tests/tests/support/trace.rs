//! One real block per round. Validate each header before projecting it to
//! X<round> or D<round>. The harness consumes activated outputs immediately;
//! an event includes these application acknowledgements.
use std::path::PathBuf;

use bfte_consensus_core::block::{BlockHeader, BlockRound};
use bfte_consensus_core::consensus_params::ConsensusParams;
use bfte_consensus_core::msg::WaitNotarizedBlockResponse;
use serde_json::{Value, json};

use super::harness::{Harness, Message};

/// Inputs at the harness boundary, not the queue or timeout clock.
pub enum Action<'a> {
    Local(&'a Message),
    Deliver(&'a Message),
    Install(&'a [WaitNotarizedBlockResponse]),
    WrongParent(&'a WaitNotarizedBlockResponse),
    Reopen,
    Unauthenticated(BlockRound),
}

/// A single schedule and the dictionary of immutable real blocks it used.
pub struct Trace {
    /// Schedule name, unique within this invocation.
    case: String,
    /// Fixed consensus parameters defining the canonical dummy headers.
    params: ConsensusParams,
    /// Only real blocks have payloads and parents.
    blocks: Vec<BlockHeader>,
    /// Ordered core transaction groups.
    rows: Vec<Value>,
}

impl Trace {
    fn id(&self, block: BlockHeader) -> String {
        let r = block.round.to_number();
        if block.is_dummy() {
            assert_eq!(block, BlockHeader::new_dummy(block.round, &self.params));
            format!("D{r}")
        } else {
            assert!(self.blocks.contains(&block));
            format!("X{r}")
        }
    }

    fn parent(&self, block: BlockHeader) -> String {
        if block.is_dummy() || block.does_directly_extend(None) {
            return "-".into();
        }
        self.id(*self
            .blocks
            .iter()
            .find(|b| b.hash() == block.prev_block_hash)
            .unwrap())
    }
}

fn proof(t: &Trace, response: &WaitNotarizedBlockResponse) -> Value {
    json!({
        "block": t.id(response.block.inner),
        "signers": response.block.sigs.keys().map(|i| i.as_usize()).collect::<Vec<_>>()
    })
}

impl Harness {
    /// Enable disk trace export only for the formal runner.
    pub fn start_trace(&mut self, case: String) {
        if std::env::var_os("BFTE_ADVERSARIAL_DIR").is_some() {
            self.trace = Some(Trace {
                case,
                params: self.params.clone(),
                blocks: vec![],
                rows: vec![],
            });
        }
    }

    /// Publish a complete trace. Incomplete schedules leave no result.
    pub fn finish_trace(&mut self) {
        let Some(t) = self.trace.take() else { return };
        let dir = PathBuf::from(std::env::var_os("BFTE_ADVERSARIAL_DIR").unwrap());
        let leaders: Vec<_> = (0..=33)
            .map(|r| self.params.leader_idx(r.into()).as_usize())
            .collect();
        let parents: Vec<_> = t.blocks.iter().map(|b| (t.id(*b), t.parent(*b))).collect();
        let trace = json!({
            "header": {
                "schema": "adversarial-1", "case": t.case,
                "revision": std::env::var("BFTE_TRACE_REVISION").unwrap(),
                "bounds": {"max_round":33,"horizon":32},
                "committee":[0,1,2,3],"faulty":[self.byzantine],
                "leaders":leaders, "parents":parents, "policy":"bootstrap-auto-ack"
            }, "events": t.rows
        });
        std::fs::write(
            dir.join(format!("{}.json", t.case)),
            serde_json::to_vec(&trace).unwrap(),
        )
        .unwrap();
    }

    /// Observe the affected database only; the faulty peer has no modeled
    /// state.
    pub async fn record(&mut self, src: usize, dst: usize, action: Action<'_>) {
        let Some(mut t) = self.trace.take() else {
            return;
        };
        let mut result = "ok";
        let mut signers = vec![];
        let mut path = vec![];
        let local = matches!(action, Action::Local(_));
        let (kind, id) = match action {
            Action::Local(msg) | Action::Deliver(msg) => match msg {
                Message::Vote(v) => {
                    let b = v.block().inner;
                    v.block()
                        .verify_sig_peer_pubkey(self.params.hash().into(), self.keys[src].pubkey())
                        .unwrap();
                    if local && v.is_proposal() {
                        assert!(
                            b.does_directly_extend(
                                t.blocks
                                    .iter()
                                    .find(|p| p.hash() == b.prev_block_hash)
                                    .copied()
                            )
                        );
                        assert!(t.blocks.iter().all(|p| p.round != b.round));
                        t.blocks.push(b);
                    }
                    signers.push(src);
                    (if v.is_proposal() { "proposal" } else { "vote" }, t.id(b))
                }
                Message::Finality(f) if local && f.updates.is_empty() => {
                    assert!(f.certificates.is_empty());
                    ("empty", "-".into())
                }
                Message::Finality(f) => {
                    assert_eq!(f.updates.len() + f.certificates.len(), 1);
                    if let Some(u) = f.updates.first() {
                        u.verify_sig_peer_pubkey(
                            self.params.hash().into(),
                            self.keys[src].pubkey(),
                        )
                        .unwrap();
                        signers.push(src);
                        ("final", format!("F{}", u.inner.0.to_number()))
                    } else {
                        let c = &f.certificates[0];
                        signers.extend(c.sigs.keys().map(|i| i.as_usize()));
                        ("certificate", format!("F{}", c.inner.0.to_number()))
                    }
                }
                Message::History(h) => {
                    signers.extend(h.block.sigs.keys().map(|i| i.as_usize()));
                    ("pull", t.id(h.block.inner))
                }
            },
            Action::WrongParent(h) => {
                result = "WrongParent";
                signers.extend(h.block.sigs.keys().map(|i| i.as_usize()));
                ("pull", t.id(h.block.inner))
            }
            Action::Install(history) => {
                path.extend(history.iter().map(|h| proof(&t, h)));
                ("install", t.id(history.last().unwrap().block.inner))
            }
            Action::Reopen => ("reopen", "-".into()),
            Action::Unauthenticated(r) => {
                result = "UnauthenticatedRound";
                ("probe", format!("D{}", r.to_number()))
            }
        };
        let view = if dst == self.byzantine {
            json!({})
        } else {
            let node = self.node(dst);
            let mut before = BlockRound::MAX;
            let mut chain = vec![];
            while let Some(block) = node.get_prev_notarized_block(before).await {
                chain.push(t.id(block));
                before = block.round;
            }
            chain.reverse();
            let Message::Finality(evidence) = self.evidence(dst).await else {
                unreachable!()
            };
            let end = node.get_finality_consensus().await.unwrap_or_default();
            assert_eq!(
                end,
                self.outputs[dst]
                    .last()
                    .map_or(BlockRound::ZERO, |b| b.round.next_expect())
            );
            for vote in &evidence.updates {
                vote.verify_sig_peer_pubkey(self.params.hash().into(), self.keys[dst].pubkey())
                    .unwrap();
            }
            json!({
                "round": node.get_current_round().await.to_number(),
                "chain":chain,
                "output":self.outputs[dst].iter().map(|b|t.id(*b)).collect::<Vec<_>>(),
                "processed":node.application_processed_frontier().await.to_number(),
                "updates":evidence.updates.iter().map(|u|u.inner.0.to_number()).collect::<Vec<_>>(),
                "certs":evidence.certificates.iter().map(|c|(
                    c.inner.0.to_number(),c.sigs.keys().map(|i|i.as_usize()).collect::<Vec<_>>()
                )).collect::<Vec<_>>()
            })
        };
        t.rows.push(json!({"event":{
            "step":t.rows.len()+1,"src":src,"dst":dst,"action":kind,"block":id,
            "signers":signers,"path":path,"result":result
        },"observations":view}));
        self.trace = Some(t);
    }
}
