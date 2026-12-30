use bfte_consensus_core::block::{BlockHash, BlockHeader, BlockRound};
use bfte_consensus_core::consensus_params::{
    ConsensusParamsHash, ConsensusParamsLen, ConsensusParamsRaw,
};
use bfte_consensus_core::federation_id::FederationId;
use bfte_consensus_core::msg::{
    HistoryBlockRequest, WaitFinalityVoteRequest, WaitFinalityVoteResponse,
    WaitNotarizedBlockRequest, WaitNotarizedBlockResponse, WaitVoteRequest, WaitVoteResponse,
};
use bfte_consensus_core::peer::PeerPubkey;
use bfte_consensus_core::signed::{Notarized, Signed};
use bfte_consensus_core::ver::ConsensusVersion;
use bfte_util_error::WhateverResult;
use bincode::{Decode, Encode};
use iroh_dpc_rpc::RpcExt as _;
use snafu::{ResultExt as _, whatever};

use crate::peer_address::AddressUpdate;
use crate::rpc_bincode::{RequestResponseBounded as _, WriteMessageBounded as _};

/// Extension trait for RPC client methods on `iroh::endpoint::Connection`
#[async_trait::async_trait]
pub trait ClientRpcExt {
    /// Fetch one certified target or ancestor within bounded frame/decode
    /// limits.
    async fn rpc_get_history_block(
        &mut self,
        request: HistoryBlockRequest,
    ) -> WhateverResult<Option<WaitNotarizedBlockResponse>>;
    async fn rpc_get_block(&mut self, round: BlockRound) -> WhateverResult<Notarized<BlockHeader>>;

    async fn rpc_get_block_hashed(
        &mut self,
        round: BlockRound,
        block_hash: BlockHash,
    ) -> WhateverResult<Notarized<BlockHeader>>;

    async fn rpc_get_consensus_params(
        &mut self,
        round: BlockRound,
        consensus_params_hash: ConsensusParamsHash,
        consensus_params_len: ConsensusParamsLen,
    ) -> WhateverResult<ConsensusParamsRaw>;

    async fn rpc_get_peer_address(
        &mut self,
        peer_pubkey: PeerPubkey,
    ) -> WhateverResult<Option<Signed<AddressUpdate>>>;

    async fn rpc_wait_finality_vote(
        &mut self,
        federation_id: FederationId,
        peer_pubkey: PeerPubkey,
        request: WaitFinalityVoteRequest,
    ) -> WhateverResult<WaitFinalityVoteResponse>;

    async fn rpc_hello(&mut self, federation_id: FederationId) -> WhateverResult<HelloResponse>;

    async fn rpc_wait_vote(
        &mut self,
        round: BlockRound,
        only_dummy: bool,
    ) -> WhateverResult<WaitVoteResponse>;

    async fn rpc_wait_notarized_block(
        &mut self,
        cur_round: BlockRound,
        min_notarized_round: BlockRound,
    ) -> WhateverResult<WaitNotarizedBlockResponse>;
}

#[async_trait::async_trait]
impl ClientRpcExt for iroh::endpoint::Connection {
    async fn rpc_get_history_block(
        &mut self,
        request: HistoryBlockRequest,
    ) -> WhateverResult<Option<WaitNotarizedBlockResponse>> {
        let response: Option<WaitNotarizedBlockResponse> = self
            .make_request_response_bincode(RPC_ID_GET_HISTORY_BLOCK, request)
            .await
            .whatever_context("Failed history block request")?;
        if let Some(response) = &response {
            let matches = match request {
                HistoryBlockRequest::Round(round) => response.block.round == round,
                HistoryBlockRequest::Hash(hash) => response.block.hash() == hash,
            };
            if !matches {
                whatever!("History response does not match requested target or parent");
            }
        }
        Ok(response)
    }
    async fn rpc_get_block(&mut self, round: BlockRound) -> WhateverResult<Notarized<BlockHeader>> {
        let resp: Notarized<BlockHeader> = self
            .make_request_response_bincode(RPC_ID_GET_BLOCK, GetBlockRequest { round })
            .await
            .whatever_context("Failed request get_block")?;

        if resp.round != round {
            whatever!(
                "Mismatched round block from peer: {} != {}",
                resp.round,
                round
            );
        }

        Ok(resp)
    }

    async fn rpc_get_block_hashed(
        &mut self,
        round: BlockRound,
        block_hash: BlockHash,
    ) -> WhateverResult<Notarized<BlockHeader>> {
        let resp = self.rpc_get_block(round).await?;

        if resp.hash() != block_hash {
            whatever!("Mismatched hash block from peer");
        }

        Ok(resp)
    }

    async fn rpc_get_consensus_params(
        &mut self,
        round: BlockRound,
        consensus_params_hash: ConsensusParamsHash,
        consensus_params_len: ConsensusParamsLen,
    ) -> WhateverResult<ConsensusParamsRaw> {
        self.make_rpc_raw(
            RPC_ID_GET_CONSENSUS_PARAMS,
            move |mut w, mut r| async move {
                w.write_message_bounded(&GetConsensusParamsRequest { round })
                    .await?;
                let resp = r
                    .read_message_bao(
                        consensus_params_len.into(),
                        consensus_params_hash.to_bytes().into(),
                    )
                    .await?;

                Ok(ConsensusParamsRaw::from(resp))
            },
        )
        .await
        .whatever_context("Failed request get_consensus_params")
    }

