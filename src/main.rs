mod cache;
mod filename;
mod protocol;
mod sources;
mod ui;

use crate::protocol::{
    effect_close_modal, effect_lyrics_save, effect_open_modal, effect_toast, effect_update_modal,
    emit_err, emit_ok, emit_progress, PluginConfig, PluginRequest,
};
use crate::sources::{LyricSource, MultiSourceClient};
use crate::ui::{build_search_modal, ModalState};
use std::io::{self, BufRead};
use std::time::Duration;

/// 后台钩子单次请求超时预算（宿主限制 5000ms，留足多源并发+拉取缓冲）
const HOOK_TIMEOUT: Duration = Duration::from_millis(2800);
/// 前台交互单源请求超时预算
const INTERACTIVE_TIMEOUT: Duration = Duration::from_millis(6500);

fn main() {
    let mut line = String::new();
    if io::stdin().lock().read_line(&mut line).is_err() || line.trim().is_empty() {
        emit_err("empty request");
        return;
    }

    let req: PluginRequest = match serde_json::from_str(&line) {
        Ok(v) => v,
        Err(e) => {
            emit_err(&format!("invalid request json: {e}"));
            return;
        }
    };

    let cfg = PluginConfig::from_map(&req.config);

    match req.event.as_str() {
        "hook" => handle_hook(&req, &cfg),
        "slot_click" => handle_slot_click(&req, &cfg),
        "ui_action" => handle_ui_action(&req, &cfg),
        _ => emit_ok(Vec::new()),
    }
}

/// 后台切歌钩子：无歌词时按默认歌词源与文件名自动匹配下载，显式绑定 track_id 防切歌串台。
fn handle_hook(req: &PluginRequest, cfg: &PluginConfig) {
    let hook_name = req.payload["name"].as_str().unwrap_or("");
    if hook_name != "on_track_change" {
        emit_ok(Vec::new());
        return;
    }

    if !cfg.auto_download || req.context.has_lyrics {
        emit_ok(Vec::new());
        return;
    }

    let Some(track) = req.context.current_track.as_ref() else {
        emit_ok(Vec::new());
        return;
    };

    if track.id.is_empty() || track.title.trim().is_empty() {
        emit_ok(Vec::new());
        return;
    }

    if cache::is_recently_missed(&req.context.plugin_dir, &track.id) {
        emit_ok(Vec::new());
        return;
    }

    let default_source = LyricSource::from_str_lossy(&cfg.default_source);
    let client = MultiSourceClient::new(&cfg.lrclib_api_base, HOOK_TIMEOUT);

    match client.auto_match(default_source, &track.title, track.duration, cfg.synced_only) {
        Ok(Some(fetched)) => match effect_lyrics_save(&track.id, &fetched.lrc) {
            Ok(save_eff) => {
                cache::clear_miss(&req.context.plugin_dir, &track.id);
                let mut effects = vec![save_eff];
                if cfg.auto_toast {
                    let kind = if fetched.is_synced {
                        "同步歌词"
                    } else {
                        "纯文本歌词"
                    };
                    effects.push(effect_toast(
                        &format!(
                            "已从 {} 自动下载{}：{}",
                            fetched.source.display_name(),
                            kind,
                            fetched.track_name
                        ),
                        "success",
                    ));
                }
                emit_ok(effects);
            }
            Err(e) => {
                eprintln!("[lrclib-lyrics] lyrics_save rejected: {e}");
                emit_ok(Vec::new());
            }
        },
        Ok(None) => {
            cache::record_miss(&req.context.plugin_dir, &track.id);
            emit_ok(Vec::new());
        }
        Err(e) => {
            eprintln!("[lrclib-lyrics] auto_match error: {e}");
            emit_ok(Vec::new());
        }
    }
}

