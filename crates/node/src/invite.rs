use bfte_consensus::consensus::Consensus;
use bfte_invite::Invite;
use bfte_node_core::address::{IrohAddress, PeerAddress};
use bfte_util_error::WhateverResult;

use crate::Node;

impl Node {
    pub async fn generate_invite_code(&self) -> WhateverResult<Invite> {
        let consensus = self.consensus();
        let iroh_addr: IrohAddress = self.iroh_endpoint().await.id().into();

        Ok(generate_invite(consensus, PeerAddress::Iroh(iroh_addr)).await)
    }
}

/// Assemble an invite from activated history and the local bootstrap address.
pub(crate) async fn generate_invite(consensus: &Consensus, address: PeerAddress) -> Invite {
    let finality_boundary = consensus.get_finality_consensus().await;
    let block = if let Some(finality_boundary) = finality_boundary {
        consensus.get_prev_notarized_block(finality_boundary).await
    } else {
        None
    };
    let init_params = consensus.get_init_params_hash_and_len().await;

    Invite {
        init_params,
        pin: block.map(|b| (b.round, b.hash())),
        address,
    }
}
