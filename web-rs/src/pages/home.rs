use crate::{
    actions::{navigate, use_actions},
    api::{api, Artist, Home, PlaylistSummary, Track, TrackFilter},
    color::{use_cover_color, use_header_tint},
    components::{
        cover::Cover,
        equalizer::Equalizer,
        page::{Card, Page, PageBar, PlayButton, Shelf, SHELF_ITEM},
        playlist_menu::{PlaylistMenu, PlaylistRef},
        sidebar::LikedCover,
    },
    icons::Icon,
    player::use_player,
    query::use_query,
    util::{fmt_long, is_url, plural},
};
use leptos::{html, prelude::*, task::spawn_local};
use std::sync::Arc;
use wasm_bindgen::{closure::Closure, JsCast};

fn enc(s: &str) -> String {
    String::from(js_sys::encode_uri_component(s))
}

#[component]
fn Hero() -> impl IntoView {
    let actions = use_actions();
    let url = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let submit = move || {
        let v = url.get_untracked().trim().to_string();
        if v.is_empty() {
            return;
        }
        if !is_url(&v) {
            return navigate(&format!("/search?q={}", enc(&v)));
        }
        busy.set(true);
        spawn_local(async move {
            if actions.import_url(&v, None).await.is_ok() {
                url.set(String::new());
            }
            busy.set(false);
        });
    };
    view! {
        <div class="relative mb-8 overflow-hidden rounded-lg p-6 md:p-8" style="background: linear-gradient(135deg, rgb(var(--c-accent) / 0.85), #0d5c2e 70%)">
            <h2 class="max-w-2xl text-3xl font-extrabold tracking-tight text-white md:text-5xl">"All your music. One place. Yours forever."</h2>
            <p class="mt-3 max-w-xl text-white/85">"Paste a link from YouTube, YT Music, Spotify, SoundCloud, Bandcamp and more. Tuno downloads it to your server so you can listen any time."</p>
            <form on:submit=move |e| { e.prevent_default(); submit(); } class="mt-6 flex max-w-2xl flex-col gap-2 sm:flex-row">
                <div class="relative flex-1">
                    {move || if is_url(&url.get()) {
                        view! { <Icon name="Link2" class="absolute left-4 top-1/2 h-5 w-5 -translate-y-1/2 text-black" /> }.into_any()
                    } else {
                        view! { <Icon name="Search" class="absolute left-4 top-1/2 h-5 w-5 -translate-y-1/2 text-black/60" /> }.into_any()
                    }}
                    <input
                        prop:value=move || url.get()
                        on:input=move |e| url.set(event_target_value(&e))
                        placeholder="Paste a link or search for a song…"
                        class="h-12 w-full rounded-full bg-white pl-12 pr-4 text-black outline-none placeholder:text-black/50 focus:ring-2 focus:ring-black/30"
                    />
                </div>
                <button disabled=move || busy.get() class="btn h-12 bg-black px-8 text-white hover:scale-105">
                    {move || if is_url(&url.get()) { "Download" } else { "Search" }}
                </button>
            </form>
        </div>
    }
}

#[derive(Clone)]
struct Tile {
    key: String,
    title: String,
    to: Option<String>,
    ctx: String,
    cover: Option<String>,
    mosaic: Vec<String>,
    liked: bool,
    track: Option<(Arc<Vec<Track>>, usize)>,
    playlist: Option<PlaylistSummary>,
}

