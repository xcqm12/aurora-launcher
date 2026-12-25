//! 模组中文名自建数据库（来源：MC百科公开分类目录，构建管线见
//! `scripts/build-mcmod-db.py`，发布到分发站供启动器下载）。
//!
//! 用途：中文关键词的**精准匹配**。MCIM 搜索只索引翻译后的简介文本，
//! 「旅人 / 旅行标题」这类中文名命中不了 Traveler's Titles；本模块用
//! 「中文名 → 英文名」映射表反查 Modrinth，把精准命中置顶。
//!
//! 数据是增强而非依赖：下载失败或超期只影响精准匹配，普通搜索不受影响。

use base64::Engine;
use flate2::read::GzDecoder;
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    sync::{Mutex, OnceLock},
    time::{Duration, UNIX_EPOCH},
};

use crate::{data_dir, http_client, launcher_user_agent, unix_now};

/// 数据库发布地址（gzip JSON，构建管线生成）。全部必须是 HTTPS：
/// 这份库决定「中文名 → 哪个模组」，中间人改内容就能把用户导向同名
/// 恶意模组，明文 HTTP 源等于把校验白做。
const MODDB_URLS: [&str; 5] = [
    // 自建同步服务（服务端每天自动更新，含模组 + 整合包）优先；
    // aurora.qlm.org.cn 为其镜像（分发站已迁移到 45 服务器）；
    // 其余为静态快照兜底。
    "https://mc.qlm.org.cn/moddb.json.gz",
    "https://aurora.qlm.org.cn/download/moddb.json.gz",
    "https://mcdles.us.ci/download/moddb.json.gz",
    // 按 tag 而不是 `@main` 固定：jsDelivr 对分支引用会缓存数天，刷新数据库后
    // 容易出现「旧 .gz + 新 .sig」这种对不上的组合，验签失败只能整个源跳过。
    // tag 指向的提交里两个文件一起落地，永远一致（随版本发布一起更新此行）。
    "https://cdn.jsdelivr.net/gh/xcqm12/aurora-launcher@v0.7.5/moddb/moddb.json.gz",
    "https://github.com/xcqm12/aurora-launcher/releases/download/v0.7.2/moddb.json.gz",
];
/// 数据库签名公钥（ECDSA P-256 / SHA-256，SPKI DER 的 base64）。私钥只在构建机
/// 45 的 `/root/moddb-sign.key`，`sync-mcmod-db.py` 用 `openssl dgst -sign` 生成
/// 同名 `.sig` 随库发布。TLS 已经能挡中间人，但挡不住服务端被入侵或 CA 误签；
/// 这份库决定「中文名 → 下载哪个模组」，签名让用户拿到的是我们真正发布的版本。
const MODDB_SIGN_PUBKEY_B64: &str =
    "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEliy6HZHJhBn3OGWfgFVLU1/5DMHCiz50Rs4gIKR66W0HjKlwdKRqZjMO/tdbiQy5Mb4SAtByRyMFALQookvjGw==";
/// `.sig` 体积上限（DER 编码的 P-256 签名约 72 字节，留足余量挡住灌包）。
const MODDB_MAX_SIG: usize = 4096;
/// 解压后体积上限：库本身约 4 MB，留足余量又能挡住 gzip 炸弹。
const MODDB_MAX_DECOMPRESSED: u64 = 64 * 1024 * 1024;
/// 下载体积上限（压缩态）。
const MODDB_MAX_DOWNLOAD: u64 = 32 * 1024 * 1024;
/// 条目数上限：超限说明数据异常，宁可不用也不进内存。
const MODDB_MAX_ENTRIES: usize = 200_000;
/// 单条名称长度上限（正常中文名/英文名都在几十字符内）。
const MODDB_MAX_NAME_CHARS: usize = 200;
/// 超过该时长（秒）后自动刷新（14 天）。
const REFRESH_SECS: u64 = 14 * 24 * 3600;
/// 自建 Modrinth API 反代（mc.qlm.org.cn，nginx 缓存 10 分钟）。
const MODRINTH_MIRROR_URL: &str = "https://mc.qlm.org.cn/modrinth/v2";
/// 每次搜索最多反查的英文名数量（Modrinth 请求数上限）。
/// 反查已并发（每请求 8s 超时），放宽到 8 让 MC百科兜底的多条主模组
/// 都能进入反查（如「背包」同时覆盖 Traveler's Backpack 与 Sophisticated Backpacks）。
const MAX_LOOKUPS: usize = 8;
/// 最多返回的精准命中条数。
const MAX_PRECISE: usize = 8;
/// 每个英文名最多贡献的命中条数（避免单一模组的衍生变体挤满列表）。
const MAX_PER_NAME: usize = 2;
/// 本机中文名缓存键前缀。改动解析排序/来源时递增，旧缓存自动失效——
/// 否则升级后 30 天内仍会用旧顺序（「背包」漏掉旅行者/精妙背包）。
const LIVE_CACHE_NS: &str = "v3:";
/// 数据库结构版本：2 起条目带 kind（mod/modpack/...）。旧格式库
/// 只有模组，视为 schema 1，过期前也强制重新下载。
const MODDB_SCHEMA: u64 = 2;

