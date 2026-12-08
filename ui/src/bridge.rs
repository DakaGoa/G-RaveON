//! Platform bridge: inside the Tauri app (Windows/Android) calls go to the Rust backend,
//! on the website they use the hosted feed, localStorage and browser notifications.
use leptos::prelude::RwSignal;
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
            Ok(mut f) if !f.events.is_empty() => {
                f.upgrade_images();
                return f;
            }
            Err(e) => warn(&e),
            _ => {}
        }
    }
    // Website: the feed CI refreshes every 12h. App: the bundled copy, until its first own scan lands.
    fetch_feed("events.json")
        .await
        .map(|mut f| {
            f.upgrade_images();
            f
        })
        .unwrap_or_default()
}

async fn fetch_feed(url: &str) -> Option<Feed> {
    // Revalidate with the server each time, so a fresh scan shows up as soon as it is deployed.
    let init = web_sys::RequestInit::new();
    init.set_cache(web_sys::RequestCache::NoCache);
    let req = web_sys::Request::new_with_str_and_init(url, &init).ok()?;
    let resp: web_sys::Response = JsFuture::from(window().fetch_with_request(&req)).await.ok()?.dyn_into().ok()?;
    if !resp.ok() {
        return None;
    }
    let text = JsFuture::from(resp.text().ok()?).await.ok()?.as_string()?;
    serde_json::from_str(&text).ok()
}

pub async fn scan_now() -> Option<Feed> {
    invoke("scan_now", json!({})).await.map_err(|e| warn(&e)).ok()
}

/// Whether the operating system's media session reports music playing (the Windows app). The website
/// has no such view, so it answers false and the page's own players are all there is.
pub async fn system_music() -> bool {
    if !is_app() {
        return false;
    }
    invoke::<bool>("music_playing", json!({})).await.unwrap_or(false)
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
    load_json(SAVED_KEY)
}

pub fn store_saved(v: &impl Serialize) {
    store_json(SAVED_KEY, v);
}

pub const FILTERS_KEY: &str = "graveon.filters.v1";

pub fn load_json<T: DeserializeOwned>(key: &str) -> Option<T> {
    let store = window().local_storage().ok()??;
    let raw = store.get_item(key).ok()??;
    serde_json::from_str(&raw)
        .map_err(|_| {
            // Unreadable (e.g. older format): keep a copy instead of overwriting it.
            let _ = store.set_item(&format!("{key}.backup"), &raw);
        })
        .ok()
}

pub fn store_json(key: &str, v: &impl Serialize) {
    if let (Ok(Some(store)), Ok(json)) = (window().local_storage(), serde_json::to_string(v)) {
        let _ = store.set_item(key, &json);
    }
}

pub fn remove_key(key: &str) {
    if let Ok(Some(store)) = window().local_storage() {
        let _ = store.remove_item(key);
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

/// The date `n` days after `date` ("YYYY-MM-DD").
pub fn day_offset_from(date: &str, n: u32) -> String {
    let d = js_sys::Date::new(&JsValue::from_str(&format!("{date}T12:00:00")));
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

thread_local! {
    /// The open event was pushed by a click here, so closing can just go back in history.
    static OPENED_HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Event id from a `#event=<id>` link (shareable on the website).
pub fn hash_event() -> Option<String> {
    let id = hash_param("event").filter(|id| !id.is_empty());
    if id.is_none() {
        OPENED_HERE.with(|o| o.set(false));
    }
    id
}

/// A `key=value` from the URL fragment (`#event=…`, `#calendar=…`, or the sign-in redirect's tokens).
pub fn hash_param(key: &str) -> Option<String> {
    let hash = window().location().hash().ok()?;
    hash.trim_start_matches('#').split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        (k == key).then(|| js_sys::decode_uri_component(v).ok().map(String::from)).flatten()
    })
}

/// The URL fragment is exactly `#<name>` (e.g. `#admin`).
pub fn hash_is(name: &str) -> bool {
    window().location().hash().ok().is_some_and(|h| h.strip_prefix('#') == Some(name))
}

pub async fn sleep(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let _ = window().set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
    });
    let _ = JsFuture::from(promise).await;
}

