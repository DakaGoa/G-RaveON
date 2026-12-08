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
    /// Venue name / address as the source gives it.
    #[serde(default)]
    pub venue: String,
    #[serde(default)]
    pub lat: Option<f64>,
    #[serde(default)]
    pub lon: Option<f64>,
    #[serde(default)]
    pub lineup: String,
    /// Organiser's description (shortened).
    #[serde(default)]
    pub info: String,
    /// Entry fee / price range as text.
    #[serde(default)]
    pub fee: String,
    /// The source listed it before and dropped it since (or the organiser cancelled it): hidden from
    /// the lists, and the page says so, because people plan travel around it.
    #[serde(default)]
    pub cancelled: bool,
    /// A video the admin gave this event's page (a YouTube link or a direct video link), shown above
    /// the map. Comes from an admin override, never from a source.
    #[serde(default)]
    pub video: String,
    /// An MP3 the admin gave this event's page; it plays when the page opens. An admin
    /// override, never a source.
    #[serde(default)]
    pub track: String,
}

/// Bump when `Event` gains fields, so scanners refetch details instead of reusing old events.
pub const FEED_VERSION: u32 = 3;

/// A source that listed an event before and dropped it now has cancelled it: keep it, marked
/// cancelled, so the site never promises a night that no longer happens. Only a source whose scan
/// genuinely succeeded counts (`complete`): a source that was unreachable, or one of whose pages
/// failed, may simply not have answered about that night.
pub fn carry_cancelled(
    previous: &[Event],
    fresh: &mut Vec<Event>,
    today: &str,
    complete: &std::collections::HashSet<String>,
    listed: &std::collections::HashSet<String>,
) {
    // A source that lists it again clears the old flag (a night can come back after a failed read).
    for e in fresh.iter_mut() {
        if listed.contains(&e.id) {
            e.cancelled = false;
        }
    }
    for old in previous {
        // Organisers' own submissions reach the site through the backend, not this scan.
        if old.source.is_empty() || old.source == "community" || !complete.contains(old.source.as_str()) {
            continue;
        }
        let last = old.end.as_deref().unwrap_or(&old.start).get(..10).unwrap_or("");
        if last < today || fresh.iter().any(|e| e.id == old.id) {
            continue;
        }
        let mut gone = old.clone();
        gone.cancelled = true;
        fresh.push(gone);
    }
    fresh.sort_by(|a, b| a.start.cmp(&b.start));
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Feed {
    #[serde(default)]
    pub version: u32,
    pub scanned_at: String,
    pub events: Vec<Event>,
    /// "url|lastmod" of crawled pages that held no upcoming electronic event, so they aren't refetched.
    #[serde(default)]
    pub skipped: Vec<String>,
    /// Geocoded towns: "city, country" (lowercase) -> [lat, lon], or null when not found.
    #[serde(default)]
    pub places: std::collections::BTreeMap<String, Option<[f64; 2]>>,
}

impl Feed {
    /// Bigger flyers where a source's list only carried the small thumbnail (goabase).
    pub fn upgrade_images(&mut self) {
        for e in &mut self.events {
            if let Some(image) = &e.image {
                e.image = Some(poster(image));
            }
        }
    }
}

/// Goabase's lists link the small flyer thumbnail; the same file is served large, so ask for that.
/// Other sources already give their biggest copy, so their links stay as they are.
pub fn poster(url: &str) -> String {
    url.replace("/images/flyer/medium/", "/images/flyer/large/")
}

/// The biggest copy, for a full-page poster (`large` where that is all the source has).
pub fn poster_full(url: &str) -> String {
    poster(url).replace("/images/flyer/large/", "/images/flyer/full/")
}

/// Supabase project behind accounts and organiser submissions (the publishable key is public by design).
pub const SUPABASE_URL: &str = "https://iiauliygwkilczhawhjb.supabase.co";
pub const SUPABASE_KEY: &str = "sb_publishable_0B6bwy1JTxVERdCm4BeEPQ_v-ecW6QX";

/// Genre tags that mark a concert / non-electronic event.
const NOT_ELECTRONIC: &[&str] = &[
    "rock", "pop", "hip hop", "hip-hop", "rap", "indie", "metal", "jazz", "folk", "country", "punk", "reggae",
    "blues", "soul", "funk", "classical", "latin", "r&b", "americana", "singer-songwriter", "acoustic", "schlager",
];

/// Source genre tags lean electronic: at least as many techno/house/trance/psy tags as concert-genre tags.
pub fn mostly_electronic(tags: &[String]) -> bool {
    let electronic = tags.iter().filter(|t| !classify(t).is_empty()).count();
    let other = tags
        .iter()
        .filter(|t| {
            let t = t.to_lowercase();
            NOT_ELECTRONIC.iter().any(|n| has_word(&t, n))
        })
        .count();
    electronic > 0 && electronic >= other
}

impl Event {
    /// What to look up on a map: the address when known, else coordinates.
    pub fn map_query(&self) -> String {
        let text: Vec<&str> = [self.venue.as_str(), self.city.as_str(), self.country.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();
        match (self.lat, self.lon) {
            (Some(lat), Some(lon)) if self.city.is_empty() => format!("{lat},{lon}"),
            _ => text.join(", "),
        }
    }
}

/// Umbrella genres; filtering by one also matches its subgenres.
pub const FAMILIES: [&str; 4] = ["Techno", "House", "Trance", "Psytrance"];

/// (genre, family, keywords). Only events matching at least one entry are kept.
pub const GENRES: &[(&str, &str, &[&str])] = &[
    ("Techno", "Techno", &["techno"]),
    ("Hard Techno", "Techno", &["hard techno", "hardtechno", "hard-techno"]),
    ("Hardstyle", "Techno", &["hardstyle", "hard style", "hard-style"]),
    ("Hardcore", "Techno", &["hardcore", "hard core", "hard-core"]),
    ("Melodic Techno", "Techno", &["melodic techno"]),
    ("Minimal Techno", "Techno", &["minimal techno"]),
    ("Minimal", "Techno", &["minimal"]),
    ("Acid Techno", "Techno", &["acid techno"]),
    ("Industrial Techno", "Techno", &["industrial techno"]),
    ("Peak Time Techno", "Techno", &["peak time", "peaktime", "peak-time"]),
    ("Hypnotic Techno", "Techno", &["hypnotic techno"]),
    ("Dub Techno", "Techno", &["dub techno", "dubtechno"]),
    ("Ambient Techno", "Techno", &["ambient techno"]),
    ("Schranz", "Techno", &["schranz"]),
    ("Hardgroove", "Techno", &["hardgroove", "hard groove"]),
    ("House", "House", &["house music"]),
    ("Deep House", "House", &["deep house", "deephouse"]),
    ("Tech House", "House", &["tech house", "tech-house", "techhouse"]),
    ("Minimal House", "House", &["minimal house"]),
    ("Afro House", "House", &["afro house", "afrohouse", "afro-house"]),
    ("Progressive House", "House", &["progressive house", "prog house"]),
    ("Melodic House", "House", &["melodic house"]),
    ("Organic House", "House", &["organic house"]),
    ("Acid House", "House", &["acid house"]),
    ("Bass House", "House", &["bass house", "basshouse"]),
    ("Future House", "House", &["future house"]),
    ("Slap House", "House", &["slap house"]),
    ("Tropical House", "House", &["tropical house"]),
    ("Electro House", "House", &["electro house", "electrohouse"]),
    ("Disco House", "House", &["disco house", "discohouse"]),
    ("Funky House", "House", &["funky house"]),
    ("Soulful House", "House", &["soulful house"]),
    ("Latin House", "House", &["latin house"]),
    ("Tribal House", "House", &["tribal house"]),
    ("Jackin House", "House", &["jackin", "jackin house"]),
    ("Micro House", "House", &["micro house", "microhouse"]),
    ("Lo-Fi House", "House", &["lo-fi house", "lofi house"]),
    ("UK Garage", "House", &["uk garage", "ukg", "2-step"]),
    ("Amapiano", "House", &["amapiano"]),
    ("Trance", "Trance", &["trance"]),
    ("Uplifting Trance", "Trance", &["uplifting trance", "uplifting"]),
    ("Progressive Trance", "Trance", &["progressive trance"]),
    ("Hard Trance", "Trance", &["hard trance"]),
    ("Vocal Trance", "Trance", &["vocal trance"]),
    ("Emotional Trance", "Trance", &["emotional trance"]),
    ("Euro Trance", "Trance", &["euro trance", "eurotrance", "euro-trance"]),
    ("Tech Trance", "Trance", &["tech trance", "techtrance"]),
    ("Balearic Trance", "Trance", &["balearic trance", "balearic"]),
    ("Neo Trance", "Trance", &["neo trance", "neotrance"]),
    ("Trouse", "Trance", &["trouse"]),
    ("Psytrance", "Psytrance", &["psytrance", "psy-trance", "psy trance", "psychedelic trance", "psy"]),
    ("Goa Trance", "Psytrance", &["goa trance", "goa"]),
    ("Progressive Psy", "Psytrance", &["progressive psy", "prog psy", "psy prog", "psyprog", "progressive psytrance"]),
    ("Full On", "Psytrance", &["full on", "full-on", "fullon"]),
    ("Forest Psy", "Psytrance", &["forest"]),
    ("Dark Psy", "Psytrance", &["dark psy", "darkpsy", "dark psytrance", "darkpsytrance", "darkprog"]),
    ("Hi-Tech", "Psytrance", &["hi-tech", "hitech", "hi tech"]),
    ("PsyTech", "Psytrance", &["psytech", "psy-tech", "psy tech"]),
    ("Zenonesque", "Psytrance", &["zenonesque"]),
    ("Twilight Psy", "Psytrance", &["twilight psy", "twilight full on", "twilight full-on"]),
    ("Suomi Psy", "Psytrance", &["suomi"]),
    ("Psycore", "Psytrance", &["psycore"]),
    ("Psybient", "Psytrance", &["psybient"]),
    ("Psydub", "Psytrance", &["psydub"]),
];

/// Genres (plus their families) mentioned in `text`, in table order.
pub fn classify(text: &str) -> Vec<String> {
    let t = text.to_lowercase();
    // "Minimal Techno" and "Minimal House" already name the minimal side of an event precisely,
    // so the plain "Minimal" entry only answers for events that name neither of them.
    let named = |genre: &str| {
        GENRES
            .iter()
            .find(|(g, ..)| *g == genre)
            .is_some_and(|(_, _, keys)| keys.iter().any(|k| has_word(&t, k)))
    };
    let minimal_named = named("Minimal Techno") || named("Minimal House");
    let mut out = Vec::new();
    for (genre, family, keys) in GENRES {
        if *genre == "Minimal" && minimal_named {
            continue;
        }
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

/// "2026-12-03T20:00:00+01:00" -> "2026-12-03T20:00" (sources give venue-local wall time).
pub fn wall(iso: &str) -> Option<String> {
    iso.get(..16).filter(|w| w.as_bytes().get(10) == Some(&b'T')).map(String::from)
}

/// Trimmed, CRLF-free, at most `max` characters.
pub fn clip(text: &str, max: usize) -> String {
    let t = text.replace("\r\n", "\n").replace('\r', "\n");
    let t = t.trim();
    if t.chars().count() <= max {
        return t.to_string();
    }
    let mut cut: String = t.chars().take(max).collect();
    cut.push('…');
    cut
}

/// An approved organiser submission (a backend row) -> Event. Used by the scanner and by the
/// apps/website, which show approved submissions immediately instead of after the next scan.
pub fn community_event(r: &serde_json::Value) -> Option<Event> {
    let s = |k: &str| r[k].as_str().unwrap_or_default().trim().to_string();
    let mut genres = Vec::new();
    for g in r["genres"].as_array().into_iter().flatten().filter_map(|g| g.as_str()) {
        add_named(&mut genres, g); // only genres the app knows
    }
    if genres.is_empty() {
        return None;
    }
    let start = wall(&s("start_at"))?;
    let utc = s("start_utc");
    Some(Event {
        id: format!("community:{}", r["id"].as_i64().map_or_else(|| s("id"), |n| n.to_string())),
        title: clip(&s("title"), 200),
        kind: if s("kind") == "Festival" { Kind::Festival } else { Kind::Party },
        start_utc: if utc.len() >= 20 && utc.as_bytes().get(10) == Some(&b'T') { utc } else { format!("{start}:00Z") },
        end: wall(&s("end_at")),
        start,
        country: s("country"),
        country_code: String::new(),
        city: s("city"),
        genres,
        url: web_url(&s("url")).unwrap_or_default(),
        image: r["image"].as_str().and_then(web_url),
        source: "community".into(),
        modified: String::new(),
        venue: clip(&s("venue"), 200),
        lat: None,
        lon: None,
        lineup: clip(&s("lineup"), 900),
        info: clip(&s("info"), 1500),
        fee: clip(&s("fee"), 120),
        cancelled: false,
        video: String::new(),
        track: String::new(),
    })
}

/// An admin edit applied to an event: `data` holds the changed fields (same names as `Event`).
/// The id and source never change, and links are re-checked.
pub fn apply_edit(e: &Event, data: &serde_json::Value) -> Event {
    let Ok(serde_json::Value::Object(mut fields)) = serde_json::to_value(e) else { return e.clone() };
    if let Some(edits) = data.as_object() {
        for (k, v) in edits {
            if k != "id" && k != "source" && fields.contains_key(k) {
                fields.insert(k.clone(), v.clone());
            }
        }
    }
    let mut out: Event = serde_json::from_value(serde_json::Value::Object(fields)).unwrap_or_else(|_| e.clone());
    out.url = web_url(&out.url).unwrap_or_default();
    out.image = out.image.as_deref().and_then(web_url);
    out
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
        assert_eq!(classify("Emotional Trance night"), ["Trance", "Emotional Trance"]);
        assert_eq!(classify("Euro Trance all night"), ["Trance", "Euro Trance"]);
        assert_eq!(classify("HARDSTYLE marathon"), ["Hardstyle", "Techno"]);
        assert_eq!(classify("Hardcore sweatbox"), ["Hardcore", "Techno"]);
        assert_eq!(classify("PsyTech session"), ["PsyTech", "Psytrance"]);
        assert_eq!(classify("Minimal night"), ["Minimal", "Techno"]);
        // The plain "Minimal" tag stays off events that already name minimal techno or house.
        assert_eq!(classify("Minimal Techno night"), ["Techno", "Minimal Techno"]);
        assert_eq!(classify("Minimal House night"), ["Minimal House", "House"]);
    }

    #[test]
    fn ignores_partial_words_and_other_styles() {
        assert!(classify("Dr.Psylocibine presents Trap House").is_empty());
        assert!(classify("Drum & Bass, Dubstep").is_empty());
    }

    #[test]
    fn cancels_only_events_a_working_source_dropped() {
        let ev = |source: &str, id: &str, day: &str| Event {
            id: format!("{source}:{id}"),
            title: "Night".into(),
            kind: Kind::Party,
            start: format!("{day}T23:00"),
            end: None,
            start_utc: format!("{day}T21:00:00Z"),
            country: "Serbia".into(),
            country_code: "RS".into(),
            city: "Beograd".into(),
            genres: vec!["Techno".into()],
            url: String::new(),
            image: None,
            source: source.into(),
            modified: String::new(),
            venue: String::new(),
            lat: None,
            lon: None,
            lineup: String::new(),
            info: String::new(),
            fee: String::new(),
            cancelled: false,
            video: String::new(),
            track: String::new(),
        };
        let previous = vec![ev("urbanbug", "a", "2026-12-05"), ev("goabase", "b", "2026-12-05")];
        let mut ok = std::collections::HashSet::new();
        ok.insert("urbanbug".to_string());
        // urbanbug's scan fully succeeded and it no longer lists "a": that night is cancelled.
        let mut fresh = vec![ev("urbanbug", "c", "2026-12-06")];
        let listed = std::collections::HashSet::from(["urbanbug:c".to_string()]);
        carry_cancelled(&previous, &mut fresh, "2026-12-02", &ok, &listed);
        assert_eq!(fresh.len(), 2);
        assert!(fresh.iter().any(|e| e.id == "urbanbug:a" && e.cancelled));
        // goabase did not answer completely, so its missing night is left alone.
        assert!(fresh.iter().all(|e| e.id != "goabase:b"));
        // One failed page marks the source incomplete, and nothing is cancelled.
        let mut partial = vec![ev("urbanbug", "c", "2026-12-06")];
        carry_cancelled(
            &previous,
            &mut partial,
            "2026-12-02",
            &std::collections::HashSet::new(),
            &listed,
        );
        assert_eq!(partial.len(), 1);
        // Listed again: the old flag is cleared.
        let mut back = ev("urbanbug", "a", "2026-12-05");
        back.cancelled = true;
        let mut again = vec![back];
        let back_listed = std::collections::HashSet::from(["urbanbug:a".to_string()]);
        carry_cancelled(&previous, &mut again, "2026-12-02", &ok, &back_listed);
        assert_eq!(again.len(), 1);
        assert!(!again[0].cancelled);
        // A night that has already passed is not carried forward.
        let mut later = vec![ev("urbanbug", "c", "2026-12-06")];
        carry_cancelled(&previous, &mut later, "2026-12-10", &ok, &listed);
        assert_eq!(later.len(), 1);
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
    fn electronic_vs_concert_tags() {
        let tags = |t: &[&str]| t.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(mostly_electronic(&tags(&["Techno", "House", "Boutique/Intimate"])));
        assert!(mostly_electronic(&tags(&["Trance"])));
        assert!(!mostly_electronic(&tags(&["Rock", "Pop", "Indie", "Techno"])));
        assert!(!mostly_electronic(&tags(&["Hip Hop"])));
        assert!(!mostly_electronic(&[]));
    }

    #[test]
    fn admin_edit_changes_fields_but_not_identity() {
        let row = serde_json::json!({"id": 3, "title": "Night", "kind": "Party", "start_at": "2027-01-02T23:00",
            "start_utc": "2027-01-02T22:00:00.000Z", "city": "Beograd", "country": "Serbia", "genres": ["Techno"]});
        let e = community_event(&row).unwrap();
        let edited = apply_edit(&e, &serde_json::json!({
            "title": "Night (moved)", "start": "2027-01-03T23:00", "id": "hijack", "source": "x",
            "url": "javascript:alert(1)", "nonsense": 1
        }));
        assert_eq!((edited.title.as_str(), edited.start.as_str()), ("Night (moved)", "2027-01-03T23:00"));
        assert_eq!((edited.id.as_str(), edited.source.as_str(), edited.url.as_str()), ("community:3", "community", ""));
        assert_eq!(apply_edit(&e, &serde_json::json!({ "start": 5 })), e); // a broken edit leaves the event alone
        let track = serde_json::json!({ "track": "https://x.org/a.mp3" });
        assert_eq!(apply_edit(&e, &track).track, "https://x.org/a.mp3"); // the admin's MP3 reaches the page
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
