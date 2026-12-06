//! Cover colors: picks a vivid color from a picture, and the tint pages give the top bar.

use crate::{theme::rgb_to_hex, util::img};
use leptos::prelude::*;
use std::{cell::RefCell, collections::HashMap, rc::Rc};
use wasm_bindgen::{closure::Closure, JsCast};

thread_local! {
    static CACHE: RefCell<HashMap<String, Option<String>>> = RefCell::new(HashMap::new());
}

fn cached(src: &str) -> Option<Option<String>> {
    CACHE.with(|c| c.borrow().get(src).cloned())
}

/// Picks a vivid, mid-brightness color from an image (same-origin covers only).
pub async fn extract_color(src: &str) -> Option<String> {
    if let Some(c) = cached(src) {
        return c;
    }
    let result = extract(src).await;
    CACHE.with(|c| c.borrow_mut().insert(src.to_string(), result.clone()));
    result
}

async fn extract(src: &str) -> Option<String> {
    let image = web_sys::HtmlImageElement::new().ok()?;
    image.set_cross_origin(Some("anonymous"));
    let chan = Chan::<bool>(Rc::new(RefCell::new((None, None))));
    let (c1, c2) = (chan.clone(), chan.clone());
    let onload = Closure::once(move || c1.send(true));
    let onerror = Closure::once(move || c2.send(false));
    image.set_onload(Some(onload.as_ref().unchecked_ref()));
    image.set_onerror(Some(onerror.as_ref().unchecked_ref()));
    image.set_src(src);
    let ok = chan.recv().await;
    drop((onload, onerror));
    if !ok {
        return None;
    }
    let size = 24u32;
    let canvas: web_sys::HtmlCanvasElement = crate::util::document().create_element("canvas").ok()?.dyn_into().ok()?;
    canvas.set_width(size);
    canvas.set_height(size);
    let ctx: web_sys::CanvasRenderingContext2d = canvas.get_context("2d").ok()??.dyn_into().ok()?;
    ctx.draw_image_with_html_image_element_and_dw_and_dh(&image, 0.0, 0.0, size as f64, size as f64).ok()?;
    let data = ctx.get_image_data(0.0, 0.0, size as f64, size as f64).ok()?.data().0;

    let mut buckets: HashMap<(u8, u8, u8), ([f64; 3], f64)> = HashMap::new();
    for px in data.chunks_exact(4) {
        let (r, g, b) = (px[0], px[1], px[2]);
        let e = buckets.entry((r >> 5, g >> 5, b >> 5)).or_insert(([0.0; 3], 0.0));
        e.0[0] += r as f64;
        e.0[1] += g as f64;
        e.0[2] += b as f64;
        e.1 += 1.0;
    }
    let mut best = [80.0, 80.0, 80.0];
    let mut best_score = -1.0;
    // HashMap order is random; sort so that ties always give the same color.
    let mut all: Vec<_> = buckets.into_iter().collect();
    all.sort_by_key(|(k, _)| *k);
    for (_, (c, n)) in all {
        let (r, g, b) = (c[0] / n, c[1] / n, c[2] / n);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let sat = if max == 0.0 { 0.0 } else { (max - min) / max };
        let light = (max + min) / 2.0 / 255.0;
        let score = n * (0.3 + sat) * if light > 0.12 && light < 0.85 { 1.0 } else { 0.2 };
        if score > best_score {
            best_score = score;
            best = [r, g, b];
        }
    }
    // Keep it readable behind white text.
    let max = best[0].max(best[1]).max(best[2]);
    if max > 200.0 {
        best = best.map(|x| x * 200.0 / max);
    }
    if max < 70.0 {
        best = best.map(|x| x + (70.0 - max));
    }
    Some(rgb_to_hex(best))
}

/// A one-shot channel for a single value (enough to await a DOM event).
struct Chan<T>(Rc<RefCell<(Option<T>, Option<std::task::Waker>)>>);
impl<T> Clone for Chan<T> {
    fn clone(&self) -> Self {
        Chan(self.0.clone())
    }
}
impl<T> Chan<T> {
    fn send(&self, v: T) {
        let mut s = self.0.borrow_mut();
        s.0 = Some(v);
        if let Some(w) = s.1.take() {
            w.wake();
        }
    }
    fn recv(&self) -> impl std::future::Future<Output = T> + '_ {
        std::future::poll_fn(move |cx| {
            let mut s = self.0.borrow_mut();
            match s.0.take() {
                Some(v) => std::task::Poll::Ready(v),
                None => {
                    s.1 = Some(cx.waker().clone());
                    std::task::Poll::Pending
                }
            }
        })
    }
}

/// The cover's color (only same-origin covers can be read).
pub fn use_cover_color(raw: Signal<Option<String>>) -> Signal<Option<String>> {
    let color = RwSignal::new(None::<String>);
    let gen = StoredValue::new(0u64);
    Effect::new(move |_| {
        // The color only needs a thumbnail, so the smallest size will do.
        let src = img(raw.get().as_deref(), Some(32.0));
        let id = gen.get_value() + 1;
        gen.set_value(id);
        match src {
            Some(src) if src.starts_with('/') => {
                if let Some(c) = cached(&src) {
                    color.set(c);
                    return;
                }
                color.set(None);
                leptos::task::spawn_local(async move {
                    let c = extract_color(&src).await;
                    if gen.try_get_value() == Some(id) {
                        let _ = color.try_set(c);
                    }
                });
            }
            _ => color.set(None),
        }
    });
    color.into()
}

/// Pages can tint the sticky top bar with their header color.
#[derive(Clone, Copy)]
pub struct HeaderTint(pub RwSignal<Option<String>>);

pub fn use_header_tint() -> RwSignal<Option<String>> {
    expect_context::<HeaderTint>().0
}
