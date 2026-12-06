use crate::{
    actions::use_actions,
    api::{api, SizedTrack, StorageInfo},
    components::{cover::Cover, dialogs::Modal, settings_ui::Stat},
    icons::Icon,
    pages::accounts::QuotaBar,
    player::use_player,
    query::{invalidate_all, use_query},
    store_ui::use_ui,
    util::{fmt_ago, fmt_bytes, plural, source_color, source_label},
};
use leptos::{prelude::*, task::spawn_local};
use std::collections::HashSet;

const SORTS: [(&str, &str); 5] = [("size", "Largest first"), ("added", "Newest first"), ("oldest", "Oldest first"), ("title", "Title"), ("artist", "Artist")];

/// Settings → Storage: see what takes space and delete songs one by one, in bulk, or all at once.
#[component]
pub fn Storage() -> impl IntoView {
    let actions = use_actions();
    let data = use_query::<StorageInfo, _>("storage", || Some(String::new()), || api::storage());
    let q = RwSignal::new(String::new());
    let sort = RwSignal::new("size".to_string());
    let selected = RwSignal::new(HashSet::<i64>::new());
    let clear_open = RwSignal::new(false);

    let tracks = Signal::derive(move || {
        let s = q.get().to_lowercase();
        let mut list: Vec<SizedTrack> = data.data.with(|d| d.as_ref().map(|d| d.tracks.clone()).unwrap_or_default());
        list.retain(|t| s.is_empty() || format!("{} {} {}", t.track.title, t.track.artist, t.track.album.clone().unwrap_or_default()).to_lowercase().contains(&s));
        match sort.get().as_str() {
            "size" => list.sort_by(|a, b| b.size.partial_cmp(&a.size).unwrap_or(std::cmp::Ordering::Equal)),
            "added" => list.sort_by(|a, b| b.track.added_at.partial_cmp(&a.track.added_at).unwrap_or(std::cmp::Ordering::Equal)),
            "oldest" => list.sort_by(|a, b| a.track.added_at.partial_cmp(&b.track.added_at).unwrap_or(std::cmp::Ordering::Equal)),
            "title" => list.sort_by(|a, b| a.track.title.to_lowercase().cmp(&b.track.title.to_lowercase())),
            _ => list.sort_by(|a, b| a.track.artist.to_lowercase().cmp(&b.track.artist.to_lowercase()).then(a.track.title.to_lowercase().cmp(&b.track.title.to_lowercase()))),
        }
        list
    });
    let selected_size = Signal::derive(move || selected.with(|sel| tracks.with(|t| t.iter().filter(|t| sel.contains(&t.track.id)).map(|t| t.size).sum::<f64>())));
    let all_selected = Signal::derive(move || tracks.with(|t| !t.is_empty() && selected.with(|s| t.iter().all(|t| s.contains(&t.track.id)))));
    let toggle_all = move |_| {
        if all_selected.get_untracked() {
            selected.set(HashSet::new());
        } else {
            selected.set(tracks.get_untracked().iter().map(|t| t.track.id).collect());
        }
    };
    let used = Signal::derive(move || data.data.with(|d| d.as_ref().map(|d| d.total_size).unwrap_or(0.0)));
    let quota = Signal::derive(move || data.data.with(|d| d.as_ref().map(|d| d.quota).unwrap_or(0.0)));
    let info = move |f: fn(&StorageInfo) -> String| Signal::derive(move || data.data.with(|d| d.as_ref().map(f).unwrap_or_else(|| "…".into())));

    view! {
        <div class="mb-6 grid gap-3 sm:grid-cols-3">
            <Stat label="Songs" value=info(|d| crate::util::group(d.tracks.len() as i64)) />
            <Stat label="Your music takes up" value=info(|d| fmt_bytes(d.total_size)) />
            <Stat label="Space left" value=info(|d| fmt_bytes((d.quota - d.total_size).max(0.0))) />
        </div>
        {move || data.data.with(|d| d.is_some()).then(|| view! { <QuotaBar used=used quota=quota class="mb-4 rounded-md bg-text/5 p-4" /> })}
        {move || match data.data.with(|d| d.as_ref().and_then(|d| d.disk.clone())) {
            Some(disk) => view! {
                <div class="mb-10 rounded-md bg-text/5 p-4">
                    <div class="mb-2 flex items-center gap-2 text-sm text-muted"><Icon name="HardDrive" class="h-4 w-4" />{format!("Whole server disk (admin): {} used of {}, {} free", fmt_bytes(disk.total - disk.free), fmt_bytes(disk.total), fmt_bytes(disk.free))}</div>
                    <div class="flex h-2 overflow-hidden rounded-full bg-text/10"><div class="h-full bg-text/30" style=format!("width: {}%", (disk.total - disk.free) / disk.total.max(1.0) * 100.0)></div></div>
                </div>
            }.into_any(),
            None => view! { <div class="mb-10"></div> }.into_any(),
        }}

        <section class="mb-12">
            <h2 class="text-xl font-bold">"Downloaded songs"</h2>
            <p class="mt-1 text-sm text-muted">"Select songs to delete them from the server. They're also removed from every playlist."</p>

            <div class="sticky top-[68px] z-10 -mx-2 mt-4 flex flex-wrap items-center gap-2 bg-bg/95 px-2 py-2 backdrop-blur">
                <label class="flex cursor-pointer items-center gap-2 rounded-full bg-text/10 px-3 py-2 text-sm font-medium hover:bg-text/15">
                    <input type="checkbox" prop:checked=move || all_selected.get() on:change=toggle_all class="h-4 w-4 accent-[rgb(var(--c-accent))]" />
                    {move || if q.get().is_empty() { "Select all" } else { "Select shown" }}
                </label>
                <div class="relative">
                    <Icon name="Search" class="pointer-events-none absolute left-2.5 top-1/2 h-4 w-4 -translate-y-1/2 text-muted" />
                    <input prop:value=move || q.get() on:input=move |e| q.set(event_target_value(&e)) placeholder="Filter songs" class="input w-44 pl-8 sm:w-60" />
                </div>
                <select on:change=move |e| sort.set(event_target_value(&e)) class="input w-auto" aria-label="Sort">
                    {SORTS.into_iter().map(|(id, label)| view! { <option value=id selected=move || sort.get() == id>{label}</option> }).collect_view()}
                </select>
                <div class="ml-auto flex items-center gap-2">
                    {move || selected.with(|s| !s.is_empty()).then(|| view! { <button on:click=move |_| selected.set(HashSet::new()) class="btn-subtle">"Clear"</button> })}
                    <button
                        disabled=move || selected.with(|s| s.is_empty())
                        on:click=move |_| actions.delete_tracks(selected.get_untracked().into_iter().collect(), move || selected.set(HashSet::new()))
                        class="btn bg-red-500 text-white hover:bg-red-600"
                    >
                        <Icon name="Trash2" class="h-4 w-4" />
                        {move || { let n = selected.with(|s| s.len()); if n > 0 { format!("Delete {} · {}", plural(n as i64, "song"), fmt_bytes(selected_size.get())) } else { "Delete selected".to_string() } }}
                    </button>
                </div>
            </div>

            {move || if data.loading.get() && data.data.with(|d| d.is_none()) {
                view! { <div class="flex justify-center py-10"><Icon name="Loader2" class="h-6 w-6 animate-spin text-muted" /></div> }.into_any()
            } else if tracks.with(|t| t.is_empty()) {
                view! { <p class="py-10 text-center text-sm text-muted">{if q.get().is_empty() { "No downloaded songs yet." } else { "No songs match." }}</p> }.into_any()
            } else {
                view! {
                    <div class="mt-2">
                        <For each=move || tracks.get() key=|t| t.track.id children=move |t| {
                            let id = t.track.id;
                            let is_sel = Signal::derive(move || selected.with(|s| s.contains(&id)));
                            let del = t.track.clone();
                            view! {
                                <label
                                    style="content-visibility: auto; contain-intrinsic-size: auto 60px"
                                    class=move || format!("group flex cursor-pointer items-center gap-3 rounded px-2 py-2 transition-colors hover:bg-text/10 {}", if is_sel.get() { "bg-text/10" } else { "" })
                                >
                                    <input type="checkbox" prop:checked=move || is_sel.get()
                                        on:change=move |_| selected.update(|s| { if !s.remove(&id) { s.insert(id); } })
                                        class="h-4 w-4 shrink-0 accent-[rgb(var(--c-accent))]" />
                                    <Cover src=t.track.cover.clone() class="h-10 w-10 shrink-0 shadow-none" />
                                    <div class="min-w-0 flex-1">
                                        <div class="truncate text-sm font-medium">{t.track.title.clone()}</div>
                                        <div class="truncate text-sm text-muted">{t.track.artist.clone()}</div>
                                    </div>
                                    <span class="hidden shrink-0 rounded px-1.5 py-0.5 text-[10px] font-bold uppercase text-white sm:inline" style=format!("background: {}", source_color(&t.track.source))>{source_label(&t.track.source).to_string()}</span>
                                    <span class="hidden w-24 shrink-0 text-right text-sm text-muted md:block">{fmt_ago(t.track.added_at)}</span>
                                    <span class="w-16 shrink-0 text-right text-sm tabular-nums text-muted">{fmt_bytes(t.size)}</span>
                                    <button
                                        on:click=move |e| { e.prevent_default(); actions.delete_track(del.id, &del.title); }
                                        class="icon-btn shrink-0 opacity-0 hover:text-red-400 group-hover:opacity-100 max-md:opacity-100" title="Delete this song" aria-label=format!("Delete {}", t.track.title)
                                    ><Icon name="Trash2" class="h-4 w-4" /></button>
                                </label>
                            }
                        } />
                    </div>
                }.into_any()
            }}
        </section>

        <section class="rounded-lg border border-red-500/40 p-5">
            <h2 class="flex items-center gap-2 text-xl font-bold text-red-400"><Icon name="AlertTriangle" class="h-5 w-5" />" Danger zone"</h2>
            <div class="mt-3 flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
                <div>
                    <div class="font-medium">"Delete all songs"</div>
                    <div class="text-sm text-muted">"Removes every downloaded song from the server and stops downloads in progress."</div>
                </div>
                <button disabled=move || data.data.with(|d| d.as_ref().map(|d| d.tracks.is_empty()).unwrap_or(true)) on:click=move |_| clear_open.set(true) class="btn shrink-0 bg-red-500 text-white hover:bg-red-600">
                    <Icon name="Trash2" class="h-4 w-4" />" Delete all songs"
                </button>
            </div>
        </section>

        {move || clear_open.get().then(|| view! {
            <ClearAllDialog
                on_close=move || clear_open.set(false)
                count=data.data.with(|d| d.as_ref().map(|d| d.tracks.len()).unwrap_or(0)) as i64
                size=used.get_untracked()
                playlists=data.data.with(|d| d.as_ref().map(|d| d.playlists).unwrap_or(0))
            />
        })}
    }
}

