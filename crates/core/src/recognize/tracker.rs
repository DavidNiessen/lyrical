use std::collections::VecDeque;
use std::sync::Arc;

use parking_lot::Mutex;
use rayon::prelude::*;

use super::index::{Index, Match, rate_grid};
use super::landmarks::{Peak, PeakPicker};
use super::print::Print;
use super::spectrum::{Analyzer, BANDS, BINS, BINS_PER_OCTAVE, FRAME, HOP, RATE, WINDOW};

/// Frames between two updates, about a quarter of a second.
const STEP: u32 = 10;
/// Frames the library search looks back on.
const SEARCH_WINDOW: u32 = 260;
/// Frames used to decide whether a followed track is still there.
const SUPPORT_WINDOW: u32 = 108;
const ALIGN_WINDOW: usize = 130;
const HISTORY: usize = 520;
const MAX_DECKS: usize = 3;
/// Updates without evidence before a deck is dropped, about five seconds.
const PATIENCE: u32 = 22;

/// Prints kept in memory when they are loaded on demand.
const SHELF: usize = 48;

type Loader = Box<dyn Fn(usize) -> Print + Send + Sync>;

/// The library as the tracker sees it. Track numbers match [`Index::build`].
///
/// The index stays in memory. Whole prints are only needed for the few tracks
/// that may be playing, so large libraries load them when they come up.
pub struct Library {
    pub index: Index,
    load: Loader,
    shelf: Mutex<VecDeque<(usize, Arc<Print>)>>,
}

impl Library {
    pub fn new(prints: Vec<Arc<Print>>) -> Self {
        let peaks = prints.par_iter().map(|p| p.peaks.clone());
        let index = Index::build(peaks);
        Self::with_loader(index, move |track| (*prints[track]).clone())
    }

    pub fn with_loader(
        index: Index,
        load: impl Fn(usize) -> Print + Send + Sync + 'static,
    ) -> Self {
        Self {
            index,
            load: Box::new(load),
            shelf: Mutex::new(VecDeque::new()),
        }
    }

    pub fn print(&self, track: usize) -> Arc<Print> {
        let mut shelf = self.shelf.lock();
        if let Some(at) = shelf.iter().position(|(number, _)| *number == track) {
            let found = shelf.remove(at).expect("just found");
            let print = found.1.clone();
            shelf.push_back(found);
            return print;
        }
        let print = Arc::new((self.load)(track));
        if shelf.len() >= SHELF {
            shelf.pop_front();
        }
        shelf.push_back((track, print.clone()));
        print
    }
}

/// One recognized track in the mix.
#[derive(Clone, Debug, PartialEq)]
pub struct Deck {
    pub track: usize,
    /// Changes whenever the deck jumps or is newly recognized.
    pub run: u32,
    /// Position in the track in seconds, at the time of the snapshot.
    pub position: f64,
    /// Track seconds per real second.
    pub rate: f64,
    /// Share of the mids and highs in the mix, 0 to 1.
    pub presence: f32,
    /// Share of the low end, 0 to 1.
    pub bass: f32,
    /// How well the evidence fits, 0 to 1.
    pub confidence: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    /// Seconds of audio heard since the tracker started.
    pub time: f64,
    pub decks: Vec<Deck>,
}

#[derive(Clone)]
struct Voice {
    track: u16,
    run: u32,
    varispeed: bool,
    /// Library frame that plays at live frame `anchor`.
    position: f64,
    anchor: f64,
    rate: f64,
    support: f32,
    /// Smoothed shares for the low end and the rest.
    shares: [f32; 2],
    misses: u32,
    hits: u32,
    fixes: VecDeque<(f64, f64)>,
}

impl Voice {
    fn at(&self, frame: f64) -> f64 {
        self.position + (frame - self.anchor) * self.rate
    }
}

pub struct Tracker {
    library: Arc<Library>,
    analyzer: Analyzer,
    picker: PeakPicker,
    peaks: VecDeque<Peak>,
    fresh: Vec<Peak>,
    bands: VecDeque<[u8; BANDS]>,
    /// Number of live frames analyzed so far.
    frames: u32,
    samples: u64,
    voices: Vec<Voice>,
    rates: Vec<(f64, bool)>,
    /// Weak hypotheses that become decks once they repeat themselves.
    rumors: Vec<Rumor>,
    updates: usize,
    runs: u32,
}

struct Rumor {
    voice: Voice,
    seen: u32,
    last: usize,
}

