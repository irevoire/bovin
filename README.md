# Bovin

**B**yte-**O**rdered **V**ar**IN**ts: unsigned integers written on as few
bytes as possible, whose bytes sort like the numbers:
For all X and Y where X < Y, bovin(X) < bovin(Y) in lexicographic order.

That's typically useful when you want to use small keys to store in a kv-store like [`fiole`](https://docs.rs/fiole).
Bovin's encoded numbers knows where they ends, so they never read more bytes than needed.

```rust
let small = bovin::encode_to_vec(42_u64);
let big = bovin::encode_to_vec(300_u64);
assert_eq!(small, [42]);
assert_eq!(big, [0b1000_0000, 0b1010_1100]);
assert!(small < big);

// Decoding says how many bytes the number took
let mut key = big;
key.extend_from_slice(b"kefir");
let (n, len) = bovin::decode::<u64>(&key).unwrap();
assert_eq!((n, &key[len..]), (300, &b"kefir"[..]));
```

Bovin is `no_std`. `encode_to_vec` needs the `alloc` feature, enabled by
default; without an allocator, use `encode_into` and a buffer of
`bovin::MAX_LEN` bytes.

# The format

A number written on `len` bytes starts with `len - 1` bits set to `1`, then
a `0`, then `7 × len` bits. Those bits don't hold the number directly
but its distance to the first number written on `len` bytes:


- `00000000` => 0
- `00000001` => 1
- `00000010` => 2
- `01111111` => 127
- `10000000 00000000` => 128
- `10000000 00000001` => 129
- `10111111 11111111` => 16 511
- `11000000 00000000 00000000` => 16 512
- etc

Genrally speaking, that's the format:

```text
len  layout (x = payload bits, big-endian)   bits   numbers
 1   0xxxxxxx                                  7    0 ..= 127
 2   10xxxxxx xxxxxxxx                        14    128 ..= 16 511
 3   110xxxxx xxxxxxxx xxxxxxxx               21    16 512 ..= 2 113 663
 …
 8   11111110 xxxxxxxx ×7                     56
 9   11111111 0xxxxxxx xxxxxxxx ×7            63    the marker continues
10   11111111 10xxxxxx xxxxxxxx ×8            70    on the next byte
19   11111111 11111111 110xxxxx xxxxxxxx ×16 133
```

A `u16` takes at most 3 bytes, a `u32` 5, a `u64` 10 and a `u128` 19 so
there is a real cost to using bovin. You should avoid it if you roughly
know the size of the thing you're storing.
