use bfte_consensus_core::Signature;
use bfte_consensus_core::peer::{PeerPubkey, PeerSeckey};
use bfte_consensus_core::signed::{Hashable, InvalidSignatureError, Signable, Signed};
use bincode::Encode;

/// Small deterministic payload for exercising the public verification API.
#[derive(Encode)]
struct Message(u8);

impl Hashable for Message {}

impl Signable for Message {
    type Context = ();
    const TAG: [u8; 4] = *b"test";
}

#[test]
fn malformed_public_key_returns_invalid_signature() {
    let bytes = [2; 32];
    assert!(ed25519_dalek::VerifyingKey::from_bytes(&bytes).is_err());
    let message = Signed::new(Message(42), Signature::default());
    assert!(matches!(
        message.verify_sig_peer_pubkey((), PeerPubkey::from_bytes(bytes)),
        Err(InvalidSignatureError)
    ));
}

#[test]
fn valid_keys_still_require_valid_signatures() {
    let key = PeerSeckey::from([7; 32]);
    let message = Signed::new_sign((), Message(42), key);
    message.verify_sig_peer_pubkey((), key.pubkey()).unwrap();
    assert!(matches!(
        Message(43).verify_signature((), key.pubkey(), message.sig),
        Err(InvalidSignatureError)
    ));
    assert!(matches!(
        message.verify_signature((), key.pubkey(), Signature::default()),
        Err(InvalidSignatureError)
    ));
}
