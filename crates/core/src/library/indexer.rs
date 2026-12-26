//! Works through the library in the background: finds files, learns what they
//! sound like and prepares their lyrics.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, UNIX_EPOCH};

use parking_lot::Mutex;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use super::store::{Found, LyricsState, Store, Track};
use super::{cover, tags};
use crate::audio::decode::{decode, decode_data};
use crate::error::{Error, Result};
use crate::lyrics::prepare::Studio;
use crate::lyrics::search::Search;
use crate::lyrics::{Line, Origin, Word};
use crate::models::{Processor, Runtime, download};
use crate::recognize::print::Print;

const EXTENSIONS: [&str; 10] = [
    "aac", "aif", "aiff", "alac", "flac", "m4a", "mp3", "mp4", "ogg", "wav",
];
/// Newly heard tracks after which the live recognition is refreshed.
const BATCH: u64 = 24;
/// Audio around a line that is used to time it again.
const MARGIN: f64 = 1.5;

/// What the DJ allows the indexer to do.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Preferences {
    /// Prepare lyrics at all. Needs the speech models.
    pub lyrics: bool,
    /// Compare with the public lyrics database.
    pub online: bool,
    /// Leave the graphics card alone during a set.
    pub rest_while_live: bool,
    /// Use only the processor.
    pub processor_only: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            lyrics: false,
            online: true,
            rest_while_live: true,
            processor_only: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Activity {
    Idle,
    /// Looking for files.
    Scanning,
    /// Learning what tracks sound like.
    Listening,
    /// Fetching the speech models.
    Downloading,
    Lyrics,
    Paused,
    /// Waiting until the set is over.
    Resting,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub activity: Activity,
    pub done: u64,
    pub total: u64,
    /// The track being worked on, and how far along it is.
    pub track: Option<i64>,
    pub part: f32,
    pub seconds_left: Option<f64>,
    pub problem: Option<String>,
}

impl Progress {
    fn new(activity: Activity) -> Self {
        Self {
            activity,
            done: 0,
            total: 0,
            track: None,
            part: 0.0,
            seconds_left: None,
            problem: None,
        }
    }
}

pub enum Change {
    Progress(Progress),
    /// One track has new information.
    Track(Box<Track>),
    /// The list of tracks changed.
    Tracks,
    /// Tracks can be recognized that could not be before, or the reverse.
    Recognizable,
}

enum Command {
    Scan,
    Prefer(Preferences),
    Prepare(i64),
    Retime {
        id: i64,
        start: f64,
        end: f64,
        text: String,
        reply: Sender<Result<Line>>,
    },
    Wake,
}

#[derive(Default)]
struct Signals {
    stop: AtomicBool,
    paused: AtomicBool,
    live: AtomicBool,
    /// Something more important than the current track came up.
    interrupt: AtomicBool,
}

/// Handle to the background thread. Dropping it stops the work.
pub struct Indexer {
    commands: Sender<Command>,
    signals: Arc<Signals>,
    thread: Option<JoinHandle<()>>,
}

impl Indexer {
    pub fn start(
        store: Arc<Store>,
        models: PathBuf,
        preferences: Preferences,
        notify: impl Fn(Change) + Send + Sync + 'static,
    ) -> Self {
        let (commands, inbox) = mpsc::channel();
        let signals = Arc::new(Signals::default());
        let worker = Worker {
            store,
            models,
            preferences,
            notify: Box::new(notify),
            inbox,
            signals: signals.clone(),
            scan: true,
            urgent: VecDeque::new(),
            studio: None,
            search: Search::default(),
            pace: Pace::default(),
            trouble: None,
        };
        let thread = std::thread::Builder::new()
            .name("indexer".into())
            .spawn(move || worker.run())
            .expect("the system can start a thread");
        Self {
            commands,
            signals,
            thread: Some(thread),
        }
    }

    /// Looks for new, changed and removed files.
    pub fn scan(&self) {
        self.send(Command::Scan);
    }

    pub fn prefer(&self, preferences: Preferences) {
        self.send(Command::Prefer(preferences));
    }

