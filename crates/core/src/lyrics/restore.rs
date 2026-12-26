//! Brings back filtered and quiet vocals before they reach the speech models.

use std::f32::consts::TAU;

use realfft::RealFftPlanner;

const WINDOW: usize = 1_024;
const HOP: usize = WINDOW / 4;
const BANDS: usize = 24;

/// Raises a phrase to a steady working level.
pub fn level(samples: &mut [f32]) {
    let power = samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32;
    let peak = samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let gain = (0.1 / power.sqrt().max(1e-5)).min(0.95 / peak.max(1e-5));
    samples.iter_mut().for_each(|s| *s *= gain);
}

/// Flattens a phrase towards the spectrum of an open voice. A low-pass sweep
/// or a telephone effect keeps faint traces of the missing range, and those
/// are often enough to tell the consonants apart.
pub fn unmuffle(samples: &[f32], rate: u32) -> Vec<f32> {
    if samples.len() < WINDOW * 2 {
        return samples.to_vec();
    }
    let mut planner = RealFftPlanner::<f32>::new();
    let (forward, inverse) = (
        planner.plan_fft_forward(WINDOW),
        planner.plan_fft_inverse(WINDOW),
    );
    let shape: Vec<f32> = (0..WINDOW)
        .map(|i| (0.5 - 0.5 * (TAU * i as f32 / WINDOW as f32).cos()).sqrt())
        .collect();
    let hz = |bin: usize| bin as f32 * rate as f32 / WINDOW as f32;
    let top = rate as f32 / 2.0;
    let band = |bin: usize| {
        let position = (hz(bin).max(80.0) / 80.0).ln() / (top / 80.0).ln();
        (position * (BANDS - 1) as f32).clamp(0.0, (BANDS - 1) as f32)
    };

    let mut padded = vec![0.0; WINDOW];
    padded.extend_from_slice(samples);
    padded.extend(std::iter::repeat_n(0.0, WINDOW * 2));
    let mut frames = Vec::new();
    let mut input = forward.make_input_vec();
    let mut start = 0;
    while start + WINDOW <= padded.len() {
        for i in 0..WINDOW {
            input[i] = padded[start + i] * shape[i];
        }
        let mut spectrum = forward.make_output_vec();
        forward
            .process(&mut input, &mut spectrum)
            .expect("buffer sizes come from the plan");
        frames.push(spectrum);
        start += HOP;
    }

    let mut energy = [0.0f32; BANDS];
    let mut weight = [0.0f32; BANDS];
    for spectrum in &frames {
        for (bin, value) in spectrum.iter().enumerate() {
            let b = band(bin).round() as usize;
            energy[b] += value.norm_sqr();
            weight[b] += 1.0;
        }
    }
    // An open voice is about level up to 500 Hz and falls 7 dB per octave above.
    let mut gains = [0.0f32; BANDS];
    let mut open = [0.0f32; BANDS];
    for b in 0..BANDS {
        let center = 80.0 * (top / 80.0).powf(b as f32 / (BANDS - 1) as f32);
        open[b] = -7.0 * (center / 500.0).log2().max(0.0);
        gains[b] = open[b] - 10.0 * (energy[b] / weight[b].max(1.0) + 1e-12).log10();
    }
    // Anchor on the strongest range, so only what is missing gets a lift.
    let anchor = gains.iter().copied().fold(f32::INFINITY, f32::min);
    for gain in &mut gains {
        *gain = (*gain - anchor - 6.0).clamp(0.0, 30.0);
    }

    let mut out = vec![0.0; padded.len()];
    let mut buffer = inverse.make_output_vec();
    for (index, mut spectrum) in frames.into_iter().enumerate() {
        for (bin, value) in spectrum.iter_mut().enumerate() {
            let position = band(bin);
            let (low, mix) = (position as usize, position.fract());
            let high = (low + 1).min(BANDS - 1);
            let decibels = gains[low] * (1.0 - mix) + gains[high] * mix;
            *value *= 10f32.powf(decibels / 20.0);
        }
        let last = spectrum.len() - 1;
        spectrum[0].im = 0.0;
        spectrum[last].im = 0.0;
        inverse
            .process(&mut spectrum, &mut buffer)
            .expect("buffer sizes come from the plan");
        for i in 0..WINDOW {
            out[index * HOP + i] += buffer[i] * shape[i] / (WINDOW as f32 * 2.0);
        }
    }
    let mut out = out[WINDOW..WINDOW + samples.len()].to_vec();
    level(&mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, gain: f32) -> impl Fn(usize) -> f32 {
        move |i| gain * (TAU * hz * i as f32 / 16_000.0).sin()
    }

    fn strength(samples: &[f32], hz: f32) -> f32 {
        let (mut re, mut im) = (0.0, 0.0);
        for (i, s) in samples.iter().enumerate() {
            let phase = TAU * hz * i as f32 / 16_000.0;
            re += s * phase.cos();
            im += s * phase.sin();
        }
        re.hypot(im)
    }

    #[test]
    fn lifts_the_range_a_filter_took_away() {
        let (low, high) = (tone(300.0, 0.3), tone(3_000.0, 0.002));
        let muffled: Vec<f32> = (0..32_000).map(|i| low(i) + high(i)).collect();
        let restored = unmuffle(&muffled, 16_000);
        let before = strength(&muffled, 3_000.0) / strength(&muffled, 300.0);
        let after = strength(&restored, 3_000.0) / strength(&restored, 300.0);
        assert!(after > before * 5.0, "{before} to {after}");
        assert_eq!(restored.len(), muffled.len());
    }

    #[test]
    fn levels_without_clipping() {
        let quiet = tone(300.0, 0.001);
        let mut samples: Vec<f32> = (0..16_000).map(quiet).collect();
        level(&mut samples);
        let peak = samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!(peak > 0.1 && peak < 1.0);
    }
}
