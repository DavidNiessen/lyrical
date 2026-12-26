//! Builds the timed lyrics of one track.
//!
//! The words always come from the audio of the actual file. Published lyrics
//! only correct the spelling of what was heard, and only where the speech
//! model agrees that the published words are what is being sung. Timing never
//! comes from outside, so extended intros, cuts and repeats cannot shift it.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

use super::fit::{Fit, HeardWord, Piece, fit};
use super::phrases::Loudness;
use super::restore;
use super::search::Published;
use super::text;
use super::{Line, Lyrics, Origin, Reference, Word};
use crate::audio::decode::Audio;
use crate::audio::resample::resample;
use crate::error::{Error, Result};
use crate::models::Runtime;
use crate::models::align::{Aligner, Emissions, Span};
use crate::models::separate::{self, Separator};
use crate::models::transcribe::{Heard, Transcriber};

const RATE: u32 = 16_000;
/// Above this the transcriber is rarely wrong.
const SURE: f32 = -0.45;
/// Below this it is guessing.
const LOST: f32 = -0.95;

/// Files of the speech models.
#[derive(Clone, Debug)]
pub struct ModelFiles {
    pub separate: PathBuf,
    pub encoder: PathBuf,
    pub decoder: PathBuf,
    pub vocabulary: PathBuf,
    pub merges: PathBuf,
    pub align: PathBuf,
    pub letters: PathBuf,
}

impl ModelFiles {
    pub fn within(folder: &Path) -> Self {
        Self {
            separate: folder.join("separate.onnx"),
            encoder: folder.join("encoder.onnx"),
            decoder: folder.join("decoder.onnx"),
            vocabulary: folder.join("vocab.json"),
            merges: folder.join("merges.txt"),
            align: folder.join("align.int8.onnx"),
            letters: folder.join("align.tokens.txt"),
        }
    }
}

pub struct Studio {
    separator: Separator,
    transcriber: Transcriber,
    aligner: Aligner,
}

/// Vocals of a track at the rate of the speech models.
pub struct Vocals {
    pub samples: Vec<f32>,
    /// The full mix, for voices the separation loses.
    pub mix: Vec<f32>,
}

/// One phrase with everything known about it.
struct Phrase {
    range: Range<f64>,
    heard: Heard,
    text: String,
    confidence: f32,
    language: String,
}

/// Search for published lyrics, called with nothing but a wish to know.
pub type Lookup<'a> = dyn FnMut() -> Vec<Published> + 'a;

impl Studio {
    pub fn open(runtime: &Runtime, files: &ModelFiles) -> Result<Self> {
        Ok(Self {
            separator: Separator::load(runtime, &files.separate)?,
            transcriber: Transcriber::load(
                runtime,
                &files.encoder,
                &files.decoder,
                &files.vocabulary,
                &files.merges,
            )?,
            aligner: Aligner::load(runtime, &files.align, &files.letters)?,
        })
    }

    pub fn isolate(&mut self, audio: Audio, progress: impl FnMut(f32) -> bool) -> Result<Vocals> {
        let audio = audio.resampled(separate::RATE);
        let vocals = self.separator.vocals(&audio, progress)?;
        let (samples, mix) = rayon::join(
            || resample(&vocals, separate::RATE, RATE),
            || resample(&audio.mono(), separate::RATE, RATE),
        );
        Ok(Vocals { samples, mix })
    }

