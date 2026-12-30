use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;
use std::{env, future};

use backon::Retryable as _;
use bfte_consensus::consensus::{Consensus, ProcessNotarizedBlockError, ProcessVoteError};
use bfte_consensus::vote_set::VoteSet;
use bfte_consensus_core::block::{BlockHeader, BlockPayloadRaw, BlockRound};
use bfte_consensus_core::citem::CItem;
use bfte_consensus_core::consensus_params::ConsensusParams;
use bfte_consensus_core::msg::{
    WaitNotarizedBlockRequest, WaitNotarizedBlockResponse, WaitVoteResponse,
};
use bfte_consensus_core::peer::{PeerIdx, PeerPubkey};
use bfte_consensus_core::proposal::select_citems;
use bfte_consensus_core::signed::Signed;
use bfte_consensus_core::timestamp::{Timestamp, TimestampError};
use bfte_util_error::WhateverResult;
use bfte_util_error::fmt::FmtCompact as _;
use bfte_util_fmt_opt::AsFmtOption as _;
use snafu::{ResultExt as _, Whatever};
use tokio::select;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinSet;
use tracing::{debug, info, instrument, trace, warn};

use crate::envs::BFTE_TEST_ROUND_DELAY;
use crate::finality_vote_query_task::FinalityTasks;
use crate::rpc::ClientRpcExt as _;
use crate::{LOG_TARGET, Node, RPC_BACKOFF};

mod demand;
use demand::RoundDemand;

impl Node {
    pub async fn run_consensus(self: Arc<Self>) {
        let mut finality_tasks = FinalityTasks::new();
        loop {
            self.run_consensus_round(&mut finality_tasks)
                .await
                .expect("Consensus failure");
            if let Ok(delay) = env::var(BFTE_TEST_ROUND_DELAY) {
                let delay = u64::from_str(&delay)
                    .unwrap_or_else(|err| panic!("Invalid {BFTE_TEST_ROUND_DELAY}: {err}"));
                tokio::time::sleep(Duration::from_millis(delay)).await;
            }
        }
    }

    /// Run a consensus for a given round
    ///
    /// Notably, this is the main place that drives state changes in the
    /// [`Self::consensus`],.
    ///
    /// It checks the round starting conditions, then spawn necessary tasks to
    /// produce [`RoundEvent`]s, then delivers them to the [`Self::consensus`]
    /// in a loop until the round is finished.
    pub(crate) async fn run_consensus_round(
        self: &Arc<Self>,
        finality_tasks: &mut FinalityTasks,
    ) -> WhateverResult<()> {
        self.publish_finality_votes().await?;
        let (round, params) = self.consensus().get_current_round_and_params().await;

        self.run_consensus_round_inner(round, params, finality_tasks)
            .await
    }

