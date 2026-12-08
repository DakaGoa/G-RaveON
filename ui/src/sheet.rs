//! The in-app event page: flyer, details, line-up (tap to follow), weather, map, share and calendar export.
use crate::{alerts, bridge, cloud, ctx, day, pages, ExtLink, SaveButton, SOURCES};
use crate::{family_of, fam_of, fmt_day, when, when_full};
use leptos::{html, prelude::*, task::spawn_local};
use rave_core::{poster_full, Event};

/// Calendar times: "YYYYMMDDTHHMMSSZ" for the start and end of the event.
fn utc_range(e: &Event) -> Option<(String, String)> {
    let start = bridge::epoch_ms(&e.start_utc);
    if start.is_nan() {
        return None;
    }
    // Duration from the venue's wall clock; parties without an end get 6 hours.
    let wall = |t: &str| bridge::epoch_ms(&format!("{t}:00Z"));
    let dur = e.end.as_deref().map(|end| wall(end) - wall(&e.start)).filter(|d| d.is_finite() && *d > 0.0).unwrap_or(6.0 * 3_600_000.0);
    let stamp = |ms: f64| bridge::iso(ms).replace(['-', ':'], "").split('.').next().unwrap_or_default().to_string() + "Z";
    Some((stamp(start), stamp(start + dur)))
}

fn place_line(e: &Event) -> String {
    [e.venue.as_str(), e.city.as_str(), e.country.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")
}

pub fn google_calendar_url(e: &Event) -> Option<String> {
    let (a, b) = utc_range(e)?;
    Some(format!(
        "https://calendar.google.com/calendar/render?action=TEMPLATE&text={}&dates={a}/{b}&details={}&location={}",
        bridge::encode(&e.title),
        bridge::encode(&format!("{}\n{}", bridge::site_url() + &bridge::event_href(&e.id), e.url)),
        bridge::encode(&place_line(e))
    ))
}

/// The .ics text for one or many events, used both for downloads and for a subscribed calendar.
pub fn ics_text(events: &[Event]) -> String {
    let esc = |s: &str| s.replace('\\', "\\\\").replace(';', "\\;").replace(',', "\\,").replace('\n', "\\n");
    let mut out = String::from(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//G-RaveON//EN\r\nCALSCALE:GREGORIAN\r\nX-WR-CALNAME:G-RaveON\r\n",
    );
    let now = bridge::iso(bridge::now_ms()).replace(['-', ':'], "").split('.').next().unwrap_or_default().to_string() + "Z";
    for e in events {
        let Some((a, b)) = utc_range(e) else { continue };
        let link = bridge::site_url() + &bridge::event_href(&e.id);
        out.push_str(&format!(
            "BEGIN:VEVENT\r\nUID:{}@g-raveon\r\nDTSTAMP:{now}\r\nDTSTART:{a}\r\nDTEND:{b}\r\nSUMMARY:{}\r\nLOCATION:{}\r\nDESCRIPTION:{}\r\nURL:{link}\r\nEND:VEVENT\r\n",
            esc(&e.id),
            esc(&e.title),
            esc(&place_line(e)),
            esc(&format!("{link}\n{}", e.url)),
        ));
    }
    out.push_str("END:VCALENDAR\r\n");
    out
}

/// An .ics file (as a data: link) for one or many events; any calendar app imports it.
pub fn ics_href(events: &[Event]) -> String {
    format!("data:text/calendar;charset=utf-8,{}", bridge::encode(&ics_text(events)))
}

/// Open-Meteo forecast for each event day within the next 15 days: (day, summary).
async fn forecast(e: &Event) -> Vec<(String, String)> {
    let (Some(lat), Some(lon)) = (e.lat, e.lon) else { return Vec::new() };
    let first = day(&e.start).to_string();
    let today = bridge::today();
    let horizon = bridge::day_offset(15);
    let last_day = e.end.as_deref().map(day).unwrap_or(&first).to_string();
    let start = first.as_str().max(today.as_str()).to_string();
    let end = last_day.min(horizon.clone()).min(bridge::day_offset_from(&start, 3));
    if start > horizon || end < start {
        return Vec::new();
    }
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat:.3}&longitude={lon:.3}&daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max&timezone=auto&start_date={start}&end_date={end}"
    );
    let Ok((200, text)) = bridge::http("GET", &url, &[], None).await else { return Vec::new() };
    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let d = &v["daily"];
    let days = d["time"].as_array().cloned().unwrap_or_default();
    days.iter()
        .enumerate()
        .filter_map(|(i, t)| {
            let code = d["weather_code"][i].as_i64()?;
            let (hi, lo) = (d["temperature_2m_max"][i].as_f64()?, d["temperature_2m_min"][i].as_f64()?);
            let rain = d["precipitation_probability_max"][i].as_i64().unwrap_or(0);
            let (icon, label) = match code {
                0 => ("☀", "Clear"),
                1..=3 => ("⛅", "Partly cloudy"),
                45 | 48 => ("🌫", "Fog"),
                51..=57 => ("🌦", "Drizzle"),
                61..=67 | 80..=82 => ("🌧", "Rain"),
                71..=77 | 85 | 86 => ("❄", "Snow"),
                95..=99 => ("⛈", "Thunderstorms"),
                _ => ("☁", "Cloudy"),
            };
            Some((fmt_day(t.as_str()?), format!("{icon} {label}, {hi:.0}° / {lo:.0}°, rain {rain}%")))
        })
        .collect()
}

