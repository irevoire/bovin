#![doc = include_str!("../README.md")]
#![no_std]
#![deny(missing_docs)]

#[cfg(feature = "alloc")]
extern crate alloc;

use core::{fmt, ops::Sub};

/// The most bytes a number takes, the length of a `u128::MAX`: 7 bits of
/// the number per byte.
pub const MAX_LEN: usize = 128_usize.div_ceil(7);

mod sealed {
    pub trait Sealed {}
}

/// The unsigned integers bovin writes: `u8`, `u16`, `u32`, `u64`, `u128`
/// and `usize`.
///
/// They all share the same encoding. A number written as a `u16` can be
/// read as a `u64`, and the other way around if it fits. The size you chose
/// here only represents what you're storing in your RAM to represent the number.
///
/// The length of a `usize` depends on the platform: a number written by a
/// 64-bit machine may not fit in the `usize` of a 32-bit one. When encoding
/// stuff for the network or to be stored in a database it's recommanded to avoid
/// using `usize`.
///
/// This trait is sealed which means it can't be implemented outside of bovin. Only
/// [`MAX_LEN`](Unsigned::MAX_LEN) is part of its public API.
/// Its hidden items and its supertraits are implementation details that may change in
/// any release, patches releases included.
pub trait Unsigned: Copy + Ord + From<u8> + Sub<Output = Self> + sealed::Sealed + 'static {
    /// The most bytes a number of this type takes.
    const MAX_LEN: usize;

    /// `OFFSETS[len]` is the first number written on `len` bytes, for `len`
    /// in `1..=MAX_LEN`. They all fit: `MAX` is written on `MAX_LEN` bytes.
    #[doc(hidden)]
    const OFFSETS: &'static [Self];

    /// The number of bits of the number, without its leading zeros.
    #[doc(hidden)]
    fn bit_width(self) -> u32;

    #[doc(hidden)]
    fn checked_add(self, rhs: Self) -> Option<Self>;

    /// The number, in a u128. All the types fit.
    #[doc(hidden)]
    fn to_u128(self) -> u128;

    /// `None` when `n` doesn't fit in `Self`.
    #[doc(hidden)]
    fn from_u64(n: u64) -> Option<Self>;

    /// `None` when `n` doesn't fit in `Self`.
    #[doc(hidden)]
    fn from_u128(n: u128) -> Option<Self>;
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

            fn bit_width(self) -> u32 {
                $native::bit_width(self)
            }

            fn checked_add(self, rhs: Self) -> Option<Self> {
                $native::checked_add(self, rhs)
            }

            fn to_u128(self) -> u128 {
                self as u128
            }

            fn from_u64(n: u64) -> Option<Self> {
                n.try_into().ok()
            }

            fn from_u128(n: u128) -> Option<Self> {
                n.try_into().ok()
            }
        }
    )*};
}

impl_unsigned!(u8, u16, u32, u64, u128, usize);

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
    let guess = (n.bit_width() as usize).div_ceil(7).max(1);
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

/// Writes `n` on as few bytes as possible, in a new `Vec`.
///
/// ```
/// assert_eq!(bovin::encode_to_vec(42_u8), [42]);
/// assert_eq!(bovin::encode_to_vec(300_u16), [0x80, 0xAC]);
/// ```
#[cfg(feature = "alloc")]
pub fn encode_to_vec<T: Unsigned>(n: T) -> alloc::vec::Vec<u8> {
    let mut buf = alloc::vec![0; encoded_len(n)];
    // The buffer is exactly as long as the encoding
    let len = encode_into(n, &mut buf).unwrap_or_else(|_| unreachable!());
    debug_assert_eq!(len, buf.len());
    buf
}

