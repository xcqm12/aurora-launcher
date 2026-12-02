//! 模组中文名自建数据库（来源：MC百科公开分类目录，构建管线见
//! `scripts/build-mcmod-db.py`，发布到分发站供启动器下载）。
//!
//! 用途：中文关键词的**精准匹配**。MCIM 搜索只索引翻译后的简介文本，
//! 「旅人 / 旅行标题」这类中文名命中不了 Traveler's Titles；本模块用
//! 「中文名 → 英文名」映射表反查 Modrinth，把精准命中置顶。
//!
//! 数据是增强而非依赖：下载失败或超期只影响精准匹配，普通搜索不受影响。

use flate2::read::GzDecoder;
use std::{
    io::Read,
    sync::{Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{data_dir, http_client, launcher_user_agent, unix_now};

/// 数据库发布地址（gzip JSON，构建管线生成）。
const MODDB_URLS: [&str; 5] = [
    "https://mcdles.us.ci/download/moddb.json.gz",
    "https://cdn.jsdelivr.net/gh/xcqm12/aurora-launcher@main/moddb/moddb.json.gz",
    "https://github.com/xcqm12/aurora-launcher/releases/download/v0.7.2/moddb.json.gz",
    "https://mc.qlm.bbroot.com/moddb.json.gz",
    "http://mc.qlm.bbroot.com/moddb.json.gz",
];
/// 超过该时长（秒）后自动刷新（14 天）。
const REFRESH_SECS: u64 = 14 * 24 * 3600;
/// 每次搜索最多反查的英文名数量（Modrinth 请求数上限）。
const MAX_LOOKUPS: usize = 4;
/// 最多返回的精准命中条数。
const MAX_PRECISE: usize = 6;

#[derive(Debug, Clone)]
pub(crate) struct ModDbEntry {
    #[allow(dead_code)]
    wiki_id: u32,
    chinese: String,
    english: Option<String>,
}

#[derive(Debug)]
pub(crate) struct ModDb {
    pub updated: u64,
    pub entries: Vec<ModDbEntry>,
}

#[derive(Debug, Clone)]
pub(crate) struct PreciseMatch {
    pub entry: ModDbEntry,
    pub score: u32,
}

static DB_CACHE: OnceLock<Mutex<Option<(u64, std::sync::Arc<ModDb>)>>> = OnceLock::new();

fn db_cache() -> &'static Mutex<Option<(u64, std::sync::Arc<ModDb>)>> {
    DB_CACHE.get_or_init(|| Mutex::new(None))
}

fn decode_db(bytes: &[u8]) -> Result<ModDb, String> {
    let text = if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut decoder = GzDecoder::new(bytes);
        let mut text = String::new();
        decoder
            .read_to_string(&mut text)
            .map_err(|e| format!("moddb 解压失败：{e}"))?;
        text
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("moddb 解析失败：{e}"))?;
    let updated = value.get("updated").and_then(|v| v.as_u64()).unwrap_or(0);
    let mut entries = Vec::new();
    if let Some(list) = value.get("entries").and_then(|v| v.as_array()) {
        for item in list {
            let Some(fields) = item.as_array() else { continue };
            let Some(id) = fields.first().and_then(|v| v.as_u64()) else {
                continue;
            };
            let Some(cn) = fields.get(1).and_then(|v| v.as_str()) else {
                continue;
            };
            entries.push(ModDbEntry {
                wiki_id: id as u32,
                chinese: cn.to_string(),
                english: fields
                    .get(2)
                    .and_then(|v| v.as_str())
                    .filter(|v| !v.is_empty())
                    .map(str::to_string),
            });
        }
    }
    if entries.is_empty() {
        return Err("moddb 内容为空".into());
    }
    Ok(ModDb { updated, entries })
}

fn db_file(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    Ok(data_dir(app)?.join("moddb.json"))
}

fn file_age_secs(path: &std::path::Path) -> u64 {
    let Ok(meta) = std::fs::metadata(path) else {
        return u64::MAX;
    };
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    unix_now().saturating_sub(modified)
}

async fn download_db(app: &tauri::AppHandle) -> Result<Vec<u8>, String> {
    let client = http_client(app)?;
    let mut last_error = String::new();
    for url in MODDB_URLS {
        let attempt = client
            .get(url)
            .header("User-Agent", launcher_user_agent())
            .send()
            .await;
        match attempt {
            Ok(resp) if resp.status().is_success() => match resp.bytes().await {
                Ok(bytes) if bytes.len() > 16 => return Ok(bytes.to_vec()),
                Ok(_) => last_error = format!("{url}：响应过小"),
                Err(e) => last_error = format!("{url}：{e}"),
            },
            Ok(resp) => last_error = format!("{url}：HTTP {}", resp.status().as_u16()),
            Err(e) => last_error = format!("{url}：{e}"),
        }
    }
    Err(last_error)
}

