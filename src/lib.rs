//! **B**yte-**O**rdered **V**ar**IN**ts: unsigned integers written on as few
//! bytes as possible, whose bytes sort like the numbers:
//! For all X and Y where X < Y, bovin(X) < bovin(Y) in lexicographic order.
//!
//! That's typically useful when you want to use small keys to store in a kv-store like [`fiole`](https://docs.rs/fiole).
//! Bovin's encoded numbers knows where they ends, so they never read more bytes than needed.
//!
//! ```
//! let small = bovin::encode(42_u64);
//! let big = bovin::encode(300_u64);
//! assert_eq!(*small, [42]);
//! assert_eq!(*big, [0x80, 0xAC]);
//! assert!(small < big);
//!
//! // Decoding says how many bytes the number took
//! let mut key = big.to_vec();
//! key.extend_from_slice(b"kefir");
//! let (n, len) = bovin::decode::<u64>(&key).unwrap();
//! assert_eq!((n, &key[len..]), (300, &b"kefir"[..]));
//! ```
//!
//! # The format
//!
//! A number written on `len` bytes starts with `len - 1` bits set to `1`, then
//! a `0`, then `7 × len` bits. Those bits don't hold the number directly
//! but its distance to the first number written on `len` bytes:
//!
//!
//! - `00000000` => 0
//! - `00000001` => 1
//! - `00000002` => 2
//! - `01111111` => 127
//! - `10000000 00000000` => 128
//! - `10000000 00000001` => 129
//! - `10111111 11111111` => 16 511
//! - `11000000 00000000 00000000` => 16 512
//! - etc
//!
//! Genrally speaking, that's the format:
//!
//! ```text
//! len  layout (x = payload bits, big-endian)   bits   numbers
//!  1   0xxxxxxx                                  7    0 ..= 127
//!  2   10xxxxxx xxxxxxxx                        14    128 ..= 16 511
//!  3   110xxxxx xxxxxxxx xxxxxxxx               21    16 512 ..= 2 113 663
//!  …
//!  8   11111110 xxxxxxxx ×7                     56
//!  9   11111111 0xxxxxxx xxxxxxxx ×7            63    the marker continues
//! 10   11111111 10xxxxxx xxxxxxxx ×8            70    on the next byte
//! 19   11111111 11111111 110xxxxx xxxxxxxx ×16 133
//! ```
//!
//! A `u16` takes at most 3 bytes, a `u32` 5, a `u64` 10 and a `u128` 19 so if
//! there is a real cost to using bovin if you don't need it.

#![no_std]
#![deny(missing_docs)]

use core::{
    fmt,
    ops::{Deref, Sub},
};

/// The most bytes a number takes, the length of a `u128::MAX`: 7 bits of
/// the number per byte.
pub const MAX_LEN: usize = 128_usize.div_ceil(7);

mod sealed {
    pub trait Sealed {}
}

/// The unsigned integers bovin writes: `u8`, `u16`, `u32`, `u64` and `u128`.
///
/// They all share the same encoding. A number written as a `u16` can be
/// read as a `u64`, and the other way around if it fits. The size you chose
/// here only represents what you're storing in your RAM to represent the number.
pub trait Unsigned: Copy + Ord + From<u8> + Sub<Output = Self> + sealed::Sealed + 'static {
    /// The most bytes a number of this type takes.
    const MAX_LEN: usize;

    /// `OFFSETS[len]` is the first number written on `len` bytes, for `len`
    /// in `1..=MAX_LEN`. They all fit: `MAX` is written on `MAX_LEN` bytes.
    #[doc(hidden)]
    const OFFSETS: &'static [Self];

    /// The number of bits of the number, without its leading zeros.
    #[doc(hidden)]
    fn bit_len(self) -> u32;

    #[doc(hidden)]
    fn checked_add(self, rhs: Self) -> Option<Self>;

    /// Writes the number big-endian at the end of `out`. When `out` is
    /// shorter than the type, the bytes it doesn't keep must be zeros.
    #[doc(hidden)]
    fn write_be(self, out: &mut [u8]);

    /// Reads the payload of `encoding`, a whole number of `encoding.len()`
    /// bytes, marker included. `None` when the payload doesn't fit in `Self`.
    #[doc(hidden)]
    fn read_payload(encoding: &[u8]) -> Option<Self>;
}

