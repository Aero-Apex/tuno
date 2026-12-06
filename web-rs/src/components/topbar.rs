use crate::{
    actions::{go_back, go_forward, navigate, navigate_replace},
    components::{
        account::AccountButton,
        menu::{Menu, MenuHandle, MenuItem},
        sidebar::use_active_jobs,
    },
    icons::{BrowseIcon, HomeIcon, Icon, LogoMark, SearchIcon},
    store_ui::use_ui,
    util::{self, is_url},
};
use leptos::{html, prelude::*};
use leptos_router::hooks::{use_location, use_query_map};
use wasm_bindgen::JsCast;

fn encode(s: &str) -> String {
    String::from(js_sys::encode_uri_component(s))
}

/// "What do you want to play?": searches as you type once you're on the search page, and a pasted link turns into a
/// Download button.
#[component]
pub fn SearchBox(#[prop(optional)] page: bool) -> impl IntoView {
    let ui = use_ui();
    let location = use_location();
    let params = use_query_map();
    let on_search = Memo::new(move |_| location.pathname.get() == "/search");
    let q = RwSignal::new(String::new());
    let input = NodeRef::<html::Input>::new();

    Effect::new(move |_| {
        let v = if on_search.get() { params.get().get("q").unwrap_or_default() } else { String::new() };
        q.set(v);
    });

    let h = window_event_listener_untyped("tuno:focus-search", move |_| {
        if let Some(i) = input.get_untracked() {
            let _ = i.focus();
        }
    });
    on_cleanup(move || h.remove());

    // Search as you type (debounced) once you're on the search page.
    Effect::new(move |prev: Option<Option<leptos::leptos_dom::helpers::TimeoutHandle>>| {
        if let Some(Some(h)) = prev {
            h.clear();
        }
        let (text, searching) = (q.get(), on_search.get_untracked());
        if !searching || is_url(&text) {
            return None;
        }
        set_timeout_with_handle(
            move || {
                let p = params.get_untracked();
                if p.get("q").unwrap_or_default() == text.trim() {
                    return;
                }
                // Keep the selected tab (YouTube, SoundCloud…) while typing.
                let tab = p.get("tab");
                let t = text.trim();
                navigate_replace(&if t.is_empty() { "/search".to_string() } else { format!("/search?q={}{}", encode(t), tab.map(|t| format!("&tab={t}")).unwrap_or_default()) });
            },
            std::time::Duration::from_millis(450),
        )
        .ok()
    });

    let submit = move || {
        let v = q.get_untracked().trim().to_string();
        if v.is_empty() {
            return;
        }
        if is_url(&v) {
            ui.open_import(&v, None);
            q.set(String::new());
            return;
        }
        navigate(&format!("/search?q={}", encode(&v)));
    };

    let link = move || is_url(&q.get());
    view! {
        <form on:submit=move |e| { e.prevent_default(); submit(); } class=format!("group relative w-full {}", if page { "" } else { "max-w-[474px]" }) role="search">
            {move || if link() {
                view! { <Icon name="Link2" class=format!("pointer-events-none absolute top-1/2 -translate-y-1/2 text-accent {}", if page { "left-3 h-5 w-5" } else { "left-3 h-6 w-6" }) /> }.into_any()
            } else {
                view! { <SearchIcon class=if page { "pointer-events-none absolute top-1/2 -translate-y-1/2 left-3 h-5 w-5 text-bg" } else { "pointer-events-none absolute top-1/2 -translate-y-1/2 left-3 h-6 w-6 text-muted group-focus-within:text-text group-hover:text-text" } /> }.into_any()
            }}
            <input
                node_ref=input
                prop:value=move || q.get()
                on:input=move |e| q.set(event_target_value(&e))
                on:focus=move |_| { if !page && !on_search.get_untracked() && q.get_untracked().is_empty() { navigate("/search"); } }
                placeholder=if page { "What do you want to listen to?" } else { "What do you want to play?" }
                aria-label="Search"
                class=move || if page {
                    format!("h-12 w-full rounded-md bg-text pl-11 text-base font-medium text-bg outline-none placeholder:text-bg/60 {}", if link() { "pr-28" } else if !q.get().is_empty() { "pr-12" } else { "pr-3" })
                } else {
                    format!("h-12 w-full rounded-full bg-elevated pl-12 text-base text-text outline-none ring-text placeholder:text-muted hover:bg-[#2a2a2a] hover:ring-1 hover:ring-text/20 focus:ring-2 focus:ring-text {}", if link() { "pr-36" } else if !q.get().is_empty() { "pr-24" } else { "pr-16" })
                }
            />
            <div class="absolute right-2 top-1/2 flex -translate-y-1/2 items-center gap-1">
                <Show when=move || !q.get().is_empty()>
                    <button type="button" on:click=move |_| q.set(String::new()) class=format!("rounded-full p-1.5 {}", if page { "text-bg" } else { "text-muted hover:text-text" }) aria-label="Clear search">
                        <Icon name="X" class="h-5 w-5" />
                    </button>
                </Show>
                {move || if link() {
                    view! { <button type="submit" class="rounded-full bg-accent px-3 py-1.5 text-xs font-bold text-on-accent">"Download"</button> }.into_any()
                } else if !page {
                    view! {
                        <span class="flex items-center border-l border-muted/60 pl-1">
                            <button type="button" on:click=move |_| navigate("/search") class="p-1.5 pl-2 text-muted transition-transform hover:scale-105 hover:text-text" title="Browse" aria-label="Browse">
                                <BrowseIcon class="h-6 w-6" filled=Signal::derive(move || on_search.get() && params.get().get("q").unwrap_or_default().is_empty()) />
                            </button>
                        </span>
                    }.into_any()
                } else { ().into_any() }}
            </div>
        </form>
    }
}

