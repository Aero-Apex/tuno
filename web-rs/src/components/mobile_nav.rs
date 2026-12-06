use crate::{
    actions::navigate,
    api::api,
    icons::{HomeIcon, Icon, LibraryIcon, SearchIcon},
    store_ui::use_ui,
};
use leptos::{portal::Portal, prelude::*, task::spawn_local};
use leptos_router::{components::A, hooks::use_location};

use super::sidebar::is_active;

/// Spotify's bottom tab bar on phones: Home, Search, Your Library and Create.
#[component]
pub fn MobileNav() -> impl IntoView {
    let location = use_location();
    let creating = RwSignal::new(false);
    let item = "flex flex-1 flex-col items-center gap-1 pb-2 pt-2.5 text-[10px] tracking-wide";
    let active = move |to: &'static str, end: bool| Signal::derive(move || is_active(&location.pathname.get(), to, end));
    let (home, search, library) = (active("/", true), active("/search", false), active("/library", false));
    let cls = move |a: Signal<bool>| move || format!("{item} {}", if a.get() { "text-text" } else { "text-muted" });
    view! {
        <nav class="safe-bottom flex md:hidden">
            <A href="/" attr:class=cls(home)><HomeIcon filled=home class="h-6 w-6" />"Home"</A>
            <A href="/search" attr:class=cls(search)><SearchIcon filled=search class="h-6 w-6" />"Search"</A>
            <A href="/library" attr:class=cls(library)><LibraryIcon filled=library class="h-6 w-6" />"Your Library"</A>
            <button on:click=move |_| creating.set(true) class=format!("{item} text-muted")><Icon name="Plus" class="h-6 w-6" />"Create"</button>
        </nav>
        <Show when=move || creating.get()><CreateSheet on_close=move || creating.set(false) /></Show>
    }
}

#[component]
fn CreateSheet(#[prop(into)] on_close: Callback<()>) -> impl IntoView {
    let ui = use_ui();
    let option = move |icon: &'static str, title: &'static str, body: &'static str, on_click: Callback<()>| {
        view! {
            <button
                on:click=move |_| { on_close.run(()); on_click.run(()); }
                class="flex w-full items-center gap-4 px-4 py-3 text-left active:bg-text/10"
            >
                <span class="flex h-14 w-14 shrink-0 items-center justify-center rounded-full bg-text/10"><Icon name=icon class="h-6 w-6" /></span>
                <span class="min-w-0">
                    <span class="block font-bold">{title}</span>
                    <span class="block text-sm text-muted">{body}</span>
                </span>
            </button>
        }
    };
    view! {
        <Portal>
            <div class="fixed inset-0 z-[90] flex animate-fade-in flex-col justify-end bg-black/70 md:hidden" on:click=move |_| on_close.run(())>
                <div class="safe-bottom rounded-t-xl bg-[#282828] pb-4 pt-2" on:click=move |e| e.stop_propagation()>
                    <div class="mx-auto mb-3 h-1 w-10 rounded-full bg-text/30"></div>
                    {option("ListMusic", "Playlist", "Build a playlist with songs from your library", Callback::new(move |_| {
                        spawn_local(async move {
                            match api::create_playlist("New playlist", &[]).await {
                                Ok(p) => { crate::query::invalidate(&["playlists"]); navigate(&format!("/playlist/{}", p.id)); }
                                Err(e) => ui.error(e),
                            }
                        });
                    }))}
                    {option("Bot", "Ask the assistant", "Playlists and downloads, with your approval", Callback::new(move |_| navigate("/assistant")))}
                    {option("Link2", "Download from link", "Paste a link from YouTube, SoundCloud, Spotify…", Callback::new(move |_| ui.open_import("", None)))}
                </div>
            </div>
        </Portal>
    }
}
