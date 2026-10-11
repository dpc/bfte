use bincode::{Decode, Encode};

/// Deterministic application rejection of a finalized block, not a consensus
/// validity failure or a module-level item rejection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub enum BlockRejection {
    /// The entire payload could not decode as CItems within the consensus
    /// decoder budget, including unknown variants or trailing bytes.
    MalformedCItems,
}
