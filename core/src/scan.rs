//! Internet scanner. Sources:
//! - Goabase public API (no key): Goa / psytrance parties and festivals worldwide.
//! - Ticketmaster Discovery API (free key, TICKETMASTER_API_KEY): techno / house / trance events in ~30 countries.
//! - Skiddle API (free key, SKIDDLE_API_KEY): UK & European club nights and festivals.
//! - festivalabroad.com (schema.org data on public pages): techno / house / melodic festivals worldwide.
//! - urbanbug.net (schema.org data on public pages): parties and festivals in Serbia and the region.
//! - onlyclubbing.com (electronic-only portal; event list via its public WordPress API, details from pages).
//! - G-RaveON community: organiser submissions approved in the Supabase backend.
//! Towns without coordinates are geocoded once via OpenStreetMap Nominatim and cached in the feed.
use crate::{
    add_named, classify, clip, mostly_electronic, wall, web_url, Event, Feed, Kind, FEED_VERSION, SUPABASE_KEY, SUPABASE_URL,
};
use std::collections::BTreeMap;
use chrono::{DateTime, NaiveDateTime, TimeZone, Utc};
use futures::{stream, StreamExt};
use reqwest::Client;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
use unicode_normalization::UnicodeNormalization;

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// API keys for the optional sources; a missing key skips that source.
#[derive(Default, Clone, Copy)]
pub struct Keys<'a> {
    pub ticketmaster: Option<&'a str>,
    pub skiddle: Option<&'a str>,
}

/// Scans every source. A source that fails keeps its events from `prev`, so a network blip never wipes data.
pub async fn scan(prev: &Feed, keys: Keys<'_>) -> Feed {
    let http = Client::builder()
        .user_agent(concat!("G-RaveON/", env!("CARGO_PKG_VERSION"), " (+https://github.com/DakaGoa/G-RaveON)"))
        .timeout(Duration::from_secs(30))
        .build()
        .expect("http client");
    let keep = |src: &str| prev.events.iter().filter(|e| e.source == src).cloned().collect::<Vec<_>>();
    // Events from an older feed format lack the newer fields, so don't reuse them.
    let reusable: &[Event] = if prev.version == FEED_VERSION { &prev.events } else { &[] };

    // Sources whose scan genuinely finished (no failed request): only those may cancel a night.
    let mut complete: HashSet<String> = HashSet::new();
    // Ids a source listed this time, which clears an older cancellation.
    let mut listed: HashSet<String> = HashSet::new();
    let mut events = match goabase(&http, reusable).await {
        Ok(v) => {
            complete.insert("goabase".into());
            listed.extend(v.iter().map(|e| e.id.clone()));
            v
        }
        Err(e) => {
            eprintln!("goabase scan failed: {e}");
            keep("goabase")
        }
    };
    match community(&http).await {
        Ok(v) => events.extend(v),
        Err(e) => {
            eprintln!("community scan failed: {e}");
            events.extend(keep("community"));
        }
    }
    let optional = [
        ("ticketmaster", keys.ticketmaster),
        ("skiddle", keys.skiddle),
    ];
    for (source, key) in optional {
        let Some(key) = key.filter(|k| !k.is_empty()) else { continue };
        let got = match source {
            "ticketmaster" => ticketmaster(&http, key).await,
            _ => skiddle(&http, key).await,
        };
        match got {
            Ok(v) => {
                complete.insert(source.to_string());
                listed.extend(v.iter().map(|e| e.id.clone()));
                events.extend(v);
            }
            Err(e) => {
                eprintln!("{source} scan failed: {e}");
                events.extend(keep(source));
            }
        }
    }

    let today = Utc::now().format("%Y-%m-%d").to_string();
    // Sites without an API: read the schema.org event data on their public pages.
    let skipped_before: HashSet<&str> =
        if prev.version == FEED_VERSION { prev.skipped.iter().map(String::as_str).collect() } else { HashSet::new() };
    let mut skipped = Vec::new();
    for (source, base) in [("festivalabroad", FESTIVALABROAD), ("urbanbug", URBANBUG), ("onlyclubbing", ONLYCLUBBING)] {
        let pages = match source {
            "festivalabroad" => festivalabroad_pages(&http).await,
            "urbanbug" => urbanbug_pages(&http).await,
            _ => onlyclubbing_pages(&http).await,
        };
        match pages {
            Ok(pages) => {
                let (found, skip, done) = crawl(&http, source, pages, reusable, &skipped_before, &today).await;
                listed.extend(found.iter().map(|e| e.id.clone()));
                events.extend(found);
                skipped.extend(skip);
                if done {
                    complete.insert(source.to_string());
                }
            }
            Err(e) => {
                eprintln!("{source} scan failed: {e}");
                events.extend(keep(source));
                skipped.extend(prev.skipped.iter().filter(|k| k.starts_with(base)).cloned());
            }
        }
    }

    events.retain(|e| upcoming(e, &today));
    let mut seen = HashSet::new();
    events.retain(|e| seen.insert(e.id.clone()));
    let mut events = merge_duplicates(events);
    // A night a source fully re-read and dropped since the last scan is cancelled, not silently gone.
    if prev.version == FEED_VERSION {
        crate::carry_cancelled(&prev.events, &mut events, &today, &complete, &listed);
    }
    // A source can stop listing a night that is still on: urbanbug moves live acts off its parties
    // list, and a listing only covers the pages that were read. Before hiding a night, read its own
    // page; only a page that is gone, no longer carries an event, or marks it cancelled means the
    // source really dropped it.
    let flagged: Vec<(String, String)> = events
        .iter()
        .filter(|e| e.cancelled && !e.url.is_empty())
        .map(|e| (e.id.clone(), e.url.clone()))
        .collect();
    if !flagged.is_empty() {
        let client = &http;
        let still_on =
            still_scheduled(flagged, |url| async move { page_dropped(client, &url).await }).await;
        for e in events.iter_mut().filter(|e| e.cancelled) {
            if still_on.contains(&e.id) {
                e.cancelled = false;
            }
        }
    }
    let mut places = prev.places.clone();
    geocode(&http, &mut events, &mut places).await;
    events.sort_by(|a, b| a.start.cmp(&b.start));
    Feed { version: FEED_VERSION, scanned_at: Utc::now().to_rfc3339(), events, skipped, places }
}

/// Towns without coordinates get them from OpenStreetMap Nominatim: at most one request per second (its
/// usage policy), at most 150 new towns per scan, each town cached in the feed so it is looked up once.
async fn geocode(http: &Client, events: &mut [Event], places: &mut BTreeMap<String, Option<[f64; 2]>>) {
    let mut lookups = 0;
    for e in events.iter_mut().filter(|e| e.lat.is_none() && !e.city.is_empty()) {
        let key = format!("{}, {}", e.city, e.country).to_lowercase();
        if !places.contains_key(&key) {
            if lookups >= 150 {
                continue; // the rest next scan
            }
            lookups += 1;
            tokio::time::sleep(Duration::from_millis(1100)).await;
            match nominatim(http, &e.city, &e.country).await {
                Ok(found) => {
                    places.insert(key.clone(), found);
                }
                Err(err) => {
                    eprintln!("geocoding {key} failed: {err}"); // not cached: retried next scan
                    continue;
                }
            }
        }
        if let Some(Some([lat, lon])) = places.get(&key) {
            e.lat = Some(*lat);
            e.lon = Some(*lon);
        }
    }
}

