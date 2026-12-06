//! UI state: toasts, dialogs, side panels.

use crate::{api::Track, util};
use leptos::prelude::*;
use std::{collections::HashSet, sync::Arc};

#[derive(Clone, Debug, PartialEq)]
pub struct ToastAction {
    pub label: String,
    pub to: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    pub id: u64,
    pub message: String,
    pub kind: &'static str, // info | success | error
    pub action: Option<ToastAction>,
}

/// What the right-hand panel shows next to the page (desktop): the playing song, the queue, or nothing.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RightPanel {
    NowPlaying,
    Queue,
}

#[derive(Clone)]
pub struct Confirm {
    pub title: String,
    pub body: String,
    pub confirm_label: String,
    pub danger: bool,
    pub on_confirm: Arc<dyn Fn() + Send + Sync>,
}

#[derive(Clone, Copy)]
pub struct Ui {
    pub toasts: RwSignal<Vec<Toast>>,
    pub import_open: RwSignal<bool>,
    pub import_url: RwSignal<String>,
    pub import_playlist: RwSignal<Option<i64>>,
    pub right_panel: RwSignal<Option<RightPanel>>,
    /// Your Library squeezed down to a column of covers.
    pub library_collapsed: RwSignal<bool>,
    pub now_playing_open: RwSignal<bool>,
    pub editing: RwSignal<Option<Track>>,
    pub confirm: RwSignal<Option<Confirm>>,
    /// Search result keys queued for download in this session, to show progress state in lists.
    pub pending_keys: RwSignal<HashSet<String>>,
    next_toast: RwSignal<u64>,
}

impl Ui {
    pub fn new() -> Self {
        let panel: Option<RightPanel> = match util::ls_get("tuno-right-panel").as_deref() {
            None => Some(RightPanel::NowPlaying),
            Some("null") => None,
            Some(s) => serde_json::from_str(s).ok(),
        };
        Ui {
            toasts: RwSignal::new(vec![]),
            import_open: RwSignal::new(false),
            import_url: RwSignal::new(String::new()),
            import_playlist: RwSignal::new(None),
            right_panel: RwSignal::new(panel),
            library_collapsed: RwSignal::new(util::stored("tuno-library-collapsed").unwrap_or(false)),
            now_playing_open: RwSignal::new(false),
            editing: RwSignal::new(None),
            confirm: RwSignal::new(None),
            pending_keys: RwSignal::new(HashSet::new()),
            next_toast: RwSignal::new(0),
        }
    }

    pub fn toast(&self, message: impl Into<String>, kind: &'static str, action: Option<ToastAction>) {
        let id = self.next_toast.get_untracked() + 1;
        self.next_toast.set(id);
        self.toasts.update(|t| {
            let keep = t.len().saturating_sub(3);
            t.drain(..keep);
            t.push(Toast { id, message: message.into(), kind, action });
        });
        let me = *self;
        set_timeout(move || me.dismiss_toast(id), std::time::Duration::from_millis(if kind == "error" { 7000 } else { 4500 }));
    }
    pub fn info(&self, m: impl Into<String>) {
        self.toast(m, "info", None)
    }
    pub fn success(&self, m: impl Into<String>) {
        self.toast(m, "success", None)
    }
    pub fn error(&self, m: impl Into<String>) {
        self.toast(m, "error", None)
    }
    pub fn dismiss_toast(&self, id: u64) {
        let _ = self.toasts.try_update(|t| t.retain(|x| x.id != id));
    }

    pub fn open_import(&self, url: &str, playlist: Option<i64>) {
        self.import_url.set(url.to_string());
        self.import_playlist.set(playlist);
        self.import_open.set(true);
    }
    pub fn close_import(&self) {
        self.import_open.set(false);
    }

    pub fn set_right_panel(&self, p: Option<RightPanel>) {
        util::store("tuno-right-panel", &p);
        self.right_panel.set(p);
    }
    /// Below the width where the side panel fits, the queue opens in the full-screen player instead.
    pub fn toggle_queue(&self) {
        if !util::media_matches("(min-width: 1024px)") {
            self.now_playing_open.set(true);
            return;
        }
        let cur = self.right_panel.get_untracked();
        self.set_right_panel(if cur == Some(RightPanel::Queue) { None } else { Some(RightPanel::Queue) });
    }
    pub fn toggle_now_playing_view(&self) {
        let cur = self.right_panel.get_untracked();
        self.set_right_panel(if cur == Some(RightPanel::NowPlaying) { None } else { Some(RightPanel::NowPlaying) });
    }
    pub fn toggle_library(&self) {
        let v = !self.library_collapsed.get_untracked();
        util::store("tuno-library-collapsed", &v);
        self.library_collapsed.set(v);
    }

    pub fn ask(&self, title: impl Into<String>, body: impl Into<String>, confirm_label: impl Into<String>, danger: bool, on_confirm: impl Fn() + Send + Sync + 'static) {
        self.confirm.set(Some(Confirm { title: title.into(), body: body.into(), confirm_label: confirm_label.into(), danger, on_confirm: Arc::new(on_confirm) }));
    }
    pub fn mark_pending(&self, key: &str) {
        self.pending_keys.update(|s| {
            s.insert(key.to_string());
        });
    }
}

pub fn use_ui() -> Ui {
    expect_context::<Ui>()
}
