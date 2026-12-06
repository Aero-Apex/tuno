use crate::{
    actions::use_actions,
    api::{api, PlaylistSummary, TrackPatch},
    components::cover::Cover,
    icons::Icon,
    player::use_player,
    query::use_query,
    store_ui::use_ui,
};
use leptos::{ev, html, portal::Portal, prelude::*, task::spawn_local};
use leptos_router::components::A;
use wasm_bindgen::{closure::Closure, JsCast};

/// A centered dialog (a bottom sheet on phones). Escape or a click outside closes it.
#[component]
pub fn Modal(#[prop(into)] on_close: Callback<()>, #[prop(into)] title: Signal<String>, #[prop(optional)] wide: bool, children: ChildrenFn) -> impl IntoView {
    let h = window_event_listener(ev::keydown, move |e| {
        if e.key() == "Escape" {
            on_close.run(());
        }
    });
    on_cleanup(move || h.remove());
    let width = if wide { "sm:max-w-2xl" } else { "sm:max-w-md" };
    view! {
        <Portal>
            <div
                class="fixed inset-0 z-[90] flex items-end justify-center bg-black/60 p-0 backdrop-blur-sm sm:items-center sm:p-4"
                on:pointerdown=move |e| {
                    if e.target() == e.current_target() {
                        on_close.run(());
                    }
                }
            >
                <div class=format!("w-full {width} animate-fade-in rounded-t-xl bg-elevated p-6 shadow-2xl sm:rounded-xl")>
                    <div class="mb-5 flex items-center justify-between">
                        <h2 class="text-xl font-bold">{move || title.get()}</h2>
                        <button on:click=move |_| on_close.run(()) class="icon-btn -mr-2" aria-label="Close">
                            <Icon name="X" class="h-5 w-5" />
                        </button>
                    </div>
                    {children()}
                </div>
            </div>
        </Portal>
    }
}

const EXAMPLES: [&str; 8] = ["YouTube", "YT Music", "Spotify", "SoundCloud", "Bandcamp", "Mixcloud", "Vimeo", "+1,800 more"];

#[component]
pub fn ImportDialog() -> impl IntoView {
    let ui = use_ui();
    view! { <Show when=move || ui.import_open.get()><ImportDialogBody /></Show> }
}

#[component]
fn ImportDialogBody() -> impl IntoView {
    let ui = use_ui();
    let actions = use_actions();
    let url = RwSignal::new(ui.import_url.get_untracked());
    let target = RwSignal::new(ui.import_playlist.get_untracked().map(|p| p.to_string()).unwrap_or_default());
    let busy = RwSignal::new(false);
    let input = NodeRef::<html::Textarea>::new();
    let playlists = use_query::<Vec<PlaylistSummary>, _>("playlists", || Some(String::new()), || api::playlists());
    set_timeout(move || {
        if let Some(i) = input.get_untracked() {
            let _ = i.focus();
        }
    }, std::time::Duration::from_millis(50));

    let submit = move || {
        let links: Vec<String> = url.get_untracked().split_whitespace().map(str::to_string).collect();
        if links.is_empty() {
            return;
        }
        let target: Option<i64> = target.get_untracked().parse().ok();
        busy.set(true);
        spawn_local(async move {
            let mut ok = true;
            for link in links {
                if actions.import_url(&link, target).await.is_err() {
                    ok = false;
                    break;
                }
            }
            if ok {
                ui.close_import();
            }
            busy.set(false);
        });
    };

    view! {
        <Modal on_close=move |_| ui.close_import() title="Add music from a link">
            <form on:submit=move |e| { e.prevent_default(); submit(); } class="space-y-4">
                <div class="relative">
                    <Icon name="Link2" class="pointer-events-none absolute left-3 top-3 h-5 w-5 text-muted" />
                    <textarea
                        node_ref=input
                        prop:value=move || url.get()
                        on:input=move |e| url.set(event_target_value(&e))
                        on:keydown=move |e| {
                            if e.key() == "Enter" && !e.shift_key() {
                                e.prevent_default();
                                submit();
                            }
                        }
                        rows="3"
                        placeholder="Paste a link to a song, album or playlist… (one per line for several)"
                        class="input resize-none pl-10 pt-3"
                    ></textarea>
                </div>
                <div class="flex flex-wrap gap-1.5">
                    {EXAMPLES.iter().map(|x| view! { <span class="rounded-full bg-text/5 px-2 py-0.5 text-xs text-muted">{*x}</span> }).collect_view()}
                </div>
                <label class="block">
                    <span class="label">"Also add to playlist"</span>
                    <select prop:value=move || target.get() on:change=move |e| target.set(event_target_value(&e)) class="input mt-1.5">
                        <option value="">"Automatic (playlist links create their own)"</option>
                        {move || playlists.get().unwrap_or_default().into_iter().map(|p| view! { <option value=p.id.to_string()>{p.name}</option> }).collect_view()}
                    </select>
                </label>
                <p class="text-xs text-muted">"Songs download to your server and stay playable forever. Spotify songs are matched on YouTube Music automatically."</p>
                <div class="flex justify-end gap-2">
                    <button type="button" on:click=move |_| ui.close_import() class="btn-subtle">"Cancel"</button>
                    <button type="submit" disabled=move || busy.get() || url.get().trim().is_empty() class="btn-accent">
                        {move || busy.get().then(|| view! { <Icon name="Loader2" class="h-4 w-4 animate-spin" /> })}
                        "Download"
                    </button>
                </div>
            </form>
        </Modal>
    }
}

