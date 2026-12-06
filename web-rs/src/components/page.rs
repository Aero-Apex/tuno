use crate::{
    color::{use_cover_color, use_header_tint},
    components::{account::AccountButton, cover::Cover},
    actions::go_back,
    icons::Icon,
    theme::use_theme,
    util::{self, listen},
};
use leptos::{html, prelude::*};
use leptos_router::components::A;
use wasm_bindgen::JsCast;

/// The bar pinned to the top of the page: clear over the page's header, then filled with the header's color once you
/// scroll, showing the title (and a play button) after the big header has gone by. On phones it also holds the back
/// button or your avatar.
#[component]
pub fn PageBar(
    #[prop(into, optional)] title: Signal<String>,
    #[prop(into, optional)] on_play: Option<Callback<()>>,
    #[prop(into, optional)] playing: Signal<bool>,
    #[prop(optional)] avatar: bool,
    #[prop(optional)] back: Option<bool>,
    /// Fill as soon as the page scrolls at all, without waiting for a header to pass.
    #[prop(optional)] solid: bool,
    #[prop(optional)] children: Option<Children>,
) -> impl IntoView {
    let back = back.unwrap_or(!avatar);
    let tint = use_header_tint();
    let node = NodeRef::<html::Div>::new();
    let show_title = RwSignal::new(false);

    // Follows the page's scroll without re-rendering on every frame: the fill fades in as you scroll, and the title shows
    // once the page's own big title has gone under the bar.
    Effect::new(move |_| {
        let (Some(el), Some(main)) = (node.get(), util::document().get_element_by_id("main-view")) else { return };
        let has_title = !title.get_untracked().is_empty();
        let update = {
            let main = main.clone();
            move || {
                let t = main.scroll_top() as f64;
                let fill = if solid { t / 48.0 } else { (t - 40.0) / 180.0 }.clamp(0.0, 1.0);
                let _ = web_sys::HtmlElement::style(&el).set_property("--fill", &fill.to_string());
                if !has_title {
                    return;
                }
                let shown = match main.query_selector("h1").ok().flatten() {
                    Some(h1) => h1.get_bounding_client_rect().bottom() < main.get_bounding_client_rect().top() + 64.0,
                    None => t > 260.0,
                };
                let _ = show_title.try_set(shown);
            }
        };
        update();
        let u2 = update.clone();
        listen::<web_sys::Event>(&main, "scroll", move |_| u2());
    });

    view! {
        <div node_ref=node class="sticky top-0 z-30 -mb-16 flex h-16 items-center gap-2 px-4 md:px-6">
            <div
                class="absolute inset-0 -z-10"
                style=move || format!(
                    "opacity:var(--fill, 0);background:{}",
                    tint.get().map(|t| format!("color-mix(in srgb, {t} 45%, rgb(var(--c-bg)))")).unwrap_or_else(|| "rgb(var(--c-bg))".into())
                )
            ></div>
            {back.then(|| view! { <button on:click=move |_| go_back() class="-ml-2 rounded-full p-1.5 text-text md:hidden" aria-label="Back"><Icon name="ChevronLeft" class="h-7 w-7" /></button> })}
            {avatar.then(|| view! { <AccountButton class="mr-1 md:hidden" /> })}
            <Show when=move || !title.get().is_empty()>
                <div class=move || format!("flex min-w-0 items-center gap-3 transition-opacity duration-300 {}", if show_title.get() { "opacity-100" } else { "pointer-events-none opacity-0" })>
                    {on_play.map(|f| view! { <PlayButton size="sm" playing=playing on_click=f class="max-md:hidden" /> })}
                    <span class="truncate text-base font-bold md:text-2xl">{move || title.get()}</span>
                </div>
            </Show>
            {children.map(|c| c())}
        </div>
    }
}

#[component]
pub fn Page(
    children: Children,
    #[prop(into, default = String::new())] class: String,
    #[prop(optional, into)] bar: Option<ViewFn>,
) -> impl IntoView {
    let tint = use_header_tint();
    tint.set(None);
    view! {
        <div class="animate-fade-in">
            {match bar { Some(b) => b.run().into_any(), None => view! { <PageBar /> }.into_any() }}
            <div class=format!("px-4 pb-10 pt-16 md:px-6 {class}")>{children()}</div>
        </div>
    }
}