    /// `progress` returns false to stop.
    pub fn write(
        &mut self,
        vocals: &Vocals,
        lookup: &mut Lookup,
        mut progress: impl FnMut(f32) -> bool,
    ) -> Result<Lyrics> {
        let loudness = Loudness::of(&vocals.samples, RATE);
        let ranges = loudness.phrases(28.0);
        let steps = ranges.len().max(1) as f32;
        let mut phrases = Vec::new();
        for (i, range) in ranges.into_iter().enumerate() {
            if !progress(i as f32 / steps * 0.8) {
                return Err(Error::Cancelled);
            }
            phrases.extend(self.hear(vocals, range)?);
        }
        let Some(language) = main_language(&phrases) else {
            return Ok(Lyrics::default());
        };
        for phrase in &mut phrases {
            // One odd phrase in another language is usually a mistake.
            if phrase.language != language && phrase.confidence < SURE {
                let again = self.transcriber.transcribe(&phrase.heard, &language)?;
                if again.confidence > phrase.confidence - 0.25 {
                    phrase.text = again.text;
                    phrase.confidence = again.confidence;
                    phrase.language = language.clone();
                }
            }
        }
        phrases.retain(|p| p.confidence > LOST - 0.35 && !is_noise(&p.text));

        let (reference, published) = choose(&phrases, lookup());
        let known = Known::new(&phrases, published);
        let silence = self.transcriber.listen(&[0.0; RATE as usize])?;
        let mut priors = HashMap::new();
        let mut lines = Vec::new();
        for number in 0..phrases.len() {
            if !progress(0.8 + 0.2 * number as f32 / phrases.len() as f32) {
                return Err(Error::Cancelled);
            }
            let range = &phrases[number].range;
            let from = (range.start * RATE as f64) as usize;
            let to = ((range.end * RATE as f64) as usize).min(vocals.samples.len());
            let emissions = self.aligner.listen(&vocals.samples[from..to])?;
            let mut sentences = self.rewrite(&phrases[number], number, &known, &emissions)?;
            if self.is_doubtful(&emissions, &sentences) {
                if let Some(better) =
                    self.recognize(&phrases[number], &known, &silence, &mut priors)?
                {
                    sentences = better;
                }
            }
            lines.extend(self.time(&loudness, &phrases[number], &emissions, sentences));
        }
        lines.sort_by(|a, b| a.start().total_cmp(&b.start()));
        settle(&mut lines);
        Ok(Lyrics {
            language: Some(language),
            reference,
            lines,
        })
    }

    /// Transcribes one phrase, trying harder when the voice is hard to hear.
    fn hear(&mut self, vocals: &Vocals, range: Range<f64>) -> Result<Option<Phrase>> {
        let cut = |samples: &[f32]| {
            let from = (range.start * RATE as f64) as usize;
            let to = ((range.end * RATE as f64) as usize).min(samples.len());
            samples[from.min(to)..to].to_vec()
        };
        let mut voice = cut(&vocals.samples);
        if voice.is_empty() {
            return Ok(None);
        }
        restore::level(&mut voice);
        let mut best = self.try_hearing(&voice, range.clone())?;
        if best.confidence < SURE || is_noise(&best.text) {
            let opened = restore::unmuffle(&voice, RATE);
            let mut mix = cut(&vocals.mix);
            restore::level(&mut mix);
            for attempt in [opened, mix] {
                let other = self.try_hearing(&attempt, range.clone())?;
                let better = other.confidence > best.confidence + 0.05 && !is_noise(&other.text);
                if better || (is_noise(&best.text) && !is_noise(&other.text)) {
                    best = other;
                }
            }
        }
        Ok(Some(best))
    }

    fn try_hearing(&mut self, samples: &[f32], range: Range<f64>) -> Result<Phrase> {
        let heard = self.transcriber.listen(samples)?;
        let (language, _) = self.transcriber.languages(&heard)?.swap_remove(0);
        let transcript = self.transcriber.transcribe(&heard, &language)?;
        Ok(Phrase {
            range,
            heard,
            text: transcript.text,
            confidence: transcript.confidence,
            language,
        })
    }

