//! `scan [path]` — refreshes the feed at `path` (default events.json). Run every 12h by CI for the website.
use rave_core::{
    scan::{scan, Keys},
    Feed, Kind,
};

#[tokio::main]
async fn main() {
    let path = std::env::args().nth(1).unwrap_or_else(|| "events.json".into());
    // The previous feed lets the scanner skip detail calls for unchanged events.
    let prev: Feed = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let (tm, sk) = (std::env::var("TICKETMASTER_API_KEY").ok(), std::env::var("SKIDDLE_API_KEY").ok());
    let feed = scan(&prev, Keys { ticketmaster: tm.as_deref(), skiddle: sk.as_deref() }).await;
    let fests = feed.events.iter().filter(|e| e.kind == Kind::Festival).count();
    let mut countries: Vec<&str> = feed.events.iter().map(|e| e.country.as_str()).collect();
    countries.sort_unstable();
    countries.dedup();
    println!("{} events ({} festivals, {} countries) -> {path}", feed.events.len(), fests, countries.len());
    std::fs::write(&path, serde_json::to_string(&feed).expect("serialize")).expect("write feed");
}
