use crate::{icons::Icon, util};
use leptos::{ev, html, prelude::*};
use std::sync::Arc;
use wasm_bindgen::JsCast;

#[derive(Clone, Default)]
pub struct MenuItem {
    pub label: String,
    /// A lucide icon name.
    pub icon: Option<&'static str>,
    pub on_click: Option<Arc<dyn Fn() + Send + Sync>>,
    pub danger: bool,
    pub disabled: bool,
    pub submenu: Vec<MenuItem>,
    pub divider: bool,
}

impl MenuItem {
    pub fn new(label: impl Into<String>, icon: Option<&'static str>, on_click: impl Fn() + Send + Sync + 'static) -> Self {
        MenuItem { label: label.into(), icon, on_click: Some(Arc::new(on_click)), ..Default::default() }
    }
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
    pub fn divider() -> Self {
        MenuItem { divider: true, ..Default::default() }
    }
    pub fn sub(label: impl Into<String>, icon: Option<&'static str>, items: Vec<MenuItem>) -> Self {
        MenuItem { label: label.into(), icon, submenu: items, ..Default::default() }
    }
}

/// Where a menu is open (screen position), or None when closed.
#[derive(Clone, Copy)]
pub struct MenuHandle {
    pub at: RwSignal<Option<(f64, f64)>>,
}

impl MenuHandle {
    pub fn new() -> Self {
        MenuHandle { at: RwSignal::new(None) }
    }
    pub fn is_open(&self) -> bool {
        self.at.get().is_some()
    }
    /// Opens at the pointer; use from `on:click` / `on:contextmenu`.
    pub fn open(&self, e: &web_sys::MouseEvent) {
        e.prevent_default();
        e.stop_propagation();
        self.at.set(Some((e.client_x() as f64, e.client_y() as f64)));
    }
    pub fn close(&self) {
        self.at.set(None);
    }
}

