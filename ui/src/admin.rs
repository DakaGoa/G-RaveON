//! The admin page (`#admin`): review and edit organiser submissions, edit or hide any event.
//! Only the admin account sees it; the database refuses every admin action from anyone else.
use crate::account::{DialogShell, Fields, FieldsForm};
use crate::{bridge, cloud, ctx, fold, place, when, Ctx, Dialog};
use leptos::{prelude::*, task::spawn_local};
use rave_core::Event;
use serde_json::Value;

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Pending,
    Reviewed,
    AddEvent,
    Events,
    Banner,
    Views,
    Claims,
}

/// Re-reads the pending count and the event list after an admin change.
fn after_change(ctx: Ctx) {
    ctx.refresh.update(|n| *n += 1);
    spawn_local(async move {
        if let Some(n) = cloud::pending_count(ctx).await {
            ctx.pending.set(n);
        }
    });
}

#[component]
pub fn AdminPage() -> impl IntoView {
    let ctx = ctx();
    view! {
        <section class="admin wrap" aria-label="Admin">
            <div class="admin-head">
                <h2>"Admin"</h2>
                <a class="link" href="#" on:click=|ev| { ev.prevent_default(); bridge::clear_and_close(); }>"Back to events"</a>
            </div>
            {move || {
                if ctx.session.with(Option::is_none) {
                    view! { <p class="hint">"Sign in with the admin account to use this page."</p> }.into_any()
                } else if !ctx.is_admin.get() {
                    view! { <p class="hint">"This page is only for the site's admin."</p> }.into_any()
                } else {
                    view! { <AdminTools /> }.into_any()
                }
            }}
        </section>
    }
}

/// Admin only: what people open, from the site's own counter (no cookies, accounts or addresses).
#[component]
fn ViewStats() -> impl IntoView {
    let ctx = ctx();
    let days = RwSignal::new(7_i64);
    let rows = RwSignal::new(None::<Vec<cloud::ViewRow>>);
    let reload = move || {
        spawn_local(async move { rows.set(Some(cloud::admin_views(ctx, days.get_untracked()).await)) });
    };
    reload();
    view! {
        <p class="hint">
            "What people open, counted by this site itself: one hit per app open, per tab, per event opened and per click on the start-up banner's card, with no cookies, accounts, addresses or device details recorded."
        </p>
        <div class="actions">
            {[7_i64, 30, 90]
                .into_iter()
                .map(|d| {
                    view! {
                        <button
                            class="ghost"
                            aria-pressed=move || (days.get() == d).to_string()
                            on:click=move |_| {
                                days.set(d);
                                reload();
                            }
                        >
                            {format!("Last {d} days")}
                        </button>
                    }
                })
                .collect_view()}
        </div>
        {move || match rows.get() {
            None => view! { <p class="hint">"Loading…"</p> }.into_any(),
            Some(list) if list.is_empty() => {
                view! { <p class="empty">"Nothing counted yet. Views show up within a day."</p> }.into_any()
            }
            Some(list) => {
                view! {
                    <ul class="view-list">
                        {list
                            .into_iter()
                            .map(|r| {
                                view! {
                                    <li>
                                        <span class="view-path">{view_label(&r.path)}</span>
                                        <span class="view-hits">{r.hits}</span>
                                    </li>
                                }
                            })
                            .collect_view()}
                    </ul>
                }
                    .into_any()
            }
        }}
    }
}

/// Tabs read as words; an event keeps its id, which is how the site names it.
fn view_label(path: &str) -> String {
    match path.split_once('/') {
        Some(("tab", name)) => {
            let mut chars = name.chars();
            format!("Tab · {}", chars.next().map(|c| c.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default())
        }
        Some(("event", id)) => format!("Event · {id}"),
        Some(("banner", id)) => format!("Banner · {id}"),
        Some(("app", what)) => format!("App · {what}"),
        _ => path.to_string(),
    }
}

/// Admin only: clubs asking to have their venue page verified.
#[component]
fn VenueClaims() -> impl IntoView {
    let ctx = ctx();
    let rows = RwSignal::new(None::<Vec<cloud::VenueClaim>>);
    let reload = move || {
        spawn_local(async move { rows.set(Some(cloud::admin_venue_claims(ctx).await)) });
    };
    reload();
    let set = move |id: i64, status: &'static str| {
        spawn_local(async move {
            match cloud::set_venue_claim(ctx, id, status).await {
                Ok(()) => reload(),
                Err(e) => ctx.toast.set(Some(e.to_string())),
            }
        });
    };
    view! {
        <p class="hint">
            "A club claiming its venue page. Approving shows its name and website on the page; an approval can be undone here at any time, and the venue's own details are still corrected from Edit events, where each night carries its address."
        </p>
        {move || match rows.get() {
            None => view! { <p class="hint">"Loading…"</p> }.into_any(),
            Some(list) if list.is_empty() => view! { <p class="empty">"No claims yet."</p> }.into_any(),
            Some(list) => {
                view! {
                    <ul class="inbox-list">
                        {list
                            .into_iter()
                            .map(|c| {
                                let id = c.id;
                                let done = c.status == "approved";
                                view! {
                                    <li class="inbox-item" class:new=c.status == "pending">
                                        <div class="inbox-head">
                                            <strong>{c.venue_key.clone()}</strong>
                                            <span class=format!("status {}", c.status)>{c.status.clone()}</span>
                                            <span class="place">{c.email.clone()}</span>
                                        </div>
                                        <p class="pre">{c.note.clone()}</p>
                                        <p class="hint">{format!("{} · {}", c.name, c.website)}</p>
                                        <div class="actions">
                                            {
                                                let pending = c.status == "pending";
                                                let rejected = c.status == "rejected";
                                                view! {
                                                    {(!done)
                                                        .then(|| {
                                                            view! {
                                                                <button class="ghost" on:click=move |_| set(id, "approved")>"Approve"</button>
                                                            }
                                                        })}
                                                    {(!rejected)
                                                        .then(|| {
                                                            view! {
                                                                <button class="ghost" on:click=move |_| set(id, "rejected")>
                                                                    {if done { "Undo approval" } else { "Reject" }}
                                                                </button>
                                                            }
                                                        })}
                                                    {(!pending)
                                                        .then(|| {
                                                            view! {
                                                                <button class="ghost" on:click=move |_| set(id, "pending")>
                                                                    "Back to review"
                                                                </button>
                                                            }
                                                        })}
                                                }
                                            }
                                        </div>
                                    </li>
                                }
                            })
                            .collect_view()}
                    </ul>
                }
                    .into_any()
            }
        }}
    }
}

