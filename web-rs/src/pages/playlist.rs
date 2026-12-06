use crate::{
    actions::navigate,
    api::{api, Playlist},
    auth::use_auth,
    color::use_cover_color,
    components::{
        account::Avatar,
        cover::Cover,
        dialogs::{read_image, Modal},
        menu::{Menu, MenuHandle, MenuItem},
        page::{ActionBar, Empty, GradientHeader, PageBar},
        track_list::TrackList,
    },
    icons::Icon,
    pages::library::{FilterInput, PlayAllBar},
    player::use_player,
    query::{invalidate, invalidate_all, patch, use_query},
    store_ui::use_ui,
    util::{fmt_long, plural, window},
};
use leptos::{prelude::*, task::spawn_local};
use leptos_router::{components::A, hooks::use_params_map};
use serde_json::json;

/// Reads the id from the address and (re)builds the page when it changes, so nothing is left over from the previous playlist.
#[component]
pub fn PlaylistPage() -> impl IntoView {
    let params = use_params_map();
    let id = Memo::new(move |_| params.get().get("id").and_then(|s| s.parse::<i64>().ok()).unwrap_or(0));
    move || view! { <PlaylistView id=id.get() /> }
}

fn host_of(source_url: &str) -> String {
    let url = source_url.replacen("spotify:", "https://open.spotify.com/", 1);
    web_sys::Url::new(&url).map(|u| u.hostname().replace("www.", "")).unwrap_or_default()
}