async fn nominatim(http: &Client, city: &str, country: &str) -> Res<Option<[f64; 2]>> {
    let v: Value = http
        .get("https://nominatim.openstreetmap.org/search")
        .query(&[("city", city), ("country", country), ("format", "jsonv2"), ("limit", "1")])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let coord = |k: &str| v[0][k].as_str().and_then(|t| t.parse::<f64>().ok());
    Ok(coord("lat").zip(coord("lon")).map(|(lat, lon)| [lat, lon]))
}

/// Organiser submissions approved in the backend (only public columns are readable).
async fn community(http: &Client) -> Res<Vec<Event>> {
    let v: Value = http
        .get(format!("{SUPABASE_URL}/rest/v1/submissions"))
        .query(&[
            ("select", "id,title,kind,start_at,end_at,start_utc,venue,city,country,genres,url,image,lineup,info,fee"),
            ("status", "eq.approved"),
        ])
        .header("apikey", SUPABASE_KEY)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(v.as_array().ok_or("community: not a list")?.iter().filter_map(crate::community_event).collect())
}

/// Several sources list the same night (e.g. urbanbug, onlyclubbing and goabase). Keep the richest
/// listing and fill its gaps from the others.
fn merge_duplicates(mut events: Vec<Event>) -> Vec<Event> {
    // Organisers' own submissions first, then local sources: they carry exact times, venue and price.
    const PRIORITY: [&str; 7] =
        ["community", "urbanbug", "onlyclubbing", "goabase", "festivalabroad", "skiddle", "ticketmaster"];
    let rank = |e: &Event| PRIORITY.iter().position(|s| *s == e.source).unwrap_or(PRIORITY.len());
    events.sort_by_key(|e| rank(e));
    let mut kept: Vec<(Event, HashSet<String>)> = Vec::new();
    for e in events {
        let words = title_words(&e.title);
        match kept.iter_mut().find(|(k, kw)| same_event(k, kw, &e, &words)) {
            Some((k, _)) => fill_gaps(k, e),
            None => kept.push((e, words)),
        }
    }
    kept.into_iter().map(|(e, _)| e).collect()
}

fn same_event(a: &Event, a_words: &HashSet<String>, b: &Event, b_words: &HashSet<String>) -> bool {
    let city = |c: &str| match c.trim().to_lowercase().as_str() {
        "belgrade" => "beograd".to_string(),
        other => other.to_string(),
    };
    let common = a_words.intersection(b_words).count();
    a.source != b.source
        && a.start.get(..10) == b.start.get(..10)
        && a.country.eq_ignore_ascii_case(&b.country)
        && (a.city.is_empty() || b.city.is_empty() || city(&a.city) == city(&b.city))
        && common > 0
        && common * 2 >= a_words.len().min(b_words.len())
}

/// Distinctive title words: no numbers, short words or words every party name has.
fn title_words(title: &str) -> HashSet<String> {
    const COMMON: &[&str] = &[
        "the", "and", "with", "pres", "presents", "feat", "party", "night", "festival", "fest", "vol", "edition",
        "nye", "new", "year", "years", "open", "air", "tour", "live", "special", "allnighter", "all", "rave",
    ];
    title
        .nfkc()
        .collect::<String>()
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3 && !w.chars().all(|c| c.is_ascii_digit()) && !COMMON.contains(w))
        .map(String::from)
        .collect()
}

fn fill_gaps(keep: &mut Event, other: Event) {
    for g in other.genres {
        if !keep.genres.contains(&g) {
            keep.genres.push(g);
        }
    }
    let take = |mine: &mut String, theirs: String| {
        if mine.is_empty() {
            *mine = theirs;
        }
    };
    take(&mut keep.venue, other.venue);
    take(&mut keep.info, other.info);
    take(&mut keep.lineup, other.lineup);
    take(&mut keep.fee, other.fee);
    keep.image = keep.image.take().or(other.image);
    keep.lat = keep.lat.or(other.lat);
    keep.lon = keep.lon.or(other.lon);
}

fn upcoming(e: &Event, today: &str) -> bool {
    e.end.as_deref().unwrap_or(&e.start).get(..10).unwrap_or("") >= today
}

const FESTIVALABROAD: &str = "https://www.festivalabroad.com";
const URBANBUG: &str = "https://urbanbug.net";
const ONLYCLUBBING: &str = "https://onlyclubbing.com";

/// One public event page to read.
#[derive(Default)]
struct Page {
    url: String,
    /// Sitemap last-modified date ("" when the site gives none).
    lastmod: String,
    festival: bool,
    /// The whole site covers electronic music only, so events need no genre tags of their own.
    electronic_site: bool,
}

/// onlyclubbing's newest event posts (upcoming events are the recently published ones).
async fn onlyclubbing_pages(http: &Client) -> Res<Vec<Page>> {
    let list: Value = http
        .get(format!("{ONLYCLUBBING}/wp-json/wp/v2/mec-events"))
        .query(&[("per_page", "100"), ("_fields", "link,modified")])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(list
        .as_array()
        .ok_or("onlyclubbing: no event list")?
        .iter()
        .filter_map(|e| {
            let url = web_url(e["link"].as_str()?)?;
            url.starts_with(ONLYCLUBBING).then(|| Page { url, lastmod: s(&e["modified"]), electronic_site: true, ..Default::default() })
        })
        .collect())
}

/// festivalabroad's electronic genre lists (concert-genre lists are never read).
async fn festivalabroad_pages(http: &Client) -> Res<Vec<Page>> {
    let lastmods = sitemap(&fetch_text(http, &format!("{FESTIVALABROAD}/sitemap-festivals.xml")).await?);
    let mut seen = HashSet::new();
    let mut pages = Vec::new();
    for genre in ["techno", "tech-house", "house-disco", "melodic-progressive"] {
        let html = fetch_text(http, &format!("{FESTIVALABROAD}/{genre}-festivals")).await?;
        for path in links(&html, "/festivals/") {
            let url = format!("{FESTIVALABROAD}{path}");
            if seen.insert(url.clone()) {
                let lastmod = lastmods.get(&url).cloned().unwrap_or_default();
                pages.push(Page { url, lastmod, festival: true, ..Default::default() });
            }
        }
    }
    Ok(pages)
}

/// urbanbug's party and festival listings; its concerts listing ("koncerti-i-svirke") is skipped.
async fn urbanbug_pages(http: &Client) -> Res<Vec<Page>> {
    let mut seen = HashSet::new();
    let mut pages = Vec::new();
    for (listing, festival) in [("/zurke", false), ("/muzicki-festivali", true)] {
        let html = fetch_text(http, &format!("{URBANBUG}{listing}")).await?;
        for path in links(&html, "/desavanje/") {
            let url = format!("{URBANBUG}{path}");
            if seen.insert(url.clone()) {
                pages.push(Page { url, festival, ..Default::default() });
            }
        }
    }
    Ok(pages)
}

