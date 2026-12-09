//! Instructions, cache and branch counts, with gungraun under Valgrind.
//! Needs Valgrind, and the runner of the same version as the `gungraun`
//! dev-dependency: `cargo install gungraun-runner --version 0.20.1`.
//! Run with `cargo bench --bench gungraun`, add `-- '*real*'` (a wildcard
//! pattern) for a subset.
//!
//! Same benchmarks as the divan ones:
//! - `single`: one number, for each length it takes once encoded.
//! - `stream`: a batch of numbers written one after the other, then read back.
//! - `real`: every number of the real-life files of `data/`, written in order
//!   then read back. Millions of numbers: slow under Valgrind.

mod common;

use std::hint::black_box;

use common::*;
use gungraun::prelude::*;

/// The `u64` written on `len` bytes, and a buffer to write it to.
fn number_of_len(len: usize) -> (u64, [u8; bovin::MAX_LEN]) {
    (first_of_len(len), [0; bovin::MAX_LEN])
}

/// The bytes of the `u64` written on `len` bytes.
fn bytes_of_len(len: usize) -> Vec<u8> {
    bovin::encode_to_vec(first_of_len(len))
}

#[library_benchmark]
#[bench::bytes_1(args = (1), setup = number_of_len)]
#[bench::bytes_2(args = (2), setup = number_of_len)]
#[bench::bytes_3(args = (3), setup = number_of_len)]
#[bench::bytes_5(args = (5), setup = number_of_len)]
#[bench::bytes_6(args = (6), setup = number_of_len)]
#[bench::bytes_8(args = (8), setup = number_of_len)]
#[bench::bytes_9(args = (9), setup = number_of_len)]
fn encode_into((n, mut buf): (u64, [u8; bovin::MAX_LEN])) -> usize {
    black_box(bovin::encode_into(black_box(n), black_box(&mut buf)).unwrap())
}

#[library_benchmark]
#[bench::bytes_1(args = (1), setup = bytes_of_len)]
#[bench::bytes_2(args = (2), setup = bytes_of_len)]
#[bench::bytes_3(args = (3), setup = bytes_of_len)]
#[bench::bytes_5(args = (5), setup = bytes_of_len)]
#[bench::bytes_6(args = (6), setup = bytes_of_len)]
#[bench::bytes_8(args = (8), setup = bytes_of_len)]
#[bench::bytes_9(args = (9), setup = bytes_of_len)]
fn decode(bytes: Vec<u8>) -> (u64, usize) {
    black_box(bovin::decode::<u64>(black_box(&bytes)).unwrap())
}

#[library_benchmark]
#[bench::bytes_1(args = (1), setup = first_of_len)]
#[bench::bytes_2(args = (2), setup = first_of_len)]
#[bench::bytes_3(args = (3), setup = first_of_len)]
#[bench::bytes_5(args = (5), setup = first_of_len)]
#[bench::bytes_6(args = (6), setup = first_of_len)]
#[bench::bytes_8(args = (8), setup = first_of_len)]
#[bench::bytes_9(args = (9), setup = first_of_len)]
fn encoded_len(n: u64) -> usize {
    black_box(bovin::encoded_len(black_box(n)))
}

library_benchmark_group!(
    name = single,
    benchmarks = [encode_into, decode, encoded_len]
);

/// A batch of numbers of the distribution `dist`, and a buffer big enough
/// for all of them.
fn to_encode<T: Number>(dist: &str) -> (Vec<T>, Vec<u8>) {
    (numbers(dist), vec![0; BATCH * bovin::MAX_LEN])
}

/// A batch of numbers of the distribution `dist`, written one after the other.
fn to_decode<T: Number>(dist: &str) -> Vec<u8> {
    numbers::<T>(dist)
        .into_iter()
        .flat_map(bovin::encode_to_vec)
        .collect()
}

fn encode_all<T: Number>(numbers: &[T], out: &mut [u8]) -> usize {
    let mut pos = 0;
    for &n in numbers {
        pos += bovin::encode_into(n, &mut out[pos..]).unwrap();
    }
    pos
}

/// A batch of numbers of the distribution `dist`, and an empty `Vec` with
/// enough room for all of them: it never reallocates.
fn to_extend<T: Number>(dist: &str) -> (Vec<T>, Vec<u8>) {
    (numbers(dist), Vec::with_capacity(BATCH * bovin::MAX_LEN))
}

fn extend_all<T: Number>(numbers: &[T], out: &mut Vec<u8>) -> usize {
    for &n in numbers {
        bovin::encode_extend_vec(n, out);
    }
    out.len()
}

fn decode_all<T: Number>(mut bytes: &[u8]) {
    while !bytes.is_empty() {
        let (n, len) = bovin::decode::<T>(bytes).unwrap();
        black_box(n);
        bytes = &bytes[len..];
    }
}

