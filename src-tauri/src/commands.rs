//! Everything the windows can ask for.

use std::path::{Path, PathBuf};

use lyrical_core::Error;
use lyrical_core::audio::capture::{Choice, Source, sources as list_sources};
use lyrical_core::audio::decode::decode;
use lyrical_core::library::indexer::{Preferences, Progress};
use lyrical_core::library::store::{LyricsState, Track};
use lyrical_core::live::State as LiveState;
use lyrical_core::lyrics::{Line, Lyrics};
use lyrical_core::models::download;
use serde::{Serialize, Serializer};
use tauri::ipc::Response;
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

use crate::desk::{Desk, Look, tell};
use crate::stage;

/// Errors arrive in the windows as plain sentences.
pub struct Failure(String);

impl<E: std::error::Error> From<E> for Failure {
    fn from(error: E) -> Self {
        Self(error.to_string())
    }
}

impl Serialize for Failure {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

type Answer<T = ()> = Result<T, Failure>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    version: String,
    folders: Vec<PathBuf>,
    preferences: Preferences,
    look: Look,
    choice: Choice,
    progress: Progress,
    paused: bool,
    state: LiveState,
    stage: Option<String>,
    models_installed: bool,
    models_bytes: u64,
}

#[tauri::command(async)]
pub fn overview(app: AppHandle, desk: State<Desk>) -> Answer<Overview> {
    Ok(Overview {
        version: app.package_info().version.to_string(),
        folders: desk.store.folders()?,
        preferences: desk.preferences()?,
        look: desk.look()?,
        choice: desk.choice()?,
        progress: desk.progress(),
        paused: desk.indexer.is_paused(),
        state: desk.state(),
        stage: desk.stage_display.lock().clone(),
        models_installed: download::installed(&desk.models).is_some(),
        models_bytes: download::total(),
    })
}

#[tauri::command(async)]
pub fn tracks(desk: State<Desk>) -> Answer<Vec<Track>> {
    Ok(desk.store.tracks()?)
}

#[tauri::command(async)]
pub fn track(desk: State<Desk>, id: i64) -> Answer<Option<Track>> {
    Ok(desk.store.track(id)?)
}

#[tauri::command(async)]
pub fn lyrics(desk: State<Desk>, id: i64) -> Answer<Option<Lyrics>> {
    Ok(desk.store.lyrics(id)?)
}

/// The cover as JPEG, empty when the track has none.
#[tauri::command(async)]
pub fn cover(desk: State<Desk>, id: i64) -> Answer<Response> {
    Ok(Response::new(desk.store.cover(id)?.unwrap_or_default()))
}

/// Part of a track as a wave file, to check a line by ear.
#[tauri::command(async)]
pub fn excerpt(desk: State<Desk>, id: i64, from: f64, to: f64) -> Answer<Response> {
    let mut last = desk.excerpt.lock();
    if last.as_ref().is_none_or(|(known, _)| *known != id) {
        let track = desk
            .store
            .track(id)?
            .ok_or_else(|| Error::Invalid("unknown track".into()))?;
        *last = Some((id, decode(&track.path)?));
    }
    let (_, audio) = last.as_ref().expect("just filled");
    Ok(Response::new(audio.cut(from, to).to_wave()))
}

/// Lets the DJ pick a music folder. Returns the new list of folders.
#[tauri::command(async)]
pub fn choose_folder(app: AppHandle, desk: State<Desk>) -> Answer<Vec<PathBuf>> {
    let picked = app
        .dialog()
        .file()
        .set_title("Choose a music folder")
        .blocking_pick_folder();
    if let Some(folder) = picked {
        desk.store.add_folder(&folder.into_path()?)?;
        desk.indexer.scan();
    }
    Ok(desk.store.folders()?)
}

#[tauri::command(async)]
pub fn remove_folder(desk: State<Desk>, folder: PathBuf) -> Answer<Vec<PathBuf>> {
    desk.store.remove_folder(&folder)?;
    desk.indexer.scan();
    Ok(desk.store.folders()?)
}

#[tauri::command(async)]
pub fn scan(desk: State<Desk>) {
    desk.indexer.scan();
}

/// Shows a track in the file manager.
#[tauri::command(async)]
pub fn show_file(app: AppHandle, desk: State<Desk>, id: i64) -> Answer {
    if let Some(track) = desk.store.track(id)? {
        app.opener().reveal_item_in_dir(Path::new(&track.path))?;
    }
    Ok(())
}

#[tauri::command(async)]
pub fn prefer(desk: State<Desk>, preferences: Preferences) -> Answer {
    desk.store.set_setting("preferences", &preferences)?;
    desk.indexer.prefer(preferences);
    Ok(())
}

#[tauri::command(async)]
pub fn pause(desk: State<Desk>, paused: bool) {
    desk.indexer.pause(paused);
}

/// Has the lyrics of one track written next, replacing what is there.
#[tauri::command(async)]
pub fn prepare_lyrics(app: AppHandle, desk: State<Desk>, id: i64) -> Answer {
    desk.store.mark_lyrics(id, LyricsState::Waiting)?;
    if let Some(track) = desk.store.track(id)? {
        tell(&app, "track", track);
    }
    desk.indexer.prepare(id);
    Ok(())
}

#[tauri::command(async)]
pub fn save_lyrics(app: AppHandle, desk: State<Desk>, id: i64, lyrics: Lyrics) -> Answer {
    desk.store.save_lyrics(id, &lyrics, LyricsState::Edited)?;
    if let Some(track) = desk.store.track(id)? {
        tell(&app, "track", track);
    }
    // The stage may be showing them right now.
    tell(&app, "lyrics", id);
    Ok(())
}

/// Finds out when the words of a corrected line are sung.
#[tauri::command(async)]
pub fn retime(desk: State<Desk>, id: i64, start: f64, end: f64, text: String) -> Answer<Line> {
    Ok(desk.indexer.retime(id, start, end, text)?)
}

#[tauri::command(async)]
pub fn sources() -> Answer<Vec<Source>> {
    Ok(list_sources()?)
}

#[tauri::command(async)]
pub fn choose_source(desk: State<Desk>, choice: Choice) -> Answer {
    desk.store.set_setting("source", &choice)?;
    if desk.is_live() {
        desk.start_set()?;
    }
    Ok(())
}

#[tauri::command(async)]
pub fn start_set(desk: State<Desk>) -> Answer {
    Ok(desk.start_set()?)
}

#[tauri::command(async)]
pub fn end_set(desk: State<Desk>) {
    desk.end_set();
}

#[tauri::command(async)]
pub fn set_look(app: AppHandle, desk: State<Desk>, look: Look) -> Answer {
    desk.store.set_setting("look", &look)?;
    tell(&app, "look", look);
    Ok(())
}

#[tauri::command(async)]
pub fn displays(app: AppHandle) -> Answer<Vec<stage::Display>> {
    Ok(stage::displays(&app)?)
}

#[tauri::command(async)]
pub fn open_stage(app: AppHandle, display: Option<String>) -> Answer {
    Ok(stage::open(&app, display)?)
}

#[tauri::command(async)]
pub fn close_stage(app: AppHandle) -> Answer {
    Ok(stage::close(&app)?)
}
