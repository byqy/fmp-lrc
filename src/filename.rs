/// 从纯文件名（不含扩展名）提取检索关键词与歌手/歌名候选组合。
#[derive(Debug, Clone)]
pub struct ParsedFilename {
    /// 原始文件名
    #[allow(dead_code)]
    pub raw: String,
    /// 去除音质标记、序号后的整串文本
    pub cleaned: String,
    /// 可能的 (artist, track) 拆分组合；首项优先视为「歌手 - 歌名」，次项为「歌名 - 歌手」
    pub artist_track_pairs: Vec<(String, String)>,
}

/// 常见的中英文质量/格式后缀标记关键词（仅当整个括号内容匹配时剥离）
const NOISE_BRACKET_KEYWORDS: &[&str] = &[
    "flac",
    "mp3",
    "wav",
    "m4a",
    "ogg",
    "ape",
    "dsd",
    "hi-res",
    "hires",
    "hr",
    "sq",
    "hq",
    " lossless",
    "lossless",
    "320k",
    "320kbps",
    "128k",
    "24bit",
    "16bit",
    "无损",
    "高清",
    "母带",
    "官方",
];

pub fn parse_filename(raw_title: &str) -> ParsedFilename {
    let raw = raw_title.trim().to_string();
    let cleaned = clean_filename(&raw);

    let mut artist_track_pairs = Vec::new();
    if let Some((left, right)) = split_artist_title(&cleaned) {
        artist_track_pairs.push((left.clone(), right.clone()));
        if normalize_for_match(&left) != normalize_for_match(&right) {
            artist_track_pairs.push((right, left));
        }
    }

    ParsedFilename {
        raw,
        cleaned,
        artist_track_pairs,
    }
}

/// 清洗文件名中的曲目编号与音质标签（例如 `01. 周杰伦 - 晴天 [FLAC]` -> `周杰伦 - 晴天`）。
pub fn clean_filename(input: &str) -> String {
    let mut s = input.trim().to_string();

    // 1. 剥离开头常见曲目序号：`01. `、`01 - `、`1-02 `、`01、`
    s = strip_leading_track_number(&s);

    // 2. 剥离尾部或独立的音质/格式方括号标签：`[FLAC]`、`【无损】`、`(320kbps)`
    s = strip_noise_brackets(&s);

    // 3. 折叠多余空白
    let collapsed = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        input.trim().to_string()
    } else {
        collapsed
    }
}

fn strip_leading_track_number(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == 0 || i > 3 {
        return s.to_string();
    }
    let rest = &s[i..];
    for prefix in [". ", " - ", " – ", " — ", "、", ".　", " "] {
        if let Some(after) = rest.strip_prefix(prefix) {
            let trimmed = after.trim_start();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    s.to_string()
}

fn strip_noise_brackets(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let open = chars[i];
        let close = match open {
            '[' => Some(']'),
            '【' => Some('】'),
            '(' => Some(')'),
            '（' => Some('）'),
            _ => None,
        };

        if let Some(close_ch) = close {
            if let Some(end_rel) = chars[i + 1..].iter().position(|&c| c == close_ch) {
                let inner: String = chars[i + 1..i + 1 + end_rel].iter().collect();
                if is_noise_tag(&inner) {
                    i = i + 2 + end_rel;
                    continue;
                }
            }
        }

        out.push(open);
        i += 1;
    }

    out
}

fn is_noise_tag(inner: &str) -> bool {
    let lower = inner.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return true;
    }
    NOISE_BRACKET_KEYWORDS
        .iter()
        .any(|kw| lower == kw.trim() || lower.contains(kw.trim()))
}

/// 尝试按常见分隔符拆分为左右两段（优先带空格的 ` - ` / ` – ` / ` — `）。
fn split_artist_title(s: &str) -> Option<(String, String)> {
    for sep in [" - ", " – ", " — ", "－"] {
        if let Some((left, right)) = s.split_once(sep) {
            let l = left.trim();
            let r = right.trim();
            if !l.is_empty() && !r.is_empty() {
                return Some((l.to_string(), r.to_string()));
            }
        }
    }
    // 兜底：无空格单连字符（仅当恰好出现一次且两侧非空）
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() == 2 {
        let l = parts[0].trim();
        let r = parts[1].trim();
        if !l.is_empty() && !r.is_empty() {
            return Some((l.to_string(), r.to_string()));
        }
    }
    None
}

/// 规范化文本用于相似度比对：小写、移除空白与标点符号。
pub fn normalize_for_match(s: &str) -> String {
    s.chars()
        .flat_map(|c| c.to_lowercase())
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// 基于字符 bigram Dice 系数与包含关系的相似度，返回 0.0..=1.0。
/// 兼容中文、英文、日文、韩文且无需外部依赖。
pub fn text_similarity(a: &str, b: &str) -> f64 {
    let na = normalize_for_match(a);
    let nb = normalize_for_match(b);
    if na.is_empty() || nb.is_empty() {
        return 0.0;
    }
    if na == nb {
        return 1.0;
    }

    let ca: Vec<char> = na.chars().collect();
    let cb: Vec<char> = nb.chars().collect();

    if ca.len() == 1 || cb.len() == 1 {
        return if na.contains(&nb) || nb.contains(&na) {
            0.75
        } else {
            0.0
        };
    }

    let bigrams_a = to_bigrams(&ca);
    let mut bigrams_b = to_bigrams(&cb);

    let mut intersection = 0usize;
    for bg in &bigrams_a {
        if let Some(pos) = bigrams_b.iter().position(|x| x == bg) {
            intersection += 1;
            bigrams_b.swap_remove(pos);
        }
    }

    let dice = (2.0 * intersection as f64) / ((ca.len() - 1 + cb.len() - 1) as f64);

    // 若一方完整包含另一方，给予适度保底（例如「晴天」与「晴天Live」）
    if na.contains(&nb) || nb.contains(&na) {
        let ratio = (ca.len().min(cb.len()) as f64) / (ca.len().max(cb.len()) as f64);
        dice.max(0.65 + 0.30 * ratio)
    } else {
        dice
    }
}

fn to_bigrams(chars: &[char]) -> Vec<(char, char)> {
    chars.windows(2).map(|w| (w[0], w[1])).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_clean_and_split_filename() {
        let p = parse_filename("01. 云の泣 - 青玉案 [FLAC]");
        assert_eq!(p.raw, "01. 云の泣 - 青玉案 [FLAC]");
        assert_eq!(p.cleaned, "云の泣 - 青玉案");
        assert_eq!(p.artist_track_pairs.len(), 2);
        assert_eq!(
            p.artist_track_pairs[0],
            ("云の泣".to_string(), "青玉案".to_string())
        );
        assert_eq!(
            p.artist_track_pairs[1],
            ("青玉案".to_string(), "云の泣".to_string())
        );
    }

    #[test]
    fn test_clean_single_title() {
        let p = parse_filename("晴天 【无损】");
        assert_eq!(p.cleaned, "晴天");
        assert!(p.artist_track_pairs.is_empty());
    }

    #[test]
    fn test_text_similarity() {
        assert!((text_similarity("青玉案", "青玉案") - 1.0).abs() < 1e-6);
        assert!(text_similarity("周杰伦", "周杰伦 (Jay Chou)") > 0.7);
        assert!(text_similarity("晴天", "七里香") < 0.1);
    }
}