#[derive(Debug, Clone)]
pub(crate) struct ModDbEntry {
    #[allow(dead_code)]
    wiki_id: u32,
    chinese: String,
    english: Option<String>,
    /// mod / modpack / resourcepack / datapack / shader（旧库缺省 mod）
    kind: String,
}

#[derive(Debug)]
pub(crate) struct ModDb {
    pub updated: u64,
    pub schema: u64,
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
        let mut decoder = GzDecoder::new(bytes).take(MODDB_MAX_DECOMPRESSED + 1);
        let mut text = String::new();
        decoder
            .read_to_string(&mut text)
            .map_err(|e| format!("moddb 解压失败：{e}"))?;
        if text.len() as u64 > MODDB_MAX_DECOMPRESSED {
            return Err("moddb 解压后超出体积上限".into());
        }
        text
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("moddb 解析失败：{e}"))?;
    let updated = value.get("updated").and_then(|v| v.as_u64()).unwrap_or(0);
    let schema = value.get("v").and_then(|v| v.as_u64()).unwrap_or(1);
    let mut entries = Vec::new();
    if let Some(list) = value.get("entries").and_then(|v| v.as_array()) {
        if list.len() > MODDB_MAX_ENTRIES {
            return Err(format!("moddb 条目数异常（{}）", list.len()));
        }
        for item in list {
            let Some(fields) = item.as_array() else { continue };
            let Some(id) = fields.first().and_then(|v| v.as_u64()) else {
                continue;
            };
            let Some(cn) = fields
                .get(1)
                .and_then(|v| v.as_str())
                .filter(|v| v.chars().count() <= MODDB_MAX_NAME_CHARS)
            else {
                continue;
            };
            entries.push(ModDbEntry {
                wiki_id: id as u32,
                chinese: cn.to_string(),
                english: fields
                    .get(2)
                    .and_then(|v| v.as_str())
                    .filter(|v| !v.is_empty() && v.chars().count() <= MODDB_MAX_NAME_CHARS)
                    .map(str::to_string),
                kind: fields
                    .get(3)
                    .and_then(|v| v.as_str())
                    .filter(|v| !v.is_empty())
                    .unwrap_or("mod")
                    .to_string(),
            });
        }
    }
    if entries.is_empty() {
        return Err("moddb 内容为空".into());
    }
    Ok(ModDb {
        updated,
        schema,
        entries,
    })
}

