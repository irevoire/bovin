//! Wall-clock time, with divan. Run with `cargo bench --bench divan`, add
//! `-- <filter>` for a subset.
//!
//! - `single`: one number, for each length it takes once encoded. Shows how
//!   the cost grows with the length.
//! - `stream`: a batch of numbers written one after the other, then read back,
//!   for each type and distribution. Closer to building and reading keys.
//! - `bijou`: the same batches with [bijoux](https://docs.rs/bijoux), another
//!   ordered varint. Its formats differ for each type, so the sizes do too:
//!   they're printed before the benchmarks. It has no format for `u8` and
//!   `u16`: they're written as a `u32`, like a user of bijou would do.
//! - `baseline`: the same batches as fixed-width big-endian `u64`s, the
//!   fastest ordered encoding, which doesn't compress anything.
//! - `real`: every number of the real-life files of `data/` (see
//!   `examples/format_data.rs`), written in order then read back, with
//!   bovin, bijou and the fixed-width baseline of their own type.

mod common;

use common::*;
use divan::{Bencher, black_box, counter::ItemsCount};

fn main() {
    print_sizes();
    divan::main();
}

/// The average bytes per number of each crate, for the batches the `stream`
/// and `bijou` benchmarks use.
fn print_sizes() {
    fn row<T: Bijou>(ty: &str) {
        for dist in DISTS {
            let numbers = numbers::<T>(dist);
            let bovin: usize = numbers.iter().map(|&n| bovin::encoded_len(n)).sum();
            let bijou: usize = numbers
                .iter()
                .map(|&n| bijoux::Encode::encoded_len(T::As::from(n)))
                .sum();
            let avg = |total: usize| total as f64 / numbers.len() as f64;
            println!("{ty:<6}{dist:<9}{:>8.2}{:>8.2}", avg(bovin), avg(bijou));
        }
    }
    println!(
        "Average bytes per number\n{:<15}{:>8}{:>8}",
        "", "bovin", "bijou"
    );
    row::<u8>("u8");
    row::<u16>("u16");
    row::<u32>("u32");
    row::<u64>("u64");
    row::<u128>("u128");

    fn real<D: Dataset<Num: Bijou>>() {
        let numbers = real_numbers::<D>();
        let bovin: usize = numbers.iter().map(|&n| bovin::encoded_len(n)).sum();
        let bijou: usize = numbers
            .iter()
            .map(|&n| bijoux::Encode::encoded_len(<D::Num as Bijou>::As::from(n)))
            .sum();
        let avg = |total: usize| total as f64 / numbers.len() as f64;
        println!("{:<15}{:>8.2}{:>8.2}", D::NAME, avg(bovin), avg(bijou));
    }
    real::<Timestamps>();
    real::<Temperatures>();
    real::<Humidities>();
    println!();
}

/// The type bijou writes each of ours as: itself, or a `u32` for the types
/// it has no format for.
trait Bijou: Number + TryFrom<Self::As, Error: core::fmt::Debug> {
    type As: bijoux::Encode + bijoux::Decode<Error: core::fmt::Debug> + From<Self>;
}

impl Bijou for u8 {
    type As = u32;
}

impl Bijou for u16 {
    type As = u32;
}

impl Bijou for u32 {
    type As = u32;
}

impl Bijou for u64 {
    type As = u64;
}

impl Bijou for u128 {
    type As = u128;
}

/// One number, for each length it takes once encoded.
mod single {
    use super::*;

    #[divan::bench(args = U64_LENS)]
    fn encode_into(bencher: Bencher, len: usize) {
        let n = first_of_len(len);
        let mut buf = [0; bovin::MAX_LEN];
        bencher.bench_local(|| bovin::encode_into(black_box(n), black_box(&mut buf)));
    }

    #[divan::bench(args = U64_LENS)]
    fn encode_to_vec(bencher: Bencher, len: usize) {
        let n = first_of_len(len);
        bencher.bench_local(|| bovin::encode_to_vec(black_box(n)));
    }

    #[divan::bench(args = U64_LENS)]
    fn decode(bencher: Bencher, len: usize) {
        let bytes = bovin::encode_to_vec(first_of_len(len));
        bencher.bench_local(|| bovin::decode::<u64>(black_box(&bytes)));
    }

    #[divan::bench(args = U64_LENS)]
    fn encoded_len(bencher: Bencher, len: usize) {
        let n = first_of_len(len);
        bencher.bench_local(|| bovin::encoded_len(black_box(n)));
    }
}