    /// Replaces misheard words by known ones, wherever the models accept the
    /// replacement for this very audio.
    fn rewrite(
        &mut self,
        phrase: &Phrase,
        number: usize,
        known: &Known,
        emissions: &Emissions,
    ) -> Result<Vec<Sentence>> {
        let plain: Vec<Sentence> = sentences(&phrase.text)
            .into_iter()
            .map(|words| Sentence {
                words,
                origin: Origin::Heard,
                score: phrase.confidence,
            })
            .collect();
        for (fit, lines, origin) in [
            (&known.by_published, &known.published, Origin::Published),
            (&known.by_own, &known.own, Origin::Repeated),
        ] {
            let Some(candidate) = compose(fit, lines, &known.heard, number, origin) else {
                continue;
            };
            let text = join(&candidate);
            if text::words(&text).eq(text::words(&phrase.text)) {
                if origin == Origin::Published {
                    // Same words, better spelling and line breaks.
                    return Ok(with_score(candidate, phrase.confidence));
                }
                continue;
            }
            let score = self.score(&phrase.heard, &phrase.language, &text)?;
            let sound = self.aligner.likelihood(emissions, &all_words(&candidate))
                - self.aligner.likelihood(emissions, &all_words(&plain));
            tracing::debug!(
                "{:.1}s {origin:?} {score:.2} against {:.2}, sound {sound:+.1}: {text} / {}",
                phrase.range.start,
                phrase.confidence,
                phrase.text
            );
            // The transcriber leans towards common phrases. Where it prefers
            // its own words, the sound alone can still settle for the song's.
            let sounds_right = sound > 0.0 && score > -2.0;
            if score > phrase.confidence - tolerance(phrase.confidence) || sounds_right {
                return Ok(with_score(candidate, score.max(LOST)));
            }
        }
        Ok(plain)
    }

    /// Mean log probability of a text, whatever punctuation the model expects.
    fn score(&mut self, heard: &Heard, language: &str, text: &str) -> Result<f32> {
        let plain = text.trim_start_matches(['\'', '’']);
        let mut best = f32::NEG_INFINITY;
        for variant in [plain.to_owned(), format!("{plain}.")] {
            best = best.max(self.transcriber.score(heard, language, &variant)?);
        }
        Ok(best)
    }

    /// True when the second model cannot find the words in the audio.
    fn is_doubtful(&self, emissions: &Emissions, sentences: &[Sentence]) -> bool {
        let score = sentences.first().map_or(0.0, |s| s.score);
        score < SURE || agreement(&self.aligner, emissions, sentences) < 0.05
    }

    /// Decides which known line a barely audible phrase is. Picking from the
    /// song's own lines works long after open transcription has failed.
    fn recognize(
        &mut self,
        phrase: &Phrase,
        known: &Known,
        silence: &Heard,
        priors: &mut HashMap<String, f32>,
    ) -> Result<Option<Vec<Sentence>>> {
        let seconds = phrase.range.end - phrase.range.start;
        let mut ranked: Vec<(f32, f32, Vec<Sentence>)> = Vec::new();
        for candidate in known.candidates(seconds) {
            let text = join(&candidate);
            let score = self.score(&phrase.heard, &phrase.language, &text)?;
            let prior = match priors.get(&text) {
                Some(prior) => *prior,
                None => {
                    let prior = self.score(silence, &phrase.language, &text)?;
                    priors.insert(text, prior);
                    prior
                }
            };
            // What the audio adds over how likely the words are anyway.
            ranked.push((score - prior, score, candidate));
        }
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (gain, score, candidate) in ranked.iter().take(3) {
            tracing::debug!(
                "{:.1}s doubtful, gain {gain:.2} score {score:.2}: {} / {}",
                phrase.range.start,
                join(candidate),
                phrase.text
            );
        }
        let Some((gain, score, best)) = ranked.first().cloned() else {
            return Ok(None);
        };
        let runner_up = ranked
            .iter()
            .find(|(_, _, other)| !overlaps(&join(other), &join(&best)))
            .map_or(0.0, |(gain, _, _)| *gain);
        let accepted = gain > 1.5 && gain > runner_up + 0.4 && score > -1.6;
        Ok(accepted.then(|| with_score(best, score.max(LOST))))
    }

