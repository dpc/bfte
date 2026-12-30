use std::sync::Arc;
use std::time::Duration;

use bfte_consensus_core::ver::ConsensusVersion;
use bfte_db::Database;
use bfte_derive_secret::DeriveableSecret;
use bfte_node_core::address::PeerAddress;
use iroh::address_lookup::memory::MemoryLookup;
use iroh::{Endpoint, RelayMode};

use super::Node;
use crate::connection_pool::ConnectionPool;
use crate::derive_secret_ext::DeriveSecretExt as _;

#[tokio::test(flavor = "multi_thread")]
async fn failed_unlock_can_retry_and_serve_the_new_invite() {
    let secret = DeriveableSecret::generate();
    let db = Arc::new(Database::new_in_memory().await.unwrap());
    let consensus =
        Node::consensus_init_static(db.clone(), secret, vec![], ConsensusVersion::new(1, 0))
            .await
            .unwrap();
    Node::init_static(&db).await;
    let id = consensus.federation_id();
    let local =
        || Endpoint::builder(iroh::endpoint::presets::Minimal).relay_mode(RelayMode::Disabled);
    let initial = ConnectionPool::new(db.clone(), local().bind().await.unwrap(), id).await;
    let (started, app_started) = tokio::sync::oneshot::channel();
    let app: bfte_node_app_core::RunNodeAppFn = Box::new(move |_, _, _, _, _| {
        started.send(()).unwrap();
        Box::pin(std::future::pending())
    });
    let node = Node::with_connection_pool(consensus, Some(app), true, initial.clone(), false);
    let original = node.generate_invite_code().await.unwrap();
    node.unlock_with_pool(secret, async { snafu::whatever!("bind failed") })
        .await
        .unwrap_err();
    assert!(node.root_secret().is_none());
    assert!(node.app_fn.lock().unwrap().is_some());
    assert!(Arc::ptr_eq(&initial, &*node.connection_pool.read().await));

    let replacement = local()
        .secret_key(secret.get_iroh_secret().unwrap())
        .bind()
        .await
        .unwrap();
    let endpoint_id = replacement.id();
    let lookup = MemoryLookup::new();
    lookup.add_endpoint_info(initial.endpoint().addr());
    lookup.add_endpoint_info(replacement.addr());
    node.unlock_with_pool(secret, async {
        Ok(ConnectionPool::new(db, replacement, id).await)
    })
    .await
    .unwrap();
    node.unlock_secret(secret).await.unwrap();
    let fresh = node.generate_invite_code().await.unwrap();
    assert_ne!(fresh.address, original.address);
    assert_eq!(fresh.address, PeerAddress::Iroh(endpoint_id.into()));

    let client = local().address_lookup(lookup).bind().await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        app_started.await.unwrap();
        for invite in [fresh, original] {
            let db = Arc::new(Database::new_in_memory().await.unwrap());
            let joined = Node::consensus_join_static(db, &invite, client.clone())
                .await
                .unwrap();
            assert_eq!(joined.federation_id(), id);
        }
    })
    .await
    .unwrap();
    client.close().await;
}
