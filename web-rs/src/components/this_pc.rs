use crate::{
    components::settings_ui::Toggle,
    icons::Icon,
    util::{bridge_listen, bridge_post, cleanup_local, desktop_app},
};
use leptos::prelude::*;
use serde_json::json;

#[component]
fn Panel(#[prop(into)] icon: &'static str, #[prop(into)] title: String, #[prop(into)] subtitle: Signal<String>, children: Children) -> impl IntoView {
    view! {
        <section class="overflow-hidden rounded-2xl bg-elevated ring-1 ring-text/10">
            <div class="flex items-center gap-4 p-5 md:p-6">
                <div class="flex h-14 w-14 shrink-0 items-center justify-center rounded-2xl bg-accent/15 text-accent"><Icon name=icon class="h-6 w-6" /></div>
                <div class="min-w-0">
                    <div class="text-lg font-bold tracking-tight">{title}</div>
                    <div class="truncate text-sm text-muted">{move || subtitle.get()}</div>
                </div>
            </div>
            <div class="border-t border-text/5 bg-text/[0.03] px-5 py-4 md:px-6">{children()}</div>
        </section>
    }
}

/// Settings → This PC / This Mac: the desktop app's own settings (where the music lives, and Discord).
#[component]
pub fn ThisPc() -> impl IntoView {
    let app = desktop_app();
    let mac = app.as_ref().map(|a| a.platform == "mac").unwrap_or(false);
    let local = RwSignal::new(app.as_ref().map(|a| a.local).unwrap_or(false));
    let discord = RwSignal::new(true);
    let has_bridge = app.is_some();

    if let Some(app) = app {
        let stop = bridge_listen(&app, move |d| {
            if d.get("type").and_then(|t| t.as_str()) == Some("update-status") {
                local.set(d.get("local").and_then(|v| v.as_bool()).unwrap_or(false));
                discord.set(d.get("discord").and_then(|v| v.as_bool()).unwrap_or(true));
            }
        });
        bridge_post(&app, &json!({ "type": "get-status" }));
        cleanup_local(stop);
    }
    let set_discord = move |on: bool| {
        discord.set(on);
        if let Some(app) = desktop_app() {
            bridge_post(&app, &json!({ "type": "set-discord", "on": on }));
        }
    };
    view! {
        <div class="space-y-5">
            // The Mac app always uses a server, so there's nothing to choose here.
            {(!mac).then(|| view! {
                <Panel icon="HardDrive" title="Where your music lives" subtitle=Signal::derive(move || if local.get() { "On this PC".to_string() } else { "On your Tuno server".to_string() })>
                    <p class="text-sm text-muted">
                        {move || if local.get() {
                            "Songs you download stay on this PC, in Tuno's own folder for your account. Nothing needs a server, and the library opens only on this PC."
                        } else {
                            "Songs you download are kept on the Tuno server you connect to. To keep music on this PC instead, choose \"Run on this PC only\" from the Tuno window's menu."
                        }}
                    </p>
                </Panel>
            })}
            <Panel icon="Radio" title="Discord" subtitle="Listening on your profile">
                <div class="flex items-center justify-between gap-4">
                    <p class="text-sm text-muted">{format!("Shows the song, its artist and its progress on your Discord profile, like Spotify does. Discord must be open on this {}.", if mac { "Mac" } else { "PC" })}</p>
                    <Toggle value=discord disabled=!has_bridge on_change=set_discord label="Show what I'm listening to on Discord" />
                </div>
            </Panel>
        </div>
    }
}