/// Reads each page's event, reusing unchanged ones from `prev` and skipping pages known to hold nothing.
/// Returns the events, the "url|lastmod" keys of pages without an upcoming electronic event, and
/// whether every page could actually be read (a failed page means the source may not have answered).
async fn crawl(
    http: &Client,
    source: &str,
    pages: Vec<Page>,
    prev: &[Event],
    skipped: &HashSet<&str>,
    today: &str,
) -> (Vec<Event>, Vec<String>, bool) {
    let known: HashMap<&str, &Event> = prev.iter().filter(|e| e.source == source).map(|e| (e.url.as_str(), e)).collect();
    let known = &known;
    let results = stream::iter(pages)
        .map(|page| async move {
            let key = format!("{}|{}", page.url, page.lastmod);
            if let Some(e) = known.get(page.url.as_str()).filter(|e| e.modified == page.lastmod) {
                return Ok((*e).clone());
            }
            if skipped.contains(key.as_str()) {
                return Err(Some(key));
            }
            let Ok(html) = fetch_text(http, &page.url).await else {
                return Err(None); // network trouble: try again next scan
            };
            json_ld(&html)
                .iter()
                .filter(|d| is_event(d))
                .find_map(|d| ld_event(d, source, &page))
                .map(|e| if page.electronic_site { with_page_times(e, &html, &page) } else { e })
                .filter(|e| upcoming(e, today))
                .ok_or(Some(key))
        })
        .buffer_unordered(3)
        .collect::<Vec<_>>()
        .await;
    let mut events = Vec::new();
    let mut skip = Vec::new();
    let mut complete = true;
    for r in results {
        match r {
            Ok(e) => events.push(e),
            Err(Some(k)) => skip.push(k),
            // Network trouble: the page may still list its event, so this source isn't authoritative.
            Err(None) => complete = false,
        }
    }
    (events, skip, complete)
}

/// A schema.org MusicEvent / Festival object -> Event, if its genres are electronic (not a concert).
fn ld_event(d: &Value, source: &str, page: &Page) -> Option<Event> {
    let title = decode_entities(&s(&d["name"]));
    let keywords = s(&d["keywords"]);
    let tags: Vec<String> = texts(&d["genre"])
        .into_iter()
        .chain(keywords.split(',').map(|t| t.trim().to_string()))
        .filter(|t| !t.is_empty())
        .collect();
    // Concert-leaning tags rule an event out; an electronic-only site may give no tags at all.
    if (!tags.is_empty() || !page.electronic_site) && !mostly_electronic(&tags) {
        return None;
    }
    let info = decode_entities(&s(&d["description"]));
    let mut genres = classify(&tags.join(", "));
    for g in classify(&format!("{title} {info}").nfkc().collect::<String>()) {
        if !genres.contains(&g) {
            genres.push(g);
        }
    }
    if genres.is_empty() {
        return None; // electronic, but not techno / house / trance / psy
    }
    let (start_raw, end_raw) = (s(&d["startDate"]), s(&d["endDate"]));
    let start = wall(&start_raw).or_else(|| start_raw.get(..10).map(|day| format!("{day}T00:00")))?;
    // A date-only end on the next day is the morning after a night out; otherwise that day's close.
    let end = wall(&end_raw).or_else(|| {
        let day = end_raw.get(..10)?;
        let date = |t: &str| chrono::NaiveDate::parse_from_str(t.get(..10)?, "%Y-%m-%d").ok();
        let next_morning = date(day).zip(date(&start)).is_some_and(|(e, s)| e - s == chrono::Duration::days(1));
        Some(format!("{day}T{}", if next_morning { "06:00" } else { "23:59" }))
    });
    let place = first(&d["location"]);
    let (street, city, named_country, code) = match &place["address"] {
        Value::String(a) => {
            let (street, city, country) = split_address(a);
            (street, city, country, String::new())
        }
        a => {
            let locality = s(&a["addressLocality"]);
            let (city, country) = match locality.rsplit_once(", ") {
                Some((c, k)) => (c.to_string(), k.to_string()),
                None => (locality.clone(), String::new()),
            };
            (s(&a["streetAddress"]), city, country, s(&a["addressCountry"]).to_uppercase())
        }
    };
    let country = match (named_country.is_empty(), code.is_empty()) {
        (false, _) => named_country,
        (true, false) => country_name(&code).to_string(),
        (true, true) if page.electronic_site => region_country(&city).to_string(),
        _ => String::new(),
    };
    let offer = first(&d["offers"]);
    let fee = match num(&offer["price"]) {
        _ if d["isAccessibleForFree"] == Value::Bool(true) => "Free".to_string(),
        Some(p) if p > 0.0 => format!("{p} {}", s(&offer["priceCurrency"])).trim().to_string(),
        Some(_) => String::new(), // 0 often just means "not given"
        None => clip(&s(&offer["price"]), 120), // e.g. "Regular: 2000.00 RSD"
    };
    let image = match first(&d["image"]) {
        Value::Object(o) => o.get("url").and_then(Value::as_str).and_then(web_url),
        v => v.as_str().and_then(web_url),
    };
    let lineup = [&d["performer"], &d["performers"]]
        .into_iter()
        .flat_map(|p| match p {
            Value::Array(a) => a.iter().map(|x| x["name"].as_str().map_or_else(|| s(x), String::from)).collect(),
            Value::Object(_) => vec![s(&p["name"])],
            v => vec![s(v)],
        })
        .filter(|n| !n.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    let slug = page.url.trim_end_matches('/').rsplit('/').next()?;
    Some(Event {
        id: format!("{source}:{slug}"),
        kind: kind_of(&title, page.festival, &start, end.as_deref()),
        start_utc: DateTime::parse_from_rfc3339(&start_raw)
            .map(|t| t.with_timezone(&Utc).to_rfc3339())
            .unwrap_or_else(|_| format!("{start}:00Z")),
        title,
        start,
        end,
        country,
        country_code: if code.len() == 2 { code } else { String::new() },
        city,
        genres,
        url: page.url.clone(),
        image,
        source: source.into(),
        cancelled: false,
        video: String::new(),
        track: String::new(),
        modified: page.lastmod.clone(),
        venue: decode_entities(&join_nonempty(&[s(&place["name"]), street])),
        lat: num(&place["geo"]["latitude"]),
        lon: num(&place["geo"]["longitude"]),
        lineup: clip(&lineup, 900),
        info: clip(&info, 1500),
        fee,
    })
}

/// onlyclubbing's data has dates only; the page shows the hours ("23:00 - 06:00"). Times are Belgrade time.
fn with_page_times(mut e: Event, html: &str, page: &Page) -> Event {
    let Some((from, to)) = e.start.ends_with("T00:00").then(|| time_range(html)).flatten() else { return e };
    let day = e.start[..10].to_string();
    let mut end_day = e.end.as_deref().and_then(|t| t.get(..10)).unwrap_or(&day).to_string();
    if end_day == day && to <= from {
        // Ends after midnight.
        end_day = chrono::NaiveDate::parse_from_str(&day, "%Y-%m-%d")
            .map(|d| (d + chrono::Duration::days(1)).to_string())
            .unwrap_or(end_day);
    }
    e.start = format!("{day}T{from}");
    e.end = Some(format!("{end_day}T{to}"));
    e.start_utc = to_utc(&e.start, "Europe/Belgrade").unwrap_or(e.start_utc);
    e.kind = kind_of(&e.title, page.festival, &e.start, e.end.as_deref());
    e
}

/// First "H:MM - H:MM" (hyphen or en dash) in the text.
fn time_range(text: &str) -> Option<(String, String)> {
    let b = text.as_bytes();
    let clock = |i: usize| -> Option<(String, usize)> {
        let digits = b[i..].iter().take(2).take_while(|c| c.is_ascii_digit()).count();
        let j = i + digits;
        if digits == 0 || b.get(j) != Some(&b':') || !b.get(j + 1)?.is_ascii_digit() || !b.get(j + 2)?.is_ascii_digit() {
            return None;
        }
        let (h, m): (u32, u32) = (text[i..j].parse().ok()?, text[j + 1..j + 3].parse().ok()?);
        (h < 24 && m < 60).then(|| (format!("{h:02}:{m:02}"), j + 3))
    };
    let skip_spaces = |mut j: usize| {
        while b.get(j) == Some(&b' ') {
            j += 1;
        }
        j
    };
    for i in 0..b.len() {
        if !b[i].is_ascii_digit() || (i > 0 && b[i - 1].is_ascii_digit()) {
            continue;
        }
        let Some((from, j)) = clock(i) else { continue };
        let j = skip_spaces(j);
        let j = if b.get(j) == Some(&b'-') {
            j + 1
        } else if text[j..].starts_with('–') {
            j + '–'.len_utf8()
        } else {
            continue;
        };
        if let Some((to, _)) = clock(skip_spaces(j)) {
            return Some((from, to));
        }
    }
    None
}

/// Cities a regional (ex-Yu) portal mentions, by country.
const REGION_CITIES: &[(&str, &[&str])] = &[
    ("Serbia", &[
        "beograd", "belgrade", "novi sad", "niš", "nis", "kragujevac", "subotica", "zrenjanin", "pančevo",
        "čačak", "kraljevo", "kruševac", "novi pazar", "vršac", "sombor", "šabac", "valjevo", "smederevo",
        "leskovac", "užice", "zlatibor", "kopaonik", "palić", "sremski karlovci",
    ]),
    ("Croatia", &["zagreb", "split", "zadar", "pula", "rijeka", "osijek", "novalja", "dubrovnik"]),
    ("Bosnia and Herzegovina", &["sarajevo", "banja luka", "banjaluka", "mostar", "tuzla"]),
    ("Slovenia", &["ljubljana", "maribor"]),
    ("North Macedonia", &["skopje", "skoplje", "ohrid"]),
    ("Montenegro", &["podgorica", "budva", "kotor", "tivat", "herceg novi"]),
];

/// Country of a known regional city; Serbia (the portal's home) otherwise.
fn region_country(city: &str) -> &'static str {
    let c = city.trim().to_lowercase();
    REGION_CITIES.iter().find(|(_, names)| names.contains(&c.as_str())).map_or("Serbia", |(country, _)| country)
}