/// A small floating context menu that keeps itself on screen. Render it while the handle is open.
#[component]
pub fn Menu(handle: MenuHandle, items: Vec<MenuItem>) -> impl IntoView {
    let node = NodeRef::<html::Div>::new();
    let sub = RwSignal::new(None::<usize>);
    let pos = RwSignal::new(handle.at.get_untracked());
    let sub_flip = RwSignal::new(false);
    let sub_dy = RwSignal::new(0.0f64);
    let sub_node = NodeRef::<html::Div>::new();

    // Keep the menu fully on screen once it has a size.
    Effect::new(move |_| {
        let (Some((x, y)), Some(el)) = (handle.at.get(), node.get()) else { return };
        let r = el.get_bounding_client_rect();
        let w = util::window();
        let (iw, ih) = (w.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(1000.0), w.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(800.0));
        pos.set(Some((x.min(iw - r.width() - 8.0).max(8.0), y.min(ih - r.height() - 8.0).max(8.0))));
    });

    // Keep the submenu on screen: open it to the left near the right edge, and nudge it up near the bottom.
    Effect::new(move |_| {
        sub.track();
        pos.track();
        let (Some(el), Some(menu)) = (sub_node.get(), node.get()) else { return };
        if util::media_matches("(max-width: 639px)") {
            sub_flip.set(false);
            sub_dy.set(0.0);
            return;
        }
        let w = util::window();
        let (iw, ih) = (w.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(1000.0), w.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(800.0));
        let top = el.parent_element().map(|p| p.get_bounding_client_rect().top()).unwrap_or(0.0);
        let dy = (8.0 - top).max((ih - 8.0 - (top + el.offset_height() as f64)).min(0.0));
        sub_dy.set(dy);
        sub_flip.set(menu.get_bounding_client_rect().right() + el.offset_width() as f64 + 4.0 > iw - 8.0);
    });

    let close_h = window_event_listener(ev::pointerdown, move |e| {
        let inside = node.get_untracked().map(|n| e.target().and_then(|t| t.dyn_into::<web_sys::Node>().ok()).map(|t| n.contains(Some(&t))).unwrap_or(false)).unwrap_or(false);
        if !inside {
            handle.close();
        }
    });
    let esc_h = window_event_listener(ev::keydown, move |e| {
        if e.key() == "Escape" {
            handle.close();
        }
    });
    let resize_h = window_event_listener(ev::resize, move |_| handle.close());
    on_cleanup(move || {
        close_h.remove();
        esc_h.remove();
        resize_h.remove();
    });

    let list = items;
    let sub_class = move |_: ()| {
        format!(
            "absolute top-0 z-10 max-h-72 min-w-[200px] overflow-y-auto rounded-md bg-elevated p-1 shadow-2xl ring-1 ring-black/20 max-sm:left-auto max-sm:right-0 max-sm:top-full max-sm:ml-0 max-sm:mr-0 {}",
            if sub_flip.get() { "right-full mr-1" } else { "left-full ml-1" }
        )
    };

    view! {
        <leptos::portal::Portal>
            <div
                node_ref=node
                style=move || {
                    let (x, y) = pos.get().or(handle.at.get()).unwrap_or((0.0, 0.0));
                    format!("left:{x}px;top:{y}px")
                }
                class="fixed z-[100] min-w-[220px] max-w-[300px] animate-fade-in rounded-md bg-elevated p-1 text-sm shadow-2xl ring-1 ring-black/20"
                on:contextmenu=move |e| e.prevent_default()
            >
                {list.clone().into_iter().enumerate().map(|(i, item)| {
                    if item.divider {
                        return view! { <div class="my-1 h-px bg-text/10"></div> }.into_any();
                    }
                    let has_sub = !item.submenu.is_empty();
                    let on_click = item.on_click.clone();
                    let submenu = item.submenu.clone();
                    view! {
                        <div class="relative" on:mouseenter=move |_| sub.set(if has_sub { Some(i) } else { None })>
                            <button
                                disabled=item.disabled
                                on:click=move |_| {
                                    // Hover already opened it (and a tap fires hover first), so a click must keep it open, not toggle it shut.
                                    if has_sub {
                                        sub.set(Some(i));
                                        return;
                                    }
                                    if let Some(f) = &on_click {
                                        f();
                                    }
                                    handle.close();
                                }
                                class=format!("flex w-full items-center gap-3 rounded-sm px-3 py-2 text-left transition-colors hover:bg-text/10 disabled:opacity-40 {}", if item.danger { "text-red-400" } else { "text-text" })
                            >
                                {item.icon.map(|n| view! { <span class="flex h-4 w-4 shrink-0 items-center justify-center text-muted"><Icon name=n class="h-4 w-4" /></span> })}
                                <span class="flex-1 truncate">{item.label.clone()}</span>
                                {has_sub.then(|| view! { <Icon name="ChevronRight" class="h-4 w-4 text-muted" /> })}
                            </button>
                            {has_sub.then(|| view! {
                                <Show when=move || sub.get() == Some(i)>
                                    <div
                                        node_ref=sub_node
                                        style=move || if sub_dy.get() != 0.0 { format!("transform:translateY({}px)", sub_dy.get()) } else { String::new() }
                                        class=move || sub_class(())
                                    >
                                        {submenu.iter().map(|s| {
                                            if s.divider {
                                                return view! { <div class="my-1 h-px bg-text/10"></div> }.into_any();
                                            }
                                            let f = s.on_click.clone();
                                            view! {
                                                <button
                                                    on:click=move |_| {
                                                        if let Some(f) = &f {
                                                            f();
                                                        }
                                                        handle.close();
                                                    }
                                                    class="flex w-full items-center gap-3 truncate rounded-sm px-3 py-2 text-left text-text hover:bg-text/10"
                                                >
                                                    {s.icon.map(|n| view! { <span class="flex h-4 w-4 shrink-0 items-center justify-center text-muted"><Icon name=n class="h-4 w-4" /></span> })}
                                                    <span class="truncate">{s.label.clone()}</span>
                                                </button>
                                            }.into_any()
                                        }).collect_view()}
                                    </div>
                                </Show>
                            })}
                        </div>
                    }.into_any()
                }).collect_view()}
            </div>
        </leptos::portal::Portal>
    }
}
