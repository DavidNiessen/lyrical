use std::collections::HashMap;
use std::path::Path;

use ort::session::Session;
use ort::value::TensorRef;

use super::Runtime;
use crate::error::{Error, Result};

pub const RATE: u32 = 16_000;
const BLANK: usize = 0;

/// Knows when each letter is sung (a CTC speech model).
pub struct Aligner {
    session: Session,
    letters: HashMap<char, usize>,
    space: usize,
}

/// Letter probabilities over time for one stretch of audio.
pub struct Emissions {
    values: Vec<f32>,
    width: usize,
    pub frames: usize,
    /// Seconds per frame.
    pub step: f64,
}

/// Start, end and confidence of a word, in seconds from the start of the audio.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub start: f64,
    pub end: f64,
    pub confidence: f32,
}

impl Aligner {
    pub fn load(runtime: &Runtime, model: &Path, tokens: &Path) -> Result<Self> {
        let mut letters = HashMap::new();
        for line in std::fs::read_to_string(tokens)?.lines() {
            let Some((text, id)) = line.rsplit_once(' ') else {
                continue;
            };
            let mut chars = text.chars();
            if let (Some(letter), None, Ok(id)) = (chars.next(), chars.next(), id.parse()) {
                letters.entry(letter).or_insert(id);
            }
        }
        let space = *letters
            .get(&' ')
            .ok_or_else(|| Error::Model("token list has no space".into()))?;
        let quantized = model
            .file_name()
            .is_some_and(|name| name.to_string_lossy().contains("int8"));
        Ok(Self {
            // Quantized weights only pay off on the processor.
            session: runtime.load(model, !quantized)?,
            letters,
            space,
        })
    }

    /// Listens to up to 30 seconds of audio at [`RATE`].
    pub fn listen(&mut self, samples: &[f32]) -> Result<Emissions> {
        // Whole seconds keep the number of distinct shapes small.
        let second = RATE as usize;
        let length = samples.len().div_ceil(second * 5).max(1) * second * 5;
        let mean = samples.iter().sum::<f32>() / samples.len().max(1) as f32;
        let variance =
            samples.iter().map(|s| (s - mean).powi(2)).sum::<f32>() / samples.len().max(1) as f32;
        let scale = 1.0 / (variance + 1e-7).sqrt();
        let mut input = vec![0.0f32; length];
        for (out, sample) in input.iter_mut().zip(samples) {
            *out = (sample - mean) * scale;
        }
        let tensor = TensorRef::from_array_view(([1usize, length], &input[..]))?;
        let outputs = self.session.run(ort::inputs![tensor])?;
        let (shape, logits) = outputs[0].try_extract_tensor::<f32>()?;
        let (total, width) = (shape[1] as usize, shape[2] as usize);
        let step = length as f64 / RATE as f64 / total as f64;
        let frames = ((samples.len() as f64 / RATE as f64 / step).ceil() as usize).min(total);
        let mut values = logits[..frames * width].to_vec();
        for row in values.chunks_exact_mut(width) {
            let peak = row.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            let sum: f32 = row.iter().map(|v| (v - peak).exp()).sum();
            let norm = peak + sum.ln();
            row.iter_mut().for_each(|v| *v -= norm);
        }
        Ok(Emissions {
            values,
            width,
            frames,
            step,
        })
    }

    /// Log likelihood of a text, comparable between texts for the same audio.
    /// Unlike a transcriber this model knows sounds only, not plausible phrases.
    pub fn likelihood(&self, emissions: &Emissions, words: &[String]) -> f32 {
        let targets = self.targets(words);
        viterbi(emissions, &targets, self.space).map_or(f32::NEG_INFINITY, |(_, score)| score)
    }

