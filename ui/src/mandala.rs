//! The hero's UV string-art mandala: chords joining point i to point i*k on a circle,
//! with k drifting slowly so the figure morphs (cardioid, nephroid, star bursts...).
use std::{cell::RefCell, f64::consts::TAU, rc::Rc};
use wasm_bindgen::{prelude::*, JsCast};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

const POINTS: usize = 200;

pub fn start(canvas: HtmlCanvasElement) {
    let Some(ctx) = canvas
        .get_context("2d")
        .ok()
        .flatten()
        .and_then(|c| c.dyn_into::<CanvasRenderingContext2d>().ok())
    else {
        return;
    };
    if crate::bridge::reduced_motion() {
        draw(&canvas, &ctx, 61_000.0); // one still frame
        return;
    }
    let frame: Rc<RefCell<Option<Closure<dyn FnMut(f64)>>>> = Rc::default();
    let next = frame.clone();
    *frame.borrow_mut() = Some(Closure::new(move |t: f64| {
        draw(&canvas, &ctx, t + 61_000.0);
        request(next.borrow().as_ref().expect("frame"));
    }));
    request(frame.borrow().as_ref().expect("frame"));
}

fn request(f: &Closure<dyn FnMut(f64)>) {
    let _ = web_sys::window().expect("window").request_animation_frame(f.as_ref().unchecked_ref());
}

fn draw(canvas: &HtmlCanvasElement, ctx: &CanvasRenderingContext2d, t_ms: f64) {
    let dpr = web_sys::window().map_or(1.0, |w| w.device_pixel_ratio()).min(2.0);
    let (w, h) = (canvas.client_width() as f64 * dpr, canvas.client_height() as f64 * dpr);
    if w < 2.0 || h < 2.0 {
        return;
    }
    if canvas.width() != w as u32 || canvas.height() != h as u32 {
        canvas.set_width(w as u32);
        canvas.set_height(h as u32);
    }
    let t = t_ms / 1000.0;
    let phase = (t * 0.035) % 96.0; // k ping-pongs between 2 and 50
    let k = 2.0 + if phase < 48.0 { phase } else { 96.0 - phase };
    let (cx, cy, r) = (w / 2.0, h / 2.0, w.min(h) * 0.47);
    let spin = t * 0.04;

    ctx.clear_rect(0.0, 0.0, w, h);
    let _ = ctx.set_global_composite_operation("lighter");
    ctx.set_line_width(dpr);
    for i in 0..POINTS {
        let a = spin + i as f64 / POINTS as f64 * TAU;
        let b = spin + i as f64 * k / POINTS as f64 * TAU;
        let hue = (i as f64 / POINTS as f64 * 300.0 + t * 18.0) % 360.0;
        ctx.set_stroke_style_str(&format!("hsla({hue:.0},100%,62%,0.42)"));
        ctx.begin_path();
        ctx.move_to(cx + r * a.cos(), cy + r * a.sin());
        ctx.line_to(cx + r * b.cos(), cy + r * b.sin());
        ctx.stroke();
    }
    ctx.set_stroke_style_str("rgba(198,255,26,0.35)");
    ctx.begin_path();
    let _ = ctx.arc(cx, cy, r, 0.0, TAU);
    ctx.stroke();
}
