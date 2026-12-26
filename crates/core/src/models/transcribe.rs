use std::collections::HashMap;
use std::f32::consts::TAU;
use std::path::Path;
use std::sync::Arc;

use ort::session::{Session, SessionInputValue};
use ort::value::TensorRef;
use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};

use super::Runtime;
use crate::error::{Error, Result};

pub const RATE: u32 = 16_000;
/// The encoder always sees 30 seconds.
pub const WINDOW_SECONDS: f64 = 30.0;
const SAMPLES: usize = 480_000;
const FFT: usize = 400;
const HOP: usize = 160;
const MELS: usize = 128;
const FRAMES: usize = 3_000;
/// Decoder lengths. Fixed sizes spare the graphics driver a recompile per word.
const LENGTHS: [usize; 4] = [32, 64, 128, 224];

const END: u32 = 50_257;
const START: u32 = 50_258;
const FIRST_LANGUAGE: u32 = 50_259;
const LAST_LANGUAGE: u32 = 50_358;
const TRANSCRIBE: u32 = 50_360;
const NO_SPEECH: u32 = 50_363;
const NO_TIMESTAMPS: u32 = 50_364;

#[derive(Clone, Debug)]
pub struct Transcript {
    pub text: String,
    /// Mean log probability per token.
    pub confidence: f32,
    pub no_speech: f32,
}

pub struct Heard {
    states: Vec<f32>,
    state_shape: [usize; 3],
}

/// Turns sung or spoken audio into text (Whisper).
pub struct Transcriber {
    encoder: Session,
    decoder: Session,
    mel: MelSpectrogram,
    vocabulary: Vec<Vec<u8>>,
    languages: Vec<String>,
}

impl Transcriber {
    pub fn load(
        runtime: &Runtime,
        encoder: &Path,
        decoder: &Path,
        vocabulary: &Path,
    ) -> Result<Self> {
        Ok(Self {
            encoder: runtime.load_shaped(encoder, true, &[("batch_size", 1)])?,
            decoder: runtime.load_shaped(decoder, true, &[("batch_size", 1)])?,
            mel: MelSpectrogram::new(),
            vocabulary: read_vocabulary(vocabulary)?,
            languages: LANGUAGES.split(' ').map(str::to_owned).collect(),
        })
    }

    /// Encodes up to 30 seconds of audio at [`RATE`].
    pub fn listen(&mut self, samples: &[f32]) -> Result<Heard> {
        let features = self.mel.compute(samples);
        let tensor = TensorRef::from_array_view(([1usize, MELS, FRAMES], &features[..]))?;
        let outputs = self.encoder.run(ort::inputs![tensor])?;
        let (shape, states) = outputs[0].try_extract_tensor::<f32>()?;
        Ok(Heard {
            states: states.to_vec(),
            state_shape: [shape[0] as usize, shape[1] as usize, shape[2] as usize],
        })
    }

    /// Probability of each language, most likely first.
    pub fn languages(&mut self, heard: &Heard) -> Result<Vec<(String, f32)>> {
        let logits = self.predict(heard, &[START])?;
        let range = FIRST_LANGUAGE as usize..=LAST_LANGUAGE as usize;
        let mut scores = logits[range].to_vec();
        softmax(&mut scores);
        let mut named: Vec<(String, f32)> = self.languages.iter().cloned().zip(scores).collect();
        named.sort_by(|a, b| b.1.total_cmp(&a.1));
        Ok(named)
    }