/// The color a header is washed in, from its cover (or the given fallback).
pub fn use_header_color(cover: Signal<Option<String>>, fallback: Signal<Option<String>>) -> Signal<Option<String>> {
    let theme = use_theme();
    let extracted = use_cover_color(Signal::derive(move || if theme.theme.get().dynamic_color { cover.get() } else { None }));
    Signal::derive(move || {
        let t = theme.theme.get();
        if !t.gradient_headers {
            return None;
        }
        (if t.dynamic_color { extracted.get() } else { None }).or_else(|| fallback.get())
    })
}

/// Big header with the cover's color fading into the page, like an album page.
#[component]
pub fn GradientHeader(
    #[prop(into, optional)] cover: Signal<Option<String>>,
    #[prop(into, optional)] mosaic: Signal<Vec<String>>,
    #[prop(optional, into)] cover_node: Option<ViewFn>,
    #[prop(optional)] round: bool,
    #[prop(into)] kicker: String,
    #[prop(into)] title: Signal<String>,
    #[prop(optional, into)] meta: Option<ViewFn>,
    #[prop(optional, into)] description: Option<ViewFn>,
    /// Fallback tint when the cover has no readable color.
    #[prop(into, optional)] color: Signal<Option<String>>,
) -> impl IntoView {
    let header_tint = use_header_tint();
    let cover_or_first = Signal::derive(move || cover.get().or_else(|| mosaic.get().first().cloned()));
    let tint = use_header_color(cover_or_first, color);
    Effect::new(move |_| header_tint.set(tint.get()));
    on_cleanup(move || header_tint.set(None));

    // Like Spotify, the title shrinks with the room it has (cqw = % of the text column's width) rather than being cut off.
    let fit = move || {
        let n = title.get().chars().count();
        if n > 40 { "clamp(1.75rem, 9cqw, 3rem)" } else if n > 16 { "clamp(2rem, 14cqw, 4.5rem)" } else { "clamp(2rem, 18cqw, 6rem)" }
    };
    view! {
        <div
            class="relative px-4 pb-6 pt-16 md:px-6 md:pt-[84px]"
            style=move || format!("background: linear-gradient(transparent 0, rgb(0 0 0 / 0.5) 100%), {}", tint.get().unwrap_or_else(|| "rgb(var(--c-elevated))".into()))
        >
            <div class="flex flex-col gap-5 md:flex-row md:items-end md:gap-6">
                <div class="self-center md:self-auto">
                    {match cover_node {
                        Some(n) => n.run().into_any(),
                        None => view! { <Cover src=cover mosaic=mosaic round=round class="h-56 w-56 shrink-0 shadow-[0_4px_60px_rgb(0_0_0/0.5)] md:h-[232px] md:w-[232px]" /> }.into_any(),
                    }}
                </div>
                <div class="min-w-0 flex-1 [container-type:inline-size]">
                    <div class="hidden text-sm font-medium md:block">{kicker}</div>
                    <h1
                        class="mt-1 line-clamp-3 break-words text-2xl font-extrabold leading-tight tracking-tight md:mb-3 md:mt-2 md:text-[length:var(--fit)] md:leading-[1.05]"
                        style=move || format!("--fit:{}", fit())
                    >{move || title.get()}</h1>
                    {description.map(|d| view! { <div class="mt-2 line-clamp-2 text-sm text-text/70">{d.run()}</div> })}
                    {meta.map(|m| view! { <div class="mt-2 flex flex-wrap items-center gap-x-1 text-sm text-text/90">{m.run()}</div> })}
                </div>
            </div>
        </div>
    }
}

/// The row under a header (play button, shuffle, more…) that carries the header's color down into the page.
#[component]
pub fn ActionBar(children: Children, #[prop(into, optional)] tint: Signal<Option<String>>) -> impl IntoView {
    view! {
        <div class="relative">
            <div
                class="absolute inset-x-0 top-0 h-60"
                style=move || format!("background: linear-gradient(rgb(0 0 0 / 0.6) 0, rgb(var(--c-bg)) 100%), {}", tint.get().unwrap_or_else(|| "rgb(var(--c-elevated))".into()))
            ></div>
            <div class="relative flex items-center gap-6 px-4 py-6 md:px-6">{children()}</div>
        </div>
    }
}