macro_rules! impl_unsigned {
    ($($native:ident),*) => {$(
        impl sealed::Sealed for $native {}

        impl Unsigned for $native {
            const MAX_LEN: usize = len_of($native::MAX as u128);

            const OFFSETS: &'static [Self] = &{
                // Computed at compile time from the u128 offsets
                let mut offsets = [0; len_of($native::MAX as u128) + 1];
                let mut len = 1;
                while len < offsets.len() {
                    offsets[len] = OFFSETS[len] as $native;
                    len += 1;
                }
                offsets
            };

            fn bit_len(self) -> u32 {
                $native::BITS - self.leading_zeros()
            }

            fn checked_add(self, rhs: Self) -> Option<Self> {
                $native::checked_add(self, rhs)
            }

            fn write_be(self, out: &mut [u8]) {
                let bytes = self.to_be_bytes();
                let kept = out.len().min(bytes.len());
                let start = out.len() - kept;
                out[start..].copy_from_slice(&bytes[bytes.len() - kept..]);
            }

            fn read_payload(encoding: &[u8]) -> Option<Self> {
                let len = encoding.len();
                let mut be = [0; size_of::<$native>()];
                // The first bytes that don't fit in the type must be zeros, once
                // their marker bits are cleared
                let extra = len.saturating_sub(be.len());
                let (high, low) = encoding.split_at(extra);
                if high.iter().enumerate().any(|(i, &byte)| unmarked(byte, i, len) != 0) {
                    return None;
                }
                let start = be.len() - low.len();
                for (i, (out, &byte)) in be[start..].iter_mut().zip(low).enumerate() {
                    *out = unmarked(byte, extra + i, len);
                }
                Some($native::from_be_bytes(be))
            }
        }
    )*};
}

impl_unsigned!(u8, u16, u32, u64, u128);

/// The bytes of a number, as [`encode`] writes them.
/// Dereferences to a `[u8]` of at most [`MAX_LEN`] bytes.
#[derive(Clone, Copy)]
pub struct Encoded {
    buf: [u8; MAX_LEN],
    len: u8,
}

impl Encoded {
    /// The bytes of the number.
    pub fn as_bytes(&self) -> &[u8] {
        &self.buf[..self.len as usize]
    }
}

impl Deref for Encoded {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.as_bytes()
    }
}

impl AsRef<[u8]> for Encoded {
    fn as_ref(&self) -> &[u8] {
        self.as_bytes()
    }
}

impl PartialEq for Encoded {
    fn eq(&self, other: &Self) -> bool {
        self.as_bytes() == other.as_bytes()
    }
}

impl Eq for Encoded {}

impl PartialOrd for Encoded {
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Like the bytes, so like the numbers.
impl Ord for Encoded {
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        self.as_bytes().cmp(other.as_bytes())
    }
}

impl fmt::Debug for Encoded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_bytes().fmt(f)
    }
}

/// The number of bytes `n` takes.
///
/// ```
/// assert_eq!(bovin::encoded_len(127_u32), 1);
/// assert_eq!(bovin::encoded_len(128_u32), 2);
/// assert_eq!(bovin::encoded_len(16_511_u32), 2);
/// assert_eq!(bovin::encoded_len(16_512_u32), 3);
/// assert_eq!(bovin::encoded_len(u64::MAX), 10);
/// ```
pub fn encoded_len<T: Unsigned>(n: T) -> usize {
    // Initial guess doesn't account for the `7` bits we retrieve every bytes.
    let guess = (n.bit_len() as usize).div_ceil(7).max(1);
    if n < T::OFFSETS[guess] {
        guess - 1
    } else {
        guess
    }
}

