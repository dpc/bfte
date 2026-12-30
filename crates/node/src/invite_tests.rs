use std::sync::Arc;
use std::time::Duration;

use bfte_consensus::consensus::Consensus;
use bfte_consensus_core::block::{BlockHeader, BlockPayloadRaw, BlockRound};
use bfte_consensus_core::consensus_params::ConsensusParams;
use bfte_consensus_core::msg::{
    FinalityVoteUpdate, WaitFinalityVoteResponse, WaitNotarizedBlockResponse,
};
use bfte_consensus_core::peer::{PeerIdx, PeerSeckey};
use bfte_consensus_core::peer_set::PeerSet;
use bfte_consensus_core::signed::{Notarized, Signable as _, Signed};
use bfte_consensus_core::timestamp::Timestamp;
use bfte_consensus_core::ver::ConsensusVersion;
use bfte_db::Database;
use bfte_node_core::address::{IrohAddress, PeerAddress};

use crate::invite::generate_invite;

/// Real consensus transitions feeding the production invite assembler.
struct Fixture {
    /// Initialized single-member consensus.
    consensus: Consensus,
    /// Member authenticating notarization and finality.
    key: PeerSeckey,
}

impl Fixture {
    async fn new() -> Self {
        let key = PeerSeckey::generate();
        let params = ConsensusParams {
            prev_mid_block: None,
            peers: PeerSet::new(vec![key.pubkey()]).unwrap(),
            consensus_params_format_version: ConsensusParams::FORMAT_VERSION,
            init_core_module_cons_version: ConsensusVersion::new(1, 0),
            timestamp: Timestamp::ZERO,
            schedule_round: BlockRound::ZERO,
            apply_round: BlockRound::ZERO,
        };
        let consensus = Consensus::init(
            &params,
            Database::new_in_memory().await.unwrap().into(),
            None,
        )
        .await
        .unwrap();
        Self { consensus, key }
    }

    async fn notarize(&self, dummy: bool) -> BlockHeader {
        let (round, params) = self.consensus.get_current_round_and_params().await;
        let block = if dummy {
            BlockHeader::new_dummy(round, &params)
        } else {
            BlockHeader::builder()
                .consensus_params(&params)
                .round(round)
                .payload(&BlockPayloadRaw::empty())
                .timestamp(Timestamp::ZERO)
                .maybe_prev(self.consensus.get_prev_notarized_block(round).await)
                .build()
        };
        self.consensus
            .process_notarized_block_response(
                PeerIdx::MIN,
                WaitNotarizedBlockResponse {
                    block: Notarized::new(
                        block,
                        [(
                            PeerIdx::MIN,
                            block.sign_with(self.consensus.federation_id(), self.key),
                        )],
                    ),
                    payload: BlockPayloadRaw::empty(),
                },
            )
            .await
            .unwrap();
        block
    }

    async fn finalize(&self, block: BlockHeader) {
        self.consensus
            .process_finality_vote_update_response(
                self.key.pubkey(),
                WaitFinalityVoteResponse {
                    updates: vec![Signed::new_sign(
                        self.consensus.federation_id(),
                        FinalityVoteUpdate(block.round),
                        self.key,
                    )],
                    certificates: vec![],
                },
            )
            .await
            .unwrap();
        assert_eq!(
            self.consensus.get_finality_consensus().await,
            Some(block.round.next_expect())
        );
    }

