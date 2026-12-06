use crate::{
    actions::{navigate, navigate_replace, use_actions},
    api::{api, Album, Artist, Home, SearchResult},
    components::{
        cover::Cover,
        equalizer::Equalizer,
        menu::{Menu, MenuHandle, MenuItem},
        page::{Card, Empty, Page, PageBar, Shelf, GRID, SHELF_ITEM},
        topbar::{focus_search, SearchBox},
    },
    icons::Icon,
    player::{from_result, from_track, use_player, QueueItem},
    query::{use_query, Query},
    store_ui::use_ui,
    util::{fmt_time, ls_set, source_color, source_label, stored, window},
};
use leptos::{prelude::*, task::spawn_local};
use leptos_router::hooks::use_query_map;
use std::sync::Arc;

const TABS: [(&str, &str); 7] = [
    ("all", "All"),
    ("playlists", "Playlists"),
    ("ytmusic", "YT Music"),
    ("youtube", "YouTube"),
    ("soundcloud", "SoundCloud"),
    ("spotify", "Spotify"),
    ("library", "Your library"),
];

fn enc(s: &str) -> String {
    String::from(js_sys::encode_uri_component(s))
}

fn open_url(url: &str) {
    let _ = window().open_with_url_and_target_and_features(url, "_blank", "noopener");
}

/// `isLoading` of react-query: fetching with nothing to show yet.
fn waiting<T: Clone + Send + Sync + 'static>(q: Query<T>) -> Signal<bool> {
    Signal::derive(move || q.loading.get() && q.data.with(|d| d.is_none()))
}

fn use_source(q: Signal<String>, source: &'static str) -> Query<Vec<SearchResult>> {
    use_query(
        "search",
        move || {
            let q = q.get();
            (!q.is_empty()).then(|| format!("{source}|{q}"))
        },
        move || {
            let q = q.get_untracked();
            async move { api::search(&q, source).await }
        },
    )
}

#[component]
pub fn SearchPage() -> impl IntoView {
    let params = use_query_map();
    let q = Signal::derive(move || params.get().get("q").unwrap_or_default().trim().to_string());
    let tab = Signal::derive(move || params.get().get("tab").unwrap_or_else(|| "all".into()));
    let recent = RwSignal::new(stored::<Vec<String>>("tuno-recent-searches").unwrap_or_default());
    let save = move |list: Vec<String>| {
        ls_set("tuno-recent-searches", &serde_json::to_string(&list).unwrap_or_default());
        recent.set(list);
    };

    // Only remember a search once it has settled (the search box updates the URL while you type).
    Effect::new(move |prev: Option<Option<leptos::leptos_dom::helpers::TimeoutHandle>>| {
        if let Some(Some(h)) = prev {
            h.clear();
        }
        let text = q.get();
        if text.is_empty() {
            return None;
        }
        set_timeout_with_handle(
            move || {
                let mut list: Vec<String> = recent.get_untracked().into_iter().filter(|r| r.to_lowercase() != text.to_lowercase()).collect();
                list.insert(0, text.clone());
                list.truncate(12);
                save(list);
            },
            std::time::Duration::from_millis(2500),
        )
        .ok()
    });

    move || {
        if q.get().is_empty() {
            view! {
                <Page bar=move || view! { <PageBar avatar=true back=false solid=true /> }>
                    <h1 class="mb-4 text-2xl font-bold tracking-tight md:hidden">"Search"</h1>
                    <div class="mb-6 md:hidden"><SearchBox page=true /></div>
                    {move || {
                        let list = recent.get();
                        (!list.is_empty()).then(|| view! {
                            <section class="mb-8">
                                <h2 class="mb-3 text-2xl font-bold tracking-tight">"Recent searches"</h2>
                                <div class="flex flex-wrap gap-2">
                                    {list.into_iter().map(|r| {
                                        let (r1, r2, r3) = (r.clone(), r.clone(), r.clone());
                                        view! {
                                            <span class="chip gap-1.5 pr-1.5">
                                                <button on:click=move |_| navigate(&format!("/search?q={}", enc(&r1)))>{r}</button>
                                                <button
                                                    on:click=move |_| save(recent.get_untracked().into_iter().filter(|x| *x != r2).collect())
                                                    class="rounded-full p-0.5 text-muted hover:text-text" aria-label=format!("Remove {r3}")
                                                ><Icon name="X" class="h-3.5 w-3.5" /></button>
                                            </span>
                                        }
                                    }).collect_view()}
                                </div>
                            </section>
                        })
                    }}
                    <BrowseAll />
                </Page>
            }
            .into_any()
        } else {
            view! {
                <Page bar=move || view! { <PageBar back=false solid=true /> }>
                    <div class="mb-4 md:hidden"><SearchBox page=true /></div>
                    <div class="no-scrollbar -mx-4 mb-6 flex gap-2 overflow-x-auto px-4 md:mx-0 md:px-0">
                        {TABS.into_iter().map(|(id, label)| view! {
                            <button
                                on:click=move |_| {
                                    let suffix = if id == "all" { String::new() } else { format!("&tab={id}") };
                                    navigate_replace(&format!("/search?q={}{suffix}", enc(&q.get_untracked())));
                                }
                                class=move || format!("shrink-0 {}", if tab.get() == id { "chip-active" } else { "chip" })
                            >{label}</button>
                        }).collect_view()}
                    </div>
                    {move || match tab.get().as_str() {
                        "all" => view! { <AllResults q=q /> }.into_any(),
                        "playlists" => view! { <PlaylistResults q=q /> }.into_any(),
                        s => {
                            let source = TABS.iter().find(|(id, _)| *id == s).map(|(id, _)| *id).unwrap_or("ytmusic");
                            view! { <SourceResults q=q source=source /> }.into_any()
                        }
                    }}
                </Page>
            }
            .into_any()
        }
    }
}

