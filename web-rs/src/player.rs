//! The audio player: the queue, what's playing and the <audio> element behind it.

use crate::{
    api::{api, preview_url, stream_url, SearchResult, Track, TrackFilter},
    util::{self, img},
};
use leptos::{prelude::*, reactive::traits::Track as _};
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use wasm_bindgen::{closure::Closure, JsCast};
use wasm_bindgen_futures::JsFuture;
use web_sys::HtmlAudioElement;

/// Lock-screen / headset controls are a browser API web-sys doesn't expose yet, so a little glue calls them.
#[wasm_bindgen::prelude::wasm_bindgen(inline_js = r#"
export function media_metadata(title, artist, album, art) {
  if (!('mediaSession' in navigator)) return;
  navigator.mediaSession.metadata = new MediaMetadata({
    title, artist, album,
    artwork: art ? [{ src: new URL(art, location.origin).href, sizes: '512x512' }] : [],
  });
}
export function media_handlers(play, pause, prev, next, seekto, back, forward) {
  if (!('mediaSession' in navigator)) return;
  const set = (a, h) => { try { navigator.mediaSession.setActionHandler(a, h); } catch (e) {} };
  set('play', play); set('pause', pause); set('previoustrack', prev); set('nexttrack', next);
  set('seekto', (d) => d && d.seekTime != null && seekto(d.seekTime));
  set('seekbackward', back); set('seekforward', forward);
}
"#)]
extern "C" {
    pub fn media_metadata(title: &str, artist: &str, album: &str, art: &str);
    pub fn media_handlers(
        play: &js_sys::Function,
        pause: &js_sys::Function,
        prev: &js_sys::Function,
        next: &js_sys::Function,
        seekto: &js_sys::Function,
        back: &js_sys::Function,
        forward: &js_sys::Function,
    );
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub url: String,
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub thumbnail: Option<String>,
    #[serde(default)]
    pub duration: Option<f64>,
    #[serde(default)]
    pub source: String,
}

/// Something playable: a downloaded track, or a search result streamed straight from its source.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QueueItem {
    pub qid: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<Track>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<Preview>,
}

impl QueueItem {
    pub fn title(&self) -> String {
        self.track.as_ref().map(|t| t.title.clone()).or_else(|| self.preview.as_ref().map(|p| p.title.clone())).unwrap_or_default()
    }
    pub fn artist(&self) -> String {
        self.track.as_ref().map(|t| t.artist.clone()).or_else(|| self.preview.as_ref().map(|p| p.artist.clone())).unwrap_or_default()
    }
    pub fn cover(&self) -> Option<String> {
        match &self.track {
            Some(t) => t.cover.clone(),
            None => self.preview.as_ref().and_then(|p| img(p.thumbnail.as_deref(), None)),
        }
    }
    pub fn duration(&self) -> Option<f64> {
        self.track.as_ref().and_then(|t| t.duration).or_else(|| self.preview.as_ref().and_then(|p| p.duration))
    }
    fn src(&self) -> String {
        match (&self.track, &self.preview) {
            (Some(t), _) => stream_url(t),
            (None, Some(p)) => preview_url(&p.url),
            _ => String::new(),
        }
    }
}