    #[instrument(
        target = LOG_TARGET,
        name = "run"
        level = "info",
        skip_all,
        fields(round = %round)
    )]
    pub(crate) async fn run_consensus_round_inner(
        self: &Arc<Self>,
        round: BlockRound,
        _params: ConsensusParams,
        finality_tasks: &mut FinalityTasks,
    ) -> WhateverResult<()> {
        Self::wait_for_application(self.node_app_ack_rx.clone(), round).await;

        let consensus = self.consensus();
        let params = consensus.get_round_params(round).await;

        // Set of all the tasks specific for this round.
        //
        // Takes care of cancelling on drop. Each task produces (potentially)
        // as single `RoundEvent`
        let mut round_tasks = JoinSet::new();

        // In case we continuing previous round in progress, we might skip
        // certain tasks.
        let existing_dummy_votes = consensus.get_peers_with_dummy_votes(round).await;
        let existing_non_dummy_votes = consensus.get_peers_with_proposal_votes(round).await;

        // Our peer_idx in the round, None if we are not participating
        let our_peer_idx = self
            .peer_pubkey()
            .and_then(|our_peer_pubkey| params.find_peer_idx(our_peer_pubkey));

        let consensus = self.consensus();
        let finality_consensus = consensus.get_finality_consensus().await.unwrap_or_default();

        let prev_notarized_block = consensus.get_prev_notarized_block(round).await;

        info!(
            target: LOG_TARGET,
            %round,
            prev_seq = %prev_notarized_block.map(|b| b.seq).fmt_option(),
            num_peers = %params.num_peers(),
            our_peer_idx = %our_peer_idx.fmt_option(),
            leader_idx = %round.leader_idx(params.num_peers()),
            %finality_consensus,
            "Running core consensus round…"
        );

        for (_, peer_pubkey) in params.iter_peers() {
            self.spawn_finality_vote_query_task(finality_tasks, peer_pubkey);
        }

        self.run_consensus_round_spawn_generate_proposal_task(
            &mut round_tasks,
            our_peer_idx,
            round,
            &params,
            existing_dummy_votes,
            existing_non_dummy_votes,
        )
        .await;

        self.run_consensus_round_spawn_vote_proposal_task(
            &mut round_tasks,
            our_peer_idx,
            round,
            &params,
            existing_non_dummy_votes,
        )
        .await;

        self.run_consensus_round_spawn_vote_requests(
            &mut round_tasks,
            our_peer_idx,
            round,
            &params,
            existing_dummy_votes,
            existing_non_dummy_votes,
        )
        .await;

        self.run_consensus_round_spawn_timeout_vote_tasks(
            &mut round_tasks,
            our_peer_idx,
            round,
            &params,
            existing_dummy_votes,
        )
        .await;

        let pool = self.connection_pool().read().await.clone();
        Self::run_consensus_round_loop(
            consensus,
            round,
            round_tasks,
            |request, submissions| {
                self.notarized_block_requests(submissions, &pool, our_peer_idx, &params, request)
            },
            |peer_idx, peer_pubkey| {
                Self::request_peer_vote(pool.clone(), round, peer_idx, peer_pubkey, true)
            },
        )
        .await?;

        Ok(())
    }

    async fn wait_for_application(mut ack: watch::Receiver<BlockRound>, round: BlockRound) {
        // Do not race too much ahead over what node-app was able to process.
        let Ok(_) = ack
            .wait_for(|node_app_ack| {
                round
                    < node_app_ack
                        .checked_add(ConsensusParams::CONSENSUS_PARAMS_CORE_APPLY_DELAY_BASE)
                        .expect("Can't run out of u64 rounds ")
            })
            .await
        else {
            future::pending().await
        };
    }

    async fn run_consensus_round_spawn_generate_proposal_task(
        &self,
        round_tasks: &mut JoinSet<RoundEvent>,
        our_peer_idx: Option<PeerIdx>,
        round: BlockRound,
        params: &ConsensusParams,
        existing_dummy_votes: VoteSet,
        existing_non_dummy_votes: VoteSet,
    ) {
        let existing_votes = existing_dummy_votes | existing_non_dummy_votes;
        if let Some(our_peer_idx) = our_peer_idx {
            if round.leader_idx(params.num_peers()) == our_peer_idx {
                if existing_votes.contains(our_peer_idx) {
                    info!(target: LOG_TARGET, "Already voted in this round. Will not generate proposal.");
                } else {
                    round_tasks.spawn(
                        self.clone_strong()
                            .generate_proposal_round_task(round, our_peer_idx),
                    );
                }
            }
        }
    }

    async fn run_consensus_round_spawn_vote_requests(
        &self,
        round_tasks: &mut JoinSet<RoundEvent>,
        our_peer_idx: Option<PeerIdx>,
        round: BlockRound,
        params: &ConsensusParams,
        existing_dummy_votes: VoteSet,
        existing_non_dummy_votes: VoteSet,
    ) {
        for peer_idx in params.num_peers().peer_idx_iter() {
            if our_peer_idx.is_some_and(|our| our == peer_idx) {
                // Skip requesting vote from yourself. Our own proposal
                // and timeout are delivered by specific tasks.
                trace!(
                    target: LOG_TARGET,
                    %round,
                    %peer_idx,
                    "Not requesting vote from self"
                );
                continue;
            }
            // Once a correct peer votes dummy, it can not meaningfully vote again
            if existing_dummy_votes.contains(peer_idx) {
                trace!(
                    target: LOG_TARGET,
                    %round,
                    %peer_idx,
                    "Already have a dummy vote for the round, not requesting it again"
                );
                continue;
            }
            round_tasks.spawn(Self::request_peer_vote(
                self.connection_pool().read().await.clone(),
                round,
                peer_idx,
                *params
                    .peers
                    .get(peer_idx.as_usize())
                    .expect("Must have an entry"),
                // if we already have a non-dummy vote, we only care about dummy ones
                existing_non_dummy_votes.contains(peer_idx),
            ));
        }
    }

    fn notarized_block_requests(
        self: &Arc<Self>,
        submissions: mpsc::Sender<BlockSubmission>,
        pool: &Arc<crate::connection_pool::ConnectionPool>,
        our_peer_idx: Option<PeerIdx>,
        params: &ConsensusParams,
        request: WaitNotarizedBlockRequest,
    ) -> JoinSet<()> {
        let round = request.cur_round;
        let mut pulls = JoinSet::new();
        for peer_idx in params.num_peers().peer_idx_iter() {
            if our_peer_idx.is_some_and(|our| our == peer_idx) {
                // Skip requesting notarized block from yourself. We can't
                // update ourself with something we already have.
                trace!(
                    target: LOG_TARGET,
                    %round,
                    %peer_idx,
                    "Not requesting notarized block from self"
                );
                continue;
            }

            pulls.spawn(
                self.clone().request_peer_notarized_block(
                    submissions.clone(),
                    pool.clone(),
                    request,
                    peer_idx,
                    *params
                        .peers
                        .get(peer_idx.as_usize())
                        .expect("Must have an entry"),
                ),
            );
        }
        pulls
    }

    async fn run_consensus_round_spawn_timeout_vote_tasks(
        &self,
        round_tasks: &mut JoinSet<RoundEvent>,
        our_peer_idx: Option<PeerIdx>,
        round: BlockRound,
        params: &ConsensusParams,
        existing_dummy_votes: VoteSet,
    ) {
        let consensus = self.consensus();
        if let Some(our_peer_idx) = our_peer_idx {
            if !existing_dummy_votes.contains(our_peer_idx) {
                // Pre-sign timeout vote, but release it later
                let dummy_vote = Signed::new_sign(
                    consensus.federation_id(),
                    BlockHeader::new_dummy(round, params),
                    self.get_peer_secret_expect(),
                );

                let demand = RoundDemand::new(self);
                let consensus = consensus.clone();
                round_tasks.spawn({
                    async move {
                        demand.wait_for_timeout_trigger(round).await;
                        let duration = consensus.get_current_round_timeout().await;

                        debug!(
                            target: LOG_TARGET,
                            duration_millis = duration.as_millis(),
                            "Waiting for round timeout"
                        );
                        tokio::time::sleep(duration).await;
                        RoundEvent::VoteSelfTimeout {
                            resp: WaitVoteResponse::Vote { block: dummy_vote },
                            peer_idx: our_peer_idx,
                        }
                    }
                });
            }
        }
    }

    async fn run_consensus_round_spawn_vote_proposal_task(
        &self,
        round_tasks: &mut JoinSet<RoundEvent>,
        our_peer_idx: Option<PeerIdx>,
        round: BlockRound,
        params: &ConsensusParams,
        existing_non_dummy_votes: VoteSet,
    ) {
        if let Some(our_peer_idx) = our_peer_idx {
            if !existing_non_dummy_votes.contains(our_peer_idx)
                && round.leader_idx(params.num_peers()) != our_peer_idx
            {
                let consensus = self.consensus().clone();
                let mut new_proposal_rx = consensus.new_proposal_rx();
                let our_seckey = self.get_peer_secret_expect();
                round_tasks.spawn({
                    async move {
                        loop {
                            if let Some(proposal) = consensus.get_proposal(round).await {
                                let signed = Signed::new_sign(
                                    consensus.federation_id(),
                                    proposal,
                                    our_seckey,
                                );

                                debug!(
                                    target: LOG_TARGET,
                                    block = %proposal.hash(),
                                    "Voting on the current proposal"
                                );
                                return RoundEvent::VoteSelf {
                                    resp: WaitVoteResponse::Vote { block: signed },
                                    peer_idx: our_peer_idx,
                                };
                            }

                            let _ = new_proposal_rx.changed().await;
                        }
                    }
                });
            }
        }
    }

    pub(super) async fn run_consensus_round_loop<
        F: Future<Output = RoundEvent> + Send + 'static,
    >(
        consensus: &Consensus,
        cur_round: BlockRound,
        mut round_tasks: JoinSet<RoundEvent>,
        mut request_blocks: impl FnMut(
            WaitNotarizedBlockRequest,
            mpsc::Sender<BlockSubmission>,
        ) -> JoinSet<()>,
        request_dummy: impl Fn(PeerIdx, PeerPubkey) -> F,
    ) -> WhateverResult<()> {
        let mut current_round_rx = consensus.current_round_with_timeout_rx();
        let mut votes = consensus.new_votes_rx();
        let mut tip = consensus.get_prev_notarized_block(cur_round).await;
        // Keep pull commits behind ready round events, in particular a local
        // proposal already signed on the current tip. Replace both the queue
        // and workers on a tip change so stale submissions cannot leak across.
        let mut start_pulls = |tip: Option<BlockHeader>| {
            let request = WaitNotarizedBlockRequest {
                cur_round,
                min_notarized_round: tip.map(|b| b.round.next_expect()).unwrap_or_default(),
            };
            let (tx, rx) = mpsc::channel(1);
            (request_blocks(request, tx), rx)
        };
        let (mut pulls, mut submissions) = start_pulls(tip);
        let mut pending: Option<(PeerIdx, WaitVoteResponse)> = None;
        loop {
            let event = select! {
                biased;
                result = async { current_round_rx.wait_for(|(round, _)| *round != cur_round).await.map(drop) } => {
                    result.whatever_context("Round watch closed")?;
                    return Ok(());
                }
                Some(event) = round_tasks.join_next(), if !round_tasks.is_empty() => event,
                Some(result) = pulls.join_next(), if !pulls.is_empty() => {
                    result.whatever_context("Block pull failed")?;
                    continue;
                }
                Some((blocks, reply)) = submissions.recv() => {
                    let result = match blocks {
                        PulledBlocks::Live(peer, response) => consensus.process_notarized_block_response(peer, response).await,
                        PulledBlocks::Tentative(history) => consensus.install_tentative_history(history).await,
                    };
                    let _ = reply.send(result);
                    continue;
                }
                result = votes.changed() => {
                    result.whatever_context("Vote watch closed")?;
                    // A late notarization or history install can change the parent
                    // without changing rounds. Only restart pulls at a new tip.
                    let next = consensus.get_prev_notarized_block(cur_round).await;
                    if next != tip {
                        tip = next;
                        (pulls, submissions) = start_pulls(tip);
                        if pending.as_ref().is_some_and(|(_, resp)| resp.block().does_directly_extend(tip)) {
                            let (peer_idx, resp) = pending.take().expect("Matching proposal");
                            if let Err(err) = consensus.process_vote_response(peer_idx, resp).await {
                                warn!(target: LOG_TARGET, %peer_idx, err = %err.fmt_compact(), "Failed to process deferred proposal");
                            }
                        }
                    }
                    continue;
                }
            }.whatever_context("Round logic failed")?;
            trace!(
                target: LOG_TARGET,
                ?event,
                "Consensus round loop event"
            );
            match event {
                RoundEvent::Vote {
                    peer_idx,
                    resp,
                    only_dummy,
                    peer_pubkey,
                } => {
                    let is_dummy = resp.block().is_dummy();
                    if resp.block().round != cur_round || (only_dummy && !is_dummy) {
                        warn!(target: LOG_TARGET, %peer_idx, "Vote does not match request");
                        continue;
                    }
                    // Only the leader can return DoesNotExtend; keep at most
                    // its single proposal while still listening for its timeout.
                    let proposal = resp.is_proposal().then(|| (peer_idx, resp.clone()));
                    match consensus.process_vote_response(peer_idx, resp).await {
                        Ok(()) => {}
                        Err(ProcessVoteError::DoesNotExtend { .. }) => pending = proposal,
                        Err(err) => {
                            warn!(target: LOG_TARGET, %peer_idx, err = %err.fmt_compact(), "Failed to process vote response")
                        }
                    }
                    if !is_dummy {
                        round_tasks.spawn(request_dummy(peer_idx, peer_pubkey));
                    }
                }

                RoundEvent::SkippedProposal(err) => {
                    warn!(target: LOG_TARGET, %cur_round, %err, "Skipping local proposal");
                }
                RoundEvent::VoteSelfProposal { peer_idx, resp } => {
                    if let Err(err) = consensus.process_vote_response(peer_idx, resp).await {
                        warn!(
                            target: LOG_TARGET,
                            %peer_idx,
                            err = %err.fmt_compact(),
                            "Failed to process self-proposal")
                    }
                }

                RoundEvent::VoteSelf { peer_idx, resp } => {
                    if let Err(err) = consensus.process_vote_response(peer_idx, resp).await {
                        warn!(
                            target: LOG_TARGET,
                            %peer_idx,
                            err = %err.fmt_compact(),
                            "Failed to process self-vote")
                    }
                }
                RoundEvent::VoteSelfTimeout { resp, peer_idx } => {
                    debug!(
                        target: LOG_TARGET,
                        "Voting round timeout"
                    );
                    if let Err(err) = consensus.process_vote_response(peer_idx, resp).await {
                        warn!(
                            target: LOG_TARGET,
                            %peer_idx,
                            err = %err.fmt_compact(),
                            "Failed to process vote self-timeout vote")
                    }
                }
            }
        }
    }

    async fn generate_proposal_round_task(
        self: Arc<Self>,
        cur_round: BlockRound,
        our_peer_idx: PeerIdx,
    ) -> RoundEvent {
        let pending_citems = RoundDemand::new(&self)
            .wait_for_proposal_items(cur_round)
            .await;

        debug!(target: LOG_TARGET, %cur_round, items = %pending_citems.len(), "Building new block proposal");
        let (block, payload) = match self.generate_proposal(cur_round, &pending_citems).await {
            Ok(proposal) => proposal,
            Err(err) => return RoundEvent::SkippedProposal(err),
        };

        let seckey = self.get_peer_secret_expect();
        let resp = WaitVoteResponse::Proposal {
            block: Signed::new_sign(self.consensus().federation_id(), block, seckey),
            payload,
        };

        RoundDemand::record_proposal(&self.proposal_cursor, &pending_citems);
        RoundEvent::VoteSelfProposal {
            resp,
            peer_idx: our_peer_idx,
        }
    }

    /// Build an unsigned proposal with a local wall-clock timestamp.
    pub async fn generate_proposal(
        &self,
        round: BlockRound,
        citems: &[CItem],
    ) -> Result<(BlockHeader, BlockPayloadRaw), TimestampError> {
        let consensus = self.consensus();
        let consensus_params = consensus.get_consensus_params(round).await;
        let prev_block = consensus.get_prev_notarized_block(round).await;
        let selected = select_citems(citems);
        let payload = BlockPayloadRaw::from(
            bincode::encode_to_vec(
                &selected,
                bfte_consensus_core::bincode::CONSENSUS_BINCODE_CONFIG,
            )
            .expect("Encoding selected items"),
        );
        let block = BlockHeader::builder()
            .maybe_prev(prev_block)
            .round(round)
            .consensus_params(&consensus_params)
            .payload(&payload)
            .timestamp(Timestamp::now()?)
            .build();
        let certified = WaitNotarizedBlockResponse {
            block: bfte_consensus_core::signed::Notarized::new(
                block,
                (0..bfte_consensus_core::num_peers::MAX_PEERS).map(|idx| {
                    (
                        PeerIdx::new(idx as u8),
                        bfte_consensus_core::Signature::ZERO,
                    )
                }),
            ),
            payload: payload.clone(),
        };
        crate::rpc_bincode::check_message_size(&WaitVoteResponse::Proposal {
            block: Signed {
                inner: block,
                sig: bfte_consensus_core::Signature::ZERO,
            },
            payload: payload.clone(),
        })
        .expect("Local packing must fit complete proposals");
        crate::rpc_bincode::check_message_size(&certified)
            .expect("Local packing must fit complete notarized blocks");
        crate::rpc_bincode::check_message_size(&crate::rpc::GetBlockResponse {
            block: certified.block.clone(),
        })
        .expect("Local packing must fit finalized headers");
        crate::rpc_bincode::check_message_size(&Some(certified))
            .expect("Local packing must fit complete certified history");
        Ok((block, payload))
    }

    async fn request_peer_vote(
        connection_pool: Arc<crate::connection_pool::ConnectionPool>,
        round: BlockRound,
        peer_idx: PeerIdx,
        peer_pubkey: PeerPubkey,
        only_dummy: bool,
    ) -> RoundEvent {
        {
            debug!(
                target: LOG_TARGET,
                %peer_idx,
                %peer_pubkey,
                %only_dummy,
                %round,
                "Requesting vote from peer…"
            );
            || async {
                let mut conn = connection_pool
                    .connect(peer_pubkey)
                    .await
                    .whatever_context("Failed to connect to peer")?;
                trace!(target: LOG_TARGET, %peer_idx, %peer_pubkey, %only_dummy, "Making RPC for vote from peer");
                let resp = conn.rpc_wait_vote(round, only_dummy)
                    .await
                    .whatever_context("Failed wait vote request")?;
                trace!(target: LOG_TARGET, %peer_idx, %peer_pubkey, %only_dummy, "Got vote from peer");
                Ok(RoundEvent::Vote {
                    peer_idx,
                    resp,
                    only_dummy,
                    peer_pubkey,
                })
            }
        }
        .retry(RPC_BACKOFF)
        .notify(|err: &Whatever, dur: Duration| {
            debug!(target:
                LOG_TARGET,
                dur_millis = %dur.as_millis(),
                err = %err.fmt_compact(),
                "Retrying rpc"
            );
        })
        .await
        .expect("Always retry")
    }

    async fn request_peer_notarized_block(
        self: Arc<Self>,
        submissions: mpsc::Sender<BlockSubmission>,
        connection_pool: Arc<crate::connection_pool::ConnectionPool>,
        request: WaitNotarizedBlockRequest,
        peer_idx: PeerIdx,
        peer_pubkey: PeerPubkey,
    ) {
        let round = request.cur_round;
        debug!(
            target: LOG_TARGET,
            %peer_idx,
            %peer_pubkey,
            %round,
            "Requesting notarized block from peer…"
        );
        {
            || async {
                let mut conn = connection_pool
                    .connect(peer_pubkey)
                    .await
                    .whatever_context("Failed to connect to peer")?;
                let resp = conn
                    .rpc_wait_notarized_block(round, request.min_notarized_round)
                    .await
                    .whatever_context("Notarized block rpc failed")?;
                Self::process_block_pull(
                    self.consensus(),
                    &self.history_recovery,
                    &submissions,
                    peer_idx,
                    resp,
                    |request| {
                        let mut conn = conn.clone();
                        async move { conn.rpc_get_history_block(request).await }
                    },
                )
                .await
                .whatever_context("Notarized pull failed")?;
                Ok(())
            }
        }
        .retry(RPC_BACKOFF)
        .notify(|err: &Whatever, dur: Duration| {
            debug!(target:
                LOG_TARGET,
                dur_millis = %dur.as_millis(),
                err = %err.fmt_compact(),
                "Retrying rpc"
            );
        })
        .await
        .expect("Always retry")
    }
}