/// `OFFSETS[len]` is the first number written on `len` bytes, for `len` in
/// `1..=MAX_LEN`: the count of numbers on all the shorter lengths.
const OFFSETS: [u128; MAX_LEN + 1] = {
    let mut offsets = [0; MAX_LEN + 1];
    let mut len = 2;
    while len <= MAX_LEN {
        offsets[len] = offsets[len - 1] + (1 << (7 * (len - 1)));
        len += 1;
    }
    offsets
};

const fn len_of(n: u128) -> usize {
    let mut len = 1;
    while len < MAX_LEN && n >= OFFSETS[len + 1] {
        len += 1;
    }
    len
}

/// Writes `n` on as few bytes as possible.
///
/// ```
/// assert_eq!(*bovin::encode(42_u8), [42]);
/// assert_eq!(*bovin::encode(128_u16), [0x80, 0x00]);
/// assert_eq!(*bovin::encode(300_u16), [0x80, 0xAC]);
/// ```
pub fn encode<T: Unsigned>(n: T) -> Encoded {
    // First we compute the number of bytes required to encode this number
    let len = encoded_len(n);
    // Then we compute the actual number we need to store
    let to_write = n - T::OFFSETS[len];

    let mut buf = [0; MAX_LEN];
    // The number we writes fits in the `7 * len` low bits
    to_write.write_be(&mut buf[..len]);
    // The first len bits are free for the marker
    for marker in 0..len - 1 {
        buf[marker / 8] |= 0x80 >> (marker % 8);
    }
    Encoded {
        buf,
        len: len as u8,
    }
}

/// Reads the number at the start of `bytes`, and returns it with the
/// number of bytes it took. What follows it is left untouched.
///
/// ```
/// let bytes = &[0x80, 0xAC, 0xFF];
/// let (number, read) = bovin::decode::<u64>(bytes).unwrap();
/// let rem = &bytes[read..];
///
/// assert_eq!(number, 300);
/// assert_eq!(read, 2);
/// assert_eq!(rem, &[0xFF]);
///
/// use bovin::DecodeError;
/// // 300 doesn't fit in a u8
/// assert_eq!(bovin::decode::<u8>(&[0x80, 0xAC]), Err(DecodeError::Overflow));
/// ```
pub fn decode<T: Unsigned>(bytes: &[u8]) -> Result<(T, usize), DecodeError> {
    let max_len = T::MAX_LEN;
    // Fast path if it fits on a single byte
    if let Some(&first) = bytes.first()
        && first < 0b1000_0000
    {
        return Ok((T::from(first), 1));
    }

    // We must retrieve the number of leading 1-bit first
    let mut extra = 0;
    for byte in bytes {
        extra += byte.leading_ones() as usize;
        if *byte != 0xFF || extra >= max_len {
            break;
        }
    }
    // Then we can decode the number
    let len = extra + 1;
    if len > max_len {
        return Err(DecodeError::Overflow);
    }
    if bytes.len() < len {
        return Err(DecodeError::MissingBytes {
            expected: len,
            remaining: bytes.len(),
        });
    }

    let n = T::read_payload(&bytes[..len])
        // And add it its offset back
        .and_then(|payload| payload.checked_add(T::OFFSETS[len]))
        .ok_or(DecodeError::Overflow)?;
    Ok((n, len))
}

/// The byte at index `i` of a number written on `len` bytes, without its
/// marker bits.
fn unmarked(byte: u8, i: usize, len: usize) -> u8 {
    let marker_bits = len.saturating_sub(8 * i).min(8) as u32;
    byte & 0xFF_u8.checked_shr(marker_bits).unwrap_or(0)
}