/// The tempo grid is spread over this many updates.
const TURNS: usize = 3;

impl Tracker {
    /// `range` is the largest tempo change to expect, 0.16 for 16 %.
    pub fn new(library: Arc<Library>, range: f64) -> Self {
        Self {
            library,
            analyzer: Analyzer::default(),
            picker: PeakPicker::default(),
            peaks: VecDeque::new(),
            fresh: Vec::new(),
            bands: VecDeque::new(),
            frames: 0,
            samples: 0,
            voices: Vec::new(),
            rates: rate_grid(range),
            rumors: Vec::new(),
            updates: 0,
            runs: 0,
        }
    }

    /// Feeds mono audio at [`RATE`]. Returns a snapshot whenever one is due.
    pub fn push(&mut self, samples: &[f32]) -> Option<Snapshot> {
        self.samples += samples.len() as u64;
        let before = self.frames / STEP;
        let (picker, fresh, bands, frames) = (
            &mut self.picker,
            &mut self.fresh,
            &mut self.bands,
            &mut self.frames,
        );
        self.analyzer.push(samples, |frame| {
            picker.push(&frame, fresh);
            bands.push_back(frame.bands);
            *frames += 1;
        });
        self.peaks.extend(self.fresh.drain(..));
        while self.bands.len() > HISTORY {
            self.bands.pop_front();
        }
        let oldest = self.frames.saturating_sub(HISTORY as u32);
        while self.peaks.front().is_some_and(|p| p.frame < oldest) {
            self.peaks.pop_front();
        }
        if self.frames / STEP == before || self.frames < 60 {
            return None;
        }
        self.update();
        Some(self.snapshot())
    }

    pub fn snapshot(&self) -> Snapshot {
        // Library frame n and live frame n both start their window at n * HOP,
        // so mapping frames also maps the instants the windows begin.
        let now = self.samples as f64 / HOP as f64;
        Snapshot {
            time: self.samples as f64 / RATE as f64,
            decks: self
                .voices
                .iter()
                .filter(|v| v.hits >= 2)
                .map(|v| Deck {
                    track: v.track as usize,
                    run: v.run,
                    position: v.at(now) * FRAME,
                    rate: v.rate,
                    presence: v.shares[1],
                    bass: v.shares[0],
                    confidence: (v.support * 2.5).min(1.0),
                })
                .collect(),
        }
    }

    fn update(&mut self) {
        self.updates += 1;
        let library = self.library.clone();
        let now = self.frames as f64;
        let quiet = self.is_quiet();
        let recent: Vec<Peak> = self.recent(SEARCH_WINDOW);

        for voice in &mut self.voices {
            let print = &library.print(voice.track as usize);
            // Follow the grooves before judging, the window is still short of drift.
            if let Some((shift, _)) = align(&self.bands, self.frames, print, voice, 3.0) {
                let end = now - ALIGN_WINDOW as f64 / 2.0;
                voice.fixes.push_back((end, voice.at(end) + shift));
                refit(voice, now);
            }
        }

        // Peaks are claimed by the strongest track first. A second track has to
        // explain some of what is left, so remixes that share a vocal lose out.
        let window = self.recent(SUPPORT_WINDOW);
        let mut claimed = vec![false; window.len()];
        self.voices.sort_by(|a, b| b.support.total_cmp(&a.support));
        for voice in &mut self.voices {
            let print = &library.print(voice.track as usize);
            let evidence = support(&window, &claimed, print, voice, None);
            let _ = support(&window, &[], print, voice, Some(&mut claimed));
            let smoothing = if evidence.share > voice.support {
                0.5
            } else {
                0.3
            };
            voice.support += (evidence.share - voice.support) * smoothing;
            if evidence.holds() || quiet {
                voice.misses = 0;
                voice.hits += u32::from(!quiet);
            } else {
                voice.misses += 1;
            }
            let end = voice.at(now);
            if end > print.bands.len() as f64 + 40.0 || end < -20.0 {
                voice.misses = PATIENCE;
            }
        }
        self.voices
            .retain(|v| v.misses < if v.hits > 8 { PATIENCE } else { 6 });

        if !quiet && !recent.is_empty() {
            let turn = self.updates % TURNS;
            let rates: Vec<(f64, bool)> = self
                .rates
                .iter()
                .copied()
                .skip(turn)
                .step_by(TURNS)
                .collect();
            let found = library.index.search(&recent, self.frames, &rates);
            self.consider(&library, &window, &claimed, found);
        }
        self.weigh(&library);
    }

