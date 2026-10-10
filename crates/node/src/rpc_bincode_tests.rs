use bfte_consensus_core::bincode::{
    RPC_BINCODE_CONFIG, RPC_DECODE_BYTES_LIMIT, RPC_MESSAGE_BYTES_LIMIT,
};
use bfte_consensus_core::block::BlockPayloadRaw;
use bincode::error::DecodeError;
use iroh_dpc_rpc::{RpcReadError, RpcWriteError};

use crate::rpc_bincode::{check_message_size, decode_message};

#[test]
fn peer_declared_allocations_are_rejected_before_payload_read() {
    let claimed = (RPC_DECODE_BYTES_LIMIT as u64) + 1;
    let bytes = bincode::encode_to_vec(claimed, RPC_BINCODE_CONFIG).unwrap();
    let error = decode_message::<BlockPayloadRaw>(&bytes).unwrap_err();
    let RpcReadError::Decoding { source } = error else {
        panic!("Expected bounded decoder rejection");
    };
    assert!(matches!(
        source.downcast_ref::<DecodeError>(),
        Some(DecodeError::LimitExceeded)
    ));
}

#[test]
fn message_limits_preserve_wire_format_and_reject_oversized_frames() {
    let message = BlockPayloadRaw::from(vec![7; RPC_MESSAGE_BYTES_LIMIT - 32]);
    check_message_size(&message).unwrap();
    let bytes = bincode::encode_to_vec(&message, RPC_BINCODE_CONFIG).unwrap();
    let legacy =
        bincode::encode_to_vec(&message, iroh_dpc_rpc::bincode::STD_BINCODE_CONFIG).unwrap();
    assert_eq!(bytes, legacy);
    assert_eq!(decode_message::<BlockPayloadRaw>(&bytes).unwrap(), message);
    let mut trailing = bytes;
    trailing.push(0);
    assert!(decode_message::<BlockPayloadRaw>(&trailing).is_err());
    let oversized = vec![0_u8; RPC_MESSAGE_BYTES_LIMIT + 1];
    assert!(matches!(
        check_message_size(&oversized),
        Err(RpcWriteError::WriteLen { .. })
    ));
    assert!(matches!(
        decode_message::<BlockPayloadRaw>(&oversized),
        Err(RpcReadError::ReadLen { .. })
    ));
}