fn db_file(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    // v2 文件名让带 kind 的新库独立于旧缓存，升级后必定重新下载。
    Ok(data_dir(app)?.join("moddb-v2.json"))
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

/// SPKI DER → 未压缩 EC 点（`0x04 || X || Y`）；ring 的 ECDSA 验签只接受这个形式。
fn ec_point_from_spki(spki: &[u8]) -> Option<&[u8]> {
    let point = spki.get(spki.len().checked_sub(65)?..)?;
    (point.first() == Some(&0x04)).then_some(point)
}

/// 用指定公钥（base64 SPKI）校验 payload 的 ECDSA-P256-SHA256 签名（DER）。
fn verify_with_key(pubkey_b64: &str, payload: &[u8], sig_der: &[u8]) -> bool {
    let Ok(spki) = base64::engine::general_purpose::STANDARD.decode(pubkey_b64) else {
        return false;
    };
    let Some(point) = ec_point_from_spki(&spki) else {
        return false;
    };
    ring::signature::UnparsedPublicKey::new(&ring::signature::ECDSA_P256_SHA256_ASN1, point)
        .verify(payload, sig_der)
        .is_ok()
}

fn verify_moddb_signature(payload: &[u8], sig_der: &[u8]) -> bool {
    verify_with_key(MODDB_SIGN_PUBKEY_B64, payload, sig_der)
}

/// 取 `<url>.sig`。源上没有签名文件返回 `Ok(None)`（发布范围只覆盖自建站点，
/// jsdelivr / GitHub 快照源本来就没有），有但体积离谱视为异常。
async fn fetch_signature(client: &reqwest::Client, url: &str) -> Result<Option<Vec<u8>>, String> {
    let resp = match client
        .get(format!("{url}.sig"))
        .header("User-Agent", launcher_user_agent())
        .send()
        .await
    {
        Ok(resp) => resp,
        Err(e) => return Err(e.to_string()),
    };
    if !resp.status().is_success() {
        return Ok(None);
    }
    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    if bytes.is_empty() || bytes.len() > MODDB_MAX_SIG {
        return Err(format!("签名体积异常（{} 字节）", bytes.len()));
    }
    Ok(Some(bytes.to_vec()))
}

/// 依次尝试候选源，返回（gzip 数据，是否通过签名校验）。
///
/// 拿到 `.sig` 但校验不过 → 直接跳过该源：内容被人改过，宁可不用。
/// 全都没有签名时才用无签名兜底（旧快照源、签名尚未铺到的镜像），
/// 否则新增的校验会把兜底链路整个打掉。
async fn download_db(app: &tauri::AppHandle) -> Result<(Vec<u8>, bool), String> {
    let client = http_client(app)?;
    let mut last_error = String::new();
    let mut unsigned: Option<Vec<u8>> = None;
    for url in MODDB_URLS {
        let attempt = client
            .get(url)
            .header("User-Agent", launcher_user_agent())
            .send()
            .await;
        let bytes = match attempt {
            Ok(resp) if resp.status().is_success() => match resp.bytes().await {
                Ok(b) if (16..=MODDB_MAX_DOWNLOAD as usize).contains(&b.len()) => b.to_vec(),
                Ok(_) => {
                    last_error = format!("{url}：响应体积不合规");
                    continue;
                }
                Err(e) => {
                    last_error = format!("{url}：{e}");
                    continue;
                }
            },
            Ok(resp) => {
                last_error = format!("{url}：HTTP {}", resp.status().as_u16());
                continue;
            }
            Err(e) => {
                last_error = format!("{url}：{e}");
                continue;
            }
        };
        match fetch_signature(&client, url).await {
            Ok(Some(sig)) => {
                if verify_moddb_signature(&bytes, &sig) {
                    return Ok((bytes, true));
                }
                last_error = format!("{url}：签名校验失败，内容可能被篡改");
            }
            Ok(None) => {
                if unsigned.is_none() {
                    unsigned = Some(bytes);
                }
                last_error = format!("{url}：未发布签名");
            }
            // 取签名失败按「无签名」处理：攻击者能让 `.sig` 请求失败，也就能
            // 让它返回 404，两者的兜底强度一样；在这里断掉反而会把可用数据丢掉。
            Err(e) => {
                if unsigned.is_none() {
                    unsigned = Some(bytes);
                }
                last_error = format!("{url}：签名获取失败（{e}）");
            }
        }
    }
    match unsigned {
        Some(bytes) => Ok((bytes, false)),
        None => Err(last_error),
    }
}

/// 取数据库（内存缓存 → 本地文件 → 网络刷新）。任何失败返回 None，
/// 调用方跳过精准匹配即可。
pub(crate) async fn moddb_entries(app: &tauri::AppHandle) -> Option<std::sync::Arc<ModDb>> {
    let path = db_file(app).ok()?;
    let age = file_age_secs(&path);

    // 内存缓存：文件未超期、schema 达标且已解析过就直接复用。
    if age < REFRESH_SECS {
        if let Some((_, db)) = db_cache().lock().ok()?.clone() {
            if db.schema >= MODDB_SCHEMA {
                return Some(db);
            }
        }
        // 本地旧 schema 文件：解析确认后决定是否仍需下载。
        if let Ok(bytes) = std::fs::read(&path) {
            if let Ok(db) = decode_db(&bytes) {
                if db.schema >= MODDB_SCHEMA {
                    let db = std::sync::Arc::new(db);
                    *db_cache().lock().ok()? = Some((unix_now(), db.clone()));
                    return Some(db);
                }
            }
        }
    }

    // 超期、缺失或 schema 过旧：下载刷新；失败则退回本地旧文件。
    if let Ok((bytes, _verified)) = download_db(app).await {
        if let Ok(db) = decode_db(&bytes) {
            let _ = std::fs::write(&path, &bytes);
            let db = std::sync::Arc::new(db);
            *db_cache().lock().ok()? = Some((unix_now(), db.clone()));
            return Some(db);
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
pub(crate) fn moddb_lookup(
    db: &ModDb,
    query: &str,
    kind: Option<&str>,
) -> Vec<PreciseMatch> {
    let query_chars: Vec<char> = query.trim().chars().collect();
    if query_chars.is_empty() {
        return Vec::new();
    }
    let mut matches: Vec<PreciseMatch> = db
        .entries
        .iter()
        .filter(|entry| kind.map_or(true, |kind| entry.kind == kind))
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
                // 自建反代优先（国内直连稳定），官方兜底。
                for base in [MODRINTH_MIRROR_URL, "https://api.modrinth.com/v2"] {
                    let mut request = client
                        .get(format!("{base}/search"))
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
                        .timeout(Duration::from_secs(6))
                        .send()
                        .await;
                    let value = match response {
                        Ok(resp) if resp.status().is_success() => {
                            resp.json::<serde_json::Value>().await.ok()
                        }
                        _ => None,
                    };
                    if let Some(value) = value {
                        let name = name;
                        return Some((name, value));
                    }
                }
                None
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
        let mut per_name = 0usize;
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
            per_name += 1;
            if hits.len() >= MAX_PRECISE {
                return hits;
            }
            if per_name >= MAX_PER_NAME {
                break;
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

/// 自有解析服务（优先）：种子库 + MC百科搜索合并，返回 JSON 英文名列表。
/// 一次请求拿全，比解析 HTML 快且稳定。
const MCMOD_RESOLVE_URL: &str = "https://mc.qlm.org.cn/resolve";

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
    let mut cache: HashMap<String, (u64, Vec<String>)> =
        serde_json::from_str(&text).unwrap_or_default();
    // 丢弃旧命名空间的条目（解析逻辑升级后不再可信）
    cache.retain(|key, _| key.starts_with(LIVE_CACHE_NS));
    cache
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
    kind: Option<&str>,
) -> Vec<String> {
    const TTL_SECS: u64 = 30 * 24 * 3600; // 30 天
    let mut cache = load_live_cache(app);
    let cache_key = format!(
        "{LIVE_CACHE_NS}{}:{query}",
        kind.unwrap_or("all")
    );
    if let Some((at, names)) = cache.get(&cache_key) {
        if unix_now().saturating_sub(*at) < TTL_SECS && !names.is_empty() {
            return names.clone();
        }
    }
    let client = match http_client(app) {
        Ok(c) => c,
        Err(_) => return Vec::new(),
    };
    // 优先走自有解析服务（种子库 + 搜索合并，JSON 直出）
    let mut resolve_params: Vec<(&str, &str)> = vec![("q", query)];
    if let Some(kind) = kind {
        resolve_params.push(("kind", kind));
    }
    let resolve_attempt = client
        .get(MCMOD_RESOLVE_URL)
        .query(&resolve_params)
        .header("User-Agent", launcher_user_agent())
        .timeout(Duration::from_secs(12))
        .send()
        .await;
    if let Ok(resp) = resolve_attempt {
        if resp.status().is_success() {
            if let Ok(value) = resp.json::<serde_json::Value>().await {
                let names: Vec<String> = value
                    .get("names")
                    .and_then(|v| v.as_array())
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .take(MAX_LOOKUPS)
                    .collect();
                if !names.is_empty() {
                    cache.insert(cache_key, (unix_now(), names.clone()));
                    save_live_cache(app, &cache);
                    return names;
                }
            }
        }
    }

    // 搜索页兜底只覆盖模组；整合包/材质包/数据包/光影靠 /resolve 的种子库。
    if let Some(kind) = kind {
        if kind != "mod" {
            return Vec::new();
        }
    }

    // 并发抓第 1、2 页（MC百科单页结果有限且排序每次有波动，双页合并
    // 覆盖率更高），任一源成功即用；代理与直连按序兜底。
    let mut parsed: Vec<(u32, String, Option<String>)> = Vec::new();
    for base in MCMOD_SEARCH_URLS {
        let fetch_page = |page: &'static str| {
            let client = client.clone();
            async move {
                // 单页偶发返回极短错误页，重试一次
                for attempt in 0..2 {
                    let response = client
                        .get(base)
                        .query(&[
                            ("key", query),
                            ("site", "all"),
                            ("filter", "0"),
                            ("page", page),
                        ])
                        .header("User-Agent", launcher_user_agent())
                        .timeout(Duration::from_secs(12))
                        .send()
                        .await;
                    if let Ok(resp) = response {
                        if resp.status().is_success() {
                            if let Ok(text) = resp.text().await {
                                if text.contains("class/") {
                                    return text;
                                }
                            }
                        }
                    }
                    if attempt == 0 {
                        tokio::time::sleep(Duration::from_millis(300)).await;
                    }
                }
                String::new()
            }
        };
        // MC百科搜索结果每页轮换（同一查询不同页/不同时刻给不同子集），
        // 并发抓 6 页合并以获得稳定覆盖。
        let pages = futures::future::join_all(
            ["1", "2", "3", "4", "5", "6"]
                .iter()
                .map(|p| fetch_page(p)),
        )
        .await;
        let mut found: Vec<(u32, String, Option<String>)> = Vec::new();
        for html in pages {
            if html.contains("class/") {
                for entry in parse_mcmod_search_html(&html, 30) {
                    if !found.iter().any(|(id, _, _)| *id == entry.0) {
                        found.push(entry);
                    }
                }
            }
        }
        if !found.is_empty() {
            parsed = found;
            break;
        }
    }
    if parsed.is_empty() {
        return Vec::new();
    }
    // 排序启发式：中文名「以查询词结尾」的最相关（旅行者背包/精妙背包 之于
    // 「背包」），其次「包含但不以查询词开头」（后缀类），再次其他。
    let q: Vec<char> = query.chars().collect();
    let rank = |cn: &str| -> u8 {
        let chars: Vec<char> = cn.chars().collect();
        let ends = chars.len() >= q.len() && chars[chars.len() - q.len()..] == q[..];
        let starts = chars.len() >= q.len() && chars[..q.len()] == q[..];
        if ends && !starts {
            0
        } else if ends {
            1
        } else {
            2
        }
    };
    parsed.sort_by_key(|(_, cn, _)| (rank(cn), cn.chars().count()));
    // 只保留带英文名的条目（能反查 Modrinth），英文名去重后限量
    let mut seen = HashSet::new();
    let names: Vec<String> = parsed
        .iter()
        .filter_map(|(_, _, en)| en.clone())
        .filter(|en| seen.insert(en.to_lowercase()))
        .take(MAX_LOOKUPS)
        .collect();
    if !names.is_empty() {
        cache.insert(cache_key, (unix_now(), names.clone()));
        save_live_cache(app, &cache);
    }
    names
}


#[cfg(test)]
mod moddb_tests {
    use super::*;

    fn db(entries: &[(&str, &str)]) -> ModDb {
        db_with_kinds(
            entries
                .iter()
                .map(|(cn, en)| (*cn, *en, "mod"))
                .collect::<Vec<_>>()
                .as_slice(),
        )
    }

    fn db_with_kinds(entries: &[(&str, &str, &str)]) -> ModDb {
        ModDb {
            updated: 0,
            schema: 2,
            entries: entries
                .iter()
                .map(|(cn, en, kind)| ModDbEntry {
                    wiki_id: 1,
                    chinese: (*cn).to_string(),
                    english: (!en.is_empty()).then(|| (*en).to_string()),
                    kind: (*kind).to_string(),
                })
                .collect(),
        }
    }


    /// 一次性测试密钥对应的 SPKI 公钥（`build/moddb-sign/test-sign.pem`，
    /// 与发布私钥无关，仅用于固定「签名字节 → 验签结果」的契约）。
    const TEST_PUBKEY_B64: &str =
        "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEF9Js2qKAZJ8gRGcYf0ImMqCCbCa1DurKQeHU6pb3Zm37BU1pqrVLZqhCF59lLadMhGKggmW7iKMt8Ehi+Afyew==";
    const TEST_PAYLOAD: &[u8] = b"aurora-moddb-test-payload-v1";
    /// `openssl dgst -sha256 -sign` 产出（OpenSSL 3.5.9 与 45 上的 1.0.2k 各一份）。
    /// 固定进来的意义：ring 只吃 ASN.1 DER，而发布侧就是命令行 openssl；这两份
    /// 字节能过，说明线上 `.sig` 能过，不必等真实发布才发现格式对不上。
    const TEST_SIG_OPENSSL3: &str = "MEUCIAINtAaCvDUdhjEN8BtcYW6AqlMzkcNxcotOkpw/1toKAiEA0ZaKMfwG99LWthSHxCYoVAwH/5Mvyly3WzkXlD6alHE=";
    const TEST_SIG_OPENSSL102: &str = "MEUCIQDOYJ9GJmDd675U2mx8LrI1aQR/HDozVa0Fg2rL8ulzgAIgO0ICl5i1m2pabBduMqmGKDhn500cPtDCZO1+3bqNozs=";

    fn b64(s: &str) -> Vec<u8> {
        base64::engine::general_purpose::STANDARD.decode(s).unwrap()
    }

    #[test]
    fn openssl_der_signatures_verify() {
        for (tag, sig) in [
            ("openssl 3.5.9", TEST_SIG_OPENSSL3),
            ("openssl 1.0.2k", TEST_SIG_OPENSSL102),
        ] {
            assert!(
                verify_with_key(TEST_PUBKEY_B64, TEST_PAYLOAD, &b64(sig)),
                "{tag} 产出的 DER 签名应被接受"
            );
        }
    }

    #[test]
    fn tampered_content_and_foreign_key_are_rejected() {
        let sig = b64(TEST_SIG_OPENSSL3);
        // 改一个字节（比如把模组指向别的 wiki id）→ 验签必须失败
        let mut edited = TEST_PAYLOAD.to_vec();
        edited.push(b'2');
        assert!(!verify_with_key(TEST_PUBKEY_B64, &edited, &sig));
        // 换公钥（别人的库冒充我们的）→ 失败
        assert!(!verify_with_key(MODDB_SIGN_PUBKEY_B64, TEST_PAYLOAD, &sig));
        // 截断 / 空签名（灌包与异常响应）→ 失败而不是 panic
        assert!(!verify_with_key(TEST_PUBKEY_B64, TEST_PAYLOAD, &sig[..sig.len() / 2]));
        assert!(!verify_with_key(TEST_PUBKEY_B64, TEST_PAYLOAD, &[]));
        // 公钥本身坏了 → 失败而不是 panic
        assert!(!verify_with_key("not base64!", TEST_PAYLOAD, &sig));
    }

    #[test]
    fn embedded_release_pubkey_is_a_valid_p256_point() {
        // 发布公钥写错一个字符会让所有源退化成「无签名兜底」，静默失去意义，
        // 所以这里硬性要求它能解析成 65 字节未压缩点。
        let spki = b64(MODDB_SIGN_PUBKEY_B64);
        let point = ec_point_from_spki(&spki).expect("MODDB_SIGN_PUBKEY_B64 不是合法 SPKI 尾部");
        assert_eq!(point.len(), 65);
        assert_eq!(point[0], 0x04);
    }

    /// 用线上真实发布的一对文件跑一遍内置公钥验签（默认 ignore，不联网）：
    /// ```text
    /// curl -o /tmp/db.gz https://mc.qlm.org.cn/moddb.json.gz
    /// curl -o /tmp/db.sig https://mc.qlm.org.cn/moddb.json.gz.sig
    /// MODDB_SIG_FIXTURE=/tmp/db.gz MODDB_SIG_FILE=/tmp/db.sig \
    ///   cargo test --offline --lib -- --ignored moddb
    /// ```
    /// 单元测试用的是固定样本，这里确认的是「发布机 openssl 现在产出的东西
    /// 能被现在编译进去的公钥接受」——换密钥或换签名算法后跑一次即可。
    #[test]
    #[ignore = "需要 MODDB_SIG_FIXTURE / MODDB_SIG_FILE 指向线上下载的文件"]
    fn published_signature_verifies() {
        let payload = std::fs::read(std::env::var("MODDB_SIG_FIXTURE").unwrap()).unwrap();
        let sig = std::fs::read(std::env::var("MODDB_SIG_FILE").unwrap()).unwrap();
        assert!(
            verify_moddb_signature(&payload, &sig),
            "线上签名无法用内置公钥验证（{} 字节 payload / {} 字节 sig）",
            payload.len(),
            sig.len()
        );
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
    fn resolve_service_backpack_finds_main_mods() {
        // 网络测试：依赖 mc.qlm.org.cn 解析服务（本地/CI 无网时跳过）
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let client = reqwest::Client::new();
            let resp = match client
                .get(MCMOD_RESOLVE_URL)
                .query(&[("q", "背包")])
                .header("User-Agent", launcher_user_agent())
                .timeout(Duration::from_secs(15))
                .send()
                .await
            {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("skip: resolve service unreachable: {e}");
                    return;
                }
            };
            let value: serde_json::Value = resp.json().await.expect("json");
            let names: Vec<String> = value
                .get("names")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect();
            println!("names={:?}", names);
            assert!(names.iter().any(|n| n == "Traveler's Backpack"));
            assert!(names.iter().any(|n| n == "Sophisticated Backpacks"));
        });
    }

    #[test]
    fn precise_lookup_works_for_pack_types() {
        // 网络测试：材质包/数据包/光影都能用英文名在对应 facets 下反查到
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let client = reqwest::Client::new();
            for (name, facet, expected_slug, expect_type) in [
                ("Better Leaves", "resourcepack", "betterleaves", "resourcepack"),
                ("Terralith", "datapack", "terralith", "mod"),
                ("Complementary Shaders", "shader", "complementary-reimagined", "shader"),
            ] {
                let facets = format!("[[\"project_type:{facet}\"]]");
                let hits =
                    precise_modrinth_hits(&client, &[name.to_string()], Some(facets)).await;
                assert!(
                    hits.iter().any(|h| h
                        .get("slug")
                        .and_then(|v| v.as_str())
                        == Some(expected_slug)),
                    "{name} ({facet}) -> {:?}",
                    hits.iter()
                        .map(|h| h.get("slug").and_then(|v| v.as_str()))
                        .collect::<Vec<_>>()
                );
                // Modrinth 对数据包把 project_type 报成 mod，调用方按
                // modrinth_hit_matches_kind 放行；其余类型应一致。
                if facet != "datapack" {
                    assert!(hits.iter().all(|h| h
                        .get("project_type")
                        .and_then(|v| v.as_str())
                        == Some(expect_type)));
                }
            }
        });
    }

    #[test]
    fn resolve_service_filters_kind() {
        // 网络测试：材质包/光影走种子库，/resolve 必须按 kind 过滤
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let client = reqwest::Client::new();
            for (query, kind, expected) in [
                ("互补光影", "shader", "Complementary Shaders"),
                ("更好的树叶", "resourcepack", "Better Leaves"),
            ] {
                let resp = match client
                    .get(MCMOD_RESOLVE_URL)
                    .query(&[("q", query), ("kind", kind)])
                    .header("User-Agent", launcher_user_agent())
                    .timeout(Duration::from_secs(15))
                    .send()
                    .await
                {
                    Ok(r) => r,
                    Err(e) => {
                        eprintln!("skip: resolve service unreachable: {e}");
                        return;
                    }
                };
                let value: serde_json::Value = resp.json().await.expect("json");
                assert_eq!(
                    value.get("kind").and_then(|v| v.as_str()),
                    Some(kind),
                    "{query}"
                );
                let names: Vec<String> = value
                    .get("names")
                    .and_then(|v| v.as_array())
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect();
                assert!(
                    names.iter().any(|n| n == expected),
                    "{query} ({kind}) -> {names:?}"
                );
            }
        });
    }

    // 复刻 mcmod_live_english_names 的取数逻辑（该函数依赖 AppHandle）
    async fn mcmod_live_english_names_rt(client: &reqwest::Client, query: &str) -> Vec<String> {
        for base in MCMOD_SEARCH_URLS {
            let mut found: Vec<(u32, String, Option<String>)> = Vec::new();
            for page in ["1", "2", "3", "4", "5", "6"] {
                let r = client
                    .get(base)
                    .query(&[("key", query), ("site", "all"), ("filter", "0"), ("page", page)])
                    .header("User-Agent", launcher_user_agent())
                    .timeout(Duration::from_secs(12))
                    .send()
                    .await;
                if let Ok(resp) = r {
                    if resp.status().is_success() {
                        if let Ok(text) = resp.text().await {
                            if text.contains("class/") {
                                for entry in parse_mcmod_search_html(&text, 30) {
                                    if !found.iter().any(|(id, _, _)| *id == entry.0) {
                                        found.push(entry);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if !found.is_empty() {
                let q: Vec<char> = query.chars().collect();
                let rank = |cn: &str| -> u8 {
                    let chars: Vec<char> = cn.chars().collect();
                    let ends = chars.len() >= q.len() && chars[chars.len() - q.len()..] == q[..];
                    let starts = chars.len() >= q.len() && chars[..q.len()] == q[..];
                    if ends && !starts { 0 } else if ends { 1 } else { 2 }
                };
                found.sort_by_key(|(_, cn, _)| (rank(cn), cn.chars().count()));
                let names: Vec<String> = found
                    .iter()
                    .filter_map(|(_, _, en)| en.clone())
                    .take(MAX_LOOKUPS)
                    .collect();
                if !names.is_empty() {
                    return names;
                }
            }
        }
        Vec::new()
    }


    #[test]
    fn decode_gzip_payload() {
        let payload = serde_json::json!({
            "v": 2u64,
            "updated": 1u64,
            "count": 3u64,
            "entries": [
                [1u64, "旅人标题", "Traveler's Titles", "mod"],
                [2u64, "旅人之路", ""],
                [3u64, "宝可梦整合包", "Pokemon Pack", "modpack"]
            ]
        });
        let gz = gzip_compress(payload.to_string().as_bytes());
        let db = decode_db(&gz).expect("decode");
        assert_eq!(db.schema, 2);
        assert_eq!(db.entries.len(), 3);
        assert_eq!(db.entries[0].english.as_deref(), Some("Traveler's Titles"));
        assert_eq!(db.entries[0].kind, "mod");
        // 旧格式（无第 4 列）按 mod 处理
        assert_eq!(db.entries[1].english, None);
        assert_eq!(db.entries[1].kind, "mod");
        assert_eq!(db.entries[2].kind, "modpack");
    }

    #[test]
    fn sources_are_https_only() {
        // 这份库决定「中文名 → 哪个模组」，明文 HTTP 源等于给中间人
        // 递刀（改内容即可把用户导向同名恶意模组）。
        for url in MODDB_URLS {
            assert!(url.starts_with("https://"), "中文名库源必须是 HTTPS：{url}");
        }
    }

    #[test]
    fn absurd_payloads_are_rejected() {
        // 超长「名称」不进内存，正常条目照常保留。
        let payload = serde_json::json!({
            "v": 2u64,
            "updated": 1u64,
            "entries": [
                [1u64, "甲".repeat(5000), "Junk", "mod"],
                [2u64, "旅人标题", "Traveler's Titles", "mod"]
            ]
        });
        let db = decode_db(&gzip_compress(payload.to_string().as_bytes())).expect("decode");
        assert_eq!(db.entries.len(), 1);
        assert_eq!(db.entries[0].chinese, "旅人标题");

        // 条目数超上限视为数据异常，整库拒收而不是静默截断。
        let many: Vec<Vec<serde_json::Value>> = (0..=MODDB_MAX_ENTRIES)
            .map(|i| vec![serde_json::json!(i), "模组".into(), "Mod".into()])
            .collect();
        let payload = serde_json::json!({ "v": 2u64, "updated": 1u64, "entries": many });
        let gz = gzip_compress(payload.to_string().as_bytes());
        assert!(decode_db(&gz).is_err(), "条目数超限必须拒收");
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
        let hits = moddb_lookup(&db, "旅人", None);
        // 前缀命中优先，包含其次。
        assert!(hits.len() >= 2);
        assert_eq!(hits[0].entry.chinese, "旅人标题");
        assert_eq!(hits[1].entry.chinese, "旅人之路");

        // 旅行标题 → 旅人标题 走相似度（LCS 3/4）。
        let fuzzy = moddb_lookup(&db, "旅行标题", None);
        assert!(fuzzy
            .iter()
            .any(|m| m.entry.chinese == "旅人标题" && m.score >= 60));
    }

    #[test]
    fn lookup_empty_and_no_match() {
        let db = db(&[("旅人标题", "Traveler's Titles")]);
        assert!(moddb_lookup(&db, "", None).is_empty());
        assert!(moddb_lookup(&db, "工业", None).is_empty());
    }

    #[test]
    fn lookup_filters_by_kind() {
        let db = db_with_kinds(&[
            ("宝可梦整合包", "Pokemon Pack", "modpack"),
            ("宝可梦模组", "Pokemon Mod", "mod"),
            ("宝可梦材质", "Pokemon Pack HD", "resourcepack"),
        ]);
        let mods = moddb_lookup(&db, "宝可梦", Some("mod"));
        assert_eq!(mods.len(), 1);
        assert_eq!(mods[0].entry.chinese, "宝可梦模组");
        let packs = moddb_lookup(&db, "宝可梦", Some("modpack"));
        assert_eq!(packs.len(), 1);
        assert_eq!(packs[0].entry.chinese, "宝可梦整合包");
        // 不指定类型时不过滤（兼容旧调用）
        assert_eq!(moddb_lookup(&db, "宝可梦", None).len(), 3);
    }

    #[test]
    fn english_names_dedup_and_cap() {
        let db = db(&[
            ("旅人标题", "Traveler's Titles"),
            ("旅人标题2", "Traveler's Titles"),
            ("旅人装备", "Traveler's Gear"),
        ]);
        let hits = moddb_lookup(&db, "旅人", None);
        let names = collect_english_names(&hits);
        assert_eq!(names, vec!["Traveler's Titles".to_string(), "Traveler's Gear".to_string()]);
    }

    #[test]
    fn normalize_keeps_alnum_only() {
        assert_eq!(normalize_name("Traveler's Titles!"), "travelerstitles");
        assert_eq!(normalize_name("Sodium"), "sodium");
    }
}