/// Colors for the Browse cards, in the spirit of Spotify's category tiles.
const BROWSE_COLORS: [&str; 12] = ["#dc148c", "#006450", "#8400e7", "#1e3264", "#e8115b", "#477d95", "#e91429", "#503750", "#b06239", "#0d73ec", "#148a08", "#7358ff"];

#[component]
fn BrowseCard(#[prop(into)] title: String, color: &'static str, #[prop(into, optional)] image: String, on_click: Callback<()>, #[prop(optional)] round: bool) -> impl IntoView {
    view! {
        <button on:click=move |_| on_click.run(()) class="relative aspect-[16/9] overflow-hidden rounded-lg p-3 text-left md:aspect-square md:p-4" style=format!("background: {color}")>
            <span class="relative z-10 line-clamp-2 break-words text-base font-bold text-white md:text-2xl md:tracking-tight">{title}</span>
            {(!image.is_empty()).then(|| view! {
                <Cover src=Some(image.clone()) round=round class="absolute -bottom-1 -right-3 h-[52%] w-auto rotate-[25deg] shadow-[0_2px_4px_rgb(0_0_0/0.2)] md:h-[45%]" />
            })}
        </button>
    }
}

/// The search page before you type: shortcuts into your library and its artists and albums, as colored tiles.
#[component]
fn BrowseAll() -> impl IntoView {
    let artists = use_query::<Vec<Artist>, _>("artists", || Some(String::new()), || api::artists());
    let albums = use_query::<Vec<Album>, _>("albums", || Some(String::new()), || api::albums());
    let home = use_query::<Home, _>("home", || Some(String::new()), || api::home());
    view! {
        <section>
            <h2 class="mb-4 text-base font-bold md:text-2xl md:tracking-tight">"Browse all"</h2>
            <div class="grid grid-cols-2 gap-4 sm:grid-cols-3 lg:grid-cols-4 xl:grid-cols-5 2xl:grid-cols-6">
                {move || {
                    let artists = artists.get().unwrap_or_default();
                    let albums = albums.get().unwrap_or_default();
                    let home = home.get();
                    let cover = |i: usize| home.as_ref().and_then(|h| h.recently_added.get(i)).and_then(|t| t.cover.clone()).or_else(|| artists.get(i).map(|a| a.cover.clone()));
                    let focus = Callback::new(|_| focus_search());
                    let fixed: Vec<(&str, Callback<()>, Option<String>)> = vec![
                        ("Liked Songs", Callback::new(|_| navigate("/liked")), cover(0)),
                        ("Your Library", Callback::new(|_| navigate("/library")), cover(1)),
                        ("Downloads", Callback::new(|_| navigate("/downloads")), cover(2)),
                        ("YT Music", focus, cover(3)),
                        ("YouTube", focus, cover(4)),
                        ("SoundCloud", focus, cover(5)),
                    ];
                    let n_fixed = fixed.len();
                    let mut top = artists.clone();
                    top.sort_by(|a, b| b.count.cmp(&a.count));
                    top.truncate(12);
                    let n_top = top.len();
                    let mut top_albums = albums;
                    top_albums.sort_by(|a, b| b.count.cmp(&a.count));
                    top_albums.truncate(6);
                    let color = |i: usize| BROWSE_COLORS[i % BROWSE_COLORS.len()];
                    view! {
                        {fixed.into_iter().enumerate().map(|(i, (t, cb, img))| view! { <BrowseCard title=t color=color(i) image=img.unwrap_or_default() on_click=cb /> }).collect_view()}
                        {top.into_iter().enumerate().map(|(i, a)| {
                            let name = a.artist.clone();
                            view! { <BrowseCard title=a.artist.clone() round=true color=color(i + n_fixed) image=a.cover.clone() on_click=Callback::new(move |_| navigate(&format!("/artist/{}", enc(&name)))) /> }
                        }).collect_view()}
                        {top_albums.into_iter().enumerate().map(|(i, a)| {
                            let name = a.album.clone();
                            view! { <BrowseCard title=a.album.clone() color=color(i + n_fixed + n_top) image=a.cover.clone() on_click=Callback::new(move |_| navigate(&format!("/album/{}", enc(&name)))) /> }
                        }).collect_view()}
                    }
                }}
            </div>
            <p class="mt-8 max-w-xl text-sm text-muted">"Search YouTube Music, YouTube, SoundCloud and your own library at once, or paste any link (Spotify too) in the search bar to download it."</p>
        </section>
    }
}

