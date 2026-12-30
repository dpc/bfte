use std::error::Error as _;

use bfte_consensus_core::bincode::STANDARD_LIMIT_16M;
use bfte_consensus_core::citem::CItemRaw;
use bfte_module_meta::citem::MetaCitem;
use bincode::error::DecodeError;

#[test]
fn oversized_value_claims_exceed_decoder_budget() {
    assert_eq!(STANDARD_LIMIT_16M, 16 * 1024 * 1024);
    // Enum, key and slice length claim another 4 + 1 + 8 bytes.
    for bytes in [[0, 0, 252, 128, 0, 0, 0], [0, 0, 252, 1, 0, 0, 0]] {
        let error = MetaCitem::decode_from_raw(&CItemRaw(bytes.as_slice().into())).unwrap_err();
        assert!(matches!(
            error
                .source()
                .and_then(|source| source.downcast_ref::<DecodeError>()),
            Some(DecodeError::LimitExceeded)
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
    let decoded = MetaCitem::decode_from_raw(&raw).unwrap();
    assert!(matches!(decoded, MetaCitem::ProposeValue { key: 7, value } if &*value == b"abc"));
    let truncated = CItemRaw(raw[..raw.len() - 1].into());
    let error = MetaCitem::decode_from_raw(&truncated).unwrap_err();
    assert!(matches!(
        error
            .source()
            .and_then(|source| source.downcast_ref::<DecodeError>()),
        Some(DecodeError::UnexpectedEnd { .. })
    ));
}