/// Batches of numbers written one after the other, then read back.
mod stream {
    use super::*;

    #[divan::bench(types = [u8, u16, u32, u64, u128, usize], args = DISTS)]
    fn encode<T: Number>(bencher: Bencher, dist: &str) {
        let numbers = numbers::<T>(dist);
        let mut out = vec![u8::MAX; BATCH * bovin::MAX_LEN];
        bencher.counter(ItemsCount::new(BATCH)).bench_local(|| {
            let mut pos = 0;
            for &n in black_box(&numbers) {
                pos += bovin::encode_into(n, &mut out[pos..]).unwrap();
            }
            black_box(&out);
            pos
        });
    }

    #[divan::bench(types = [u8, u16, u32, u64, u128, usize], args = DISTS)]
    fn encode_extend<T: Number>(bencher: Bencher, dist: &str) {
        let numbers = numbers::<T>(dist);
        // Enough room for the whole batch: it never reallocates
        let mut out = Vec::with_capacity(BATCH * bovin::MAX_LEN);
        bencher.counter(ItemsCount::new(BATCH)).bench_local(|| {
            out.clear();
            for &n in black_box(&numbers) {
                bovin::encode_extend_vec(n, &mut out);
            }
            black_box(&out);
            out.len()
        });
    }

    #[divan::bench(types = [u8, u16, u32, u64, u128, usize], args = DISTS)]
    fn decode<T: Number>(bencher: Bencher, dist: &str) {
        let bytes: Vec<u8> = numbers::<T>(dist)
            .into_iter()
            .flat_map(bovin::encode_to_vec)
            .collect();
        bencher.counter(ItemsCount::new(BATCH)).bench_local(|| {
            let mut rest = black_box(&bytes[..]);
            while !rest.is_empty() {
                let (n, len) = bovin::decode::<T>(rest).unwrap();
                black_box(n);
                rest = &rest[len..];
            }
        });
    }
}

/// The same batches with bijou: written with `encoded_bytes`, its encoding
/// without allocation, in the same kind of buffer as bovin.
mod bijou {
    use super::*;

    #[divan::bench(types = [u8, u16, u32, u64, u128], args = DISTS)]
    fn encode<T: Bijou>(bencher: Bencher, dist: &str) {
        let numbers = numbers::<T>(dist);
        let mut out = vec![0; BATCH * bovin::MAX_LEN];
        bencher.counter(ItemsCount::new(BATCH)).bench_local(|| {
            let mut pos = 0;
            for &n in black_box(&numbers) {
                let bytes = bijoux::Encode::encoded_bytes(T::As::from(n));
                let bytes = bytes.as_ref();
                out[pos..pos + bytes.len()].copy_from_slice(bytes);
                pos += bytes.len();
            }
            black_box(&out);
            pos
        });
    }

    #[divan::bench(types = [u8, u16, u32, u64, u128], args = DISTS)]
    fn decode<T: Bijou>(bencher: Bencher, dist: &str) {
        let mut bytes = Vec::new();
        for n in numbers::<T>(dist) {
            bijoux::Encode::encode(T::As::from(n), &mut bytes);
        }
        bencher.counter(ItemsCount::new(BATCH)).bench_local(|| {
            let mut rest = black_box(&bytes[..]);
            while !rest.is_empty() {
                let (n, len) = <T::As as bijoux::Decode>::decode(rest).unwrap();
                black_box(T::try_from(n).unwrap());
                rest = &rest[len..];
            }
        });
    }
}

/// The same `u64` batches as fixed-width big-endian numbers.
mod baseline {
    use super::*;

    #[divan::bench(args = DISTS)]
    fn encode(bencher: Bencher, dist: &str) {
        let numbers = numbers::<u64>(dist);
        let mut out = vec![u8::MAX; BATCH * 8];
        bencher.counter(ItemsCount::new(BATCH)).bench_local(|| {
            for (chunk, &n) in out
                .as_chunks_mut::<8>()
                .0
                .iter_mut()
                .zip(black_box(&numbers))
            {
                *chunk = n.to_be_bytes();
            }
            black_box(&out);
        });
    }

