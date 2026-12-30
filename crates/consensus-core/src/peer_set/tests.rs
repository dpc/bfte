use super::{InvalidPeerSet, PeerSet};
use crate::bincode::CONSENSUS_BINCODE_CONFIG;
use crate::block::BlockHeader;
use crate::consensus_params::ConsensusParams;
use crate::num_peers::MAX_PEERS;
use crate::peer::{PeerIdx, PeerPubkey, PeerSeckey};
use crate::signed::{InvalidNotarizationError, Notarized, Signable as _};

#[test]
fn unusable_committee_keys_are_rejected_at_construction_and_decode() {
    for key in [PeerPubkey::from_bytes([2; 32]), PeerPubkey::ZERO] {
        assert!(matches!(
            PeerSet::new([key]),
            Err(InvalidPeerSet::InvalidKey { key: rejected, .. }) if rejected == key
        ));
        let bytes = bincode::encode_to_vec([key].as_slice(), CONSENSUS_BINCODE_CONFIG).unwrap();
        assert!(
            bincode::decode_from_slice::<PeerSet, _>(&bytes, CONSENSUS_BINCODE_CONFIG).is_err()
        );
    }
}

#[test]
fn canonical_committee_for_every_supported_size() {
    let mut keys: Vec<_> = (0..=u8::MAX)
        .map(|i| PeerSeckey::from([i; 32]).pubkey())
        .collect();
    keys.sort_unstable();
    assert!(PeerSet::new([]).is_err());
    assert!(PeerSet::new(keys.clone()).is_err());
    for size in 1..=MAX_PEERS {
        let expected = &keys[..size];
        let mut params = ConsensusParams::new_test_dummy();
        params.peers = PeerSet::new(expected.iter().rev().chain(expected).copied()).unwrap();
        assert_eq!(params.peers.as_slice(), expected);
        assert_eq!(params.num_peers().total(), size);
        assert_eq!(params.num_peers().threshold(), size - (size - 1) / 3);
        let bytes = bincode::encode_to_vec(expected, CONSENSUS_BINCODE_CONFIG).unwrap();
        assert_eq!(
            bincode::encode_to_vec(&params.peers, CONSENSUS_BINCODE_CONFIG).unwrap(),
            bytes
        );
        assert_eq!(ConsensusParams::from_raw(&params.to_raw()).unwrap(), params);
    }
}

#[test]
fn repeated_key_cannot_supply_a_quorum() {
    let [a, b] = [1, 2].map(|n| PeerSeckey::from([n; 32]));
    let mut params = ConsensusParams::new_test_dummy();
    params.peers = PeerSet::new([a.pubkey(), b.pubkey(), b.pubkey(), b.pubkey()]).unwrap();
    let header = BlockHeader::new_dummy(0.into(), &params);
    let idx = params.find_peer_idx(b.pubkey()).unwrap();
    let sig = header.sign_with(params.hash().into(), b);
    let repeated = Notarized::new(header, [(idx, sig); 3]);
    assert_eq!(
        repeated.verify_sigs(params.hash().into(), &params),
        Err(InvalidNotarizationError::NotEnoughSignatures)
    );
    let mut valid = Notarized::new(
        header,
        [
            (idx, sig),
            (
                params.find_peer_idx(a.pubkey()).unwrap(),
                header.sign_with(params.hash().into(), a),
            ),
        ],
    );
    valid.verify_sigs(params.hash().into(), &params).unwrap();
    for peer_idx in [PeerIdx::new(2), PeerIdx::MAX] {
        valid.sigs.insert(peer_idx, sig);
        assert_eq!(
            valid.verify_sigs(params.hash().into(), &params),
            Err(InvalidNotarizationError::InvalidPeerSignature { peer_idx })
        );
        valid.sigs.remove(&peer_idx);
    }
}