#[component]
fn AdminTools() -> impl IntoView {
    let ctx = ctx();
    let section = RwSignal::new(Section::Pending);
    let notify_state = RwSignal::new(bridge::notifications_allowed());
    let tab = move |s: Section, label: &'static str| {
        view! {
            <button aria-pressed=move || (section.get() == s).to_string() on:click=move |_| section.set(s)>
                {label}
                {(s == Section::Pending).then(|| view! { <span class="badge" class:zero=move || ctx.pending.get() == 0>{move || ctx.pending.get()}</span> })}
            </button>
        }
    };
    view! {
        <Show when=move || notify_state.get().is_none()>
            <p class="hint">
                "Get a notification when new events are submitted: "
                <button class="ghost" on:click=move |_| spawn_local(async move {
                    bridge::ask_notification_permission().await;
                    notify_state.set(bridge::notifications_allowed());
                })>"Turn on notifications"</button>
            </p>
        </Show>
        <div class="theme-switch inline admin-tabs" role="group" aria-label="Admin sections">
            {tab(Section::Pending, "Waiting for review")}
            {tab(Section::Reviewed, "Reviewed")}
            {tab(Section::AddEvent, "Add event")}
            {tab(Section::Events, "Edit events")}
            {tab(Section::Banner, "Banner / ad")}
            {tab(Section::Views, "Views")}
            {tab(Section::Claims, "Venue claims")}
        </div>
        {move || match section.get() {
            Section::Pending => view! { <Submissions statuses=&["pending"] /> }.into_any(),
            Section::Reviewed => view! { <Submissions statuses=&["approved", "rejected"] /> }.into_any(),
            Section::AddEvent => view! { <AddEvent /> }.into_any(),
            Section::Events => view! { <EventsEditor /> }.into_any(),
            Section::Banner => view! { <BannerSection /> }.into_any(),
            Section::Views => view! { <ViewStats /> }.into_any(),
            Section::Claims => view! { <VenueClaims /> }.into_any(),
        }}
    }
}

/// Admin: put an event on the site at once, without it waiting for review.
#[component]
fn AddEvent() -> impl IntoView {
    let ctx = ctx();
    let f = Fields::blank();
    let busy = RwSignal::new(false);
    let message = RwSignal::new(None::<String>);
    let added = RwSignal::new(None::<String>);
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let row = match f.submission() {
            Ok(r) => r,
            Err(problem) => {
                message.set(Some(problem.into()));
                return;
            }
        };
        let title = row["title"].as_str().unwrap_or_default().to_string();
        busy.set(true);
        message.set(None);
        spawn_local(async move {
            match cloud::admin_add_event(ctx, row).await {
                Ok(()) => {
                    ctx.toast.set(Some(format!("Added \"{title}\": it's live for everyone now.")));
                    added.set(Some(title));
                    clear(f);
                    after_change(ctx);
                }
                Err(e) => message.set(Some(e.to_string())),
            }
            busy.set(false);
        });
    };
    view! {
        <p class="hint">
            "Your event is live right away, with no review. It survives rescans like an approved submission, shows under Reviewed, and can be corrected under Edit events."
        </p>
        {move || {
            added
                .get()
                .map(|title| {
                    view! { <p class="form-msg ok" role="status">{format!("{title} is on the site now.")}</p> }
                })
        }}
        <form class="form grid-form" on:submit=submit>
            <FieldsForm f=f contact=true />
            {move || message.get().map(|m| view! { <p class="form-msg wide" role="status">{m}</p> })}
            <div class="actions wide">
                <button class="button" type="submit" disabled=move || busy.get()>
                    {move || if busy.get() { "Adding…" } else { "Add event" }}
                </button>
            </div>
        </form>
    }
}