    fn time(
        &self,
        loudness: &Loudness,
        phrase: &Phrase,
        emissions: &Emissions,
        sentences: Vec<Sentence>,
    ) -> Vec<Line> {
        let agreement = agreement(&self.aligner, emissions, &sentences);
        let words = all_words(&sentences);
        let spans = self.aligner.align(emissions, &words);
        let spans = complete(spans, phrase.range.end - phrase.range.start);
        let mut timed = words.into_iter().zip(spans).map(|(text, span)| Word {
            text,
            start: phrase.range.start + span.start,
            end: phrase.range.start + span.end,
            confidence: span.confidence,
        });
        let mut lines = Vec::new();
        for sentence in sentences {
            let words: Vec<Word> = timed.by_ref().take(sentence.words.len()).collect();
            // Words only one model hears stay off the screen until the DJ
            // says otherwise. Better no line than a wrong one.
            let unconfirmed = sentence.origin == Origin::Heard && agreement < 0.02;
            for words in wrap(words, sentence.origin) {
                lines.push(Line {
                    hidden: sentence.score < LOST || unconfirmed,
                    words,
                    origin: sentence.origin,
                    confidence: sentence.score.exp(),
                });
            }
        }
        sustain(&mut lines, loudness, phrase.range.end);
        lines
    }
}

/// Mean letter confidence of the aligner over a text.
fn agreement(aligner: &Aligner, emissions: &Emissions, sentences: &[Sentence]) -> f32 {
    let spans = aligner.align(emissions, &all_words(sentences));
    let sum: f32 = spans.iter().flatten().map(|s| s.confidence).sum();
    sum / spans.len().max(1) as f32
}

/// Lines that are certain to exist, and how the transcript relates to them.
struct Known {
    heard: Vec<HeardWord>,
    published: Vec<Vec<String>>,
    /// A line that is clear once helps where the same words are filtered.
    own: Vec<Vec<String>>,
    by_published: Fit,
    by_own: Fit,
}

impl Known {
    fn new(phrases: &[Phrase], published: Vec<Vec<String>>) -> Self {
        let heard = heard_words(phrases);
        let own: Vec<Vec<String>> = phrases
            .iter()
            .filter(|p| p.confidence > -0.3)
            .flat_map(|p| sentences(&p.text))
            .filter(|s| s.len() >= 3)
            .collect();
        Self {
            by_published: fit(&heard, &published),
            by_own: fit(&heard, &own),
            heard,
            published,
            own,
        }
    }

    /// What could be sung within a phrase of this length.
    fn candidates(&self, seconds: f64) -> Vec<Vec<Sentence>> {
        let (lines, origin) = if self.published.is_empty() {
            (&self.own, Origin::Repeated)
        } else {
            (&self.published, Origin::Published)
        };
        let sentence = |words: &Vec<String>| Sentence {
            words: words.clone(),
            origin,
            score: 0.0,
        };
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            let mut options = vec![vec![sentence(line)]];
            if let Some(next) = lines.get(i + 1) {
                options.push(vec![sentence(line), sentence(next)]);
            }
            options.push(vec![sentence(line), sentence(line)]);
            for option in options {
                let words = option.iter().map(|s| s.words.len()).sum::<usize>() as f64;
                let key: Vec<String> = text::words(&join(&option)).collect();
                // Nobody sings eight words a second, or one in ten.
                let singable = words / seconds < 6.0 && seconds / words < 4.0;
                if singable && words > 1.0 && seen.insert(key) {
                    out.push(option);
                }
            }
        }
        out.truncate(160);
        out
    }
}

fn all_words(sentences: &[Sentence]) -> Vec<String> {
    sentences.iter().flat_map(|s| s.words.clone()).collect()
}

