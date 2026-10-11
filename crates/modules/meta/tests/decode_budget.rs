use bfte_consensus_core::bincode::{CONSENSUS_BINCODE_CONFIG, STANDARD_LIMIT_16M};
use bfte_module_meta::citem::MetaCitem;
use bincode::error::DecodeError;

#[test]
fn oversized_value_claims_exceed_decoder_budget() {
    assert_eq!(STANDARD_LIMIT_16M, 16 * 1024 * 1024);
    // Enum, key and slice length claim another 4 + 1 + 8 bytes.
    for bytes in [[0, 0, 252, 128, 0, 0, 0], [0, 0, 252, 1, 0, 0, 0]] {
        assert!(matches!(
            bincode::decode_from_slice::<MetaCitem, _>(&bytes, CONSENSUS_BINCODE_CONFIG),
            Err(DecodeError::LimitExceeded)
        ));
    }
}

#[test]
fn small_values_preserve_wire_encoding_and_truncation_errors() {
    let item = MetaCitem::ProposeValue {
        key: 7,
        value: b"abc".as_slice().into(),
    };
    let raw = item.encode_to_raw();
    assert_eq!(&**raw, &[0, 7, 3, b'a', b'b', b'c']);
    let (decoded, consumed) =
        bincode::decode_from_slice::<MetaCitem, _>(&raw, CONSENSUS_BINCODE_CONFIG).unwrap();
    assert_eq!(consumed, raw.len());
    assert!(matches!(decoded, MetaCitem::ProposeValue { key: 7, value } if &*value == b"abc"));
    assert!(matches!(
        bincode::decode_from_slice::<MetaCitem, _>(&raw[..raw.len() - 1], CONSENSUS_BINCODE_CONFIG),
        Err(DecodeError::UnexpectedEnd { .. })
    ));
}