#[component]
fn ResultSection(
    title: &'static str,
    source: &'static str,
    q: Signal<String>,
    data: Signal<Vec<SearchResult>>,
    loading: Signal<bool>,
    error: Signal<Option<String>>,
) -> impl IntoView {
    view! {
        <section class="mb-8">
            <div class="mb-2 flex items-center justify-between">
                <h2 class="flex items-center gap-2 text-2xl font-bold tracking-tight">
                    {title}
                    {move || loading.get().then(|| view! { <Icon name="Loader2" class="h-5 w-5 animate-spin text-muted" /> })}
                </h2>
                {move || (data.get().len() > 5).then(|| view! {
                    <button
                        on:click=move |_| navigate_replace(&format!("/search?q={}&tab={source}", enc(&q.get_untracked())))
                        class="text-sm font-semibold text-muted hover:text-text hover:underline"
                    >"Show all"</button>
                })}
            </div>
            {move || {
                if let Some(e) = error.get() {
                    view! { <p class="text-sm text-red-400">{e}</p> }.into_any()
                } else if loading.get() {
                    view! { <SkeletonRows n=4 /> }.into_any()
                } else {
                    let d = data.get();
                    if d.is_empty() {
                        view! { <p class="text-sm text-muted">"No results."</p> }.into_any()
                    } else {
                        view! { <ResultList results=d.into_iter().take(5).collect() /> }.into_any()
                    }
                }
            }}
        </section>
    }
}

fn of_kind(q: Query<Vec<SearchResult>>, kind: &'static str) -> Signal<Vec<SearchResult>> {
    Signal::derive(move || q.data.with(|d| d.iter().flatten().filter(|r| r.kind == kind).cloned().collect()))
}

