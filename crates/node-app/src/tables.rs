use bfte_consensus_core::block::BlockRound;
use bfte_util_db::def_table;
use bincode::{Decode, Encode};
use derive_more::{Display, From, Into};

/// Zero-based item position; the persisted position is the next unprocessed
/// item.
#[derive(
    Encode, Decode, Default, PartialEq, Eq, PartialOrd, Ord, Into, From, Clone, Copy, Display, Debug,
)]
pub struct BlockCItemIdx(u32);

impl BlockCItemIdx {
    /// Enumerate only pending items, retaining their actual block indices.
    pub(crate) fn pending_items<T>(self, items: &[T]) -> impl Iterator<Item = (Self, &T)> {
        items
            .iter()
            .enumerate()
            .skip(self.0 as usize)
            .map(|(idx, item)| {
                (
                    Self(u32::try_from(idx).expect("Block item index fits in u32")),
                    item,
                )
            })
    }

    pub fn next(self) -> Self {
        Self(self.0.checked_add(1).expect("We can't overflow"))
    }
}

impl BlockCItemIdx {
    pub const fn new(val: u32) -> Self {
        Self(val)
    }
}

def_table! {
    /// Request round (acknowledged completed prefix) and next unprocessed item
    /// in the first finalized block at or after that round. Keep the request
    /// round until block completion, even when the returned block is later:
    /// restarting must not acknowledge a block whose effects are incomplete.
    app_cur_round: () => (BlockRound, BlockCItemIdx)
}

def_table! {
    /// Rejected finalized envelopes; original bytes remain in consensus history.
    app_rejected_blocks: BlockRound => crate::BlockRejection
}
