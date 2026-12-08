//! Account dialog (sign in / create account, profile, public calendar), the shared event form
//! (24-hour times) used by "Submit an event" and the admin editors, and the shared-calendar view.
use crate::{bridge, cloud, ctx, place, when, Ctx, Dialog};
use leptos::{prelude::*, task::spawn_local};
use rave_core::{family_of, Event, FAMILIES, GENRES};
use serde_json::{json, Value};

#[component]
pub fn DialogShell(title: &'static str, children: Children) -> impl IntoView {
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
    let mine = RwSignal::new(Vec::<cloud::MySubmission>::new());
    spawn_local(async move {
        if let Ok(p) = cloud::profile(ctx).await {
            name.set(p.name);
            public.set(p.calendar_public);
            ctx.is_admin.set(p.is_admin);
        }
        mine.set(cloud::my_submissions(ctx).await);
    });
    let reload_mine = Callback::new(move |_: ()| {
        spawn_local(async move { mine.set(cloud::my_submissions(ctx).await) });
    });
    let save = move |_| {
        spawn_local(async move {
            match cloud::save_profile(ctx, &name.get_untracked(), public.get_untracked()).await {
                Ok(()) => ctx.toast.set(Some("Profile saved.".into())),
                Err(e) => ctx.toast.set(Some(e.to_string())),
            }
        })
    };
    let sub_link = RwSignal::new(None::<String>);
    let sub_busy = RwSignal::new(false);
    let publish = move |_| {
        sub_busy.set(true);
        let events: Vec<Event> = ctx.saved.get_untracked().into_iter().map(|s| s.event).collect();
        spawn_local(async move {
            let ics = crate::sheet::ics_text(&events);
            match cloud::publish_calendar(ctx, &ics).await {
                Ok(url) => {
                    sub_link.set(Some(url));
                    ctx.toast.set(Some("Calendar published. Subscribe from the link below.".into()));
                }
                Err(e) => ctx.toast.set(Some(e.to_string())),
            }
            sub_busy.set(false);
        });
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
    let sync_now = move |_| {
        spawn_local(async move {
            ctx.toast.set(Some("Syncing…".into()));
            let msg = match cloud::sync_now(ctx).await {
                Ok(m) => m,
                Err(e) => format!("Sync failed: {e}"),
            };
            ctx.toast.set(Some(msg));
        })
    };
    view! {
        <p class="hint">"Signed in as " <strong>{email}</strong> ". Your calendar, followed artists and alerts sync automatically."</p>
        <Show when=move || ctx.is_admin.get()>
            <a class="button admin-link" href="#admin" on:click=move |_| ctx.dialog.set(Dialog::None)>
                {move || match ctx.pending.get() {
                    0 => "Open admin page".to_string(),
                    n => format!("Open admin page ({n} waiting)"),
                }}
            </a>
        </Show>
        {move || {
            ctx.session.with(|s| {
                s.as_ref()
                    .map(|s| {
                        let uid = s.user_id.clone();
                        view! {
                            <p class="hint">
                                "Your public page lists the events you had approved: "
                                <a class="link" href=format!("#organiser={uid}") on:click=move |_| ctx.dialog.set(Dialog::None)>
                                    {format!("#organiser={uid}")}
                                </a>
                            </p>
                        }
                    })
            })
        }}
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
        <Show when=move || public.get()>
            <div class="form">
                <h3>"Subscribe in your calendar app"</h3>
                <p class="hint">
                    "Publish the events in your calendar as a file, then subscribe to the link in Google Calendar, Apple Calendar or Outlook. Press the button again after you add or remove events."
                </p>
                <div class="actions">
                    <button class="ghost" disabled=move || sub_busy.get() on:click=publish>
                        {move || if sub_busy.get() { "Publishing…" } else { "Publish / update my calendar" }}
                    </button>
                </div>
                {move || {
                    sub_link
                        .get()
                        .map(|u| {
                            let webcal = u.replacen("https://", "webcal://", 1);
                            view! {
                                <p class="place">
                                    <a class="link" href=webcal>"Subscribe (webcal)"</a>
                                    <code class="sub-link">{u.clone()}</code>
                                </p>
                            }
                        })
                }}
            </div>
        </Show>
        <Show when=move || !mine.with(Vec::is_empty)>
            <h3>"Your submitted events"</h3>
            <p class="hint">
                "You can correct the details of anything you sent. An edit goes back to my review before it shows for everyone again."
            </p>
            <ul class="plain-list">
                {move || {
                    mine.get()
                        .into_iter()
                        .map(|s| view! { <MySubmissionRow sub=s on_change=reload_mine /> })
                        .collect_view()
                }}
            </ul>
        </Show>
        <div class="actions">
            <button class="ghost" on:click=sync_now>"Sync now"</button>
            <button class="ghost" on:click=move |_| { ctx.dialog.set(Dialog::Submit); }>"Submit an event"</button>
            <button class="ghost" on:click=move |_| spawn_local(async move { cloud::sign_out(ctx).await; ctx.is_admin.set(false); ctx.toast.set(Some("Signed out. Your data stays on this device.".into())); })>"Sign out"</button>
        </div>
    }
}

// ---- The event form: submissions and admin edits ----

/// Editable event fields. Times are "HH:MM" (24-hour), dates "YYYY-MM-DD", both in the venue's local time.
#[derive(Clone, Copy)]
pub struct Fields {
    pub title: RwSignal<String>,
    pub kind: RwSignal<String>,
    pub start_d: RwSignal<String>,
    pub start_t: RwSignal<String>,
    pub end_d: RwSignal<String>,
    pub end_t: RwSignal<String>,
    pub venue: RwSignal<String>,
    pub city: RwSignal<String>,
    pub country: RwSignal<String>,
    pub url: RwSignal<String>,
    pub image: RwSignal<String>,
    pub lineup: RwSignal<String>,
    pub info: RwSignal<String>,
    pub fee: RwSignal<String>,
    pub contact: RwSignal<String>,
    pub genres: RwSignal<Vec<String>>,
}

fn split_wall(wall: &str) -> (String, String) {
    (wall.get(..10).unwrap_or_default().to_string(), wall.get(11..16).unwrap_or_default().to_string())
}

/// Moves a UTC instant by however much the venue's wall time moved (keeps the venue's time zone).
fn shift_utc(old_utc: &str, old_wall: &str, new_wall: &str) -> String {
    if old_wall == new_wall {
        return old_utc.to_string();
    }
    let at = |w: &str| bridge::epoch_ms(&format!("{w}:00Z"));
    let old = bridge::epoch_ms(old_utc);
    let moved = at(new_wall) - at(old_wall);
    if old.is_nan() || moved.is_nan() { format!("{new_wall}:00Z") } else { bridge::iso(old + moved) }
}

impl Fields {
    fn make(values: [&str; 15], genres: Vec<String>) -> Self {
        let s = |i: usize| RwSignal::new(values[i].to_string());
        Self {
            title: s(0),
            kind: s(1),
            start_d: s(2),
            start_t: s(3),
            end_d: s(4),
            end_t: s(5),
            venue: s(6),
            city: s(7),
            country: s(8),
            url: s(9),
            image: s(10),
            lineup: s(11),
            info: s(12),
            fee: s(13),
            contact: s(14),
            genres: RwSignal::new(genres),
        }
    }

    pub fn blank() -> Self {
        Self::make(["", "Party", "", "23:00", "", "06:00", "", "", "", "", "", "", "", "", ""], Vec::new())
    }

    pub fn from_event(e: &Event) -> Self {
        let (sd, st) = split_wall(&e.start);
        let (ed, et) = e.end.as_deref().map(split_wall).unwrap_or_default();
        let kind = if e.kind == rave_core::Kind::Festival { "Festival" } else { "Party" };
        let image = e.image.clone().unwrap_or_default();
        Self::make(
            [&e.title, kind, &sd, &st, &ed, &et, &e.venue, &e.city, &e.country, &e.url, &image, &e.lineup, &e.info, &e.fee, ""],
            e.genres.clone(),
        )
    }

    pub fn from_row(r: &Value) -> Self {
        let s = |k: &str| r[k].as_str().unwrap_or_default().to_string();
        let (sd, st) = split_wall(&s("start_at"));
        let (ed, et) = split_wall(&s("end_at"));
        let genres = r["genres"].as_array().into_iter().flatten().filter_map(|g| g.as_str().map(String::from)).collect();
        Self::make(
            [&s("title"), &s("kind"), &sd, &st, &ed, &et, &s("venue"), &s("city"), &s("country"), &s("url"), &s("image"), &s("lineup"), &s("info"), &s("fee"), &s("contact")],
            genres,
        )
    }

    /// Validated (start, end) wall times, or what is wrong.
    fn times(&self) -> Result<(String, Option<String>), &'static str> {
        let opt = |s: RwSignal<String>| Some(s.get_untracked().trim().to_string()).filter(|v| !v.is_empty());
        if self.title.get_untracked().trim().chars().count() < 3 {
            return Err("Give the event a name.");
        }
        if self.start_d.get_untracked().len() != 10 || self.start_t.get_untracked().len() != 5 {
            return Err("Pick the start date and time.");
        }
        if [self.venue, self.city, self.country].iter().any(|s| s.get_untracked().trim().is_empty()) {
            return Err("Fill in the venue, city and country.");
        }
        if self.genres.with_untracked(Vec::is_empty) {
            return Err("Pick at least one genre.");
        }
        if [opt(self.url), opt(self.image)].into_iter().flatten().any(|u| !(u.starts_with("https://") || u.starts_with("http://"))) {
            return Err("Links must start with https://");
        }
        let start = format!("{}T{}", self.start_d.get_untracked(), self.start_t.get_untracked());
        let end = opt(self.end_d).map(|d| format!("{d}T{}", self.end_t.get_untracked()));
        if end.as_ref().is_some_and(|e| *e < start) {
            return Err("The end must be after the start.");
        }
        Ok((start, end))
    }

    fn common(&self, start: &str, end: &Option<String>) -> serde_json::Map<String, Value> {
        let t = |s: RwSignal<String>| s.get_untracked().trim().to_string();
        let mut m = serde_json::Map::new();
        for (k, v) in [("title", t(self.title)), ("kind", t(self.kind)), ("venue", t(self.venue)), ("city", t(self.city)),
            ("country", t(self.country)), ("url", t(self.url)), ("image", t(self.image)), ("lineup", t(self.lineup)),
            ("info", t(self.info)), ("fee", t(self.fee))]
        {
            m.insert(k.into(), json!(v));
        }
        m.insert("genres".into(), json!(self.genres.get_untracked()));
        m.insert("start".into(), json!(start));
        m.insert("end".into(), json!(end));
        m
    }

    /// A new submission (times read in the submitter's own time zone).
    pub fn submission(&self) -> Result<Value, &'static str> {
        let (start, end) = self.times()?;
        let start_utc = bridge::local_to_utc(&start).ok_or("Pick a valid start date and time.")?;
        let mut m = self.common(&start, &end);
        m.remove("start");
        m.remove("end");
        m.insert("start_at".into(), json!(start));
        m.insert("end_at".into(), json!(end));
        m.insert("start_utc".into(), json!(start_utc));
        m.insert("contact".into(), json!(self.contact.get_untracked().trim()));
        // Empty optional fields are left out rather than stored as "".
        m.retain(|_, v| !v.is_null() && v.as_str() != Some(""));
        Ok(Value::Object(m))
    }

    /// Changes to a submission (admin); keeps its time zone when the time moves.
    pub fn submission_changes(&self, row: &Value) -> Result<Value, &'static str> {
        let (start, end) = self.times()?;
        let mut m = self.common(&start, &end);
        m.remove("start");
        m.remove("end");
        let old_start = row["start_at"].as_str().unwrap_or_default();
        m.insert("start_utc".into(), json!(shift_utc(row["start_utc"].as_str().unwrap_or_default(), old_start, &start)));
        m.insert("start_at".into(), json!(start));
        m.insert("end_at".into(), json!(end.unwrap_or_default()));
        Ok(Value::Object(m))
    }

    /// An admin edit of any event (stored as an override); keeps the event's time zone.
    pub fn event_changes(&self, e: &Event) -> Result<Value, &'static str> {
        let (start, end) = self.times()?;
        let mut m = self.common(&start, &end);
        m.insert("start_utc".into(), json!(shift_utc(&e.start_utc, &e.start, &start)));
        m.insert("kind".into(), json!(if self.kind.get_untracked() == "Festival" { "Festival" } else { "Party" }));
        let image = self.image.get_untracked();
        m.insert("image".into(), if image.trim().is_empty() { Value::Null } else { json!(image.trim()) });
        // The video and the track are set from the event page, not this form: keep them when other
        // details are saved.
        m.insert("video".into(), json!(e.video));
        m.insert("track".into(), json!(e.track));
        Ok(Value::Object(m))
    }
}

