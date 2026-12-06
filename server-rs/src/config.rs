use std::path::PathBuf;

/// Settings from environment variables (and an optional `.env` in TUNO_ROOT), same names as the Node server.
#[derive(Clone, Debug)]
pub struct Config {
    pub port: u16,
    pub host: String,
    pub data_dir: PathBuf,
    pub library_dir: PathBuf,
    pub web_dist: PathBuf,
    /// Python interpreter that has yt-dlp installed; we run `python -m yt_dlp`.
    pub python: String,
    /// A standalone yt-dlp executable (the on-PC edition). When set it is used instead of `python -m yt_dlp`.
    pub ytdlp_exe: String,
    /// JS runtime yt-dlp uses to solve YouTube challenges, e.g. "node" or "deno".
    pub js_runtime: String,
    pub ffmpeg: String,
    pub concurrency: usize,
    pub ai_url: String,
    pub ai_key: String,
    pub ai_model: String,
}

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.is_empty())
}

fn load_env_file(root: &std::path::Path) {
    let Ok(text) = std::fs::read_to_string(root.join(".env")) else { return };
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        let k = k.trim();
        if k.is_empty() || !k.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_') {
            continue;
        }
        if std::env::var_os(k).is_none() {
            let v = v.trim().trim_matches(|c| c == '"' || c == '\'');
            std::env::set_var(k, v);
        }
    }
}

impl Config {
    pub fn load() -> Config {
        let root = PathBuf::from(env("TUNO_ROOT").unwrap_or_else(|| ".".into()));
        let root = std::fs::canonicalize(&root).unwrap_or(root);
        load_env_file(&root);
        let path_or = |key: &str, default: PathBuf| env(key).map(PathBuf::from).unwrap_or(default);
        let cfg = Config {
            port: env("PORT").and_then(|v| v.parse().ok()).unwrap_or(7070),
            host: env("HOST").unwrap_or_else(|| "0.0.0.0".into()),
            data_dir: path_or("TUNO_DATA", root.join("..").join("data")),
            library_dir: path_or("TUNO_LIBRARY", root.join("..").join("library")),
            web_dist: path_or("TUNO_WEB", root.join("..").join("web").join("dist")),
            python: env("YTDLP_PYTHON").unwrap_or_else(|| if cfg!(windows) { "python".into() } else { "python3".into() }),
            ytdlp_exe: env("YTDLP_EXE").unwrap_or_default(),
            js_runtime: env("YTDLP_JS_RUNTIME").unwrap_or_else(|| "node".into()),
            ffmpeg: env("FFMPEG").unwrap_or_else(|| "ffmpeg".into()),
            concurrency: env("TUNO_CONCURRENCY").and_then(|v| v.parse().ok()).unwrap_or(3),
            ai_url: env("TUNO_AI_URL").unwrap_or_else(|| "https://euromodels.xyz/v1".into()).trim_end_matches('/').to_string(),
            ai_key: env("TUNO_AI_KEY").unwrap_or_default(),
            ai_model: env("TUNO_AI_MODEL").unwrap_or_else(|| "euromodels/claude-opus-5.5".into()),
        };
        let _ = std::fs::create_dir_all(&cfg.data_dir);
        let _ = std::fs::create_dir_all(&cfg.library_dir);
        // Resolve to absolute paths so later joins and prefix checks behave.
        Config {
            data_dir: std::fs::canonicalize(&cfg.data_dir).unwrap_or(cfg.data_dir.clone()),
            library_dir: std::fs::canonicalize(&cfg.library_dir).unwrap_or(cfg.library_dir.clone()),
            ..cfg
        }
    }
}
