//! Map view: one pin per place (all its events in the popup), coloured by genre family. Uses Leaflet
//! (bundled with the site) and OpenStreetMap tiles.
use crate::{bridge, ctx, fam_of, place, when};
use leptos::{html, prelude::*, task::spawn_local};
use rave_core::Event;
use std::collections::BTreeMap;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    type LMap;
    type Layer;
    #[wasm_bindgen(js_namespace = L, js_name = map)]
    fn new_map(el: &web_sys::HtmlElement, opts: &JsValue) -> LMap;
    #[wasm_bindgen(method, js_name = setView)]
    fn set_view(this: &LMap, center: &JsValue, zoom: f64) -> LMap;
    #[wasm_bindgen(method, js_name = fitBounds)]
    fn fit_bounds(this: &LMap, bounds: &JsValue, opts: &JsValue) -> LMap;
    #[wasm_bindgen(method)]
    fn remove(this: &LMap);
    #[wasm_bindgen(method, js_name = invalidateSize)]
    fn invalidate_size(this: &LMap);
    #[wasm_bindgen(js_namespace = L, js_name = tileLayer)]
    fn tile_layer(url: &str, opts: &JsValue) -> Layer;
    #[wasm_bindgen(js_namespace = L, js_name = layerGroup)]
    fn layer_group() -> Layer;
    #[wasm_bindgen(js_namespace = L, js_name = circleMarker)]
    fn circle_marker(at: &JsValue, opts: &JsValue) -> Layer;
    #[wasm_bindgen(method, js_name = addTo)]
    fn add_to(this: &Layer, map: &LMap) -> Layer;
    #[wasm_bindgen(method, js_name = addLayer)]
    fn add_layer(this: &Layer, layer: &Layer);
    #[wasm_bindgen(method, js_name = clearLayers)]
    fn clear_layers(this: &Layer);
    #[wasm_bindgen(method, js_name = bindPopup)]
    fn bind_popup(this: &Layer, html: &str) -> Layer;
}

fn js(v: serde_json::Value) -> JsValue {
    js_sys::JSON::parse(&v.to_string()).unwrap_or(JsValue::NULL)
}

/// Text from event sources must never become markup in a popup.
fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

fn colour(family: &str) -> &'static str {
    match family {
        "techno" => "#00e5ff",
        "house" => "#ff9a1f",
        "trance" => "#ff3ec8",
        _ => "#c6ff1a",
    }
}

struct Live {
    map: LMap,
    pins: Layer,
    me: Layer,
    fitted: bool,
}

#[component]
pub fn MapView(events: Memo<Vec<Event>>) -> impl IntoView {
    let ctx = ctx();
    let el = NodeRef::<html::Div>::new();
    let live: StoredValue<Option<Live>, LocalStorage> = StoredValue::new_local(None);
    let failed = RwSignal::new(false);
    let unplaced = move || events.with(|e| e.iter().filter(|e| e.lat.is_none()).count());

    Effect::new(move |_| {
        let evs = events.get();
        let here = ctx.here.get();
        let Some(div) = el.get() else { return };
        spawn_local(async move {
            if !bridge::load_script("leaflet/leaflet.js", "L").await {
                failed.set(true);
                return;
            }
            if live.with_value(Option::is_none) {
                let map = new_map(&div, &js(serde_json::json!({ "worldCopyJump": true, "minZoom": 2 })));
                // Standard OpenStreetMap tiles (no key needed); CSS darkens them to match the theme.
                tile_layer(
                    "https://tile.openstreetmap.org/{z}/{x}/{y}.png",
                    &js(serde_json::json!({
                        "maxZoom": 19,
                        "attribution": "&copy; <a href=\"https://www.openstreetmap.org/copyright\">OpenStreetMap</a> contributors"
                    })),
                )
                .add_to(&map);
                map.set_view(&js(serde_json::json!([45.0, 15.0])), 4.0);
                let pins = layer_group().add_to(&map);
                let me = layer_group().add_to(&map);
                live.set_value(Some(Live { map, pins, me, fitted: false }));
            }
            live.update_value(|l| {
                let Some(l) = l else { return };
                l.pins.clear_layers();
                // One pin per place; coordinates rounded so a club's nights share a pin.
                let mut places: BTreeMap<(i64, i64), Vec<&Event>> = BTreeMap::new();
                for e in &evs {
                    if let (Some(lat), Some(lon)) = (e.lat, e.lon) {
                        places.entry(((lat * 1000.0).round() as i64, (lon * 1000.0).round() as i64)).or_default().push(e);
                    }
                }
                let mut bounds = Vec::new();
                for group in places.values() {
                    let first = group[0];
                    let (lat, lon) = (first.lat.unwrap_or_default(), first.lon.unwrap_or_default());
                    bounds.push(serde_json::json!([lat, lon]));
                    let c = colour(&fam_of(first));
                    let radius = 6.0 + (group.len() as f64).ln() * 3.0;
                    let pin = circle_marker(
                        &js(serde_json::json!([lat, lon])),
                        &js(serde_json::json!({ "radius": radius, "color": c, "weight": 2, "fillColor": c, "fillOpacity": 0.45 })),
                    );
                    let mut html = format!("<div class=\"pop\"><b>{}</b>", esc(&place(first)));
                    for e in group.iter().take(8) {
                        html.push_str(&format!(
                            "<a href=\"{}\" data-open>{}</a><small>{}</small>",
                            esc(&bridge::event_href(&e.id)),
                            esc(&e.title),
                            esc(&when(e))
                        ));
                    }
                    if group.len() > 8 {
                        html.push_str(&format!("<small>and {} more: filter by this country to see all</small>", group.len() - 8));
                    }
                    html.push_str("</div>");
                    pin.bind_popup(&html);
                    l.pins.add_layer(&pin);
                }
                l.me.clear_layers();
                if let Some((lat, lon)) = here {
                    let dot = circle_marker(
                        &js(serde_json::json!([lat, lon])),
                        &js(serde_json::json!({ "radius": 8, "color": "#ffffff", "weight": 3, "fillColor": "#ffffff", "fillOpacity": 0.9 })),
                    );
                    dot.bind_popup("You are here");
                    l.me.add_layer(&dot);
                    l.map.set_view(&js(serde_json::json!([lat, lon])), 7.0);
                    l.fitted = true;
                } else if !l.fitted && !bounds.is_empty() {
                    l.map.fit_bounds(&js(serde_json::json!(bounds)), &js(serde_json::json!({ "padding": [30, 30], "maxZoom": 8 })));
                    l.fitted = true;
                }
                l.map.invalidate_size();
            });
        });
    });
    on_cleanup(move || {
        live.update_value(|l| {
            if let Some(l) = l.take() {
                l.map.remove();
            }
        })
    });

    let locate = move |_| {
        spawn_local(async move {
            match bridge::locate().await {
                Some(p) => ctx.here.set(Some(p)),
                None => ctx.toast.set(Some("Location isn't available. Allow it in the browser to see events near you.".into())),
            }
        })
    };

    view! {
        <div class="map-wrap">
            <div class="map" node_ref=el role="region" aria-label="Map of events"></div>
            <button class="near-me" on:click=locate>"◎ Near me"</button>
            <Show when=move || failed.get()>
                <p class="map-note">"The map couldn't load. Check your connection."</p>
            </Show>
            <Show when=move || { unplaced() > 0 }>
                <p class="map-note">{move || format!("{} events without a known place aren't on the map.", unplaced())}</p>
            </Show>
        </div>
    }
}
