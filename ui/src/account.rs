//! Account dialog (sign in / create account, profile, public calendar, admin review), the
//! "Submit an event" form, and the read-only view of someone's shared calendar.
use crate::{bridge, cloud, ctx, place, when, Ctx, Dialog};
use leptos::{prelude::*, task::spawn_local};
use rave_core::{Event, FAMILIES, GENRES};
use serde_json::{json, Value};

#[component]
fn DialogShell(title: &'static str, children: Children) -> impl IntoView {
    let ctx = ctx();
    let close = move || ctx.dialog.set(Dialog::None);
    view! {
        <div class="sheet-backdrop" on:click=move |_| close()>
            <article class="sheet dialog f-trance" role="dialog" aria-modal="true" aria-label=title on:click=|ev| ev.stop_propagation()>
                <button class="icon close" aria-label="Close" on:click=move |_| close()>"✕"</button>
                <section>
                    <h2 class="dialog-title">{title}</h2>
                    {children()}
                </section>
            </article>
        </div>
    }
}

#[component]
pub fn AccountDialog() -> impl IntoView {
    let ctx = ctx();
    view! {
        <DialogShell title="Your account">
            {move || if ctx.session.with(Option::is_some) { view! { <SignedIn /> }.into_any() } else { view! { <SignInForm /> }.into_any() }}
        </DialogShell>
    }
}

#[component]
fn SignInForm() -> impl IntoView {
    let ctx = ctx();
    let creating = RwSignal::new(false);
    let email = RwSignal::new(String::new());
    let password = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let message = RwSignal::new(None::<String>);
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let (e, p) = (email.get_untracked().trim().to_string(), password.get_untracked());
        if p.chars().count() < 8 && creating.get_untracked() {
            message.set(Some("Use at least 8 characters for the password.".into()));
            return;
        }
        busy.set(true);
        message.set(None);
        spawn_local(async move {
            let result = if creating.get_untracked() {
                cloud::sign_up(ctx, &e, &p).await.map(|s| s.is_some())
            } else {
                cloud::sign_in(ctx, &e, &p).await.map(|_| true)
            };
            busy.set(false);
            match result {
                Ok(true) => ctx.toast.set(Some("Signed in. Your calendar and alerts now sync across devices.".into())),
                Ok(false) => message.set(Some(format!("Almost there: confirm the link we sent to {e}, then sign in here."))),
                Err(err) => message.set(Some(err.to_string())),
            }
        });
    };
    view! {
        <p class="hint">
            "Sign in to keep your calendar, followed artists and alerts on every device, see how many people are going, share your calendar and submit events."
        </p>
        <div class="theme-switch inline" role="group" aria-label="Sign in or create an account">
            <button aria-pressed=move || (!creating.get()).to_string() on:click=move |_| creating.set(false)>"Sign in"</button>
            <button aria-pressed=move || creating.get().to_string() on:click=move |_| creating.set(true)>"Create account"</button>
        </div>
        <form class="form" on:submit=submit>
            <label class="field">
                <span>"Email"</span>
                <input type="email" required autocomplete="email" prop:value=move || email.get() on:input=move |ev| email.set(event_target_value(&ev)) />
            </label>
            <label class="field">
                <span>"Password"</span>
                <input
                    type="password"
                    required
                    minlength="8"
                    autocomplete=move || if creating.get() { "new-password" } else { "current-password" }
                    prop:value=move || password.get()
                    on:input=move |ev| password.set(event_target_value(&ev))
                />
            </label>
            {move || message.get().map(|m| view! { <p class="form-msg" role="status">{m}</p> })}
            <button class="button" type="submit" disabled=move || busy.get()>
                {move || match (busy.get(), creating.get()) {
                    (true, _) => "One moment…",
                    (false, true) => "Create account",
                    (false, false) => "Sign in",
                }}
            </button>
        </form>
    }
}