    fn consider(
        &mut self,
        library: &Library,
        window: &[Peak],
        claimed: &[bool],
        found: Vec<Match>,
    ) {
        let now = self.frames as f64;
        let mut best: Option<(Evidence, Voice)> = None;
        for candidate in found.into_iter().take(10) {
            let print = &library.print(candidate.track as usize);
            let known = self.voices.iter().position(|v| v.track == candidate.track);
            if let Some(known) = known
                && (self.voices[known].at(now) - candidate.position).abs() < 12.0
            {
                continue;
            }
            let mut voice = Voice {
                track: candidate.track,
                run: 0,
                varispeed: candidate.varispeed,
                position: candidate.position,
                anchor: now,
                rate: candidate.rate,
                support: 0.0,
                shares: [0.0; 2],
                misses: 0,
                hits: 1,
                fixes: VecDeque::new(),
            };
            let judge = |voice: &Voice| match known {
                // A jump on a known deck may reuse the peaks that deck claimed.
                Some(_) => support(window, &[], print, voice, None),
                None => support(window, claimed, print, voice, None),
            };
            if judge(&voice).surprise < 2.0 || !settle(&self.bands, self.frames, print, &mut voice)
            {
                continue;
            }
            let evidence = judge(&voice);
            let convinced =
                evidence.convinces() || (evidence.hints() && self.repeats(&voice, self.updates));
            let accepted = match known {
                Some(known) => {
                    // Repeated bars look alike. Only move when the old spot fails.
                    let current = support(window, &[], print, &self.voices[known], None);
                    convinced && evidence.share > current.share * 1.35 + 0.05
                }
                None => convinced,
            };
            if accepted && best.as_ref().is_none_or(|(b, _)| evidence.share > b.share) {
                voice.support = evidence.share;
                best = Some((evidence, voice));
            }
        }
        self.rumors.retain(|r| r.last + 4 * TURNS > self.updates);
        let Some((_, mut voice)) = best else { return };
        self.runs += 1;
        voice.run = self.runs;
        if let Some(known) = self.voices.iter().position(|v| v.track == voice.track) {
            voice.shares = self.voices[known].shares;
            voice.hits = self.voices[known].hits;
            self.voices[known] = voice;
        } else if self.voices.len() < MAX_DECKS {
            self.voices.push(voice);
        } else if let Some(weakest) = self
            .voices
            .iter_mut()
            .min_by(|a, b| a.support.total_cmp(&b.support))
            && weakest.support < voice.support
        {
            *weakest = voice;
        }
    }

    /// Notes a weak hypothesis. True once it has predicted itself often enough.
    fn repeats(&mut self, voice: &Voice, update: usize) -> bool {
        let now = self.frames as f64;
        let known = self.rumors.iter_mut().find(|r| {
            r.voice.track == voice.track && (r.voice.at(now) - voice.at(now)).abs() < 3.0
        });
        match known {
            Some(rumor) => {
                if rumor.last != update {
                    rumor.seen += 1;
                    rumor.last = update;
                }
                rumor.voice = voice.clone();
                rumor.seen >= 3
            }
            None => {
                self.rumors.push(Rumor {
                    voice: voice.clone(),
                    seen: 1,
                    last: update,
                });
                false
            }
        }
    }

    /// Estimates how much of the mix each deck contributes.
    fn weigh(&mut self, library: &Library) {
        const SPLIT: usize = 5;
        let rows = 90.min(self.bands.len());
        let first = self.bands.len() - rows;
        let offset = self.frames as f64 - self.bands.len() as f64;
        for (part, range) in [(0, 0..SPLIT), (1, SPLIT..BANDS)] {
            let mut references: Vec<Vec<f32>> = Vec::new();
            for voice in &self.voices {
                let print = &library.print(voice.track as usize);
                references.push(
                    (first..self.bands.len())
                        .flat_map(|i| {
                            let row = print
                                .bands_at(voice.at(offset + i as f64))
                                .unwrap_or([0.0; BANDS]);
                            range.clone().map(move |b| power(row[b]))
                        })
                        .collect(),
                );
            }
            let live: Vec<f32> = (first..self.bands.len())
                .flat_map(|i| {
                    let row = self.bands[i];
                    range.clone().map(move |b| power(row[b] as f32))
                })
                .collect();
            let gains = nonnegative_fit(&references, &live);
            let loudness: Vec<f32> = references
                .iter()
                .zip(&gains)
                .map(|(r, g)| (g * r.iter().sum::<f32>()).sqrt())
                .collect();
            let total: f32 = loudness.iter().sum::<f32>().max(1e-9);
            for (voice, level) in self.voices.iter_mut().zip(&loudness) {
                let target = if voice.misses > 6 { 0.0 } else { level / total };
                let first_time = voice.shares == [0.0; 2] && voice.hits <= 1;
                let pace = if first_time { 1.0 } else { 0.25 };
                voice.shares[part] += (target - voice.shares[part]) * pace;
            }
        }
    }