#[derive(Debug)]
pub(crate) enum RoundEvent {
    /// Vote response from one of the peers, or ourselves
    Vote {
        resp: WaitVoteResponse,

        only_dummy: bool,
        peer_idx: PeerIdx,
        peer_pubkey: PeerPubkey,
    },
    /// No usable proposal timestamp this round.
    SkippedProposal(TimestampError),
    /// Our own proposal
    VoteSelfProposal {
        resp: WaitVoteResponse,

        peer_idx: PeerIdx,
    },
    /// Our own vote for someone's proposal
    VoteSelf {
        resp: WaitVoteResponse,

        peer_idx: PeerIdx,
    },
    /// Our own dummy (timeout) vote
    VoteSelfTimeout {
        resp: WaitVoteResponse,
        peer_idx: PeerIdx,
    },
}

/// A worker waits for the driver's commit before fetching ancestors or
/// retrying.
pub(super) type BlockSubmission = (
    PulledBlocks,
    oneshot::Sender<Result<(), ProcessNotarizedBlockError>>,
);

/// A live peer response or the complete authenticated ancestry of a newer tip.
pub(super) enum PulledBlocks {
    Live(PeerIdx, WaitNotarizedBlockResponse),
    Tentative(Vec<WaitNotarizedBlockResponse>),
}

impl PulledBlocks {
    pub(super) async fn submit(
        self,
        submissions: &mpsc::Sender<BlockSubmission>,
    ) -> WhateverResult<Result<(), ProcessNotarizedBlockError>> {
        let (tx, rx) = oneshot::channel();
        if submissions.send((self, tx)).await.is_err() {
            snafu::whatever!("Pull queue closed");
        }
        rx.await.whatever_context("Round ended before pull commit")
    }
}
