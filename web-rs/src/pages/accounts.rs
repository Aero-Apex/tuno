use crate::{
    api::{api, AdminUser, MeReply},
    auth::use_auth,
    components::dialogs::Modal,
    icons::Icon,
    query::{invalidate, use_query},
    store_ui::use_ui,
    util::{fmt_ago, fmt_bytes, plural},
};
use leptos::{prelude::*, task::spawn_local};
use serde_json::json;

const DISCORD_INVITE: &str = "https://discord.gg/cwPg8mhSWX";
const GB: f64 = 1024.0 * 1024.0 * 1024.0;

fn gb(bytes: f64) -> f64 {
    let m = if bytes < GB { 100.0 } else { 10.0 };
    (bytes / GB * m).round() / m
}

/// A bar showing how much of an account's storage limit is used.
#[component]
pub fn QuotaBar(#[prop(into)] used: Signal<f64>, #[prop(into)] quota: Signal<f64>, #[prop(into, default = String::new())] class: String) -> impl IntoView {
    let pct = move || if quota.get() > 0.0 { (used.get() / quota.get() * 100.0).min(100.0) } else { 0.0 };
    view! {
        <div class=class>
            <div class="mb-1.5 flex justify-between text-sm">
                <span><b>{move || fmt_bytes(used.get())}</b>" "<span class="text-muted">{move || format!("of {} GB used", gb(quota.get()))}</span></span>
                <span class=move || { if pct() >= 100.0 { "font-semibold text-red-400" } else { "text-muted" } }>
                    {move || if pct() >= 100.0 { "Full".to_string() } else { format!("{} left", fmt_bytes((quota.get() - used.get()).max(0.0))) }}
                </span>
            </div>
            <div class="h-2 overflow-hidden rounded-full bg-text/10">
                <div
                    class=move || format!("h-full rounded-full transition-all {}", if pct() >= 100.0 { "bg-red-500" } else if pct() >= 85.0 { "bg-amber-400" } else { "bg-accent" })
                    style=move || format!("width: {}%", pct().max(if used.get() > 0.0 { 1.0 } else { 0.0 }))
                ></div>
            </div>
        </div>
    }
}

/// Settings → Account: who is signed in, how much space is left, log out.
#[component]
pub fn Account() -> impl IntoView {
    let auth = use_auth();
    let me = use_query::<MeReply, _>("me", || Some(String::new()), || api::me());
    let used = Signal::derive(move || me.data.with(|m| m.as_ref().map(|m| m.used).unwrap_or(0.0)));
    let quota = Signal::derive(move || auth.user.with(|u| u.as_ref().map(|u| u.quota_bytes).unwrap_or(0.0)));
    move || {
        let user = auth.user.get()?;
        Some(view! {
            <div class="space-y-8">
                <div class="flex items-center gap-4 rounded-lg bg-text/5 p-5">
                    <div class="flex h-14 w-14 shrink-0 items-center justify-center rounded-full bg-accent text-2xl font-extrabold text-on-accent">{user.name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default()}</div>
                    <div class="min-w-0 flex-1">
                        <div class="flex items-center gap-2 text-xl font-bold">
                            <span class="truncate">{user.name.clone()}</span>
                            {user.is_admin.then(|| view! { <span class="flex items-center gap-1 rounded-full bg-amber-400/15 px-2 py-0.5 text-xs font-semibold text-amber-300"><Icon name="Crown" class="h-3.5 w-3.5" />" Admin"</span> })}
                        </div>
                        <div class="text-sm text-muted">"Your songs, playlists and theme are private to this account."</div>
                    </div>
                </div>
                <section>
                    <h2 class="mb-3 text-xl font-bold">"Storage"</h2>
                    <QuotaBar used=used quota=quota />
                    <p class="mt-2 text-sm text-muted">"When it's full, new downloads stop. Free up space in the Storage tab."</p>
                </section>
                <section>
                    <h2 class="mb-3 text-xl font-bold">"Community"</h2>
                    <a href=DISCORD_INVITE target="_blank" rel="noopener noreferrer" class="btn-ghost"><Icon name="MessageCircle" class="h-4 w-4" />" Join the Tuno Discord"</a>
                    <p class="mt-2 text-sm text-muted">"Release news, help and bug reports."</p>
                </section>
                <button on:click=move |_| spawn_local(async move { auth.logout().await }) class="btn-ghost"><Icon name="LogOut" class="h-4 w-4" />" Log out"</button>
            </div>
        })
    }
}