/// Writes `n` on as few bytes as possible at the start of `out`, and
/// returns the number of bytes written. The rest of `out` is left untouched.
///
/// A buffer of [`MAX_LEN`] bytes, or [`encoded_len(n)`](encoded_len), is
/// always big enough.
///
/// ```
/// let mut buf = [0; bovin::MAX_LEN];
///
/// let len = bovin::encode_into(42_u8, &mut buf).unwrap();
/// assert_eq!(buf[..len], [42]);
/// let len = bovin::encode_into(300_u16, &mut buf).unwrap();
/// assert_eq!(buf[..len], [0x80, 0xAC]);
/// ```
///
/// # Errors
///
/// [`BufferTooSmall`] when `out` is smaller than the encoding of `n`.
/// Nothing is written in this case.
///
/// ```
/// use bovin::BufferTooSmall;
///
/// let mut buf = [0; 1];
/// assert_eq!(
///     bovin::encode_into(300_u16, &mut buf),
///     Err(BufferTooSmall { needed: 2, available: 1 }),
/// );
/// assert_eq!(buf, [0]);
/// ```
#[inline]
pub fn encode_into<T: Unsigned>(n: T, out: &mut [u8]) -> Result<usize, BufferTooSmall> {
    // Fast path if it fits on a single byte: it's written as itself
    if n.bit_width() <= 7 {
        let Some(first) = out.first_mut() else {
            return Err(BufferTooSmall {
                needed: 1,
                available: 0,
            });
        };
        *first = n.to_u128() as u8;
        return Ok(1);
    }

    // First we compute the number of bytes required to encode this number
    let len = encoded_len(n);
    let Some(out) = out.get_mut(..len) else {
        return Err(BufferTooSmall {
            needed: len,
            available: out.len(),
        });
    };
    // Then we compute the actual number we need to store
    let payload = (n - T::OFFSETS[len]).to_u128();

    if len <= 8 {
        // The whole number fits in a u64
        let marker = ((1 << (len - 1)) - 1) << (7 * len + 1);
        let word = payload as u64 | marker;
        out.copy_from_slice(&word.to_be_bytes()[8 - len..]);
    } else if len <= 16 {
        // The whole number fits in a u128
        let marker = ((1 << (len - 1)) - 1) << (7 * len + 1);
        let word = payload | marker;
        out.copy_from_slice(&word.to_be_bytes()[16 - len..]);
    } else {
        // Only the last 16 bytes fit in a u128. The ones before are only the
        // marker: the payload is never above u128::MAX
        let (high, low) = out.split_at_mut(len - 16);
        let (high_marker, low_marker) = LONG_MARKERS[len - 17];
        high.copy_from_slice(&high_marker[..len - 16]);
        low.copy_from_slice(&(payload | low_marker).to_be_bytes());
    }
    Ok(len)
}

/// Appends `n` at the end of `out`, on as few bytes as possible, and
/// returns the number of bytes written.
///
/// ```
/// let mut key = b"user".to_vec();
/// assert_eq!(bovin::encode_extend_vec(42_u64, &mut key), 1);
/// assert_eq!(bovin::encode_extend_vec(300_u64, &mut key), 2);
/// assert_eq!(key, [b'u', b's', b'e', b'r', 42, 0x80, 0xAC]);
/// ```
#[cfg(feature = "alloc")]
#[inline]
pub fn encode_extend_vec<T: Unsigned>(n: T, out: &mut alloc::vec::Vec<u8>) -> usize {
    // Fast path if it fits on a single byte: it's written as itself
    if n.bit_width() <= 7 {
        out.push(n.to_u128() as u8);
        return 1;
    }

    // Same as `encode_into`, but the bytes are appended straight from the word
    let len = encoded_len(n);
    let payload = (n - T::OFFSETS[len]).to_u128();

    if len <= 8 {
        let marker = ((1 << (len - 1)) - 1) << (7 * len + 1);
        let word = payload as u64 | marker;
        out.extend_from_slice(&word.to_be_bytes()[8 - len..]);
    } else if len <= 16 {
        let marker = ((1 << (len - 1)) - 1) << (7 * len + 1);
        let word = payload | marker;
        out.extend_from_slice(&word.to_be_bytes()[16 - len..]);
    } else {
        let (high_marker, low_marker) = LONG_MARKERS[len - 17];
        out.extend_from_slice(&high_marker[..len - 16]);
        out.extend_from_slice(&(payload | low_marker).to_be_bytes());
    }
    len
}