#[component]
fn AllResults(q: Signal<String>) -> impl IntoView {
    let ytm = use_source(q, "ytmusic");
    let lib = use_source(q, "library");
    let yt = use_source(q, "youtube");
    let sc = use_source(q, "soundcloud");
    let actions = use_actions();
    let songs = of_kind(ytm, "track");
    let albums = of_kind(ytm, "album");
    // Library results also hold playlists; the songs section and the top result only use songs.
    let lib_tracks = of_kind(lib, "track");
    let playlists = Signal::derive(move || {
        let mut v: Vec<SearchResult> = lib.data.with(|d| d.iter().flatten().filter(|r| r.kind == "playlist").cloned().collect());
        v.extend(ytm.data.with(|d| d.iter().flatten().filter(|r| r.kind == "playlist").cloned().collect::<Vec<_>>()));
        v
    });
    let top = Signal::derive(move || lib_tracks.get().into_iter().next().or_else(|| songs.get().into_iter().next()));
    let all = |q: Query<Vec<SearchResult>>| Signal::derive(move || q.data.get().unwrap_or_default());

    view! {
        <div>
            <div class="mb-8 grid gap-6 lg:grid-cols-[minmax(0,2fr)_minmax(0,3fr)]">
                <section>
                    <h2 class="mb-3 text-2xl font-bold tracking-tight">"Top result"</h2>
                    {move || match top.get() {
                        Some(r) => view! { <TopResult r=r /> }.into_any(),
                        None => view! { <div class="h-56 animate-pulse rounded-lg bg-text/5"></div> }.into_any(),
                    }}
                </section>
                <ResultSection title="Songs" source="ytmusic" q=q data=songs loading=waiting(ytm) error=ytm.error.into() />
            </div>
            {move || (!lib_tracks.get().is_empty()).then(|| view! {
                <ResultSection title="In your library" source="library" q=q data=lib_tracks loading=waiting(lib) error=lib.error.into() />
            })}
            {move || {
                let list = albums.get();
                (!list.is_empty()).then(|| view! {
                    <Shelf title="Albums">
                        {list.into_iter().map(|a| {
                            let url = a.url.clone();
                            view! {
                                <div class=SHELF_ITEM>
                                    <Card
                                        cover=a.thumbnail.clone() title=a.title.clone()
                                        subtitle=format!("{}{}", a.album.as_ref().map(|x| format!("{x} · ")).unwrap_or_default(), a.artist)
                                        on_click=move || spawn_local({ let url = url.clone(); async move { let _ = actions.import_url(&url, None).await; } })
                                        badge=|| view! { <span class="flex items-center gap-1 rounded-full bg-black/70 px-2 py-1 text-xs font-semibold text-white"><Icon name="CloudDownload" class="h-3.5 w-3.5" />" Download album"</span> }
                                    />
                                </div>
                            }
                        }).collect_view()}
                    </Shelf>
                })
            }}
            {move || {
                let list = playlists.get();
                (!list.is_empty()).then(|| view! {
                    <Shelf title="Playlists">
                        {list.into_iter().map(|p| view! { <div class=SHELF_ITEM><PlaylistCard r=p /></div> }).collect_view()}
                    </Shelf>
                })
            }}
            <ResultSection title="YouTube" source="youtube" q=q data=all(yt) loading=waiting(yt) error=yt.error.into() />
            <ResultSection title="SoundCloud" source="soundcloud" q=q data=all(sc) loading=waiting(sc) error=sc.error.into() />
        </div>
    }
}