/// Empties the form after an event was added, so the next one starts blank.
fn clear(f: Fields) {
    let blank = Fields::blank();
    for (field, empty) in [
        (f.title, blank.title),
        (f.kind, blank.kind),
        (f.start_d, blank.start_d),
        (f.start_t, blank.start_t),
        (f.end_d, blank.end_d),
        (f.end_t, blank.end_t),
        (f.venue, blank.venue),
        (f.city, blank.city),
        (f.country, blank.country),
        (f.url, blank.url),
        (f.image, blank.image),
        (f.lineup, blank.lineup),
        (f.info, blank.info),
        (f.fee, blank.fee),
        (f.contact, blank.contact),
    ] {
        field.set(empty.get_untracked());
    }
    f.genres.set(Vec::new());
}

/// Admin: the advertisement everyone sees when the site or app opens.
#[component]
fn BannerSection() -> impl IntoView {
    view! {
        <p class="hint">
            "Fill this in and turn it on to advertise an event over the whole screen when the site or app opens. Saving previews it; visitors close it with the X."
        </p>
        <crate::settings::BannerForm />
    }
}

#[component]
fn Submissions(statuses: &'static [&'static str]) -> impl IntoView {
    let ctx = ctx();
    let rows = RwSignal::new(None::<Vec<Value>>);
    let reload = move || spawn_local(async move { rows.set(Some(cloud::admin_rows(ctx, statuses).await)) });
    reload();
    view! {
        {move || match rows.get() {
            None => view! { <p class="hint">"Loading…"</p> }.into_any(),
            Some(list) if list.is_empty() => view! {
                <p class="empty">{if statuses == ["pending"] { "Nothing is waiting for review." } else { "No reviewed submissions yet." }}</p>
            }.into_any(),
            Some(list) => view! {
                <ul class="admin-list">
                    {list.into_iter().map(|r| view! { <SubmissionItem row=r on_change=Callback::new(move |_| reload()) /> }).collect_view()}
                </ul>
            }.into_any(),
        }}
    }
}

#[component]
fn SubmissionItem(row: Value, on_change: Callback<()>) -> impl IntoView {
    let ctx = ctx();
    let id = row["id"].as_i64().unwrap_or_default();
    let status = row["status"].as_str().unwrap_or_default().to_string();
    let s = |k: &str| row[k].as_str().unwrap_or_default().to_string();
    let editing = RwSignal::new(status == "pending");
    let f = Fields::from_row(&row);
    let busy = RwSignal::new(false);
    let message = RwSignal::new(None::<String>);
    let row_for_save = row.clone();
    // Save the edits, then optionally change the status.
    let act = move |then_status: Option<&'static str>| {
        let changes = if editing.get_untracked() {
            match f.submission_changes(&row_for_save) {
                Ok(c) => Some(c),
                Err(p) => {
                    message.set(Some(p.into()));
                    return;
                }
            }
        } else {
            None
        };
        busy.set(true);
        message.set(None);
        spawn_local(async move {
            let saved = match changes {
                Some(c) => cloud::update_submission(ctx, id, c).await,
                None => Ok(()),
            };
            let result = match (saved, then_status) {
                (Ok(()), Some(st)) => cloud::set_status(ctx, id, st).await,
                (other, _) => other,
            };
            busy.set(false);
            match result {
                Ok(()) => {
                    ctx.toast.set(Some(match then_status {
                        Some("approved") => "Approved. It's live for everyone now.".to_string(),
                        Some("rejected") => "Rejected.".to_string(),
                        Some(_) => "Moved back to waiting for review.".to_string(),
                        None => "Changes saved.".to_string(),
                    }));
                    after_change(ctx);
                    on_change.run(());
                }
                Err(e) => message.set(Some(e.to_string())),
            }
        });
    };
    let act2 = act.clone();
    let act3 = act.clone();
    let act4 = act.clone();
    view! {
        <li class="admin-item">
            <div class="admin-item-head">
                <strong>{s("title")}</strong>
                <span class=format!("status {status}")>{status.clone()}</span>
                <span class="place">{format!("{}, {}, {}", s("start_at").replace('T', " "), s("city"), s("country"))}</span>
                <span class="place">{format!("Submitted {}", s("created_at").get(..16).unwrap_or_default().replace('T', " "))}</span>
                {(!s("contact").is_empty()).then(|| view! { <span class="place">{format!("Contact: {}", s("contact"))}</span> })}
            </div>
            <Show when=move || editing.get() fallback=move || view! {
                <button class="ghost" on:click=move |_| editing.set(true)>"Edit"</button>
            }>
                <div class="form grid-form">
                    <FieldsForm f=f />
                </div>
            </Show>
            {move || message.get().map(|m| view! { <p class="form-msg" role="status">{m}</p> })}
            <div class="actions">
                <Show when=move || editing.get()>
                    <button class="ghost" disabled=move || busy.get() on:click={let a = act.clone(); move |_| a(None)}>"Save changes"</button>
                </Show>
                {(status != "approved").then(|| view! {
                    <button class="button" disabled=move || busy.get() on:click={let a = act2.clone(); move |_| a(Some("approved"))}>
                        {move || if editing.get() { "Save and approve" } else { "Approve" }}
                    </button>
                })}
                {(status != "rejected").then(|| view! {
                    <button class="ghost" disabled=move || busy.get() on:click={let a = act3.clone(); move |_| a(Some("rejected"))}>"Reject"</button>
                })}
                {(status != "pending").then(|| view! {
                    <button class="ghost" disabled=move || busy.get() on:click={let a = act4.clone(); move |_| a(Some("pending"))}>"Move back to review"</button>
                })}
            </div>
        </li>
    }
}

