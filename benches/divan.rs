//! Wall-clock time, with divan. Run with `cargo bench --bench divan`, add
//! `-- <filter>` for a subset.
//!
//! - `single`: one number, for each length it takes once encoded. Shows how
//!   the cost grows with the length.
//! - `stream`: a batch of numbers written one after the other, then read back,
//!   for each type and distribution. Closer to building and reading keys.
//! - `baseline`: the same batches as fixed-width big-endian `u64`s, the
//!   fastest ordered encoding, which doesn't compress anything.

mod common;

use common::*;
use divan::{Bencher, black_box, counter::ItemsCount};

fn main() {
    divan::main();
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
