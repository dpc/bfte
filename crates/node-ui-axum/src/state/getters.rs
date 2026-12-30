use std::sync::atomic;

use super::UiStateNode;
use crate::UiState;
use crate::pass::PassHash;

impl UiState {
    pub(crate) fn node_expect(&self) -> &UiStateNode {
        self.node
            .get()
            .expect("Node State must be initialized at this point")
    }

    pub(crate) fn is_ui_password_temporary(&self) -> bool {
        self.ui_pass_is_temporary.load(atomic::Ordering::Acquire)
    }

    pub(crate) fn ui_pass_hash(&self) -> PassHash {
        *self.ui_pass_hash.read().expect("Can't fail")
    }
}
