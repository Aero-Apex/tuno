use crate::{
    actions::navigate,
    components::{
        cover::Cover,
        player_bar::{Controls, SaveButton, Seekbar, Volume},
        queue_panel::QueueList,
        visualizer::Visualizer,
    },
    icons::Icon,
    play_context::use_context_name,
    player::use_player,
    store_ui::use_ui,
    theme::use_theme,
    util::source_label,
};
use leptos::{ev, portal::Portal, prelude::*};

/// Full-screen player with a big cover and the album colors washed over the background.
#[component]
pub fn NowPlaying() -> impl IntoView {
    let ui = use_ui();
    view! { <Show when=move || ui.now_playing_open.get()><NowPlayingBody /></Show> }
}

#[component]
fn NowPlayingBody() -> impl IntoView {
    let ui = use_ui();
    let p = use_player();
    let theme = use_theme();
    let ctx = use_context_name();
    let queue_tab = RwSignal::new(false);
    let item = Signal::derive(move || p.queue.with(|q| q.get(p.index.get()).cloned()));
    let cover = Signal::derive(move || item.get().and_then(|i| i.cover()));

    let h = window_event_listener(ev::keydown, move |e| {
        if e.key() == "Escape" {
            ui.now_playing_open.set(false);
        }
    });
    on_cleanup(move || h.remove());

    view! {
        <Portal>
            <div class="fixed inset-0 z-[80] flex animate-fade-in flex-col overflow-hidden bg-bg">
                {move || cover.get().map(|c| view! { <img src=c alt="" class="absolute inset-0 h-full w-full scale-125 object-cover opacity-50 blur-3xl" aria-hidden="true" /> })}
                <div class="absolute inset-0 bg-gradient-to-b from-dynamic/40 via-bg/70 to-bg"></div>

                <div class="relative flex items-center justify-between px-4 pt-[max(1rem,env(safe-area-inset-top))]">
                    <button on:click=move |_| ui.now_playing_open.set(false) class="icon-btn text-text" aria-label="Close"><Icon name="ChevronDown" class="h-7 w-7" /></button>
                    <div class="min-w-0 px-2 text-center">
                        <div class="text-[11px] uppercase tracking-widest text-text/80">
                            {move || if item.get().map(|i| i.preview.is_some()).unwrap_or(false) { "Streaming from" } else if p.context.get().is_some() { "Playing from" } else { "Now playing" }}
                        </div>
                        <div class="truncate text-sm font-bold">
                            {move || match item.get().and_then(|i| i.preview) {
                                Some(pv) => source_label(&pv.source).to_string(),
                                None => if p.context.get().is_some() { ctx.get().0 } else { String::new() },
                            }}
                        </div>
                    </div>
                    <button on:click=move |_| queue_tab.update(|q| *q = !*q) class=move || format!("icon-btn {}", if queue_tab.get() { "text-accent" } else { "text-text" }) aria-label="Queue"><Icon name="ListMusic" class="h-6 w-6" /></button>
                </div>

                <div class="relative mx-auto flex min-h-0 w-full max-w-6xl flex-1 flex-col items-center justify-center gap-8 px-6 pb-8 lg:flex-row lg:gap-16">
                    <div class=move || format!("flex min-h-0 w-full flex-1 items-center justify-center {}", if queue_tab.get() { "max-lg:hidden" } else { "" })>
                        {move || if item.get().is_some() {
                            view! { <Cover src=cover.get() class="aspect-square max-h-[min(60vh,560px)] w-full max-w-[560px] shadow-2xl" /> }.into_any()
                        } else {
                            view! { <Icon name="Music2" class="h-32 w-32 text-muted" /> }.into_any()
                        }}
                    </div>
                    <div class=move || format!("flex w-full max-w-xl flex-col gap-6 {}", if queue_tab.get() { "min-h-0 flex-1" } else { "" })>
                        {move || if queue_tab.get() {
                            view! { <div class="min-h-0 flex-1 overflow-y-auto rounded-lg bg-black/20 p-2"><QueueList compact=true /></div> }.into_any()
                        } else {
                            view! {
                                <div class="flex items-end justify-between gap-4">
                                    <div class="min-w-0">
                                        <h1 class="line-clamp-2 text-3xl font-extrabold leading-tight md:text-4xl">{move || item.get().map(|i| i.title()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Nothing playing".into())}</h1>
                                        <button
                                            on:click=move |_| {
                                                if let Some(i) = item.get_untracked() {
                                                    ui.now_playing_open.set(false);
                                                    navigate(&format!("/artist/{}", String::from(js_sys::encode_uri_component(&i.artist()))));
                                                }
                                            }
                                            class="mt-1 truncate text-lg text-text/70 hover:text-text hover:underline"
                                        >{move || item.get().map(|i| i.artist())}</button>
                                    </div>
                                    <SaveButton big=true />
                                </div>
                                {move || (theme.theme.get().show_visualizer && p.playing.get()).then(|| view! { <Visualizer class="h-12 w-full opacity-80" bars=40 /> })}
                            }.into_any()
                        }}
                        <Seekbar />
                        <div class="flex justify-center"><Controls big=true /></div>
                        <div class="hidden justify-center md:flex"><Volume /></div>
                    </div>
                </div>
            </div>
        </Portal>
    }
}
