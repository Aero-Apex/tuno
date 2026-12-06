use crate::{
    actions::navigate_replace,
    api::{api, Settings, SystemInfo},
    auth::use_auth,
    components::{
        app_updates::AppUpdates,
        dialogs::read_image,
        page::Page,
        settings_ui::{Row, Section, Segmented, Slider, Stat, Toggle},
        this_pc::ThisPc,
    },
    icons::Icon,
    pages::{
        accounts::{Account, Users},
        storage::Storage,
    },
    player::use_player,
    query::{invalidate, use_query},
    store_ui::use_ui,
    theme::{load_font, normalize_theme, use_theme, Theme, FONTS, PRESETS},
    util::{desktop_app, document, fmt_bytes, fmt_long},
};
use leptos::{prelude::*, task::spawn_local};
use leptos_router::{components::A, hooks::use_query_map};
use serde_json::json;
use wasm_bindgen::JsCast;

/// (id, label, admin only)
const TABS: [(&str, &str, bool); 11] = [
    ("account", "Account", false),
    ("appearance", "Appearance", false),
    ("playback", "Playback", false),
    ("storage", "Storage", false),
    ("updates", "Updates", false),
    ("thispc", "This PC", false),
    ("assistant", "Assistant", false),
    ("users", "Users", true),
    ("sources", "Sources", true),
    ("system", "System", true),
    ("shortcuts", "Shortcuts", false),
];

#[component]
pub fn SettingsPage() -> impl IntoView {
    let params = use_query_map();
    let auth = use_auth();
    // "This PC" only exists in the Windows and Mac apps, where those settings live.
    let desktop = desktop_app();
    let tabs = Signal::derive(move || {
        let admin = auth.user.get().map(|u| u.is_admin).unwrap_or(false);
        let desktop = desktop_app();
        TABS.iter()
            .filter(|(id, _, adm)| (admin || !adm) && (*id != "thispc" || desktop.is_some()))
            .map(|(id, label, _)| (*id, if *id == "thispc" && desktop.as_ref().map(|d| d.platform == "mac").unwrap_or(false) { "This Mac" } else { *label }))
            .collect::<Vec<_>>()
    });
    let _ = desktop;
    let tab = Signal::derive(move || {
        let requested = params.get().get("tab").unwrap_or_default();
        tabs.get().iter().find(|(id, _)| *id == requested).map(|(id, _)| *id).unwrap_or("account")
    });
    view! {
        <Page>
            <h1 class="mb-5 text-3xl font-extrabold tracking-tight">"Settings"</h1>
            <div class="no-scrollbar mb-8 flex gap-2 overflow-x-auto">
                {move || tabs.get().into_iter().map(|(id, label)| view! {
                    <button on:click=move |_| navigate_replace(&format!("/settings?tab={id}")) class=move || format!("shrink-0 {}", if tab.get() == id { "chip-active" } else { "chip" })>{label}</button>
                }).collect_view()}
            </div>
            <div class="max-w-4xl">
                {move || match tab.get() {
                    "account" => view! { <Account /> }.into_any(),
                    "appearance" => view! { <Appearance /> }.into_any(),
                    "playback" => view! { <Playback /> }.into_any(),
                    "storage" => view! { <Storage /> }.into_any(),
                    "updates" => view! { <AppUpdates /> }.into_any(),
                    "thispc" => view! { <ThisPc /> }.into_any(),
                    "assistant" => view! { <AssistantSettings /> }.into_any(),
                    "users" => view! { <Users /> }.into_any(),
                    "sources" => view! { <Sources /> }.into_any(),
                    "system" => view! { <System /> }.into_any(),
                    _ => view! { <Shortcuts /> }.into_any(),
                }}
            </div>
        </Page>
    }
}

#[component]
fn Playback() -> impl IntoView {
    let p = use_player();
    view! {
        <Section title="Playback" description="Saved on this device.">
            <Row label="Autoplay" hint=|| "When your playlist or queue ends, keep playing more songs from your library, starting with the artists you were listening to. Repeat overrides it.">
                <Toggle value=p.autoplay on_change=move |v| p.autoplay.set(v) label="Autoplay" />
            </Row>
        </Section>
    }
}

const COLOR_KEYS: [(&str, &str); 6] = [("accent", "Accent"), ("bg", "Background"), ("surface", "Sidebar & frame"), ("elevated", "Cards & menus"), ("text", "Text"), ("muted", "Secondary text")];

