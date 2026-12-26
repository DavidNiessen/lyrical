//! Loudness of the mix in three ranges, for visuals and meters.

use serde::Serialize;

/// All values run from 0 to 1. Lows, mids and highs adapt to how loud the set
/// is, so a quiet input moves the picture as much as a hot one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Levels {
    pub low: f32,
    pub mid: f32,
    pub high: f32,
    /// Peak of the incoming signal, for the meter.
    pub peak: f32,
}

/// Seconds between two readings.
const EVERY: f32 = 1.0 / 30.0;
/// Below this the input counts as silent.
const FLOOR: f32 = 1e-4;

pub struct Meter {
    /// Samples per reading.
    length: usize,
    count: usize,
    /// Filter coefficients and states of the two crossovers.
    split: [f32; 2],
    state: [[f32; 2]; 2],
    sums: [f32; 3],
    peak: f32,
    /// The loudest recent reading of each range.
    ceiling: [f32; 3],
}

impl Meter {
    pub fn new(rate: u32) -> Self {
        let rate = rate as f32;
        let pole = |hertz: f32| 1.0 - (-std::f32::consts::TAU * hertz / rate).exp();
        Self {
            length: (rate * EVERY) as usize,
            count: 0,
            split: [pole(160.0), pole(2_400.0)],
            state: [[0.0; 2]; 2],
            sums: [0.0; 3],
            peak: 0.0,
            ceiling: [FLOOR; 3],
        }
    }

    pub fn push(&mut self, samples: &[f32], mut emit: impl FnMut(Levels)) {
        for &sample in samples {
            let mut below = [0.0; 2];
            for ((below, state), pole) in below.iter_mut().zip(&mut self.state).zip(self.split) {
                state[0] += pole * (sample - state[0]);
                state[1] += pole * (state[0] - state[1]);
                *below = state[1];
            }
            let ranges = [below[0], below[1] - below[0], sample - below[1]];
            for (sum, value) in self.sums.iter_mut().zip(ranges) {
                *sum += value * value;
            }
            self.peak = self.peak.max(sample.abs());
            self.count += 1;
            if self.count == self.length {
                emit(self.read());
            }
        }
    }

    fn read(&mut self) -> Levels {
        let mut out = [0.0; 3];
        for i in 0..3 {
            let loud = (self.sums[i] / self.count as f32).sqrt();
            // The ceiling falls to half within about ten seconds.
            self.ceiling[i] = (self.ceiling[i] * 0.997_7).max(loud).max(FLOOR);
            out[i] = if loud > FLOOR {
                loud / self.ceiling[i]
            } else {
                0.0
            };
        }
        let levels = Levels {
            low: out[0],
            mid: out[1],
            high: out[2],
            peak: self.peak.min(1.0),
        };
        self.sums = [0.0; 3];
        self.peak = 0.0;
        self.count = 0;
        levels
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(hertz: f32, gain: f32) -> Levels {
        let mut meter = Meter::new(48_000);
        let samples: Vec<f32> = (0..48_000)
            .map(|i| (i as f32 * hertz * std::f32::consts::TAU / 48_000.0).sin() * gain)
            .collect();
        let mut last = Levels::default();
        meter.push(&samples, |levels| last = levels);
        last
    }

    #[test]
    fn quiet_and_loud_sets_look_alike() {
        let (quiet, loud) = (read(50.0, 0.02), read(50.0, 0.9));
        assert!((quiet.low - loud.low).abs() < 0.05);
        assert!(loud.peak > 0.85 && quiet.peak < 0.03);
    }

    #[test]
    fn silence_stays_still() {
        assert_eq!(read(50.0, 0.0), Levels::default());
    }
}
