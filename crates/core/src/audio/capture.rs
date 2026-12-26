//! Listens to the mix: what the computer plays, or what arrives at an input.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// Everything this computer sends to an output.
    Playback,
    /// A sound card, controller or line input.
    Input,
}

/// Something that can be listened to.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub channels: u16,
    pub is_default: bool,
}

/// Which source to use, and which of its channel pairs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Choice {
    /// The default output when empty.
    pub source: Option<String>,
    /// 0 for channels 1 and 2, 1 for channels 3 and 4, and so on.
    pub pair: u16,
}

/// Mono samples and the moment the last of them was captured.
pub struct Chunk {
    pub samples: Vec<f32>,
    pub at: Instant,
}

pub enum Signal {
    Chunk(Chunk),
    /// The device is gone or stopped working.
    Lost(String),
}

pub struct Capture {
    pub rate: u32,
    pub signals: Receiver<Signal>,
    _stream: cpal::Stream,
}

/// Playback can be recorded directly on Windows and macOS. On Linux, sound
/// servers offer their monitors as inputs.
const CAN_RECORD_PLAYBACK: bool = cfg!(any(windows, target_os = "macos"));

pub fn sources() -> Result<Vec<Source>> {
    let host = cpal::default_host();
    let id = |device: Option<cpal::Device>| device.and_then(|d| d.id().ok());
    let (output, input) = (
        id(host.default_output_device()),
        id(host.default_input_device()),
    );
    let mut sources = Vec::new();
    for device in host.devices().map_err(failed)? {
        let Ok(device_id) = device.id() else {
            continue;
        };
        let name = device
            .description()
            .map(|d| d.name().to_owned())
            .unwrap_or_else(|_| device_id.id().to_owned());
        if let Ok(config) = device.default_input_config() {
            sources.push(Source {
                id: device_id.to_string(),
                name,
                kind: Kind::Input,
                channels: config.channels(),
                is_default: input.as_ref() == Some(&device_id),
            });
        } else if CAN_RECORD_PLAYBACK && let Ok(config) = device.default_output_config() {
            sources.push(Source {
                id: device_id.to_string(),
                name,
                kind: Kind::Playback,
                channels: config.channels(),
                is_default: output.as_ref() == Some(&device_id),
            });
        }
    }
    sources.sort_by_key(|s| {
        (
            s.kind != Kind::Playback,
            !s.is_default,
            s.name.to_lowercase(),
        )
    });
    Ok(sources)
}

impl Capture {
    pub fn open(choice: &Choice) -> Result<Self> {
        let host = cpal::default_host();
        let device = match &choice.source {
            Some(id) => {
                let id = id
                    .parse()
                    .map_err(|_| Error::Device("this source no longer exists".into()))?;
                host.device_by_id(&id)
            }
            None if CAN_RECORD_PLAYBACK => host.default_output_device(),
            None => host.default_input_device(),
        }
        .ok_or_else(|| Error::Device("the source is not connected".into()))?;
        let config = device
            .default_input_config()
            .or_else(|_| device.default_output_config())
            .map_err(failed)?;
        let (sender, signals) = channel();
        let pair = Pair::new(config.channels(), choice.pair);
        let open = match config.sample_format() {
            SampleFormat::F32 => listen::<f32>,
            SampleFormat::F64 => listen::<f64>,
            SampleFormat::I8 => listen::<i8>,
            SampleFormat::I16 => listen::<i16>,
            SampleFormat::I24 => listen::<cpal::I24>,
            SampleFormat::I32 => listen::<i32>,
            SampleFormat::U8 => listen::<u8>,
            SampleFormat::U16 => listen::<u16>,
            other => {
                return Err(Error::Device(format!("unsupported sample format {other}")));
            }
        };
        let stream = open(&device, config.config(), pair, sender)?;
        stream.play().map_err(failed)?;
        Ok(Self {
            rate: config.sample_rate(),
            signals,
            _stream: stream,
        })
    }
}

/// The two channels that carry the mix.
#[derive(Clone, Copy)]
struct Pair {
    channels: usize,
    left: usize,
    right: usize,
}

impl Pair {
    fn new(channels: u16, pair: u16) -> Self {
        let channels = channels.max(1) as usize;
        let left = pair as usize * 2;
        let left = if left < channels { left } else { 0 };
        Self {
            channels,
            left,
            right: (left + 1).min(channels - 1),
        }
    }

    fn mono<T>(self, data: &[T]) -> Vec<f32>
    where
        T: Copy,
        f32: FromSample<T>,
    {
        data.chunks_exact(self.channels)
            .map(|frame| {
                0.5 * (f32::from_sample(frame[self.left]) + f32::from_sample(frame[self.right]))
            })
            .collect()
    }
}

fn listen<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    pair: Pair,
    sender: Sender<Signal>,
) -> Result<cpal::Stream>
where
    T: SizedSample + Sample,
    f32: FromSample<T>,
{
    let failures = sender.clone();
    device
        .build_input_stream(
            config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                // Nobody listens any more once the capture is closed.
                let _ = sender.send(Signal::Chunk(Chunk {
                    samples: pair.mono(data),
                    at: Instant::now(),
                }));
            },
            move |error| {
                use cpal::ErrorKind::{DeviceChanged, RealtimeDenied, Xrun};
                if !matches!(error.kind(), DeviceChanged | RealtimeDenied | Xrun) {
                    let _ = failures.send(Signal::Lost(error.to_string()));
                }
            },
            Some(Duration::from_secs(5)),
        )
        .map_err(failed)
}

fn failed(error: cpal::Error) -> Error {
    Error::Device(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_chosen_channels() {
        let frame = [0.1f32, 0.3, 0.5, 0.7];
        assert!((Pair::new(4, 0).mono(&frame)[0] - 0.2).abs() < 1e-6);
        assert!((Pair::new(4, 1).mono(&frame)[0] - 0.6).abs() < 1e-6);
        // A pair the device does not have falls back to the first.
        assert!((Pair::new(4, 9).mono(&frame)[0] - 0.2).abs() < 1e-6);
        assert_eq!(Pair::new(1, 0).mono(&[0.4f32]), vec![0.4]);
    }
}
