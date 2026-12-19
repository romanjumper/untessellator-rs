//! The core's hash maps and sets: std's, on a fixed hasher made for the keys the core uses.
//!
//! std's own hasher (SipHash with keys drawn from the system on each run) costs more than these keys need, and its
//! keys change the maps' order from run to run, and with it the work a run does. This one starts from zero and
//! mixes each 8-byte word of a key in by a folded multiply: the state xored with the word, times 2^64 over the
//! golden ratio, the 128-bit product's two halves xored. Each half carries the bits the other lacks, so every bit of
//! the result depends on every bit of the word, at either end of it. That matters here: the f64 bits of a
//! coordinate read from single precision end in 29 zero bits, a round coordinate (a multiple of 0.5) has its bits in
//! the top few, and a small or negative integer in the bottom few or everywhere. A map takes its bucket from the low
//! bits of the hash and a tag for the bucket's slots from the top 7: both spread over these keys as over random
//! ones (the tests below).
//!
//! What is given up: random keys keep input crafted so that many keys share a bucket from making a map slow.
//! With a fixed hasher such input slows the work down; it does not change the answer, and the watch still stops the
//! run at its next ask. The maps' order is the same on every run, but the order is not an output: no result may
//! depend on it.

use std::hash::{BuildHasherDefault, Hasher};

/// The maps' hasher, as a map's third type parameter: each map makes its own [`Folding`], from zero.
pub type Fixed = BuildHasherDefault<Folding>;

/// std's map on the [`Fixed`] hasher. Make one with `HashMap::default()` (`new` is the random-keyed map's).
#[allow(clippy::disallowed_types)] // the one place std's map is named: on this hasher
pub type HashMap<K, V> = std::collections::HashMap<K, V, Fixed>;

/// std's set on the [`Fixed`] hasher. Make one with `HashSet::default()`, or collect into it.
#[allow(clippy::disallowed_types)] // the one place std's set is named: on this hasher
pub type HashSet<K> = std::collections::HashSet<K, Fixed>;

/// 2^64 over the golden ratio, odd: its multiples are spread as evenly as any over the 64-bit words.
const MIX: u64 = 0x9e37_79b9_7f4a_7c15;

/// The hasher's state: each word folded in by [`Folding::add`]; `finish` returns the state as it is.
#[derive(Clone, Copy, Debug, Default)]
pub struct Folding(u64);

impl Folding {
    #[inline]
    fn add(&mut self, word: u64) {
        let m = u128::from(self.0 ^ word).wrapping_mul(u128::from(MIX));
        self.0 = (m as u64) ^ ((m >> 64) as u64);
    }
}

