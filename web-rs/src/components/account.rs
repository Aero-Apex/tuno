use crate::{
    actions::{navigate, use_actions},
    api::{api, MeReply},
    auth::use_auth,
    components::{
        menu::{Menu, MenuHandle, MenuItem},
        sidebar::use_active_jobs,
    },
    query::use_query,
    util::{desktop_app, fmt_bytes},
};
use leptos::{prelude::*, task::spawn_local};

const AVATAR_COLORS: [&str; 6] = ["#f573a0", "#ff7a4d", "#ffc864", "#9cf0e1", "#b49bc8", "#7fb2ff"];

/// A stable color per name, the same one the Android app picks.
pub fn avatar_color(name: &str) -> &'static str {
    // Java's String.hashCode, so both apps agree.
    let mut h: i32 = 0;
    for u in name.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(u as i32);
    }
    AVATAR_COLORS[((h & 0x7fffffff) as usize) % AVATAR_COLORS.len()]
}

#[component]
pub fn Avatar(#[prop(into)] name: String, #[prop(into, default = "h-8 w-8 text-sm".into())] class: String) -> impl IntoView {
    let first = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    view! {
        <span class=format!("flex shrink-0 items-center justify-center rounded-full font-bold text-black {class}") style=format!("background:{}", avatar_color(&name))>{first}</span>
    }
}

/// Your avatar; opens the account menu (account, settings, downloads, log out).
#[component]
pub fn AccountButton(#[prop(optional)] ring: bool, #[prop(into, default = String::new())] class: String) -> impl IntoView {
    let auth = use_auth();
    let actions = use_actions();
    let menu = MenuHandle::new();
    let active = use_active_jobs();
    let me = use_query::<MeReply, _>("me", move || menu.at.get().map(|_| String::new()), || api::me());

    move || {
        let user = auth.user.get()?;
        let name = user.name.clone();
        let quota = user.quota_bytes;
        let cls = format!("relative flex shrink-0 items-center justify-center rounded-full transition-transform hover:scale-105 {} {class}", if ring { "h-12 w-12 bg-elevated" } else { "" });
        let n = active.get();
        Some(view! {
            <button
                on:click=move |e| menu.open(&e)
                class=cls
                title={if n > 0 { format!("{} · {n} downloading", user.name) } else { user.name.clone() }}
                aria-label="Account"
            >
                <Avatar name=name.clone() />
                {(n > 0).then(|| view! { <span class="absolute -right-1 -top-1 min-w-[18px] rounded-full bg-accent px-1 text-center text-[11px] font-bold leading-[18px] text-on-accent md:hidden">{n}</span> })}
            </button>
            <Show when=move || menu.is_open()>
                {
                    let header = format!("{} · {}", name, me.get().map(|m| format!("{} of {}", fmt_bytes(m.used), fmt_bytes(quota))).unwrap_or_else(|| "Account".into()));
                    let n = active.get_untracked();
                    let mut items = vec![
                        MenuItem::new(header, Some("UserRound"), || navigate("/settings?tab=account")),
                        MenuItem::new("Assistant", Some("Bot"), || navigate("/assistant")),
                        MenuItem::new("Settings", Some("Settings"), || navigate("/settings")),
                        MenuItem::new("Appearance", Some("Palette"), || navigate("/settings?tab=appearance")),
                        MenuItem::new("Storage", Some("HardDrive"), || navigate("/settings?tab=storage")),
                        MenuItem::new(if n > 0 { format!("Downloads · {n} in progress") } else { "Downloads".into() }, Some("Download"), || navigate("/downloads")),
                        MenuItem::new("Download from link", Some("Link2"), move || actions.ui.open_import("", None)),
                        MenuItem::new("Keyboard shortcuts", Some("Keyboard"), || navigate("/settings?tab=shortcuts")),
                        MenuItem::divider(),
                    ];
                    // On this PC the owner signs in automatically, so there's no sign-in to come back to.
                    if !desktop_app().map(|a| a.platform == "windows" && a.local).unwrap_or(false) {
                        items.push(MenuItem::new("Log out", Some("LogOut"), move || {
                            spawn_local(async move { auth.logout().await });
                        }));
                    }
                    view! { <Menu handle=menu items=items /> }
                }
            </Show>
        })
    }
}
