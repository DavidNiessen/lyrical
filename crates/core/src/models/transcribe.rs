use std::collections::HashMap;
use std::f32::consts::TAU;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ort::session::{Session, SessionInputValue};
use ort::value::TensorRef;
use rayon::prelude::*;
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

/// Texts judged in one go. One question at a time leaves the graphics card
/// waiting for most of the time.
pub const TOGETHER: usize = 8;

const END: u32 = 50_257;
const START: u32 = 50_258;
const FIRST_LANGUAGE: u32 = 50_259;
const LAST_LANGUAGE: u32 = 50_358;
const TRANSCRIBE: u32 = 50_360;
const NO_TIMESTAMPS: u32 = 50_364;
const SPACE: usize = 220;
/// One impossible word should not outweigh all others.
const UNTHINKABLE: f32 = -12.0;

#[derive(Clone, Debug)]
pub struct Transcript {
    pub text: String,
    /// Mean log probability per token.
    pub confidence: f32,
}

pub struct Heard {
    states: Vec<f32>,
    state_shape: [usize; 3],
}

/// Turns sung or spoken audio into text (Whisper).
pub struct Transcriber {
    encoder: Session,
    decoder: Session,
    /// The same model, set up for [`TOGETHER`] texts.
    jury: Session,
    mel: MelSpectrogram,
    vocabulary: Vec<Vec<u8>>,
    spelling: Spelling,
    languages: Vec<String>,
    /// What was written about this track so far.
    memory: Vec<Vec<u32>>,
    effort: Effort,
}

/// Where the time went, for the log.
#[derive(Clone, Copy, Debug, Default)]
pub struct Effort {
    pub listens: u32,
    pub listening: Duration,
    pub looks: u32,
    pub looking: Duration,
}

impl Transcriber {
    pub fn load(
        runtime: &Runtime,
        encoder: &Path,
        decoder: &Path,
        vocabulary: &Path,
        merges: &Path,
    ) -> Result<Self> {
        let vocabulary = read_vocabulary(vocabulary)?;
        Ok(Self {
            encoder: runtime.load_shaped(encoder, true, &[("batch_size", 1)])?,
            decoder: runtime.load_shaped(decoder, true, &[("batch_size", 1)])?,
            jury: runtime.load_shaped(decoder, true, &[("batch_size", TOGETHER as i64)])?,
            mel: MelSpectrogram::new(),
            spelling: Spelling::load(&vocabulary, merges)?,
            vocabulary,
            languages: LANGUAGES.split(' ').map(str::to_owned).collect(),
            memory: Vec::new(),
            effort: Effort::default(),
        })
    }

    /// Encodes up to 30 seconds of audio at [`RATE`].
    pub fn listen(&mut self, samples: &[f32]) -> Result<Heard> {
        let begun = Instant::now();
        let features = self.mel.compute(samples);
        let tensor = TensorRef::from_array_view(([1usize, MELS, FRAMES], &features[..]))?;
        let outputs = self.encoder.run(ort::inputs![tensor])?;
        let (shape, states) = outputs[0].try_extract_tensor::<f32>()?;
        let heard = Heard {
            states: states.to_vec(),
            state_shape: [shape[0] as usize, shape[1] as usize, shape[2] as usize],
        };
        self.effort.listens += 1;
        self.effort.listening += begun.elapsed();
        Ok(heard)
    }

    /// The work since the last [`Self::forget`].
    pub fn effort(&self) -> Effort {
        self.effort
    }

    /// Probability of each language, most likely first.
    pub fn languages(&mut self, heard: &Heard) -> Result<Vec<(String, f32)>> {
        let logits = self.predict_last(heard, &[START])?;
        let range = FIRST_LANGUAGE as usize..=LAST_LANGUAGE as usize;
        let mut scores = logits[range].to_vec();
        softmax(&mut scores);
        let mut named: Vec<(String, f32)> = self.languages.iter().cloned().zip(scores).collect();
        named.sort_by(|a, b| b.1.total_cmp(&a.1));
        Ok(named)
    }

    /// Starts with a new track, whose words have nothing to do with the last.
    pub fn forget(&mut self) {
        self.memory.clear();
        self.effort = Effort::default();
    }