    /// Letters of all words, with a space between them.
    fn targets(&self, words: &[String]) -> Vec<(usize, usize)> {
        let mut targets: Vec<(usize, usize)> = Vec::new();
        for (number, word) in words.iter().enumerate() {
            let ids: Vec<usize> = word
                .chars()
                .flat_map(char::to_lowercase)
                .filter_map(|c| self.letters.get(&c).copied())
                .filter(|&id| id != self.space)
                .collect();
            if ids.is_empty() {
                continue;
            }
            if !targets.is_empty() {
                targets.push((self.space, usize::MAX));
            }
            targets.extend(ids.into_iter().map(|id| (id, number)));
        }
        targets
    }

    /// Finds when each word is sung. `None` for words without known letters.
    pub fn align(&self, emissions: &Emissions, words: &[String]) -> Vec<Option<Span>> {
        let targets = self.targets(words);
        let mut spans = vec![None; words.len()];
        let Some((path, _)) = viterbi(emissions, &targets, self.space) else {
            return spans;
        };
        let mut scores: Vec<(f32, u32)> = vec![(0.0, 0); words.len()];
        for (frame, &state) in path.iter().enumerate() {
            let Some(target) = state else { continue };
            let (id, word) = targets[target];
            if word == usize::MAX {
                continue;
            }
            let start = frame as f64 * emissions.step;
            let end = start + emissions.step;
            let span = spans[word].get_or_insert(Span {
                start,
                end,
                confidence: 0.0,
            });
            span.end = end;
            // How sure the model is of this letter once it hears one at all.
            // Effects on a voice make it favor silence without confusing it.
            let row = &emissions.values[frame * emissions.width..][..emissions.width];
            let sound = (1.0 - row[BLANK].exp()).max(1e-6);
            let chance = (row[id].exp() / sound).min(1.0);
            scores[word].0 += chance;
            scores[word].1 += 1;
        }
        for (span, (sum, count)) in spans.iter_mut().zip(scores) {
            if let Some(span) = span {
                span.confidence = sum / count.max(1) as f32;
            }
        }
        spans
    }
}

/// Best path through the letters. Returns the target active at each frame.
fn viterbi(
    emissions: &Emissions,
    targets: &[(usize, usize)],
    space: usize,
) -> Option<(Vec<Option<usize>>, f32)> {
    let states = targets.len() * 2 + 1;
    let frames = emissions.frames;
    if targets.is_empty() || frames < targets.len() {
        return None;
    }
    let row = |frame: usize| &emissions.values[frame * emissions.width..][..emissions.width];
    let score = |frame: usize, state: usize| {
        let row = row(frame);
        if state.is_multiple_of(2) {
            // Between words the model may write a blank or stretch the space.
            let next_to_space = (state > 0 && targets[state / 2 - 1].0 == space)
                || targets.get(state / 2).is_some_and(|t| t.0 == space);
            if next_to_space {
                row[BLANK].max(row[space])
            } else {
                row[BLANK]
            }
        } else {
            row[targets[state / 2].0]
        }
    };
    let mut best = vec![f32::NEG_INFINITY; states];
    let mut from = vec![0u8; states * frames];
    best[0] = score(0, 0);
    best[1] = score(0, 1);
    for frame in 1..frames {
        let mut next = vec![f32::NEG_INFINITY; states];
        for state in 0..states {
            let mut choice = (best[state], 0u8);
            if state >= 1 && best[state - 1] > choice.0 {
                choice = (best[state - 1], 1);
            }
            let skips_blank =
                state >= 2 && state % 2 == 1 && targets[state / 2].0 != targets[state / 2 - 1].0;
            if skips_blank && best[state - 2] > choice.0 {
                choice = (best[state - 2], 2);
            }
            if choice.0 > f32::NEG_INFINITY {
                next[state] = choice.0 + score(frame, state);
                from[frame * states + state] = choice.1;
            }
        }
        best = next;
    }
    let mut state = if best[states - 1] >= best[states - 2] {
        states - 1
    } else {
        states - 2
    };
    if best[state] == f32::NEG_INFINITY {
        return None;
    }
    let score = best[state];
    let mut path = vec![None; frames];
    for frame in (0..frames).rev() {
        path[frame] = (state % 2 == 1).then_some(state / 2);
        state -= from[frame * states + state] as usize;
    }
    Some((path, score))
}
