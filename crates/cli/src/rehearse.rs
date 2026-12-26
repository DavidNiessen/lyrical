//! Plays simulated transitions into the recognizer and compares its answers
//! with what was actually mixed. Nothing is sent to a sound device.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use clap::Args;
use lyrical_core::audio::decode::decode;
use lyrical_core::audio::resample::resample;
use lyrical_core::audio::stretch::{stretch, varispeed};
use lyrical_core::recognize::print::Print;
use lyrical_core::recognize::spectrum::RATE;
use lyrical_core::recognize::tracker::{Library, Tracker};
use rayon::prelude::*;

#[derive(Args)]
pub struct Options {
    /// Folder with music. Files are only read.
    library: PathBuf,
    /// Folder for cached track prints.
    #[arg(long, default_value = ".local/prints")]
    cache: PathBuf,
    #[arg(long, default_value_t = 24)]
    mixes: u64,
    #[arg(long, default_value_t = 1)]
    seed: u64,
    /// Largest tempo change in the simulated mixes.
    #[arg(long, default_value_t = 0.06)]
    tempo: f64,
    /// Print every transition.
    #[arg(long)]
    verbose: bool,
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
    fn between(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.next()
    }
}

struct Side {
    track: usize,
    start: f64,
    rate: f64,
    keylock: bool,
    samples: Vec<f32>,
}

const SOLO: f64 = 14.0;
const BLEND: f64 = 16.0;

pub fn run(options: Options) -> crate::Outcome {
    let files = crate::audio_files(&options.library);
    std::fs::create_dir_all(&options.cache)?;
    let begun = Instant::now();
    let prints: Vec<Option<Arc<Print>>> = files
        .par_iter()
        .map(|file| {
            let stem = file.file_stem()?.to_string_lossy();
            let cached = options.cache.join(format!("{stem}.print"));
            if let Some(print) = std::fs::read(&cached)
                .ok()
                .and_then(|bytes| Print::from_bytes(&bytes).ok())
            {
                return Some(Arc::new(print));
            }
            match decode(file) {
                Ok(audio) => {
                    let print = Print::of(&audio);
                    let _ = std::fs::write(&cached, print.to_bytes());
                    Some(Arc::new(print))
                }
                Err(error) => {
                    eprintln!("{error}");
                    None
                }
            }
        })
        .collect();
    let (files, prints): (Vec<_>, Vec<_>) = files
        .into_iter()
        .zip(prints)
        .filter_map(|(file, print)| Some((file, print?)))
        .unzip();
    println!("{} prints in {:.1?}", prints.len(), begun.elapsed());
    let begun = Instant::now();
    let library = Arc::new(Library::new(prints));
    println!(
        "{} landmarks indexed in {:.1?}",
        library.index.len(),
        begun.elapsed()
    );

    let outcomes: Vec<Outcome> = (0..options.mixes)
        .into_par_iter()
        .map(|number| rehearse(&options, &files, &library, number))
        .collect::<Result<_, String>>()?;
    let mut errors: Vec<f64> = outcomes.iter().flat_map(|o| o.errors.clone()).collect();
    errors.sort_by(f64::total_cmp);
    let mut waits: Vec<f64> = outcomes.iter().flat_map(|o| o.waits).collect();
    waits.sort_by(f64::total_cmp);
    let total = |pick: fn(&Outcome) -> u32| outcomes.iter().map(pick).sum::<u32>() as f64;
    let at = |values: &[f64], q: f64| {
        values
            .get(((values.len() as f64 - 1.0) * q) as usize)
            .copied()
            .unwrap_or(f64::NAN)
    };
    println!(
        "position error ms   p50 {:.0}  p90 {:.0}  p99 {:.0}",
        at(&errors, 0.5),
        at(&errors, 0.9),
        at(&errors, 0.99)
    );
    println!(
        "seconds to find     p50 {:.1}  p90 {:.1}  max {:.1}",
        at(&waits, 0.5),
        at(&waits, 0.9),
        at(&waits, 1.0)
    );
    println!(
        "solo track right    {:.1} %",
        100.0 * total(|o| o.solo.0) / total(|o| o.solo.1)
    );
    println!(
        "within 100 ms       {:.1} % of right answers",
        100.0 * errors.iter().filter(|e| **e < 100.0).count() as f64 / errors.len() as f64
    );
    println!(
        "wrong track shown   {:.2} % of updates",
        100.0 * total(|o| o.wrong) / total(|o| o.updates)
    );
    println!(
        "share error         {:.2}",
        outcomes.iter().map(|o| o.share_error).sum::<f64>() / outcomes.len() as f64
    );
    println!(
        "time per update     {:.1} ms",
        outcomes.iter().map(|o| o.cost).sum::<f64>() / outcomes.len() as f64
    );
    Ok(())
}

#[derive(Default)]
struct Outcome {
    errors: Vec<f64>,
    waits: [f64; 2],
    solo: (u32, u32),
    wrong: u32,
    strangers: std::collections::BTreeSet<usize>,
    updates: u32,
    share_error: f64,
    cost: f64,
}

