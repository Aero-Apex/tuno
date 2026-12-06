//! Small helpers: browser access, formatting, storage, cover URLs.

use serde::{de::DeserializeOwned, Serialize};
use wasm_bindgen::JsCast;

pub fn window() -> web_sys::Window {
    web_sys::window().expect("no window")
}
pub fn document() -> web_sys::Document {
    window().document().expect("no document")
}
pub fn now_ms() -> f64 {
    js_sys::Date::now()
}

// ---- localStorage ----

fn storage() -> Option<web_sys::Storage> {
    window().local_storage().ok().flatten()
}
pub fn ls_get(key: &str) -> Option<String> {
    storage()?.get_item(key).ok().flatten()
}
pub fn ls_set(key: &str, value: &str) {
    if let Some(s) = storage() {
        let _ = s.set_item(key, value);
    }
}
pub fn stored<T: DeserializeOwned>(key: &str) -> Option<T> {
    serde_json::from_str(&ls_get(key)?).ok()
}
pub fn store<T: Serialize>(key: &str, v: &T) {
    if let Ok(s) = serde_json::to_string(v) {
        ls_set(key, &s);
    }
}

/// The app used to be called Vide. Move this browser's saved theme, queue, recent searches and sort order
/// from the old "vide-" keys to "tuno-" ones. Must run before anything reads them.
pub fn migrate_storage() {
    let Some(s) = storage() else { return };
    let len = s.length().unwrap_or(0);
    let old: Vec<String> = (0..len).filter_map(|i| s.key(i).ok().flatten()).filter(|k| k.starts_with("vide-")).collect();
    for key in old {
        let next = format!("tuno-{}", &key[5..]);
        if s.get_item(&next).ok().flatten().is_none() {
            if let Some(v) = s.get_item(&key).ok().flatten() {
                let _ = s.set_item(&next, &v);
            }
        }
        let _ = s.remove_item(&key);
    }
}

// ---- formatting ----

pub fn fmt_time(sec: Option<f64>) -> String {
    let Some(sec) = sec.filter(|s| s.is_finite()) else { return "--:--".into() };
    let sec = sec.max(0.0).floor() as i64;
    let (h, m, s) = (sec / 3600, (sec % 3600) / 60, sec % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

pub fn fmt_long(sec: f64) -> String {
    let h = (sec / 3600.0).floor() as i64;
    let m = ((sec % 3600.0) / 60.0).round() as i64;
    if h > 0 {
        format!("{h} hr {m} min")
    } else {
        format!("{m} min")
    }
}

pub fn fmt_bytes(n: f64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let (mut n, mut i) = (n, 0);
    while n >= 1024.0 && i < units.len() - 1 {
        n /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n:.0} {}", units[i])
    } else {
        format!("{n:.1} {}", units[i])
    }
}

pub fn fmt_ago(ts: f64) -> String {
    let diff = (now_ms() - ts) / 1000.0;
    if diff < 60.0 {
        "just now".into()
    } else if diff < 3600.0 {
        format!("{} min ago", (diff / 60.0).floor())
    } else if diff < 86400.0 {
        format!("{} hr ago", (diff / 3600.0).floor())
    } else if diff < 86400.0 * 7.0 {
        format!("{} days ago", (diff / 86400.0).floor())
    } else {
        let d = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(ts));
        let opts = js_sys::Object::new();
        for (k, v) in [("month", "short"), ("day", "numeric"), ("year", "numeric")] {
            let _ = js_sys::Reflect::set(&opts, &k.into(), &v.into());
        }
        let lang = window().navigator().language().unwrap_or_else(|| "en-US".into());
        d.to_locale_date_string(&lang, &opts).as_string().unwrap_or_default()
    }
}

/// 1234567 -> "1,234,567" (what toLocaleString gave in English).
pub fn group(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 {
        format!("-{out}")
    } else {
        out
    }
}

pub fn plural(n: i64, word: &str) -> String {
    format!("{} {}{}", group(n), word, if n == 1 { "" } else { "s" })
}

pub fn source_label(s: &str) -> &str {
    match s {
        "youtube" => "YouTube",
        "ytmusic" => "YT Music",
        "soundcloud" => "SoundCloud",
        "spotify" => "Spotify",
        "bandcamp" => "Bandcamp",
        "library" => "Library",
        other => other,
    }
}

