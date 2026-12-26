//! Streaming windowed-sinc resampler.
//!
//! The same filter runs over library files and over the live input, so both
//! sides of the recognizer see identically shaped spectra.

use std::f64::consts::PI;

const ZERO_CROSSINGS: usize = 16;
const TABLE_STEPS: usize = 512;

pub struct Resampler {
    /// Input samples consumed per output sample.
    step: f64,
    half_width: usize,
    table: Vec<f32>,
    history: Vec<f32>,
    /// Position of the next output sample within `history`.
    position: f64,
    passthrough: bool,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let step = from as f64 / to as f64;
        // Lower the cutoff when going down so nothing folds back.
        let cutoff = (1.0 / step).min(1.0) * 0.95;
        let half_width = (ZERO_CROSSINGS as f64 / cutoff).ceil() as usize;
        let size = half_width * TABLE_STEPS + 2;
        let table = (0..size)
            .map(|i| {
                let x = i as f64 / TABLE_STEPS as f64;
                let edge = x / half_width as f64;
                if edge >= 1.0 {
                    return 0.0;
                }
                let window = 0.42 + 0.5 * (PI * edge).cos() + 0.08 * (2.0 * PI * edge).cos();
                let phase = PI * x * cutoff;
                let sinc = if x == 0.0 { 1.0 } else { phase.sin() / phase };
                (sinc * window * cutoff) as f32
            })
            .collect();
        Self {
            step,
            half_width,
            table,
            // Leading silence centers the filter on the first real sample.
            history: vec![0.0; half_width],
            position: half_width as f64,
            passthrough: from == to,
        }
    }

    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.passthrough {
            out.extend_from_slice(input);
            return;
        }
        self.history.extend_from_slice(input);
        while (self.position as usize) + self.half_width + 1 < self.history.len() {
            out.push(self.sample(self.position));
            self.position += self.step;
        }
        let keep_from = (self.position as usize).saturating_sub(self.half_width);
        if keep_from > 0 {
            self.history.drain(..keep_from);
            self.position -= keep_from as f64;
        }
    }

    /// Pushes the tail of the signal through the filter.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        let tail = vec![0.0; self.half_width + 1];
        if !self.passthrough {
            self.process(&tail, out);
        }
    }

    fn sample(&self, position: f64) -> f32 {
        let center = position.floor() as usize;
        let fraction = position - center as f64;
        let first = (center + 1).saturating_sub(self.half_width);
        let last = center + self.half_width;
        let mut sum = 0.0;
        for (i, &value) in self.history[first..=last].iter().enumerate() {
            let distance = ((first + i) as f64 - center as f64 - fraction).abs();
            let slot = distance * TABLE_STEPS as f64;
            let index = slot as usize;
            if index + 1 < self.table.len() {
                let mix = (slot - index as f64) as f32;
                sum += value * (self.table[index] * (1.0 - mix) + self.table[index + 1] * mix);
            }
        }
        sum
    }
}

/// Resamples a complete signal.
pub fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    let mut resampler = Resampler::new(from, to);
    let mut out = Vec::with_capacity((input.len() as f64 * to as f64 / from as f64) as usize + 16);
    resampler.process(input, &mut out);
    resampler.finish(&mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(frequency: f64, rate: u32, seconds: f64) -> Vec<f32> {
        (0..(rate as f64 * seconds) as usize)
            .map(|i| (2.0 * PI * frequency * i as f64 / rate as f64).sin() as f32)
            .collect()
    }

    #[test]
    fn keeps_tones_in_place() {
        let out = resample(&tone(440.0, 44_100, 1.0), 44_100, 11_025);
        let expected = tone(440.0, 11_025, 1.0);
        assert!((out.len() as i64 - expected.len() as i64).abs() < 4);
        for (a, b) in out.iter().zip(&expected).skip(200).take(10_000) {
            assert!((a - b).abs() < 0.01, "{a} vs {b}");
        }
    }

    #[test]
    fn removes_what_would_alias() {
        let out = resample(&tone(9_000.0, 44_100, 0.5), 44_100, 11_025);
        let peak = out[200..4_000].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak < 0.002, "leaked {peak}");
    }

    #[test]
    fn chunk_size_does_not_change_the_result() {
        let input = tone(1_000.0, 48_000, 0.4);
        let whole = resample(&input, 48_000, 16_000);
        let mut streamed = Vec::new();
        let mut resampler = Resampler::new(48_000, 16_000);
        for chunk in input.chunks(480) {
            resampler.process(chunk, &mut streamed);
        }
        resampler.finish(&mut streamed);
        assert_eq!(whole.len(), streamed.len());
        for (a, b) in whole.iter().zip(&streamed) {
            assert!((a - b).abs() < 1e-5);
        }
    }
}
