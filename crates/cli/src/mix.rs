//! Writes a short mix of two files, to try the app without any gear. Start the
//! app with `LYRICAL_RECORDING` set to the result.

use std::path::PathBuf;

use clap::Args;
use lyrical_core::audio::decode::{Audio, decode};
use lyrical_core::audio::resample::resample;
use lyrical_core::audio::stretch::stretch;

const RATE: u32 = 44_100;

#[derive(Args)]
pub struct Options {
    first: PathBuf,
    second: PathBuf,
    /// Seconds into the first track.
    #[arg(long, default_value_t = 30.0)]
    first_from: f64,
    #[arg(long, default_value_t = 0.0)]
    second_from: f64,
    #[arg(long, default_value_t = 1.02)]
    first_tempo: f64,
    #[arg(long, default_value_t = 0.985)]
    second_tempo: f64,
    /// Seconds each track plays alone.
    #[arg(long, default_value_t = 60.0)]
    solo: f64,
    /// Seconds both tracks play together.
    #[arg(long, default_value_t = 16.0)]
    blend: f64,
    /// The wave file to write.
    #[arg(long, default_value = ".local/mix.wav")]
    out: PathBuf,
}

pub fn run(options: Options) -> crate::Outcome {
    let seconds = options.solo + options.blend;
    let read = |path: &PathBuf, from: f64, tempo: f64| -> crate::Outcome<Vec<f32>> {
        let audio = decode(path)?.cut(from, from + seconds * tempo + 1.0);
        let changed = stretch(&audio.mono(), audio.rate, tempo);
        Ok(resample(&changed, audio.rate, RATE))
    };
    let first = read(&options.first, options.first_from, options.first_tempo)?;
    let second = read(&options.second, options.second_from, options.second_tempo)?;
    let entry = (options.solo * RATE as f64) as usize;
    let length = ((options.solo * 2.0 + options.blend) * RATE as f64) as usize;
    let mix: Vec<f32> = (0..length)
        .map(|i| {
            let time = i as f64 / RATE as f64;
            let fader = ((time - options.solo) / options.blend).clamp(0.0, 1.0) as f32;
            let a = first.get(i).copied().unwrap_or(0.0);
            let b = i.checked_sub(entry).and_then(|i| second.get(i)).copied();
            // Equal power fade into the limiter of a club mixer.
            let sum = a * (1.0 - fader).sqrt() + b.unwrap_or(0.0) * fader.sqrt();
            (sum * 1.2).tanh() * 0.8
        })
        .collect();
    let audio = Audio {
        rate: RATE,
        left: mix.clone(),
        right: mix,
    };
    std::fs::write(&options.out, audio.to_wave())?;
    println!("wrote {}", options.out.display());
    Ok(())
}
