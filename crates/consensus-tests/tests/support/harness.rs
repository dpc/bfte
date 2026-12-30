use std::path::PathBuf;
use std::sync::Mutex;

use bfte_consensus::consensus::Consensus;
use bfte_consensus_core::block::{BlockHeader, BlockPayloadRaw, BlockRound};
use bfte_consensus_core::consensus_params::ConsensusParams;
use bfte_consensus_core::msg::{
    HISTORY_BLOCK_LIMIT, HistoryBlockRequest, WaitFinalityVoteRequest, WaitFinalityVoteResponse,
    WaitNotarizedBlockRequest, WaitNotarizedBlockResponse, WaitVoteResponse,
};
use bfte_consensus_core::peer::{PeerIdx, PeerSeckey};
use bfte_consensus_core::peer_set::PeerSet;
use bfte_consensus_core::signed::Signed;
use bfte_consensus_core::timestamp::Timestamp;
use bfte_consensus_core::ver::ConsensusVersion;
use bfte_db::Database;
use bfte_util_error::BoxedErrorResult;

use super::trace::{Action, Trace};

/// Explicit network traffic; only the scheduler decides when it is delivered.
#[derive(Clone)]
pub enum Message {
    /// A signed proposal, non-dummy vote, or timeout vote.
    Vote(WaitVoteResponse),
    /// Individual exact-round attestations or archived complete certificates.
    Finality(WaitFinalityVoteResponse),
    /// A notarization and its matching payload.
    History(WaitNotarizedBlockResponse),
}

/// Independent durable peers with a deterministic, manually driven network.
///
/// This drives core transitions, not Tokio timers, RPCs, or application
/// modules. Honest messages are released locally before transmission; only the
/// declared Byzantine peer may sign without a local transition. No quorum is
/// fabricated.
pub struct Harness {
    /// Fixed genesis committee shared by every independent database.
    pub params: ConsensusParams,
    /// Fixed test-only keys, sorted into committee order.
    pub keys: Vec<PeerSeckey>,
    /// The one peer excluded from honest-prefix assertions.
    pub byzantine: usize,
    /// Reopened from disk on every simulated process restart.
    nodes: Vec<Option<Consensus>>,
    /// Application-visible output survives process restarts.
    pub outputs: Vec<Vec<BlockHeader>>,
    /// Undelivered packets, including deliberately delayed duplicates.
    packets: Vec<(usize, usize, Message)>,
    /// Private per-run files; randomness affects filenames, not execution.
    directory: PathBuf,
    /// Monotonic transition index for reproducible failure diagnostics.
    step: usize,
    /// Leave application acknowledgements to the trace scheduler.
    pub manual_ack: bool,
    /// Optional projected replay log.
    pub(super) trace: Option<Trace>,
}

impl Harness {
    /// Bootstrap four fixed-key peers with separate disk databases.
    pub async fn new() -> BoxedErrorResult<Self> {
        let mut keys: Vec<_> = (1..=4).map(|n| PeerSeckey::from([n; 32])).collect();
        keys.sort_by_key(|key| key.pubkey());
        let params = ConsensusParams {
            prev_mid_block: None,
            peers: PeerSet::new(keys.iter().map(|key| key.pubkey())).unwrap(),
            consensus_params_format_version: ConsensusParams::FORMAT_VERSION,
            init_core_module_cons_version: ConsensusVersion::new(1, 0),
            timestamp: Timestamp::ZERO,
            schedule_round: BlockRound::ZERO,
            apply_round: BlockRound::ZERO,
        };
        let directory = std::env::temp_dir().join(format!(
            "bfte-adversarial-{}",
            PeerSeckey::generate().pubkey()
        ));
        std::fs::create_dir(&directory)?;
        let mut harness = Self {
            byzantine: params.leader_idx(BlockRound::ZERO).as_usize(),
            params,
            keys,
            nodes: Vec::new(),
            outputs: vec![Vec::new(); 4],
            packets: Vec::new(),
            directory,
            step: 0,
            manual_ack: false,
            trace: None,
        };
        for peer in 0..4 {
            let node = Consensus::init(
                &harness.params,
                Database::open(harness.path(peer)).await?.into(),
                None,
            )
            .await?;
            node.set_peer_pubkey(harness.keys[peer].pubkey()).await?;
            harness.nodes.push(Some(node));
        }
        Ok(harness)
    }

    fn path(&self, peer: usize) -> PathBuf {
        self.directory.join(format!("{peer}.redb"))
    }

    /// Access one independent core for observations and evidence queries.
    pub fn node(&self, peer: usize) -> &Consensus {
        self.nodes[peer].as_ref().unwrap()
    }

    /// Return all honest peers in deterministic committee order.
    pub fn honest(&self) -> Vec<usize> {
        (0..4).filter(|peer| *peer != self.byzantine).collect()
    }

