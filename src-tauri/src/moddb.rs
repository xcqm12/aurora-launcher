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
    collections::HashMap,
    io::Read,
    sync::{Mutex, OnceLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use crate::{data_dir, http_client, launcher_user_agent, unix_now};

/// 数据库发布地址（gzip JSON，构建管线生成）。
const MODDB_URLS: [&str; 5] = [
    "https://mcdles.us.ci/download/moddb.json.gz",
    "https://cdn.jsdelivr.net/gh/xcqm12/aurora-launcher@main/moddb/moddb.json.gz",
    "https://github.com/xcqm12/aurora-launcher/releases/download/v0.7.2/moddb.json.gz",
    "https://mc.qlm.org.cn/moddb.json.gz",
    "http://mc.qlm.org.cn/moddb.json.gz",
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
/// 并发反查所有英文名（原先逐个串行，4 个请求要 2-4 秒；并发后约 1 秒），
/// 每个请求限时 8 秒，按传入顺序合并去重。
pub(crate) async fn precise_modrinth_hits(
    client: &reqwest::Client,
    english_names: &[String],
    facets: Option<String>,
) -> Vec<serde_json::Value> {
    let names: Vec<String> = english_names
        .iter()
        .take(MAX_LOOKUPS)
        .filter(|name| !normalize_name(name).is_empty())
        .cloned()
        .collect();
    if names.is_empty() {
        return Vec::new();
    }
    let client = client.clone();
    let facets = facets.clone();
    let tasks: Vec<_> = names
        .into_iter()
        .map(|name| {
            let client = client.clone();
            let facets = facets.clone();
            tokio::spawn(async move {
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
                let response = request
                    .header("User-Agent", launcher_user_agent())
                    .timeout(Duration::from_secs(8))
                    .send()
                    .await
                    .ok()?;
                if !response.status().is_success() {
                    return None;
                }
                let value = response.json::<serde_json::Value>().await.ok()?;
                let name = name;
                Some((name, value))
            })
        })
        .collect();
    let results = futures::future::join_all(tasks).await;
    let mut hits = Vec::new();
    let mut seen_ids: Vec<String> = Vec::new();
    for resolved in results {
        let Ok(Some((name, value))) = resolved else { continue };
        let normalized = normalize_name(&name);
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

/// MC百科搜索兜底源（按优先级）：
/// 1. mc.qlm.org.cn 缓存代理（自有服务，nginx 缓存 + 上游会话管理，
///    国内最快）——/search2/?key=…，响应为 MC百科搜索页 HTML
/// 2. search.mcmod.cn 直连（备用）
/// 失败静默返回空，不影响主流程。
const MCMOD_SEARCH_URLS: [&str; 2] = [
    "https://mc.qlm.org.cn/search2/",
    "https://search.mcmod.cn/s",
];

/// 运行时兜底缓存：query → (时间戳, 英文名列表)。存 data_dir 下，
/// 防重复外呼；容量小（LRU 简化为按条目数截断）。
fn live_cache_file(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    Ok(data_dir(app)?.join("moddb-live-cache.json"))
}

/// 从 MC百科搜索结果标题提取中文名与括号内英文名：
/// `<em>旅行</em>者背包 (Traveler's Backpack)` → (旅行者背包, Traveler's Backpack)
fn parse_mcmod_title(raw: &str) -> Option<(String, Option<String>)> {
    let stripped = re_strip_tags(raw);
    let title = stripped.trim();
    if title.is_empty() {
        return None;
    }
    let has_cjk = title.chars().any(|c| {
        matches!(c as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF)
    });
    if !has_cjk {
        return None; // 无中文名的条目对中文精准匹配无价值
    }
    // 提取括号内英文名
    let mut chinese = title.to_string();
    let mut english = None;
    if let Some(pos) = title.rfind('(') {
        let tail = &title[pos + 1..];
        if let Some(end) = tail.find(')') {
            let inner = tail[..end].trim();
            if !inner.is_empty() && inner.chars().all(|c| c.is_ascii()) {
                english = Some(inner.to_string());
                chinese = title[..pos].trim().to_string();
            }
        }
    }
    // 去掉 [缩写] 前缀（如 [SBP] 精妙背包）
    let cn_trimmed = {
        let t = chinese.trim();
        match t.find(']') {
            Some(i) if t.starts_with('[') => t[i + 1..].trim().to_string(),
            _ => t.to_string(),
        }
    };
    if cn_trimmed.is_empty() {
        return None;
    }
    Some((cn_trimmed, english))
}

fn re_strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

/// 解析 MC百科搜索页 HTML，返回 (wiki_id, 中文名, 英文名) 列表。
fn parse_mcmod_search_html(html: &str, max: usize) -> Vec<(u32, String, Option<String>)> {
    let mut out: Vec<(u32, String, Option<String>)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    // 匹配 <a ... href=".../class/{id}.html" ...>标题(可能含内嵌标签)</a>
    let bytes = html.as_bytes();
    let mut idx = 0usize;
    while idx + 12 < bytes.len() && out.len() < max {
        // 找下一个 class/ 链接
        let rel = match html[idx..].find("/class/") {
            Some(p) => idx + p,
            None => break,
        };
        // 提取 id
        let id_start = rel + "/class/".len();
        let id_end = match html[id_start..].find(".html") {
            Some(p) => id_start + p,
            None => {
                idx = rel + 7;
                continue;
            }
        };
        let id: u32 = match html[id_start..id_end].parse() {
            Ok(v) => v,
            Err(_) => {
                idx = id_end;
                continue;
            }
        };
        // 找到 </a> 前的标题文本
        let after = id_end + ".html".len();
        let close = match html[after..].find("</a>") {
            Some(p) => after + p,
            None => break,
        };
        let anchor_html = &html[after..close];
        // 只处理指向 mcmod.cn class 页的锚点（避免同页其他链接）
        if let Some(gt) = anchor_html.find('>') {
            let raw_title = &anchor_html[gt + 1..];
            if let Some((cn, en)) = parse_mcmod_title(raw_title) {
                if seen.insert(id) {
                    out.push((id, cn, en));
                }
            }
        }
        idx = close + 4;
    }
    out
}

/// 读取/写入运行时兜底缓存。
fn load_live_cache(app: &tauri::AppHandle) -> HashMap<String, (u64, Vec<String>)> {
    let path = match live_cache_file(app) {
        Ok(p) => p,
        Err(_) => return HashMap::new(),
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return HashMap::new();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

fn save_live_cache(
    app: &tauri::AppHandle,
    cache: &HashMap<String, (u64, Vec<String>)>,
) {
    let Ok(path) = live_cache_file(app) else {
        return;
    };
    // 简单容量控制：超过 300 条丢弃最旧的一半
    let mut cache = cache.clone();
    if cache.len() > 300 {
        let mut keys: Vec<(u64, String)> =
            cache.iter().map(|(k, (t, _))| (*t, k.clone())).collect();
        keys.sort();
        let drop = keys.len() / 2;
        for (_, k) in keys.into_iter().take(drop) {
            cache.remove(&k);
        }
    }
    if let Ok(text) = serde_json::to_string(&cache) {
        let _ = std::fs::write(&path, text);
    }
}

/// moddb 库未命中时的运行时兜底：直连 MC百科搜索，返回英文名列表
/// （供 Modrinth 反查）。结果写入本地缓存，命中过的查询不再外呼。
pub(crate) async fn mcmod_live_english_names(
    app: &tauri::AppHandle,
    query: &str,
) -> Vec<String> {
    const TTL_SECS: u64 = 30 * 24 * 3600; // 30 天
    let mut cache = load_live_cache(app);
    if let Some((at, names)) = cache.get(query) {
        if unix_now().saturating_sub(*at) < TTL_SECS && !names.is_empty() {
            return names.clone();
        }
    }
    let client = match http_client(app) {
        Ok(c) => c,
        Err(_) => return Vec::new(),
    };
    // 依次尝试缓存代理与直连，任一成功即用
    let mut html = String::new();
    for base in MCMOD_SEARCH_URLS {
        let response = client
            .get(base)
            .query(&[
                ("key", query),
                ("site", "all"),
                ("filter", "0"),
            ])
            .header("User-Agent", launcher_user_agent())
            .timeout(Duration::from_secs(12))
            .send()
            .await;
        let Ok(resp) = response else { continue };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(text) = resp.text().await else { continue };
        if text.contains("class/") {
            html = text;
            break;
        }
    }
    if html.is_empty() {
        return Vec::new();
    }
    let parsed = parse_mcmod_search_html(&html, 8);
    // 只保留带英文名的条目（能反查 Modrinth），按出现顺序限量
    let names: Vec<String> = parsed
        .iter()
        .filter_map(|(_, _, en)| en.clone())
        .take(MAX_LOOKUPS)
        .collect();
    if !names.is_empty() {
        cache.insert(query.to_string(), (unix_now(), names.clone()));
        save_live_cache(app, &cache);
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
    fn parse_mcmod_search_html_extracts_cn_en() {
        // 依据真实搜索页结构（标题含 <em> 高亮与 [缩写] 前缀）
        let html = r#"<div class="search-result-list">
        <a target="_blank" href="https://www.mcmod.cn/class/1732.html"><em>旅行</em>者背包 (Traveler's Backpack)</a>
        <a target="_blank" href="https://www.mcmod.cn/class/3739.html">[SBP] <em>精妙</em>背包 (Sophisticated Backpacks)</a>
        <a target="_blank" href="https://www.mcmod.cn/class/21883.html">Polymorphic Traveler's Backpack</a>
        <a href="/news/1.html">某新闻 (Not A Mod)</a>
        </div>"#;
        let hits = parse_mcmod_search_html(html, 8);
        assert_eq!(hits.len(), 2, "无中文标题与新闻链接应被过滤");
        assert_eq!(hits[0], (1732, "旅行者背包".to_string(), Some("Traveler's Backpack".to_string())));
        assert_eq!(hits[1], (3739, "精妙背包".to_string(), Some("Sophisticated Backpacks".to_string())));
    }

    #[test]
    fn parse_mcmod_title_strips_prefix_and_extracts_english() {
        assert_eq!(
            parse_mcmod_title("[SBP] 精妙背包 (Sophisticated Backpacks)"),
            Some(("精妙背包".to_string(), Some("Sophisticated Backpacks".to_string())))
        );
        assert_eq!(
            parse_mcmod_title("旅行者背包 (Traveler's Backpack)"),
            Some(("旅行者背包".to_string(), Some("Traveler's Backpack".to_string())))
        );
        assert_eq!(parse_mcmod_title("Stack Size Tweaks"), None); // 无中文
        assert_eq!(parse_mcmod_title(""), None);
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
