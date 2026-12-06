use crate::filename::{parse_filename, text_similarity, ParsedFilename};
use base64::Engine;
use serde::Deserialize;
use std::thread;
use std::time::Duration;

const USER_AGENT_LRCLIB: &str = concat!(
    "FlashMusic-LRCLIB/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/byqy/fmp-lrc)"
);
const USER_AGENT_BROWSER: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LyricSource {
    All,
    Lrclib,
    Netease,
    Kugou,
}

impl LyricSource {
    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "lrclib" => Self::Lrclib,
            "netease" => Self::Netease,
            "kugou" => Self::Kugou,
            _ => Self::All,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Lrclib => "lrclib",
            Self::Netease => "netease",
            Self::Kugou => "kugou",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Lrclib => "LRCLIB",
            Self::Netease => "网易云",
            Self::Kugou => "酷狗",
        }
    }
}

/// 统一的多源歌词候选模型
#[derive(Debug, Clone)]
pub struct LyricCandidate {
    /// 带平台前缀的唯一 ID：`lrclib:<id>` | `netease:<song_id>` | `kugou:<id>:<accesskey>`
    pub item_id: String,
    pub source: LyricSource,
    pub track_name: String,
    pub artist_name: String,
    pub album_name: Option<String>,
    pub duration: Option<f64>,
    pub instrumental: bool,
    /// 若搜索接口已直接返回完整歌词，则缓存在此避免二次请求
    pub synced_lyrics: Option<String>,
    pub plain_lyrics: Option<String>,
    /// 搜索阶段已知的徽章类型提示：Some(true)=LRC, Some(false)=TXT, None=下载时确定(默认按 LRC 展示)
    pub synced_hint: Option<bool>,
}

impl LyricCandidate {
    pub fn badge_label(&self) -> &'static str {
        if self.instrumental {
            return "纯音乐";
        }
        match self.synced_hint {
            Some(true) => "LRC",
            Some(false) => "TXT",
            None => "LRC",
        }
    }

    pub fn is_usable(&self) -> bool {
        if self.instrumental {
            return false;
        }
        match self.source {
            LyricSource::Lrclib => self.has_synced() || self.has_plain(),
            // 网易云与酷狗搜索列表阶段尚无正文，均可尝试下载
            LyricSource::Netease | LyricSource::Kugou => true,
            LyricSource::All => false,
        }
    }

    pub fn has_synced(&self) -> bool {
        self.synced_lyrics
            .as_deref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false)
    }

    pub fn has_plain(&self) -> bool {
        self.plain_lyrics
            .as_deref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false)
    }
}

pub struct SearchOutcome {
    pub candidates: Vec<LyricCandidate>,
    /// 全部源失败时的致命错误；部分源成功时为 None
    pub fatal_error: Option<String>,
    /// 部分源失败时的提示信息
    pub partial_errors: Vec<String>,
}

pub struct FetchedLyric {
    pub track_name: String,
    pub source: LyricSource,
    pub lrc: String,
    pub is_synced: bool,
}

pub struct MultiSourceClient {
    lrclib_base: String,
    timeout: Duration,
}

impl MultiSourceClient {
    pub fn new(lrclib_base: &str, timeout: Duration) -> Self {
        Self {
            lrclib_base: lrclib_base.trim_end_matches('/').to_string(),
            timeout,
        }
    }

    fn build_agent(&self, user_agent: &str) -> ureq::Agent {
        let connect_timeout = self.timeout.min(Duration::from_millis(1800));
        ureq::AgentBuilder::new()
            .timeout_connect(connect_timeout)
            .timeout(self.timeout)
            .user_agent(user_agent)
            .build()
    }

    /// 搜索一个或全部歌词源（All 时多线程并发请求，大幅缩短等待时间）。
    pub fn search(
        &self,
        source: LyricSource,
        query: &str,
        track_duration: Option<f64>,
    ) -> SearchOutcome {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return SearchOutcome {
                candidates: Vec::new(),
                fatal_error: None,
                partial_errors: Vec::new(),
            };
        }