    /// Construct an empty-payload block without signing or certifying it.
    pub fn block(&self, round: u64, parent: Option<BlockHeader>) -> BlockHeader {
        BlockHeader::builder()
            .consensus_params(&self.params)
            .round(round.into())
            .payload(&BlockPayloadRaw::empty())
            .timestamp(Timestamp::ZERO)
            .maybe_prev(parent)
            .build()
    }

    /// Release a legal local vote/proposal, or a Byzantine signed message.
    pub async fn release(
        &mut self,
        from: usize,
        block: BlockHeader,
        proposal: bool,
    ) -> BoxedErrorResult<Message> {
        self.release_with_payload(from, block, proposal.then(BlockPayloadRaw::empty))
            .await
    }

    /// Propose pending work with its actual payload, or vote without one.
    pub async fn release_with_payload(
        &mut self,
        from: usize,
        block: BlockHeader,
        proposal: Option<BlockPayloadRaw>,
    ) -> BoxedErrorResult<Message> {
        self.step += 1;
        let signed = Signed::new_sign(self.params.hash().into(), block, self.keys[from]);
        let response = if let Some(payload) = proposal {
            WaitVoteResponse::Proposal {
                block: signed,
                payload,
            }
        } else {
            WaitVoteResponse::Vote { block: signed }
        };
        if from != self.byzantine {
            if !response.is_proposal() && !block.is_dummy() {
                assert_eq!(
                    self.node(from).get_proposal(block.round).await,
                    Some(block),
                    "honest vote requires an accepted proposal at step {}",
                    self.step
                );
            }
            self.node(from)
                .process_vote_response(PeerIdx::new(from.try_into()?), response.clone())
                .await?;
        }
        self.observe().await;
        let msg = Message::Vote(response);
        self.record(from, from, Action::Local(&msg)).await;
        Ok(msg)
    }

    /// Sign only votes actually authorized by this honest peer's durable state.
    pub async fn sign_finality(&mut self, peer: usize) -> BoxedErrorResult<Message> {
        self.step += 1;
        assert_ne!(peer, self.byzantine);
        let updates = Mutex::new(Vec::new());
        self.node(peer)
            .sign_finality_votes(|vote| {
                let signed = Signed::new_sign(self.params.hash().into(), vote, self.keys[peer]);
                updates.lock().unwrap().push(signed);
                signed
            })
            .await?;
        self.observe().await;
        let updates = updates.into_inner().unwrap();
        let msg = Message::Finality(WaitFinalityVoteResponse {
            updates,
            certificates: Vec::new(),
        });
        self.record(peer, peer, Action::Local(&msg)).await;
        Ok(msg)
    }

    /// Read actual retained certificates from a peer, rather than synthesizing
    /// QCs.
    pub async fn evidence(&self, peer: usize) -> Message {
        Message::Finality(
            self.node(peer)
                .finality_evidence(WaitFinalityVoteRequest {
                    after: None,
                    certificates_after: None,
                    before: self.node(peer).authenticated_round_limit().await,
                })
                .await
                .0,
        )
    }

    /// Read actual notarized history and payload from a peer.
    pub async fn history(&self, peer: usize, round: u64) -> Message {
        Message::History(
            self.node(peer)
                .get_notarized_block_resp(WaitNotarizedBlockRequest {
                    min_notarized_round: round.into(),
                    cur_round: round.into(),
                })
                .await
                .unwrap(),
        )
    }

    /// Fetch a certified target backwards, dropping one incomplete stage across
    /// a real receiver restart before retrying. No partial history is
    /// installed.
    pub async fn recover_history(
        &mut self,
        from: usize,
        to: usize,
        restart: bool,
    ) -> BoxedErrorResult<usize> {
        let target = self
            .node(to)
            .pending_finality_history_target()
            .await
            .unwrap();
        let anchor = self.node(to).finalized_history_anchor().await;
        let before = self
            .node(to)
            .get_prev_notarized_block(BlockRound::MAX)
            .await;
        if restart {
            let response = self
                .node(from)
                .get_history_block(HistoryBlockRequest::Round(target))
                .await
                .unwrap();
            self.node(to).verify_history_block(&response).await?;
            assert_eq!(
                self.node(to)
                    .get_prev_notarized_block(BlockRound::MAX)
                    .await,
                before
            );
            self.restart(to).await?;
        }
        let mut request = HistoryBlockRequest::Round(target);
        let mut history = Vec::new();
        loop {
            assert!(history.len() < HISTORY_BLOCK_LIMIT);
            let response = self.node(from).get_history_block(request).await.unwrap();
            self.node(to).verify_history_block(&response).await?;
            let connected = response.block.does_directly_extend(anchor);
            request = HistoryBlockRequest::Hash(response.block.prev_block_hash);
            history.push(response);
            assert_eq!(
                self.node(to)
                    .get_prev_notarized_block(BlockRound::MAX)
                    .await,
                before
            );
            if connected {
                break;
            }
        }
        let count = history.len();
        history.reverse();
        self.node(to)
            .install_finality_history(history.clone())
            .await?;
        self.observe().await;
        self.record(from, to, Action::Install(&history)).await;
        Ok(count)
    }

