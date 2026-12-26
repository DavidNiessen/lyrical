//! Reading, resampling and capturing audio.

pub mod decode;
pub mod resample;
pub mod stretch;

/// Averages interleaved frames into one channel, appending to `out`.
pub fn mix_down(interleaved: &[f32], channels: usize, out: &mut Vec<f32>) {
    if channels <= 1 {
        out.extend_from_slice(interleaved);
        return;
    }
    let scale = 1.0 / channels as f32;
    out.extend(
        interleaved
            .chunks_exact(channels)
            .map(|frame| frame.iter().sum::<f32>() * scale),
    );
}