/// The marker of the numbers written on 17, 18 and 19 bytes: their first
/// `len - 16` bytes, and its end in their last 16 bytes.
const LONG_MARKERS: [([u8; 3], u128); 3] = [
    // 16 ones then a zero: the second byte is all ones
    ([0xFF, 0, 0], 0xFF << 120),
    // 17 ones then a zero: the third byte starts with a one
    ([0xFF, 0xFF, 0], 1 << 127),
    // 18 ones then a zero: all in the first 3 bytes
    ([0xFF, 0xFF, 0b1100_0000], 0),
];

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
#[inline]
pub fn decode<T: Unsigned>(bytes: &[u8]) -> Result<(T, usize), DecodeError> {
    let Some(&first) = bytes.first() else {
        return Err(DecodeError::IncompleteMarker);
    };
    // Fast path if it fits on a single byte
    if first < 0b1000_0000 {
        return Ok((T::from(first), 1));
    }

    // If the marker is less than 8 bytes, the number will fits on a u64,
    // we'll read all its bytes at once and mask the marker out in one go
    if first != 0xFF {
        let len = first.leading_ones() as usize + 1;
        if len > T::MAX_LEN {
            return Err(DecodeError::Overflow);
        }
        let word = read_be::<u64, 8>(bytes, len, u64::from_be_bytes)?;
        let payload = word & ((1 << (7 * len)) - 1);
        // Both the payload and the offset are below 2^56, so their sum can't
        // overflow a u64
        let n = payload + <u64 as Unsigned>::OFFSETS[len];
        return T::from_u64(n)
            .map(|n| (n, len))
            .ok_or(DecodeError::Overflow);
    }

    // Between 9 and 16 bytes the marker ends in the second byte, and the number
    // fits in a u128
    if T::MAX_LEN > 8
        && let Some(&second) = bytes.get(1)
        && second != 0xFF
    {
        let len = 9 + second.leading_ones() as usize;
        if len > T::MAX_LEN {
            return Err(DecodeError::Overflow);
        }
        let word = read_be::<u128, 16>(bytes, len, u128::from_be_bytes)?;
        let payload = word & ((1 << (7 * len)) - 1);
        let n = payload + OFFSETS[len];
        return T::from_u128(n)
            .map(|n| (n, len))
            .ok_or(DecodeError::Overflow);
    }

    // On 17 to 19 bytes, only for u128s, the marker ends in the third byte.
    // The number doesn't fit in a u128 with its marker, but its last 16 bytes do
    if T::MAX_LEN > 16
        && let &[_, 0xFF, third, ..] = bytes
    {
        let len = 17 + third.leading_ones() as usize;
        if len > T::MAX_LEN {
            return Err(DecodeError::Overflow);
        }
        let Some(number) = bytes.get(..len) else {
            return Err(DecodeError::MissingBytes {
                expected: len,
                remaining: bytes.len(),
            });
        };
        let (high, low) = number.split_at(len - 16);
        // The bytes before the last 16 are only the marker, except on 19
        // bytes where the 5 highest bits of the payload must be padding bits set to 0
        if len == 19 && high[2] & 0b0001_1111 != 0 {
            return Err(DecodeError::Overflow);
        }
        let word = u128::from_be_bytes(low.try_into().unwrap());
        let payload = word & (u128::MAX >> (128 - (7 * len).min(128)));
        return payload
            .checked_add(OFFSETS[len])
            .and_then(T::from_u128)
            .map(|n| (n, len))
            .ok_or(DecodeError::Overflow);
    }

    // If we didn't go in any of the previous if it means we're going to error out
    Err(marker_error(bytes, T::MAX_LEN))
}

