pub mod tables;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::{Arc, Weak};
use std::time::Duration;

use bfte_consensus_core::federation_id::FederationId;
use bfte_consensus_core::peer::{PeerPubkey, PeerSeckey};
use bfte_consensus_core::signed::{Signable, Signed};
use bfte_consensus_core::timestamp::Timestamp;
use bfte_db::Database;
use bfte_db::ctx::WriteTransactionCtx;
use bfte_db::error::DbResult;
use bfte_node_core::address::PeerAddress;
use bfte_util_db::random::get_random;
use bfte_util_error::fmt::FmtCompact as _;
use bfte_util_error::{Whatever, WhateverResult};
use iroh::EndpointId;
use iroh::endpoint::Connection;
use iroh_dpc_rpc::RpcExt as _;
use n0_future::task::AbortOnDropHandle;
use rand::Rng as _;
use snafu::{ResultExt as _, Snafu};
use tokio::sync::Notify;
use tracing::{debug, info, instrument, trace, warn};

use self::tables::{peer_addresses, peer_addresses_we_need};
use crate::handle::NodeRefError;
use crate::peer_address::AddressUpdate;
use crate::rpc::{ClientRpcExt as _, RPC_ID_PUSH_PEER_ADDR_UPDATE};
use crate::rpc_bincode::WriteMessageBounded as _;

pub const ALPN_BFTE_V2: &[u8] = b"bfte-p2p-v2";

const LOG_TARGET: &str = "bfte::node::conn-pool";

// One budget for connecting, handshaking, and exchanging the address RPC.
const GOSSIP_ATTEMPT_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Snafu)]
pub enum ConnectError {
    #[snafu(display("Failed to connect to {peer_pubkey}"))]
    IrohConnect {
        source: iroh::endpoint::ConnectError,
        peer_pubkey: PeerPubkey,
    },
    #[snafu(transparent)]
    NodeRef {
        source: NodeRefError,
    },
    AddressResolve {
        source: Whatever,
    },
    #[snafu(display("Hello handshake failed with {peer_pubkey}"))]
    Handshake {
        source: Whatever,
        peer_pubkey: PeerPubkey,
    },
    #[snafu(display("Unknown peer {peer_pubkey}"))]
    UnknownPeer {
        peer_pubkey: PeerPubkey,
    },
}

pub type ConnectResult<T> = Result<T, ConnectError>;

enum PullGossipSelection {
    NoDemand,
    NoDestination,
    Pair(PeerPubkey, PeerPubkey),
}

/// Connection pool keeps around existing connections so they can be cheaply
/// reused
pub struct ConnectionPool {
    db: Arc<Database>,
    endpoint: iroh::Endpoint,
    federation_id: FederationId,
    iroh_connections: Arc<tokio::sync::Mutex<HashMap<iroh::PublicKey, Connection>>>,
    peer_addr_needed: Arc<Notify>,

    #[allow(dead_code)] // exists for drop
    pull_task: AbortOnDropHandle<WhateverResult<Infallible>>,
    #[allow(dead_code)] // exist for drop
    push_task: AbortOnDropHandle<WhateverResult<Infallible>>,
}

impl ConnectionPool {
    /// Create an Iroh endpoint.
    ///
    /// When `public_mode` is false (default), uses relay-only mode for privacy
    /// (no direct IP connections). When true, allows direct IP connections
    /// which can be faster but exposes your IP address.
    pub async fn make_iroh_endpoint(
        iroh_secret: Option<iroh::SecretKey>,
        public_mode: bool,
    ) -> anyhow::Result<iroh::Endpoint> {
        use iroh::address_lookup::{DnsAddressLookup, PkarrPublisher};

        let mut builder = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
            .relay_mode(iroh::endpoint::default_relay_mode())
            .address_lookup(PkarrPublisher::n0_dns())
            .address_lookup(DnsAddressLookup::n0_dns());

        if let Some(iroh_secret) = iroh_secret {
            builder = builder.secret_key(iroh_secret);
        }

        // By default, use relay-only mode for privacy (no direct IP connections).
        // In public mode, allow direct IP connections.
        if !public_mode {
            builder = builder.clear_ip_transports();
        }

        let iroh_endpoint = builder.bind().await?;
        let iroh_addrs = iroh_endpoint.bound_sockets();
        info!(
            target: LOG_TARGET,
            endpoint = %iroh_endpoint.id(),
            bound_ipv4 = ?iroh_addrs,
            public_mode,
            "Iroh endpoint initialized"
        );

        Ok(iroh_endpoint)
    }