    pub fn transcribe(&mut self, heard: &Heard, language: &str) -> Result<Transcript> {
        let prompt = self.prompt(language)?;
        let mut tokens = prompt.to_vec();
        let mut sum = 0.0;
        let limit = *LENGTHS.last().expect("not empty");
        'text: while tokens.len() < limit {
            // Songs repeat themselves. Guessed words fill the padding, so
            // checking them is free, and only those the model would have
            // written anyway are kept.
            let room = length_for(tokens.len())? - tokens.len();
            let draft = guess(&self.memory, &tokens[prompt.len()..], room);
            let from = tokens.len() - 1;
            let mut input = tokens.clone();
            input.extend(&draft);
            let (logits, width) = self.predict(heard, &input)?;
            for step in 0..=draft.len() {
                let row = &logits[(from + step) * width..][..width];
                let (best, chance) = next_word(row, tokens.len() == prompt.len());
                sum += chance.max(1e-9).ln();
                if best == END {
                    break 'text;
                }
                tokens.push(best);
                if is_stuck(&tokens[prompt.len()..]) || tokens.len() >= limit {
                    break 'text;
                }
                if draft.get(step) != Some(&best) {
                    break;
                }
            }
        }
        let words = &tokens[prompt.len()..];
        let bytes: Vec<u8> = words
            .iter()
            .flat_map(|&t| self.vocabulary[t as usize].iter().copied())
            .collect();
        let transcript = Transcript {
            text: String::from_utf8_lossy(&bytes).trim().to_owned(),
            confidence: sum / (words.len() + 1) as f32,
        };
        if !words.is_empty() {
            self.memory.push(words.to_vec());
        }
        Ok(transcript)
    }

    /// Mean log probability of `text` given the audio. Comparable with
    /// [`Transcript::confidence`], so a known line can be put to the test.
    pub fn score(&mut self, heard: &Heard, language: &str, text: &str) -> Result<f32> {
        let words = self.spell(text);
        Ok(self.score_words(heard, language, &words, None)?.0)
    }

    /// Like [`Self::score`], with or without a full stop at the end, whichever
    /// the model expects.
    pub fn score_sentence(&mut self, heard: &Heard, language: &str, text: &str) -> Result<f32> {
        let words = self.spell(text);
        let stopped = self.spell(&format!("{}.", text.trim()));
        // Usually the stop is one more token, and one look answers both.
        if let Some((&stop, before)) = stopped.split_last()
            && before == words
        {
            let (plain, stopped) = self.score_words(heard, language, &words, Some(stop))?;
            return Ok(plain.max(stopped));
        }
        let (plain, _) = self.score_words(heard, language, &words, None)?;
        let (stopped, _) = self.score_words(heard, language, &stopped, None)?;
        Ok(plain.max(stopped))
    }

    /// Like [`Self::score`] for many texts, given as tokens.
    pub fn score_many(
        &mut self,
        heard: &Heard,
        language: &str,
        texts: &[&[u32]],
    ) -> Result<Vec<f32>> {
        let prompt = self.prompt(language)?;
        let limit = LENGTHS[LENGTHS.len() - 1];
        let mut scores = vec![f32::NEG_INFINITY; texts.len()];
        let fitting: Vec<usize> = (0..texts.len())
            .filter(|&i| prompt.len() + texts[i].len() < limit)
            .collect();
        for group in fitting.chunks(TOGETHER) {
            if let [one] = group {
                scores[*one] = self.score_words(heard, language, texts[*one], None)?.0;
                continue;
            }
            let rows: Vec<Vec<u32>> = group
                .iter()
                .map(|&i| [&prompt[..], texts[i], &[END]].concat())
                .collect();
            for (&i, score) in group.iter().zip(self.judge(heard, &rows, prompt.len())?) {
                scores[i] = score;
            }
        }
        Ok(scores)
    }

    /// Scores of up to [`TOGETHER`] token rows, counted from `first`.
    fn judge(&mut self, heard: &Heard, rows: &[Vec<u32>], first: usize) -> Result<Vec<f32>> {
        let begun = Instant::now();
        let length = length_for(rows.iter().map(Vec::len).max().unwrap_or(0))?;
        let mut ids = vec![END as i64; TOGETHER * length];
        for (slots, row) in ids.chunks_mut(length).zip(rows) {
            for (slot, &token) in slots.iter_mut().zip(row) {
                *slot = token as i64;
            }
        }
        let [_, frames, size] = heard.state_shape;
        let states = heard.states.repeat(TOGETHER);
        let ids = TensorRef::from_array_view(([TOGETHER, length], &ids[..]))?;
        let states = TensorRef::from_array_view(([TOGETHER, frames, size], &states[..]))?;
        let options = ort::session::RunOptions::new()?
            .with_outputs(ort::session::OutputSelector::no_default().with("logits"));
        let inputs: Vec<(&str, SessionInputValue)> = vec![
            ("input_ids", ids.into()),
            ("encoder_hidden_states", states.into()),
        ];
        let outputs = self.jury.run_with_options(inputs, &options)?;
        let (shape, logits) = outputs["logits"].try_extract_tensor::<f32>()?;
        let width = shape[2] as usize;
        let scores = rows
            .par_iter()
            .enumerate()
            .map(|(i, row)| {
                let logits = &logits[i * length * width..];
                let sum: f32 = (first..row.len())
                    .map(|place| chance(logits, width, place, row[place]))
                    .sum();
                sum / (row.len() - first) as f32
            })
            .collect();
        self.effort.looks += 1;
        self.effort.looking += begun.elapsed();
        Ok(scores)
    }

    /// Log probability of each token to open the text.
    pub fn openings(&mut self, heard: &Heard, language: &str) -> Result<Vec<f32>> {
        let prompt = self.prompt(language)?;
        let mut row = self.predict_last(heard, &prompt)?;
        row.truncate(END as usize + 1);
        let peak = row.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let total = row.iter().map(|v| (v - peak).exp()).sum::<f32>().ln();
        for value in &mut row {
            *value = (*value - peak - total).max(UNTHINKABLE);
        }
        Ok(row)
    }

    pub fn spell(&self, text: &str) -> Vec<u32> {
        self.spelling.encode(&format!(" {}", text.trim()))
    }

    /// Scores of `words` as they are and with `stop` behind them.
    fn score_words(
        &mut self,
        heard: &Heard,
        language: &str,
        words: &[u32],
        stop: Option<u32>,
    ) -> Result<(f32, f32)> {
        const NEVER: f32 = f32::NEG_INFINITY;
        let mut tokens = self.prompt(language)?.to_vec();
        let first = tokens.len();
        tokens.extend(words);
        let limit = LENGTHS[LENGTHS.len() - 1];
        // The end mark needs a place too.
        if tokens.len() + 1 > limit {
            return Ok((NEVER, NEVER));
        }
        let stop = stop.filter(|_| tokens.len() + 2 <= limit);
        let end = tokens.len();
        tokens.extend(stop);
        let (logits, width) = self.predict(heard, &tokens)?;
        let chance = |place, token| chance(&logits, width, place, token);
        let sum: f32 = (first..end).map(|i| chance(i, tokens[i])).sum();
        let count = (end - first) as f32;
        let plain = (sum + chance(end, END)) / (count + 1.0);
        let stopped = stop.map_or(NEVER, |stop| {
            (sum + chance(end, stop) + chance(end + 1, END)) / (count + 2.0)
        });
        Ok((plain, stopped))
    }

    fn prompt(&self, language: &str) -> Result<[u32; 4]> {
        let position = self
            .languages
            .iter()
            .position(|l| l == language)
            .ok_or_else(|| Error::Model(format!("unknown language {language}")))?;
        Ok([
            START,
            FIRST_LANGUAGE + position as u32,
            TRANSCRIBE,
            NO_TIMESTAMPS,
        ])
    }

    /// Scores for the token after `tokens`.
    fn predict_last(&mut self, heard: &Heard, tokens: &[u32]) -> Result<Vec<f32>> {
        let (logits, width) = self.predict(heard, tokens)?;
        Ok(logits[(tokens.len() - 1) * width..].to_vec())
    }

    /// Scores for the token after each prefix of `tokens`, and their row width.
    fn predict(&mut self, heard: &Heard, tokens: &[u32]) -> Result<(Vec<f32>, usize)> {
        let begun = Instant::now();
        let length = length_for(tokens.len())?;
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
        let logits = logits[..tokens.len() * width].to_vec();
        self.effort.looks += 1;
        self.effort.looking += begun.elapsed();
        Ok((logits, width))
    }
}

