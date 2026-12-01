mod bridge;
mod mandala;

use leptos::{ev, prelude::*, task::spawn_local};
use rave_core::{days_in_month, family_of, weekday, Event, Feed, Kind, FAMILIES, GENRES};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, str::FromStr};

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const MONTHS_LONG: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
];
const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
/// (hours before start, menu label, notification wording)
const REMIND: [(u32, &str, &str); 5] = [
    (0, "No reminder", ""),
    (1, "1 hour before", "starts in 1 hour"),
    (3, "3 hours before", "starts in 3 hours"),
    (24, "1 day before", "starts tomorrow"),
    (168, "1 week before", "starts in 1 week"),
];
/// (source id, name shown to people)
const SOURCES: [(&str, &str); 6] = [
    ("goabase", "goabase.net"),
    ("festivalabroad", "Festival Abroad"),
    ("onlyclubbing", "Only Clubbing"),
    ("urbanbug", "Urban BUG"),
    ("ticketmaster", "Ticketmaster"),
    ("skiddle", "Skiddle"),
];
const PAGE: usize = 60;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Parties,
    Festivals,
    Calendar,
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
struct Saved {
    event: Event,
    remind_h: u32,
}

#[derive(Clone, Copy)]
struct Filters {
    from: RwSignal<String>,
    to: RwSignal<String>,
    country: RwSignal<String>,
    genres: RwSignal<Vec<String>>,
}

/// The filter values "Save filters" remembers on this device.
#[derive(Serialize, Deserialize, Clone, PartialEq, Default)]
struct FilterSet {
    from: String,
    to: String,
    country: String,
    genres: Vec<String>,
}

impl Filters {
    fn new(f: FilterSet) -> Self {
        Self {
            from: RwSignal::new(f.from),
            to: RwSignal::new(f.to),
            country: RwSignal::new(f.country),
            genres: RwSignal::new(f.genres),
        }
    }

    /// Current values (tracked, so closures using it re-run on change).
    fn values(self) -> FilterSet {
        FilterSet { from: self.from.get(), to: self.to.get(), country: self.country.get(), genres: self.genres.get() }
    }

    fn set(self, f: FilterSet) {
        self.from.set(f.from);
        self.to.set(f.to);
        self.country.set(f.country);
        self.genres.set(f.genres);
    }
}

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(App);
}

