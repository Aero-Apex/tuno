use crate::{
    icons::Icon,
    util::{img, size_from_class},
};
use leptos::prelude::*;

/// A cover picture; falls back to a 2×2 mosaic, then to a music-note tile.
#[component]
pub fn Cover(
    #[prop(into, optional)] src: Signal<Option<String>>,
    #[prop(into, optional)] mosaic: Signal<Vec<String>>,
    #[prop(into, default = String::new())] class: String,
    #[prop(optional)] round: bool,
) -> impl IntoView {
    let failed = RwSignal::new(false);
    Effect::new(move |_| {
        src.track();
        failed.set(false);
    });
    let shape = if round { "rounded-full" } else { "cover" };
    let px = size_from_class(&class);

    move || {
        let url = img(src.get().as_deref(), px);
        let m = mosaic.get();
        if let (Some(url), false) = (url, failed.get()) {
            view! {
                <img
                    src=url
                    alt=""
                    loading="lazy"
                    decoding="async"
                    draggable="false"
                    on:error=move |_| failed.set(true)
                    class=format!("{shape} aspect-square bg-elevated object-cover shadow-md {class}")
                />
            }
            .into_any()
        } else if m.len() >= 4 {
            view! {
                <div class=format!("{shape} grid aspect-square grid-cols-2 overflow-hidden bg-elevated shadow-md {class}")>
                    {m.iter().take(4).map(|u| {
                        let s = img(Some(u), Some(px.map(|p| p / 2.0).unwrap_or(96.0))).unwrap_or_else(|| u.clone());
                        view! { <img src=s alt="" loading="lazy" decoding="async" draggable="false" class="h-full w-full object-cover" /> }
                    }).collect_view()}
                </div>
            }
            .into_any()
        } else if let Some(first) = m.first() {
            view! {
                <img src=img(Some(first), px).unwrap_or_default() alt="" loading="lazy" decoding="async" draggable="false"
                    class=format!("{shape} aspect-square bg-elevated object-cover shadow-md {class}") />
            }
            .into_any()
        } else {
            view! {
                <div class=format!("{shape} flex aspect-square items-center justify-center bg-elevated text-muted shadow-md {class}")>
                    <Icon name="Music2" class="h-1/3 w-1/3" stroke=1.5 />
                </div>
            }
            .into_any()
        }
    }
}
