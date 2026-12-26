use std::f32::consts::TAU;
use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};

/// Sample rate of the recognizer.
pub const RATE: u32 = 11_025;
pub const WINDOW: usize = 2_048;
pub const HOP: usize = 256;
/// Seconds between frames.
pub const FRAME: f64 = HOP as f64 / RATE as f64;

pub const BINS_PER_OCTAVE: usize = 36;
const LOWEST: f32 = 220.0;
/// Log-frequency bins from 220 Hz to about 5.2 kHz.
pub const BINS: usize = 164;

/// Coarse bands used to follow a known track and to estimate the mix.
pub const BANDS: usize = 24;

pub struct Frame {
    pub bins: [f32; BINS],
    /// Band levels in quarter decibels above -64 dB.
    pub bands: [u8; BANDS],
}

/// Turns a stream of samples into overlapping spectral frames.
pub struct Analyzer {
    fft: Arc<dyn RealToComplex<f32>>,
    shape: Vec<f32>,
    pending: Vec<f32>,
    input: Vec<f32>,
    output: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    power: Vec<f32>,
    band_edges: [usize; BANDS + 1],
}

impl Default for Analyzer {
    fn default() -> Self {
        let fft = RealFftPlanner::new().plan_fft_forward(WINDOW);
        let mut band_edges = [0; BANDS + 1];
        // Mel-like spacing from 40 Hz to 5.4 kHz, never narrower than one bin.
        let mel = |hz: f32| (1.0 + hz / 700.0).ln();
        let (low, high) = (mel(40.0), mel(5_400.0));
        for (i, edge) in band_edges.iter_mut().enumerate() {
            let at = low + (high - low) * i as f32 / BANDS as f32;
            let hz = 700.0 * (at.exp() - 1.0);
            *edge = (hz * WINDOW as f32 / RATE as f32).round() as usize;
        }
        for i in 1..=BANDS {
            band_edges[i] = band_edges[i].max(band_edges[i - 1] + 1);
        }
        Self {
            input: fft.make_input_vec(),
            output: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            fft,
            shape: (0..WINDOW)
                .map(|i| 0.5 - 0.5 * (TAU * i as f32 / WINDOW as f32).cos())
                .collect(),
            pending: Vec::new(),
            power: vec![0.0; WINDOW / 2 + 1],
            band_edges,
        }
    }
}

impl Analyzer {
    /// Frame `n` covers samples `n * HOP .. n * HOP + WINDOW`.
    pub fn push(&mut self, samples: &[f32], mut emit: impl FnMut(Frame)) {
        self.pending.extend_from_slice(samples);
        let mut start = 0;
        while start + WINDOW <= self.pending.len() {
            for i in 0..WINDOW {
                self.input[i] = self.pending[start + i] * self.shape[i];
            }
            self.fft
                .process_with_scratch(&mut self.input, &mut self.output, &mut self.scratch)
                .expect("buffer sizes come from the plan");
            for (power, value) in self.power.iter_mut().zip(&self.output) {
                *power = value.norm_sqr();
            }
            emit(self.frame());
            start += HOP;
        }
        self.pending.drain(..start);
    }

    fn frame(&self) -> Frame {
        let mut bins = [0.0; BINS];
        for (i, bin) in bins.iter_mut().enumerate() {
            let hz = LOWEST * 2f32.powf(i as f32 / BINS_PER_OCTAVE as f32);
            let half = 2f32.powf(0.5 / BINS_PER_OCTAVE as f32);
            let scale = WINDOW as f32 / RATE as f32;
            let (from, to) = (hz / half * scale, hz * half * scale);
            // Wide bins take their loudest line, narrow ones interpolate.
            let (first, last) = (from.ceil() as usize, to.floor() as usize);
            let center = hz * scale;
            let below = center as usize;
            let mix = center - below as f32;
            let mut value = self.power[below] * (1.0 - mix) + self.power[below + 1] * mix;
            for line in first..=last.min(WINDOW / 2) {
                value = value.max(self.power[line]);
            }
            *bin = (value + 1e-6).ln();
        }
        let mut bands = [0u8; BANDS];
        // A full-scale sine reaches WINDOW / 4 in magnitude.
        let full = (WINDOW as f32 / 4.0).powi(2);
        for (i, band) in bands.iter_mut().enumerate() {
            let sum: f32 = self.power[self.band_edges[i]..self.band_edges[i + 1]]
                .iter()
                .sum();
            let decibels = 10.0 * (sum / full + 1e-12).log10();
            *band = ((decibels + 64.0) * 4.0).clamp(0.0, 255.0) as u8;
        }
        Frame { bins, bands }
    }
}
