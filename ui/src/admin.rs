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
        </div>
        {move || match section.get() {
            Section::Pending => view! { <Submissions statuses=&["pending"] /> }.into_any(),
            Section::Reviewed => view! { <Submissions statuses=&["approved", "rejected"] /> }.into_any(),
            Section::AddEvent => view! { <AddEvent /> }.into_any(),
            Section::Events => view! { <EventsEditor /> }.into_any(),
            Section::Banner => view! { <BannerSection /> }.into_any(),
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
    let promoted = Memo::new(move |_| {
        let promos = ctx.promos.get();
        let mut list: Vec<(Event, cloud::Promotion)> = ctx
            .feed
            .with(|f| {
                f.as_ref()
                    .map(|f| {
                        f.events
                            .iter()
                            .filter_map(|e| promos.get(&e.id).map(|p| (e.clone(), *p)))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
            });
        list.sort_by(|a, b| {
            (!a.1.featured, &a.0.start).cmp(&(!b.1.featured, &b.0.start))
        });
        list
    });
    let clear = Callback::new(move |id: String| {
        spawn_local(async move {
            match cloud::admin_set_promotion(ctx, &id, false, false).await {
                Ok(()) => {
                    ctx.promos.update(|m| {
                        m.remove(&id);
                    });
                    ctx.toast.set(Some("Spot cleared: the event is back to normal.".into()));
                }
                Err(e) => ctx.toast.set(Some(e.to_string())),
            }
        });
    });
    view! {
        <h3>"Promoted events"</h3>
        <Show
            when=move || !promoted.with(|p| p.is_empty())
            fallback=|| view! { <p class="empty">"No highlighted or glowing events right now."</p> }
        >
            <ul class="admin-list">
                <For each=move || promoted.get() key=|(e, p): &(Event, cloud::Promotion)| format!("{}:{}{}", e.id, p.featured, p.glow) let:row>
                    {
                        let (event, promo) = row;
                        let id = event.id.clone();
                        view! {
                            <li class=format!("admin-item hit f-{}", crate::fam_of(&event))>
                                <div class="admin-item-head">
                                    <strong>{event.title.clone()}</strong>
                                    <span class="when">{when(&event)}</span>
                                    <span class="place">{place(&event)}</span>
                                    {promo.featured.then(|| view! { <span class="status approved">"Highlighted"</span> })}
                                    {promo.glow.then(|| view! { <span class="status pending">"Glowing"</span> })}
                                </div>
                                <div class="actions">
                                    <button class="ghost" on:click=move |_| clear.run(id.clone())>"Clear spotlight"</button>
                                </div>
                            </li>
                        }
                    }
                </For>
            </ul>
        </Show>
    }
}

#[component]
fn EventRow(event: Event, open: RwSignal<Option<String>>, on_change: Callback<()>) -> impl IntoView {
    let id = event.id.clone();
    let is_open = {
        let id = id.clone();
        Signal::derive(move || open.with(|o| o.as_deref() == Some(id.as_str())))
    };
    let ev = event.clone();
    view! {
        <li class=format!("admin-item hit f-{}", crate::fam_of(&event))>
            <div class="admin-item-head">
                <strong>{event.title.clone()}</strong>
                <span class="when">{when(&event)}</span>
                <span class="place">{format!("{} ({})", place(&event), event.source)}</span>
            </div>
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
    let promo = Signal::derive(move || ctx.promos.with(|m| m.get(&id_for_promo).copied().unwrap_or_default()));
    let set_promo = Callback::new(move |(featured, glow): (bool, bool)| {
        let id = id_for_set.clone();
        spawn_local(async move {
            match cloud::admin_set_promotion(ctx, &id, featured, glow).await {
                Ok(()) => {
                    ctx.promos.update(|m| {
                        if featured || glow {
                            m.insert(id.clone(), cloud::Promotion { featured, glow });
                        } else {
                            m.remove(&id);
                        }
                    });
                    ctx.toast.set(Some(
                        if featured {
                            "Highlighted: it's first in the list now."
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
            let mut b = ctx.banner.get_untracked().unwrap_or_default();
            b.active = false;
            if b.event_id == ev.id {
                b.event_id.clear();
            }
            b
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
                            set_promo.run((on, promo.get_untracked().glow));
                        }
                    />
                    "Highlighted: first in the list, in a card twice the size"
                </label>
                <label class="check">
                    <input
                        type="checkbox"
                        prop:checked=move || promo.get().glow
                        on:change=move |ev| {
                            let on = event_target_checked(&ev);
                            set_promo.run((promo.get_untracked().featured, on));
                        }
                    />
                    "Glowing card"
                </label>
                <p class="hint">"These three apply immediately, without Save. Only one event is highlighted at a time."</p>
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