thread_local! {
    static QID: Cell<u32> = const { Cell::new(0) };
}
fn new_qid() -> String {
    let n = QID.with(|q| {
        q.set(q.get() + 1);
        q.get()
    });
    format!("{:x}-{n}", js_sys::Date::now() as u64)
}
pub fn from_track(track: Track) -> QueueItem {
    QueueItem { qid: new_qid(), track: Some(track), preview: None }
}
pub fn from_result(r: &SearchResult) -> QueueItem {
    QueueItem {
        qid: new_qid(),
        track: None,
        preview: Some(Preview { url: r.url.clone(), title: r.title.clone(), artist: r.artist.clone(), thumbnail: r.thumbnail.clone(), duration: r.duration, source: r.source.clone() }),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    queue: Vec<QueueItem>,
    #[serde(default)]
    index: usize,
    #[serde(default)]
    time: f64,
    #[serde(default = "default_volume")]
    volume: f64,
    #[serde(default)]
    shuffle: bool,
    #[serde(default)]
    repeat: Repeat,
    #[serde(default = "yes")]
    autoplay: bool,
    #[serde(default)]
    context: Option<String>,
}
impl Default for Saved {
    fn default() -> Self {
        Saved { queue: vec![], index: 0, time: 0.0, volume: 0.8, shuffle: false, repeat: Repeat::Off, autoplay: true, context: None }
    }
}
fn default_volume() -> f64 {
    0.8
}
fn yes() -> bool {
    true
}

thread_local! {
    static AUDIO: HtmlAudioElement = {
        let a = HtmlAudioElement::new().expect("audio element");
        a.set_preload("auto");
        a
    };
    static LOADED_QID: RefCell<Option<String>> = const { RefCell::new(None) };
    static COUNTED_QID: RefCell<Option<String>> = const { RefCell::new(None) };
    static AUTOPLAY_BUSY: Cell<bool> = const { Cell::new(false) };
    static ERROR_STREAK: Cell<u32> = const { Cell::new(0) };
    /// Bumped whenever the queue is replaced, so a slow autoplay fetch can tell the user started something else.
    static QUEUE_GEN: Cell<u64> = const { Cell::new(0) };
}

/// The page's one <audio> element (the visualizer taps into it).
pub fn audio() -> HtmlAudioElement {
    AUDIO.with(|a| a.clone())
}

fn shuffled<T: Clone>(arr: &[T]) -> Vec<T> {
    let mut a = arr.to_vec();
    for i in (1..a.len()).rev() {
        let j = (js_sys::Math::random() * (i + 1) as f64).floor() as usize;
        a.swap(i, j.min(i));
    }
    a
}

fn play_audio(on_fail: impl FnOnce() + 'static) {
    let p = audio().play();
    if let Ok(p) = p {
        leptos::task::spawn_local(async move {
            if JsFuture::from(p).await.is_err() {
                on_fail();
            }
        });
    }
}

#[derive(Clone, Copy)]
pub struct Player {
    pub queue: RwSignal<Vec<QueueItem>>,
    /// Queue order before shuffle was switched on, to restore it.
    unshuffled: RwSignal<Option<Vec<QueueItem>>>,
    pub index: RwSignal<usize>,
    pub playing: RwSignal<bool>,
    pub loading: RwSignal<bool>,
    pub error: RwSignal<Option<String>>,
    pub time: RwSignal<f64>,
    pub duration: RwSignal<f64>,
    pub buffered: RwSignal<f64>,
    pub volume: RwSignal<f64>,
    pub muted: RwSignal<bool>,
    pub shuffle: RwSignal<bool>,
    pub repeat: RwSignal<Repeat>,
    /// When the queue runs out (repeat off), keep going with more songs from the library, like Spotify's Autoplay.
    pub autoplay: RwSignal<bool>,
    /// Where the current queue came from, e.g. "playlist:3", so the UI can show what's playing.
    pub context: RwSignal<Option<String>>,
}

impl Player {
    pub fn new() -> Self {
        let saved: Saved = util::stored("tuno-player").unwrap_or_default();
        let index = saved.index;
        let duration = saved.queue.get(index).and_then(|i| i.duration()).unwrap_or(0.0);
        let p = Player {
            queue: RwSignal::new(saved.queue),
            unshuffled: RwSignal::new(None),
            index: RwSignal::new(index),
            playing: RwSignal::new(false),
            loading: RwSignal::new(false),
            error: RwSignal::new(None),
            time: RwSignal::new(saved.time),
            // Until the restored song is loaded, show its known length rather than 0:00.
            duration: RwSignal::new(duration),
            buffered: RwSignal::new(0.0),
            volume: RwSignal::new(saved.volume),
            muted: RwSignal::new(false),
            shuffle: RwSignal::new(saved.shuffle),
            repeat: RwSignal::new(saved.repeat),
            autoplay: RwSignal::new(saved.autoplay),
            context: RwSignal::new(saved.context),
        };
        audio().set_volume(saved.volume.clamp(0.0, 1.0));
        p.wire_audio_events();
        p.wire_saving();
        p
    }

    pub fn current(&self) -> Option<QueueItem> {
        self.queue.with_untracked(|q| q.get(self.index.get_untracked()).cloned())
    }

    fn set_queue(&self, q: Vec<QueueItem>) {
        QUEUE_GEN.with(|g| g.set(g.get() + 1));
        self.queue.set(q);
    }

    fn load(&self, item: Option<&QueueItem>, autoplay: bool, start_at: f64) {
        let a = audio();
        let Some(item) = item else {
            let _ = a.remove_attribute("src");
            a.load();
            LOADED_QID.with(|l| *l.borrow_mut() = None);
            return;
        };
        let changed = LOADED_QID.with(|l| l.borrow().as_deref() != Some(item.qid.as_str()));
        if changed {
            LOADED_QID.with(|l| *l.borrow_mut() = Some(item.qid.clone()));
            a.set_src(&item.src());
            if start_at > 0.0 {
                a.set_current_time(start_at);
            }
            self.time.set(start_at);
            self.duration.set(item.duration().unwrap_or(0.0));
            self.buffered.set(0.0);
            self.error.set(None);
            self.loading.set(true);
        }
        if autoplay {
            let playing = self.playing;
            play_audio(move || playing.set(false));
        }
    }

    pub fn play_items(&self, items: Vec<QueueItem>, start: usize, context: Option<String>) {
        if items.is_empty() {
            return;
        }
        let start = start.min(items.len() - 1);
        let (queue, index) = if self.shuffle.get_untracked() {
            let first = items[start].clone();
            let rest: Vec<QueueItem> = items.iter().enumerate().filter(|(i, _)| *i != start).map(|(_, q)| q.clone()).collect();
            self.unshuffled.set(Some(items));
            let mut q = vec![first];
            q.extend(shuffled(&rest));
            (q, 0)
        } else {
            self.unshuffled.set(None);
            (items, start)
        };
        self.index.set(index);
        self.context.set(context);
        let item = queue[index].clone();
        self.set_queue(queue);
        self.load(Some(&item), true, 0.0);
    }
    pub fn play_tracks(&self, tracks: &[Track], start: usize, context: Option<String>) {
        self.play_items(tracks.iter().cloned().map(from_track).collect(), start, context);
    }

    pub fn play_next(&self, items: Vec<QueueItem>) {
        if self.queue.with_untracked(|q| q.is_empty()) {
            return self.play_items(items, 0, None);
        }
        let idx = self.index.get_untracked();
        self.queue.update(|q| {
            let at = (idx + 1).min(q.len());
            q.splice(at..at, items.iter().cloned());
        });
        // Keep the pre-shuffle order in sync so turning shuffle off doesn't drop these songs.
        self.unshuffled.update(|u| {
            if let Some(u) = u {
                u.extend(items);
            }
        });
    }
    pub fn add_to_queue(&self, items: Vec<QueueItem>) {
        if self.queue.with_untracked(|q| q.is_empty()) {
            return self.play_items(items, 0, None);
        }
        self.queue.update(|q| q.extend(items.iter().cloned()));
        self.unshuffled.update(|u| {
            if let Some(u) = u {
                u.extend(items);
            }
        });
    }
    pub fn remove_from_queue(&self, qid: &str) {
        let queue = self.queue.get_untracked();
        let index = self.index.get_untracked();
        let Some(i) = queue.iter().position(|q| q.qid == qid) else { return };
        let next: Vec<QueueItem> = queue.into_iter().filter(|q| q.qid != qid).collect();
        self.unshuffled.update(|u| {
            if let Some(u) = u {
                u.retain(|q| q.qid != qid);
            }
        });
        if i == index {
            let ni = index.min(next.len().saturating_sub(1));
            let item = next.get(ni).cloned();
            self.index.set(ni);
            self.set_queue(next);
            self.load(item.as_ref(), self.playing.get_untracked(), 0.0);
        } else {
            self.index.set(if i < index { index - 1 } else { index });
            self.set_queue(next);
        }
    }
    pub fn move_in_queue(&self, from: usize, to: usize) {
        let queue = self.queue.get_untracked();
        if from >= queue.len() || to >= queue.len() {
            return;
        }
        let current = queue.get(self.index.get_untracked()).map(|q| q.qid.clone());
        let mut q = queue;
        let it = q.remove(from);
        q.insert(to, it);
        let ni = current.and_then(|c| q.iter().position(|x| x.qid == c)).unwrap_or(0);
        self.index.set(ni);
        self.queue.set(q);
    }
    pub fn clear_queue(&self) {
        let current = self.current();
        self.index.set(0);
        self.unshuffled.set(None);
        self.set_queue(current.into_iter().collect());
    }
    pub fn jump_to(&self, i: usize) {
        self.index.set(i);
        let item = self.queue.with_untracked(|q| q.get(i).cloned());
        self.load(item.as_ref(), true, 0.0);
    }

    pub fn toggle(&self) {
        if audio().paused() {
            self.play()
        } else {
            self.pause()
        }
    }
    pub fn play(&self) {
        let queue = self.queue.get_untracked();
        let Some(item) = queue.get(self.index.get_untracked()).cloned() else { return };
        let a = audio();
        let loaded = LOADED_QID.with(|l| l.borrow().as_deref() == Some(item.qid.as_str()));
        if a.src().is_empty() || !loaded {
            self.load(Some(&item), true, self.time.get_untracked());
        } else {
            play_audio(|| {});
        }
    }
    pub fn pause(&self) {
        let _ = audio().pause();
    }

    pub fn next(&self, auto: bool) {
        let queue = self.queue.get_untracked();
        if queue.is_empty() {
            return;
        }
        let index = self.index.get_untracked();
        let repeat = self.repeat.get_untracked();
        let a = audio();
        if auto && repeat == Repeat::One {
            a.set_current_time(0.0);
            play_audio(|| {});
            return;
        }
        let mut ni = index + 1;
        if ni >= queue.len() {
            if repeat == Repeat::Off && auto {
                self.playing.set(false);
                let _ = a.pause();
                let me = *self;
                let gen = QUEUE_GEN.with(|g| g.get());
                leptos::task::spawn_local(async move {
                    let ok = me.continue_after_queue().await;
                    if !ok && QUEUE_GEN.with(|g| g.get()) == gen {
                        audio().set_current_time(0.0);
                    }
                });
                return;
            }
            ni = 0;
        }
        self.index.set(ni);
        self.load(Some(&queue[ni]), true, 0.0);
    }
    pub fn prev(&self) {
        let queue = self.queue.get_untracked();
        let index = self.index.get_untracked();
        let a = audio();
        if a.current_time() > 3.0 || index == 0 {
            a.set_current_time(0.0);
            return;
        }
        self.index.set(index - 1);
        if let Some(item) = queue.get(index - 1) {
            self.load(Some(item), true, 0.0);
        }
    }
    pub fn seek(&self, t: f64) {
        if t.is_finite() {
            audio().set_current_time(t);
        }
        self.time.set(t);
    }
    pub fn set_volume(&self, v: f64) {
        let v = v.clamp(0.0, 1.0);
        let a = audio();
        a.set_volume(v);
        if v != 0.0 {
            self.muted.set(false);
            a.set_muted(false);
        }
        self.volume.set(v);
    }
    pub fn toggle_mute(&self) {
        let a = audio();
        a.set_muted(!a.muted());
        self.muted.set(a.muted());
    }
    pub fn toggle_shuffle(&self) {
        let queue = self.queue.get_untracked();
        let index = self.index.get_untracked();
        let current = queue.get(index).cloned();
        if !self.shuffle.get_untracked() {
            let rest: Vec<QueueItem> = queue.iter().enumerate().filter(|(i, _)| *i != index).map(|(_, q)| q.clone()).collect();
            let mut q: Vec<QueueItem> = current.into_iter().collect();
            q.extend(shuffled(&rest));
            self.shuffle.set(true);
            self.unshuffled.set(Some(queue));
            self.index.set(0);
            self.set_queue(q);
        } else {
            // Restore the original order, plus anything that's in the queue but somehow not in it.
            let base = match self.unshuffled.get_untracked() {
                Some(u) => {
                    let mut b = u.clone();
                    b.extend(queue.iter().filter(|q| !u.iter().any(|x| x.qid == q.qid)).cloned());
                    b
                }
                None => queue,
            };
            let ni = current.and_then(|c| base.iter().position(|x| x.qid == c.qid)).unwrap_or(0);
            self.shuffle.set(false);
            self.unshuffled.set(None);
            self.index.set(ni);
            self.set_queue(base);
        }
    }
    pub fn cycle_repeat(&self) {
        self.repeat.set(match self.repeat.get_untracked() {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        });
    }

    pub fn update_track(&self, t: &Track) {
        self.queue.update(|q| {
            for item in q.iter_mut() {
                if item.track.as_ref().map(|x| x.id) == Some(t.id) {
                    item.track = Some(t.clone());
                }
            }
        });
    }

    /// Stops playback and empties the queue (on log out / switching accounts).
    pub fn reset(&self) {
        let _ = audio().pause();
        self.load(None, false, 0.0);
        self.unshuffled.set(None);
        self.index.set(0);
        self.time.set(0.0);
        self.duration.set(0.0);
        self.playing.set(false);
        self.context.set(None);
        self.error.set(None);
        self.set_queue(vec![]);
    }

    /// Removes deleted library songs from the queue (stopping playback if the current one is gone).
    pub fn drop_tracks(&self, ids: &[i64]) {
        let keep = |q: &QueueItem| !q.track.as_ref().map(|t| ids.contains(&t.id)).unwrap_or(false);
        let queue = self.queue.get_untracked();
        let index = self.index.get_untracked();
        let current = queue.get(index).cloned();
        let next: Vec<QueueItem> = queue.iter().filter(|q| keep(q)).cloned().collect();
        if next.len() == queue.len() {
            return;
        }
        self.unshuffled.update(|u| {
            if let Some(u) = u {
                u.retain(|q| keep(q));
            }
        });
        match current {
            Some(c) if !keep(&c) => {
                // The playing song was deleted: stop, and cue up whatever comes next without auto-playing.
                let _ = audio().pause();
                let removed_before = queue.iter().take(index).filter(|q| !keep(q)).count();
                let ni = index.saturating_sub(removed_before).min(next.len().saturating_sub(1));
                self.index.set(ni);
                self.playing.set(false);
                let item = next.get(ni).cloned();
                self.set_queue(next);
                self.load(item.as_ref(), false, 0.0);
            }
            Some(c) => {
                self.index.set(next.iter().position(|q| q.qid == c.qid).unwrap_or(0));
                self.set_queue(next);
            }
            None => self.set_queue(next),
        }
    }

    /// Picks songs to play after the queue ends: library songs not already in the queue, favoring the artists
    /// that were just playing. Library songs are files on the server, so they play even when YouTube is blocking streams.
    async fn autoplay_items(queue: &[QueueItem]) -> Result<Vec<QueueItem>, String> {
        let library = api::tracks(&TrackFilter::default()).await?;
        if library.is_empty() {
            return Ok(vec![]);
        }
        let in_queue: Vec<i64> = queue.iter().filter_map(|q| q.track.as_ref().map(|t| t.id)).collect();
        let recent: Vec<String> = queue.iter().rev().take(20).map(|q| q.artist().to_lowercase()).filter(|a| !a.is_empty()).collect();
        let mut pool: Vec<Track> = library.iter().filter(|t| !in_queue.contains(&t.id)).cloned().collect();
        // Everything was in the queue already: start over with the whole library, minus the song that just ended.
        if pool.is_empty() {
            let last = queue.last().and_then(|q| q.track.as_ref().map(|t| t.id));
            pool = library.iter().filter(|t| Some(t.id) != last).cloned().collect();
        }
        if pool.is_empty() {
            pool = library;
        }
        let liked: Vec<Track> = pool.iter().filter(|t| recent.contains(&t.artist.to_lowercase())).cloned().collect();
        let same: Vec<Track> = shuffled(&liked).into_iter().take(10).collect();
        let picked: Vec<i64> = same.iter().map(|t| t.id).collect();
        let others: Vec<Track> = pool.iter().filter(|t| !picked.contains(&t.id)).cloned().collect();
        let rest: Vec<Track> = shuffled(&others).into_iter().take(25 - same.len()).collect();
        let mut all = same;
        all.extend(rest);
        Ok(shuffled(&all).into_iter().map(from_track).collect())
    }

    /// Called when the last song in the queue ends or fails. Returns false if playback should stop.
    async fn continue_after_queue(&self) -> bool {
        if !self.autoplay.get_untracked() || AUTOPLAY_BUSY.with(|b| b.get()) {
            return false;
        }
        AUTOPLAY_BUSY.with(|b| b.set(true));
        let queue = self.queue.get_untracked();
        let gen = QUEUE_GEN.with(|g| g.get());
        let result = Self::autoplay_items(&queue).await;
        AUTOPLAY_BUSY.with(|b| b.set(false));
        let Ok(more) = result else { return false };
        // The user started something else while we were fetching.
        if QUEUE_GEN.with(|g| g.get()) != gen {
            return true;
        }
        if more.is_empty() {
            return false;
        }
        // Autoplay can run for hours: keep only the last 100 played songs so the queue (and what's saved of it) stays small.
        let trimmed = queue.len() > 400;
        let kept: Vec<QueueItem> = if trimmed { queue[queue.len() - 100..].to_vec() } else { queue };
        let index = kept.len();
        if !trimmed {
            self.unshuffled.update(|u| {
                if let Some(u) = u {
                    u.extend(more.iter().cloned());
                }
            });
        } else {
            self.unshuffled.set(None);
        }
        let first = more[0].clone();
        let mut q = kept;
        q.extend(more);
        self.index.set(index);
        self.context.set(None);
        self.set_queue(q);
        self.load(Some(&first), true, 0.0);
        true
    }

    fn wire_audio_events(&self) {
        let a = audio();
        let p = *self;
        let on = |name: &str, f: Box<dyn FnMut()>| {
            let cb = Closure::<dyn FnMut()>::new(f);
            let _ = a.add_event_listener_with_callback(name, cb.as_ref().unchecked_ref());
            cb.forget();
        };
        on("play", Box::new(move || p.playing.set(true)));
        on("pause", Box::new(move || p.playing.set(false)));
        on("waiting", Box::new(move || p.loading.set(true)));
        on("canplay", Box::new(move || p.loading.set(false)));
        on(
            "playing",
            Box::new(move || {
                p.loading.set(false);
                p.error.set(None);
                ERROR_STREAK.with(|s| s.set(0));
                let queue = p.queue.get_untracked();
                let index = p.index.get_untracked();
                // Look up the next streamed song's audio now so skipping to it is instant.
                if let Some(pv) = queue.get(index + 1).and_then(|q| q.preview.clone()) {
                    leptos::task::spawn_local(async move { api::warm_preview(&pv.url).await });
                }
                if let Some(cur) = queue.get(index) {
                    if let Some(t) = &cur.track {
                        let fresh = COUNTED_QID.with(|c| c.borrow().as_deref() != Some(cur.qid.as_str()));
                        if fresh {
                            COUNTED_QID.with(|c| *c.borrow_mut() = Some(cur.qid.clone()));
                            let id = t.id;
                            leptos::task::spawn_local(async move {
                                let _ = api::mark_played(id).await;
                            });
                        }
                    }
                }
            }),
        );
        on("timeupdate", Box::new(move || p.time.set(audio().current_time())));
        on(
            "durationchange",
            Box::new(move || {
                let d = audio().duration();
                if d.is_finite() {
                    p.duration.set(d);
                }
            }),
        );
        on(
            "progress",
            Box::new(move || {
                let b = audio().buffered();
                let n = b.length();
                if n > 0 {
                    if let Ok(end) = b.end(n - 1) {
                        p.buffered.set(end);
                    }
                }
            }),
        );
        on("ended", Box::new(move || p.next(true)));
        // A song that can't be played (deleted file, removed upload…) is skipped automatically,
        // but stop after a few in a row so a dead queue doesn't spin forever.
        on(
            "error",
            Box::new(move || {
                if audio().get_attribute("src").is_none() {
                    return;
                }
                p.loading.set(false);
                p.playing.set(false);
                p.error.set(Some("Could not play this track".into()));
                let queue = p.queue.get_untracked();
                let index = p.index.get_untracked();
                let repeat = p.repeat.get_untracked();
                // Skip past songs that can't play (YouTube bot checks, removed uploads) and keep going through the queue.
                let streak = ERROR_STREAK.with(|s| {
                    s.set(s.get() + 1);
                    s.get()
                });
                if streak > 10 {
                    return;
                }
                let failed = queue.get(index).map(|q| q.qid.clone());
                let last = index + 1 >= queue.len();
                if last && repeat != Repeat::All && !p.autoplay.get_untracked() {
                    return;
                }
                set_timeout(
                    move || {
                        // Only skip if the user hasn't picked something else meanwhile.
                        if p.current().map(|q| q.qid) != failed {
                            return;
                        }
                        if last && repeat != Repeat::All {
                            leptos::task::spawn_local(async move {
                                p.continue_after_queue().await;
                            });
                        } else {
                            p.next(false);
                        }
                    },
                    std::time::Duration::from_millis(1500),
                );
            }),
        );
    }

    /// Remember the queue and position across reloads (per device). Throttled: playback updates
    /// the state several times a second, and the queue can be long.
    fn wire_saving(&self) {
        let p = *self;
        let snapshot = move || {
            let mut queue = p.queue.get_untracked();
            queue.truncate(1000);
            util::store(
                "tuno-player",
                &Saved {
                    queue,
                    index: p.index.get_untracked(),
                    time: p.time.get_untracked(),
                    volume: p.volume.get_untracked(),
                    shuffle: p.shuffle.get_untracked(),
                    repeat: p.repeat.get_untracked(),
                    autoplay: p.autoplay.get_untracked(),
                    context: p.context.get_untracked(),
                },
            );
        };
        let pending = std::rc::Rc::new(Cell::new(false));
        let pend = pending.clone();
        Effect::new(move |_| {
            // Subscribe to everything that is saved.
            p.queue.track();
            p.index.track();
            p.time.track();
            p.volume.track();
            p.shuffle.track();
            p.repeat.track();
            p.autoplay.track();
            p.context.track();
            if pend.get() {
                return;
            }
            pend.set(true);
            let pend = pend.clone();
            set_timeout(
                move || {
                    pend.set(false);
                    snapshot();
                },
                std::time::Duration::from_millis(3000),
            );
        });
        let cb = Closure::<dyn FnMut()>::new(move || snapshot());
        let _ = util::window().add_event_listener_with_callback("pagehide", cb.as_ref().unchecked_ref());
        cb.forget();
    }
}

pub fn use_player() -> Player {
    expect_context::<Player>()
}