/// Whether two texts share most of their words.
fn overlaps(a: &str, b: &str) -> bool {
    let (a, b): (HashSet<String>, HashSet<String>) =
        (text::words(a).collect(), text::words(b).collect());
    let shared = a.intersection(&b).count() as f32;
    shared / a.len().min(b.len()).max(1) as f32 > 0.6
}

#[derive(Clone, Debug)]
struct Sentence {
    words: Vec<String>,
    origin: Origin,
    score: f32,
}

fn with_score(mut sentences: Vec<Sentence>, score: f32) -> Vec<Sentence> {
    sentences.iter_mut().for_each(|s| s.score = score);
    sentences
}

fn join(sentences: &[Sentence]) -> String {
    let words: Vec<&str> = sentences
        .iter()
        .flat_map(|s| s.words.iter().map(String::as_str))
        .collect();
    words.join(" ")
}

/// How much less likely a known text may be than the free transcript. The
/// free one is close to the most likely text by construction, so a small loss
/// is expected even when the known text is right.
fn tolerance(confidence: f32) -> f32 {
    if confidence > -0.2 { 0.25 } else { 0.45 }
}

fn heard_words(phrases: &[Phrase]) -> Vec<HeardWord> {
    phrases
        .iter()
        .enumerate()
        .flat_map(|(phrase, p)| {
            p.text
                .split_whitespace()
                .filter(|w| !text::normalize(w).is_empty())
                .map(move |word| HeardWord {
                    text: word.to_owned(),
                    phrase,
                })
        })
        .collect()
}

/// Picks the published text that explains the transcript, if any does.
fn choose(phrases: &[Phrase], found: Vec<Published>) -> (Option<Reference>, Vec<Vec<String>>) {
    let clear: Vec<HeardWord> = heard_words(phrases)
        .into_iter()
        .filter(|w| phrases[w.phrase].confidence > SURE)
        .collect();
    let mut best: Option<(f32, Reference, Vec<Vec<String>>)> = None;
    for published in found {
        let lines: Vec<Vec<String>> = published
            .lines
            .iter()
            .map(|l| l.split_whitespace().map(str::to_owned).collect())
            .collect();
        let result = fit(&clear, &lines);
        tracing::debug!(
            "{} by {}: covers {:.2}, {} words",
            published.title,
            published.artist,
            result.coverage,
            result.matched
        );
        // Short vocal hooks need to match almost entirely.
        let needed = if clear.len() < 12 { 0.85 } else { 0.55 };
        if result.matched < 3 || result.coverage < needed {
            continue;
        }
        if best
            .as_ref()
            .is_none_or(|(c, _, _)| result.coverage > *c + 0.005)
        {
            let reference = Reference {
                id: published.id,
                title: published.title,
                artist: published.artist,
                coverage: result.coverage,
            };
            best = Some((result.coverage, reference, lines));
        }
    }
    match best {
        Some((_, reference, lines)) => (Some(reference), lines),
        None => (None, Vec::new()),
    }
}

/// Text of one phrase after fitting. `None` when no known line touches it.
fn compose(
    fit: &Fit,
    lines: &[Vec<String>],
    heard: &[HeardWord],
    phrase: usize,
    origin: Origin,
) -> Option<Vec<Sentence>> {
    let mut out = Vec::new();
    let mut known = false;
    for piece in &fit.pieces {
        match piece {
            Piece::Known {
                line,
                from,
                phrases,
                agreement,
                ..
            } => {
                let words: Vec<String> = phrases
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| **p == phrase)
                    .map(|(i, _)| lines[*line][from + i].clone())
                    .collect();
                if words.is_empty() {
                    continue;
                }
                if *agreement < 0.4 {
                    return None;
                }
                known = true;
                out.push(Sentence {
                    words,
                    origin,
                    score: 0.0,
                });
            }
            Piece::Heard { words } => {
                let words: Vec<String> = heard[words.clone()]
                    .iter()
                    .filter(|w| w.phrase == phrase)
                    .map(|w| w.text.trim_end_matches(['.', ',', ';', ':']).to_owned())
                    .collect();
                if !words.is_empty() {
                    out.push(Sentence {
                        words,
                        origin: Origin::Heard,
                        score: 0.0,
                    });
                }
            }
        }
    }
    known.then_some(out)
}

