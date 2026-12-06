//! Shared mutations used from many places (rows, menus, player bar).

use crate::{
    api::{api, ImportResult, SearchResult, Track},
    player::{use_player, Player},
    query::{invalidate, invalidate_all},
    store_ui::{use_ui, ToastAction, Ui},
    util::{fmt_bytes, plural, window},
};
use leptos::task::spawn_local;
use std::{cell::RefCell, rc::Rc, sync::Arc};

thread_local! {
    static NAV: RefCell<Option<Rc<dyn Fn(&str, bool)>>> = const { RefCell::new(None) };
}

/// Registered once by the app (inside the router) so plain functions can change page.
pub fn set_navigator(f: impl Fn(&str, bool) + 'static) {
    NAV.with(|n| *n.borrow_mut() = Some(Rc::new(f)));
}
pub fn navigate(to: &str) {
    let f = NAV.with(|n| n.borrow().clone());
    if let Some(f) = f {
        f(to, false);
    }
}
/// Changes page without adding a history entry.
pub fn navigate_replace(to: &str) {
    let f = NAV.with(|n| n.borrow().clone());
    if let Some(f) = f {
        f(to, true);
    }
}
pub fn go_back() {
    let _ = window().history().and_then(|h| h.back());
}
pub fn go_forward() {
    let _ = window().history().and_then(|h| h.forward());
}

#[derive(Clone, Copy)]
pub struct Actions {
    pub ui: Ui,
    pub player: Player,
}

pub fn use_actions() -> Actions {
    Actions { ui: use_ui(), player: use_player() }
}

impl Actions {
    pub fn toggle_like(&self, t: &Track) {
        let a = *self;
        let (id, liked) = (t.id, t.liked);
        spawn_local(async move {
            match api::update_track(id, &crate::api::TrackPatch { liked: Some(!liked), ..Default::default() }).await {
                Ok(updated) => {
                    a.player.update_track(&updated);
                    invalidate(&["tracks", "playlist", "home"]);
                    a.ui.success(if updated.liked { "Added to Liked Songs" } else { "Removed from Liked Songs" });
                }
                Err(e) => a.ui.error(e),
            }
        });
    }

    pub async fn import_url(&self, url: &str, playlist_id: Option<i64>) -> Result<ImportResult, String> {
        match api::import_url(url, playlist_id).await {
            Ok(r) => {
                invalidate(&["jobs", "playlists"]);
                if r.kind == "playlist" {
                    let msg = if r.queued > 0 { format!("Downloading {} from “{}”", plural(r.queued, "song"), r.name) } else { format!("“{}” is already in your library", r.name) };
                    self.ui.toast(msg, "success", r.playlist_id.map(|id| ToastAction { label: "Open".into(), to: format!("/playlist/{id}") }));
                } else if r.queued > 0 {
                    self.ui.toast(format!("Downloading “{}”", r.name), "success", Some(ToastAction { label: "Downloads".into(), to: "/downloads".into() }));
                } else {
                    self.ui.info(format!("“{}” is already in your library", r.name));
                }
                Ok(r)
            }
            Err(e) => {
                self.ui.error(e.clone());
                Err(e)
            }
        }
    }

    pub async fn download_result(&self, r: &SearchResult) -> Result<ImportResult, String> {
        self.ui.mark_pending(&r.key);
        self.import_url(&r.url, None).await
    }

    pub fn add_to_playlist(&self, playlist_id: i64, track_ids: Vec<i64>, name: Option<String>) {
        let ui = self.ui;
        spawn_local(async move {
            match api::add_to_playlist(playlist_id, &track_ids).await {
                Ok(_) => {
                    invalidate(&["playlists", "playlist"]);
                    ui.success(format!("Added to {}", name.as_deref().unwrap_or("playlist")));
                }
                Err(e) => ui.error(e),
            }
        });
    }