    pub fn transcribe(&mut self, heard: &Heard, language: &str) -> Result<Transcript> {
        let position = self
            .languages
            .iter()
            .position(|l| l == language)
            .ok_or_else(|| Error::Model(format!("unknown language {language}")))?;
        let prompt = [
            START,
            FIRST_LANGUAGE + position as u32,
            TRANSCRIBE,
            NO_TIMESTAMPS,
        ];
        let mut tokens = prompt.to_vec();
        let mut sum = 0.0;
        let mut no_speech = 0.0;
        let limit = *LENGTHS.last().expect("not empty");
        while tokens.len() < limit {
            if tokens.len() == prompt.len() {
                let mut first = self.predict(heard, &tokens[..1])?;
                softmax(&mut first);
                no_speech = first[NO_SPEECH as usize];
            }
            let mut logits = self.predict(heard, &tokens)?;
            // Only text and the end mark may follow.
            for value in &mut logits[END as usize + 1..] {
                *value = f32::NEG_INFINITY;
            }
            if tokens.len() == prompt.len() {
                logits[END as usize] = f32::NEG_INFINITY;
                logits[220] = f32::NEG_INFINITY;
            }
            softmax(&mut logits);
            let (best, &chance) = logits
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .expect("vocabulary is not empty");
            sum += chance.max(1e-9).ln();
            if best as u32 == END {
                break;
            }
            tokens.push(best as u32);
            if is_stuck(&tokens[prompt.len()..]) {
                break;
            }
        }
        let words = &tokens[prompt.len()..];
        let bytes: Vec<u8> = words
            .iter()
            .flat_map(|&t| self.vocabulary[t as usize].iter().copied())
            .collect();
        Ok(Transcript {
            text: String::from_utf8_lossy(&bytes).trim().to_owned(),
            confidence: sum / (words.len() + 1) as f32,
            no_speech,
        })
    }

    /// Scores for the token after `tokens`.
    fn predict(&mut self, heard: &Heard, tokens: &[u32]) -> Result<Vec<f32>> {
        let length = *LENGTHS
            .iter()
            .find(|&&l| l >= tokens.len())
            .ok_or_else(|| Error::Model("transcript too long".into()))?;
        // The decoder never looks ahead, so padding behind the text is harmless.
        let mut ids = vec![END as i64; length];
        for (slot, &token) in ids.iter_mut().zip(tokens) {
            *slot = token as i64;
        }
        let ids = TensorRef::from_array_view(([1usize, length], &ids[..]))?;
        let states = TensorRef::from_array_view((heard.state_shape, &heard.states[..]))?;
        let options = ort::session::RunOptions::new()?
            .with_outputs(ort::session::OutputSelector::no_default().with("logits"));
        let inputs: Vec<(&str, SessionInputValue)> = vec![
            ("input_ids", ids.into()),
            ("encoder_hidden_states", states.into()),
        ];
        let outputs = self.decoder.run_with_options(inputs, &options)?;
        let (shape, logits) = outputs["logits"].try_extract_tensor::<f32>()?;
        let width = shape[2] as usize;
        Ok(logits[(tokens.len() - 1) * width..tokens.len() * width].to_vec())
    }
}

/// Greedy decoding can fall into a loop. Real choruses repeat too, so only
/// long runs of the same phrase count.
fn is_stuck(tokens: &[u32]) -> bool {
    (1..=12).any(|period| {
        let repeats = if period < 3 { 14 } else { 8 };
        let span = period * repeats;
        tokens.len() >= span
            && tokens[tokens.len() - span..]
                .windows(period + 1)
                .all(|w| w[0] == w[period])
    })
}

fn softmax(values: &mut [f32]) {
    let peak = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let mut sum = 0.0;
    for value in values.iter_mut() {
        *value = (*value - peak).exp();
        sum += *value;
    }
    for value in values.iter_mut() {
        *value /= sum;
    }
}

/// Reads `vocab.json`, which spells bytes as printable characters.
fn read_vocabulary(path: &Path) -> Result<Vec<Vec<u8>>> {
    let raw = std::fs::read_to_string(path)?;
    let map: HashMap<String, usize> =
        serde_json::from_str(&raw).map_err(|e| Error::Model(e.to_string()))?;
    let mut bytes = HashMap::new();
    let mut extra = 256;
    for byte in 0..=255u8 {
        let printable = matches!(byte, b'!'..=b'~' | 0xa1..=0xac | 0xae..=0xff);
        let spelled = if printable {
            byte as u32
        } else {
            extra += 1;
            extra - 1
        };
        bytes.insert(char::from_u32(spelled).expect("below surrogates"), byte);
    }
    let size = map.values().max().copied().unwrap_or(0) + 1;
    let mut out = vec![Vec::new(); size.max(START as usize + 2_000)];
    for (text, id) in map {
        out[id] = text
            .chars()
            .filter_map(|c| bytes.get(&c).copied())
            .collect();
    }
    Ok(out)
}

