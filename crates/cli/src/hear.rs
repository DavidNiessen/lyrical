//! Shows what the speech models make of a single track.

use std::path::PathBuf;
use std::time::Instant;

use clap::Args;
use lyrical_core::audio::decode::decode;
use lyrical_core::audio::resample::resample;
use lyrical_core::lyrics::phrases::Loudness;
use lyrical_core::models::align::Aligner;
use lyrical_core::models::separate::{self, Separator};
use lyrical_core::models::transcribe::Transcriber;
use lyrical_core::models::{Processor, Runtime};

#[derive(Args)]
pub struct Options {
    files: Vec<PathBuf>,
    #[arg(long, default_value = ".local/models")]
    models: PathBuf,
    #[arg(long, default_value = "turbo")]
    size: String,
    #[arg(long, default_value = "align.onnx")]
    align: String,
}

pub fn run(options: Options) -> crate::Outcome {
    let begun = Instant::now();
    let runtime = Runtime::new(Processor::Auto)?;
    let at = |name: &str| options.models.join(name);
    let mut separator = Separator::load(&runtime, &at("separate.onnx"))?;
    if options.size == "none" {
        let audio = decode(&options.files[0])?.resampled(separate::RATE);
        println!("start");
        separator.vocals(&audio, |p| p < 0.2)?;
        return Ok(());
    }
    let mut transcriber = Transcriber::load(
        &runtime,
        &at(&format!("{}_encoder_model_fp16.onnx", options.size)),
        &at(&format!("{}_decoder_model_fp16.onnx", options.size)),
        &at("vocab.json"),
    )?;
    let mut aligner = Aligner::load(&runtime, &at(&options.align), &at("align.tokens.txt"))?;
    println!("models ready after {:.1?}", begun.elapsed());
    for file in &options.files {
        println!(
            "\n=== {}",
            file.file_stem().unwrap_or_default().to_string_lossy()
        );
        let begun = Instant::now();
        let audio = decode(file)?.resampled(separate::RATE);
        let decoded = begun.elapsed();
        let vocals = separator.vocals(&audio, |_| true)?;
        let separated = begun.elapsed();
        let vocals = resample(&vocals, separate::RATE, 16_000);
        let loudness = Loudness::of(&vocals, 16_000);
        println!(
            "threshold {:.0} dB, {:.0} s voiced",
            loudness.threshold,
            loudness.voiced_seconds()
        );
        for phrase in loudness.phrases(28.0) {
            let piece = &vocals
                [(phrase.start * 16e3) as usize..((phrase.end * 16e3) as usize).min(vocals.len())];
            let heard = transcriber.listen(piece)?;
            let language = transcriber.languages(&heard)?.swap_remove(0);
            let text = transcriber.transcribe(&heard, &language.0)?;
            let words: Vec<String> = text.text.split_whitespace().map(str::to_owned).collect();
            let emissions = aligner.listen(piece)?;
            let spans = aligner.align(&emissions, &words);
            let fit = spans.iter().flatten().map(|s| s.confidence).sum::<f32>()
                / words.len().max(1) as f32;
            println!(
                "{:>6.1}-{:<6.1} {} {:.2} p {:.2} none {:.2} fit {:.2}",
                phrase.start,
                phrase.end,
                language.0,
                language.1,
                text.confidence,
                text.no_speech,
                fit
            );
            let line: Vec<String> = words
                .iter()
                .zip(&spans)
                .map(|(w, s)| {
                    s.map_or(format!("{w}[?]"), |s| {
                        format!(
                            "{w}[{:.1} {:.0}]",
                            phrase.start + s.start,
                            s.confidence * 100.0
                        )
                    })
                })
                .collect();
            println!("       {}", line.join(" "));
        }
        println!(
            "decode {decoded:.1?}, separate {:.1?}, total {:.1?}",
            separated - decoded,
            begun.elapsed()
        );
    }
    Ok(())
}
