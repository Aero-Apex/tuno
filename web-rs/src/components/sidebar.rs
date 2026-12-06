use crate::{
    actions::navigate,
    api::{api, Album, Artist, JobsReply, PlaylistSummary},
    components::{
        cover::Cover,
        menu::{Menu, MenuHandle, MenuItem},
        playlist_menu::{PlaylistMenu, PlaylistRef},
    },
    icons::{Icon, LibraryIcon, SearchIcon},
    player::use_player,
    query::use_query,
    store_ui::use_ui,
    theme::use_theme,
    util::{self, plural},
};
use leptos::{ev, prelude::*, task::spawn_local};
use leptos_router::{components::A, hooks::use_location};
use serde::{de::DeserializeOwned, Serialize};

/// How many downloads are queued or running. (No polling: the live event stream keeps this up to date.)
pub fn use_active_jobs() -> Signal<usize> {
    let jobs = use_query::<JobsReply, _>("jobs", || Some(String::new()), || api::jobs());
    Signal::derive(move || jobs.get().map(|d| d.jobs.iter().filter(|j| j.status == "running" || j.status == "queued").count()).unwrap_or(0))
}

/// The purple "Liked Songs" picture with a white heart.
#[component]
pub fn LikedCover(#[prop(into, default = "h-12 w-12".into())] class: String, #[prop(into, default = "h-4 w-4".into())] icon: String) -> impl IntoView {
    view! {
        <div class=format!("cover flex shrink-0 items-center justify-center bg-gradient-to-br from-[#450af5] via-[#8e8ee5] to-[#c4efd9] {class}")>
            <Icon name="Heart" fill=true class=format!("text-white {icon}") />
        </div>
    }
}