fn main_language(phrases: &[Phrase]) -> Option<String> {
    let mut scores: Vec<(&str, f32)> = Vec::new();
    for phrase in phrases {
        if is_noise(&phrase.text) || phrase.confidence < LOST {
            continue;
        }
        let words = phrase.text.split_whitespace().count() as f32;
        let weight = words * phrase.confidence.exp();
        match scores.iter_mut().find(|(l, _)| *l == phrase.language) {
            Some((_, score)) => *score += weight,
            None => scores.push((&phrase.language, weight)),
        }
    }
    scores
        .into_iter()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(language, _)| language.to_owned())
}

/// Things transcribers write when nobody is singing.
fn is_noise(text: &str) -> bool {
    let plain = text.trim();
    let wrapped = |open: char, close: char| plain.starts_with(open) && plain.ends_with(close);
    if wrapped('*', '*') || wrapped('[', ']') || wrapped('(', ')') || wrapped('♪', '♪') {
        return true;
    }
    let words: Vec<String> = text::words(plain).collect();
    if words.is_empty() {
        return true;
    }
    let flat = words.join(" ");
    const CREDITS: [&str; 10] = [
        "thanks for watching",
        "thank you for watching",
        "thank you",
        "please subscribe",
        "subtitles by",
        "untertitel",
        "amara org",
        "copyright",
        "sous titres",
        "vielen dank furs zuschauen",
    ];
    CREDITS.iter().any(|c| {
        if c.split(' ').count() < 3 {
            flat == *c || (c.len() > 9 && flat.starts_with(c))
        } else {
            flat.contains(c)
        }
    })
}

/// Splits a transcript where it has punctuation.
fn sentences(text: &str) -> Vec<Vec<String>> {
    let mut out = vec![Vec::new()];
    for word in text.split_whitespace() {
        if text::normalize(word).is_empty() {
            continue;
        }
        let ends = word.ends_with(['.', ',', '!', '?', ';', ':', '…']);
        out.last_mut()
            .expect("never empty")
            .push(word.trim_end_matches(['.', ',', ';', ':', '…']).to_owned());
        let long_enough = out.last().is_some_and(|s: &Vec<String>| s.len() >= 3);
        if ends && long_enough {
            out.push(Vec::new());
        }
    }
    out.retain(|s| !s.is_empty());
    out
}

/// Fills in words the aligner could not place, such as symbols.
fn complete(spans: Vec<Option<Span>>, length: f64) -> Vec<Span> {
    let mut out = Vec::with_capacity(spans.len());
    for i in 0..spans.len() {
        let before = out.last().map_or(0.0, |s: &Span| s.end);
        out.push(spans[i].unwrap_or_else(|| {
            let gap = spans[i..].iter().take_while(|s| s.is_none()).count();
            let after = spans[i + gap..]
                .first()
                .and_then(|s| s.map(|s| s.start))
                .unwrap_or(length)
                .max(before);
            let share = ((after - before) / gap as f64).min(0.4);
            Span {
                start: before,
                end: before + share,
                confidence: 0.0,
            }
        }));
    }
    out
}

const LONGEST_LINE: usize = 38;

