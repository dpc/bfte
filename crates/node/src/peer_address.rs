use std::fmt;
use std::str::FromStr;

use bfte_consensus_core::bincode::CONSENSUS_BINCODE_CONFIG;
use bfte_consensus_core::peer::PeerPubkey;
use bfte_consensus_core::signed::{Hashable, Signable, Signed};
use bfte_consensus_core::timestamp::Timestamp;
use bfte_db::Database;
use bfte_node_core::address::PeerAddress;
use bfte_util_bincode::decode_whole;
use bfte_util_error::WhateverResult;
use bincode::{Decode, Encode};
use snafu::{ResultExt as _, Whatever, whatever};
use tracing::trace;

use crate::Node;
use crate::connection_pool::tables::{peer_addresses, peer_addresses_we_track};

const LOG_TARGET: &str = "bfte::node::peer-addr";

#[derive(Clone, Debug, Encode, Decode)]
pub struct AddressUpdate {
    pub timestamp: Timestamp,
    pub peer_pubkey: PeerPubkey,
    pub addr: PeerAddress,
}

impl Hashable for AddressUpdate {}

impl Signable for AddressUpdate {
    const TAG: [u8; 4] = *b"adup";
}

impl fmt::Display for AddressUpdate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_fmt(format_args!(
            "{}",
            data_encoding::BASE32_NOPAD.encode_display(
                &bincode::encode_to_vec(self, CONSENSUS_BINCODE_CONFIG).expect("Can't fail")
            )
        ))
    }
}

impl FromStr for AddressUpdate {
    type Err = Whatever;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let bytes = data_encoding::BASE32_NOPAD
            .decode(s.as_bytes())
            .whatever_context("Failed to decode base32")?;
        decode_whole(&bytes, CONSENSUS_BINCODE_CONFIG).whatever_context("Failed to decode bincode")
    }
}

impl Node {
    pub(crate) async fn insert_own_address_update(&self) -> WhateverResult<()> {
        let update = self.get_own_address_update().await?;
        Self::handle_address_update(self.db(), update).await?;
        Ok(())
    }

    async fn get_own_address_update(&self) -> WhateverResult<Signed<AddressUpdate>> {
        if self.root_secret().is_none() {
            whatever!("Peer secret is not set");
        }
        let seckey = self.get_peer_secret_expect();
        let update = Signed::new_sign(
            AddressUpdate {
                timestamp: Timestamp::now(),
                peer_pubkey: seckey.pubkey(),
                addr: PeerAddress::Iroh(self.iroh_endpoint().node_id().into()),
            },
            seckey,
        );
        Ok(update)
    }

    pub async fn handle_address_update(
        db: &Database,
        update: Signed<AddressUpdate>,
    ) -> WhateverResult<()> {
        let peer_pubkey = update.peer_pubkey;
        update
            .verify_signature(peer_pubkey, update.sig)
            .whatever_context("Invalid signature")?;

        db.write_with_expect(|ctx| {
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
            tbl.insert(&peer_pubkey, &update)?;

            Ok(())
        })
        .await;

        Ok(())
    }

    pub(crate) async fn get_peer_iroh_addr(
        db: &Database,
        peer_pubkey: PeerPubkey,
    ) -> WhateverResult<Option<iroh::NodeId>> {
        let Some(addr) = Self::get_peer_addr(db, peer_pubkey).await else {
            return Ok(None);
        };

        match addr.addr {
            PeerAddress::Iroh(addr) => Ok(Some(addr.try_into()?)),
        }
    }

    pub(crate) async fn get_peer_addr(
        db: &Database,
        peer_pubkey: PeerPubkey,
    ) -> Option<Signed<AddressUpdate>> {
        db.write_with_expect(|ctx| {
            let tbl_updates = ctx.open_table(&peer_addresses::TABLE)?;

            if let Some(existing) = tbl_updates.get(&peer_pubkey)?.map(|g| g.value()) {
                return Ok(Some(existing));
            } else {
                let mut tbl_tracking = ctx.open_table(&peer_addresses_we_track::TABLE)?;
                tbl_tracking.insert(&peer_pubkey, &())?;
            }

            Ok(None)
        })
        .await
    }
}