/// Some(true) allowed, Some(false) blocked, None not decided yet (website); apps always notify.
pub fn notifications_allowed() -> Option<bool> {
    if is_app() {
        return Some(true);
    }
    if !js_sys::Reflect::has(&window(), &"Notification".into()).unwrap_or(false) {
        return Some(false);
    }
    match Notification::permission() {
        NotificationPermission::Granted => Some(true),
        NotificationPermission::Denied => Some(false),
        _ => None,
    }
}

/// Closes whatever the fragment opened (a shared calendar).
pub fn clear_and_close() {
    let _ = window().location().set_hash("");
}

/// Drops the fragment from the address bar without adding a history step.
pub fn clear_hash() {
    let loc = window().location();
    let path = format!("{}{}", loc.pathname().unwrap_or_default(), loc.search().unwrap_or_default());
    if let Ok(h) = window().history() {
        let _ = h.replace_state_with_url(&JsValue::NULL, "", Some(&path));
    }
}

/// Public address of the website (links shared from the apps point there too).
pub fn site_url() -> String {
    if is_app() {
        return "https://dakagoa.github.io/G-RaveON/".into();
    }
    let loc = window().location();
    format!("{}{}", loc.origin().unwrap_or_default(), loc.pathname().unwrap_or_default())
}

pub fn event_href(id: &str) -> String {
    format!("#event={}", String::from(js_sys::encode_uri_component(id)))
}

pub fn mark_opened() {
    OPENED_HERE.with(|o| o.set(true));
}

pub fn close_event() {
    if OPENED_HERE.with(|o| o.replace(false)) {
        if let Ok(h) = window().history() {
            let _ = h.back();
            return;
        }
    }
    let _ = window().location().set_hash("");
}

pub fn encode(text: &str) -> String {
    js_sys::encode_uri_component(text).into()
}

pub fn lock_scroll(lock: bool) {
    if let Some(body) = window().document().and_then(|d| d.body()) {
        let _ = body.class_list().toggle_with_force("noscroll", lock);
    }
}

/// v2: the first version stored "uv" for every visitor, not only those who picked it, so it is ignored.
const THEME_KEY: &str = "graveon.theme.v2";

/// The theme the person picked; Dark when they never chose.
pub fn load_theme() -> String {
    window()
        .local_storage()
        .ok()
        .flatten()
        .and_then(|s| s.get_item(THEME_KEY).ok().flatten())
        .filter(|t| t == "dark" || t == "uv")
        .unwrap_or_else(|| "dark".into())
}

pub fn save_theme(theme: &str) {
    if let Ok(Some(store)) = window().local_storage() {
        let _ = store.set_item(THEME_KEY, theme);
    }
}

pub fn apply_theme(theme: &str) {
    let Some(doc) = window().document() else { return };
    if let Some(root) = doc.document_element() {
        let _ = root.set_attribute("data-theme", theme);
    }
    if let Ok(Some(meta)) = doc.query_selector("meta[name=theme-color]") {
        let _ = meta.set_attribute("content", if theme == "dark" { "#000000" } else { "#0d0524" });
    }
}

const MOTION_KEY: &str = "graveon.motion.v1";

/// Phones with "Remove animations" turned on report reduced motion, which stops the hero and the
/// glowing cards. The Settings switch can override that; without a choice the system wins. The phone
/// app starts with animations off: its WebView repaints every animated layer on the CPU.
pub fn motion_on() -> bool {
    match load_json::<String>(MOTION_KEY).as_deref() {
        Some("on") => true,
        Some("off") => false,
        _ => !reduced_motion() && (wide_screen() || !is_app()),
    }
}

pub fn save_motion(on: bool) {
    store_json(MOTION_KEY, &if on { "on" } else { "off" });
    apply_motion();
}

/// Puts the choice on <html>, so the stylesheet can allow or stop animations without a re-render.
pub fn apply_motion() {
    let Some(doc) = window().document() else { return };
    let Some(root) = doc.document_element() else { return };
    match load_json::<String>(MOTION_KEY).as_deref() {
        Some(v @ ("on" | "off")) => {
            let _ = root.set_attribute("data-motion", v);
        }
        // No choice saved: leave the stylesheet to it, except in the app on a phone.
        _ if is_app() && !wide_screen() => {
            let _ = root.set_attribute("data-motion", "off");
        }
        _ => {
            let _ = root.remove_attribute("data-motion");
        }
    }
}