/// A 24-hour time picker ("HH:MM"), whatever the browser's locale.
#[component]
pub fn TimeSelect(value: RwSignal<String>, label: &'static str) -> impl IntoView {
    let part = move |range: std::ops::Range<usize>, default: &'static str| value.with(|v| v.get(range).unwrap_or(default).to_string());
    view! {
        <fieldset class="field time24">
            <legend>{label}</legend>
            <div class="time-row">
                <select
                    aria-label=format!("{label}, hour")
                    on:change=move |ev| {
                        let h = event_target_value(&ev);
                        value.update(|v| *v = format!("{h}:{}", v.get(3..5).unwrap_or("00")));
                    }
                >
                    {(0..24)
                        .map(|h| {
                            let hh = format!("{h:02}");
                            let check = hh.clone();
                            let text = hh.clone();
                            view! { <option value=hh prop:selected=move || part(0..2, "") == check>{text}</option> }
                        })
                        .collect_view()}
                </select>
                <span aria-hidden="true">":"</span>
                <select
                    aria-label=format!("{label}, minutes")
                    on:change=move |ev| {
                        let m = event_target_value(&ev);
                        value.update(|v| *v = format!("{}:{m}", v.get(..2).unwrap_or("00")));
                    }
                >
                    {(0..60)
                        .map(|m| {
                            let mm = format!("{m:02}");
                            let check = mm.clone();
                            let text = mm.clone();
                            view! { <option value=mm prop:selected=move || part(3..5, "") == check>{text}</option> }
                        })
                        .collect_view()}
                </select>
            </div>
        </fieldset>
    }
}