#[component]
fn SourceResults(q: Signal<String>, source: &'static str) -> impl IntoView {
    let res = use_source(q, source);
    let actions = use_actions();
    let loading = waiting(res);
    move || {
        if loading.get() {
            return view! { <SkeletonRows n=10 /> }.into_any();
        }
        if let Some(e) = res.error.get() {
            return view! { <p class="text-sm text-red-400">{e}</p> }.into_any();
        }
        let data = res.data.get().unwrap_or_default();
        if data.is_empty() {
            return view! { <Empty icon=|| view! { <Icon name="SearchX" class="h-12 w-12" /> } title=format!("No results for “{}”", q.get()) body=|| "Try different words, or paste a link." /> }.into_any();
        }
        let by = |k: &str| data.iter().filter(|r| r.kind == k).cloned().collect::<Vec<_>>();
        let (tracks, albums, playlists) = (by("track"), by("album"), by("playlist"));
        view! {
            <div>
                <ResultList results=tracks />
                {(!albums.is_empty()).then(|| view! {
                    <div class="mt-10">
                        <Shelf title="Albums">
                            {albums.into_iter().map(|a| {
                                let url = a.url.clone();
                                view! {
                                    <div class=SHELF_ITEM>
                                        <Card cover=a.thumbnail.clone() title=a.title.clone() subtitle=a.artist.clone()
                                            on_click=move || spawn_local({ let url = url.clone(); async move { let _ = actions.import_url(&url, None).await; } }) />
                                    </div>
                                }
                            }).collect_view()}
                        </Shelf>
                    </div>
                })}
                {(!playlists.is_empty()).then(|| view! {
                    <div class="mt-10">
                        <Shelf title="Playlists">
                            {playlists.into_iter().map(|p| view! { <div class=SHELF_ITEM><PlaylistCard r=p /></div> }).collect_view()}
                        </Shelf>
                    </div>
                })}
            </div>
        }
        .into_any()
    }
}

/// Playlists from YT Music, your library and Spotify. Spotify only shows up once its keys are saved.
#[component]
fn PlaylistResults(q: Signal<String>) -> impl IntoView {
    let ytm = use_source(q, "ytmusic");
    let lib = use_source(q, "library");
    let sp = use_source(q, "spotify");
    let lists = Signal::derive(move || {
        let mut v = vec![];
        for src in [lib, ytm, sp] {
            src.data.with(|d| v.extend(d.iter().flatten().filter(|r| r.kind == "playlist").cloned()));
        }
        v
    });
    let (wy, wl, ws) = (waiting(ytm), waiting(lib), waiting(sp));
    move || {
        let list = lists.get();
        if list.is_empty() && (wy.get() || wl.get() || ws.get()) {
            return view! { <SkeletonRows n=6 /> }.into_any();
        }
        view! {
            <div>
                {sp.error.get().map(|e| view! { <p class="mb-4 text-sm text-muted">{e}</p> })}
                {if list.is_empty() {
                    view! { <Empty icon=|| view! { <Icon name="SearchX" class="h-12 w-12" /> } title=format!("No playlists for “{}”", q.get()) body=|| "Try different words, or paste a playlist link." /> }.into_any()
                } else {
                    view! { <div class=GRID>{list.into_iter().map(|r| view! { <PlaylistCard r=r /> }).collect_view()}</div> }.into_any()
                }}
            </div>
        }
        .into_any()
    }
}

/// A playlist card. Library playlists open; online ones download to your library.
#[component]
fn PlaylistCard(r: SearchResult) -> impl IntoView {
    let actions = use_actions();
    let from_library = r.source == "library";
    let url = r.url.clone();
    view! {
        <Card
            cover=r.thumbnail.clone() title=r.title.clone()
            subtitle=format!("{} · {}", source_label(&r.source), r.artist)
            on_click=move || if from_library { navigate(&url) } else { spawn_local({ let url = url.clone(); async move { let _ = actions.import_url(&url, None).await; } }) }
            badge=move || (!from_library).then(|| view! { <span class="flex items-center gap-1 rounded-full bg-black/70 px-2 py-1 text-xs font-semibold text-white"><Icon name="CloudDownload" class="h-3.5 w-3.5" />" Download playlist"</span> })
        />
    }
}

