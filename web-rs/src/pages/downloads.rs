use crate::{
    actions::use_actions,
    api::{api, Job, JobsReply, PlaylistSummary},
    components::{
        cover::Cover,
        menu::{Menu, MenuHandle, MenuItem},
        page::{Empty, Page},
    },
    icons::Icon,
    query::{invalidate, use_query},
    util::{fmt_ago, source_color, source_label},
};
use leptos::{prelude::*, task::spawn_local};
use leptos_router::components::A;
use std::future::Future;

const FILTERS: [(&str, &str); 4] = [("all", "All"), ("active", "In progress"), ("error", "Failed"), ("done", "Finished")];

fn enc(s: &str) -> String {
    String::from(js_sys::encode_uri_component(s))
}

/// Runs a job action, then refreshes the list.
fn act<F: Future<Output = Result<serde_json::Value, String>> + 'static>(fut: F) {
    spawn_local(async move {
        let _ = fut.await;
        invalidate(&["jobs"]);
    });
}

#[component]
pub fn DownloadsPage() -> impl IntoView {
    let actions = use_actions();
    let data = use_query::<JobsReply, _>("jobs", || Some(String::new()), || api::jobs());
    let filter = RwSignal::new("all");
    let jobs = Signal::derive(move || data.data.with(|d| d.as_ref().map(|d| d.jobs.clone()).unwrap_or_default()));
    let count = move |s: &'static [&'static str]| jobs.with(|j| j.iter().filter(|j| s.contains(&j.status.as_str())).count());
    let active = Signal::derive(move || count(&["running", "queued"]));
    let failed = Signal::derive(move || count(&["error"]));
    let shown = Signal::derive(move || {
        let f = filter.get();
        jobs.get()
            .into_iter()
            .filter(|j| match f {
                "all" => true,
                "active" => j.status == "running" || j.status == "queued",
                "error" => j.status == "error" || j.status == "canceled",
                _ => j.status == "done",
            })
            .collect::<Vec<Job>>()
    });

    view! {
        <Page>
            <div class="mb-6 flex flex-wrap items-end justify-between gap-4">
                <div>
                    <h1 class="text-3xl font-extrabold tracking-tight">"Downloads"</h1>
                    <p class="mt-1 text-sm text-muted">
                        {move || if active.get() > 0 { format!("{} in progress", active.get()) } else { "Nothing downloading right now".to_string() }}
                        {move || if failed.get() > 0 { format!(" · {} failed", failed.get()) } else { String::new() }}
                    </p>
                </div>
                <div class="flex flex-wrap gap-2">
                    <button on:click=move |_| actions.ui.open_import("", None) class="btn-accent"><Icon name="Link2" class="h-4 w-4" />" Add from link"</button>
                    {move || (failed.get() > 0).then(|| view! { <button on:click=move |_| act(api::retry_failed()) class="btn-subtle"><Icon name="RotateCcw" class="h-4 w-4" />" Retry failed"</button> })}
                    {move || (active.get() > 0).then(|| view! { <button on:click=move |_| act(api::cancel_all()) class="btn-subtle"><Icon name="Ban" class="h-4 w-4" />" Cancel all"</button> })}
                    {move || (jobs.with(|j| j.len()) > active.get()).then(|| view! { <button on:click=move |_| act(api::clear_finished()) class="btn-subtle">"Clear finished"</button> })}
                </div>
            </div>

            <div class="no-scrollbar mb-4 flex gap-2 overflow-x-auto">
                {FILTERS.into_iter().map(|(id, label)| view! {
                    <button on:click=move |_| filter.set(id) class=move || format!("shrink-0 {}", if filter.get() == id { "chip-active" } else { "chip" })>{label}</button>
                }).collect_view()}
            </div>

            {move || if shown.with(|s| s.is_empty()) {
                view! {
                    <Empty
                        icon=|| view! { <Icon name="Download" class="h-12 w-12" /> }
                        title=if jobs.with(|j| j.is_empty()) { "No downloads yet" } else { "Nothing here" }
                        body=|| "Paste a link to a song, album or playlist and it will show up here while it downloads."
                    />
                }.into_any()
            } else {
                view! {
                    <div class="space-y-1">
                        <For each=move || shown.get() key=|j| (j.id, j.status.clone(), j.progress as i64, j.track_id) children=move |j| view! { <JobRow job=j /> } />
                    </div>
                }.into_any()
            }}
        </Page>
    }
}