#[component]
fn SignedIn() -> impl IntoView {
    let ctx = ctx();
    let email = ctx.session.with_untracked(|s| s.as_ref().map(|s| s.email.clone()).unwrap_or_default());
    let user_id = ctx.session.with_untracked(|s| s.as_ref().map(|s| s.user_id.clone()).unwrap_or_default());
    let name = RwSignal::new(String::new());
    let public = RwSignal::new(false);
    let admin = RwSignal::new(false);
    let mine = RwSignal::new(Vec::<cloud::MySubmission>::new());
    spawn_local(async move {
        if let Ok(p) = cloud::profile(ctx).await {
            name.set(p.name);
            public.set(p.calendar_public);
            admin.set(p.is_admin);
        }
        mine.set(cloud::my_submissions(ctx).await);
    });
    let save = move |_| {
        spawn_local(async move {
            match cloud::save_profile(ctx, &name.get_untracked(), public.get_untracked()).await {
                Ok(()) => ctx.toast.set(Some("Profile saved.".into())),
                Err(e) => ctx.toast.set(Some(e.to_string())),
            }
        })
    };
    let link = format!("{}#calendar={}", bridge::site_url(), user_id);
    let share_link = {
        let link = link.clone();
        move |_| {
            let link = link.clone();
            spawn_local(async move {
                if let Some(m) = bridge::share("My G-RaveON calendar", &link).await {
                    ctx.toast.set(Some(m.into()));
                }
            })
        }
    };
    view! {
        <p class="hint">"Signed in as " <strong>{email}</strong> ". Your calendar, followed artists and alerts sync automatically."</p>
        <div class="form">
            <label class="field">
                <span>"Display name (shown on your shared calendar)"</span>
                <input type="text" maxlength="40" prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev)) />
            </label>
            <label class="check">
                <input type="checkbox" prop:checked=move || public.get() on:change=move |ev| public.set(event_target_checked(&ev)) />
                "Let anyone with the link see the events in my calendar"
            </label>
            <div class="actions">
                <button class="button" on:click=save>"Save profile"</button>
                <Show when=move || public.get()>
                    <button class="ghost" on:click=share_link.clone()>"Share my calendar"</button>
                </Show>
            </div>
        </div>
        <Show when=move || !mine.with(Vec::is_empty)>
            <h3>"Your submitted events"</h3>
            <ul class="plain-list">
                {move || mine.get().into_iter().map(|s| view! {
                    <li><strong>{s.title}</strong> " " <span class=format!("status {}", s.status)>{s.status.clone()}</span> <span class="place">{s.start_at.replace('T', " ")}</span></li>
                }).collect_view()}
            </ul>
        </Show>
        <Show when=move || admin.get()>
            <Review />
        </Show>
        <div class="actions">
            <button class="ghost" on:click=move |_| spawn_local(async move {
                ctx.toast.set(Some("Syncing…".into()));
                let msg = match cloud::sync_now(ctx).await {
                    Ok(m) => m,
                    Err(e) => format!("Sync failed: {e}"),
                };
                ctx.toast.set(Some(msg));
            })>"Sync now"</button>
            <button class="ghost" on:click=move |_| { ctx.dialog.set(Dialog::Submit); }>"Submit an event"</button>
            <button class="ghost" on:click=move |_| spawn_local(async move { cloud::sign_out(ctx).await; ctx.toast.set(Some("Signed out. Your data stays on this device.".into())); })>"Sign out"</button>
        </div>
    }
}

