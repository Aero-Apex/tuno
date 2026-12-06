use crate::{player::audio, util};
use leptos::{html, prelude::*};
use std::{cell::RefCell, rc::Rc};
use wasm_bindgen::{closure::Closure, JsCast};
use web_sys::{AnalyserNode, AudioContext, AudioContextState};

thread_local! {
    static ANALYSER: RefCell<Option<AnalyserNode>> = const { RefCell::new(None) };
    static CTX: RefCell<Option<AudioContext>> = const { RefCell::new(None) };
    static READY: RefCell<Vec<(u32, Rc<dyn Fn(AnalyserNode)>)>> = const { RefCell::new(Vec::new()) };
    static LISTENING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static NEXT_ID: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Phones suspend Web Audio when the screen locks, and once <audio> is routed through it the music
/// would stop too, so on touch devices the visualizer stays off and playback is never routed.
fn is_touch_device() -> bool {
    util::media_matches("(pointer: coarse)")
}

fn ctx_running() -> bool {
    CTX.with(|c| c.borrow().as_ref().map(|c| c.state() == AudioContextState::Running).unwrap_or(false))
}

fn resume() {
    CTX.with(|c| {
        if let Some(c) = c.borrow().as_ref() {
            if let Ok(p) = c.resume() {
                leptos::task::spawn_local(async move {
                    let _ = wasm_bindgen_futures::JsFuture::from(p).await;
                });
            }
        }
    });
}

/// Routes the shared <audio> element through an analyser. It can only be connected once, and from then on
/// the sound only comes out while the context is running, so this is called only once it is.
fn connect() -> Option<AnalyserNode> {
    if let Some(a) = ANALYSER.with(|a| a.borrow().clone()) {
        return Some(a);
    }
    if !ctx_running() {
        return None;
    }
    let ctx = CTX.with(|c| c.borrow().clone())?;
    let src = ctx.create_media_element_source(&audio()).ok()?;
    let node = ctx.create_analyser().ok()?;
    node.set_fft_size(64);
    node.set_smoothing_time_constant(0.75);
    src.connect_with_audio_node(&node).ok()?;
    node.connect_with_audio_node(&ctx.destination()).ok()?;
    ANALYSER.with(|a| *a.borrow_mut() = Some(node.clone()));
    let listeners: Vec<_> = READY.with(|r| std::mem::take(&mut *r.borrow_mut()));
    for (_, f) in listeners {
        f(node.clone());
    }
    Some(node)
}

/// Returns the analyser if it is already set up. Otherwise it starts the audio context and returns None:
/// WebKit (Safari, the Mac app) keeps a context created without a click suspended, and routing the music
/// through a suspended context would make it play silently. The music plays directly until the context runs.
fn get_analyser() -> Option<AnalyserNode> {
    if is_touch_device() {
        return None;
    }
    if let Some(a) = ANALYSER.with(|a| a.borrow().clone()) {
        if !ctx_running() {
            resume();
        }
        return Some(a);
    }
    if CTX.with(|c| c.borrow().is_none()) {
        let ctx = AudioContext::new().ok()?;
        let cb = Closure::<dyn FnMut()>::new(|| {
            if ctx_running() {
                connect();
            } else if ANALYSER.with(|a| a.borrow().is_some()) && !audio().paused() {
                resume();
            }
        });
        let _ = ctx.add_event_listener_with_callback("statechange", cb.as_ref().unchecked_ref());
        cb.forget();
        CTX.with(|c| *c.borrow_mut() = Some(ctx));
    }
    if ctx_running() {
        return connect();
    }
    resume();
    None
}

/// Keep the audio graph running whenever playback starts (this is also the moment a click has just allowed it).
fn listen_for_play() {
    if LISTENING.with(|l| l.replace(true)) {
        return;
    }
    let cb = Closure::<dyn FnMut()>::new(|| {
        if CTX.with(|c| c.borrow().is_some()) && !ctx_running() {
            resume();
        } else {
            connect();
        }
    });
    let _ = audio().add_event_listener_with_callback("play", cb.as_ref().unchecked_ref());
    cb.forget();
}

struct Loop {
    raf: i32,
    cb: Option<Closure<dyn FnMut(f64)>>,
}

/// `on_cleanup` wants a Send closure; this page is single-threaded, so wrapping is safe.
fn send_wrapper(f: impl FnOnce() + 'static) -> impl FnOnce() + Send + Sync + 'static {
    struct W<F>(F);
    unsafe impl<F> Send for W<F> {}
    unsafe impl<F> Sync for W<F> {}
    let w = W(f);
    move || {
        let w = w;
        (w.0)()
    }
}

#[component]
pub fn Visualizer(#[prop(into, default = String::new())] class: String, #[prop(default = 12)] bars: usize) -> impl IntoView {
    if is_touch_device() {
        return ().into_any();
    }
    listen_for_play();
    let canvas = NodeRef::<html::Canvas>::new();

    Effect::new(move |_| {
        let Some(c) = canvas.get() else { return };
        let analyser: Rc<RefCell<Option<AnalyserNode>>> = Rc::new(RefCell::new(get_analyser()));
        let on_screen = Rc::new(std::cell::Cell::new(true));
        let color = Rc::new(RefCell::new(String::new()));
        let lp: Rc<RefCell<Loop>> = Rc::new(RefCell::new(Loop { raf: 0, cb: None }));
        let data = Rc::new(RefCell::new([0u8; 32])); // fftSize 64 gives 32 frequency bins
        let last = Rc::new(std::cell::Cell::new(0.0f64));

        // Animate only while the bar is on screen, the tab is visible and music is playing; otherwise the loop stops.
        let wanted = {
            let (a, os) = (analyser.clone(), on_screen.clone());
            Rc::new(move || a.borrow().is_some() && os.get() && !audio().paused() && !util::document().hidden())
        };

        let draw = {
            let (c, a, lp, wanted, color, data, last) = (c.clone(), analyser.clone(), lp.clone(), wanted.clone(), color.clone(), data.clone(), last.clone());
            move |now: f64| {
                let g = c.get_context("2d").ok().flatten().and_then(|g| g.dyn_into::<web_sys::CanvasRenderingContext2d>().ok());
                let Some(g) = g else { return };
                if !wanted() {
                    lp.borrow_mut().raf = 0;
                    g.clear_rect(0.0, 0.0, c.width() as f64, c.height() as f64);
                    return;
                }
                // Schedule the next frame first, like the original.
                let id = lp.borrow().cb.as_ref().and_then(|cb| util::window().request_animation_frame(cb.as_ref().unchecked_ref()).ok());
                if let Some(id) = id {
                    lp.borrow_mut().raf = id;
                }
                let Some(an) = a.borrow().clone() else { return };
                if now - last.get() < 33.0 {
                    return; // ~30 fps is plenty for a few bars
                }
                last.set(now);
                let dpr = util::window().device_pixel_ratio();
                let (w, h) = (c.client_width() as f64 * dpr, c.client_height() as f64 * dpr);
                // Hidden canvases (e.g. the desktop player bar on a phone) have no size; nothing to draw.
                if w < bars as f64 * 3.0 || h <= 0.0 {
                    return;
                }
                if c.width() as f64 != w {
                    c.set_width(w as u32);
                }
                if c.height() as f64 != h {
                    c.set_height(h as u32);
                }
                let mut d = data.borrow_mut();
                an.get_byte_frequency_data(&mut d[..]);
                g.clear_rect(0.0, 0.0, w, h);
                g.set_fill_style_str(&format!("rgb({})", color.borrow()));
                let gap = 2.0 * dpr;
                let bw = (w - gap * (bars as f64 - 1.0)) / bars as f64;
                for i in 0..bars {
                    let idx = (((i as f64 / bars as f64) * d.len() as f64 * 0.8).floor() as usize).min(d.len() - 1);
                    let v = d[idx] as f64 / 255.0;
                    let bh = (2.0 * dpr).max(v * h);
                    g.begin_path();
                    let r = (bw.min(bh) / 2.0).max(0.0);
                    let _ = g.round_rect_with_f64(i as f64 * (bw + gap), h - bh, bw, bh, r);
                    g.fill();
                }
            }
        };
        lp.borrow_mut().cb = Some(Closure::new(draw));

        let start = {
            let (lp, wanted, color) = (lp.clone(), wanted.clone(), color.clone());
            Rc::new(move || {
                if lp.borrow().raf == 0 && wanted() {
                    // The accent color is read when playback starts, not every frame: reading computed styles is slow.
                    if let Some(root) = util::document().document_element() {
                        if let Ok(Some(s)) = util::window().get_computed_style(&root) {
                            let v = s.get_property_value("--c-accent").unwrap_or_default();
                            *color.borrow_mut() = v.trim().split(' ').collect::<Vec<_>>().join(",");
                        }
                    }
                    let id = lp.borrow().cb.as_ref().and_then(|cb| util::window().request_animation_frame(cb.as_ref().unchecked_ref()).ok());
                    if let Some(id) = id {
                        lp.borrow_mut().raf = id;
                    }
                }
            })
        };

        // The analyser may only become available later, once the audio context is allowed to run.
        let id = NEXT_ID.with(|n| {
            n.set(n.get() + 1);
            n.get()
        });
        if analyser.borrow().is_none() {
            let (a, s) = (analyser.clone(), start.clone());
            READY.with(|r| {
                r.borrow_mut().push((
                    id,
                    Rc::new(move |node| {
                        *a.borrow_mut() = Some(node);
                        s();
                    }),
                ))
            });
        }

        let (s2, os) = (start.clone(), on_screen.clone());
        let io_cb = Closure::<dyn FnMut(js_sys::Array)>::new(move |entries: js_sys::Array| {
            if let Ok(e) = entries.get(0).dyn_into::<web_sys::IntersectionObserverEntry>() {
                os.set(e.is_intersecting());
                s2();
            }
        });
        let observer = web_sys::IntersectionObserver::new(io_cb.as_ref().unchecked_ref()).ok();
        if let Some(o) = &observer {
            o.observe(&c);
        }
        let s3 = start.clone();
        let play_cb = Closure::<dyn FnMut()>::new(move || s3());
        let _ = audio().add_event_listener_with_callback("play", play_cb.as_ref().unchecked_ref());
        let _ = util::document().add_event_listener_with_callback("visibilitychange", play_cb.as_ref().unchecked_ref());
        start();

        let lp2 = lp.clone();
        on_cleanup(send_wrapper(move || {
            READY.with(|r| r.borrow_mut().retain(|(i, _)| *i != id));
            if let Some(o) = &observer {
                o.disconnect();
                let _ = o.take_records();
            }
            let _ = audio().remove_event_listener_with_callback("play", play_cb.as_ref().unchecked_ref());
            let _ = util::document().remove_event_listener_with_callback("visibilitychange", play_cb.as_ref().unchecked_ref());
            let raf = lp2.borrow().raf;
            let _ = util::window().cancel_animation_frame(raf);
            lp2.borrow_mut().cb = None;
            drop(io_cb);
        }));
    });

    view! { <canvas node_ref=canvas class=class aria-hidden="true"></canvas> }.into_any()
}
