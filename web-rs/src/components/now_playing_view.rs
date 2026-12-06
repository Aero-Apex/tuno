use crate::{
    actions::use_actions,
    api::{api, Artist},
    components::{
        cover::Cover,
        menu::MenuHandle,
        player_bar::SaveButton,
        queue_panel::QueuePanel,
        track_list::TrackMenu,
    },
    icons::Icon,
    play_context::use_context_name,
    player::use_player,
    query::use_query,
    store_ui::{use_ui, RightPanel},
    util::{fmt_ago, plural, source_label},
};
use leptos::{prelude::*, task::spawn_local};
use leptos_router::components::A;

fn enc(s: &str) -> String {
    String::from(js_sys::encode_uri_component(s))
}

/// The right-hand panel: the playing song (Spotify's "Now Playing view") or the queue.
#[component]
pub fn RightPanelView() -> impl IntoView {
    let ui = use_ui();
    let p = use_player();
    view! {
        {move || match ui.right_panel.get() {
            Some(RightPanel::Queue) => view! { <QueuePanel /> }.into_any(),
            Some(RightPanel::NowPlaying) if p.queue.with(|q| !q.is_empty()) => view! { <NowPlayingView /> }.into_any(),
            _ => ().into_any(),
        }}
    }
}

#[component]
fn Credit(label: &'static str, #[prop(into)] value: String) -> impl IntoView {
    view! {
        <div class="mb-3 last:mb-0">
            <div class="truncate">{value}</div>
            <div class="text-sm text-muted">{label}</div>
        </div>
    }
}

