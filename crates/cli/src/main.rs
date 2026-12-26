use std::path::PathBuf;

use clap::{Parser, Subcommand};

mod lyrics;
mod mix;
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
    /// Prepare and print the lyrics of single files.
    Lyrics(lyrics::Options),
    /// Write a short mix of two files, to try the app without gear.
    Mix(mix::Options),
}

type Outcome<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn main() -> Outcome {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_env("LYRICAL_LOG"))
        .with_writer(std::io::stderr)
        .without_time()
        .init();
    match Arguments::parse().command {
        Command::Rehearse(options) => rehearse::run(options),
        Command::Lyrics(options) => lyrics::run(options),
        Command::Mix(options) => mix::run(options),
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
