#![doc = include_str!("../README.md")]
#![no_std]
#![deny(missing_docs)]

#[cfg(feature = "alloc")]
extern crate alloc;

use core::fmt;

/// The most bytes a number takes, the length of a `u128::MAX`.
pub const MAX_LEN: usize = LENS[ROWS - 1];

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
pub trait Unsigned: Copy + Ord + From<u8> + sealed::Sealed + 'static {
    /// The most bytes a number of this type takes.
    const MAX_LEN: usize;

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
            const MAX_LEN: usize = LENS[row_of_const($native::MAX as u128)];

            #[inline]
            fn to_u128(self) -> u128 {
                self as u128
            }

            #[inline]
            fn from_u64(n: u64) -> Option<Self> {
                n.try_into().ok()
            }

            #[inline]
            fn from_u128(n: u128) -> Option<Self> {
                n.try_into().ok()
            }
        }
    )*};
}

impl_unsigned!(u8, u16, u32, u64, u128, usize);

// The format of the first byte for all supported byte sizes:
//
// row  bytes  first byte   payload bits
//  0     1    < 1110_0xxx  the number itself, 0 to 223
//  1     2    1110_0xxx    11
//  2     3    1110_1xxx    19
//  3     5    1111_0xxx    35
//  4     6    1111_100x    41
//  5     8    1111_101x    57
//  6     9    1111_110x    65
//  7     17   1111_111x    129
//
// `x` are the payload bits.

/// The number of rows.
const ROWS: usize = 8;

/// All the available byte sizes.
const LENS: [usize; ROWS] = [1, 2, 3, 5, 6, 8, 9, 17];

/// All the tags available.
/// Since the first row has no tag it's not there (hence the `ROWS - 1`) but
/// in `SINGLE_BYTE_END` instead.
const TAGS: [u8; ROWS - 1] = [
    0b1110_0000,
    0b1110_1000,
    0b1111_0000,
    0b1111_1000,
    0b1111_1010,
    0b1111_1100,
    0b1111_1110,
];

/// As long as we're below this value we can return number unchanged.
const LAST_VALUE_BEFORE_TAG: u8 = TAGS[0];

/// The available bits for each kind of tags.
const BITS: [u32; ROWS] = {
    let mut bits = [0; ROWS];
    let mut row = 1;
    while row < ROWS {
        // The bits of the tag that can change before it reaches the next one
        let next = if row + 1 < ROWS {
            TAGS[row] as u32
        } else {
            0x100
        };
        let tag_bits = (next - TAGS[row - 1] as u32).trailing_zeros();
        bits[row] = tag_bits + 8 * (LENS[row] as u32 - 1);
        row += 1;
    }
    bits
};

/// The offset used for each tags.
/// Stored as a `u128` here, but available as a `u64` below.
const OFFSETS: [u128; ROWS] = {
    let mut offsets = [0; ROWS];
    offsets[1] = LAST_VALUE_BEFORE_TAG as u128;
    let mut row = 2;
    while row < ROWS {
        offsets[row] = offsets[row - 1] + (1 << BITS[row - 1]);
        row += 1;
    }
    offsets
};

/// The offset used for each tags.
const OFFSETS_64: [u64; ROWS - 1] = {
    let mut offsets = [0; ROWS - 1];
    let mut row = 0;
    while row < ROWS - 1 {
        offsets[row] = OFFSETS[row] as u64;
        row += 1;
    }
    offsets
};

/// The row of `n` at compile time.
const fn row_of_const(n: u128) -> usize {
    let mut row = 0;
    while row + 1 < ROWS && n >= OFFSETS[row + 1] {
        row += 1;
    }
    row
}

/// The row of `n`.
#[inline]
fn row_of(n: u128) -> usize {
    if let Ok(n) = u64::try_from(n) {
        // Counts the rows `n` is past, without branches
        OFFSETS_64[1..].iter().map(|&o| (n >= o) as usize).sum()
    } else if n < OFFSETS[ROWS - 1] {
        ROWS - 2
    } else {
        ROWS - 1
    }
}

