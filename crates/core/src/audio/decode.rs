//! Decodes library files. Files are only ever opened for reading.

use std::io::Cursor;
use std::path::Path;

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as MediaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

use crate::error::{Error, Result};

pub struct Audio {
    pub rate: u32,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

impl Audio {
    /// A wave file with 16 bits per sample.
    pub fn to_wave(&self) -> Vec<u8> {
        let size = self.left.len() as u32 * 4;
        let mut out = Vec::with_capacity(44 + size as usize);
        out.extend(b"RIFF");
        out.extend((36 + size).to_le_bytes());
        out.extend(b"WAVEfmt ");
        out.extend(16u32.to_le_bytes());
        out.extend(1u16.to_le_bytes());
        out.extend(2u16.to_le_bytes());
        out.extend(self.rate.to_le_bytes());
        out.extend((self.rate * 4).to_le_bytes());
        out.extend(4u16.to_le_bytes());
        out.extend(16u16.to_le_bytes());
        out.extend(b"data");
        out.extend(size.to_le_bytes());
        for (left, right) in self.left.iter().zip(&self.right) {
            for sample in [left, right] {
                out.extend(((sample.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes());
            }
        }
        out
    }

    /// The part between two moments in seconds.
    pub fn cut(&self, from: f64, to: f64) -> Audio {
        let at =
            |seconds: f64| ((seconds.max(0.0) * self.rate as f64) as usize).min(self.left.len());
        let range = at(from)..at(to).max(at(from));
        Audio {
            rate: self.rate,
            left: self.left[range.clone()].to_vec(),
            right: self.right[range].to_vec(),
        }
    }

    pub fn seconds(&self) -> f64 {
        self.left.len() as f64 / self.rate as f64
    }

    pub fn mono(&self) -> Vec<f32> {
        self.left
            .iter()
            .zip(&self.right)
            .map(|(l, r)| (l + r) * 0.5)
            .collect()
    }

    pub fn resampled(self, rate: u32) -> Audio {
        if self.rate == rate {
            return self;
        }
        let (left, right) = rayon::join(
            || super::resample::resample(&self.left, self.rate, rate),
            || super::resample::resample(&self.right, self.rate, rate),
        );
        Audio { rate, left, right }
    }
}

/// Decodes a whole file. Broken files give an error, even where the decoder
/// itself gives up.
pub fn decode(path: &Path) -> Result<Audio> {
    let data = std::fs::read(path).map_err(|e| Error::Decode {
        path: path.to_path_buf(),
        reason: e.to_string(),
    })?;
    decode_data(path, data)
}

/// Like [`decode`], for a file that is already in memory. The path helps to
/// tell the format.
pub fn decode_data(path: &Path, data: Vec<u8>) -> Result<Audio> {
    std::panic::catch_unwind(|| read(path, data)).unwrap_or_else(|_| {
        Err(Error::Decode {
            path: path.to_path_buf(),
            reason: "the file is damaged".into(),
        })
    })
}

fn read(path: &Path, data: Vec<u8>) -> Result<Audio> {
    let unreadable = |reason: String| Error::Decode {
        path: path.to_path_buf(),
        reason,
    };
    let stream = MediaSourceStream::new(Box::new(Cursor::new(data)), Default::default());
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(extension);
    }
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|e| unreadable(e.to_string()))?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| unreadable("no audio track".into()))?;
    let track_id = track.id;
    let parameters = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| unreadable("unknown codec".into()))?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(parameters, &AudioDecoderOptions::default())
        .map_err(|e| unreadable(e.to_string()))?;

    let mut rate = 0;
    let (mut left, mut right) = (Vec::new(), Vec::new());
    let mut planes: Vec<Vec<f32>> = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) | Err(MediaError::ResetRequired) => break,
            // A damaged tail should not cost the DJ the rest of the track.
            Err(_) if !left.is_empty() => break,
            Err(e) => return Err(unreadable(e.to_string())),
        };
        if packet.track_id != track_id {
            continue;
        }
        let buffer = match decoder.decode(&packet) {
            Ok(buffer) => buffer,
            Err(MediaError::DecodeError(_)) => continue,
            Err(_) if !left.is_empty() => break,
            Err(e) => return Err(unreadable(e.to_string())),
        };
        if buffer.frames() == 0 {
            continue;
        }
        rate = buffer.spec().rate();
        buffer.copy_to_vecs_planar(&mut planes);
        left.extend_from_slice(&planes[0]);
        right.extend_from_slice(planes.get(1).unwrap_or(&planes[0]));
    }
    if left.is_empty() || rate == 0 {
        return Err(unreadable("no audio could be decoded".into()));
    }
    Ok(Audio { rate, left, right })
}