#[component]
pub fn HomePage() -> impl IntoView {
    let p = use_player();
    let data = use_query::<Home, _>("home", || Some(String::new()), || api::home());
    let playlists = use_query::<Vec<PlaylistSummary>, _>("playlists", || Some(String::new()), || api::playlists());
    let artists = use_query::<Vec<Artist>, _>("artists", || Some(String::new()), || api::artists());
    let playlist_menu = PlaylistMenu::new();
    let filter = RwSignal::new("All");
    let grid = NodeRef::<html::Div>::new();
    let cols = RwSignal::new(4usize);
    let hovered = RwSignal::new(None::<String>);
    let header_tint = use_header_tint();

    // How many columns of shortcut tiles fit: 2 on phones, 3 in a narrow window, 4 when there's room.
    Effect::new(move |_| {
        let Some(el) = grid.get() else { return };
        let cb = Closure::<dyn FnMut(js_sys::Array)>::new(move |entries: js_sys::Array| {
            if let Ok(e) = entries.get(0).dyn_into::<web_sys::ResizeObserverEntry>() {
                let w = e.content_rect().width();
                let _ = cols.try_set(if w < 560.0 { 2 } else if w < 980.0 { 3 } else { 4 });
            }
        });
        if let Ok(ro) = web_sys::ResizeObserver::new(cb.as_ref().unchecked_ref()) {
            ro.observe(&el);
            crate::util::cleanup_local(move || {
                ro.disconnect();
                drop(cb);
            });
        }
    });

    let current_track_id = Signal::derive(move || p.queue.with(|q| q.get(p.index.get()).and_then(|i| i.track.as_ref().map(|t| t.id))));
    let play_list = move |tracks: Vec<Track>, ctx: String| {
        if p.context.get_untracked().as_deref() == Some(ctx.as_str()) {
            p.toggle()
        } else {
            p.play_tracks(&tracks, 0, Some(ctx))
        }
    };

    let tiles = Signal::derive(move || {
        let f = filter.get();
        let d = data.get();
        let recent: Vec<Track> = d.as_ref().map(|d| if d.recently_played.is_empty() { d.recently_added.clone() } else { d.recently_played.clone() }).unwrap_or_default();
        let recent = Arc::new(recent);
        let mut tiles: Vec<Tile> = vec![];
        // Liked Songs and your playlists first, then songs you played lately, like Spotify's shortcuts.
        if f != "Music" {
            tiles.push(Tile { key: "liked".into(), title: "Liked Songs".into(), to: Some("/liked".into()), ctx: "liked".into(), cover: None, mosaic: vec![], liked: true, track: None, playlist: None });
            let mut pls = playlists.get().unwrap_or_default();
            pls.sort_by(|a, b| b.updated_at.partial_cmp(&a.updated_at).unwrap_or(std::cmp::Ordering::Equal));
            for pl in pls {
                tiles.push(Tile { key: format!("p{}", pl.id), title: pl.name.clone(), to: Some(format!("/playlist/{}", pl.id)), ctx: format!("playlist:{}", pl.id), cover: pl.cover.clone(), mosaic: pl.covers.clone(), liked: false, track: None, playlist: Some(pl) });
            }
        }
        if f != "Playlists" {
            for (i, t) in recent.iter().enumerate() {
                tiles.push(Tile { key: format!("t{}", t.id), title: t.title.clone(), to: None, ctx: "home:played".into(), cover: t.cover.clone(), mosaic: vec![], liked: false, track: Some((recent.clone(), i)), playlist: None });
            }
        }
        let n = if cols.get() == 2 { 8 } else { cols.get() * 2 };
        tiles.truncate(n);
        tiles
    });

    let focus_tile = Signal::derive(move || {
        let t = tiles.get();
        hovered.get().and_then(|k| t.iter().find(|x| x.key == k).cloned()).or_else(|| t.first().cloned())
    });
    let color_src = Signal::derive(move || focus_tile.get().and_then(|t| if t.liked { None } else { t.cover.or_else(|| t.mosaic.first().cloned()) }));
    let extracted = use_cover_color(color_src);
    let tint = Signal::derive(move || if focus_tile.get().map(|t| t.liked).unwrap_or(false) { Some("#5038a0".to_string()) } else { extracted.get() });
    Effect::new(move |_| header_tint.set(tint.get()));
    on_cleanup(move || header_tint.set(None));

    let track_shelf = move |title: &'static str, kicker: Option<&'static str>, ctx: &'static str, pick: fn(&Home) -> Vec<Track>| {
        move || {
            let tracks = Arc::new(data.get().map(|d| pick(&d)).unwrap_or_default());
            if tracks.is_empty() || filter.get() == "Playlists" {
                return None;
            }
            let tr = tracks.clone();
            Some(view! {
                <Shelf title=title kicker=kicker.unwrap_or("").to_string()>
                    {tr.iter().cloned().enumerate().map(|(i, t)| {
                        let (tracks, id) = (tracks.clone(), t.id);
                        let tracks2 = tracks.clone();
                        view! {
                            <div class=SHELF_ITEM>
                                <Card
                                    cover=t.cover.clone() title=t.title.clone() subtitle=t.artist.clone()
                                    on_click=move || p.play_tracks(&tracks, i, Some(ctx.to_string()))
                                    on_play=move || {
                                        if p.context.get_untracked().as_deref() == Some(ctx) && current_track_id.get_untracked() == Some(id) { p.toggle() } else { p.play_tracks(&tracks2, i, Some(ctx.to_string())) }
                                    }
                                    playing=Signal::derive(move || p.context.get().as_deref() == Some(ctx) && p.playing.get() && current_track_id.get() == Some(id))
                                />
                            </div>
                        }
                    }).collect_view()}
                </Shelf>
            })
        }
    };

    let empty = move || data.get().map(|d| d.stats.tracks == 0).unwrap_or(false);
    let has_music = move || data.get().map(|d| d.stats.tracks > 0).unwrap_or(false);
    let top_artists = move || {
        let mut a = artists.get().unwrap_or_default();
        a.sort_by(|x, y| y.count.cmp(&x.count));
        a.truncate(12);
        a
    };

    view! {
        <Page class="!pt-[72px]" bar=move || view! {
            <PageBar avatar=true back=false solid=true>
                <div class="no-scrollbar flex gap-2 overflow-x-auto">
                    {["All", "Music", "Playlists"].into_iter().map(|f| view! {
                        <button
                            on:click=move |_| filter.set(if filter.get_untracked() == f && f != "All" { "All" } else { f })
                            class=move || format!("shrink-0 {}", if filter.get() == f { "chip-active" } else { "chip" })
                        >{f}</button>
                    }).collect_view()}
                </div>
            </PageBar>
        }>
            <div
                class="pointer-events-none absolute inset-x-0 top-0 h-[332px] transition-[background-color] duration-700"
                style=move || format!("background-color:{};background-image:linear-gradient(rgb(0 0 0 / 0.6) 0, rgb(var(--c-bg)) 100%)", tint.get().unwrap_or_else(|| "rgb(var(--c-elevated))".into()))
            ></div>
            <div class="relative">
                {move || empty().then(|| view! { <Hero /> })}

                <div node_ref=grid>
                    {move || {
                        let shown = tiles.get();
                        (has_music() && !shown.is_empty()).then(|| view! {
                            <div class="mb-6 grid gap-2 md:mb-8" style=move || format!("grid-template-columns: repeat({}, minmax(0, 1fr))", cols.get()) on:mouseleave=move |_| hovered.set(None)>
                                {shown.into_iter().map(|t| view! { <QuickTile tile=t hovered=hovered playlist_menu=playlist_menu current_track_id=current_track_id /> }).collect_view()}
                            </div>
                        })
                    }}
                </div>

                {track_shelf("Jump back in", Some("Picked up where you left off"), "home:played", |d| d.recently_played.clone())}
                {track_shelf("Recently added", None, "home:added", |d| d.recently_added.clone())}
                {move || {
                    let pls = playlists.get().unwrap_or_default();
                    (filter.get() != "Music" && !pls.is_empty()).then(|| view! {
                        <Shelf title="Your playlists" to="/library?tab=playlists">
                            {pls.into_iter().map(|pl| {
                                let ctx = format!("playlist:{}", pl.id);
                                let (ctx2, ctx3) = (ctx.clone(), ctx.clone());
                                let pref = PlaylistRef { id: pl.id, name: pl.name.clone(), count: pl.count };
                                let id = pl.id;
                                view! {
                                    <div class=SHELF_ITEM>
                                        <Card
                                            to=format!("/playlist/{}", pl.id)
                                            on_context_menu=move |e: web_sys::MouseEvent| playlist_menu.on_context_menu(pref.clone(), &e)
                                            cover=pl.cover.clone() mosaic=pl.covers.clone() title=pl.name.clone()
                                            subtitle=format!("Playlist • {}", plural(pl.count, "song"))
                                            on_play=move || {
                                                if p.context.get_untracked().as_deref() == Some(ctx2.as_str()) { return p.toggle(); }
                                                let ctx = ctx2.clone();
                                                spawn_local(async move {
                                                    if let Ok(full) = api::playlist(id).await { play_list(full.tracks, ctx); }
                                                });
                                            }
                                            playing=Signal::derive(move || p.context.get().as_deref() == Some(ctx3.as_str()) && p.playing.get())
                                        />
                                    </div>
                                }
                            }).collect_view()}
                        </Shelf>
                    })
                }}
                {track_shelf("On repeat", Some("Songs you love right now"), "home:top", |d| d.most_played.clone())}
                {move || {
                    let list = top_artists();
                    (filter.get() != "Playlists" && !list.is_empty()).then(|| view! {
                        <Shelf title="Your top artists" to="/library?tab=artists">
                            {list.into_iter().map(|a| {
                                let ctx = format!("artist:{}", a.artist);
                                let (ctx2, ctx3, name) = (ctx.clone(), ctx.clone(), a.artist.clone());
                                view! {
                                    <div class=SHELF_ITEM>
                                        <Card
                                            to=format!("/artist/{}", enc(&a.artist)) cover=Some(a.cover.clone()) round=true title=a.artist.clone() subtitle="Artist"
                                            playing=Signal::derive(move || p.context.get().as_deref() == Some(ctx3.as_str()) && p.playing.get())
                                            on_play=move || {
                                                if p.context.get_untracked().as_deref() == Some(ctx2.as_str()) { return p.toggle(); }
                                                let (ctx, name) = (ctx2.clone(), name.clone());
                                                spawn_local(async move {
                                                    let f = TrackFilter { artist: Some(name), sort: Some("plays".into()), ..Default::default() };
                                                    if let Ok(t) = api::tracks(&f).await { p.play_tracks(&t, 0, Some(ctx)); }
                                                });
                                            }
                                        />
                                    </div>
                                }
                            }).collect_view()}
                        </Shelf>
                    })
                }}

                {move || (has_music() && filter.get() == "All").then(|| view! { <Hero /> })}

                {move || data.get().filter(|d| d.stats.tracks > 0).map(|d| view! {
                    <p class="text-center text-sm text-muted">{format!("{} · {} · {} of music", plural(d.stats.tracks, "song"), plural(d.stats.artists, "artist"), fmt_long(d.stats.seconds))}</p>
                })}
            </div>
            {playlist_menu.view()}
        </Page>
    }
}