#[component]
fn PlaylistView(id: i64) -> impl IntoView {
    let ui = use_ui();
    let p = use_player();
    let auth = use_auth();
    let data = use_query::<Playlist, _>("playlist", move || Some(id.to_string()), move || api::playlist(id));
    let q = RwSignal::new(String::new());
    let editing = RwSignal::new(false);
    let syncing = RwSignal::new(false);
    let menu = MenuHandle::new();
    let ctx = format!("playlist:{id}");

    let tracks = Signal::derive(move || data.data.with(|d| d.as_ref().map(|p| p.tracks.clone()).unwrap_or_default()));
    let filtered = Signal::derive(move || {
        let s = q.get().to_lowercase();
        let all = tracks.get();
        if s.is_empty() {
            return all;
        }
        all.into_iter().filter(|t| format!("{} {} {}", t.title, t.artist, t.album.clone().unwrap_or_default()).to_lowercase().contains(&s)).collect()
    });
    let name = Signal::derive(move || data.data.with(|d| d.as_ref().map(|p| p.summary.name.clone()).unwrap_or_default()));
    let cover = Signal::derive(move || data.data.with(|d| d.as_ref().and_then(|p| p.summary.cover.clone())));
    let covers = Signal::derive(move || data.data.with(|d| d.as_ref().map(|p| p.summary.covers.clone()).unwrap_or_default()));
    let source_url = Signal::derive(move || data.data.with(|d| d.as_ref().and_then(|p| p.summary.source_url.clone())).filter(|s| !s.is_empty()));
    let pending = Signal::derive(move || data.data.with(|d| d.as_ref().map(|p| p.summary.pending).unwrap_or(0)));
    let loaded = Signal::derive(move || data.data.with(|d| d.is_some()));
    let tint = use_cover_color(Signal::derive(move || cover.get().or_else(|| covers.get().first().cloned())));
    let filtering = Memo::new(move |_| !q.get().is_empty());
    let is_this = {
        let ctx = ctx.clone();
        Signal::derive(move || p.context.get().as_deref() == Some(ctx.as_str()))
    };

    let sync = move || {
        if syncing.get_untracked() {
            return;
        }
        syncing.set(true);
        spawn_local(async move {
            match api::sync_playlist(id).await {
                Ok(r) => {
                    if r.queued > 0 {
                        ui.success(format!("Found {} — downloading", plural(r.queued, "new song")));
                    } else {
                        ui.success("Already up to date");
                    }
                    invalidate(&["jobs"]);
                }
                Err(e) => ui.error(e),
            }
            syncing.set(false);
        });
    };
    let remove = move || {
        let n = name.get_untracked();
        ui.ask(
            format!("Delete “{n}”?"),
            "The playlist is removed. Songs stay in your library unless you choose to delete them too.",
            "Delete playlist",
            true,
            move || {
                spawn_local(async move {
                    match api::delete_playlist(id, false).await {
                        Ok(_) => {
                            invalidate(&["playlists"]);
                            navigate("/library?tab=playlists");
                        }
                        Err(e) => ui.error(e),
                    }
                });
            },
        );
    };
    let remove_all = move || {
        let n = name.get_untracked();
        ui.ask(
            format!("Delete “{n}” and its songs?"),
            "Songs that are not in any other playlist will be deleted from the server. This cannot be undone.",
            "Delete everything",
            true,
            move || {
                spawn_local(async move {
                    match api::delete_playlist(id, true).await {
                        Ok(_) => {
                            invalidate_all();
                            navigate("/library?tab=playlists");
                        }
                        Err(e) => ui.error(e),
                    }
                });
            },
        );
    };
    let on_reorder = Callback::new(move |ids: Vec<i64>| {
        patch::<Playlist>("playlist", &id.to_string(), |pl| {
            let old = std::mem::take(&mut pl.tracks);
            pl.tracks = ids.iter().filter_map(|tid| old.iter().find(|t| t.id == *tid).cloned()).collect();
        });
        spawn_local(async move {
            let _ = api::reorder_playlist(id, &ids).await;
        });
    });
    let ctx2 = ctx.clone();
    let on_play = move || {
        if is_this.get_untracked() {
            p.toggle()
        } else {
            let t = tracks.get_untracked();
            if !t.is_empty() {
                p.play_tracks(&t, 0, Some(ctx2.clone()));
            }
        }
    };

    view! {
        <Show when=move || data.error.get().is_some() && !loaded.get()>
            <Empty icon=|| view! { <Icon name="ListMusic" class="h-12 w-12" /> } title="Playlist not found" />
        </Show>
        <Show when=move || loaded.get() fallback=|| view! { <div class="h-96"></div> }>
            <div class="animate-fade-in pb-10">
                <PageBar title=name playing=Signal::derive(move || is_this.get() && p.playing.get()) on_play=on_play.clone() />
                <GradientHeader
                    cover=cover mosaic=covers
                    kicker=source_url.get_untracked().map(|s| format!("Playlist · from {}", host_of(&s))).unwrap_or_else(|| "Playlist".to_string())
                    title=name
                    description=move || data.data.with(|d| d.as_ref().and_then(|p| p.summary.description.clone())).filter(|s| !s.is_empty()).map(|d| view! { <p>{d}</p> })
                    meta=move || view! {
                        {move || auth.user.get().map(|u| view! { <Avatar name=u.name.clone() class="mr-1 h-6 w-6 text-xs" /> })}
                        <span class="font-bold">{move || auth.user.get().map(|u| u.name).unwrap_or_else(|| "Tuno".into())}</span>
                        <span class="text-text/70">{move || data.data.with(|d| d.as_ref().map(|p| format!("• {}{}", plural(p.summary.count, "song"), if p.summary.duration > 0.0 { format!(", {}", fmt_long(p.summary.duration)) } else { String::new() })).unwrap_or_default())}</span>
                    }
                />
                <ActionBar tint=tint>
                    <PlayAllBar
                        tracks=tracks context=format!("playlist:{id}")
                        extra=move || view! {
                            {move || source_url.get().is_some().then(|| view! {
                                <button on:click=move |_| sync() disabled=move || syncing.get() class="icon-btn" title="Sync: download songs added to the original since import">
                                    <span class=move || if syncing.get() { "inline-flex animate-spin" } else { "inline-flex" }><Icon name="RefreshCw" class="h-6 w-6" /></span>
                                </button>
                            })}
                            <button on:click=move |e| menu.open(&e) class="icon-btn" aria-label="More options"><Icon name="MoreHorizontal" class="h-7 w-7" /></button>
                        }
                    />
                    <div class="ml-auto max-md:hidden"><FilterInput value=q placeholder="Search in playlist" /></div>
                </ActionBar>

                {move || (pending.get() > 0).then(|| view! {
                    <A href="/downloads" attr:class="relative mx-4 mb-4 flex items-center gap-3 rounded-md bg-text/5 px-4 py-3 text-sm hover:bg-text/10 md:mx-6">
                        <Icon name="Loader2" class="h-4 w-4 animate-spin text-accent" />
                        {format!("{} still downloading — they'll appear here as they finish.", plural(pending.get(), "song"))}
                    </A>
                })}

                <div class="relative px-2 md:px-4">
                    {move || {
                        let ctx = format!("playlist:{id}");
                        if tracks.get().is_empty() && pending.get() == 0 {
                            view! {
                                <Empty
                                    icon=|| view! { <Icon name="ListMusic" class="h-12 w-12" /> }
                                    title="Let's find something for your playlist"
                                    body=|| "Add songs from your library with the ⋯ menu, or paste a link to download straight into this playlist."
                                    action=move || view! { <button on:click=move |_| ui.open_import("", Some(id)) class="btn-accent"><Icon name="Link2" class="h-4 w-4" />" Add from link"</button> }
                                />
                            }.into_any()
                        } else if filtering.get() {
                            view! { <TrackList tracks=filtered queue_source=tracks context=ctx playlist_id=id /> }.into_any()
                        } else {
                            view! {
                                <TrackList tracks=filtered queue_source=tracks context=ctx playlist_id=id reorderable=true on_reorder=on_reorder />
                            }.into_any()
                        }
                    }}
                </div>

                <Show when=move || menu.is_open()>
                    {
                        let mut items = vec![
                            MenuItem::new("Add from link", Some("Link2"), move || ui.open_import("", Some(id))),
                            MenuItem::new("Edit details", Some("Pencil"), move || editing.set(true)),
                        ];
                        if let Some(url) = source_url.get_untracked() {
                            items.push(MenuItem::new("Sync with original", Some("RefreshCw"), move || sync()));
                            items.push(MenuItem::new("Open original", Some("ExternalLink"), move || {
                                let _ = window().open_with_url_and_target_and_features(&url, "_blank", "noopener");
                            }));
                        }
                        items.push(MenuItem::divider());
                        items.push(MenuItem::new("Delete playlist", Some("Trash2"), move || remove()).danger());
                        items.push(MenuItem::new("Delete playlist and its songs", Some("Trash2"), move || remove_all()).danger());
                        view! { <Menu handle=menu items=items /> }
                    }
                </Show>
                <Show when=move || editing.get()>
                    {move || {
                        let d = data.data.get_untracked();
                        d.map(|pl| view! { <EditPlaylist id=id name=pl.summary.name.clone() description=pl.summary.description.clone().unwrap_or_default() cover=pl.summary.cover.clone() covers=pl.summary.covers.clone() on_close=move || editing.set(false) /> })
                    }}
                </Show>
            </div>
        </Show>
    }
}