/// Admin: approve or reject organiser submissions. Approved ones are published with the next scan.
#[component]
fn Review() -> impl IntoView {
    let ctx = ctx();
    let items = RwSignal::new(Vec::<Value>::new());
    let load = move || spawn_local(async move { items.set(cloud::pending(ctx).await) });
    load();
    let decide = move |id: i64, approve: bool| {
        spawn_local(async move {
            match cloud::review(ctx, id, approve).await {
                Ok(()) => {
                    ctx.toast.set(Some(if approve { "Approved. It goes live with the next scan (within 12 hours)." } else { "Rejected." }.into()));
                    items.update(|v| v.retain(|r| r["id"].as_i64() != Some(id)));
                }
                Err(e) => ctx.toast.set(Some(e.to_string())),
            }
        })
    };
    view! {
        <h3>"Submissions to review"</h3>
        <Show when=move || !items.with(Vec::is_empty) fallback=|| view! { <p class="hint">"Nothing waiting for review."</p> }>
            <ul class="plain-list review">
                {move || items.get().into_iter().map(|r| {
                    let id = r["id"].as_i64().unwrap_or_default();
                    let s = |k: &str| r[k].as_str().unwrap_or_default().to_string();
                    let genres = r["genres"].as_array().map(|g| g.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default();
                    view! {
                        <li>
                            <strong>{s("title")}</strong>
                            <span>{format!("{}, {} – {}", s("kind"), s("start_at").replace('T', " "), s("end_at").replace('T', " "))}</span>
                            <span>{format!("{}, {}, {}", s("venue"), s("city"), s("country"))}</span>
                            <span>{genres}</span>
                            <span class="place">{s("url")}</span>
                            <span class="place">{format!("Contact: {}", s("contact"))}</span>
                            <div class="actions">
                                <button class="button" on:click=move |_| decide(id, true)>"Approve"</button>
                                <button class="ghost" on:click=move |_| decide(id, false)>"Reject"</button>
                            </div>
                        </li>
                    }
                }).collect_view()}
            </ul>
        </Show>
    }
}

#[component]
pub fn SubmitDialog() -> impl IntoView {
    let ctx = ctx();
    view! {
        <DialogShell title="Submit an event">
            {move || if ctx.session.with(Option::is_some) {
                view! { <SubmitForm /> }.into_any()
            } else {
                view! {
                    <p class="hint">"Organisers and promoters can add their techno, house, trance and psytrance events. Please sign in first, so we can reach you if something needs fixing."</p>
                    <button class="button" on:click=move |_| ctx.dialog.set(Dialog::Account)>"Sign in or create an account"</button>
                }.into_any()
            }}
        </DialogShell>
    }
}

#[component]
fn SubmitForm() -> impl IntoView {
    let ctx = ctx();
    let f = |init: &str| RwSignal::new(init.to_string());
    let (title, kind, start_d, start_t, end_d, end_t) = (f(""), f("Party"), f(""), f("23:00"), f(""), f("06:00"));
    let (venue, city, country, url, image, lineup, info, fee, contact) = (f(""), f(""), f(""), f(""), f(""), f(""), f(""), f(""), f(""));
    let genres = RwSignal::new(Vec::<String>::new());
    let busy = RwSignal::new(false);
    let message = RwSignal::new(None::<String>);
    let sent = RwSignal::new(false);

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let g = genres.get_untracked();
        let start_at = format!("{}T{}", start_d.get_untracked(), start_t.get_untracked());
        let end_at = (!end_d.get_untracked().is_empty()).then(|| format!("{}T{}", end_d.get_untracked(), end_t.get_untracked()));
        let opt = |s: RwSignal<String>| Some(s.get_untracked().trim().to_string()).filter(|v| !v.is_empty());
        let bad_link = [opt(url), opt(image)].into_iter().flatten().any(|u| !(u.starts_with("https://") || u.starts_with("http://")));
        let problem = if g.is_empty() {
            Some("Pick at least one genre.")
        } else if bad_link {
            Some("Links must start with https://")
        } else if end_at.as_ref().is_some_and(|e| *e < start_at) {
            Some("The end must be after the start.")
        } else {
            None
        };
        if let Some(p) = problem {
            message.set(Some(p.into()));
            return;
        }
        let Some(start_utc) = bridge::local_to_utc(&start_at) else {
            message.set(Some("Please enter a valid start date and time.".into()));
            return;
        };
        let row = json!({
            "title": title.get_untracked().trim(), "kind": kind.get_untracked(), "start_at": start_at, "end_at": end_at,
            "start_utc": start_utc, "venue": venue.get_untracked().trim(), "city": city.get_untracked().trim(),
            "country": country.get_untracked().trim(), "genres": g, "url": opt(url), "image": opt(image),
            "lineup": opt(lineup), "info": opt(info), "fee": opt(fee), "contact": opt(contact),
        });
        busy.set(true);
        message.set(None);
        spawn_local(async move {
            match cloud::submit(ctx, row).await {
                Ok(()) => sent.set(true),
                Err(e) => message.set(Some(e.to_string())),
            }
            busy.set(false);
        });
    };

    let text = |label: &'static str, sig: RwSignal<String>, required: bool, max: &'static str| {
        view! {
            <label class="field">
                <span>{label}</span>
                <input type="text" required=required maxlength=max prop:value=move || sig.get() on:input=move |ev| sig.set(event_target_value(&ev)) />
            </label>
        }
    };
    let area = |label: &'static str, sig: RwSignal<String>, max: &'static str| {
        view! {
            <label class="field wide">
                <span>{label}</span>
                <textarea rows="4" maxlength=max prop:value=move || sig.get() on:input=move |ev| sig.set(event_target_value(&ev))></textarea>
            </label>
        }
    };

    view! {
        <Show
            when=move || !sent.get()
            fallback=|| view! { <p class="form-msg ok">"Thanks! Your event is waiting for review. Once approved it appears for everyone with the next scan (within 12 hours). You can follow its status under Your account."</p> }
        >
            <form class="form grid-form" on:submit=submit>
                {text("Event name", title, true, "200")}
                <label class="field">
                    <span>"Type"</span>
                    <select on:change=move |ev| kind.set(event_target_value(&ev))>
                        <option value="Party">"Party"</option>
                        <option value="Festival">"Festival"</option>
                    </select>
                </label>
                <label class="field"><span>"Starts (date)"</span><input type="date" required prop:value=move || start_d.get() on:input=move |ev| start_d.set(event_target_value(&ev)) /></label>
                <label class="field"><span>"Starts (time)"</span><input type="time" required prop:value=move || start_t.get() on:input=move |ev| start_t.set(event_target_value(&ev)) /></label>
                <label class="field"><span>"Ends (date)"</span><input type="date" prop:value=move || end_d.get() on:input=move |ev| end_d.set(event_target_value(&ev)) /></label>
                <label class="field"><span>"Ends (time)"</span><input type="time" prop:value=move || end_t.get() on:input=move |ev| end_t.set(event_target_value(&ev)) /></label>
                {text("Venue and address", venue, true, "200")}
                {text("City", city, true, "100")}
                {text("Country", country, true, "100")}
                {text("Entry fee", fee, false, "120")}
                <fieldset class="field wide">
                    <legend>"Genres"</legend>
                    <div class="families">
                        {FAMILIES.into_iter().map(|fam| view! {
                            <div class="family">
                                {GENRES.iter().filter(|(_, f, _)| *f == fam).map(|(g, ..)| {
                                    let g = *g;
                                    let on = move || genres.with(|x| x.iter().any(|y| y == g));
                                    view! {
                                        <button type="button" class=format!("chip f-{}", fam.to_lowercase()) aria-pressed=move || on().to_string()
                                            on:click=move |_| genres.update(|x| if let Some(i) = x.iter().position(|y| y == g) { x.remove(i); } else { x.push(g.to_string()); })>
                                            {g}
                                        </button>
                                    }
                                }).collect_view()}
                            </div>
                        }).collect_view()}
                    </div>
                </fieldset>
                {text("Event or ticket link (https://…)", url, false, "500")}
                {text("Flyer image link (https://…)", image, false, "500")}
                {area("Line-up (one artist per line)", lineup, "2000")}
                {area("Description", info, "3000")}
                {text("Contact for us (email or phone, never shown publicly)", contact, false, "200")}
                {move || message.get().map(|m| view! { <p class="form-msg wide" role="status">{m}</p> })}
                <div class="actions wide">
                    <button class="button" type="submit" disabled=move || busy.get()>{move || if busy.get() { "Sending…" } else { "Submit for review" }}</button>
                </div>
            </form>
        </Show>
    }
}

