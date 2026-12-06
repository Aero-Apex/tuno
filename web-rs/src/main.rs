mod actions;
mod api;
mod app;
mod auth;
mod changelog;
mod color;
mod components;
mod events;
mod icons;
mod icons_data;
mod pages;
mod play_context;
mod player;
mod query;
mod store_ui;
mod theme;
mod util;

use leptos::prelude::*;
use leptos_router::components::Router;

/// Provides the app-wide state, then shows the login screen or the app.
#[component]
fn Root() -> impl IntoView {
    query::init();
    provide_context(store_ui::Ui::new());
    provide_context(theme::ThemeStore::new());
    provide_context(color::HeaderTint(RwSignal::new(None)));
    provide_context(auth::Auth::new());
    provide_context(player::Player::new());
    view! { <Router><app::AuthGate /></Router> }
}

fn main() {
    console_error_panic_hook::set_once();
    util::migrate_storage();
    // Mount inside #root (like the React app) so the page's layout and height rules apply to it.
    let root = util::document().get_element_by_id("root").and_then(|e| wasm_bindgen::JsCast::dyn_into::<web_sys::HtmlElement>(e).ok());
    match root {
        Some(el) => leptos::mount::mount_to(el, Root).forget(),
        None => leptos::mount::mount_to_body(Root),
    }
}
