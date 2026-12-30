use bfte_consensus::consensus::Consensus;
use bfte_consensus_core::msg::{
    HistoryBlockRequest, WaitFinalityVoteRequest, WaitFinalityVoteResponse,
    WaitNotarizedBlockRequest, WaitNotarizedBlockResponse, WaitVoteRequest, WaitVoteResponse,
};
use bfte_consensus_core::signed::Signed;
use bfte_util_error::{ResultExt as _, Whatever, whatever2};
use iroh_dpc_rpc::{DpcRpc, HelloOutcome, RpcRead, RpcResult, RpcWrite};
use snafu::ResultExt as _;
use tracing::{Level, instrument, trace};

use crate::handle::{NodeHandle, NodeRefResultExt as _};
use crate::peer_address::AddressUpdate;
use crate::rpc::{
    GetBlockRequest, GetBlockResponse, GetConsensusVersionRequest, GetPeerAddressRequest,
    GetPeerAddressResponse, HelloRequest, HelloResponse, RPC_ID_GET_BLOCK,
    RPC_ID_GET_CONSENSUS_PARAMS, RPC_ID_GET_HISTORY_BLOCK, RPC_ID_GET_PEER_ADDR_UPDATE,
    RPC_ID_HELLO, RPC_ID_PUSH_PEER_ADDR_UPDATE, RPC_ID_WAIT_FINALITY_VOTE,
    RPC_ID_WAIT_NOTARIZED_BLOCK, RPC_ID_WAIT_VOTE,
};
use crate::rpc_bincode::{ReadMessageBounded as _, WriteMessageBounded as _};

const LOG_TARGET: &str = "bfte::node::rpc::server";

#[derive(Clone)]
pub(crate) struct RpcServer {
    handle: NodeHandle,
}

impl RpcServer {
    pub fn new(handle: NodeHandle) -> Self {
        Self { handle }
    }

    pub fn into_iroh_protocol_handler(self) -> impl iroh::protocol::ProtocolHandler {
        DpcRpc::builder(self)
            .handler_hello(RPC_ID_HELLO, Self::handle_hello_outcome)
            .handler(RPC_ID_HELLO, Self::handle_hello)
            .handler(RPC_ID_WAIT_VOTE, Self::handle_wait_vote)
            .handler(RPC_ID_WAIT_FINALITY_VOTE, Self::handle_wait_finality_vote)
            .handler(
                RPC_ID_WAIT_NOTARIZED_BLOCK,
                Self::handle_wait_notarized_block,
            )
            .handler(
                RPC_ID_PUSH_PEER_ADDR_UPDATE,
                Self::handle_push_peer_addr_update,
            )
            .handler(
                RPC_ID_GET_PEER_ADDR_UPDATE,
                Self::handle_get_peer_addr_update,
            )
            .handler(
                RPC_ID_GET_CONSENSUS_PARAMS,
                Self::handle_get_consensus_params,
            )
            .handler(RPC_ID_GET_BLOCK, Self::handle_get_block)
            .handler(RPC_ID_GET_HISTORY_BLOCK, Self::handle_get_history_block)
            .build()
    }

    async fn handle_get_history_block(
        self,
        mut send: RpcWrite,
        mut recv: RpcRead,
    ) -> RpcResult<()> {
        let request: HistoryBlockRequest = recv.read_message_bounded().await?;
        let node_ref = self.handle.node_ref().into_boxed()?;
        let response = node_ref.consensus().get_history_block(request).await;
        send.write_message_bounded(&response).await?;
        Ok(())
    }

    async fn handle_hello(self, send: RpcWrite, recv: RpcRead) -> RpcResult<()> {
        self.handle_hello_outcome(send, recv).await?;
        Ok(())
    }
    async fn handle_hello_outcome(
        self,
        mut send: RpcWrite,
        mut recv: RpcRead,
    ) -> RpcResult<HelloOutcome> {
        let req: HelloRequest = recv.read_message_bounded().await?;

        let node_ref = &self.handle.node_ref().into_boxed()?;

        // Get our federation ID
        let consensus = node_ref.consensus();
        let our_federation_id = consensus.federation_id();

        // Compare federation IDs
        if our_federation_id != req.federation_id {
            whatever2!("Federation id does not match").boxed()?;
        }

        let response = HelloResponse {
            status: HelloResponse::STATUS_MATCH,
        };
        send.write_message_bounded(&response).await?;
        Ok(HelloOutcome::Promote)
    }

