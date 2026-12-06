use crate::{
    api::{api, PlaylistSummary},
    player::use_player,
    query::use_query,
};
use leptos::prelude::*;

fn enc(s: &str) -> String {
    String::from(js_sys::encode_uri_component(s))
}

/// Name of (and link to) where the queue came from, e.g. the playlist it was started from.
pub fn use_context_name() -> Signal<(String, Option<String>)> {
    let p = use_player();
    let playlists = use_query::<Vec<PlaylistSummary>, _>(
        "playlists",
        move || p.context.get().filter(|c| c.starts_with("playlist:")).map(|_| String::new()),
        || api::playlists(),
    );
    Signal::derive(move || {
        let Some(context) = p.context.get() else { return ("Now playing".to_string(), None) };
        match context.as_str() {
            "liked" => return ("Liked Songs".into(), Some("/liked".into())),
            "library" => return ("Your Library".into(), Some("/library".into())),
            "home:played" => return ("Jump back in".into(), Some("/".into())),
            "home:added" => return ("Recently added".into(), Some("/".into())),
            "home:top" => return ("On repeat".into(), Some("/".into())),
            _ => {}
        }
        let (kind, value) = context.split_once(':').unwrap_or((context.as_str(), ""));
        match kind {
            "playlist" => {
                let id: i64 = value.parse().unwrap_or(0);
                let name = playlists.get().and_then(|l| l.into_iter().find(|p| p.id == id)).map(|p| p.name).unwrap_or_else(|| "Playlist".into());
                (name, Some(format!("/playlist/{value}")))
            }
            "album" => (value.to_string(), Some(format!("/album/{}", enc(value)))),
            "artist" => (value.to_string(), Some(format!("/artist/{}", enc(value)))),
            _ => ("Now playing".into(), None),
        }
    })
}