#[derive(Clone, PartialEq)]
enum Editing {
    New,
    Edit(AdminUser),
}

/// Settings → Users (admin): accounts, their passwords and storage limits.
#[component]
pub fn Users() -> impl IntoView {
    let auth = use_auth();
    let ui = use_ui();
    let users = use_query::<Vec<AdminUser>, _>("users", || Some(String::new()), || api::users());
    let editing = RwSignal::new(None::<Editing>);
    let my_id = Signal::derive(move || auth.user.with(|u| u.as_ref().map(|u| u.id)));

    let remove = move |u: AdminUser| {
        let (id, name) = (u.user.id, u.user.name.clone());
        ui.ask(
            format!("Delete “{}”?", u.user.name),
            format!("This deletes the account and all its {} ({}) and playlists from the server. It cannot be undone.", plural(u.songs, "song"), fmt_bytes(u.used_bytes)),
            "Delete account",
            true,
            move || {
                let name = name.clone();
                spawn_local(async move {
                    match api::delete_user(id).await {
                        Ok(_) => {
                            invalidate(&["users"]);
                            ui.success(format!("Deleted “{name}”"));
                        }
                        Err(e) => ui.error(e),
                    }
                });
            },
        );
    };

    view! {
        <div>
            <div class="mb-4 flex items-end justify-between gap-4">
                <div>
                    <h2 class="text-xl font-bold">"Accounts"</h2>
                    <p class="mt-1 text-sm text-muted">"Each password opens its own private library with its own storage limit."</p>
                </div>
                <button on:click=move |_| editing.set(Some(Editing::New)) class="btn-accent shrink-0"><Icon name="Plus" class="h-4 w-4" />" Add account"</button>
            </div>
            <div class="space-y-2">
                {move || users.get().unwrap_or_default().into_iter().map(|u| {
                    let (u1, u2) = (u.clone(), u.clone());
                    let is_me = Some(u.user.id) == my_id.get();
                    let label_edit = format!("Edit {}", u.user.name);
                    let label_del = format!("Delete {}", u.user.name);
                    view! {
                        <div class="rounded-lg bg-text/5 p-4">
                            <div class="mb-3 flex items-center gap-3">
                                <div class="flex h-10 w-10 shrink-0 items-center justify-center rounded-full bg-text/10 font-bold">{u.user.name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default()}</div>
                                <div class="min-w-0 flex-1">
                                    <div class="flex items-center gap-2 font-semibold">
                                        <span class="truncate">{u.user.name.clone()}</span>
                                        {u.user.is_admin.then(|| view! { <Icon name="Crown" class="h-4 w-4 shrink-0 text-amber-300" /> })}
                                        {is_me.then(|| view! { <span class="text-xs font-normal text-muted">"(you)"</span> })}
                                    </div>
                                    <div class="text-sm text-muted">{format!("{} · {}", plural(u.songs, "song"), u.last_seen.map(|t| format!("active {}", fmt_ago(t))).unwrap_or_else(|| "never signed in".into()))}</div>
                                </div>
                                <button on:click=move |_| editing.set(Some(Editing::Edit(u1.clone()))) class="icon-btn" title="Edit" aria-label=label_edit><Icon name="Pencil" class="h-4 w-4" /></button>
                                {(!is_me).then(|| view! { <button on:click=move |_| remove(u2.clone()) class="icon-btn hover:text-red-400" title="Delete account" aria-label=label_del><Icon name="Trash2" class="h-4 w-4" /></button> })}
                            </div>
                            <QuotaBar used=u.used_bytes quota=u.user.quota_bytes />
                        </div>
                    }
                }).collect_view()}
            </div>
            {move || editing.get().map(|e| view! { <UserDialog editing=e on_close=move || editing.set(None) /> })}
        </div>
    }
}