#[component]
fn App() -> impl IntoView {
    let feed = RwSignal::new(None::<Feed>);
    let saved = RwSignal::new(bridge::load_saved::<Vec<Saved>>().unwrap_or_default());
    let tab = RwSignal::new(Tab::Parties);
    let theme = RwSignal::new(bridge::load_theme());
    let stored = RwSignal::new(bridge::load_json::<FilterSet>(bridge::FILTERS_KEY).map(|mut f| {
        // A saved date range that has passed would hide everything; keep the rest of the filters.
        if !f.to.is_empty() && f.to < bridge::today() {
            f.from.clear();
            f.to.clear();
        }
        f
    }));
    let filters = Filters::new(stored.get_untracked().unwrap_or_default());

    let reload = move || spawn_local(async move { feed.set(Some(bridge::load_feed().await)) });
    reload();
    bridge::on_feed_updated(reload);

    Effect::new(move |_| bridge::apply_theme(&theme.get()));

    // Persist the calendar and (re)schedule its reminders; also runs once at start-up.
    Effect::new(move |_| {
        let list = saved.get();
        bridge::store_saved(&list);
        spawn_local(bridge::sync_reminders(list.iter().filter_map(reminder_for).collect()));
    });

    // The open event lives in the URL (#event=<id>), so links are shareable and Back closes it.
    let open_id = RwSignal::new(bridge::hash_event());
    let _ = window_event_listener(ev::hashchange, move |_| open_id.set(bridge::hash_event()));
    let _ = window_event_listener(ev::keydown, move |e| {
        if e.key() == "Escape" && open_id.with_untracked(Option::is_some) {
            bridge::close_event();
        }
    });
    let open_event = Memo::new(move |_| {
        let id = open_id.get()?;
        feed.with(|f| f.as_ref().and_then(|f| f.events.iter().find(|e| e.id == id).cloned()))
            .or_else(|| saved.with(|s| s.iter().find(|x| x.event.id == id).map(|x| x.event.clone())))
    });
    Effect::new(move |_| bridge::lock_scroll(open_event.with(Option::is_some)));

    let today = bridge::today();
    let count = move |k: Kind| {
        feed.with(|f| f.as_ref().map_or(0, |f| f.events.iter().filter(|e| e.kind == k && !ended(e, &today)).count()))
    };
    let parties = Signal::derive({
        let count = count.clone();
        move || count(Kind::Party)
    });
    let festivals = Signal::derive(move || count(Kind::Festival));
    let saved_n = Signal::derive(move || saved.with(Vec::len));
    let credits = move || {
        feed.with(|f| {
            let used: Vec<&str> = SOURCES
                .iter()
                .filter(|(id, _)| f.as_ref().is_some_and(|f| f.events.iter().any(|e| e.source == *id)))
                .map(|(_, name)| *name)
                .collect();
            match used.split_last() {
                Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
                Some((last, _)) => last.to_string(),
                None => "public event listings".into(),
            }
        })
    };

    view! {
        <Hero feed=feed theme=theme />
        <nav class="tabs" role="tablist" aria-label="Sections">
            <TabButton tab=tab me=Tab::Parties label="Parties" count=parties />
            <TabButton tab=tab me=Tab::Festivals label="Festivals" count=festivals />
            <TabButton tab=tab me=Tab::Calendar label="My calendar" count=saved_n />
        </nav>
        <main class="wrap">
            {move || match tab.get() {
                Tab::Calendar => view! { <Calendar saved=saved /> }.into_any(),
                t => {
                    let kind = if t == Tab::Festivals { Kind::Festival } else { Kind::Party };
                    view! { <Browse feed=feed saved=saved kind=kind filters=filters stored=stored /> }.into_any()
                }
            }}
        </main>
        <footer class="foot wrap">
            <p>"Event data from " {credits} ". Check the organiser's page before you travel."</p>
        </footer>
        {move || open_event.get().map(|e| view! { <EventSheet event=e saved=saved /> })}
    }
}

#[component]
fn TabButton(tab: RwSignal<Tab>, me: Tab, label: &'static str, count: Signal<usize>) -> impl IntoView {
    view! {
        <button
            class="tab"
            role="tab"
            aria-selected=move || (tab.get() == me).to_string()
            on:click=move |_| tab.set(me)
        >
            {label}
            <span class="count">{count}</span>
        </button>
    }
}

#[component]
fn Hero(feed: RwSignal<Option<Feed>>, theme: RwSignal<String>) -> impl IntoView {
    let canvas = NodeRef::<leptos::html::Canvas>::new();
    Effect::new(move |_| {
        if let Some(c) = canvas.get() {
            mandala::start(c);
        }
    });
    let scanning = RwSignal::new(false);
    let scan = move |_| {
        scanning.set(true);
        spawn_local(async move {
            if let Some(f) = bridge::scan_now().await {
                feed.set(Some(f));
            }
            scanning.set(false);
        });
    };
    let status = move || {
        feed.with(|f| match f {
            None => "Loading events…".to_string(),
            Some(f) if f.scanned_at.is_empty() => "No events yet. The first scan is running.".to_string(),
            Some(f) => format!("Updated {}", ago(&f.scanned_at)),
        })
    };
    view! {
        <header class="hero">
            <canvas node_ref=canvas aria-hidden="true"></canvas>
            <div class="theme-switch" role="group" aria-label="Theme">
                {[("uv", "UV"), ("dark", "Dark")]
                    .into_iter()
                    .map(|(value, label)| {
                        view! {
                            <button
                                aria-pressed=move || (theme.get() == value).to_string()
                                on:click=move |_| {
                                    theme.set(value.to_string());
                                    bridge::save_theme(value);
                                }
                            >
                                {label}
                            </button>
                        }
                    })
                    .collect_view()}
            </div>
            <div class="hero-text">
                <h1 class="logo">"G-RaveON"</h1>
                <p class="lede">"Techno, House, Trance and Psytrance parties and festivals around the world!"</p>
                <p class="status">
                    <span class="pulse" aria-hidden="true"></span>
                    {status}
                    <Show when=bridge::is_app>
                        <button class="ghost" disabled=move || scanning.get() on:click=scan>
                            {move || if scanning.get() { "Scanning…" } else { "Scan now" }}
                        </button>
                    </Show>
                </p>
            </div>
        </header>
    }
}

