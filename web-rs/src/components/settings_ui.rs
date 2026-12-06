//! Small building blocks shared by the settings tabs.

use leptos::prelude::*;

#[component]
pub fn Section(#[prop(into)] title: String, #[prop(into, optional)] description: Option<String>, children: Children) -> impl IntoView {
    view! {
        <section class="mb-10">
            <h2 class="text-xl font-bold">{title}</h2>
            {description.map(|d| view! { <p class="mt-1 text-sm text-muted">{d}</p> })}
            <div class="mt-4">{children()}</div>
        </section>
    }
}

#[component]
pub fn Row(#[prop(into)] label: String, #[prop(into, optional)] hint: Option<ViewFn>, children: Children) -> impl IntoView {
    view! {
        <div class="flex flex-col gap-2 border-b border-text/5 py-3 sm:flex-row sm:items-center sm:justify-between">
            <div>
                <div class="font-medium">{label}</div>
                {hint.map(|h| view! { <div class="text-sm text-muted">{h.run()}</div> })}
            </div>
            <div class="shrink-0">{children()}</div>
        </div>
    }
}

#[component]
pub fn Toggle(#[prop(into)] value: Signal<bool>, #[prop(into)] on_change: Callback<bool>, #[prop(into)] label: String, #[prop(into, optional)] disabled: Signal<bool>) -> impl IntoView {
    view! {
        <button
            role="switch" aria-checked=move || value.get().to_string() aria-label=label disabled=move || disabled.get()
            on:click=move |_| on_change.run(!value.get_untracked())
            class=move || format!("relative h-6 w-11 rounded-full transition-colors disabled:cursor-not-allowed disabled:opacity-40 {}", if value.get() { "bg-accent" } else { "bg-text/25" })
        >
            <span class=move || format!("absolute top-1 h-4 w-4 rounded-full bg-white shadow transition-all {}", if value.get() { "left-6" } else { "left-1" })></span>
        </button>
    }
}

#[component]
pub fn Segmented(#[prop(into)] value: Signal<String>, options: Vec<(&'static str, &'static str)>, #[prop(into)] on_change: Callback<String>) -> impl IntoView {
    view! {
        <div class="inline-flex rounded-full bg-text/10 p-1">
            {options.into_iter().map(|(id, label)| view! {
                <button
                    on:click=move |_| on_change.run(id.to_string())
                    class=move || format!("rounded-full px-3 py-1 text-sm font-medium transition-colors {}", if value.get() == id { "bg-text text-bg" } else { "text-muted hover:text-text" })
                >{label}</button>
            }).collect_view()}
        </div>
    }
}

#[component]
pub fn Slider(#[prop(into)] value: Signal<f64>, min: f64, max: f64, #[prop(default = 1.0)] step: f64, #[prop(default = "")] unit: &'static str, #[prop(into)] on_change: Callback<f64>) -> impl IntoView {
    view! {
        <div class="flex items-center gap-3">
            <input
                type="range" min=min max=max step=step prop:value=move || value.get().to_string()
                on:input=move |e| { if let Ok(v) = event_target_value(&e).parse::<f64>() { on_change.run(v) } }
                class="slider w-44"
                style=move || format!("--fill: {}%", (value.get() - min) / (max - min) * 100.0)
            />
            <span class="w-12 text-right text-sm tabular-nums text-muted">{move || format!("{}{unit}", value.get())}</span>
        </div>
    }
}

#[component]
pub fn Stat(#[prop(into)] label: String, #[prop(into)] value: Signal<String>) -> impl IntoView {
    view! {
        <div class="rounded-md bg-text/5 p-4">
            <div class="label">{label}</div>
            <div class="mt-1 text-2xl font-bold">{move || value.get()}</div>
        </div>
    }
}
