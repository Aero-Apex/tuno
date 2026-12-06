use crate::{changelog, icons::Icon, util::{desktop_app, ls_get, ls_set}};
use leptos::prelude::*;

const SEEN_KEY: &str = "tuno-whats-new-version";

/// After an update, shows what changed in the new version. Shown once per version.
#[component]
pub fn WhatsNew() -> impl IntoView {
    let version = desktop_app().map(|a| a.version);
    let entry = version.as_deref().and_then(changelog::entry);
    let (Some(version), Some(entry)) = (version, entry) else { return ().into_any() };
    let open = RwSignal::new(ls_get(SEEN_KEY).as_deref() != Some(version.as_str()));
    let v2 = version.clone();
    let close = move |_| {
        ls_set(SEEN_KEY, &v2);
        open.set(false);
    };
    view! {
        <Show when=move || open.get()>
            <div class="fixed inset-0 z-[100] flex items-end justify-center bg-black/70 md:items-center md:p-6" role="dialog" aria-modal="true" aria-label="What is new">
                <div class="flex max-h-[90vh] w-full max-w-xl flex-col overflow-hidden rounded-t-2xl bg-elevated shadow-2xl ring-1 ring-text/10 md:rounded-2xl">
                    <div class="flex items-start justify-between gap-4 border-b border-text/10 p-5">
                        <div class="min-w-0">
                            <div class="text-sm font-semibold text-accent">{format!("New in {version}")}</div>
                            <h2 class="text-2xl font-extrabold tracking-tight">{entry.title}</h2>
                        </div>
                        <button on:click=close.clone() class="icon-btn shrink-0" aria-label="Close"><Icon name="X" class="h-5 w-5" /></button>
                    </div>
                    <div class="flex-1 space-y-6 overflow-y-auto p-5">
                        {entry.sections.iter().map(|s| view! {
                            <section>
                                <h3 class="mb-3 text-xs font-bold uppercase tracking-widest text-muted">{s.heading}</h3>
                                <ul class="space-y-4">
                                    {s.items.iter().map(|i| view! {
                                        <li class="flex gap-3">
                                            <span class="mt-2 h-1.5 w-1.5 shrink-0 rounded-full bg-accent"></span>
                                            <div class="min-w-0">
                                                <div class="font-semibold">{i.title}</div>
                                                {i.text.map(|t| view! { <div class="mt-0.5 text-sm text-muted">{t}</div> })}
                                            </div>
                                        </li>
                                    }).collect_view()}
                                </ul>
                            </section>
                        }).collect_view()}
                    </div>
                    <div class="border-t border-text/10 p-5"><button on:click=close.clone() class="btn-accent w-full">"Got it"</button></div>
                </div>
            </div>
        </Show>
    }
    .into_any()
}
