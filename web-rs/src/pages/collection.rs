use crate::{
    api::{api, Track, TrackFilter},
    color::use_cover_color,
    components::{
        page::{ActionBar, GradientHeader, PageBar},
        track_list::TrackList,
    },
    pages::library::{FilterInput, PlayAllBar},
    player::use_player,
    query::use_query,
    util::{fmt_long, plural},
};
use leptos::prelude::*;
use leptos_router::hooks::use_params_map;

fn collection(kind: &'static str) -> impl IntoView {
    let params = use_params_map();
    let name = Memo::new(move |_| params.get().get("name").unwrap_or_default());
    move || view! { <CollectionView kind=kind name=name.get() /> }
}

#[component]
pub fn AlbumPage() -> impl IntoView {
    collection("album")
}

#[component]
pub fn ArtistPage() -> impl IntoView {
    collection("artist")
}

#[component]
fn CollectionView(kind: &'static str, name: String) -> impl IntoView {
    let p = use_player();
    let key = format!("{kind}|{name}");
    let filter = {
        let name = name.clone();
        move || if kind == "album" { TrackFilter { album: Some(name.clone()), sort: Some("title".into()), ..Default::default() } } else { TrackFilter { artist: Some(name.clone()), sort: Some("plays".into()), ..Default::default() } }
    };
    let data = use_query::<Vec<Track>, _>("tracks", move || Some(key.clone()), move || {
        let f = filter();
        async move { api::tracks(&f).await }
    });
    let tracks = Signal::derive(move || data.data.get().unwrap_or_default());
    let q = RwSignal::new(String::new());
    let cover = Signal::derive(move || tracks.with(|t| t.iter().find_map(|t| t.cover.clone())));
    let tint = use_cover_color(cover);
    let filtered = Signal::derive(move || {
        let s = q.get().to_lowercase();
        let all = tracks.get();
        if s.is_empty() {
            return all;
        }
        all.into_iter().filter(|t| format!("{} {}", t.title, t.album.clone().unwrap_or_default()).to_lowercase().contains(&s)).collect()
    });
    let ctx = format!("{kind}:{name}");
    let is_this = {
        let ctx = ctx.clone();
        Signal::derive(move || p.context.get().as_deref() == Some(ctx.as_str()))
    };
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
    let artists = Signal::derive(move || {
        let mut seen: Vec<String> = vec![];
        for t in tracks.get() {
            if !seen.contains(&t.artist) {
                seen.push(t.artist.clone());
            }
        }
        seen
    });
    let title = name.clone();
    let name2 = name.clone();

    view! {
        <div class="animate-fade-in pb-10">
            <PageBar title=title.clone() playing=Signal::derive(move || is_this.get() && p.playing.get()) on_play=on_play />
            <GradientHeader
                cover=cover round=kind == "artist" kicker=if kind == "album" { "Album" } else { "Artist" } title=title
                meta=move || view! {
                    {move || (kind == "album" && !artists.get().is_empty()).then(|| view! { <span class="font-bold">{format!("{} •", artists.get().into_iter().take(3).collect::<Vec<_>>().join(", "))}</span> })}
                    <span class="text-text/70">{move || tracks.with(|t| format!("{}, {}", plural(t.len() as i64, "song"), fmt_long(t.iter().map(|t| t.duration.unwrap_or(0.0)).sum())))}</span>
                }
            />
            <ActionBar tint=tint>
                <PlayAllBar tracks=tracks context=format!("{kind}:{}", name2) />
                <div class="ml-auto max-md:hidden"><FilterInput value=q placeholder=if kind == "album" { "Search in album" } else { "Search in songs" } /></div>
            </ActionBar>
            <div class="relative px-2 md:px-4">
                <TrackList tracks=filtered queue_source=tracks context=ctx show_album=kind == "artist" show_added=false />
            </div>
        </div>
    }
}
