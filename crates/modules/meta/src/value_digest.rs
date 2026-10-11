use bincode::{Decode, Encode};
use serde::{Deserialize, Serialize};

/// A compact commitment to the bytes authorized by a metadata approval.
///
/// This binds a value, not a historical vote: a reference changing X→Y→X
/// can still satisfy an approval for X.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode, Serialize, Deserialize)]
pub struct ValueDigest([u8; 32]);

impl ValueDigest {
    /// Commit to metadata value bytes using a domain-separated BLAKE3 digest.
    pub fn of(value: &[u8]) -> Self {
        Self(blake3::derive_key("bfte.meta.approve-value.v1", value))
    }
}
