use super::spectrum::{BINS, Frame};

const TIME_REACH: usize = 7;
const BIN_REACH: usize = 5;
/// How far a peak has to stand out from its frame, in nepers of power.
const PROMINENCE: f32 = 1.6;

/// Longest distance between two paired peaks, in frames.
pub const MAX_GAP: i32 = 84;
const MIN_GAP: i32 = 3;
const MAX_LEAP: i32 = 31;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Peak {
    pub frame: u32,
    pub bin: u8,
}

/// Picks local maxima from the spectrogram as frames come in.
#[derive(Default)]
pub struct PeakPicker {
    rows: std::collections::VecDeque<[f32; BINS]>,
    /// Frame number of `rows[0]`.
    first: u32,
}

impl PeakPicker {
    pub fn push(&mut self, frame: &Frame, peaks: &mut Vec<Peak>) {
        self.rows.push_back(frame.bins);
        if self.rows.len() < 2 * TIME_REACH + 1 {
            return;
        }
        let row = &self.rows[TIME_REACH];
        let mean = row.iter().sum::<f32>() / BINS as f32;
        for bin in 1..BINS - 1 {
            let value = row[bin];
            if value < mean + PROMINENCE || value < -4.0 {
                continue;
            }
            let (low, high) = (
                bin.saturating_sub(BIN_REACH),
                (bin + BIN_REACH).min(BINS - 1),
            );
            // Ties resolve to the earliest, lowest cell.
            let beaten = self.rows.iter().enumerate().any(|(t, other)| {
                (low..=high)
                    .any(|b| other[b] > value || (other[b] == value && (t, b) < (TIME_REACH, bin)))
            });
            if !beaten {
                peaks.push(Peak {
                    frame: self.first + TIME_REACH as u32,
                    bin: bin as u8,
                });
            }
        }
        self.rows.pop_front();
        self.first += 1;
    }
}

/// A pair of peaks. `gap` is kept in frames so tempo can be applied later.
#[derive(Clone, Copy, Debug)]
pub struct Pair {
    pub frame: u32,
    pub bin: u8,
    pub leap: i8,
    pub gap: u8,
}

/// Pairs each peak with up to `fan` later ones. `peaks` must be in time order.
pub fn pairs(peaks: &[Peak], fan: usize, max_gap: i32, mut emit: impl FnMut(Pair)) {
    for (i, anchor) in peaks.iter().enumerate() {
        let mut taken = 0;
        for target in &peaks[i + 1..] {
            let gap = (target.frame - anchor.frame) as i32;
            if gap > max_gap || taken == fan {
                break;
            }
            let leap = target.bin as i32 - anchor.bin as i32;
            if gap < MIN_GAP || leap.abs() > MAX_LEAP {
                continue;
            }
            emit(Pair {
                frame: anchor.frame,
                bin: anchor.bin,
                leap: leap as i8,
                gap: gap as u8,
            });
            taken += 1;
        }
    }
}

pub const HASH_BITS: u32 = 20;

/// Packs a pair into a hash, or `None` when tempo or pitch pushed it out of range.
pub fn hash(bin: i32, leap: i32, gap: i32) -> Option<u32> {
    if !(0..BINS as i32).contains(&bin) || !(MIN_GAP - 1..MIN_GAP + 126).contains(&gap) {
        return None;
    }
    let gap = ((gap + 1) / 2) as u32;
    Some((bin as u32) << 12 | ((leap + 32) as u32 & 63) << 6 | (gap & 63))
}
