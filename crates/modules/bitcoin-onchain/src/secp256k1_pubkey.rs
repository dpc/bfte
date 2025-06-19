use bincode::{Decode, Encode};

/// Newtype wrapper over secp256k1::PublicKey that implements bincode traits
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Secp256k1PublicKey(secp256k1::PublicKey);

impl From<secp256k1::PublicKey> for Secp256k1PublicKey {
    fn from(key: secp256k1::PublicKey) -> Self {
        Self(key)
    }
}

impl From<Secp256k1PublicKey> for secp256k1::PublicKey {
    fn from(key: Secp256k1PublicKey) -> Self {
        key.0
    }
}

impl std::ops::Deref for Secp256k1PublicKey {
    type Target = secp256k1::PublicKey;
    
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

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