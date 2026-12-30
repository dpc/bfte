// SPDX-License-Identifier: MIT

use bfte_consensus_core::federation_id::FederationId;
use bfte_invite::{Invite, InviteString};
use bfte_node_core::address::PeerAddress;
use serde::Deserialize as _;
use serde::de::value::{Error, StrDeserializer};

#[test]
fn pasted_invite_round_trips_canonically() {
    let invite = Invite {
        pin: None,
        init_params: (FederationId(Default::default()), 1u32.into()),
        address: PeerAddress::Iroh(Default::default()),
    };
    let canonical = invite.to_string();
    let pasted = format!(" \t{canonical}\r\n");

    assert_eq!(pasted.parse::<Invite>().unwrap().to_string(), canonical);
    let via_serde = InviteString::deserialize(StrDeserializer::<Error>::new(&pasted)).unwrap();
    assert_eq!(Invite::from(via_serde).to_string(), canonical);

    let mut split = canonical;
    split.insert(1, ' ');
    for invalid in [&split, " \t\n", ""] {
        assert!(invalid.parse::<Invite>().is_err());
        assert!(InviteString::deserialize(StrDeserializer::<Error>::new(invalid)).is_err());
    }
}
