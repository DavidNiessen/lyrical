use std::collections::HashMap;

use rayon::prelude::*;

use super::landmarks::{self, HASH_BITS, MAX_GAP, Pair, Peak, pairs};
use super::spectrum::BINS_PER_OCTAVE;

/// Pairs stored per peak. The query side pairs more widely, because the other
/// deck puts peaks in between.
const LIBRARY_FAN: usize = 6;
const QUERY_FAN: usize = 14;
/// Above this many tracks, fewer pairs are kept to save memory.
const LARGE: usize = 4_000;
/// Hashes that appear almost everywhere (kick patterns) say nothing.
const CROWDED: f32 = 40.0;

/// Landmarks of the whole library, grouped by hash.
pub struct Index {
    starts: Vec<u32>,
    /// Track number in the high half, frame in the low half.
    postings: Vec<u32>,
    tracks: usize,
    crowded: usize,
}

/// A position hypothesis for one track.
#[derive(Clone, Copy, Debug)]
pub struct Match {
    pub track: u16,
    /// Library frames per live frame, so 1.04 means the deck runs 4 % fast.
    pub rate: f64,
    /// Library frame that corresponds to the query's reference frame.
    pub position: f64,
    /// Distinct live peaks that agree.
    pub votes: u32,
    /// Whether the pitch moves with the tempo.
    pub varispeed: bool,
}

impl Index {
    /// Builds an index. The position in `tracks` becomes the track number.
    pub fn build<I>(tracks: I) -> Self
    where
        I: IntoParallelIterator<Item = Vec<Peak>>,
        I::Iter: IndexedParallelIterator,
    {
        let tracks = tracks.into_par_iter();
        let count = tracks.len().min(u16::MAX as usize);
        let fan = if count > LARGE {
            LIBRARY_FAN / 2
        } else {
            LIBRARY_FAN
        };
        let mut entries: Vec<(u32, u32)> = tracks
            .take(count)
            .enumerate()
            .flat_map_iter(|(number, peaks)| {
                let mut out = Vec::new();
                pairs(&peaks, fan, MAX_GAP, |pair| {
                    if pair.frame > u16::MAX as u32 {
                        return;
                    }
                    if let Some(hash) =
                        landmarks::hash(pair.bin as i32, pair.leap as i32, pair.gap as i32)
                    {
                        out.push((hash, (number as u32) << 16 | pair.frame));
                    }
                });
                out
            })
            .collect();
        entries.par_sort_unstable();
        let mut starts = vec![0u32; (1 << HASH_BITS) + 1];
        for (hash, _) in &entries {
            starts[*hash as usize + 1] += 1;
        }
        for i in 1..starts.len() {
            starts[i] += starts[i - 1];
        }
        let average = entries.len() as f32 / (1 << HASH_BITS) as f32;
        Self {
            starts,
            postings: entries.into_iter().map(|(_, posting)| posting).collect(),
            tracks: count,
            crowded: ((average * CROWDED) as usize).max(400),
        }
    }

    pub fn len(&self) -> usize {
        self.postings.len()
    }

    pub fn is_empty(&self) -> bool {
        self.postings.is_empty()
    }

    pub fn tracks(&self) -> usize {
        self.tracks
    }

    fn lookup(&self, hash: u32) -> &[u32] {
        let range = self.starts[hash as usize] as usize..self.starts[hash as usize + 1] as usize;
        if range.len() > self.crowded {
            return &[];
        }
        &self.postings[range]
    }

    /// Finds tracks that explain `peaks`, best first. Positions refer to `reference`.
    pub fn search(&self, peaks: &[Peak], reference: u32, rates: &[(f64, bool)]) -> Vec<Match> {
        let mut query = Vec::new();
        pairs(peaks, QUERY_FAN, MAX_GAP, |pair| query.push(pair));
        let mut found: Vec<Match> = rates
            .par_iter()
            .flat_map_iter(|&(rate, varispeed)| self.search_at(&query, reference, rate, varispeed))
            .collect();
        found.sort_by_key(|m| std::cmp::Reverse(m.votes));
        // Neighbouring tempos find the same spot, keep the strongest of each.
        let mut kept: Vec<Match> = Vec::new();
        for candidate in found {
            let known = kept.iter().any(|k| {
                k.track == candidate.track && (k.position - candidate.position).abs() < 24.0
            });
            if !known {
                kept.push(candidate);
            }
            if kept.len() == 24 {
                break;
            }
        }
        kept
    }

