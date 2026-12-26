//! Runs a set: listens to the mix and reports what is playing.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::audio::capture::{Capture, Choice, Chunk, Signal};
use crate::audio::decode::decode;
use crate::audio::levels::{Levels, Meter};
use crate::audio::resample::Resampler;
use crate::error::{Error, Result};
use crate::recognize::spectrum::RATE;
use crate::recognize::tracker::{Library, Snapshot, Tracker};

/// The largest tempo change to expect from a DJ.
const TEMPO_RANGE: f64 = 0.16;
/// Recording the playback of a computer pauses while nothing plays. The gap is
/// filled with silence so that time goes on.
const GAP: Duration = Duration::from_millis(400);
const RETRY: Duration = Duration::from_secs(2);

/// The recognizable tracks and their ids in the store.
#[derive(Clone)]
pub struct Tracks {
    pub library: Arc<Library>,
    pub ids: Arc<Vec<i64>>,
}

/// A track in the mix.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Deck {
    pub track: i64,
    /// Changes whenever the deck jumps or is newly recognized.
    pub run: u32,
    pub position: f64,
    /// Track seconds per real second.
    pub rate: f64,
    pub presence: f32,
    pub bass: f32,
    pub confidence: f32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum State {
    Off,
    /// The source is open.
    Listening,
    /// The source went away. Lyrical keeps trying to get it back.
    Waiting {
        problem: String,
    },
}

pub enum Event {
    State(State),
    Levels(Levels),
    /// Where the decks were at the given moment.
    Decks(Vec<Deck>, Instant),
}

type Listener = Arc<dyn Fn(Event) + Send + Sync>;

/// Where a set comes from.
#[derive(Clone, Debug)]
pub enum Input {
    Device(Choice),
    /// A recorded mix, followed silently at normal speed. Meant for trying
    /// things out without any gear.
    Recording(PathBuf),
}

/// A running set. Dropping it ends the set.
pub struct Set {
    stop: Option<Sender<()>>,
    refresh: Sender<Heard>,
    threads: Vec<JoinHandle<()>>,
}

/// Input of the recognition thread.
enum Heard {
    Chunk(Chunk, u32),
    Tracks(Tracks),
}

impl Set {
    pub fn start(
        input: Input,
        tracks: Tracks,
        listener: impl Fn(Event) + Send + Sync + 'static,
    ) -> Self {
        let listener: Listener = Arc::new(listener);
        let (stop, stopped) = mpsc::channel();
        let (heard, inbox) = mpsc::channel();
        let ears = {
            let (listener, heard) = (listener.clone(), heard.clone());
            spawn("audio input", move || match input {
                Input::Device(choice) => listen(&choice, &stopped, &heard, &*listener),
                Input::Recording(path) => {
                    if let Err(error) = replay(&path, &stopped, &heard, &*listener) {
                        tracing::error!("recording: {error}");
                    }
                    listener(Event::State(State::Off));
                }
            })
        };
        let brain = spawn("recognition", move || recognize(tracks, &inbox, &*listener));
        Self {
            stop: Some(stop),
            refresh: heard,
            threads: vec![ears, brain],
        }
    }

    /// Uses a newer library as soon as no track is being followed.
    pub fn refresh(&self, tracks: Tracks) {
        let _ = self.refresh.send(Heard::Tracks(tracks));
    }
}