fn color_of(t: &Theme, k: &str) -> String {
    match k {
        "accent" => t.colors.accent.clone(),
        "bg" => t.colors.bg.clone(),
        "surface" => t.colors.surface.clone(),
        "elevated" => t.colors.elevated.clone(),
        "text" => t.colors.text.clone(),
        _ => t.colors.muted.clone(),
    }
}
fn set_color(t: &mut Theme, k: &str, v: String) {
    t.preset = "custom".into();
    match k {
        "accent" => t.colors.accent = v,
        "bg" => t.colors.bg = v,
        "surface" => t.colors.surface = v,
        "elevated" => t.colors.elevated = v,
        "text" => t.colors.text = v,
        _ => t.colors.muted = v,
    }
}
fn is_hex(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

#[component]
fn Appearance() -> impl IntoView {
    let ts = use_theme();
    let ui = use_ui();
    let theme = ts.theme;
    let css = RwSignal::new(theme.get_untracked().custom_css);
    Effect::new(move |_| css.set(theme.with(|t| t.custom_css.clone())));
    Effect::new(move |_| FONTS.iter().for_each(|f| load_font(f.name)));

    let export = move |_| {
        let json = serde_json::to_string_pretty(&theme.get_untracked()).unwrap_or_default();
        let parts = js_sys::Array::of1(&json.into());
        let opts = web_sys::BlobPropertyBag::new();
        opts.set_type("application/json");
        let Ok(blob) = web_sys::Blob::new_with_str_sequence_and_options(&parts, &opts) else { return };
        let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) else { return };
        if let Ok(a) = document().create_element("a") {
            let _ = a.set_attribute("href", &url);
            let _ = a.set_attribute("download", "tuno-theme.json");
            if let Ok(a) = a.dyn_into::<web_sys::HtmlElement>() {
                a.click();
            }
        }
        let _ = web_sys::Url::revoke_object_url(&url);
    };
    let import = move |e: web_sys::Event| {
        let input: web_sys::HtmlInputElement = event_target(&e);
        let Some(file) = input.files().and_then(|f| f.get(0)) else { return };
        spawn_local(async move {
            let text = wasm_bindgen_futures::JsFuture::from(file.text()).await.ok().and_then(|t| t.as_string()).unwrap_or_default();
            match serde_json::from_str::<serde_json::Value>(&text) {
                Ok(v) if v.is_object() => {
                    ts.replace(normalize_theme(&v));
                    ui.success("Theme imported");
                }
                _ => ui.error("That file is not a Tuno theme"),
            }
        });
        input.set_value("");
    };

    let get = move |f: fn(&Theme) -> f64| Signal::derive(move || theme.with(f));
    let seg = move |f: fn(&Theme) -> String| Signal::derive(move || theme.with(f));
    let tog = move |f: fn(&Theme) -> bool| Signal::derive(move || theme.with(f));

    view! {
        <Section title="Theme" description="Start from a preset, then tweak anything below. Changes apply instantly and sync to every device.">
            <div class="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-5">
                {PRESETS.iter().map(|p| {
                    let key = p.key;
                    let c = p.colors;
                    view! {
                        <button
                            on:click=move |_| ts.update(|t| { t.preset = key.to_string(); t.colors = PRESETS.iter().find(|x| x.key == key).map(|x| x.theme_colors()).unwrap_or_default(); })
                            class=move || format!("overflow-hidden rounded-lg text-left ring-2 transition-transform hover:scale-[1.03] {}", if theme.with(|t| t.preset == key) { "ring-accent" } else { "ring-transparent" })
                        >
                            <div class="flex h-16" style=format!("background: {}", c[1])>
                                <div class="w-1/4" style=format!("background: {}", c[2])></div>
                                <div class="flex flex-1 flex-col justify-center gap-1.5 px-2">
                                    <div class="h-1.5 w-3/4 rounded-full" style=format!("background: {}", c[4])></div>
                                    <div class="h-1.5 w-1/2 rounded-full" style=format!("background: {}", c[5])></div>
                                    <div class="h-3 w-3 rounded-full" style=format!("background: {}", c[0])></div>
                                </div>
                            </div>
                            <div class="flex items-center justify-between bg-elevated px-2.5 py-2 text-sm font-medium">
                                {p.label}
                                {move || theme.with(|t| t.preset == key).then(|| view! { <Icon name="Check" class="h-4 w-4 text-accent" /> })}
                            </div>
                        </button>
                    }
                }).collect_view()}
            </div>
        </Section>

        <Section title="Colors">
            <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
                {COLOR_KEYS.into_iter().map(|(k, label)| view! {
                    <label class="flex cursor-pointer items-center gap-3 rounded-md bg-text/5 p-3 hover:bg-text/10">
                        <input
                            type="color" prop:value=move || theme.with(|t| color_of(t, k))
                            on:input=move |e| { let v = event_target_value(&e); ts.update(|t| set_color(t, k, v)); }
                            class="h-9 w-9 cursor-pointer rounded border-0 bg-transparent p-0"
                        />
                        <div class="min-w-0 flex-1">
                            <div class="text-sm font-medium">{label}</div>
                            <input
                                prop:value=move || theme.with(|t| color_of(t, k))
                                on:input=move |e| { let v = event_target_value(&e); if is_hex(&v) { ts.update(|t| set_color(t, k, v)); } }
                                class="w-full bg-transparent font-mono text-xs uppercase text-muted outline-none" maxlength=7
                            />
                        </div>
                    </label>
                }).collect_view()}
            </div>
            <Row label="Accent follows the song" hint=|| "Use the color of the current cover art as the accent.">
                <Toggle value=tog(|t| t.dynamic_accent) on_change=move |v| ts.update(|t| t.dynamic_accent = v) label="Dynamic accent" />
            </Row>
            <Row label="Album color headers" hint=|| "Tint playlist, album and artist headers with their artwork colors.">
                <Toggle value=tog(|t| t.dynamic_color) on_change=move |v| ts.update(|t| t.dynamic_color = v) label="Album color headers" />
            </Row>
        </Section>

        <Section title="Typography">
            <div class="grid grid-cols-2 gap-2 sm:grid-cols-3 lg:grid-cols-4">
                {FONTS.iter().map(|f| {
                    let name = f.name;
                    view! {
                        <button
                            on:click=move |_| ts.update(|t| t.font = name.to_string())
                            class=move || format!("rounded-md px-3 py-3 text-left ring-2 transition-colors {}", if theme.with(|t| t.font == name) { "bg-text/10 ring-accent" } else { "bg-text/5 ring-transparent hover:bg-text/10" })
                            style=format!("font-family: {}", if name == "System" { "system-ui".to_string() } else { format!("'{name}'") })
                        >
                            <div class="text-2xl font-bold">"Aa"</div>
                            <div class="truncate text-sm">{name}</div>
                        </button>
                    }
                }).collect_view()}
            </div>
            <Row label="Text size">
                <Slider value=Signal::derive(move || (theme.with(|t| t.font_scale) * 100.0).round()) min=80.0 max=130.0 step=5.0 unit="%" on_change=move |v| ts.update(|t| t.font_scale = v / 100.0) />
            </Row>
        </Section>

        <Section title="Shape & layout">
            <Row label="Corner roundness"><Slider value=get(|t| t.radius) min=0.0 max=24.0 unit="px" on_change=move |v| ts.update(|t| t.radius = v) /></Row>
            <Row label="Cover art shape">
                <Segmented value=seg(|t| t.cover_shape.clone()) on_change=move |v| ts.update(|t| t.cover_shape = v) options=vec![("square", "Square"), ("rounded", "Rounded"), ("circle", "Circle")] />
            </Row>
            <Row label="List density">
                <Segmented value=seg(|t| t.density.clone()) on_change=move |v| ts.update(|t| t.density = v) options=vec![("compact", "Compact"), ("cozy", "Cozy"), ("comfortable", "Roomy")] />
            </Row>
            <Row label="Sidebar side">
                <Segmented value=seg(|t| t.sidebar.clone()) on_change=move |v| ts.update(|t| t.sidebar = v) options=vec![("left", "Left"), ("right", "Right")] />
            </Row>
            <Row label="Sidebar width"><Slider value=get(|t| t.sidebar_width) min=220.0 max=480.0 step=10.0 unit="px" on_change=move |v| ts.update(|t| t.sidebar_width = v) /></Row>
            <Row label="Player style">
                <Segmented value=seg(|t| t.player.clone()) on_change=move |v| ts.update(|t| t.player = v) options=vec![("docked", "Docked"), ("floating", "Floating")] />
            </Row>
        </Section>

        <Section title="Background" description="Put any image behind the app. Panels turn translucent so it shows through.">
            <div class="flex flex-col gap-4 sm:flex-row sm:items-start">
                <label class="group relative flex h-32 w-56 shrink-0 cursor-pointer items-center justify-center overflow-hidden rounded-lg bg-text/5 ring-1 ring-text/10">
                    {move || {
                        let bg = theme.with(|t| t.bg_image.clone());
                        if bg.is_empty() {
                            view! { <span class="flex flex-col items-center gap-1 text-sm text-muted"><Icon name="ImagePlus" class="h-6 w-6" />" Choose image"</span> }.into_any()
                        } else {
                            view! { <img src=bg alt="" class="h-full w-full object-cover" /> }.into_any()
                        }
                    }}
                    <input type="file" accept="image/*" class="hidden" on:change=move |e| {
                        let input: web_sys::HtmlInputElement = event_target(&e);
                        read_image(input.files().and_then(|f| f.get(0)), 1920, move |d| ts.update(|t| t.bg_image = d));
                    } />
                </label>
                <div class="flex-1 space-y-2">
                    <input
                        prop:value=move || theme.with(|t| if t.bg_image.starts_with("data:") { String::new() } else { t.bg_image.clone() })
                        on:input=move |e| { let v = event_target_value(&e); ts.update(|t| t.bg_image = v); }
                        placeholder="…or paste an image URL" class="input"
                    />
                    {move || theme.with(|t| !t.bg_image.is_empty()).then(|| view! { <button on:click=move |_| ts.update(|t| t.bg_image = String::new()) class="btn-subtle"><Icon name="Trash2" class="h-4 w-4" />" Remove background"</button> })}
                </div>
            </div>
            <Row label="Blur"><Slider value=get(|t| t.bg_blur) min=0.0 max=60.0 unit="px" on_change=move |v| ts.update(|t| t.bg_blur = v) /></Row>
            <Row label="Darken"><Slider value=get(|t| t.bg_dim) min=0.0 max=95.0 unit="%" on_change=move |v| ts.update(|t| t.bg_dim = v) /></Row>
            <Row label="Glass panels" hint=|| "Frosted, see-through panels (on automatically with a background image).">
                <Toggle value=tog(|t| t.glass) on_change=move |v| ts.update(|t| t.glass = v) label="Glass panels" />
            </Row>
        </Section>

        <Section title="Effects">
            <Row label="Gradient headers"><Toggle value=tog(|t| t.gradient_headers) on_change=move |v| ts.update(|t| t.gradient_headers = v) label="Gradient headers" /></Row>
            <Row label="Audio visualizer" hint=|| "Animated bars in the player while music plays."><Toggle value=tog(|t| t.show_visualizer) on_change=move |v| ts.update(|t| t.show_visualizer = v) label="Visualizer" /></Row>
            <Row label="Animations"><Toggle value=tog(|t| t.animations) on_change=move |v| ts.update(|t| t.animations = v) label="Animations" /></Row>
        </Section>

        <Section title="Custom CSS" description="Full control: anything you write here is applied on top of the theme. Variables like --c-accent, --radius and --font are available.">
            <textarea
                prop:value=move || css.get() on:input=move |e| css.set(event_target_value(&e)) spellcheck="false" rows=8
                placeholder="/* Example */\n.panel { border: 1px solid rgb(var(--c-accent) / .3); }\nh1 { letter-spacing: -0.04em; }" class="input font-mono text-xs"
            ></textarea>
            <div class="mt-2 flex gap-2">
                <button on:click=move |_| { let c = css.get_untracked(); ts.update(|t| t.custom_css = c); } disabled=move || css.get() == theme.with(|t| t.custom_css.clone()) class="btn-accent">"Apply CSS"</button>
            </div>
        </Section>

        <Section title="Share & reset">
            <div class="flex flex-wrap gap-2">
                <button on:click=export class="btn-subtle"><Icon name="Download" class="h-4 w-4" />" Export theme"</button>
                <label class="btn-subtle cursor-pointer"><Icon name="Upload" class="h-4 w-4" />" Import theme"<input type="file" accept="application/json,.json" class="hidden" on:change=import /></label>
                <button on:click=move |_| ts.replace(Theme::default()) class="btn-subtle"><Icon name="RotateCcw" class="h-4 w-4" />" Reset to default"</button>
            </div>
        </Section>
    }
}