/// Breaks long lines, preferably where the singer pauses.
fn wrap(words: Vec<Word>, origin: Origin) -> Vec<Vec<Word>> {
    let length = |words: &[Word]| {
        words
            .iter()
            .map(|w| w.text.chars().count() + 1)
            .sum::<usize>()
    };
    // Published line breaks are musical, so they get more room.
    let limit = if origin == Origin::Published {
        60
    } else {
        LONGEST_LINE
    };
    let gap = |i: usize| words[i].start - words[i - 1].end;
    let rest = (1..words.len()).find(|&i| gap(i) > 1.6);
    if words.len() < 2 || (rest.is_none() && length(&words) <= limit) {
        return vec![words];
    }
    let cut = rest.unwrap_or_else(|| {
        let total = length(&words) as f64;
        (1..words.len())
            .max_by(|&a, &b| {
                let value = |i: usize| {
                    let balance = (length(&words[..i]) as f64 / total - 0.5).abs();
                    gap(i).min(0.8) - balance * 1.2
                };
                value(a).total_cmp(&value(b))
            })
            .expect("at least two words")
    });
    let mut head = words;
    let tail = head.split_off(cut);
    let mut out = wrap(head, origin);
    out.extend(wrap(tail, origin));
    out
}

/// Lets words last as long as the voice holds them.
fn sustain(lines: &mut [Line], loudness: &Loudness, end: f64) {
    let starts: Vec<f64> = lines
        .iter()
        .flat_map(|l| l.words.iter().map(|w| w.start))
        .collect();
    let mut index = 0;
    for word in lines.iter_mut().flat_map(|l| l.words.iter_mut()) {
        index += 1;
        let limit = starts
            .get(index)
            .copied()
            .unwrap_or(end)
            .min(word.start + 4.0);
        let mut at = word.end;
        while at + 0.02 <= limit && loudness.is_voiced(at) {
            at += 0.02;
        }
        word.end = at.max(word.end).min(limit.max(word.start + 0.04));
        if limit - word.end < 0.12 && limit > word.end {
            word.end = limit;
        }
    }
}

/// Makes sure times only ever move forward.
fn settle(lines: &mut Vec<Line>) {
    lines.retain(|l| !l.words.is_empty());
    let mut last = 0.0;
    for word in lines.iter_mut().flat_map(|l| l.words.iter_mut()) {
        word.start = word.start.max(last);
        word.end = word.end.max(word.start + 0.04);
        last = word.start;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, start: f64, end: f64) -> Word {
        Word {
            text: text.into(),
            start,
            end,
            confidence: 1.0,
        }
    }

    #[test]
    fn recognizes_invented_text() {
        for text in [
            "*music*",
            "[Applause]",
            "♪♪ ♪♪",
            ".",
            "Thanks for watching!",
            "Thank you.",
        ] {
            assert!(is_noise(text), "{text}");
        }
        for text in ["Thank you for the music", "Move your body"] {
            assert!(!is_noise(text), "{text}");
        }
    }

    #[test]
    fn breaks_lines_at_a_rest() {
        let words = vec![
            word("over", 0.0, 0.3),
            word("there", 0.3, 0.6),
            word("someone", 4.0, 4.5),
        ];
        let lines = wrap(words, Origin::Heard);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1][0].text, "someone");
    }

    #[test]
    fn keeps_lines_short_enough_to_read() {
        let words = (0..30)
            .map(|i| word("lantern", i as f64 * 0.4, i as f64 * 0.4 + 0.3))
            .collect();
        for line in wrap(words, Origin::Heard) {
            assert!(line.len() * 8 <= LONGEST_LINE + 1);
        }
    }

    #[test]
    fn places_words_without_letters() {
        let known = Span {
            start: 1.0,
            end: 1.5,
            confidence: 0.9,
        };
        let spans = complete(vec![Some(known), None, None], 3.0);
        assert!(spans[1].start >= 1.5 && spans[2].start >= spans[1].end);
        assert!(spans[2].end <= 3.0);
    }

    #[test]
    fn splits_at_punctuation() {
        assert_eq!(sentences("Hold the line, until the morning.").len(), 2);
        assert_eq!(sentences("Oh, oh, oh").len(), 1);
    }
}
