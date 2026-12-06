use crate::{
    actions::{navigate, use_actions},
    color::extract_color,
    components::{cover::Cover, visualizer::Visualizer},
    icons::{Icon, NowPlayingViewIcon},
    player::{media_handlers, media_metadata, use_player, Repeat},
    store_ui::{use_ui, RightPanel},
    theme::use_theme,
    util::{fmt_time, img, source_label, window},
};
use leptos::{prelude::*, task::spawn_local};
use wasm_bindgen::{closure::Closure, JsCast};

#[component]
pub fn Seekbar(#[prop(into, default = String::new())] class: String) -> impl IntoView {
    let player = use_player();
    let drag = RwSignal::new(None::<f64>);
    let value = move || drag.get().unwrap_or_else(|| player.time.get());
    let pct = move || {
        let d = player.duration.get();
        if d > 0.0 {
            (value() / d * 100.0).min(100.0)
        } else {
            0.0
        }
    };
    let commit = move || {
        if let Some(v) = drag.get_untracked() {
            player.seek(v);
        }
        drag.set(None);
    };
    view! {
        <div class=format!("flex w-full items-center gap-2 text-xs tabular-nums text-muted {class}")>
            <span class="min-w-10 text-right">{move || fmt_time(Some(value()))}</span>
            <input
                type="range"
                min="0"
                max=move || { let d = player.duration.get(); if d > 0.0 { d } else { 1.0 }.to_string() }
                step="0.1"
                prop:value=move || value().to_string()
                aria-label="Seek"
                on:input=move |e| drag.set(event_target_value(&e).parse().ok())
                on:pointerup=move |_| commit()
                on:keyup=move |_| commit()
                class="slider flex-1"
                style=move || format!("--fill:{}%", pct())
            />
            <span class="w-10">{move || fmt_time(Some(player.duration.get()))}</span>
        </div>
    }
}

#[component]
pub fn Controls(#[prop(optional)] big: bool) -> impl IntoView {
    let p = use_player();
    let size = if big { "h-7 w-7" } else { "h-4 w-4" };
    let toggle_cls = if big { "h-6 w-6" } else { "h-4 w-4" };
    view! {
        <div class=format!("flex items-center {}", if big { "gap-6" } else { "gap-2" })>
            <button
                on:click=move |_| p.toggle_shuffle()
                class=move || format!("icon-btn relative transition-transform hover:scale-105 {}", if p.shuffle.get() { "text-accent hover:text-accent hover:brightness-110" } else { "" })
                title=move || if p.shuffle.get() { "Disable shuffle (S)" } else { "Enable shuffle (S)" }
                aria-label="Shuffle"
                aria-pressed=move || p.shuffle.get().to_string()
            >
                <Icon name="Shuffle" class=toggle_cls />
                {move || p.shuffle.get().then(|| view! { <span class="absolute bottom-0 h-1 w-1 rounded-full bg-accent"></span> })}
            </button>
            <button on:click=move |_| p.prev() class="icon-btn transition-transform hover:scale-105" title="Previous" aria-label="Previous">
                <Icon name="SkipBack" fill=true class=size />
            </button>
            <button
                on:click=move |_| p.toggle()
                class=format!("mx-2 flex items-center justify-center rounded-full bg-text text-bg transition-transform hover:scale-105 active:scale-95 {}", if big { "h-16 w-16" } else { "h-8 w-8" })
                title="Play/Pause (Space)"
                aria-label=move || if p.playing.get() { "Pause" } else { "Play" }
            >
                {move || if p.loading.get() && p.playing.get() {
                    view! { <Icon name="Loader2" class=format!("{size} animate-spin") /> }.into_any()
                } else if p.playing.get() {
                    view! { <Icon name="Pause" fill=true class=size /> }.into_any()
                } else {
                    view! { <Icon name="Play" fill=true class=format!("{size} translate-x-[1px]") /> }.into_any()
                }}
            </button>
            <button on:click=move |_| p.next(false) class="icon-btn transition-transform hover:scale-105" title="Next" aria-label="Next">
                <Icon name="SkipForward" fill=true class=size />
            </button>
            <button
                on:click=move |_| p.cycle_repeat()
                class=move || format!("icon-btn relative transition-transform hover:scale-105 {}", if p.repeat.get() != Repeat::Off { "text-accent hover:text-accent hover:brightness-110" } else { "" })
                title=move || match p.repeat.get() { Repeat::Off => "Enable repeat (R)", Repeat::All => "Enable repeat one (R)", Repeat::One => "Disable repeat (R)" }
                aria-label="Repeat"
            >
                {move || if p.repeat.get() == Repeat::One { view! { <Icon name="Repeat1" class=toggle_cls /> }.into_any() } else { view! { <Icon name="Repeat" class=toggle_cls /> }.into_any() }}
                {move || (p.repeat.get() != Repeat::Off).then(|| view! { <span class="absolute bottom-0 h-1 w-1 rounded-full bg-accent"></span> })}
            </button>
        </div>
    }
}