#[component]
fn Sources() -> impl IntoView {
    let ui = use_ui();
    let data = use_query::<Settings, _>("settings", || Some(String::new()), || api::settings());
    let client_id = RwSignal::new(String::new());
    let secret = RwSignal::new(String::new());
    let cookies = RwSignal::new(String::new());
    Effect::new(move |_| {
        if let Some(sp) = data.data.with(|d| d.as_ref().and_then(|d| d.spotify.clone())) {
            client_id.set(sp.client_id);
        }
    });
    let ready = Signal::derive(move || data.data.with(|d| d.as_ref().and_then(|d| d.spotify.as_ref()).map(|s| s.has_secret && !s.client_id.is_empty()).unwrap_or(false)));
    let on = Signal::derive(move || data.data.with(|d| d.as_ref().map(|d| d.spotify_downloads).unwrap_or(false)));

    let save_spotify = move |_| {
        spawn_local(async move {
            match api::save_spotify(&client_id.get_untracked(), &secret.get_untracked()).await {
                Ok(_) => {
                    secret.set(String::new());
                    invalidate(&["settings"]);
                    ui.success("Spotify settings saved");
                }
                Err(e) => ui.error(e),
            }
        });
    };
    let sites = ["YouTube", "YouTube Music", "Spotify (matched)", "SoundCloud", "Bandcamp", "Mixcloud", "Audiomack", "Vimeo", "Twitch VODs", "TikTok", "Instagram", "X / Twitter", "Reddit", "Deezer previews", "Archive.org", "and ~1,800 more"];

    view! {
        <Section title="Spotify" description="Spotify links work out of the box for up to ~100 songs per playlist. For bigger playlists, add a free Spotify developer app (developer.spotify.com → Dashboard → Create app) and paste its Client ID and Secret here.">
            <div class="grid gap-3 sm:grid-cols-2">
                <label><span class="label">"Client ID"</span>
                    <input prop:value=move || client_id.get() on:input=move |e| client_id.set(event_target_value(&e)) class="input mt-1 font-mono" autocomplete="off" /></label>
                <label><span class="label">"Client secret"</span>
                    <input prop:value=move || secret.get() on:input=move |e| secret.set(event_target_value(&e)) type="password"
                        placeholder=move || if data.data.with(|d| d.as_ref().and_then(|d| d.spotify.as_ref()).map(|s| s.has_secret).unwrap_or(false)) { "•••••••• (saved)" } else { "" }
                        class="input mt-1 font-mono" autocomplete="new-password" /></label>
            </div>
            <button on:click=save_spotify class="btn-accent mt-3">"Save"</button>
            <div class="mt-6">
                <Row label="Spotify downloads" hint=move || if ready.get() { "Lets everyone download songs, albums and playlists from Spotify links and search Spotify." } else { "Save your Client ID and Secret above first. Then you can turn this on." }>
                    <Toggle
                        value=on disabled=Signal::derive(move || !on.get() && !ready.get()) label="Spotify downloads"
                        on_change=move |v| spawn_local(async move {
                            match api::set_spotify_downloads(v).await {
                                Ok(_) => { invalidate(&["settings"]); ui.success(if v { "Spotify downloads are on" } else { "Spotify downloads are off" }); }
                                Err(e) => ui.error(e),
                            }
                        })
                    />
                </Row>
            </div>
        </Section>

        <Section title="YouTube cookies" description="If YouTube says “Sign in to confirm you're not a bot”, export your YouTube cookies with a browser extension like “Get cookies.txt LOCALLY” and paste the file contents here. Use a throwaway Google account if you can.">
            <div class="mb-3 flex items-center gap-2 text-sm">
                {move || if data.data.with(|d| d.as_ref().map(|d| d.has_cookies).unwrap_or(false)) {
                    view! {
                        <Icon name="Check" class="h-4 w-4 text-accent" />" Cookies are set"
                        <button on:click=move |_| spawn_local(async move { if api::delete_cookies().await.is_ok() { invalidate(&["settings"]); ui.success("Cookies removed"); } }) class="ml-2 text-red-400 hover:underline">"Remove"</button>
                    }.into_any()
                } else {
                    view! { <span class="text-muted">"No cookies set (usually not needed)."</span> }.into_any()
                }}
            </div>
            <textarea prop:value=move || cookies.get() on:input=move |e| cookies.set(event_target_value(&e)) rows=5 placeholder="# Netscape HTTP Cookie File …" class="input font-mono text-xs" spellcheck="false"></textarea>
            <button
                disabled=move || cookies.get().trim().is_empty()
                on:click=move |_| spawn_local(async move {
                    match api::save_cookies(&cookies.get_untracked()).await {
                        Ok(_) => { cookies.set(String::new()); invalidate(&["settings"]); ui.success("Cookies saved"); }
                        Err(e) => ui.error(e),
                    }
                })
                class="btn-accent mt-3"
            >"Save cookies"</button>
        </Section>

        <Section title="Supported sites" description="Anything yt-dlp supports works with “Add from link”, including:">
            <div class="flex flex-wrap gap-2">{sites.into_iter().map(|s| view! { <span class="chip cursor-default">{s}</span> }).collect_view()}</div>
        </Section>
    }
}