/// Why a number couldn't be decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    /// The encoding announces `expected` bytes, only `remaining` are left.
    MissingBytes {
        /// The length of the number, as its marker says.
        expected: usize,
        /// The bytes there were to read.
        remaining: usize,
    },
    /// The number doesn't fit in the type it's decoded to.
    Overflow,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecodeError::MissingBytes {
                expected,
                remaining,
            } => write!(
                f,
                "the varint is {expected} bytes long but only {remaining} bytes are left"
            ),
            DecodeError::Overflow => f.write_str("the varint doesn't fit in its type"),
        }
    }
}

impl core::error::Error for DecodeError {}

#[cfg(test)]
mod test {
    extern crate std;

    use std::{format, string::String, vec::Vec};

    use arbtest::arbitrary::{Arbitrary, Unstructured};

    use super::{MAX_LEN, OFFSETS, Unsigned, decode, encode};

    fn encoded<T: Unsigned>(n: T) -> Vec<u8> {
        encode(n).to_vec()
    }

    /// The bytes, in base 2, separated by spaces.
    fn bin(bytes: &[u8]) -> String {
        let bytes: Vec<_> = bytes.iter().map(|b| format!("{b:08b}")).collect();
        bytes.join(" ")
    }

    /// One line per number: the number, then its encoding in base 2.
    fn encodings(numbers: impl IntoIterator<Item = u128>) -> String {
        let lines: Vec<_> = numbers
            .into_iter()
            .map(|n| format!("{n:>39}  {}", bin(&encode(n))))
            .collect();
        lines.join("\n")
    }

    /// The input in base 2, then what decoding it as a `T` gives.
    fn decoded<T: Unsigned + core::fmt::Debug>(input: &[u8]) -> String {
        let ty = core::any::type_name::<T>();
        format!("{ty:>4}  {}  →  {:?}", bin(input), decode::<T>(input))
    }