/// True when the current page is `to` (or, unless `end`, inside it).
pub fn is_active(pathname: &str, to: &str, end: bool) -> bool {
    let to = to.split('?').next().unwrap_or(to);
    if end || to == "/" {
        pathname == to
    } else {
        pathname == to || pathname.starts_with(&format!("{}/", to.trim_end_matches('/')))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Filter {
    Playlists,
    Artists,
    Albums,
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Sort {
    Recents,
    Added,
    Alpha,
}

const SORTS: [(Sort, &str); 3] = [(Sort::Recents, "Recents"), (Sort::Added, "Recently Added"), (Sort::Alpha, "Alphabetical")];

/// A signal kept in localStorage.
pub fn stored_signal<T: Serialize + DeserializeOwned + Clone + Send + Sync + 'static>(key: &'static str, fallback: T) -> RwSignal<T> {
    let s = RwSignal::new(util::stored::<T>(key).unwrap_or(fallback));
    Effect::new(move |first: Option<()>| {
        let v = s.get();
        if first.is_some() {
            util::store(key, &v);
        }
    });
    s
}

#[derive(Clone)]
enum Image {
    Liked,
    Cover { src: Option<String>, mosaic: Vec<String>, round: bool },
}

#[derive(Clone)]
struct Entry {
    key: String,
    to: String,
    title: String,
    subtitle: Option<String>,
    downloading: Option<i64>,
    context: String,
    image: Image,
    pinned: bool,
    order: f64,
    playlist: Option<PlaylistRef>,
}

/// Spotify's "Your Library" panel: playlists, artists and albums, with filters, search and sorting.
#[component]
pub fn Sidebar() -> impl IntoView {
    let ui = use_ui();
    let player = use_player();
    let location = use_location();
    let filter = stored_signal::<Option<Filter>>("tuno-library-filter", None);
    let sort = stored_signal::<Sort>("tuno-library-sort", Sort::Recents);
    let q = RwSignal::new(String::new());
    let searching = RwSignal::new(false);
    let create_menu = MenuHandle::new();
    let sort_menu = MenuHandle::new();
    let playlist_menu = PlaylistMenu::new();

    let playlists = use_query::<Vec<PlaylistSummary>, _>("playlists", || Some(String::new()), || api::playlists());
    let artists = use_query::<Vec<Artist>, _>("artists", || Some(String::new()), || api::artists());
    let albums = use_query::<Vec<Album>, _>("albums", || Some(String::new()), || api::albums());

    let new_playlist = move || {
        spawn_local(async move {
            match api::create_playlist("New playlist", &[]).await {
                Ok(p) => {
                    crate::query::invalidate(&["playlists"]);
                    navigate(&format!("/playlist/{}", p.id));
                }
                Err(e) => ui.error(e),
            }
        });
    };

    let entries = Signal::derive(move || {
        let (filter, sort) = (filter.get(), sort.get());
        let mut list: Vec<Entry> = vec![];
        if filter.is_none() || filter == Some(Filter::Playlists) {
            list.push(Entry {
                key: "liked".into(),
                to: "/liked".into(),
                title: "Liked Songs".into(),
                subtitle: Some("Playlist".into()),
                downloading: None,
                context: "liked".into(),
                image: Image::Liked,
                pinned: true,
                order: f64::INFINITY,
                playlist: None,
            });
            for p in playlists.get().unwrap_or_default() {
                list.push(Entry {
                    key: format!("p{}", p.id),
                    to: format!("/playlist/{}", p.id),
                    title: p.name.clone(),
                    subtitle: if p.pending > 0 { None } else { Some(format!("Playlist • {}", plural(p.count, "song"))) },
                    downloading: (p.pending > 0).then_some(p.pending),
                    context: format!("playlist:{}", p.id),
                    image: Image::Cover { src: p.cover.clone(), mosaic: p.covers.clone(), round: false },
                    pinned: false,
                    order: if sort == Sort::Added { p.created_at } else { p.updated_at },
                    playlist: Some(PlaylistRef { id: p.id, name: p.name, count: p.count }),
                });
            }
        }
        // Every artist and album of every song would bury the playlists, so "All" only lists the ones you have a few songs of.
        let min = if filter.is_some() { 1 } else { 3 };
        if filter.is_none() || filter == Some(Filter::Artists) {
            for a in artists.get().unwrap_or_default() {
                if a.count < min {
                    continue;
                }
                list.push(Entry {
                    key: format!("ar{}", a.artist),
                    to: format!("/artist/{}", encode(&a.artist)),
                    title: a.artist.clone(),
                    subtitle: Some("Artist".into()),
                    downloading: None,
                    context: format!("artist:{}", a.artist),
                    image: Image::Cover { src: Some(a.cover.clone()), mosaic: vec![], round: true },
                    pinned: false,
                    order: a.count as f64,
                    playlist: None,
                });
            }
        }
        if filter.is_none() || filter == Some(Filter::Albums) {
            for a in albums.get().unwrap_or_default() {
                if a.count < min {
                    continue;
                }
                list.push(Entry {
                    key: format!("al{}", a.album),
                    to: format!("/album/{}", encode(&a.album)),
                    title: a.album.clone(),
                    subtitle: Some(format!("Album • {}", a.artist)),
                    downloading: None,
                    context: format!("album:{}", a.album),
                    image: Image::Cover { src: Some(a.cover.clone()), mosaic: vec![], round: false },
                    pinned: false,
                    order: a.count as f64,
                    playlist: None,
                });
            }
        }
        let s = q.get().trim().to_lowercase();
        let mut shown: Vec<Entry> = if s.is_empty() { list } else { list.into_iter().filter(|e| e.title.to_lowercase().contains(&s)).collect() };
        let kind = |e: &Entry| if e.pinned { 0 } else if e.playlist.is_some() { 1 } else { 2 };
        shown.sort_by(|a, b| {
            if sort == Sort::Alpha {
                if kind(a) == 0 || kind(b) == 0 {
                    kind(a).cmp(&kind(b))
                } else {
                    a.title.to_lowercase().cmp(&b.title.to_lowercase())
                }
            } else {
                kind(a).cmp(&kind(b)).then(b.order.partial_cmp(&a.order).unwrap_or(std::cmp::Ordering::Equal))
            }
        });
        shown
    });

    let empty = move || playlists.get().map(|p| p.is_empty()).unwrap_or(false);
    let collapsed = ui.library_collapsed;

    let row = move |e: Entry| {
        let context = e.context.clone();
        let to = e.to.clone();
        let is_context = Signal::derive(move || player.context.get().as_deref() == Some(context.as_str()));
        let to2 = to.clone();
        let playlist = e.playlist.clone();
        let image = e.image.clone();
        let title_attr = e.title.clone();
        view! {
            <A
                href=e.to.clone()
                attr:title=move || collapsed.get().then(|| title_attr.clone())
                on:contextmenu=move |ev| { if let Some(p) = playlist.clone() { playlist_menu.on_context_menu(p, &ev); } }
                attr:class=move || format!(
                    "flex items-center gap-3 rounded-md p-2 transition-colors hover:bg-text/[0.07] active:bg-black {} {}",
                    if is_active(&location.pathname.get(), &to2, false) { "bg-text/[0.1] hover:bg-text/[0.14]" } else { "" },
                    if collapsed.get() { "justify-center" } else { "" }
                )
            >
                {match image {
                    Image::Liked => view! { <LikedCover /> }.into_any(),
                    Image::Cover { src, mosaic, round } => view! { <Cover src=src mosaic=mosaic round=round class="h-12 w-12 shrink-0 shadow-none" /> }.into_any(),
                }}
                <Show when=move || !collapsed.get()>
                    {
                        let (title, subtitle, downloading, pinned) = (e.title.clone(), e.subtitle.clone(), e.downloading, e.pinned);
                        view! {
                            <div class="min-w-0 flex-1">
                                <div class=move || format!("truncate text-base leading-snug {}", if is_context.get() { "text-accent" } else { "text-text" })>{title}</div>
                                <div class="flex items-center gap-1.5 truncate text-sm text-muted">
                                    {pinned.then(|| view! { <Icon name="Pin" fill=true class="h-3.5 w-3.5 shrink-0 rotate-45 fill-accent text-accent" /> })}
                                    {downloading.map(|n| view! { <span class="flex items-center gap-1"><Icon name="Loader2" class="h-3 w-3 shrink-0 animate-spin text-accent" />{format!(" {n} downloading")}</span> })}
                                    {subtitle}
                                </div>
                            </div>
                            {move || (is_context.get() && player.playing.get()).then(|| view! { <Icon name="Volume2" class="h-4 w-4 shrink-0 text-accent" /> })}
                        }
                    }
                </Show>
            </A>
        }
    };

    view! {
        <aside class=move || format!("panel flex h-full flex-col {}", if collapsed.get() { "w-[72px]" } else { "w-sidebar" })>
            <div class=move || format!("flex items-center gap-2 px-4 pb-2 pt-3 {}", if collapsed.get() { "flex-col px-2" } else { "" })>
                <button
                    on:click=move |_| ui.toggle_library()
                    class=move || format!("group flex min-w-0 items-center gap-3 rounded-md py-1 font-bold text-text transition-colors {}", if collapsed.get() { "justify-center p-2 text-muted hover:text-text" } else { "flex-1" })
                    title=move || if collapsed.get() { "Expand Your Library" } else { "Collapse Your Library" }
                >
                    {move || if collapsed.get() { view! { <LibraryIcon class="h-6 w-6" /> }.into_any() } else { view! { <span class="truncate text-base">"Your Library"</span> }.into_any() }}
                </button>
                <button
                    on:click=move |e| create_menu.open(&e)
                    class=move || format!("flex shrink-0 items-center gap-1.5 rounded-full bg-elevated font-bold text-text transition-colors hover:bg-[#2a2a2a] {}", if collapsed.get() { "h-8 w-8 justify-center" } else { "h-8 px-4 text-sm" })
                    title="Create a playlist or download from a link"
                >
                    <Icon name="Plus" class="h-4 w-4" />
                    {move || (!collapsed.get()).then_some("Create")}
                </button>
            </div>

            <Show when=move || !collapsed.get() && !empty()>
                <div class="no-scrollbar flex shrink-0 items-center gap-2 overflow-x-auto px-4 py-2">
                    <Show when=move || filter.get().is_some()>
                        <button on:click=move |_| filter.set(None) class="flex h-8 w-8 shrink-0 items-center justify-center rounded-full bg-text/[0.07] hover:bg-text/[0.1]" aria-label="Clear filter">
                            <Icon name="X" class="h-4 w-4" />
                        </button>
                    </Show>
                    {[(Filter::Playlists, "playlists"), (Filter::Artists, "artists"), (Filter::Albums, "albums")].into_iter().map(|(f, label)| view! {
                        <Show when=move || filter.get().is_none() || filter.get() == Some(f)>
                            <button
                                on:click=move |_| filter.set(if filter.get_untracked() == Some(f) { None } else { Some(f) })
                                class=move || format!("shrink-0 capitalize {}", if filter.get() == Some(f) { "chip-active" } else { "chip" })
                            >{label}</button>
                        </Show>
                    }).collect_view()}
                </div>
                <div class="flex shrink-0 items-center justify-between gap-2 px-2 pb-1 pl-4">
                    {move || if searching.get() {
                        view! {
                            <div class="relative flex-1">
                                <SearchIcon class="pointer-events-none absolute left-2 top-1/2 h-4 w-4 -translate-y-1/2 text-muted" />
                                <input
                                    autofocus
                                    prop:value=move || q.get()
                                    on:input=move |e| q.set(event_target_value(&e))
                                    on:blur=move |_| { if q.get_untracked().is_empty() { searching.set(false); } }
                                    on:keydown=move |e| { if e.key() == "Escape" { q.set(String::new()); searching.set(false); } }
                                    placeholder="Search in Your Library"
                                    class="h-8 w-full rounded bg-text/10 pl-8 pr-2 text-sm text-text outline-none placeholder:text-muted"
                                />
                            </div>
                        }.into_any()
                    } else {
                        view! {
                            <button on:click=move |_| searching.set(true) class="-ml-2 rounded-full p-2 text-muted hover:bg-text/10 hover:text-text" title="Search in Your Library" aria-label="Search in Your Library">
                                <SearchIcon class="h-4 w-4" />
                            </button>
                        }.into_any()
                    }}
                    <button on:click=move |e| sort_menu.open(&e) class="flex shrink-0 items-center gap-1.5 px-2 py-1 text-sm text-muted transition-transform hover:scale-105 hover:text-text">
                        {move || SORTS.iter().find(|(s, _)| *s == sort.get()).map(|(_, l)| *l)}
                        <Icon name="ArrowUpDown" class="h-4 w-4" />
                    </button>
                </div>
            </Show>

            <div class=move || format!("min-h-0 flex-1 overflow-y-auto {} pb-2", if collapsed.get() { "px-1" } else { "px-2" })>
                {move || if empty() && !collapsed.get() {
                    view! {
                        <div class="space-y-5 px-2 pt-2">
                            <PromoCard title="Create your first playlist" body="It's easy, we'll help you" action="Create playlist" on_click=move || new_playlist() />
                            <PromoCard title="Let's find some music to keep" body="Paste a link from YouTube, SoundCloud or Spotify" action="Add from link" on_click=move || ui.open_import("", None) />
                            <div class="space-y-1">{entries.get().into_iter().filter(|e| e.pinned).map(row).collect_view()}</div>
                        </div>
                    }.into_any()
                } else {
                    view! {
                        {entries.get().into_iter().map(row).collect_view()}
                        {move || (!collapsed.get() && !q.get().is_empty() && entries.get().is_empty()).then(|| view! { <p class="px-3 py-6 text-center text-sm text-muted">{format!("Couldn't find “{}”", q.get())}</p> })}
                    }.into_any()
                }}
            </div>

            <Show when=move || create_menu.is_open()>
                <Menu handle=create_menu items=vec![
                    MenuItem::new("Playlist", Some("ListMusic"), move || new_playlist()),
                    MenuItem::new("Download from link", Some("Link2"), move || ui.open_import("", None)),
                ] />
            </Show>
            <Show when=move || sort_menu.is_open()>
                <Menu handle=sort_menu items=SORTS.iter().map(|(s, label)| {
                    let s = *s;
                    MenuItem::new(*label, Some(if sort.get_untracked() == s { "Check" } else { "" }), move || sort.set(s))
                }).collect() />
            </Show>
            {playlist_menu.view()}
        </aside>
    }
}

fn encode(s: &str) -> String {
    String::from(js_sys::encode_uri_component(s))
}

#[component]
fn PromoCard(title: &'static str, body: &'static str, action: &'static str, #[prop(into)] on_click: Callback<()>) -> impl IntoView {
    view! {
        <div class="rounded-lg bg-elevated px-5 py-4">
            <div class="font-bold">{title}</div>
            <div class="mt-2 text-sm">{body}</div>
            <button on:click=move |_| on_click.run(()) class="mt-5 rounded-full bg-text px-4 py-1.5 text-sm font-bold text-bg transition-transform hover:scale-105">{action}</button>
        </div>
    }
}

/// Drag the gap between Your Library and the page to resize the library.
#[component]
pub fn LibraryResizer() -> impl IntoView {
    let ui = use_ui();
    let theme = use_theme();
    view! {
        <Show when=move || !ui.library_collapsed.get() fallback=|| view! { <div class="w-2 shrink-0"></div> }>
            <div
                class="group relative w-2 shrink-0 cursor-col-resize"
                on:pointerdown=move |e| {
                    e.prevent_default();
                    let start_x = e.client_x() as f64;
                    let width = theme.theme.get_untracked().sidebar_width;
                    let w = std::rc::Rc::new(std::cell::Cell::new(width));
                    let w2 = w.clone();
                    let mv = window_event_listener(ev::pointermove, move |ev| {
                        let max = 480f64.min(util::window().inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(1200.0) * 0.4);
                        let nw = (width + ev.client_x() as f64 - start_x).clamp(220.0, max.max(220.0)).round();
                        w2.set(nw);
                        if let Some(root) = util::document().document_element() {
                            use wasm_bindgen::JsCast;
                            if let Ok(el) = root.dyn_into::<web_sys::HtmlElement>() {
                                let _ = el.style().set_property("--sidebar-w", &format!("{nw}px"));
                            }
                        }
                    });
                    let holder = std::rc::Rc::new(std::cell::RefCell::new(Some(mv)));
                    let h2 = holder.clone();
                    let up = std::rc::Rc::new(std::cell::RefCell::new(None::<leptos::leptos_dom::helpers::WindowListenerHandle>));
                    let up2 = up.clone();
                    *up.borrow_mut() = Some(window_event_listener(ev::pointerup, move |_| {
                        if let Some(h) = h2.borrow_mut().take() { h.remove(); }
                        if let Some(h) = up2.borrow_mut().take() { h.remove(); }
                        let nw = w.get();
                        theme.update(|t| t.sidebar_width = nw);
                    }));
                }
                aria-hidden="true"
            >
                <div class="absolute inset-y-2 left-1/2 w-px -translate-x-1/2 bg-text/30 opacity-0 transition-opacity group-hover:opacity-100"></div>
            </div>
        </Show>
    }
}