std::thread_local! {
    /// The Settings choice, so the hero's loop can follow it without a reload.
    static MOTION: RwSignal<bool> = RwSignal::new(motion_on());
}

/// The current Animations choice, reactive so the hero starts or stops in place.
pub fn motion() -> RwSignal<bool> {
    MOTION.with(|m| *m)
}

fn js_err(e: JsValue) -> String {
    e.as_string().unwrap_or_else(|| format!("{e:?}"))
}

/// One HTTP request; Err only when the network itself failed (no answer at all).
/// `body` is text or a file (`web_sys::File` as `JsValue`).
pub async fn http(method: &str, url: &str, headers: &[(&str, String)], body: Option<&JsValue>) -> Result<(u16, String), String> {
    let init = web_sys::RequestInit::new();
    init.set_method(method);
    let h = web_sys::Headers::new().map_err(js_err)?;
    for (k, v) in headers {
        h.set(k, v).map_err(js_err)?;
    }
    init.set_headers(&h);
    if let Some(b) = body {
        init.set_body(b);
    }
    let req = web_sys::Request::new_with_str_and_init(url, &init).map_err(js_err)?;
    let resp: web_sys::Response =
        JsFuture::from(window().fetch_with_request(&req)).await.map_err(js_err)?.dyn_into().map_err(js_err)?;
    let text = JsFuture::from(resp.text().map_err(js_err)?).await.map_err(js_err)?.as_string().unwrap_or_default();
    Ok((resp.status(), text))
}

/// A JSON POST to an outside service; Err only when the network itself failed.
pub async fn post_json(url: &str, body: &str) -> Result<(u16, String), String> {
    let headers = [("Content-Type", "application/json".to_string())];
    http("POST", url, &headers, Some(&JsValue::from_str(body))).await
}

fn call_method(target: &JsValue, name: &str, args: &[&JsValue]) -> Option<JsValue> {
    let f = js_sys::Reflect::get(target, &name.into()).ok()?.dyn_into::<js_sys::Function>().ok()?;
    let args: js_sys::Array = args.iter().copied().collect();
    f.apply(target, &args).ok()
}

/// Native share sheet where there is one, else copies the link. Returns what to tell the person.
pub async fn share(title: &str, url: &str) -> Option<&'static str> {
    let nav: JsValue = window().navigator().into();
    let data = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&data, &"title".into(), &title.into());
    let _ = js_sys::Reflect::set(&data, &"url".into(), &url.into());
    if let Some(p) = call_method(&nav, "share", &[&data]).and_then(|p| p.dyn_into::<js_sys::Promise>().ok()) {
        return JsFuture::from(p).await.ok().map(|_| "Shared"); // dismissing the sheet is not an error worth showing
    }
    copy_text(url).await.then_some("Link copied")
}

pub async fn copy_text(text: &str) -> bool {
    let nav: JsValue = window().navigator().into();
    let Ok(clipboard) = js_sys::Reflect::get(&nav, &"clipboard".into()) else { return false };
    match call_method(&clipboard, "writeText", &[&text.into()]).and_then(|p| p.dyn_into::<js_sys::Promise>().ok()) {
        Some(p) => JsFuture::from(p).await.is_ok(),
        None => false,
    }
}

/// The device's position (asks for permission); None when refused or unavailable.
pub async fn locate() -> Option<(f64, f64)> {
    let nav: JsValue = window().navigator().into();
    let geo = js_sys::Reflect::get(&nav, &"geolocation".into()).ok().filter(|g| !g.is_undefined())?;
    let promise = js_sys::Promise::new(&mut |resolve, reject| {
        let opts = js_sys::Object::new();
        let _ = js_sys::Reflect::set(&opts, &"timeout".into(), &15_000.into());
        let _ = call_method(&geo, "getCurrentPosition", &[&resolve, &reject, &opts]);
    });
    let pos = JsFuture::from(promise).await.ok()?;
    let coords = js_sys::Reflect::get(&pos, &"coords".into()).ok()?;
    let get = |k: &str| js_sys::Reflect::get(&coords, &k.into()).ok().and_then(|v| v.as_f64());
    get("latitude").zip(get("longitude"))
}