#[component]
fn JobRow(job: Job) -> impl IntoView {
    let actions = use_actions();
    let menu = MenuHandle::new();
    let playlists = use_query::<Vec<PlaylistSummary>, _>("playlists", || Some(String::new()), || api::playlists());
    let source = job.source.clone().unwrap_or_else(|| "web".into());
    let label = job.title.clone().or(job.query.clone()).or(job.url.clone()).unwrap_or_default();
    let (id, track_id, status) = (job.id, job.track_id, job.status.clone());
    let st = |s: &str| status == s;
    let running = st("running");
    let active = running || st("queued");
    let (title_a, title_b) = (job.title.clone(), job.title.clone());
    let del_title = job.title.clone().or(job.query.clone()).or(job.url.clone()).unwrap_or_else(|| "this song".into());
    let menu_title = job.title.clone().or(job.query.clone()).unwrap_or_else(|| "New playlist".into());
    let query = job.query.clone();

    view! {
        <div class="flex items-center gap-3 rounded-md px-2 py-2 hover:bg-text/5">
            <Cover src=job.thumbnail.clone() class="h-12 w-12 shrink-0" />
            <div class="min-w-0 flex-1">
                <div class="flex items-center gap-2"><span class="truncate font-medium">{label}</span></div>
                <div class="flex items-center gap-2 text-sm text-muted">
                    <span class="shrink-0 rounded px-1.5 py-px text-[10px] font-bold uppercase text-white" style=format!("background: {}", source_color(&source))>{source_label(&source).to_string()}</span>
                    <span class="truncate">{job.artist.clone()}</span>
                    {job.playlist_id.map(|pid| view! { <A href=format!("/playlist/{pid}") attr:class="hidden shrink-0 hover:text-text hover:underline sm:inline">"· playlist"</A> })}
                </div>
                {running.then(|| view! {
                    <div class="mt-1.5 h-1 w-full overflow-hidden rounded-full bg-text/10"><div class="h-full rounded-full bg-accent transition-all" style=format!("width: {}%", job.progress.max(3.0))></div></div>
                })}
                {st("error").then(|| view! { <div class="mt-1 line-clamp-2 text-xs text-red-400">{job.error.clone()}</div> })}
            </div>
            <div class="flex shrink-0 items-center gap-1 text-sm text-muted">
                {running.then(|| view! {
                    <span class="tabular-nums">{if job.progress >= 99.0 { "Finishing…".to_string() } else { format!("{}%", job.progress.round()) }}</span>
                    <Icon name="Loader2" class="h-4 w-4 animate-spin text-accent" />
                })}
                {st("queued").then(|| view! { <span class="flex items-center gap-1"><Icon name="Clock" class="h-4 w-4" />" Waiting"</span> })}
                {st("done").then(|| view! { <span class="flex items-center gap-1 text-accent"><Icon name="CheckCircle2" class="h-4 w-4" />" "<span class="hidden text-muted sm:inline">{fmt_ago(job.updated_at)}</span></span> })}
                {st("error").then(|| view! { <Icon name="AlertCircle" class="h-4 w-4 text-red-400" /> })}
                {st("canceled").then(|| view! { <span>"Canceled"</span> })}
                {active.then(|| view! { <button on:click=move |_| act(api::cancel_job(id)) class="icon-btn" title="Cancel" aria-label="Cancel"><Icon name="X" class="h-4 w-4" /></button> })}
                {(st("error") && query.is_some()).then(|| view! {
                    <A href=format!("/search?q={}", enc(&query.clone().unwrap_or_default())) attr:class="icon-btn" attr:title="Find it yourself" attr:aria-label="Search for this song"><Icon name="Search" class="h-4 w-4" /></A>
                })}
                {(st("error") || st("canceled")).then(|| view! { <button on:click=move |_| act(api::retry_job(id)) class="icon-btn" title="Retry" aria-label="Retry"><Icon name="RotateCcw" class="h-4 w-4" /></button> })}
                {(st("done") && track_id.is_some()).then(|| view! {
                    <button on:click=move |e| menu.open(&e) class="icon-btn" title="Add to playlist" aria-label=format!("Add {} to a playlist", title_a.clone().unwrap_or_else(|| "song".into()))><Icon name="ListPlus" class="h-4 w-4" /></button>
                })}
                <Show when=move || menu.is_open() && track_id.is_some()>
                    {
                        let tid = track_id.unwrap_or(0);
                        let pls = playlists.get_untracked().unwrap_or_default();
                        let mt = menu_title.clone();
                        let mut items = vec![MenuItem::new("New playlist", Some("Plus"), move || actions.new_playlist_with(vec![(tid, mt.clone())]))];
                        if !pls.is_empty() {
                            items.push(MenuItem::divider());
                        }
                        for p in pls {
                            let (pid, name) = (p.id, p.name.clone());
                            items.push(MenuItem::new(p.name, None, move || actions.add_to_playlist(pid, vec![tid], Some(name.clone()))));
                        }
                        view! { <Menu handle=menu items=items /> }
                    }
                </Show>
                {(st("done") && track_id.is_some()).then(|| {
                    let dt = del_title.clone();
                    view! {
                        <button on:click=move |_| actions.delete_track(track_id.unwrap_or(0), &dt) class="icon-btn hover:text-red-400" title="Delete song from library" aria-label=format!("Delete {} from library", title_b.clone().unwrap_or_else(|| "song".into()))><Icon name="Trash2" class="h-4 w-4" /></button>
                    }
                })}
            </div>
        </div>
    }
}