#[component]
fn System() -> impl IntoView {
    let ui = use_ui();
    let data = use_query::<SystemInfo, _>("system", || Some(String::new()), || api::system());
    let updating = RwSignal::new(false);
    let info = move |f: fn(&SystemInfo) -> String| Signal::derive(move || data.data.with(|d| d.as_ref().map(f).unwrap_or_else(|| "…".into())));
    view! {
        <Section title="Library">
            <div class="grid gap-3 sm:grid-cols-3">
                <Stat label="Songs" value=info(|d| crate::util::group(d.tracks)) />
                <Stat label="Listening time" value=info(|d| fmt_long(d.seconds)) />
                <Stat label="Size on disk" value=info(|d| fmt_bytes(d.library_size)) />
            </div>
            {move || data.data.with(|d| d.as_ref().and_then(|d| d.disk.clone())).map(|disk| view! {
                <div class="mt-4 rounded-md bg-text/5 p-4">
                    <div class="mb-2 flex items-center gap-2 text-sm"><Icon name="HardDrive" class="h-4 w-4 text-muted" />{format!("{} free of {}", fmt_bytes(disk.free), fmt_bytes(disk.total))}</div>
                    <div class="h-2 overflow-hidden rounded-full bg-text/10"><div class="h-full rounded-full bg-accent" style=format!("width: {}%", (1.0 - disk.free / disk.total.max(1.0)) * 100.0)></div></div>
                </div>
            })}
        </Section>
        <Section title="Download limits" description="Keep the server light: smaller files, no endless uploads, and a free-space reserve so the disk can never fill up. Applies to new downloads for every account.">
            {move || data.data.with(|d| d.as_ref().map(|d| d.downloads.clone())).map(|v| view! { <DownloadLimits quality=v.quality max_minutes=v.max_minutes min_free_gb=v.min_free_gb /> })}
        </Section>
        <Section title="Downloader" description="Tuno uses yt-dlp to download. Sites change often — if downloads start failing, update it.">
            <Row label="yt-dlp version" hint=move || data.data.with(|d| d.as_ref().map(|d| d.ytdlp.clone())).unwrap_or_else(|| "Checking…".into())>
                <div class="flex gap-2">
                    <button on:click=move |_| invalidate(&["system"]) class="btn-subtle" disabled=move || data.loading.get()>
                        <span class=move || if data.loading.get() { "inline-flex animate-spin" } else { "inline-flex" }><Icon name="RefreshCw" class="h-4 w-4" /></span>
                    </button>
                    <button
                        disabled=move || updating.get()
                        on:click=move |_| {
                            updating.set(true);
                            spawn_local(async move {
                                match api::update_ytdlp().await {
                                    Ok(r) => { ui.success(format!("yt-dlp is now {}", r.get("version").and_then(|v| v.as_str()).unwrap_or("updated"))); invalidate(&["system"]); }
                                    Err(e) => ui.error(e),
                                }
                                updating.set(false);
                            });
                        }
                        class="btn-accent"
                    >
                        {move || updating.get().then(|| view! { <Icon name="Loader2" class="h-4 w-4 animate-spin" /> })}
                        "Update yt-dlp"
                    </button>
                </div>
            </Row>
        </Section>
    }
}

