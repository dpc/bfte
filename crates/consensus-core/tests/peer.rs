use bfte_consensus_core::peer::PeerPubkey;

#[test]
fn short_peer_key_preserves_printed_ends() {
    let peer = PeerPubkey::from_bytes(std::array::from_fn(|index| index as u8));
    let full = peer.to_string();
    assert_eq!(
        peer.to_short().to_string(),
        format!("{}...{}", &full[..7], &full[full.len() - 7..]),
    );
}