    async fn rpc_get_peer_address(
        &mut self,
        peer_pubkey: PeerPubkey,
    ) -> WhateverResult<Option<Signed<AddressUpdate>>> {
        let resp: GetPeerAddressResponse = self
            .make_request_response_bincode(
                RPC_ID_GET_PEER_ADDR_UPDATE,
                GetPeerAddressRequest { peer_pubkey },
            )
            .await
            .whatever_context("Failed request get_peer_address")?;

        if let Some(update) = resp.update {
            if update.inner.peer_pubkey != peer_pubkey {
                whatever!("Mismatched peer_pubkey");
            }
            update
                .verify_sig_peer_pubkey((), peer_pubkey)
                .whatever_context("Invalid address update signature")?;

            return Ok(Some(update));
        }

        Ok(None)
    }

    async fn rpc_wait_finality_vote(
        &mut self,
        federation_id: FederationId,
        peer_pubkey: PeerPubkey,
        request: WaitFinalityVoteRequest,
    ) -> WhateverResult<WaitFinalityVoteResponse> {
        let resp: WaitFinalityVoteResponse = self
            .make_request_response_bincode(RPC_ID_WAIT_FINALITY_VOTE, request)
            .await
            .whatever_context("Failed wait finality vote request")?;

        for vote in &resp.updates {
            vote.verify_sig_peer_pubkey(federation_id, peer_pubkey)
                .whatever_context("Invalid finality signature")?;
        }

        Ok(resp)
    }

    async fn rpc_hello(&mut self, federation_id: FederationId) -> WhateverResult<HelloResponse> {
        let request = HelloRequest { federation_id };
        let response: HelloResponse = self
            .make_request_response_bincode(RPC_ID_HELLO, request)
            .await
            .whatever_context("Failed hello request")?;

        Ok(response)
    }

    async fn rpc_wait_vote(
        &mut self,
        round: BlockRound,
        only_dummy: bool,
    ) -> WhateverResult<WaitVoteResponse> {
        let request = WaitVoteRequest { round, only_dummy };
        let response: WaitVoteResponse = self
            .make_request_response_bincode(RPC_ID_WAIT_VOTE, request)
            .await
            .whatever_context("Failed wait vote request")?;

        Ok(response)
    }

    async fn rpc_wait_notarized_block(
        &mut self,
        cur_round: BlockRound,
        min_notarized_round: BlockRound,
    ) -> WhateverResult<WaitNotarizedBlockResponse> {
        let request = WaitNotarizedBlockRequest {
            cur_round,
            min_notarized_round,
        };
        let response: WaitNotarizedBlockResponse = self
            .make_request_response_bincode(RPC_ID_WAIT_NOTARIZED_BLOCK, request)
            .await
            .whatever_context("Failed wait notarized block request")?;

        Ok(response)
    }
}

pub const RPC_ID_HELLO: u16 = 0x00;

#[derive(Decode, Encode, Clone, Copy, PartialEq, Eq)]
pub struct HelloRequest {
    pub federation_id: FederationId,
}

#[derive(Decode, Encode, Clone, Copy, PartialEq, Eq)]
pub struct HelloResponse {
    pub status: u8,
}

impl HelloResponse {
    pub const STATUS_MATCH: u8 = 0;
}

// Consensus
pub const RPC_ID_WAIT_VOTE: u16 = 0x11;
pub const RPC_ID_WAIT_NOTARIZED_BLOCK: u16 = 0x12;
pub const RPC_ID_WAIT_FINALITY_VOTE: u16 = 0x13;

// Other
pub const RPC_ID_PUSH_PEER_ADDR_UPDATE: u16 = 0x20;
pub const RPC_ID_GET_PEER_ADDR_UPDATE: u16 = 0x21;
pub const RPC_ID_GET_BLOCK: u16 = 0x23;
pub const RPC_ID_GET_CONSENSUS_PARAMS: u16 = 0x24;
/// Fetch a retained target or hash-addressed ancestor without waiting.
pub const RPC_ID_GET_HISTORY_BLOCK: u16 = 0x25;

/// Wait for the peer vote on the block in the round
#[derive(Decode, Encode, Clone, Copy, PartialEq, Eq)]
pub struct GetBlockRequest {
    pub round: BlockRound,
}

#[derive(Decode, Encode, Clone)]
pub struct GetBlockResponse {
    pub block: Notarized<BlockHeader>,
}

/// Wait for the peer vote on the block in the round
#[derive(Decode, Encode, Clone, Copy, PartialEq, Eq)]
pub struct GetConsensusVersionRequest {
    pub round: BlockRound,
}
/// Wait for the peer vote on the block in the round
#[derive(Decode, Encode, Clone, Copy, PartialEq, Eq)]
#[expect(
    dead_code,
    reason = "Retain the existing response schema during dependency refresh"
)]
pub struct GetConsensusVersionResponse {
    pub consensus_version: ConsensusVersion,
}

/// Wait for the peer vote on the block in the round
#[derive(Decode, Encode, Clone, Copy, PartialEq, Eq)]
pub struct GetConsensusParamsRequest {
    pub round: BlockRound,
}

/// Wait for the peer vote on the block in the round
#[derive(Decode, Encode, Clone, Copy, PartialEq, Eq)]
pub struct GetPeerAddressRequest {
    pub peer_pubkey: PeerPubkey,
}

/// Wait for the peer vote on the block in the round
#[derive(Decode, Encode, Clone)]
pub struct GetPeerAddressResponse {
    pub update: Option<Signed<AddressUpdate>>,
}