const QUALITY: [(&str, &str); 3] = [
    ("saver", "Saver — about 0.4 MB per minute (~50 kbps)"),
    ("balanced", "Balanced — about 1 MB per minute (~128 kbps)"),
    ("best", "Best — the original stream, largest files"),
];

#[component]
fn DownloadLimits(quality: String, max_minutes: f64, min_free_gb: f64) -> impl IntoView {
    let ui = use_ui();
    let save = move |patch: serde_json::Value| {
        spawn_local(async move {
            match api::save_download_settings(patch).await {
                Ok(_) => {
                    invalidate(&["system"]);
                    ui.success("Saved");
                }
                Err(e) => ui.error(e),
            }
        });
    };
    let mut lengths: Vec<f64> = vec![10.0, 20.0, 30.0, 60.0, 120.0, 0.0];
    if !lengths.contains(&max_minutes) {
        lengths.push(max_minutes);
    }
    let mut frees: Vec<f64> = vec![5.0, 10.0, 20.0, 50.0, 100.0];
    if !frees.contains(&min_free_gb) {
        frees.push(min_free_gb);
    }
    view! {
        <Row label="Audio quality" hint=|| "Picks a smaller stream when one exists. Nothing is re-encoded, so it costs no CPU.">
            <select on:change=move |e| save(json!({ "quality": event_target_value(&e) })) class="input w-auto">
                {QUALITY.into_iter().map(|(id, label)| view! { <option value=id selected=quality == id>{label}</option> }).collect_view()}
            </select>
        </Row>
        <Row label="Longest song" hint=|| "Longer uploads (DJ sets, hour-long loops) are skipped.">
            <select on:change=move |e| save(json!({ "maxMinutes": event_target_value(&e).parse::<f64>().unwrap_or(0.0) })) class="input w-auto">
                {lengths.into_iter().map(|m| view! { <option value=m.to_string() selected=m == max_minutes>{if m > 0.0 { format!("{m} minutes") } else { "No limit".to_string() }}</option> }).collect_view()}
            </select>
        </Row>
        <Row label="Keep this much disk free" hint=|| "Downloads pause for everyone while the server has less free space than this.">
            <select on:change=move |e| save(json!({ "minFreeGb": event_target_value(&e).parse::<f64>().unwrap_or(5.0) })) class="input w-auto">
                {frees.into_iter().map(|g| view! { <option value=g.to_string() selected=g == min_free_gb>{format!("{g} GB")}</option> }).collect_view()}
            </select>
        </Row>
    }
}

