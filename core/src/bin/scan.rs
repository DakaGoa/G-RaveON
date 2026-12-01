//! `scan [path]` — refreshes the feed at `path` (default events.json). Run every 12h by CI for the website.
use rave_core::{scan::scan, Feed, Kind};

#[tokio::main]
async fn main() {
    let path = std::env::args().nth(1).unwrap_or_else(|| "events.json".into());
    // The previous feed lets the scanner skip detail calls for unchanged events.
    let prev: Feed = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let key = std::env::var("TICKETMASTER_API_KEY").ok();
    let feed = scan(&prev, key.as_deref()).await;
    let fests = feed.events.iter().filter(|e| e.kind == Kind::Festival).count();
    println!("{} events ({} festivals) -> {path}", feed.events.len(), fests);
    std::fs::write(&path, serde_json::to_string(&feed).expect("serialize")).expect("write feed");
}