        let target_sources: Vec<LyricSource> = match source {
            LyricSource::All => vec![LyricSource::Lrclib, LyricSource::Netease, LyricSource::Kugou],
            single => vec![single],
        };

        let results: Vec<(LyricSource, Result<Vec<LyricCandidate>, String>)> =
            if target_sources.len() == 1 {
                let s = target_sources[0];
                vec![(s, self.search_single(s, trimmed, track_duration))]
            } else {
                thread::scope(|scope| {
                    let handles: Vec<_> = target_sources
                        .iter()
                        .map(|&s| {
                            scope.spawn(move || (s, self.search_single(s, trimmed, track_duration)))
                        })
                        .collect();
                    handles
                        .into_iter()
                        .map(|h| {
                            h.join()
                                .unwrap_or((LyricSource::All, Err("搜索线程异常退出".to_string())))
                        })
                        .collect()
                })
            };

        let mut candidates = Vec::new();
        let mut partial_errors = Vec::new();
        let mut success_count = 0usize;

        for (src, res) in results {
            match res {
                Ok(mut list) => {
                    success_count += 1;
                    candidates.append(&mut list);
                }
                Err(e) => {
                    partial_errors.push(format!("{}: {e}", src.display_name()));
                }
            }
        }

        sort_candidates_for_ui(&mut candidates, trimmed, track_duration);

        let fatal_error = if success_count == 0 && !partial_errors.is_empty() {
            Some(partial_errors.join("；"))
        } else {
            None
        };

