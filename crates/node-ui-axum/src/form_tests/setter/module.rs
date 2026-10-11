use async_trait::async_trait;
use bfte_module::module::IModule;
use bfte_util_error::WhateverResult;
use snafu::ResultExt as _;

/// Reject synthetic inputs with deliberately unsafe error text and a source.
pub(super) struct SetterModule;

#[async_trait]
impl IModule for SetterModule {
    async fn set_ui_value(&self, name: &str, value: &str) -> WhateverResult<()> {
        if name == "success" {
            return Ok(());
        }
        Err(std::io::Error::other("SOURCE_SENTINEL"))
            .whatever_context(format!("ERROR_SENTINEL {name} {value}"))
    }
}
