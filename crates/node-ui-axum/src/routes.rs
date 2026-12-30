use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::{get, post};
use bfte_consensus_core::proposal::PROPOSAL_PAYLOAD_BYTES_LIMIT;

use crate::state::ArcUiState;
use crate::{
    ROUTE_EXPLORER, ROUTE_INIT_CONSENSUS, ROUTE_INVITE, ROUTE_LOGIN, ROUTE_MODULE,
    ROUTE_MODULE_ADD_MODULE_VOTE, ROUTE_MODULE_ADD_PEER_VOTE, ROUTE_MODULE_CALL_RPC,
    ROUTE_MODULE_META_KEY, ROUTE_MODULE_META_KEY_REDIRECT, ROUTE_MODULE_META_VOTE,
    ROUTE_MODULE_REMOVE_PEER_VOTE, ROUTE_MODULE_SET_UI_VALUE, ROUTE_SECRET_UNLOCK, ROUTE_UI,
};

pub(crate) mod consensus_status;
pub(crate) mod explorer;
pub(crate) mod init;
pub(crate) mod invite;
pub(crate) mod login;
pub(crate) mod module;
pub(crate) mod secret_unlock;

// The single field can expand to three URL-encoded bytes per value byte.
const META_VOTE_FORM_BYTES_LIMIT: usize = "value=".len() + 3 * PROPOSAL_PAYLOAD_BYTES_LIMIT;

pub(crate) fn make_router() -> Router<ArcUiState> {
    Router::new()
        .route("/", get(consensus_status::root))
        .route(ROUTE_UI, get(consensus_status::get))
        .route(crate::ROUTE_STATUS, get(consensus_status::get_status))
        .route(ROUTE_EXPLORER, get(explorer::get))
        .route(ROUTE_LOGIN, get(login::get).post(login::post))
        .route(ROUTE_MODULE, get(module::get))
        .route(
            ROUTE_MODULE_ADD_PEER_VOTE,
            post(module::consensus_ctrl::post_add_peer_vote),
        )
        .route(
            ROUTE_MODULE_REMOVE_PEER_VOTE,
            post(module::consensus_ctrl::post_remove_peer_vote),
        )
        .route(
            ROUTE_MODULE_ADD_MODULE_VOTE,
            post(module::consensus_ctrl::post_add_module_vote),
        )
        .route(ROUTE_MODULE_META_KEY, get(module::meta::get_meta_key))
        .route(
            ROUTE_MODULE_META_KEY_REDIRECT,
            get(module::meta::get_meta_key_redirect),
        )
        .route(
            ROUTE_MODULE_META_VOTE,
            post(module::meta::post_meta_vote)
                .layer(DefaultBodyLimit::max(META_VOTE_FORM_BYTES_LIMIT)),
        )
        .route(
            ROUTE_MODULE_SET_UI_VALUE,
            post(module::generic::post_set_ui_value),
        )
        .route(ROUTE_MODULE_CALL_RPC, post(module::generic::post_call_rpc))
        .route(ROUTE_INIT_CONSENSUS, get(init::get).post(init::post))
        .route(ROUTE_INVITE, get(invite::get))
        .route(
            ROUTE_SECRET_UNLOCK,
            get(secret_unlock::get).post(secret_unlock::post),
        )
}