/// Log probability of `token` at `place`, given everything before it.
fn chance(logits: &[f32], width: usize, place: usize, token: u32) -> f32 {
    let row = &logits[(place - 1) * width..][..END as usize + 1];
    let peak = row.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let total: f32 = row.iter().map(|v| (v - peak).exp()).sum();
    (row[token as usize] - peak - total.ln()).max(UNTHINKABLE)
}

fn length_for(tokens: usize) -> Result<usize> {
    LENGTHS
        .into_iter()
        .find(|&length| length >= tokens)
        .ok_or_else(|| Error::Model("transcript too long".into()))
}

/// The most likely next token of a transcript and its probability.
fn next_word(logits: &[f32], first: bool) -> (u32, f32) {
    // Only text and the end mark may follow.
    let mut logits = logits[..=END as usize].to_vec();
    if first {
        logits[END as usize] = f32::NEG_INFINITY;
        logits[SPACE] = f32::NEG_INFINITY;
    }
    softmax(&mut logits);
    let (best, &chance) = logits
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .expect("vocabulary is not empty");
    (best as u32, chance)
}

/// Guesses how a transcript goes on: like it did the last time these words
/// came up. At the start that is the last transcript, because a phrase that
/// is hard to hear is tried several times.
fn guess(memory: &[Vec<u32>], text: &[u32], room: usize) -> Vec<u32> {
    let follow = |words: &[u32]| words.iter().copied().take(room).collect::<Vec<_>>();
    if text.is_empty() {
        return memory.last().map(|words| follow(words)).unwrap_or_default();
    }
    for known in (1..=text.len().min(4)).rev() {
        let end = &text[text.len() - known..];
        let earlier =
            std::iter::once(&text[..text.len() - 1]).chain(memory.iter().rev().map(Vec::as_slice));
        for words in earlier {
            let place = words.windows(known).rposition(|w| w == end);
            if let Some(place) = place
                && place + known < words.len()
            {
                return follow(&words[place + known..]);
            }
        }
    }
    Vec::new()
}