/// All event inputs. `contact` adds the private contact field (submissions).
#[component]
pub fn FieldsForm(f: Fields, #[prop(default = false)] contact: bool) -> impl IntoView {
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
    let genres = f.genres;
    view! {
        {text("Event name", f.title, true, "200")}
        <label class="field">
            <span>"Type"</span>
            <select on:change=move |ev| f.kind.set(event_target_value(&ev))>
                <option value="Party" prop:selected=move || f.kind.get() != "Festival">"Party"</option>
                <option value="Festival" prop:selected=move || f.kind.get() == "Festival">"Festival"</option>
            </select>
        </label>
        <label class="field"><span>"Starts (date)"</span><input type="date" required prop:value=move || f.start_d.get() on:input=move |ev| f.start_d.set(event_target_value(&ev)) /></label>
        <TimeSelect value=f.start_t label="Starts (time, 24h)" />
        <label class="field"><span>"Ends (date)"</span><input type="date" prop:value=move || f.end_d.get() on:input=move |ev| f.end_d.set(event_target_value(&ev)) /></label>
        <TimeSelect value=f.end_t label="Ends (time, 24h)" />
        {text("Venue and address", f.venue, true, "200")}
        {text("City", f.city, true, "100")}
        {text("Country", f.country, true, "100")}
        {text("Entry fee", f.fee, false, "120")}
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
            <Show when=move || genres.with(|x| x.len() > 1)>
                <p class="hint genre-order-hint">"Shown on the event in this order:"</p>
                <ol class="tags genre-order">
                    <For each=move || genres.get() key=|g| g.clone() let:g>
                        {
                            let (a, b, c, d) = (g.clone(), g.clone(), g.clone(), g.clone());
                            let (up, down) = (NodeRef::<leptos::html::Button>::new(), NodeRef::<leptos::html::Button>::new());
                            // Moving the item re-inserts its node, which drops focus; give it back for keyboard users.
                            let refocus = |r: NodeRef<leptos::html::Button>| bridge::after(0, move || if let Some(el) = r.get_untracked() { let _ = el.focus(); });
                            view! {
                                <li class=format!("tag f-{}", family_of(&g).to_lowercase())>
                                    <button type="button" node_ref=up aria-label=format!("Move {g} earlier")
                                        disabled=move || genres.with(|x| x.first() == Some(&a))
                                        on:click=move |_| { genres.update(|x| shift(x, &b, -1)); refocus(up); }>"‹"</button>
                                    {g.clone()}
                                    <button type="button" node_ref=down aria-label=format!("Move {g} later")
                                        disabled=move || genres.with(|x| x.last() == Some(&c))
                                        on:click=move |_| { genres.update(|x| shift(x, &d, 1)); refocus(down); }>"›"</button>
                                </li>
                            }
                        }
                    </For>
                </ol>
            </Show>
        </fieldset>
        {text("Event or ticket link (https://…)", f.url, false, "500")}
        <FlyerField image=f.image />
        {area("Line-up (one artist per line)", f.lineup, "2000")}
        {area("Description", f.info, "3000")}
        {contact.then(|| text("Contact for us (email or phone, never shown publicly)", f.contact, false, "200"))}
    }
}

