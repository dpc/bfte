// SPDX-License-Identifier: MIT

//! Compile exported macros without their dependencies or traits in caller
//! scope.

bfte_util_array_type::array_type_define! {
    /// Bytes exercising dependency-free macro invocation.
    #[derive(Clone, Copy)]
    pub struct Bytes[3];
}
bfte_util_array_type::array_type_impl_base64_str!(Bytes);
bfte_util_array_type::array_type_impl_serde!(Bytes);
bfte_util_array_type::array_type_impl_rand!(Bytes);

bfte_util_array_type::array_type_define! {
    /// Short bytes exercising URL-safe base64 padding.
    #[derive(Clone, Copy)]
    pub struct ShortBytes[2];
}
bfte_util_array_type::array_type_impl_base64_str!(ShortBytes);

bfte_util_array_type::array_type_fixed_size_define! {
    /// Number exercising deserialization without a trait import.
    #[derive(Clone, Copy)]
    pub struct Number(u64);
}
bfte_util_array_type::array_type_fixed_size_impl_serde!(Number);

#[test]
fn base64_and_byte_serde() {
    let bytes = Bytes::from_bytes([1, 2, 3]);
    assert_eq!(bytes.to_string(), "AQID");
    assert_eq!("AQID".parse::<Bytes>().unwrap().to_bytes(), [1, 2, 3]);
    assert!("AQI=".parse::<Bytes>().is_err());
    assert_eq!(ShortBytes::from_bytes([0xfb, 0xff]).to_string(), "-_8=");
    assert_eq!(
        "-_8=".parse::<ShortBytes>().unwrap().to_bytes(),
        [0xfb, 0xff]
    );
    assert!("-_8".parse::<ShortBytes>().is_err());

    let deserializer = bfte_util_array_type::serde::de::value::StrDeserializer::<
        bfte_util_array_type::serde::de::value::Error,
    >::new("AQID");
    let decoded: Bytes =
        bfte_util_array_type::serde::Deserialize::deserialize(deserializer).unwrap();
    assert_eq!(decoded.to_bytes(), [1, 2, 3]);
}

#[test]
fn fixed_numeric_serde() {
    let deserializer = bfte_util_array_type::serde::de::value::U64Deserializer::<
        bfte_util_array_type::serde::de::value::Error,
    >::new(42);
    let decoded: Number =
        bfte_util_array_type::serde::Deserialize::deserialize(deserializer).unwrap();
    assert_eq!(decoded.to_number(), 42);
}

#[test]
fn random_bytes() {
    use bfte_util_array_type::rand::rngs::StdRng;
    use bfte_util_array_type::rand::{RngExt as _, SeedableRng as _};
    let mut rng = StdRng::seed_from_u64(0);
    let bytes: Bytes = rng.random();
    assert_eq!(
        bytes.to_bytes(),
        StdRng::seed_from_u64(0).random::<[u8; 3]>()
    );
}
