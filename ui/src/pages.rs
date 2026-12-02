//! Pages reached from an event page: everything coming up at a venue, and an artist's dates.
//! Both live in the URL (`#venue=…`, `#artist=…`), so they can be shared.
use crate::{alerts, bridge, cloud, ctx, ended, fam_of, fold, place, when};
use leptos::prelude::*;
use leptos::task::spawn_local;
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
    // An approved claim marks the page as the club's own, and shows the club's website.
    let claim = RwSignal::new(None::<Option<(String, String)>>);
    let claim_key = key.clone();
    spawn_local(async move { claim.set(Some(cloud::venue_claim(&claim_key).await)) });
    view! {
        <div class="sheet-backdrop" on:click=move |_| bridge::clear_and_close()>
            <article class="sheet dialog f-psytrance" role="dialog" aria-modal="true" aria-label="Venue" on:click=|ev| ev.stop_propagation()>
                <button class="icon close" aria-label="Close" on:click=move |_| bridge::clear_and_close()>"✕"</button>
                <section>
                    <h2 class="dialog-title">{venue.clone()}</h2>
                    <p class="hint">{subtitle}</p>
                    {move || match claim.get() {
                        Some(Some((name, site))) => {
                            view! {
                                <p class="venue-owner">
                                    "Run by " <strong>{name}</strong>
                                    {(!site.is_empty())
                                        .then(|| {
                                            view! {
                                                " · " <a class="link" href=site.clone() target="_blank" rel="noopener">"Website"</a>
                                            }
                                        })}
                                </p>
                            }
                                .into_any()
                        }
                        Some(None) => {
                            view! { <ClaimVenue key=key.clone() venue=venue.clone() city=city.clone() /> }.into_any()
                        }
                        None => view! { <span></span> }.into_any(),
                    }}
                    {move || list(events.get())}
                </section>
            </article>
        </div>
    }
}

/// A club asking for its venue page to be verified (`#venue=…`), so the admin can correct its details.
#[component]
fn ClaimVenue(key: String, venue: String, city: String) -> impl IntoView {
    let ctx = ctx();
    let open = RwSignal::new(false);
    let name = RwSignal::new(String::new());
    let email = RwSignal::new(String::new());
    let website = RwSignal::new(String::new());
    let note = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let message = RwSignal::new(None::<String>);
    let sent = RwSignal::new(false);
    let submit = Callback::new({
        let key = key.clone();
        let (venue, city) = (venue.clone(), city.clone());
        move |_: ()| {
            if name.get_untracked().trim().is_empty() || email.get_untracked().trim().is_empty() {
                message.set(Some("Add your name and an email address.".into()));
                return;
            }
            busy.set(true);
            message.set(None);
            let (key, venue, city) = (key.clone(), venue.clone(), city.clone());
            spawn_local(async move {
                let (n, e) = (name.get_untracked(), email.get_untracked());
                let (w, note) = (website.get_untracked(), note.get_untracked());
                match cloud::claim_venue(&key, &venue, &city, &n, &e, &w, &note).await {
                    Ok(()) => {
                        sent.set(true);
                        ctx.toast.set(Some("Claim sent for review.".into()));
                    }
                    Err(e) => message.set(Some(e.to_string())),
                }
                busy.set(false);
            });
        }
    });
    view! {
        {move || {
            if sent.get() {
                view! { <p class="hint">"Claim sent. Once I check it, this page shows who runs the venue."</p> }.into_any()
            } else if !open.get() {
                view! {
                    <button class="ghost" on:click=move |_| open.set(true)>"Is this your club? Claim this page"</button>
                }
                    .into_any()
            } else {
                view! {
                    <div class="venue-claim form grid-form">
                        <p class="hint wide">
                            "Claim this venue page so I can verify it, and tell me what is wrong with the details. If you are signed in, the claim is tied to your account."
                        </p>
                        <label class="field">
                            <span>"Your name / the club"</span>
                            <input type="text" maxlength="120" prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev)) />
                        </label>
                        <label class="field">
                            <span>"Email"</span>
                            <input type="email" maxlength="200" autocomplete="email" prop:value=move || email.get() on:input=move |ev| email.set(event_target_value(&ev)) />
                        </label>
                        <label class="field">
                            <span>"Website or Instagram"</span>
                            <input type="text" maxlength="200" prop:value=move || website.get() on:input=move |ev| website.set(event_target_value(&ev)) />
                        </label>
                        <label class="field wide">
                            <span>"What should be corrected?"</span>
                            <textarea rows="3" maxlength="1000" prop:value=move || note.get() on:input=move |ev| note.set(event_target_value(&ev))></textarea>
                        </label>
                        {move || message.get().map(|m| view! { <p class="form-msg wide" role="alert">{m}</p> })}
                        <div class="actions wide">
                            <button class="button" disabled=move || busy.get() on:click=move |_| submit.run(())>
                                {move || if busy.get() { "Sending…" } else { "Send claim" }}
                            </button>
                            <button class="ghost" on:click=move |_| open.set(false)>"Cancel"</button>
                        </div>
                    </div>
                }
                    .into_any()
            }
        }}
    }
}

/// Everything an organiser has approved on G-RaveON (`#organiser=<user id>`).
#[component]
pub fn OrganiserPage(user_id: String) -> impl IntoView {
    let ctx = ctx();
    let data = RwSignal::new(None::<Option<(String, Vec<Event>)>>);
    spawn_local(async move {
        let got = cloud::organiser_page(&user_id).await;
        if let Some((_, events)) = &got {
            ctx.extra.update(|x| x.extend(events.iter().cloned()));
        }
        data.set(Some(got));
    });
    view! {
        <div class="sheet-backdrop" on:click=move |_| bridge::clear_and_close()>
            <article class="sheet dialog f-psytrance" role="dialog" aria-modal="true" aria-label="Organiser" on:click=|ev| ev.stop_propagation()>
                <button class="icon close" aria-label="Close" on:click=move |_| bridge::clear_and_close()>"✕"</button>
                <section>
                    {move || match data.get() {
                        None => view! { <p class="hint">"Loading…"</p> }.into_any(),
                        Some(None) => {
                            view! {
                                <h2 class="dialog-title">"Organiser not available"</h2>
                                <p class="hint">"This page is private or the link is wrong."</p>
                            }
                                .into_any()
                        }
                        Some(Some((name, events))) => {
                            let title = if name.is_empty() { "Organiser".to_string() } else { name };
                            view! {
                                <h2 class="dialog-title">{title}</h2>
                                <p class="hint">"Every event this organiser has approved on G-RaveON."</p>
                                {list(events)}
                            }
                                .into_any()
                        }
                    }}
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
