use std::path::Path;

use ort::session::Session;
use ort::value::TensorRef;

use super::Runtime;
use crate::audio::decode::Audio;
use crate::error::{Error, Result};

pub const RATE: u32 = 44_100;
const SEGMENT: usize = 343_980;
const VOCALS: usize = 3;

/// Splits the vocals from a finished mix (HTDemucs).
pub struct Separator {
    session: Session,
}

impl Separator {
    pub fn load(runtime: &Runtime, model: &Path) -> Result<Self> {
        Ok(Self {
            session: runtime.load(model, true)?,
        })
    }

    /// Returns the vocals in mono at [`RATE`]. `audio` has to be at [`RATE`].
    pub fn vocals(
        &mut self,
        audio: &Audio,
        mut progress: impl FnMut(f32) -> bool,
    ) -> Result<Vec<f32>> {
        assert_eq!(audio.rate, RATE);
        let total = audio.left.len();
        let overlap = SEGMENT / 4;
        let stride = SEGMENT - overlap;
        // The network was trained on material at unit loudness.
        let energy: f64 = audio
            .left
            .iter()
            .zip(&audio.right)
            .map(|(l, r)| (((l + r) * 0.5) as f64).powi(2))
            .sum();
        let level = ((energy / total as f64).sqrt() as f32).max(1e-5);
        let mut out = vec![0.0f32; total];
        let mut weight = vec![0.0f32; total];
        let mut input = vec![0.0f32; SEGMENT * 2];
        let mut start = 0;
        while start < total {
            if !progress(start as f32 / total as f32) {
                return Err(Error::Cancelled);
            }
            let end = (start + SEGMENT).min(total);
            input.fill(0.0);
            for i in start..end {
                input[i - start] = audio.left[i] / level;
                input[SEGMENT + i - start] = audio.right[i] / level;
            }
            let tensor = TensorRef::from_array_view(([1usize, 2, SEGMENT], &input[..]))?;
            let outputs = self.session.run(ort::inputs![tensor])?;
            let (_, stems) = outputs[0].try_extract_tensor::<f32>()?;
            let left = &stems[VOCALS * 2 * SEGMENT..][..SEGMENT];
            let right = &stems[(VOCALS * 2 + 1) * SEGMENT..][..SEGMENT];
            for i in 0..end - start {
                let edge = i.min(SEGMENT - 1 - i) + 1;
                let ramp = (edge as f32 / overlap as f32).min(1.0);
                out[start + i] += (left[i] + right[i]) * 0.5 * level * ramp;
                weight[start + i] += ramp;
            }
            start += stride;
        }
        for (value, weight) in out.iter_mut().zip(&weight) {
            *value /= weight.max(1e-6);
        }
        Ok(out)
    }
}
