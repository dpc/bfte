use bincode::config;

/// Ordinary frames accepted by the pinned RPC transport, in bytes.
pub const RPC_MESSAGE_BYTES_LIMIT: usize = 1_000_000;
/// Bound decoder container claims as well as the separately bounded wire frame.
pub const RPC_DECODE_BYTES_LIMIT: usize = 2 * RPC_MESSAGE_BYTES_LIMIT;
/// Preserve the transport's encoding while correcting its excessive decode
/// limit.
pub const RPC_BINCODE_CONFIG: config::Configuration<
    config::BigEndian,
    config::Varint,
    config::Limit<RPC_DECODE_BYTES_LIMIT>,
> = config::standard()
    .with_big_endian()
    .with_variable_int_encoding()
    .with_limit::<RPC_DECODE_BYTES_LIMIT>();

/// Count encoded bytes without allocating a message buffer.
pub fn rpc_encoded_len<T: bincode::Encode>(message: &T) -> usize {
    bincode::encode_into_std_write(message, &mut std::io::sink(), RPC_BINCODE_CONFIG)
        .expect("Encoding in-memory messages into an infallible sink")
}

/// Decoder claim budget, not a wire-size or total-memory cap.
pub const STANDARD_LIMIT_16M: usize = 16 * 1024 * 1024;
pub const CONSENSUS_BINCODE_CONFIG: config::Configuration<
    config::BigEndian,
    config::Varint,
    config::Limit<STANDARD_LIMIT_16M>,
> = config::standard()
    .with_limit::<STANDARD_LIMIT_16M>()
    .with_big_endian()
    .with_variable_int_encoding();

/// Macro to generate types for handling signable/hashable payload types
/// representing an already encoded payload.
///
/// $payload is the main type, just the wrapper over `Arc<[u8]>`
/// with a corresponding $hash and $len types.
///
/// $slice, is a helper type that "encodes" the original
/// payload itself  - meaning it does not encode its length prefix, like
/// encoding Arc<[u8]> would normally do.
#[macro_export]
macro_rules! framed_payload_define {
    (
        $(#[$outer:meta])*
        $pv:vis struct $payload:tt;

        $hash:tt;
        $len:tt;

        $sv:vis struct $slice:tt;

    ) => {

        $(#[$outer])*
        #[derive(PartialEq, Eq, Clone, Encode, Decode, Debug)]
        $pv struct $payload(std::sync::Arc<[u8]>);

        impl $payload {
            #[allow(mismatched_lifetime_syntaxes)]
            pub fn as_inner_slice(&self) -> $slice {
                $slice(&self.0)
            }

            pub fn empty() -> Self {
                Self(Default::default())
            }

            pub fn hash(&self) -> $hash {
                 Hashable::hash(&self.as_inner_slice()).into()
            }

            pub fn len(&self) -> $len {
                $len::from(u32::try_from(self.0.len()).expect("Can't fail"))
            }
        }

        impl From<$payload> for Arc<[u8]> {
            fn from(value: $payload) -> Self {
                value.0.clone()
            }
        }

        impl From<Arc<[u8]>> for $payload {
            fn from(value: Arc<[u8]>) -> Self {
                Self(value)
            }
        }

        impl From<Vec<u8>> for $payload {
            fn from(value: Vec<u8>) -> Self {
                Self(value.into())
            }
        }

        $(#[$outer])*
        #[derive(PartialEq, Eq)]
        $sv struct $slice<'b>(&'b [u8]);

        impl<'b> ::bincode::Encode for $slice<'b> {
            fn encode<E: ::bincode::enc::Encoder>(
                &self,
                encoder: &mut E,
            ) -> Result<(), ::bincode::error::EncodeError> {
                ::bincode::enc::write::Writer::write(encoder.writer(), &self.0)?;

                Ok(())
            }
        }

        impl<'b> ::std::ops::Deref for $slice<'b> {
            type Target = [u8];

            fn deref(&self) -> &[u8] {
                &self.0
            }
        }


        impl<'r> $crate::signed::Hashable for $slice<'r> {
        }


    }
}
