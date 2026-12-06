use crate::{
    actions::{navigate, use_actions},
    api::{api, Album, Artist, PlaylistSummary, Track, TrackFilter},
    auth::use_auth,
    components::{
        account::Avatar,
        cover::Cover,
        page::{ActionBar, Card, Empty, GradientHeader, Page, PageBar, PlayButton, GRID},
        playlist_menu::{PlaylistMenu, PlaylistRef},
        sidebar::LikedCover,
        track_list::TrackList,
    },
    icons::Icon,
    player::use_player,
    query::use_query,
    util::{fmt_long, ls_get, ls_set, media_matches, plural},
};
use leptos::{html, prelude::*, task::spawn_local};
use leptos_router::{components::A, hooks::use_query_map};

const TABS: [(&str, &str); 4] = [("songs", "Songs"), ("playlists", "Playlists"), ("albums", "Albums"), ("artists", "Artists")];

const SORTS: [(&str, &str); 7] = [
    ("added", "Recently added"),
    ("title", "Title"),
    ("artist", "Artist"),
    ("album", "Album"),
    ("played", "Recently played"),
    ("plays", "Most played"),
    ("duration", "Duration"),
];

fn enc(s: &str) -> String {
    String::from(js_sys::encode_uri_component(s))
}

/// Play (or pause) the list, and shuffle: the row under every list's header.
#[component]
pub fn PlayAllBar(#[prop(into)] tracks: Signal<Vec<Track>>, #[prop(into)] context: String, #[prop(optional, into)] extra: Option<ViewFn>) -> impl IntoView {
    let p = use_player();
    let ctx = context.clone();
    let is_this = Signal::derive(move || p.context.get().as_deref() == Some(ctx.as_str()));
    let on_play = move || {
        if is_this.get_untracked() {
            return p.toggle();
        }
        let list = tracks.get_untracked();
        if !list.is_empty() {
            let start = if p.shuffle.get_untracked() { (js_sys::Math::random() * list.len() as f64) as usize } else { 0 };
            p.play_tracks(&list, start, Some(context.clone()));
        }
    };
    view! {
        <div class="flex items-center gap-5 max-md:flex-1 md:gap-6">
            <PlayButton playing=Signal::derive(move || is_this.get() && p.playing.get()) on_click=on_play class="max-md:order-last max-md:ml-auto" />
            <button
                on:click=move |_| p.toggle_shuffle()
                class=move || format!("icon-btn relative transition-transform hover:scale-105 {}", if p.shuffle.get() { "text-accent hover:text-accent" } else { "" })
                title=move || if p.shuffle.get() { "Disable shuffle" } else { "Enable shuffle" }
                aria-label="Shuffle" aria-pressed=move || p.shuffle.get().to_string()
            >
                <Icon name="Shuffle" class="h-7 w-7" />
                {move || p.shuffle.get().then(|| view! { <span class="absolute bottom-0 left-1/2 h-1 w-1 -translate-x-1/2 rounded-full bg-accent"></span> })}
            </button>
            {extra.map(|e| e.run())}
        </div>
    }
}

fn use_filter(tracks: Signal<Option<Vec<Track>>>, q: RwSignal<String>) -> Signal<Vec<Track>> {
    Signal::derive(move || {
        let Some(list) = tracks.get() else { return vec![] };
        let s = q.get().trim().to_lowercase();
        if s.is_empty() {
            return list;
        }
        list.into_iter().filter(|t| format!("{} {} {}", t.title, t.artist, t.album.clone().unwrap_or_default()).to_lowercase().contains(&s)).collect()
    })
}