/// Moves genre `g` one place earlier (-1) or later (1); a no-op at either end.
fn shift(list: &mut [String], g: &str, by: isize) {
    if let Some(i) = list.iter().position(|y| y == g) {
        if let Some(j) = i.checked_add_signed(by).filter(|&j| j < list.len()) {
            list.swap(i, j);
        }
    }
}

/// Flyer: paste a link, or upload an image and its link is filled in. Shows a preview.
#[component]
pub fn FlyerField(image: RwSignal<String>) -> impl IntoView {
    let ctx = ctx();
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let pick = move |ev: leptos::ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&ev);
        let Some(file) = input.files().and_then(|l| l.get(0)) else { return };
        input.set_value(""); // so picking the same file again still uploads
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match cloud::upload_flyer(ctx, file).await {
                Ok(url) => image.set(url),
                Err(e) => error.set(Some(e)),
            }
            busy.set(false);
        });
    };
    view! {
        <div class="flyer-field wide">
            <label class="field">
                <span>"Flyer image link (https://…)"</span>
                <input type="text" maxlength="500" prop:value=move || image.get() on:input=move |ev| image.set(event_target_value(&ev)) />
            </label>
            <div class="flyer-row">
                <label class="ghost upload" class:busy=move || busy.get()>
                    {move || if busy.get() { "Uploading…" } else { "Upload flyer" }}
                    <input type="file" class="sr-only" accept="image/jpeg,image/png,image/webp,image/gif" disabled=move || busy.get() on:change=pick />
                </label>
                <span class="hint">"or paste a link above. JPG, PNG, WebP or GIF, up to 5 MB."</span>
            </div>
            {move || error.get().map(|e| view! { <p class="form-msg" role="alert">{e}</p> })}
            {move || {
                let src = image.get();
                (src.starts_with("https://") || src.starts_with("http://"))
                    .then(|| view! { <img class="flyer-preview" src=src alt="Flyer preview" /> })
            }}
        </div>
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
    let f = Fields::blank();
    let busy = RwSignal::new(false);
    let message = RwSignal::new(None::<String>);
    let sent = RwSignal::new(false);
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let row = match f.submission() {
            Ok(r) => r,
            Err(problem) => {
                message.set(Some(problem.into()));
                return;
            }
        };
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
    view! {
        <Show
            when=move || !sent.get()
            fallback=|| view! { <p class="form-msg ok">"Thanks! Your event is waiting for review. Once approved it appears for everyone right away. You can follow its status under Your account."</p> }
        >
            <form class="form grid-form" on:submit=submit>
                <FieldsForm f=f contact=true />
                {move || message.get().map(|m| view! { <p class="form-msg wide" role="status">{m}</p> })}
                <div class="actions wide">
                    <button class="button" type="submit" disabled=move || busy.get()>{move || if busy.get() { "Sending…" } else { "Submit for review" }}</button>
                </div>
            </form>
        </Show>
    }
}

