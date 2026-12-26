use super::landmarks::{Peak, PeakPicker};
use super::spectrum::{Analyzer, BANDS, FRAME, RATE};
use crate::audio::decode::Audio;
use crate::audio::resample::resample;
use crate::error::{Error, Result};

const MAGIC: &[u8; 4] = b"LYP1";

/// What the recognizer remembers about one track.
#[derive(Clone, Default)]
pub struct Print {
    pub peaks: Vec<Peak>,
    pub bands: Vec<[u8; BANDS]>,
    /// Index of the first peak at or after each frame.
    starts: Vec<u32>,
}

impl Print {
    pub fn of(audio: &Audio) -> Self {
        Self::from_samples(&resample(&audio.mono(), audio.rate, RATE))
    }

    /// `samples` are mono at [`RATE`].
    pub fn from_samples(samples: &[f32]) -> Self {
        let mut picker = PeakPicker::default();
        let (mut peaks, mut bands) = (Vec::new(), Vec::new());
        Analyzer::default().push(samples, |frame| {
            picker.push(&frame, &mut peaks);
            bands.push(frame.bands);
        });
        Self::new(peaks, bands)
    }

    fn new(peaks: Vec<Peak>, bands: Vec<[u8; BANDS]>) -> Self {
        let mut starts = Vec::with_capacity(bands.len() + 1);
        let mut next = 0;
        for frame in 0..=bands.len() as u32 {
            while next < peaks.len() && peaks[next].frame < frame {
                next += 1;
            }
            starts.push(next as u32);
        }
        Self {
            peaks,
            bands,
            starts,
        }
    }

    pub fn seconds(&self) -> f64 {
        self.bands.len() as f64 * FRAME
    }

    /// Peaks with `from <= frame < to`.
    pub fn peaks_between(&self, from: i64, to: i64) -> &[Peak] {
        let last = self.starts.len() as i64 - 1;
        let (from, to) = (from.clamp(0, last), to.clamp(0, last));
        if from >= to {
            return &[];
        }
        &self.peaks[self.starts[from as usize] as usize..self.starts[to as usize] as usize]
    }

    /// Band levels between two frames, or `None` outside the track.
    pub fn bands_at(&self, frame: f64) -> Option<[f32; BANDS]> {
        if frame < 0.0 {
            return None;
        }
        let index = frame as usize;
        let mix = (frame - index as f64) as f32;
        let (a, b) = (self.bands.get(index)?, self.bands.get(index + 1)?);
        let mut out = [0.0; BANDS];
        for i in 0..BANDS {
            out[i] = a[i] as f32 * (1.0 - mix) + b[i] as f32 * mix;
        }
        Some(out)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(12 + self.peaks.len() * 5 + self.bands.len() * BANDS);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&(self.peaks.len() as u32).to_le_bytes());
        out.extend_from_slice(&(self.bands.len() as u32).to_le_bytes());
        for peak in &self.peaks {
            out.extend_from_slice(&peak.frame.to_le_bytes());
            out.push(peak.bin);
        }
        for row in &self.bands {
            out.extend_from_slice(row);
        }
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let damaged = || Error::Invalid("damaged track print".into());
        let word = |at: usize| -> Result<usize> {
            let raw = bytes.get(at..at + 4).ok_or_else(damaged)?;
            Ok(u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as usize)
        };
        if bytes.get(..4) != Some(MAGIC) {
            return Err(damaged());
        }
        let (peak_count, row_count) = (word(4)?, word(8)?);
        let expected = 12 + peak_count as u64 * 5 + row_count as u64 * BANDS as u64;
        if bytes.len() as u64 != expected {
            return Err(damaged());
        }
        let (peaks, rows) = bytes[12..].split_at(peak_count * 5);
        Ok(Self::new(
            peaks
                .chunks_exact(5)
                .map(|c| Peak {
                    frame: u32::from_le_bytes([c[0], c[1], c[2], c[3]]),
                    bin: c[4],
                })
                .collect(),
            rows.chunks_exact(BANDS)
                .map(|c| c.try_into().expect("chunk size"))
                .collect(),
        ))
    }
}