/// 取数据库（内存缓存 → 本地文件 → 网络刷新）。任何失败返回 None，
/// 调用方跳过精准匹配即可。
pub(crate) async fn moddb_entries(app: &tauri::AppHandle) -> Option<std::sync::Arc<ModDb>> {
    let path = db_file(app).ok()?;
    let age = file_age_secs(&path);

    // 内存缓存：文件未超期且已解析过就直接复用。
    if age < REFRESH_SECS {
        if let Some((_, db)) = db_cache().lock().ok()?.clone() {
            return Some(db);
        }
    }

    // 超期或缺失：下载刷新；失败则退回本地旧文件。
    if age >= REFRESH_SECS {
        if let Ok(bytes) = download_db(app).await {
            if let Ok(db) = decode_db(&bytes) {
                let _ = std::fs::write(&path, &bytes);
                let db = std::sync::Arc::new(db);
                *db_cache().lock().ok()? = Some((unix_now(), db.clone()));
                return Some(db);
            }
        }
    }

    // 本地文件兜底（可能超期，但旧数据好过没有）。
    let bytes = std::fs::read(&path).ok()?;
    let db = std::sync::Arc::new(decode_db(&bytes).ok()?);
    *db_cache().lock().ok()? = Some((unix_now(), db.clone()));
    Some(db)
}

/// 最长公共子序列长度（查询词很短，逐条扫描开销可忽略）。
fn lcs_len(a: &[char], b: &[char]) -> usize {
    let (rows, cols) = (a.len(), b.len());
    let mut prev = vec![0usize; cols + 1];
    let mut cur = vec![0usize; cols + 1];
    for i in 1..=rows {
        for j in 1..=cols {
            cur[j] = if a[i - 1] == b[j - 1] {
                prev[j - 1] + 1
            } else {
                prev[j].max(cur[j - 1])
            };
        }
        std::mem::swap(&mut prev, &mut cur);
        cur.iter_mut().for_each(|v| *v = 0);
    }
    prev[cols]
}

fn match_score(query: &[char], chinese: &[char]) -> u32 {
    if query == chinese {
        return 100;
    }
    if chinese.starts_with(query) {
        return 80;
    }
    if contains_subslice(chinese, query) {
        return 70;
    }
    let lcs = lcs_len(query, chinese);
    let ratio = lcs as f64 / query.len().max(chinese.len()) as f64;
    if ratio >= 0.7 {
        60
    } else {
        0
    }
}

fn contains_subslice(haystack: &[char], needle: &[char]) -> bool {
    if needle.is_empty() || needle.len() > haystack.len() {
        return needle.is_empty();
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// 中文精准匹配：按「完全相等 > 前缀 > 包含 > 相似度」打分排序。
pub(crate) fn moddb_lookup(db: &ModDb, query: &str) -> Vec<PreciseMatch> {
    let query_chars: Vec<char> = query.trim().chars().collect();
    if query_chars.is_empty() {
        return Vec::new();
    }
    let mut matches: Vec<PreciseMatch> = db
        .entries
        .iter()
        .filter_map(|entry| {
            let chinese: Vec<char> = entry.chinese.chars().collect();
            let score = match_score(&query_chars, &chinese);
            (score > 0).then(|| PreciseMatch {
                entry: entry.clone(),
                score,
            })
        })
        .collect();
    matches.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.entry.chinese.chars().count().cmp(&b.entry.chinese.chars().count()))
            .then_with(|| b.entry.english.as_deref().cmp(&a.entry.english.as_deref()))
    });
    matches.truncate(12);
    matches
}

