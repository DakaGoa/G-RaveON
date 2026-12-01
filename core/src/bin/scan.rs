//! `scan [path] [earlier feeds...]` — refreshes the feed at `path` (default events.json).
//! Run every 12h by CI for the website.
//!
//! Earlier feeds (e.g. the live website's) are merged into the starting point. A source that can't be
//! reached this time (some sites refuse cloud servers) then keeps its last known events from any of them.
use rave_core::{
    scan::{scan, Keys},
    Feed, Kind, FEED_VERSION,
};

fn read(path: &str) -> Option<Feed> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| "events.json".into());
    // The previous feed lets the scanner skip detail calls for unchanged events.
    let mut prev = read(&path).unwrap_or_default();
    for extra in args.filter_map(|p| read(&p)).filter(|f| f.version == FEED_VERSION) {
        if prev.version != FEED_VERSION {
            prev = Feed { version: FEED_VERSION, ..Feed::default() };
        }
        for e in extra.events {
            if !prev.events.iter().any(|p| p.id == e.id) {
                prev.events.push(e);
            }
        }
        for k in extra.skipped {
            if !prev.skipped.contains(&k) {
                prev.skipped.push(k);
            }
        }
        for (town, coord) in extra.places {
            prev.places.entry(town).or_insert(coord);
        }
    }
    let (tm, sk) = (std::env::var("TICKETMASTER_API_KEY").ok(), std::env::var("SKIDDLE_API_KEY").ok());
    let feed = scan(&prev, Keys { ticketmaster: tm.as_deref(), skiddle: sk.as_deref() }).await;
    let fests = feed.events.iter().filter(|e| e.kind == Kind::Festival).count();
    let mut countries: Vec<&str> = feed.events.iter().map(|e| e.country.as_str()).collect();
    countries.sort_unstable();
    countries.dedup();
    println!("{} events ({} festivals, {} countries) -> {path}", feed.events.len(), fests, countries.len());
    std::fs::write(&path, serde_json::to_string(&feed).expect("serialize")).expect("write feed");
}
