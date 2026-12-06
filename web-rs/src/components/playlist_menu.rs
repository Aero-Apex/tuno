use crate::{
    actions::use_actions,
    components::menu::{Menu, MenuHandle, MenuItem},
};
use leptos::prelude::*;

#[derive(Clone, Debug, PartialEq)]
pub struct PlaylistRef {
    pub id: i64,
    pub name: String,
    pub count: i64,
}

/// Right-click menu for a playlist wherever one is listed: delete it, or delete the songs that aren't in it.
#[derive(Clone, Copy)]
pub struct PlaylistMenu {
    handle: MenuHandle,
    target: RwSignal<Option<PlaylistRef>>,
}

impl PlaylistMenu {
    pub fn new() -> Self {
        PlaylistMenu { handle: MenuHandle::new(), target: RwSignal::new(None) }
    }
    pub fn on_context_menu(&self, p: PlaylistRef, e: &web_sys::MouseEvent) {
        self.target.set(Some(p));
        self.handle.open(e);
    }
    pub fn view(&self) -> impl IntoView {
        let (handle, target) = (self.handle, self.target);
        let actions = use_actions();
        view! {
            <Show when=move || handle.is_open() && target.get().is_some()>
                {move || {
                    let t = target.get().unwrap();
                    let (t2, t3) = (t.clone(), t);
                    view! {
                        <Menu handle=handle items=vec![
                            MenuItem::new("Delete playlist", Some("Trash2"), move || actions.delete_playlist(t2.id, &t2.name)).danger(),
                            MenuItem::divider(),
                            MenuItem::new("Delete other songs", Some("ListX"), move || actions.delete_other_songs(t3.id, &t3.name, t3.count)).danger(),
                        ] />
                    }
                }}
            </Show>
        }
    }
}