    /// Prepares the lyrics of one track next, even if it has some already.
    pub fn prepare(&self, id: i64) {
        self.send(Command::Prepare(id));
    }

    pub fn pause(&self, paused: bool) {
        self.signals.paused.store(paused, Ordering::Relaxed);
        self.send(Command::Wake);
    }

    pub fn is_paused(&self) -> bool {
        self.signals.paused.load(Ordering::Relaxed)
    }

    /// Tells the indexer whether a set is running.
    pub fn set_live(&self, live: bool) {
        self.signals.live.store(live, Ordering::Relaxed);
        self.send(Command::Wake);
    }

    /// Finds out when the words of a corrected line are sung.
    pub fn retime(&self, id: i64, start: f64, end: f64, text: String) -> Result<Line> {
        let (reply, answer) = mpsc::channel();
        self.send(Command::Retime {
            id,
            start,
            end,
            text,
            reply,
        });
        answer.recv().unwrap_or(Err(Error::Cancelled))
    }

    fn send(&self, command: Command) {
        // The thread only ends together with this handle.
        let _ = self.commands.send(command);
        self.signals.interrupt.store(true, Ordering::Relaxed);
    }
}

impl Drop for Indexer {
    fn drop(&mut self) {
        self.signals.stop.store(true, Ordering::Relaxed);
        self.send(Command::Wake);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Worker {
    store: Arc<Store>,
    models: PathBuf,
    preferences: Preferences,
    notify: Box<dyn Fn(Change) + Send + Sync>,
    inbox: Receiver<Command>,
    signals: Arc<Signals>,
    scan: bool,
    urgent: VecDeque<i64>,
    studio: Option<Studio>,
    search: Search,
    pace: Pace,
    /// Why lyrics cannot be prepared at the moment, and when to try again.
    trouble: Option<(String, Instant)>,
}

impl Worker {
    fn run(mut self) {
        loop {
            self.signals.interrupt.store(false, Ordering::Relaxed);
            while let Ok(command) = self.inbox.try_recv() {
                self.obey(command);
            }
            if self.stopped() {
                return;
            }
            match self.step() {
                // There may be more to do.
                Ok(true) | Err(Error::Cancelled) => continue,
                Ok(false) => {}
                Err(error) => {
                    tracing::error!("indexing: {error}");
                    let mut progress = Progress::new(Activity::Idle);
                    progress.problem = Some(error.to_string());
                    self.tell(progress);
                }
            }
            // Memory on the graphics card is worth giving back.
            self.studio = None;
            let wait = match &self.trouble {
                Some((_, until)) => until.saturating_duration_since(Instant::now()),
                None => Duration::from_secs(3_600),
            };
            if let Ok(command) = self.inbox.recv_timeout(wait) {
                self.obey(command);
            }
        }
    }

    fn obey(&mut self, command: Command) {
        match command {
            Command::Scan => self.scan = true,
            Command::Wake => {}
            Command::Prefer(preferences) => {
                if preferences.processor_only != self.preferences.processor_only {
                    self.studio = None;
                }
                self.preferences = preferences;
                self.trouble = None;
            }
            Command::Prepare(id) => {
                self.urgent.retain(|other| *other != id);
                self.urgent.push_front(id);
                self.trouble = None;
            }
            Command::Retime {
                id,
                start,
                end,
                text,
                reply,
            } => {
                let _ = reply.send(self.retime(id, start, end, &text));
            }
        }
    }

    /// Does the most important piece of work. Returns whether there was any.
    fn step(&mut self) -> Result<bool> {
        if self.scan {
            self.scan = false;
            self.look_for_files()?;
        }
        if self.signals.paused.load(Ordering::Relaxed) {
            self.tell(Progress::new(Activity::Paused));
            return Ok(false);
        }
        while let Some(id) = self.urgent.front() {
            if self.store.track(*id)?.is_some_and(|t| t.recognizable) {
                break;
            }
            self.urgent.pop_front();
        }
        let urgent = self.urgent.front().copied();
        let resting = self.preferences.rest_while_live && self.signals.live.load(Ordering::Relaxed);
        let held = matches!(&self.trouble, Some((_, until)) if Instant::now() < *until);
        // Learning takes minutes and lyrics take hours, so learning goes first.
        // Only a track the DJ asked for does not have to wait.
        if urgent.is_none() || resting || held {
            let unheard = self.store.unheard()?;
            if !unheard.is_empty() {
                self.listen(&unheard)?;
                return Ok(true);
            }
        }
        let waiting = self.store.without_lyrics()?;
        if urgent.is_none() && (waiting.is_empty() || !self.preferences.lyrics) {
            self.tell(Progress::new(Activity::Idle));
            return Ok(false);
        }
        if resting {
            self.tell(Progress::new(Activity::Resting));
            return Ok(false);
        }
        if let Some((problem, until)) = &self.trouble {
            if Instant::now() < *until {
                let mut progress = Progress::new(Activity::Idle);
                progress.problem = Some(problem.clone());
                self.tell(progress);
                return Ok(false);
            }
            self.trouble = None;
        }
        if self.studio.is_none()
            && let Err(error) = self.open_studio()
        {
            if matches!(error, Error::Cancelled) {
                return Err(error);
            }
            tracing::warn!("speech models: {error}");
            let until = Instant::now() + Duration::from_secs(120);
            self.trouble = Some((error.to_string(), until));
            return Ok(true);
        }
        let id = urgent.unwrap_or_else(|| waiting[0].0);
        // Without the wish for all lyrics, only the asked ones will follow.
        let (done, left) = if self.preferences.lyrics {
            let ended = self
                .store
                .recognizable()?
                .len()
                .saturating_sub(waiting.len());
            (ended, waiting.len().max(1))
        } else {
            (0, self.urgent.len())
        };
        self.prepare(id, done, left)?;
        self.urgent.retain(|other| *other != id);
        Ok(true)
    }

    fn look_for_files(&self) -> Result<()> {
        self.tell(Progress::new(Activity::Scanning));
        let (mut found, mut offline) = (Vec::new(), Vec::new());
        for folder in self.store.folders()? {
            if std::fs::read_dir(&folder).is_err() {
                offline.push(folder);
                continue;
            }
            for entry in WalkDir::new(&folder) {
                if self.stopped() {
                    return Err(Error::Cancelled);
                }
                match entry {
                    Ok(entry) if is_music(entry.path()) => found.extend(inspect(entry.path())),
                    Ok(_) => {}
                    Err(error) => offline.extend(error.path().map(Path::to_path_buf)),
                }
            }
        }
        // Folders may lie inside each other.
        found.sort_by(|a, b| a.path.cmp(&b.path));
        found.dedup_by(|a, b| a.path == b.path);
        let before = self.store.recognizable()?;
        self.store.sync(&found, &offline)?;
        (self.notify)(Change::Tracks);
        if self.store.recognizable()? != before {
            (self.notify)(Change::Recognizable);
        }
        Ok(())
    }

    /// Reads tags, cover and sound of every file in `tracks`.
    fn listen(&self, tracks: &[(i64, PathBuf)]) -> Result<()> {
        let mut progress = Progress::new(Activity::Listening);
        // Counts the whole library, also after a break.
        progress.total = self.store.tracks()?.len().max(tracks.len()) as u64;
        let before = progress.total - tracks.len() as u64;
        progress.done = before;
        self.tell(progress.clone());
        let begun = Instant::now();
        let progress = Mutex::new(progress);
        let ears = Ears {
            store: &self.store,
            disk: Mutex::new(()),
        };
        let (signals, notify) = (&self.signals, &self.notify);
        let work = |(id, path): &(i64, PathBuf)| -> Result<()> {
            if signals.interrupt.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            ears.learn(*id, path)?;
            if let Some(track) = ears.store.track(*id)? {
                notify(Change::Track(Box::new(track)));
            }
            let mut progress = progress.lock();
            progress.done += 1;
            let each = begun.elapsed().as_secs_f64() / (progress.done - before) as f64;
            progress.seconds_left = Some(each * (progress.total - progress.done) as f64);
            notify(Change::Progress(progress.clone()));
            if progress.done.is_multiple_of(BATCH) {
                notify(Change::Recognizable);
            }
            Ok(())
        };
        let outcome = rayon::ThreadPoolBuilder::new()
            .num_threads(hands(signals.live.load(Ordering::Relaxed)))
            .build()
            .map_err(|e| Error::Invalid(e.to_string()))?
            .install(|| tracks.par_iter().with_max_len(1).try_for_each(work));
        notify(Change::Recognizable);
        outcome
    }

    fn open_studio(&mut self) -> Result<()> {
        let files = match download::installed(&self.models) {
            Some(files) => files,
            None => {
                let mut progress = Progress::new(Activity::Downloading);
                progress.total = download::total();
                let mut told = Instant::now();
                let (begun, mut first) = (Instant::now(), None);
                download::fetch(&self.models, |bytes| {
                    progress.done = bytes;
                    let start = *first.get_or_insert(bytes);
                    let gained = (bytes - start) as f64;
                    let left = (progress.total - bytes.min(progress.total)) as f64;
                    progress.seconds_left =
                        (gained > 4e6).then(|| begun.elapsed().as_secs_f64() / gained * left);
                    if told.elapsed() > Duration::from_millis(250) {
                        told = Instant::now();
                        self.tell(progress.clone());
                    }
                    !self.interrupted()
                })?
            }
        };
        let processor = if self.preferences.processor_only {
            Processor::Cpu
        } else {
            Processor::Auto
        };
        let studio = Runtime::new(processor)
            .and_then(|runtime| Studio::open(&runtime, &files))
            .or_else(|error| {
                if processor == Processor::Cpu {
                    return Err(error);
                }
                tracing::warn!("no usable graphics card, using the processor: {error}");
                Runtime::new(Processor::Cpu).and_then(|runtime| Studio::open(&runtime, &files))
            })?;
        self.studio = Some(studio);
        Ok(())
    }

    fn prepare(&mut self, id: i64, done: usize, left: usize) -> Result<()> {
        let Some(track) = self.store.track(id)? else {
            return Ok(());
        };
        let mut studio = self.studio.take().ok_or(Error::Cancelled)?;
        let mut progress = Progress::new(Activity::Lyrics);
        progress.track = Some(id);
        progress.done = done as u64;
        progress.total = (done + left) as u64;
        progress.seconds_left = self.pace.estimate(left);
        self.tell(progress.clone());
        let begun = Instant::now();
        let mut told = Instant::now();
        let notify = &self.notify;
        let mut report = |part: f32| {
            if told.elapsed() > Duration::from_millis(400) {
                told = Instant::now();
                progress.part = part;
                notify(Change::Progress(progress.clone()));
            }
            !self.signals.interrupt.load(Ordering::Relaxed)
        };
        let search = &mut self.search;
        let online = self.preferences.online;
        let outcome = decode(&track.path)
            .and_then(|audio| studio.isolate(audio, |part| report(part * 0.3)))
            .and_then(|vocals| {
                let mut lookup = || {
                    if !online {
                        return Vec::new();
                    }
                    // Without a connection the audio alone has to do.
                    search
                        .find(&track.title, &track.artist)
                        .unwrap_or_else(|error| {
                            tracing::warn!("published lyrics: {error}");
                            Vec::new()
                        })
                };
                studio.write(&vocals, &mut lookup, |part| report(0.3 + part * 0.7))
            });
        self.studio = Some(studio);
        match outcome {
            Ok(lyrics) => {
                let state = if lyrics.lines.iter().any(|l| !l.hidden) {
                    LyricsState::Ready
                } else {
                    LyricsState::Empty
                };
                self.store.save_lyrics(id, &lyrics, state)?;
                self.pace.add(begun.elapsed().as_secs_f64());
            }
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Err(error) => {
                tracing::error!("lyrics of track {id}: {error}");
                self.store.mark_lyrics(id, LyricsState::Failed)?;
                // A lost graphics device does not come back by itself.
                self.studio = None;
            }
        }
        self.tell_track(id)
    }

    fn retime(&mut self, id: i64, start: f64, end: f64, text: &str) -> Result<Line> {
        let words: Vec<&str> = text.split_whitespace().collect();
        if words.is_empty() {
            return Err(Error::Invalid("the line has no words".into()));
        }
        let resting = self.preferences.rest_while_live && self.signals.live.load(Ordering::Relaxed);
        let ready = self.studio.is_some() || download::installed(&self.models).is_some();
        let aligned = if ready && !resting {
            self.align_again(id, start, end, text)
                .inspect_err(|e| tracing::warn!("timing a line: {e}"))
                .ok()
        } else {
            None
        };
        Ok(Line {
            words: aligned.unwrap_or_else(|| spread(&words, start, end)),
            origin: Origin::Edited,
            confidence: 1.0,
            hidden: false,
        })
    }

    fn align_again(&mut self, id: i64, start: f64, end: f64, text: &str) -> Result<Vec<Word>> {
        let track = self
            .store
            .track(id)?
            .ok_or_else(|| Error::Invalid("unknown track".into()))?;
        if self.studio.is_none() {
            self.open_studio()?;
        }
        let studio = self.studio.as_mut().ok_or(Error::Cancelled)?;
        let from = (start - MARGIN).max(0.0);
        let audio = decode(&track.path)?.cut(from, end + MARGIN);
        let vocals = studio.isolate(audio, |_| true)?;
        studio.retime(&vocals, from, text)
    }

    fn stopped(&self) -> bool {
        self.signals.stop.load(Ordering::Relaxed)
    }

    fn interrupted(&self) -> bool {
        self.signals.interrupt.load(Ordering::Relaxed)
    }

    fn tell(&self, progress: Progress) {
        (self.notify)(Change::Progress(progress));
    }

    fn tell_track(&self, id: i64) -> Result<()> {
        if let Some(track) = self.store.track(id)? {
            (self.notify)(Change::Track(Box::new(track)));
        }
        Ok(())
    }
}

struct Ears<'a> {
    store: &'a Store,
    /// Files are read one after the other. Slow drives get much slower when
    /// they have to jump between files.
    disk: Mutex<()>,
}

impl Ears<'_> {
    fn learn(&self, id: i64, path: &Path) -> Result<()> {
        let data = {
            let _turn = self.disk.lock();
            std::fs::read(path)
        };
        let data = match data {
            Ok(data) => data,
            Err(error) => {
                tracing::warn!("{}: {error}", path.display());
                let tags = tags::read_data(path, &[]);
                return self.store.save_problem(id, &tags, &error.to_string());
            }
        };
        let tags = tags::read_data(path, &data);
        match decode_data(path, data) {
            Ok(audio) => {
                let print = Print::of(&audio);
                let cover = tags.cover.as_deref().and_then(cover::prepare);
                self.store.save_listened(id, &tags, &print, cover.as_ref())
            }
            Err(error) => {
                tracing::warn!("{error}");
                let reason = match error {
                    Error::Decode { reason, .. } => reason,
                    other => other.to_string(),
                };
                self.store.save_problem(id, &tags, &reason)
            }
        }
    }
}

