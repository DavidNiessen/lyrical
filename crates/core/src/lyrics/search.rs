//! Looks up published lyrics on LRCLIB.
//!
//! Only title and artist leave the computer. Results are suggestions: nothing
//! is shown unless the audio of the actual file confirms it.

use std::time::{Duration, Instant};

use serde::Deserialize;

use super::text;
use crate::error::{Error, Result};

const ADDRESS: &str = "https://lrclib.net/api/search";
/// The service asks clients to say what they are.
const CLIENT: &str = concat!("lyrics-client/", env!("CARGO_PKG_VERSION"));

#[derive(Clone, Debug, PartialEq)]
pub struct Published {
    pub id: u64,
    pub title: String,
    pub artist: String,
    pub lines: Vec<String>,
    /// Title and artist agree with the file's tags. A hint, never proof.
    pub named_alike: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    id: u64,
    track_name: Option<String>,
    artist_name: Option<String>,
    #[serde(default)]
    instrumental: bool,
    plain_lyrics: Option<String>,
}

pub struct Search {
    agent: ureq::Agent,
    /// No request before this moment.
    pause: Instant,
}

impl Default for Search {
    fn default() -> Self {
        Self {
            agent: ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(20)))
                .http_status_as_error(false)
                .user_agent(CLIENT)
                .build()
                .into(),
            pause: Instant::now(),
        }
    }
}

impl Search {
    /// Different published texts that may belong to a track.
    pub fn find(&mut self, title: &str, artist: &str) -> Result<Vec<Published>> {
        let mut found: Vec<Published> = Vec::new();
        for query in queries(title, artist) {
            for entry in self.request(&query)? {
                if entry.instrumental {
                    continue;
                }
                let lines = lines(entry.plain_lyrics.as_deref().unwrap_or_default());
                let known = found.iter().any(|f| same_text(&f.lines, &lines));
                if lines.is_empty() || known {
                    continue;
                }
                let named_alike = is_named_alike(
                    title,
                    artist,
                    entry.track_name.as_deref().unwrap_or_default(),
                    entry.artist_name.as_deref().unwrap_or_default(),
                );
                found.push(Published {
                    named_alike,
                    id: entry.id,
                    title: entry.track_name.unwrap_or_default(),
                    artist: entry.artist_name.unwrap_or_default(),
                    lines,
                });
            }
            if found.len() >= 24 {
                break;
            }
        }
        Ok(found)
    }

    fn request(&mut self, query: &[(&str, String)]) -> Result<Vec<Entry>> {
        for _ in 0..4 {
            std::thread::sleep(self.pause.saturating_duration_since(Instant::now()));
            let pairs = query.iter().map(|(key, value)| (*key, value.as_str()));
            let mut response = self
                .agent
                .get(ADDRESS)
                .query_pairs(pairs)
                .call()
                .map_err(|e| Error::Network(e.to_string()))?;
            // Stay well below the published limit.
            self.pause = Instant::now() + Duration::from_millis(1_500);
            let status = response.status().as_u16();
            if status == 429 || status >= 500 {
                let wait = response
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok()?.parse().ok())
                    .unwrap_or(20u64);
                self.pause = Instant::now() + Duration::from_secs(wait.min(120));
                continue;
            }
            if status != 200 {
                return Err(Error::Network(format!("lyrics search answered {status}")));
            }
            return response
                .body_mut()
                .read_json()
                .map_err(|e| Error::Network(e.to_string()));
        }
        Err(Error::Network("lyrics search is busy".into()))
    }
}

fn is_named_alike(title: &str, artist: &str, other_title: &str, other_artist: &str) -> bool {
    let flat = |name: &str| text::words(name).collect::<Vec<_>>().join(" ");
    let theirs = songs(other_title).first().map(|s| flat(s));
    let same_song = songs(title).iter().any(|s| Some(flat(s)) == theirs);
    let ours: Vec<String> = split_artists(artist).iter().map(|a| flat(a)).collect();
    let same_artist = split_artists(other_artist)
        .iter()
        .any(|a| ours.contains(&flat(a)));
    same_song && same_artist
}

fn lines(plain: &str) -> Vec<String> {
    plain
        .lines()
        .map(str::trim)
        // Section marks such as [Chorus] are not sung.
        .filter(|line| !(line.starts_with('[') && line.ends_with(']')))
        .filter(|line| line.chars().any(char::is_alphanumeric))
        .map(str::to_owned)
        .collect()
}

fn same_text(a: &[String], b: &[String]) -> bool {
    let flat = |lines: &[String]| {
        lines
            .iter()
            .flat_map(|l| text::words(l))
            .collect::<Vec<_>>()
    };
    flat(a) == flat(b)
}

/// Searches from precise to broad.
fn queries(title: &str, artist: &str) -> Vec<Vec<(&'static str, String)>> {
    let mut out: Vec<Vec<(&'static str, String)>> = Vec::new();
    let artists = split_artists(artist);
    for song in songs(title) {
        for artist in artists.iter().take(3) {
            out.push(vec![
                ("track_name", song.clone()),
                ("artist_name", artist.clone()),
            ]);
        }
        out.push(vec![("track_name", song)]);
    }
    out.truncate(7);
    out
}

fn split_artists(artist: &str) -> Vec<String> {
    let mut rest = artist.to_owned();
    for separator in [
        " feat. ",
        " ft. ",
        " featuring ",
        " & ",
        " vs. ",
        " vs ",
        " x ",
        ";",
        "/",
    ] {
        rest = rest.replace(separator, ",");
    }
    rest.split(',')
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .collect()
}

/// Names of the songs behind a remix title. Mashups hold several.
pub fn songs(title: &str) -> Vec<String> {
    let mut plain = String::new();
    let mut depth = 0;
    for c in title.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = (depth - 1i32).max(0),
            _ if depth == 0 => plain.push(c),
            _ => {}
        }
    }
    let lower = plain.to_lowercase();
    let cut = [" feat.", " feat ", " ft.", " ft ", " featuring "]
        .iter()
        .filter_map(|mark| lower.find(mark))
        // Lowercasing may change lengths, so only cut where both agree.
        .filter(|&at| plain.is_char_boundary(at))
        .min()
        .unwrap_or(plain.len());
    let base = plain[..cut]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let base = if base.is_empty() {
        title.trim().to_owned()
    } else {
        base
    };
    let mut out = vec![base.clone()];
    for separator in [" x ", " X ", " vs. ", " vs ", " / "] {
        if base.contains(separator) {
            out.extend(base.split(separator).map(|s| s.trim().to_owned()));
        }
    }
    out.retain(|s| !s.is_empty());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_song_behind_a_remix() {
        assert_eq!(songs("Paper Moon (Someone Schranz Edit)"), ["Paper Moon"]);
        assert_eq!(songs("Paper Moon feat. Someone [Extended]"), ["Paper Moon"]);
        assert_eq!(songs("(Untitled)"), ["(Untitled)"]);
        assert_eq!(songs("One x Two"), ["One x Two", "One", "Two"]);
    }

    #[test]
    fn splits_artists() {
        assert_eq!(split_artists("A, B & C feat. D"), ["A", "B", "C", "D"]);
    }

    #[test]
    fn drops_section_marks() {
        assert_eq!(lines("[Chorus]\nHello there\n\n♪\n"), ["Hello there"]);
    }
}