/// A search icon that opens into "Search in playlist" (like Spotify's).
#[component]
pub fn FilterInput(value: RwSignal<String>, #[prop(into, default = "Search in list".to_string())] placeholder: String) -> impl IntoView {
    let open = RwSignal::new(!value.get_untracked().is_empty());
    let input = NodeRef::<html::Input>::new();
    Effect::new(move |_| {
        if open.get() {
            if let Some(i) = input.get() {
                let _ = i.focus();
            }
        }
    });
    let (ph1, ph2) = (placeholder.clone(), placeholder.clone());
    move || {
        if !open.get() {
            let (a, b) = (ph1.clone(), ph1.clone());
            return view! {
                <button on:click=move |_| open.set(true) class="icon-btn hover:bg-text/10" title=a aria-label=b><Icon name="Search" class="h-5 w-5" /></button>
            }
            .into_any();
        }
        view! {
            <div class="relative">
                <Icon name="Search" class="pointer-events-none absolute left-2.5 top-1/2 h-4 w-4 -translate-y-1/2 text-muted" />
                <input
                    node_ref=input
                    prop:value=move || value.get()
                    on:input=move |e| value.set(event_target_value(&e))
                    on:blur=move |_| if value.get_untracked().is_empty() { open.set(false) }
                    on:keydown=move |e| if e.key() == "Escape" { value.set(String::new()); open.set(false); }
                    placeholder=ph2.clone()
                    class="h-8 w-44 rounded bg-text/10 pl-8 pr-2 text-sm text-text outline-none placeholder:text-muted sm:w-56"
                />
            </div>
        }
        .into_any()
    }
}

/// A row in the phone library list: picture, name and a grey line under it.
#[component]
fn LibraryRow(
    #[prop(into)] to: String,
    #[prop(into)] title: String,
    #[prop(into)] subtitle: String,
    #[prop(into)] image: ViewFn,
    #[prop(into, optional)] active: Signal<bool>,
    #[prop(optional)] pinned: bool,
    #[prop(into, optional)] on_context_menu: Option<Callback<web_sys::MouseEvent>>,
) -> impl IntoView {
    view! {
        <A href=to attr:class="flex items-center gap-3 rounded-md py-2 active:bg-text/10" on:contextmenu=move |e| if let Some(cb) = on_context_menu { cb.run(e) }>
            {image.run()}
            <span class="min-w-0 flex-1">
                <span class=move || format!("block truncate {}", if active.get() { "text-accent" } else { "" })>{title}</span>
                <span class="flex items-center gap-1.5 truncate text-sm text-muted">
                    {pinned.then(|| view! { <Icon name="Pin" class="h-3.5 w-3.5 shrink-0 rotate-45 text-accent" fill=true /> })}
                    {subtitle}
                </span>
            </span>
        </A>
    }
}

