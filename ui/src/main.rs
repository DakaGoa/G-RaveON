mod bridge;
mod mandala;

use leptos::{prelude::*, task::spawn_local};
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

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(App);
}

#[component]
fn App() -> impl IntoView {
    let feed = RwSignal::new(None::<Feed>);
    let saved = RwSignal::new(bridge::load_saved::<Vec<Saved>>().unwrap_or_default());
    let tab = RwSignal::new(Tab::Parties);
    let filters = Filters {
        from: RwSignal::new(String::new()),
        to: RwSignal::new(String::new()),
        country: RwSignal::new(String::new()),
        genres: RwSignal::new(Vec::new()),
    };

    let reload = move || spawn_local(async move { feed.set(Some(bridge::load_feed().await)) });
    reload();
    bridge::on_feed_updated(reload);

    // Persist the calendar and (re)schedule its reminders; also runs once at start-up.
    Effect::new(move |_| {
        let list = saved.get();
        bridge::store_saved(&list);
        spawn_local(bridge::sync_reminders(list.iter().filter_map(reminder_for).collect()));
    });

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

    view! {
        <Hero feed=feed />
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
                    view! { <Browse feed=feed saved=saved kind=kind filters=filters /> }.into_any()
                }
            }}
        </main>
        <footer class="foot wrap">
            <p>
                "Event data from " <ExtLink url="https://www.goabase.net" label="goabase.net" />
                " and Ticketmaster. Check the organiser's page before you travel."
            </p>
        </footer>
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
fn Hero(feed: RwSignal<Option<Feed>>) -> impl IntoView {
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
            <div class="hero-text">
                <h1 class="logo">"G-RaveON"</h1>
                <p class="lede">
                    "Techno, house, trance and psytrance parties and festivals around the world, rescanned every 12 hours."
                </p>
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
fn Browse(feed: RwSignal<Option<Feed>>, saved: RwSignal<Vec<Saved>>, kind: Kind, filters: Filters) -> impl IntoView {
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
        let (f, t, c, g) = (from.get(), to.get(), country.get(), genres.get());
        of_kind.with(|evs| {
            evs.iter()
                .filter(|e| {
                    (f.is_empty() || day(e.end.as_deref().unwrap_or(&e.start)) >= f.as_str())
                        && (t.is_empty() || day(&e.start) <= t.as_str())
                        && (c.is_empty() || e.country == c)
                        && (g.is_empty() || e.genres.iter().any(|x| g.contains(x)))
                })
                .cloned()
                .collect::<Vec<_>>()
        })
    });
    let countries = Memo::new(move |_| {
        let mut v: Vec<String> = of_kind.with(|e| e.iter().map(|e| e.country.clone()).filter(|c| !c.is_empty()).collect());
        v.sort();
        v.dedup();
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
    let clear = move |_| {
        from.set(String::new());
        to.set(String::new());
        country.set(String::new());
        genres.set(Vec::new());
    };
    let page = move || shown.get().into_iter().take(limit.get()).collect::<Vec<_>>();
    let has_more = move || shown.with(Vec::len) > limit.get();
    let noun = if kind == Kind::Festival { ("festival", "festivals") } else { ("party", "parties") };
    let summary = move || {
        let n = shown.with(Vec::len);
        format!("{n} {}", if n == 1 { noun.0 } else { noun.1 })
    };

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
                <label class="field">
                    <span>"Country"</span>
                    <select on:change=move |ev| country.set(event_target_value(&ev))>
                        <option value="" prop:selected=move || country.with(String::is_empty)>"All countries"</option>
                        <For each=move || countries.get() key=|c| c.clone() let:c>
                            {
                                let (value, c2) = (c.clone(), c.clone());
                                view! { <option value=value prop:selected=move || country.with(|x| *x == c2)>{c}</option> }
                            }
                        </For>
                    </select>
                </label>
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
            <p class="summary">
                <span>{summary}</span>
                <button class="ghost" on:click=clear>"Clear filters"</button>
            </p>
        </section>

        <Show
            when=move || !shown.with(Vec::is_empty)
            fallback=move || {
                view! {
                    <div class="empty">
                        {move || {
                            if feed.with(Option::is_none) {
                                "Loading events…".to_string()
                            } else {
                                format!("No {} match these filters. Try a wider date range or another genre.", noun.1)
                            }
                        }}
                    </div>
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
    let is_saved = Signal::derive({
        let id = event.id.clone();
        move || saved.with(|s| s.iter().any(|x| x.event.id == id))
    });
    let toggle = {
        let ev = event.clone();
        move |_| {
            saved.update(|s| match s.iter().position(|x| x.event.id == ev.id) {
                Some(i) => {
                    s.remove(i);
                }
                None => s.push(Saved { event: ev.clone(), remind_h: 24 }),
            })
        }
    };
    let (y, m, d) = ymd(&event.start);
    view! {
        <article class=format!("tile f-{}", fam_of(&event))>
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
                <div class="actions">
                    <button class="save" class:on=move || is_saved.get() aria-pressed=move || is_saved.get().to_string() on:click=toggle>
                        <span class="star" aria-hidden="true">{move || if is_saved.get() { "★" } else { "☆" }}</span>
                        {move || if is_saved.get() { "Saved" } else { "Save to calendar" }}
                    </button>
                    <ExtLink url=event.url.clone() label="Event page" />
                </div>
            </div>
        </article>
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
                        .map(|e| view! { <span class=format!("ev f-{}", fam_of(&e)) title=e.title.clone()>{e.title.clone()}</span> })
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
            <div class="what">
                <strong>{e.title.clone()}</strong>
                <span class="when">{when(&e)}</span>
                <span class="place">{place(&e)}</span>
            </div>
            <div class="controls">
                <select aria-label=format!("Reminder for {}", e.title) on:change=set_remind disabled=past>
                    {REMIND
                        .into_iter()
                        .map(|(h, label, _)| view! { <option value=h.to_string() selected={h == item.remind_h}>{label}</option> })
                        .collect_view()}
                </select>
                <ExtLink url=e.url.clone() label="Event page" />
                <button class="icon danger" aria-label=format!("Remove {}", e.title) on:click=remove>"✕"</button>
            </div>
        </li>
    }
}

/// External link: opens in the system browser inside the app, a new tab on the website.
#[component]
fn ExtLink(#[prop(into)] url: String, label: &'static str) -> impl IntoView {
    let target = url.clone();
    (!url.is_empty()).then(|| {
        view! {
            <a
                class="link"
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

fn when(e: &Event) -> String {
    match e.end.as_deref() {
        Some(end) if e.kind == Kind::Festival && day(end) != day(&e.start) => format!("{} – {}", fmt_day(&e.start), fmt_day(end)),
        _ => format!("{}, {}", fmt_day(&e.start), e.start.get(11..16).unwrap_or("")),
    }
}

fn place(e: &Event) -> String {
    [e.city.as_str(), e.country.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")
}

/// The family with the most tags; drives the tile's accent colour.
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
