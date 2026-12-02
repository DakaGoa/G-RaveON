//! Whether music is playing, for the hero's headphones. The webview only sees its own page, so this
//! reads the two ways the page can know: an <audio> or <video> element that is running, or a media
//! session (the player the page shares with the system) that reports "playing". Music playing in
//! another program is invisible from here.

use wasm_bindgen::{closure::Closure, JsCast};

/// True while something audible in the page is past its start and before its end, or while the page's
/// media session says it is playing.
fn playing() -> bool {
    let Some(win) = web_sys::window() else {
        return false;
    };
    let session = js_sys::Reflect::get(&win.navigator(), &"mediaSession".into()).ok();
    if let Some(state) = session
        .filter(|s| !s.is_undefined() && !s.is_null())
        .and_then(|s| js_sys::Reflect::get(&s, &"playbackState".into()).ok())
    {
        if state.as_string().as_deref() == Some("playing") {
            return true;
        }
    }
    let Some(doc) = win.document() else {
        return false;
    };
    let Ok(list) = doc.query_selector_all("audio, video") else {
        return false;
    };
    (0..list.length()).any(|i| {
        let Some(node) = list.get(i) else {
            return false;
        };
        let media: &web_sys::HtmlMediaElement = node.unchecked_ref();
        !media.paused() && !media.ended()
    })
}

/// Writes data-music="on" on <html>, the same way the Animations choice writes data-motion, so the
/// stylesheet starts or stops the headphone animation without a re-render.
fn apply(on: bool) {
    let root = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.document_element());
    let Some(root) = root else { return };
    if on {
        let _ = root.set_attribute("data-music", "on");
    } else {
        let _ = root.remove_attribute("data-music");
    }
}

/// Follows the page for the rest of the session, twice a second at most: a media session reports no
/// event when its state changes, so a slow poll stays the simplest way to hear it start and stop.
pub fn watch() {
    apply(playing());
    let tick = Closure::<dyn FnMut()>::new(|| apply(playing()));
    if let Some(win) = web_sys::window() {
        let _ = win.set_interval_with_callback_and_timeout_and_arguments_0(
            tick.as_ref().unchecked_ref(),
            2_000,
        );
    }
    tick.forget();
}