/// The bar across the top of the window on desktop: menu, back/forward, home, search, downloads and your account.
#[component]
pub fn TopBar() -> impl IntoView {
    let ui = use_ui();
    let location = use_location();
    let active = use_active_jobs();
    let menu = MenuHandle::new();
    let home = Signal::derive(move || location.pathname.get() == "/");
    let path = move || location.pathname.get();

    view! {
        <header class="hidden h-16 shrink-0 items-center gap-2 px-2 md:flex">
            <div class="flex flex-1 items-center gap-1 pl-2">
                <LogoMark class="mr-3 h-8 w-8" />
                <button on:click=move |e| menu.open(&e) class="icon-btn" title="Menu" aria-label="Menu"><Icon name="MoreHorizontal" class="h-6 w-6" /></button>
                <button on:click=move |_| go_back() class="icon-btn" title="Go back" aria-label="Go back"><Icon name="ChevronLeft" class="h-6 w-6" /></button>
                <button on:click=move |_| go_forward() class="icon-btn" title="Go forward" aria-label="Go forward"><Icon name="ChevronRight" class="h-6 w-6" /></button>
            </div>
            <div class="flex w-full max-w-[546px] shrink items-center gap-2">
                <button
                    on:click=move |_| navigate("/")
                    class=move || format!("flex h-12 w-12 shrink-0 items-center justify-center rounded-full bg-elevated transition-transform hover:scale-105 {}", if home.get() { "text-text" } else { "text-muted hover:text-text" })
                    title="Home" aria-label="Home"
                >
                    <HomeIcon filled=home class="h-6 w-6" />
                </button>
                <SearchBox />
            </div>
            <div class="flex flex-1 items-center justify-end gap-1">
                <button
                    on:click=move |_| navigate("/assistant")
                    class=move || format!("flex shrink-0 items-center gap-1.5 whitespace-nowrap rounded-full px-3 py-1.5 text-sm font-bold transition-transform hover:scale-105 {}", if path() == "/assistant" { "bg-text text-bg" } else { "text-muted hover:text-text" })
                    title="Assistant" aria-label="Assistant"
                >
                    <Icon name="Bot" class="h-4 w-4" />" "<span class="hidden lg:inline">"Assistant"</span>
                </button>
                <button on:click=move |_| ui.open_import("", None) class="hidden shrink-0 items-center gap-1.5 whitespace-nowrap rounded-full px-3 py-1 text-sm font-bold text-muted transition-transform hover:scale-105 hover:text-text lg:flex" title="Download from link">
                    <Icon name="Link2" class="h-4 w-4" />" Add from link"
                </button>
                <button on:click=move |_| navigate("/downloads") class=move || format!("icon-btn relative {}", if path() == "/downloads" { "text-text" } else { "" }) title="Downloads" aria-label="Downloads">
                    {move || if active.get() > 0 { view! { <Icon name="Loader2" class="h-5 w-5 animate-spin text-accent" /> }.into_any() } else { view! { <Icon name="Download" class="h-5 w-5" /> }.into_any() }}
                    {move || (active.get() > 0).then(|| view! { <span class="absolute -right-0.5 -top-0.5 min-w-[18px] rounded-full bg-accent px-1 text-center text-[11px] font-bold leading-[18px] text-on-accent">{active.get()}</span> })}
                </button>
                <AccountButton ring=true class="ml-1" />
            </div>
            <Show when=move || menu.is_open()>
                <Menu handle=menu items=vec![
                    MenuItem::new("Download from link", Some("Link2"), move || ui.open_import("", None)),
                    MenuItem::new("Assistant", Some("Bot"), || navigate("/assistant")),
                    MenuItem::new("Downloads", Some("Download"), || navigate("/downloads")),
                    MenuItem::new("Your Library", None, || navigate("/library")),
                    MenuItem::new("Liked Songs", None, || navigate("/liked")),
                    MenuItem::divider(),
                    MenuItem::new("Settings", None, || navigate("/settings")),
                    MenuItem::new("Keyboard shortcuts", None, || navigate("/settings?tab=shortcuts")),
                    MenuItem::new("Reload", None, || { let _ = util::window().location().reload(); }),
                ] />
            </Show>
        </header>
    }
}

/// Focus the search box from anywhere (the "/" shortcut).
pub fn focus_search() {
    if let Ok(e) = web_sys::Event::new("tuno:focus-search") {
        let _ = util::window().dispatch_event(&e);
    }
    let _ = wasm_bindgen::JsValue::NULL.is_null();
    let _: Option<&web_sys::EventTarget> = None::<&web_sys::EventTarget>.map(|t| t.unchecked_ref());
}
