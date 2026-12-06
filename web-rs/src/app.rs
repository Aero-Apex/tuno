use crate::{
    actions::{set_navigator, use_actions},
    auth::{use_auth, AuthStatus},
    components::{
        dialogs::{ConfirmDialog, EditTrackDialog, ImportDialog, Toasts},
        mobile_nav::MobileNav,
        now_playing::NowPlaying,
        now_playing_view::RightPanelView,
        player_bar::PlayerBar,
        sidebar::{LibraryResizer, Sidebar},
        topbar::{focus_search, TopBar},
        whats_new::WhatsNew,
    },
    events::use_server_events,
    pages::{
        assistant::AssistantPage,
        collection::{AlbumPage, ArtistPage},
        downloads::DownloadsPage,
        home::HomePage,
        library::{LibraryPage, LikedPage},
        login::LoginPage,
        playlist::PlaylistPage,
        search::SearchPage,
        settings::SettingsPage,
    },
    player::use_player,
    query,
    store_ui::{use_ui, RightPanel},
    theme::use_theme,
    util::{in_text_field, is_url},
};
use leptos::{ev, html, prelude::*, task::spawn_local};
use leptos_router::{
    components::{Route, Routes},
    hooks::{use_location, use_navigate},
    path, NavigateOptions,
};

/// Shows the login screen until someone signs in; each account gets a fresh app (own data, queue and theme).
#[component]
pub fn AuthGate() -> impl IntoView {
    let auth = use_auth();
    let player = use_player();
    // Plain functions (actions) change page through this.
    let navigate = use_navigate();
    set_navigator(move |to, replace| navigate(to, NavigateOptions { replace, ..Default::default() }));

    spawn_local(async move { auth.check().await });

    let uid = Memo::new(move |_| auth.user.with(|u| u.as_ref().map(|u| u.id)));
    Effect::new(move |last: Option<Option<i64>>| {
        let id = uid.get();
        // Switching or leaving an account: drop everything cached from the previous one.
        if matches!(last, Some(Some(_))) && last != Some(id) {
            query::clear();
            player.reset();
        }
        id
    });

    move || match (auth.status.get(), uid.get()) {
        (AuthStatus::Loading, _) => view! { <div class="h-full bg-bg"></div> }.into_any(),
        (AuthStatus::SignedIn, Some(_)) => view! { <App /> }.into_any(),
        _ => view! { <LoginPage /> }.into_any(),
    }
}

fn use_keyboard_shortcuts() {
    let actions = use_actions();
    let (p, ui) = (use_player(), use_ui());
    let h1 = window_event_listener(ev::keydown, move |e| {
        if in_text_field(&e, true) || e.meta_key() || e.ctrl_key() || e.alt_key() {
            return;
        }
        match e.key().as_str() {
            " " => {
                e.prevent_default();
                p.toggle();
            }
            "ArrowRight" => {
                if e.shift_key() {
                    p.next(false)
                } else {
                    p.seek((p.time.get_untracked() + 5.0).min(p.duration.get_untracked()))
                }
            }
            "ArrowLeft" => {
                if e.shift_key() {
                    p.prev()
                } else {
                    p.seek((p.time.get_untracked() - 5.0).max(0.0))
                }
            }
            "ArrowUp" => {
                e.prevent_default();
                p.set_volume(p.volume.get_untracked() + 0.05);
            }
            "ArrowDown" => {
                e.prevent_default();
                p.set_volume(p.volume.get_untracked() - 0.05);
            }
            "m" => p.toggle_mute(),
            "s" => p.toggle_shuffle(),
            "r" => p.cycle_repeat(),
            "l" => {
                if let Some(t) = p.current().and_then(|c| c.track) {
                    actions.toggle_like(&t);
                }
            }
            "q" => ui.toggle_queue(),
            "f" => ui.now_playing_open.update(|v| *v = !*v),
            "/" => {
                e.prevent_default();
                focus_search();
            }
            _ => {}
        }
    });
    // Pasting a link anywhere (outside a text field) opens the download dialog.
    let h2 = window_event_listener(ev::paste, move |e| {
        if in_text_field(&e, false) {
            return;
        }
        let text = e.clipboard_data().and_then(|d| d.get_data("text").ok()).unwrap_or_default();
        let text = text.trim();
        if !text.is_empty() && is_url(text) {
            ui.open_import(text, None);
        }
    });
    on_cleanup(move || {
        h1.remove();
        h2.remove();
    });
}