#[component]
fn Browse(
    feed: RwSignal<Option<Feed>>,
    saved: RwSignal<Vec<Saved>>,
    kind: Kind,
    filters: Filters,
    stored: RwSignal<Option<FilterSet>>,
) -> impl IntoView {
    let Filters { from, to, country, genres } = filters;
    let limit = RwSignal::new(PAGE);
    let today = bridge::today();
    let of_kind = Memo::new(move |_| {
        feed.with(|f| {
            f.as_ref()
                .map(|f| f.events.iter().filter(|e| e.kind == kind && !ended(e, &today)).cloned().collect::<Vec<_>>())
                .unwrap_or_default()
        })
    });
    let shown = Memo::new(move |_| {
        let (f, t, g) = (from.get(), to.get(), genres.get());
        let c = country.get().trim().to_lowercase();
        of_kind.with(|evs| {
            evs.iter()
                .filter(|e| {
                    (f.is_empty() || day(e.end.as_deref().unwrap_or(&e.start)) >= f.as_str())
                        && (t.is_empty() || day(&e.start) <= t.as_str())
                        && (c.is_empty() || e.country.to_lowercase().contains(&c) || e.country_code.eq_ignore_ascii_case(&c))
                        && (g.is_empty() || e.genres.iter().any(|x| g.contains(x)))
                })
                .cloned()
                .collect::<Vec<_>>()
        })
    });
    // Countries with event counts, most events first, for the search suggestions.
    let countries = Memo::new(move |_| {
        let mut m = HashMap::<String, usize>::new();
        of_kind.with(|evs| {
            for e in evs.iter().filter(|e| !e.country.is_empty()) {
                *m.entry(e.country.clone()).or_default() += 1;
            }
        });
        let mut v: Vec<(String, usize)> = m.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v
    });
    let counts = Memo::new(move |_| {
        of_kind.with(|evs| {
            let mut m = HashMap::<String, usize>::new();
            for g in evs.iter().flat_map(|e| &e.genres) {
                *m.entry(g.clone()).or_default() += 1;
            }
            m
        })
    });
    // Save remembers the filters on this device; Reset clears them and forgets the saved set.
    let is_saved = move || stored.with(|s| s.as_ref() == Some(&filters.values()));
    let untouched = move || stored.with(Option::is_none) && filters.values() == FilterSet::default();
    let save_disabled = move || is_saved() || untouched();
    let save = move |_| {
        let f = filters.values();
        bridge::store_json(bridge::FILTERS_KEY, &f);
        stored.set(Some(f));
    };
    let reset = move |_| {
        filters.set(FilterSet::default());
        bridge::remove_key(bridge::FILTERS_KEY);
        stored.set(None);
    };
    let page = move || shown.get().into_iter().take(limit.get()).collect::<Vec<_>>();
    let has_more = move || shown.with(Vec::len) > limit.get();
    let noun = if kind == Kind::Festival { ("festival", "festivals") } else { ("party", "parties") };
    let summary = move || {
        let n = shown.with(Vec::len);
        let places = shown.with(|s| {
            let mut c: Vec<&str> = s.iter().map(|e| e.country.as_str()).collect();
            c.sort_unstable();
            c.dedup();
            c.len()
        });
        format!("{n} {} in {places} {}", if n == 1 { noun.0 } else { noun.1 }, if places == 1 { "country" } else { "countries" })
    };
    let list_id = if kind == Kind::Festival { "countries-festivals" } else { "countries-parties" };

    view! {
        <section class="filters" aria-label="Filters">
            <div class="row">
                <label class="field">
                    <span>"From"</span>
                    <input type="date" prop:value=move || from.get() on:input=move |ev| from.set(event_target_value(&ev)) />
                </label>
                <label class="field">
                    <span>"To"</span>
                    <input type="date" prop:value=move || to.get() on:input=move |ev| to.set(event_target_value(&ev)) />
                </label>
                <label class="field country">
                    <span>"Country"</span>
                    <input
                        type="search"
                        list=list_id
                        placeholder="Type a country…"
                        autocomplete="off"
                        prop:value=move || country.get()
                        on:input=move |ev| country.set(event_target_value(&ev))
                    />
                </label>
                <datalist id=list_id>
                    <For each=move || countries.get() key=|(c, _)| c.clone() let:item>
                        <option value=item.0.clone()>{format!("{} events", item.1)}</option>
                    </For>
                </datalist>
                <div class="quick" role="group" aria-label="Date shortcuts">
                    <button class="chip plain" on:click=move |_| {
                        let (a, b) = weekend();
                        from.set(a);
                        to.set(b);
                    }>"This weekend"</button>
                    <button class="chip plain" on:click=move |_| {
                        from.set(bridge::today());
                        to.set(bridge::day_offset(30));
                    }>"Next 30 days"</button>
                    <button class="chip plain" on:click=move |_| {
                        from.set(String::new());
                        to.set(String::new());
                    }>"Any date"</button>
                </div>
            </div>
            <details class="genres" open=bridge::wide_screen()>
                <summary>
                    "Genres"
                    {move || {
                        let n = genres.with(Vec::len);
                        (n > 0).then(|| format!(" ({n} selected)"))
                    }}
                </summary>
                <div class="families">
                    {FAMILIES
                        .into_iter()
                        .map(|fam| {
                            view! {
                                <div class="family" role="group" aria-label=fam>
                                    {GENRES
                                        .iter()
                                        .filter(|(_, f, _)| *f == fam)
                                        .map(|(g, ..)| view! { <GenreChip genre=*g genres=genres counts=counts /> })
                                        .collect_view()}
                                </div>
                            }
                        })
                        .collect_view()}
                </div>
            </details>
            <div class="summary">
                <span>{summary}</span>
                <div class="filter-actions">
                    <button class="ghost" class:done=is_saved disabled=save_disabled on:click=save>
                        {move || if is_saved() { "✓ Filters saved" } else { "Save filters" }}
                    </button>
                    <button class="ghost" disabled=untouched on:click=reset>"Reset filters"</button>
                </div>
            </div>
        </section>

        <Show
            when=move || !shown.with(Vec::is_empty)
            fallback=move || {
                view! {
                    <Show
                        when=move || feed.with(Option::is_some)
                        fallback=|| view! { <div class="grid">{(0..8).map(|_| view! { <SkeletonTile /> }).collect_view()}</div> }
                    >
                        <div class="empty">
                            <p>{format!("No {} match these filters. Try a wider date range, another country or genre.", noun.1)}</p>
                            <button class="ghost" on:click=reset>"Reset filters"</button>
                        </div>
                    </Show>
                }
            }
        >
            <div class="grid" class:fest={kind == Kind::Festival}>
                <For each=page key=|e| e.id.clone() let:e>
                    <EventCard event=e saved=saved />
                </For>
            </div>
            <Show when=has_more>
                <button class="more" on:click=move |_| limit.update(|l| *l += PAGE)>"Show more"</button>
            </Show>
        </Show>
    }
}

