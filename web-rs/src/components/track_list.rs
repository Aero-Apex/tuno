use crate::{
    actions::{navigate, use_actions},
    api::{api, PlaylistSummary, Track},
    components::{
        cover::Cover,
        equalizer::Equalizer,
        menu::{Menu, MenuHandle, MenuItem},
        player_bar::LikeButton,
    },
    icons::Icon,
    player::{from_track, use_player},
    query::use_query,
    store_ui::use_ui,
    util::{self, fmt_ago, fmt_time},
};
use leptos::{html, prelude::*};
use wasm_bindgen::{closure::Closure, JsCast};

fn enc(s: &str) -> String {
    String::from(js_sys::encode_uri_component(s))
}

/// True once the element has scrolled up under the page's sticky bar, so the column headings can turn solid.
fn use_pinned(node: NodeRef<html::Div>) -> RwSignal<bool> {
    let pinned = RwSignal::new(false);
    Effect::new(move |_| {
        let (Some(el), Some(root)) = (node.get(), util::document().get_element_by_id("main-view")) else { return };
        let cb = Closure::<dyn FnMut(js_sys::Array)>::new(move |entries: js_sys::Array| {
            if let Ok(e) = entries.get(0).dyn_into::<web_sys::IntersectionObserverEntry>() {
                let root_top = e.root_bounds().map(|r| r.top()).unwrap_or(0.0);
                let _ = pinned.try_set(!e.is_intersecting() && e.bounding_client_rect().top() < root_top);
            }
        });
        let init = web_sys::IntersectionObserverInit::new();
        init.set_root(Some(&root));
        init.set_root_margin("-64px 0px 0px 0px");
        if let Ok(o) = web_sys::IntersectionObserver::new_with_options(cb.as_ref().unchecked_ref(), &init) {
            o.observe(&el);
            struct W(web_sys::IntersectionObserver, Closure<dyn FnMut(js_sys::Array)>);
            unsafe impl Send for W {}
            unsafe impl Sync for W {}
            let w = W(o, cb);
            on_cleanup(move || {
                let w = w;
                w.0.disconnect();
                // drop queued notifications so the browser can't call the closure after it is gone
                let _ = w.0.take_records();
            });
        }
    });
    pinned
}

#[component]
pub fn TrackList(
    #[prop(into)] tracks: Signal<Vec<Track>>,
    /// The whole list when `tracks` is a filtered view of it, so playing a row keeps the rest of the list queued.
    #[prop(into, optional)]
    queue_source: Option<Signal<Vec<Track>>>,
    #[prop(into)] context: String,
    #[prop(optional)] playlist_id: Option<i64>,
    #[prop(default = true)] show_album: bool,
    #[prop(default = true)] show_added: bool,
    #[prop(optional)] reorderable: bool,
    #[prop(into, optional)] on_reorder: Option<Callback<Vec<i64>>>,
) -> impl IntoView {
    let drag_from = RwSignal::new(None::<usize>);
    let drag_over = RwSignal::new(None::<usize>);
    let sentinel = NodeRef::<html::Div>::new();
    let pinned = use_pinned(sentinel);

    let cols = format!(
        "grid-cols-[minmax(0,1fr)_2.5rem] md:grid-cols-[2rem_minmax(0,1fr)_2.5rem_3.5rem_2rem] {} {}",
        if show_album { "md:grid-cols-[2rem_minmax(0,4fr)_minmax(0,3fr)_2.5rem_3.5rem_2rem]" } else { "" },
        if show_album && show_added { "xl:grid-cols-[2rem_minmax(0,4fr)_minmax(0,3fr)_minmax(0,2fr)_2.5rem_3.5rem_2rem]" } else { "" }
    );
    let cols2 = cols.clone();

    view! {
        <div class="select-none" role="table">
            <div node_ref=sentinel class="h-px"></div>
            <div class=move || format!("sticky top-16 z-20 -mx-2 mb-2 px-2 transition-colors max-md:hidden md:-mx-4 md:px-4 {}", if pinned.get() { "border-b border-text/10 bg-[#1a1a1a]" } else { "" })>
                <div class=move || format!("grid {cols2} h-9 items-center gap-3 border-b px-3 text-sm text-muted {}", if pinned.get() { "border-transparent" } else { "border-text/10" })>
                    <span class="text-center">"#"</span>
                    <span>"Title"</span>
                    {show_album.then(|| view! { <span class="hidden md:block">"Album"</span> })}
                    {(show_album && show_added).then(|| view! { <span class="hidden xl:block">"Date added"</span> })}
                    <span></span>
                    <Icon name="Clock3" class="h-4 w-4 justify-self-end" />
                    <span></span>
                </div>
            </div>
            <div>
                {move || {
                    let list = tracks.get();
                    let source = queue_source.map(|s| s.get()).unwrap_or_else(|| list.clone());
                    let source = std::sync::Arc::new(source);
                    let list2 = list.clone();
                    list.into_iter().enumerate().map(|(i, t)| {
                        let (source, cols, context, list2) = (source.clone(), cols.clone(), context.clone(), list2.clone());
                        view! {
                            <div
                                draggable=if reorderable { "true" } else { "false" }
                                on:dragstart=move |_| drag_from.set(Some(i))
                                on:dragover=move |e| { if drag_from.get_untracked().is_some() { e.prevent_default(); drag_over.set(Some(i)); } }
                                on:dragend=move |_| { drag_from.set(None); drag_over.set(None); }
                                on:drop=move |_| {
                                    let Some(from) = drag_from.get_untracked() else { return };
                                    if from == i { return; }
                                    let mut ids: Vec<i64> = list2.iter().map(|x| x.id).collect();
                                    let moved = ids.remove(from);
                                    ids.insert(i, moved);
                                    if let Some(f) = on_reorder { f.run(ids); }
                                }
                                class=move || if drag_over.get() == Some(i) && drag_from.get().is_some() { "border-t-2 border-accent" } else { "border-t-2 border-transparent" }
                            >
                                <TrackRow track=t index=i tracks=source context=context playlist_id=playlist_id cols=cols show_album=show_album show_added=show_added />
                            </div>
                        }
                    }).collect_view()
                }}
            </div>
        </div>
    }
}