/// The first `len` bytes of `bytes` as a big-endian number of `N` bytes, for
/// `len` in `2..=N`, or the error saying they're not all there.
#[inline]
fn read_be<W, const N: usize>(
    bytes: &[u8],
    len: usize,
    from_be_bytes: fn([u8; N]) -> W,
) -> Result<W, DecodeError>
where
    W: core::ops::Shr<usize, Output = W>,
{
    // Usually there's at least `N` bytes left: one load, then drop the bytes
    // after the number
    if let Some(chunk) = bytes.first_chunk::<N>() {
        return Ok(from_be_bytes(*chunk) >> (8 * (N - len)));
    }
    let Some(number) = bytes.get(..len) else {
        return Err(DecodeError::MissingBytes {
            expected: len,
            remaining: bytes.len(),
        });
    };
    let mut be = [0; N];
    be[N - len..].copy_from_slice(number);
    Ok(from_be_bytes(be))
}

/// The error of an encoding that starts with `0xFF` and that [`decode`]
/// couldn't read: its marker is either too long for `T`, or cut before its
/// end.
#[inline(never)]
fn marker_error(bytes: &[u8], max_len: usize) -> DecodeError {
    let ones = 8 * bytes.iter().take_while(|&&byte| byte == 0xFF).count();
    if ones >= max_len {
        DecodeError::Overflow
    } else {
        DecodeError::IncompleteMarker
    }
}

/// Why a number couldn't be decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    /// The bytes ended before we colud read the full marker.
    IncompleteMarker,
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
            DecodeError::IncompleteMarker => {
                f.write_str("the bytes ended before we could read the full marker")
            }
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

/// The buffer given to [`encode_into`] is too short for the number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BufferTooSmall {
    /// The length of the number once encoded.
    pub needed: usize,
    /// The length of the buffer.
    pub available: usize,
}

impl fmt::Display for BufferTooSmall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { needed, available } = self;
        write!(
            f,
            "the varint takes {needed} bytes but the buffer only has {available} bytes"
        )
    }
}

impl core::error::Error for BufferTooSmall {}

#[cfg(test)]
mod test {
    extern crate std;

    use std::{format, string::String, vec::Vec};

    use arbtest::arbitrary::{Arbitrary, Unstructured};

    use super::{BufferTooSmall, DecodeError, MAX_LEN, OFFSETS, Unsigned, decode, encode_into};

    fn encoded<T: Unsigned>(n: T) -> Vec<u8> {
        let mut buf = [0; MAX_LEN];
        let len = encode_into(n, &mut buf).unwrap();
        buf[..len].to_vec()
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
            .map(|n| format!("{n:>39}  {}", bin(&encoded(n))))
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

        assert_eq!(encoded(usize::MAX).len(), usize::MAX_LEN);
        #[cfg(target_pointer_width = "64")]
        assert_eq!(usize::MAX_LEN, 10);
        #[cfg(target_pointer_width = "32")]
        assert_eq!(usize::MAX_LEN, 5);
    }

