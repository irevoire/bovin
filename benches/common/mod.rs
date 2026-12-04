//! All the code shared between both benchmarks.

#![allow(dead_code)]

use rand::{RngExt, SeedableRng, rngs::StdRng};

/// The lengths a `u64` takes, in bytes.
pub const U64_LENS: [usize; 10] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];

/// The first number written on `len` bytes.
pub fn first_of_len(len: usize) -> u64 {
    (1..len).map(|k| 1_u64 << (7 * k)).sum()
}

/// How many numbers a batch holds.
pub const BATCH: usize = 4096;

/// - `micro`: below 50, on 1 byte for both, like flags, enums and small
///   counts.
/// - `tiny`: up to 247, on 1 byte for bijou and 1 or 2 bytes for bovin.
/// - `small`: below 16 512, on 1 or 2 bytes, like most ids and counters.
/// - `mixed`: as many numbers of each bit length, so every encoded length.
/// - `uniform`: uniform over the whole type, so mostly the longest lengths.
pub const DISTS: [&str; 5] = ["micro", "tiny", "small", "mixed", "uniform"];

/// The types we benchmark, and how to make one from random bits.
pub trait Number: bovin::Unsigned + Send + Sync {
    const BITS: u32;
    fn truncate(n: u128) -> Self;
}

macro_rules! impl_number {
    ($($ty:ty),*) => {$(
        impl Number for $ty {
            const BITS: u32 = <$ty>::BITS;
            fn truncate(n: u128) -> Self {
                n as $ty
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
