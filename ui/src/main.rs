mod account;
mod ai;
mod admin;
mod alerts;
mod bridge;
mod cloud;
mod map;
mod music;
mod pages;
mod settings;
mod sheet;

use leptos::{ev, prelude::*, task::spawn_local};
use rave_core::{days_in_month, family_of, weekday, Event, Feed, Kind, FAMILIES, GENRES};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap},
    str::FromStr,
};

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
const SOURCES: [(&str, &str); 7] = [
    ("community", "G-RaveON (organiser submitted)"),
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
    Alerts,
}

#[derive(Clone, PartialEq)]
enum Dialog {
    None,
    Account,
    Submit,
    /// The paid spots (banner, highlighted, glowing) and how to get them.
    Highlighted,
    /// The Settings menu's contact chat box.
    Contact,
    About,
    /// Admin: the messages people sent with the contact form.
    Inbox,
    /// Admin: the advertised event shown when the site or app opens.
    Banner,
    /// Admin: edit the event with this id.
    EditEvent(String),
    /// The AI chat: ask about the site and its events, and (admin) add one from a photo.
    Ask,
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
struct Saved {
    event: Event,
    remind_h: u32,
}

/// Calendars saved before the bigger flyers were used still hold the small thumbnail.
fn bigger_flyers(mut saved: Vec<Saved>) -> Vec<Saved> {
    for s in &mut saved {
        if let Some(image) = &s.event.image {
            s.event.image = Some(rave_core::poster(image));
        }
    }
    saved
}

/// The filter values "Save filters" and alerts remember.
#[derive(Serialize, Deserialize, Clone, PartialEq, Default)]
#[serde(default)]
struct FilterSet {
    q: String,
    from: String,
    to: String,
    country: String,
    genres: Vec<String>,
    free: bool,
    /// Weekdays the event starts on, 0 = Sunday.
    days: Vec<u8>,
}

#[derive(Clone, Copy)]
struct Filters {
    q: RwSignal<String>,
    from: RwSignal<String>,
    to: RwSignal<String>,
    country: RwSignal<String>,
    genres: RwSignal<Vec<String>>,
    free: RwSignal<bool>,
    days: RwSignal<Vec<u8>>,
}

impl Filters {
    fn new(f: FilterSet) -> Self {
        Self {
            q: RwSignal::new(f.q),
            from: RwSignal::new(f.from),
            to: RwSignal::new(f.to),
            country: RwSignal::new(f.country),
            genres: RwSignal::new(f.genres),
            free: RwSignal::new(f.free),
            days: RwSignal::new(f.days),
        }
    }

    /// Current values (tracked, so closures using it re-run on change).
    fn values(self) -> FilterSet {
        FilterSet {
            q: self.q.get(),
            from: self.from.get(),
            to: self.to.get(),
            country: self.country.get(),
            genres: self.genres.get(),
            free: self.free.get(),
            days: self.days.get(),
        }
    }

