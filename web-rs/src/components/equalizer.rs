use leptos::prelude::*;

/// Little animated bars shown next to the song that's playing.
#[component]
pub fn Equalizer(#[prop(into, default = String::new())] class: String) -> impl IntoView {
    view! {
        <span class=format!("inline-flex h-3.5 w-3.5 items-end justify-between {class}") aria-label="Playing">
            {[0.0, 0.25, 0.5].map(|d| view! { <span class="w-[3px] animate-eq rounded-sm bg-accent" style=format!("animation-delay:{d}s")></span> })}
        </span>
    }
}
