//! Alerts: followed artists and saved searches. After each scan, events they newly match raise a
//! notification (apps; website while open) and a "new" badge on the Alerts tab.
use crate::{bridge, ctx, fold, matches, place, when, Ctx, FilterSet, Tab};
use leptos::{prelude::*, task::spawn_local};
use rave_core::Event;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct Search {
    pub name: String,
    pub filters: FilterSet,
}

pub const FOLLOWS_KEY: &str = "graveon.follows.v1";
pub const SEARCHES_KEY: &str = "graveon.searches.v1";
const NOTIFIED_KEY: &str = "graveon.notified.v1";
const SEEN_KEY: &str = "graveon.alerts-seen.v1";

/// Artist names from a free-text line-up ("23:00 Vini Vici (IL) b2b Ace Ventura live" -> two names).
pub fn artists_in(lineup: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in lineup.lines() {
        // Drop leading times ("23:00", "05:00-09:00 Uhr").
        let line = line.trim().trim_start_matches(|c: char| c.is_ascii_digit() || ":.-–h ".contains(c)).trim_start_matches("Uhr").trim();
        for part in split_names(line) {
            let name = clean_name(&part);
            let letters = name.chars().filter(|c| c.is_alphabetic()).count();
            if (2..=40).contains(&name.chars().count())
                && letters >= 2
                && !is_placeholder(&name)
                && !out.iter().any(|o| fold(o) == fold(&name))
            {
                out.push(name);
            }
        }
    }
    out
}

/// "tba", "special guest", "and many more"… are not artists.
fn is_placeholder(name: &str) -> bool {
    const WORDS: &[&str] = &[
        "tba", "tbc", "tbd", "tba.", "more tba", "more", "and more", "many more", "and many more", "special guest",
        "special guests", "secret guest", "secret guests", "surprise guest", "guests", "residents", "line up",
        "lineup", "line-up", "dj", "djs", "live", "and", "uvodi", "more to be announced", "to be announced",
    ];
    let n = fold(name).trim_matches(|c: char| !c.is_alphanumeric()).to_string();
    WORDS.contains(&n.as_str()) || n.starts_with("more ") || n.starts_with("and ")
}

fn split_names(line: &str) -> Vec<String> {
    let mut parts = vec![line.to_string()];
    for sep in [",", " b2b ", " B2B ", " & ", " x ", " X ", " vs ", " vs. ", " / ", " | ", " + ", " feat. ", " ft. "] {
        parts = parts.iter().flat_map(|p| p.split(sep).map(String::from).collect::<Vec<_>>()).collect();
    }
    parts
}

fn clean_name(raw: &str) -> String {
    // "(UK)", "[live]" and trailing set types are not part of the name.
    let mut s = String::new();
    let mut depth = 0;
    for c in raw.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = (depth - 1).max(0),
            _ if depth == 0 => s.push(c),
            _ => {}
        }
    }
    let mut name = s.trim().trim_matches(|c: char| "-–*•·:".contains(c)).trim().to_string();
    for suffix in [" live", " LIVE", " Live", " dj set", " DJ set", " DJ Set", " DJ SET", " (live)"] {
        if let Some(stripped) = name.strip_suffix(suffix) {
            name = stripped.trim().to_string();
        }
    }
    name
}