#[component]
pub fn Volume() -> impl IntoView {
    let p = use_player();
    let shown = move || if p.muted.get() { 0.0 } else { p.volume.get() };
    view! {
        <div class="flex items-center gap-1">
            <button on:click=move |_| p.toggle_mute() class="icon-btn" title=move || if p.muted.get() { "Unmute (M)" } else { "Mute (M)" } aria-label="Mute">
                {move || {
                    let name = if p.muted.get() || p.volume.get() == 0.0 { "VolumeX" } else if p.volume.get() < 0.5 { "Volume1" } else { "Volume2" };
                    view! { <Icon name=name class="h-4 w-4" /> }
                }}
            </button>
            <input
                type="range" min="0" max="1" step="0.01"
                prop:value=move || shown().to_string()
                on:input=move |e| { if let Ok(v) = event_target_value(&e).parse::<f64>() { p.set_volume(v); } }
                class="slider w-24 lg:w-[93px]"
                aria-label="Volume"
                style=move || format!("--fill:{}%", shown() * 100.0)
            />
        </div>
    }
}

/// Spotify's save button: an outlined plus, or a filled check once the song is in Liked Songs.
#[component]
pub fn LikeButton(#[prop(into)] liked: Signal<bool>, #[prop(into)] on_click: Callback<()>, #[prop(into, default = "h-4 w-4".into())] class: String, #[prop(optional)] reveal: bool) -> impl IntoView {
    view! {
        <button
            on:click=move |e| { e.stop_propagation(); on_click.run(()); }
            class=move || format!("icon-btn transition-transform hover:scale-105 {}", if liked.get() { "text-accent hover:text-accent" } else if reveal { "opacity-0 group-hover:opacity-100 max-md:opacity-100" } else { "" })
            title=move || if liked.get() { "Remove from Liked Songs (L)" } else { "Add to Liked Songs (L)" }
            aria-label=move || if liked.get() { "Remove from Liked Songs" } else { "Add to Liked Songs" }
            aria-pressed=move || liked.get().to_string()
        >
            {move || if liked.get() {
                view! { <Icon name="CircleCheck" stroke=2.5 class=format!("{class} fill-accent text-bg") /> }.into_any()
            } else {
                view! { <Icon name="CirclePlus" class=class.clone() /> }.into_any()
            }}
        </button>
    }
}

/// Saves a streamed search result into the library, or likes a library track.
#[component]
pub fn SaveButton(#[prop(optional)] big: bool) -> impl IntoView {
    let p = use_player();
    let actions = use_actions();
    let saving = RwSignal::new(false);
    let cls = if big { "h-6 w-6" } else { "h-4 w-4" };
    let item = Signal::derive(move || p.queue.with(|q| q.get(p.index.get()).cloned()));
    move || {
        let it = item.get()?;
        Some(match it.track.clone() {
            Some(t) => {
                let t2 = t.clone();
                view! { <LikeButton liked=t.liked on_click=move || actions.toggle_like(&t2) class=cls /> }.into_any()
            }
            None => {
                let url = it.preview.as_ref().map(|p| p.url.clone()).unwrap_or_default();
                view! {
                    <button
                        disabled=move || saving.get()
                        on:click=move |_| {
                            saving.set(true);
                            let url = url.clone();
                            spawn_local(async move { let _ = actions.import_url(&url, None).await; });
                        }
                        class=move || format!("icon-btn {}", if saving.get() { "text-accent" } else { "" })
                        title="Download to library" aria-label="Download to library"
                    >
                        <Icon name="CloudDownload" class=cls />
                    </button>
                }.into_any()
            }
        })
    }
}