#[component]
fn TrackRow(
    track: Track,
    index: usize,
    tracks: std::sync::Arc<Vec<Track>>,
    context: String,
    playlist_id: Option<i64>,
    cols: String,
    show_album: bool,
    show_added: bool,
) -> impl IntoView {
    let p = use_player();
    let actions = use_actions();
    let menu = MenuHandle::new();
    let id = track.id;
    let is_current = Signal::derive(move || p.queue.with(|q| q.get(p.index.get()).and_then(|i| i.track.as_ref().map(|t| t.id)) == Some(id)));

    let play = {
        let tracks = tracks.clone();
        let context = context.clone();
        move || {
            if is_current.get_untracked() {
                return p.toggle();
            }
            // `tracks` is the whole list here, so start at this song's place in it.
            let start = tracks.iter().position(|x| x.id == id).unwrap_or(0);
            p.play_tracks(&tracks, start, Some(context.clone()));
        }
    };
    let play2 = play.clone();
    let play3 = play.clone();
    let t = track.clone();
    let t2 = track.clone();
    let t3 = track.clone();
    let liked = track.liked;

    view! {
        <div
            role="row"
            on:dblclick=move |_| play()
            on:contextmenu=move |e| menu.open(&e)
            style="content-visibility:auto;contain-intrinsic-size:auto var(--row-h)"
            class=move || format!("group grid {cols} h-row items-center gap-3 rounded px-2 text-sm transition-colors hover:bg-text/10 md:px-3 {}", if menu.is_open() { "bg-text/10" } else { "" })
        >
            <button on:click=move |_| play2() class="hidden items-center justify-center text-base text-muted md:flex" aria-label=format!("Play {}", t.title)>
                <span class=move || format!("tabular-nums group-hover:hidden {}", if is_current.get() { "text-accent" } else { "" })>
                    {move || if is_current.get() && p.playing.get() { view! { <Equalizer /> }.into_any() } else { (index + 1).to_string().into_any() }}
                </span>
                <Icon name="Play" fill=true class="hidden h-4 w-4 text-text group-hover:block" />
            </button>
            <div class="flex min-w-0 items-center gap-3" on:click=move |_| { if util::media_matches("(max-width: 767px)") { play3(); } }>
                <Cover src=t2.cover.clone() class="h-12 w-12 shrink-0 shadow-none md:h-10 md:w-10" />
                <div class="min-w-0">
                    <div class=move || format!("truncate text-base {}", if is_current.get() { "text-accent" } else { "text-text" })>{t2.title.clone()}</div>
                    <ArtistLink artist=t2.artist.clone() />
                </div>
            </div>
            {show_album.then(|| view! {
                <div class="hidden truncate text-muted md:block">
                    {match t2.album.clone() { Some(a) => view! { <AlbumLink album=a /> }.into_any(), None => view! { <span class="opacity-60">"—"</span> }.into_any() }}
                </div>
            })}
            {(show_album && show_added).then(|| view! { <div class="hidden truncate text-muted xl:block">{fmt_ago(t2.added_at)}</div> })}
            <span class="justify-self-center max-md:hidden">
                <LikeButton liked=liked reveal=true on_click=move || actions.toggle_like(&t3) />
            </span>
            <span class="justify-self-end tabular-nums text-muted max-md:hidden">{fmt_time(t2.duration)}</span>
            <button on:click=move |e| menu.open(&e) class="icon-btn opacity-0 group-hover:opacity-100 max-md:opacity-100" aria-label="More options">
                <Icon name="MoreHorizontal" class="h-5 w-5 max-md:hidden" />
                <Icon name="EllipsisVertical" class="h-5 w-5 md:hidden" />
            </button>
            <Show when=move || menu.is_open()>
                <TrackMenu track=track.clone() playlist_id=playlist_id handle=menu />
            </Show>
        </div>
    }
}