/// The number of bytes `n` takes.
///
/// ```
/// assert_eq!(bovin::encoded_len(223_u32), 1);
/// assert_eq!(bovin::encoded_len(224_u32), 2);
/// assert_eq!(bovin::encoded_len(2_271_u32), 2);
/// assert_eq!(bovin::encoded_len(2_272_u32), 3);
/// assert_eq!(bovin::encoded_len(u64::MAX), 9);
/// ```
#[inline]
pub fn encoded_len<T: Unsigned>(n: T) -> usize {
    let n = n.to_u128();
    if n < OFFSETS[1] { 1 } else { LENS[row_of(n)] }
}

/// Allocate a new `Vec` containing `n` encoded with bovin.
///
/// ```
/// assert_eq!(bovin::encode_to_vec(42_u8), [42]);
/// assert_eq!(bovin::encode_to_vec(300_u16), [0xE0, 0x4C]);
/// ```
#[cfg(feature = "alloc")]
pub fn encode_to_vec<T: Unsigned>(n: T) -> alloc::vec::Vec<u8> {
    // Since `encode_extend_vec` writes _at least_ 8 bytes before
    // truncating it we must starts with at least this capacity
    let mut buf = alloc::vec::Vec::with_capacity(encoded_len(n).max(8));
    encode_extend_vec(n, &mut buf);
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
/// assert_eq!(buf[..len], [0xE0, 0x4C]);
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
    let n = n.to_u128();
    // Shortcut if `n` fit on a single byte
    if n < OFFSETS[1] {
        let Some(first) = out.first_mut() else {
            return Err(BufferTooSmall {
                needed: 1,
                available: 0,
            });
        };
        *first = n as u8;
        return Ok(1);
    }

    let row = row_of(n);
    let len = LENS[row];
    let Some(out) = out.get_mut(..len) else {
        return Err(BufferTooSmall {
            needed: len,
            available: out.len(),
        });
    };
    let payload = n - OFFSETS[row];
    if len <= 8 {
        // The whole number fits in a u64: the tag goes above the payload,
        // whose highest bits share its byte
        let word = payload as u64 | (TAGS[row - 1] as u64) << (8 * (len - 1));
        write_short(word, out);
    } else if len == 9 {
        out[0] = TAGS[row - 1] | (payload >> 64) as u8;
        out[1..].copy_from_slice(&(payload as u64).to_be_bytes());
    } else {
        // The payload is below 2^128: its bit in the first byte is always 0
        out[0] = TAGS[row - 1];
        out[1..].copy_from_slice(&payload.to_be_bytes());
    }
    Ok(len)
}

/// Writes the last `out.len()` bytes of `word`, in `out`.
///
/// To avoid calling `memcpy` we have to know the size of the buffer ahead
/// of time but since `out` has a variable size we're going to call memcpy
/// with a fixed size of either 2 or 4 bytes.
/// This means our copy is going to have overlap:
/// ```text
/// out[..4]     <- bytes[..4]  T a b c
/// out[len-4..] <- bytes[1..5]   a b c d
/// ```
///
/// But in the end it's still faster than a function call to `memcpy`.
#[inline(always)]
fn write_short(word: u64, out: &mut [u8]) {
    let len = out.len();
    // The bytes to write, at the start of the array
    let bytes = (word << (8 * (8 - len))).to_be_bytes();
    if len >= 4 {
        out[..4].copy_from_slice(&bytes[..4]);
        out[len - 4..].copy_from_slice(&bytes[len - 4..len]);
    } else {
        out[..2].copy_from_slice(&bytes[..2]);
        out[len - 2..].copy_from_slice(&bytes[len - 2..len]);
    }
}

