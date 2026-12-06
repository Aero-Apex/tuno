//! The theme model (colors, fonts, density…), the CSS variables it produces, and the store that applies and saves it.

use crate::{api::api, util};
use leptos::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cell::RefCell;
use wasm_bindgen::JsCast;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeColors {
    pub accent: String,
    pub bg: String,
    pub surface: String,
    pub elevated: String,
    pub text: String,
    pub muted: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Theme {
    pub version: u32,
    pub preset: String,
    pub colors: ThemeColors,
    pub font: String,
    pub font_scale: f64,
    pub radius: f64,
    pub cover_shape: String, // square | rounded | circle
    pub density: String,     // compact | cozy | comfortable
    pub sidebar: String,     // left | right
    pub sidebar_width: f64,
    pub player: String, // docked | floating
    pub bg_image: String,
    pub bg_blur: f64,
    pub bg_dim: f64,
    /// Tint page headers with the colors of the album art.
    pub dynamic_color: bool,
    /// Use the current song's cover color as the accent.
    pub dynamic_accent: bool,
    pub gradient_headers: bool,
    pub glass: bool,
    pub animations: bool,
    pub show_visualizer: bool,
    pub custom_css: String,
}

pub struct Font {
    pub name: &'static str,
    pub google: Option<&'static str>,
}

pub const FONTS: &[Font] = &[
    Font { name: "Figtree", google: Some("Figtree:wght@400;500;600;700;800") },
    Font { name: "Inter", google: Some("Inter:wght@400;500;600;700;800") },
    Font { name: "DM Sans", google: Some("DM+Sans:wght@400;500;600;700;800") },
    Font { name: "Poppins", google: Some("Poppins:wght@400;500;600;700;800") },
    Font { name: "Outfit", google: Some("Outfit:wght@400;500;600;700;800") },
    Font { name: "Space Grotesk", google: Some("Space+Grotesk:wght@400;500;600;700") },
    Font { name: "Nunito", google: Some("Nunito:wght@400;600;700;800") },
    Font { name: "Sora", google: Some("Sora:wght@400;500;600;700;800") },
    Font { name: "JetBrains Mono", google: Some("JetBrains+Mono:wght@400;500;700;800") },
    Font { name: "Playfair Display", google: Some("Playfair+Display:wght@400;600;700;800") },
    Font { name: "System", google: None },
];

pub struct Preset {
    pub key: &'static str,
    pub label: &'static str,
    pub colors: [&'static str; 6], // accent, bg, surface, elevated, text, muted
}

pub const PRESETS: &[Preset] = &[
    Preset { key: "spotify", label: "Tuno Green", colors: ["#1ed760", "#121212", "#000000", "#1f1f1f", "#ffffff", "#a7a7a7"] },
    Preset { key: "soundcloud", label: "Sunset Orange", colors: ["#ff5500", "#111111", "#080808", "#232323", "#f5f5f5", "#a3a3a3"] },
    Preset { key: "youtube", label: "Music Red", colors: ["#ff1744", "#030303", "#0f0f0f", "#212121", "#ffffff", "#aaaaaa"] },
    Preset { key: "midnight", label: "Midnight", colors: ["#8b7bff", "#0c0b16", "#07060f", "#1b1930", "#eeecff", "#9c99c2"] },
    Preset { key: "ocean", label: "Ocean", colors: ["#2dd4bf", "#071419", "#030b0e", "#11262e", "#e6fbff", "#89aab3"] },
    Preset { key: "rose", label: "Rosé", colors: ["#fb7185", "#140c0f", "#0b0608", "#2a171d", "#fff1f3", "#bf98a1"] },
    Preset { key: "amber", label: "Vinyl", colors: ["#f5b437", "#15120c", "#0c0a06", "#2a2418", "#fbf5e9", "#b3a78f"] },
    Preset { key: "mono", label: "Mono", colors: ["#ffffff", "#0a0a0a", "#000000", "#1c1c1c", "#ffffff", "#8f8f8f"] },
    Preset { key: "light", label: "Daylight", colors: ["#16a34a", "#ffffff", "#f2f2f3", "#e6e6e9", "#111113", "#5f5f66"] },
    Preset { key: "paper", label: "Paper", colors: ["#c2410c", "#f7f3ea", "#efe8da", "#e3dac6", "#2a241b", "#776b58"] },
];

impl Preset {
    pub fn theme_colors(&self) -> ThemeColors {
        let c = self.colors;
        ThemeColors { accent: c[0].into(), bg: c[1].into(), surface: c[2].into(), elevated: c[3].into(), text: c[4].into(), muted: c[5].into() }
    }
}

impl Default for ThemeColors {
    fn default() -> Self {
        PRESETS[0].theme_colors()
    }
}

impl Default for Theme {
    fn default() -> Self {
        Theme {
            version: 1,
            preset: "spotify".into(),
            colors: ThemeColors::default(),
            font: "Figtree".into(),
            font_scale: 1.0,
            radius: 8.0,
            cover_shape: "rounded".into(),
            density: "cozy".into(),
            sidebar: "left".into(),
            sidebar_width: 280.0,
            player: "docked".into(),
            bg_image: String::new(),
            bg_blur: 24.0,
            bg_dim: 70.0,
            dynamic_color: true,
            dynamic_accent: false,
            gradient_headers: true,
            glass: false,
            animations: true,
            show_visualizer: true,
            custom_css: String::new(),
        }
    }
}

/// Merges a possibly partial/old theme object over the defaults.
pub fn normalize_theme(raw: &Value) -> Theme {
    if !raw.is_object() {
        return Theme::default();
    }
    let mut t: Theme = serde_json::from_value(raw.clone()).unwrap_or_default();
    t.version = 1;
    t
}

pub fn hex_to_rgb(hex: &str) -> [u8; 3] {
    let mut h = hex.trim().trim_start_matches('#').to_string();
    if h.len() == 3 {
        h = h.chars().flat_map(|c| [c, c]).collect();
    }
    match u32::from_str_radix(h.get(..6).unwrap_or(&h), 16) {
        Ok(n) => [(n >> 16) as u8, (n >> 8) as u8, n as u8],
        Err(_) => [0, 0, 0],
    }
}

pub fn rgb_to_hex(c: [f64; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0].round() as u8, c[1].round() as u8, c[2].round() as u8)
}

fn luminance(c: [u8; 3]) -> f64 {
    let f = |v: u8| {
        let v = v as f64 / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2])
}