#[component]
fn SkeletonTile() -> impl IntoView {
    view! {
        <div class="tile skeleton" aria-hidden="true">
            <div class="flyer"></div>
            <div class="body">
                <span class="bar w80"></span>
                <span class="bar w50"></span>
                <span class="bar w60"></span>
            </div>
        </div>
    }
}

#[component]
fn GenreChip(genre: &'static str, genres: RwSignal<Vec<String>>, counts: Memo<HashMap<String, usize>>) -> impl IntoView {
    let on = move || genres.with(|g| g.iter().any(|x| x == genre));
    let n = move || counts.with(|m| m.get(genre).copied().unwrap_or(0));
    let toggle = move |_| {
        genres.update(|g| match g.iter().position(|x| x == genre) {
            Some(i) => {
                g.remove(i);
            }
            None => g.push(genre.to_string()),
        })
    };
    view! {
        <Show when=move || { n() > 0 || on() }>
            <button
                class=format!("chip f-{}", family_of(genre).to_lowercase())
                class:fam={FAMILIES.contains(&genre)}
                aria-pressed=move || on().to_string()
                on:click=toggle
            >
                {genre}
                <span class="n">{n}</span>
            </button>
        </Show>
    }
}

#[component]
fn EventCard(event: Event, saved: RwSignal<Vec<Saved>>) -> impl IntoView {
    let (y, m, d) = ymd(&event.start);
    let href = bridge::event_href(&event.id);
    view! {
        <article class=format!("tile f-{}", fam_of(&event))>
            <a class="open" href=href.clone() on:click=|_| bridge::mark_opened()>
                <div class="flyer" class:none={event.image.is_none()}>
                    {event.image.clone().map(|src| view! { <img src=src alt="" loading="lazy" decoding="async" /> })}
                    <div class="stub" aria-hidden="true">
                        <b>{d}</b>
                        <span>{MONTHS[m as usize - 1]} {(y != year_now()).then(|| format!(" {y}"))}</span>
                    </div>
                </div>
                <div class="body">
                    <h3>{event.title.clone()}</h3>
                    <p class="when">{when(&event)}</p>
                    <p class="place">{place(&event)}</p>
                    <ul class="tags" aria-label="Genres">
                        {tags(&event)
                            .into_iter()
                            .map(|g| {
                                let class = format!("tag f-{}", family_of(&g).to_lowercase());
                                view! { <li class=class>{g}</li> }
                            })
                            .collect_view()}
                    </ul>
                </div>
            </a>
            <div class="actions">
                <SaveButton event=event.clone() saved=saved />
                <a class="link" href=href on:click=|_| bridge::mark_opened()>"Details"</a>
            </div>
        </article>
    }
}

