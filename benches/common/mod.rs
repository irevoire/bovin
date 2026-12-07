//! All the code shared between both benchmarks.

#![allow(dead_code)]

use rand::{RngExt, SeedableRng, rngs::StdRng};

/// The lengths a `u64` takes, in bytes.
pub const U64_LENS: [usize; 7] = [1, 2, 3, 5, 6, 8, 9];

/// The first number written on `len` bytes.
pub fn first_of_len(len: usize) -> u64 {
    // The length only grows with the number: search the first one that long
    let (mut low, mut high) = (0, u64::MAX);
    while low < high {
        let mid = low + (high - low) / 2;
        if bovin::encoded_len(mid) >= len {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    assert_eq!(bovin::encoded_len(low), len, "no u64 takes {len} bytes");
    low
}

/// How many numbers a batch holds.
pub const BATCH: usize = 4096;

/// - `micro`: below 50, on 1 byte for both, like flags, enums and small
///   counts.
/// - `tiny`: up to 247, on 1 byte for bijou and 1 or 2 bytes for bovin.
/// - `small`: below 16 512, on 1 to 3 bytes, like most ids and counters.
/// - `mixed`: as many numbers of each bit length, so every encoded length.
/// - `uniform`: uniform over the whole type, so mostly the longest lengths.
pub const DISTS: [&str; 5] = ["micro", "tiny", "small", "mixed", "uniform"];

/// The types we benchmark, and how to make one from random bits.
pub trait Number: bovin::Unsigned + Send + Sync {
    const BITS: u32;
    fn truncate(n: u128) -> Self;
    /// Reads it from exactly `size_of::<Self>()` little-endian bytes.
    fn from_le_slice(bytes: &[u8]) -> Self;
    /// Writes it as exactly `size_of::<Self>()` big-endian bytes.
    fn write_be(self, out: &mut [u8]);
    /// Reads it from exactly `size_of::<Self>()` big-endian bytes.
    fn read_be(bytes: &[u8]) -> Self;
}

macro_rules! impl_number {
    ($($ty:ty),*) => {$(
        impl Number for $ty {
            const BITS: u32 = <$ty>::BITS;
            fn truncate(n: u128) -> Self {
                n as $ty
            }
            fn from_le_slice(bytes: &[u8]) -> Self {
                <$ty>::from_le_bytes(bytes.try_into().unwrap())
            }
            fn write_be(self, out: &mut [u8]) {
                out.copy_from_slice(&self.to_be_bytes());
            }
            fn read_be(bytes: &[u8]) -> Self {
                <$ty>::from_be_bytes(bytes.try_into().unwrap())
            }
        }
    )*};
}

impl_number!(u8, u16, u32, u64, u128, usize);

/// A batch of numbers of the distribution `dist`, always the same one.
pub fn numbers<T: Number>(dist: &str) -> Vec<T> {
    let mut rng = StdRng::seed_from_u64(0xB0B1);
    (0..BATCH)
        .map(|_| {
            let bits: u128 = rng.random();
            let n = match dist {
                "micro" => bits % 50,
                "tiny" => bits % 248,
                "small" => bits % 16_512_u128.min(1 << T::BITS.min(127)),
                "mixed" => (bits >> (128 - T::BITS)) >> rng.random_range(0..T::BITS),
                "uniform" => bits >> (128 - T::BITS),
                _ => unreachable!("unknown distribution {dist}"),
            };
            T::truncate(n)
        })
        .collect()
}

/// One of the real-life files of `data/`, made by `examples/format_data.rs`
/// from the readings of a temperature server.
pub trait Dataset {
    /// The type its numbers are stored as.
    type Num: Number;
    /// The file is `data/{NAME}.bin.zst`.
    const NAME: &str;
}

/// The time of every reading, in microseconds since the Unix epoch, in the
/// order the server received them.
pub struct Timestamps;

impl Dataset for Timestamps {
    type Num = u64;
    const NAME: &str = "timestamps";
}

/// The temperature of every successful reading, in tenths of a degree.
pub struct Temperatures;

impl Dataset for Temperatures {
    type Num = u16;
    const NAME: &str = "temperatures";
}

/// The humidity of every successful reading, in tenths of a percent.
pub struct Humidities;

impl Dataset for Humidities {
    type Num = u16;
    const NAME: &str = "humidities";
}

/// Every number of the dataset `D`, in the order of its file.
/// We allocate everything all at once in RAM to be sure we don't add noise to the benchmark
pub fn real_numbers<D: Dataset>() -> Vec<D::Num> {
    let path = format!("{}/data/{}.bin.zst", env!("CARGO_MANIFEST_DIR"), D::NAME);
    let file = std::fs::File::open(&path).unwrap_or_else(|e| panic!("can't open {path}: {e}"));
    let bytes = zstd::decode_all(file).unwrap();
    let chunks = bytes.chunks_exact(size_of::<D::Num>());
    assert!(chunks.remainder().is_empty(), "{path} is truncated");
    chunks.map(D::Num::from_le_slice).collect()
}