    pub fn new_playlist_with(&self, tracks: Vec<(i64, String)>) {
        let ui = self.ui;
        spawn_local(async move {
            let name = if tracks.len() == 1 { tracks[0].1.clone() } else { "New playlist".to_string() };
            let ids: Vec<i64> = tracks.iter().map(|t| t.0).collect();
            match api::create_playlist(&name, &ids).await {
                Ok(p) => {
                    invalidate(&["playlists"]);
                    navigate(&format!("/playlist/{}", p.id));
                }
                Err(e) => ui.error(e),
            }
        });
    }

    pub fn remove_from_playlist(&self, playlist_id: i64, track_id: i64) {
        let ui = self.ui;
        spawn_local(async move {
            match api::remove_from_playlist(playlist_id, track_id).await {
                Ok(_) => invalidate(&["playlist", "playlists"]),
                Err(e) => ui.error(e),
            }
        });
    }

    /// Deletes a playlist. Its songs stay in the library.
    pub fn delete_playlist(&self, id: i64, name: &str) {
        let ui = self.ui;
        ui.ask(format!("Delete “{name}”?"), "The playlist is removed. Its songs stay in your library.", "Delete playlist", true, move || {
            spawn_local(async move {
                if let Err(e) = api::delete_playlist(id, false).await {
                    return ui.error(e);
                }
                invalidate(&["playlists", "playlist", "home"]);
                if window().location().pathname().ok().as_deref() == Some(&format!("/playlist/{id}")) {
                    navigate("/library?tab=playlists");
                }
                ui.success("Playlist deleted");
            });
        });
    }

    /// Deletes every song in the library that isn't in this playlist, after one confirmation.
    pub fn delete_other_songs(&self, id: i64, name: &str, count: i64) {
        let (ui, player) = (self.ui, self.player);
        if count == 0 {
            return ui.info("This playlist is empty. Add some songs first, so there is something to keep.");
        }
        ui.ask(
            format!("Delete songs not in “{name}”?"),
            "Every other song in your library is deleted from the server, including songs in other playlists. This cannot be undone.",
            "Delete songs",
            true,
            move || {
                spawn_local(async move {
                    match api::delete_other_songs(id).await {
                        Ok(r) => {
                            player.drop_tracks(&r.track_ids);
                            invalidate_all();
                            ui.success(if r.deleted > 0 { format!("Deleted {} · freed {}", plural(r.deleted, "song"), fmt_bytes(r.freed)) } else { "No other songs to delete".to_string() });
                        }
                        Err(e) => ui.error(e),
                    }
                });
            },
        );
    }

    pub fn delete_track(&self, id: i64, title: &str) {
        let (ui, player) = (self.ui, self.player);
        ui.ask("Delete from library?", format!("“{title}” will be removed from every playlist and its file deleted from the server."), "Delete", true, move || {
            spawn_local(async move {
                match api::delete_track(id).await {
                    Ok(r) => {
                        player.drop_tracks(&[id]);
                        invalidate(&["tracks", "home", "playlist", "playlists", "albums", "artists", "storage", "system", "jobs"]);
                        ui.success(format!("Deleted · freed {}", fmt_bytes(r.freed)));
                    }
                    Err(e) => ui.error(e),
                }
            });
        });
    }

    /// Deletes several songs after one confirmation.
    pub fn delete_tracks(&self, ids: Vec<i64>, on_done: impl Fn() + Send + Sync + 'static) {
        if ids.is_empty() {
            return;
        }
        let (ui, player) = (self.ui, self.player);
        let on_done = Arc::new(on_done);
        let n = ids.len() as i64;
        ui.ask(
            format!("Delete {}?", plural(n, "song")),
            "They will be removed from every playlist and their files deleted from the server. This cannot be undone.",
            format!("Delete {}", plural(n, "song")),
            true,
            move || {
                let (ids, on_done) = (ids.clone(), on_done.clone());
                spawn_local(async move {
                    match api::delete_tracks(&ids).await {
                        Ok(r) => {
                            player.drop_tracks(&ids);
                            invalidate(&["tracks", "home", "playlist", "playlists", "albums", "artists", "storage", "system", "jobs"]);
                            ui.success(format!("Deleted {} · freed {}", plural(r.deleted, "song"), fmt_bytes(r.freed)));
                            on_done();
                        }
                        Err(e) => ui.error(e),
                    }
                });
            },
        );
    }
}