#[component]
fn ArtistLink(artist: String) -> impl IntoView {
    let a = artist.clone();
    view! {
        <button on:click=move |e| { e.stop_propagation(); navigate(&format!("/artist/{}", enc(&a))); } class="block max-w-full truncate text-left text-muted hover:text-text hover:underline">{artist}</button>
    }
}

#[component]
fn AlbumLink(album: String) -> impl IntoView {
    let a = album.clone();
    view! { <button on:click=move |_| navigate(&format!("/album/{}", enc(&a))) class="max-w-full truncate hover:text-text hover:underline">{album}</button> }
}

#[component]
pub fn TrackMenu(track: Track, playlist_id: Option<i64>, handle: MenuHandle) -> impl IntoView {
    let actions = use_actions();
    let ui = use_ui();
    let p = use_player();
    let playlists = use_query::<Vec<PlaylistSummary>, _>("playlists", || Some(String::new()), || api::playlists());
    let t = track;
    let lists = playlists.data.get_untracked().unwrap_or_default();

    let t1 = t.clone();
    let t2 = t.clone();
    let t3 = t.clone();
    let t4 = t.clone();
    let t5 = t.clone();
    let t6 = t.clone();
    let t7 = t.clone();
    let t8 = t.clone();
    let t9 = t.clone();
    let t10 = t.clone();

    let mut sub = vec![MenuItem::new("New playlist", Some("Plus"), move || actions.new_playlist_with(vec![(t4.id, t4.title.clone())]))];
    if !lists.is_empty() {
        sub.push(MenuItem::divider());
    }
    for pl in lists.into_iter().filter(|pl| Some(pl.id) != playlist_id) {
        let (id, name, tid) = (pl.id, pl.name.clone(), t.id);
        sub.push(MenuItem::new(pl.name, None, move || actions.add_to_playlist(id, vec![tid], Some(name.clone()))));
    }

    let mut items = vec![
        MenuItem::new("Play next", Some("ListStart"), move || p.play_next(vec![from_track(t1.clone())])),
        MenuItem::new("Add to queue", Some("ListEnd"), move || p.add_to_queue(vec![from_track(t2.clone())])),
        MenuItem::sub("Add to playlist", Some("ListPlus"), sub),
    ];
    if let Some(pid) = playlist_id {
        let tid = t.id;
        items.push(MenuItem::new("Remove from this playlist", Some("MinusCircle"), move || actions.remove_from_playlist(pid, tid)));
    }
    items.push(MenuItem::new(if t.liked { "Remove from Liked Songs" } else { "Save to Liked Songs" }, Some("Heart"), move || actions.toggle_like(&t3)));
    items.push(MenuItem::divider());
    items.push(MenuItem::new("Go to artist", Some("UserRound"), move || navigate(&format!("/artist/{}", enc(&t5.artist)))));
    if let Some(al) = t.album.clone() {
        items.push(MenuItem::new("Go to album", Some("Disc3"), move || navigate(&format!("/album/{}", enc(&al)))));
    }
    items.push(MenuItem::new("Open original", Some("ExternalLink"), move || {
        let _ = util::window().open_with_url_and_target_and_features(&t6.source_url, "_blank", "noopener");
    }));
    items.push(MenuItem::new("Edit details", Some("Pencil"), move || ui.editing.set(Some(t7.clone()))));
    items.push(MenuItem::divider());
    items.push(MenuItem::new("Delete from library", Some("Trash2"), move || actions.delete_track(t8.id, &t8.title)).danger());
    let _ = (t9, t10);
    view! { <Menu handle=handle items=items /> }
}