/// Splits text into the model's tokens (byte pair encoding).
struct Spelling {
    ids: HashMap<Vec<u8>, u32>,
    ranks: HashMap<(Vec<u8>, Vec<u8>), usize>,
}

impl Spelling {
    fn load(vocabulary: &[Vec<u8>], merges: &Path) -> Result<Self> {
        let bytes = byte_spelling();
        let decode = |text: &str| -> Vec<u8> {
            text.chars()
                .filter_map(|c| bytes.get(&c).copied())
                .collect()
        };
        let ranks = std::fs::read_to_string(merges)?
            .lines()
            .filter(|line| !line.starts_with("#version"))
            .filter_map(|line| line.split_once(' '))
            .enumerate()
            .map(|(rank, (a, b))| ((decode(a), decode(b)), rank))
            .collect();
        let ids = vocabulary
            .iter()
            .enumerate()
            .take(END as usize)
            .map(|(id, text)| (text.clone(), id as u32))
            .collect();
        Ok(Self { ids, ranks })
    }

    fn encode(&self, text: &str) -> Vec<u32> {
        let mut out = Vec::new();
        for piece in pieces(text) {
            let mut parts: Vec<Vec<u8>> = piece.bytes().map(|b| vec![b]).collect();
            loop {
                let best = parts
                    .windows(2)
                    .enumerate()
                    .filter_map(|(i, pair)| {
                        let rank = self.ranks.get(&(pair[0].clone(), pair[1].clone()))?;
                        Some((*rank, i))
                    })
                    .min();
                let Some((_, at)) = best else { break };
                let tail = parts.remove(at + 1);
                parts[at].extend(tail);
            }
            out.extend(parts.iter().filter_map(|part| self.ids.get(part).copied()));
        }
        out
    }
}

