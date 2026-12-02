//! Pages reached from an event page: everything coming up at a venue, and an artist's dates.
//! Both live in the URL (`#venue=…`, `#artist=…`), so they can be shared.
use crate::{alerts, bridge, ctx, ended, fam_of, fold, place, when};
use leptos::prelude::*;
use rave_core::Event;

pub fn venue_href(venue: &str, city: &str) -> String {
    format!("#venue={}", bridge::encode(&format!("{venue}|{city}")))
}

pub fn artist_href(name: &str) -> String {
    format!("#artist={}", bridge::encode(name))
}

fn upcoming(events: Vec<Event>) -> Vec<Event> {
    let today = bridge::today();
    events.into_iter().filter(|e| !e.cancelled && !ended(e, &today)).collect()
}

fn list(events: Vec<Event>) -> impl IntoView {
    let events = upcoming(events);
    let count = events.len();
    view! {
        <Show when=move || count == 0>
            <p class="hint">"Nothing coming up here yet."</p>
        </Show>
        <ul class="hit-list">
            {events
                .into_iter()
                .map(|e| {
                    view! {
                        <li class=format!("hit f-{}", fam_of(&e))>
                            <a href=bridge::event_href(&e.id) on:click=|_| bridge::mark_opened()>
                                <strong>{e.title.clone()}</strong>
                                <span class="when">{when(&e)}</span>
                                <span class="place">{place(&e)}</span>
                            </a>
                        </li>
                    }
                })
                .collect_view()}
        </ul>
    }
}

/// Everything still to come at one venue (`#venue=<venue>|<city>`).
#[component]
pub fn VenuePage(key: String) -> impl IntoView {
    let ctx = ctx();
    let (venue, city) = key
        .split_once('|')
        .map(|(v, c)| (v.to_string(), c.to_string()))
        .unwrap_or((key.clone(), String::new()));
    let events = Memo::new({
        let (venue, city) = (venue.clone(), city.clone());
        move |_| {
            let (v, c) = (fold(&venue), fold(&city));
            ctx.feed
                .with(|f| {
                    f.as_ref()
                        .map(|f| {
                            f.events
                                .iter()
                                .filter(|e| fold(&e.venue) == v && (c.is_empty() || fold(&e.city) == c))
                                .cloned()
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default()
                })
        }
    });
    let subtitle = if city.is_empty() {
        format!("Everything coming up at this venue, from {}", venue)
    } else {
        format!("Everything coming up at this venue in {city}, from {}", venue)
    };
    view! {
        <div class="sheet-backdrop" on:click=move |_| bridge::clear_and_close()>
            <article class="sheet dialog f-psytrance" role="dialog" aria-modal="true" aria-label="Venue" on:click=|ev| ev.stop_propagation()>
                <button class="icon close" aria-label="Close" on:click=move |_| bridge::clear_and_close()>"✕"</button>
                <section>
                    <h2 class="dialog-title">{venue.clone()}</h2>
                    <p class="hint">{subtitle}</p>
                    {move || list(events.get())}
                </section>
            </article>
        </div>
    }
}

/// Everything still to come that lists this artist in its line-up (`#artist=<name>`).
#[component]
pub fn ArtistPage(name: String) -> impl IntoView {
    let ctx = ctx();
    let events = Memo::new({
        let name = name.clone();
        move |_| {
            let wanted = fold(&name);
            ctx.feed
                .with(|f| {
                    f.as_ref()
                        .map(|f| {
                            f.events
                                .iter()
                                .filter(|e| alerts::artists_in(&e.lineup).iter().any(|a| fold(a) == wanted))
                                .cloned()
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default()
                })
        }
    });
    let followed = Signal::derive({
        let name = name.clone();
        move || alerts::is_following(ctx, &name)
    });
    let toggle = {
        let name = name.clone();
        move |_| {
            if followed.get_untracked() {
                alerts::unfollow(ctx, &name)
            } else {
                alerts::follow(ctx, &name)
            }
        }
    };
    view! {
        <div class="sheet-backdrop" on:click=move |_| bridge::clear_and_close()>
            <article class="sheet dialog f-psytrance" role="dialog" aria-modal="true" aria-label="Artist" on:click=|ev| ev.stop_propagation()>
                <button class="icon close" aria-label="Close" on:click=move |_| bridge::clear_and_close()>"✕"</button>
                <section>
                    <h2 class="dialog-title">{name.clone()}</h2>
                    <p class="hint">"Every date on G-RaveON that lists this artist. Follow to hear about new ones."</p>
                    <div class="actions">
                        <button class="button" aria-pressed=move || followed.get().to_string() on:click=toggle>
                            {move || if followed.get() { "Following" } else { "Follow" }}
                        </button>
                    </div>
                    {move || list(events.get())}
                </section>
            </article>
        </div>
    }
}