/// Appends `n` at the end of `out`, on as few bytes as possible, and
/// returns the number of bytes written.
///
/// ```
/// let mut key = b"user".to_vec();
/// assert_eq!(bovin::encode_extend_vec(42_u64, &mut key), 1);
/// assert_eq!(bovin::encode_extend_vec(300_u64, &mut key), 2);
/// assert_eq!(key, [b'u', b's', b'e', b'r', 42, 0xE0, 0x4C]);
/// ```
#[cfg(feature = "alloc")]
#[inline]
pub fn encode_extend_vec<T: Unsigned>(n: T, out: &mut alloc::vec::Vec<u8>) -> usize {
    let n = n.to_u128();
    // Fast path if it fits on a single byte: it's written as itself
    if n < OFFSETS[1] {
        out.push(n as u8);
        return 1;
    }

    // Same as `encode_into`, but the bytes are appended straight from the word
    let row = row_of(n);
    let len = LENS[row];
    let payload = n - OFFSETS[row];
    if len <= 8 {
        let word = payload as u64 | (TAGS[row - 1] as u64) << (8 * (len - 1));
        // Small trick to avoid the memcpy function call: we're going to
        // copy a constant size array and then truncate it to the real size.
        // Sometimes `out` may grow further than required but we don't really
        // care, you're not using a Vec if you want no allocation.
        let start = out.len();
        out.extend_from_slice(&(word << (8 * (8 - len))).to_be_bytes());
        out.truncate(start + len);
    } else if len == 9 {
        // Doing a `push` + an `extend` is slower than using this stack
        // fixed size array and a single extend at the end.
        let mut bytes = [0; 9];
        bytes[0] = TAGS[row - 1] | (payload >> 64) as u8;
        // That's actually just a registry load since everything is const and small
        bytes[1..].copy_from_slice(&(payload as u64).to_be_bytes());
        out.extend_from_slice(&bytes);
    } else {
        let mut bytes = [0; 17];
        bytes[0] = TAGS[row - 1];
        bytes[1..].copy_from_slice(&payload.to_be_bytes());
        out.extend_from_slice(&bytes);
    }
    len
}

/// Reads the number at the start of `bytes`, and returns it with the
/// number of bytes we've read.
///
/// ```
/// let bytes = &[0xE0, 0x4C, 0xFF];
/// let (number, read) = bovin::decode::<u64>(bytes).unwrap();
/// let rem = &bytes[read..];
///
/// assert_eq!(number, 300);
/// assert_eq!(read, 2);
/// assert_eq!(rem, &[0xFF]);
///
/// use bovin::DecodeError;
/// // 300 doesn't fit in a u8
/// assert_eq!(bovin::decode::<u8>(&[0xE0, 0x4C]), Err(DecodeError::Overflow));
/// ```
#[inline]
pub fn decode<T: Unsigned>(bytes: &[u8]) -> Result<(T, usize), DecodeError> {
    let Some(&first) = bytes.first() else {
        return Err(DecodeError::IncompleteMarker);
    };

    // The length says where the next number starts. One arm per row, each
    // with its length as a constant, picked by a single jump.
    // Using a lookup table stops the cpu for predicting the branches.
    match first {
        // Fast path if the value fits on single byte
        0..0xE0 => Ok((T::from(first), 1)),
        0xE0..0xE8 => decode_short::<T, 1>(bytes),
        0xE8..0xF0 => decode_short::<T, 2>(bytes),
        0xF0..0xF8 => decode_short::<T, 3>(bytes),
        0xF8..0xFA => decode_short::<T, 4>(bytes),
        0xFA..0xFC => decode_short::<T, 5>(bytes),
        0xFC..0xFE => decode_9(first, bytes),
        0xFE => decode_17(bytes),
        // The last bit is not used currently and must be set to 0
        0xFF => Err(DecodeError::Overflow),
    }
}

/// Reads a number of the row `ROW`, which fits in a `u64` with its tag
#[inline(always)]
fn decode_short<T: Unsigned, const ROW: usize>(bytes: &[u8]) -> Result<(T, usize), DecodeError> {
    let len = const { LENS[ROW] };
    if len > T::MAX_LEN {
        return Err(DecodeError::Overflow);
    }
    let mask = const { (1_u64 << BITS[ROW]) - 1 };
    let offset = const { OFFSETS[ROW] as u64 };
    let word = read_be(bytes, len)?;
    // The payload is below 2^57 and the offset below 2^42: no overflow
    T::from_u64((word & mask) + offset)
        .map(|n| (n, len))
        .ok_or(DecodeError::Overflow)
}

