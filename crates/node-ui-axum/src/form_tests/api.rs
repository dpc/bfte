use std::collections::BTreeMap;

use async_trait::async_trait;
use bfte_consensus_core::peer::PeerPubkey;
use bfte_derive_secret::DeriveableSecret;
use bfte_invite::Invite;
use bfte_module::module::{IModule, UiValueInfo};
use bfte_node_ui::{IBaseUiApi, NodeUiApi};
use bfte_util_error::WhateverResult;

/// Prevent fixture rendering from opening a node or changing consensus.
pub(super) struct UnusedBaseApi;

#[async_trait]
impl IBaseUiApi for UnusedBaseApi {
    async fn open(&self, _: Option<DeriveableSecret>) -> WhateverResult<Option<NodeUiApi>> {
        unreachable!("fixtures do not open nodes")
    }

    async fn join(&self, _: Invite, _: DeriveableSecret) -> WhateverResult<NodeUiApi> {
        unreachable!("fixtures do not join consensus")
    }

    async fn init(&self, _: DeriveableSecret, _: Vec<PeerPubkey>) -> WhateverResult<NodeUiApi> {
        unreachable!("fixtures do not initialize consensus")
    }

    fn is_database_ephemeral(&self) -> bool {
        true
    }
}

/// Supply public sample values and an RPC to the production generic renderer.
pub(super) struct FormModule;

#[async_trait]
impl IModule for FormModule {
    async fn get_ui_values(&self) -> BTreeMap<String, UiValueInfo> {
        BTreeMap::from([
            (
                "sensitive_sample".to_owned(),
                UiValueInfo::builder()
                    .description_djot("Synthetic sensitive value".to_owned())
                    .value("SYNTHETIC_CONCEALED_VALUE".to_owned())
                    .sensitive(true)
                    .build(),
            ),
            (
                "password".to_owned(),
                UiValueInfo::builder()
                    .description_djot("Synthetic password".to_owned())
                    .value(String::new())
                    .sensitive(true)
                    .writable(true)
                    .build(),
            ),
            (
                "text".to_owned(),
                UiValueInfo::builder()
                    .description_djot("Sample text".to_owned())
                    .value("initial".to_owned())
                    .writable(true)
                    .build(),
            ),
            (
                "choice".to_owned(),
                UiValueInfo::builder()
                    .description_djot("Sample choice".to_owned())
                    .value("one".to_owned())
                    .possible_values(["one".to_owned(), "two".to_owned()].into())
                    .writable(true)
                    .build(),
            ),
        ])
    }

    fn list_ui_rpcs(&self) -> BTreeMap<String, String> {
        BTreeMap::from([("sample".to_owned(), "Sample RPC".to_owned())])
    }
}
