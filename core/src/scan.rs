//! Internet scanner. Sources:
//! - Goabase public API (no key): Goa / psytrance parties and festivals worldwide.
//! - Ticketmaster Discovery API (free key in TICKETMASTER_API_KEY): techno / house / trance events.
use crate::{add_named, classify, web_url, Event, Feed, Kind};
use chrono::{NaiveDateTime, TimeZone, Utc};
use futures::{stream, StreamExt};
use reqwest::Client;
use serde_json::Value;
use std::{collections::HashMap, time::Duration};
use unicode_normalization::UnicodeNormalization;

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Scans every source. A source that fails keeps its events from `prev`, so a network blip never wipes data.
pub async fn scan(prev: &Feed, ticketmaster_key: Option<&str>) -> Feed {
    let http = Client::builder()
        .user_agent(concat!("G-RaveON/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(30))
        .build()
        .expect("http client");
    let keep = |src: &str| prev.events.iter().filter(|e| e.source == src).cloned().collect::<Vec<_>>();

    let mut events = match goabase(&http, &prev.events).await {
        Ok(v) => v,
        Err(e) => {
            eprintln!("goabase scan failed: {e}");
            keep("goabase")
        }
    };
    if let Some(key) = ticketmaster_key.filter(|k| !k.is_empty()) {
        match ticketmaster(&http, key).await {
            Ok(v) => events.extend(v),
            Err(e) => {
                eprintln!("ticketmaster scan failed: {e}");
                events.extend(keep("ticketmaster"));
            }
        }
    }

    let today = Utc::now().format("%Y-%m-%d").to_string();
    events.retain(|e| e.end.as_deref().unwrap_or(&e.start).get(..10).unwrap_or("") >= today.as_str());
    events.sort_by(|a, b| a.start.cmp(&b.start));
    Feed { scanned_at: Utc::now().to_rfc3339(), events }
}

async fn goabase(http: &Client, prev: &[Event]) -> Res<Vec<Event>> {
    let list: Value = http
        .get("https://www.goabase.net/api/party/json/?limit=500")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let parties = list["partylist"].as_array().ok_or("goabase: no partylist")?.clone();
    let known: HashMap<&str, &Event> = prev.iter().map(|e| (e.id.as_str(), e)).collect();
    let known = &known;

    let events = stream::iter(parties)
        .map(|p| async move {
            let id = format!("goabase:{}", p["id"]);
            let mut modified = s(&p["dateModified"]);
            let title = s(&p["nameParty"]);
            let genres = match known.get(id.as_str()) {
                Some(e) if e.modified == modified => e.genres.clone(),
                _ => {
                    // Styles are written in the description / line-up, which only the detail call returns.
                    let detail = async {
                        let url = format!("https://www.goabase.net/api/party/json/{}", p["id"]);
                        http.get(url).send().await?.error_for_status()?.json::<Value>().await
                    }
                    .await;
                    let extra = match &detail {
                        Ok(d) => format!("{} {}", s(&d["party"]["textMore"]), s(&d["party"]["textLineUp"])),
                        Err(_) => {
                            modified.clear(); // retry the detail next scan
                            String::new()
                        }
                    };
                    let mut g = classify(&format!("{title} {extra}").nfkc().collect::<String>());
                    if g.is_empty() {
                        g.push("Psytrance".into()); // Goabase is a Goa / psytrance calendar.
                    }
                    g
                }
            };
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
                image: p["urlImageMedium"].as_str().and_then(web_url),
                source: "goabase".into(),
                modified,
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
        modified: String::new(),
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
    let named = end.is_none() && classify_festival_name(title);
    if flagged || long || named { Kind::Festival } else { Kind::Party }
}

fn classify_festival_name(title: &str) -> bool {
    let t = title.to_lowercase();
    t.contains("festival") || t.split(|c: char| !c.is_alphanumeric()).any(|w| w == "fest")
}

/// "2026-12-03T20:00:00+01:00" -> "2026-12-03T20:00" (sources give venue-local wall time).
fn wall(iso: &str) -> Option<String> {
    iso.get(..16).filter(|w| w.as_bytes().get(10) == Some(&b'T')).map(String::from)
}

/// Venue wall time + IANA zone -> UTC instant.
fn to_utc(wall: &str, tz: &str) -> Option<String> {
    let naive = NaiveDateTime::parse_from_str(wall, "%Y-%m-%dT%H:%M").ok()?;
    let tz: chrono_tz::Tz = tz.parse().ok()?;
    Some(tz.from_local_datetime(&naive).earliest()?.with_timezone(&Utc).to_rfc3339())
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or_default().trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
