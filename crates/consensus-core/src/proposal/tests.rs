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
fn single_item_admission_boundary() {
    let empty_item_bytes = rpc_encoded_len(&item(0));
    let overhead = empty_item_bytes + 4 + 1;
    let max_raw = PROPOSAL_PAYLOAD_BYTES_LIMIT - overhead;
    assert!(check_citem(&item(max_raw)).is_ok());
    assert!(check_citem(&item(max_raw + 1)).is_err());
}

#[test]
fn vector_prefix_growth_counts_against_payload_budget() {
    let len = |items: &[&CItem]| {
        bincode::encode_to_vec(items, CONSENSUS_BINCODE_CONFIG)
            .unwrap()
            .len()
    };
    for count in [251, 65_536] {
        let empty = item(0);
        let mut items = vec![&empty; count];
        let baseline = item(65_536);
        items[count - 1] = &baseline;
        let full_size = 65_536 + PROPOSAL_PAYLOAD_BYTES_LIMIT - len(&items);

        let full = item(full_size);
        items[count - 1] = &full;
        let selected = select_citems(items.iter().copied());
        assert_eq!(selected.len(), count);
        assert_eq!(len(&selected), PROPOSAL_PAYLOAD_BYTES_LIMIT);

        let too_large = item(full_size + 1);
        items[count - 1] = &too_large;
        assert_eq!(len(&items), PROPOSAL_PAYLOAD_BYTES_LIMIT + 1);
        let selected = select_citems(items.iter().copied());
        assert_eq!(selected.len(), count - 1);
        assert!(selected.iter().all(|item| std::ptr::eq(*item, &empty)));
    }
}

fn compact_peer() -> CItem {
    CItem::PeerCItem(ModuleDyn::new(
        ModuleId::new(1),
        CItemRaw(Default::default()),
    ))
}

fn compact_transaction(inputs: usize, last_input_bytes: usize) -> CItem {
    let mut inputs = vec![ModuleDyn::new(ModuleId::new(1), InputRaw(Default::default())); inputs];
    *inputs.last_mut().unwrap() = ModuleDyn::new(
        ModuleId::new(1),
        InputRaw(vec![42; last_input_bytes].into()),
    );
    CItem::Transaction(Transaction {
        inner: TransactionUnsigned {
            nonce: Default::default(),
            inputs,
            outputs: vec![],
        },
        signature: TransactionSignature::ZERO,
    })
}

#[test]
fn compact_batches_defer_by_count_not_wire_size() {
    let pending: Vec<_> = (0..230_000).map(|_| compact_peer()).collect();
    assert!(rpc_encoded_len(&pending) < PROPOSAL_PAYLOAD_BYTES_LIMIT);
    let selected = select_citems(pending);
    assert_eq!(selected.len(), 65_536);
    let decoded = BlockPayloadRaw::encode_citems(&selected)
        .decode_citems()
        .unwrap();
    assert_eq!(decoded.len(), selected.len());
}

#[test]
fn mixed_batches_decode_with_nested_transactions_in_either_order() {
    for tx_idx in [0, 65_535] {
        let mut pending: Vec<_> = (0..100_000).map(|_| compact_peer()).collect();
        pending.insert(tx_idx, compact_transaction(340_000, 0));
        assert!(rpc_encoded_len(&pending) < PROPOSAL_PAYLOAD_BYTES_LIMIT);
        let selected = select_citems(pending);
        assert_eq!(selected.len(), 65_536);
        let decoded = BlockPayloadRaw::encode_citems(&selected)
            .decode_citems()
            .unwrap();
        assert_eq!(decoded.len(), selected.len());
        for (idx, item) in decoded.iter().enumerate() {
            match item {
                CItem::Transaction(tx) => {
                    assert_eq!(idx, tx_idx);
                    assert_eq!(tx.inputs.len(), 340_000);
                }
                CItem::PeerCItem(_) => assert_ne!(idx, tx_idx),
            }
        }
    }
}

#[test]
fn compact_transaction_at_wire_limit_still_fits() {
    let overhead = rpc_encoded_len(&compact_transaction(65_536, 0)) + 1 - 2 * 65_536;
    let budget = PROPOSAL_PAYLOAD_BYTES_LIMIT - overhead;
    let tx = compact_transaction(budget / 2, budget % 2);
    assert!(check_citem(&tx).is_ok());
    let selected = select_citems([tx, compact_peer()]);
    assert_eq!(selected.len(), 1);
    let payload = BlockPayloadRaw::encode_citems(&selected);
    assert_eq!(payload.as_inner_slice().len(), PROPOSAL_PAYLOAD_BYTES_LIMIT);
    let decoded = payload.decode_citems().unwrap();
    let [CItem::Transaction(tx)] = &*decoded else {
        panic!("expected an intact transaction");
    };
    assert_eq!(tx.inputs.len(), budget / 2);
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