    /// Round trip, ordering and self-delimitation of `T` on arbitrary numbers.
    fn check<T>(u: &mut Unstructured) -> arbtest::arbitrary::Result<()>
    where
        T: Unsigned + core::fmt::Debug + for<'a> Arbitrary<'a>,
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
        arbtest::arbtest(check::<usize>);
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
        T: Unsigned + core::fmt::Debug + TryInto<u128> + TryFrom<u128>,
    {
        let from = |n: u128| T::try_from(n).ok().unwrap();
        assert_eq!(T::OFFSETS.len(), T::MAX_LEN + 1);
        for (len, &offset) in T::OFFSETS.iter().enumerate().skip(1) {
            assert_eq!(offset.try_into().ok(), Some(OFFSETS[len]), "{offset:?}");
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
        offsets_and_lengths::<usize>();
    }

    #[test]
    fn a_number_can_be_read_as_any_type_it_fits_in() {
        /// `bytes`, the encoding of `n`, read as a `T`: `n` if it fits.
        /// And `n` written as a `T` gives the same bytes.
        fn same_as<T>(n: u128, bytes: &[u8])
        where
            T: Unsigned + core::fmt::Debug + TryFrom<u128>,
        {
            let as_t = T::try_from(n).ok();
            let expected = as_t.map(|t| (t, bytes.len())).ok_or(DecodeError::Overflow);
            assert_eq!(decode::<T>(bytes), expected, "{n}");
            if let Some(t) = as_t {
                assert_eq!(encoded(t), bytes, "{n}");
            }
        }

        arbtest::arbtest(|u| {
            // Mostly small numbers, so that they fit in the small types
            let n = u.arbitrary::<u128>()? >> u.int_in_range(0..=127)?;
            let bytes = encoded(n);
            same_as::<u8>(n, &bytes);
            same_as::<u16>(n, &bytes);
            same_as::<u32>(n, &bytes);
            same_as::<u64>(n, &bytes);
            same_as::<u128>(n, &bytes);
            same_as::<usize>(n, &bytes);
            Ok(())
        });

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
            "A 19-byte payload whose only bit set is above the 128 bits of a u128".into(),
            decoded::<u128>(&[
                0b11111111, 0b11111111, 0b11000001, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            ]),
            "A marker announcing more bytes than a u128 ever takes".into(),
            decoded::<u128>(&[0xFF; 20]),
            "A whole number whose marker alone is longer than the type".into(),
            decoded::<u32>(&encoded(u64::MAX)),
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
        A 19-byte payload whose only bit set is above the 128 bits of a u128
        u128  11111111 11111111 11000001 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000  →  Err(Overflow)
        A marker announcing more bytes than a u128 ever takes
        u128  11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111  →  Err(Overflow)
        A whole number whose marker alone is longer than the type
         u32  11111111 10000000 01111110 11111101 11111011 11110111 11101111 11011111 10111111 01111111  →  Err(Overflow)
        ");
    }

    #[test]
    fn truncated() {
        let lines = [
            decoded::<u64>(&[0b11000000, 0b01000000]),
            decoded::<u64>(&[]),
            // u64::MAX takes 10 bytes, its marker spans the first 2
            decoded::<u64>(&encoded(u64::MAX)[..1]),
            decoded::<u128>(&encoded(u128::MAX)[..1]),
            decoded::<u128>(&encoded(u128::MAX)[..2]),
            // Once the marker is complete, the length is known
            decoded::<u128>(&encoded(u128::MAX)[..3]),
        ];
        insta::assert_snapshot!(lines.join("\n"), @"
         u64  11000000 01000000  →  Err(MissingBytes { expected: 3, remaining: 2 })
         u64    →  Err(IncompleteMarker)
         u64  11111111  →  Err(IncompleteMarker)
        u128  11111111  →  Err(IncompleteMarker)
        u128  11111111 11111111  →  Err(IncompleteMarker)
        u128  11111111 11111111 11000000  →  Err(MissingBytes { expected: 19, remaining: 3 })
        ");
    }

    #[test]
    fn encode_into_needs_room_for_the_whole_number() {
        // Exactly the right size, and the bytes after the number are untouched
        let mut buf = [0xAA; 3];
        assert_eq!(encode_into(300_u16, &mut buf[..2]), Ok(2));
        assert_eq!(buf, [0x80, 0xAC, 0xAA]);

        // Too small, nothing is written
        let mut buf = [0xAA; 2];
        assert_eq!(
            encode_into(u64::MAX, &mut buf),
            Err(BufferTooSmall {
                needed: 10,
                available: 2
            })
        );
        assert_eq!(buf, [0xAA; 2]);
        assert_eq!(
            encode_into(0_u8, &mut []),
            Err(BufferTooSmall {
                needed: 1,
                available: 0
            })
        );
    }

    /// Encodes the first and last number of every length of `T` in a buffer
    /// full of ones, and checks it gives the same bytes as in a clean one.
    fn ignores_what_is_in_the_buffer<T>()
    where
        T: Unsigned + core::fmt::Debug + TryFrom<u128>,
    {
        let from = |n: u128| T::try_from(n).ok().unwrap();
        let numbers = (1..=T::MAX_LEN).flat_map(|len| {
            let last = match T::OFFSETS.get(len + 1) {
                Some(&next) => next - from(1),
                None => from(u128::MAX >> (128 - 8 * size_of::<T>())),
            };
            [T::OFFSETS[len], last]
        });
        for n in numbers {
            let (mut clean, mut dirty) = ([0; MAX_LEN], [0xFF; MAX_LEN]);
            let len = encode_into(n, &mut clean).unwrap();
            assert_eq!(encode_into(n, &mut dirty), Ok(len), "{n:?}");
            assert_eq!(dirty[..len], clean[..len], "{n:?}");
            assert_eq!(decode::<T>(&dirty[..len]), Ok((n, len)), "{n:?}");
        }
    }

    #[test]
    fn encode_into_ignores_what_is_in_the_buffer() {
        // Mostly matters when the number takes more bytes than its type:
        // the bytes before the type's ones are only touched by the marker
        ignores_what_is_in_the_buffer::<u8>();
        ignores_what_is_in_the_buffer::<u16>();
        ignores_what_is_in_the_buffer::<u32>();
        ignores_what_is_in_the_buffer::<u64>();
        ignores_what_is_in_the_buffer::<u128>();
        ignores_what_is_in_the_buffer::<usize>();
    }

    /// Appends the first and last number of every length of `T` after some
    /// bytes, and checks it gives the same bytes as `encode_into`.
    fn extend_matches_encode_into<T>()
    where
        T: Unsigned + core::fmt::Debug + TryFrom<u128>,
    {
        let from = |n: u128| T::try_from(n).ok().unwrap();
        let numbers = (1..=T::MAX_LEN).flat_map(|len| {
            let last = match T::OFFSETS.get(len + 1) {
                Some(&next) => next - from(1),
                None => from(u128::MAX >> (128 - 8 * size_of::<T>())),
            };
            [T::OFFSETS[len], last]
        });
        for n in numbers {
            let mut out = std::vec![0xAA; 3];
            let len = super::encode_extend_vec(n, &mut out);
            assert_eq!(out[..3], [0xAA; 3], "{n:?}");
            assert_eq!(out[3..], encoded(n), "{n:?}");
            assert_eq!(len, out.len() - 3, "{n:?}");
        }
    }

    #[test]
    fn encode_extend_matches_encode_into() {
        extend_matches_encode_into::<u8>();
        extend_matches_encode_into::<u16>();
        extend_matches_encode_into::<u32>();
        extend_matches_encode_into::<u64>();
        extend_matches_encode_into::<u128>();
        extend_matches_encode_into::<usize>();
    }

    #[test]
    fn concatenated_numbers_sort_like_tuples() {
        // No encoding is the prefix of another one: a key made of several
        // numbers sorts like the list of its numbers, and reads back as it
        fn numbers(u: &mut Unstructured) -> arbtest::arbitrary::Result<Vec<u128>> {
            let len = u.int_in_range(0..=8)?;
            (0..len)
                .map(|_| {
                    // Many small numbers, to often get equal ones
                    let shift = u.int_in_range(0..=128)?;
                    Ok(u.arbitrary::<u128>()?.checked_shr(shift).unwrap_or(0))
                })
                .collect()
        }
        fn key(numbers: &[u128]) -> Vec<u8> {
            numbers.iter().flat_map(|&n| encoded(n)).collect()
        }

        arbtest::arbtest(|u| {
            let (a, b) = (numbers(u)?, numbers(u)?);
            let (key_a, key_b) = (key(&a), key(&b));
            assert_eq!(a.cmp(&b), key_a.cmp(&key_b), "{a:?} vs {b:?}");

            let mut rest = &key_a[..];
            let mut read = Vec::new();
            while !rest.is_empty() {
                let (n, len) = decode::<u128>(rest).unwrap();
                read.push(n);
                rest = &rest[len..];
            }
            assert_eq!(read, a);
            Ok(())
        });
    }
}
