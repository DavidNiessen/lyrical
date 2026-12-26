//! Prepares the lyrics of single files and prints them.

use std::path::PathBuf;
use std::time::Instant;

use clap::Args;
use lyrical_core::audio::decode::decode;
use lyrical_core::library::tags;
use lyrical_core::lyrics::prepare::{ModelFiles, Studio};
use lyrical_core::lyrics::search::Search;
use lyrical_core::models::{Processor, Runtime};

#[derive(Args)]
pub struct Options {
    files: Vec<PathBuf>,
    /// Folder with the speech models.
    #[arg(long, default_value = ".local/models")]
    models: PathBuf,
    /// Work without the public lyrics database.
    #[arg(long)]
    offline: bool,
    /// Also write each result as JSON into this folder.
    #[arg(long)]
    out: Option<PathBuf>,
}

pub fn run(options: Options) -> crate::Outcome {
    let runtime = Runtime::new(Processor::Auto)?;
    let mut studio = Studio::open(&runtime, &ModelFiles::within(&options.models))?;
    let mut search = Search::default();
    for file in &options.files {
        let begun = Instant::now();
        let tags = tags::read(file);
        println!("\n=== {} by {}", tags.title, tags.artist);
        let vocals = studio.isolate(decode(file)?, |_| true)?;
        let mut lookup = || {
            if options.offline {
                return Vec::new();
            }
            search
                .find(&tags.title, &tags.artist)
                .unwrap_or_else(|error| {
                    eprintln!("{error}");
                    Vec::new()
                })
        };
        let lyrics = studio.write(&vocals, &mut lookup, |_| true)?;
        if let Some(reference) = &lyrics.reference {
            println!(
                "confirmed: {} by {} ({:.0} %)",
                reference.title,
                reference.artist,
                reference.coverage * 100.0
            );
        }
        for line in &lyrics.lines {
            let sure =
                line.words.iter().map(|w| w.confidence).sum::<f32>() / line.words.len() as f32;
            println!(
                "{:>6.2}-{:<6.2} {:<9} {:.2} {:.2} {}{}",
                line.start(),
                line.end(),
                format!("{:?}", line.origin),
                line.confidence,
                sure,
                if line.hidden { "(hidden) " } else { "" },
                line.text()
            );
        }
        println!("took {:.1?}", begun.elapsed());
        if let Some(folder) = &options.out {
            std::fs::create_dir_all(folder)?;
            let name = file.file_stem().unwrap_or_default().to_string_lossy();
            std::fs::write(
                folder.join(format!("{name}.json")),
                serde_json::to_vec(&lyrics)?,
            )?;
        }
    }
    Ok(())
}