#[component]
pub fn LibraryPage() -> impl IntoView {
    let params = use_query_map();
    let actions = use_actions();
    let p = use_player();
    let playlist_menu = PlaylistMenu::new();
    let tab = Signal::derive(move || params.get().get("tab").unwrap_or_else(|| if media_matches("(max-width: 767px)") { "playlists".into() } else { "songs".into() }));
    let sort = RwSignal::new(ls_get("tuno-sort").unwrap_or_else(|| "added".into()));
    let q = RwSignal::new(String::new());

    let tracks = use_query::<Vec<Track>, _>("tracks", move || (tab.get() == "songs").then(|| sort.get()), move || {
        let s = sort.get_untracked();
        async move { api::tracks(&TrackFilter { sort: Some(s), ..Default::default() }).await }
    });
    let liked = use_query::<Vec<Track>, _>("tracks", move || (tab.get() == "playlists").then(|| "liked".to_string()), || async { api::tracks(&TrackFilter { liked: true, ..Default::default() }).await });
    let playlists = use_query::<Vec<PlaylistSummary>, _>("playlists", move || (tab.get() == "playlists").then(String::new), || api::playlists());
    let albums = use_query::<Vec<Album>, _>("albums", move || (tab.get() == "albums").then(String::new), || api::albums());
    let artists = use_query::<Vec<Artist>, _>("artists", move || (tab.get() == "artists").then(String::new), || api::artists());
    let all_tracks = Signal::derive(move || tracks.data.get().unwrap_or_default());
    let filtered = use_filter(tracks.data.into(), q);
    let ctx_is = move |c: String| Signal::derive(move || p.context.get().as_deref() == Some(c.as_str()));

    let new_playlist = move || {
        spawn_local(async move {
            match api::create_playlist("New playlist", &[]).await {
                Ok(pl) => {
                    crate::query::invalidate(&["playlists"]);
                    navigate(&format!("/playlist/{}", pl.id));
                }
                Err(e) => actions.ui.error(e),
            }
        });
    };
    let liked_count = move || plural(liked.data.with(|d| d.as_ref().map(|l| l.len()).unwrap_or(0)) as i64, "song");

    view! {
        <Page bar=move || view! { <PageBar avatar=true back=false solid=true title="Your Library" /> }>
            <div class="mb-4 flex items-center gap-3">
                <h1 class="flex-1 text-2xl font-bold tracking-tight md:text-3xl md:font-extrabold">"Your Library"</h1>
                <button on:click=move |_| new_playlist() class="icon-btn text-text md:hidden" aria-label="Create playlist"><Icon name="Plus" class="h-7 w-7" /></button>
            </div>
            <div class="no-scrollbar -mx-4 mb-5 flex gap-2 overflow-x-auto px-4 md:mx-0 md:px-0">
                {TABS.into_iter().map(|(id, label)| view! {
                    <button
                        on:click=move |_| crate::actions::navigate_replace(&format!("/library?tab={id}"))
                        class=move || format!("shrink-0 {}", if tab.get() == id { "chip-active" } else { "chip" })
                    >{label}</button>
                }).collect_view()}
            </div>

            {move || (tab.get() == "songs").then(|| {
                if tracks.data.with(|d| d.as_ref().map(|l| l.is_empty()).unwrap_or(false)) {
                    return view! {
                        <Empty
                            icon=|| view! { <Icon name="Library" class="h-12 w-12" /> }
                            title="Your library is empty"
                            body=|| "Paste a link to a song, album or playlist from YouTube, Spotify, SoundCloud and more — or search and hit download."
                            action=move || view! { <button on:click=move |_| actions.ui.open_import("", None) class="btn-accent px-8 py-3"><Icon name="Link2" class="h-4 w-4" />" Add from link"</button> }
                        />
                    }.into_any();
                }
                view! {
                    <div class="mb-6 flex flex-wrap items-center justify-between gap-4">
                        <PlayAllBar tracks=all_tracks context="library" />
                        <div class="flex items-center gap-2">
                            <FilterInput value=q placeholder="Search in songs" />
                            <select
                                on:change=move |e| { let v = event_target_value(&e); ls_set("tuno-sort", &v); sort.set(v); }
                                class="h-8 rounded bg-transparent px-2 text-sm text-muted outline-none hover:text-text" aria-label="Sort"
                            >
                                {SORTS.into_iter().map(|(id, label)| view! { <option value=id selected=move || sort.get() == id>{label}</option> }).collect_view()}
                            </select>
                        </div>
                    </div>
                    <div class="mb-3 flex items-center justify-between text-sm text-muted">
                        <span>{move || { let f = filtered.get(); format!("{} · {}", plural(f.len() as i64, "song"), fmt_long(f.iter().map(|t| t.duration.unwrap_or(0.0)).sum())) }}</span>
                        <A href="/settings?tab=storage" attr:class="font-semibold hover:text-text hover:underline">"Manage & delete songs"</A>
                    </div>
                    <div class="-mx-2 md:mx-0">
                        <TrackList tracks=filtered queue_source=all_tracks context="library" />
                    </div>
                }.into_any()
            })}

            {move || (tab.get() == "playlists").then(|| view! {
                <div class="md:hidden">
                    <LibraryRow
                        to="/liked" title="Liked Songs" pinned=true
                        subtitle=format!("Playlist • {}", liked_count())
                        image=|| view! { <LikedCover class="h-16 w-16" icon="h-6 w-6" /> }
                        active=ctx_is("liked".into())
                    />
                    {move || playlists.get().unwrap_or_default().into_iter().map(|pl| {
                        let pref = PlaylistRef { id: pl.id, name: pl.name.clone(), count: pl.count };
                        let (cover, covers) = (pl.cover.clone(), pl.covers.clone());
                        view! {
                            <LibraryRow
                                to=format!("/playlist/{}", pl.id) title=pl.name.clone()
                                on_context_menu=move |e: web_sys::MouseEvent| playlist_menu.on_context_menu(pref.clone(), &e)
                                subtitle={if pl.pending > 0 { format!("{} downloading", pl.pending) } else { format!("Playlist • {}", plural(pl.count, "song")) }}
                                image=move || view! { <Cover src=cover.clone() mosaic=covers.clone() class="h-16 w-16 shrink-0 shadow-none" /> }
                                active=ctx_is(format!("playlist:{}", pl.id))
                            />
                        }
                    }).collect_view()}
                    <button on:click=move |_| new_playlist() class="flex w-full items-center gap-3 py-2 text-left">
                        <span class="flex h-16 w-16 items-center justify-center rounded-full bg-text/10"><Icon name="Plus" class="h-7 w-7" /></span>
                        <span>"Create playlist"</span>
                    </button>
                </div>
                <div class=format!("{GRID} max-md:hidden")>
                    <Card
                        on_click=move || new_playlist() title="New playlist" subtitle="Start from scratch"
                        cover_node=|| view! { <div class="cover flex aspect-square w-full items-center justify-center bg-elevated"><Icon name="Plus" class="h-12 w-12 text-muted" /></div> }
                    />
                    <Card
                        to="/liked" title="Liked Songs" subtitle=format!("Playlist • {}", liked_count())
                        cover_node=|| view! { <LikedCover class="aspect-square h-auto w-full" icon="h-1/3 w-1/3" /> }
                    />
                    {move || playlists.get().unwrap_or_default().into_iter().map(|pl| {
                        let pref = PlaylistRef { id: pl.id, name: pl.name.clone(), count: pl.count };
                        let ctx = format!("playlist:{}", pl.id);
                        let (c1, c2, id) = (ctx.clone(), ctx.clone(), pl.id);
                        view! {
                            <Card
                                to=format!("/playlist/{}", pl.id)
                                on_context_menu=move |e: web_sys::MouseEvent| playlist_menu.on_context_menu(pref.clone(), &e)
                                cover=pl.cover.clone() mosaic=pl.covers.clone() title=pl.name.clone()
                                subtitle=format!("Playlist • {}{}", plural(pl.count, "song"), if pl.pending > 0 { format!(" · {} downloading", pl.pending) } else { String::new() })
                                playing=Signal::derive(move || p.context.get().as_deref() == Some(c1.as_str()) && p.playing.get())
                                on_play=move || {
                                    if p.context.get_untracked().as_deref() == Some(c2.as_str()) { return p.toggle(); }
                                    let ctx = c2.clone();
                                    spawn_local(async move { if let Ok(full) = api::playlist(id).await { p.play_tracks(&full.tracks, 0, Some(ctx)); } });
                                }
                            />
                        }
                    }).collect_view()}
                </div>
            })}

            {move || (tab.get() == "albums").then(|| view! {
                {move || albums.data.with(|d| d.as_ref().map(|l| l.is_empty()).unwrap_or(false)).then(|| view! { <p class="text-muted">"No albums yet. Albums show up when songs have album info."</p> })}
                <div class="md:hidden">
                    {move || albums.get().unwrap_or_default().into_iter().map(|a| {
                        let cover = a.cover.clone();
                        view! { <LibraryRow to=format!("/album/{}", enc(&a.album)) title=a.album.clone() subtitle=format!("Album • {}", a.artist)
                            image=move || view! { <Cover src=Some(cover.clone()) class="h-16 w-16 shrink-0 shadow-none" /> } active=ctx_is(format!("album:{}", a.album)) /> }
                    }).collect_view()}
                </div>
                <div class=format!("{GRID} max-md:hidden")>
                    {move || albums.get().unwrap_or_default().into_iter().map(|a| view! {
                        <Card to=format!("/album/{}", enc(&a.album)) cover=Some(a.cover.clone()) title=a.album.clone() subtitle=format!("{} · {}", a.artist, plural(a.count, "song")) />
                    }).collect_view()}
                </div>
            })}

            {move || (tab.get() == "artists").then(|| view! {
                <div class="md:hidden">
                    {move || artists.get().unwrap_or_default().into_iter().map(|a| {
                        let cover = a.cover.clone();
                        view! { <LibraryRow to=format!("/artist/{}", enc(&a.artist)) title=a.artist.clone() subtitle="Artist"
                            image=move || view! { <Cover src=Some(cover.clone()) round=true class="h-16 w-16 shrink-0 shadow-none" /> } active=ctx_is(format!("artist:{}", a.artist)) /> }
                    }).collect_view()}
                </div>
                <div class=format!("{GRID} max-md:hidden")>
                    {move || artists.get().unwrap_or_default().into_iter().map(|a| view! {
                        <Card round=true to=format!("/artist/{}", enc(&a.artist)) cover=Some(a.cover.clone()) title=a.artist.clone() subtitle=format!("Artist • {}", plural(a.count, "song")) />
                    }).collect_view()}
                </div>
            })}
            {playlist_menu.view()}
        </Page>
    }
}