/// Cuts text where the tokenizer never merges: words with their leading
/// space, contractions, numbers and punctuation.
fn pieces(text: &str) -> Vec<&str> {
    let kind = |c: char| {
        if c.is_alphabetic() {
            0
        } else if c.is_numeric() {
            1
        } else if c.is_whitespace() {
            2
        } else {
            3
        }
    };
    let mut out = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let contraction = ["'s", "'t", "'re", "'ve", "'m", "'ll", "'d"]
            .into_iter()
            .find(|c| rest.starts_with(c));
        let length = contraction.map(str::len).unwrap_or_else(|| {
            let skip = usize::from(rest.starts_with(' ') && rest.len() > 1);
            let first = rest[skip..].chars().next().map(kind);
            rest[skip..]
                .char_indices()
                .find(|(_, c)| Some(kind(*c)) != first)
                .map_or(rest.len(), |(i, _)| i + skip)
        });
        let (piece, tail) = rest.split_at(length);
        out.push(piece);
        rest = tail;
    }
    out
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
    let bytes = byte_spelling();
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

/// The printable character that stands for each byte.
fn byte_spelling() -> HashMap<char, u8> {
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
    bytes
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_text_like_the_tokenizer() {
        assert_eq!(
            pieces(" Don't stop, 24 hours"),
            [" Don", "'t", " stop", ",", " 24", " hours"]
        );
    }

    /// Needs the speech model: `LYRICAL_MODELS=folder cargo test -- --ignored`.
    #[test]
    #[ignore = "needs the speech model"]
    fn judges_many_texts_like_single_ones() {
        let folder = std::path::PathBuf::from(std::env::var_os("LYRICAL_MODELS").unwrap());
        let runtime = Runtime::new(crate::models::Processor::Cpu).unwrap();
        let decoder = folder.join("decoder.onnx");
        let load = |batch: usize| {
            runtime
                .load_shaped(&decoder, false, &[("batch_size", batch as i64)])
                .unwrap()
        };
        let mut transcriber = Transcriber {
            // Unused here, and the largest download by far.
            encoder: load(1),
            decoder: load(1),
            jury: load(TOGETHER),
            mel: MelSpectrogram::new(),
            vocabulary: Vec::new(),
            spelling: Spelling {
                ids: HashMap::new(),
                ranks: HashMap::new(),
            },
            languages: LANGUAGES.split(' ').map(str::to_owned).collect(),
            memory: Vec::new(),
            effort: Effort::default(),
        };
        let mut seed = 1u32;
        let mut random = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed >> 8
        };
        let heard = Heard {
            states: (0..1500 * 1280)
                .map(|_| (random() % 2000) as f32 / 1000.0 - 1.0)
                .collect(),
            state_shape: [1, 1500, 1280],
        };
        let texts: Vec<Vec<u32>> = (0..11)
            .map(|i| (0..3 + i * 3).map(|_| random() % 50_000).collect())
            .collect();
        let views: Vec<&[u32]> = texts.iter().map(Vec::as_slice).collect();
        let many = transcriber.score_many(&heard, "en", &views).unwrap();
        let openings = transcriber.openings(&heard, "en").unwrap();
        for (text, many) in views.iter().zip(many) {
            let (one, _) = transcriber.score_words(&heard, "en", text, None).unwrap();
            assert!((one - many).abs() < 0.02, "{one} alone, {many} together");
            let most = openings[text[0] as usize] / (text.len() + 1) as f32;
            assert!(one <= most + 0.02, "{one} above its limit {most}");
        }
    }

    #[test]
    fn guesses_from_earlier_words() {
        let memory = [vec![1, 2, 3, 4, 5], vec![7, 3, 9]];
        // The longest match counts, then the latest.
        assert_eq!(guess(&memory, &[8, 2, 3], 9), [4, 5]);
        assert_eq!(guess(&memory, &[8, 3], 9), [9]);
        assert_eq!(guess(&memory, &[1, 2], 2), [3, 4]);
        assert_eq!(guess(&memory, &[], 2), [7, 3]);
        assert!(guess(&memory, &[6], 9).is_empty());
        assert!(guess(&[], &[], 9).is_empty());
        // A chorus inside the same phrase.
        assert_eq!(guess(&[], &[1, 2, 3, 1], 9), [2, 3]);
    }

    #[test]
    fn notices_endless_loops_but_not_choruses() {
        let chorus = [5, 6, 7, 8].repeat(4);
        assert!(!is_stuck(&chorus));
        assert!(is_stuck(&[5, 6, 7, 8].repeat(9)));
    }
}