        SearchOutcome {
            candidates,
            fatal_error,
            partial_errors,
        }
    }

    fn search_single(
        &self,
        source: LyricSource,
        query: &str,
        track_duration: Option<f64>,
    ) -> Result<Vec<LyricCandidate>, String> {
        match source {
            LyricSource::Lrclib => self.search_lrclib(query),
            LyricSource::Netease => self.search_netease(query),
            LyricSource::Kugou => self.search_kugou(query, track_duration),
            LyricSource::All => Ok(Vec::new()),
        }
    }

    /// 后台自动匹配：按默认源（单源或全部并发）搜出候选，按严格打分选最优并拉取歌词。
    pub fn auto_match(
        &self,
        source: LyricSource,
        raw_filename: &str,
        track_duration: Option<f64>,
        synced_only: bool,
    ) -> Result<Option<FetchedLyric>, String> {
        let parsed = parse_filename(raw_filename);
        if parsed.cleaned.is_empty() {
            return Ok(None);
        }

        // 若单选 LRCLIB 且解析出「歌手 - 歌名」，优先走极轻量的 /api/get
        if source == LyricSource::Lrclib {
            if let Some((artist, track)) = parsed.artist_track_pairs.first() {
                if let Ok(Some(cand)) = self.get_lrclib_exact(track, artist, track_duration) {
                    if let Some(fetched) = try_extract_inline_lyric(&cand, synced_only) {
                        return Ok(Some(fetched));
                    }
                }
            }
        }

        let outcome = self.search(source, &parsed.cleaned, track_duration);
        if let Some(err) = outcome.fatal_error {
            return Err(err);
        }

        let mut scored: Vec<(&LyricCandidate, f64)> = outcome
            .candidates
            .iter()
            .filter_map(|c| {
                score_auto_candidate(c, &parsed, track_duration, synced_only).map(|s| (c, s))
            })
            .collect();

        scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

        // 依次尝试得分最高的前 3 条候选，直到拿到符合 synced_only 要求的有效歌词
        for (cand, _score) in scored.into_iter().take(3) {
            if let Some(fetched) = try_extract_inline_lyric(cand, synced_only) {
                return Ok(Some(fetched));
            }
            if let Ok(Some(fetched)) = self.fetch_by_item_id(&cand.item_id, Some(&cand.track_name))
            {
                if !synced_only || fetched.is_synced {
                    return Ok(Some(fetched));
                }
            }
        }

        Ok(None)
    }

    /// 按弹窗列表的 `item_id` 拉取完整歌词文本。
    pub fn fetch_by_item_id(
        &self,
        item_id: &str,
        fallback_track_name: Option<&str>,
    ) -> Result<Option<FetchedLyric>, String> {
        let fallback_name = fallback_track_name.unwrap_or("所选曲目").to_string();

        if let Some(rest) = item_id.strip_prefix("lrclib:") {
            let id: u64 = rest.parse().map_err(|_| "无效的 LRCLIB 条目 ID".to_string())?;
            return self.fetch_lrclib_by_id(id);
        }
        if let Some(rest) = item_id.strip_prefix("netease:") {
            let id: u64 = rest.parse().map_err(|_| "无效的网易云歌曲 ID".to_string())?;
            return self.fetch_netease_lyric(id, &fallback_name);
        }
        if let Some(rest) = item_id.strip_prefix("kugou:") {
            let Some((id, accesskey)) = rest.split_once(':') else {
                return Err("无效的酷狗歌词标识".to_string());
            };
            return self.fetch_kugou_lyric(id, accesskey, &fallback_name);
        }

        Err("未知的歌词源标识".to_string())
    }

    // =========================================================================
    // 1. LRCLIB 源实现
    // =========================================================================

    fn search_lrclib(&self, query: &str) -> Result<Vec<LyricCandidate>, String> {
        let agent = self.build_agent(USER_AGENT_LRCLIB);
        let url = format!("{}/api/search", self.lrclib_base);
        let resp = agent
            .get(&url)
            .query("q", query)
            .call()
            .map_err(format_ureq_error)?;
        let records: Vec<LrclibRecord> = serde_json::from_reader(resp.into_reader())
            .map_err(|e| format!("解析响应失败: {e}"))?;

        Ok(records.into_iter().map(lrclib_to_candidate).collect())
    }

    fn get_lrclib_exact(
        &self,
        track_name: &str,
        artist_name: &str,
        duration: Option<f64>,
    ) -> Result<Option<LyricCandidate>, String> {
        let agent = self.build_agent(USER_AGENT_LRCLIB);
        let url = format!("{}/api/get", self.lrclib_base);
        let mut req = agent
            .get(&url)
            .query("track_name", track_name)
            .query("artist_name", artist_name);
        if let Some(dur) = duration.filter(|&d| d > 1.0) {
            req = req.query("duration", &(dur.round() as u64).to_string());
        }
        match req.call() {
            Ok(resp) => {
                let rec: LrclibRecord = serde_json::from_reader(resp.into_reader())
                    .map_err(|e| format!("解析精确匹配失败: {e}"))?;
                Ok(Some(lrclib_to_candidate(rec)))
            }
            Err(ureq::Error::Status(404, _)) => Ok(None),
            Err(e) => Err(format_ureq_error(e)),
        }
    }

    fn fetch_lrclib_by_id(&self, id: u64) -> Result<Option<FetchedLyric>, String> {
        let agent = self.build_agent(USER_AGENT_LRCLIB);
        let url = format!("{}/api/get/{id}", self.lrclib_base);
        match agent.get(&url).call() {
            Ok(resp) => {
                let rec: LrclibRecord = serde_json::from_reader(resp.into_reader())
                    .map_err(|e| format!("解析歌词详情失败: {e}"))?;
                let cand = lrclib_to_candidate(rec);
                Ok(try_extract_inline_lyric(&cand, false))
            }
            Err(ureq::Error::Status(404, _)) => Ok(None),
            Err(e) => Err(format_ureq_error(e)),
        }
    }

    // =========================================================================
    // 2. 网易云音乐源实现
    // =========================================================================

    fn search_netease(&self, query: &str) -> Result<Vec<LyricCandidate>, String> {
        let agent = self.build_agent(USER_AGENT_BROWSER);
        let resp = agent
            .get("https://music.163.com/api/search/get")
            .set("Referer", "https://music.163.com")
            .query("s", query)
            .query("type", "1")
            .query("limit", "15")
            .call()
            .map_err(format_ureq_error)?;

        let data: NeteaseSearchResp = serde_json::from_reader(resp.into_reader())
            .map_err(|e| format!("解析响应失败: {e}"))?;

        let songs = data.result.and_then(|r| r.songs).unwrap_or_default();
        let candidates = songs
            .into_iter()
            .map(|song| {
                let artist = song
                    .artists
                    .into_iter()
                    .map(|a| a.name)
                    .filter(|n| !n.trim().is_empty())
                    .collect::<Vec<_>>()
                    .join(" / ");
                let album = song.album.map(|a| a.name).filter(|n| !n.trim().is_empty());
                let duration = song.duration.map(|ms| ms as f64 / 1000.0);

                LyricCandidate {
                    item_id: format!("netease:{}", song.id),
                    source: LyricSource::Netease,
                    track_name: song.name,
                    artist_name: artist,
                    album_name: album,
                    duration,
                    instrumental: false,
                    synced_lyrics: None,
                    plain_lyrics: None,
                    synced_hint: None,
                }
            })
            .collect();

        Ok(candidates)
    }

    fn fetch_netease_lyric(
        &self,
        song_id: u64,
        track_name: &str,
    ) -> Result<Option<FetchedLyric>, String> {
        let agent = self.build_agent(USER_AGENT_BROWSER);
        let resp = agent
            .get("https://music.163.com/api/song/lyric")
            .set("Referer", "https://music.163.com")
            .query("id", &song_id.to_string())
            .query("lv", "1")
            .query("kv", "1")
            .query("tv", "-1")
            .call()
            .map_err(format_ureq_error)?;

        let data: NeteaseLyricResp = serde_json::from_reader(resp.into_reader())
            .map_err(|e| format!("解析歌词失败: {e}"))?;

        let raw = data
            .lrc
            .and_then(|l| l.lyric)
            .map(|s| sanitize_lrc(&s))
            .filter(|s| !s.is_empty());

        let Some(lrc) = raw else {
            return Ok(None);
        };

        // 网易云纯音乐常以「纯音乐，请欣赏」占位，需过滤
        if is_netease_instrumental_placeholder(&lrc) {
            return Ok(None);
        }

        let is_synced = looks_like_synced_lrc(&lrc);
        Ok(Some(FetchedLyric {
            track_name: track_name.to_string(),
            source: LyricSource::Netease,
            lrc,
            is_synced,
        }))
    }

    // =========================================================================
    // 3. 酷狗音乐源实现
    // =========================================================================

    fn search_kugou(
        &self,
        query: &str,
        track_duration: Option<f64>,
    ) -> Result<Vec<LyricCandidate>, String> {
        let agent = self.build_agent(USER_AGENT_BROWSER);
        let mut req = agent
            .get("https://krcs.kugou.com/search")
            .query("ver", "1")
            .query("man", "yes")
            .query("client", "mobi")
            .query("keyword", query);

        if let Some(dur) = track_duration.filter(|&d| d > 1.0) {
            let ms = (dur * 1000.0).round() as u64;
            req = req.query("duration", &ms.to_string());
        }

        let resp = req.call().map_err(format_ureq_error)?;
        let data: KugouSearchResp = serde_json::from_reader(resp.into_reader())
            .map_err(|e| format!("解析响应失败: {e}"))?;

        let candidates = data
            .candidates
            .unwrap_or_default()
            .into_iter()
            .filter(|c| !c.id.is_empty() && !c.accesskey.is_empty())
            .take(15)
            .map(|c| LyricCandidate {
                item_id: format!("kugou:{}:{}", c.id, c.accesskey),
                source: LyricSource::Kugou,
                track_name: c.song,
                artist_name: c.singer,
                album_name: None,
                duration: c.duration.map(|ms| ms as f64 / 1000.0),
                instrumental: false,
                synced_lyrics: None,
                plain_lyrics: None,
                synced_hint: None,
            })
            .collect();

        Ok(candidates)
    }

    fn fetch_kugou_lyric(
        &self,
        id: &str,
        accesskey: &str,
        track_name: &str,
    ) -> Result<Option<FetchedLyric>, String> {
        let agent = self.build_agent(USER_AGENT_BROWSER);
        let resp = agent
            .get("https://lyrics.kugou.com/download")
            .query("ver", "1")
            .query("client", "pc")
            .query("id", id)
            .query("accesskey", accesskey)
            .query("fmt", "lrc")
            .query("charset", "utf8")
            .call()
            .map_err(format_ureq_error)?;

        let data: KugouDownloadResp = serde_json::from_reader(resp.into_reader())
            .map_err(|e| format!("解析歌词下载响应失败: {e}"))?;

        let Some(encoded) = data.content.filter(|s| !s.trim().is_empty()) else {
            return Ok(None);
        };

        let bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded.trim())
            .map_err(|e| format!("解码酷狗歌词 Base64 失败: {e}"))?;
        let text = String::from_utf8(bytes).map_err(|e| format!("酷狗歌词 UTF-8 解码失败: {e}"))?;
        let lrc = sanitize_lrc(&text);
        if lrc.is_empty() {
            return Ok(None);
        }

        let is_synced = looks_like_synced_lrc(&lrc);
        Ok(Some(FetchedLyric {
            track_name: track_name.to_string(),
            source: LyricSource::Kugou,
            lrc,
            is_synced,
        }))
    }
}