    fn recent(&self, frames: u32) -> Vec<Peak> {
        let from = self.frames.saturating_sub(frames);
        self.peaks
            .iter()
            .copied()
            .filter(|p| p.frame >= from)
            .collect()
    }

    fn is_quiet(&self) -> bool {
        let rows = 40.min(self.bands.len());
        self.bands
            .iter()
            .rev()
            .take(rows)
            .all(|row| row.iter().all(|&level| level < 24))
    }
}

fn power(level: f32) -> f32 {
    10f32.powf(level / 40.0)
}

#[derive(Clone, Copy, Debug)]
struct Evidence {
    /// Part of the live peaks that the track explains beyond chance.
    share: f32,
    /// Standard deviations above chance.
    surprise: f32,
}

impl Evidence {
    fn holds(&self) -> bool {
        self.surprise > 3.5 && self.share > 0.05
    }
    fn hints(&self) -> bool {
        self.surprise > 4.0 && self.share > 0.07
    }
    fn convinces(&self) -> bool {
        self.surprise > 7.0 && self.share > 0.12
    }
}

/// Counts live peaks that the track predicts at this position.
fn support(
    live: &[Peak],
    claimed: &[bool],
    print: &Print,
    voice: &Voice,
    mut claim: Option<&mut Vec<bool>>,
) -> Evidence {
    let shift = if voice.varispeed {
        (voice.rate.log2() * BINS_PER_OCTAVE as f64).round() as i32
    } else {
        0
    };
    let (mut hits, mut total, mut chance) = (0.0f32, 0.0f32, 0.0f32);
    for (i, peak) in live.iter().enumerate() {
        if claimed.get(i).copied().unwrap_or(false) {
            continue;
        }
        let at = voice.at(peak.frame as f64);
        let center = at.round() as i64;
        let bin = peak.bin as i32 - shift;
        total += 1.0;
        let hit = print
            .peaks_between(center - 1, center + 2)
            .iter()
            .any(|p| (p.bin as i32 - bin).abs() <= 1);
        // Density of the surrounding second tells how likely a lucky hit is.
        let around = print.peaks_between(center - 21, center + 22).len() as f32;
        chance += (around / 43.0 * 9.0 / BINS as f32).min(0.5);
        if hit {
            hits += 1.0;
            if let Some(claim) = claim.as_deref_mut() {
                claim[i] = true;
            }
        }
    }
    if total < 8.0 {
        return Evidence {
            share: 0.0,
            surprise: 0.0,
        };
    }
    Evidence {
        share: ((hits - chance) / total).max(0.0),
        surprise: (hits - chance) / chance.max(1.0).sqrt(),
    }
}

/// Correlates live and library band movement around the expected position.
/// Returns the shift in library frames and the correlation at that shift.
fn align(
    bands: &VecDeque<[u8; BANDS]>,
    frames: u32,
    print: &Print,
    voice: &Voice,
    reach: f64,
) -> Option<(f64, f32)> {
    let rows = ALIGN_WINDOW.min(bands.len());
    if rows < 40 {
        return None;
    }
    let first = bands.len() - rows;
    let base = frames as f64 - bands.len() as f64;
    let mut live = vec![[0.0f32; BANDS]; rows];
    for (i, row) in live.iter_mut().enumerate() {
        for b in 0..BANDS {
            row[b] = bands[first + i][b] as f32;
        }
    }
    movement(&mut live);
    let steps = (reach * 2.0).round() as i32;
    let mut scores = Vec::with_capacity(steps as usize * 2 + 1);
    for step in -steps..=steps {
        let shift = step as f64 * 0.5;
        let mut reference = Vec::with_capacity(rows);
        for i in 0..rows {
            let at = voice.at(base + (first + i) as f64) + shift;
            reference.push(print.bands_at(at).unwrap_or([0.0; BANDS]));
        }
        movement(&mut reference);
        scores.push(correlation(&live, &reference));
    }
    let (best, &score) = scores
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))?;
    if score < 0.12 {
        return None;
    }
    let mut shift = (best as i32 - steps) as f64;
    if best > 0 && best + 1 < scores.len() {
        let (a, b, c) = (scores[best - 1], score, scores[best + 1]);
        let bend = a - 2.0 * b + c;
        if bend < 0.0 {
            shift += (0.5 * (a - c) / bend) as f64;
        }
    }
    Some((shift * 0.5, score))
}