/// "Street 68, Zagreb, Croatia" -> (street, city, country). City and country are only taken when recognised,
/// since some addresses are just directions ("Čumićevo sokače, ulaz iz Nušićeve").
fn split_address(address: &str) -> (String, String, String) {
    let clean = address.replace('\u{a0}', " ");
    let mut parts: Vec<&str> = clean.split(',').map(str::trim).filter(|p| !p.is_empty()).collect();
    let mut country = String::new();
    if parts.len() > 1 {
        let last = parts[parts.len() - 1];
        let by_name = REGION_CITIES.iter().map(|(c, _)| *c).find(|c| c.eq_ignore_ascii_case(last)).map(String::from);
        let by_code = || {
            let code = last.to_uppercase();
            let name = country_name(&code);
            (name != code).then(|| name.to_string())
        };
        if let Some(name) = by_name.or_else(by_code) {
            country = name;
            parts.pop();
        }
    }
    let is_city = |p: &str| REGION_CITIES.iter().any(|(_, names)| names.contains(&p.to_lowercase().as_str()));
    let city = parts.iter().rposition(|p| is_city(p)).map(|i| parts.remove(i).to_string()).unwrap_or_default();
    (parts.join(", "), city, country)
}

/// Undo HTML entities (and the "%26" some pages put in place of "&") in page text.
fn decode_entities(text: &str) -> String {
    let t = text.replace("%26", "&");
    let mut out = String::with_capacity(t.len());
    let mut rest = t.as_str();
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let entity = rest.find(';').filter(|&e| e <= 10).and_then(|e| {
            let name = &rest[1..e];
            let c = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                _ => match name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok().and_then(char::from_u32),
                    None => name.strip_prefix('#').and_then(|d| d.parse().ok()).and_then(char::from_u32),
                },
            };
            c.map(|c| (c, e))
        });
        match entity {
            Some((c, e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

async fn fetch_text(http: &Client, url: &str) -> Res<String> {
    Ok(http.get(url).send().await?.error_for_status()?.text().await?)
}

/// Whether an event's own page confirms the night is off. A page that answers with a normal event
/// is proof it was only missing from a listing, so the night must not be cancelled.
/// An unreachable page proves nothing either way.
async fn page_dropped(http: &Client, url: &str) -> bool {
    let Ok(resp) = http.get(url).send().await else { return false };
    if matches!(resp.status().as_u16(), 404 | 410) {
        return true;
    }
    if !resp.status().is_success() {
        return false; // blocked or a server error: no proof of a drop
    }
    let Ok(html) = resp.text().await else { return false };
    page_lacks_event(&html)
}

/// The nights still on: every night flagged as cancelled whose own page, read by `page_dropped`, did
/// not drop it. An inverted read here would hide a live night and keep a dead one up.
async fn still_scheduled<F, Fut>(flagged: Vec<(String, String)>, page_dropped: F) -> HashSet<String>
where
    F: Fn(String) -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    stream::iter(flagged)
        .map(|(id, url)| {
            let page = page_dropped(url);
            async move { (!page.await).then_some(id) }
        })
        .buffer_unordered(3)
        .collect::<Vec<_>>()
        .await
        .into_iter()
        .flatten()
        .collect()
}

/// The page no longer offers a scheduled event: none at all, or every event on it marked cancelled
/// or postponed.
fn page_lacks_event(html: &str) -> bool {
    let events: Vec<Value> = json_ld(html).into_iter().filter(|d| is_event(d)).collect();
    if events.is_empty() {
        return true;
    }
    events.iter().all(|d| {
        d["eventStatus"]
            .as_str()
            .is_some_and(|s| s.contains("Cancelled") || s.contains("Postponed"))
    })
}

/// Every JSON-LD object on a page (`@graph` lists flattened). Only a `<script>` carries the JSON:
/// a `<link rel="alternate" type="application/ld+json">` only points at it, and reading that link as
/// if it were the script swallowed the event that followed, hiding live nights (goabase does this).
fn json_ld(html: &str) -> Vec<Value> {
    const MARKER: &str = "application/ld+json";
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(i) = rest.find(MARKER) {
        if !rest[..i].rfind('<').is_some_and(|s| rest[s..i].starts_with("<script")) {
            rest = &rest[i + MARKER.len()..];
            continue;
        }
        rest = &rest[i..];
        let Some(open) = rest.find('>') else { break };
        let Some(len) = rest[open..].find("</script>") else { break };
        if let Ok(v) = serde_json::from_str::<Value>(&rest[open + 1..open + len]) {
            match v.get("@graph").and_then(Value::as_array) {
                Some(graph) => out.extend(graph.iter().cloned()),
                None => out.push(v),
            }
        }
        rest = &rest[open + len..];
    }
    out
}

fn is_event(d: &Value) -> bool {
    texts(&d["@type"]).iter().any(|t| matches!(t.as_str(), "MusicEvent" | "Festival" | "DanceEvent" | "Event"))
}

/// Paths of links starting with `prefix` (query and fragment removed), in page order.
fn links(html: &str, prefix: &str) -> Vec<String> {
    let needle = format!("href=\"{prefix}");
    let mut out = Vec::new();
    for part in html.split(needle.as_str()).skip(1) {
        let rest = part.split(['"', '?', '#']).next().unwrap_or("");
        if !rest.is_empty() && !rest.contains('/') {
            let path = format!("{prefix}{rest}");
            if !out.contains(&path) {
                out.push(path);
            }
        }
    }
    out
}

/// Sitemap `<url>` entries -> loc => lastmod.
fn sitemap(xml: &str) -> HashMap<String, String> {
    let between = |s: &str, a: &str, b: &str| -> Option<String> {
        let i = s.find(a)? + a.len();
        let j = s[i..].find(b)?;
        Some(s[i..i + j].trim().to_string())
    };
    xml.split("<url>")
        .skip(1)
        .filter_map(|u| Some((between(u, "<loc>", "</loc>")?, between(u, "<lastmod>", "</lastmod>").unwrap_or_default())))
        .collect()
}

/// A value that may be one item or a list of items.
fn first(v: &Value) -> &Value {
    v.as_array().and_then(|a| a.first()).unwrap_or(v)
}

fn texts(v: &Value) -> Vec<String> {
    match v {
        Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
        Value::String(t) => vec![t.clone()],
        _ => Vec::new(),
    }
}

async fn goabase(http: &Client, prev: &[Event]) -> Res<Vec<Event>> {
    // The list endpoint caps each answer at 300, so ask per event type to get them all.
    let mut parties = Vec::new();
    for t in ["festival", "openair", "indoor", "club", "indoor_outdoor"] {
        let list: Value = http
            .get(format!("https://www.goabase.net/api/party/json/?limit=500&eventtype={t}"))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        parties.extend(list["partylist"].as_array().ok_or("goabase: no partylist")?.iter().cloned());
    }
    let known: HashMap<&str, &Event> = prev.iter().map(|e| (e.id.as_str(), e)).collect();
    let known = &known;

    let events = stream::iter(parties)
        .map(|p| async move {
            let id = format!("goabase:{}", p["id"]);
            let modified = s(&p["dateModified"]);
            if let Some(e) = known.get(id.as_str()).filter(|e| !modified.is_empty() && e.modified == modified) {
                return Some((*e).clone());
            }
            // Venue, price, line-up and description (where styles are written) only come with the
            // detail call; its JSON-LD form is the one that carries the venue name and address.
            let detail = async {
                let url = format!("https://www.goabase.net/api/party/jsonld/{}", p["id"]);
                http.get(url).send().await?.error_for_status()?.json::<Value>().await
            }
            .await;
            let d = detail.as_ref().unwrap_or(&Value::Null);
            let (title, info, lineup) = (s(&p["nameParty"]), s(&d["description"]), s(&d["performers"]));
            let place = &d["location"];
            let venue = join_nonempty(&[s(&place["name"]), s(&place["address"]["streetAddress"])]);
            let fee = match num(&d["offers"]["price"]) {
                Some(p) if p > 0.0 => format!("{p} {}", s(&d["offers"]["priceCurrency"])).trim().to_string(),
                _ => String::new(),
            };
            let mut genres = classify(&format!("{title} {info} {lineup}").nfkc().collect::<String>());
            if genres.is_empty() {
                genres.push("Psytrance".into()); // Goabase is a Goa / psytrance calendar.
            }
            let start = wall(&s(&p["dateStart"]))?;
            let end = wall(&s(&p["dateEnd"]));
            Some(Event {
                kind: kind_of(&title, s(&p["nameType"]) == "Festival", &start, end.as_deref()),
                start_utc: to_utc(&start, &s(&p["timezone"])).unwrap_or_else(|| s(&p["dateStart"])),
                id,
                title,
                start,
                end,
                country: s(&p["nameCountry"]),
                country_code: s(&p["isoCountry"]),
                city: s(&p["nameTown"]),
                genres,
                url: web_url(&s(&p["urlPartyHtml"])).unwrap_or_default(),
                // The list links the small thumbnail; the same flyer is also served large.
                image: p["urlImageMedium"].as_str().and_then(web_url).map(|u| crate::poster(&u)),
                source: "goabase".into(),
                cancelled: false,
                video: String::new(),
                track: String::new(),
                // Empty on a failed detail call, so the next scan retries it.
                modified: if detail.is_ok() { modified } else { String::new() },
                venue: clip(&venue, 200),
                // Goabase coordinates are coarsely rounded (St. Gallen lands in Austria), so maps use the address.
                lat: None,
                lon: None,
                lineup: clip(&lineup, 900),
                info: clip(&info, 1500),
                fee,
            })
        })
        .buffer_unordered(4)
        .collect::<Vec<_>>()
        .await;
    Ok(events.into_iter().flatten().collect())
}

async fn ticketmaster(http: &Client, key: &str) -> Res<Vec<Event>> {
    let mut out = Vec::new();
    // Discovery API stops deep paging at 1000 results (5 x 200).
    for page in 0..5u64 {
        let v: Value = http
            .get("https://app.ticketmaster.com/discovery/v2/events.json")
            .query(&[
                ("apikey", key),
                ("classificationName", "electronic"),
                ("size", "200"),
                ("sort", "date,asc"),
                ("page", &page.to_string()),
            ])
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let Some(list) = v["_embedded"]["events"].as_array() else { break };
        out.extend(list.iter().filter_map(tm_event));
        if page + 1 >= v["page"]["totalPages"].as_u64().unwrap_or(0) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await; // API limit: 5 req/s
    }
    Ok(out)
}

fn tm_event(e: &Value) -> Option<Event> {
    let c = &e["classifications"][0];
    let title = s(&e["name"]);
    let sub = s(&c["subGenre"]["name"]);
    let info = format!("{}\n\n{}", s(&e["info"]), s(&e["pleaseNote"]));
    let mut genres = classify(&format!("{title} {sub}"));
    add_named(&mut genres, &sub);
    if genres.is_empty() {
        return None;
    }
    let d = &e["dates"]["start"];
    let date = d["localDate"].as_str()?;
    let time = d["localTime"].as_str().unwrap_or("00:00:00");
    let start = format!("{date}T{}", time.get(..5)?);
    let end = e["dates"]["end"]["localDate"].as_str().map(|ed| {
        format!("{ed}T{}", e["dates"]["end"]["localTime"].as_str().and_then(|t| t.get(..5)).unwrap_or("23:59"))
    });
    let venue = &e["_embedded"]["venues"][0];
    let image = e["images"]
        .as_array()
        .and_then(|imgs| imgs.iter().filter(|i| i["ratio"] == "16_9").max_by_key(|i| i["width"].as_u64()))
        .and_then(|i| i["url"].as_str())
        .and_then(web_url);
    let price = &e["priceRanges"][0];
    let fee = match (price["min"].as_f64(), price["max"].as_f64()) {
        (Some(a), Some(b)) if a < b => format!("{a:.0}–{b:.0} {}", s(&price["currency"])),
        (Some(a), _) => format!("{a:.0} {}", s(&price["currency"])),
        _ => String::new(),
    };
    let lineup = e["_embedded"]["attractions"]
        .as_array()
        .map(|a| a.iter().map(|x| s(&x["name"])).collect::<Vec<_>>().join("\n"))
        .unwrap_or_default();
    Some(Event {
        id: format!("ticketmaster:{}", s(&e["id"])),
        kind: kind_of(&title, false, &start, end.as_deref()),
        start_utc: d["dateTime"].as_str().map_or_else(|| format!("{date}T{time}Z"), String::from),
        title,
        start,
        end,
        country: s(&venue["country"]["name"]),
        country_code: s(&venue["country"]["countryCode"]),
        city: s(&venue["city"]["name"]),
        genres,
        url: web_url(&s(&e["url"])).unwrap_or_default(),
        image,
        source: "ticketmaster".into(),
        cancelled: false,
        video: String::new(),
        track: String::new(),
        modified: String::new(),
        venue: join_nonempty(&[s(&venue["name"]), s(&venue["address"]["line1"])]),
        lat: num(&venue["location"]["latitude"]),
        lon: num(&venue["location"]["longitude"]),
        lineup: clip(&lineup, 900),
        info: clip(&info, 1500),
        fee,
    })
}

async fn skiddle(http: &Client, key: &str) -> Res<Vec<Event>> {
    let today = Utc::now().format("%Y-%m-%d").to_string();
    let mut out = Vec::new();
    // CLUB = club / dance nights, FEST = festivals. Skiddle asks for modest request volumes: max 10 pages each.
    for code in ["CLUB", "FEST"] {
        for page in 0..10u32 {
            let offset = (page * 100).to_string();
            let v: Value = http
                .get("https://www.skiddle.com/api/v1/events/search/")
                .query(&[
                    ("api_key", key),
                    ("eventcode", code),
                    ("description", "1"),
                    ("order", "date"),
                    ("limit", "100"),
                    ("offset", offset.as_str()),
                    ("minDate", today.as_str()),
                ])
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            let Some(list) = v["results"].as_array() else { break };
            out.extend(list.iter().filter_map(|e| skiddle_event(e, code == "FEST")));
            if list.len() < 100 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    }
    Ok(out)
}

fn skiddle_event(e: &Value, festival: bool) -> Option<Event> {
    if s(&e["cancelled"]) == "1" {
        return None;
    }
    let title = s(&e["eventname"]);
    let tagged: Vec<String> = e["genres"].as_array().map(|g| g.iter().map(|x| s(&x["name"])).collect()).unwrap_or_default();
    if !tagged.is_empty() && !mostly_electronic(&tagged) {
        return None; // a concert / live gig, not a club night
    }
    let info = s(&e["description"]);
    let mut genres = classify(&format!("{title} {} {info}", tagged.join(" ")));
    for g in &tagged {
        add_named(&mut genres, g);
    }
    if genres.is_empty() {
        return None;
    }
    let start = wall(&s(&e["startdate"])).or_else(|| Some(format!("{}T00:00", s(&e["date"]).get(..10)?)))?;
    let end = wall(&s(&e["enddate"]));
    let venue = &e["venue"];
    let code = s(&venue["country"]).to_uppercase();
    let lineup = e["artists"]
        .as_array()
        .map(|a| a.iter().map(|x| s(&x["name"])).collect::<Vec<_>>().join("\n"))
        .unwrap_or_default();
    Some(Event {
        id: format!("skiddle:{}", id_text(&e["id"])),
        kind: kind_of(&title, festival, &start, end.as_deref()),
        start_utc: DateTime::parse_from_rfc3339(&s(&e["startdate"]))
            .map(|d| d.with_timezone(&Utc).to_rfc3339())
            .unwrap_or_else(|_| format!("{start}:00Z")),
        title,
        end,
        country: country_name(&code).to_string(),
        country_code: code,
        city: s(&venue["town"]),
        genres,
        url: web_url(&s(&e["link"])).unwrap_or_default(),
        image: [&e["xlargeimageurl"], &e["largeimageurl"]].into_iter().find_map(|v| v.as_str().and_then(web_url)),
        source: "skiddle".into(),
        modified: String::new(),
        venue: join_nonempty(&[s(&venue["name"]), s(&venue["address"])]),
        lat: num(&venue["latitude"]),
        lon: num(&venue["longitude"]),
        lineup: clip(&lineup, 900),
        info: clip(&info, 1500),
        fee: clip(&s(&e["entryprice"]), 120),
        cancelled: false,
        video: String::new(),
        track: String::new(),
        start,
    })
}

/// Festival = flagged by the source or lasting 36h+ (Goabase's own definition). The name only
/// decides when there is no end time, so "Festival Promotion Party" one-nighters stay parties.
fn kind_of(title: &str, flagged: bool, start: &str, end: Option<&str>) -> Kind {
    let parse = |t: &str| NaiveDateTime::parse_from_str(t, "%Y-%m-%dT%H:%M").ok();
    let long = match (parse(start), end.and_then(parse)) {
        (Some(a), Some(b)) => (b - a).num_hours() >= 36,
        _ => false,
    };
    let named = end.is_none() && festival_name(title);
    if flagged || long || named { Kind::Festival } else { Kind::Party }
}

fn festival_name(title: &str) -> bool {
    let t = title.to_lowercase();
    t.contains("festival") || t.split(|c: char| !c.is_alphanumeric()).any(|w| w == "fest")
}

/// Venue wall time + IANA zone -> UTC instant.
fn to_utc(wall: &str, tz: &str) -> Option<String> {
    let naive = NaiveDateTime::parse_from_str(wall, "%Y-%m-%dT%H:%M").ok()?;
    let tz: chrono_tz::Tz = tz.parse().ok()?;
    Some(tz.from_local_datetime(&naive).earliest()?.with_timezone(&Utc).to_rfc3339())
}

fn join_nonempty(parts: &[String]) -> String {
    parts.iter().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join(", ")
}

/// Number given either as JSON number or numeric string.
fn num(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(|t| t.trim().parse().ok()))
}

fn id_text(v: &Value) -> String {
    v.as_str().map_or_else(|| v.to_string(), String::from)
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or_default().trim().to_string()
}

/// ISO 3166 code -> English name, for sources that only give the code.
fn country_name(code: &str) -> &str {
    const NAMES: &[(&str, &str)] = &[
        ("GB", "United Kingdom"), ("IE", "Ireland"), ("DE", "Germany"), ("NL", "Netherlands"), ("BE", "Belgium"),
        ("FR", "France"), ("ES", "Spain"), ("PT", "Portugal"), ("IT", "Italy"), ("CH", "Switzerland"),
        ("AT", "Austria"), ("CZ", "Czech Republic"), ("PL", "Poland"), ("HU", "Hungary"), ("HR", "Croatia"),
        ("SI", "Slovenia"), ("RS", "Serbia"), ("GR", "Greece"), ("DK", "Denmark"), ("SE", "Sweden"),
        ("NO", "Norway"), ("FI", "Finland"), ("IS", "Iceland"), ("MT", "Malta"), ("CY", "Cyprus"),
        ("US", "United States"), ("CA", "Canada"), ("MX", "Mexico"), ("BR", "Brazil"), ("AR", "Argentina"),
        ("AU", "Australia"), ("NZ", "New Zealand"), ("JP", "Japan"), ("IN", "India"), ("TH", "Thailand"),
        ("ZA", "South Africa"), ("IL", "Israel"), ("TR", "Turkey"), ("AE", "United Arab Emirates"),
        ("RS", "Serbia"), ("BA", "Bosnia and Herzegovina"), ("ME", "Montenegro"), ("MK", "North Macedonia"),
        ("BG", "Bulgaria"), ("RO", "Romania"), ("SK", "Slovakia"), ("UA", "Ukraine"), ("LT", "Lithuania"),
        ("LV", "Latvia"), ("EE", "Estonia"), ("GE", "Georgia"), ("AL", "Albania"), ("MA", "Morocco"),
        ("KH", "Cambodia"), ("LK", "Sri Lanka"), ("ID", "Indonesia"), ("VN", "Vietnam"), ("CO", "Colombia"),
        ("CL", "Chile"), ("PE", "Peru"), ("CR", "Costa Rica"), ("CN", "China"), ("KR", "South Korea"),
    ];
    NAMES.iter().find(|(c, _)| *c == code).map_or(code, |(_, n)| n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn venue_time_to_utc() {
        assert_eq!(to_utc("2026-12-03T20:00", "Asia/Phnom_Penh").unwrap(), "2026-12-03T13:00:00+00:00");
        assert_eq!(wall("2026-12-03T20:00:00+01:00").unwrap(), "2026-12-03T20:00");
        assert!(wall("").is_none());
    }

    #[test]
    fn festival_detection() {
        assert_eq!(kind_of("Boom", false, "2026-07-20T10:00", Some("2026-07-27T10:00")), Kind::Festival);
        assert_eq!(kind_of("Ozora Festival", false, "2026-07-20T10:00", None), Kind::Festival);
        assert_eq!(kind_of("Friday Club Night", false, "2026-07-20T22:00", Some("2026-07-21T06:00")), Kind::Party);
        assert_eq!(kind_of("Manifest", false, "2026-07-20T22:00", None), Kind::Party);
        assert_eq!(kind_of("Festival Promo Party", false, "2026-12-04T22:00", Some("2026-12-05T08:00")), Kind::Party);
    }

    #[test]
    fn clip_shortens_on_char_boundary() {
        assert_eq!(clip(" a\r\nb ", 10), "a\nb");
        assert_eq!(clip("ŠŠŠŠ", 2), "ŠŠ…");
    }

    fn page(url: &str, festival: bool) -> Page {
        Page { url: url.into(), lastmod: "2026-08-28".into(), festival, electronic_site: false }
    }

    #[test]
    fn reads_urbanbug_music_event() {
        let html = r#"<html><script type="application/ld+json">{"@context":"https://schema.org","@type":"MusicEvent",
          "name":"Goa Experience 41: Green Nuns of the Revolution (UK)","startDate":"2026-12-05T23:00:00+01:00",
          "endDate":"2026-12-06T05:00:00+01:00","description":"retro set posvećen zlatnoj eri Goa trancea",
          "image":"https://images.urbanbug.net/x","location":{"@type":"NightClub","name":"Klub Mala scena",
          "address":{"addressLocality":"Beograd","addressCountry":"RS","streetAddress":"Sarajevska 26"}},
          "genre":["Trance"],"offers":{"price":2000,"priceCurrency":"RSD"}}</script>
          <script type="application/ld+json">{"@type":"BreadcrumbList"}</script></html>"#;
        let p = page("https://urbanbug.net/desavanje/goa-experience-41-2026-12-05", false);
        let d = json_ld(html).into_iter().find(is_event).unwrap();
        let e = ld_event(&d, "urbanbug", &p).unwrap();
        assert_eq!(e.id, "urbanbug:goa-experience-41-2026-12-05");
        assert_eq!((e.city.as_str(), e.country.as_str(), e.country_code.as_str()), ("Beograd", "Serbia", "RS"));
        assert_eq!(e.venue, "Klub Mala scena, Sarajevska 26");
        assert_eq!(e.start, "2026-12-05T23:00");
        assert_eq!(e.start_utc, "2026-12-05T22:00:00+00:00");
        assert_eq!(e.fee, "2000 RSD");
        assert_eq!(e.kind, Kind::Party);
        assert!(e.genres.contains(&"Goa Trance".to_string()));
    }

    #[test]
    fn a_live_page_keeps_a_night_dropped_from_the_listing() {
        let live = r#"<html><script type="application/ld+json">{"@context":"https://schema.org",
          "@type":"MusicEvent","name":"Goa Experience 41","startDate":"2026-12-05T23:00:00+01:00",
          "eventStatus":"https://schema.org/EventScheduled"}</script></html>"#;
        // Still advertised on its own page: a listing that stopped showing it is not a cancellation.
        assert!(!page_lacks_event(live));
        // The page explicitly says cancelled, or no longer holds an event at all.
        assert!(page_lacks_event(&live.replace("EventScheduled", "EventCancelled")));
        assert!(page_lacks_event(&live.replace("EventScheduled", "EventPostponed")));
        assert!(page_lacks_event("<html><body>Page not found</body></html>"));
    }

    #[test]
    fn a_link_to_json_ld_does_not_hide_the_event_script() {
        // goabase puts <link rel="alternate" type="application/ld+json"> before its event script.
        let html = r#"<html><head><link href="https://www.goabase.net/list" rel="alternate"
          type="application/ld+json" title="Parties"></head><body>
          <script type="application/ld+json">{"@context":"https://schema.org","@type":"MusicEvent",
          "name":"Good Morning Bruggen","startDate":"2026-12-02T05:00:00+01:00",
          "eventStatus":"https://schema.org/EventScheduled"}</script></body></html>"#;
        assert_eq!(json_ld(html).len(), 1);
        assert!(!page_lacks_event(html));
    }

    #[tokio::test]
    async fn only_a_dropped_page_cancels_a_flagged_night() {
        let flagged = vec![
            ("listed-live".to_string(), "https://urbanbug.net/live".to_string()),
            ("page-gone".to_string(), "https://urbanbug.net/gone".to_string()),
        ];
        // Still advertised on its own page: stays scheduled. Its page gone: cancelled.
        let still_on = still_scheduled(flagged, |url| async move { url.ends_with("/gone") }).await;
        assert_eq!(still_on, HashSet::from(["listed-live".to_string()]));
    }

    #[test]
    fn reads_festival_graph_and_drops_concerts() {
        let fest = json!({"@context":"https://schema.org","@graph":[{"@type":"Festival","name":"3000 Grad Festival",
            "startDate":"2027-08-06","endDate":"2027-08-08","image":["https://cdn.example/a.webp"],
            "location":{"name":"Feldberger Seenlandschaft","address":{"addressLocality":"Feldberg, Germany","addressCountry":"DE"},
            "geo":{"latitude":53.3,"longitude":13.4}},"keywords":"EDM, House, Techno, Melodic Techno, Boutique/Intimate"}]});
        let html = format!(r#"<script type="application/ld+json">{fest}</script>"#);
        let p = page("https://www.festivalabroad.com/festivals/3000-grad-festival", true);
        let d = json_ld(&html).into_iter().find(is_event).unwrap();
        let e = ld_event(&d, "festivalabroad", &p).unwrap();
        assert_eq!((e.kind, e.start.as_str(), e.end.as_deref()), (Kind::Festival, "2027-08-06T00:00", Some("2027-08-08T23:59")));
        assert_eq!((e.city.as_str(), e.country.as_str(), e.lat), ("Feldberg", "Germany", Some(53.3)));
        assert_eq!(e.image.as_deref(), Some("https://cdn.example/a.webp"));
        assert_eq!(e.modified, "2026-08-28");

        let rock = json!({"@type":"Festival","name":"Big Rock Fest","startDate":"2027-06-01",
            "keywords":"Rock, Pop, Indie, Techno"});
        assert!(ld_event(&rock, "festivalabroad", &p).is_none());
    }

    #[test]
    fn reads_onlyclubbing_event_with_page_times() {
        let ld = json!({"@context":"http://schema.org","@type":"Event","startDate":"2026-12-05","endDate":"2026-12-06",
            "location":{"@type":"Place","name":"Klub Mala Scena","address":"Sarajevska 26, Beograd"},
            "offers":{"price":"Regular: 2000.00 RSD","priceCurrency":"RSD"},"performer":"",
            "description":"Jedan od najuticajnijih projekata u istoriji GOA TRANCE muzike",
            "image":"https://onlyclubbing.com/wp-content/uploads/2026/11/GE41.jpg","name":"GOA EXPERIENCE 41"});
        let html = format!(r#"<script type="application/ld+json">{ld}</script><div class="mec-time">23:00 - 06:00</div>"#);
        let p = Page { url: "https://onlyclubbing.com/events/goa-experience-41/".into(), electronic_site: true, ..Default::default() };
        let d = json_ld(&html).into_iter().find(is_event).unwrap();
        let e = with_page_times(ld_event(&d, "onlyclubbing", &p).unwrap(), &html, &p);
        assert_eq!(e.id, "onlyclubbing:goa-experience-41");
        assert_eq!((e.start.as_str(), e.end.as_deref()), ("2026-12-05T23:00", Some("2026-12-06T06:00")));
        assert_eq!(e.start_utc, "2026-12-05T22:00:00+00:00");
        assert_eq!((e.venue.as_str(), e.city.as_str(), e.country.as_str()), ("Klub Mala Scena, Sarajevska 26", "Beograd", "Serbia"));
        assert_eq!(e.fee, "Regular: 2000.00 RSD");
        assert_eq!(e.kind, Kind::Party);

        // No techno/house/trance/psy named anywhere: dropped even on an electronic-only site.
        let dnb = json!({"@type":"Event","name":"Bass Night","startDate":"2026-12-05","description":"drum and bass"});
        assert!(ld_event(&dnb, "onlyclubbing", &p).is_none());
    }

    #[test]
    fn cleans_page_text_and_addresses() {
        assert_eq!(decode_entities("Luton %26 Šćepa Allnighter"), "Luton & Šćepa Allnighter");
        assert_eq!(decode_entities("GUY MANTZUR%26#8230;."), "GUY MANTZUR….");
        assert_eq!(decode_entities("A &amp; B &#038; C &#x2013; R&B"), "A & B & C – R&B");
        let split = |a: &str| split_address(a);
        assert_eq!(split("Ulica grada Vukovara 68, Zagreb, Croatia"), ("Ulica grada Vukovara 68".into(), "Zagreb".into(), "Croatia".into()));
        assert_eq!(split("Čumićevo sokače,\u{a0}ulaz\u{a0}iz Nušićeve"), ("Čumićevo sokače, ulaz iz Nušićeve".into(), String::new(), String::new()));
        assert_eq!(split("Sarajevska 26, Beograd"), ("Sarajevska 26".into(), "Beograd".into(), String::new()));
    }

    #[test]
    fn merges_same_night_from_two_sources() {
        let ev = |source: &str, id: &str, title: &str, city: &str, day: &str| Event {
            id: format!("{source}:{id}"),
            title: title.into(),
            kind: Kind::Party,
            start: format!("{day}T23:00"),
            end: None,
            start_utc: String::new(),
            country: "Serbia".into(),
            country_code: "RS".into(),
            city: city.into(),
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
        let mut oc = ev("onlyclubbing", "a", "GOA EXPERIENCE 41 — BACK TO THE ROOTS!", "Beograd", "2026-12-05");
        oc.fee = "2000 RSD".into();
        let mut goa = ev("goabase", "b", "Goa Experience 41: Green Nuns of the Revolution (UK)", "Belgrade", "2026-12-05");
        goa.genres = vec!["Goa Trance".into()];
        let merged = merge_duplicates(vec![
            goa,
            oc,
            // Same source twice is never merged, nor different nights or different clubs' NYE parties.
            ev("urbanbug", "c", "Ilija", "Beograd", "2026-12-05"),
            ev("urbanbug", "d", "Ilija Djokovic", "Beograd", "2026-12-05"),
            ev("urbanbug", "e", "Future Scope NYE 2027", "Beograd", "2026-12-31"),
            ev("onlyclubbing", "f", "MRAK NYE 2027 with Metaraph", "Beograd", "2026-12-31"),
        ]);
        assert_eq!(merged.len(), 5);
        let goa = merged.iter().find(|e| e.title.starts_with("GOA")).unwrap();
        assert_eq!(goa.source, "onlyclubbing");
        assert_eq!(goa.fee, "2000 RSD");
        assert!(goa.genres.contains(&"Goa Trance".to_string()));
    }

    #[test]
    fn reads_community_submission() {
        let row = json!({"id": 7, "title": "Forest Gathering", "kind": "Festival", "start_at": "2027-06-04T16:00",
            "end_at": "2027-06-07T12:00", "start_utc": "2027-06-04T14:00:00.000Z", "venue": "Tara meadow",
            "city": "Bajina Bašta", "country": "Serbia", "genres": ["Forest Psy", "Polka"],
            "url": "javascript:alert(1)", "image": "https://x.org/f.jpg", "lineup": "A\nB", "info": "", "fee": "30 EUR"});
        let e = crate::community_event(&row).unwrap();
        assert_eq!((e.id.as_str(), e.kind), ("community:7", Kind::Festival));
        assert_eq!(e.genres, ["Forest Psy", "Psytrance"]); // unknown genres dropped
        assert_eq!(e.url, ""); // only web links survive
        assert_eq!(e.start_utc, "2027-06-04T14:00:00.000Z");
        assert!(crate::community_event(&json!({"id": 8, "title": "Pop", "start_at": "2027-06-04T16:00", "genres": ["Pop"]})).is_none());
    }

    #[test]
    fn time_range_and_region() {
        assert_eq!(time_range("Doors 9:30 – 17:00 entry"), Some(("09:30".into(), "17:00".into())));
        assert_eq!(time_range("price 2000:00, 12:5 - 1"), None);
        assert_eq!(region_country("Zagreb"), "Croatia");
        assert_eq!(region_country("Novi Sad"), "Serbia");
    }

    #[test]
    fn finds_links_and_sitemap_dates() {
        let html = r#"<a href="/festivals/a-fest">A</a><a href="/festivals/a-fest#x">A</a><a href="/festivals">all</a>
            <a href="/festivals/b?ref=1">B</a><a href="/festivals/c/photos">no</a>"#;
        assert_eq!(links(html, "/festivals/"), ["/festivals/a-fest", "/festivals/b"]);
        let xml = "<urlset><url><loc>https://x/festivals/a</loc><lastmod>2026-08-28</lastmod></url><url><loc>https://x/b</loc></url></urlset>";
        let m = sitemap(xml);
        assert_eq!(m["https://x/festivals/a"], "2026-08-28");
        assert_eq!(m["https://x/b"], "");
    }

    #[test]
    fn parses_skiddle_event() {
        let e = json!({
            "id": "123", "eventname": "Warehouse Project", "cancelled": "0",
            "startdate": "2026-12-05T22:00:00+00:00", "enddate": "2026-12-06T06:00:00+00:00",
            "link": "https://www.skiddle.com/e/123", "largeimageurl": "https://i.skiddle.com/x.jpg",
            "description": "Big night", "entryprice": "£25.00",
            "genres": [{"genreid": "9", "name": "Techno"}, {"genreid": "2", "name": "House"}],
            "artists": [{"name": "DJ One"}, {"name": "DJ Two"}],
            "venue": {"name": "Depot", "address": "Mayfield", "town": "Manchester", "country": "GB",
                      "latitude": 53.47, "longitude": -2.22}
        });
        let ev = skiddle_event(&e, false).unwrap();
        assert_eq!(ev.id, "skiddle:123");
        assert_eq!(ev.country, "United Kingdom");
        assert_eq!(ev.kind, Kind::Party);
        assert_eq!(ev.genres, ["Techno", "House"]);
        assert_eq!(ev.lineup, "DJ One\nDJ Two");
        assert_eq!(ev.start_utc, "2026-12-05T22:00:00+00:00");
        assert!(skiddle_event(&json!({"eventname": "Pop Quiz", "genres": [{"name": "Pop"}]}), false).is_none());
    }
}