#[component]
fn EventsEditor() -> impl IntoView {
    let ctx = ctx();
    let q = RwSignal::new(String::new());
    let edits = RwSignal::new(Vec::<cloud::Edit>::new());
    let load_edits = move || spawn_local(async move { edits.set(cloud::edits().await) });
    load_edits();
    let open = RwSignal::new(None::<String>);
    let results = Memo::new(move |_| {
        let needle = fold(q.get().trim());
        if needle.chars().count() < 2 {
            return Vec::new();
        }
        ctx.feed.with(|f| {
            f.as_ref()
                .map(|f| {
                    f.events
                        .iter()
                        .filter(|e| fold(&format!("{} {} {} {}", e.title, e.city, e.venue, e.id)).contains(&needle))
                        .take(20)
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    });
    view! {
        <PromotedEvents />
        <p class="hint">"Find an event to correct its details or hide it. Edits show for everyone right away and survive rescans."</p>
        <label class="field search">
            <span>"Find event"</span>
            <input type="search" placeholder="Title, city, venue…" prop:value=move || q.get() on:input=move |ev| q.set(event_target_value(&ev)) />
        </label>
        <ul class="admin-list">
            <For each=move || results.get() key=|e| e.id.clone() let:e>
                <EventRow event=e open=open on_change=Callback::new(move |_| load_edits()) />
            </For>
        </ul>
        <h3>"Edited and hidden events"</h3>
        <Show when=move || !edits.with(Vec::is_empty) fallback=|| view! { <p class="empty">"No edits yet."</p> }>
            <ul class="plain-list">
                <For each=move || edits.get() key=|e| e.event_id.clone() let:edit>
                    {
                        let id = edit.event_id.clone();
                        let title = edit.data["title"].as_str().map(String::from).unwrap_or_else(|| id.clone());
                        view! {
                            <li>
                                <strong>{title}</strong>
                                <span class="place">{format!("{}{}", if edit.hidden { "Hidden, " } else { "" }, edit.updated_at.get(..16).unwrap_or_default().replace('T', " "))}</span>
                                <div class="actions">
                                    <button class="ghost" on:click=move |_| {
                                        let id = id.clone();
                                        spawn_local(async move {
                                            match cloud::clear_override(ctx, &id).await {
                                                Ok(()) => {
                                                    ctx.toast.set(Some("Back to the original details.".into()));
                                                    after_change(ctx);
                                                    load_edits();
                                                }
                                                Err(e) => ctx.toast.set(Some(e.to_string())),
                                            }
                                        });
                                    }>"Reset to original"</button>
                                </div>
                            </li>
                        }
                    }
                </For>
            </ul>
        </Show>
    }
}

/// The paid spots that are live right now, so they can be cleared without finding the event.
#[component]
fn PromotedEvents() -> impl IntoView {
    let ctx = ctx();
    // Every promotion in the database, with its event when the feed still has it. A hidden (or since
    // removed) event keeps its listed row, shown by id, so its paid spot can always be cleared.
    let promoted = Memo::new(move |_| {
        let promos = ctx.promos.get();
        let events = ctx.feed.with(|f| f.as_ref().map(|f| f.events.clone()).unwrap_or_default());
        let mut list: Vec<(String, Option<Event>, cloud::Promotion)> = promos
            .into_iter()
            .map(|(id, promo)| {
                let event = events.iter().find(|e| e.id == id).cloned();
                (id, event, promo)
            })
            .collect();
        let today = bridge::today();
        list.sort_by(|a, b| {
            let key = |r: &(String, Option<Event>, cloud::Promotion)| {
                (
                    !r.2.active(&today),
                    !r.2.featured,
                    r.1.as_ref().map(|e| e.start.clone()).unwrap_or_default(),
                )
            };
            key(a).cmp(&key(b))
        });
        list
    });
    // The start-up banner is its own paid spot, so it can also be ended from this list.
    let clear_banner = Callback::new(move |_: ()| {
        let mut b = ctx.banner.get_untracked().unwrap_or_default();
        b.active = false;
        b.event_id.clear();
        spawn_local(async move {
            match cloud::save_banner(ctx, &b).await {
                Ok(()) => {
                    ctx.banner.set(Some(b));
                    ctx.promo_open.set(false);
                    ctx.toast.set(Some("Start-up banner cleared. It stays saved for later.".into()));
                }
                Err(e) => ctx.toast.set(Some(e.to_string())),
            }
        });
    });
    // Each spot is cleared on its own: an event that is both highlighted and glowing keeps the
    // other spot when one of the two is cleared.
    let clear_spot = Callback::new(move |(id, featured, glow): (String, bool, bool)| {
        spawn_local(async move {
            let p = ctx.promos.get_untracked().get(&id).cloned().unwrap_or_default();
            let ends = if p.until.is_empty() { None } else { Some(p.until.as_str()) };
            let clip = if p.youtube.is_empty() { None } else { Some(p.youtube.as_str()) };
            match cloud::admin_set_promotion(ctx, &id, featured, glow, ends, clip).await {
                Ok(()) => {
                    ctx.promos.set(cloud::promotions().await);
                    ctx.toast.set(Some(
                        if featured {
                            "Glow stopped: the event stays highlighted."
                        } else if glow {
                            "Highlight cleared: the card keeps glowing."
                        } else {
                            "Spot cleared: the event is back to normal."
                        }
                        .into(),
                    ));
                }
                Err(e) => ctx.toast.set(Some(e.to_string())),
            }
        });
    });
    // The two promotion spots are listed separately, since they can sit on different events.
    let highlighted = Memo::new(move |_| {
        promoted.get().into_iter().filter(|r| r.2.featured).collect::<Vec<_>>()
    });
    let glowing = Memo::new(move |_| promoted.get().into_iter().filter(|r| r.2.glow).collect::<Vec<_>>());
    view! {
        <h3>"Promoted events"</h3>
        <p class="hint">
            "The paid spots can all run at once on different events: one full-page start-up banner, and any number of highlighted or glowing cards. Clearing one leaves the others live."
        </p>
        <Show
            when=move || {
                ctx.banner.with(|b| b.as_ref().is_some_and(|b| b.active))
                    || !promoted.with(|p| p.is_empty())
            }
            fallback=|| view! { <p class="empty">"No paid spots are live right now."</p> }
        >
            <Show when=move || ctx.banner.with(|b| b.as_ref().is_some_and(|b| b.active))>
                <h4>"Full-page start-up banner (one event)"</h4>
                {move || {
                    ctx.banner
                        .get()
                        .filter(|b| b.active)
                        .map(|b| {
                            view! {
                                <ul class="admin-list">
                                    <li class="admin-item banner-item">
                                        <div class="admin-item-head">
                                            <strong>{format!("Start-up banner — {}", b.title)}</strong>
                                            <span class="place">{b.subtitle.clone()}</span>
                                            <span class="status approved">"Banner"</span>
                                            {(!b.event_id.is_empty())
                                                .then(|| {
                                                    view! {
                                                        <span class="place"><code>{b.event_id.clone()}</code></span>
                                                    }
                                                })}
                                        </div>
                                        <div class="actions">
                                            <button class="ghost" on:click=move |_| clear_banner.run(())>"Clear banner"</button>
                                        </div>
                                    </li>
                                </ul>
                            }
                        })
                }}
            </Show>
            <Show when=move || !highlighted.with(Vec::is_empty)>
                <h4>"Highlighted cards (any number)"</h4>
                <ul class="admin-list">
                    <For
                        each=move || highlighted.get()
                        key=|(id, _, p): &(String, Option<Event>, cloud::Promotion)| format!("hl:{id}:{}", p.until)
                        let:row
                    >
                        {
                            let (id, event, promo) = row;
                            let class = spot_class(&event);
                            let keep_glow = promo.glow;
                            let clear_id = id.clone();
                            let on_clear = Callback::new(move |_| {
                                clear_spot.run((clear_id.clone(), false, keep_glow))
                            });
                            view! {
                                <SpotRow
                                    title=spot_title(&id, &event)
                                    when=spot_when(&event)
                                    place=spot_place(&event)
                                    ends=ends_label(&promo)
                                    badge="Highlighted"
                                    badge_class="approved"
                                    action="Clear highlight"
                                    class=class
                                    on_clear=on_clear
                                />
                            }
                        }
                    </For>
                </ul>
            </Show>
            <Show when=move || !glowing.with(Vec::is_empty)>
                <h4>"Glowing cards (any number)"</h4>
                <ul class="admin-list">
                    <For
                        each=move || glowing.get()
                        key=|(id, _, p): &(String, Option<Event>, cloud::Promotion)| format!("glow:{id}:{}", p.until)
                        let:row
                    >
                        {
                            let (id, event, promo) = row;
                            let class = spot_class(&event);
                            let keep_featured = promo.featured;
                            let clear_id = id.clone();
                            let on_clear = Callback::new(move |_| {
                                clear_spot.run((clear_id.clone(), keep_featured, false))
                            });
                            view! {
                                <SpotRow
                                    title=spot_title(&id, &event)
                                    when=spot_when(&event)
                                    place=spot_place(&event)
                                    ends=ends_label(&promo)
                                    badge="Glowing"
                                    badge_class="pending"
                                    action="Stop glow"
                                    class=class
                                    on_clear=on_clear
                                />
                            }
                        }
                    </For>
                </ul>
            </Show>
        </Show>
    }
}

/// "Until 2026-12-09" / "Ended …" / "No end date" for a paid spot.
fn ends_label(promo: &cloud::Promotion) -> String {
    if promo.until.is_empty() {
        "No end date".to_string()
    } else if promo.active(&bridge::today()) {
        format!("Until {}", promo.until)
    } else {
        format!("Ended {}", promo.until)
    }
}

fn spot_title(id: &str, event: &Option<Event>) -> String {
    event.as_ref().map(|e| e.title.clone()).unwrap_or_else(|| id.to_string())
}

fn spot_when(event: &Option<Event>) -> String {
    event.as_ref().map(when).unwrap_or_default()
}

fn spot_place(event: &Option<Event>) -> String {
    event
        .as_ref()
        .map(place)
        .unwrap_or_else(|| "Not in the feed (hidden, or no longer listed)".to_string())
}

fn spot_class(event: &Option<Event>) -> String {
    event
        .as_ref()
        .map(|e| format!("admin-item hit f-{}", crate::fam_of(e)))
        .unwrap_or_else(|| "admin-item".to_string())
}

/// One live paid spot, with a button that clears only that spot.
#[component]
fn SpotRow(
    title: String,
    when: String,
    place: String,
    ends: String,
    badge: &'static str,
    badge_class: &'static str,
    action: &'static str,
    class: String,
    on_clear: Callback<()>,
) -> impl IntoView {
    view! {
        <li class=class>
            <div class="admin-item-head">
                <strong>{title}</strong>
                {(!when.is_empty()).then(|| view! { <span class="when">{when}</span> })}
                <span class="place">{place}</span>
                <span class="place">{ends}</span>
                <span class=format!("status {badge_class}")>{badge}</span>
            </div>
            <div class="actions">
                <button class="ghost" on:click=move |_| on_clear.run(())>{action}</button>
            </div>
        </li>
    }
}

#[component]
fn EventRow(event: Event, open: RwSignal<Option<String>>, on_change: Callback<()>) -> impl IntoView {
    let ctx = ctx();
    let id = event.id.clone();
    let is_open = {
        let id = id.clone();
        Signal::derive(move || open.with(|o| o.as_deref() == Some(id.as_str())))
    };
    // Any number of events can glow at once (the banner and the highlighted card stay one each),
    // so the switch sits right in the list instead of only inside each event's editor.
    let id_for_glow = event.id.clone();
    let id_for_glow_set = event.id.clone();
    let glow_on = Signal::derive(move || ctx.promos.with(|m| m.get(&id_for_glow).is_some_and(|p| p.glow)));
    let set_glow = move |change: web_sys::Event| {
        let on = event_target_checked(&change);
        let id = id_for_glow_set.clone();
        let p = ctx.promos.get_untracked().get(&id).cloned().unwrap_or_default();
        // A glow started from here runs 7 days (a date that already passed can't be reused).
        let fresh = on && (p.until.is_empty() || !p.active(&bridge::today()));
        let ends = if fresh {
            Some(bridge::day_offset(7))
        } else if p.until.is_empty() {
            None
        } else {
            Some(p.until.clone())
        };
        let clip = if p.youtube.is_empty() { None } else { Some(p.youtube.clone()) };
        spawn_local(async move {
            match cloud::admin_set_promotion(ctx, &id, p.featured, on, ends.as_deref(), clip.as_deref()).await {
                Ok(()) => {
                    ctx.promos.set(cloud::promotions().await);
                    ctx.toast.set(Some(
                        if on {
                            "The card glows now: any number of events can glow at once."
                        } else {
                            "Glow stopped."
                        }
                        .into(),
                    ));
                }
                Err(e) => ctx.toast.set(Some(e.to_string())),
            }
        });
    };
    let ev = event.clone();
    view! {
        <li class=format!("admin-item hit f-{}", crate::fam_of(&event))>
            <div class="admin-item-head">
                <strong>{event.title.clone()}</strong>
                <span class="when">{when(&event)}</span>
                <span class="place">{format!("{} ({})", place(&event), event.source)}</span>
            </div>
            <label class="check glow-switch">
                <input
                    type="checkbox"
                    prop:checked=move || glow_on.get()
                    on:change=set_glow
                />
                "Glow (2 € per event, any number can glow)"
            </label>
            <Show when=move || is_open.get() fallback=move || {
                let id = id.clone();
                view! { <button class="ghost" on:click=move |_| open.set(Some(id.clone()))>"Edit"</button> }
            }>
                <EventEditor event=ev.clone() on_close=Callback::new(move |_| open.set(None)) on_saved=on_change />
            </Show>
        </li>
    }
}

/// The admin form for one event: every detail plus "hide for everyone". Saving stores an override that
/// everyone sees right away and that survives rescans.
#[component]
fn EventEditor(event: Event, on_close: Callback<()>, #[prop(optional)] on_saved: Option<Callback<()>>) -> impl IntoView {
    let ctx = ctx();
    let f = Fields::from_event(&event);
    // Hidden events are left out of the feed, so an event shown here is visible.
    let hidden = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let message = RwSignal::new(None::<String>);
    // Promotion: these three act at once, without Save (they live outside the event's own details).
    let ev = event.clone();
    let id_for_banner = event.id.clone();
    let id_for_promo = event.id.clone();
    let id_for_set = event.id.clone();
    let banner_on = Signal::derive(move || {
        ctx.banner.with(|b| b.as_ref().is_some_and(|b| b.active && b.event_id == id_for_banner))
    });
    let promo = Signal::derive(move || ctx.promos.with(|m| m.get(&id_for_promo).cloned().unwrap_or_default()));
    let until = RwSignal::new(promo.get_untracked().until.clone());
    let video = RwSignal::new(promo.get_untracked().youtube.clone());
    // The date and the video are stored with the spot, so keep the fields in step with what the
    // database has (clearing a spot drops the row, and with it both fields).
    Effect::new(move |_| {
        let p = promo.get();
        until.set(p.until.clone());
        video.set(p.youtube.clone());
    });
    let spot_on = Signal::derive(move || {
        let p = promo.get();
        p.featured || p.glow
    });
    let self_id = event.id.clone();
    let title_of = {
        let feed = ctx.feed;
        move |id: &str| {
            feed.with(|f| {
                f.as_ref()
                    .and_then(|f| f.events.iter().find(|e| e.id == id))
                    .map(|e| e.title.clone())
                    .unwrap_or_else(|| id.to_string())
            })
        }
    };
    // What the other paid spots hold: the three can sit on different events at the same time.
    let elsewhere = Memo::new(move |_| {
        let today = bridge::today();
        let mut parts = Vec::new();
        let mut highlighted: Vec<String> = ctx.promos.with(|m| {
            m.iter()
                .filter(|(id, p)| id.as_str() != self_id.as_str() && p.featured && p.active(&today))
                .map(|(id, _)| title_of(id))
                .collect()
        });
        if !highlighted.is_empty() {
            highlighted.sort();
            parts.push(format!("highlighted: {}", highlighted.join(", ")));
        }
        let banner = ctx.banner.with(|b| {
            b.clone()
                .filter(|b| b.active && !b.event_id.is_empty() && b.event_id != self_id)
                .map(|b| b.title)
        });
        if let Some(title) = banner {
            parts.push(format!("full-page banner: {title}"));
        }
        parts
    });
    let set_promo = Callback::new(move |(featured, glow, ends, clip): (bool, bool, String, String)| {
        let id = id_for_set.clone();
        spawn_local(async move {
            let ends = ends.trim().to_string();
            let ends = if ends.is_empty() { None } else { Some(ends) };
            let clip = clip.trim().to_string();
            let clip = if clip.is_empty() { None } else { Some(clip) };
            match cloud::admin_set_promotion(ctx, &id, featured, glow, ends.as_deref(), clip.as_deref()).await {
                Ok(()) => {
                    // The database also cleared any previous highlight, so reload every row rather
                    // than patching this one.
                    ctx.promos.set(cloud::promotions().await);
                    ctx.toast.set(Some(
                        if featured {
                            "Highlighted: it's at the top of the list now."
                        } else if glow {
                            "The card glows now."
                        } else {
                            "Promotion removed."
                        }
                        .into(),
                    ));
                }
                Err(e) => message.set(Some(e.to_string())),
            }
        });
    });
    let set_banner = Callback::new(move |on: bool| {
        let b = if on {
            cloud::Banner {
                title: ev.title.clone(),
                subtitle: format!("{} · {}", when(&ev), place(&ev)),
                image: ev.image.clone().unwrap_or_default(),
                url: ev.url.clone(),
                active: true,
                event_id: ev.id.clone(),
            }
        } else {
            let current = ctx.banner.get_untracked().unwrap_or_default();
            // Only the event that holds the banner can end it; another event's box is just off.
            if !current.active || current.event_id != ev.id {
                return;
            }
            cloud::Banner { active: false, event_id: String::new(), ..current }
        };
        spawn_local(async move {
            let preview = b.active;
            match cloud::save_banner(ctx, &b).await {
                Ok(()) => {
                    ctx.banner.set(Some(b));
                    ctx.promo_open.set(preview);
                    ctx.toast.set(Some(
                        if preview { "This event is the start-up banner now." } else { "Banner turned off." }.into(),
                    ));
                }
                Err(e) => message.set(Some(e.to_string())),
            }
        });
    });
    let save = move |_| {
        let data = match f.event_changes(&event) {
            Ok(d) => d,
            Err(p) => {
                message.set(Some(p.into()));
                return;
            }
        };
        let (id, hide) = (event.id.clone(), hidden.get_untracked());
        busy.set(true);
        spawn_local(async move {
            match cloud::save_override(ctx, &id, data, hide).await {
                Ok(()) => {
                    ctx.toast.set(Some(if hide { "Hidden for everyone." } else { "Saved. Everyone sees the new details now." }.into()));
                    after_change(ctx);
                    if let Some(cb) = on_saved {
                        cb.run(());
                    }
                    on_close.run(());
                }
                Err(e) => message.set(Some(e.to_string())),
            }
            busy.set(false);
        });
    };
    view! {
        <div class="form grid-form">
            <FieldsForm f=f />
            <label class="check wide">
                <input type="checkbox" prop:checked=move || hidden.get() on:change=move |ev| hidden.set(event_target_checked(&ev)) />
                "Hide this event for everyone"
            </label>
            <div class="wide promo-controls">
                <span class="field-label">"Promotion"</span>
                <label class="check">
                    <input
                        type="checkbox"
                        prop:checked=move || banner_on.get()
                        on:change=move |ev| set_banner.run(event_target_checked(&ev))
                    />
                    "Start-up banner: this event fills the screen when the site or app opens"
                </label>
                <label class="check">
                    <input
                        type="checkbox"
                        prop:checked=move || promo.get().featured
                        on:change=move |ev| {
                            let on = event_target_checked(&ev);
                            // A paid highlight runs for 7 days, so start the end date there.
                            let ends = if on && until.get_untracked().is_empty() {
                                let week = bridge::day_offset(7);
                                until.set(week.clone());
                                week
                            } else {
                                until.get_untracked()
                            };
                            set_promo.run((on, promo.get_untracked().glow, ends, video.get_untracked()));
                        }
                    />
                    "Highlighted: first in the list, in a card twice the size (7 days)"
                </label>
                <label class="check">
                    <input
                        type="checkbox"
                        prop:checked=move || promo.get().glow
                        on:change=move |ev| {
                            let on = event_target_checked(&ev);
                            set_promo.run((promo.get_untracked().featured, on, until.get_untracked(), video.get_untracked()));
                        }
                    />
                    "Glowing card (2 €)"
                </label>
                <label class="field">
                    <span>
                        {move || {
                            if spot_on.get() {
                                "Show until (optional, last day)"
                            } else {
                                "Show until (switch a spot on first)"
                            }
                        }}
                    </span>
                    <input
                        type="date"
                        disabled=move || !spot_on.get()
                        prop:value=move || until.get()
                        on:change=move |ev| {
                            let day = event_target_value(&ev);
                            until.set(day.clone());
                            let p = promo.get_untracked();
                            if p.featured || p.glow {
                                set_promo.run((p.featured, p.glow, day, video.get_untracked()));
                            }
                        }
                    />
                </label>
                <label class="field">
                    <span>
                        {move || {
                            if promo.get().featured {
                                "YouTube video (link or id, plays on the highlighted card)"
                            } else {
                                "YouTube video (switch Highlighted on first)"
                            }
                        }}
                    </span>
                    <input
                        type="text"
                        placeholder="https://www.youtube.com/watch?v=…"
                        disabled=move || !promo.get().featured
                        prop:value=move || video.get()
                        on:change=move |ev| {
                            let link = event_target_value(&ev);
                            video.set(link.clone());
                            let p = promo.get_untracked();
                            if p.featured {
                                set_promo.run((p.featured, p.glow, until.get_untracked(), link));
                            }
                        }
                    />
                </label>
                {move || {
                    let link = video.get();
                    (promo.get().featured && !link.trim().is_empty())
                        .then(|| {
                            view! {
                                <p class="hint wide">
                                    {if crate::youtube_id(&link).is_some() {
                                        "Video found: it plays under the flyer on the highlighted card."
                                    } else {
                                        "That link isn't a YouTube video I recognise: paste the full watch link or the 11-character id."
                                    }}
                                </p>
                            }
                        })
                }}
                <p class="hint wide">
                    "These four apply immediately, without Save. A paid spot runs 7 days: switching Highlighted on fills in the end date 7 days ahead, which you can change or clear. Any number of events can be highlighted or glow at the same time, each with its own end date; only the full-page banner is one event."
                </p>
                <Show when=move || !elsewhere.with(Vec::is_empty)>
                    <p class="hint wide">
                        {move || format!("Live on other events right now — {}. This event can hold a spot alongside them.", elsewhere.get().join("; "))}
                    </p>
                </Show>
            </div>
        </div>
        {move || message.get().map(|m| view! { <p class="form-msg" role="status">{m}</p> })}
        <div class="actions">
            <button class="button" disabled=move || busy.get() on:click=save>{move || if busy.get() { "Saving…" } else { "Save" }}</button>
            <button class="ghost" on:click=move |_| on_close.run(())>"Cancel"</button>
        </div>
    }
}

/// "Edit" on event cards and event pages. Only the admin sees it.
#[component]
pub fn EditButton(id: String) -> impl IntoView {
    let ctx = ctx();
    view! {
        <Show when=move || ctx.is_admin.get()>
            {
                let id = id.clone();
                view! {
                    <button class="ghost admin-edit" title="Edit this event (admin)" on:click=move |_| ctx.dialog.set(Dialog::EditEvent(id.clone()))>
                        "Edit"
                    </button>
                }
            }
        </Show>
    }
}

/// The admin edit form in a dialog, opened from an event card or page.
#[component]
pub fn EditEventDialog(id: String) -> impl IntoView {
    let ctx = ctx();
    let event = ctx.feed.with_untracked(|f| f.as_ref().and_then(|f| f.events.iter().find(|e| e.id == id).cloned()));
    let close = Callback::new(move |_| ctx.dialog.set(Dialog::None));
    view! {
        <DialogShell title="Edit event">
            {match event {
                _ if !ctx.is_admin.get_untracked() => view! { <p class="hint">"Only the site's admin can edit events."</p> }.into_any(),
                None => view! { <p class="hint">"This event is no longer in the list, so it can't be edited."</p> }.into_any(),
                Some(e) => view! {
                    <p class="hint">{format!("From {}. Your changes show for everyone right away and survive rescans.", e.source)}</p>
                    <EventEditor event=e on_close=close />
                }.into_any(),
            }}
        </DialogShell>
    }
}