/// Reads a number of the 9-byte row, whose first byte keeps one bit of the
/// payload.
#[inline(always)]
fn decode_9<T: Unsigned>(first: u8, bytes: &[u8]) -> Result<(T, usize), DecodeError> {
    if 9 > T::MAX_LEN {
        return Err(DecodeError::Overflow);
    }
    let Some(number) = bytes.get(1..9) else {
        return Err(missing_bytes(9, bytes));
    };
    let low = u64::from_be_bytes(number.try_into().unwrap());
    if T::MAX_LEN == 9 {
        // everything fits on a u64
        let (n, carry) = low.overflowing_add(OFFSETS_64[6]);
        if carry | (first & 1 != 0) {
            return Err(DecodeError::Overflow);
        }
        return T::from_u64(n).map(|n| (n, 9)).ok_or(DecodeError::Overflow);
    }
    let n = ((first as u128 & 1) << 64 | low as u128) + OFFSETS[6];
    T::from_u128(n).map(|n| (n, 9)).ok_or(DecodeError::Overflow)
}

/// Reads a number of the 17-byte row, whose first byte is `0xFE`.
/// The payload is in the 16 bytes following it untouched.
#[inline(always)]
fn decode_17<T: Unsigned>(bytes: &[u8]) -> Result<(T, usize), DecodeError> {
    if 17 > T::MAX_LEN {
        return Err(DecodeError::Overflow);
    }
    let Some(number) = bytes.get(1..17) else {
        return Err(missing_bytes(17, bytes));
    };
    u128::from_be_bytes(number.try_into().unwrap())
        .checked_add(OFFSETS[7])
        .and_then(T::from_u128)
        .map(|n| (n, 17))
        .ok_or(DecodeError::Overflow)
}

/// Read the first bytes in a `u64`.
/// Read exactly `len` bytes for `len` in `2..=8`.
#[inline]
fn read_be(bytes: &[u8], len: usize) -> Result<u64, DecodeError> {
    // If the buffer contains 8 or more bytes we can load it all at once
    // and then filter out the excess. That's a faster path when the buffer
    // is long enough.
    if let Some(chunk) = bytes.first_chunk::<8>() {
        return Ok(u64::from_be_bytes(*chunk) >> (8 * (8 - len)));
    }
    let Some(number) = bytes.get(..len) else {
        return Err(missing_bytes(len, bytes));
    };
    let mut be = [0; 8];
    be[8 - len..].copy_from_slice(number);
    Ok(u64::from_be_bytes(be))
}

/// Create the missing byte error when the tag told us we could read X bytes
/// but the slice doesn't contains that many bytes.
#[cold]
#[inline]
fn missing_bytes(expected: usize, bytes: &[u8]) -> DecodeError {
    DecodeError::MissingBytes {
        expected,
        remaining: bytes.len(),
    }
}