/// 用英文名在 Modrinth 官方搜索并保留标题真正命中的结果。
/// 返回原始 hit JSON（结构与 MCIM/官方搜索一致），供调用方映射。
pub(crate) async fn precise_modrinth_hits(
    client: &reqwest::Client,
    english_names: &[String],
    facets: Option<String>,
) -> Vec<serde_json::Value> {
    let mut hits = Vec::new();
    let mut seen_ids: Vec<String> = Vec::new();
    for name in english_names.iter().take(MAX_LOOKUPS) {
        let normalized = normalize_name(name);
        if normalized.is_empty() {
            continue;
        }
        let mut request = client
            .get("https://api.modrinth.com/v2/search")
            .query(&[
                ("query", name.as_str()),
                ("limit", "6"),
                ("index", "relevance"),
            ]);
        if let Some(facets) = facets.as_deref() {
            request = request.query(&[("facets", facets)]);
        }
        let attempt = request
            .header("User-Agent", launcher_user_agent())
            .send()
            .await;
        let Ok(response) = attempt else { continue };
        if !response.status().is_success() {
            continue;
        }
        let Ok(value) = response.json::<serde_json::Value>().await else {
            continue;
        };
        let Some(list) = value.get("hits").and_then(|v| v.as_array()) else {
            continue;
        };
        for hit in list {
            let Some(id) = hit.get("project_id").and_then(|v| v.as_str()) else {
                continue;
            };
            let title = hit.get("title").and_then(|v| v.as_str()).unwrap_or("");
            if !normalize_name(title).contains(&normalized) {
                continue;
            }
            if seen_ids.iter().any(|s| s == id) {
                continue;
            }
            seen_ids.push(id.to_string());
            hits.push(hit.clone());
            if hits.len() >= MAX_PRECISE {
                return hits;
            }
        }
    }
    hits
}

/// 名称归一化：小写 + 仅保留字母数字（模组名里常见 `! ' - .` 等符号）。
fn normalize_name(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

/// 收集精准匹配要反查的英文名（去重、限量）。
pub(crate) fn collect_english_names(matches: &[PreciseMatch]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for matched in matches {
        let Some(name) = matched.entry.english.as_deref() else {
            continue;
        };
        if !names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            names.push(name.to_string());
        }
        if names.len() >= MAX_LOOKUPS {
            break;
        }
    }
    names
}

#[cfg(test)]
mod moddb_tests {
    use super::*;

    fn db(entries: &[(&str, &str)]) -> ModDb {
        ModDb {
            updated: 0,
            entries: entries
                .iter()
                .map(|(cn, en)| ModDbEntry {
                    wiki_id: 1,
                    chinese: (*cn).to_string(),
                    english: (!en.is_empty()).then(|| (*en).to_string()),
                })
                .collect(),
        }
    }


    #[test]
    fn decode_gzip_payload() {
        let payload = serde_json::json!({
            "updated": 1u64,
            "count": 2u64,
            "entries": [[1u64, "旅人标题", "Traveler's Titles"], [2u64, "旅人之路", ""]]
        });
        let gz = gzip_compress(payload.to_string().as_bytes());
        let db = decode_db(&gz).expect("decode");
        assert_eq!(db.entries.len(), 2);
        assert_eq!(db.entries[0].english.as_deref(), Some("Traveler's Titles"));
        assert_eq!(db.entries[1].english, None);
    }

    fn gzip_compress(data: &[u8]) -> Vec<u8> {
        use flate2::write::GzEncoder;
        use flate2::Compression;
        use std::io::Write;
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn lookup_ranks_exact_prefix_and_fuzzy() {
        let db = db(&[
            ("旅人标题", "Traveler's Titles"),
            ("旅人之路", "Pathfinders"),
            ("背包装备", "Backpack"),
        ]);
        let hits = moddb_lookup(&db, "旅人");
        // 前缀命中优先，包含其次。
        assert!(hits.len() >= 2);
        assert_eq!(hits[0].entry.chinese, "旅人标题");
        assert_eq!(hits[1].entry.chinese, "旅人之路");

        // 旅行标题 → 旅人标题 走相似度（LCS 3/4）。
        let fuzzy = moddb_lookup(&db, "旅行标题");
        assert!(fuzzy
            .iter()
            .any(|m| m.entry.chinese == "旅人标题" && m.score >= 60));
    }

    #[test]
    fn lookup_empty_and_no_match() {
        let db = db(&[("旅人标题", "Traveler's Titles")]);
        assert!(moddb_lookup(&db, "").is_empty());
        assert!(moddb_lookup(&db, "工业").is_empty());
    }

    #[test]
    fn english_names_dedup_and_cap() {
        let db = db(&[
            ("旅人标题", "Traveler's Titles"),
            ("旅人标题2", "Traveler's Titles"),
            ("旅人装备", "Traveler's Gear"),
        ]);
        let hits = moddb_lookup(&db, "旅人");
        let names = collect_english_names(&hits);
        assert_eq!(names, vec!["Traveler's Titles".to_string(), "Traveler's Gear".to_string()]);
    }

    #[test]
    fn normalize_keeps_alnum_only() {
        assert_eq!(normalize_name("Traveler's Titles!"), "travelerstitles");
        assert_eq!(normalize_name("Sodium"), "sodium");
    }
}
