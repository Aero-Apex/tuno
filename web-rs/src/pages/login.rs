use crate::{auth::use_auth, icons::{Icon, LogoMark}, util};
use leptos::{html, prelude::*, task::spawn_local};

/// Shown when nobody is signed in. The password alone decides which account (and library) opens.
#[component]
pub fn LoginPage() -> impl IntoView {
    let auth = use_auth();
    let password = RwSignal::new(String::new());
    let show = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let input = NodeRef::<html::Input>::new();

    Effect::new(move |_| {
        if let Some(i) = input.get() {
            let _ = i.focus();
        }
        util::document().set_title("Tuno · Log in");
    });

    let submit = move || {
        let pw = password.get_untracked();
        if pw.is_empty() || busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            if let Err(e) = auth.login(&pw).await {
                error.set(Some(e));
                password.set(String::new());
                if let Some(i) = input.get_untracked() {
                    let _ = i.focus();
                }
            }
            busy.set(false);
        });
    };

    view! {
        <div class="relative flex min-h-full items-center justify-center overflow-hidden bg-bg px-4 py-10">
            // soft accent glow behind the card
            <div
                class="pointer-events-none absolute left-1/2 top-[-20%] h-[70vh] w-[70vh] -translate-x-1/2 rounded-full opacity-40 blur-3xl"
                style="background: radial-gradient(circle, rgb(var(--c-accent) / 0.55), transparent 65%)"
                aria-hidden="true"
            ></div>
            <form on:submit=move |e| { e.prevent_default(); submit(); } class="relative w-full max-w-sm animate-fade-in rounded-xl bg-elevated/80 p-8 shadow-2xl ring-1 ring-text/10 backdrop-blur">
                <div class="mb-8 flex flex-col items-center text-center">
                    <LogoMark class="mb-4 h-16 w-16 drop-shadow-[0_8px_24px_rgb(var(--c-accent)/0.45)]" />
                    <h1 class="text-3xl font-extrabold tracking-tight">"Tuno"</h1>
                    <p class="mt-2 text-sm text-muted">"Enter your password to open your music."</p>
                </div>

                <label class="block">
                    <span class="sr-only">"Password"</span>
                    <div class="relative">
                        <Icon name="LockKeyhole" class="pointer-events-none absolute left-3.5 top-1/2 h-5 w-5 -translate-y-1/2 text-muted" />
                        <input
                            node_ref=input
                            type=move || if show.get() { "text" } else { "password" }
                            prop:value=move || password.get()
                            on:input=move |e| { password.set(event_target_value(&e)); error.set(None); }
                            autocomplete="current-password"
                            placeholder="Password"
                            class=move || format!("h-12 w-full rounded-full bg-bg/80 pl-11 pr-12 text-text outline-none ring-1 placeholder:text-muted focus:ring-2 {}", if error.get().is_some() { "ring-red-500/70" } else { "ring-text/15 focus:ring-accent" })
                        />
                        <button
                            type="button"
                            on:click=move |_| show.update(|s| *s = !*s)
                            class="icon-btn absolute right-1.5 top-1/2 -translate-y-1/2"
                            aria-label=move || if show.get() { "Hide password" } else { "Show password" }
                        >
                            {move || if show.get() { view! { <Icon name="EyeOff" class="h-5 w-5" /> }.into_any() } else { view! { <Icon name="Eye" class="h-5 w-5" /> }.into_any() }}
                        </button>
                    </div>
                </label>

                <p class=move || format!("mt-3 min-h-5 text-center text-sm text-red-400 {}", if error.get().is_some() { "" } else { "invisible" }) role="alert">
                    {move || error.get().unwrap_or_else(|| ".".into())}
                </p>

                <button disabled=move || busy.get() || password.get().is_empty() class="btn-accent mt-2 h-12 w-full text-base">
                    {move || busy.get().then(|| view! { <Icon name="Loader2" class="h-5 w-5 animate-spin" /> })}
                    "Log in"
                </button>
            </form>
        </div>
    }
}