#[component]
pub fn EditTrackDialog() -> impl IntoView {
    let ui = use_ui();
    view! { {move || ui.editing.get().map(|t| view! { <EditTrackBody track=t /> })} }
}

#[component]
fn EditTrackBody(track: crate::api::Track) -> impl IntoView {
    let ui = use_ui();
    let player = use_player();
    let title = RwSignal::new(track.title.clone());
    let artist = RwSignal::new(track.artist.clone());
    let album = RwSignal::new(track.album.clone().unwrap_or_default());
    let cover = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let original_cover = StoredValue::new(track.cover.clone());
    let id = track.id;

    let save = move || {
        busy.set(true);
        spawn_local(async move {
            let patch = TrackPatch {
                title: Some(title.get_untracked()),
                artist: Some(artist.get_untracked()),
                album: Some(album.get_untracked()),
                liked: None,
                cover: cover.get_untracked(),
            };
            match api::update_track(id, &patch).await {
                Ok(updated) => {
                    player.update_track(&updated);
                    crate::query::invalidate(&["tracks", "home", "playlist", "albums", "artists"]);
                    ui.success("Saved");
                    ui.editing.set(None);
                }
                Err(e) => ui.error(e),
            }
            busy.set(false);
        });
    };

    view! {
        <Modal on_close=move |_| ui.editing.set(None) title="Edit details">
            <form on:submit=move |e| { e.prevent_default(); save(); } class="flex flex-col gap-4 sm:flex-row">
                <label class="group relative h-40 w-40 shrink-0 cursor-pointer self-center sm:self-start">
                    <Cover src=Signal::derive(move || cover.get().or_else(|| original_cover.get_value())) class="h-40 w-40" />
                    <span class="cover absolute inset-0 flex items-center justify-center bg-black/60 text-sm font-semibold opacity-0 transition-opacity group-hover:opacity-100">"Choose photo"</span>
                    <input type="file" accept="image/*" class="hidden" on:change=move |e| {
                        let input: web_sys::HtmlInputElement = event_target(&e);
                        read_image(input.files().and_then(|f| f.get(0)), 800, move |d| cover.set(Some(d)));
                    } />
                </label>
                <div class="flex-1 space-y-3">
                    <label class="block"><span class="label">"title"</span>
                        <input prop:value=move || title.get() on:input=move |e| title.set(event_target_value(&e)) class="input mt-1" /></label>
                    <label class="block"><span class="label">"artist"</span>
                        <input prop:value=move || artist.get() on:input=move |e| artist.set(event_target_value(&e)) class="input mt-1" /></label>
                    <label class="block"><span class="label">"album"</span>
                        <input prop:value=move || album.get() on:input=move |e| album.set(event_target_value(&e)) class="input mt-1" /></label>
                    <div class="flex justify-end gap-2 pt-2">
                        <button type="button" on:click=move |_| ui.editing.set(None) class="btn-subtle">"Cancel"</button>
                        <button disabled=move || busy.get() class="btn-accent">"Save"</button>
                    </div>
                </div>
            </form>
        </Modal>
    }
}