#[component]
fn UserDialog(editing: Editing, #[prop(into)] on_close: Callback<()>) -> impl IntoView {
    let ui = use_ui();
    let auth = use_auth();
    let (existing, is_new) = match &editing {
        Editing::New => (None, true),
        Editing::Edit(u) => (Some(u.clone()), false),
    };
    let is_self = existing.as_ref().map(|u| Some(u.user.id) == auth.user.get_untracked().map(|u| u.id)).unwrap_or(false);
    let id = existing.as_ref().map(|u| u.user.id).unwrap_or(0);
    let title = if is_new { "Add account".to_string() } else { format!("Edit “{}”", existing.as_ref().map(|u| u.user.name.clone()).unwrap_or_default()) };
    let name = RwSignal::new(existing.as_ref().map(|u| u.user.name.clone()).unwrap_or_default());
    let password = RwSignal::new(String::new());
    let quota = RwSignal::new(existing.as_ref().map(|u| gb(u.user.quota_bytes).to_string()).unwrap_or_else(|| "1".into()));
    let admin = RwSignal::new(existing.as_ref().map(|u| u.user.is_admin).unwrap_or(false));
    let busy = RwSignal::new(false);

    let save = move || {
        busy.set(true);
        spawn_local(async move {
            let (n, pw, q, a) = (name.get_untracked(), password.get_untracked(), quota.get_untracked().parse::<f64>().unwrap_or(1.0), admin.get_untracked());
            let res = if is_new {
                api::create_user(&n, &pw, q, a).await.map(|_| format!("Created “{n}”"))
            } else {
                let mut patch = json!({ "name": n, "quotaGb": q, "isAdmin": a });
                if !pw.is_empty() {
                    patch["password"] = json!(pw);
                }
                api::update_user(id, patch).await.map(|_| if pw.is_empty() { "Saved".to_string() } else { "Saved. The account was signed out everywhere.".to_string() })
            };
            match res {
                Ok(msg) => {
                    ui.success(msg);
                    invalidate(&["users", "me"]);
                    auth.check().await;
                    on_close.run(());
                }
                Err(e) => ui.error(e),
            }
            busy.set(false);
        });
    };

    view! {
        <Modal on_close=on_close title=title>
            <form on:submit=move |e| { e.prevent_default(); save(); } class="space-y-4">
                <label class="block"><span class="label">"Name"</span>
                    <div class="relative mt-1.5">
                        <Icon name="UserRound" class="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-muted" />
                        <input prop:value=move || name.get() on:input=move |e| name.set(event_target_value(&e)) required=true maxlength=60 placeholder="e.g. Guest" class="input pl-9" />
                    </div>
                </label>
                <label class="block"><span class="label">{if is_new { "Password" } else { "New password" }}</span>
                    <div class="relative mt-1.5">
                        <Icon name="KeyRound" class="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-muted" />
                        <input prop:value=move || password.get() on:input=move |e| password.set(event_target_value(&e)) required=is_new minlength=6 autocomplete="new-password"
                            placeholder=if is_new { "At least 6 characters" } else { "Leave empty to keep the current one" } class="input pl-9 font-mono" />
                    </div>
                    <span class="mt-1 block text-xs text-muted">"The password is how this person logs in — each account needs a different one."</span>
                </label>
                <label class="block"><span class="label">"Storage limit (GB)"</span>
                    <input type="number" min="0.1" step="0.1" prop:value=move || quota.get() on:input=move |e| quota.set(event_target_value(&e)) required=true class="input mt-1.5 w-40" />
                </label>
                <label class=format!("flex items-center gap-3 text-sm {}", if is_self { "opacity-50" } else { "cursor-pointer" })>
                    <input type="checkbox" prop:checked=move || admin.get() disabled=is_self on:change=move |e| admin.set(event_target_checked(&e)) class="h-4 w-4 accent-[rgb(var(--c-accent))]" />
                    "Admin (can manage accounts and server settings)"
                </label>
                <div class="flex justify-end gap-2 pt-2">
                    <button type="button" on:click=move |_| on_close.run(()) class="btn-subtle">"Cancel"</button>
                    <button disabled=move || busy.get() class="btn-accent">{if is_new { "Create account" } else { "Save" }}</button>
                </div>
            </form>
        </Modal>
    }
}