/// Asks once for permission to show alerts (website); the apps ask natively when scheduling.
pub async fn ask_notification_permission() {
    if is_app() || !js_sys::Reflect::has(&window(), &"Notification".into()).unwrap_or(false) {
        return;
    }
    if Notification::permission() == NotificationPermission::Default {
        if let Ok(p) = Notification::request_permission() {
            let _ = JsFuture::from(p).await;
        }
    }
}

pub fn notify(title: &str, body: &str) {
    if is_app() {
        let args = json!({ "options": { "title": title, "body": body } });
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(e) = invoke::<serde_json::Value>("plugin:notification|notify", args).await {
                warn(&e);
            }
        });
    } else if js_sys::Reflect::has(&window(), &"Notification".into()).unwrap_or(false)
        && Notification::permission() == NotificationPermission::Granted
    {
        let opts = NotificationOptions::new();
        opts.set_body(body);
        let _ = Notification::new_with_options(title, &opts);
    }
}

/// Loads a script once (used for the map library, which only the map view needs).
pub async fn load_script(src: &str, global: &str) -> bool {
    if js_sys::Reflect::has(&window(), &global.into()).unwrap_or(false) {
        return true;
    }
    let Some(doc) = window().document() else { return false };
    let Ok(el) = doc.create_element("script") else { return false };
    let _ = el.set_attribute("src", src);
    let promise = js_sys::Promise::new(&mut |resolve, reject| {
        let _ = js_sys::Reflect::set(&el, &"onload".into(), &resolve);
        let _ = js_sys::Reflect::set(&el, &"onerror".into(), &reject);
    });
    let Some(body) = doc.body() else { return false };
    if body.append_child(&el).is_err() {
        return false;
    }
    JsFuture::from(promise).await.is_ok()
}

/// Makes the website installable and usable offline.
pub fn register_service_worker() {
    if is_app() {
        return;
    }
    let nav: JsValue = window().navigator().into();
    if let Ok(sw) = js_sys::Reflect::get(&nav, &"serviceWorker".into()) {
        if !sw.is_undefined() {
            let _ = call_method(&sw, "register", &[&"sw.js".into()]);
        }
    }
}

thread_local! {
    static INSTALL_PROMPT: RefCell<Option<JsValue>> = const { RefCell::new(None) };
}

/// Calls `f` when the browser offers to install the site as an app.
pub fn on_install_available(f: impl Fn() + 'static) {
    if is_app() {
        return;
    }
    let cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |e: web_sys::Event| {
        e.prevent_default();
        INSTALL_PROMPT.with(|p| *p.borrow_mut() = Some(e.into()));
        f();
    });
    let _ = window().add_event_listener_with_callback("beforeinstallprompt", cb.as_ref().unchecked_ref());
    cb.forget();
}

pub fn install() {
    if let Some(prompt) = INSTALL_PROMPT.with(|p| p.borrow_mut().take()) {
        let _ = call_method(&prompt, "prompt", &[]);
    }
}

pub fn now_ms() -> f64 {
    js_sys::Date::now()
}

/// Wall time "YYYY-MM-DDTHH:MM" read as this device's local time -> RFC 3339 UTC.
pub fn local_to_utc(wall: &str) -> Option<String> {
    let ms = js_sys::Date::new(&JsValue::from_str(wall)).get_time();
    (!ms.is_nan()).then(|| iso(ms))
}

pub fn after(ms: i32, f: impl FnOnce() + 'static) {
    let cb = Closure::once_into_js(f);
    let _ = window().set_timeout_with_callback_and_timeout_and_arguments_0(cb.unchecked_ref(), ms);
}

/// A flyer that failed to load: try the next size down (`full` -> `large` -> `medium`).
pub fn smaller_flyer(ev: &web_sys::Event) {
    let Some(target) = ev.target() else { return };
    let src = js_sys::Reflect::get(&target, &"src".into())
        .ok()
        .and_then(|v| v.as_string())
        .unwrap_or_default();
    let smaller = if src.contains("/flyer/full/") {
        src.replace("/flyer/full/", "/flyer/large/")
    } else if src.contains("/flyer/large/") {
        src.replace("/flyer/large/", "/flyer/medium/")
    } else {
        return;
    };
    let _ = js_sys::Reflect::set(&target, &"src".into(), &smaller.into());
}

pub fn reduced_motion() -> bool {
    window()
        .match_media("(prefers-reduced-motion: reduce)")
        .ok()
        .flatten()
        .is_some_and(|m| m.matches())
}
