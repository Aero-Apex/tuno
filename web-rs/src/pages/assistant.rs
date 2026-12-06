use crate::{
    api::{api, PendingChange, Settings},
    components::page::{Page, PageBar},
    icons::Icon,
    query::{invalidate_all, use_query},
    store_ui::use_ui,
};
use leptos::{html, prelude::*, task::spawn_local};
use leptos_router::components::A;

#[derive(Clone, Debug, PartialEq)]
struct Change {
    id: String,
    description: String,
    status: &'static str, // waiting | working | approved | rejected | failed
    message: String,
}

#[derive(Clone, Debug, PartialEq)]
struct Turn {
    user: bool,
    content: String,
    changes: Vec<Change>,
    notes: Vec<String>,
}

const STARTERS: [&str; 3] = ["Make a playlist of my most played songs", "Find calm songs in my library and put them in a playlist", "Search Spotify for workout playlists"];

/// Chat with the in-app assistant. It can read your library and propose playlists and downloads; you approve each one (unless bypass is on).
#[component]
pub fn AssistantPage() -> impl IntoView {
    let ui = use_ui();
    let settings = use_query::<Settings, _>("settings", || Some(String::new()), || api::settings());
    let turns = RwSignal::new(Vec::<Turn>::new());
    let input = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let end = NodeRef::<html::Div>::new();

    Effect::new(move |_| {
        turns.track();
        busy.track();
        if let Some(el) = end.get() {
            el.scroll_into_view_with_bool(false);
        }
    });

    let patch_change = move |turn: usize, id: &str, f: &dyn Fn(&mut Change)| {
        turns.update(|ts| {
            if let Some(t) = ts.get_mut(turn) {
                for c in t.changes.iter_mut().filter(|c| c.id == id) {
                    f(c);
                }
            }
        });
    };

    let send = move |text: Option<String>| {
        let message = text.unwrap_or_else(|| input.get_untracked()).trim().to_string();
        if message.is_empty() || busy.get_untracked() {
            return;
        }
        turns.update(|t| t.push(Turn { user: true, content: message, changes: vec![], notes: vec![] }));
        input.set(String::new());
        busy.set(true);
        let history: Vec<(String, String)> = turns.get_untracked().iter().map(|t| ((if t.user { "user" } else { "assistant" }).to_string(), t.content.clone())).collect();
        spawn_local(async move {
            match api::assistant_chat(&history).await {
                Ok(reply) => {
                    let had_done = !reply.done.is_empty();
                    turns.update(|t| {
                        t.push(Turn {
                            user: false,
                            content: reply.reply,
                            changes: reply.pending.into_iter().map(|PendingChange { id, description }| Change { id, description, status: "waiting", message: String::new() }).collect(),
                            notes: reply.done.into_iter().map(|d| format!("Done: {}", d.description)).collect(),
                        })
                    });
                    if had_done {
                        invalidate_all();
                    }
                }
                Err(e) => ui.error(e),
            }
            busy.set(false);
        });
    };

    let decide = move |turn: usize, id: String, approve: bool| {
        patch_change(turn, &id, &|c| c.status = "working");
        spawn_local(async move {
            let res = if approve { api::approve_change(&id).await.map(|_| ()) } else { api::reject_change(&id).await.map(|_| ()) };
            match res {
                Ok(()) => {
                    patch_change(turn, &id, &|c| c.status = if approve { "approved" } else { "rejected" });
                    if approve {
                        invalidate_all();
                    }
                }
                Err(e) => patch_change(turn, &id, &|c| {
                    c.status = "failed";
                    c.message = e.clone();
                }),
            }
        });
    };

    view! {
        <Page bar=move || view! { <PageBar back=false solid=true /> }>
            <div class="mx-auto flex max-w-3xl flex-col gap-5">
                <h1 class="flex items-center gap-2 text-3xl font-extrabold tracking-tight"><Icon name="Bot" class="h-7 w-7 text-accent" />" Assistant"</h1>
                <p class="text-sm text-muted">
                    {move || if settings.data.with(|s| s.as_ref().map(|s| s.assistant_bypass).unwrap_or(false)) { "Bypass permissions is on, so changes happen straight away." } else { "Every change waits for your approval." }}
                    " "
                    <A href="/settings?tab=assistant" attr:class="font-semibold text-text hover:underline">"Change in Settings"</A>
                </p>

                {move || turns.with(|t| t.is_empty()).then(|| view! {
                    <div class="flex flex-col gap-2">
                        <p class="mb-1 text-base text-text/90">"Ask about your music. Try one of these:"</p>
                        {STARTERS.into_iter().map(|s| view! {
                            <button on:click=move |_| send(Some(s.to_string())) class="w-full rounded-lg bg-elevated px-4 py-3 text-left text-[15px] text-text ring-1 ring-text/10 transition-colors hover:bg-text/10 md:w-auto md:self-start">{s}</button>
                        }).collect_view()}
                    </div>
                })}

                {move || turns.get().into_iter().enumerate().map(|(i, t)| {
                    if t.user {
                        view! { <div class="ml-auto max-w-[85%] whitespace-pre-wrap rounded-lg bg-accent/15 px-4 py-2">{t.content}</div> }.into_any()
                    } else {
                        view! {
                            <div class="flex max-w-[92%] flex-col gap-3">
                                <div class="whitespace-pre-wrap rounded-lg bg-text/5 px-4 py-3">{t.content}</div>
                                {t.notes.into_iter().map(|n| view! { <p class="px-1 text-sm text-muted">{n}</p> }).collect_view()}
                                {t.changes.into_iter().map(|c| {
                                    let (a, r) = (c.id.clone(), c.id.clone());
                                    view! {
                                        <div class="rounded-lg bg-elevated p-3 ring-1 ring-text/10">
                                            <div class="text-sm font-medium">{c.description.clone()}</div>
                                            <div class="mt-2 flex flex-wrap items-center gap-2 text-sm">
                                                {(c.status == "waiting").then(|| view! {
                                                    <button on:click=move |_| decide(i, a.clone(), true) class="btn-accent">"Approve"</button>
                                                    <button on:click=move |_| decide(i, r.clone(), false) class="btn-subtle">"Reject"</button>
                                                })}
                                                {(c.status == "working").then(|| view! { <Icon name="Loader2" class="h-4 w-4 animate-spin text-muted" /> })}
                                                {(c.status == "approved").then(|| view! { <span class="flex items-center gap-1 font-semibold text-accent"><Icon name="Check" class="h-4 w-4" />" Done"</span> })}
                                                {(c.status == "rejected").then(|| view! { <span class="text-muted">"Rejected"</span> })}
                                                {(c.status == "failed").then(|| view! { <span class="text-red-400">{c.message.clone()}</span> })}
                                            </div>
                                        </div>
                                    }
                                }).collect_view()}
                            </div>
                        }.into_any()
                    }
                }).collect_view()}

                {move || busy.get().then(|| view! { <div class="flex items-center gap-2 text-sm text-muted"><Icon name="Loader2" class="h-4 w-4 animate-spin" />" Thinking…"</div> })}
                <div node_ref=end></div>

                <form
                    on:submit=move |e| { e.prevent_default(); send(None); }
                    class="sticky bottom-4 flex items-end gap-2 rounded-lg bg-elevated p-2 shadow-xl ring-1 ring-text/10 max-md:bottom-[calc(140px+env(safe-area-inset-bottom))]"
                >
                    <textarea
                        prop:value=move || input.get()
                        on:input=move |e| input.set(event_target_value(&e))
                        on:keydown=move |e| if e.key() == "Enter" && !e.shift_key() { e.prevent_default(); send(None); }
                        rows=2 maxlength=4000 placeholder="Ask for a playlist, a song or a search…"
                        class="min-h-[2.5rem] flex-1 resize-none bg-transparent p-2 outline-none"
                    ></textarea>
                    <button type="submit" disabled=move || busy.get() || input.get().trim().is_empty() class="btn-accent" aria-label="Send"><Icon name="Send" class="h-4 w-4" /></button>
                </form>
            </div>
        </Page>
    }
}