/// The artist is in the event's line-up or title (whole words, accents ignored).
pub fn plays(e: &Event, artist: &str) -> bool {
    let needle = fold(artist);
    if needle.is_empty() {
        return false;
    }
    let hay = fold(&format!("{} \n {}", e.title, e.lineup));
    hay.match_indices(&needle).any(|(i, _)| {
        let before = hay[..i].chars().next_back();
        let after = hay[i + needle.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

/// Why an event is in the alerts ("Vini Vici", "Psytrance in Serbia"), for every upcoming match.
pub fn alert_hits(events: &[Event], follows: &[String], searches: &[Search], today: &str) -> Vec<(Event, Vec<String>)> {
    events
        .iter()
        .filter(|e| !e.cancelled && !crate::ended(e, today))
        .filter_map(|e| {
            let mut why: Vec<String> = follows.iter().filter(|a| plays(e, a)).cloned().collect();
            why.extend(searches.iter().filter(|s| matches(e, &s.filters)).map(|s| s.name.clone()));
            (!why.is_empty()).then(|| (e.clone(), why))
        })
        .collect()
}

/// Short readable name for a filter set, used when saving it as an alert.
pub fn describe(f: &FilterSet) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !f.q.trim().is_empty() {
        parts.push(format!("\"{}\"", f.q.trim()));
    }
    if !f.genres.is_empty() {
        parts.push(f.genres.join(" / "));
    }
    if !f.country.trim().is_empty() {
        parts.push(format!("in {}", f.country.trim()));
    }
    if f.free {
        parts.push("free entry".into());
    }
    if !f.days.is_empty() {
        parts.push(f.days.iter().map(|d| crate::WEEKDAYS[*d as usize % 7]).collect::<Vec<_>>().join("/"));
    }
    if !f.from.is_empty() || !f.to.is_empty() {
        parts.push(format!("{} to {}", if f.from.is_empty() { "now" } else { &f.from }, if f.to.is_empty() { "any date" } else { &f.to }));
    }
    if parts.is_empty() { "All events".into() } else { parts.join(", ") }
}

fn load_set(key: &str) -> Option<BTreeSet<String>> {
    bridge::load_json(key)
}

fn store_set(key: &str, set: &BTreeSet<String>) {
    bridge::store_json(key, set);
}

/// Notifies about matches not seen before. The first run only records what exists, so nobody gets a
/// burst of alerts for events that were already there.
pub fn install_notifier(ctx: Ctx) {
    Effect::new(move |_| {
        let hits = ctx.feed.with(|f| {
            f.as_ref().map(|f| ctx.follows.with(|fo| ctx.searches.with(|se| alert_hits(&f.events, fo, se, &bridge::today()))))
        });
        let Some(hits) = hits else { return };
        let ids: BTreeSet<String> = hits.iter().map(|(e, _)| e.id.clone()).collect();
        match load_set(NOTIFIED_KEY) {
            None => store_set(NOTIFIED_KEY, &ids),
            Some(mut done) => {
                let fresh: Vec<&(Event, Vec<String>)> = hits.iter().filter(|(e, _)| !done.contains(&e.id)).collect();
                if let Some((first, why)) = fresh.first() {
                    let title = if fresh.len() == 1 {
                        format!("New for {}: {}", why.join(", "), first.title)
                    } else {
                        format!("{} new events for your alerts", fresh.len())
                    };
                    let body = fresh.iter().take(3).map(|(e, _)| format!("{} ({})", e.title, when(e))).collect::<Vec<_>>().join("\n");
                    bridge::notify(&title, &body);
                }
                done.extend(ids);
                store_set(NOTIFIED_KEY, &done);
            }
        }
    });
}

/// Count of alert matches not yet looked at, for the tab badge.
pub fn unseen_count(ctx: Ctx) -> Signal<usize> {
    let seen = ctx.alerts_seen;
    Signal::derive(move || {
        ctx.feed.with(|f| {
            let Some(f) = f else { return 0 };
            let hits = ctx.follows.with(|fo| ctx.searches.with(|se| alert_hits(&f.events, fo, se, &bridge::today())));
            seen.with(|s| hits.iter().filter(|(e, _)| !s.contains(&e.id)).count())
        })
    })
}

pub fn load_seen() -> BTreeSet<String> {
    load_set(SEEN_KEY).unwrap_or_default()
}

pub fn follow(ctx: Ctx, artist: &str) {
    let first = ctx.follows.with_untracked(Vec::is_empty) && ctx.searches.with_untracked(Vec::is_empty);
    ctx.follows.update(|f| {
        if !f.iter().any(|a| fold(a) == fold(artist)) {
            f.push(artist.to_string());
        }
    });
    ctx.toast.set(Some(format!("Following {artist}. New events show up under Alerts.")));
    if first {
        spawn_local(bridge::ask_notification_permission());
    }
}

pub fn unfollow(ctx: Ctx, artist: &str) {
    ctx.follows.update(|f| f.retain(|a| fold(a) != fold(artist)));
}

pub fn is_following(ctx: Ctx, artist: &str) -> bool {
    ctx.follows.with(|f| f.iter().any(|a| fold(a) == fold(artist)))
}

pub fn add_search(ctx: Ctx, filters: FilterSet) {
    let name = describe(&filters);
    let first = ctx.follows.with_untracked(Vec::is_empty) && ctx.searches.with_untracked(Vec::is_empty);
    ctx.searches.update(|s| {
        s.retain(|x| x.name != name);
        s.push(Search { name: name.clone(), filters });
    });
    ctx.toast.set(Some(format!("Alert created: {name}. Matches show up under Alerts.")));
    if first {
        spawn_local(bridge::ask_notification_permission());
    }
}

#[component]
pub fn AlertsView() -> impl IntoView {
    let ctx = ctx();
    let today = bridge::today();
    let hits = Memo::new(move |_| {
        ctx.feed.with(|f| {
            f.as_ref()
                .map(|f| ctx.follows.with(|fo| ctx.searches.with(|se| alert_hits(&f.events, fo, se, &today))))
                .unwrap_or_default()
        })
    });
    // "New" is decided when the tab opens; then everything shown counts as seen.
    let new_ids: BTreeSet<String> = {
        let seen = ctx.alerts_seen.get_untracked();
        hits.get_untracked().iter().map(|(e, _)| e.id.clone()).filter(|id| !seen.contains(id)).collect()
    };
    Effect::new(move |_| {
        let ids: BTreeSet<String> = hits.with(|h| h.iter().map(|(e, _)| e.id.clone()).collect());
        ctx.alerts_seen.update(|s| s.extend(ids));
        ctx.alerts_seen.with_untracked(|s| store_set(SEEN_KEY, s));
    });
    let new_ids = StoredValue::new(new_ids);

    let show_search = move |f: FilterSet| {
        ctx.filters.set(f);
        ctx.tab.set(Tab::Parties);
    };

    view! {
        <div class="alerts">
            <section class="alert-box">
                <h2>"Artists you follow"</h2>
                <Show
                    when=move || !ctx.follows.with(Vec::is_empty)
                    fallback=|| view! { <p class="empty">"Open any event and tap an artist in its line-up to follow them. When they're booked anywhere, the event lands here."</p> }
                >
                    <div class="family">
                        <For each=move || ctx.follows.get() key=|a| a.clone() let:artist>
                            {
                                let a = artist.clone();
                                let count = move || hits.with(|h| h.iter().filter(|(e, _)| plays(e, &a)).count());
                                let a2 = artist.clone();
                                view! {
                                    <span class="chip f-techno following">
                                        {artist.clone()}
                                        <span class="n">{count}</span>
                                        <button class="x" aria-label=format!("Unfollow {artist}") on:click=move |_| unfollow(ctx, &a2)>"✕"</button>
                                    </span>
                                }
                            }
                        </For>
                    </div>
                </Show>
            </section>
            <section class="alert-box">
                <h2>"Saved searches"</h2>
                <Show
                    when=move || !ctx.searches.with(Vec::is_empty)
                    fallback=|| view! { <p class="empty">"Set filters on Parties or Festivals and press \"Create alert\". New matches land here."</p> }
                >
                    <ul class="searches">
                        <For each=move || ctx.searches.get() key=|s| s.name.clone() let:search>
                            {
                                let f = search.filters.clone();
                                let f2 = f.clone();
                                let name = search.name.clone();
                                let count = move || hits.with(|h| h.iter().filter(|(e, _)| matches(e, &f2)).count());
                                view! {
                                    <li>
                                        <strong>{search.name.clone()}</strong>
                                        <span class="n">{move || format!("{} upcoming", count())}</span>
                                        <button class="ghost" on:click=move |_| show_search(f.clone())>"Show"</button>
                                        <button class="icon danger" aria-label=format!("Delete alert {name}")
                                            on:click={
                                                let name = name.clone();
                                                move |_| ctx.searches.update(|s| s.retain(|x| x.name != name))
                                            }>"✕"</button>
                                    </li>
                                }
                            }
                        </For>
                    </ul>
                </Show>
            </section>
            <section class="alert-box wide">
                <h2>"Matching events"</h2>
                <Show
                    when=move || !hits.with(Vec::is_empty)
                    fallback=|| view! { <p class="empty">"Nothing yet. Follow artists or create alerts, and every scan (twice a day) checks for new events."</p> }
                >
                    <ul class="hit-list">
                        <For each=move || hits.get() key=|(e, _)| serde_json::to_string(e).unwrap_or_default() let:hit>
                            {
                                let (e, why) = hit;
                                let is_new = new_ids.with_value(|n| n.contains(&e.id));
                                view! {
                                    <li class=format!("hit f-{}", crate::fam_of(&e)) class:new=is_new>
                                        <a href=bridge::event_href(&e.id) on:click=|_| bridge::mark_opened()>
                                            <strong>{e.title.clone()}</strong>
                                            <span class="when">{when(&e)}</span>
                                            <span class="place">{place(&e)}</span>
                                        </a>
                                        <span class="why">{is_new.then_some("New: ")}{why.join(", ")}</span>
                                    </li>
                                }
                            }
                        </For>
                    </ul>
                </Show>
            </section>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_lineups() {
        assert_eq!(artists_in("23:00 Vini Vici (IL) b2b Ace Ventura live\nDJ Hell, Paramida"), ["Vini Vici", "Ace Ventura", "DJ Hell", "Paramida"]);
        assert_eq!(artists_in("05:00-09:00 Uhr Gallama Schallschutz"), ["Gallama Schallschutz"]);
        assert!(artists_in("12\n--").is_empty());
        assert_eq!(artists_in("YUJI LEDESMA\nSAYAKA\n\nSPECIAL GUEST\ntba"), ["YUJI LEDESMA", "SAYAKA"]);
    }
}
