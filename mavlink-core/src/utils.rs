//! Utilities for processing MAVLink messages

/// Removes the trailing zeroes in the payload
///
/// # Note:
///
/// There must always be at least one remaining byte even if it is a
/// zero byte.
pub fn remove_trailing_zeroes(data: &[u8]) -> usize {
    let mut len = data.len();

    while len > 1 && data[len - 1] == 0 {
        len -= 1;
    }

    len
}

/// A trait very similar to [`Default`] but is only implemented for the equivalent Rust types to
/// `MavType`s.
///
/// This is only needed because rust doesn't currently implement `Default` for arrays
/// of all sizes. In particular this trait is only ever used when the "serde" feature is enabled.
/// For more information, check out [this issue](https://users.rust-lang.org/t/issue-for-derives-for-arrays-greater-than-size-32/59055/3).
pub trait RustDefault: Copy {
    fn rust_default() -> Self;
}

impl<T: RustDefault, const N: usize> RustDefault for [T; N] {
    #[inline(always)]
    fn rust_default() -> Self {
        let val: T = RustDefault::rust_default();
        [val; N]
    }
}

macro_rules! impl_rust_default {
    ($($t:ty => $val:expr),* $(,)?) => {
        $(impl RustDefault for $t {
            #[inline(always)]
            fn rust_default() -> Self { $val }
        })*
    };
}

impl_rust_default! {
    u8 => 0,
    i8 => 0,
    u16 => 0,
    i16 => 0,
    u32 => 0,
    i32 => 0,
    u64 => 0,
    i64 => 0,
    f32 => 0.0,
    f64 => 0.0,
    char => '\0',
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_remove_trailing_zeroes_empty_slice() {
        remove_trailing_zeroes(&[]);
    }
}

#[cfg(feature = "serde")]
pub mod nulstr {
    use serde::Deserialize;
    use serde::de::Deserializer;
    use serde::ser::Serializer;
    use std::str;

    pub fn serialize<S, const N: usize>(value: &[u8; N], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let nul_pos = value.iter().position(|&b| b == 0).unwrap_or(N);
        let s = str::from_utf8(&value[..nul_pos]).map_err(serde::ser::Error::custom)?;
        serializer.serialize_str(s)
    }

    pub fn deserialize<'de, D, const N: usize>(deserializer: D) -> Result<[u8; N], D::Error>
    where
        D: Deserializer<'de>,
    {
        let s: String = Deserialize::deserialize(deserializer)?;
        let mut buf = [0u8; N];
        let mut len = s.len().min(N);
        // Do not split a multi-byte character, so that the result serializes again.
        while !s.is_char_boundary(len) {
            len -= 1;
        }
        buf[..len].copy_from_slice(&s.as_bytes()[..len]);
        Ok(buf)
    }

    #[cfg(test)]
    mod tests {
        use serde::de::IntoDeserializer;
        use serde::de::value::{Error, StrDeserializer};

        #[test]
        fn deserialize_does_not_split_a_character() {
            // "é" is two bytes, and only the first one fits
            let deserializer: StrDeserializer<Error> = "abcdé".into_deserializer();
            let buf: [u8; 5] = super::deserialize(deserializer).unwrap();
            assert_eq!(&buf, b"abcd\0");
            assert!(core::str::from_utf8(&buf).is_ok());
        }
    }
}
