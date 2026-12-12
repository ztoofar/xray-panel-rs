use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct SavedConnection {
    pub server_url: String,
    pub base_path: String,
    pub username: String,
    pub allow_insecure_tls: bool,
    pub session_cookie: Option<String>,
    pub csrf_token: Option<String>,
}

fn config_file_path() -> PathBuf {
    let mut base = dirs::data_local_dir()
        .or_else(dirs::config_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    base.push("lumen-mobile-android");
    let _ = std::fs::create_dir_all(&base);
    base.push("connection.json");
    base
}

pub fn load_connection() -> SavedConnection {
    let path = config_file_path();
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return SavedConnection {
            server_url: "http://127.0.0.1:2053".to_string(),
            base_path: "/".to_string(),
            username: "admin".to_string(),
            allow_insecure_tls: false,
            session_cookie: None,
            csrf_token: None,
        };
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_connection(conn: &SavedConnection) {
    let path = config_file_path();
    if let Ok(json) = serde_json::to_string_pretty(conn) {
        let _ = std::fs::write(path, json);
    }
}

pub fn clear_session() {
    let mut conn = load_connection();
    conn.session_cookie = None;
    conn.csrf_token = None;
    save_connection(&conn);
}
