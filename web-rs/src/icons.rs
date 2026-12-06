//! Icons: the lucide set (generated into icons_data.rs) plus a few drawn for Tuno.

use crate::icons_data::icon_markup;
use leptos::prelude::*;

/// A lucide icon by its React name, e.g. `<Icon name="Heart" class="h-4 w-4" />`.
#[component]
pub fn Icon(
    name: &'static str,
    #[prop(into, default = "h-4 w-4".into())] class: String,
    #[prop(default = 2.0)] stroke: f64,
    #[prop(default = false)] fill: bool,
) -> impl IntoView {
    view! {
        <svg
            xmlns="http://www.w3.org/2000/svg"
            viewBox="0 0 24 24"
            fill=if fill { "currentColor" } else { "none" }
            stroke="currentColor"
            stroke-width=stroke.to_string()
            stroke-linecap="round"
            stroke-linejoin="round"
            class=class
            aria-hidden="true"
            inner_html=icon_markup(name)
        ></svg>
    }
}

#[component]
pub fn HomeIcon(#[prop(into, default = "h-6 w-6".into())] class: String, #[prop(into, default = Signal::stored(false))] filled: Signal<bool>) -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" class=class aria-hidden="true"
            fill=move || if filled.get() { "currentColor" } else { "none" }
            stroke=move || if filled.get() { "none" } else { "currentColor" }
            stroke-width="2" stroke-linejoin="round">
            {move || if filled.get() {
                view! { <path d="M12.6 2.3a1 1 0 0 0-1.2 0l-8 6.2A1 1 0 0 0 3 9.3V21a1 1 0 0 0 1 1h5.5v-6.5a2.5 2.5 0 0 1 5 0V22H20a1 1 0 0 0 1-1V9.3a1 1 0 0 0-.4-.8z" /> }.into_any()
            } else {
                view! { <path d="M4 9.6 12 3.4l8 6.2V21h-5v-5.5a3 3 0 0 0-6 0V21H4z" /> }.into_any()
            }}
        </svg>
    }
}

#[component]
pub fn LibraryIcon(#[prop(into, default = "h-6 w-6".into())] class: String, #[prop(into, default = Signal::stored(false))] filled: Signal<bool>) -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" class=class aria-hidden="true" fill="none" stroke="currentColor" stroke-linecap="round"
            stroke-width=move || if filled.get() { "2.6" } else { "2" }>
            <path d="M4 3v18M9 3v18" />
            <path d="m14 3.5 6.2 16.8" />
        </svg>
    }
}

#[component]
pub fn SearchIcon(#[prop(into, default = "h-6 w-6".into())] class: String, #[prop(into, default = Signal::stored(false))] filled: Signal<bool>) -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" class=class aria-hidden="true" fill="none" stroke="currentColor" stroke-linecap="round"
            stroke-width=move || if filled.get() { "3" } else { "2" }>
            <circle cx="10.5" cy="10.5" r="7" />
            <path d="m16 16 5.5 5.5" />
        </svg>
    }
}

/// The "browse" box in the search bar.
#[component]
pub fn BrowseIcon(#[prop(into, default = "h-6 w-6".into())] class: String, #[prop(into, default = Signal::stored(false))] filled: Signal<bool>) -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" class=class aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round">
            <path d="M3 8.5 5 3h14l2 5.5V20a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1z" fill=move || if filled.get() { "currentColor" } else { "none" } />
            <path d="M3 8.5h18" stroke=move || if filled.get() { "rgb(var(--c-surface))" } else { "currentColor" } />
            <path d="M9 13h6" stroke-linecap="round" stroke=move || if filled.get() { "rgb(var(--c-surface))" } else { "currentColor" } />
        </svg>
    }
}

/// Opens and closes the playing-song panel on the right.
#[component]
pub fn NowPlayingViewIcon(#[prop(into, default = "h-4 w-4".into())] class: String) -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" class=class aria-hidden="true" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round">
            <rect x="3" y="2.5" width="18" height="19" rx="2.5" />
            <path d="M3 17h18" />
            <path d="M10 6.5v6l5-3z" fill="currentColor" />
        </svg>
    }
}

/// The Tuno mark: a "T" whose stem ends in a note head, on a tile tinted with the theme's accent color.
#[component]
pub fn LogoMark(#[prop(into, default = "h-8 w-8".into())] class: String) -> impl IntoView {
    // Unique ids so several logos on one page don't share (and fight over) gradient definitions.
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (g, s, d) = (format!("lg{id}g"), format!("lg{id}s"), format!("lg{id}d"));
    // Written as markup (not view! nodes) so the browser parses it as real SVG: Leptos wraps <stop>s in <g>, which breaks gradients.
    let markup = format!(
        r##"<defs>
<linearGradient id="{g}" x1="0.1" y1="0" x2="0.9" y2="1">
<stop offset="0" style="stop-color: color-mix(in srgb, rgb(var(--c-accent)) 72%, white)"/>
<stop offset="0.55" style="stop-color: rgb(var(--c-accent))"/>
<stop offset="1" style="stop-color: color-mix(in srgb, rgb(var(--c-accent)) 62%, black)"/>
</linearGradient>
<radialGradient id="{s}" cx="0.3" cy="0.2" r="0.8">
<stop offset="0" stop-color="#fff" stop-opacity="0.28"/>
<stop offset="0.6" stop-color="#fff" stop-opacity="0"/>
</radialGradient>
<filter id="{d}" x="-20%" y="-20%" width="140%" height="140%">
<feDropShadow dx="0" dy="1.6" stdDeviation="1.4" flood-color="#000" flood-opacity="0.28"/>
</filter>
</defs>
<rect width="64" height="64" rx="16" fill="url(#{g})"/>
<rect width="64" height="64" rx="16" fill="url(#{s})"/>
<path filter="url(#{d})" class="fill-on-accent" d="M17.5 13h29a4.5 4.5 0 0 1 0 9H42v22.5a10 10 0 1 1-8-9.8V22H17.5a4.5 4.5 0 0 1 0-9z"/>"##
    );
    view! { <svg viewBox="0 0 64 64" class=class aria-hidden="true" inner_html=markup></svg> }
}

#[component]
pub fn Logo() -> impl IntoView {
    use leptos_router::components::A;
    view! {
        <A href="/" attr:class="inline-flex items-center gap-2.5">
            <LogoMark class="h-9 w-9 drop-shadow-[0_4px_12px_rgb(var(--c-accent)/0.35)]" />
            <span class="text-[1.65rem] font-extrabold tracking-tight">"Tuno"</span>
        </A>
    }
}
