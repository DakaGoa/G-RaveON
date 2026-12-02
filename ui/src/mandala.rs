//! The hero's UV string-art mandala: chords joining point i to point i*k on a circle,
//! with k drifting slowly so the figure morphs (cardioid, nephroid, star bursts...).
use std::cell::{Cell, RefCell};
use std::f64::consts::TAU;
use std::rc::Rc;
use wasm_bindgen::{prelude::*, JsCast};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

const POINTS: usize = 200;
/// How many pulses are travelling the chords at any moment.
const PULSES: usize = 22;

std::thread_local! {
    /// Counts starts: an older loop sees a newer count at its next frame and retires, so the hero
    /// can be switched off, or drawn on a fresh canvas, without reloading the page.
    static RUN: Cell<u32> = Cell::new(0);
}

pub fn start(canvas: HtmlCanvasElement, animate: bool) {
    let run = RUN.with(|r| {
        r.set(r.get().wrapping_add(1));
        r.get()
    });
    let Some(ctx) = canvas
        .get_context("2d")
        .ok()
        .flatten()
        .and_then(|c| c.dyn_into::<CanvasRenderingContext2d>().ok())
    else {
        return;
    };
    if !animate {
        draw(&canvas, &ctx, 61_000.0); // one still frame
        return;
    }
    let frame: Rc<RefCell<Option<Closure<dyn FnMut(f64)>>>> = Rc::default();
    let next = frame.clone();
    *frame.borrow_mut() = Some(Closure::new(move |t: f64| {
        if RUN.with(Cell::get) != run {
            return; // a newer start took over: this loop is done
        }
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

    // Neurons: a pulse runs one chord, then the node it lands on fires a ring. It rides the same
    // frame loop as the strings, so the whole ball is one animation rather than a second layer.
    for n in 0..PULSES {
        let i = (n * 9) % POINTS;
        let a = spin + i as f64 / POINTS as f64 * TAU;
        let b = spin + i as f64 * k / POINTS as f64 * TAU;
        let (x1, y1) = (cx + r * a.cos(), cy + r * a.sin());
        let (x2, y2) = (cx + r * b.cos(), cy + r * b.sin());
        // Each pulse has its own length of cycle, so they never march in step.
        let cycle = 2.1 + (n % 6) as f64 * 0.42;
        let travel = 0.66; // the rest of the cycle is the flare at the far node
        let p = ((t + n as f64 * 0.31) % cycle) / cycle;
        let e = if p < travel {
            let x = p / travel;
            x * x * (3.0 - 2.0 * x) // eases out as it reaches the node
        } else {
            1.0
        };
        let hue = (n as f64 * 47.0 + t * 26.0) % 360.0;
        // The trail behind the pulse, so it reads as something travelling rather than a dot.
        let tail = (e - 0.22).max(0.0);
        ctx.set_stroke_style_str(&format!("hsla({hue:.0},100%,72%,0.55)"));
        ctx.begin_path();
        ctx.move_to(x1 + (x2 - x1) * tail, y1 + (y2 - y1) * tail);
        ctx.line_to(x1 + (x2 - x1) * e, y1 + (y2 - y1) * e);
        ctx.stroke();
        // The pulse itself: a soft bloom, a tighter core, then the hot centre.
        let (px, py) = (x1 + (x2 - x1) * e, y1 + (y2 - y1) * e);
        for (size, alpha) in [(6.0, 0.16), (3.4, 0.34), (1.7, 0.95)] {
            ctx.set_fill_style_str(&format!("hsla({hue:.0},100%,{}, {alpha})", if size > 3.0 { 70 } else { 94 }));
            ctx.begin_path();
            let _ = ctx.arc(px, py, dpr * size, 0.0, TAU);
            ctx.fill();
        }
        // The node firing: a ring that grows out of it and fades.
        if p >= travel {
            let f = (p - travel) / (1.0 - travel);
            ctx.set_stroke_style_str(&format!("hsla({hue:.0},100%,80%,{:.3})", (1.0 - f) * 0.85));
            ctx.set_line_width(dpr * (1.2 + 1.6 * (1.0 - f)));
            ctx.begin_path();
            let _ = ctx.arc(x2, y2, dpr * (2.0 + 10.0 * f), 0.0, TAU);
            ctx.stroke();
            ctx.set_fill_style_str(&format!("hsla({hue:.0},100%,92%,{:.3})", (1.0 - f) * 0.7));
            ctx.begin_path();
            let _ = ctx.arc(x2, y2, dpr * 1.7, 0.0, TAU);
            ctx.fill();
        }
    }
}