#[component]
fn TopResult(r: SearchResult) -> impl IntoView {
    let list = vec![r.clone()];
    view! {
        <div class="group relative rounded-lg bg-[#181818] p-5 transition-colors hover:bg-[#282828]">
            <Cover src=r.thumbnail.clone() class="mb-5 h-24 w-24 shadow-xl" />
            <div class="truncate text-3xl font-extrabold tracking-tight">{r.title.clone()}</div>
            <div class="mt-1 flex items-center gap-2 text-sm text-muted">
                <span class="truncate">{r.artist.clone()}</span>
                <SourceBadge source=(if r.track_id.is_some() { "library" } else { r.source.as_str() }).to_string() />
            </div>
            <button
                on:click=move |_| play(list.clone(), 0)
                class="absolute bottom-5 right-5 flex h-14 w-14 items-center justify-center rounded-full bg-accent text-on-accent opacity-0 shadow-xl transition-all group-hover:opacity-100 max-md:opacity-100"
                aria-label="Play"
            ><Icon name="Play" class="h-6 w-6 translate-x-0.5" fill=true /></button>
        </div>
    }
}

#[component]
fn SourceBadge(source: String) -> impl IntoView {
    view! {
        <span class="shrink-0 rounded px-1.5 py-0.5 text-[10px] font-bold uppercase tracking-wide text-white" style=format!("background: {}", source_color(&source))>
            {source_label(&source).to_string()}
        </span>
    }
}

/// Plays search results: library tracks from disk, everything else streamed from the source.
fn play(results: Vec<SearchResult>, index: usize) {
    let p = use_player();
    spawn_local(async move {
        let mut items: Vec<QueueItem> = Vec::with_capacity(results.len());
        let mut failed = false;
        for r in &results {
            match r.track_id {
                Some(id) => match api::track(id).await {
                    Ok(t) => items.push(from_track(t)),
                    Err(_) => {
                        failed = true;
                        break;
                    }
                },
                None => items.push(from_result(r)),
            }
        }
        if failed {
            items = results.iter().map(from_result).collect();
        }
        items.retain(|i| i.track.is_some() || i.preview.is_some());
        p.play_items(items, index, None);
    });
}

#[component]
fn ResultList(results: Vec<SearchResult>) -> impl IntoView {
    let all = Arc::new(results);
    view! {
        <div>
            {all.iter().cloned().enumerate().map(|(i, r)| {
                let all = all.clone();
                view! { <ResultRow r=r on_play=move || play((*all).clone(), i) /> }
            }).collect_view()}
        </div>
    }
}