/// Replaces levels by their rise from the frame before, which marks onsets.
fn movement(rows: &mut [[f32; BANDS]]) {
    for i in (1..rows.len()).rev() {
        for b in 0..BANDS {
            rows[i][b] -= rows[i - 1][b];
        }
    }
    if let Some(first) = rows.first_mut() {
        *first = [0.0; BANDS];
    }
}

fn correlation(a: &[[f32; BANDS]], b: &[[f32; BANDS]]) -> f32 {
    let mut sum = 0.0;
    for band in 0..BANDS {
        let (mut dot, mut aa, mut bb) = (0.0f32, 1.0f32, 1.0f32);
        for (x, y) in a.iter().zip(b) {
            dot += x[band] * y[band];
            aa += x[band] * x[band];
            bb += y[band] * y[band];
        }
        sum += dot / (aa * bb).sqrt();
    }
    sum / BANDS as f32
}

/// Pins down position and tempo of a fresh hypothesis.
fn settle(bands: &VecDeque<[u8; BANDS]>, frames: u32, print: &Print, voice: &mut Voice) -> bool {
    let pivot = frames as f64 - ALIGN_WINDOW.min(bands.len()) as f64 / 2.0;
    let mut best: Option<(f32, f64, f64)> = None;
    for step in -3..=3 {
        let rate = voice.rate + step as f64 * 0.002;
        let trial = Voice {
            position: voice.at(pivot),
            anchor: pivot,
            rate,
            fixes: VecDeque::new(),
            ..*voice
        };
        if let Some((shift, score)) = align(bands, frames, print, &trial, 5.0)
            && best.is_none_or(|(s, _, _)| score > s)
        {
            best = Some((score, trial.position + shift, rate));
        }
    }
    let Some((_, position, rate)) = best else {
        return false;
    };
    voice.position = position;
    voice.anchor = pivot;
    voice.rate = rate;
    voice.fixes.push_back((pivot, position));
    true
}

/// Fits a straight line through the latest alignments, newest count most.
fn refit(voice: &mut Voice, now: f64) {
    const MEMORY: f64 = 130.0;
    while voice
        .fixes
        .front()
        .is_some_and(|(at, _)| now - at > MEMORY * 4.0)
    {
        voice.fixes.pop_front();
    }
    let (mut w, mut x, mut y) = (0.0, 0.0, 0.0);
    for &(at, position) in &voice.fixes {
        let weight = ((at - now) / MEMORY).exp();
        w += weight;
        x += weight * (at - now);
        y += weight * position;
    }
    if w == 0.0 {
        return;
    }
    let (mx, my) = (x / w, y / w);
    // The prior keeps the known tempo until enough time has passed to tell.
    let prior = 900.0;
    let (mut xx, mut xy) = (prior, prior * voice.rate);
    for &(at, position) in &voice.fixes {
        let weight = ((at - now) / MEMORY).exp();
        let dx = at - now - mx;
        xx += weight * dx * dx;
        xy += weight * dx * (position - my);
    }
    voice.rate = xy / xx;
    voice.anchor = now + mx;
    voice.position = my;
}

/// Least squares with gains that cannot go negative, by coordinate descent.
fn nonnegative_fit(references: &[Vec<f32>], live: &[f32]) -> Vec<f32> {
    let count = references.len();
    let dot = |a: &[f32], b: &[f32]| -> f32 { a.iter().zip(b).map(|(x, y)| x * y).sum() };
    let mut gains = vec![0.0f32; count];
    for _ in 0..40 {
        for i in 0..count {
            let own = dot(&references[i], &references[i]).max(1e-9);
            let mut rest = dot(&references[i], live);
            for j in (0..count).filter(|&j| j != i) {
                rest -= gains[j] * dot(&references[i], &references[j]);
            }
            gains[i] = (rest / own).max(0.0);
        }
    }
    gains
}

/// Delay between a sound and the first snapshot that can include it.
pub const LATENCY: f64 = WINDOW as f64 / RATE as f64;
