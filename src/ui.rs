use crate::sources::{LyricCandidate, LyricSource, SearchOutcome};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const MODAL_ID: &str = "lyrics-search";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModalState {
    pub track_id: String,
    pub track_title: String,
    pub track_duration: Option<f64>,
    pub query: String,
    pub source: String, // "all" | "lrclib" | "netease" | "kugou"
    pub mode: String,   // "download" | "replace"
}

pub fn build_search_modal(state: &ModalState, outcome: &SearchOutcome) -> Value {
    let title = if state.mode == "replace" {
        "搜索 / 更换歌词"
    } else {
        "下载歌词"
    };

    let subtitle = match state.track_duration.filter(|&d| d > 0.0) {
        Some(dur) => format!("当前曲目：{} · {}", state.track_title, format_duration(dur)),
        None => format!("当前曲目：{}", state.track_title),
    };

    let mut body: Vec<Value> = Vec::new();

    if let Some(ref err) = outcome.fatal_error {
        body.push(json!({
            "type": "alert",
            "content": err,
            "level": "error"
        }));
    } else if !outcome.partial_errors.is_empty() {
        body.push(json!({
            "type": "alert",
            "content": format!("部分歌词源请求失败（{}），已展示其余源结果", outcome.partial_errors.join("；")),
            "level": "info"
        }));
    }

    body.push(json!({
        "type": "search_bar",
        "key": "query",
        "placeholder": "输入歌名、歌手或关键词...",
        "value": state.query,
        "button_label": "搜索",
        "action_id": "do_search"
    }));

    body.push(json!({
        "type": "chips",
        "key": "source",
        "value": state.source,
        "action_id": "change_source",
        "options": [
            { "value": "all", "label": "全部" },
            { "value": "lrclib", "label": "LRCLIB" },
            { "value": "netease", "label": "网易云" },
            { "value": "kugou", "label": "酷狗" }
        ]
    }));

    let items: Vec<Value> = outcome
        .candidates
        .iter()
        .take(30)
        .map(|cand| build_list_item(cand, state.track_duration))
        .collect();

    let empty_text = if outcome.fatal_error.is_some() {
        "搜索失败，请切换其他歌词源或稍后重试"
    } else if state.query.trim().is_empty() {
        "请输入歌名或歌手后点击搜索"
    } else {
        "未找到匹配歌词，可切换其他歌词源或修改关键词重试"
    };

    body.push(json!({
        "type": "list",
        "empty_text": empty_text,
        "items": items
    }));

    let src_label = LyricSource::from_str_lossy(&state.source).display_name();
    let (status, status_level) = if outcome.fatal_error.is_some() {
        (format!("请求「{src_label}」失败"), "error")
    } else if items.is_empty() {
        (format!("「{src_label}」未找到匹配结果"), "info")
    } else {
        (
            format!("共找到 {} 条结果（当前源：{}）", items.len(), src_label),
            "info",
        )
    };

    json!({
        "id": MODAL_ID,
        "title": title,
        "subtitle": subtitle,
        "width": 580,
        "height": 470,
        "state": state,
        "body": body,
        "footer": {
            "status": status,
            "status_level": status_level,
            "actions": [
                { "id": "close", "label": "关闭", "style": "secondary" }
            ]
        }
    })
}

fn build_list_item(cand: &LyricCandidate, track_duration: Option<f64>) -> Value {
    let title = if cand.artist_name.trim().is_empty() {
        cand.track_name.clone()
    } else {
        format!("{} - {}", cand.track_name, cand.artist_name)
    };

    let mut sub_parts: Vec<String> = Vec::new();
    if let Some(dur) = cand.duration.filter(|&d| d > 0.0) {
        let mut dur_text = format_duration(dur);
        if let Some(td) = track_duration.filter(|&d| d > 0.0) {
            if (td - dur).abs() <= 2.0 {
                dur_text.push_str(" (时长匹配)");
            }
        }
        sub_parts.push(dur_text);
    }

    sub_parts.push(cand.source.display_name().to_string());

    if let Some(album) = cand
        .album_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        sub_parts.push(album.to_string());
    }

    let usable = cand.is_usable();

    json!({
        "id": cand.item_id,
        "title": title,
        "subtitle": sub_parts.join(" · "),
        "badge": cand.badge_label(),
        "action_label": if usable { "应用" } else { "不可用" },
        "action_id": "apply_lyric",
        "disabled": !usable
    })
}

fn format_duration(secs: f64) -> String {
    let total = secs.round().max(0.0) as u64;
    let m = total / 60;
    let s = total % 60;
    format!("{m:02}:{s:02}")
}