/// 点击挂载点：无歌词面板「下载歌词」或右键菜单「搜索 / 更换歌词」。
fn handle_slot_click(req: &PluginRequest, cfg: &PluginConfig) {
    let slot_id = req.payload["slot_id"].as_str().unwrap_or("");
    let mode = match slot_id {
        "download_lyric" => "download",
        "replace_lyric" => "replace",
        _ => {
            emit_ok(Vec::new());
            return;
        }
    };

    let Some(track) = req
        .context
        .target_track
        .as_ref()
        .or(req.context.current_track.as_ref())
    else {
        emit_ok(vec![effect_toast("当前没有正在播放的曲目", "info")]);
        return;
    };

    let default_source = LyricSource::from_str_lossy(&cfg.default_source);
    let state = ModalState {
        track_id: track.id.clone(),
        track_title: track.title.clone(),
        track_duration: track.duration,
        query: track.title.clone(), // 默认预填原始文件名，供用户自由修改
        source: default_source.as_str().to_string(),
        mode: mode.to_string(),
    };

    emit_progress(
        0.25,
        &format!("正在从「{}」搜索歌词...", default_source.display_name()),
    );

    let client = MultiSourceClient::new(&cfg.lrclib_api_base, INTERACTIVE_TIMEOUT);
    let outcome = client.search(default_source, &state.query, state.track_duration);
    let modal = build_search_modal(&state, &outcome);
    emit_ok(vec![effect_open_modal(modal)]);
}

/// 弹窗交互：重新搜索、切换歌词源、应用歌词、关闭弹窗。
fn handle_ui_action(req: &PluginRequest, cfg: &PluginConfig) {
    let action_id = req.payload["action_id"].as_str().unwrap_or("");
    if action_id == "close" {
        emit_ok(vec![effect_close_modal()]);
        return;
    }

    let mut state: ModalState = match serde_json::from_value(req.payload["state"].clone()) {
        Ok(s) => s,
        Err(_) => {
            emit_err("弹窗状态丢失，请重新打开");
            return;
        }
    };

    let form = &req.payload["form"];
    if let Some(q) = form["query"].as_str() {
        state.query = q.to_string();
    }
    if let Some(s) = form["source"].as_str() {
        let parsed = LyricSource::from_str_lossy(s);
        state.source = parsed.as_str().to_string();
    }

    match action_id {
        "do_search" | "change_source" => {
            let source = LyricSource::from_str_lossy(&state.source);
            emit_progress(
                0.3,
                &format!("正在从「{}」搜索歌词...", source.display_name()),
            );

            let client = MultiSourceClient::new(&cfg.lrclib_api_base, INTERACTIVE_TIMEOUT);
            let outcome = client.search(source, &state.query, state.track_duration);
            let modal = build_search_modal(&state, &outcome);
            emit_ok(vec![effect_update_modal(modal)]);
        }
        "apply_lyric" => {
            let item_id = req.payload["item_id"].as_str().unwrap_or("");
            if item_id.is_empty() {
                emit_ok(vec![effect_toast("无效的歌词条目", "error")]);
                return;
            }

            emit_progress(0.4, "正在下载所选歌词...");
            let client = MultiSourceClient::new(&cfg.lrclib_api_base, INTERACTIVE_TIMEOUT);
            match client.fetch_by_item_id(item_id, Some(&state.track_title)) {
                Ok(Some(fetched)) => match effect_lyrics_save(&state.track_id, &fetched.lrc) {
                    Ok(save_eff) => {
                        cache::clear_miss(&req.context.plugin_dir, &state.track_id);
                        emit_ok(vec![
                            save_eff,
                            effect_close_modal(),
                            effect_toast(
                                &format!(
                                    "已应用 {} 歌词：{}",
                                    fetched.source.display_name(),
                                    fetched.track_name
                                ),
                                "success",
                            ),
                        ]);
                    }
                    Err(e) => emit_ok(vec![effect_toast(&e, "error")]),
                },
                Ok(None) => emit_ok(vec![effect_toast(
                    "该条目没有可用的歌词文本（可能是纯音乐），请换一条尝试",
                    "error",
                )]),
                Err(e) => emit_ok(vec![effect_toast(&e, "error")]),
            }
        }
        _ => emit_ok(Vec::new()),
    }
}
