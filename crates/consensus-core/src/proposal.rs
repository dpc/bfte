//! Proposal size budget and local whole-item packing.
//!
//! Reserve a full certificate for the largest supported committee so admission
//! does not become invalid when membership grows. Consensus checks the opaque
//! payload size on proposal admission, not when importing certified history.

use std::borrow::Borrow;
use std::mem::size_of;

use snafu::Snafu;

use crate::bincode::{RPC_MESSAGE_BYTES_LIMIT, STANDARD_LIMIT_16M, rpc_encoded_len};
use crate::citem::{CItem, CItemRaw, InputRaw, ModuleDyn, OutputRaw};
use crate::module::ModuleId;
use crate::num_peers::MAX_PEERS;

#[cfg(test)]
mod tests;

/// Fixed header (128), certificate map length (3), all peer indexes/signatures
/// (1 + 64 each), history Option tag (1), and payload byte length (5).
///
/// History is the largest block wire form. Tests cover the actual encodings,
/// including proposal and notarized responses. Finalized-header responses carry
/// no payload and are strictly smaller.
const MAX_BLOCK_OVERHEAD: usize = 128 + 3 + MAX_PEERS * (1 + 64) + 1 + 5;

/// Payload budget for new proposals, including any item framing.
pub const PROPOSAL_PAYLOAD_BYTES_LIMIT: usize =
    match RPC_MESSAGE_BYTES_LIMIT.checked_sub(MAX_BLOCK_OVERHEAD) {
        Some(limit) if 0 < limit => limit,
        _ => panic!("Block RPC overhead leaves no payload capacity"),
    };

/// Cap local packing before bincode's outer item slots can exhaust its
/// decoder budget. This is not a validity rule for received payloads.
const MAX_PROPOSAL_ITEMS: usize = 65_536;

// Bincode claims container slots up front, then releases each slot before
// decoding its value. Budget one outer slot per item (covering its fixed
// fields), at least three wire bytes per item, and a multiplier on the
// remaining bytes for nested slots (at least two wire bytes each) and decoded
// fields. The length prefixes and module IDs can each claim up to eight bytes
// from a single wire byte. Revisit this bound when the payload shape changes.
const _: () = {
    let input = size_of::<ModuleDyn<InputRaw>>();
    let output = size_of::<ModuleDyn<OutputRaw>>();
    let nested = if input > output { input } else { output };
    let ratio = if nested > 24 { nested.div_ceil(2) } else { 12 };
    let slot = size_of::<CItem>();
    assert!(slot >= 3 * ratio);
    assert!(
        8 + MAX_PROPOSAL_ITEMS * slot
            + ratio * (PROPOSAL_PAYLOAD_BYTES_LIMIT - 3 * MAX_PROPOSAL_ITEMS)
            <= STANDARD_LIMIT_16M
    );
};

/// A local item cannot fit even in an otherwise empty proposal.
#[derive(Debug, Snafu)]
#[snafu(display(
    "Consensus item needs {bytes} payload bytes; limit is {PROPOSAL_PAYLOAD_BYTES_LIMIT}"
))]
pub struct ProposalItemTooLarge {
    /// Encoded item plus single-item vector prefix.
    pub bytes: usize,
}

/// Check admission of one indivisible transaction or peer item.
pub fn check_citem(citem: &CItem) -> Result<(), ProposalItemTooLarge> {
    let bytes = rpc_encoded_len(citem).saturating_add(1);
    if PROPOSAL_PAYLOAD_BYTES_LIMIT < bytes {
        return Err(ProposalItemTooLarge { bytes });
    }
    Ok(())
}

/// Check a module item with the largest module-ID encoding, independent of its
/// instance. Call before persisting new local submissions.
pub fn check_module_citem(citem: &CItemRaw) -> Result<(), ProposalItemTooLarge> {
    check_citem(&CItem::PeerCItem(ModuleDyn::new(
        ModuleId::new(u32::MAX),
        citem.clone(),
    )))
}

/// Select an order-preserving subset without consuming or acknowledging pending
/// work. Skip items that do not fit; never split a transaction or raw item.
/// Defer remaining items once the local packing count limit is reached.
pub fn select_citems<T: Borrow<CItem>>(items: impl IntoIterator<Item = T>) -> Vec<T> {
    let mut selected = Vec::new();
    let mut item_bytes = 0usize;
    for item in items {
        let Some(next_bytes) = item_bytes.checked_add(rpc_encoded_len(item.borrow())) else {
            continue;
        };
        let count_bytes = rpc_encoded_len(&(selected.len() + 1));
        if next_bytes
            .checked_add(count_bytes)
            .is_some_and(|bytes| bytes <= PROPOSAL_PAYLOAD_BYTES_LIMIT)
        {
            item_bytes = next_bytes;
            selected.push(item);
            if selected.len() == MAX_PROPOSAL_ITEMS {
                break;
            }
        }
    }
    selected
}
