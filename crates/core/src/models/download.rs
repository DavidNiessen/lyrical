//! Fetches the speech models the first time they are needed.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::error::{Error, Result};
use crate::lyrics::prepare::ModelFiles;

struct Part {
    file: &'static str,
    url: &'static str,
    size: u64,
    sha256: &'static str,
}

/// Every file is pinned to one revision and checked after the download.
const PARTS: [Part; 7] = [
    Part {
        file: "vocab.json",
        url: "https://huggingface.co/onnx-community/whisper-large-v3-turbo/resolve/360ebcde2559d60bb474678be3c1de9ef347d01a/vocab.json",
        size: 1_036_558,
        sha256: "e2aa043ef015641d363d8288e7c241c85e36a5c761fb303598e0710233344387",
    },
    Part {
        file: "merges.txt",
        url: "https://huggingface.co/onnx-community/whisper-large-v3-turbo/resolve/360ebcde2559d60bb474678be3c1de9ef347d01a/merges.txt",
        size: 493_869,
        sha256: "2df2990a395e35e8dfbc7511e08c12d56018d8d04691e0133e5d63b21e154dc6",
    },
    Part {
        file: "align.tokens.txt",
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-omnilingual-asr-1600-languages-300M-ctc-int8-2025-11-12/resolve/6abf1ece20cd2308bdb7d13cd78ec1c44fa4c094/tokens.txt",
        size: 86_423,
        sha256: "a7a044c52cb29cbe8b0dc1953e92cefd4ca16b0ed968177b6beab21f9a7d0b31",
    },
    Part {
        file: "separate.onnx",
        url: "https://huggingface.co/silverdaw/htdemucs-ft-onnx/resolve/7209a8562fd008ca38264500b168095679f85ad7/htdemucs_ft_vocals.onnx",
        size: 316_446_953,
        sha256: "8c5d5e2da1f27050240bb80236673307ee3b40d4b064066d9350f4d64bfd544d",
    },
    Part {
        file: "decoder.onnx",
        url: "https://huggingface.co/onnx-community/whisper-large-v3-turbo/resolve/360ebcde2559d60bb474678be3c1de9ef347d01a/onnx/decoder_model_fp16.onnx",
        size: 344_003_183,
        sha256: "56026785e9d0ae5c93e76c5d5ac9560e0568051ff664fb56c3a9eb32745bd6c5",
    },
    Part {
        file: "align.int8.onnx",
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-omnilingual-asr-1600-languages-300M-ctc-int8-2025-11-12/resolve/6abf1ece20cd2308bdb7d13cd78ec1c44fa4c094/model.int8.onnx",
        size: 365_352_120,
        sha256: "e7c4e54ee4c4c47829cc6667d5d00ed8ea7bef1dcfeef0fce766f77752a2726c",
    },
    Part {
        file: "encoder.onnx",
        url: "https://huggingface.co/onnx-community/whisper-large-v3-turbo/resolve/360ebcde2559d60bb474678be3c1de9ef347d01a/onnx/encoder_model_fp16.onnx",
        size: 1_274_342_603,
        sha256: "fdadc70836e6b028fd5e580417c312208dad073d2d01e509e2d127c1373399d8",
    },
];

const ATTEMPTS: u32 = 5;

/// Size of all models together, in bytes.
pub fn total() -> u64 {
    PARTS.iter().map(|p| p.size).sum()
}

/// The models in `folder`, or `None` while something is missing.
pub fn installed(folder: &Path) -> Option<ModelFiles> {
    PARTS
        .iter()
        .all(|part| size_of(&folder.join(part.file)) == Some(part.size))
        .then(|| ModelFiles::within(folder))
}

/// Downloads whatever is missing and continues interrupted downloads.
/// `progress` receives the bytes on disk and returns false to stop.
pub fn fetch(folder: &Path, mut progress: impl FnMut(u64) -> bool) -> Result<ModelFiles> {
    std::fs::create_dir_all(folder)?;
    let mut done = 0;
    for part in &PARTS {
        let target = folder.join(part.file);
        if size_of(&target) != Some(part.size) {
            let mut attempt = 0;
            while let Err(error) = fetch_part(part, &target, &mut |bytes| progress(done + bytes)) {
                attempt += 1;
                if matches!(error, Error::Cancelled | Error::Io(_)) || attempt == ATTEMPTS {
                    return Err(error);
                }
                tracing::warn!("{}: {error}, trying again", part.file);
                std::thread::sleep(Duration::from_secs(1 << attempt));
            }
        }
        done += part.size;
        if !progress(done) {
            return Err(Error::Cancelled);
        }
    }
    Ok(ModelFiles::within(folder))
}

fn fetch_part(part: &Part, target: &Path, progress: &mut dyn FnMut(u64) -> bool) -> Result<()> {
    let partial = PathBuf::from(format!("{}.part", target.display()));
    let mut have = size_of(&partial).unwrap_or(0);
    if have > part.size {
        std::fs::remove_file(&partial)?;
        have = 0;
    }
    if have < part.size {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .build()
            .into();
        let mut request = agent.get(part.url);
        if have > 0 {
            request = request.header("Range", format!("bytes={have}-"));
        }
        let mut response = request.call().map_err(|e| Error::Network(e.to_string()))?;
        // A server that ignores the range starts from the beginning.
        let resumed = response.status() == 206;
        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .append(resumed)
            .truncate(!resumed)
            .open(&partial)?;
        if !resumed {
            have = 0;
        }
        let mut body = response
            .body_mut()
            .with_config()
            .limit(part.size + 1)
            .reader();
        let mut buffer = vec![0; 256 << 10];
        loop {
            let count = body
                .read(&mut buffer)
                .map_err(|e| Error::Network(e.to_string()))?;
            if count == 0 {
                break;
            }
            file.write_all(&buffer[..count])?;
            have += count as u64;
            if !progress(have) {
                return Err(Error::Cancelled);
            }
        }
        file.sync_all()?;
        if have < part.size {
            return Err(Error::Network(format!("{} ended early", part.file)));
        }
    }
    if checksum(&partial)? != part.sha256 {
        std::fs::remove_file(&partial)?;
        return Err(Error::Network(format!("{} arrived damaged", part.file)));
    }
    std::fs::rename(&partial, target)?;
    Ok(())
}

fn size_of(path: &Path) -> Option<u64> {
    std::fs::metadata(path).ok().map(|m| m.len())
}

fn checksum(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}
