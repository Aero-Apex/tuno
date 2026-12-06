use crate::{
    components::{cover::Cover, equalizer::Equalizer},
    icons::Icon,
    play_context::use_context_name,
    player::{use_player, QueueItem},
    store_ui::use_ui,
};
use leptos::prelude::*;

#[component]
pub fn QueueList(#[prop(optional)] compact: bool) -> impl IntoView {
    let p = use_player();
    let ctx = use_context_name();
    let drag = RwSignal::new(None::<usize>);

    let row = move |q: QueueItem, i: usize, is_current: bool| {
        let qid = q.qid.clone();
        let title = q.title();
        view! {
            <div
                draggable=if is_current { "false" } else { "true" }
                on:dragstart=move |_| drag.set(Some(i))
                on:dragover=move |e| { if drag.get_untracked().is_some() { e.prevent_default(); } }
                on:drop=move |_| {
                    if let Some(d) = drag.get_untracked() { if d != i { p.move_in_queue(d, i); } }
                    drag.set(None);
                }
                on:dblclick=move |_| p.jump_to(i)
                class="group flex items-center gap-3 rounded-md p-2 hover:bg-text/10"
            >
                <button on:click=move |_| if is_current { p.toggle() } else { p.jump_to(i) } class="relative shrink-0" aria-label=format!("Play {title}")>
                    <Cover src=q.cover() class="h-12 w-12 shadow-none" />
                    <span class=move || format!("cover absolute inset-0 items-center justify-center bg-black/50 {}", if is_current && p.playing.get() { "flex" } else { "hidden group-hover:flex" })>
                        {move || if is_current && p.playing.get() { view! { <Equalizer /> }.into_any() } else { view! { <Icon name="Play" fill=true class="h-4 w-4 text-white" /> }.into_any() }}
                    </span>
                </button>
                <div class="min-w-0 flex-1 cursor-default" on:click=move |_| if compact { p.jump_to(i) }>
                    <div class=format!("truncate {}", if is_current { "text-accent" } else { "" })>{q.title()}</div>
                    <div class="truncate text-sm text-muted">{q.artist()}</div>
                </div>
                {(!is_current).then(|| {
                    let qid = qid.clone();
                    view! {
                        <Icon name="GripVertical" class="h-4 w-4 shrink-0 cursor-grab text-muted opacity-0 group-hover:opacity-100 max-md:hidden" />
                        <button on:click=move |_| p.remove_from_queue(&qid) class="icon-btn p-1 opacity-0 group-hover:opacity-100 max-md:opacity-100" aria-label="Remove from queue">
                            <Icon name="X" class="h-4 w-4" />
                        </button>
                    }
                })}
            </div>
        }
    };

    move || {
        let queue = p.queue.get();
        let index = p.index.get();
        if queue.is_empty() {
            return view! {
                <div class="px-4 py-16 text-center">
                    <div class="text-xl font-bold">"Add to your queue"</div>
                    <p class="mt-2 text-sm text-muted">"Tap “Add to queue” from a song's menu to see it here."</p>
                </div>
            }.into_any();
        }
        let current = queue.get(index).cloned();
        let upcoming: Vec<(usize, QueueItem)> = queue.iter().cloned().enumerate().skip(index + 1).take(300).collect();
        view! {
            <div>
                {current.map(|c| view! { <h3 class="px-2 pb-2 pt-2 font-bold">"Now playing"</h3> {row(c, index, true)} })}
                {(!upcoming.is_empty()).then(|| view! {
                    <div class="flex items-center justify-between gap-2 px-2 pb-2 pt-6">
                        <h3 class="truncate font-bold">{move || format!("Next from: {}", ctx.get().0)}</h3>
                        <button on:click=move |_| p.clear_queue() class="shrink-0 text-sm font-bold text-muted hover:text-text hover:underline">"Clear queue"</button>
                    </div>
                    {upcoming.into_iter().map(|(i, q)| row(q, i, false)).collect_view()}
                })}
            </div>
        }.into_any()
    }
}

#[component]
pub fn QueuePanel() -> impl IntoView {
    let ui = use_ui();
    view! {
        <aside class="panel flex h-full w-[300px] shrink-0 flex-col max-lg:hidden xl:w-[340px] 2xl:w-[400px]">
            <div class="flex h-16 shrink-0 items-center justify-between px-4">
                <h2 class="font-bold">"Queue"</h2>
                <button on:click=move |_| ui.set_right_panel(None) class="icon-btn hover:bg-text/10" aria-label="Close queue"><Icon name="X" class="h-5 w-5" /></button>
            </div>
            <div class="min-h-0 flex-1 overflow-y-auto px-2 pb-4"><QueueList /></div>
        </aside>
    }
}