/// Tracks learned at the same time. Half of the processor stays free for other
/// programs, and nearly all of it during a set.
fn hands(live: bool) -> usize {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    if live { 1 } else { (threads / 2).clamp(1, 8) }
}

/// Learns how long a track takes, to estimate the rest.
#[derive(Default)]
struct Pace {
    recent: VecDeque<f64>,
}

impl Pace {
    fn add(&mut self, seconds: f64) {
        if self.recent.len() == 20 {
            self.recent.pop_front();
        }
        self.recent.push_back(seconds);
    }

    fn estimate(&self, tracks: usize) -> Option<f64> {
        (!self.recent.is_empty())
            .then(|| self.recent.iter().sum::<f64>() / self.recent.len() as f64 * tracks as f64)
    }
}

/// Divides the time of a line by the length of its words.
fn spread(words: &[&str], start: f64, end: f64) -> Vec<Word> {
    let length = |word: &str| word.chars().count() as f64 + 1.0;
    let total: f64 = words.iter().map(|w| length(w)).sum();
    let mut at = start;
    words
        .iter()
        .map(|word| {
            let begin = at;
            at += (end - start).max(0.1) * length(word) / total;
            Word {
                text: (*word).to_owned(),
                start: begin,
                end: at,
                confidence: 0.5,
            }
        })
        .collect()
}

