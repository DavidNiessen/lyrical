//! Holds everything that runs behind the windows.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use lyrical_core::audio::capture::Choice;
use lyrical_core::audio::decode::Audio;
use lyrical_core::library::indexer::{Activity, Change, Indexer, Preferences, Progress};
use lyrical_core::library::store::Store;
use lyrical_core::live::{Deck, Event, Input, Set, State, Tracks};
use lyrical_core::recognize::index::Index;
use lyrical_core::recognize::tracker::Library;
use lyrical_core::{Error, Result};
use parking_lot::Mutex;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

/// How the stage looks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Look {
    /// Size of the lyrics, 1 being normal.
    pub size: f32,
    /// Brightness of the background, 1 being normal.
    pub light: f32,
    /// How strongly the background follows the music, from 0 to 1.
    pub movement: f32,
    /// Show title and artist when a track comes in.
    pub titles: bool,
    /// Seconds the lyrics run ahead of the sound. Negative holds them back.
    pub ahead: f64,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            size: 1.0,
            light: 1.0,
            movement: 0.5,
            titles: true,
            ahead: 0.0,
        }
    }
}

/// Decks at a moment that windows can compare with their own clock.
#[derive(Clone, Serialize)]
struct Report {
    decks: Vec<Deck>,
    /// Milliseconds since 1970.
    at: f64,
}

pub struct Desk {
    app: AppHandle,
    pub store: Arc<Store>,
    pub indexer: Indexer,
    pub models: PathBuf,
    progress: Arc<Mutex<Progress>>,
    state: Mutex<State>,
    set: Mutex<Option<Set>>,
    /// The library as last built for recognition.
    tracks: Mutex<Option<Tracks>>,
    pub stage_display: Mutex<Option<String>>,
    /// The track last played in the lyrics editor.
    pub excerpt: Mutex<Option<(i64, Audio)>>,
}

impl Desk {
    pub fn open(app: &AppHandle) -> Result<Self> {
        let folder = match std::env::var_os("LYRICAL_DATA") {
            Some(folder) => PathBuf::from(folder),
            None => app
                .path()
                .app_local_data_dir()
                .map_err(|e| Error::Invalid(e.to_string()))?,
        };
        let models =
            std::env::var_os("LYRICAL_MODELS").map_or_else(|| folder.join("models"), PathBuf::from);
        let store = Arc::new(Store::open(&folder.join("library.db"))?);
        let progress = Arc::new(Mutex::new(Progress {
            activity: Activity::Idle,
            done: 0,
            total: 0,
            track: None,
            part: 0.0,
            seconds_left: None,
            problem: None,
        }));
        let preferences = store.setting("preferences")?.unwrap_or_default();
        let indexer = Indexer::start(store.clone(), models.clone(), preferences, {
            let (app, progress) = (app.clone(), progress.clone());
            move |change| match change {
                Change::Progress(now) => {
                    *progress.lock() = now.clone();
                    tell(&app, "progress", now);
                }
                Change::Track(track) => tell(&app, "track", track),
                Change::Tracks => tell(&app, "tracks", ()),
                Change::Recognizable => {
                    // Not there yet while the app is starting.
                    if let Some(desk) = app.try_state::<Desk>() {
                        desk.refresh();
                    }
                }
            }
        });
        Ok(Self {
            app: app.clone(),
            store,
            indexer,
            models,
            progress,
            state: Mutex::new(State::Off),
            set: Mutex::new(None),
            tracks: Mutex::new(None),
            stage_display: Mutex::new(None),
            excerpt: Mutex::new(None),
        })
    }

    pub fn progress(&self) -> Progress {
        self.progress.lock().clone()
    }

    pub fn state(&self) -> State {
        self.state.lock().clone()
    }

    pub fn preferences(&self) -> Result<Preferences> {
        Ok(self.store.setting("preferences")?.unwrap_or_default())
    }

    pub fn look(&self) -> Result<Look> {
        Ok(self.store.setting("look")?.unwrap_or_default())
    }

    pub fn choice(&self) -> Result<Choice> {
        Ok(self.store.setting("source")?.unwrap_or_default())
    }

    /// Starts to listen, or starts over with another source.
    pub fn start_set(&self) -> Result<()> {
        let tracks = self.tracks()?;
        let input = match std::env::var_os("LYRICAL_RECORDING") {
            Some(path) => Input::Recording(path.into()),
            None => Input::Device(self.choice()?),
        };
        let mut set = self.set.lock();
        // The old set lets go of the device first.
        *set = None;
        self.indexer.set_live(true);
        let app = self.app.clone();
        *set = Some(Set::start(input, tracks, move |event| match event {
            Event::Levels(levels) => tell(&app, "levels", levels),
            Event::Decks(decks, at) => tell(
                &app,
                "decks",
                Report {
                    decks,
                    at: epoch(at),
                },
            ),
            Event::State(state) => {
                if let Some(desk) = app.try_state::<Desk>() {
                    *desk.state.lock() = state.clone();
                    // A recording ends by itself.
                    if matches!(state, State::Off) {
                        desk.indexer.set_live(false);
                    }
                }
                tell(&app, "state", state);
            }
        }));
        Ok(())
    }

    pub fn end_set(&self) {
        let set = self.set.lock().take();
        drop(set);
        self.indexer.set_live(false);
    }

    pub fn is_live(&self) -> bool {
        self.set.lock().is_some()
    }

    fn tracks(&self) -> Result<Tracks> {
        let mut tracks = self.tracks.lock();
        if let Some(tracks) = &*tracks {
            return Ok(tracks.clone());
        }
        let ids = Arc::new(self.store.recognizable()?);
        let read = |store: &Store, id: i64| store.print(id).ok().flatten().unwrap_or_default();
        let index = Index::build(ids.par_iter().map(|id| read(&self.store, *id).peaks));
        let library = Library::with_loader(index, {
            let (ids, store) = (ids.clone(), self.store.clone());
            move |track| read(&store, ids[track])
        });
        let fresh = Tracks {
            library: Arc::new(library),
            ids,
        };
        *tracks = Some(fresh.clone());
        Ok(fresh)
    }

    /// The set of recognizable tracks changed.
    fn refresh(&self) {
        *self.tracks.lock() = None;
        if !self.is_live() {
            return;
        }
        match self.tracks() {
            Ok(tracks) => {
                if let Some(set) = &*self.set.lock() {
                    set.refresh(tracks);
                }
            }
            Err(error) => tracing::error!("reloading the library: {error}"),
        }
    }
}

pub fn tell(app: &AppHandle, event: &str, payload: impl Serialize + Clone) {
    if let Err(error) = app.emit(event, payload) {
        tracing::warn!("{event}: {error}");
    }
}

fn epoch(at: Instant) -> f64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    (now.as_secs_f64() - at.elapsed().as_secs_f64()) * 1_000.0
}
