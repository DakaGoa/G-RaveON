//! Shared event model and genre rules. The `scan` feature adds the internet scanner (native only).
use serde::{Deserialize, Serialize};

#[cfg(feature = "scan")]
pub mod scan;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Party,
    Festival,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Event {
    /// "<source>:<source id>"
    pub id: String,
    pub title: String,
    pub kind: Kind,
    /// Wall-clock time at the venue, "YYYY-MM-DDTHH:MM".
    pub start: String,
    pub end: Option<String>,
    /// The real instant (RFC 3339, UTC), used for reminders.
    pub start_utc: String,
    pub country: String,
    pub country_code: String,
    pub city: String,
    pub genres: Vec<String>,
    pub url: String,
    pub image: Option<String>,
    pub source: String,
    /// Source's last-modified stamp; lets the scanner skip unchanged events.
    #[serde(default)]
    pub modified: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Feed {
    pub scanned_at: String,
    pub events: Vec<Event>,
}

/// Umbrella genres; filtering by one also matches its subgenres.
pub const FAMILIES: [&str; 4] = ["Techno", "House", "Trance", "Psytrance"];

/// (genre, family, keywords). Only events matching at least one entry are kept.
pub const GENRES: &[(&str, &str, &[&str])] = &[
    ("Techno", "Techno", &["techno"]),
    ("Hard Techno", "Techno", &["hard techno", "hardtechno", "hard-techno"]),
    ("Melodic Techno", "Techno", &["melodic techno"]),
    ("Minimal Techno", "Techno", &["minimal techno"]),
    ("Acid Techno", "Techno", &["acid techno"]),
    ("Industrial Techno", "Techno", &["industrial techno"]),
    ("Peak Time Techno", "Techno", &["peak time", "peaktime", "peak-time"]),
    ("Hypnotic Techno", "Techno", &["hypnotic techno"]),
    ("House", "House", &["house music"]),
    ("Deep House", "House", &["deep house", "deephouse"]),
    ("Tech House", "House", &["tech house", "tech-house", "techhouse"]),
    ("Minimal House", "House", &["minimal house"]),
    ("Afro House", "House", &["afro house", "afrohouse", "afro-house"]),
    ("Progressive House", "House", &["progressive house", "prog house"]),
    ("Melodic House", "House", &["melodic house"]),
    ("Organic House", "House", &["organic house"]),
    ("Acid House", "House", &["acid house"]),
    ("Trance", "Trance", &["trance"]),
    ("Uplifting Trance", "Trance", &["uplifting trance", "uplifting"]),
    ("Progressive Trance", "Trance", &["progressive trance"]),
    ("Hard Trance", "Trance", &["hard trance"]),
    ("Vocal Trance", "Trance", &["vocal trance"]),
    ("Psytrance", "Psytrance", &["psytrance", "psy-trance", "psy trance", "psychedelic trance", "psy"]),
    ("Goa Trance", "Psytrance", &["goa trance", "goa"]),
    ("Progressive Psy", "Psytrance", &["progressive psy", "prog psy", "psy prog", "psyprog", "progressive psytrance"]),
    ("Full On", "Psytrance", &["full on", "full-on", "fullon"]),
    ("Forest Psy", "Psytrance", &["forest"]),
    ("Dark Psy", "Psytrance", &["dark psy", "darkpsy", "dark psytrance", "darkpsytrance", "darkprog"]),
    ("Hi-Tech", "Psytrance", &["hi-tech", "hitech", "hi tech"]),
];

/// Genres (plus their families) mentioned in `text`, in table order.
pub fn classify(text: &str) -> Vec<String> {
    let t = text.to_lowercase();
    let mut out = Vec::new();
    for (genre, family, keys) in GENRES {
        if keys.iter().any(|k| has_word(&t, k)) {
            add_genre(&mut out, genre, family);
        }
    }
    out
}

/// Adds a genre given by its exact name (e.g. a source's own sub-genre field).
pub fn add_named(out: &mut Vec<String>, name: &str) {
    if let Some((g, f, _)) = GENRES.iter().find(|(g, ..)| g.eq_ignore_ascii_case(name.trim())) {
        add_genre(out, g, f);
    }
}

pub fn family_of(genre: &str) -> &'static str {
    GENRES.iter().find(|(g, ..)| *g == genre).map_or("Psytrance", |(_, f, _)| f)
}

fn add_genre(out: &mut Vec<String>, genre: &str, family: &str) {
    for g in [genre, family] {
        if !out.iter().any(|o| o == g) {
            out.push(g.to_string());
        }
    }
}

/// Day of week, 0 = Sunday (Sakamoto's method).
pub fn weekday(y: i32, m: u32, d: u32) -> usize {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    (y + y / 4 - y / 100 + y / 400 + T[(m as usize).clamp(1, 12) - 1] + d as i32).rem_euclid(7) as usize
}

pub fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Keep only http(s) links from sources, so nothing like `javascript:` reaches an href.
pub fn web_url(url: &str) -> Option<String> {
    let u = url.trim();
    (u.starts_with("https://") || u.starts_with("http://")).then(|| u.to_string())
}

/// `needle` occurs in `hay` as a whole word (not inside e.g. "psylocibine").
fn has_word(hay: &str, needle: &str) -> bool {
    hay.match_indices(needle).any(|(i, _)| {
        let before = hay[..i].chars().next_back();
        let after = hay[i + needle.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_subgenres_with_family() {
        assert_eq!(classify("HARD TECHNO night"), ["Techno", "Hard Techno"]);
        assert_eq!(classify("Forest & Dark Psy gathering"), ["Psytrance", "Forest Psy", "Dark Psy"]);
        assert_eq!(classify("Afro House sunset"), ["Afro House", "House"]);
    }

    #[test]
    fn ignores_partial_words_and_other_styles() {
        assert!(classify("Dr.Psylocibine presents Trap House").is_empty());
        assert!(classify("Drum & Bass, Dubstep").is_empty());
    }

    #[test]
    fn calendar_math() {
        assert_eq!(weekday(2026, 12, 1), 2); // Tuesday
        assert_eq!(weekday(2027, 1, 1), 5); // Friday
        assert_eq!(weekday(2028, 2, 29), 2); // Tuesday
        assert_eq!(days_in_month(2028, 2), 29);
        assert_eq!(days_in_month(2100, 2), 28);
        assert_eq!(days_in_month(2026, 11), 30);
    }

    #[test]
    fn only_web_links() {
        assert_eq!(web_url(" https://x.org/a ").as_deref(), Some("https://x.org/a"));
        assert!(web_url("javascript:alert(1)").is_none());
    }

    #[test]
    fn adds_named_genre() {
        let mut g = Vec::new();
        add_named(&mut g, "house");
        assert_eq!(g, ["House"]);
    }
}