#[component]
fn NowPlayingView() -> impl IntoView {
    let ui = use_ui();
    let p = use_player();
    let actions = use_actions();
    let ctx = use_context_name();
    let menu = MenuHandle::new();
    let item = Signal::derive(move || p.queue.with(|q| q.get(p.index.get()).cloned()));
    let next = Signal::derive(move || p.queue.with(|q| q.get(p.index.get() + 1).cloned()));
    let artists = use_query::<Vec<Artist>, _>("artists", move || item.get().and_then(|i| i.track).map(|_| String::new()), || api::artists());

    move || {
        let it = item.get()?;
        let track = it.track.clone();
        let artist = it.artist();
        let artist_info = track.as_ref().and_then(|_| artists.get().and_then(|a| a.into_iter().find(|a| a.artist == artist)));
        let preview = it.preview.clone();
        let (name, to) = ctx.get();
        let header = match to {
            Some(to) => view! { <A href=to attr:class="min-w-0 flex-1 truncate font-bold hover:underline">{name}</A> }.into_any(),
            None => {
                let label = match &preview { Some(pv) => format!("Streaming from {}", source_label(&pv.source)), None => name };
                view! { <span class="min-w-0 flex-1 truncate font-bold">{label}</span> }.into_any()
            }
        };
        let a1 = artist.clone();
        let artist_a = artist.clone();
        Some(view! {
            <aside class="panel flex h-full w-[300px] shrink-0 flex-col overflow-hidden max-lg:hidden xl:w-[340px] 2xl:w-[400px]">
                <div class="flex h-16 shrink-0 items-center gap-2 px-4">
                    {header}
                    {track.is_some().then(|| view! { <button on:click=move |e| menu.open(&e) class="icon-btn hover:bg-text/10" aria-label="More options"><Icon name="MoreHorizontal" class="h-5 w-5" /></button> })}
                    <button on:click=move |_| ui.set_right_panel(None) class="icon-btn hover:bg-text/10" title="Hide Now Playing view" aria-label="Hide Now Playing view"><Icon name="X" class="h-5 w-5" /></button>
                </div>
                <div class="min-h-0 flex-1 overflow-y-auto px-4 pb-4">
                    <Cover src=it.cover() class="w-full !rounded-lg shadow-[0_8px_24px_rgb(0_0_0/0.5)]" />
                    <div class="mt-4 flex items-center gap-3">
                        <div class="min-w-0 flex-1">
                            {match track.as_ref().and_then(|t| t.album.clone()) {
                                Some(al) => view! { <A href=format!("/album/{}", enc(&al)) attr:class="block truncate text-2xl font-bold tracking-tight hover:underline">{it.title()}</A> }.into_any(),
                                None => view! { <div class="truncate text-2xl font-bold tracking-tight">{it.title()}</div> }.into_any(),
                            }}
                            {if track.is_some() {
                                view! { <A href=format!("/artist/{}", enc(&artist_a)) attr:class="block truncate text-muted hover:text-text hover:underline">{artist_a.clone()}</A> }.into_any()
                            } else {
                                view! { <div class="truncate text-muted">{artist_a.clone()}</div> }.into_any()
                            }}
                        </div>
                        <SaveButton big=true />
                    </div>

                    {preview.map(|pv| {
                        let url = pv.url.clone();
                        view! {
                            <div class="mt-4 rounded-lg bg-elevated p-4">
                                <div class="font-bold">"Not in your library yet"</div>
                                <p class="mt-1 text-sm text-muted">{format!("This song is streaming from {}. Download it to keep it.", source_label(&pv.source))}</p>
                                <button
                                    on:click=move |_| { let url = url.clone(); spawn_local(async move { let _ = actions.import_url(&url, None).await; }); }
                                    class="mt-4 inline-flex items-center gap-2 rounded-full border border-muted px-4 py-1.5 text-sm font-bold transition-transform hover:scale-105 hover:border-text"
                                >
                                    <Icon name="CloudDownload" class="h-4 w-4" />" Download"
                                </button>
                            </div>
                        }
                    })}

                    {track.clone().map(|t| {
                        let info = artist_info.clone();
                        let cover = info.as_ref().map(|a| a.cover.clone()).or(t.cover.clone());
                        let count = info.as_ref().map(|a| a.count);
                        let a = a1.clone();
                        view! {
                            <button on:click=move |_| crate::actions::navigate(&format!("/artist/{}", enc(&a))) class="group mt-4 block w-full overflow-hidden rounded-lg bg-elevated text-left">
                                <div class="relative">
                                    <Cover src=cover class="aspect-[4/3] w-full !rounded-none object-cover shadow-none" />
                                    <div class="absolute inset-0 bg-gradient-to-b from-black/60 via-transparent to-transparent"></div>
                                    <span class="absolute left-4 top-4 font-bold">"About the artist"</span>
                                </div>
                                <div class="p-4">
                                    <div class="font-bold group-hover:underline">{a1.clone()}</div>
                                    <div class="mt-1 text-sm text-muted">
                                        {match count { Some(c) => format!("{} in your library", plural(c, "song")), None => "In your library".to_string() }}
                                        {(t.play_count > 0).then(|| format!(" · you played this {}", plural(t.play_count, "time")))}
                                    </div>
                                </div>
                            </button>
                        }
                    })}

                    {track.clone().map(|t| view! {
                        <div class="mt-4 rounded-lg bg-elevated p-4">
                            <div class="mb-3 font-bold">"Credits"</div>
                            <Credit label="Artist" value=artist.clone() />
                            {t.album.clone().map(|al| view! { <Credit label="Album" value=al /> })}
                            <Credit label="Source" value=source_label(&t.source).to_string() />
                            <Credit label="Added" value=fmt_ago(t.added_at) />
                        </div>
                    })}

                    <div class="mt-4 rounded-lg bg-elevated p-4">
                        <div class="mb-2 flex items-center justify-between">
                            <span class="font-bold">"Next in queue"</span>
                            <button on:click=move |_| ui.set_right_panel(Some(RightPanel::Queue)) class="text-sm font-bold text-muted hover:text-text hover:underline">"Open queue"</button>
                        </div>
                        {move || match next.get() {
                            Some(n) => view! {
                                <button on:click=move |_| p.jump_to(p.index.get_untracked() + 1) class="-mx-2 flex w-[calc(100%+1rem)] items-center gap-3 rounded-md p-2 text-left hover:bg-text/10">
                                    <Cover src=n.cover() class="h-12 w-12 shrink-0 shadow-none" />
                                    <span class="min-w-0">
                                        <span class="block truncate">{n.title()}</span>
                                        <span class="block truncate text-sm text-muted">{n.artist()}</span>
                                    </span>
                                </button>
                            }.into_any(),
                            None => view! { <p class="text-sm text-muted">"Nothing up next."</p> }.into_any(),
                        }}
                    </div>
                </div>
                {track.clone().map(|t| view! { <Show when=move || menu.is_open()><TrackMenu track=t.clone() playlist_id=None handle=menu /></Show> })}
            </aside>
        })
    }
}
