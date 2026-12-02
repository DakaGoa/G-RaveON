//! The AI chat: anyone can ask about the site and what is on, and the admin can point it at a flyer's
//! photo and have that night added. The Gemini key lives in the `rave-ai` Edge Function, never in this
//! bundle, and the add itself still goes through the admin-only database function, so the database
//! stays the one that decides who may add an event.
use crate::account::DialogShell;
use crate::{bridge, cloud, ctx, place, when, Ctx};
use leptos::{prelude::*, task::spawn_local};
use rave_core::{Event, Kind, GENRES, SUPABASE_KEY, SUPABASE_URL};
use serde_json::{json, Value};
use wasm_bindgen::{closure::Closure, JsCast, JsValue};

/// One line in the chat.
#[derive(Clone, PartialEq)]
pub struct Line {
    pub mine: bool,
    pub text: String,
}

/// What the AI read off a flyer's photo.
#[derive(Clone)]
pub struct Scan {
    /// The event's fields, shaped like the rows the admin's Add event form sends.
    pub row: Value,
    /// The event this one already is, when the AI found it on the site.
    pub duplicate: Option<String>,
}

/// How many events the AI is given: enough to answer "what's on" and to spot a flyer twice.
const MAX_EVENTS: usize = 200;

/// The upcoming events, compactly, for the AI to talk about and to match a flyer against.
fn digest(ctx: Ctx) -> Value {
    let today = bridge::today();
    let mut events: Vec<Event> = ctx.feed.with(|f| {
        f.as_ref()
            .map(|f| {
                f.events
                    .iter()
                    .filter(|e| !e.cancelled && !crate::ended(e, &today))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    });
    events.sort_by(|a, b| a.start.cmp(&b.start));
    json!(events
        .iter()
        .take(MAX_EVENTS)
        .map(|e| json!({
            "id": e.id,
            "title": e.title,
            "kind": if e.kind == Kind::Festival { "Festival" } else { "Party" },
            "start": e.start,
            "end": e.end.clone().unwrap_or_default(),
            "venue": e.venue,
            "city": e.city,
            "country": e.country,
            "genres": e.genres,
            "url": e.url,
        }))
        .collect::<Vec<_>>())
}

/// The site's AI answers behind its Edge Function (the key is a secret there, not here).
async fn request(body: Value, token: Option<&str>) -> Result<Value, String> {
    let mut headers = vec![
        ("apikey", SUPABASE_KEY.to_string()),
        ("Content-Type", "application/json".to_string()),
    ];
    if let Some(t) = token {
        headers.push(("Authorization", format!("Bearer {t}")));
    }
    let text = body.to_string();
    match bridge::http(
        "POST",
        &format!("{SUPABASE_URL}/functions/v1/rave-ai"),
        &headers,
        Some(&JsValue::from_str(&text)),
    )
    .await
    {
        Ok((status, answer)) => {
            let v: Value = serde_json::from_str(&answer).unwrap_or(Value::Null);
            if (200..300).contains(&status) {
                return Ok(v);
            }
            let message = ["error", "message"]
                .iter()
                .find_map(|k| v[*k].as_str())
                .map(String::from)
                .unwrap_or_else(|| {
                    if status == 404 {
                        "The AI isn't switched on yet: deploy the `rave-ai` function in Supabase.".into()
                    } else {
                        format!("The AI couldn't answer ({status}). Try again in a moment.")
                    }
                });
            Err(message)
        }
        // A missing function and a dropped connection look the same to the browser: name both.
        Err(_) => Err("Couldn't reach the AI. Check your connection, and that the `rave-ai` function is deployed.".into()),
    }
}

/// Asks the AI, sending what it said before so it keeps up with the conversation.
pub async fn ask(ctx: Ctx, message: &str, history: &[Line]) -> Result<String, String> {
    let token = cloud::fresh(ctx).await.map(|s| s.access_token);
    let earlier: Vec<Value> = history
        .iter()
        .rev()
        .take(12)
        .rev()
        .map(|l| json!({ "role": if l.mine { "user" } else { "model" }, "text": l.text }))
        .collect();
    let body = json!({
        "action": "chat",
        "message": message,
        "today": bridge::today(),
        "history": earlier,
        "events": digest(ctx),
    });
    let v = request(body, token.as_deref()).await?;
    v["reply"]
        .as_str()
        .map(str::to_string)
        .filter(|r| !r.trim().is_empty())
        .ok_or_else(|| "The AI sent an empty answer. Try asking in another way.".to_string())
}

/// Reads a flyer's photo into event fields, and says whether that night is already on the site.
pub async fn scan_flyer(ctx: Ctx, file: web_sys::File) -> Result<Scan, String> {
    let Some(s) = cloud::fresh(ctx).await else {
        return Err("Sign in as the admin to add an event from a photo.".into());
    };
    if file.size() > 5.0 * 1024.0 * 1024.0 {
        return Err("This photo is larger than 5 MB. Choose a smaller one.".into());
    }
    let data = photo_data(&file).await?;
    let names: Vec<&str> = GENRES.iter().map(|(name, ..)| *name).collect();
    let body = json!({
        "action": "scan",
        "today": bridge::today(),
        "image": { "mimeType": "image/jpeg", "data": data },
        "genres": names,
        "events": digest(ctx),
    });
    let v = request(body, Some(&s.access_token)).await?;
    let mut fields = v["event"]
        .as_object()
        .cloned()
        .filter(|f| f.get("title").and_then(Value::as_str) != Some(""))
        .ok_or_else(|| {
            "The AI couldn't read this flyer. Try a clearer photo of the whole flyer.".to_string()
        })?;
    // The AI only knows the venue's clock; this device turns that wall time into the instant reminders use.
    let start = fields
        .get("start_at")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let utc = bridge::local_to_utc(&start).ok_or_else(|| {
        "The AI couldn't read the flyer's date and time. Try a clearer photo.".to_string()
    })?;
    // The site knows two kinds only, and a weekender is a festival to it (as the scanner counts them).
    let kind = if matches!(
        fields.get("kind").and_then(Value::as_str),
        Some("Festival" | "Weekender")
    ) {
        "Festival"
    } else {
        "Party"
    };
    fields.insert("start_utc".into(), json!(utc));
    fields.insert("kind".into(), json!(kind));
    // The admin's own Add event form needs these, and the database would otherwise refuse the event.
    for (key, what) in [
        ("venue", "the venue"),
        ("city", "the city"),
        ("country", "the country"),
    ] {
        if fields
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .is_empty()
        {
            return Err(format!(
                "The AI couldn't read {what} from this flyer. Try a clearer photo of the whole flyer."
            ));
        }
    }
    // A flyer whose genre was not read would stay hidden under every genre filter, and the admin
    // cannot pick one here, so point them at the form that can.
    if fields
        .get("genres")
        .and_then(Value::as_array)
        .is_none_or(Vec::is_empty)
    {
        return Err("The AI couldn't read this flyer's genre. Try a clearer photo, or add the event under Admin → Add event.".into());
    }
    // The site only shows http(s) links, so a misread one would open nothing useful.
    let url = fields
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if !url.is_empty() && !(url.starts_with("https://") || url.starts_with("http://")) {
        fields.remove("url");
    }
    // Empty fields are left out, so the database stores no blank links or line-ups.
    fields.retain(|_, v| !v.is_null() && v.as_str() != Some(""));
    Ok(Scan {
        duplicate: v["duplicate_id"]
            .as_str()
            .filter(|d| !d.is_empty())
            .map(String::from),
        row: Value::Object(fields),
    })
}

/// The photo as JPEG base64, scaled down so the request stays small.
async fn photo_data(file: &web_sys::File) -> Result<String, String> {
    let reader = web_sys::FileReader::new().map_err(|_| "Couldn't read that photo.".to_string())?;
    let file = file.clone();
    let read = js_sys::Promise::new(&mut move |resolve, reject| {
        let resolve = resolve.clone();
        let done = reader.clone();
        let on_load = Closure::once_into_js(move || {
            let url = done
                .result()
                .ok()
                .and_then(|v| v.as_string())
                .unwrap_or_default();
            let _ = resolve.call1(&JsValue::NULL, &JsValue::from_str(&url));
        });
        reader.set_onload(Some(on_load.unchecked_ref()));
        let fail = reject.clone();
        let on_error = Closure::once_into_js(move || {
            let _ = fail.call0(&JsValue::NULL);
        });
        reader.set_onerror(Some(on_error.unchecked_ref()));
        let _ = reader.read_as_data_url(&file);
    });
    let url = wasm_bindgen_futures::JsFuture::from(read)
        .await
        .ok()
        .and_then(|v| v.as_string())
        .filter(|u| !u.is_empty())
        .ok_or_else(|| "Couldn't read that photo.".to_string())?;
    let photo = load_image(url)
        .await
        .ok_or_else(|| "That file isn't a picture this browser can read.".to_string())?;
    let wide = photo.natural_width().max(1) as f64;
    let tall = photo.natural_height().max(1) as f64;
    let scale = (1100.0 / wide).min(1.0);
    let (w, h) = ((wide * scale).round(), (tall * scale).round());
    let doc = web_sys::window()
        .and_then(|w| w.document())
        .ok_or_else(|| "Couldn't prepare that photo.".to_string())?;
    let canvas = doc
        .create_element("canvas")
        .map_err(|_| "Couldn't prepare that photo.".to_string())?
        .dyn_into::<web_sys::HtmlCanvasElement>()
        .map_err(|_| "Couldn't prepare that photo.".to_string())?;
    canvas.set_width(w as u32);
    canvas.set_height(h as u32);
    let into = canvas
        .get_context("2d")
        .ok()
        .flatten()
        .and_then(|c| c.dyn_into::<web_sys::CanvasRenderingContext2d>().ok())
        .ok_or_else(|| "Couldn't prepare that photo.".to_string())?;
    into.draw_image_with_html_image_element_and_dw_and_dh(&photo, 0.0, 0.0, w, h)
        .map_err(|_| "Couldn't prepare that photo.".to_string())?;
    let data = canvas
        .to_data_url_with_type("image/jpeg")
        .map_err(|_| "Couldn't prepare that photo.".to_string())?;
    data.split_once(',')
        .map(|(_, base64)| base64.to_string())
        .ok_or_else(|| "Couldn't prepare that photo.".to_string())
}

/// Loads a picture from a data URL, once the browser has decoded it.
async fn load_image(src: String) -> Option<web_sys::HtmlImageElement> {
    let promise = js_sys::Promise::new(&mut move |resolve, reject| {
        let img = match web_sys::HtmlImageElement::new() {
            Ok(img) => img,
            Err(_) => {
                let _ = reject.call0(&JsValue::NULL);
                return;
            }
        };
        let ready = img.clone();
        let resolve = resolve.clone();
        let on_load = Closure::once_into_js(move || {
            let _ = resolve.call1(&JsValue::NULL, &ready);
        });
        img.set_onload(Some(on_load.unchecked_ref()));
        let fail = reject.clone();
        let on_error = Closure::once_into_js(move || {
            let _ = fail.call0(&JsValue::NULL);
        });
        img.set_onerror(Some(on_error.unchecked_ref()));
        img.set_src(&src);
    });
    wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .ok()
        .and_then(|v| v.dyn_into::<web_sys::HtmlImageElement>().ok())
}

/// The AI chat in a dialog, opened from the Settings menu.
#[component]
pub fn AskDialog() -> impl IntoView {
    let ctx = ctx();
    let lines = RwSignal::new(vec![Line {
        mine: false,
        text: "Hi! Ask me anything about G-RaveON: how the site works, what's on this weekend, or how to save a party. The admin can also send a flyer's photo below and I'll read the night off it."
            .into(),
    }]);
    let text = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let message = RwSignal::new(None::<String>);
    let scan = RwSignal::new(None::<Scan>);
    let scan_busy = RwSignal::new(false);
    let scan_msg = RwSignal::new(None::<String>);
    let ask_now = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let question = text.get_untracked().trim().to_string();
        if question.is_empty() {
            return;
        }
        let history = lines.get_untracked();
        lines.update(|l| {
            l.push(Line {
                mine: true,
                text: question.clone(),
            })
        });
        text.set(String::new());
        busy.set(true);
        message.set(None);
        spawn_local(async move {
            match ask(ctx, &question, &history).await {
                Ok(reply) => lines.update(|l| {
                    l.push(Line {
                        mine: false,
                        text: reply,
                    })
                }),
                // The question stays in the chat, so the person can ask again without retyping it.
                Err(e) => message.set(Some(e)),
            }
            busy.set(false);
        });
    };
    let pick_photo = move |ev: leptos::ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&ev);
        let Some(file) = input.files().and_then(|l| l.get(0)) else {
            return;
        };
        input.set_value(""); // so sending the same photo again still reads it
        scan_busy.set(true);
        scan_msg.set(None);
        scan.set(None);
        spawn_local(async move {
            match scan_flyer(ctx, file).await {
                Ok(s) => scan.set(Some(s)),
                Err(e) => scan_msg.set(Some(e)),
            }
            scan_busy.set(false);
        });
    };
    let add = move |_| {
        let Some(s) = scan.get_untracked() else {
            return;
        };
        if s.duplicate.is_some() {
            return;
        }
        let row = s.row.clone();
        let title = row["title"].as_str().unwrap_or_default().to_string();
        scan_busy.set(true);
        scan_msg.set(None);
        spawn_local(async move {
            // The database still decides: only the admin account may add an event.
            match cloud::admin_add_event(ctx, row).await {
                Ok(()) => {
                    scan.set(None);
                    ctx.toast.set(Some(format!(
                        "Added \"{title}\": it's live for everyone now."
                    )));
                    ctx.refresh.update(|n| *n += 1);
                    lines.update(|l| l.push(Line {
                        mine: false,
                        text: format!("\"{title}\" is on the site now. It shows under Reviewed and survives rescans."),
                    }));
                }
                Err(e) => scan_msg.set(Some(e.to_string())),
            }
            scan_busy.set(false);
        });
    };
    view! {
        <DialogShell title="Ask AI">
            <p class="hint">
                "Ask me anything about G-RaveON: how to filter, save or share a party, what's on in a city this weekend, or how to advertise an event. Answers come from Google's Gemini; the site's own event list is what I read them from."
            </p>
            <div class="chat" aria-live="polite">
                {move || {
                    lines
                        .get()
                        .into_iter()
                        .map(|l| view! { <div class="bubble" class:you=l.mine><p>{l.text}</p></div> })
                        .collect_view()
                }}
                {move || busy.get().then(|| view! { <div class="bubble"><p>"Thinking…"</p></div> })}
            </div>
            {move || message.get().map(|m| view! { <p class="form-msg" role="alert">{m}</p> })}
            <form class="form chat-form" on:submit=ask_now>
                <label class="field">
                    <span>"Your question"</span>
                    <textarea
                        rows="3"
                        maxlength="1500"
                        placeholder="What's on in Belgrade this Saturday?"
                        prop:value=move || text.get()
                        on:input=move |ev| text.set(event_target_value(&ev))
                    ></textarea>
                </label>
                <div class="actions">
                    <button class="button" type="submit" disabled=move || busy.get()>
                        {move || if busy.get() { "Asking…" } else { "Ask" }}
                    </button>
                </div>
            </form>
            <Show when=move || ctx.is_admin.get()>
                <div class="ai-scan">
                    <h3>"Add an event from a photo"</h3>
                    <p class="hint">
                        "Admin only. Send a picture of a flyer and I'll read the night off it. If that night is already on the site I'll tell you instead of adding it twice; otherwise check the details and add it."
                    </p>
                    <label class="ghost upload" class:busy=move || scan_busy.get()>
                        {move || if scan_busy.get() { "Reading the flyer…" } else { "Send a flyer photo" }}
                        <input
                            type="file"
                            class="sr-only"
                            accept="image/jpeg,image/png,image/webp"
                            disabled=move || scan_busy.get()
                            on:change=pick_photo
                        />
                    </label>
                    <p class="hint">"JPG, PNG or WebP, up to 5 MB. A clear photo of the whole flyer reads best."</p>
                    {move || scan_msg.get().map(|m| view! { <p class="form-msg" role="alert">{m}</p> })}
                    {move || {
                        scan.get()
                            .map(|s| {
                                let title = s.row["title"].as_str().unwrap_or_default().to_string();
                                let start = s.row["start_at"].as_str().unwrap_or_default().to_string();
                                let venue = s.row["venue"].as_str().unwrap_or_default().to_string();
                                let city = s.row["city"].as_str().unwrap_or_default().to_string();
                                let country = s.row["country"].as_str().unwrap_or_default().to_string();
                                let fee = s.row["fee"].as_str().unwrap_or_default().to_string();
                                let genres = s.row["genres"]
                                    .as_array()
                                    .map(|g| g.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", "))
                                    .unwrap_or_default();
                                match s.duplicate.clone() {
                                    Some(id) => {
                                        let found = ctx
                                            .feed
                                            .with(|f| f.as_ref().and_then(|f| f.events.iter().find(|e| e.id == id).cloned()));
                                        let line = match found {
                                            Some(e) => format!("{} — {}, {}", e.title, when(&e), place(&e)),
                                            None => format!("\"{title}\" at {venue}, {city}"),
                                        };
                                        view! {
                                            <p class="form-msg ok" role="status">
                                                "That night is already on G-RaveON: " {line} ". Nothing was added."
                                            </p>
                                        }
                                            .into_any()
                                    }
                                    None => {
                                        view! {
                                            <div class="ai-found">
                                                <p class="form-msg ok" role="status">
                                                    "Read this flyer: check it, then add it."
                                                </p>
                                                <strong>{title}</strong>
                                                <span class="when">{start.replace('T', " · ")}</span>
                                                <span class="place">{format!("{venue}, {city}, {country}")}</span>
                                                <span class="hint">{format!("Genres: {genres}")}</span>
                                                {(!fee.is_empty())
                                                    .then(|| view! { <span class="hint">{format!("Entry: {fee}")}</span> })}
                                                <div class="actions">
                                                    <button
                                                        class="button"
                                                        disabled=move || scan_busy.get()
                                                        on:click=add
                                                    >
                                                        {move || if scan_busy.get() { "Adding…" } else { "Add this event" }}
                                                    </button>
                                                    <button class="ghost" on:click=move |_| scan.set(None)>
                                                        "Not this one"
                                                    </button>
                                                </div>
                                            </div>
                                        }
                                            .into_any()
                                    }
                                }
                            })
                    }}
                </div>
            </Show>
        </DialogShell>
    }
}