impl Drop for Set {
    fn drop(&mut self) {
        self.stop = None;
        // Closes the channel to the recognition once the input has ended too.
        self.refresh = mpsc::channel().0;
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> JoinHandle<()> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(work)
        .expect("the system can start a thread")
}

fn listen(
    choice: &Choice,
    stopped: &Receiver<()>,
    heard: &Sender<Heard>,
    listener: &dyn Fn(Event),
) {
    let ended = || matches!(stopped.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    while !ended() {
        if let Err(error) = follow(choice, &ended, heard, listener) {
            tracing::warn!("audio input: {error}");
            listener(Event::Levels(Levels::default()));
            listener(Event::State(State::Waiting {
                problem: error.to_string(),
            }));
            if let Err(RecvTimeoutError::Disconnected) = stopped.recv_timeout(RETRY) {
                break;
            }
        }
    }
    listener(Event::State(State::Off));
}

fn replay(
    path: &Path,
    stopped: &Receiver<()>,
    heard: &Sender<Heard>,
    listener: &dyn Fn(Event),
) -> Result<()> {
    const PIECE: f64 = 0.02;
    let audio = decode(path)?;
    let mono = audio.mono();
    let mut meter = Meter::new(audio.rate);
    listener(Event::State(State::Listening));
    let begun = Instant::now();
    let pieces = mono.chunks((audio.rate as f64 * PIECE) as usize);
    for (number, samples) in pieces.enumerate() {
        let due = begun + Duration::from_secs_f64(PIECE * (number + 1) as f64);
        let wait = due.saturating_duration_since(Instant::now());
        if let Err(RecvTimeoutError::Disconnected) = stopped.recv_timeout(wait) {
            break;
        }
        meter.push(samples, |levels| listener(Event::Levels(levels)));
        let chunk = Chunk {
            samples: samples.to_vec(),
            at: due,
        };
        if heard.send(Heard::Chunk(chunk, audio.rate)).is_err() {
            break;
        }
    }
    Ok(())
}

/// Passes audio on until the set ends or the device fails.
fn follow(
    choice: &Choice,
    ended: &dyn Fn() -> bool,
    heard: &Sender<Heard>,
    listener: &dyn Fn(Event),
) -> Result<()> {
    let capture = Capture::open(choice)?;
    listener(Event::State(State::Listening));
    let mut meter = Meter::new(capture.rate);
    let mut last = Instant::now();
    loop {
        let chunk = match capture.signals.recv_timeout(Duration::from_millis(100)) {
            Ok(Signal::Chunk(chunk)) => chunk,
            Ok(Signal::Lost(problem)) => return Err(Error::Device(problem)),
            Err(RecvTimeoutError::Timeout) => {
                if ended() {
                    return Ok(());
                }
                if last.elapsed() < GAP {
                    continue;
                }
                let silence = last.elapsed().as_secs_f64() * capture.rate as f64;
                Chunk {
                    samples: vec![0.0; silence as usize],
                    at: Instant::now(),
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                return Err(Error::Device("the source stopped".into()));
            }
        };
        if ended() {
            return Ok(());
        }
        last = chunk.at;
        meter.push(&chunk.samples, |levels| listener(Event::Levels(levels)));
        if heard.send(Heard::Chunk(chunk, capture.rate)).is_err() {
            return Err(Error::Device("recognition stopped".into()));
        }
    }
}

fn recognize(mut tracks: Tracks, inbox: &Receiver<Heard>, listener: &dyn Fn(Event)) {
    let mut tracker = Tracker::new(tracks.library.clone(), TEMPO_RANGE);
    let mut newer: Option<Tracks> = None;
    let mut resampler: Option<(u32, Resampler)> = None;
    let mut samples = Vec::new();
    let mut busy = false;
    while let Ok(heard) = inbox.recv() {
        let (chunk, rate) = match heard {
            Heard::Tracks(tracks) => {
                newer = Some(tracks);
                continue;
            }
            Heard::Chunk(chunk, rate) => (chunk, rate),
        };
        if !busy && let Some(fresh) = newer.take() {
            tracks = fresh;
            tracker = Tracker::new(tracks.library.clone(), TEMPO_RANGE);
        }
        if resampler.as_ref().is_none_or(|(from, _)| *from != rate) {
            resampler = Some((rate, Resampler::new(rate, RATE)));
        }
        let Some((_, resampler)) = &mut resampler else {
            continue;
        };
        samples.clear();
        resampler.process(&chunk.samples, &mut samples);
        if let Some(snapshot) = tracker.push(&samples) {
            busy = !snapshot.decks.is_empty();
            listener(Event::Decks(translate(snapshot, &tracks.ids), chunk.at));
        }
    }
}

fn translate(snapshot: Snapshot, ids: &[i64]) -> Vec<Deck> {
    snapshot
        .decks
        .into_iter()
        .map(|deck| Deck {
            track: ids[deck.track],
            run: deck.run,
            position: deck.position,
            rate: deck.rate,
            presence: deck.presence,
            bass: deck.bass,
            confidence: deck.confidence,
        })
        .collect()
}
