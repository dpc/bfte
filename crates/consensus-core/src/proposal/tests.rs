use super::*;
use crate::Signature;
use crate::bincode::CONSENSUS_BINCODE_CONFIG;
use crate::block::{BlockHeader, BlockPayloadRaw};
use crate::citem::transaction::{Transaction, TransactionSignature, TransactionUnsigned};
use crate::citem::{InputRaw, OutputRaw};
use crate::consensus_params::ConsensusParams;
use crate::msg::{WaitNotarizedBlockResponse, WaitVoteResponse};
use crate::peer::PeerIdx;
use crate::signed::{Notarized, Signed};

fn item(bytes: usize) -> CItem {
    CItem::PeerCItem(ModuleDyn::new(
        ModuleId::new(u32::MAX),
        CItemRaw(vec![42; bytes].into()),
    ))
}

#[test]
fn complete_wire_forms_at_payload_boundary() {
    let header = BlockHeader::new_dummy(u64::MAX.into(), &ConsensusParams::new_test_dummy());
    assert_eq!(rpc_encoded_len(&header), 128);
    for bytes in [
        0,
        250,
        251,
        65535,
        65536,
        PROPOSAL_PAYLOAD_BYTES_LIMIT,
        PROPOSAL_PAYLOAD_BYTES_LIMIT + 1,
    ] {
        let payload = BlockPayloadRaw::from(vec![0; bytes]);
        let certified = WaitNotarizedBlockResponse {
            block: Notarized::new(
                header,
                (0..MAX_PEERS).map(|idx| (PeerIdx::new(idx as u8), Signature::ZERO)),
            ),
            payload: payload.clone(),
        };
        let proposal = WaitVoteResponse::Proposal {
            block: Signed {
                inner: header,
                sig: Signature::ZERO,
            },
            payload,
        };
        let history = Some(certified.clone());
        assert!(rpc_encoded_len(&proposal) <= rpc_encoded_len(&history));
        assert!(rpc_encoded_len(&certified) < rpc_encoded_len(&history));
        assert!(rpc_encoded_len(&certified.block) < RPC_MESSAGE_BYTES_LIMIT);
        assert_eq!(
            rpc_encoded_len(&history) <= RPC_MESSAGE_BYTES_LIMIT,
            bytes <= PROPOSAL_PAYLOAD_BYTES_LIMIT
        );
        if bytes == PROPOSAL_PAYLOAD_BYTES_LIMIT {
            assert_eq!(rpc_encoded_len(&history), RPC_MESSAGE_BYTES_LIMIT);
        }
    }
}

#[test]
fn packing_preserves_order_and_defers_without_mutation() {
    let pending = vec![
        item(RPC_MESSAGE_BYTES_LIMIT),
        item(600_000),
        item(600_000),
        item(42),
    ];
    let selected = select_citems(&pending);
    assert_eq!(selected.len(), 2);
    assert!(std::ptr::eq(selected[0], &pending[1]));
    assert!(std::ptr::eq(selected[1], &pending[3]));
    let payload = bincode::encode_to_vec(&selected, CONSENSUS_BINCODE_CONFIG).unwrap();
    assert!(payload.len() <= PROPOSAL_PAYLOAD_BYTES_LIMIT);
    assert_eq!(pending.len(), 4);
    assert!(check_citem(&pending[0]).is_err());
    assert!(check_citem(&pending[2]).is_ok());
    assert_eq!(select_citems([&pending[0], &pending[2]]).len(), 1);
}

#[test]
fn vector_prefix_and_single_item_admission_boundaries() {
    let empty_item_bytes = rpc_encoded_len(&item(0));
    let overhead = empty_item_bytes + 4 + 1;
    let max_raw = PROPOSAL_PAYLOAD_BYTES_LIMIT - overhead;
    assert!(check_citem(&item(max_raw)).is_ok());
    assert!(check_citem(&item(max_raw + 1)).is_err());
    for count in [250, 251, 65535, 65536] {
        let items: Vec<_> = (0..count).map(|_| item(0)).collect();
        let selected = select_citems(&items);
        assert_eq!(selected.len(), count);
        assert!(
            bincode::encode_to_vec(&selected, CONSENSUS_BINCODE_CONFIG)
                .unwrap()
                .len()
                <= PROPOSAL_PAYLOAD_BYTES_LIMIT
        );
    }
}

#[test]
fn transactions_are_indivisible() {
    let tx = CItem::Transaction(Transaction {
        inner: TransactionUnsigned {
            nonce: Default::default(),
            inputs: vec![ModuleDyn::new(
                ModuleId::new(1),
                InputRaw(vec![1; 300_000].into()),
            )],
            outputs: vec![ModuleDyn::new(
                ModuleId::new(2),
                OutputRaw(vec![2; 300_000].into()),
            )],
        },
        signature: TransactionSignature::ZERO,
    });
    let first = item(600_000);
    assert!(check_citem(&tx).is_ok());
    let selected = select_citems([&first, &tx]);
    assert_eq!(selected.len(), 1);
    assert!(std::ptr::eq(selected[0], &first));
    let selected = select_citems([&tx, &first]);
    assert_eq!(selected.len(), 1);
    assert!(std::ptr::eq(selected[0], &tx));
}