struct MelSpectrogram {
    fft: Arc<dyn RealToComplex<f32>>,
    shape: Vec<f32>,
    /// First bin and weights of each triangle.
    filters: Vec<(usize, Vec<f32>)>,
}

impl MelSpectrogram {
    fn new() -> Self {
        // Slaney's scale: linear to 1 kHz, logarithmic above.
        let step = 200.0 / 3.0;
        let bend = (6.4f64).ln() / 27.0;
        let to_mel = |hz: f64| {
            if hz < 1_000.0 {
                hz / step
            } else {
                15.0 + (hz / 1_000.0).ln() / bend
            }
        };
        let to_hz = |mel: f64| {
            if mel < 15.0 {
                mel * step
            } else {
                1_000.0 * ((mel - 15.0) * bend).exp()
            }
        };
        let top = to_mel(RATE as f64 / 2.0);
        let edges: Vec<f64> = (0..MELS + 2)
            .map(|i| to_hz(top * i as f64 / (MELS + 1) as f64))
            .collect();
        let filters = edges
            .windows(3)
            .map(|edge| {
                let area = 2.0 / (edge[2] - edge[0]);
                let weights: Vec<f32> = (0..=FFT / 2)
                    .map(|bin| {
                        let hz = bin as f64 * RATE as f64 / FFT as f64;
                        let up = (hz - edge[0]) / (edge[1] - edge[0]);
                        let down = (edge[2] - hz) / (edge[2] - edge[1]);
                        (up.min(down).max(0.0) * area) as f32
                    })
                    .collect();
                let first = weights.iter().position(|w| *w > 0.0).unwrap_or(0);
                let last = weights.iter().rposition(|w| *w > 0.0).unwrap_or(0);
                (first, weights[first..=last].to_vec())
            })
            .collect();
        Self {
            fft: RealFftPlanner::new().plan_fft_forward(FFT),
            shape: (0..FFT)
                .map(|i| 0.5 - 0.5 * (TAU * i as f32 / FFT as f32).cos())
                .collect(),
            filters,
        }
    }

    fn compute(&self, samples: &[f32]) -> Vec<f32> {
        // Reflected edges, as in the reference implementation.
        let half = FFT / 2;
        let mut padded = vec![0.0f32; SAMPLES + FFT];
        let used = samples.len().min(SAMPLES);
        padded[half..half + used].copy_from_slice(&samples[..used]);
        for i in 0..half {
            padded[half - 1 - i] = padded[half + 1 + i];
        }
        let mut out = vec![0.0f32; MELS * FRAMES];
        let mut input = self.fft.make_input_vec();
        let mut spectrum: Vec<Complex<f32>> = self.fft.make_output_vec();
        let mut peak = f32::NEG_INFINITY;
        for frame in 0..FRAMES {
            for i in 0..FFT {
                input[i] = padded[frame * HOP + i] * self.shape[i];
            }
            self.fft
                .process(&mut input, &mut spectrum)
                .expect("buffer sizes come from the plan");
            for (mel, (first, weights)) in self.filters.iter().enumerate() {
                let sum: f32 = weights
                    .iter()
                    .zip(&spectrum[*first..])
                    .map(|(w, s)| w * s.norm_sqr())
                    .sum();
                let value = sum.max(1e-10).log10();
                peak = peak.max(value);
                out[mel * FRAMES + frame] = value;
            }
        }
        for value in &mut out {
            *value = (value.max(peak - 8.0) + 4.0) / 4.0;
        }
        out
    }
}

/// Languages in the order of their tokens.
const LANGUAGES: &str = "en zh de es ru ko fr ja pt tr pl ca nl ar sv it id hi fi vi he uk el ms cs ro da hu ta no th ur hr bg lt la mi ml cy sk te fa lv bn sr az sl kn et mk br eu is hy ne mn bs kk sq sw gl mr pa si km sn yo so af oc ka be tg sd gu am yi lo uz fo ht ps tk nn mt sa lb my bo tl mg as tt haw ln ha ba jw su yue";