#[component]
fn AssistantSettings() -> impl IntoView {
    let ui = use_ui();
    let data = use_query::<Settings, _>("settings", || Some(String::new()), || api::settings());
    view! {
        <Section title="Assistant" description="The assistant can look through your library and playlists, search for music, and propose new playlists and downloads. You approve each change in the Assistant page.">
            <A href="/assistant" attr:class="btn-accent mb-6">"Open the assistant"</A>
            <Row label="Bypass permissions" hint=|| "Let the assistant make changes straight away, without asking. Off by default.">
                <Toggle
                    value=Signal::derive(move || data.data.with(|d| d.as_ref().map(|d| d.assistant_bypass).unwrap_or(false))) label="Bypass permissions"
                    on_change=move |v| spawn_local(async move {
                        match api::set_assistant_bypass(v).await {
                            Ok(_) => { invalidate(&["settings"]); ui.success(if v { "The assistant will act without asking" } else { "The assistant will ask before changing anything" }); }
                            Err(e) => ui.error(e),
                        }
                    })
                />
            </Row>
        </Section>
    }
}

const SHORTCUTS: [(&str, &str); 12] = [
    ("Space", "Play / pause"),
    ("← / →", "Seek 5 seconds"),
    ("Shift + ← / →", "Previous / next song"),
    ("↑ / ↓", "Volume"),
    ("M", "Mute"),
    ("S", "Shuffle"),
    ("R", "Repeat"),
    ("L", "Like current song"),
    ("Q", "Show queue"),
    ("F", "Full-screen player"),
    ("/", "Search"),
    ("Ctrl + V", "Paste a link anywhere to download it"),
];

#[component]
fn Shortcuts() -> impl IntoView {
    view! {
        <div class="divide-y divide-text/5">
            {SHORTCUTS.into_iter().map(|(k, v)| view! {
                <div class="flex items-center justify-between py-3"><span>{v}</span><kbd class="rounded bg-text/10 px-2 py-1 font-mono text-sm">{k}</kbd></div>
            }).collect_view()}
        </div>
    }
}