    #[divan::bench(args = DISTS)]
    fn decode(bencher: Bencher, dist: &str) {
        let bytes: Vec<u8> = numbers::<u64>(dist)
            .into_iter()
            .flat_map(u64::to_be_bytes)
            .collect();
        bencher.counter(ItemsCount::new(BATCH)).bench_local(|| {
            for &chunk in black_box(&bytes).as_chunks::<8>().0 {
                black_box(u64::from_be_bytes(chunk));
            }
        });
    }
}

/// Every number of the real-life files, written in order then read back.
mod real {
    use super::*;

    #[divan::bench(types = [Timestamps, Temperatures, Humidities])]
    fn encode<D: Dataset>(bencher: Bencher) {
        let numbers = real_numbers::<D>();
        let mut out = vec![u8::MAX; numbers.len() * bovin::MAX_LEN];
        bencher
            .counter(ItemsCount::new(numbers.len()))
            .bench_local(|| {
                let mut pos = 0;
                for &n in black_box(&numbers) {
                    pos += bovin::encode_into(n, &mut out[pos..]).unwrap();
                }
                black_box(&out);
                pos
            });
    }

    #[divan::bench(types = [Timestamps, Temperatures, Humidities])]
    fn decode<D: Dataset>(bencher: Bencher) {
        let numbers = real_numbers::<D>();
        let mut bytes = Vec::new();
        for &n in &numbers {
            bovin::encode_extend_vec(n, &mut bytes);
        }
        bencher
            .counter(ItemsCount::new(numbers.len()))
            .bench_local(|| {
                let mut rest = black_box(&bytes[..]);
                while !rest.is_empty() {
                    let (n, len) = bovin::decode::<D::Num>(rest).unwrap();
                    black_box(n);
                    rest = &rest[len..];
                }
            });
    }

    #[divan::bench(types = [Timestamps, Temperatures, Humidities])]
    fn bijou_encode<D: Dataset<Num: Bijou>>(bencher: Bencher) {
        let numbers = real_numbers::<D>();
        let mut out = vec![0; numbers.len() * bovin::MAX_LEN];
        bencher
            .counter(ItemsCount::new(numbers.len()))
            .bench_local(|| {
                let mut pos = 0;
                for &n in black_box(&numbers) {
                    let bytes = bijoux::Encode::encoded_bytes(<D::Num as Bijou>::As::from(n));
                    let bytes = bytes.as_ref();
                    out[pos..pos + bytes.len()].copy_from_slice(bytes);
                    pos += bytes.len();
                }
                black_box(&out);
                pos
            });
    }

    #[divan::bench(types = [Timestamps, Temperatures, Humidities])]
    fn bijou_decode<D: Dataset<Num: Bijou>>(bencher: Bencher) {
        let numbers = real_numbers::<D>();
        let mut bytes = Vec::new();
        for &n in &numbers {
            bijoux::Encode::encode(<D::Num as Bijou>::As::from(n), &mut bytes);
        }
        bencher
            .counter(ItemsCount::new(numbers.len()))
            .bench_local(|| {
                let mut rest = black_box(&bytes[..]);
                while !rest.is_empty() {
                    let (n, len) = <<D::Num as Bijou>::As as bijoux::Decode>::decode(rest).unwrap();
                    black_box(D::Num::try_from(n).unwrap());
                    rest = &rest[len..];
                }
            });
    }

    #[divan::bench(types = [Timestamps, Temperatures, Humidities])]
    fn baseline_encode<D: Dataset>(bencher: Bencher) {
        let numbers = real_numbers::<D>();
        let size = size_of::<D::Num>();
        let mut out = vec![u8::MAX; numbers.len() * size];
        bencher
            .counter(ItemsCount::new(numbers.len()))
            .bench_local(|| {
                for (chunk, &n) in out.chunks_exact_mut(size).zip(black_box(&numbers)) {
                    n.write_be(chunk);
                }
                black_box(&out);
            });
    }

    #[divan::bench(types = [Timestamps, Temperatures, Humidities])]
    fn baseline_decode<D: Dataset>(bencher: Bencher) {
        let numbers = real_numbers::<D>();
        let size = size_of::<D::Num>();
        let mut bytes = vec![0; numbers.len() * size];
        for (chunk, &n) in bytes.chunks_exact_mut(size).zip(&numbers) {
            n.write_be(chunk);
        }
        bencher
            .counter(ItemsCount::new(numbers.len()))
            .bench_local(|| {
                for chunk in black_box(&bytes).chunks_exact(size) {
                    black_box(D::Num::read_be(chunk));
                }
            });
    }
}
