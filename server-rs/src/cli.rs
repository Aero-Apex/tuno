//! Account setup from the command line (for creating the first admin). Reads one JSON command from stdin so passwords
//! never end up in shell history or process lists:
//!
//!   echo '{"action":"add-user","name":"Owner","password":"…","quotaGb":100,"admin":true}' | docker exec -i tuno tuno-server cli
//!   echo '{"action":"list-users"}' | docker exec -i tuno tuno-server cli

use crate::{
    services::{
        library::backfill_sizes,
        users::{create_user, list_users, quota_from_gb},
    },
    state::AppState,
};
use serde_json::Value;
use std::io::Read;

const GB: f64 = 1024.0 * 1024.0 * 1024.0;

/// Runs the command on stdin and returns the process exit code.
pub fn run(st: &AppState) -> i32 {
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let cmd: Value = match serde_json::from_str(if input.trim().is_empty() { "{}" } else { &input }) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    match cmd.get("action").and_then(Value::as_str) {
        Some("add-user") => {
            backfill_sizes(st);
            let quota = match quota_from_gb(cmd.get("quotaGb")) {
                Ok(q) => q,
                Err(e) => {
                    eprintln!("{}", e.message);
                    return 1;
                }
            };
            let name = cmd.get("name").and_then(Value::as_str).unwrap_or("Account");
            let password = cmd.get("password").and_then(Value::as_str).unwrap_or("");
            let admin = cmd.get("admin").and_then(Value::as_bool).unwrap_or(false);
            match create_user(st, name, password, quota, admin) {
                Ok(u) => {
                    println!("Created \"{}\" (id {}, {} GB{})", u.name, u.id, u.quota_bytes as f64 / GB, if u.is_admin { ", admin" } else { "" });
                    0
                }
                Err(e) => {
                    eprintln!("{}", e.message);
                    1
                }
            }
        }
        Some("list-users") => match list_users(st) {
            Ok(Value::Array(users)) => {
                for u in users {
                    println!(
                        "{}\t{}\t{:.2} / {} GB\t{} songs{}",
                        u["id"],
                        u["name"].as_str().unwrap_or(""),
                        u["usedBytes"].as_f64().unwrap_or(0.0) / GB,
                        u["quotaBytes"].as_f64().unwrap_or(0.0) / GB,
                        u["songs"],
                        if u["isAdmin"].as_bool().unwrap_or(false) { "\tadmin" } else { "" }
                    );
                }
                0
            }
            _ => 1,
        },
        _ => {
            eprintln!("Unknown action. Use add-user or list-users.");
            1
        }
    }
}