    fn search_at(&self, query: &[Pair], reference: u32, rate: f64, varispeed: bool) -> Vec<Match> {
        const BUCKET: f64 = 4.0;
        const OFFSET: f64 = 4_096.0;
        let shift = if varispeed {
            (rate.log2() * BINS_PER_OCTAVE as f64).round() as i32
        } else {
            0
        };
        let visit = |each: &mut dyn FnMut(u32, u32, f64)| {
            for pair in query {
                let gap = (pair.gap as f64 * rate).round() as i32;
                let behind = (reference as f64 - pair.frame as f64) * rate;
                let anchor = pair.frame << 8 | pair.bin as u32;
                let mut previous = None;
                for wobble in [0, -1, 1] {
                    let hash =
                        landmarks::hash(pair.bin as i32 - shift, pair.leap as i32, gap + wobble);
                    if hash.is_none() || hash == previous {
                        continue;
                    }
                    previous = hash;
                    for &posting in self.lookup(hash.unwrap_or_default()) {
                        let position = (posting & 0xffff) as f64 + behind;
                        let bucket = ((position + OFFSET) / BUCKET) as u32;
                        each((posting & 0xffff_0000) | bucket, anchor, position);
                    }
                }
            }
        };
        // Nearly all votes are noise. A small table of rough counts rules those
        // out before anything is counted exactly.
        let slot = |key: u32| (key.wrapping_mul(0x9e37_79b1) >> 16) as usize;
        let mut rough = vec![0u8; 1 << 16];
        visit(&mut |key, _, _| {
            let count = &mut rough[slot(key)];
            *count = count.saturating_add(1);
        });
        // Track and offset bucket to (last voting anchor, votes, offset sum).
        let mut votes: HashMap<u32, (u32, u32, f64), BuildFast> = HashMap::default();
        visit(&mut |key, anchor, position| {
            if rough[slot(key)] < 6 {
                return;
            }
            let entry = votes.entry(key).or_default();
            if entry.0 != anchor {
                *entry = (anchor, entry.1 + 1, entry.2 + position);
            }
        });
        votes
            .iter()
            .filter(|(_, entry)| entry.1 >= 5)
            .map(|(&key, entry)| {
                let mut count = entry.1;
                let mut sum = entry.2;
                // A true position often straddles two buckets.
                if let Some(next) = votes.get(&(key + 1)) {
                    count += next.1;
                    sum += next.2;
                }
                Match {
                    track: (key >> 16) as u16,
                    rate,
                    position: sum / count as f64,
                    votes: count,
                    varispeed,
                }
            })
            .filter(|m| m.votes >= 7)
            .collect()
    }
}

/// Tempos worth trying. Decks reach further, but not in a mix people dance to.
pub fn rate_grid(range: f64) -> Vec<(f64, bool)> {
    let steps = (range / 0.01).round() as i32;
    (-steps..=steps)
        .flat_map(|step| {
            let rate = 1.0 + step as f64 * 0.01;
            // Below about 1 % both modes land in the same bins.
            let both = step.abs() > 1;
            std::iter::once((rate, false)).chain(both.then_some((rate, true)))
        })
        .collect()
}

#[derive(Default, Clone, Copy)]
pub struct FastHasher(u64);

impl std::hash::Hasher for FastHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.write_u32(byte as u32);
        }
    }
    fn write_u32(&mut self, value: u32) {
        let mixed = (self.0 ^ value as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.0 = mixed ^ (mixed >> 32);
    }
}

type BuildFast = std::hash::BuildHasherDefault<FastHasher>;