    /// Delay a packet; removal shifts the indices of subsequent queued packets.
    pub fn enqueue(&mut self, from: usize, to: usize, message: Message) -> usize {
        let index = self.packets.len();
        self.packets.push((from, to, message));
        index
    }

    /// Duplicate an undelivered packet without making any new signature.
    pub fn duplicate(&mut self, index: usize) -> usize {
        let packet = self.packets[index].clone();
        let index = self.packets.len();
        self.packets.push(packet);
        index
    }

    /// Permanently lose a queued packet.
    pub fn lose(&mut self, index: usize) {
        self.packets.remove(index);
    }

    /// Deliver one selected packet; unexpected rejection fails the schedule.
    pub async fn deliver(&mut self, index: usize) -> BoxedErrorResult<()> {
        let (from, to, message) = self.packets.remove(index);
        self.send(from, to, message).await
    }

    /// Deliver immediately, checking every honest prefix after the transition.
    pub async fn send(&mut self, from: usize, to: usize, message: Message) -> BoxedErrorResult<()> {
        self.step += 1;
        match message.clone() {
            Message::Vote(response) => {
                self.node(to)
                    .process_vote_response(PeerIdx::new(from.try_into()?), response)
                    .await?;
            }
            Message::Finality(response) => {
                self.node(to)
                    .process_finality_vote_update_response(self.keys[from].pubkey(), response)
                    .await?;
            }
            Message::History(response) => {
                self.node(to)
                    .process_notarized_block_response(PeerIdx::new(from.try_into()?), response)
                    .await?;
            }
        }
        self.observe().await;
        self.record(from, to, Action::Deliver(&message)).await;
        Ok(())
    }

    /// Drop all process state, reopen the actual disk database, and check
    /// output.
    pub async fn restart(&mut self, peer: usize) -> BoxedErrorResult<()> {
        drop(self.nodes[peer].take());
        let node = Consensus::open(Database::open(self.path(peer)).await?.into()).await?;
        node.set_peer_pubkey(self.keys[peer].pubkey()).await?;
        self.nodes[peer] = Some(node);
        self.step += 1;
        self.observe().await;
        self.record(peer, peer, Action::Reopen).await;
        Ok(())
    }

    /// Consume only activated history and assert append-only compatible
    /// outputs.
    /// Sample activated outputs, optionally deferring application
    /// acknowledgement.
    pub(super) async fn observe(&mut self) {
        for peer in self.honest() {
            for previous in &self.outputs[peer] {
                assert_eq!(
                    self.node(peer)
                        .get_finalized_block(previous.round)
                        .await
                        .unwrap()
                        .inner,
                    *previous,
                    "rewritten output at step {}, peer {peer}",
                    self.step
                );
            }
            let end = self
                .node(peer)
                .get_finality_consensus()
                .await
                .unwrap_or_default();
            let mut cursor = self.outputs[peer]
                .last()
                .map_or(BlockRound::ZERO, |block| block.round.next_expect());
            while cursor < end {
                let Some(block) = self.node(peer).get_next_finalized_block(cursor).await else {
                    panic!(
                        "missing finalized block from {cursor:?} to {end:?} at step {}, peer {peer}",
                        self.step
                    );
                };
                let header = block.block.inner;
                assert!(
                    cursor <= header.round && header.round < end,
                    "finalized round {:?} outside {cursor:?}..{end:?} at step {}, peer {peer}",
                    header.round,
                    self.step
                );
                assert!(
                    !header.is_dummy()
                        && header.does_directly_extend(self.outputs[peer].last().copied()),
                    "invalid finalized successor at {:?} at step {}, peer {peer}",
                    header.round,
                    self.step
                );
                cursor = header.round.next_expect();
                self.outputs[peer].push(header);
            }
            assert_eq!(
                cursor, end,
                "finalized output does not reach the frontier at step {}, peer {peer}",
                self.step
            );
            if cursor != BlockRound::ZERO && !self.manual_ack {
                self.node(peer)
                    .db()
                    .write_with_expect(|ctx| self.node(peer).application_processed_tx(ctx, cursor))
                    .await;
            }
        }
        for a in self.honest() {
            for b in self.honest() {
                for (left, right) in self.outputs[a].iter().zip(&self.outputs[b]) {
                    assert_eq!(
                        left, right,
                        "incompatible output at step {}, peers {a}/{b}",
                        self.step
                    );
                }
            }
        }
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        self.nodes.clear();
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}
