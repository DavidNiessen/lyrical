//! Reads title, artist and cover from a music file.

use std::io::Cursor;
use std::path::Path;

use lofty::config::ParseOptions;
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::picture::PictureType;
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey};

#[derive(Clone, Debug, Default)]
pub struct Tags {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub genre: Option<String>,
    pub tempo: Option<f64>,
    pub seconds: f64,
    /// The embedded picture, as stored.
    pub cover: Option<Vec<u8>>,
}

pub fn read(path: &Path) -> Tags {
    read_data(path, &std::fs::read(path).unwrap_or_default())
}

/// Like [`read`], for a file that is already in memory.
pub fn read_data(path: &Path, data: &[u8]) -> Tags {
    let mut tags = Tags::default();
    let file = Probe::new(Cursor::new(data))
        .options(ParseOptions::new())
        .guess_file_type()
        .map_err(Into::into)
        .and_then(|probe| probe.read());
    if let Ok(file) = file {
        tags.seconds = file.properties().duration().as_secs_f64();
        if let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) {
            let clean = |text: Option<std::borrow::Cow<str>>| {
                text.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty())
            };
            tags.title = clean(tag.title()).unwrap_or_default();
            tags.artist = clean(tag.artist()).unwrap_or_default();
            tags.album = clean(tag.album());
            tags.genre = clean(tag.genre());
            tags.tempo = tag
                .get_string(ItemKey::Bpm)
                .or_else(|| tag.get_string(ItemKey::IntegerBpm))
                .and_then(|t| t.trim().replace(',', ".").parse().ok())
                .filter(|t| (40.0..400.0).contains(t));
        }
        tags.cover = file
            .tags()
            .iter()
            .flat_map(|t| t.pictures())
            .max_by_key(|p| (p.pic_type() == PictureType::CoverFront, p.data().len()))
            .map(|p| p.data().to_vec());
    }
    if tags.title.is_empty() {
        let (title, artist) = from_name(path);
        tags.title = title;
        if tags.artist.is_empty() {
            tags.artist = artist;
        }
    }
    tags
}

/// Reads "Title - Artist" from a file name.
fn from_name(path: &Path) -> (String, String) {
    let name = path
        .file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    match name.rsplit_once(" - ") {
        Some((title, artist)) => (title.trim().to_owned(), artist.trim().to_owned()),
        None => (name, String::new()),
    }
}
