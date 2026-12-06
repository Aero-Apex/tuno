use crate::{
    api::{api, AppInfo},
    components::settings_ui::Toggle,
    icons::Icon,
    query::use_query,
    util::{bridge_listen, bridge_post, cleanup_local, desktop_app, document, fmt_bytes, DesktopApp},
};
use leptos::prelude::*;
use serde_json::{json, Value};

#[component]
fn Card(#[prop(into)] icon: &'static str, #[prop(into)] title: String, #[prop(into)] subtitle: Signal<String>, #[prop(optional)] children: Option<Children>) -> impl IntoView {
    view! {
        <section class="overflow-hidden rounded-2xl bg-elevated ring-1 ring-text/10">
            <div class="flex items-center gap-4 p-5 md:p-6">
                <div class="flex h-14 w-14 shrink-0 items-center justify-center rounded-2xl bg-accent/15 text-accent"><Icon name=icon class="h-7 w-7" /></div>
                <div class="min-w-0 flex-1">
                    <div class="text-lg font-bold tracking-tight">{title}</div>
                    <div class="truncate text-sm text-muted">{move || subtitle.get()}</div>
                </div>
            </div>
            {children.map(|c| view! { <div class="border-t border-text/5 bg-text/[0.03] px-5 py-4 md:px-6">{c()}</div> })}
        </section>
    }
}

/// Settings → Updates: the Windows or Mac app's own update controls, and the downloads for the apps that update themselves.
#[component]
pub fn AppUpdates() -> impl IntoView {
    let app = desktop_app();
    view! {
        <div class="space-y-5">
            {app.map(|app| view! { <DesktopUpdates app=app /> })}
            <Downloads />
        </div>
    }
}

#[component]
fn DesktopUpdates(app: DesktopApp) -> impl IntoView {
    let mac = app.platform == "mac";
    let status = RwSignal::new(Value::Null);
    let version = app.version.clone();
    let stop = bridge_listen(&app, move |d| {
        if d.get("type").and_then(|t| t.as_str()) == Some("update-status") {
            status.set(d);
        }
    });
    cleanup_local(stop);
    let ask = {
        let app = app.clone();
        move || {
            bridge_post(&app, &json!({ "type": "get-status" }));
        }
    };
    ask();
    // Keep the numbers fresh while the window is on screen; a hidden window doesn't need the chatter.
    let ask2 = ask.clone();
    if let Ok(h) = set_interval_with_handle(move || if !document().hidden() { ask2() }, std::time::Duration::from_secs(5)) {
        on_cleanup(move || h.clear());
    }
    let send = {
        let app = app.clone();
        move |t: &str, extra: Value| {
            let mut m = json!({ "type": t });
            if let (Some(m), Some(e)) = (m.as_object_mut(), extra.as_object()) {
                m.extend(e.clone());
            }
            bridge_post(&app, &m);
        }
    };
    let state = move || status.with(|s| s.get("state").and_then(|v| v.as_str()).unwrap_or("idle").to_string());
    let sv = move || status.with(|s| s.get("version").and_then(|v| v.as_str()).map(String::from));
    let checking = move || state() == "checking";
    let ready = move || state() == "ready" && sv().is_some();
    let subtitle = Signal::derive(move || match state().as_str() {
        "checking" => "Checking for updates...".to_string(),
        "ready" if sv().is_some() => format!("Version {} is ready to install", sv().unwrap_or_default()),
        "uptodate" => format!("Version {version} · up to date"),
        "error" => status.with(|s| s.get("message").and_then(|v| v.as_str()).filter(|m| !m.is_empty()).map(String::from)).unwrap_or_else(|| "Couldn't check for updates".into()),
        _ => format!("Version {version}"),
    });
    let (s1, s2, s3) = (send.clone(), send.clone(), send.clone());

    view! {
        <Card icon=if mac { "Laptop" } else { "Monitor" } title=if mac { "Tuno for Mac" } else { "Tuno for Windows" } subtitle=subtitle>
            <div class="flex flex-col gap-4 sm:flex-row sm:items-center sm:justify-between">
                <div class="text-sm text-muted">{move || if ready() { "Tuno restarts to install it. Music stops for a moment." } else { "New versions download in the background and install when no music is playing." }}</div>
                <div class="flex shrink-0 flex-wrap gap-2">
                    {move || if ready() {
                        let s = s1.clone();
                        view! { <button on:click=move |_| s("install-update", json!({})) class="btn-accent"><Icon name="RotateCw" class="h-4 w-4" />{format!(" Restart to update to {}", sv().unwrap_or_default())}</button> }.into_any()
                    } else {
                        let s = s2.clone();
                        view! {
                            <button on:click=move |_| s("check-update", json!({})) disabled=checking class="btn-accent">
                                <span class=move || if checking() { "inline-flex animate-spin" } else { "inline-flex" }><Icon name="RefreshCw" class="h-4 w-4" /></span>
                                {move || if checking() { " Checking..." } else { " Check for updates" }}
                            </button>
                        }.into_any()
                    }}
                </div>
            </div>
            <div class="mt-4 flex items-center justify-between gap-4 border-t border-text/5 pt-4">
                <div>
                    <div class="font-medium">"Update automatically"</div>
                    <div class="text-sm text-muted">"Install new versions as soon as no music is playing."</div>
                </div>
                <Toggle value=Signal::derive(move || status.with(|s| s.get("auto").and_then(|v| v.as_bool()).unwrap_or(false))) on_change=move |v| s3("set-auto", json!({ "on": v })) label="Update automatically" />
            </div>
        </Card>
    }
}

#[component]
fn Downloads() -> impl IntoView {
    let windows = use_query::<Option<AppInfo>, _>("app-latest", || Some("windows".into()), || async { Ok(api::app_latest("windows").await) });
    let mac = use_query::<Option<AppInfo>, _>("app-latest", || Some("mac".into()), || async { Ok(api::app_latest("mac").await) });
    let android = use_query::<Option<AppInfo>, _>("app-latest", || Some("android".into()), || async { Ok(api::app_latest("android").await) });
    view! {
        <div class="space-y-5">
            <p class="text-sm text-muted">"The installed apps update themselves from this server. Download them once, then they keep up to date on their own."</p>
            <DownloadCard icon="Monitor" title="Tuno for Windows" info=windows href="/api/app/download/windows" file="Tuno.exe" />
            <DownloadCard icon="Laptop" title="Tuno for Mac" info=mac href="/api/app/download/mac" file="Tuno-mac.zip" />
            <DownloadCard icon="Smartphone" title="Tuno for Android" info=android href="/api/app/download/android" file="Tuno.apk" />
        </div>
    }
}

#[component]
fn DownloadCard(icon: &'static str, title: &'static str, info: crate::query::Query<Option<AppInfo>>, href: &'static str, file: &'static str) -> impl IntoView {
    let got = move || info.data.get().flatten();
    let subtitle = Signal::derive(move || match (info.data.get(), got()) {
        (None, _) => "Checking...".to_string(),
        (_, Some(i)) => format!("Version {} · {}", i.version, fmt_bytes(i.size)),
        _ => "Not published yet".to_string(),
    });
    view! {
        <Card icon=icon title=title subtitle=subtitle>
            <div class="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
                <p class="line-clamp-2 min-w-0 text-sm text-muted">{move || got().and_then(|i| i.notes).unwrap_or_default()}</p>
                {move || got().map(|_| view! { <a href=href download=file class="btn-subtle shrink-0"><Icon name="Download" class="h-4 w-4" />" Download"</a> })}
            </div>
        </Card>
    }
}
