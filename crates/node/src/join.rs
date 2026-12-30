use std::sync::Arc;
use std::time::Duration;

use bfte_consensus::consensus::Consensus;
use bfte_consensus_core::consensus_params::ConsensusParams;
use bfte_consensus_core::signed::Signed;
use bfte_db::Database;
use bfte_db::error::DbError;
use bfte_invite::Invite;
use bfte_node_core::address::PeerAddress;
use bfte_util_error::{Whatever, WhateverResult};
use iroh::endpoint::Connection;
use snafu::{ResultExt as _, Snafu, whatever};
use tracing::warn;

use crate::connection_pool::{ALPN_BFTE_V2, ConnectionPool};
use crate::peer_address::AddressUpdate;
use crate::rpc::ClientRpcExt as _;
use crate::{LOG_TARGET, Node};

#[derive(Debug, Snafu)]
pub enum NodeJoinError {
    Db {
        source: DbError,
    },
    IrohEndpoint {
        source: anyhow::Error,
    },
    IrohConnection {
        source: iroh::endpoint::ConnectError,
    },
    IrohAddress {
        source: Whatever,
    },
    #[snafu(display("Bootstrap timed out after 30 seconds. Retry joining the federation."))]
    BootstrapTimeout,
    #[snafu(display(
        "No usable signed peer address. Try another invite or retry after the bootstrap peer unlocks."
    ))]
    NoContact,
    #[snafu(display("Failed to initialize consensus: {source}"))]
    Init {
        source: bfte_consensus::consensus::InitError,
    },
    #[snafu(display("Bootstrap request failed: {source}"))]
    PeerRequest {
        source: Whatever,
    },
    #[snafu(transparent)]
    ConsensusOpen {
        source: bfte_consensus::consensus::OpenError,
    },
}

pub type NodeJoinResult<T> = Result<T, NodeJoinError>;

impl Node {
    /// Fetch bootstrap data under a shared deadline, then commit the join
    /// locally.
    pub async fn consensus_join_static(
        db: Arc<Database>,
        invite: &Invite,
        iroh_endpoint: iroh::Endpoint,
    ) -> NodeJoinResult<Consensus> {
        let (params, mut addresses) = tokio::time::timeout(
            Duration::from_secs(30),
            Self::bootstrap(invite, iroh_endpoint),
        )
        .await
        .map_err(|_| NodeJoinError::BootstrapTimeout)??;

        addresses.retain(|update| {
            let PeerAddress::Iroh(addr) = update.addr;
            if iroh_base::EndpointId::try_from(addr).is_err() {
                warn!(target: LOG_TARGET, peer_pubkey = %update.peer_pubkey, "Ignoring invalid bootstrap address");
                return false;
            }
            true
        });
        if addresses.is_empty() {
            return Err(NodeJoinError::NoContact);
        }

        Consensus::init_with(&params, db, invite.pin, |ctx| {
            for address in &addresses {
                ConnectionPool::merge_verified_address(ctx, address)?;
            }
            Ok(())
        })
        .await
        .context(InitSnafu)
    }

    async fn bootstrap(
        invite: &Invite,
        iroh_endpoint: iroh::Endpoint,
    ) -> NodeJoinResult<(ConsensusParams, Vec<Signed<AddressUpdate>>)> {
        let PeerAddress::Iroh(peer_iroh_addr) = invite.address;

        let endpoint_id: iroh_base::EndpointId =
            peer_iroh_addr.try_into().context(IrohAddressSnafu)?;
        let mut conn = iroh_endpoint
            .connect(endpoint_id, ALPN_BFTE_V2)
            .await
            .context(IrohConnectionSnafu)?;

        conn.rpc_hello(invite.federation_id())
            .await
            .context(PeerRequestSnafu)?;

        Self::fetch_bootstrap(&mut conn, invite)
            .await
            .context(PeerRequestSnafu)
    }

    async fn fetch_bootstrap(
        conn: &mut Connection,
        invite: &Invite,
    ) -> WhateverResult<(ConsensusParams, Vec<Signed<AddressUpdate>>)> {
        let mut addresses = Vec::new();
        // Use the embedded init_params, to get initial consensus params for the
        // federation
        let (federation_id, consensus_params_len) = invite.init_params;
        conn.rpc_hello(federation_id).await?;

        let init_consensus_params_hash = federation_id.consensus_params_hash();
        let init_consensus_params_raw = conn
            .rpc_get_consensus_params(0.into(), init_consensus_params_hash, consensus_params_len)
            .await?;

        let init_consensus_params = ConsensusParams::from_raw(&init_consensus_params_raw)
            .whatever_context("Failed to parse init consensus params")?;

        if init_consensus_params.hash() != init_consensus_params_hash {
            whatever!("Canonical initial parameters do not match the invited federation");
        }

        // Get addresses for all other initial peers
        for peer_pubkey in init_consensus_params.peers.as_slice() {
            match conn.rpc_get_peer_address(*peer_pubkey).await? {
                Some(update) => addresses.push(update),
                None => {
                    warn!(target: LOG_TARGET, %peer_pubkey, "Missing other peer address");
                }
            }
        }

        // Use the embedded pin (some recent block)
        if let Some((pin_round, pin_block_hash)) = invite.pin {
            let pin_block = conn.rpc_get_block_hashed(pin_round, pin_block_hash).await?;

            let pin_params = conn
                .rpc_get_consensus_params(
                    pin_round,
                    pin_block.consensus_params_hash,
                    pin_block.consensus_params_len,
                )
                .await?;

            let pin_params = ConsensusParams::from_raw(&pin_params)
                .whatever_context("Failed to parse consensus params")?;

            // Get addresses of consensus peers at the time of the pinned block
            for peer_pubkey in pin_params.peers {
                match conn.rpc_get_peer_address(peer_pubkey).await? {
                    Some(update) => addresses.push(update),
                    None => {
                        warn!(target: LOG_TARGET, %peer_pubkey, "Missing other peer address");
                    }
                }
            }
        };

        Ok((init_consensus_params, addresses))
    }
}