/// One event an organiser submitted: they can correct it themselves, before or after it goes live.
#[component]
fn MySubmissionRow(sub: cloud::MySubmission, on_change: Callback<()>) -> impl IntoView {
    let ctx = ctx();
    let editing = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let message = RwSignal::new(None::<String>);
    let f = Fields::from_row(&sub.data);
    let close = move |_| editing.set(false);
    // An approved event steps back into the review queue, so the form says so before saving.
    let was_approved = sub.status == "approved";
    let was_saved_pending = sub.status == "pending";
    let notice = if was_approved {
        "If you change anything, saving takes this event off the site until I approve it. Saving with no changes leaves it live."
    } else if was_saved_pending {
        "If you change anything, saving keeps it in review until I approve it. With no changes nothing moves."
    } else {
        "Saving your changes sends it back to my review; with no changes it waits as it is."
    };
    let save = Callback::new({
        let data = sub.data.clone();
        let id = sub.id;
        move |_: ()| {
            let changes = match f.submission_changes(&data) {
                Ok(c) => c,
                Err(p) => {
                    message.set(Some(p.into()));
                    return;
                }
            };
            busy.set(true);
            message.set(None);
            spawn_local(async move {
                match cloud::update_my_submission(ctx, id, changes).await {
                    Ok(true) => {
                        ctx.toast.set(Some(
                            if was_approved {
                                "Saved. The event is back in review, so it's off the site until I approve it."
                            } else if was_saved_pending {
                                "Saved. It stays in review; your changes show once I approve them."
                            } else {
                                "Saved. It's waiting for my review again."
                            }
                            .into(),
                        ));
                        ctx.refresh.update(|n| *n += 1);
                        editing.set(false);
                        on_change.run(());
                    }
                    Ok(false) => ctx.toast.set(Some(
                        if was_approved {
                            "Nothing changed, so the event stays live as it is."
                        } else if was_saved_pending {
                            "Nothing changed, so it stays in review."
                        } else {
                            "Nothing changed, so it stays as it is."
                        }
                        .into(),
                    )),
                    Err(e) => message.set(Some(e.to_string())),
                }
                busy.set(false);
            });
        }
    });
    view! {
        <li class="admin-item">
            <div class="admin-item-head">
                <strong>{sub.title.clone()}</strong>
                <span class=format!("status {}", sub.status)>{sub.status.clone()}</span>
                <span class="place">{sub.start_at.replace('T', " ")}</span>
            </div>
            <Show when=move || editing.get() fallback=move || view! {
                <button class="ghost" on:click=move |_| editing.set(true)>"Edit my event"</button>
            }>
                <p class="hint wide">{notice}</p>
                <div class="form grid-form">
                    <FieldsForm f=f />
                </div>
                {move || message.get().map(|m| view! { <p class="form-msg" role="status">{m}</p> })}
                <div class="actions">
                    <button class="button" disabled=move || busy.get() on:click=move |_| save.run(())>"Save changes"</button>
                    <button class="ghost" on:click=close>"Cancel"</button>
                </div>
            </Show>
        </li>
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