    fn set(self, f: FilterSet) {
        self.q.set(f.q);
        self.from.set(f.from);
        self.to.set(f.to);
        self.country.set(f.country);
        self.genres.set(f.genres);
        self.free.set(f.free);
        self.days.set(f.days);
    }
}

/// App-wide state, shared through context.
#[derive(Clone, Copy)]
struct Ctx {
    feed: RwSignal<Option<Feed>>,
    saved: RwSignal<Vec<Saved>>,
    follows: RwSignal<Vec<String>>,
    searches: RwSignal<Vec<alerts::Search>>,
    alerts_seen: RwSignal<BTreeSet<String>>,
    session: RwSignal<Option<cloud::Session>>,
    tab: RwSignal<Tab>,
    dialog: RwSignal<Dialog>,
    filters: Filters,
    stored: RwSignal<Option<FilterSet>>,
    /// The device's position once the person asked for "near me".
    here: RwSignal<Option<(f64, f64)>>,
    /// Events from a shared calendar, so their pages open too.
    extra: RwSignal<Vec<Event>>,
    toast: RwSignal<Option<String>>,
    /// Bumped to reload the feed (with live submissions and admin edits).
    refresh: RwSignal<u32>,
    is_admin: RwSignal<bool>,
    /// Submissions waiting for review (admin only).
    pending: RwSignal<u32>,
    /// Unread contact messages (admin only).
    inbox_unread: RwSignal<u32>,
    /// Paid promotion per event id: highlighted at the top, glowing, or both.
    promos: RwSignal<HashMap<String, cloud::Promotion>>,
    /// The start-up banner, once it is loaded.
    banner: RwSignal<Option<cloud::Banner>>,
    /// Whether the banner is on screen (hidden while it is off or closed).
    promo_open: RwSignal<bool>,
}

fn ctx() -> Ctx {
    expect_context::<Ctx>()
}

fn main() {
    // Internal errors are shown on the page (not only in the console), so people can report them.
    std::panic::set_hook(Box::new(|info| {
        console_error_panic_hook::hook(info);
        let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
        if let (Some(body), Ok(el)) = (doc.body(), doc.create_element("div")) {
            el.set_class_name("crash");
            el.set_text_content(Some(&format!("G-RaveON hit an internal error. Please reload the page and tell us: {info}")));
            let _ = body.append_child(&el);
        }
    }));
    bridge::apply_motion();
    // Lets the stylesheet keep website-only effects (bigger glows) out of the apps' WebViews.
    if let Some(root) = bridge::is_app().then(|| web_sys::window()?.document()?.document_element()).flatten() {
        let _ = root.set_attribute("data-app", "");
    }
    music::watch();
    leptos::mount::mount_to_body(App);
}

/// The ECG trace behind the hero, drawn through its centre. Five beats span its 1520 units: a small
/// P bump, the sharp QRS spike and a rounded T wave, so the line reads as a heartbeat, not a saw.
const HEARTBEAT: &str = concat!(
    "M0 90 H150 q8 -12 16 0 l10 0 l5 -34 l10 70 l9 -54 l6 18 l10 0 q10 14 20 0 ",
    "H420 q8 -12 16 0 l10 0 l5 -34 l10 70 l9 -54 l6 18 l10 0 q10 14 20 0 ",
    "H700 q8 -12 16 0 l10 0 l5 -34 l10 70 l9 -54 l6 18 l10 0 q10 14 20 0 ",
    "H980 q8 -12 16 0 l10 0 l5 -34 l10 70 l9 -54 l6 18 l10 0 q10 14 20 0 ",
    "H1260 q8 -12 16 0 l10 0 l5 -34 l10 70 l9 -54 l6 18 l10 0 q10 14 20 0 H1520",
);

#[component]
fn App() -> impl IntoView {
    let stored = RwSignal::new(bridge::load_json::<FilterSet>(bridge::FILTERS_KEY).map(|mut f| {
        // A saved date range that has passed would hide everything; keep the rest of the filters.
        if !f.to.is_empty() && f.to < bridge::today() {
            f.from.clear();
            f.to.clear();
        }
        f
    }));
    let ctx = Ctx {
        feed: RwSignal::new(None),
        saved: RwSignal::new(bigger_flyers(bridge::load_saved::<Vec<Saved>>().unwrap_or_default())),
        follows: RwSignal::new(bridge::load_json(alerts::FOLLOWS_KEY).unwrap_or_default()),
        searches: RwSignal::new(bridge::load_json(alerts::SEARCHES_KEY).unwrap_or_default()),
        alerts_seen: RwSignal::new(alerts::load_seen()),
        session: RwSignal::new(cloud::load_session()),
        tab: RwSignal::new(Tab::Parties),
        dialog: RwSignal::new(Dialog::None),
        filters: Filters::new(stored.get_untracked().unwrap_or_default()),
        stored,
        here: RwSignal::new(None),
        extra: RwSignal::new(Vec::new()),
        toast: RwSignal::new(None),
        refresh: RwSignal::new(0),
        is_admin: RwSignal::new(false),
        pending: RwSignal::new(0),
        inbox_unread: RwSignal::new(0),
        promos: RwSignal::new(HashMap::new()),
        banner: RwSignal::new(None),
        promo_open: RwSignal::new(true),
    };
    provide_context(ctx);
    let feed = ctx.feed;
    let saved = ctx.saved;
    let theme = RwSignal::new(bridge::load_theme());

    // The scanned feed first (fast), then approved submissions and admin edits straight from the backend.
    Effect::new(move |_| {
        ctx.refresh.track();
        spawn_local(async move {
            let mut f = bridge::load_feed().await;
            if feed.with_untracked(Option::is_none) {
                feed.set(Some(f.clone()));
            }
            cloud::apply_live(&mut f).await;
            feed.set(Some(f));
        });
    });
    bridge::on_feed_updated(move || ctx.refresh.update(|n| *n += 1));
    install_admin_watch(ctx);
    bridge::register_service_worker();
    spawn_local(cloud::finish_redirect_sign_in(ctx));
    // The banner the admin may have filled in, shown once it arrives.
    spawn_local(async move {
        if let Some(b) = cloud::banner().await {
            ctx.banner.set(Some(b));
        }
    });
    // Which events the admin has promoted (highlighted / glowing).
    spawn_local(async move {
        ctx.promos.set(cloud::promotions().await);
    });
    cloud::install_sync(ctx);
    alerts::install_notifier(ctx);

    // Other tabs of the site: pick up their sign-in, saves, follows and alerts, so every tab
    // syncs the same data (a tab opened before signing in would otherwise never upload).
    let _ = window_event_listener(ev::storage, move |e| match e.key().as_deref() {
        Some("graveon.session.v1") => ctx.session.set(cloud::load_session()),
        Some("graveon.saved.v1") => {
            let v = bigger_flyers(bridge::load_saved().unwrap_or_default());
            if saved.with_untracked(|s| *s != v) {
                saved.set(v);
            }
        }
        Some(alerts::FOLLOWS_KEY) => {
            let v: Vec<String> = bridge::load_json(alerts::FOLLOWS_KEY).unwrap_or_default();
            if ctx.follows.with_untracked(|f| *f != v) {
                ctx.follows.set(v);
            }
        }
        Some(alerts::SEARCHES_KEY) => {
            let v: Vec<alerts::Search> = bridge::load_json(alerts::SEARCHES_KEY).unwrap_or_default();
            if ctx.searches.with_untracked(|s| *s != v) {
                ctx.searches.set(v);
            }
        }
        _ => {}
    });

    Effect::new(move |_| bridge::apply_theme(&theme.get()));
    Effect::new(move |_| ctx.follows.with(|f| bridge::store_json(alerts::FOLLOWS_KEY, f)));
    Effect::new(move |_| ctx.searches.with(|s| bridge::store_json(alerts::SEARCHES_KEY, s)));

    // Persist the calendar and (re)schedule its reminders; also runs once at start-up.
    Effect::new(move |_| {
        let list = saved.get();
        bridge::store_saved(&list);
        spawn_local(bridge::sync_reminders(list.iter().filter_map(reminder_for).collect()));
    });

    // Toasts disappear by themselves.
    Effect::new(move |_| {
        if let Some(msg) = ctx.toast.get() {
            bridge::after(4500, move || {
                if ctx.toast.get_untracked().as_deref() == Some(msg.as_str()) {
                    ctx.toast.set(None);
                }
            });
        }
    });

    // The open event / shared calendar / admin page live in the URL (#event=…, #calendar=…, #admin):
    // shareable, and Back closes them.
    let open_id = RwSignal::new(bridge::hash_event());
    let calendar_id = RwSignal::new(bridge::hash_param("calendar"));
    let venue_key = RwSignal::new(bridge::hash_param("venue"));
    let artist_key = RwSignal::new(bridge::hash_param("artist"));
    let organiser_id = RwSignal::new(bridge::hash_param("organiser"));
    let on_admin = RwSignal::new(bridge::hash_is("admin"));
    let _ = window_event_listener(ev::hashchange, move |_| {
        open_id.set(bridge::hash_event());
        calendar_id.set(bridge::hash_param("calendar"));
        venue_key.set(bridge::hash_param("venue"));
        artist_key.set(bridge::hash_param("artist"));
        organiser_id.set(bridge::hash_param("organiser"));
        on_admin.set(bridge::hash_is("admin"));
    });
    let _ = window_event_listener(ev::keydown, move |e| {
        if e.key() != "Escape" {
            return;
        }
        // The start-up banner sits on top of everything.
        let promo = ctx.promo_open.get_untracked()
            && ctx.banner.with_untracked(|b| b.as_ref().is_some_and(|b| b.active));
        if promo {
            ctx.promo_open.set(false);
            return;
        }
        // Dialogs sit on top of an open event page, so they close first.
        if ctx.dialog.with_untracked(|d| *d != Dialog::None) {
            ctx.dialog.set(Dialog::None);
        } else if open_id.with_untracked(Option::is_some) {
            bridge::close_event();
        } else if calendar_id.with_untracked(Option::is_some)
            || venue_key.with_untracked(Option::is_some)
            || artist_key.with_untracked(Option::is_some)
            || organiser_id.with_untracked(Option::is_some)
        {
            bridge::clear_and_close();
        }
    });
    // The site's own usage count: one hit per app open, per tab and per event opened.
    // No identifiers are sent: the row is only the path and the day.
    spawn_local(cloud::record_view("app/open"));
    Effect::new(move |_| {
        let path = match ctx.tab.get() {
            Tab::Parties => "tab/parties",
            Tab::Festivals => "tab/festivals",
            Tab::Calendar => "tab/calendar",
            Tab::Alerts => "tab/alerts",
        };
        spawn_local(cloud::record_view(path));
    });
    Effect::new(move |_| {
        if let Some(id) = open_id.get() {
            let path = format!("event/{id}");
            spawn_local(async move { cloud::record_view(&path).await });
        }
    });
    let open_event = Memo::new(move |_| {
        let id = open_id.get()?;
        feed.with(|f| f.as_ref().and_then(|f| f.events.iter().find(|e| e.id == id).cloned()))
            .or_else(|| saved.with(|s| s.iter().find(|x| x.event.id == id).map(|x| x.event.clone())))
            .or_else(|| ctx.extra.with(|x| x.iter().find(|e| e.id == id).cloned()))
    });
    Effect::new(move |_| {
        let promo = ctx.promo_open.get() && ctx.banner.with(|b| b.as_ref().is_some_and(|b| b.active));
        let open = open_event.with(Option::is_some)
            || ctx.dialog.get() != Dialog::None
            || calendar_id.with(Option::is_some)
            || venue_key.with(Option::is_some)
            || artist_key.with(Option::is_some)
            || organiser_id.with(Option::is_some)
            || promo;
        bridge::lock_scroll(open)
    });

    let today = bridge::today();
    let count = move |k: Kind| {
        feed.with(|f| {
            f.as_ref()
                .map_or(0, |f| f.events.iter().filter(|e| e.kind == k && !e.cancelled && !ended(e, &today)).count())
        })
    };
    let parties = Signal::derive({
        let count = count.clone();
        move || count(Kind::Party)
    });
    let festivals = Signal::derive(move || count(Kind::Festival));
    let saved_n = Signal::derive(move || saved.with(Vec::len));
    let alerts_new = alerts::unseen_count(ctx);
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
        // The brain and its stem of light: fixed behind the page, hanging under the heartbeat.
        <div class="spine-art" aria-hidden="true"><img src="spine-neural.webp" alt="" /></div>
        <Hero theme=theme />
        <Show when=move || on_admin.get() fallback=move || view! {
            <nav class="tabs" role="tablist" aria-label="Sections">
                <TabButton me=Tab::Parties label="Parties" count=parties />
                <TabButton me=Tab::Festivals label="Festivals" count=festivals />
                <TabButton me=Tab::Calendar label="Calendar" count=saved_n />
                <TabButton me=Tab::Alerts label="Alerts" count=alerts_new />
            </nav>
            <main class="wrap">
                {move || match ctx.tab.get() {
                    Tab::Calendar => view! { <Calendar saved=saved /> }.into_any(),
                    Tab::Alerts => view! { <alerts::AlertsView /> }.into_any(),
                    t => {
                        let kind = if t == Tab::Festivals { Kind::Festival } else { Kind::Party };
                        view! { <Browse kind=kind /> }.into_any()
                    }
                }}
            </main>
        }>
            <admin::AdminPage />
        </Show>
        <footer class="foot wrap">
            <p>"Event data from " {credits} ". Check the organiser's page before you travel."</p>
            <p>
                <button class="link as-button" on:click=move |_| ctx.dialog.set(Dialog::Submit)>"Organiser? Submit your event"</button>
            </p>
        </footer>
        {move || open_event.get().map(|e| view! { <sheet::EventSheet event=e /> })}
        {move || calendar_id.get().map(|id| view! { <account::SharedCalendar user_id=id /> })}
        {move || venue_key.get().map(|key| view! { <pages::VenuePage key=key /> })}
        {move || artist_key.get().map(|name| view! { <pages::ArtistPage name=name /> })}
        {move || organiser_id.get().map(|id| view! { <pages::OrganiserPage user_id=id /> })}
        {move || match ctx.dialog.get() {
            Dialog::Account => Some(view! { <account::AccountDialog /> }.into_any()),
            Dialog::Submit => Some(view! { <account::SubmitDialog /> }.into_any()),
            Dialog::Highlighted => Some(view! { <settings::HighlightDialog /> }.into_any()),
            Dialog::Contact => Some(view! { <settings::ContactDialog /> }.into_any()),
            Dialog::Ask => Some(view! { <ai::AskDialog /> }.into_any()),
            Dialog::About => Some(view! { <settings::AboutDialog /> }.into_any()),
            Dialog::Inbox => Some(view! { <settings::InboxDialog /> }.into_any()),
            Dialog::Banner => Some(view! { <settings::BannerDialog /> }.into_any()),
            Dialog::EditEvent(id) => Some(view! { <admin::EditEventDialog id=id /> }.into_any()),
            Dialog::None => None,
        }}
        {move || {
            ctx.banner
                .get()
                .filter(|b| b.active && ctx.promo_open.get())
                .map(|b| {
                    view! {
                        <settings::PromoBanner
                            banner=b
                            on_close=Callback::new(move |_| ctx.promo_open.set(false))
                        />
                    }
                })
        }}
        // The Om mandala turns at the middle of both edges, out of the reading column and of every
        // click; it is decoration, so screen readers skip it.
        <span class="om-side left" aria-hidden="true"><img src="om-mandala.webp" alt="" /></span>
        <span class="om-side right" aria-hidden="true"><img src="om-mandala.webp" alt="" /></span>
        <div class="toast" role="status" aria-live="polite" class:show=move || ctx.toast.with(Option::is_some)>
            {move || ctx.toast.get()}
        </div>
    }
}

