//! The library database. It lives in the app's own data folder and never
//! touches the music files.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use parking_lot::Mutex;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

use super::cover::{Cover, Palette};
use super::tags::Tags;
use crate::error::Result;
use crate::lyrics::{Lyrics, Origin};
use crate::recognize::print::Print;

const SCHEMA: &str = "
CREATE TABLE folder (path TEXT PRIMARY KEY) WITHOUT ROWID;
CREATE TABLE track (
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    size INTEGER NOT NULL,
    modified INTEGER NOT NULL,
    missing INTEGER NOT NULL DEFAULT 0,
    title TEXT NOT NULL DEFAULT '',
    artist TEXT NOT NULL DEFAULT '',
    album TEXT,
    genre TEXT,
    tempo REAL,
    seconds REAL NOT NULL DEFAULT 0,
    palette TEXT,
    listened INTEGER NOT NULL DEFAULT 0,
    problem TEXT,
    stage TEXT NOT NULL DEFAULT 'waiting',
    lines INTEGER NOT NULL DEFAULT 0,
    unsure INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE print (track INTEGER PRIMARY KEY REFERENCES track(id) ON DELETE CASCADE, data BLOB NOT NULL);
CREATE TABLE cover (track INTEGER PRIMARY KEY REFERENCES track(id) ON DELETE CASCADE, jpeg BLOB NOT NULL);
CREATE TABLE lyrics (track INTEGER PRIMARY KEY REFERENCES track(id) ON DELETE CASCADE, data TEXT NOT NULL);
CREATE TABLE setting (name TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
";
const VERSION: i64 = 1;

/// How far the lyrics of a track are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LyricsState {
    Waiting,
    /// Made by the models.
    Ready,
    /// Nothing is sung, or nothing that can be understood.
    Empty,
    Failed,
    /// Changed by hand. Never replaced without asking.
    Edited,
}

impl LyricsState {
    fn name(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Ready => "ready",
            Self::Empty => "empty",
            Self::Failed => "failed",
            Self::Edited => "edited",
        }
    }

    fn of(name: &str) -> Self {
        match name {
            "ready" => Self::Ready,
            "empty" => Self::Empty,
            "failed" => Self::Failed,
            "edited" => Self::Edited,
            _ => Self::Waiting,
        }
    }
}

/// One row of the library list.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: i64,
    pub path: PathBuf,
    pub missing: bool,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub genre: Option<String>,
    pub tempo: Option<f64>,
    pub seconds: f64,
    pub palette: Palette,
    pub has_cover: bool,
    /// Whether the track can be recognized.
    pub recognizable: bool,
    pub lyrics: LyricsState,
    pub lines: u32,
    /// Lines the models were not sure about.
    pub unsure: u32,
    pub problem: Option<String>,
}

/// A music file as found on disk.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub path: PathBuf,
    pub size: u64,
    pub modified: i64,
}