// =========================================================================
// 各平台反序列化结构体
// =========================================================================

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrclibRecord {
    id: u64,
    #[serde(default)]
    track_name: String,
    #[serde(default)]
    artist_name: String,
    #[serde(default)]
    album_name: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    instrumental: bool,
    #[serde(default)]
    plain_lyrics: Option<String>,
    #[serde(default)]
    synced_lyrics: Option<String>,
}

fn lrclib_to_candidate(r: LrclibRecord) -> LyricCandidate {
    let has_synced = r
        .synced_lyrics
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let has_plain = r
        .plain_lyrics
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let synced_hint = if has_synced {
        Some(true)
    } else if has_plain {
        Some(false)
    } else {
        None
    };

    LyricCandidate {
        item_id: format!("lrclib:{}", r.id),
        source: LyricSource::Lrclib,
        track_name: r.track_name,
        artist_name: r.artist_name,
        album_name: r.album_name,
        duration: r.duration,
        instrumental: r.instrumental,
        synced_lyrics: r.synced_lyrics,
        plain_lyrics: r.plain_lyrics,
        synced_hint,
    }
}

#[derive(Debug, Deserialize)]
struct NeteaseSearchResp {
    result: Option<NeteaseSearchResult>,
}

#[derive(Debug, Deserialize)]
struct NeteaseSearchResult {
    songs: Option<Vec<NeteaseSong>>,
}