/// Reads an image file, scaling it down so covers stay small, and hands back a JPEG data URL.
pub fn read_image(file: Option<web_sys::File>, max: u32, done: impl Fn(String) + 'static) {
    let Some(file) = file else { return };
    let Ok(reader) = web_sys::FileReader::new() else { return };
    let done = std::rc::Rc::new(done);
    let reader2 = reader.clone();
    let onload = Closure::once(move || {
        let Some(src) = reader2.result().ok().and_then(|r| r.as_string()) else { return };
        let Ok(image) = web_sys::HtmlImageElement::new() else { return };
        let image2 = image.clone();
        let done = done.clone();
        let onimg = Closure::once(move || {
            let (w, h) = (image2.width() as f64, image2.height() as f64);
            let scale = (max as f64 / w.max(h)).min(1.0);
            let doc = crate::util::document();
            let Ok(canvas) = doc.create_element("canvas").and_then(|c| c.dyn_into::<web_sys::HtmlCanvasElement>().map_err(|e| e.into())) else { return };
            canvas.set_width((w * scale).round() as u32);
            canvas.set_height((h * scale).round() as u32);
            if let Some(ctx) = canvas.get_context("2d").ok().flatten().and_then(|c| c.dyn_into::<web_sys::CanvasRenderingContext2d>().ok()) {
                let _ = ctx.draw_image_with_html_image_element_and_dw_and_dh(&image2, 0.0, 0.0, canvas.width() as f64, canvas.height() as f64);
                if let Ok(url) = canvas.to_data_url_with_type_and_encoder_options("image/jpeg", &wasm_bindgen::JsValue::from_f64(0.88)) {
                    done(url);
                }
            }
        });
        image.set_onload(Some(onimg.as_ref().unchecked_ref()));
        onimg.forget();
        image.set_src(&src);
    });
    reader.set_onload(Some(onload.as_ref().unchecked_ref()));
    onload.forget();
    let _ = reader.read_as_data_url(&file);
}

#[component]
pub fn ConfirmDialog() -> impl IntoView {
    let ui = use_ui();
    view! { {move || ui.confirm.get().map(|c| view! { <ConfirmBody c=c /> })} }
}

#[component]
fn ConfirmBody(c: crate::store_ui::Confirm) -> impl IntoView {
    let ui = use_ui();
    let busy = RwSignal::new(false);
    let on_confirm = StoredValue::new(c.on_confirm.clone());
    view! {
        <Modal on_close=move |_| ui.confirm.set(None) title=c.title.clone()>
            <p class="text-sm text-muted">{c.body.clone()}</p>
            <div class="mt-6 flex justify-end gap-2">
                <button on:click=move |_| ui.confirm.set(None) class="btn-subtle">"Cancel"</button>
                <button
                    disabled=move || busy.get()
                    on:click=move |_| {
                        busy.set(true);
                        (on_confirm.get_value())();
                        ui.confirm.set(None);
                    }
                    class=if c.danger { "btn bg-red-500 text-white hover:bg-red-600" } else { "btn-accent" }
                >
                    {c.confirm_label.clone()}
                </button>
            </div>
        </Modal>
    }
}

#[component]
pub fn Toasts() -> impl IntoView {
    let ui = use_ui();
    view! {
        <Portal>
            <div class="pointer-events-none fixed inset-x-0 bottom-[calc(var(--player-h)+5rem)] z-[95] flex flex-col items-center gap-2 px-4 md:bottom-[calc(var(--player-h)+1.5rem)]">
                <For each=move || ui.toasts.get() key=|t| t.id let:t>
                    <div class="pointer-events-auto flex max-w-md animate-fade-in items-center gap-3 rounded-md bg-text px-4 py-3 text-sm font-medium text-bg shadow-2xl">
                        {match t.kind {
                            "success" => view! { <Icon name="CheckCircle2" class="h-5 w-5 shrink-0 text-accent" /> }.into_any(),
                            "error" => view! { <Icon name="AlertCircle" class="h-5 w-5 shrink-0 text-red-500" /> }.into_any(),
                            _ => view! { <Icon name="Info" class="h-5 w-5 shrink-0" /> }.into_any(),
                        }}
                        <span class="line-clamp-3">{t.message.clone()}</span>
                        {t.action.clone().map(|a| {
                            let id = t.id;
                            view! { <A href=a.to attr:class="shrink-0 font-bold underline-offset-2 hover:underline" on:click=move |_| ui.dismiss_toast(id)>{a.label}</A> }
                        })}
                    </div>
                </For>
            </div>
        </Portal>
    }
}