pub fn source_color(s: &str) -> &'static str {
    match s {
        "youtube" | "ytmusic" => "#ff0033",
        "soundcloud" => "#ff5500",
        "spotify" => "#1ed760",
        "bandcamp" => "#1da0c3",
        _ => "rgb(var(--c-accent))",
    }
}

pub fn is_url(s: &str) -> bool {
    let s = s.trim();
    let lower = s.to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("spotify:"))
        && !s.chars().any(char::is_whitespace)
        && s.split(':').nth(1).map(|r| !r.is_empty()).unwrap_or(false)
}

// ---- pictures ----

const WIDTHS: [u32; 3] = [128, 256, 512];

fn width_for(px: Option<f64>) -> u32 {
    WIDTHS.iter().copied().find(|w| px.map(|p| *w as f64 >= p * 2.0).unwrap_or(false)).unwrap_or(512)
}

fn encode_uri_component(s: &str) -> String {
    String::from(js_sys::encode_uri_component(s))
}

/// Picture URL to put in an <img>. Covers from the server (and remote artwork, which goes through the server so its colors
/// can be read) are asked for at about the size they're shown, instead of downloading the full image for a 40 px thumbnail.
pub fn img(url: Option<&str>, px: Option<f64>) -> Option<String> {
    let url = url.filter(|u| !u.is_empty())?;
    if url.starts_with("data:") {
        return Some(url.to_string());
    }
    let sized = |u: &str| format!("{u}{}w={}", if u.contains('?') { '&' } else { '?' }, width_for(px));
    if url.starts_with("/api/cover/") || url.starts_with("/api/files/covers/") {
        return Some(sized(url));
    }
    if url.starts_with('/') {
        return Some(url.to_string());
    }
    Some(sized(&format!("/api/img?url={}", encode_uri_component(url))))
}

/// Pixel width hinted by a Tailwind size class ("h-10 w-10" is 40 px), or None when the class gives none.
pub fn size_from_class(class: &str) -> Option<f64> {
    class.split_whitespace().find_map(|c| {
        let n = c.strip_prefix("size-").or_else(|| c.strip_prefix("h-")).or_else(|| c.strip_prefix("w-"))?;
        n.parse::<f64>().ok().map(|v| v * 4.0)
    })
}

// ---- events ----

pub fn target_element(e: &web_sys::Event) -> Option<web_sys::Element> {
    e.target()?.dyn_into::<web_sys::Element>().ok()
}

/// True when the event came from a text field, so global shortcuts should leave it alone.
pub fn in_text_field(e: &web_sys::Event, include_select: bool) -> bool {
    let sel = if include_select { "input, textarea, select, [contenteditable]" } else { "input, textarea, [contenteditable]" };
    target_element(e).and_then(|el| el.closest(sel).ok().flatten()).is_some()
}

pub fn media_matches(query: &str) -> bool {
    window().match_media(query).ok().flatten().map(|m| m.matches()).unwrap_or(false)
}

// ---- the Windows / Mac app wrapper ----

#[derive(Clone, Debug, PartialEq)]
pub struct DesktopApp {
    pub platform: &'static str, // "windows" | "mac"
    pub version: String,
    pub local: bool,
}

fn version_in(ua: &str, marker: &str) -> Option<String> {
    let i = ua.find(marker)? + marker.len();
    let v: String = ua[i..].chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    (!v.is_empty()).then_some(v)
}

/// The Windows or Mac app this page runs in (they say so in the user agent), or None in a browser.
pub fn desktop_app() -> Option<DesktopApp> {
    let ua = window().navigator().user_agent().unwrap_or_default();
    if let Some(v) = version_in(&ua, "TunoWindows/") {
        return Some(DesktopApp { platform: "windows", version: v, local: ua.contains("TunoLocal") });
    }
    version_in(&ua, "TunoMac/").map(|v| DesktopApp { platform: "mac", version: v, local: false })
}

fn get_path(root: &wasm_bindgen::JsValue, path: &[&str]) -> Option<wasm_bindgen::JsValue> {
    let mut cur = root.clone();
    for p in path {
        cur = js_sys::Reflect::get(&cur, &(*p).into()).ok().filter(|v| !v.is_undefined() && !v.is_null())?;
    }
    Some(cur)
}

