//! Finds the stretches of a vocal track that carry a voice.

use std::ops::Range;

const STEP: f64 = 0.02;

/// Loudness of a vocal stem over time.
pub struct Loudness {
    /// Decibels every 20 ms.
    levels: Vec<f32>,
    pub threshold: f32,
}

impl Loudness {
    pub fn of(vocals: &[f32], rate: u32) -> Self {
        let hop = (rate as f64 * STEP) as usize;
        let levels: Vec<f32> = vocals
            .chunks(hop)
            .map(|chunk| {
                let power = chunk.iter().map(|s| s * s).sum::<f32>() / chunk.len() as f32;
                10.0 * (power + 1e-10).log10()
            })
            .collect();
        let mut sorted = levels.clone();
        sorted.sort_by(f32::total_cmp);
        let loud = sorted
            .get(sorted.len() * 97 / 100)
            .copied()
            .unwrap_or(-100.0);
        Self {
            levels,
            // What leaks from drums and synths sits far below a lead vocal.
            threshold: (loud - 24.0).max(-42.0),
        }
    }

    pub fn is_voiced(&self, seconds: f64) -> bool {
        self.levels
            .get((seconds / STEP) as usize)
            .is_some_and(|level| *level > self.threshold)
    }

    pub fn voiced_seconds(&self) -> f64 {
        self.levels.iter().filter(|l| **l > self.threshold).count() as f64 * STEP
    }

    /// Stretches with a voice in them, in seconds. Each is at most `longest`
    /// long and starts and ends in a pause where the singer allows it.
    pub fn phrases(&self, longest: f64) -> Vec<Range<f64>> {
        let mut runs: Vec<Range<usize>> = Vec::new();
        for (i, level) in self.levels.iter().enumerate() {
            if *level <= self.threshold {
                continue;
            }
            match runs.last_mut() {
                // Consonants and breaths leave short gaps.
                Some(run) if i - run.end <= 30 => run.end = i + 1,
                _ => runs.push(i..i + 1),
            }
        }
        runs.retain(|run| {
            let voiced = self.levels[run.clone()]
                .iter()
                .filter(|l| **l > self.threshold)
                .count();
            voiced >= 12
        });
        let limit = (longest / STEP) as usize;
        let mut phrases: Vec<Range<usize>> = Vec::new();
        for run in runs {
            for piece in self.split(run, limit) {
                match phrases.last_mut() {
                    // More context helps the model, but a long rest invites it
                    // to make something up.
                    Some(last)
                        if piece.start - last.end < 100 && piece.end - last.start <= limit =>
                    {
                        last.end = piece.end;
                    }
                    _ => phrases.push(piece),
                }
            }
        }
        let margin = 12;
        let bounds: Vec<Range<usize>> = phrases.clone();
        phrases
            .iter()
            .enumerate()
            .map(|(i, phrase)| {
                let floor = if i > 0 { bounds[i - 1].end } else { 0 };
                let ceiling = bounds.get(i + 1).map_or(self.levels.len(), |n| n.start);
                let start = phrase
                    .start
                    .saturating_sub(margin)
                    .max(floor.min(phrase.start));
                let end = (phrase.end + margin).min(ceiling.max(phrase.end));
                start as f64 * STEP..end as f64 * STEP
            })
            .collect()
    }

    /// Cuts a phrase into shorter ones at its quietest moments.
    pub fn within(&self, range: &Range<f64>, longest: f64) -> Vec<Range<f64>> {
        let run =
            (range.start / STEP) as usize..((range.end / STEP) as usize).min(self.levels.len());
        self.split(run, (longest / STEP) as usize)
            .into_iter()
            .map(|r| r.start as f64 * STEP..r.end as f64 * STEP)
            .collect()
    }

    /// Cuts a run at its quietest moments until every piece fits.
    fn split(&self, run: Range<usize>, limit: usize) -> Vec<Range<usize>> {
        if run.len() <= limit {
            return vec![run];
        }
        let from = run.start + run.len() / 4;
        let to = run.end - run.len() / 4;
        let smooth = |i: usize| -> f32 {
            self.levels[i.saturating_sub(4)..(i + 5).min(self.levels.len())]
                .iter()
                .sum()
        };
        let cut = (from..to)
            .min_by(|a, b| smooth(*a).total_cmp(&smooth(*b)))
            .unwrap_or(run.start + run.len() / 2);
        let mut out = self.split(run.start..cut, limit);
        out.extend(self.split(cut..run.end, limit));
        out
    }
}