#[component]
fn QuickTile(tile: Tile, hovered: RwSignal<Option<String>>, playlist_menu: PlaylistMenu, current_track_id: Signal<Option<i64>>) -> impl IntoView {
    let p = use_player();
    let key = tile.key.clone();
    let ctx = tile.ctx.clone();
    let active = {
        let (ctx, track) = (ctx.clone(), tile.track.clone());
        Signal::derive(move || match &track {
            Some((list, i)) => p.context.get().as_deref() == Some(ctx.as_str()) && current_track_id.get() == Some(list[*i].id),
            None => p.context.get().as_deref() == Some(ctx.as_str()),
        })
    };
    let is_playing = Signal::derive(move || active.get() && p.playing.get());
    let t = tile.clone();
    let play = move || {
        if active.get_untracked() {
            return p.toggle();
        }
        if let Some((list, i)) = &t.track {
            return p.play_tracks(list, *i, Some(t.ctx.clone()));
        }
        let (ctx, liked, pid) = (t.ctx.clone(), t.liked, t.playlist.as_ref().map(|p| p.id));
        spawn_local(async move {
            let tracks = if liked {
                api::tracks(&TrackFilter { liked: true, ..Default::default() }).await.ok()
            } else {
                api::playlist(pid.unwrap_or(0)).await.ok().map(|p| p.tracks)
            };
            if let Some(tracks) = tracks {
                p.play_tracks(&tracks, 0, Some(ctx));
            }
        });
    };
    let (play2, play3) = (play.clone(), play.clone());
    let to = tile.to.clone();
    let to2 = to.clone();
    let pref = tile.playlist.as_ref().map(|p| PlaylistRef { id: p.id, name: p.name.clone(), count: p.count });
    view! {
        <div
            role="link" tabindex="0"
            on:click=move |_| match &to { Some(t) => navigate(t), None => play2() }
            on:keydown=move |e| { if e.key() == "Enter" { match &to2 { Some(t) => navigate(t), None => play3() } } }
            on:mouseenter=move |_| hovered.set(Some(key.clone()))
            on:contextmenu=move |e| { if let Some(p) = pref.clone() { playlist_menu.on_context_menu(p, &e); } }
            class="group relative flex h-14 cursor-pointer items-center gap-2 overflow-hidden rounded bg-text/10 pr-2 transition-colors hover:bg-text/20 md:h-12 md:gap-3"
        >
            {if tile.liked {
                view! { <LikedCover class="h-14 w-14 !rounded-none md:h-12 md:w-12" /> }.into_any()
            } else {
                view! { <Cover src=tile.cover.clone() mosaic=tile.mosaic.clone() class="h-14 w-14 shrink-0 !rounded-none shadow-[0_8px_24px_rgb(0_0_0/0.5)] md:h-12 md:w-12" /> }.into_any()
            }}
            <span class="line-clamp-2 flex-1 text-[13px] font-bold leading-tight md:text-sm">{tile.title.clone()}</span>
            {move || is_playing.get().then(|| view! { <Equalizer class="mr-1 md:hidden" /> })}
            <PlayButton
                size="sm" playing=is_playing on_click=move || play()
                class=Signal::derive(move || format!("!h-8 !w-8 shadow-[0_8px_8px_rgb(0_0_0/0.3)] [&_svg]:!h-4 [&_svg]:!w-4 max-md:hidden {}", if is_playing.get() { "" } else { "opacity-0 group-hover:opacity-100" }))
            />
        </div>
    }
}
