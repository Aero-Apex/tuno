//! The server's live event stream, keeping cached data fresh. It is closed while the tab is in the background
//! (saves battery, data and a server connection) and everything is refreshed once on return.

use crate::{
    api::{Job, JobsReply},
    query::{invalidate, patch},
    store_ui::use_ui,
    util::{cleanup_local, document, listen},
};
use leptos::prelude::*;
use std::{cell::{Cell, RefCell}, collections::BTreeSet, rc::Rc};
use wasm_bindgen::{closure::Closure, JsCast};
use web_sys::EventSource;

/// A hidden tab drops its live connection after this long; the phone/PC isn't waiting for anything.
const HIDDEN_GRACE_MS: u64 = 60_000;

const REFRESH: [&str; 7] = ["jobs", "tracks", "home", "playlists", "playlist", "storage", "me"];

struct State {
    es: RefCell<Option<EventSource>>,
    handlers: RefCell<Vec<Closure<dyn FnMut(web_sys::MessageEvent)>>>,
    open_handler: RefCell<Option<Closure<dyn FnMut()>>>,
    pending: RefCell<BTreeSet<String>>,
    timer: Cell<Option<leptos::leptos_dom::helpers::TimeoutHandle>>,
    close_timer: Cell<Option<leptos::leptos_dom::helpers::TimeoutHandle>>,
}

pub fn use_server_events() {
    let ui = use_ui();
    let st = Rc::new(State {
        es: RefCell::new(None),
        handlers: RefCell::new(vec![]),
        open_handler: RefCell::new(None),
        pending: RefCell::new(BTreeSet::new()),
        timer: Cell::new(None),
        close_timer: Cell::new(None),
    });

    // Batch: during a big import songs finish every few seconds; refresh at most once a second.
    let queue_refresh = {
        let st = st.clone();
        Rc::new(move |keys: &[&str]| {
            for k in keys {
                st.pending.borrow_mut().insert((*k).to_string());
            }
            if st.timer.get().is_some() {
                return;
            }
            let st2 = st.clone();
            st.timer.set(set_timeout_with_handle(
                move || {
                    st2.timer.set(None);
                    let keys: Vec<String> = std::mem::take(&mut *st2.pending.borrow_mut()).into_iter().collect();
                    let refs: Vec<&str> = keys.iter().map(String::as_str).collect();
                    invalidate(&refs);
                },
                std::time::Duration::from_millis(1000),
            )
            .ok());
        })
    };

    let on_message = {
        let queue_refresh = queue_refresh.clone();
        move |e: web_sys::MessageEvent| {
            let Some(text) = e.data().as_string() else { return };
            let Ok(ev) = serde_json::from_str::<serde_json::Value>(&text) else { return };
            match ev.get("type").and_then(|t| t.as_str()).unwrap_or("") {
                "job" => {
                    let Some(job) = ev.get("job").and_then(|j| serde_json::from_value::<Job>(j.clone()).ok()) else { return };
                    let j2 = job.clone();
                    patch::<JobsReply>("jobs", "", move |old| match old.jobs.iter().position(|j| j.id == j2.id) {
                        Some(i) => old.jobs[i] = j2.clone(),
                        None => old.jobs.insert(0, j2.clone()),
                    });
                    if job.status == "done" || job.status == "error" {
                        queue_refresh(&["jobs"]);
                    }
                    // Playlist imports show failures on the Downloads page instead of a toast per song.
                    if job.status == "error" && job.playlist_id.is_none() {
                        let what = job.title.clone().or(job.url.clone()).unwrap_or_default();
                        ui.error(format!("Couldn't download “{what}”: {}", job.error.clone().unwrap_or_default()));
                    }
                }
                "jobs-cleared" => queue_refresh(&["jobs"]),
                "library" => queue_refresh(&["tracks", "home", "albums", "artists", "playlist", "search", "playlists", "storage", "me", "jobs"]),
                "playlists" => queue_refresh(&["playlists", "playlist"]),
                _ => {}
            }
        }
    };
    let on_message = Rc::new(RefCell::new(on_message));

    let open = {
        let (st, queue_refresh, on_message) = (st.clone(), queue_refresh.clone(), on_message.clone());
        Rc::new(move || {
            if st.es.borrow().is_some() {
                return;
            }
            let Ok(es) = EventSource::new("/api/events") else { return };
            let om = on_message.clone();
            let cb = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |e| (om.borrow_mut())(e));
            es.set_onmessage(Some(cb.as_ref().unchecked_ref()));
            st.handlers.borrow_mut().push(cb);
            // After the connection (re)opens we may have missed events: refresh once.
            let first = Rc::new(Cell::new(true));
            let qr = queue_refresh.clone();
            let ocb = Closure::<dyn FnMut()>::new(move || {
                if first.replace(false) {
                    return;
                }
                qr(&REFRESH);
            });
            es.set_onopen(Some(ocb.as_ref().unchecked_ref()));
            *st.open_handler.borrow_mut() = Some(ocb);
            *st.es.borrow_mut() = Some(es);
        })
    };
    let close = {
        let st = st.clone();
        Rc::new(move || {
            if let Some(es) = st.es.borrow_mut().take() {
                es.close();
            }
            st.handlers.borrow_mut().clear();
            *st.open_handler.borrow_mut() = None;
        })
    };

    open();
    {
        let (st, open, close, queue_refresh) = (st.clone(), open.clone(), close.clone(), queue_refresh.clone());
        listen::<web_sys::Event>(document().as_ref(), "visibilitychange", move |_| {
            if document().hidden() {
                let close = close.clone();
                st.close_timer.set(set_timeout_with_handle(move || close(), std::time::Duration::from_millis(HIDDEN_GRACE_MS)).ok());
            } else {
                if let Some(h) = st.close_timer.take() {
                    h.clear();
                }
                if st.es.borrow().is_none() {
                    open();
                    queue_refresh(&REFRESH);
                }
            }
        });
    }
    cleanup_local(move || {
        close();
        if let Some(h) = st.timer.take() {
            h.clear();
        }
        if let Some(h) = st.close_timer.take() {
            h.clear();
        }
    });
}
