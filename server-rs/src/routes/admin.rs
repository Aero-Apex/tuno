//! Account management, for the admin only (Settings → Users).

use crate::{
    auth::AdminUser,
    error::{AppError, Res},
    routes::body_or_empty,
    services::users::{create_user, delete_user, list_users, quota_from_gb, update_user, UserPatch},
    state::AppState,
};
use axum::{
    extract::{Path, State},
    Json,
};
use serde_json::Value;

pub async fn list(State(st): State<AppState>, AdminUser(_): AdminUser) -> Res<Json<Value>> {
    Ok(Json(list_users(&st)?))
}

pub async fn create(State(st): State<AppState>, AdminUser(_): AdminUser, body: Option<Json<Value>>) -> Res<Json<Value>> {
    let b = body_or_empty(body);
    let name = b.get("name").and_then(Value::as_str).unwrap_or("");
    let password = b.get("password").and_then(Value::as_str).unwrap_or("");
    let quota = quota_from_gb(b.get("quotaGb"))?;
    let is_admin = truthy(b.get("isAdmin"));
    let (st2, name, password) = (st.clone(), name.to_string(), password.to_string());
    // Hashing the password is slow on purpose.
    let user = tokio::task::spawn_blocking(move || create_user(&st2, &name, &password, quota, is_admin))
        .await
        .map_err(|_| AppError::new(500, "Something went wrong on the server"))??;
    Ok(Json(user.json()))
}

pub async fn patch(State(st): State<AppState>, AdminUser(admin): AdminUser, Path(id): Path<i64>, body: Option<Json<Value>>) -> Res<Json<Value>> {
    let b = body_or_empty(body);
    let is_admin = b.get("isAdmin").and_then(Value::as_bool);
    if id == admin.id && is_admin == Some(false) {
        return Err(AppError::bad_request("You can't remove your own admin rights"));
    }
    let patch = UserPatch {
        name: b.get("name").and_then(Value::as_str).map(str::to_string),
        password: b.get("password").and_then(Value::as_str).filter(|p| !p.is_empty()).map(str::to_string),
        quota_bytes: match b.get("quotaGb") {
            Some(v) if !v.is_null() => Some(quota_from_gb(Some(v))?),
            _ => None,
        },
        is_admin,
    };
    let st2 = st.clone();
    let user = tokio::task::spawn_blocking(move || update_user(&st2, id, patch))
        .await
        .map_err(|_| AppError::new(500, "Something went wrong on the server"))??;
    Ok(Json(user.json()))
}

pub async fn delete(State(st): State<AppState>, AdminUser(admin): AdminUser, Path(id): Path<i64>) -> Res<Json<Value>> {
    if id == admin.id {
        return Err(AppError::bad_request("You can't delete your own account"));
    }
    let st2 = st.clone();
    let out = tokio::task::spawn_blocking(move || delete_user(&st2, id))
        .await
        .map_err(|_| AppError::new(500, "Something went wrong on the server"))??;
    Ok(Json(out))
}

/// JavaScript's `!!value` for the JSON values a form can send.
fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().map(|f| f != 0.0).unwrap_or(true),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}
