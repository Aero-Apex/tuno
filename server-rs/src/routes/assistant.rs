//! The in-app assistant (see services/assistant.rs).

use crate::{
    auth::CurrentUser,
    error::{AppError, Res},
    routes::body_or_empty,
    services::assistant::{approve_action, chat, reject_action},
    state::AppState,
};
use axum::{
    extract::{Path, State},
    Json,
};
use serde_json::Value;

pub async fn chat_route(State(st): State<AppState>, CurrentUser(user): CurrentUser, body: Option<Json<Value>>) -> Res<Json<Value>> {
    let b = body_or_empty(body);
    let messages = b.get("messages").and_then(Value::as_array).ok_or_else(|| AppError::bad_request("Send the conversation as a list of messages"))?;
    let skip = messages.len().saturating_sub(30);
    let history: Vec<(String, String)> = messages
        .iter()
        .skip(skip)
        .map(|m| {
            let role = if m.get("role").and_then(Value::as_str) == Some("assistant") { "assistant" } else { "user" };
            let content = match m.get("content") {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Null) | None => String::new(),
                Some(other) => other.to_string(),
            };
            (role.to_string(), content.chars().take(4000).collect::<String>())
        })
        .filter(|(_, c)| !c.trim().is_empty())
        .collect();
    if history.last().map(|(r, _)| r.as_str()) != Some("user") {
        return Err(AppError::bad_request("Say something first"));
    }
    Ok(Json(chat(&st, user.id, history).await?))
}

pub async fn approve(State(st): State<AppState>, CurrentUser(user): CurrentUser, Path(id): Path<String>) -> Res<Json<Value>> {
    Ok(Json(approve_action(&st, user.id, &id).await?))
}

pub async fn reject(CurrentUser(user): CurrentUser, Path(id): Path<String>) -> Res<Json<Value>> {
    Ok(Json(reject_action(user.id, &id)?))
}
