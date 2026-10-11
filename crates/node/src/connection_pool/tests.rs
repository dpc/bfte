use bfte_node_core::address::IrohAddress;

use super::*;

/// Isolate demand and queue consumption from periodic gossip scheduling.
async fn pool() -> ConnectionPool {
    let db = Arc::new(Database::new_in_memory().await.unwrap());
    ConnectionPool::init_static(&db).await;
    let endpoint = iroh::Endpoint::builder()
        .relay_mode(iroh::RelayMode::Disabled)
        .bind()
        .await
        .unwrap();
    ConnectionPool {
        db,
        endpoint,
        federation_id: FederationId::new(Default::default()),
        iroh_connections: Default::default(),
        peer_addr_needed: Default::default(),
        pull_task: AbortOnDropHandle::new(tokio::spawn(std::future::pending())),
        push_task: AbortOnDropHandle::new(tokio::spawn(std::future::pending())),
    }
}

async fn needed(pool: &ConnectionPool, peer: PeerPubkey) -> bool {
    pool.db
        .read_with_expect(|ctx| {
            Ok(ctx
                .open_table(&peer_addresses_we_need::TABLE)?
                .get(&peer)?
                .is_some())
        })
        .await
}

async fn missing_connect(pool: &ConnectionPool, peer: PeerPubkey) {
    assert!(matches!(
        pool.connect(peer).await,
        Err(ConnectError::UnknownPeer { peer_pubkey }) if peer_pubkey == peer
    ));
    assert!(needed(pool, peer).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn local_miss_enqueues_and_requeues_after_unsuccessful_pull_selection() {
    let pool = pool().await;
    let peer = PeerSeckey::from([7; 32]).pubkey();
    missing_connect(&pool, peer).await;
    missing_connect(&pool, peer).await;

    // With no query peer, selection consumes the demand without resolving it.
    assert!(
        ConnectionPool::pick_pull_need_gossip_pair(&pool.db)
            .await
            .is_none()
    );
    assert!(!needed(&pool, peer).await);
    missing_connect(&pool, peer).await;
    pool.endpoint.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn rpc_facing_address_misses_do_not_enqueue_discovery() {
    let pool = pool().await;
    let peer = PeerSeckey::from([7; 32]).pubkey();
    assert!(
        ConnectionPool::get_peer_addr_static(&pool.db, peer)
            .await
            .is_none()
    );
    assert!(pool.get_peer_addr(peer).await.is_none());
    assert!(pool.get_peer_iroh_addr(peer).await.unwrap().is_none());
    assert!(!needed(&pool, peer).await);
    pool.endpoint.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn selected_demand_can_install_signed_update_and_resolve_later() {
    let pool = pool().await;
    let target = PeerSeckey::from([7; 32]);
    let known = PeerSeckey::from([8; 32]);
    let address = pool.endpoint.id();
    pool.handle_address_update(Signed::new_sign(
        AddressUpdate {
            timestamp: Timestamp::now(),
            peer_pubkey: known.pubkey(),
            addr: PeerAddress::Iroh(address.into()),
        },
        known,
    ))
    .await
    .unwrap();
    missing_connect(&pool, target.pubkey()).await;
    assert_eq!(
        ConnectionPool::pick_pull_need_gossip_pair(&pool.db).await,
        Some((target.pubkey(), known.pubkey()))
    );
    assert!(!needed(&pool, target.pubkey()).await);

    // Exercise the same installation boundary as a successful pull response.
    pool.handle_address_update(Signed::new_sign(
        AddressUpdate {
            timestamp: Timestamp::now(),
            peer_pubkey: target.pubkey(),
            addr: PeerAddress::Iroh(address.into()),
        },
        target,
    ))
    .await
    .unwrap();
    assert_eq!(
        pool.get_peer_iroh_addr(target.pubkey()).await.unwrap(),
        Some(address)
    );
    assert!(!needed(&pool, target.pubkey()).await);

    // A self-connection fails at transport, not at the missing-address branch.
    assert!(matches!(
        pool.connect(target.pubkey()).await,
        Err(ConnectError::IrohConnect { .. })
    ));
    assert!(needed(&pool, target.pubkey()).await);
    pool.endpoint.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn invalid_known_address_preserves_resolution_error_without_enqueue() {
    let pool = pool().await;
    let peer = PeerSeckey::from([7; 32]);
    pool.handle_address_update(Signed::new_sign(
        AddressUpdate {
            timestamp: Timestamp::now(),
            peer_pubkey: peer.pubkey(),
            addr: PeerAddress::Iroh(IrohAddress::from_bytes([2; 32])),
        },
        peer,
    ))
    .await
    .unwrap();
    assert!(matches!(
        pool.connect(peer.pubkey()).await,
        Err(ConnectError::AddressResolve { .. })
    ));
    assert!(!needed(&pool, peer.pubkey()).await);
    pool.endpoint.close().await;
}
