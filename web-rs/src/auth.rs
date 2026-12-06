//! Who is signed in.

use crate::api::{api, User};
use leptos::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AuthStatus {
    Loading,
    SignedOut,
    SignedIn,
}

#[derive(Clone, Copy)]
pub struct Auth {
    pub status: RwSignal<AuthStatus>,
    pub user: RwSignal<Option<User>>,
}

impl Auth {
    pub fn new() -> Self {
        let a = Auth { status: RwSignal::new(AuthStatus::Loading), user: RwSignal::new(None) };
        // Any API call answered with 401 means the session ended (expired, or password changed by the admin).
        crate::api::on_auth_lost(move || {
            if a.status.try_get_untracked() == Some(AuthStatus::SignedIn) {
                a.status.set(AuthStatus::SignedOut);
                a.user.set(None);
            }
        });
        a
    }
    pub async fn check(&self) {
        match api::me().await {
            Ok(me) => {
                self.user.set(Some(me.user));
                self.status.set(AuthStatus::SignedIn);
            }
            Err(_) => {
                self.user.set(None);
                self.status.set(AuthStatus::SignedOut);
            }
        }
    }
    pub async fn login(&self, password: &str) -> Result<(), String> {
        api::login(password).await?;
        // The login reply has the user, but `me` also reports the account's storage use.
        self.check().await;
        Ok(())
    }
    pub async fn logout(&self) {
        let _ = api::logout().await;
        self.status.set(AuthStatus::SignedOut);
        self.user.set(None);
    }
}

pub fn use_auth() -> Auth {
    expect_context::<Auth>()
}
