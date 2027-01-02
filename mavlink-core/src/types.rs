use core::ops::{Deref, DerefMut};

#[cfg(feature = "serde")]
use crate::utils::nulstr;
#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

#[cfg(feature = "arbitrary")]
use arbitrary::{Arbitrary, Unstructured};

/// Abstraction around a byte array that represents a string.
///
/// MAVLink encodes strings as C char arrays and the handling is field dependent.
/// This abstration allows to choose if one wants to handle the field as
/// a raw byte array or if one wants the convenience of a str that stops at the first null byte.
///
/// # Example
/// ```
/// use mavlink_core::types::CharArray;
///
/// let data = [0x48, 0x45, 0x4c, 0x4c, 0x4f, 0x00, 0x57, 0x4f, 0x52, 0x4c, 0x44, 0x00, 0x00, 0x00];
/// let ca = CharArray::new(data);
/// assert_eq!(ca.to_str().unwrap(), "HELLO");
/// // or using the from str method
/// let ca: CharArray<10> = "HELLO!".into();
/// assert_eq!(ca.to_str().unwrap(), "HELLO!");
///
/// ```
#[cfg_attr(feature = "serde", derive(Serialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct CharArray<const N: usize> {
    #[cfg_attr(
        feature = "serde",
        serde(serialize_with = "nulstr::serialize::<_, N>",)
    )]
    data: [u8; N],
}

impl<const N: usize> CharArray<N> {
    pub const fn new(data: [u8; N]) -> Self {
        Self { data }
    }

    /// Get the string representation of the char array.
    /// Returns the string stopping at the first null byte and if the string is not valid utf8
    /// the returned string will be empty.
    pub fn to_str(&self) -> Result<&str, core::str::Utf8Error> {
        let len = self.data.iter().position(|&b| b == 0).unwrap_or(N);
        core::str::from_utf8(&self.data[..len])
    }
}

impl<const N: usize> Deref for CharArray<N> {
    type Target = [u8; N];

    fn deref(&self) -> &Self::Target {
        &self.data
    }
}

impl<const N: usize> DerefMut for CharArray<N> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.data
    }
}

impl<'a, const N: usize> IntoIterator for &'a CharArray<N> {
    type Item = &'a u8;
    type IntoIter = core::slice::Iter<'a, u8>;

    fn into_iter(self) -> Self::IntoIter {
        self.data.iter()
    }
}

impl<const N: usize> From<[u8; N]> for CharArray<N> {
    fn from(data: [u8; N]) -> Self {
        Self::new(data)
    }
}

impl<const N: usize> From<CharArray<N>> for [u8; N] {
    fn from(value: CharArray<N>) -> Self {
        value.data
    }
}

impl<const N: usize> From<&str> for CharArray<N> {
    fn from(s: &str) -> Self {
        let mut data = [0u8; N];
        let mut len = s.len().min(N);
        // Do not split a multi-byte character, so that `to_str` can read it back.
        while !s.is_char_boundary(len) {
            len -= 1;
        }
        data[..len].copy_from_slice(&s.as_bytes()[..len]);
        Self::new(data)
    }
}

impl<const N: usize> crate::utils::RustDefault for CharArray<N> {
    #[inline(always)]
    fn rust_default() -> Self {
        Self::new([0u8; N])
    }
}

#[cfg(feature = "serde")]
impl<'de, const N: usize> Deserialize<'de> for CharArray<N> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let data: [u8; N] = nulstr::deserialize(deserializer)?;
        Ok(Self::new(data))
    }
}

#[cfg(feature = "arbitrary")]
impl<'a, const N: usize> Arbitrary<'a> for CharArray<N> {
    fn arbitrary(u: &mut Unstructured<'a>) -> arbitrary::Result<Self> {
        let mut data = [0u8; N];

        for b in &mut data {
            // Take a char from the printable ASCII range.
            *b = u.int_in_range(32..=126)?;
        }

        Ok(Self::new(data))
    }
}

#[cfg(test)]
mod tests {
    use super::CharArray;

    #[test]
    fn char_array_to_str_handles_no_nulls() {
        let data = *b"HELLOWORLD";
        let ca = CharArray::new(data);
        assert_eq!(ca.len(), 10);
        assert_eq!(ca.to_str().unwrap(), "HELLOWORLD");
    }

    #[test]
    fn char_array_to_str_trims_after_first_null() {
        let mut data = [0u8; 10];
        data[..3].copy_from_slice(b"abc");
        // data[3..] are zeros
        let ca = CharArray::new(data);
        assert_eq!(ca.len(), 10);
        assert_eq!(ca.to_str().unwrap(), "abc");
    }

    #[test]
    fn char_array_from_str_into_str() {
        let ca: CharArray<10> = "HELLOWORLD".into();
        assert_eq!(ca.len(), 10);
        assert_eq!(ca.to_str().unwrap(), "HELLOWORLD");

        let ca: CharArray<10> = "abc".into();
        assert_eq!(ca.len(), 10);
        assert_eq!(ca.to_str().unwrap(), "abc");
    }

    #[test]
    fn char_array_from_str_does_not_split_a_character() {
        // "é" is two bytes, and only the first one fits
        let ca: CharArray<5> = "abcdé".into();
        assert_eq!(ca.to_str().unwrap(), "abcd");
        assert_eq!(ca[4], 0);

        let ca: CharArray<6> = "abcdé".into();
        assert_eq!(ca.to_str().unwrap(), "abcdé");
    }

    #[test]
    fn char_array_to_str_reflects_writes_to_bytes() {
        let mut ca: CharArray<10> = "abc".into();
        ca[..6].copy_from_slice(b"abcdef");
        assert_eq!(ca.to_str().unwrap(), "abcdef");

        ca[2] = 0;
        assert_eq!(ca.to_str().unwrap(), "ab");
    }
}