#[component]
pub fn PlayButton(
    #[prop(into, optional)] playing: Signal<bool>,
    #[prop(into)] on_click: Callback<()>,
    #[prop(default = "lg")] size: &'static str,
    #[prop(into, optional)] class: Signal<String>,
) -> impl IntoView {
    let sz = match size {
        "lg" => "h-14 w-14 [&_svg]:h-6 [&_svg]:w-6",
        _ => "h-12 w-12 [&_svg]:h-5 [&_svg]:w-5",
    };
    view! {
        <button
            on:click=move |e| { e.prevent_default(); e.stop_propagation(); on_click.run(()); }
            class=move || format!("flex {sz} shrink-0 items-center justify-center rounded-full bg-accent text-on-accent transition-transform hover:scale-105 hover:brightness-110 active:scale-95 {}", class.get())
            aria-label=move || if playing.get() { "Pause" } else { "Play" }
        >
            {move || if playing.get() { view! { <Icon name="Pause" fill=true class="" /> }.into_any() } else { view! { <Icon name="Play" fill=true class="translate-x-px" /> }.into_any() }}
        </button>
    }
}

#[component]
pub fn Shelf(#[prop(into)] title: String, #[prop(into, optional)] kicker: String, #[prop(into, optional)] to: Option<String>, children: Children) -> impl IntoView {
    let node = NodeRef::<html::Div>::new();
    let edges = RwSignal::new((true, false));
    let update = move || {
        if let Some(el) = node.get_untracked() {
            let (l, w, c) = (el.scroll_left() as f64, el.scroll_width() as f64, el.client_width() as f64);
            edges.set((l < 4.0, l + c >= w - 4.0));
        }
    };
    Effect::new(move |_| {
        node.track();
        update();
    });
    let scroll = move |dir: f64| {
        if let Some(el) = node.get_untracked() {
            let opts = web_sys::ScrollToOptions::new();
            opts.set_left(dir * el.client_width() as f64 * 0.8);
            opts.set_behavior(web_sys::ScrollBehavior::Smooth);
            el.scroll_by_with_scroll_to_options(&opts);
        }
    };
    let to2 = to.clone();
    view! {
        <section class="mb-6 md:mb-8">
            <div class="mb-1 flex items-end justify-between gap-4">
                <div class="min-w-0">
                    {(!kicker.is_empty()).then(|| view! { <div class="text-sm text-muted">{kicker}</div> })}
                    <h2 class="truncate text-[22px] font-bold tracking-tight md:text-2xl">
                        {match to { Some(t) => view! { <A href=t attr:class="hover:underline">{title}</A> }.into_any(), None => title.into_any() }}
                    </h2>
                </div>
                <div class="flex shrink-0 items-center gap-1">
                    {to2.map(|t| view! { <A href=t attr:class="mr-2 text-sm font-bold text-muted hover:underline">"Show all"</A> })}
                    <Show when=move || !(edges.get().0 && edges.get().1)>
                        <span class="hidden gap-1 md:flex">
                            <button on:click=move |_| scroll(-1.0) disabled=move || edges.get().0 class="icon-btn p-1 hover:bg-text/10" aria-label="Scroll left"><Icon name="ChevronLeft" class="h-5 w-5" /></button>
                            <button on:click=move |_| scroll(1.0) disabled=move || edges.get().1 class="icon-btn p-1 hover:bg-text/10" aria-label="Scroll right"><Icon name="ChevronRight" class="h-5 w-5" /></button>
                        </span>
                    </Show>
                </div>
            </div>
            <div node_ref=node on:scroll=move |_| update() class="no-scrollbar -mx-3 flex snap-x overflow-x-auto max-md:gap-1">{children()}</div>
        </section>
    }
}

