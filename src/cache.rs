use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const CACHE_FILE_NAME: &str = "miss_cache.json";
const MISS_TTL_SECS: u64 = 24 * 60 * 60; // 24 小时内不再对同一未命中曲目重复自动联网

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn cache_path(plugin_dir: &str) -> Option<PathBuf> {
    let dir = plugin_dir.trim();
    if dir.is_empty() {
        return None;
    }
    Some(Path::new(dir).join(CACHE_FILE_NAME))
}

fn load_map(path: &Path) -> HashMap<String, u64> {
    let Ok(content) = fs::read_to_string(path) else {
        return HashMap::new();
    };
    serde_json::from_str(&content).unwrap_or_default()
}

fn save_map(path: &Path, map: &HashMap<String, u64>) {
    if let Ok(json) = serde_json::to_string_pretty(map) {
        let _ = fs::write(path, json);
    }
}

pub fn is_recently_missed(plugin_dir: &str, track_id: &str) -> bool {
    let Some(path) = cache_path(plugin_dir) else {
        return false;
    };
    let map = load_map(&path);
    let now = now_secs();
    map.get(track_id)
        .map(|&ts| now.saturating_sub(ts) < MISS_TTL_SECS)
        .unwrap_or(false)
}

pub fn record_miss(plugin_dir: &str, track_id: &str) {
    let Some(path) = cache_path(plugin_dir) else {
        return;
    };
    let now = now_secs();
    let mut map = load_map(&path);
    // 顺手清理过期条目，避免缓存无限增长
    map.retain(|_, &mut ts| now.saturating_sub(ts) < MISS_TTL_SECS);
    map.insert(track_id.to_string(), now);
    save_map(&path, &map);
}

pub fn clear_miss(plugin_dir: &str, track_id: &str) {
    let Some(path) = cache_path(plugin_dir) else {
        return;
    };
    let mut map = load_map(&path);
    if map.remove(track_id).is_some() {
        save_map(&path, &map);
    }
}
