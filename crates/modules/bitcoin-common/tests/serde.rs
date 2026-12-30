use bfte_module_bitcoin_common::{BitcoinBlockHash, Secp256k1PublicKey};
use bitcoin::hashes::Hash as _;
use serde::Serialize;
use serde::de::DeserializeOwned;

fn check_bytes<T: Serialize + DeserializeOwned + Eq + std::fmt::Debug>(value: T, bytes: &[u8]) {
    let cbor = cbor4ii::serde::to_vec(vec![], &value).unwrap();
    assert_eq!(cbor4ii::serde::from_slice::<T>(&cbor).unwrap(), value);

    let json = serde_json::to_string(&value).unwrap();
    assert_eq!(json, serde_json::to_string(bytes).unwrap());
    assert_eq!(serde_json::from_str::<T>(&json).unwrap(), value);
    let string = serde_json::to_string(std::str::from_utf8(bytes).unwrap()).unwrap();
    assert!(serde_json::from_str::<T>(&string).is_err());
}

#[test]
fn block_hash_and_key_round_trip_as_cbor_bytes_and_json_arrays() {
    let hash = bitcoin::BlockHash::from_byte_array([42; 32]);
    check_bytes(BitcoinBlockHash::from(hash), &hash.to_byte_array());

    let mut bytes = [42; 33];
    bytes[0] = 2;
    let key = secp256k1::PublicKey::from_slice(&bytes).unwrap();
    check_bytes(Secp256k1PublicKey::from(key), &bytes);
}
