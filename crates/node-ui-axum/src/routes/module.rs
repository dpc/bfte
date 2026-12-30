pub(crate) mod consensus_ctrl;
pub(crate) mod generic;
pub(crate) mod meta;

use std::any::Any;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use bfte_consensus_core::module::{ModuleId, ModuleKind};
use bfte_consensus_core::peer::PeerPubkey;
use bfte_consensus_core::ver::{ConsensusVersion, ConsensusVersionMajor, ConsensusVersionMinor};
use bfte_module_consensus_ctrl::ConsensusCtrlModule;
use bfte_module_meta::MetaModule;
use maud::{Markup, html};
use serde::Deserialize;

use crate::error::RequestResult;
use crate::misc::Maud;
use crate::page::NavbarSelector;
use crate::{ArcUiState, UiState};

pub async fn get(
    Path(module_id): Path<ModuleId>,
    state: State<ArcUiState>,
) -> RequestResult<impl IntoResponse> {
    let (status, title, content) = match state.render_module_page(module_id).await {
        Some((title, content)) => (StatusCode::OK, title, content),
        None => (
            StatusCode::NOT_FOUND,
            format!("Module {module_id}"),
            html! { "Module instance does not exist" },
        ),
    };
    Ok((
        status,
        Maud(
            state
                .render_html_page(Some(NavbarSelector::Module(module_id)), &title, content)
                .await,
        ),
    ))
}

#[derive(Deserialize)]
pub struct AddPeerVoteForm {
    peer_pubkey: PeerPubkey,
    #[serde(default)]
    force_add: bool,
}

#[derive(Deserialize)]
pub struct RemovePeerVoteForm {
    peer_pubkey: PeerPubkey,
}

#[derive(Debug)]
pub struct ModuleKindVersion {
    pub kind: ModuleKind,
    pub version: ConsensusVersion,
}

impl<'de> Deserialize<'de> for ModuleKindVersion {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use serde::de::Error;
        let s = String::deserialize(deserializer)?;
        let parts: Vec<&str> = s.split(':').collect();
        if parts.len() != 2 {
            return Err(D::Error::custom(format!(
                "Invalid module_kind format: {}",
                s
            )));
        }

        let module_kind_value: u32 = parts[0]
            .parse()
            .map_err(|_| D::Error::custom("Failed to parse module kind"))?;
        let module_kind = ModuleKind::new(module_kind_value);

        let version_parts: Vec<&str> = parts[1].split('.').collect();
        if version_parts.len() != 2 {
            return Err(D::Error::custom(format!(
                "Invalid version format: {}",
                parts[1]
            )));
        }

        let major_value: u16 = version_parts[0]
            .parse()
            .map_err(|_| D::Error::custom("Failed to parse major version"))?;
        let minor_value: u16 = version_parts[1]
            .parse()
            .map_err(|_| D::Error::custom("Failed to parse minor version"))?;

        let major = ConsensusVersionMajor::new(major_value);
        let minor = ConsensusVersionMinor::new(minor_value);
        let version = ConsensusVersion::new(major, minor);

        Ok(ModuleKindVersion {
            kind: module_kind,
            version,
        })
    }
}

#[derive(Deserialize)]
pub struct AddModuleVoteForm {
    module_kind: ModuleKindVersion,
}

/// Decoded vote input, retaining malformed hex so the voter can correct it.
#[derive(Debug, PartialEq, Eq)]
enum MetaValue {
    /// Bytes decoded from hex or taken directly from plain text.
    Bytes(Arc<[u8]>),
    /// The original input with a hex prefix but invalid hex digits or length.
    InvalidHex(String),
}

impl<'de> Deserialize<'de> for MetaValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;

        Ok(if s.starts_with("0x") || s.starts_with("0X") {
            match hex::decode(&s[2..]) {
                Ok(bytes) => Self::Bytes(bytes.into()),
                Err(_) => Self::InvalidHex(s),
            }
        } else {
            Self::Bytes(s.into_bytes().into())
        })
    }
}

/// Form submitted by either the Meta vote editor or an approval button.
#[derive(Deserialize)]
pub struct MetaVoteForm {
    /// The proposed value, or malformed hex to return to the editor.
    value: MetaValue,
}

#[derive(Deserialize)]
pub struct MetaKeyRedirectForm {
    key: u8,
}

impl UiState {
    async fn render_module_page(&self, module_id: ModuleId) -> Option<(String, Markup)> {
        let module = self.node_expect().modules.get_module(module_id).await?;
        let display_name = self
            .modules_inits
            .get(&module.config.kind)
            .map(|init| init.display_name());
        let title = match display_name {
            Some(name) => format!("{module_id}. {name}"),
            None => format!("Module {module_id}"),
        };

        let specialized: Option<Markup> = match module.config.kind {
            bfte_module_consensus_ctrl::KIND => {
                let Some(consensus_module_ref) =
                    (module.inner.as_ref() as &dyn Any).downcast_ref::<ConsensusCtrlModule>()
                else {
                    return Some((
                        title,
                        html! { "Module instance is not a recognized consensus module" },
                    ));
                };

                Some(
                    self.render_consensus_module_page(module_id, consensus_module_ref)
                        .await,
                )
            }
            bfte_module_meta::KIND => {
                let Some(meta_module_ref) =
                    (module.inner.as_ref() as &dyn Any).downcast_ref::<MetaModule>()
                else {
                    return Some((
                        title,
                        html! { "Module instance is not a recognized meta module" },
                    ));
                };

                Some(
                    self.render_meta_module_page(module_id, meta_module_ref)
                        .await,
                )
            }
            _kind => None,
        };

        let generic = self
            .render_generic_module_content(module_id, &module.inner)
            .await;

        let content = if let Some(specialized) = specialized {
            html! {
                (specialized)
                (generic)
            }
        } else {
            html! {
                header {
                    h1 { (display_name.unwrap_or(&title)) }
                }
                (generic)
            }
        };
        Some((title, content))
    }
}
