use crate::{config::Config, db::Db};
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Instant,
};
use tokio::sync::broadcast;

/// Everything the handlers share. Cheap to clone (all `Arc`s).
#[derive(Clone)]
pub struct AppState {
    pub cfg: Arc<Config>,
    pub db: Arc<Db>,
    /// Live events (job progress, library changes) as `(account, json)`; account `None` = everyone.
    pub bus: broadcast::Sender<(Option<i64>, Value)>,
    /// Wrong-password attempts per client address.
    pub attempts: Arc<Mutex<HashMap<String, (u32, Instant)>>>,
    pub queue: Arc<crate::services::queue::Queue>,
    pub http: reqwest::Client,
}

impl AppState {
    /// Sends an event to one account's open apps (`None` = everyone, e.g. after admin changes).
    pub fn emit(&self, user_id: Option<i64>, event: Value) {
        let _ = self.bus.send((user_id, event));
    }
}
