use bincode::{Decode, Encode};
use bitcoin::hashes::Hash as _;
use derive_more::{Deref, From, Into};
use serde::{Deserialize, Serialize};

/// Newtype wrapper over secp256k1::PublicKey that implements bincode traits
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Deref, From, Into)]
pub struct Secp256k1PublicKey(secp256k1::PublicKey);

/// Newtype wrapper over bitcoin::absolute::Height that implements bincode
/// traits
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Deref, From, Into)]
pub struct BitcoinHeight(u32);

impl BitcoinHeight {
    pub fn add_raw(self, rhs: u32) -> Self {
        Self(self.0.checked_add(rhs).expect("Overflow"))
    }
}

// Newtype wrapper over bitcoin::BlockHash that implements bincode traits
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Deref, From, Into)]
pub struct BitcoinBlockHash(bitcoin::BlockHash);

impl Encode for Secp256k1PublicKey {
    fn encode<E: bincode::enc::Encoder>(
        &self,
        encoder: &mut E,
    ) -> Result<(), bincode::error::EncodeError> {
        let bytes = self.0.serialize();
        bytes.encode(encoder)
    }
}

impl<Context> Decode<Context> for Secp256k1PublicKey {
    fn decode<D: bincode::de::Decoder>(
        decoder: &mut D,
    ) -> Result<Self, bincode::error::DecodeError> {
        let bytes: [u8; 33] = Decode::decode(decoder)?;
        let key = secp256k1::PublicKey::from_slice(&bytes)
            .map_err(|_| bincode::error::DecodeError::Other("Invalid secp256k1 public key"))?;
        Ok(Self(key))
    }
}

impl<'de, Context> bincode::BorrowDecode<'de, Context> for Secp256k1PublicKey {
    fn borrow_decode<D: bincode::de::BorrowDecoder<'de>>(
        decoder: &mut D,
    ) -> Result<Self, bincode::error::DecodeError> {
        let bytes: [u8; 33] = bincode::BorrowDecode::borrow_decode(decoder)?;
        let key = secp256k1::PublicKey::from_slice(&bytes)
            .map_err(|_| bincode::error::DecodeError::Other("Invalid secp256k1 public key"))?;
        Ok(Self(key))
    }
}

impl Encode for BitcoinHeight {
    fn encode<E: bincode::enc::Encoder>(
        &self,
        encoder: &mut E,
    ) -> Result<(), bincode::error::EncodeError> {
        self.0.encode(encoder)
    }
}

impl<Context> Decode<Context> for BitcoinHeight {
    fn decode<D: bincode::de::Decoder>(
        decoder: &mut D,
    ) -> Result<Self, bincode::error::DecodeError> {
        Ok(Self(Decode::decode(decoder)?))
    }
}

impl<'de, Context> bincode::BorrowDecode<'de, Context> for BitcoinHeight {
    fn borrow_decode<D: bincode::de::BorrowDecoder<'de>>(
        decoder: &mut D,
    ) -> Result<Self, bincode::error::DecodeError> {
        Ok(Self(bincode::BorrowDecode::borrow_decode(decoder)?))
    }
}

impl Encode for BitcoinBlockHash {
    fn encode<E: bincode::enc::Encoder>(
        &self,
        encoder: &mut E,
    ) -> Result<(), bincode::error::EncodeError> {
        self.0.to_byte_array().encode(encoder)
    }
}

impl<Context> Decode<Context> for BitcoinBlockHash {
    fn decode<D: bincode::de::Decoder>(
        decoder: &mut D,
    ) -> Result<Self, bincode::error::DecodeError> {
        let bytes: [u8; 32] = Decode::decode(decoder)?;
        let hash = bitcoin::BlockHash::from_slice(&bytes)
            .map_err(|_| bincode::error::DecodeError::Other("Invalid bitcoin block hash"))?;
        Ok(Self(hash))
    }
}

impl<'de, Context> bincode::BorrowDecode<'de, Context> for BitcoinBlockHash {
    fn borrow_decode<D: bincode::de::BorrowDecoder<'de>>(
        decoder: &mut D,
    ) -> Result<Self, bincode::error::DecodeError> {
        let bytes: [u8; 32] = bincode::BorrowDecode::borrow_decode(decoder)?;
        let hash = bitcoin::BlockHash::from_slice(&bytes)
            .map_err(|_| bincode::error::DecodeError::Other("Invalid bitcoin block hash"))?;
        Ok(Self(hash))
    }
}

// JSON arrays must remain sequences: byte visitors also accept JSON strings.
fn deserialize_bytes<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<u8>, D::Error> {
    if deserializer.is_human_readable() {
        Vec::deserialize(deserializer)
    } else {
        Ok(serde_bytes::ByteBuf::deserialize(deserializer)?.into_vec())
    }
}

impl Serialize for Secp256k1PublicKey {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let bytes = self.0.serialize();
        serializer.serialize_bytes(&bytes)
    }
}

impl<'de> Deserialize<'de> for Secp256k1PublicKey {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let bytes = deserialize_bytes(deserializer)?;
        let key = secp256k1::PublicKey::from_slice(&bytes).map_err(serde::de::Error::custom)?;
        Ok(Self(key))
    }
}

impl Serialize for BitcoinHeight {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        self.0.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for BitcoinHeight {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        Ok(Self(u32::deserialize(deserializer)?))
    }
}

impl Serialize for BitcoinBlockHash {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let bytes = self.0.to_byte_array();
        serializer.serialize_bytes(&bytes)
    }
}

impl<'de> Deserialize<'de> for BitcoinBlockHash {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let bytes = deserialize_bytes(deserializer)?;
        if bytes.len() != 32 {
            return Err(serde::de::Error::custom("Invalid block hash length"));
        }
        let mut array = [0u8; 32];
        array.copy_from_slice(&bytes);
        let hash = bitcoin::BlockHash::from_slice(&array).map_err(serde::de::Error::custom)?;
        Ok(Self(hash))
    }
}
