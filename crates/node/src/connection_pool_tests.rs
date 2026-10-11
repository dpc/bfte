use bfte_consensus_core::Signature;
use bfte_consensus_core::bincode::RPC_BINCODE_CONFIG;
use bfte_consensus_core::peer::{PeerPubkey, PeerSeckey};
use bfte_consensus_core::signed::Signed;
use bfte_consensus_core::timestamp::Timestamp;
use bfte_db::Database;
use bfte_node_core::address::{IrohAddress, PeerAddress};

use crate::connection_pool::ConnectionPool;
use crate::connection_pool::tables::peer_addresses;
use crate::peer_address::AddressUpdate;
use crate::rpc_bincode::{check_message_size, decode_message};

#[tokio::test(flavor = "multi_thread")]
async fn wire_decoded_malformed_key_is_rejected_without_storing_address() {
    let db = Database::new_in_memory().await.unwrap();
    db.write_with_expect(|ctx| {
        ctx.open_table(&peer_addresses::TABLE)?;
        Ok(())
    })
    .await;
    let peer_pubkey = PeerPubkey::from_bytes([2; 32]);
    let update = Signed::new(
        AddressUpdate {
            timestamp: Timestamp::ZERO,
            peer_pubkey,
            addr: PeerAddress::Iroh(IrohAddress::from_bytes(
                PeerSeckey::from([7; 32]).pubkey().to_bytes(),
            )),
        },
        Signature::default(),
    );
    check_message_size(&update).unwrap();
    let bytes = bincode::encode_to_vec(&update, RPC_BINCODE_CONFIG).unwrap();
    let decoded: Signed<AddressUpdate> = decode_message(&bytes).unwrap();
    assert_eq!(decoded.peer_pubkey, peer_pubkey);
    let error = ConnectionPool::handle_address_update_static(&db, decoded)
        .await
        .unwrap_err();
    assert_eq!(error.to_string(), "Invalid signature");
    db.read_with_expect(|ctx| {
        assert!(
            ctx.open_table(&peer_addresses::TABLE)?
                .get(&peer_pubkey)?
                .is_none()
        );
        Ok(())
    })
    .await;
}