#[component]
fn ClearAllDialog(#[prop(into)] on_close: Callback<()>, count: i64, size: f64, playlists: i64) -> impl IntoView {
    let ui = use_ui();
    let player = use_player();
    let typed = RwSignal::new(String::new());
    let delete_playlists = RwSignal::new(false);
    let clear_history = RwSignal::new(true);
    let busy = RwSignal::new(false);

    let run = move || {
        busy.set(true);
        spawn_local(async move {
            let ids: Vec<i64> = player.queue.get_untracked().iter().filter_map(|q| q.track.as_ref().map(|t| t.id)).collect();
            match api::clear_library(delete_playlists.get_untracked(), clear_history.get_untracked()).await {
                Ok(r) => {
                    player.drop_tracks(&ids);
                    invalidate_all();
                    ui.success(format!("Deleted {} · freed {}", plural(r.deleted, "song"), fmt_bytes(r.freed)));
                    on_close.run(());
                }
                Err(e) => ui.error(e),
            }
            busy.set(false);
        });
    };

    view! {
        <Modal on_close=on_close title="Delete all songs?">
            <p class="text-sm text-muted">"This permanently deletes "<b class="text-text">{plural(count, "song")}</b>{format!(" ({}) from the server and cancels any downloads in progress. It cannot be undone.", fmt_bytes(size))}</p>
            <div class="mt-4 space-y-2">
                <label class="flex cursor-pointer items-center gap-3 text-sm">
                    <input type="checkbox" prop:checked=move || delete_playlists.get() on:change=move |e| delete_playlists.set(event_target_checked(&e)) class="h-4 w-4 accent-red-500" />
                    {format!("Also delete all {}", plural(playlists, "playlist"))}
                </label>
                <label class="flex cursor-pointer items-center gap-3 text-sm">
                    <input type="checkbox" prop:checked=move || clear_history.get() on:change=move |e| clear_history.set(event_target_checked(&e)) class="h-4 w-4 accent-red-500" />
                    "Clear the download history"
                </label>
            </div>
            <label class="mt-5 block text-sm">
                "Type "<b class="font-mono text-red-400">"DELETE"</b>" to confirm"
                <input prop:value=move || typed.get() on:input=move |e| typed.set(event_target_value(&e)) autocomplete="off" class="input mt-1.5 font-mono" />
            </label>
            <div class="mt-6 flex justify-end gap-2">
                <button on:click=move |_| on_close.run(()) class="btn-subtle">"Cancel"</button>
                <button disabled=move || typed.get() != "DELETE" || busy.get() on:click=move |_| run() class="btn bg-red-500 text-white hover:bg-red-600">
                    {move || busy.get().then(|| view! { <Icon name="Loader2" class="h-4 w-4 animate-spin" /> })}
                    "Delete everything"
                </button>
            </div>
        </Modal>
    }
}
