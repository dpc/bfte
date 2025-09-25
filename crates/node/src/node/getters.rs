use std::sync::Arc;

use bfte_consensus::consensus::Consensus;
use bfte_consensus_core::peer::PeerSeckey;
use bfte_db::Database;

use super::Node;
use crate::connection_pool::ConnectionPool;
use crate::derive_secret_ext::DeriveSecretExt as _;

impl Node {
    pub(crate) fn db(&self) -> &Arc<Database> {
        &self.db
    }

    pub(crate) fn connection_pool(&self) -> &Arc<tokio::sync::RwLock<Arc<ConnectionPool>>> {
        &self.connection_pool
    }

    pub(crate) async fn iroh_endpoint(&self) -> iroh::Endpoint {
        self.connection_pool.read().await.endpoint().clone()
    }

    pub(crate) fn root_secret(&self) -> Option<bfte_derive_secret::DeriveableSecret> {
        self.unlocked.get().map(|u| u.root_secret)
    }

    pub(crate) fn peer_pubkey(&self) -> Option<bfte_consensus_core::peer::PeerPubkey> {
        self.unlocked.get().map(|u| u.peer_pubkey)
    }

    pub(crate) fn get_peer_secret_expect(&self) -> PeerSeckey {
        self.root_secret()
            .expect("Must contain root secret to participate")
            .get_peer_seckey()
            .expect("Level verified by now")
    }

    pub(crate) fn consensus(&self) -> &Arc<Consensus> {
        &self.consensus
    }
}
