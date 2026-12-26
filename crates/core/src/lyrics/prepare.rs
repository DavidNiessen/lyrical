//! Builds the timed lyrics of one track.
//!
//! The words always come from the audio of the actual file. Published lyrics
//! only correct the spelling of what was heard, and only where the speech
//! model agrees that the published words are what is being sung. Timing never
//! comes from outside, so extended intros, cuts and repeats cannot shift it.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Instant;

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
use crate::models::transcribe::{Heard, TOGETHER, Transcriber};

const RATE: u32 = 16_000;
/// Above this the transcriber is rarely wrong.
const SURE: f32 = -0.45;
/// Below this it is guessing.
const LOST: f32 = -0.95;
/// Support from the audio that a doubtful text needs, in nats per token.
const DOUBTFUL_GAIN: f32 = 1.3;

/// How far the best line has to be ahead of every other line.
const LEAD: f32 = 0.6;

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
pub type Lookup<'a> = dyn FnMut() -> Vec<Published> + Send + 'a;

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
        let begun = Instant::now();
        self.transcriber.forget();
        std::thread::scope(|scope| {
            let mut lookup = Some(lookup);
            let mut search = None;
            let mut phrases = Vec::new();
            for (i, range) in ranges.into_iter().enumerate() {
                if !progress(i as f32 / steps * 0.8) {
                    return Err(Error::Cancelled);
                }
                phrases.extend(self.hear(vocals, range)?);
                // Once there are words, look for them while hearing the rest.
                let clear = |p: &Phrase| p.confidence > LOST && !is_noise(&p.text);
                if phrases.last().is_some_and(clear)
                    && let Some(lookup) = lookup.take()
                {
                    search = Some(scope.spawn(lookup));
                }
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

            tracing::debug!(
                "{} phrases heard after {:.1?}",
                phrases.len(),
                begun.elapsed()
            );
            let found = match search {
                Some(search) => search.join().unwrap_or_default(),
                None => lookup.map(|lookup| lookup()).unwrap_or_default(),
            };
            tracing::debug!("{} texts found after {:.1?}", found.len(), begun.elapsed());
            let Choice {
                mut reference,
                lines: published,
                probation,
            } = choose(&phrases, found);
            let known = Known::new(&phrases, published, probation);
            let mut ears = Ears {
                silence: self.transcriber.listen(&[0.0; RATE as usize])?,
                priors: HashMap::new(),
            };
            let mut lines = Vec::new();
            for (number, phrase) in phrases.iter().enumerate() {
                if !progress(0.8 + 0.2 * number as f32 / phrases.len() as f32) {
                    return Err(Error::Cancelled);
                }
                let emissions = self.listen(vocals, &phrase.range)?;
                let sentences = self.rewrite(phrase, number, &known, &emissions)?;
                if !self.is_doubtful(&emissions, &sentences) {
                    lines.extend(self.time(&loudness, phrase, &emissions, sentences));
                    continue;
                }
                // Short pieces are easier to match against single lines.
                let length = phrase.range.end - phrase.range.start;
                let pieces = if length > 9.0 {
                    loudness.within(&phrase.range, 7.0)
                } else {
                    Vec::new()
                };
                let mut found = Vec::new();
                for range in pieces {
                    let Some(piece) = self.hear(vocals, range)? else {
                        continue;
                    };
                    if let Some(better) = self.recognize(&piece, &known, &mut ears)? {
                        let emissions = self.listen(vocals, &piece.range)?;
                        found.extend(self.time(&loudness, &piece, &emissions, better));
                    }
                }
                if !found.is_empty() {
                    lines.extend(found);
                    continue;
                }
                let better = if length > 9.0 {
                    None
                } else {
                    self.recognize(phrase, &known, &mut ears)?
                };
                let sentences = match better {
                    Some(better) => better,
                    None => self.question(phrase, sentences, &mut ears)?,
                };
                lines.extend(self.time(&loudness, phrase, &emissions, sentences));
            }
            tracing::debug!(
                "decided after {:.1?}, {:?}",
                begun.elapsed(),
                self.transcriber.effort()
            );
            if probation {
                let proofs = lines
                    .iter()
                    .filter(|l: &&Line| l.origin == Origin::Published)
                    .count();
                tracing::debug!("{proofs} lines speak for the unconfirmed text");
                if proofs < 3 {
                    lines.retain(|l| l.origin != Origin::Published);
                    reference = None;
                }
            }
            match &reference {
                None => doubt(&mut lines),
                Some(text) if text.coverage >= 0.6 => distrust(&mut lines),
                Some(_) => {}
            }
            lines.sort_by(|a, b| a.start().total_cmp(&b.start()));
            settle(&mut lines);
            Ok(Lyrics {
                language: Some(language),
                reference,
                lines,
            })
        })
    }

    /// Finds out when the words of one corrected line are sung. `vocals` is a
    /// short cut of the track that starts at `offset` seconds.
    pub fn retime(&mut self, vocals: &Vocals, offset: f64, text: &str) -> Result<Vec<Word>> {
        let words: Vec<String> = text.split_whitespace().map(str::to_owned).collect();
        let range = 0.0..vocals.samples.len() as f64 / RATE as f64;
        let emissions = self.listen(vocals, &range)?;
        let spans = complete(self.aligner.align(&emissions, &words), range.end);
        Ok(words
            .into_iter()
            .zip(spans)
            .map(|(text, span)| Word {
                text,
                start: offset + span.start,
                end: offset + span.end,
                confidence: span.confidence,
            })
            .collect())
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
            if origin == Origin::Published && known.probation {
                continue;
            }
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
            if origin == Origin::Published {
                let segments = segments(fit, lines, &known.heard, number);
                if let Some(mended) = self.mend(phrase, segments, emissions)? {
                    return Ok(mended);
                }
            }
        }
        Ok(plain)
    }

    /// Decides line by line where a phrase follows the confirmed text. One line
    /// that differs in this version should not cost the others.
    fn mend(
        &mut self,
        phrase: &Phrase,
        segments: Vec<Segment>,
        emissions: &Emissions,
    ) -> Result<Option<Vec<Sentence>>> {
        let mut chosen: Vec<Vec<String>> = segments.iter().map(|s| s.heard.clone()).collect();
        let mut accepted = vec![false; segments.len()];
        let mut score = phrase.confidence;
        let mut sound = self.aligner.likelihood(emissions, &chosen.concat());
        for (i, segment) in segments.iter().enumerate() {
            let Some(known) = &segment.known else {
                continue;
            };
            let flat =
                |words: &[String]| words.iter().map(|w| text::normalize(w)).collect::<String>();
            let before = std::mem::replace(&mut chosen[i], known.clone());
            // A different spelling needs no further proof.
            if text::similarity(&flat(known), &flat(&before)) >= 0.8 {
                accepted[i] = true;
                continue;
            }
            let words = chosen.concat();
            let trial = self.score(&phrase.heard, &phrase.language, &words.join(" "))?;
            let trial_sound = self.aligner.likelihood(emissions, &words);
            // The loss comes from this line alone, so it is judged on its length.
            let loss = (score - trial) * words.len() as f32 / known.len() as f32;
            tracing::debug!(
                "{:.1}s line loses {loss:.2}, sound {:+.1}: {} / {}",
                phrase.range.start,
                trial_sound - sound,
                known.join(" "),
                before.join(" ")
            );
            if loss < 0.9 || (trial_sound > sound && loss < 2.2) {
                accepted[i] = true;
                (score, sound) = (trial, trial_sound);
            } else {
                chosen[i] = before;
            }
        }
        if !accepted.contains(&true) {
            return Ok(None);
        }
        let mended = segments.into_iter().zip(chosen).zip(accepted);
        Ok(Some(
            mended
                .filter(|((_, words), _)| !words.is_empty())
                .map(|((_, words), accepted)| Sentence {
                    words,
                    origin: if accepted {
                        Origin::Published
                    } else {
                        Origin::Heard
                    },
                    score: phrase.confidence,
                })
                .collect(),
        ))
    }

    /// Mean log probability of a text, whatever punctuation the model expects.
    fn score(&mut self, heard: &Heard, language: &str, text: &str) -> Result<f32> {
        let plain = text.trim_start_matches(['\'', '’']);
        self.transcriber.score_sentence(heard, language, plain)
    }

    /// True when the second model cannot find the words in the audio.
    fn is_doubtful(&self, emissions: &Emissions, sentences: &[Sentence]) -> bool {
        let score = sentences.first().map_or(0.0, |s| s.score);
        score < SURE || agreement(&self.aligner, emissions, sentences) < 0.05
    }

    fn listen(&mut self, vocals: &Vocals, range: &Range<f64>) -> Result<Emissions> {
        let from = (range.start * RATE as f64) as usize;
        let to = ((range.end * RATE as f64) as usize).min(vocals.samples.len());
        self.aligner.listen(&vocals.samples[from..to])
    }

    /// What the audio adds to the odds of a text over how likely the words
    /// are anyway. Near zero for text the model would write for silence too.
    fn gain(&mut self, phrase: &Phrase, text: &str, ears: &mut Ears) -> Result<(f32, f32)> {
        let score = self
            .transcriber
            .score(&phrase.heard, &phrase.language, text)?;
        let prior = match ears.priors.get(text) {
            Some(prior) => *prior,
            None => {
                let prior = self
                    .transcriber
                    .score(&ears.silence, &phrase.language, text)?;
                ears.priors.insert(text.to_owned(), prior);
                prior
            }
        };
        Ok((score - prior, score))
    }

    /// Marks text that the audio hardly supports as a guess.
    fn question(
        &mut self,
        phrase: &Phrase,
        mut sentences: Vec<Sentence>,
        ears: &mut Ears,
    ) -> Result<Vec<Sentence>> {
        let text = join(&sentences);
        let (gain, score) = self.gain(phrase, &text, ears)?;
        tracing::debug!(
            "{:.1}s questioned, gain {gain:.2} score {score:.2}: {text}",
            phrase.range.start
        );
        if gain < DOUBTFUL_GAIN {
            for sentence in &mut sentences {
                sentence.score = sentence.score.min(LOST - 0.01);
            }
        }
        Ok(sentences)
    }

    /// Gain and score of the candidates, best first. Leaves out those that can
    /// neither win nor come close enough to cast doubt on the winner.
    fn rank(
        &mut self,
        phrase: &Phrase,
        candidates: Vec<Candidate>,
        ears: &mut Ears,
    ) -> Result<Vec<(f32, f32, Candidate)>> {
        struct Entry {
            tokens: Vec<u32>,
            prior: f32,
            /// The gain if everything after the first token were certain.
            most: f32,
            candidate: Candidate,
        }
        if candidates.is_empty() {
            return Ok(Vec::new());
        }
        let texts: Vec<String> = candidates.iter().map(|c| join(&c.sentences)).collect();
        let tokens: Vec<Vec<u32>> = texts.iter().map(|t| self.transcriber.spell(t)).collect();
        let unknown: Vec<usize> = (0..texts.len())
            .filter(|&i| !ears.priors.contains_key(&texts[i]))
            .collect();
        let views: Vec<&[u32]> = unknown.iter().map(|&i| tokens[i].as_slice()).collect();
        let priors = self
            .transcriber
            .score_many(&ears.silence, &phrase.language, &views)?;
        for (i, prior) in unknown.into_iter().zip(priors) {
            ears.priors.insert(texts[i].clone(), prior);
        }

        let openings = self.transcriber.openings(&phrase.heard, &phrase.language)?;
        let mut entries: Vec<Entry> = candidates
            .into_iter()
            .zip(tokens)
            .zip(&texts)
            .map(|((candidate, tokens), text)| {
                let prior = ears.priors[text];
                let opening = tokens.first().map_or(0.0, |&t| openings[t as usize]);
                Entry {
                    most: opening / (tokens.len() + 1) as f32 - prior,
                    prior,
                    tokens,
                    candidate,
                }
            })
            .collect();
        entries.sort_by(|a, b| b.most.total_cmp(&a.most));

        let total = entries.len();
        let mut ranked: Vec<(f32, f32, Candidate)> = Vec::new();
        let mut best = f32::NEG_INFINITY;
        let mut rest = entries.into_iter().peekable();
        while let Some(next) = rest.peek() {
            // A little room, because the two looks never agree to the last digit.
            if next.most + 0.05 < best - LEAD {
                break;
            }
            let group: Vec<Entry> = rest.by_ref().take(TOGETHER).collect();
            let views: Vec<&[u32]> = group.iter().map(|e| e.tokens.as_slice()).collect();
            let scores = self
                .transcriber
                .score_many(&phrase.heard, &phrase.language, &views)?;
            for (entry, score) in group.into_iter().zip(scores) {
                let gain = score - entry.prior;
                best = best.max(gain);
                ranked.push((gain, score, entry.candidate));
            }
        }
        tracing::trace!("looked at {} of {total} lines", ranked.len());
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
        Ok(ranked)
    }

    /// Decides which known line a barely audible phrase is. Picking from the
    /// song's own lines works long after open transcription has failed.
    fn recognize(
        &mut self,
        phrase: &Phrase,
        known: &Known,
        ears: &mut Ears,
    ) -> Result<Option<Vec<Sentence>>> {
        let seconds = phrase.range.end - phrase.range.start;
        if known.pool().0.len() < 2 {
            return Ok(None);
        }
        let mut ranked = self.rank(phrase, known.lines(seconds), ears)?;
        let Some((_, _, first)) = ranked.first() else {
            return Ok(None);
        };
        let extensions = known.extensions(first.line, seconds);
        ranked.extend(self.rank(phrase, extensions, ears)?);
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
        let (gain, score, best) = &ranked[0];
        let text = join(&best.sentences);
        let runner_up = ranked
            .iter()
            .find(|(_, _, other)| !overlaps(&join(&other.sentences), &text))
            .map_or(0.0, |(gain, _, _)| *gain);
        tracing::debug!(
            "{:.1}s doubtful, gain {gain:.2} score {score:.2} next {runner_up:.2}: {text} / {}",
            phrase.range.start,
            phrase.text
        );
        let needed = if known.probation { 1.9 } else { DOUBTFUL_GAIN };
        let accepted = *gain > needed && *gain > runner_up + LEAD;
        Ok(accepted.then(|| with_score(best.sentences.clone(), score.max(LOST))))
    }

    fn time(
        &self,
        loudness: &Loudness,
        phrase: &Phrase,
        emissions: &Emissions,
        sentences: Vec<Sentence>,
    ) -> Vec<Line> {
        let words = all_words(&sentences);
        let spans = self.aligner.align(emissions, &words);
        let spans = complete(spans, phrase.range.end - phrase.range.start);
        let mut timed = words.into_iter().zip(spans).map(|(text, span)| Word {
            text,
            start: phrase.range.start + span.start,
            end: phrase.range.start + span.end,
            confidence: span.confidence,
        });
        let alone = timed.len() == 1;
        let mut lines = Vec::new();
        for sentence in sentences {
            let words: Vec<Word> = timed.by_ref().take(sentence.words.len()).collect();
            // Words only one model hears stay off the screen until the DJ
            // says otherwise. Better no line than a wrong one.
            let sound = words.iter().map(|w| w.confidence).sum::<f32>() / words.len().max(1) as f32;
            let unconfirmed = sentence.origin == Origin::Heard
                && (sound < 0.03 || (alone && sentence.score < SURE && sound < 0.05));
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

/// Once most of a song follows its published text, a stray line that only one
/// model hears is far more likely misheard than new.
fn distrust(lines: &mut [Line]) {
    for line in lines.iter_mut().filter(|l| l.origin == Origin::Heard) {
        let sure = line.words.iter().map(|w| w.confidence).sum::<f32>();
        line.hidden |= sure / (line.words.len() as f32) < 0.12 || line.words.len() == 1;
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
    probation: bool,
}

impl Known {
    fn new(phrases: &[Phrase], published: Vec<Vec<String>>, probation: bool) -> Self {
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
            probation,
        }
    }

    fn pool(&self) -> (&[Vec<String>], Origin) {
        if self.published.is_empty() {
            (&self.own, Origin::Repeated)
        } else {
            (&self.published, Origin::Published)
        }
    }

    fn candidate(&self, line: usize, numbers: &[usize]) -> Candidate {
        let (lines, origin) = self.pool();
        Candidate {
            line,
            sentences: numbers
                .iter()
                .map(|n| Sentence {
                    words: lines[*n].clone(),
                    origin,
                    score: 0.0,
                })
                .collect(),
        }
    }

    /// Single lines that could be sung within a phrase of this length.
    fn lines(&self, seconds: f64) -> Vec<Candidate> {
        let mut seen = HashSet::new();
        (0..self.pool().0.len())
            .map(|line| self.candidate(line, &[line]))
            .filter(|c| c.fits(seconds))
            .filter(|c| seen.insert(text::words(&join(&c.sentences)).collect::<Vec<_>>()))
            .take(90)
            .collect()
    }

    /// The same line twice, or together with its neighbours.
    fn extensions(&self, line: usize, seconds: f64) -> Vec<Candidate> {
        let mut options = vec![vec![line, line]];
        if line > 0 {
            options.push(vec![line - 1, line]);
        }
        if line + 1 < self.pool().0.len() {
            options.push(vec![line, line + 1]);
        }
        options
            .into_iter()
            .map(|numbers| self.candidate(line, &numbers))
            .filter(|c| c.fits(seconds))
            .collect()
    }
}

/// Known text that may explain a doubtful phrase.
#[derive(Clone)]
struct Candidate {
    line: usize,
    sentences: Vec<Sentence>,
}

impl Candidate {
    /// Nobody sings six words a second, or one in four.
    fn fits(&self, seconds: f64) -> bool {
        let words = self.sentences.iter().map(|s| s.words.len()).sum::<usize>() as f64;
        words > 1.0 && words / seconds < 6.0 && seconds / words < 4.0
    }
}

/// What the transcriber expects before hearing anything.
struct Ears {
    silence: Heard,
    priors: HashMap<String, f32>,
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

/// Published text and how far it can be trusted.
struct Choice {
    reference: Option<Reference>,
    lines: Vec<Vec<String>>,
    /// Title and artist fit, but the voice was too unclear to tell. The text
    /// has to prove itself line by line.
    probation: bool,
}

/// Picks the published text that explains the transcript, if any does.
fn choose(phrases: &[Phrase], found: Vec<Published>) -> Choice {
    let clear: Vec<HeardWord> = heard_words(phrases)
        .into_iter()
        .filter(|w| phrases[w.phrase].confidence > SURE)
        .collect();
    let mut best: Option<(f32, Choice)> = None;
    for published in found {
        let lines: Vec<Vec<String>> = published
            .lines
            .iter()
            .map(|l| sung_words(l))
            .filter(|l| !l.is_empty())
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
        let confirmed = result.matched >= 3 && result.coverage >= needed;
        if !confirmed && !published.named_alike {
            continue;
        }
        // Any confirmed text beats every unconfirmed one.
        let rank = result.coverage + if confirmed { 1.0 } else { 0.0 };
        if best.as_ref().is_none_or(|(r, _)| rank > *r + 0.005) {
            let reference = Reference {
                id: published.id,
                title: published.title,
                artist: published.artist,
                coverage: result.coverage,
            };
            let choice = Choice {
                reference: Some(reference),
                lines,
                probation: !confirmed,
            };
            best = Some((rank, choice));
        }
    }
    best.map(|(_, choice)| choice).unwrap_or(Choice {
        reference: None,
        lines: Vec::new(),
        probation: false,
    })
}

/// Words of a published line without shouts in brackets, such as "(yeah)".
/// Sheets disagree about them, and they throw the models off.
fn sung_words(line: &str) -> Vec<String> {
    const SHOUTS: [&str; 16] = [
        "ah", "ay", "ayy", "ey", "ha", "hey", "ho", "huh", "mm", "oh", "ooh", "uh", "whoa", "woo",
        "yeah", "yo",
    ];
    let mut out = String::new();
    let mut rest = line;
    while let Some((before, after)) = rest.split_once('(') {
        let Some((inside, behind)) = after.split_once(')') else {
            break;
        };
        out.push_str(before);
        if !text::words(inside).all(|w| SHOUTS.contains(&w.as_str())) {
            out.push_str(&format!("({inside})"));
        }
        rest = behind;
    }
    out.push_str(rest);
    out.split_whitespace().map(str::to_owned).collect()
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

/// One stretch of a phrase: what was heard, and what the published text says.
struct Segment {
    heard: Vec<String>,
    known: Option<Vec<String>>,
}

fn segments(fit: &Fit, lines: &[Vec<String>], heard: &[HeardWord], phrase: usize) -> Vec<Segment> {
    let own = |range: &Range<usize>| -> Vec<String> {
        heard[range.clone()]
            .iter()
            .filter(|w| w.phrase == phrase)
            .map(|w| w.text.trim_end_matches(['.', ',', ';', ':']).to_owned())
            .collect()
    };
    let mut out = Vec::new();
    for piece in &fit.pieces {
        let segment = match piece {
            Piece::Heard { words } => Segment {
                heard: own(words),
                known: None,
            },
            Piece::Known {
                line,
                from,
                phrases,
                heard,
                agreement,
                ..
            } => {
                let known: Vec<String> = phrases
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| **p == phrase)
                    .map(|(i, _)| lines[*line][from + i].clone())
                    .collect();
                Segment {
                    heard: own(heard),
                    known: (*agreement >= 0.4 && !known.is_empty()).then_some(known),
                }
            }
        };
        if !segment.heard.is_empty() || segment.known.is_some() {
            out.push(segment);
        }
    }
    out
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

/// Hides guesses in tracks where no published text backs the transcript.
fn doubt(lines: &mut [Line]) {
    let sure = |l: &Line| {
        let fit = l.words.iter().map(|w| w.confidence).sum::<f32>() / l.words.len().max(1) as f32;
        (fit, l.confidence)
    };
    let weight = |l: &Line| l.words.len() as f32;
    let total: f32 = lines.iter().map(weight).sum();
    let solid: f32 = lines
        .iter()
        .filter(|l| {
            let (fit, confidence) = sure(l);
            confidence > 0.8 || (confidence > 0.7 && fit > 0.2)
        })
        .map(weight)
        .sum();
    // Where most of a track makes no sense, the rest is probably luck.
    let garbled = solid < total * 0.5;
    for line in lines {
        let (fit, confidence) = sure(line);
        let believable = confidence > 0.85
            || (confidence > 0.7 && fit > if garbled { 0.3 } else { 0.05 })
            || (confidence > 0.55 && fit > 0.3 && !garbled);
        line.hidden |= !believable;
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
    fn drops_shouts_in_brackets() {
        assert_eq!(
            sung_words("Come along (yeah) with me (uh)").join(" "),
            "Come along with me"
        );
        assert_eq!(sung_words("(Come along)").join(" "), "(Come along)");
        assert!(sung_words("(Oh, oh)").is_empty());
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