/// Tells the Windows or Mac app what's playing, so Discord can show it. Sends only when the song or the play state
/// changes, or when playback jumps (a seek), not on every progress tick.
fn use_now_playing_bridge() {
    let Some(app) = crate::util::desktop_app() else { return };
    let p = use_player();
    let last = std::rc::Rc::new(std::cell::RefCell::new((String::new(), 0.0f64, 0.0f64)));
    Effect::new(move |_| {
        let qid = p.queue.with(|q| q.get(p.index.get()).map(|i| i.qid.clone()).unwrap_or_default());
        let (playing, time, duration) = (p.playing.get(), p.time.get(), p.duration.get());
        let key = format!("{qid}|{playing}");
        let now = crate::util::now_ms();
        let mut l = last.borrow_mut();
        let expected = l.2 + if playing { (now - l.1) / 1000.0 } else { 0.0 };
        let jumped = (time - expected).abs() > 3.0;
        if key == l.0 && !jumped {
            return;
        }
        *l = (key, now, time);
        let cur = p.current();
        crate::util::bridge_post(
            &app,
            &serde_json::json!({
                "type": "now-playing",
                "title": cur.as_ref().map(|c| c.title()).unwrap_or_default(),
                "artist": cur.as_ref().map(|c| c.artist()).unwrap_or_default(),
                "playing": playing && cur.is_some(),
                "position": time,
                "duration": if duration > 0.0 { duration } else { cur.as_ref().and_then(|c| c.duration()).unwrap_or(0.0) },
            }),
        );
    });
}

/// The Now Playing view or queue on the right, with the same gap as between the other panels.
#[component]
fn RightPanelSlot() -> impl IntoView {
    let ui = use_ui();
    let p = use_player();
    let show = Memo::new(move |_| match ui.right_panel.get() {
        Some(RightPanel::Queue) => true,
        Some(RightPanel::NowPlaying) => p.queue.with(|q| !q.is_empty()),
        None => false,
    });
    view! { <Show when=move || show.get()><div class="w-2 shrink-0 max-lg:hidden"></div><RightPanelView /></Show> }
}

#[component]
pub fn App() -> impl IntoView {
    let theme = use_theme();
    let location = use_location();
    let main = NodeRef::<html::Main>::new();
    use_server_events();
    use_keyboard_shortcuts();
    use_now_playing_bridge();
    spawn_local(async move { theme.load_from_server().await });

    Effect::new(move |_| {
        location.pathname.track();
        if let Some(m) = main.get_untracked() {
            m.set_scroll_top(0);
        }
    });

    let t = theme.theme;
    let floating = move || t.with(|t| t.player == "floating");
    let right = move || t.with(|t| t.sidebar == "right");

    view! {
        <div class="relative flex h-full flex-col bg-surface">
            <WhatsNew />
            {move || {
                let (img, blur, dim) = t.with(|t| (t.bg_image.clone(), t.bg_blur, t.bg_dim));
                (!img.is_empty()).then(|| view! {
                    <div class="pointer-events-none fixed inset-0 -z-0" aria-hidden="true">
                        <img src=img alt="" class="h-full w-full scale-110 object-cover" style=format!("filter: blur({blur}px)") />
                        <div class="absolute inset-0 bg-black" style=format!("opacity: {}", dim / 100.0)></div>
                    </div>
                })
            }}

            <div class="relative z-10"><TopBar /></div>
            <div class=move || format!("relative flex min-h-0 flex-1 md:px-2 {}", if right() { "flex-row-reverse" } else { "" })>
                <div class="hidden md:block"><Sidebar /></div>
                <div class="hidden md:block"><LibraryResizer /></div>
                <main id="main-view" node_ref=main class="panel relative min-w-0 flex-1 overflow-y-auto overflow-x-hidden max-md:rounded-none max-md:bg-bg">
                    <Routes fallback=|| view! { <HomePage /> }>
                        <Route path=path!("/") view=HomePage />
                        <Route path=path!("/search") view=SearchPage />
                        <Route path=path!("/library") view=LibraryPage />
                        <Route path=path!("/liked") view=LikedPage />
                        <Route path=path!("/playlist/:id") view=PlaylistPage />
                        <Route path=path!("/album/:name") view=AlbumPage />
                        <Route path=path!("/artist/:name") view=ArtistPage />
                        <Route path=path!("/downloads") view=DownloadsPage />
                        <Route path=path!("/assistant") view=AssistantPage />
                        <Route path=path!("/settings") view=SettingsPage />
                    </Routes>
                    // Room for the floating mini player and tab bar on phones.
                    <div class="h-[calc(136px+env(safe-area-inset-bottom))] md:hidden"></div>
                </main>
                <RightPanelSlot />
            </div>

            // On phones the mini player and tab bar float over the page with a fade to black behind them.
            <div class="max-md:pointer-events-none max-md:absolute max-md:inset-x-0 max-md:bottom-0 max-md:z-40 max-md:bg-[linear-gradient(transparent_0,rgb(0_0_0/0.8)_30%,rgb(0_0_0/0.96)_55%,#000_100%)] max-md:pt-6">
                <div class=move || format!("relative z-40 max-md:pointer-events-auto {}", if floating() { "md:mx-4 md:mb-4 md:rounded-xl md:bg-elevated/95 md:shadow-2xl md:backdrop-blur" } else { "md:bg-surface" })>
                    <PlayerBar />
                </div>
                <div class="relative z-40 max-md:pointer-events-auto"><MobileNav /></div>
            </div>

            <NowPlaying />
            <ImportDialog />
            <EditTrackDialog />
            <ConfirmDialog />
            <Toasts />
        </div>
    }
}
