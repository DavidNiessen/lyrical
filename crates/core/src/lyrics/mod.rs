//! Finds out what is sung in a track, and when.

pub mod fit;
pub mod phrases;
pub mod prepare;
pub mod restore;
pub mod search;
pub mod text;

use serde::{Deserialize, Serialize};

/// Timed lyrics of one track. All times are seconds in the original file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Lyrics {
    pub language: Option<String>,
    /// The published text that was confirmed by the audio.
    pub reference: Option<Reference>,
    pub lines: Vec<Line>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reference {
    pub id: u64,
    pub title: String,
    pub artist: String,
    /// Share of the clearly heard words that the text explains.
    pub coverage: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub words: Vec<Word>,
    pub origin: Origin,
    /// 0 to 1.
    pub confidence: f32,
    #[serde(default)]
    pub hidden: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Origin {
    /// Written down by the speech model.
    Heard,
    /// Heard clearly elsewhere in the same track.
    Repeated,
    /// Published wording that the audio confirmed.
    Published,
    /// Typed by the DJ.
    Edited,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Word {
    pub text: String,
    pub start: f64,
    pub end: f64,
    pub confidence: f32,
}

impl Line {
    pub fn start(&self) -> f64 {
        self.words.first().map_or(0.0, |w| w.start)
    }

    pub fn end(&self) -> f64 {
        self.words.last().map_or(0.0, |w| w.end)
    }

    pub fn text(&self) -> String {
        let words: Vec<&str> = self.words.iter().map(|w| w.text.as_str()).collect();
        words.join(" ")
    }
}
