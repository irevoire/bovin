# Bovin 🐮

**B**yte-**O**rdered **V**ar**IN**ts: unsigned integers written on as few
bytes as possible, whose bytes sort like the numbers:
For all X and Y where X < Y, bovin(X) < bovin(Y) in lexicographic order.

That's typically useful when storing numbers as keys in a kv-store like [`fiole`](https://docs.rs/fiole).

```rust
let small = bovin::encode_to_vec(42_u64);
let big = bovin::encode_to_vec(300_u64);
assert_eq!(small, [42]);
assert_eq!(big, [0b1110_0000, 0b0100_1100]);
assert!(small < big);

// Decoding says how many bytes the number took
let mut key = big;
key.extend_from_slice(b"kefir");
let (n, len) = bovin::decode::<u64>(&key).unwrap();
assert_eq!((n, &key[len..]), (300, &b"kefir"[..]));
```

Bovin can be used in a `no_std` context.
`encode_to_vec` needs the `alloc` feature, enabled by
default. Without an allocator you can use `encode_into` and a buffer of
`bovin::MAX_LEN` bytes.

# Features

- The number are **ordered**, that's the most important property for me as
  they're used as keys I'll iterate on in [`fiole`](https://docs.rs/fiole).
- The format knows its size at all time which means it can be followed by
  something else immediately and will be able to sort and deserialize properly.
- All numbers are unique. There is no two representation of the same number
  which also guarantee that using the numbers as keys in a kv-store is safe.
  You'll never find two keys for the same value.
- The encoded format is always the same whatever type you're using, that's
  also really important as we don't want to re-index a database when a key
  gets too big and needs more room. (that's why we're using varints after all)
- The name is really cool 🐮
- It's pretty fast and compresses fairly well

# Comparison with others

This part is my take on the differences between bovin and other formats, it
was not reviewed by anyone else than me and may be wrong, or oriented,
let me know if I should edit something.

Also I want to say here that [`bijou`](https://docs.rs/bijoux) was a big inspiration
for me, I consider it the best varint crate out there and will probably use it
for some stuff internally.

- [`leb128`](https://docs.rs/leb128/): It's the only one I knew of before looking
  into this subject. It's bytes are not ordered and it tends to be slow.
- [`bijou`](https://docs.rs/bijoux): It's optimized for random numbers and not the
  specific range I was looking at.
  Also I don't like the fact that the format changes depending on your type, e.g.,
  `xxx_u8` != `xxx_u128` once encoded.
  It's a huge footgun when working with databases IMO. I don't want to re-index
  my whole database because an ID became too large or somethin'.
  Finally, bijou does support negative numbers which is not the case of bovin (yet?).

# When to use it

In the end you should never forget that variable int formats adds overhead compared
to storing normal ints.
A value fitting on a `u16` takes at most 3 bytes instead of 2, a `u32` 5, a `u64` 9
and a `u128` 17 so there is a real cost to using bovin.
It's also way slower at encoding and decoding integers than the number in its native
format.
You should avoid it as much as possible. The only sensible use-case I can think
of is, if you're storing a lot of individual keys in a kv-store.
But once you start storing more than one number you should really think of
another format, here are the ones I like and recommend:
- [`roaring`](https://docs.rs/roaring) for large sets of `u32` that don't
  follow any pattern, it loses the order of the numbers but lets you do
  set operations.
- [`bitpacking`](https://docs.rs/bitpacking/latest/bitpacking/) to delta
  compress many integers, it requires the numbers to be sorted ahead of time.  
- [`pcodec`](https://docs.rs/pco/latest/pco/) is the best solution if you
  must maintain the order of the numbers you're storing.

# Performances

Once again, big shoutout to [`bijou`](https://docs.rs/bijou) as I used their
code to create the following charts:

![Encoding performances](https://raw.githubusercontent.com/irevoire/bovin/main/assets/encode_bar.svg)
![Decoding performances](https://raw.githubusercontent.com/irevoire/bovin/main/assets/decode_bar.svg)

# The format

The first byte says how many more bytes we need to encode the number.
Below `224`/`0b1110_0000`/`0xE0` we're just storing the number as-is on a
single byte.
Once we reach `0b1110_0000` we're using the first three bits (`111`) as a tag
that tells us the number is going to be on multiple bytes.
The immediate next two bits are used to specify the number of bytes coming after:
- `00` => We must read 1 additional byte and have 11 bits available to store the number (224 ..= 2 271)
- `01` => We must read 2 additional bytes which gives us 19 bits available for the number (2 272 ..= 526 559)
- `10` => We must read 4 additional bytes which gives us 35 bits available for the number
- `11` => The number is even longer, see below

And after this point, we're using (again) `11` as a tag which tells us the next
two bits will be used (again) to specify the next number of bytes coming up:
- `00` => 5 additional bytes
- `01` => 7 additional bytes
- `10` => 8 additional bytes
- `11` => 16 additional bytes

Each time we increase the number of bytes we'll be reading, the payload starts
counting from the first number the previous lengths can't hold.
For example, if I need two bytes to hold my value it means we've exceeded `223`,
thus, the payload holds the value minus `224`, and we must add `224` back to
retrieve the original value.
That way every number has a single encoding: `0` can only be written as
`00000000`.

For example:

- `00000000` => 0
- `11011111` => 223
- `11100000 00000000` => 224
- `11100000 01001100` => 300
- `11100111 11111111` => 2 271
- `11101000 00000000 00000000` => 2 272

| total len | layout (x = payload bits) | bits available | numbers stored |
| --------- | ------------------------- | -------------- | -------------- |
| 1         | `00000000 ..= 11011111`   | ~7.8           | `0 ..= 223` |
| 2         | `11100xxx xxxxxxxx`       | 11             | `224 ..= 2 271` |
| 3         | `11101xxx xxxxxxxx ×2`    | 19             | `2 272 ..= 526 559` |
| 5         | `11110xxx xxxxxxxx ×4`    | 35             | `526 560 ..= 34 360 264 927` |
| 6         | `1111100x xxxxxxxx ×5`    | 41             | `34 360 264 928 ..= 2 233 383 520 479` |
| 8         | `1111101x xxxxxxxx ×7`    | 57             | `2 233 383 520 480 ..= 144 117 421 459 376 351` |
| 9         | `1111110x xxxxxxxx ×8`    | 65             | `144 117 421 459 376 352 ..=`, covers `u64::MAX` |
| 17        | `1111111x xxxxxxxx ×16`   | 129            | `37 037 605 568 878 479 584 ..=`, covers `u128::MAX` |

If you compare these ranges of numbers to [`bijou`](https://docs.rs/bijoux) for example you'll notice that
everything is slightly off but with no clear win.
The reason why I chose these length indexes is by looking at the kind of stuff
I was actually storing in my databases.
Here's a bunch of use-cases I uses it for:
- Enum discriminant: Generally smaller than 10, can sometimes reach in the
   dozens but very rarely more than that
- Temperatures to the tenth of a degree: Between 10 and 400, mostly around 200 
- Relative humidity to the tenth of a percent: Between 0 and 1000
- Music duration in s: Between 50 and 2000
- Prices: Usually in the hundreds, can reach a few thousands depending on the e-commerce
- Timestamp in s: Between `943_920_000` and `1_543_920_000` 
- Timestamp in us: Same number ×10⁶   

That's the ranges of numbers I tried to optimize for.