/// Why a number couldn't be decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    /// There were no bytes to read.
    IncompleteMarker,
    /// The encoding announces `expected` bytes, only `remaining` are left.
    MissingBytes {
        /// The length of the number, as its first byte says.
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
            DecodeError::IncompleteMarker => f.write_str("there were no bytes to read"),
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

    use super::{
        BITS, BufferTooSmall, DecodeError, LAST_VALUE_BEFORE_TAG, LENS, MAX_LEN, OFFSETS, ROWS,
        TAGS, Unsigned, decode, encode_into,
    };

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

    /// The last number of the row `row`.
    fn last_of_row(row: usize) -> u128 {
        OFFSETS.get(row + 1).map_or(u128::MAX, |next| next - 1)
    }

    /// The first and last number of every row that a `T` reaches, the last
    /// one cut at `T::MAX`.
    fn first_and_last<T>() -> Vec<T>
    where
        T: Unsigned + TryFrom<u128>,
    {
        let max = u128::MAX >> (128 - 8 * size_of::<T>());
        (0..ROWS)
            .filter(|&row| OFFSETS[row] <= max)
            .flat_map(|row| [OFFSETS[row], last_of_row(row).min(max)])
            .map(|n| T::try_from(n).ok().unwrap())
            .collect()
    }

    #[test]
    fn exact_encoding() {
        insta::assert_snapshot!(encodings([
            0,
            42,
            223,
            224,
            300,
            605,
            2_271,
            2_272,
            300_000,
            u32::MAX as u128,
            u64::MAX as u128,
            u128::MAX,
        ]), @"
                                              0  00000000
                                             42  00101010
                                            223  11011111
                                            224  11100000 00000000
                                            300  11100000 01001100
                                            605  11100001 01111101
                                           2271  11100111 11111111
                                           2272  11101000 00000000 00000000
                                         300000  11101100 10001011 00000000
                                     4294967295  11110000 11111111 11110111 11110111 00011111
                           18446744073709551615  11111100 11111101 11111111 11111101 11110111 11111111 11110111 11110111 00011111
        340282366920938463463374607431768211455  11111110 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111101 11111101 11111111 11111101 11110111 11111111 11110111 11110111 00011111
        ");
    }

    #[test]
    fn first_and_last_number_of_each_row() {
        let numbers = (0..ROWS).flat_map(|row| [OFFSETS[row], last_of_row(row)]);
        insta::assert_snapshot!(encodings(numbers), @"
                                              0  00000000
                                            223  11011111
                                            224  11100000 00000000
                                           2271  11100111 11111111
                                           2272  11101000 00000000 00000000
                                         526559  11101111 11111111 11111111
                                         526560  11110000 00000000 00000000 00000000 00000000
                                    34360264927  11110111 11111111 11111111 11111111 11111111
                                    34360264928  11111000 00000000 00000000 00000000 00000000 00000000
                                  2233383520479  11111001 11111111 11111111 11111111 11111111 11111111
                                  2233383520480  11111010 00000000 00000000 00000000 00000000 00000000 00000000 00000000
                             144117421459376351  11111011 11111111 11111111 11111111 11111111 11111111 11111111 11111111
                             144117421459376352  11111100 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000
                           37037605568878479583  11111101 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111111
                           37037605568878479584  11111110 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000
        340282366920938463463374607431768211455  11111110 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111101 11111101 11111111 11111101 11110111 11111111 11110111 11110111 00011111
        ");
    }

    #[test]
    fn the_rows() {
        // Each row starts right after the previous one, its tag is followed by
        // its payload bits, and its tag's free bits end where the next tag starts
        assert_eq!(LENS, [1, 2, 3, 5, 6, 8, 9, 17]);
        assert_eq!(BITS[1..], [11, 19, 35, 41, 57, 65, 129]);
        for row in 1..ROWS {
            assert_eq!(OFFSETS[row], last_of_row(row - 1) + 1, "{row}");
            assert_eq!(encoded(OFFSETS[row])[0], TAGS[row - 1], "{row}");
            let tag_bits = BITS[row] - 8 * (LENS[row] as u32 - 1);
            let next = TAGS.get(row).map_or(0x100, |&tag| tag as u32);
            assert_eq!(TAGS[row - 1] as u32 + (1 << tag_bits), next, "{row}");
        }
        // The last row holds u128::MAX, with room to spare
        assert!(last_of_row(ROWS - 2) < u128::MAX);
        assert_eq!(super::encoded_len(u128::MAX), MAX_LEN);
    }

    #[test]
    fn there_are_no_holes() {
        // Every number of the first 3 rows: within a row, each encoding is the
        // previous one plus one; a new row starts on its tag followed by zeros
        let as_int = |bytes: &[u8]| bytes.iter().fold(0_u64, |n, &b| (n << 8) | b as u64);
        let mut prev = encoded(0_u64);
        // counts[row]: the numbers written in the row, 0 is in the first one
        let mut counts = [1_u64, 0, 0];
        let mut row = 0;
        for n in 1..OFFSETS[3] as u64 {
            let bytes = encoded(n);
            if bytes.len() == prev.len() {
                assert_eq!(as_int(&bytes), as_int(&prev) + 1, "{n}");
            } else {
                row += 1;
                assert_eq!(bytes.len(), LENS[row], "{n}");
                assert_eq!(bytes[0], TAGS[row - 1], "{n}");
                assert!(bytes[1..].iter().all(|&b| b == 0), "{n}");
            }
            counts[row] += 1;
            assert_eq!(decode::<u64>(&bytes), Ok((n, bytes.len())));
            prev = bytes;
        }
        // The first row holds every byte below the first tag, the others use
        // all their payloads
        assert_eq!(counts, [LAST_VALUE_BEFORE_TAG as u64, 1 << 11, 1 << 19]);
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
            [2, 3, 5, 9]
        );
        assert_eq!(u128::MAX_LEN, super::MAX_LEN);
        assert_eq!(super::MAX_LEN, 17);

        assert_eq!(encoded(usize::MAX).len(), usize::MAX_LEN);
        #[cfg(target_pointer_width = "64")]
        assert_eq!(usize::MAX_LEN, 9);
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

    /// Decodes arbitrary bytes as a `T`: it must never panic, and whatever it
    /// returns must agree with the bytes and with what a `u128` reads.
    fn decode_garbage<T>(bytes: &[u8])
    where
        T: Unsigned + core::fmt::Debug + TryFrom<u128>,
    {
        let wide = decode::<u128>(bytes);
        match decode::<T>(bytes) {
            Ok((n, len)) => {
                // The only encoding of `n` is what we've read
                assert!(len <= bytes.len(), "{bytes:?}");
                assert_eq!(encoded(n), &bytes[..len], "{bytes:?}");
                assert_eq!(wide, Ok((n.to_u128(), len)), "{bytes:?}");
            }
            Err(DecodeError::IncompleteMarker) => assert!(bytes.is_empty()),
            Err(DecodeError::MissingBytes {
                expected,
                remaining,
            }) => {
                assert_eq!(remaining, bytes.len(), "{bytes:?}");
                assert!(expected > remaining, "{bytes:?}");
                assert!(LENS.contains(&expected), "{bytes:?}");
                assert!(expected <= T::MAX_LEN, "{bytes:?}");
                assert_eq!(
                    wide,
                    Err(DecodeError::MissingBytes {
                        expected,
                        remaining
                    })
                );
            }
            Err(DecodeError::Overflow) => {
                // Either a number too big for `T`, or a length too big for
                // `T`, which is refused before checking for missing bytes
                if let Ok((n, _)) = wide {
                    assert!(T::try_from(n).is_err(), "{bytes:?}");
                }
            }
        }
    }

    #[test]
    fn decoding_garbage_never_panics() {
        arbtest::arbtest(|u| {
            // Mostly tags, as anything below 0xE0 is a single byte number
            let first = if u.ratio(3, 4)? {
                u.int_in_range(0xE0..=0xFF)?
            } else {
                u.arbitrary()?
            };
            let len = u.int_in_range(0..=MAX_LEN + 2)?;
            let mut bytes = Vec::with_capacity(len);
            if len > 0 {
                bytes.push(first);
            }
            while bytes.len() < len {
                bytes.push(u.arbitrary()?);
            }

            decode_garbage::<u8>(&bytes);
            decode_garbage::<u16>(&bytes);
            decode_garbage::<u32>(&bytes);
            decode_garbage::<u64>(&bytes);
            decode_garbage::<u128>(&bytes);
            decode_garbage::<usize>(&bytes);
            Ok(())
        });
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
            for n in [offset - 1, offset, offset + 1] {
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

    fn rows_and_lengths<T>()
    where
        T: Unsigned + core::fmt::Debug + TryFrom<u128>,
    {
        let max = u128::MAX >> (128 - 8 * size_of::<T>());
        for row in 1..ROWS {
            if let Ok(first) = T::try_from(OFFSETS[row]) {
                assert_eq!(super::encoded_len(first), LENS[row], "{first:?}");
                let before = T::try_from(OFFSETS[row] - 1).ok().unwrap();
                assert_eq!(super::encoded_len(before), LENS[row - 1], "{before:?}");
            }
        }
        let max = T::try_from(max).ok().unwrap();
        assert_eq!(super::encoded_len(max), T::MAX_LEN);
    }

    #[test]
    fn every_type_has_its_lengths() {
        rows_and_lengths::<u8>();
        rows_and_lengths::<u16>();
        rows_and_lengths::<u32>();
        rows_and_lengths::<u64>();
        rows_and_lengths::<u128>();
        rows_and_lengths::<usize>();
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
          u8  11100000 01001100  →  Err(Overflow)
         u16  11100000 01001100  →  Ok((300, 2))
         u32  11100000 01001100  →  Ok((300, 2))
        u128  11100000 01001100  →  Ok((300, 2))
        ");
    }

    #[test]
    fn refuses_numbers_that_dont_fit() {
        let after_u64_max = encoded(u64::MAX as u128 + 1);
        let mut after_u128_max = encoded(u128::MAX);
        *after_u128_max.last_mut().unwrap() += 1;
        let mut tag_bit_above_u128 = std::vec![0b1111_1111];
        tag_bit_above_u128.extend([0; 16]);
        let lines = [
            "256 takes 2 bytes, like u8::MAX, but doesn't fit in a u8".into(),
            decoded::<u8>(&encoded(256_u16)),
            "65 536 takes 3 bytes, like u16::MAX, but doesn't fit in a u16".into(),
            decoded::<u16>(&encoded(65536_u32)),
            "More bytes than a u16 ever takes".into(),
            decoded::<u16>(&encoded(u32::MAX)),
            "The payload right after u64::MAX, and the next ones with the bit of the tag set"
                .into(),
            decoded::<u64>(&after_u64_max),
            decoded::<u128>(&after_u64_max),
            decoded::<u64>(&[0b1111_1101, 0, 0, 0, 0, 0, 0, 0, 0]),
            decoded::<u128>(&[0b1111_1101, 0, 0, 0, 0, 0, 0, 0, 0]),
            "The payload right after u128::MAX".into(),
            decoded::<u128>(&after_u128_max),
            "A 17-byte payload whose only bit set is above the 128 bits of a u128".into(),
            decoded::<u128>(&tag_bit_above_u128),
            "A 17-byte number read as a u64".into(),
            decoded::<u64>(&encoded(u128::MAX)),
        ];
        insta::assert_snapshot!(lines.join("\n"), @"
        256 takes 2 bytes, like u8::MAX, but doesn't fit in a u8
          u8  11100000 00100000  →  Err(Overflow)
        65 536 takes 3 bytes, like u16::MAX, but doesn't fit in a u16
         u16  11101000 11110111 00100000  →  Err(Overflow)
        More bytes than a u16 ever takes
         u16  11110000 11111111 11110111 11110111 00011111  →  Err(Overflow)
        The payload right after u64::MAX, and the next ones with the bit of the tag set
         u64  11111100 11111101 11111111 11111101 11110111 11111111 11110111 11110111 00100000  →  Err(Overflow)
        u128  11111100 11111101 11111111 11111101 11110111 11111111 11110111 11110111 00100000  →  Ok((18446744073709551616, 9))
         u64  11111101 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000  →  Err(Overflow)
        u128  11111101 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000  →  Ok((18590861495168927968, 9))
        The payload right after u128::MAX
        u128  11111110 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111101 11111101 11111111 11111101 11110111 11111111 11110111 11110111 00100000  →  Err(Overflow)
        A 17-byte payload whose only bit set is above the 128 bits of a u128
        u128  11111111 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000  →  Err(Overflow)
        A 17-byte number read as a u64
         u64  11111110 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111101 11111101 11111111 11111101 11110111 11111111 11110111 11110111 00011111  →  Err(Overflow)
        ");
    }

    #[test]
    fn truncated() {
        let lines = [
            decoded::<u64>(&[0b1110_1000, 0b0100_0000]),
            decoded::<u64>(&[]),
            // The first byte alone says the length
            decoded::<u64>(&encoded(u64::MAX)[..1]),
            decoded::<u64>(&encoded(u64::MAX)[..8]),
            decoded::<u128>(&encoded(u128::MAX)[..1]),
            decoded::<u128>(&encoded(u128::MAX)[..16]),
        ];
        insta::assert_snapshot!(lines.join("\n"), @"
         u64  11101000 01000000  →  Err(MissingBytes { expected: 3, remaining: 2 })
         u64    →  Err(IncompleteMarker)
         u64  11111100  →  Err(MissingBytes { expected: 9, remaining: 1 })
         u64  11111100 11111101 11111111 11111101 11110111 11111111 11110111 11110111  →  Err(MissingBytes { expected: 9, remaining: 8 })
        u128  11111110  →  Err(MissingBytes { expected: 17, remaining: 1 })
        u128  11111110 11111111 11111111 11111111 11111111 11111111 11111111 11111111 11111101 11111101 11111111 11111101 11110111 11111111 11110111 11110111  →  Err(MissingBytes { expected: 17, remaining: 16 })
        ");
    }

    #[test]
    fn encode_into_needs_room_for_the_whole_number() {
        // Exactly the right size, and the bytes after the number are untouched
        let mut buf = [0xAA; 3];
        assert_eq!(encode_into(300_u16, &mut buf[..2]), Ok(2));
        assert_eq!(buf, [0xE0, 0x4C, 0xAA]);

        // Too small, nothing is written
        let mut buf = [0xAA; 2];
        assert_eq!(
            encode_into(u64::MAX, &mut buf),
            Err(BufferTooSmall {
                needed: 9,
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

    /// Encodes the first and last number of every row of `T` in a buffer
    /// full of ones, and checks it gives the same bytes as in a clean one.
    fn ignores_what_is_in_the_buffer<T>()
    where
        T: Unsigned + core::fmt::Debug + TryFrom<u128>,
    {
        for n in first_and_last::<T>() {
            let (mut clean, mut dirty) = ([0; MAX_LEN], [0xFF; MAX_LEN]);
            let len = encode_into(n, &mut clean).unwrap();
            assert_eq!(encode_into(n, &mut dirty), Ok(len), "{n:?}");
            assert_eq!(dirty[..len], clean[..len], "{n:?}");
            assert_eq!(decode::<T>(&dirty[..len]), Ok((n, len)), "{n:?}");
        }
    }

    #[test]
    fn encode_into_ignores_what_is_in_the_buffer() {
        ignores_what_is_in_the_buffer::<u8>();
        ignores_what_is_in_the_buffer::<u16>();
        ignores_what_is_in_the_buffer::<u32>();
        ignores_what_is_in_the_buffer::<u64>();
        ignores_what_is_in_the_buffer::<u128>();
        ignores_what_is_in_the_buffer::<usize>();
    }

    #[cfg(feature = "alloc")]
    /// Appends the first and last number of every row of `T` after some
    /// bytes, and checks it gives the same bytes as `encode_into`.
    fn extend_matches_encode_into<T>()
    where
        T: Unsigned + core::fmt::Debug + TryFrom<u128>,
    {
        for n in first_and_last::<T>() {
            let mut out = std::vec![0xAA; 3];
            let len = super::encode_extend_vec(n, &mut out);
            assert_eq!(out[..3], [0xAA; 3], "{n:?}");
            assert_eq!(out[3..], encoded(n), "{n:?}");
            assert_eq!(len, out.len() - 3, "{n:?}");
            assert_eq!(super::encode_to_vec(n), encoded(n), "{n:?}");
        }
    }

    #[cfg(feature = "alloc")]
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