    #[test]
    fn exact_encoding() {
        insta::assert_snapshot!(encodings([
            0,
            127,
            128,
            300,
            16383,
            16511,
            16512,
            2_113_663,
            u64::MAX as u128,
            u128::MAX,
        ]), @"
                                              0  00000000
                                            127  01111111
                                            128  10000000 00000000
                                            300  10000000 10101100
                                          16383  10111111 01111111
                                          16511  10111111 11111111
                                          16512  11000000 00000000 00000000
                                        2113663  11011111 11111111 11111111
                           18446744073709551615  11111111 10000000 01111110 11111101 11111011 11110111 11101111 11011111 10111111 01111111
        340282366920938463463374607431768211455  11111111 11111111 11000000 10111111 01111110 11111101 11111011 11110111 11101111 11011111 10111111 01111110 11111101 11111011 11110111 11101111 11011111 10111111 01111111
        ");
    }

    #[test]
    fn first_and_last_number_of_each_length() {
        let numbers = (1..=MAX_LEN).flat_map(|len| {
            let last = OFFSETS.get(len + 1).map_or(u128::MAX, |next| next - 1);
            [OFFSETS[len], last]
        });
        insta::assert_snapshot!(encodings(numbers), @"
                                              0  00000000
                                            127  01111111
                                            128  10000000 00000000
                                          16511  10111111 11111111
                                          16512  11000000 00000000 00000000
                                        2113663  11011111 11111111 11111111
                                        2113664  11100000 00000000 00000000 00000000
                                      270549119  11101111 11111111 11111111 11111111
                                      270549120  11110000 00000000 00000000 00000000 00000000
                                    34630287487  11110111 11111111 11111111 11111111 11111111
                                    34630287488  11111000 00000000 00000000 00000000 00000000 00000000
                                  4432676798591  11111011 11111111 11111111 11111111 11111111 11111111
                                  4432676798592  11111100 00000000 00000000 00000000 00000000 00000000 00000000
                                567382630219903  11111101 11111111 11111111 11111111 11111111 11111111 11111111
                                567382630219904  11111110 00000000 00000000 00000000 00000000 00000000 00000000 00000000
                              72624976668147839  11111110 11111111 11111111 11111111 11111111 11111111 11111111 11111111
                              72624976668147840  11111111 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000
                            9295997013522923647  11111111 01111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111
                            9295997013522923648  11111111 10000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000
                         1189887617730934227071  11111111 10111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111
                         1189887617730934227072  11111111 11000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000
                       152305615069559581065343  11111111 11011111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111
                       152305615069559581065344  11111111 11100000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000
                     19495118728903626376364159  11111111 11101111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111
                     19495118728903626376364160  11111111 11110000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000
                   2495375197299664176174612607  11111111 11110111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111
                   2495375197299664176174612608  11111111 11111000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000
                 319408025254357014550350413951  11111111 11111011 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111
                 319408025254357014550350413952  11111111 11111100 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000
               40884227232557697862444852985983  11111111 11111101 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111
               40884227232557697862444852985984  11111111 11111110 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000
             5233181085767385326392941182206079  11111111 11111110 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111
             5233181085767385326392941182206080  11111111 11111111 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000
           669847178978225321778296471322378367  11111111 11111111 01111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111
           669847178978225321778296471322378368  11111111 11111111 10000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000
         85740438909212841187621948329264431231  11111111 11111111 10111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111
         85740438909212841187621948329264431232  11111111 11111111 11000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000
        340282366920938463463374607431768211455  11111111 11111111 11000000 10111111 01111110 11111101 11111011 11110111 11101111 11011111 10111111 01111110 11111101 11111011 11110111 11101111 11011111 10111111 01111111
        ");
    }

    #[test]
    fn there_are_no_holes() {
        // Every number up to the 4-byte ones: within a length, each encoding is the
        // previous one plus one; a new length starts on its marker followed by zeros.
        let as_int = |bytes: &[u8]| bytes.iter().fold(0_u64, |n, &b| (n << 8) | b as u64);
        let mut prev = encoded(0_u64);
        // counts[len]: the numbers written on len bytes, 0 is on 1 byte
        let mut counts = [0_u64, 1, 0, 0];
        for n in 1..OFFSETS[4] as u64 {
            let bytes = encoded(n);
            if bytes.len() == prev.len() {
                assert_eq!(as_int(&bytes), as_int(&prev) + 1, "{n}");
            } else {
                assert_eq!(bytes.len(), prev.len() + 1, "{n}");
                assert!(bytes[1..].iter().all(|&b| b == 0), "{n}");
                assert_eq!(bytes[0].leading_ones() as usize, bytes.len() - 1, "{n}");
                assert_eq!(bytes[0].count_ones() as usize, bytes.len() - 1, "{n}");
            }
            counts[bytes.len()] += 1;
            assert_eq!(decode::<u64>(&bytes), Ok((n, bytes.len())));
            prev = bytes;
        }
        // Each length uses all its 2^(7 × len) payloads
        assert_eq!(counts, [0, 1 << 7, 1 << 14, 1 << 21]);
    }

    #[test]
    fn max_lengths() {
        assert_eq!(encoded(u8::MAX).len(), u8::MAX_LEN);
        assert_eq!(encoded(u16::MAX).len(), u16::MAX_LEN);
        assert_eq!(encoded(u32::MAX).len(), u32::MAX_LEN);
        assert_eq!(encoded(u64::MAX).len(), u64::MAX_LEN);
        assert_eq!(encoded(u128::MAX).len(), u128::MAX_LEN);
        assert_eq!(
            [u8::MAX_LEN, u16::MAX_LEN, u32::MAX_LEN, u64::MAX_LEN],
            [2, 3, 5, 10]
        );
        assert_eq!(u128::MAX_LEN, super::MAX_LEN);
        assert_eq!(super::MAX_LEN, 19);
    }

    /// Round trip, ordering and self-delimitation of `T` on arbitrary numbers.
    fn check<T>(u: &mut Unstructured) -> arbtest::arbitrary::Result<()>
    where
        T: Unsigned + Ord + core::fmt::Debug + for<'a> Arbitrary<'a>,
    {
        let n: T = u.arbitrary()?;
        let m: T = u.arbitrary()?;
        let (bytes, other) = (encoded(n), encoded(m));
        assert_eq!(bytes.len(), super::encoded_len(n));

        // Round trip, followed by anything
        let mut followed = bytes.clone();
        followed.extend_from_slice(u.arbitrary::<&[u8]>()?);
        assert_eq!(decode::<T>(&followed), Ok((n, bytes.len())));

        // Ordering
        assert_eq!(n.cmp(&m), bytes.cmp(&other), "{n:?} vs {m:?}");
        Ok(())
    }

    #[test]
    fn properties() {
        arbtest::arbtest(check::<u8>);
        arbtest::arbtest(check::<u16>);
        arbtest::arbtest(check::<u32>);
        arbtest::arbtest(check::<u64>);
        arbtest::arbtest(check::<u128>);
    }

    #[test]
    fn small_numbers_are_property_tested_too() {
        // Arbitrary integers are mostly big, make sure every length is covered
        arbtest::arbtest(|u| {
            let n = u.arbitrary::<u128>()? >> u.int_in_range(0..=127)?;
            let bytes = encoded(n);
            assert_eq!(decode::<u128>(&bytes), Ok((n, bytes.len())));

            let m = u.arbitrary::<u128>()? >> u.int_in_range(0..=127)?;
            let other = encoded(m);
            assert_eq!(
                n.cmp(&m),
                bytes.cmp(&other),
                "{n} vs {m}: {bytes:?} vs {other:?}"
            );
            Ok(())
        });
    }

    #[test]
    fn every_boundary_round_trips() {
        for &offset in &OFFSETS[1..] {
            for n in [offset.saturating_sub(1), offset] {
                let bytes = encoded(n);
                assert_eq!(decode::<u128>(&bytes), Ok((n, bytes.len())), "{n}");
            }
        }
        for bits in 0..=128 {
            for n in [
                1u128.checked_shl(bits).map_or(u128::MAX, |n| n - 1),
                1u128.checked_shl(bits).unwrap_or(0),
            ] {
                let bytes = encoded(n);
                assert_eq!(
                    decode::<u128>(&bytes),
                    Ok((n, bytes.len())),
                    "{n}: {bytes:?}"
                );
            }
        }
    }

    fn offsets_and_lengths<T>()
    where
        T: Unsigned + core::fmt::Debug + Into<u128> + TryFrom<u128>,
    {
        let from = |n: u128| T::try_from(n).ok().unwrap();
        assert_eq!(T::OFFSETS.len(), T::MAX_LEN + 1);
        for (len, &offset) in T::OFFSETS.iter().enumerate().skip(1) {
            assert_eq!(offset.into(), OFFSETS[len], "{offset:?}");
            assert_eq!(super::encoded_len(offset), len, "{offset:?}");
            if len > 1 {
                let before = from(OFFSETS[len] - 1);
                assert_eq!(super::encoded_len(before), len - 1, "{before:?}");
            }
        }
        let max = from(u128::MAX >> (128 - 8 * size_of::<T>()));
        assert_eq!(super::encoded_len(max), T::MAX_LEN);
    }

    #[test]
    fn every_type_has_its_offsets() {
        offsets_and_lengths::<u8>();
        offsets_and_lengths::<u16>();
        offsets_and_lengths::<u32>();
        offsets_and_lengths::<u64>();
        offsets_and_lengths::<u128>();
    }

    #[test]
    fn a_number_can_be_read_as_any_type_it_fits_in() {
        let bytes = encoded(300_u16);
        let lines = [
            decoded::<u8>(&bytes),
            decoded::<u16>(&bytes),
            decoded::<u32>(&bytes),
            decoded::<u128>(&bytes),
        ];
        insta::assert_snapshot!(lines.join("\n"), @"
          u8  10000000 10101100  →  Err(Overflow)
         u16  10000000 10101100  →  Ok((300, 2))
         u32  10000000 10101100  →  Ok((300, 2))
        u128  10000000 10101100  →  Ok((300, 2))
        ");
    }

    #[test]
    fn refuses_numbers_that_dont_fit() {
        let after_u64_max = [
            0b11111111, 0b10000000, 0b01111110, 0b11111101, 0b11111011, 0b11110111, 0b11101111,
            0b11011111, 0b10111111, 0b10000000,
        ];
        let lines = [
            "65 536 takes 3 bytes, like u16::MAX, but doesn't fit in a u16".into(),
            decoded::<u16>(&encoded(65536_u32)),
            "More bytes than a u16 ever takes".into(),
            decoded::<u16>(&encoded(u32::MAX)),
            "Payloads longer than the type, whose extra bytes aren't zeros".into(),
            decoded::<u8>(&[0b10111111, 0b11111111]),
            decoded::<u16>(&[0b11011111, 0b11111111, 0b11111111]),
            decoded::<u64>(&[
                0b11111111, 0b10111111, 0b11111111, 0b11111111, 0b11111111, 0b11111111, 0b11111111,
                0b11111111, 0b11111111, 0b11111111,
            ]),
            "The payloads right after u64::MAX and u128::MAX".into(),
            decoded::<u64>(&after_u64_max),
            decoded::<u128>(&after_u64_max),
            decoded::<u128>(&[
                0b11111111, 0b11111111, 0b11000000, 0b10111111, 0b01111110, 0b11111101, 0b11111011,
                0b11110111, 0b11101111, 0b11011111, 0b10111111, 0b01111110, 0b11111101, 0b11111011,
                0b11110111, 0b11101111, 0b11011111, 0b10111111, 0b10000000,
            ]),
            "The biggest 19-byte payload".into(),
            decoded::<u128>(&[
                0b11111111, 0b11111111, 0b11011111, 0b11111111, 0b11111111, 0b11111111, 0b11111111,
                0b11111111, 0b11111111, 0b11111111, 0b11111111, 0b11111111, 0b11111111, 0b11111111,
                0b11111111, 0b11111111, 0b11111111, 0b11111111, 0b11111111,
            ]),
            "A marker announcing more bytes than a u128 ever takes".into(),
            decoded::<u128>(&[0xFF; 20]),
        ];
        insta::assert_snapshot!(lines.join("\n"), @"
        65 536 takes 3 bytes, like u16::MAX, but doesn't fit in a u16
         u16  11000000 10111111 10000000  →  Err(Overflow)
        More bytes than a u16 ever takes
         u16  11110000 11101111 11011111 10111111 01111111  →  Err(Overflow)
        Payloads longer than the type, whose extra bytes aren't zeros
          u8  10111111 11111111  →  Err(Overflow)
         u16  11011111 11111111 11111111  →  Err(Overflow)
         u64  11111111 10111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111  →  Err(Overflow)
        The payloads right after u64::MAX and u128::MAX
         u64  11111111 10000000 01111110 11111101 11111011 11110111 11101111 11011111 10111111 10000000  →  Err(Overflow)
        u128  11111111 10000000 01111110 11111101 11111011 11110111 11101111 11011111 10111111 10000000  →  Ok((18446744073709551616, 10))
        u128  11111111 11111111 11000000 10111111 01111110 11111101 11111011 11110111 11101111 11011111 10111111 01111110 11111101 11111011 11110111 11101111 11011111 10111111 10000000  →  Err(Overflow)
        The biggest 19-byte payload
        u128  11111111 11111111 11011111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111  →  Err(Overflow)
        A marker announcing more bytes than a u128 ever takes
        u128  11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111  →  Err(Overflow)
        ");
    }

    #[test]
    fn truncated() {
        let lines = [
            decoded::<u64>(&[0b11000000, 0b01000000]),
            decoded::<u64>(&[]),
        ];
        insta::assert_snapshot!(lines.join("\n"), @"
        u64  11000000 01000000  →  Err(MissingBytes { expected: 3, remaining: 2 })
        u64    →  Err(MissingBytes { expected: 1, remaining: 0 })
        ");
    }
}