/// Sends a message to the app wrapper (WebView2's `chrome.webview` or WebKit's `webkit.messageHandlers.tuno`).
pub fn bridge_post(app: &DesktopApp, msg: &serde_json::Value) -> bool {
    let w: wasm_bindgen::JsValue = window().into();
    let (target, path): (_, &[&str]) = if app.platform == "windows" { (get_path(&w, &["chrome", "webview"]), &[]) } else { (get_path(&w, &["webkit", "messageHandlers", "tuno"]), &[]) };
    let _ = path;
    let Some(target) = target else { return false };
    let Ok(f) = js_sys::Reflect::get(&target, &"postMessage".into()).and_then(|f| f.dyn_into::<js_sys::Function>()) else { return false };
    let Ok(js) = js_sys::JSON::parse(&msg.to_string()) else { return false };
    f.call1(&target, &js).is_ok()
}

/// Listens for the wrapper's replies. Returns a function that stops listening.
pub fn bridge_listen(app: &DesktopApp, f: impl Fn(serde_json::Value) + 'static) -> Box<dyn FnOnce()> {
    use wasm_bindgen::closure::Closure;
    let w: wasm_bindgen::JsValue = window().into();
    let handler = std::rc::Rc::new(f);
    if app.platform == "windows" {
        let Some(target) = get_path(&w, &["chrome", "webview"]) else { return Box::new(|| {}) };
        let h = handler.clone();
        let cb = Closure::<dyn Fn(wasm_bindgen::JsValue)>::new(move |e: wasm_bindgen::JsValue| {
            if let Some(data) = get_path(&e, &["data"]) {
                if let Some(s) = js_sys::JSON::stringify(&data).ok().and_then(|s| s.as_string()) {
                    if let Ok(v) = serde_json::from_str(&s) {
                        h(v);
                    }
                }
            }
        });
        let add = js_sys::Reflect::get(&target, &"addEventListener".into()).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok());
        if let Some(add) = &add {
            let _ = add.call2(&target, &"message".into(), cb.as_ref());
        }
        let t2 = target.clone();
        Box::new(move || {
            if let Some(rm) = js_sys::Reflect::get(&t2, &"removeEventListener".into()).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok()) {
                let _ = rm.call2(&t2, &"message".into(), cb.as_ref());
            }
        })
    } else {
        let h = handler.clone();
        let cb = Closure::<dyn Fn(web_sys::CustomEvent)>::new(move |e: web_sys::CustomEvent| {
            if let Some(s) = js_sys::JSON::stringify(&e.detail()).ok().and_then(|s| s.as_string()) {
                if let Ok(v) = serde_json::from_str(&s) {
                    h(v);
                }
            }
        });
        let _ = window().add_event_listener_with_callback("tuno-message", cb.as_ref().unchecked_ref());
        Box::new(move || {
            let _ = window().remove_event_listener_with_callback("tuno-message", cb.as_ref().unchecked_ref());
        })
    }
}

// ---- cleanup helpers ----

/// `on_cleanup` wants a Send closure; this page is single-threaded, so wrapping a non-Send one is safe.
pub fn cleanup_local(f: impl FnOnce() + 'static) {
    struct W<F>(F);
    unsafe impl<F> Send for W<F> {}
    unsafe impl<F> Sync for W<F> {}
    let w = W(f);
    leptos::prelude::on_cleanup(move || {
        let w = w;
        (w.0)()
    });
}

/// Listens to a DOM event on any target until the current reactive scope is cleaned up.
pub fn listen<E: wasm_bindgen::convert::FromWasmAbi + 'static>(target: &web_sys::EventTarget, event: &'static str, f: impl FnMut(E) + 'static) {
    use wasm_bindgen::closure::Closure;
    let cb = Closure::<dyn FnMut(E)>::new(f);
    let _ = target.add_event_listener_with_callback(event, cb.as_ref().unchecked_ref());
    let t = target.clone();
    cleanup_local(move || {
        let _ = t.remove_event_listener_with_callback(event, cb.as_ref().unchecked_ref());
    });
}