#[component]
pub fn LikedPage() -> impl IntoView {
    let p = use_player();
    let auth = use_auth();
    let liked = use_query::<Vec<Track>, _>("tracks", || Some("liked".to_string()), || async { api::tracks(&TrackFilter { liked: true, ..Default::default() }).await });
    let tracks = Signal::derive(move || liked.data.get().unwrap_or_default());
    let q = RwSignal::new(String::new());
    let filtered = use_filter(liked.data.into(), q);
    let is_this = Signal::derive(move || p.context.get().as_deref() == Some("liked"));
    let on_play = move || {
        if is_this.get_untracked() {
            p.toggle()
        } else {
            let t = tracks.get_untracked();
            if !t.is_empty() {
                p.play_tracks(&t, 0, Some("liked".into()));
            }
        }
    };
    view! {
        <div class="animate-fade-in pb-10">
            <PageBar title="Liked Songs" playing=Signal::derive(move || is_this.get() && p.playing.get()) on_play=on_play />
            <GradientHeader
                kicker="Playlist" title="Liked Songs" color=Some("#5038a0".to_string())
                cover_node=|| view! { <LikedCover class="h-56 w-56 shadow-[0_4px_60px_rgb(0_0_0/0.5)] md:h-[232px] md:w-[232px]" icon="h-20 w-20" /> }
                meta=move || view! {
                    {move || auth.user.get().map(|u| view! { <Avatar name=u.name.clone() class="mr-1 h-6 w-6 text-xs" /> })}
                    <span class="font-bold">{move || auth.user.get().map(|u| u.name).unwrap_or_default()}</span>
                    <span class="text-text/70">{move || format!("• {}", plural(tracks.get().len() as i64, "song"))}</span>
                }
            />
            <ActionBar tint=Some("#5038a0".to_string())>
                <PlayAllBar tracks=tracks context="liked" />
                <div class="ml-auto max-md:hidden"><FilterInput value=q placeholder="Search in Liked Songs" /></div>
            </ActionBar>
            <div class="relative px-2 md:px-4">
                {move || if tracks.get().is_empty() && liked.data.with(|d| d.is_some()) {
                    view! { <Empty icon=|| view! { <Icon name="Heart" class="h-12 w-12" /> } title="Songs you like will appear here" body=|| "Save songs by tapping the plus icon." /> }.into_any()
                } else {
                    view! { <TrackList tracks=filtered queue_source=tracks context="liked" /> }.into_any()
                }}
            </div>
        </div>
    }
}
