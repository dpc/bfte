use std::collections::BTreeMap;
use std::io::Write as _;
use std::{ops, result};

use bincode::{Decode, Encode};
use ed25519_dalek::ed25519::signature::SignerMut as _;
use snafu::{OptionExt as _, Snafu};

use crate::Signature;
use crate::bincode::CONSENSUS_BINCODE_CONFIG;
use crate::consensus_params::ConsensusParams;
use crate::peer::{PeerIdx, PeerPubkey, PeerSeckey};

#[derive(Debug, Snafu)]
pub struct InvalidSignatureError;

pub type InvalidSignatureResult<T> = Result<T, InvalidSignatureError>;

pub trait Hashable: bincode::Encode {
    fn hash(&self) -> blake3::Hash {
        let mut hasher = blake3::Hasher::new();

        bincode::encode_into_std_write(self, &mut hasher, CONSENSUS_BINCODE_CONFIG)
            .expect("Can't fail");

        hasher.finalize()
    }
}

/// A message that can be signed/verified by [`PeerPubkey`] identity
pub trait Signable: Hashable {
    /// Locally trusted domain: a federation ID for votes, unit for unscoped
    /// messages.
    type Context: Encode;

    /// Unique tag preventing two different type of messages with the same
    /// encoding from conflicting with each other
    const TAG: [u8; 4];

    /// Bind the type tag and encoded context to the message content hash.
    fn sign_hash(&self, context: Self::Context) -> blake3::Hash {
        let mut hasher = blake3::Hasher::new();

        hasher.write_all(b"bfte").expect("Can't fail");
        hasher.write_all(&Self::TAG).expect("Can't fail");
        bincode::encode_into_std_write(context, &mut hasher, CONSENSUS_BINCODE_CONFIG)
            .expect("Signing context must encode");
        hasher
            .write_all(self.hash().as_bytes())
            .expect("Can't fail");

        hasher.finalize()
    }

    /// Sign in the specified domain.
    fn sign_with(&self, context: Self::Context, seckey: PeerSeckey) -> Signature {
        let v = ed25519_dalek::SigningKey::from(seckey).sign(self.sign_hash(context).as_bytes());
        v.into()
    }

    /// Verify in the locally expected domain.
    fn verify_signature(
        &self,
        context: Self::Context,
        pubkey: PeerPubkey,
        sig: Signature,
    ) -> InvalidSignatureResult<()> {
        verify_hash_signature(self.sign_hash(context), pubkey, sig)
    }
}

fn verify_hash_signature(
    hash: blake3::Hash,
    pubkey: PeerPubkey,
    sig: Signature,
) -> InvalidSignatureResult<()> {
    ed25519_dalek::VerifyingKey::try_from(pubkey)
        .map_err(|_| InvalidSignatureError)?
        .verify_strict(hash.as_bytes(), &sig.into())
        .ok()
        .context(InvalidSignatureSnafu)?;
    Ok(())
}

#[derive(Decode, Encode, Clone, Copy, Debug)]
pub struct Signed<T> {
    pub inner: T,
    pub sig: Signature,
}

impl<T> Signed<T>
where
    T: Signable,
{
    pub fn new(inner: T, sig: Signature) -> Self {
        Self { inner, sig }
    }

    /// Sign a message in the specified domain.
    pub fn new_sign(context: T::Context, inner: T, seckey: PeerSeckey) -> Self {
        let sig = inner.sign_with(context, seckey);
        Self { inner, sig }
    }

    /// Verify against the local signing domain and indexed key.
    pub fn verify_sig_peer_idx(
        &self,
        context: T::Context,
        peer_idx: PeerIdx,
        peer_keys: &[PeerPubkey],
    ) -> result::Result<(), InvalidSignatureError> {
        self.verify_signature(
            context,
            *peer_keys
                .get(peer_idx.as_usize())
                .context(InvalidSignatureSnafu)?,
            self.sig,
        )
    }

    /// Verify against the local signing domain and peer key.
    pub fn verify_sig_peer_pubkey(
        &self,
        context: T::Context,
        peer_pubkey: PeerPubkey,
    ) -> result::Result<(), InvalidSignatureError> {
        self.verify_signature(context, peer_pubkey, self.sig)
    }
}

impl<T> ops::Deref for Signed<T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

#[derive(Decode, Encode, Clone, Debug)]
pub struct Notarized<T> {
    pub inner: T,
    pub sigs: BTreeMap<PeerIdx, Signature>,
}

impl<T> Notarized<T> {
    pub fn new(inner: T, sigs: impl IntoIterator<Item = (PeerIdx, Signature)>) -> Self {
        Self {
            inner,
            sigs: sigs.into_iter().collect(),
        }
    }
}
impl<T> ops::Deref for Notarized<T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

#[derive(Debug, Snafu, PartialEq, Eq)]
pub enum InvalidNotarizationError {
    NotEnoughSignatures,
    InvalidPeerSignature { peer_idx: PeerIdx },
}

impl<T> Notarized<T>
where
    T: Signable,
{
    /// Verify against the local signing domain and round committee.
    pub fn verify_sigs(
        &self,
        context: T::Context,
        consensus_params: &ConsensusParams,
    ) -> result::Result<(), InvalidNotarizationError> {
        if self.sigs.len() < consensus_params.num_peers().threshold() {
            NotEnoughSignaturesSnafu.fail()?;
        }

        let hash = self.sign_hash(context);

        for (&peer_idx, &sig) in &self.sigs {
            let key = consensus_params
                .peers
                .get(peer_idx.as_usize())
                .context(InvalidPeerSignatureSnafu { peer_idx })?;
            verify_hash_signature(hash, *key, sig)
                .ok()
                .context(InvalidPeerSignatureSnafu { peer_idx })?;
        }
        Ok(())
    }
}