    pub async fn new(
        db: Arc<Database>,
        endpoint: iroh::Endpoint,
        federation_id: FederationId,
    ) -> Arc<ConnectionPool> {
        Self::init_static(&db).await;

        Arc::new_cyclic(|weak| {
            let peer_addr_needed = Arc::new(Notify::new());
            let local_endpoint = endpoint.id();
            let pull_task = Self::spawn_pull_task(
                db.clone(),
                local_endpoint,
                peer_addr_needed.clone(),
                weak.clone(),
            );
            let push_task = Self::spawn_push_task(db.clone(), local_endpoint, weak.clone());

            ConnectionPool {
                iroh_connections: tokio::sync::Mutex::new(Default::default()).into(),
                endpoint,
                db,
                federation_id,
                peer_addr_needed,
                pull_task,
                push_task,
            }
        })
    }

    pub(crate) async fn init_static(db: &Database) {
        db.write_with_expect(|ctx| {
            ctx.open_table(&peer_addresses::TABLE)?;
            ctx.open_table(&peer_addresses_we_need::TABLE)?;
            Ok(())
        })
        .await;
    }

    fn spawn_pull_task(
        db: Arc<Database>,
        local_endpoint: EndpointId,
        peer_addr_needed: Arc<Notify>,
        pool_weak: Weak<ConnectionPool>,
    ) -> AbortOnDropHandle<WhateverResult<Infallible>> {
        AbortOnDropHandle::new(tokio::spawn(async move {
            Self::run_pull_gossip(db, local_endpoint, peer_addr_needed, pool_weak)
                .await
                .inspect_err(|err| {
                    panic!("Pull gossip task failed: {}", err.fmt_compact());
                })
        }))
    }

    fn spawn_push_task(
        db: Arc<Database>,
        local_endpoint: EndpointId,
        pool_weak: Weak<ConnectionPool>,
    ) -> AbortOnDropHandle<WhateverResult<Infallible>> {
        AbortOnDropHandle::new(tokio::spawn(async move {
            Self::run_push_gossip(db, local_endpoint, pool_weak)
                .await
                .inspect_err(|err| {
                    panic!("Push gossip task failed: {}", err.fmt_compact());
                })
        }))
    }