/// Keeps lock screen / headset controls, the tab title and the dynamic accent in sync with the current song.
fn use_now_playing_effects() {
    let p = use_player();
    let theme = use_theme();
    let item = Signal::derive(move || p.queue.with(|q| q.get(p.index.get()).cloned()));
    let cover = Signal::derive(move || item.get().and_then(|i| i.cover()));

    let gen = StoredValue::new(0u64);
    Effect::new(move |_| {
        let c = cover.get();
        let id = gen.get_value() + 1;
        gen.set_value(id);
        match c {
            // The color only needs a thumbnail, not the full-size cover.
            Some(c) => {
                let src = img(Some(&c), Some(32.0)).unwrap_or(c);
                spawn_local(async move {
                    let col = extract_color(&src).await;
                    if gen.try_get_value() == Some(id) {
                        theme.set_dynamic(col);
                    }
                });
            }
            None => theme.set_dynamic(None),
        }
    });

    Effect::new(move |_| {
        let it = item.get();
        let playing = p.playing.get();
        let doc = crate::util::document();
        doc.set_title(&match (&it, playing) {
            (Some(i), true) => format!("{} · {}", i.title(), i.artist()),
            _ => "Tuno".to_string(),
        });
        if let Some(i) = it {
            media_metadata(&i.title(), &i.artist(), i.track.as_ref().and_then(|t| t.album.as_deref()).unwrap_or(""), &cover.get().unwrap_or_default());
        }
    });

    let f = |c: Closure<dyn Fn()>| c.into_js_value().unchecked_into::<js_sys::Function>();
    let seek_to = Closure::<dyn Fn(f64)>::new(move |t: f64| p.seek(t)).into_js_value().unchecked_into::<js_sys::Function>();
    media_handlers(
        &f(Closure::new(move || p.play())),
        &f(Closure::new(move || p.pause())),
        &f(Closure::new(move || p.prev())),
        &f(Closure::new(move || p.next(false))),
        &seek_to,
        &f(Closure::new(move || p.seek((crate::player::audio().current_time() - 10.0).max(0.0)))),
        &f(Closure::new(move || p.seek(crate::player::audio().current_time() + 10.0))),
    );
}

/// Thin progress line on the mobile mini player; isolated because it updates several times a second.
#[component]
fn MiniProgress() -> impl IntoView {
    let p = use_player();
    view! {
        <div class="absolute inset-x-2 bottom-0 h-0.5 rounded bg-text/20">
            <div class="h-full rounded bg-text" style=move || { let d = p.duration.get(); format!("width:{}%", if d > 0.0 { p.time.get() / d * 100.0 } else { 0.0 }) }></div>
        </div>
    }
}

