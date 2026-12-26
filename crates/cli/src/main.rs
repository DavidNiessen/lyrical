use std::path::PathBuf;

use clap::{Parser, Subcommand};

mod hear;
mod rehearse;

#[derive(Parser)]
#[command(version, about = "Command line tools for Lyrical")]
struct Arguments {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Mix random library tracks and measure how well the recognizer follows.
    Rehearse(rehearse::Options),
    /// Print what the speech models hear in single tracks.
    Hear(hear::Options),
}

type Outcome = Result<(), Box<dyn std::error::Error>>;

fn main() -> Outcome {
    match Arguments::parse().command {
        Command::Rehearse(options) => rehearse::run(options),
        Command::Hear(options) => hear::run(options),
    }
}

/// Audio files below a folder, in a stable order.
fn audio_files(root: &std::path::Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = walkdir::WalkDir::new(root)
        .into_iter()
        .filter_map(Result::ok)
        .map(|entry| entry.into_path())
        .filter(|path| {
            path.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| ["flac", "wav", "mp3", "m4a", "ogg"].contains(&&*e.to_lowercase()))
        })
        .collect();
    files.sort();
    files
}