#[derive(Debug, Deserialize)]
struct NeteaseSong {
    id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    artists: Vec<NeteaseArtist>,
    album: Option<NeteaseAlbum>,
    duration: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct NeteaseArtist {
    #[serde(default)]
    name: String,
}

#[derive(Debug, Deserialize)]
struct NeteaseAlbum {
    #[serde(default)]
    name: String,
}

#[derive(Debug, Deserialize)]
struct NeteaseLyricResp {
    lrc: Option<NeteaseLyricBody>,
}

#[derive(Debug, Deserialize)]
struct NeteaseLyricBody {
    lyric: Option<String>,
}

#[derive(Debug, Deserialize)]
struct KugouSearchResp {
    candidates: Option<Vec<KugouCandidate>>,
}

#[derive(Debug, Deserialize)]
struct KugouCandidate {
    #[serde(default)]
    id: String,
    #[serde(default)]
    accesskey: String,
    #[serde(default)]
    song: String,
    #[serde(default)]
    singer: String,
    duration: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct KugouDownloadResp {
    content: Option<String>,
}

// =========================================================================
// 歌词校验、打分与排序
// =========================================================================

fn sanitize_lrc(raw: &str) -> String {
    raw.trim_start_matches('\u{feff}')
        .replace('\0', "")
        .trim()
        .to_string()
}

fn is_netease_instrumental_placeholder(lrc: &str) -> bool {
    let lines: Vec<&str> = lrc
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    lines.len() <= 2 && lines.iter().any(|l| l.contains("纯音乐，请欣赏"))
}

/// 判断歌词文本是否包含标准 LRC 时间标签（如 `[00:12.34]` 或 `[01:02:03]`）。
pub fn looks_like_synced_lrc(text: &str) -> bool {
    for line in text.lines() {
        let bytes = line.trim_start().as_bytes();
        // 匹配 `[dd:dd.` 或 `[dd:dd:` 或 `[dd:dd]`
        if bytes.len() >= 7
            && bytes[0] == b'['
            && bytes[1].is_ascii_digit()
            && bytes[2].is_ascii_digit()
            && bytes[3] == b':'
            && bytes[4].is_ascii_digit()
            && bytes[5].is_ascii_digit()
            && matches!(bytes[6], b'.' | b':' | b']')
        {
            return true;
        }
    }
    false
}

fn try_extract_inline_lyric(cand: &LyricCandidate, synced_only: bool) -> Option<FetchedLyric> {
    if cand.instrumental {
        return None;
    }
    if let Some(ref s) = cand.synced_lyrics {
        let cleaned = sanitize_lrc(s);
        if !cleaned.is_empty() {
            return Some(FetchedLyric {
                track_name: cand.track_name.clone(),
                source: cand.source,
                lrc: cleaned,
                is_synced: true,
            });
        }
    }
    if !synced_only {
        if let Some(ref p) = cand.plain_lyrics {
            let cleaned = sanitize_lrc(p);
            if !cleaned.is_empty() {
                return Some(FetchedLyric {
                    track_name: cand.track_name.clone(),
                    source: cand.source,
                    lrc: cleaned,
                    is_synced: false,
                });
            }
        }
    }
    None
}

fn format_ureq_error(err: ureq::Error) -> String {
    match err {
        ureq::Error::Status(code, _) => format!("接口返回状态码 {code}"),
        ureq::Error::Transport(t) => format!("网络请求失败: {t}"),
    }
}

/// 计算单条候选在自动下载场景下的综合分数；返回 None 表示未通过门槛。
pub fn score_auto_candidate(
    cand: &LyricCandidate,
    parsed: &ParsedFilename,
    track_duration: Option<f64>,
    synced_only: bool,
) -> Option<f64> {
    if !cand.is_usable() {
        return None;
    }
    if synced_only && cand.synced_hint == Some(false) {
        return None;
    }

    let text_score = compute_text_match_score(cand, parsed);
    if text_score < 0.55 {
        return None;
    }

    let valid_dur = track_duration.filter(|&d| d > 1.0);
    let rec_dur = cand.duration.filter(|&d| d > 1.0);

    let synced_bonus = if cand.synced_hint == Some(true) {
        10.0
    } else if cand.synced_hint.is_none() {
        6.0
    } else {
        0.0
    };

    match (valid_dur, rec_dur) {
        (Some(td), Some(rd)) => {
            let diff = (td - rd).abs();
            if diff > 12.0 {
                return None;
            }
            let duration_bonus = if diff <= 2.0 {
                40.0
            } else if diff <= 5.0 {
                28.0
            } else if diff <= 8.0 {
                15.0
            } else {
                5.0
            };

            let total = text_score * 60.0 + duration_bonus + synced_bonus;
            if total >= 68.0 {
                Some(total)
            } else {
                None
            }
        }
        _ => {
            if text_score >= 0.78 {
                Some(text_score * 60.0 + synced_bonus)
            } else {
                None
            }
        }
    }
}

pub fn compute_text_match_score(cand: &LyricCandidate, parsed: &ParsedFilename) -> f64 {
    let mut best = 0.0f64;

    for (idx, (artist, track)) in parsed.artist_track_pairs.iter().enumerate() {
        let track_sim = text_similarity(track, &cand.track_name);
        let artist_sim = text_similarity(artist, &cand.artist_name);
        if track_sim >= 0.45 {
            let mut combined = 0.65 * track_sim + 0.35 * artist_sim;
            if idx > 0 {
                combined *= 0.98;
            }
            best = best.max(combined);
        }
    }

    let full_artist_track = format!("{} {}", cand.artist_name, cand.track_name);
    let full_track_artist = format!("{} {}", cand.track_name, cand.artist_name);
    best = best.max(text_similarity(&parsed.cleaned, &full_artist_track));
    best = best.max(text_similarity(&parsed.cleaned, &full_track_artist));

    if parsed.artist_track_pairs.is_empty() {
        best = best.max(text_similarity(&parsed.cleaned, &cand.track_name));
    }

    best
}

pub fn sort_candidates_for_ui(
    candidates: &mut [LyricCandidate],
    query: &str,
    track_duration: Option<f64>,
) {
    let parsed = parse_filename(query);
    candidates.sort_by(|a, b| {
        let sa = ui_sort_score(a, &parsed, track_duration);
        let sb = ui_sort_score(b, &parsed, track_duration);
        sb.partial_cmp(&sa).unwrap_or(std::cmp::Ordering::Equal)
    });
}

fn ui_sort_score(
    cand: &LyricCandidate,
    parsed: &ParsedFilename,
    track_duration: Option<f64>,
) -> f64 {
    let mut score = compute_text_match_score(cand, parsed) * 50.0;

    if !cand.is_usable() {
        score -= 50.0;
    } else if cand.synced_hint == Some(true) {
        score += 22.0;
    } else if cand.synced_hint.is_none() {
        score += 18.0;
    } else {
        score += 8.0;
    }

    if let (Some(td), Some(rd)) = (
        track_duration.filter(|&d| d > 1.0),
        cand.duration.filter(|&d| d > 1.0),
    ) {
        let diff = (td - rd).abs();
        if diff <= 2.0 {
            score += 25.0;
        } else if diff <= 5.0 {
            score += 15.0;
        } else if diff <= 10.0 {
            score += 5.0;
        }
    }

    score
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_cand(
        id: &str,
        source: LyricSource,
        artist: &str,
        track: &str,
        duration: f64,
        synced_hint: Option<bool>,
        instrumental: bool,
    ) -> LyricCandidate {
        LyricCandidate {
            item_id: id.to_string(),
            source,
            track_name: track.to_string(),
            artist_name: artist.to_string(),
            album_name: None,
            duration: Some(duration),
            instrumental,
            synced_lyrics: if synced_hint == Some(true) {
                Some("[00:10.00]test".to_string())
            } else {
                None
            },
            plain_lyrics: if synced_hint == Some(false) {
                Some("plain".to_string())
            } else {
                None
            },
            synced_hint,
        }
    }

    #[test]
    fn test_looks_like_synced_lrc() {
        assert!(looks_like_synced_lrc("[00:29.36]故事的小黄花"));
        assert!(looks_like_synced_lrc("[ti:晴天]\n[01:02:03]测试"));
        assert!(!looks_like_synced_lrc("纯文本歌词\n没有时间轴"));
    }

    #[test]
    fn test_auto_score_prefers_exact_duration_and_rejects_mismatch() {
        let parsed = parse_filename("周杰伦 - 晴天 [FLAC]");
        let good = make_cand(
            "kugou:1:abc",
            LyricSource::Kugou,
            "周杰伦",
            "晴天",
            269.0,
            None,
            false,
        );
        let wrong_dur = make_cand(
            "lrclib:2",
            LyricSource::Lrclib,
            "周杰伦",
            "晴天",
            340.0,
            Some(true),
            false,
        );
        let inst = make_cand(
            "lrclib:3",
            LyricSource::Lrclib,
            "周杰伦",
            "晴天",
            269.0,
            None,
            true,
        );

        assert!(score_auto_candidate(&good, &parsed, Some(269.0), true).is_some());
        assert!(score_auto_candidate(&wrong_dur, &parsed, Some(269.0), true).is_none());
        assert!(score_auto_candidate(&inst, &parsed, Some(269.0), false).is_none());
    }

    #[test]
    fn test_reversed_filename_matches() {
        let parsed = parse_filename("晴天 - 周杰伦");
        let cand = make_cand(
            "netease:123",
            LyricSource::Netease,
            "周杰伦",
            "晴天",
            269.5,
            None,
            false,
        );
        assert!(score_auto_candidate(&cand, &parsed, Some(270.0), true).is_some());
    }
}
