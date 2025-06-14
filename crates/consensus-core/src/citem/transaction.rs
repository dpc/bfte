use bfte_util_array_type::{
    array_type_define, array_type_impl_base32_str, array_type_impl_debug_as_display,
    array_type_impl_serde, array_type_impl_zero_default,
};
use bincode::{Decode, Encode};
use derive_more::Deref;

use super::transaction_nonce::TransactionNonce;
use super::{InputRaw, ModuleDyn, OutputRaw};
use crate::signed::Hashable;

array_type_define! {
    #[derive(Encode, Decode, Copy, Clone)]
    pub struct TransactionId[32];
}
array_type_impl_zero_default!(TransactionId);
array_type_impl_base32_str!(TransactionId);
array_type_impl_serde!(TransactionId);
array_type_impl_debug_as_display!(TransactionId);

#[derive(Encode, Decode, Clone, Debug)]
pub struct TransactionUnsigned {
    pub nonce: TransactionNonce,
    pub inputs: Vec<ModuleDyn<InputRaw>>,
    pub outputs: Vec<ModuleDyn<OutputRaw>>,
}

impl Hashable for TransactionUnsigned {}

impl TransactionUnsigned {
    pub fn calculate_txid(&self) -> TransactionId {
        TransactionId::from_bytes(*self.hash().as_bytes())
    }
}

#[derive(Encode, Decode, Clone, Debug, Deref)]
pub struct Transaction {
    #[deref]
    pub inner: TransactionUnsigned,
    pub signature: TransactionSignature,
}

array_type_define! {
    #[derive(Encode, Decode, Copy, Clone, Debug)]
    pub struct TransactionSignature[32];
}