/// The `stream` benchmarks of each type: gungraun can't make a benchmark
/// generic, so we write one function per type. No `usize`: it's a `u32` or
/// a `u64`, which are already there.
macro_rules! stream_benches {
    ($($ty:ty => $encode:ident, $extend:ident, $decode:ident;)*) => {$(
        #[library_benchmark]
        #[bench::micro(args = ("micro"), setup = to_encode::<$ty>)]
        #[bench::tiny(args = ("tiny"), setup = to_encode::<$ty>)]
        #[bench::small(args = ("small"), setup = to_encode::<$ty>)]
        #[bench::mixed(args = ("mixed"), setup = to_encode::<$ty>)]
        #[bench::uniform(args = ("uniform"), setup = to_encode::<$ty>)]
        fn $encode((numbers, mut out): (Vec<$ty>, Vec<u8>)) -> usize {
            black_box(encode_all(black_box(&numbers), black_box(&mut out)))
        }

        #[library_benchmark]
        #[bench::micro(args = ("micro"), setup = to_extend::<$ty>)]
        #[bench::tiny(args = ("tiny"), setup = to_extend::<$ty>)]
        #[bench::small(args = ("small"), setup = to_extend::<$ty>)]
        #[bench::mixed(args = ("mixed"), setup = to_extend::<$ty>)]
        #[bench::uniform(args = ("uniform"), setup = to_extend::<$ty>)]
        fn $extend((numbers, mut out): (Vec<$ty>, Vec<u8>)) -> usize {
            black_box(extend_all(black_box(&numbers), black_box(&mut out)))
        }

        #[library_benchmark]
        #[bench::micro(args = ("micro"), setup = to_decode::<$ty>)]
        #[bench::tiny(args = ("tiny"), setup = to_decode::<$ty>)]
        #[bench::small(args = ("small"), setup = to_decode::<$ty>)]
        #[bench::mixed(args = ("mixed"), setup = to_decode::<$ty>)]
        #[bench::uniform(args = ("uniform"), setup = to_decode::<$ty>)]
        fn $decode(bytes: Vec<u8>) {
            decode_all::<$ty>(black_box(&bytes));
        }
    )*};
}

stream_benches! {
    u8 => encode_u8, extend_u8, decode_u8;
    u16 => encode_u16, extend_u16, decode_u16;
    u32 => encode_u32, extend_u32, decode_u32;
    u64 => encode_u64, extend_u64, decode_u64;
    u128 => encode_u128, extend_u128, decode_u128;
}

library_benchmark_group!(
    name = stream,
    benchmarks = [
        encode_u8,
        encode_u16,
        encode_u32,
        encode_u64,
        encode_u128,
        extend_u8,
        extend_u16,
        extend_u32,
        extend_u64,
        extend_u128,
        decode_u8,
        decode_u16,
        decode_u32,
        decode_u64,
        decode_u128
    ]
);

/// Every number of the dataset `D`, and a buffer big enough for all of them.
fn real_to_encode<D: Dataset>() -> (Vec<D::Num>, Vec<u8>) {
    let numbers = real_numbers::<D>();
    let out = vec![0; numbers.len() * bovin::MAX_LEN];
    (numbers, out)
}

/// Every number of the dataset `D`, written one after the other.
fn real_to_decode<D: Dataset>() -> Vec<u8> {
    let mut bytes = Vec::new();
    for n in real_numbers::<D>() {
        bovin::encode_extend_vec(n, &mut bytes);
    }
    bytes
}

/// The `real` benchmarks of each dataset, one function each, like `stream`.
macro_rules! real_benches {
    ($($dataset:ty => $encode:ident, $decode:ident;)*) => {$(
        #[library_benchmark]
        #[bench::all(setup = real_to_encode::<$dataset>)]
        fn $encode((numbers, mut out): (Vec<<$dataset as Dataset>::Num>, Vec<u8>)) -> usize {
            black_box(encode_all(black_box(&numbers), black_box(&mut out)))
        }

        #[library_benchmark]
        #[bench::all(setup = real_to_decode::<$dataset>)]
        fn $decode(bytes: Vec<u8>) {
            decode_all::<<$dataset as Dataset>::Num>(black_box(&bytes));
        }
    )*};
}

real_benches! {
    Timestamps => encode_timestamps, decode_timestamps;
    Temperatures => encode_temperatures, decode_temperatures;
    Humidities => encode_humidities, decode_humidities;
}

library_benchmark_group!(
    name = real,
    benchmarks = [
        encode_timestamps,
        encode_temperatures,
        encode_humidities,
        decode_timestamps,
        decode_temperatures,
        decode_humidities
    ]
);

main!(library_benchmark_groups = single, stream, real);
