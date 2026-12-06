use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{self, Write};

pub const MAX_LYRICS_BYTES: usize = 2 * 1024 * 1024; // 宿主限制 2 MB

#[derive(Debug, Deserialize)]
pub struct PluginRequest {
    #[allow(dead_code)]
    pub api_version: u32,
    pub event: String,
    #[serde(default)]
    pub payload: Value,
    #[serde(default)]
    pub config: HashMap<String, String>,
    #[serde(default)]
    pub context: PluginContext,
}

#[derive(Debug, Default, Deserialize)]
pub struct PluginContext {
    #[serde(default)]
    #[allow(dead_code)]
    pub language: String,
    #[serde(default)]
    pub has_lyrics: bool,
    #[serde(default)]
    pub current_track: Option<TrackInfo>,
    #[serde(default)]
    pub target_track: Option<TrackInfo>,
    #[serde(default)]
    pub plugin_dir: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TrackInfo {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub duration: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct PluginConfig {
    pub auto_download: bool,
    pub default_source: String,
    pub synced_only: bool,
    pub auto_toast: bool,
    pub lrclib_api_base: String,
}

impl PluginConfig {
    pub fn from_map(map: &HashMap<String, String>) -> Self {
        let parse_bool = |key: &str, default: bool| -> bool {
            map.get(key)
                .map(|v| match v.trim().to_ascii_lowercase().as_str() {
                    "true" | "1" | "yes" | "on" => true,
                    "false" | "0" | "no" | "off" => false,
                    _ => default,
                })
                .unwrap_or(default)
        };

        let default_source = map
            .get("default_source")
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| matches!(s.as_str(), "all" | "lrclib" | "netease" | "kugou"))
            .unwrap_or_else(|| "all".to_string());

        let lrclib_api_base = map
            .get("lrclib_api_base")
            .or_else(|| map.get("api_base"))
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "https://lrclib.net".to_string());

        Self {
            auto_download: parse_bool("auto_download", true),
            default_source,
            synced_only: parse_bool("synced_only", true),
            auto_toast: parse_bool("auto_toast", true),
            lrclib_api_base,
        }
    }
}

pub fn emit_json(val: &Value) {
    let mut out = io::stdout().lock();
    let _ = writeln!(out, "{val}");
    let _ = out.flush();
}

pub fn emit_progress(progress: f64, message: &str) {
    emit_json(&json!({
        "progress": progress.clamp(0.0, 1.0),
        "message": message,
    }));
}

pub fn emit_ok(effects: Vec<Value>) {
    emit_json(&json!({
        "ok": true,
        "effects": effects,
    }));
}

pub fn emit_err(error: &str) {
    emit_json(&json!({
        "ok": false,
        "error": error,
    }));
}

pub fn effect_open_modal(modal: Value) -> Value {
    json!({
        "type": "ui.open_modal",
        "modal": modal,
    })
}

pub fn effect_update_modal(modal: Value) -> Value {
    json!({
        "type": "ui.update_modal",
        "modal": modal,
    })
}

pub fn effect_close_modal() -> Value {
    json!({
        "type": "ui.close_modal",
    })
}

pub fn effect_toast(message: &str, level: &str) -> Value {
    json!({
        "type": "ui.toast",
        "message": message,
        "level": level,
    })
}

/// 构造 `lyrics.save` 指令：显式携带 track_id 防止切歌串台，并剔除空字节与超限内容。
pub fn effect_lyrics_save(track_id: &str, lrc: &str) -> Result<Value, String> {
    let cleaned = lrc.replace('\0', "");
    if cleaned.trim().is_empty() {
        return Err("歌词内容为空".to_string());
    }
    if cleaned.len() > MAX_LYRICS_BYTES {
        return Err("歌词文件超过 2 MB 上限".to_string());
    }
    Ok(json!({
        "type": "lyrics.save",
        "track_id": track_id,
        "lrc": cleaned,
    }))
}