impl Hasher for Folding {
    /// Bytes as little-endian 8-byte words, the last one padded with zeros (std's slices write their length first).
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for &w in words {
            self.add(u64::from_le_bytes(w));
        }
        if !rest.is_empty() {
            let mut w = [0u8; 8];
            for (d, s) in w.iter_mut().zip(rest) {
                *d = *s;
            }
            self.add(u64::from_le_bytes(w));
        }
    }
    #[inline]
    fn write_u8(&mut self, x: u8) {
        self.add(u64::from(x));
    }
    #[inline]
    fn write_u16(&mut self, x: u16) {
        self.add(u64::from(x));
    }
    #[inline]
    fn write_u32(&mut self, x: u32) {
        self.add(u64::from(x));
    }
    #[inline]
    fn write_u64(&mut self, x: u64) {
        self.add(x);
    }
    #[inline]
    fn write_usize(&mut self, x: usize) {
        self.add(x as u64);
    }
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::super::mesh::exact_key;
    use super::*;
    use std::hash::{BuildHasher, Hash};

    /// splitmix64: the same coordinates on every run
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }
        /// in [-r, r)
        fn within(&mut self, r: f64) -> f64 {
            ((self.next() >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0) * r
        }
    }

    /// n cells of a cube of them about the origin, row by row
    fn lattice(n: usize) -> impl Iterator<Item = [i64; 3]> {
        let side = (n as f64).cbrt().ceil() as i64;
        (0..n as i64).map(move |i| [i % side - side / 2, (i / side) % side - side / 2, i / (side * side) - side / 2])
    }
    fn f32_points(n: usize, seed: u64) -> Vec<[u64; 3]> {
        let mut r = Rng(seed);
        (0..n).map(|_| exact_key([0; 3].map(|_: u8| r.within(100.0) as f32 as f64))).collect()
    }
    fn grid_points(n: usize, step: f64) -> Vec<[u64; 3]> {
        lattice(n).map(|c| exact_key(c.map(|v| v as f64 * step))).collect()
    }
    /// the edges of a strip of triangles over a square grid of vertices: across, along and diagonal
    fn edges(n: usize) -> Vec<(u32, u32)> {
        let w = ((n / 3) as f64).sqrt() as u32 + 2;
        (0..).flat_map(|i: u32| [(i, i + 1), (i, i + w), (i, i + w + 1)]).take(n).collect()
    }

    fn hashes<T: Hash>(keys: &[T]) -> Vec<u64> {
        keys.iter().map(|k| Fixed::default().hash_one(k)).collect()
    }

    /// The key shapes the core's maps use, n keys of each, all different.
    fn shapes(n: usize) -> Vec<(&'static str, Vec<u64>)> {
        let mut r = Rng(3);
        let next_x = |p: [u64; 3], d: f64| exact_key([f64::from_bits(p[0]) + d, f64::from_bits(p[1]), f64::from_bits(p[2])]);
        let f32_pairs: Vec<_> = f32_points(n + 1, 2).windows(2).map(|w| [w[0], w[1]]).collect();
        let half_pairs: Vec<_> = grid_points(n, 0.5).into_iter().map(|p| [p, next_x(p, 0.5)]).collect();
        let milli_pairs: Vec<_> = grid_points(n, 0.001).into_iter().map(|p| [p, next_x(p, 0.001)]).collect();
        let welded: Vec<[i64; 3]> = (0..n).map(|_| [0; 3].map(|_: u8| (r.within(1e6) + 0.5).floor() as i64)).collect();
        let small: Vec<[u32; 3]> = lattice(n).map(|c| c.map(|v| (v + n as i64) as u32 % 1_000)).collect();
        let corners: Vec<[u32; 3]> = edges(n).into_iter().map(|(a, b)| [a, b, b + 1]).collect();
        vec![
            ("vertices from f32 coordinates", hashes(&f32_points(n, 1))),
            ("vertices on a 0.5 grid", hashes(&grid_points(n, 0.5))),
            ("vertices on a 0.001 grid", hashes(&grid_points(n, 0.001))),
            ("pairs of f32 vertices", hashes(&f32_pairs)),
            ("pairs of 0.5 grid vertices", hashes(&half_pairs)),
            ("pairs of 0.001 grid vertices", hashes(&milli_pairs)),
            ("sequential usize", hashes(&(0..n).collect::<Vec<_>>())),
            ("sequential i64", hashes(&(0..n as i64).collect::<Vec<_>>())),
            ("(u32, u32) edges", hashes(&edges(n))),
            ("(usize, usize) edges", hashes(&edges(n).into_iter().map(|(a, b)| (a as usize, b as usize)).collect::<Vec<_>>())),
            ("[i64; 3] cells about the origin", hashes(&lattice(n).collect::<Vec<_>>())),
            ("[i64; 3] cells of welded vertices", hashes(&welded)),
            ("[u32; 3] cells of small values", hashes(&small)),
            ("[u32; 3] facet corners", hashes(&corners)),
        ]
    }

    /// The buckets of a map holding n keys: a power of two, at most 7/8 full.
    fn buckets(n: usize) -> u64 {
        let mut b = 1;
        while b * 7 / 8 < n as u64 {
            b *= 2;
        }
        b
    }
    /// The different values among some below `cells`.
    fn distinct(v: impl Iterator<Item = u64>, cells: u64) -> f64 {
        let mut seen = vec![0u64; cells.div_ceil(64) as usize];
        for x in v {
            seen[(x / 64) as usize] |= 1 << (x % 64);
        }
        seen.iter().map(|w| w.count_ones() as f64).sum()
    }
    /// The cells n uniform draws hit, on average.
    fn uniform(n: usize, cells: f64) -> f64 {
        cells * (1.0 - (n as f64 * (-1.0 / cells).ln_1p()).exp())
    }

    /// For n keys of each shape: the start buckets they take, the tags (top 7 bits) they have, and the pairs of
    /// bucket and tag (of the keys in the first 65536 buckets) each at least 90% of what a uniform hash gives.
    fn spread(n: usize) {
        let b = buckets(n);
        for (shape, h) in shapes(n) {
            assert_eq!(h.len(), n, "{shape}");
            let starts = distinct(h.iter().map(|x| x & (b - 1)), b) / uniform(n, b as f64);
            let tags = distinct(h.iter().map(|x| x >> 57), 128) / uniform(n, 128.0);
            // the pairs of bucket and tag in the first buckets only, so that their count fits a cache
            let first = b.min(1 << 16);
            let some: Vec<u64> = h.iter().map(|x| x & (b - 1)).zip(&h).filter(|p| p.0 < first).map(|(k, x)| k << 7 | x >> 57).collect();
            let pairs = distinct(some.iter().copied(), first * 128) / uniform(some.len(), first as f64 * 128.0);
            for (what, got) in [("start buckets", starts), ("tags", tags), ("buckets and tags", pairs)] {
                assert!(got >= 0.9, "{n} {shape}: {what} {got:.3} of a uniform hash's");
            }
        }
    }

    #[test]
    fn spreads_a_thousand_keys() {
        spread(1_000);
    }

    #[test]
    fn spreads_a_hundred_thousand_keys() {
        spread(100_000);
    }

    #[test]
    fn spreads_two_million_keys() {
        spread(2_000_000);
    }
}