const ADMIN_SEEN_KEY: &str = "graveon.admin-notified.v1";

/// Admin only: keeps the "waiting for review" count fresh (on sign-in, every 2 minutes, on returning to
/// the tab) and notifies when it grows.
fn install_admin_watch(ctx: Ctx) {
    let check = move || {
        spawn_local(async move {
            if !ctx.is_admin.get_untracked() {
                return;
            }
            if let Some(u) = cloud::unread_messages(ctx).await {
                ctx.inbox_unread.set(u);
            }
            let Some(n) = cloud::pending_count(ctx).await else { return };
            ctx.pending.set(n);
            let told: u32 = bridge::load_json(ADMIN_SEEN_KEY).unwrap_or(0);
            if n > told {
                let msg = if n == 1 { "1 event is waiting for your approval".to_string() } else { format!("{n} events are waiting for your approval") };
                bridge::notify(&msg, "Open G-RaveON's admin page to review.");
                ctx.toast.set(Some(format!("{msg}. Open Admin to review.")));
            }
            bridge::store_json(ADMIN_SEEN_KEY, &n);
        })
    };
    // Who is signed in decides whether this device is the admin's.
    Effect::new(move |_| {
        if ctx.session.with(Option::is_some) {
            spawn_local(async move {
                if let Ok(p) = cloud::profile(ctx).await {
                    ctx.is_admin.set(p.is_admin);
                }
            });
        } else {
            ctx.is_admin.set(false);
            ctx.pending.set(0);
            ctx.inbox_unread.set(0);
        }
    });
    Effect::new(move |_| {
        if ctx.is_admin.get() {
            check();
        }
    });
    let _ = window_event_listener(ev::focus, move |_| check());
    spawn_local(async move {
        loop {
            bridge::sleep(120_000).await;
            check();
        }
    });
}