fn is_music(path: &Path) -> bool {
    // macOS leaves "._name" files next to the real ones on USB drives.
    let hidden = path
        .file_name()
        .is_some_and(|n| n.to_string_lossy().starts_with('.'));
    !hidden
        && path.extension().is_some_and(|e| {
            let extension = e.to_string_lossy().to_lowercase();
            EXTENSIONS.contains(&extension.as_str())
        })
}

fn inspect(path: &Path) -> Option<Found> {
    let about = std::fs::metadata(path).ok()?;
    if !about.is_file() {
        return None;
    }
    let modified = about.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(Found {
        path: path.to_path_buf(),
        size: about.len(),
        modified: modified.as_millis() as i64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_music_and_skips_leftovers() {
        assert!(is_music(Path::new("a/Song.FLAC")));
        assert!(is_music(Path::new("a/Song.aif")));
        assert!(!is_music(Path::new("a/._Song.flac")));
        assert!(!is_music(Path::new("a/cover.jpg")));
    }

    #[test]
    fn spreads_words_over_the_line() {
        let words = spread(&["to", "remember"], 10.0, 12.0);
        assert_eq!(words[0].start, 10.0);
        assert_eq!(words[0].end, words[1].start);
        assert!((words[1].end - 12.0).abs() < 1e-9);
        assert!(words[1].end - words[1].start > words[0].end - words[0].start);
    }

    /// A folder with one short wave file goes from unknown to recognizable.
    #[test]
    fn indexes_a_folder() {
        let folder = tempfile::tempdir().unwrap();
        let mut wave = Vec::from(*b"RIFF\0\0\0\0WAVEfmt ");
        let samples: Vec<i16> = (0..44_100)
            .map(|i| ((i as f32 * 0.06).sin() * 9_000.0) as i16)
            .collect();
        for part in [16u32, 1 | 1 << 16, 22_050, 44_100, 2 | 16 << 16] {
            wave.extend(part.to_le_bytes());
        }
        wave.extend(b"data");
        wave.extend((samples.len() as u32 * 2).to_le_bytes());
        wave.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
        let size = wave.len() as u32 - 8;
        wave[4..8].copy_from_slice(&size.to_le_bytes());
        std::fs::write(folder.path().join("Tone - Nobody.wav"), &wave).unwrap();
        std::fs::write(folder.path().join("Broken - Nobody.wav"), b"RIFF").unwrap();

        let store = Arc::new(Store::in_memory().unwrap());
        store.add_folder(folder.path()).unwrap();
        let (told, changes) = mpsc::channel();
        let indexer = Indexer::start(
            store.clone(),
            folder.path().join("models"),
            Preferences::default(),
            move |change| {
                let _ = told.send(change);
            },
        );
        loop {
            match changes.recv_timeout(Duration::from_secs(20)).unwrap() {
                Change::Progress(p) if p.activity == Activity::Idle => break,
                _ => {}
            }
        }
        drop(indexer);
        let tracks = store.tracks().unwrap();
        assert_eq!(tracks.len(), 2);
        assert!(tracks[0].problem.is_some() && !tracks[0].recognizable);
        assert_eq!((&*tracks[1].title, &*tracks[1].artist), ("Tone", "Nobody"));
        assert!(tracks[1].recognizable);
        assert!((tracks[1].seconds - 2.0).abs() < 0.2);
    }
}
