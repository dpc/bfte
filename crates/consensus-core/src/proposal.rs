//! Local whole-item admission and packing, not consensus validity rules.
//!
//! Reserve a full certificate for the largest supported committee so admission
//! does not become invalid when membership grows. Existing oversized certified
//! history and proposals from other producers are unaffected.

use std::borrow::Borrow;

use snafu::Snafu;

use crate::bincode::{RPC_MESSAGE_BYTES_LIMIT, rpc_encoded_len};
use crate::citem::{CItem, CItemRaw, ModuleDyn};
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

/// Local payload budget, including the consensus-item vector length prefix.
pub const PROPOSAL_PAYLOAD_BYTES_LIMIT: usize =
    match RPC_MESSAGE_BYTES_LIMIT.checked_sub(MAX_BLOCK_OVERHEAD) {
        Some(limit) if 0 < limit => limit,
        _ => panic!("Block RPC overhead leaves no payload capacity"),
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
        }
    }
    selected
}
