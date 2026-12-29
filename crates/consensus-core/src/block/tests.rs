use hex_literal::hex;

use crate::block::{BlockHeader, BlockPayloadRaw, VerifyWithContentError};
use crate::consensus_params::ConsensusParams;
use crate::timestamp::Timestamp;

#[test]
fn dummy_content_requires_canonical_timestamp_and_padding() {
    let params = ConsensusParams::new_test_dummy();
    let canonical = BlockHeader::new_dummy(0.into(), &params);
    let payload = BlockPayloadRaw::empty();
    canonical
        .verify_with_content(params.hash(), params.len(), &payload)
        .unwrap();
    for offset in 0..4 {
        let mut malformed = canonical;
        if offset == 0 {
            malformed.timestamp = Timestamp::from(1);
        } else {
            malformed.padding[offset - 1] = 1;
        }
        assert!(malformed.is_dummy());
        assert!(matches!(
            malformed.verify_with_content(params.hash(), params.len(), &payload),
            Err(VerifyWithContentError::NoncanonicalDummy)
        ));
    }
}

#[test]
fn ordinary_content_keeps_timestamp_and_padding_policy() {
    let params = ConsensusParams::new_test_dummy();
    let payload = BlockPayloadRaw::empty();
    let mut header = BlockHeader::builder()
        .round(0.into())
        .consensus_params(&params)
        .payload(&payload)
        .timestamp(Timestamp::from(1))
        .build();
    header.padding = [1, 2, 3];
    assert!(!header.is_dummy());
    header
        .verify_with_content(params.hash(), params.len(), &payload)
        .unwrap();
}

#[test]
fn block_header_size_sanity() {
    let block = BlockHeader::new_dummy(0.into(), &ConsensusParams::new_test_dummy());
    let encoded = bincode::encode_to_vec(block, crate::bincode::CONSENSUS_BINCODE_CONFIG)
        .expect("Can't fail");
    assert_eq!(
        encoded.len(),
        // Nice round number so it can potentially be compactly
        // mass-stored.
        128,
        "Size mismatch {}",
        data_encoding::HEXLOWER.encode_display(&encoded),
    )
}

#[test]
fn block_header_fixture() {
    for (round, hash_fixture) in [
        (
            0,
            hex!("9cdd532d9ac13470cd87553c57f68e30bdebf2b1720efc9c4e33128976161ace"),
        ),
        (
            1,
            hex!("23e7d72d7637057879682b5bb3b8d030aeca671586dfc61de7c2de0262512dd2"),
        ),
    ] {
        let block = BlockHeader::new_dummy(round.into(), &ConsensusParams::new_test_dummy());
        let hash = block.hash().to_bytes();
        assert_eq!(
            hash,
            hash_fixture,
            "{round}: {} -> {}",
            data_encoding::HEXLOWER.encode_display(&hash_fixture),
            data_encoding::HEXLOWER.encode_display(&hash),
        );
    }
}