    #[instrument(
        target = LOG_TARGET,
        skip_all,
        ret(level = Level::TRACE)
    )]
    async fn handle_wait_vote(self, mut send: RpcWrite, mut recv: RpcRead) -> RpcResult<()> {
        let req = recv.read_message_bounded::<WaitVoteRequest>().await?;

        let req_round = req.round;
        let node_ref = &self.handle.node_ref().into_boxed()?;

        let Some(peer_pubkey) = node_ref.peer_pubkey() else {
            return whatever2!("Peer pubkey not set yet")
                .boxed()
                .map_err(Into::into);
        };

        let consensus = node_ref.consensus();
        let mut cur_round_rx = consensus.current_round_with_timeout_rx();

        // We can't respond with a vote until we reached or passed a given round
        cur_round_rx
            .wait_for(|(cur_round, _)| req_round <= *cur_round)
            .await
            .whatever_boxed_context("Shutting down")?;

        let req_round_params = consensus.get_round_params(req_round).await;

        let Some(peer_idx) = req_round_params.find_peer_idx(peer_pubkey) else {
            return whatever2!("Not participating in this round")
                .boxed()
                .map_err(Into::into);
        };

        let mut new_votes_rx = consensus.new_votes_rx();

        let resp = loop {
            if let Some(resp) = consensus
                .get_vote(req_round, &req_round_params, peer_idx)
                .await
            {
                if !req.only_dummy || resp.block().is_dummy() {
                    break resp;
                }
            }

            if req_round < cur_round_rx.borrow().0 {
                // We either have a non-dummy vote and consensus, while request
                // was for dummy only, in which case we are not going to produce
                // any response ever, or we might have deleted old dummy votes
                // altogether.
                //
                // In any case, fail the request, and the requester should
                // figure out everything via notarized block request anyway.
                //
                // TODO: make a propoper response case? There's probably no
                // reason to send anything back anyway?
                whatever2!("Not available").boxed()?;
            }

            trace!(target: LOG_TARGET, "Waiting for more rounds or votes");
            tokio::select! {
                result = cur_round_rx.changed() => result,
                result = new_votes_rx.changed() => result,
            }
            .whatever_boxed_context("Shutting down")?;
            trace!(target: LOG_TARGET, "Got more rounds or votes");
        };

        send.write_message_bounded::<WaitVoteResponse>(&resp)
            .await?;
        Ok(())
    }

    #[instrument(
        target = LOG_TARGET,
        skip_all,
        ret(level = Level::TRACE)
    )]
    async fn handle_wait_finality_vote(
        self,
        mut send: RpcWrite,
        mut recv: RpcRead,
    ) -> RpcResult<()> {
        let req = recv
            .read_message_bounded::<WaitFinalityVoteRequest>()
            .await?;

        let node_ref = &self.handle.node_ref().into_boxed()?;
        let consensus = node_ref.consensus();
        let mut changed = consensus.new_votes_rx();
        let mut stopped = std::pin::pin!(send.stopped());
        loop {
            let (response, missing_bridge) = consensus.finality_evidence(req).await;
            if !response.updates.is_empty() || !response.certificates.is_empty() {
                send.write_message_bounded::<WaitFinalityVoteResponse>(&response)
                    .await?;
                break;
            }
            if missing_bridge {
                return whatever2!(
                    "Missing finality bridge within authenticated membership horizon"
                )
                .boxed()
                .map_err(Into::into);
            }
            // Request EOF is normal. Only the response stream tells us when
            // the caller has abandoned this poll or the connection is lost.
            tokio::select! {
                biased;
                _ = &mut stopped => return Ok(()),
                result = changed.changed() => result
                    .whatever_context::<_, Whatever>("Shutting down")
                    .boxed()?,
            }
        }
        Ok(())
    }

    #[instrument(
        target = LOG_TARGET,
        skip_all,
        ret(level = Level::TRACE)
    )]

    async fn handle_wait_notarized_block(
        self,
        mut send: RpcWrite,
        mut recv: RpcRead,
    ) -> RpcResult<()> {
        let req = recv
            .read_message_bounded::<WaitNotarizedBlockRequest>()
            .await?;

        let node_ref = &self.handle.node_ref().into_boxed()?;
        let resp = Self::wait_notarized_block(node_ref.consensus(), req).await?;

        send.write_message_bounded::<WaitNotarizedBlockResponse>(&resp)
            .await?;
        Ok(())
    }

    /// Wait for the response predicate, including late certificates in skipped
    /// rounds.
    pub(super) async fn wait_notarized_block(
        consensus: &Consensus,
        req: WaitNotarizedBlockRequest,
    ) -> RpcResult<WaitNotarizedBlockResponse> {
        let min_notarized_round = req.min_notarized_round;

        let mut cur_round_rx = consensus.current_round_with_timeout_rx();
        // Subscribe before querying so a commit between query and wait stays
        // visible.
        let mut new_votes_rx = consensus.new_votes_rx();

        // We can't respond with a vote until we reached or passed a given round
        cur_round_rx
            .wait_for(|(cur_round, _)| min_notarized_round <= *cur_round)
            .await
            .whatever_boxed_context("Shutting down")?;

        loop {
            if let Some(resp) = consensus.get_notarized_block_resp(req).await {
                return Ok(resp);
            }

            trace!(target: LOG_TARGET, "Waiting for more rounds or votes");
            tokio::select! {
                result = cur_round_rx.changed() => result,
                result = new_votes_rx.changed() => result,
            }
            .whatever_boxed_context("Shutting down")?;
            trace!(target: LOG_TARGET, "Got more rounds or votes");
        }
    }

    #[instrument(
        target = LOG_TARGET,
        skip_all,
        ret(level = Level::TRACE)
    )]
    async fn handle_push_peer_addr_update(
        self,
        _send: RpcWrite,
        mut recv: RpcRead,
    ) -> RpcResult<()> {
        let update: Signed<AddressUpdate> = recv.read_message_bounded().await?;

        let node_ref = &self.handle.node_ref().into_boxed()?;

        crate::connection_pool::ConnectionPool::handle_address_update_static(node_ref.db(), update)
            .await
            .boxed()?;
        Ok(())
    }

    #[instrument(
        target = LOG_TARGET,
        skip_all,
        ret(level = Level::TRACE)
    )]
    async fn handle_get_peer_addr_update(
        self,
        mut send: RpcWrite,
        mut recv: RpcRead,
    ) -> RpcResult<()> {
        let req: GetPeerAddressRequest = recv.read_message_bounded().await?;

        let node_ref = &self.handle.node_ref().into_boxed()?;

        let update = crate::connection_pool::ConnectionPool::get_peer_addr_static(
            node_ref.db(),
            req.peer_pubkey,
        )
        .await;

        send.write_message_bounded(&GetPeerAddressResponse { update })
            .await?;

        Ok(())
    }

    #[instrument(
        target = LOG_TARGET,
        skip_all,
        ret(level = Level::TRACE)
    )]
    async fn handle_get_consensus_params(
        self,
        mut send: RpcWrite,
        mut recv: RpcRead,
    ) -> RpcResult<()> {
        let req: GetConsensusVersionRequest = recv.read_message_bounded().await?;

        let node_ref = &self.handle.node_ref().into_boxed()?;

        let consensus = node_ref.consensus();
        let consensus_params = consensus.get_consensus_params(req.round).await;

        let raw = consensus_params.to_raw();
        let out_hash = send.write_message_bao(&raw.as_inner_slice()).await?;

        assert_eq!(out_hash.as_bytes(), &raw.hash().to_bytes());

        Ok(())
    }

    #[instrument(
        target = LOG_TARGET,
        skip_all,
        ret(level = Level::TRACE)
    )]
    async fn handle_get_block(self, mut send: RpcWrite, mut recv: RpcRead) -> RpcResult<()> {
        let req = recv.read_message_bounded::<GetBlockRequest>().await?;

        let node_ref = &self.handle.node_ref().into_boxed()?;

        let consensus = node_ref.consensus();
        if let Some(block) = consensus.get_finalized_block(req.round).await {
            send.write_message_bounded::<GetBlockResponse>(&GetBlockResponse { block })
                .await?;
        }

        Ok(())
    }
}