pub struct Store {
    connection: Mutex<Connection>,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        Self::prepare(Connection::open(path)?)
    }

    #[cfg(test)]
    pub fn in_memory() -> Result<Self> {
        Self::prepare(Connection::open_in_memory()?)
    }

    fn prepare(mut connection: Connection) -> Result<Self> {
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        connection.pragma_update(None, "foreign_keys", true)?;
        connection.busy_timeout(std::time::Duration::from_secs(10))?;
        let version: i64 = connection.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version > VERSION {
            return Err(crate::Error::Invalid(
                "this library was made by a newer version of Lyrical".into(),
            ));
        }
        if version < 1 {
            let change = connection.transaction()?;
            change.execute_batch(SCHEMA)?;
            change.pragma_update(None, "user_version", VERSION)?;
            change.commit()?;
        }
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    pub fn folders(&self) -> Result<Vec<PathBuf>> {
        let connection = self.connection.lock();
        let mut query = connection.prepare("SELECT path FROM folder ORDER BY path")?;
        let rows = query.query_map([], |r| r.get::<_, String>(0))?;
        Ok(rows
            .map(|r| r.map(PathBuf::from))
            .collect::<Result<_, _>>()?)
    }

    pub fn add_folder(&self, path: &Path) -> Result<()> {
        self.connection.lock().execute(
            "INSERT OR IGNORE INTO folder VALUES (?1)",
            [path.to_string_lossy()],
        )?;
        Ok(())
    }

    /// Forgets a folder. Its tracks are marked missing by the next scan, so
    /// their lyrics come back when the folder does.
    pub fn remove_folder(&self, path: &Path) -> Result<()> {
        self.connection.lock().execute(
            "DELETE FROM folder WHERE path = ?1",
            [path.to_string_lossy()],
        )?;
        Ok(())
    }

    /// Brings the list of tracks in line with the files that exist. Renamed
    /// files keep everything that is known about them, and nothing changes for
    /// folders that are `offline`, such as a drive that is not plugged in.
    pub fn sync(&self, found: &[Found], offline: &[PathBuf]) -> Result<()> {
        let mut connection = self.connection.lock();
        let change = connection.transaction()?;
        {
            let mut known = change.prepare("SELECT id, path, size, modified FROM track")?;
            let rows: Vec<(i64, String, i64, i64)> = known
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<Result<_, _>>()?;
            let present: HashSet<String> = found
                .iter()
                .map(|f| f.path.to_string_lossy().into_owned())
                .collect();
            let mut gone: Vec<_> = rows
                .iter()
                .filter(|(_, path, ..)| {
                    !present.contains(path)
                        && !offline.iter().any(|f| Path::new(path).starts_with(f))
                })
                .collect();
            let known: std::collections::HashMap<&str, (i64, i64)> = rows
                .iter()
                .map(|(_, path, size, modified)| (path.as_str(), (*size, *modified)))
                .collect();
            for (id, ..) in &gone {
                change.execute("UPDATE track SET missing = 1 WHERE id = ?1", [id])?;
            }
            for file in found {
                let path = file.path.to_string_lossy();
                let stamp = (file.size as i64, file.modified);
                match known.get(path.as_ref()) {
                    Some(old) if *old == stamp => {
                        change.execute("UPDATE track SET missing = 0 WHERE path = ?1", [&path])?;
                    }
                    Some(_) => {
                        // Usually just new tags. The indexer finds out.
                        change.execute(
                            "UPDATE track SET missing = 0, listened = 0, problem = NULL,
                             size = ?2, modified = ?3 WHERE path = ?1",
                            params![path, stamp.0, stamp.1],
                        )?;
                    }
                    None => {
                        let twin = gone
                            .iter()
                            .position(|(_, _, size, modified)| (*size, *modified) == stamp);
                        if let Some(at) = twin {
                            change.execute(
                                "UPDATE track SET path = ?2, missing = 0 WHERE id = ?1",
                                params![gone.swap_remove(at).0, path],
                            )?;
                        } else {
                            change.execute(
                                "INSERT INTO track (path, size, modified) VALUES (?1, ?2, ?3)",
                                params![path, stamp.0, stamp.1],
                            )?;
                        }
                    }
                }
            }
        }
        change.commit()?;
        Ok(())
    }

    /// Tracks that still have to be listened to.
    pub fn unheard(&self) -> Result<Vec<(i64, PathBuf)>> {
        self.pairs("SELECT id, path FROM track WHERE listened = 0 AND missing = 0 ORDER BY path")
    }

    /// Tracks that still need lyrics.
    pub fn without_lyrics(&self) -> Result<Vec<(i64, PathBuf)>> {
        self.pairs(
            "SELECT id, path FROM track WHERE stage = 'waiting' AND listened = 1
             AND problem IS NULL AND missing = 0 ORDER BY id",
        )
    }

    fn pairs(&self, query: &str) -> Result<Vec<(i64, PathBuf)>> {
        let connection = self.connection.lock();
        let mut query = connection.prepare(query)?;
        let rows = query.query_map([], |r| {
            Ok((r.get(0)?, PathBuf::from(r.get::<_, String>(1)?)))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Saves what listening to a file brought up. Lyrics stay when the audio
    /// is still the same and only the tags changed.
    pub fn save_listened(
        &self,
        id: i64,
        tags: &Tags,
        print: &Print,
        cover: Option<&Cover>,
    ) -> Result<()> {
        let data = print.to_bytes();
        let mut connection = self.connection.lock();
        let change = connection.transaction()?;
        let before: Option<Vec<u8>> = change
            .query_row("SELECT data FROM print WHERE track = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?;
        if before.is_some_and(|b| b != data) {
            change.execute("DELETE FROM lyrics WHERE track = ?1", [id])?;
            change.execute(
                "UPDATE track SET stage = 'waiting', lines = 0, unsure = 0 WHERE id = ?1",
                [id],
            )?;
        }
        change.execute(
            "UPDATE track SET title = ?2, artist = ?3, album = ?4, genre = ?5, tempo = ?6,
             seconds = ?7, palette = ?8, listened = 1, problem = NULL WHERE id = ?1",
            params![
                id,
                tags.title,
                tags.artist,
                tags.album,
                tags.genre,
                tags.tempo,
                print.seconds(),
                cover.map(|c| to_json(&c.palette)).transpose()?,
            ],
        )?;
        change.execute(
            "INSERT OR REPLACE INTO print VALUES (?1, ?2)",
            params![id, data],
        )?;
        match cover {
            Some(cover) => change.execute(
                "INSERT OR REPLACE INTO cover VALUES (?1, ?2)",
                params![id, cover.jpeg],
            )?,
            None => change.execute("DELETE FROM cover WHERE track = ?1", [id])?,
        };
        change.commit()?;
        Ok(())
    }

    /// Remembers that a file could not be read.
    pub fn save_problem(&self, id: i64, tags: &Tags, problem: &str) -> Result<()> {
        self.connection.lock().execute(
            "UPDATE track SET title = ?2, artist = ?3, listened = 1, problem = ?4 WHERE id = ?1",
            params![id, tags.title, tags.artist, problem],
        )?;
        Ok(())
    }

    pub fn save_lyrics(&self, id: i64, lyrics: &Lyrics, state: LyricsState) -> Result<()> {
        let shown = lyrics.lines.iter().filter(|l| !l.hidden).count();
        let unsure = lyrics
            .lines
            .iter()
            .filter(|l| l.hidden && l.origin != Origin::Edited)
            .count();
        let mut connection = self.connection.lock();
        let change = connection.transaction()?;
        change.execute(
            "INSERT OR REPLACE INTO lyrics VALUES (?1, ?2)",
            params![id, to_json(lyrics)?],
        )?;
        change.execute(
            "UPDATE track SET stage = ?2, lines = ?3, unsure = ?4 WHERE id = ?1",
            params![id, state.name(), shown as i64, unsure as i64],
        )?;
        change.commit()?;
        Ok(())
    }

    /// Changes the state without touching the lyrics, for example to have
    /// them prepared again.
    pub fn mark_lyrics(&self, id: i64, state: LyricsState) -> Result<()> {
        self.connection.lock().execute(
            "UPDATE track SET stage = ?2 WHERE id = ?1",
            params![id, state.name()],
        )?;
        Ok(())
    }

    pub fn lyrics(&self, id: i64) -> Result<Option<Lyrics>> {
        let text: Option<String> = self
            .connection
            .lock()
            .query_row("SELECT data FROM lyrics WHERE track = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?;
        // Unreadable lyrics count as none, so they are prepared again.
        Ok(text.and_then(|t| serde_json::from_str(&t).ok()))
    }

    pub fn cover(&self, id: i64) -> Result<Option<Vec<u8>>> {
        Ok(self
            .connection
            .lock()
            .query_row("SELECT jpeg FROM cover WHERE track = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub fn print(&self, id: i64) -> Result<Option<Print>> {
        let data: Option<Vec<u8>> = self
            .connection
            .lock()
            .query_row("SELECT data FROM print WHERE track = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?;
        data.map(|d| Print::from_bytes(&d)).transpose()
    }

    /// Tracks that can be recognized.
    pub fn recognizable(&self) -> Result<Vec<i64>> {
        let connection = self.connection.lock();
        let mut query = connection.prepare(
            "SELECT id FROM track JOIN print ON print.track = track.id
             WHERE missing = 0 ORDER BY id",
        )?;
        let rows = query.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn track(&self, id: i64) -> Result<Option<Track>> {
        Ok(self
            .connection
            .lock()
            .query_row(&format!("{TRACKS} WHERE id = ?1"), [id], read_track)
            .optional()?)
    }

    pub fn tracks(&self) -> Result<Vec<Track>> {
        let connection = self.connection.lock();
        let mut query = connection.prepare(&format!(
            "{TRACKS} WHERE missing = 0 ORDER BY title COLLATE NOCASE, artist COLLATE NOCASE"
        ))?;
        let rows = query.query_map([], read_track)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn setting<T: serde::de::DeserializeOwned>(&self, name: &str) -> Result<Option<T>> {
        let text: Option<String> = self
            .connection
            .lock()
            .query_row("SELECT value FROM setting WHERE name = ?1", [name], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(text.and_then(|t| serde_json::from_str(&t).ok()))
    }

    pub fn set_setting<T: Serialize>(&self, name: &str, value: &T) -> Result<()> {
        self.connection.lock().execute(
            "INSERT OR REPLACE INTO setting VALUES (?1, ?2)",
            params![name, to_json(value)?],
        )?;
        Ok(())
    }
}

const TRACKS: &str = "SELECT id, path, missing, title, artist, album, genre, tempo, seconds,
    palette, listened, problem, stage, lines, unsure,
    EXISTS (SELECT 1 FROM cover WHERE cover.track = track.id) FROM track";

fn read_track(row: &Row) -> rusqlite::Result<Track> {
    let path = PathBuf::from(row.get::<_, String>(1)?);
    let (mut title, artist): (String, String) = (row.get(3)?, row.get(4)?);
    if title.is_empty() {
        title = path
            .file_stem()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
    }
    let palette = row
        .get::<_, Option<String>>(9)?
        .and_then(|p| serde_json::from_str(&p).ok())
        .unwrap_or_else(|| super::cover::fallback(&format!("{title}{artist}")));
    let problem: Option<String> = row.get(11)?;
    Ok(Track {
        id: row.get(0)?,
        path,
        missing: row.get(2)?,
        title,
        artist,
        album: row.get(5)?,
        genre: row.get(6)?,
        tempo: row.get(7)?,
        seconds: row.get(8)?,
        palette,
        has_cover: row.get(15)?,
        recognizable: row.get::<_, bool>(10)? && problem.is_none(),
        lyrics: LyricsState::of(&row.get::<_, String>(12)?),
        lines: row.get(13)?,
        unsure: row.get(14)?,
        problem,
    })
}

fn to_json<T: Serialize>(value: &T) -> Result<String> {
    serde_json::to_string(value).map_err(|e| crate::Error::Invalid(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::{Line, Word};

    fn file(path: &str, size: u64, modified: i64) -> Found {
        Found {
            path: path.into(),
            size,
            modified,
        }
    }

    fn lyrics() -> Lyrics {
        Lyrics {
            language: Some("en".into()),
            reference: None,
            lines: vec![Line {
                words: vec![Word {
                    text: "hello".into(),
                    start: 1.0,
                    end: 1.5,
                    confidence: 0.9,
                }],
                origin: Origin::Heard,
                confidence: 0.9,
                hidden: false,
            }],
        }
    }

    fn noise(seed: u32) -> Print {
        let mut state = seed;
        let samples: Vec<f32> = (0..22_050)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (state >> 16) as f32 / 65_536.0 - 0.5
            })
            .collect();
        Print::from_samples(&samples)
    }

    fn listened(store: &Store, print: &Print) -> i64 {
        let (id, _) = store.unheard().unwrap()[0].clone();
        store
            .save_listened(id, &Tags::default(), print, None)
            .unwrap();
        id
    }

    #[test]
    fn renamed_files_keep_their_lyrics() {
        let store = Store::in_memory().unwrap();
        store.sync(&[file("a.flac", 10, 1)], &[]).unwrap();
        let id = listened(&store, &noise(1));
        store
            .save_lyrics(id, &lyrics(), LyricsState::Ready)
            .unwrap();
        store.sync(&[file("b.flac", 10, 1)], &[]).unwrap();
        let tracks = store.tracks().unwrap();
        assert_eq!(tracks.len(), 1);
        assert_eq!((tracks[0].id, tracks[0].lines), (id, 1));
        assert!(store.unheard().unwrap().is_empty());
    }

    #[test]
    fn new_tags_keep_lyrics_but_new_audio_does_not() {
        let store = Store::in_memory().unwrap();
        store.sync(&[file("a.flac", 10, 1)], &[]).unwrap();
        let id = listened(&store, &noise(1));
        store
            .save_lyrics(id, &lyrics(), LyricsState::Edited)
            .unwrap();
        store.sync(&[file("a.flac", 11, 2)], &[]).unwrap();
        listened(&store, &noise(1));
        assert_eq!(store.lyrics(id).unwrap(), Some(lyrics()));
        store.sync(&[file("a.flac", 12, 3)], &[]).unwrap();
        listened(&store, &noise(2));
        assert_eq!(store.lyrics(id).unwrap(), None);
        assert_eq!(store.without_lyrics().unwrap().len(), 1);
    }

    #[test]
    fn missing_files_come_back_as_they_were() {
        let store = Store::in_memory().unwrap();
        store.sync(&[file("a.flac", 10, 1)], &[]).unwrap();
        let id = listened(&store, &noise(1));
        store.sync(&[], &[]).unwrap();
        assert!(store.tracks().unwrap().is_empty());
        assert!(store.recognizable().unwrap().is_empty());
        store.sync(&[file("a.flac", 10, 1)], &[]).unwrap();
        assert_eq!(store.recognizable().unwrap(), vec![id]);
    }

    #[test]
    fn unplugged_drives_change_nothing() {
        let store = Store::in_memory().unwrap();
        let folder = PathBuf::from("music");
        let path = folder.join("a.flac");
        store
            .sync(&[file(&path.to_string_lossy(), 10, 1)], &[])
            .unwrap();
        store.sync(&[], &[folder]).unwrap();
        assert_eq!(store.tracks().unwrap().len(), 1);
    }

    #[test]
    fn settings_survive() {
        let store = Store::in_memory().unwrap();
        store.set_setting("offset", &-0.12).unwrap();
        assert_eq!(store.setting::<f64>("offset").unwrap(), Some(-0.12));
        assert_eq!(store.setting::<f64>("nothing").unwrap(), None);
    }
}