fn rehearse(
    options: &Options,
    files: &[PathBuf],
    library: &Arc<Library>,
    number: u64,
) -> Result<Outcome, String> {
    let mut random = Random(options.seed.wrapping_mul(1_000_003) ^ number.wrapping_mul(7_919));
    let mut sides = Vec::new();
    while sides.len() < 2 {
        let track = (random.next() * files.len() as f64) as usize;
        let rate = random.between(1.0 - options.tempo, 1.0 + options.tempo);
        let keylock = random.next() < 0.7;
        let seconds = SOLO + BLEND;
        let length = library.prints[track].seconds();
        if length < seconds * 1.2 + 40.0 {
            continue;
        }
        let start = random.between(20.0, length - seconds * 1.2 - 10.0);
        let audio = decode(&files[track]).map_err(|e| e.to_string())?;
        let mono = audio.mono();
        let from = (start * audio.rate as f64) as usize;
        let to = (from + ((seconds * rate + 2.0) * audio.rate as f64) as usize).min(mono.len());
        let changed = if keylock {
            stretch(&mono[from..to], audio.rate, rate)
        } else {
            varispeed(&mono[from..to], rate)
        };
        sides.push(Side {
            track,
            start,
            rate,
            keylock,
            samples: resample(&changed, audio.rate, RATE),
        });
    }

    let length = ((SOLO * 2.0 + BLEND) * RATE as f64) as usize;
    let fade = |time: f64| ((time - SOLO) / BLEND).clamp(0.0, 1.0);
    let mix: Vec<f32> = (0..length)
        .map(|i| {
            let time = i as f64 / RATE as f64;
            let blend = fade(time) as f32;
            let entry = (SOLO * RATE as f64) as usize;
            let a = sides[0].samples.get(i).copied().unwrap_or(0.0);
            let b = if i >= entry {
                sides[1].samples.get(i - entry).copied().unwrap_or(0.0)
            } else {
                0.0
            };
            // Equal power fade into the limiter of a club mixer.
            let sum = a * (1.0 - blend).sqrt() + b * blend.sqrt();
            (sum * 1.2).tanh() * 0.8
        })
        .collect();

    let mut tracker = Tracker::new(library.clone(), 0.12);
    let mut outcome = Outcome {
        waits: [30.0, 30.0],
        ..Default::default()
    };
    let begun = Instant::now();
    let mut share_count = 0.0f64;
    for block in mix.chunks(441) {
        let Some(snapshot) = tracker.push(block) else {
            continue;
        };
        let time = snapshot.time;
        outcome.updates += 1;
        let truth = |side: usize| {
            let since = time - if side == 0 { 0.0 } else { SOLO };
            sides[side].start + since * sides[side].rate
        };
        for deck in &snapshot.decks {
            let Some(side) = sides.iter().position(|s| s.track == deck.track) else {
                if deck.presence > 0.3 {
                    outcome.wrong += 1;
                    outcome.strangers.insert(deck.track);
                }
                continue;
            };
            let audible = if side == 0 {
                1.0 - fade(time)
            } else {
                fade(time)
            };
            if audible > 0.15 {
                let error = (deck.position - truth(side)).abs() * 1000.0;
                outcome.errors.push(error);
                if error < 150.0 {
                    let since = if side == 0 { time } else { time - SOLO };
                    outcome.waits[side] = outcome.waits[side].min(since);
                }
            }
        }
        let solo = if time < SOLO {
            Some(0)
        } else if time > SOLO + BLEND {
            Some(1)
        } else {
            None
        };
        if let Some(side) = solo {
            if side == 1 || time > 5.0 {
                outcome.solo.1 += 1;
                let top = snapshot
                    .decks
                    .iter()
                    .max_by(|a, b| a.presence.total_cmp(&b.presence));
                outcome.solo.0 += u32::from(top.is_some_and(|d| d.track == sides[side].track));
            }
        } else if let Some(deck) = snapshot.decks.iter().find(|d| d.track == sides[1].track) {
            let (a, b) = ((1.0 - fade(time)).sqrt(), fade(time).sqrt());
            outcome.share_error += (deck.presence as f64 - b / (a + b)).abs();
            share_count += 1.0;
        }
    }
    outcome.share_error /= share_count.max(1.0);
    outcome.cost = begun.elapsed().as_secs_f64() * 1000.0 / outcome.updates.max(1) as f64;
    if options.verbose {
        let mut errors = outcome.errors.clone();
        errors.sort_by(f64::total_cmp);
        let names: Vec<String> = sides
            .iter()
            .map(|s| {
                format!(
                    "{:.30} @{:.0}s x{:.3}{}",
                    files[s.track]
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy(),
                    s.start,
                    s.rate,
                    if s.keylock { "" } else { " vari" }
                )
            })
            .collect();
        for stranger in &outcome.strangers {
            let name = files[*stranger].file_stem().unwrap_or_default();
            println!("    {number} also heard {}", name.to_string_lossy());
        }
        println!(
            "{number:>3} waits {:>4.1} {:>4.1}  median {:>5.0} ms  cost {:>3.0} ms  solo {:>2}/{:<2} wrong {:<3} {}",
            outcome.waits[0],
            outcome.waits[1],
            errors.get(errors.len() / 2).copied().unwrap_or(f64::NAN),
            outcome.cost,
            outcome.solo.0,
            outcome.solo.1,
            outcome.wrong,
            names.join("  >  ")
        );
    }
    Ok(outcome)
}