/// "Update now" on the website: asks for a fresh scan, then refreshes the page's data once it is out.
async fn update_now(ctx: Ctx, busy: RwSignal<bool>) {
    busy.set(true);
    ctx.refresh.update(|n| *n += 1); // approved submissions and admin edits right away
    let before = ctx.feed.with_untracked(|f| f.as_ref().map(|f| f.scanned_at.clone()).unwrap_or_default());
    let wait = match cloud::request_scan().await {
        cloud::ScanAnswer::Started => {
            ctx.toast.set(Some("Update started. New events arrive in about 5 minutes; this page refreshes by itself.".into()));
            true
        }
        cloud::ScanAnswer::Recent(m) if m < 15 => {
            ctx.toast.set(Some(format!("An update started {m} min ago. New events arrive shortly; this page refreshes by itself.")));
            true
        }
        cloud::ScanAnswer::Recent(m) => {
            ctx.toast.set(Some(format!("Events were updated {m} min ago. You can update again in {} min.", (30 - m).max(1))));
            false
        }
        cloud::ScanAnswer::NotConfigured => {
            ctx.toast.set(Some("Refreshed. Rescanning on demand isn't switched on yet.".into()));
            false
        }
        cloud::ScanAnswer::Failed(e) => {
            ctx.toast.set(Some(format!("Couldn't start an update: {e}")));
            false
        }
    };
    if wait {
        // The scan and deploy take a few minutes: check for the new feed every 40 s, for up to 12 minutes.
        for _ in 0..18 {
            bridge::sleep(40_000).await;
            let f = bridge::load_feed().await;
            if !f.scanned_at.is_empty() && f.scanned_at != before {
                ctx.refresh.update(|n| *n += 1);
                ctx.toast.set(Some(format!("Updated: {} events.", f.events.len())));
                break;
            }
        }
    }
    busy.set(false);
}

