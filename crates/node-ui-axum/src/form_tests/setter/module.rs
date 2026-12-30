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
    async fn handle_ui_rpc(
        &self,
        name: &str,
        args: serde_json::Value,
    ) -> WhateverResult<serde_json::Value> {
        if name == "success" {
            return Ok(serde_json::Value::Null);
        }
        Err(std::io::Error::other("RPC_SOURCE_SENTINEL"))
            .whatever_context(format!("RPC_ERROR_SENTINEL {name} {args}"))
    }
}