#[component]
pub fn EventSheet(event: Event) -> impl IntoView {
    let ctx = ctx();
    let close_btn = NodeRef::<html::Button>::new();
    Effect::new(move |_| {
        if let Some(b) = close_btn.get() {
            let _ = b.focus();
        }
    });
    let weather = RwSignal::new(Vec::<(String, String)>::new());
    let going = RwSignal::new(0u64);
    {
        let e = event.clone();
        spawn_local(async move {
            weather.set(forecast(&e).await);
            going.set(cloud::going(std::slice::from_ref(&e.id)).await.get(&e.id).copied().unwrap_or(0));
        });
    }
    let query = bridge::encode(&event.map_query());
    let embed = format!("https://maps.google.com/maps?q={query}&z=14&output=embed");
    let full_map = format!("https://www.google.com/maps/search/?api=1&query={query}");
    let source = SOURCES.iter().find(|(id, _)| *id == event.source).map_or(event.source.as_str(), |(_, n)| n);
    let place_text = place_line(&event);
    let artists = alerts::artists_in(&event.lineup);
    let share = {
        let (title, link) = (event.title.clone(), bridge::site_url() + &bridge::event_href(&event.id));
        move |_| {
            let (title, link) = (title.clone(), link.clone());
            spawn_local(async move {
                if let Some(msg) = bridge::share(&title, &link).await {
                    ctx.toast.set(Some(msg.into()));
                }
            })
        }
    };
    let gcal = google_calendar_url(&event);
    let ics = ics_href(std::slice::from_ref(&event));
    let ics_name = format!("{}.ics", event.title.chars().filter(|c| c.is_alphanumeric() || *c == ' ').collect::<String>().trim().replace(' ', "-"));
    // Related events: the most shared genres first, then the soonest, within the next two months.
    let like = {
        let e = event.clone();
        Memo::new(move |_| {
            let today = bridge::today();
            let horizon = bridge::day_offset(60);
            ctx.feed
                .with(|f| {
                    f.as_ref()
                        .map(|f| {
                            let mut list: Vec<(usize, Event)> = f
                                .events
                                .iter()
                                .filter(|x| x.id != e.id && !x.cancelled && !crate::ended(x, &today) && day(&x.start) <= horizon.as_str())
                                .filter_map(|x| {
                                    let shared = x.genres.iter().filter(|g| e.genres.contains(g)).count();
                                    (shared > 0).then(|| (shared, x.clone()))
                                })
                                .collect();
                            list.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.start.cmp(&b.1.start)));
                            list.into_iter().take(4).map(|(_, x)| x).collect::<Vec<_>>()
                        })
                        .unwrap_or_default()
                })
        })
    };
    // Admin only: a video for this page, above the map. Everyone else just sees it once it is saved.
    let video = RwSignal::new(event.video.clone());
    let video_busy = RwSignal::new(false);
    let video_msg = RwSignal::new(None::<String>);
    let video_upload_busy = RwSignal::new(false);
    let video_upload_msg = RwSignal::new(None::<String>);
    let pick_video = move |ev: leptos::ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&ev);
        let Some(file) = input.files().and_then(|l| l.get(0)) else { return };
        input.set_value(""); // so picking the same file again still uploads
        video_upload_busy.set(true);
        video_upload_msg.set(None);
        spawn_local(async move {
            match cloud::upload_event_video(ctx, file).await {
                Ok(url) => {
                    video.set(url);
                    video_upload_msg.set(Some("Uploaded. Save the video to put it on this page.".into()));
                }
                Err(e) => video_upload_msg.set(Some(e)),
            }
            video_upload_busy.set(false);
        });
    };
    let video_for_save = event.id.clone();
    let save_video = Callback::new(move |_: ()| {
        let link = video.get_untracked().trim().to_string();
        let id = video_for_save.clone();
        video_busy.set(true);
        spawn_local(async move {
            // Only the video changes: keep whatever else the admin has set on this event.
            let (mut data, hidden) = match cloud::edits().await.into_iter().find(|e| e.event_id == id) {
                Some(e) if e.data.is_object() => (e.data, e.hidden),
                Some(e) => (serde_json::json!({}), e.hidden),
                None => (serde_json::json!({}), false),
            };
            let removed = link.is_empty();
            if let Some(fields) = data.as_object_mut() {
                if removed {
                    fields.remove("video");
                } else {
                    fields.insert("video".into(), serde_json::json!(link));
                }
            }
            match cloud::save_override(ctx, &id, data, hidden).await {
                Ok(()) => {
                    ctx.toast.set(Some(
                        if removed { "Video removed." } else { "Video saved: everyone sees it above the map." }.into(),
                    ));
                    ctx.refresh.update(|n| *n += 1);
                    video_msg.set(None);
                }
                Err(e) => video_msg.set(Some(e.to_string())),
            }
            video_busy.set(false);
        });
    });
    // Admin only: an MP3 for this page, which starts playing as soon as anyone opens it.
    let track = RwSignal::new(event.track.clone());
    let track_busy = RwSignal::new(false);
    let track_msg = RwSignal::new(None::<String>);
    let pick_track = move |ev: leptos::ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&ev);
        let Some(file) = input.files().and_then(|l| l.get(0)) else { return };
        input.set_value(""); // so picking the same file again still uploads
        track_busy.set(true);
        track_msg.set(None);
        spawn_local(async move {
            match cloud::upload_event_track(ctx, file).await {
                Ok(url) => {
                    track.set(url);
                    track_msg.set(Some("Uploaded. Save the track to put it on this page.".into()));
                }
                Err(e) => track_msg.set(Some(e)),
            }
            track_busy.set(false);
        });
    };
    let track_for_save = event.id.clone();
    let save_track = Callback::new(move |_: ()| {
        let link = track.get_untracked().trim().to_string();
        let id = track_for_save.clone();
        track_busy.set(true);
        spawn_local(async move {
            // Only the track changes: keep whatever else the admin has set on this event.
            let (mut data, hidden) = match cloud::edits().await.into_iter().find(|e| e.event_id == id) {
                Some(e) if e.data.is_object() => (e.data, e.hidden),
                Some(e) => (serde_json::json!({}), e.hidden),
                None => (serde_json::json!({}), false),
            };
            let removed = link.is_empty();
            if let Some(fields) = data.as_object_mut() {
                if removed {
                    fields.remove("track");
                } else {
                    fields.insert("track".into(), serde_json::json!(link));
                }
            }
            match cloud::save_override(ctx, &id, data, hidden).await {
                Ok(()) => {
                    ctx.toast.set(Some(
                        if removed { "Track removed." } else { "Track saved: it plays when this event opens." }.into(),
                    ));
                    ctx.refresh.update(|n| *n += 1);
                    track_msg.set(None);
                }
                Err(e) => track_msg.set(Some(e.to_string())),
            }
            track_busy.set(false);
        });
    });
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
                <button class="icon close" aria-label="Close" node_ref=close_btn on:click=move |_| bridge::close_event()>"✕"</button>
                <div class="sheet-top">
                    <div class="poster" class:none={e.image.is_none()}>
                        {e.image.clone().map(|src| {
                            // The event page has room for the biggest copy the source has.
                            let full = poster_full(&src);
                            view! {
                                <img class="poster-bg" src=full.clone() alt="" aria-hidden="true" on:error=|ev| bridge::smaller_flyer(&ev) />
                                <img class="poster-img" src=full alt=format!("Flyer: {}", e.title) decoding="async" on:error=|ev| bridge::smaller_flyer(&ev) />
                            }
                        })}
                    </div>
                    <div class="sheet-info">
                        <h2 id="sheet-title">{e.title.clone()}</h2>
                        <p class="when">{when_full(&e)}</p>
                        <p class="place">
                            <a class="link" href=pages::venue_href(&e.venue, &e.city)>{place_text.clone()}</a>
                        </p>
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
                        <Show when=move || { going.get() > 0 }>
                            <p class="going">{move || format!("{} {} going", going.get(), if going.get() == 1 { "person" } else { "people" })}</p>
                        </Show>
                        <div class="actions">
                            <SaveButton event=event.clone() saved=ctx.saved />
                            <button class="ghost" on:click=share>"Share"</button>
                            <crate::admin::EditButton id=event.id.clone() />
                            <ExtLink url=e.url.clone() label=format!("Open on {source}") />
                        </div>
                        <div class="actions add-cal">
                            {gcal.map(|u| view! { <ExtLink url=u label="Add to Google Calendar" /> })}
                            <a class="link" href=ics download=ics_name>"Download .ics"</a>
                        </div>
                    </div>
                </div>
                {(!e.track.trim().is_empty()).then(|| {
                    let src = e.track.clone();
                    view! {
                        <section class="track">
                            <audio src=src autoplay=true controls=true preload="auto"></audio>
                        </section>
                    }
                })}
                <Show when=move || !weather.with(Vec::is_empty)>
                    <section class="weather">
                        <h3>"Weather"</h3>
                        <ul>
                            {move || weather.get().into_iter().map(|(d, w)| view! { <li><span>{d}</span>{w}</li> }).collect_view()}
                        </ul>
                    </section>
                </Show>
                {(!e.lineup.is_empty()).then(|| {
                    if artists.is_empty() {
                        view! { <section><h3>"Line-up"</h3><p class="pre">{e.lineup.clone()}</p></section> }.into_any()
                    } else {
                        view! {
                            <section>
                                <h3>"Line-up"</h3>
                                <p class="hint">"Tap an artist to follow them and get alerts when they're booked."</p>
                                <div class="family">
                                    {artists.into_iter().map(|a| view! { <FollowChip artist=a /> }).collect_view()}
                                </div>
                            </section>
                        }.into_any()
                    }
                })}
                {(!e.info.is_empty()).then(|| view! {
                    <section>
                        <h3>"About"</h3>
                        <p class="pre">{e.info.clone()}</p>
                    </section>
                })}
                <Show when=move || !like.with(Vec::is_empty)>
                    <section class="more-like">
                        <h3>"More like this"</h3>
                        <ul class="hit-list">
                            {move || {
                                like.get()
                                    .into_iter()
                                    .map(|x| {
                                        view! {
                                            <li class=format!("hit f-{}", fam_of(&x))>
                                                <a href=bridge::event_href(&x.id) on:click=|_| bridge::mark_opened()>
                                                    <strong>{x.title.clone()}</strong>
                                                    <span class="when">{when(&x)}</span>
                                                    <span class="place">{crate::place(&x)}</span>
                                                </a>
                                            </li>
                                        }
                                    })
                                    .collect_view()
                            }}
                        </ul>
                    </section>
                </Show>
                <Show when=move || !video.get().trim().is_empty() || ctx.is_admin.get()>
                    <section class="event-video">
                        {move || {
                            let link = video.get().trim().to_string();
                            if link.is_empty() {
                                return None;
                            }
                            let player: AnyView = match crate::youtube_id(&link) {
                                Some(yt) => {
                                    view! {
                                        <iframe
                                            src=format!("https://www.youtube-nocookie.com/embed/{yt}?rel=0")
                                            title="Video for this event"
                                            allow="accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; web-share"
                                            allowfullscreen=true
                                        ></iframe>
                                    }
                                        .into_any()
                                }
                                None => {
                                    view! { <video src=link.clone() controls=true preload="metadata"></video> }.into_any()
                                }
                            };
                            Some(view! { <div class="video-frame">{player}</div> })
                        }}
                        <Show when=move || ctx.is_admin.get()>
                            <div class="video-admin">
                                <h3>"Video"</h3>
                                <p class="hint">
                                    "Admin only. Paste a YouTube or video link, or upload a video from this device: everyone sees it here, above the map."
                                </p>
                                <label class="field">
                                    <span>"Video link"</span>
                                    <input
                                        type="text"
                                        placeholder="https://www.youtube.com/watch?v=…"
                                        prop:value=move || video.get()
                                        on:input=move |ev| video.set(event_target_value(&ev))
                                    />
                                </label>
                                <label class="ghost upload" class:busy=move || video_upload_busy.get()>
                                    {move || if video_upload_busy.get() { "Uploading…" } else { "Upload video" }}
                                    <input
                                        type="file"
                                        class="sr-only"
                                        accept="video/mp4,video/webm,video/quicktime"
                                        disabled=move || video_upload_busy.get()
                                        on:change=pick_video
                                    />
                                </label>
                                <p class="hint">"MP4, WebM or MOV, up to 25 MB. Uploading fills in the link above; save to publish it."</p>
                                {move || video_upload_msg.get().map(|m| view! { <p class="form-msg" role="status">{m}</p> })}
                                <div class="actions">
                                    <button class="button" disabled=move || video_busy.get() on:click=move |_| save_video.run(())>
                                        {move || if video_busy.get() { "Saving…" } else { "Save video" }}
                                    </button>
                                </div>
                                {move || video_msg.get().map(|m| view! { <p class="form-msg" role="status">{m}</p> })}
                            </div>
                        </Show>
                    </section>
                </Show>
                <Show when=move || ctx.is_admin.get()>
                    <section class="video-admin">
                        <h3>"MP3 track"</h3>
                        <p class="hint">
                            "Admin only. Paste an MP3 link or upload a track: it starts playing when anyone opens this event. Empty means no track."
                        </p>
                        <label class="field">
                            <span>"Track link"</span>
                            <input
                                type="text"
                                placeholder="https://…/track.mp3"
                                prop:value=move || track.get()
                                on:input=move |ev| track.set(event_target_value(&ev))
                            />
                        </label>
                        <label class="ghost upload" class:busy=move || track_busy.get()>
                            {move || if track_busy.get() { "Uploading…" } else { "Upload MP3" }}
                            <input
                                type="file"
                                class="sr-only"
                                accept="audio/mpeg,.mp3"
                                disabled=move || track_busy.get()
                                on:change=pick_track
                            />
                        </label>
                        <p class="hint">"MP3, up to 15 MB. Uploading fills in the link above; save to publish it."</p>
                        <div class="actions">
                            <button class="button" disabled=move || track_busy.get() on:click=move |_| save_track.run(())>
                                {move || if track_busy.get() { "Saving…" } else { "Save track" }}
                            </button>
                        </div>
                        {move || track_msg.get().map(|m| view! { <p class="form-msg" role="status">{m}</p> })}
                    </section>
                </Show>
                <section class="map">
                    <h3>"Location"</h3>
                    <iframe src=embed title=format!("Map: {place_text}") referrerpolicy="no-referrer-when-downgrade" allowfullscreen></iframe>
                    <ExtLink url=full_map label="Open in Google Maps" class="button" />
                </section>
            </article>
        </div>
    }
}

#[component]
fn FollowChip(artist: String) -> impl IntoView {
    let ctx = ctx();
    let a = artist.clone();
    let on = Signal::derive(move || alerts::is_following(ctx, &a));
    let toggle = {
        let a = artist.clone();
        move |_| if on.get_untracked() { alerts::unfollow(ctx, &a) } else { alerts::follow(ctx, &a) }
    };
    view! {
        <span class="artist-chip">
            <a class="chip f-techno artist" href=pages::artist_href(&artist)>{artist.clone()}</a>
            <button
                class="chip follow"
                aria-label=format!("Follow {artist}")
                aria-pressed=move || on.get().to_string()
                on:click=toggle
            >
                {move || if on.get() { "✓" } else { "+" }}
            </button>
        </span>
    }
}