#[component]
fn TabButton(me: Tab, label: &'static str, count: Signal<usize>) -> impl IntoView {
    let tab = ctx().tab;
    view! {
        <button
            class="tab"
            role="tab"
            aria-selected=move || (tab.get() == me).to_string()
            on:click=move |_| tab.set(me)
        >
            {label}
            <span
                class="count"
                class:total={matches!(me, Tab::Parties | Tab::Festivals)}
                class:hot=move || { me == Tab::Alerts && count.get() > 0 }
            >
                {count}
            </span>
        </button>
    }
}

#[component]
fn Hero(theme: RwSignal<String>) -> impl IntoView {
    let ctx = ctx();
    let feed = ctx.feed;
    let scanning = RwSignal::new(false);
    let scan = move |_| {
        scanning.set(true);
        spawn_local(async move {
            if let Some(mut f) = bridge::scan_now().await {
                cloud::apply_live(&mut f).await;
                feed.set(Some(f));
            }
            scanning.set(false);
        });
    };
    let updating = RwSignal::new(false);
    let installable = RwSignal::new(false);
    bridge::on_install_available(move || installable.set(true));
    let status = move || {
        feed.with(|f| match f {
            None => "Loading events…".to_string(),
            Some(f) if f.scanned_at.is_empty() => "No events yet. The first scan is running.".to_string(),
            Some(f) => format!("Updated {}", ago(&f.scanned_at)),
        })
    };
    let account_label = move || ctx.session.with(|s| if s.is_some() { "Account" } else { "Sign in" });
    // A start-up banner also shows its event's picture in the hero's corner: just the picture, no
    // extra text. When that event is in the feed the card links to it, so the advertisement leads
    // somewhere; otherwise it stays a plain (hidden from screen readers) image.
    let hero_card = Memo::new(move |_| {
        let b = ctx.banner.get()?;
        if !b.active {
            return None;
        }
        let find = |list: &[Event]| list.iter().find(|e| e.id == b.event_id).cloned();
        let event = feed
            .with(|f| f.as_ref().and_then(|f| find(&f.events)))
            .or_else(|| ctx.extra.with(|x| find(x)));
        let pic = event
            .as_ref()
            .and_then(|e| e.image.clone())
            .filter(|p| !p.trim().is_empty())
            .or_else(|| Some(b.image.clone()).filter(|p| !p.trim().is_empty()))?;
        let href = (!b.event_id.is_empty() && event.is_some())
            .then(|| bridge::event_href(&b.event_id));
        Some((pic, href, b.title.clone(), b.event_id.clone()))
    });
    view! {
        <header class="hero">
            {move || hero_card.get().map(|(src, href, title, id)| match href {
                Some(href) => view! {
                    <a
                        class="hero-pic"
                        href=href
                        title=title.clone()
                        aria-label=format!("Open {title}")
                        on:click=move |_| {
                            // Counted apart from ordinary event opens, so the admin can see how many
                            // people the banner actually sends to the event.
                            let path = format!("banner/{id}");
                            spawn_local(async move { cloud::record_view(&path).await });
                            bridge::mark_opened();
                        }
                    >
                        <img src=src alt="" />
                    </a>
                }
                    .into_any(),
                None => view! { <img class="hero-pic" src=src alt="" aria-hidden="true" /> }.into_any(),
            })}
            // The neon Earth in headphones: the hero's one loud element, turning under the heartbeat
            // with two arcs sweeping round it. Decoration, so screen readers skip it.
            <div class="globe" aria-hidden="true">
                <img class="hero-globe" src="hero-globe.webp" alt="" />
                <span class="globe-orbit"></span>
                <span class="globe-sat"></span>
            </div>
            // A heartbeat runs through the middle of the hero: a faint trace, a soft glow and a
            // bright sweep travelling along it, so the header looks alive without moving text.
            <div class="heartbeat" aria-hidden="true">
                <svg attr:viewBox="0 0 1520 180" attr:preserveAspectRatio="none">
                    <path class="hb-glow" d=HEARTBEAT />
                    <path class="hb-line" d=HEARTBEAT />
                    <path class="hb-beat" d=HEARTBEAT />
                </svg>
            </div>
            // The poster and the heartbeat open the page; this names what they start.
            // The line starts out under a low sun, whose light sits behind the words it opens with.
            // Only on the website: the app's window is too small for it, and its glow is not missed.
            <p class="hero-journey">
                <Show when=move || !bridge::is_app()>
                    <span class="journey-sun" aria-hidden="true"></span>
                </Show>
                "Starting point of an inner journey"
            </p>
            <div class="top-bar">
                <Show when=move || ctx.is_admin.get()>
                    <a class="pill admin-link" href="#admin" title="Review submissions and edit events">
                        "Admin"
                        <span class="badge" class:zero=move || ctx.pending.get() == 0>{move || ctx.pending.get()}</span>
                    </a>
                </Show>
                <button class="pill" on:click=move |_| ctx.dialog.set(Dialog::Account)>{account_label}</button>
                <settings::SettingsMenu theme=theme installable=installable />
            </div>
            <div class="hero-text">
                <h1 class="logo">"G-RaveON"</h1>
                <p class="lede">"Techno, House, Trance and Psytrance parties and festivals around the world!"</p>
                <p class="status">
                    <span class="pulse" aria-hidden="true"></span>
                    {status}
                    <Show when=bridge::is_app fallback=move || view! {
                        <button
                            class="ghost"
                            disabled=move || updating.get()
                            title="Look for new events now instead of waiting for the next 12-hour scan"
                            on:click=move |_| spawn_local(update_now(ctx, updating))
                        >
                            {move || if updating.get() { "Updating…" } else { "Update now" }}
                        </button>
                    }>
                        <button class="ghost" disabled=move || scanning.get() on:click=scan>
                            {move || if scanning.get() { "Scanning…" } else { "Scan now" }}
                        </button>
                    </Show>
                </p>
            </div>
        </header>
    }
}

