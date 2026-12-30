use std::sync::Mutex;

use async_trait::async_trait;
use bfte_module::module::IModule;
use bfte_util_error::WhateverResult;
use snafu::ResultExt as _;

/// Reject synthetic inputs with deliberately unsafe error text and a source.
#[derive(Default)]
pub(super) struct SetterModule {
    /// Setter calls received since the fixture last checked them.
    pub(super) calls: Mutex<Vec<(String, String)>>,
}

#[async_trait]
impl IModule for SetterModule {
    async fn set_ui_value(&self, name: &str, value: &str) -> WhateverResult<()> {
        self.calls
            .lock()
            .unwrap()
            .push((name.to_owned(), value.to_owned()));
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
