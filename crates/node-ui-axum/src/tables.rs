use bfte_util_bincode::bincode::{Decode, Encode};
use bfte_util_db::def_table;

use crate::pass::{PassHash, PassSalt};

#[derive(Encode, Decode, Clone)]
pub struct UiPassRecord {
    pub hash: PassHash,
    pub salt: PassSalt,
}

def_table! {
    /// Tracks consensus database/schema version
    ui_pass_hash: () => UiPassRecord
}