/// Event matches a filter set (shared by the lists and saved-search alerts).
fn matches(e: &Event, f: &FilterSet) -> bool {
    let c = f.country.trim().to_lowercase();
    let q = fold(f.q.trim());
    (f.from.is_empty() || day(e.end.as_deref().unwrap_or(&e.start)) >= f.from.as_str())
        && (f.to.is_empty() || day(&e.start) <= f.to.as_str())
        && (c.is_empty() || e.country.to_lowercase().contains(&c) || e.country_code.eq_ignore_ascii_case(&c))
        && (f.genres.is_empty() || e.genres.iter().any(|x| f.genres.contains(x)))
        && (!f.free || is_free(e))
        && (f.days.is_empty() || f.days.contains(&(start_weekday(e) as u8)))
        && (q.is_empty() || {
            let hay = fold(&format!("{} {} {} {} {} {}", e.title, e.lineup, e.venue, e.city, e.country, e.genres.join(" ")));
            q.split_whitespace().all(|w| hay.contains(w))
        })
}

/// Free entry, as the price field says or as organisers write it in the title or description.
/// Only whole phrases count, so "feel free" or "drug-free" don't.
fn is_free(e: &Event) -> bool {
    const FEE_WORDS: &[&str] = &["free", "frei", "gratis", "besplat", "slobodan", "kostenlos", "libre", "gratuit"];
    const PHRASES: &[&str] = &[
        "free entry", "free entrance", "free admission", "entry free", "entrance free", "admission free", "free party",
        "free open air", "free festival", "free event", "free rave", "eintritt frei", "freier eintritt", "eintritt: frei",
        "kostenlos", "besplatan ulaz", "ulaz besplatan", "ulaz je besplatan", "slobodan ulaz", "ulaz slobodan",
        "entrada libre", "entrada gratuita", "entree libre", "entree gratuite", "ingresso libero", "ingresso gratuito",
    ];
    let fee = fold(&e.fee);
    if !fee.is_empty() {
        return FEE_WORDS.iter().any(|w| fee.contains(w)) || fee.trim_start_matches(['0', '.', ',', ' ']).is_empty();
    }
    let text = fold(&format!("{} {}", e.title, e.info));
    PHRASES.iter().any(|p| text.contains(p))
}

fn start_weekday(e: &Event) -> usize {
    let (y, m, d) = ymd(&e.start);
    weekday(y, m, d)
}