pub const SHELF_ITEM: &str = "w-[42vw] max-w-[188px] shrink-0 snap-start md:w-[188px]";
pub const GRID: &str = "grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-4 xl:grid-cols-5 2xl:grid-cols-6 -mx-3";

#[component]
pub fn Card(
    #[prop(into, optional)] cover: Signal<Option<String>>,
    #[prop(into, optional)] mosaic: Signal<Vec<String>>,
    #[prop(optional, into)] cover_node: Option<ViewFn>,
    #[prop(into)] title: String,
    #[prop(into, optional)] subtitle: Option<String>,
    #[prop(into, optional)] to: Option<String>,
    #[prop(into, optional)] on_click: Option<Callback<()>>,
    #[prop(into, optional)] on_play: Option<Callback<()>>,
    #[prop(into, optional)] playing: Signal<bool>,
    #[prop(optional)] round: bool,
    #[prop(optional, into)] badge: Option<ViewFn>,
    #[prop(into, default = String::new())] class: String,
    #[prop(into, optional)] on_context_menu: Option<Callback<web_sys::MouseEvent>>,
) -> impl IntoView {
    let center = if round { "text-center" } else { "" };
    let body = view! {
        <div class="relative mb-2">
            {match cover_node {
                Some(n) => n.run().into_any(),
                None => view! { <Cover src=cover mosaic=mosaic round=round class="w-full shadow-[0_8px_24px_rgb(0_0_0/0.5)]" /> }.into_any(),
            }}
            {badge.map(|b| view! { <div class="absolute left-2 top-2">{b.run()}</div> })}
            {on_play.map(|f| view! {
                <PlayButton
                    size="md" playing=playing on_click=f
                    class=Signal::derive(move || format!("absolute bottom-2 right-2 shadow-[0_8px_8px_rgb(0_0_0/0.3)] transition-all duration-300 max-md:hidden {}", if playing.get() { "opacity-100" } else { "translate-y-2 opacity-0 group-hover:translate-y-0 group-hover:opacity-100" }))
                />
            })}
        </div>
        <div class=format!("line-clamp-2 text-[15px] leading-snug {center}")>{title}</div>
        {subtitle.map(|s| view! { <div class=format!("mt-0.5 line-clamp-2 text-sm text-muted {center}")>{s}</div> })}
    };
    let cls = format!("group block w-full rounded-md p-3 text-left transition-colors hover:bg-text/[0.07] active:bg-black {class}");
    match to {
        Some(to) => view! {
            <A href=to attr:class=cls on:contextmenu=move |e| { if let Some(f) = on_context_menu { f.run(e); } }>{body}</A>
        }.into_any(),
        // A div, not a <button>, because the card contains its own play button.
        None => view! {
            <div
                role="button" tabindex="0"
                on:click=move |_| { if let Some(f) = on_click { f.run(()); } }
                on:contextmenu=move |e| { if let Some(f) = on_context_menu { f.run(e); } }
                on:keydown=move |e| {
                    if e.target() != e.current_target() || (e.key() != "Enter" && e.key() != " ") { return; }
                    e.prevent_default(); // Space would otherwise scroll the page
                    if let Some(f) = on_click { f.run(()); }
                }
                class=format!("{cls} cursor-pointer")
            >{body}</div>
        }.into_any(),
    }
}

#[component]
pub fn Empty(
    #[prop(into)] icon: ViewFn,
    #[prop(into)] title: String,
    #[prop(into, optional)] body: Option<ViewFn>,
    #[prop(into, optional)] action: Option<ViewFn>,
) -> impl IntoView {
    view! {
        <div class="flex flex-col items-center justify-center px-6 py-20 text-center">
            <div class="mb-4 text-text">{icon.run()}</div>
            <h3 class="text-2xl font-bold tracking-tight md:text-[2rem]">{title}</h3>
            {body.map(|b| view! { <p class="mt-3 max-w-md text-base text-text/90">{b.run()}</p> })}
            {action.map(|a| view! { <div class="mt-8">{a.run()}</div> })}
        </div>
    }
}

#[allow(dead_code)]
fn _unused(e: web_sys::Event) {
    let _ = e.target().map(|t| t.dyn_into::<web_sys::Element>());
}