/// Read-only view of a calendar someone shared (`#calendar=<id>`).
#[component]
pub fn SharedCalendar(user_id: String) -> impl IntoView {
    let ctx: Ctx = ctx();
    let data = RwSignal::new(None::<Option<(String, Vec<Event>)>>);
    spawn_local(async move {
        let got = cloud::public_calendar(&user_id).await;
        if let Some((_, events)) = &got {
            ctx.extra.set(events.clone());
        }
        data.set(Some(got));
    });
    let today = bridge::today();
    view! {
        <div class="sheet-backdrop" on:click=move |_| bridge::clear_and_close()>
            <article class="sheet dialog f-psytrance" role="dialog" aria-modal="true" aria-label="Shared calendar" on:click=|ev| ev.stop_propagation()>
                <button class="icon close" aria-label="Close" on:click=move |_| bridge::clear_and_close()>"✕"</button>
                <section>
                    {move || match data.get() {
                        None => view! { <p class="hint">"Loading calendar…"</p> }.into_any(),
                        Some(None) => view! { <h2 class="dialog-title">"Calendar not available"</h2><p class="hint">"This calendar is private or the link is wrong."</p> }.into_any(),
                        Some(Some((name, events))) => {
                            let upcoming: Vec<Event> = events.into_iter().filter(|e| !crate::ended(e, &today)).collect();
                            view! {
                                <h2 class="dialog-title">{format!("{name}'s calendar")}</h2>
                                <Show when={let n = upcoming.len(); move || n == 0}>
                                    <p class="hint">"No upcoming events saved."</p>
                                </Show>
                                <ul class="hit-list">
                                    {upcoming.into_iter().map(|e| view! {
                                        <li class=format!("hit f-{}", crate::fam_of(&e))>
                                            <a href=bridge::event_href(&e.id)>
                                                <strong>{e.title.clone()}</strong>
                                                <span class="when">{when(&e)}</span>
                                                <span class="place">{place(&e)}</span>
                                            </a>
                                        </li>
                                    }).collect_view()}
                                </ul>
                            }.into_any()
                        }
                    }}
                </section>
            </article>
        </div>
    }
}