/// Lowercase without accents, so "scepa" finds "Šćepa" and "koln" finds "Köln".
fn fold(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'đ' | 'ď' => 'd',
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ę' | 'ě' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ł' | 'ľ' => 'l',
            'ñ' | 'ń' | 'ň' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ő' => 'o',
            'ř' => 'r',
            'ś' | 'š' | 'ș' | 'ş' => 's',
            'ť' | 'ț' => 't',
            'ù' | 'ú' | 'û' | 'ü' | 'ů' | 'ű' => 'u',
            'ý' | 'ÿ' => 'y',
            'ź' | 'ż' | 'ž' => 'z',
            other => other,
        })
        .collect()
}

/// Great-circle distance in km.
fn km(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (la1, lo1, la2, lo2) = (a.0.to_radians(), a.1.to_radians(), b.0.to_radians(), b.1.to_radians());
    let h = ((la2 - la1) / 2.0).sin().powi(2) + la1.cos() * la2.cos() * ((lo2 - lo1) / 2.0).sin().powi(2);
    12_742.0 * h.sqrt().asin()
}

#[component]
fn Browse(kind: Kind) -> impl IntoView {
    let ctx = ctx();
    let (feed, filters, stored) = (ctx.feed, ctx.filters, ctx.stored);
    let Filters { q, from, to, country, genres, free, days } = filters;
    let limit = RwSignal::new(PAGE);
    let on_map = RwSignal::new(false);
    let nearest = RwSignal::new(false);
    let today = bridge::today();
    let of_kind = Memo::new(move |_| {
        feed.with(|f| {
            f.as_ref()
                .map(|f| {
                    f.events
                        .iter()
                        .filter(|e| e.kind == kind && !e.cancelled && !ended(e, &today))
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    });
    let shown = Memo::new(move |_| {
        let f = filters.values();
        let mut list: Vec<Event> = of_kind.with(|evs| evs.iter().filter(|e| matches(e, &f)).cloned().collect());
        if let (true, Some(here)) = (nearest.get(), ctx.here.get()) {
            let dist = |e: &Event| e.lat.zip(e.lon).map_or(f64::MAX, |p| km(here, p));
            list.sort_by(|a, b| dist(a).total_cmp(&dist(b)));
        }
        list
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
    let create_alert = move |_| alerts::add_search(ctx, filters.values());
    let sort_nearest = move |want: bool| {
        if want && ctx.here.get_untracked().is_none() {
            spawn_local(async move {
                match bridge::locate().await {
                    Some(p) => {
                        ctx.here.set(Some(p));
                        nearest.set(true);
                    }
                    None => ctx.toast.set(Some("Location isn't available. Allow it in the browser to sort by distance.".into())),
                }
            });
        } else {
            nearest.set(want);
        }
    };
    // Paid highlights go first (even when their date is later), each in a big card, then the soonest.
    let page = move || {
        let promos = ctx.promos.get();
        let today = bridge::today();
        let (mut first, rest): (Vec<Event>, Vec<Event>) = shown
            .get()
            .into_iter()
            .partition(|e| promos.get(&e.id).is_some_and(|p| p.featured && p.active(&today)));
        first.extend(rest.into_iter().take(limit.get().saturating_sub(first.len())));
        first
    };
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
            <label class="field search">
                <span>"Search"</span>
                <input
                    type="search"
                    placeholder="Event, artist, club or city…"
                    autocomplete="off"
                    prop:value=move || q.get()
                    on:input=move |ev| q.set(event_target_value(&ev))
                />
            </label>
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
            <div class="row days" role="group" aria-label="Days of the week">
                {[1u8, 2, 3, 4, 5, 6, 0]
                    .into_iter()
                    .map(|d| {
                        let on = move || days.with(|x| x.contains(&d));
                        view! {
                            <button class="chip plain day-chip" aria-pressed=move || on().to_string()
                                on:click=move |_| days.update(|x| if let Some(i) = x.iter().position(|y| *y == d) { x.remove(i); } else { x.push(d); })>
                                {WEEKDAYS[d as usize]}
                            </button>
                        }
                    })
                    .collect_view()}
                <button class="chip plain free-chip" aria-pressed=move || free.get().to_string() on:click=move |_| free.update(|f| *f = !*f)>
                    "Free entry"
                </button>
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
                    <button class="ghost" on:click=create_alert>"Create alert"</button>
                </div>
            </div>
            <div class="view-bar">
                <div class="theme-switch inline" role="group" aria-label="View">
                    <button aria-pressed=move || (!on_map.get()).to_string() on:click=move |_| on_map.set(false)>"List"</button>
                    <button aria-pressed=move || on_map.get().to_string() on:click=move |_| on_map.set(true)>"Map"</button>
                </div>
                <div class="theme-switch inline" role="group" aria-label="Sort">
                    <button aria-pressed=move || (!nearest.get()).to_string() on:click=move |_| sort_nearest(false)>"Soonest"</button>
                    <button aria-pressed=move || nearest.get().to_string() on:click=move |_| sort_nearest(true)>"Nearest"</button>
                </div>
            </div>
        </section>

        <Show when=move || on_map.get()>
            <map::MapView events=shown />
        </Show>
        <Show when=move || !on_map.get()>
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
                    // Id plus what the card shows, so an admin edit redraws its card; far cheaper than the whole event.
                    <For each=page key=|e| (e.id.clone(), e.title.clone(), e.start.clone(), e.end.clone(), place(e), e.image.clone(), e.genres.clone(), e.fee.clone()) let:e>
                        <EventCard event=e />
                    </For>
                </div>
                <Show when=has_more>
                    <button class="more" on:click=move |_| limit.update(|l| *l += PAGE)>"Show more"</button>
                </Show>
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

/// The 11-character id of a YouTube watch link, short link, embed link or plain id.
pub fn youtube_id(input: &str) -> Option<String> {
    let s = input.trim();
    let ok = |id: &str| id.len() == 11 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if ok(s) {
        return Some(s.to_string());
    }
    for key in ["v=", "youtu.be/", "/embed/", "/shorts/", "/live/"] {
        if let Some(at) = s.find(key) {
            let rest = &s[at + key.len()..];
            let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-')).unwrap_or(rest.len());
            let id = &rest[..end];
            if ok(id) {
                return Some(id.to_string());
            }
        }
    }
    None
}

#[component]
fn EventCard(event: Event) -> impl IntoView {
    let ctx = ctx();
    let (y, m, d) = ymd(&event.start);
    let href = bridge::event_href(&event.id);
    let point = event.lat.zip(event.lon);
    let distance = move || ctx.here.get().zip(point).map(|(h, p)| format!(" ({:.0} km)", km(h, p)));
    // A paid spot that reached its end date stops showing (the admin list keeps the row).
    let promo = {
        let id = event.id.clone();
        let today = bridge::today();
        Signal::derive(move || {
            let p = ctx.promos.with(|m| m.get(&id).cloned().unwrap_or_default());
            if p.active(&today) { p } else { cloud::Promotion::default() }
        })
    };
    // A highlighted event can carry a video, which plays right on its card.
    let video = Signal::derive(move || {
        let p = promo.get();
        p.featured.then(|| youtube_id(&p.youtube)).flatten()
    });
    view! {
        <article
            class=format!("tile f-{}", fam_of(&event))
            class:featured=move || promo.get().featured
            class:glow=move || promo.get().glow
        >
            <a class="open" href=href.clone() on:click=|_| bridge::mark_opened()>
                <div class="flyer" class:none={event.image.is_none()}>
                    {event.image.clone().map(|src| {
                        view! {
                            <img src=src alt="" loading="lazy" decoding="async" on:error=|ev| bridge::smaller_flyer(&ev) />
                        }
                    })}
                    <div class="stub" aria-hidden="true">
                        <b>{d}</b>
                        <span>{MONTHS[m as usize - 1]} {(y != year_now()).then(|| format!(" {y}"))}</span>
                    </div>
                    {is_free(&event).then(|| view! { <span class="free-badge">"Free"</span> })}
                    <Show when=move || promo.get().featured>
                        <span class="promo-badge">"Highlighted"</span>
                    </Show>
                </div>
                <div class="body">
                    <h3>{event.title.clone()}</h3>
                    <p class="when">{when(&event)}</p>
                    <p class="place">{place(&event)} {distance}</p>
                    <ul class="tags" aria-label="Genres">
                        {event.genres
                            .clone()
                            .into_iter()
                            .map(|g| {
                                let class = format!("tag f-{}", family_of(&g).to_lowercase());
                                view! { <li class=class>{g}</li> }
                            })
                            .collect_view()}
                    </ul>
                </div>
            </a>
            {move || {
                video
                    .get()
                    .map(|id| {
                        view! {
                            <div class="video">
                                <iframe
                                    src=format!("https://www.youtube-nocookie.com/embed/{id}?rel=0")
                                    title="Video for this event"
                                    allow="accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; web-share"
                                    allowfullscreen=true
                                ></iframe>
                            </div>
                        }
                    })
            }}
            <div class="actions">
                <SaveButton event=event.clone() saved=ctx.saved />
                <a class="link" href=href on:click=|_| bridge::mark_opened()>"Details"</a>
                <admin::EditButton id=event.id.clone() />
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
    let export = {
        let today = today.clone();
        move || {
            let upcoming: Vec<Event> = sorted.with(|s| s.iter().filter(|x| !ended(&x.event, &today)).map(|x| x.event.clone()).collect());
            sheet::ics_href(&upcoming)
        }
    };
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
                <div class="agenda-head">
                    <h2>"Saved events"</h2>
                    <Show when=move || !saved.with(Vec::is_empty)>
                        <a class="link" href=export.clone() download="g-raveon-calendar.ics">"Export to calendar app (.ics)"</a>
                    </Show>
                </div>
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

fn ago(iso: &str) -> String {
    let mins = ((js_sys::Date::now() - bridge::epoch_ms(iso)) / 60_000.0).max(0.0) as i64;
    match mins {
        0..=1 => "just now".into(),
        2..=59 => format!("{mins} min ago"),
        60..=2879 => format!("{} h ago", mins / 60),
        _ => format!("{} days ago", mins / 1440),
    }
}
