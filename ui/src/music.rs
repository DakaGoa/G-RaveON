//! Whether music is playing, for the hero's headphones. In the app Windows' own media session answers
//! even for sound the page cannot see: the YouTube embed is cross-origin, so its playback never reaches
//! this page's media session. The page's own players stay the fallback (they are the only view the
//! website has), and they are read first, because that costs nothing and needs no round trip.

use wasm_bindgen::{closure::Closure, JsCast};

/// True while the page's media session (the player it shares with the system) says "playing", or while
/// an <audio> or <video> element in the page is past its start and before its end.
fn page_playing() -> bool {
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

/// The page's own answer first, then the system's media session, which only the app can ask.
async fn playing() -> bool {
    page_playing() || crate::bridge::system_music().await
}

fn poll() {
    wasm_bindgen_futures::spawn_local(async { apply(playing().await) });
}

/// Follows the page, and in the app the system's media session, for the rest of the session, twice a
/// second at most: a media session reports no event when its state changes, so a slow poll stays the
/// simplest way to hear it start and stop.
pub fn watch() {
    poll();
    let tick = Closure::<dyn FnMut()>::new(poll);
    if let Some(win) = web_sys::window() {
        let _ = win.set_interval_with_callback_and_timeout_and_arguments_0(
            tick.as_ref().unchecked_ref(),
            2_000,
        );
    }
    tick.forget();
}
