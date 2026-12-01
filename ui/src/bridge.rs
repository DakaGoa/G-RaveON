//! Platform bridge: inside the Tauri app (Windows/Android) calls go to the Rust backend,
//! on the website they use the hosted feed, localStorage and browser notifications.
use rave_core::Feed;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::json;
use std::cell::RefCell;
use wasm_bindgen::{prelude::*, JsCast};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Notification, NotificationOptions, NotificationPermission};

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"], js_name = invoke, catch)]
    async fn tauri_invoke(cmd: &str, args: JsValue) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "event"], js_name = listen)]
    fn tauri_listen(event: &str, handler: &Closure<dyn FnMut(JsValue)>) -> js_sys::Promise;
}

const SAVED_KEY: &str = "graveon.saved.v1";

fn window() -> web_sys::Window {
    web_sys::window().expect("window")
}

pub fn is_app() -> bool {
    js_sys::Reflect::has(&window(), &"__TAURI__".into()).unwrap_or(false)
}

pub fn warn(msg: &str) {
    web_sys::console::warn_1(&msg.into());
}

async fn invoke<T: DeserializeOwned>(cmd: &str, args: serde_json::Value) -> Result<T, String> {
    let args = js_sys::JSON::parse(&args.to_string()).map_err(|e| format!("{e:?}"))?;
    let out = tauri_invoke(cmd, args).await.map_err(|e| format!("{cmd}: {e:?}"))?;
    let text: String = js_sys::JSON::stringify(&out).map(String::from).unwrap_or_else(|_| "null".into());
    serde_json::from_str(&text).map_err(|e| format!("{cmd}: {e}"))
}

pub async fn load_feed() -> Feed {
    if is_app() {
        match invoke::<Feed>("get_events", json!({})).await {
            Ok(f) if !f.events.is_empty() => return f,
            Err(e) => warn(&e),
            _ => {}
        }
    }
    // Website: the feed CI refreshes every 12h. App: the bundled copy, until its first own scan lands.
    fetch_feed("events.json").await.unwrap_or_default()
}

async fn fetch_feed(url: &str) -> Option<Feed> {
    let resp: web_sys::Response = JsFuture::from(window().fetch_with_str(url)).await.ok()?.dyn_into().ok()?;
    if !resp.ok() {
        return None;
    }
    let text = JsFuture::from(resp.text().ok()?).await.ok()?.as_string()?;
    serde_json::from_str(&text).ok()
}

pub async fn scan_now() -> Option<Feed> {
    invoke("scan_now", json!({})).await.map_err(|e| warn(&e)).ok()
}

/// Calls `f` whenever the app's background scan finishes.
pub fn on_feed_updated(f: impl Fn() + 'static) {
    if !is_app() {
        return;
    }
    let cb = Closure::<dyn FnMut(JsValue)>::new(move |_| f());
    let _ = tauri_listen("events-updated", &cb);
    cb.forget(); // lives as long as the app
}

pub fn open_url(url: String) {
    wasm_bindgen_futures::spawn_local(async move {
        if let Err(e) = invoke::<()>("plugin:opener|open_url", json!({ "url": url })).await {
            warn(&e);
        }
    });
}

pub fn load_saved<T: DeserializeOwned>() -> Option<T> {
    let store = window().local_storage().ok()??;
    let raw = store.get_item(SAVED_KEY).ok()??;
    serde_json::from_str(&raw)
        .map_err(|_| {
            // Unreadable (e.g. older format): keep a copy instead of overwriting it with an empty list.
            let _ = store.set_item(&format!("{SAVED_KEY}.backup"), &raw);
        })
        .ok()
}

pub fn store_saved(v: &impl Serialize) {
    if let (Ok(Some(store)), Ok(json)) = (window().local_storage(), serde_json::to_string(v)) {
        let _ = store.set_item(SAVED_KEY, &json);
    }
}

#[derive(Serialize)]
pub struct Reminder {
    pub id: i32,
    pub title: String,
    pub body: String,
    /// RFC 3339 instant.
    pub at: String,
}

thread_local! {
    static WEB_TIMERS: RefCell<Vec<i32>> = const { RefCell::new(Vec::new()) };
}

/// Replaces every scheduled reminder with `list`.
pub async fn sync_reminders(list: Vec<Reminder>) {
    if is_app() {
        if let Err(e) = invoke::<()>("sync_reminders", json!({ "reminders": list })).await {
            warn(&e);
        }
        return;
    }
    let w = window();
    WEB_TIMERS.with(|t| t.borrow_mut().drain(..).for_each(|id| w.clear_timeout_with_handle(id)));
    if list.is_empty() || !js_sys::Reflect::has(&w, &"Notification".into()).unwrap_or(false) {
        return;
    }
    if Notification::permission() == NotificationPermission::Default {
        if let Ok(p) = Notification::request_permission() {
            let _ = JsFuture::from(p).await;
        }
    }
    if Notification::permission() != NotificationPermission::Granted {
        return;
    }
    let now = js_sys::Date::now();
    for r in list {
        let delay = js_sys::Date::parse(&r.at) - now;
        // shortcut: browsers only fire these while the tab is open (and setTimeout caps at ~24 days); the apps use OS scheduling.
        if !(0.0..2_000_000_000.0).contains(&delay) {
            continue;
        }
        let fire = Closure::once_into_js(move || {
            let opts = NotificationOptions::new();
            opts.set_body(&r.body);
            let _ = Notification::new_with_options(&r.title, &opts);
        });
        if let Ok(id) = w.set_timeout_with_callback_and_timeout_and_arguments_0(fire.unchecked_ref(), delay as i32) {
            WEB_TIMERS.with(|t| t.borrow_mut().push(id));
        }
    }
}

fn date_string(d: &js_sys::Date) -> String {
    format!("{:04}-{:02}-{:02}", d.get_full_year(), d.get_month() + 1, d.get_date())
}

/// Local date `n` days from today, "YYYY-MM-DD".
pub fn day_offset(n: u32) -> String {
    let d = js_sys::Date::new_0();
    d.set_date(d.get_date() + n);
    date_string(&d)
}

pub fn today() -> String {
    day_offset(0)
}

/// 0 = Sunday.
pub fn today_weekday() -> u32 {
    js_sys::Date::new_0().get_day()
}

pub fn epoch_ms(iso: &str) -> f64 {
    js_sys::Date::parse(iso)
}

pub fn iso(ms: f64) -> String {
    js_sys::Date::new(&JsValue::from_f64(ms)).to_iso_string().into()
}

pub fn wide_screen() -> bool {
    window().inner_width().ok().and_then(|v| v.as_f64()).is_some_and(|w| w > 720.0)
}

pub fn reduced_motion() -> bool {
    window()
        .match_media("(prefers-reduced-motion: reduce)")
        .ok()
        .flatten()
        .is_some_and(|m| m.matches())
}