#[component]
fn SaveButton(event: Event, saved: RwSignal<Vec<Saved>>) -> impl IntoView {
    let is_saved = Signal::derive({
        let id = event.id.clone();
        move || saved.with(|s| s.iter().any(|x| x.event.id == id))
    });
    let toggle = move |_| {
        saved.update(|s| match s.iter().position(|x| x.event.id == event.id) {
            Some(i) => {
                s.remove(i);
            }
            None => s.push(Saved { event: event.clone(), remind_h: 24 }),
        })
    };
    view! {
        <button class="save" class:on=move || is_saved.get() aria-pressed=move || is_saved.get().to_string() on:click=toggle>
            <span class="star" aria-hidden="true">{move || if is_saved.get() { "★" } else { "☆" }}</span>
            {move || if is_saved.get() { "Saved" } else { "Save to calendar" }}
        </button>
    }
}

/// The in-app event page: flyer, details, line-up, description and a Google map.
#[component]
fn EventSheet(event: Event, saved: RwSignal<Vec<Saved>>) -> impl IntoView {
    let close_btn = NodeRef::<leptos::html::Button>::new();
    Effect::new(move |_| {
        if let Some(b) = close_btn.get() {
            let _ = b.focus();
        }
    });
    let query = bridge::encode(&event.map_query());
    let embed = format!("https://maps.google.com/maps?q={query}&z=14&output=embed");
    let full_map = format!("https://www.google.com/maps/search/?api=1&query={query}");
    let source = SOURCES.iter().find(|(id, _)| *id == event.source).map_or(event.source.as_str(), |(_, n)| n);
    let place_line = [event.venue.as_str(), event.city.as_str(), event.country.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    let e = event.clone();
    view! {
        <div class="sheet-backdrop" on:click=move |_| bridge::close_event()>
            <article
                class=format!("sheet f-{}", fam_of(&e))
                role="dialog"
                aria-modal="true"
                aria-labelledby="sheet-title"
                on:click=|ev| ev.stop_propagation()
            >
                <button class="icon close" aria-label="Close" node_ref=close_btn on:click=move |_| bridge::close_event()>
                    "✕"
                </button>
                <div class="sheet-top">
                    <div class="poster" class:none={e.image.is_none()}>
                        {e.image.clone().map(|src| {
                            view! {
                                <img class="poster-bg" src=src.clone() alt="" aria-hidden="true" />
                                <img class="poster-img" src=src alt=format!("Flyer: {}", e.title) />
                            }
                        })}
                    </div>
                    <div class="sheet-info">
                        <h2 id="sheet-title">{e.title.clone()}</h2>
                        <p class="when">{when_full(&e)}</p>
                        <p class="place">{place_line.clone()}</p>
                        <ul class="tags" aria-label="Genres">
                            {e.genres
                                .iter()
                                .map(|g| {
                                    let class = format!("tag f-{}", family_of(g).to_lowercase());
                                    view! { <li class=class>{g.clone()}</li> }
                                })
                                .collect_view()}
                        </ul>
                        {(!e.fee.is_empty()).then(|| view! { <p class="fee">"Entry: " {e.fee.clone()}</p> })}
                        <div class="actions">
                            <SaveButton event=event.clone() saved=saved />
                            <ExtLink url=e.url.clone() label=format!("Open on {source}") />
                        </div>
                    </div>
                </div>
                {(!e.lineup.is_empty()).then(|| view! {
                    <section>
                        <h3>"Line-up"</h3>
                        <p class="pre">{e.lineup.clone()}</p>
                    </section>
                })}
                {(!e.info.is_empty()).then(|| view! {
                    <section>
                        <h3>"About"</h3>
                        <p class="pre">{e.info.clone()}</p>
                    </section>
                })}
                <section class="map">
                    <h3>"Location"</h3>
                    <iframe
                        src=embed
                        title=format!("Map: {place_line}")
                        referrerpolicy="no-referrer-when-downgrade"
                        allowfullscreen
                    ></iframe>
                    <ExtLink url=full_map label="Open in Google Maps" class="button" />
                </section>
            </article>
        </div>
    }
}

#[component]
fn Calendar(saved: RwSignal<Vec<Saved>>) -> impl IntoView {
    let today = bridge::today();
    let (ty, tm, _) = ymd(&today);
    let month = RwSignal::new((ty, tm));
    let shift = move |delta: i32| {
        month.update(|(y, m)| {
            let idx = *y * 12 + *m as i32 - 1 + delta;
            *y = idx.div_euclid(12);
            *m = idx.rem_euclid(12) as u32 + 1;
        })
    };
    let sorted = Memo::new(move |_| {
        let mut s = saved.get();
        s.sort_by(|a, b| a.event.start.cmp(&b.event.start));
        s
    });
    let grid = move || {
        let (y, m) = month.get();
        let lead = (weekday(y, m, 1) + 6) % 7; // weeks start on Monday
        let blanks = (0..lead).map(|_| view! { <div class="day blank"></div> }.into_any());
        let days = (1..=days_in_month(y, m)).map(|d| {
            let date = format!("{y:04}-{m:02}-{d:02}");
            let evs: Vec<Event> = sorted.with(|s| s.iter().filter(|x| covers(&x.event, &date)).map(|x| x.event.clone()).collect());
            let extra = evs.len().saturating_sub(2);
            let has = !evs.is_empty();
            view! {
                <div class="day" class:today={date == today} class:has=has>
                    <span class="n">{d}</span>
                    {evs
                        .into_iter()
                        .take(2)
                        .map(|e| {
                            view! {
                                <a class=format!("ev f-{}", fam_of(&e)) href=bridge::event_href(&e.id) title=e.title.clone() on:click=|_| bridge::mark_opened()>
                                    {e.title.clone()}
                                </a>
                            }
                        })
                        .collect_view()}
                    {(extra > 0).then(|| view! { <span class="more-n">{format!("+{extra}")}</span> })}
                </div>
            }
            .into_any()
        });
        blanks.chain(days).collect_view()
    };

    view! {
        <div class="cal-wrap">
            <section class="month-box" aria-label="Month view">
                <div class="month-head">
                    <button class="icon" aria-label="Previous month" on:click=move |_| shift(-1)>"‹"</button>
                    <h2>
                        {move || {
                            let (y, m) = month.get();
                            format!("{} {y}", MONTHS_LONG[m as usize - 1])
                        }}
                    </h2>
                    <button class="icon" aria-label="Next month" on:click=move |_| shift(1)>"›"</button>
                </div>
                <div class="month">
                    {["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"].into_iter().map(|d| view! { <div class="dow">{d}</div> }).collect_view()}
                    {grid}
                </div>
            </section>
            <section class="agenda" aria-label="Saved events">
                <h2>"Saved events"</h2>
                <Show
                    when=move || !saved.with(Vec::is_empty)
                    fallback=|| {
                        view! {
                            <p class="empty">
                                "Save parties or festivals from the other tabs. They show up here, with a reminder before they start."
                            </p>
                        }
                    }
                >
                    <ul>
                        <For each=move || sorted.get() key=|s| s.event.id.clone() let:s>
                            <AgendaItem item=s saved=saved />
                        </For>
                    </ul>
                </Show>
            </section>
        </div>
    }
}

#[component]
fn AgendaItem(item: Saved, saved: RwSignal<Vec<Saved>>) -> impl IntoView {
    let e = item.event;
    let past = ended(&e, &bridge::today());
    let set_remind = {
        let id = e.id.clone();
        move |ev| {
            let h: u32 = event_target_value(&ev).parse().unwrap_or(0);
            saved.update(|s| {
                if let Some(x) = s.iter_mut().find(|x| x.event.id == id) {
                    x.remind_h = h;
                }
            })
        }
    };
    let remove = {
        let id = e.id.clone();
        move |_| saved.update(|s| s.retain(|x| x.event.id != id))
    };
    view! {
        <li class=format!("agenda-item f-{}", fam_of(&e)) class:past=past>
            <a class="what" href=bridge::event_href(&e.id) on:click=|_| bridge::mark_opened()>
                <strong>{e.title.clone()}</strong>
                <span class="when">{when(&e)}</span>
                <span class="place">{place(&e)}</span>
            </a>
            <div class="controls">
                <select aria-label=format!("Reminder for {}", e.title) on:change=set_remind disabled=past>
                    {REMIND
                        .into_iter()
                        .map(|(h, label, _)| view! { <option value=h.to_string() selected={h == item.remind_h}>{label}</option> })
                        .collect_view()}
                </select>
                <button class="icon danger" aria-label=format!("Remove {}", e.title) on:click=remove>"✕"</button>
            </div>
        </li>
    }
}

/// External link: opens in the system browser (or Maps app) inside the app, a new tab on the website.
#[component]
fn ExtLink(#[prop(into)] url: String, #[prop(into)] label: String, #[prop(default = "link")] class: &'static str) -> impl IntoView {
    let target = url.clone();
    (!url.is_empty()).then(|| {
        view! {
            <a
                class=class
                href=url
                target="_blank"
                rel="noopener noreferrer"
                on:click=move |ev| {
                    if bridge::is_app() {
                        ev.prevent_default();
                        bridge::open_url(target.clone());
                    }
                }
            >
                {label}
            </a>
        }
    })
}

fn reminder_for(s: &Saved) -> Option<bridge::Reminder> {
    let (_, _, phrase) = REMIND.iter().find(|(h, ..)| *h == s.remind_h && *h > 0)?;
    let start = bridge::epoch_ms(&s.event.start_utc);
    if start.is_nan() {
        return None;
    }
    Some(bridge::Reminder {
        id: notification_id(&s.event.id),
        title: s.event.title.clone(),
        body: format!("{}: {phrase}.", place(&s.event)),
        at: bridge::iso(start - s.remind_h as f64 * 3_600_000.0),
    })
}

/// Stable positive i32 per event (Android notification ids are i32). FNV-1a.
fn notification_id(id: &str) -> i32 {
    (id.bytes().fold(2_166_136_261u32, |h, b| (h ^ b as u32).wrapping_mul(16_777_619)) & 0x7fff_ffff) as i32
}

fn weekend() -> (String, String) {
    let wd = bridge::today_weekday(); // 0 = Sunday
    let to_friday = if wd == 0 || wd >= 5 { 0 } else { 5 - wd };
    (bridge::day_offset(to_friday), bridge::day_offset((7 - wd) % 7))
}

fn day(t: &str) -> &str {
    t.get(..10).unwrap_or(t)
}

fn ended(e: &Event, today: &str) -> bool {
    day(e.end.as_deref().unwrap_or(&e.start)) < today
}

fn covers(e: &Event, date: &str) -> bool {
    day(&e.start) <= date && date <= day(e.end.as_deref().unwrap_or(&e.start))
}

fn num<T: FromStr>(s: &str, a: usize, b: usize, default: T) -> T {
    s.get(a..b).and_then(|x| x.parse().ok()).unwrap_or(default)
}

fn ymd(s: &str) -> (i32, u32, u32) {
    (num(s, 0, 4, 1970), num(s, 5, 7, 1u32).clamp(1, 12), num(s, 8, 10, 1))
}

fn year_now() -> i32 {
    ymd(&bridge::today()).0
}

fn fmt_day(s: &str) -> String {
    let (y, m, d) = ymd(s);
    let base = format!("{} {d} {}", WEEKDAYS[weekday(y, m, d)], MONTHS[m as usize - 1]);
    if y != year_now() { format!("{base} {y}") } else { base }
}

/// "HH:MM", or nothing for date-only sources (stored as midnight).
fn clock(t: &str) -> Option<&str> {
    t.get(11..16).filter(|c| *c != "00:00")
}

fn when(e: &Event) -> String {
    match (e.end.as_deref(), clock(&e.start)) {
        (Some(end), _) if e.kind == Kind::Festival && day(end) != day(&e.start) => format!("{} – {}", fmt_day(&e.start), fmt_day(end)),
        (_, Some(t)) => format!("{}, {t}", fmt_day(&e.start)),
        _ => fmt_day(&e.start),
    }
}

/// Full date and time range for the event page.
fn when_full(e: &Event) -> String {
    let start = match clock(&e.start) {
        Some(t) => format!("{}, {t}", fmt_day(&e.start)),
        None => fmt_day(&e.start),
    };
    match e.end.as_deref() {
        Some(end) if day(end) == day(&e.start) => match clock(end) {
            Some(t) if !end.ends_with("23:59") => format!("{start} – {t}"),
            _ => start,
        },
        Some(end) => match clock(end).filter(|_| !end.ends_with("23:59")) {
            Some(t) => format!("{start} – {}, {t}", fmt_day(end)),
            None => format!("{start} – {}", fmt_day(end)),
        },
        None => start,
    }
}

fn place(e: &Event) -> String {
    [e.city.as_str(), e.country.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")
}

/// The family with the most tags; drives the accent colour.
fn fam_of(e: &Event) -> String {
    let mut best = ("Psytrance", 0);
    for f in FAMILIES {
        let n = e.genres.iter().filter(|g| family_of(g) == f).count();
        if n > best.1 {
            best = (f, n);
        }
    }
    best.0.to_lowercase()
}

/// Up to three subgenres, or the families when no subgenre is known.
fn tags(e: &Event) -> Vec<String> {
    let subs: Vec<String> = e.genres.iter().filter(|g| !FAMILIES.contains(&g.as_str())).take(3).cloned().collect();
    if subs.is_empty() { e.genres.iter().take(3).cloned().collect() } else { subs }
}

fn ago(iso: &str) -> String {
    let mins = ((js_sys::Date::now() - bridge::epoch_ms(iso)) / 60_000.0).max(0.0) as i64;
    match mins {
        0..=1 => "just now".into(),
        2..=59 => format!("{mins} min ago"),
        60..=2879 => format!("{} h ago", mins / 60),
        _ => format!("{} days ago", mins / 1440),
    }
}