pub fn is_light(hex: &str) -> bool {
    luminance(hex_to_rgb(hex)) > 0.45
}

fn triplet(hex: &str) -> String {
    let c = hex_to_rgb(hex);
    format!("{} {} {}", c[0], c[1], c[2])
}

fn num(v: f64) -> String {
    if v.fract() == 0.0 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

/// Every CSS variable the theme controls. Also cached in localStorage for a flash-free first paint.
pub fn theme_vars(t: &Theme, dynamic: Option<&str>) -> Vec<(&'static str, String)> {
    let accent = if t.dynamic_accent { dynamic.unwrap_or(&t.colors.accent) } else { &t.colors.accent };
    let (row, gap) = match t.density.as_str() {
        "compact" => ("44px", "0.75"),
        "comfortable" => ("68px", "1.25"),
        _ => ("56px", "1"),
    };
    vec![
        ("--c-accent", triplet(accent)),
        ("--c-on-accent", if is_light(accent) { "0 0 0" } else { "255 255 255" }.to_string()),
        ("--c-bg", triplet(&t.colors.bg)),
        ("--c-surface", triplet(&t.colors.surface)),
        ("--c-elevated", triplet(&t.colors.elevated)),
        ("--c-text", triplet(&t.colors.text)),
        ("--c-muted", triplet(&t.colors.muted)),
        ("--c-dynamic", triplet(dynamic.unwrap_or(&t.colors.accent))),
        ("--font", if t.font == "System" { "system-ui".to_string() } else { format!("'{}'", t.font) }),
        ("--font-scale", num(t.font_scale)),
        ("--radius", format!("{}px", num(t.radius))),
        (
            "--cover-radius",
            match t.cover_shape.as_str() {
                "circle" => "9999px".to_string(),
                "square" => "0px".to_string(),
                _ => format!("{}px", num((t.radius * 0.75).max(4.0))),
            },
        ),
        ("--row-h", row.to_string()),
        ("--gap-scale", gap.to_string()),
        ("--sidebar-w", format!("{}px", num(t.sidebar_width))),
        ("--anim", if t.animations { "200ms" } else { "0ms" }.to_string()),
        ("--bg-blur", format!("{}px", num(t.bg_blur))),
        ("--bg-dim", num(t.bg_dim / 100.0)),
        ("--panel-alpha", if t.glass || !t.bg_image.is_empty() { "0.55" } else { "1" }.to_string()),
        ("color-scheme", if is_light(&t.colors.bg) { "light" } else { "dark" }.to_string()),
    ]
}

thread_local! {
    static LOADED_FONTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

pub fn load_font(name: &str) {
    let Some(g) = FONTS.iter().find(|f| f.name == name).and_then(|f| f.google) else { return };
    let fresh = LOADED_FONTS.with(|l| {
        let mut l = l.borrow_mut();
        if l.iter().any(|n| n == name) {
            false
        } else {
            l.push(name.to_string());
            true
        }
    });
    if !fresh {
        return;
    }
    let doc = util::document();
    if let Ok(link) = doc.create_element("link") {
        let _ = link.set_attribute("rel", "stylesheet");
        let _ = link.set_attribute("href", &format!("https://fonts.googleapis.com/css2?family={g}&display=swap"));
        if let Some(head) = doc.head() {
            let _ = head.append_child(&link);
        }
    }
}

pub fn apply_theme(t: &Theme, dynamic: Option<&str>) {
    let vars = theme_vars(t, dynamic);
    let doc = util::document();
    if let Some(root) = doc.document_element().and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok()) {
        let style = root.style();
        for (k, v) in &vars {
            let _ = style.set_property(k, v);
        }
        let _ = root.set_attribute("data-player", &t.player);
        let _ = root.set_attribute("data-sidebar", &t.sidebar);
        let _ = root.set_attribute("data-glass", &(t.glass || !t.bg_image.is_empty()).to_string());
        let _ = root.set_attribute("data-gradients", &t.gradient_headers.to_string());
    }
    load_font(&t.font);

    let style = doc.get_element_by_id("tuno-custom-css").or_else(|| {
        let el = doc.create_element("style").ok()?;
        el.set_id("tuno-custom-css");
        doc.head()?.append_child(&el).ok()?;
        Some(el)
    });
    if let Some(s) = style {
        s.set_text_content(Some(&t.custom_css));
    }
    if let Ok(Some(meta)) = doc.query_selector("meta[name=\"theme-color\"]") {
        let _ = meta.set_attribute("content", &t.colors.bg);
    }
    let map: serde_json::Map<String, Value> = vars.into_iter().map(|(k, v)| (k.to_string(), Value::String(v))).collect();
    util::store("tuno-theme-vars", &map);
}

thread_local! {
    static SAVE_TIMER: RefCell<Option<leptos::leptos_dom::helpers::TimeoutHandle>> = const { RefCell::new(None) };
}

fn persist(t: &Theme) {
    util::store("tuno-theme", t);
    SAVE_TIMER.with(|s| {
        if let Some(h) = s.borrow_mut().take() {
            h.clear();
        }
    });
    let value = serde_json::to_value(t).unwrap_or(Value::Null);
    let handle = set_timeout_with_handle(
        move || {
            leptos::task::spawn_local(async move {
                let _ = api::save_theme(&value).await;
            });
        },
        std::time::Duration::from_millis(600),
    );
    SAVE_TIMER.with(|s| *s.borrow_mut() = handle.ok());
}

#[derive(Clone, Copy)]
pub struct ThemeStore {
    pub theme: RwSignal<Theme>,
    /// Color pulled from the current song's cover.
    pub dynamic: RwSignal<Option<String>>,
}

impl ThemeStore {
    pub fn new() -> Self {
        let local = util::stored::<Value>("tuno-theme").map(|v| normalize_theme(&v)).unwrap_or_default();
        apply_theme(&local, None);
        ThemeStore { theme: RwSignal::new(local), dynamic: RwSignal::new(None) }
    }

    /// Edits the theme, applies it right away and saves it (here and on the server).
    pub fn update(&self, f: impl FnOnce(&mut Theme)) {
        let mut t = self.theme.get_untracked();
        f(&mut t);
        apply_theme(&t, self.dynamic.get_untracked().as_deref());
        persist(&t);
        self.theme.set(t);
    }
    pub fn replace(&self, t: Theme) {
        self.update(|cur| *cur = t);
    }
    pub fn set_dynamic(&self, c: Option<String>) {
        if c == self.dynamic.get_untracked() {
            return;
        }
        self.dynamic.set(c.clone());
        apply_theme(&self.theme.get_untracked(), c.as_deref());
    }
    pub async fn load_from_server(&self) {
        let Ok(s) = api::settings().await else { return }; // offline: keep the local copy
        if s.theme.is_null() {
            return;
        }
        let t = normalize_theme(&s.theme);
        apply_theme(&t, self.dynamic.get_untracked().as_deref());
        util::store("tuno-theme", &t);
        self.theme.set(t);
    }
}

pub fn use_theme() -> ThemeStore {
    expect_context::<ThemeStore>()
}