#[component]
fn ResultRow(r: SearchResult, #[prop(into)] on_play: Callback<()>) -> impl IntoView {
    let actions = use_actions();
    let ui = use_ui();
    let p = use_player();
    let menu = MenuHandle::new();
    let owned = r.track_id.is_some();
    // Spotify tracks can't be streamed, so their row opens the Spotify page instead of playing.
    let streamable = r.source != "spotify";
    let key = r.key.clone();
    let pending = Signal::derive(move || ui.pending_keys.with(|s| s.contains(&key)));
    let (track_id, url) = (r.track_id, r.url.clone());
    let is_current = Signal::derive({
        let url = url.clone();
        move || p.queue.with(|q| q.get(p.index.get()).map(|cur| (track_id.is_some() && cur.track.as_ref().map(|t| t.id) == track_id) || cur.preview.as_ref().map(|pv| pv.url.as_str()) == Some(url.as_str())).unwrap_or(false))
    });
    let hover = StoredValue::new_local(None::<leptos::leptos_dom::helpers::TimeoutHandle>);
    let (u1, u2, u3, u4) = (url.clone(), url.clone(), url.clone(), url.clone());
    let r2 = r.clone();
    let r3 = r.clone();
    let r4 = r.clone();

    view! {
        <div
            on:dblclick=move |_| if streamable { on_play.run(()) }
            on:contextmenu=move |e| { e.prevent_default(); menu.open(&e); }
            on:pointerenter=move |_| {
                if owned { return; }
                let u = u1.clone();
                hover.set_value(set_timeout_with_handle(move || { let u = u.clone(); spawn_local(async move { api::warm_preview(&u).await }); }, std::time::Duration::from_millis(250)).ok());
            }
            on:pointerleave=move |_| { if let Some(h) = hover.get_value() { h.clear(); } }
            class=move || format!("group flex h-row items-center gap-3 rounded px-2 transition-colors hover:bg-text/10 {}", if menu.is_open() { "bg-text/10" } else { "" })
        >
            <button
                on:click=move |_| if !streamable { open_url(&u2) } else if is_current.get_untracked() { p.toggle() } else { on_play.run(()) }
                class="relative shrink-0" aria-label=format!("Play {}", r.title)
            >
                <Cover src=r.thumbnail.clone() class="h-10 w-10 shadow-none" />
                <span class=move || format!("cover absolute inset-0 items-center justify-center bg-black/50 {}", if is_current.get() { "flex" } else { "hidden group-hover:flex" })>
                    {move || if is_current.get() && p.playing.get() { view! { <Equalizer /> }.into_any() } else { view! { <Icon name="Play" class="h-4 w-4 text-white" fill=true /> }.into_any() }}
                </span>
            </button>
            <div class="min-w-0 flex-1">
                <div class=move || format!("truncate text-sm font-medium {}", if is_current.get() { "text-accent" } else { "" })>{r.title.clone()}</div>
                <div class="flex items-center gap-2 text-sm text-muted">
                    <span class="truncate">{r.artist.clone()}</span>
                    {r.album.clone().filter(|_| r.source == "ytmusic").map(|a| view! { <span class="hidden truncate lg:inline">{format!("· {a}")}</span> })}
                </div>
            </div>
            <SourceBadge source=(if owned && r.source != "library" { "library" } else { r.source.as_str() }).to_string() />
            <span class="hidden w-12 text-right text-sm tabular-nums text-muted sm:block">{fmt_time(r.duration)}</span>
            {if owned {
                view! { <span class="flex h-9 w-9 items-center justify-center text-accent" title="In your library"><Icon name="Check" class="h-5 w-5" /></span> }.into_any()
            } else {
                let r = r2.clone();
                view! {
                    <button
                        on:click=move |_| { let r = r.clone(); spawn_local(async move { let _ = actions.download_result(&r).await; }); }
                        disabled=move || pending.get()
                        class=move || format!("icon-btn h-9 w-9 {}", if pending.get() { "text-accent" } else { "" })
                        title="Download to library" aria-label="Download to library"
                    >
                        {move || if pending.get() { view! { <Icon name="Loader2" class="h-5 w-5 animate-spin" /> }.into_any() } else { view! { <Icon name="CloudDownload" class="h-5 w-5" /> }.into_any() }}
                    </button>
                }.into_any()
            }}
            <button on:click=move |e| menu.open(&e) class="icon-btn opacity-0 group-hover:opacity-100 max-md:opacity-100" aria-label="More"><Icon name="MoreHorizontal" class="h-5 w-5" /></button>
            <Show when=move || menu.is_open()>
                {
                    let mut items = vec![];
                    if streamable {
                        let r = r3.clone();
                        items.push(MenuItem::new("Play next", Some("ListStart"), move || p.play_next(vec![from_result(&r)])));
                        let r = r3.clone();
                        items.push(MenuItem::new("Add to queue", Some("ListEnd"), move || p.add_to_queue(vec![from_result(&r)])));
                    }
                    if !owned {
                        let r = r4.clone();
                        items.push(MenuItem::new("Download to library", Some("CloudDownload"), move || { let r = r.clone(); spawn_local(async move { let _ = actions.download_result(&r).await; }); }));
                    }
                    let u = u3.clone();
                    items.push(MenuItem::new("Open original", Some("ExternalLink"), move || open_url(&u)));
                    view! { <Menu handle=menu items=items /> }
                }
            </Show>
        </div>
    }
}

#[component]
fn SkeletonRows(n: usize) -> impl IntoView {
    view! {
        <div class="space-y-1">
            {(0..n).map(|_| view! {
                <div class="flex h-row items-center gap-3 px-2">
                    <div class="cover h-10 w-10 animate-pulse bg-text/10"></div>
                    <div class="flex-1 space-y-2">
                        <div class="h-3 w-1/2 animate-pulse rounded bg-text/10"></div>
                        <div class="h-3 w-1/3 animate-pulse rounded bg-text/5"></div>
                    </div>
                </div>
            }).collect_view()}
        </div>
    }
}