    async fn assert_pin(&self, block: Option<BlockHeader>) {
        let address = PeerAddress::Iroh(IrohAddress::from_bytes(self.key.pubkey().to_bytes()));
        let invite = generate_invite(&self.consensus, address).await;
        assert_eq!(invite.pin, block.map(|block| (block.round, block.hash())));
        assert_eq!(invite.address, address);
        assert_eq!(
            invite.init_params,
            self.consensus.get_init_params_hash_and_len().await
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn invite_without_activated_finality_has_no_pin() {
    let fixture = Fixture::new().await;
    assert_eq!(fixture.consensus.get_finality_consensus().await, None);
    fixture.assert_pin(None).await;
    fixture.notarize(false).await;
    assert_eq!(fixture.consensus.get_finality_consensus().await, None);
    fixture.assert_pin(None).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn invite_pins_finalized_round_zero() {
    let fixture = Fixture::new().await;
    let block = fixture.notarize(false).await;
    assert_eq!(block.round, BlockRound::ZERO);
    fixture.finalize(block).await;
    fixture.assert_pin(Some(block)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn invite_pins_latest_finalized_real_block_across_dummy_gaps() {
    let fixture = Fixture::new().await;
    for _ in 0..5 {
        fixture.notarize(true).await;
    }
    let first = fixture.notarize(false).await;
    assert_eq!(first.round, BlockRound::new(5));
    fixture.finalize(first).await;
    fixture.assert_pin(Some(first)).await;
    for _ in 0..2 {
        fixture.notarize(true).await;
    }
    let latest = fixture.notarize(false).await;
    assert_eq!(latest.round, BlockRound::new(8));
    fixture.assert_pin(Some(first)).await;
    fixture.finalize(latest).await;
    fixture.assert_pin(Some(latest)).await;
    fixture.notarize(false).await;
    fixture.assert_pin(Some(latest)).await;
}

/// Bootstrap over local Iroh without DNS, relays or a running application.
#[tokio::test(flavor = "multi_thread")]
async fn join_preserves_vote_domain_and_excludes_legacy_transport() {
    use iroh::address_lookup::memory::MemoryLookup;
    use iroh::endpoint::{ConnectError, ConnectingError, ConnectionError, TransportErrorCode};
    use iroh::{Endpoint, RelayMode};

    use crate::Node;
    use crate::connection_pool::ConnectionPool;
    use crate::peer_address::AddressUpdate;

    let fixture = Fixture::new().await;
    let server = Endpoint::builder(iroh::endpoint::presets::Minimal)
        .relay_mode(RelayMode::Disabled)
        .bind()
        .await
        .unwrap();
    let id = server.id();
    let invite = generate_invite(&fixture.consensus, PeerAddress::Iroh(id.into())).await;
    let lookup = MemoryLookup::new();
    lookup.add_endpoint_info(server.addr());
    fixture.notarize(true).await;
    let block = fixture.notarize(false).await;
    fixture.finalize(block).await;
    let pinned = generate_invite(&fixture.consensus, invite.address).await;
    assert_eq!(invite.pin, None);
    assert_eq!(pinned.pin, Some((BlockRound::new(1), block.hash())));
    let (_, params) = fixture.consensus.get_current_round_and_params().await;
    let key = fixture.key;
    let source_id = fixture.consensus.federation_id();
    Node::init_static(fixture.consensus.db()).await;
    let pool = ConnectionPool::new(fixture.consensus.db().clone(), server, source_id).await;
    let source = Node::with_connection_pool(fixture.consensus, None, true, pool.clone(), true);
    let client = Endpoint::builder(iroh::endpoint::presets::Minimal)
        .relay_mode(RelayMode::Disabled)
        .address_lookup(lookup)
        .bind()
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        let db = Arc::new(Database::new_in_memory().await.unwrap());
        assert!(matches!(
            Node::consensus_join_static(db.clone(), &invite, client.clone()).await,
            Err(crate::join::NodeJoinError::NoContact)
        ));
        assert!(matches!(
            Consensus::open(db.clone()).await,
            Err(bfte_consensus::consensus::OpenError::NotInitialized)
        ));
        pool.handle_address_update(Signed::new_sign(
            (),
            AddressUpdate {
                timestamp: Timestamp::now().unwrap(),
                peer_pubkey: key.pubkey(),
                addr: invite.address,
            },
            key,
        ))
        .await
        .unwrap();
        assert_join_contacts(&client, &pinned, key, &params, block).await;
        assert_join_pin(&client, &pinned, key, &params, block).await;
        let pool = ConnectionPool::new(db.clone(), client.clone(), invite.federation_id()).await;
        let joined = Node::consensus_join_static(db.clone(), &invite, client.clone())
            .await
            .unwrap();
        assert_eq!(joined.federation_id(), invite.federation_id());
        drop(joined);
        let reopened = Consensus::open(db).await.unwrap();
        assert_eq!(
            pool.connect(key.pubkey()).await.unwrap().alpn(),
            b"bfte-p2p-v2"
        );
        let err = client.connect(id, b"bfte-p2p-v1").await.unwrap_err();
        // TLS alert 120 is no_application_protocol.
        assert!(
            matches!(
                &err,
                ConnectError::Connecting {
                    source: ConnectingError::ConnectionError {
                        source: ConnectionError::ConnectionClosed(close),
                        ..
                    },
                    ..
                } if close.error_code == TransportErrorCode::crypto(120)
            ),
            "expected the peer to reject the legacy ALPN, got {err:?}"
        );
        reopened
            .process_notarized_block_response(
                PeerIdx::MIN,
                WaitNotarizedBlockResponse {
                    block: Notarized::new(block, [(PeerIdx::MIN, block.sign_with(source_id, key))]),
                    payload: BlockPayloadRaw::empty(),
                },
            )
            .await
            .unwrap();
    })
    .await
    .unwrap();
    client.close().await;
    drop(source);
}

/// Check both bootstrap verification and enforcement after reopening consensus.
async fn assert_join_pin(
    client: &iroh::Endpoint,
    invite: &bfte_invite::Invite,
    key: PeerSeckey,
    params: &ConsensusParams,
    block: BlockHeader,
) {
    use bfte_consensus::consensus::{InitError, OpenError, ProcessNotarizedBlockError};

    use crate::Node;
    use crate::join::NodeJoinError;

    let mut alternative = block;
    alternative.timestamp = Timestamp::from(1);
    let round = block.round;
    let expected_hash = block.hash();
    let other_hash = alternative.hash();

    let db = Arc::new(Database::new_in_memory().await.unwrap());
    let mut wrong_invite = invite.clone();
    wrong_invite.pin = Some((round, other_hash));
    assert!(matches!(
        Node::consensus_join_static(db.clone(), &wrong_invite, client.clone()).await,
        Err(NodeJoinError::PeerRequest { source })
            if source.to_string().contains("Mismatched hash block from peer")
    ));
    assert!(matches!(
        Consensus::open(db).await,
        Err(OpenError::NotInitialized)
    ));

    let db = Arc::new(Database::new_in_memory().await.unwrap());
    let joined = Node::consensus_join_static(db.clone(), invite, client.clone())
        .await
        .unwrap();
    drop(joined);
    let reopened = Consensus::open(db.clone()).await.unwrap();
    assert!(matches!(
        Consensus::init(params, db, Some((round, other_hash))).await,
        Err(InitError::ConflictingPin { round: conflict_round, existing, requested })
            if (conflict_round, existing, requested) == (round, expected_hash, other_hash)
    ));

    let response = |header: BlockHeader| WaitNotarizedBlockResponse {
        block: Notarized::new(
            header,
            [(PeerIdx::MIN, header.sign_with(invite.federation_id(), key))],
        ),
        payload: BlockPayloadRaw::empty(),
    };
    assert!(matches!(
        reopened
            .process_notarized_block_response(PeerIdx::MIN, response(alternative))
            .await,
        Err(ProcessNotarizedBlockError::RoundInvariant { .. })
    ));
    reopened
        .process_notarized_block_response(PeerIdx::MIN, response(block))
        .await
        .unwrap();
    assert_eq!(reopened.get_current_round().await, round.next_expect());
}

/// A bootstrap peer can supply valid contacts even when the local database
/// rejects the federation or pin.
async fn assert_join_contacts(
    client: &iroh::Endpoint,
    invite: &bfte_invite::Invite,
    key: PeerSeckey,
    params: &ConsensusParams,
    block: BlockHeader,
) {
    use bfte_consensus::consensus::InitError;

    use crate::Node;
    use crate::connection_pool::ConnectionPool;
    use crate::join::NodeJoinError;
    use crate::peer_address::AddressUpdate;

    let other = Fixture::new().await;
    let db = other.consensus.db().clone();
    ConnectionPool::init_static(&db).await;
    assert!(matches!(
        Node::consensus_join_static(db.clone(), invite, client.clone()).await,
        Err(NodeJoinError::Init {
            source: InitError::AlreadyInitialized
        })
    ));
    assert!(
        ConnectionPool::get_peer_addr_static(&db, key.pubkey())
            .await
            .is_none()
    );

    let db = Arc::new(Database::new_in_memory().await.unwrap());
    ConnectionPool::init_static(&db).await;
    let wrong = BlockHeader::new_dummy(block.round, params).hash();
    Consensus::init(params, db.clone(), Some((block.round, wrong)))
        .await
        .unwrap();
    assert!(matches!(
        Node::consensus_join_static(db.clone(), invite, client.clone()).await,
        Err(NodeJoinError::Init {
            source: InitError::ConflictingPin { .. }
        })
    ));
    assert!(
        ConnectionPool::get_peer_addr_static(&db, key.pubkey())
            .await
            .is_none()
    );

    let db = Arc::new(Database::new_in_memory().await.unwrap());
    let timestamp = Timestamp::from(u64::MAX);
    ConnectionPool::handle_address_update_static(
        &db,
        Signed::new_sign(
            (),
            AddressUpdate {
                timestamp,
                peer_pubkey: key.pubkey(),
                addr: PeerAddress::Iroh(client.id().into()),
            },
            key,
        ),
    )
    .await
    .unwrap();
    Node::consensus_join_static(db.clone(), invite, client.clone())
        .await
        .unwrap();
    assert_eq!(
        ConnectionPool::get_peer_addr_static(&db, key.pubkey())
            .await
            .unwrap()
            .timestamp,
        timestamp
    );
}

/// Only the replacement committee member has a usable address.
#[tokio::test(flavor = "multi_thread")]
async fn join_can_bootstrap_from_the_pin_alone() {
    use iroh::address_lookup::memory::MemoryLookup;
    use iroh::{Endpoint, RelayMode};

    use crate::Node;
    use crate::connection_pool::ConnectionPool;
    use crate::peer_address::AddressUpdate;

    let mut fixture = Fixture::new().await;
    let original = fixture.key;
    let replacement = PeerSeckey::generate();
    let (_, params) = fixture.consensus.get_current_round_and_params().await;
    let first = fixture.notarize(false).await;
    fixture.notarize(true).await;
    let third = fixture.notarize(false).await;
    fixture.finalize(third).await;
    fixture
        .consensus
        .db()
        .write_with_expect(|ctx| {
            fixture.consensus.consensus_params_change_tx(
                ctx,
                first.round,
                Timestamp::ZERO,
                PeerSet::new(vec![replacement.pubkey()]).unwrap(),
            )?;
            fixture
                .consensus
                .application_processed_tx(ctx, third.round.next_expect())
        })
        .await;
    for _ in 3..params.consensus_params_schedulign_delay() {
        fixture.notarize(true).await;
    }
    fixture.key = replacement;
    let block = fixture.notarize(false).await;
    fixture.finalize(block).await;

    let local =
        || Endpoint::builder(iroh::endpoint::presets::Minimal).relay_mode(RelayMode::Disabled);
    let server = local().bind().await.unwrap();
    let invite = generate_invite(&fixture.consensus, PeerAddress::Iroh(server.id().into())).await;
    let lookup = MemoryLookup::new();
    lookup.add_endpoint_info(server.addr());
    let client = local().address_lookup(lookup).bind().await.unwrap();
    Node::init_static(fixture.consensus.db()).await;
    let pool = ConnectionPool::new(
        fixture.consensus.db().clone(),
        server,
        invite.federation_id(),
    )
    .await;
    let source = Node::with_connection_pool(fixture.consensus, None, true, pool.clone(), true);
    let db = Arc::new(Database::new_in_memory().await.unwrap());
    let address = |key: PeerSeckey, addr| {
        Signed::new_sign(
            (),
            AddressUpdate {
                timestamp: Timestamp::ZERO,
                peer_pubkey: key.pubkey(),
                addr,
            },
            key,
        )
    };
    pool.handle_address_update(address(
        original,
        PeerAddress::Iroh(IrohAddress::from_bytes([2; 32])),
    ))
    .await
    .unwrap();
    assert!(matches!(
        Node::consensus_join_static(db.clone(), &invite, client.clone()).await,
        Err(crate::join::NodeJoinError::NoContact)
    ));
    pool.handle_address_update(address(replacement, invite.address))
        .await
        .unwrap();
    Node::consensus_join_static(db.clone(), &invite, client.clone())
        .await
        .unwrap();
    assert!(
        ConnectionPool::get_peer_addr_static(&db, original.pubkey())
            .await
            .is_none()
    );
    assert_eq!(
        ConnectionPool::get_peer_addr_static(&db, replacement.pubkey())
            .await
            .unwrap()
            .addr,
        invite.address
    );
    client.close().await;
    drop(source);
}