    #[instrument(
        name = "pull_gossip"
        target = LOG_TARGET,
        skip_all,
    )]
    pub(crate) async fn run_pull_gossip(
        db: Arc<Database>,
        local_endpoint: EndpointId,
        peer_addr_needed: Arc<Notify>,
        pool_weak: Weak<ConnectionPool>,
    ) -> WhateverResult<Infallible> {
        loop {
            // Some minimal timeout, to prevent this loop from accidentally going crazy
            tokio::time::sleep(Duration::from_secs(60)).await;

            let Some((peer_pubkey_to_refresh, peer_pubkey_to_query)) =
                Self::pick_pull_need_gossip_pair_or_wait(
                    &db,
                    local_endpoint,
                    &peer_addr_needed,
                    #[cfg(test)]
                    None,
                )
                .await
            else {
                continue;
            };

            debug!(
                target: LOG_TARGET,
                %peer_pubkey_to_refresh,
                %peer_pubkey_to_query,
                "Asking for peer address"
            );

            if let Err(err) = Self::query_peer_address(
                &pool_weak,
                peer_pubkey_to_refresh,
                peer_pubkey_to_query,
                GOSSIP_ATTEMPT_TIMEOUT,
            )
            .await
            {
                trace!(
                    target: LOG_TARGET,
                    %peer_pubkey_to_refresh,
                    %peer_pubkey_to_query,
                    err = %err.fmt_compact(),
                    "Failed to query peer address"
                );
            }
        }
    }

    #[instrument(
        name = "push_gossip"
        target = LOG_TARGET,
        skip_all,
    )]
    pub(crate) async fn run_push_gossip(
        db: Arc<Database>,
        local_endpoint: EndpointId,
        pool_weak: Weak<ConnectionPool>,
    ) -> WhateverResult<Infallible> {
        let mut interval = tokio::time::interval(Duration::from_secs(60));

        loop {
            interval.tick().await;
            let Some((peer_pubkey, address_update)) =
                Self::pick_push_gossip_pair(&db, local_endpoint).await
            else {
                continue;
            };

            if peer_pubkey == address_update.peer_pubkey {
                // No need to update peer with own info
                continue;
            }

            debug!(
                target: LOG_TARGET,
                dst_peer = %peer_pubkey,
                src_peer = %address_update.peer_pubkey,
                "Sending peer address gossip…"
            );
            if let Err(err) = Self::send_push_gossip(&pool_weak, peer_pubkey, address_update).await
            {
                trace!(
                    target: LOG_TARGET,
                    err = %err.fmt_compact(),
                    "Failed to push a peer address via gossip"
                );
            }
        }
    }

    async fn pick_push_gossip_pair(
        db: &Database,
        local_endpoint: EndpointId,
    ) -> Option<(PeerPubkey, Signed<AddressUpdate>)> {
        db.read_with_expect(|ctx| {
            let tbl_updates = ctx.open_table(&peer_addresses::TABLE)?;

            let Some(destination) = Self::pick_gossip_destination(&tbl_updates, local_endpoint)?
            else {
                return Ok(None);
            };

            let Some(address_update) = get_random(
                &tbl_updates,
                rand::thread_rng().r#gen(),
                rand::thread_rng().r#gen(),
            )?
            .map(|(_, v)| v) else {
                return Ok(None);
            };

            Ok(Some((destination, address_update)))
        })
        .await
    }

    fn pick_gossip_destination(
        contacts: &impl peer_addresses::ReadableTable,
        local_endpoint: EndpointId,
    ) -> DbResult<Option<PeerPubkey>> {
        let local_addr = PeerAddress::Iroh(local_endpoint.into());
        let Some((peer, update)) = get_random(
            contacts,
            rand::thread_rng().r#gen(),
            rand::thread_rng().r#gen(),
        )?
        else {
            return Ok(None);
        };
        if update.addr != local_addr {
            return Ok(Some(peer));
        }

        // Don't waste the tick when the random draw lands on a local contact.
        for row in contacts.range(..)? {
            let (key, value) = row?;
            if value.value().addr != local_addr {
                return Ok(Some(key.value()));
            }
        }
        Ok(None)
    }

    async fn send_push_gossip(
        pool_weak: &Weak<ConnectionPool>,
        dst_peer: PeerPubkey,
        update: Signed<AddressUpdate>,
    ) -> WhateverResult<()> {
        let Some(pool) = pool_weak.upgrade() else {
            warn!(target: LOG_TARGET, "ConnectionPool dropped, exiting gossip task");
            return Ok(());
        };

        tokio::time::timeout(GOSSIP_ATTEMPT_TIMEOUT, async {
            let mut conn = pool
                .connect(dst_peer)
                .await
                .whatever_context("Failed to send node address gossip")?;

            conn.make_rpc_raw(RPC_ID_PUSH_PEER_ADDR_UPDATE, |mut w, _| async move {
                w.write_message_bounded(&update).await?;
                Ok(())
            })
            .await
            .whatever_context("RPC failed")
        })
        .await
        .whatever_context("Address gossip push timed out")?
    }

    /// Wait for a broadcast only if there is no demand. When demand has no
    /// destination, the next rate-limited iteration checks for new contacts.
    async fn pick_pull_need_gossip_pair_or_wait(
        db: &Database,
        local_endpoint: EndpointId,
        peer_addr_needed: &Notify,
        #[cfg(test)] after_empty: Option<&(dyn Fn() + Sync)>,
    ) -> Option<(PeerPubkey, PeerPubkey)> {
        // Construction snapshots notify_waiters' generation, even before first poll.
        let notified = peer_addr_needed.notified();
        match Self::pick_pull_need_gossip_pair(db, local_endpoint).await {
            PullGossipSelection::NoDemand => {
                #[cfg(test)]
                if let Some(after_empty) = after_empty {
                    after_empty();
                }
                notified.await;
                None
            }
            PullGossipSelection::NoDestination => None,
            PullGossipSelection::Pair(target, destination) => Some((target, destination)),
        }
    }

    async fn pick_pull_need_gossip_pair(
        db: &Database,
        local_endpoint: EndpointId,
    ) -> PullGossipSelection {
        db.write_with_expect(|ctx| {
            let mut tbl_needed = ctx.open_table(&peer_addresses_we_need::TABLE)?;

            let Some(peer_pubkey_to_refresh) = get_random(
                &tbl_needed,
                rand::thread_rng().r#gen(),
                rand::thread_rng().r#gen(),
            )?
            .map(|(k, _v)| k) else {
                return Ok(PullGossipSelection::NoDemand);
            };

            let tbl_updates = ctx.open_table(&peer_addresses::TABLE)?;
            let Some(peer_pubkey_to_query) =
                Self::pick_gossip_destination(&tbl_updates, local_endpoint)?
            else {
                return Ok(PullGossipSelection::NoDestination);
            };

            tbl_needed.remove(&peer_pubkey_to_refresh)?;

            Ok(PullGossipSelection::Pair(
                peer_pubkey_to_refresh,
                peer_pubkey_to_query,
            ))
        })
        .await
    }

    async fn query_peer_address(
        pool_weak: &Weak<ConnectionPool>,
        peer_pubkey_to_check: PeerPubkey,
        peer_pubkey_to_ask: PeerPubkey,
        attempt_timeout: Duration,
    ) -> WhateverResult<()> {
        let Some(pool) = pool_weak.upgrade() else {
            warn!(target: LOG_TARGET, "ConnectionPool dropped, exiting gossip task");
            return Ok(());
        };

        let update = tokio::time::timeout(attempt_timeout, async {
            let mut conn = pool
                .connect(peer_pubkey_to_ask)
                .await
                .whatever_context("Failed to query peer address")?;

            conn.rpc_get_peer_address(peer_pubkey_to_check).await
        })
        .await
        .whatever_context("Address gossip query timed out")??;

        match update {
            Some(update) => {
                pool.handle_address_update(update).await?;
            }
            None => {
                warn!(target: LOG_TARGET,
                 %peer_pubkey_to_check,
                 %peer_pubkey_to_ask,
                 "Missing other peer address");
            }
        }

        Ok(())
    }

    pub fn peer_addr_needed(&self) -> &Arc<Notify> {
        &self.peer_addr_needed
    }

    pub async fn mark_peer_addr_as_needed(&self, peer_pubkey: PeerPubkey) {
        self.db
            .write_with_expect(|ctx| {
                let mut tbl = ctx.open_table(&peer_addresses_we_need::TABLE)?;

                tbl.insert(&peer_pubkey, &())?;

                let notify = self.peer_addr_needed.clone();

                ctx.on_commit(move || {
                    notify.notify_waiters();
                });

                Ok(())
            })
            .await;
    }

    pub(crate) async fn connect(&self, peer_pubkey: PeerPubkey) -> ConnectResult<Connection> {
        trace!(target: LOG_TARGET, %peer_pubkey, "Getting connection");
        let Some(node_id) = self
            .get_peer_iroh_addr(peer_pubkey)
            .await
            .context(AddressResolveSnafu)?
        else {
            self.mark_peer_addr_as_needed(peer_pubkey).await;
            return UnknownPeerSnafu { peer_pubkey }.fail();
        };

        if let Some(conn) = self.iroh_connections.lock().await.get(&node_id) {
            if conn.close_reason().is_none() {
                trace!(target: LOG_TARGET, %peer_pubkey, "Using existing connection");
                return Ok(conn.clone());
            }
        }

        // let node_ref = &self.node_handle.node_ref()?;
        trace!(target: LOG_TARGET, %peer_pubkey, "Trying to make a new connection");
        let mut conn = match self
            .endpoint
            .connect(node_id, ALPN_BFTE_V2)
            .await
            .context(IrohConnectSnafu { peer_pubkey })
        {
            Ok(conn) => conn,
            Err(err) => {
                self.mark_peer_addr_as_needed(peer_pubkey).await;
                return Err(err);
            }
        };

        conn.rpc_hello(self.federation_id)
            .await
            .context(HandshakeSnafu { peer_pubkey })?;

        trace!(target: LOG_TARGET, %peer_pubkey, "Adding new connection to the pool");
        self.iroh_connections
            .lock()
            .await
            .insert(node_id, conn.clone());

        trace!(target: LOG_TARGET, %peer_pubkey, "Returning the connection");

        Ok(conn)
    }

    pub fn endpoint(&self) -> &iroh::Endpoint {
        &self.endpoint
    }

    pub fn federation_id(&self) -> FederationId {
        self.federation_id
    }

    pub async fn handle_address_update(&self, update: Signed<AddressUpdate>) -> WhateverResult<()> {
        Self::handle_address_update_static(&self.db, update).await
    }

    pub async fn handle_address_update_static(
        db: &Database,
        update: Signed<AddressUpdate>,
    ) -> WhateverResult<()> {
        let peer_pubkey = update.peer_pubkey;
        update
            .verify_signature((), peer_pubkey, update.sig)
            .whatever_context("Invalid signature")?;

        db.write_with_expect(|ctx| Self::merge_verified_address(ctx, &update))
            .await;
        Ok(())
    }

    /// Store an already verified contact only if it advances the peer's
    /// timestamp.
    pub(crate) fn merge_verified_address(
        ctx: &WriteTransactionCtx,
        update: &Signed<AddressUpdate>,
    ) -> DbResult<()> {
        let peer_pubkey = update.peer_pubkey;
        let mut tbl = ctx.open_table(&peer_addresses::TABLE)?;

        if let Some(existing) = tbl.get(&peer_pubkey)? {
            if update.timestamp <= existing.value().timestamp {
                return Ok(());
            }
        }
        trace!(
            target: LOG_TARGET,
            %peer_pubkey,
            "Updated peer address"
        );
        tbl.insert(&peer_pubkey, update)?;

        Ok(())
    }

    pub async fn get_peer_iroh_addr(
        &self,
        peer_pubkey: PeerPubkey,
    ) -> WhateverResult<Option<iroh::PublicKey>> {
        Self::get_peer_iroh_addr_static(&self.db, peer_pubkey).await
    }

    pub async fn get_peer_iroh_addr_static(
        db: &Database,
        peer_pubkey: PeerPubkey,
    ) -> WhateverResult<Option<iroh::PublicKey>> {
        let Some(addr) = Self::get_peer_addr_static(db, peer_pubkey).await else {
            return Ok(None);
        };

        match addr.addr {
            PeerAddress::Iroh(addr) => {
                let endpoint_id: iroh_base::EndpointId = addr.try_into()?;
                Ok(Some(endpoint_id))
            }
        }
    }

    pub async fn get_peer_addr(&self, peer_pubkey: PeerPubkey) -> Option<Signed<AddressUpdate>> {
        Self::get_peer_addr_static(&self.db, peer_pubkey).await
    }

    /// Look up the latest signed address without scheduling discovery.
    pub async fn get_peer_addr_static(
        db: &Database,
        peer_pubkey: PeerPubkey,
    ) -> Option<Signed<AddressUpdate>> {
        db.read_with_expect(|ctx| {
            let tbl_updates = ctx.open_table(&peer_addresses::TABLE)?;
            Ok(tbl_updates.get(&peer_pubkey)?.map(|g| g.value()))
        })
        .await
    }

    pub async fn insert_own_address_update(&self, peer_secret: &PeerSeckey) -> WhateverResult<()> {
        let update = self.get_own_address_update(peer_secret).await?;
        self.handle_address_update(update).await?;
        Ok(())
    }

    async fn get_own_address_update(
        &self,
        peer_secret: &PeerSeckey,
    ) -> WhateverResult<Signed<AddressUpdate>> {
        let update = Signed::new_sign(
            (),
            AddressUpdate {
                timestamp: Timestamp::now().whatever_context("Cannot timestamp local address")?,
                peer_pubkey: peer_secret.pubkey(),
                addr: PeerAddress::Iroh(self.endpoint.id().into()),
            },
            *peer_secret,
        );
        Ok(update)
    }
}