#[component]
pub fn PlayerBar() -> impl IntoView {
    use_now_playing_effects();
    let p = use_player();
    let ui = use_ui();
    let theme = use_theme();
    let item = Signal::derive(move || p.queue.with(|q| q.get(p.index.get()).cloned()));

    let info = move || match item.get() {
        None => view! { <div></div> }.into_any(),
        Some(it) => {
            let album = it.track.as_ref().and_then(|t| t.album.clone());
            let is_track = it.track.is_some();
            let artist = it.artist();
            let preview_src = it.preview.as_ref().map(|p| source_label(&p.source).to_string());
            let a2 = artist.clone();
            view! {
                <div class="flex min-w-0 items-center gap-3 pl-2">
                    <button on:click=move |_| ui.now_playing_open.set(true) class="group relative shrink-0" aria-label="Open full-screen player">
                        <Cover src=it.cover() class="h-14 w-14" />
                        <span class="cover absolute inset-0 hidden items-center justify-center bg-black/50 group-hover:flex"><Icon name="ChevronUp" class="h-5 w-5" /></span>
                    </button>
                    <div class="min-w-0">
                        {match album {
                            Some(al) => view! { <button on:click=move |_| navigate(&format!("/album/{}", enc(&al))) class="block max-w-full truncate text-left text-sm hover:underline">{it.title()}</button> }.into_any(),
                            None => view! { <div class="truncate text-sm">{it.title()}</div> }.into_any(),
                        }}
                        <div class="truncate text-xs text-muted">
                            {move || match p.error.get() {
                                Some(e) => view! { <span class="text-red-400">{e}</span> }.into_any(),
                                None if is_track => { let a = a2.clone(); view! { <button on:click=move |_| navigate(&format!("/artist/{}", enc(&a))) class="hover:text-text hover:underline">{a2.clone()}</button> }.into_any() }
                                None => view! { {artist.clone()} }.into_any(),
                            }}
                            {move || preview_src.clone().filter(|_| p.error.get().is_none()).map(|s| view! { <span class="ml-1.5 rounded bg-text/10 px-1 py-px text-[10px] uppercase">{s}</span> })}
                        </div>
                    </div>
                    <div class="ml-1"><SaveButton /></div>
                </div>
            }.into_any()
        }
    };

    let active = move |on: bool| if on { "relative text-accent hover:text-accent" } else { "relative" };
    let dot = || view! { <span class="absolute bottom-0 left-1/2 h-1 w-1 -translate-x-1/2 rounded-full bg-accent"></span> };

    view! {
        // Desktop
        <div class="player-bar hidden h-[var(--player-h)] grid-cols-[minmax(180px,3fr)_minmax(0,4fr)_minmax(180px,3fr)] items-center gap-2 px-2 md:grid">
            {info}
            <div class="flex flex-col items-center gap-1">
                <Controls />
                <Seekbar class="max-w-[722px]" />
            </div>
            <div class="flex items-center justify-end gap-0.5 pr-2">
                {move || (theme.theme.get().show_visualizer && p.playing.get()).then(|| view! { <Visualizer class="mr-2 h-6 w-14 max-xl:hidden" /> })}
                <button
                    on:click=move |_| ui.toggle_now_playing_view()
                    class=move || format!("icon-btn max-lg:hidden {}", active(ui.right_panel.get() == Some(RightPanel::NowPlaying)))
                    title="Now playing view" aria-label="Now playing view"
                    aria-pressed=move || (ui.right_panel.get() == Some(RightPanel::NowPlaying)).to_string()
                >
                    <NowPlayingViewIcon />
                    {move || (ui.right_panel.get() == Some(RightPanel::NowPlaying)).then(dot)}
                </button>
                <button
                    on:click=move |_| ui.toggle_queue()
                    class=move || format!("icon-btn {}", active(ui.right_panel.get() == Some(RightPanel::Queue)))
                    title="Queue (Q)" aria-label="Queue"
                    aria-pressed=move || (ui.right_panel.get() == Some(RightPanel::Queue)).to_string()
                >
                    <Icon name="ListMusic" class="h-4 w-4" />
                    {move || (ui.right_panel.get() == Some(RightPanel::Queue)).then(dot)}
                </button>
                <Volume />
                <button on:click=move |_| ui.now_playing_open.set(true) class="icon-btn" title="Full screen (F)" aria-label="Full screen"><Icon name="Maximize2" class="h-4 w-4" /></button>
            </div>
        </div>

        // Mobile mini player
        {move || item.get().map(|it| view! {
            <div class="relative mx-2 mb-1 overflow-hidden rounded-md md:hidden" style="background: color-mix(in srgb, rgb(var(--c-dynamic)) 45%, #1a1a1a)">
                <div class="flex items-center gap-2.5 p-2" on:click=move |_| ui.now_playing_open.set(true)>
                    <Cover src=it.cover() class="h-10 w-10 shrink-0 !rounded" />
                    <div class="min-w-0 flex-1">
                        <div class="truncate text-sm font-bold">{it.title()}</div>
                        <div class="truncate text-sm text-text/70">{move || p.error.get().unwrap_or_else(|| it.artist())}</div>
                    </div>
                    <div on:click=move |e| e.stop_propagation() class="flex items-center">
                        <SaveButton big=true />
                        <button on:click=move |_| p.toggle() class="p-2" aria-label=move || if p.playing.get() { "Pause" } else { "Play" }>
                            {move || if p.playing.get() { view! { <Icon name="Pause" fill=true class="h-6 w-6" /> }.into_any() } else { view! { <Icon name="Play" fill=true class="h-6 w-6" /> }.into_any() }}
                        </button>
                    </div>
                </div>
                <MiniProgress />
            </div>
        })}
    }
}

fn enc(s: &str) -> String {
    String::from(js_sys::encode_uri_component(s))
}

#[allow(dead_code)]
fn _unused() {
    let _ = window();
}