#[component]
fn EditPlaylist(id: i64, name: String, description: String, cover: Option<String>, covers: Vec<String>, #[prop(into)] on_close: Callback<()>) -> impl IntoView {
    let ui = use_ui();
    let name = RwSignal::new(name);
    let description = RwSignal::new(description);
    // None = leave the photo alone, Some(None) = remove it, Some(Some(data)) = a new one.
    let new_cover = RwSignal::new(None::<Option<String>>);
    let original = RwSignal::new(cover);
    let covers = RwSignal::new(covers);
    let busy = RwSignal::new(false);
    let shown = Signal::derive(move || match new_cover.get() {
        Some(c) => c,
        None => original.get(),
    });

    let save = move || {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        spawn_local(async move {
            let mut patch = json!({ "name": name.get_untracked(), "description": description.get_untracked() });
            if let Some(c) = new_cover.get_untracked() {
                patch["cover"] = c.map(serde_json::Value::String).unwrap_or(serde_json::Value::Null);
            }
            match api::update_playlist(id, patch).await {
                Ok(_) => {
                    invalidate(&["playlist", "playlists"]);
                    on_close.run(());
                }
                Err(e) => ui.error(e),
            }
            busy.set(false);
        });
    };

    view! {
        <Modal on_close=on_close title="Edit details">
            <form on:submit=move |e| { e.prevent_default(); save(); } class="flex flex-col gap-4 sm:flex-row">
                <div class="flex flex-col items-center gap-2">
                    <label class="group relative h-44 w-44 shrink-0 cursor-pointer">
                        <Cover src=shown mosaic=covers class="h-44 w-44" />
                        <span class="cover absolute inset-0 flex flex-col items-center justify-center gap-2 bg-black/60 text-sm font-semibold opacity-0 transition-opacity group-hover:opacity-100">
                            <Icon name="ImagePlus" class="h-8 w-8" />" Choose photo"
                        </span>
                        <input type="file" accept="image/*" class="hidden" on:change=move |e| {
                            let input: web_sys::HtmlInputElement = event_target(&e);
                            read_image(input.files().and_then(|f| f.get(0)), 800, move |d| new_cover.set(Some(Some(d))));
                        } />
                    </label>
                    {move || shown.get().is_some().then(|| view! { <button type="button" on:click=move |_| new_cover.set(Some(None)) class="text-xs text-muted hover:text-text">"Remove photo"</button> })}
                </div>
                <div class="flex flex-1 flex-col gap-3">
                    <input prop:value=move || name.get() on:input=move |e| name.set(event_target_value(&e)) placeholder="Name" class="input" required=true />
                    <textarea prop:value=move || description.get() on:input=move |e| description.set(event_target_value(&e)) placeholder="Add an optional description" rows=5 class="input resize-none"></textarea>
                    <div class="flex justify-end"><button class="btn-accent" disabled=move || busy.get()>"Save"</button></div>
                </div>
            </form>
        </Modal>
    }
}
