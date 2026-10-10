//! Bound typed RPC decoding before allocating peer-declared containers.
//!
//! The pinned transport bounds raw frames to 1,000,000 bytes, but its typed
//! decoder permits 4 GiB allocation claims. Keep its wire format and framing,
//! while applying our own allocation limit and preflighting outgoing sizes.

use bfte_consensus_core::bincode::{RPC_BINCODE_CONFIG, RPC_MESSAGE_BYTES_LIMIT, rpc_encoded_len};
use bfte_util_bincode::decode_whole;
use bincode::{Decode, Encode};
use iroh_dpc_rpc::{
    RpcExt as _, RpcId, RpcRead, RpcReadError, RpcReadResult, RpcResult, RpcWrite, RpcWriteError,
    RpcWriteResult,
};

pub(crate) fn decode_message<T: Decode<()>>(bytes: &[u8]) -> RpcReadResult<T> {
    if RPC_MESSAGE_BYTES_LIMIT < bytes.len() {
        return Err(RpcReadError::ReadLen {
            len: u32::try_from(bytes.len()).unwrap_or(u32::MAX),
            limit: RPC_MESSAGE_BYTES_LIMIT as u32,
        });
    }
    decode_whole(bytes, RPC_BINCODE_CONFIG).map_err(|source| RpcReadError::Decoding {
        source: Box::new(source),
    })
}

pub(crate) fn check_message_size<T: Encode>(message: &T) -> RpcWriteResult<()> {
    let len = rpc_encoded_len(message);
    if RPC_MESSAGE_BYTES_LIMIT < len {
        return Err(RpcWriteError::WriteLen {
            len: u32::try_from(len).unwrap_or(u32::MAX),
            limit: RPC_MESSAGE_BYTES_LIMIT as u32,
        });
    }
    Ok(())
}

/// Read bounded raw framing, then decode with a bounded allocation budget.
#[async_trait::async_trait]
pub(crate) trait ReadMessageBounded {
    async fn read_message_bounded<T: Decode<()> + Send>(&mut self) -> RpcReadResult<T>;
}

#[async_trait::async_trait]
impl ReadMessageBounded for RpcRead {
    async fn read_message_bounded<T: Decode<()> + Send>(&mut self) -> RpcReadResult<T> {
        decode_message(&self.read_message_raw().await?)
    }
}

/// Reject oversized messages before the dependency allocates its encode buffer.
#[async_trait::async_trait]
pub(crate) trait WriteMessageBounded {
    async fn write_message_bounded<T: Encode + Sync>(&mut self, value: &T) -> RpcWriteResult<()>;
}

#[async_trait::async_trait]
impl WriteMessageBounded for RpcWrite {
    async fn write_message_bounded<T: Encode + Sync>(&mut self, value: &T) -> RpcWriteResult<()> {
        check_message_size(value)?;
        self.write_message_bincode(value).await
    }
}

/// Use bounded typed messages in both directions of ordinary node RPCs.
#[async_trait::async_trait]
pub(crate) trait RequestResponseBounded {
    async fn make_request_response_bincode<Req, Resp>(
        &mut self,
        rpc_id: impl Into<RpcId> + Send,
        request: Req,
    ) -> RpcResult<Resp>
    where
        Req: Encode + Send + Sync + 'static,
        Resp: Decode<()> + Send;
}

#[async_trait::async_trait]
impl RequestResponseBounded for iroh::endpoint::Connection {
    async fn make_request_response_bincode<Req, Resp>(
        &mut self,
        rpc_id: impl Into<RpcId> + Send,
        request: Req,
    ) -> RpcResult<Resp>
    where
        Req: Encode + Send + Sync + 'static,
        Resp: Decode<()> + Send,
    {
        self.make_rpc_raw(rpc_id, |mut writer, mut reader| async move {
            writer.write_message_bounded(&request).await?;
            Ok(reader.read_message_bounded().await?)
        })
        .await
    }
}
