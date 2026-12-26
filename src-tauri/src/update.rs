//! 启动器在线更新：从 GitHub Release 检查新版本、下载到数据目录 `updates/`
//! 并校验 SHA256。资产按「平台 + 架构 + 发行变体」筛选：Windows 的
//! `setup.exe` / `portable.exe`、Linux 的 `.deb` / `.rpm` / `.AppImage`、
//! macOS 的 `.dmg`（仅下载，手动安装）。安装版下载完成后自动运行安装器：
//! Windows 静默 NSIS 就地覆盖旧版本；Linux 经 pkexec 授权后用 apt/dpkg 或
//! dnf/rpm 安装，装完自动重启启动器。便携版（Windows exe / Linux AppImage）
//! 由启动器自身带参数拉起替换助手：先备份为 `*.old`，新版顶替原位后自动
//! 拉起，旧文件在下次启动时清理。

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use tauri::Emitter;

use crate::{data_dir, github_api_request, github_public_request, send_github_request};

const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/xcqm12/aurora-launcher/releases/latest";

#[derive(Debug, Serialize, Clone)]
pub(crate) struct UpdateAsset {
    name: String,
    url: String,
    size: u64,
    sha256: Option<String>,
    /// `setup` / `portable` / `deb` / `rpm` / `appimage` / `dmg` / `archive`。
    kind: String,
}

#[derive(Debug, Serialize, Clone)]
pub(crate) struct UpdateCheck {
    current: String,
    latest: String,
    update_available: bool,
    release_url: String,
    notes: String,
    assets: Vec<UpdateAsset>,
}

#[derive(Debug, Serialize, Clone)]
pub(crate) struct UpdateDownload {
    path: String,
    sha256: String,
    size: u64,
}

#[derive(Debug, Serialize, Clone)]
struct UpdateProgress {
    filename: String,
    downloaded: u64,
    total: u64,
}

/// 实际构建版本：CI 打 tag 时注入 AURORA_BUILD_VERSION（四段小版本期间
/// CARGO_PKG_VERSION 停在大版本号不变，更新比较必须用 tag 全量版本）。
/// 未注入（本地开发构建）时回落 CARGO_PKG_VERSION。
pub(crate) fn build_version() -> String {
    option_env!("AURORA_BUILD_VERSION")
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| value.trim_start_matches('v').to_string())
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string())
}

/// `x.y.z` → 数字段列表（`v` 前缀与非数字段容错，按 0 计）。
fn parse_version(text: &str) -> Vec<u64> {
    text.trim()
        .trim_start_matches('v')
        .split('.')
        .map(|part| part.trim().parse::<u64>().unwrap_or(0))
        .collect()
}

/// 逐段比较版本号（长度不足补 0）：`0.7.1.9 > 0.7.1.8`、`0.7.2 > 0.7.1.9`、
/// 相等返回 false。
fn version_newer(candidate: &str, current: &str) -> bool {
    let candidate = parse_version(candidate);
    let current = parse_version(current);
    for index in 0..candidate.len().max(current.len()) {
        let left = candidate.get(index).copied().unwrap_or(0);
        let right = current.get(index).copied().unwrap_or(0);
        if left != right {
            return left > right;
        }
    }
    false
}

/// 更新包形态（由资产文件名推断）。
const KIND_SETUP: &str = "setup";
const KIND_PORTABLE: &str = "portable";
const KIND_APPIMAGE: &str = "appimage";
const KIND_DEB: &str = "deb";
const KIND_RPM: &str = "rpm";
const KIND_DMG: &str = "dmg";
const KIND_ARCHIVE: &str = "archive";
const KIND_UNKNOWN: &str = "unknown";

/// 当前系统平台标识（`windows` / `linux` / `macos`）。
fn host_platform() -> &'static str {
    std::env::consts::OS
}

/// 当前 CPU 架构标识：`x64` / `arm64` / `x86` / `arm`。
fn host_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "x86" => "x86",
        "arm" => "arm",
        other => other,
    }
}

/// Release 资产的平台 / 架构 / 形态，全部由文件名推断。
#[derive(Debug, Clone, PartialEq, Eq)]
struct AssetInfo {
    platform: &'static str,
    arch: &'static str,
    kind: &'static str,
}

fn infer_platform(lower: &str) -> &'static str {
    if lower.ends_with(".exe") || lower.ends_with(".msi") {
        "windows"
    } else if lower.ends_with(".appimage")
        || lower.ends_with(".deb")
        || lower.ends_with(".rpm")
    {
        "linux"
    } else if lower.ends_with(".dmg") || lower.ends_with(".pkg") {
        "macos"
    } else if lower.contains("windows") {
        "windows"
    } else if lower.contains("linux") {
        "linux"
    } else if lower.contains("macos") || lower.contains("osx") || lower.contains("darwin") {
        "macos"
    } else {
        ""
    }
}

fn infer_arch(lower: &str) -> &'static str {
    if lower.contains("arm64") || lower.contains("aarch64") {
        "arm64"
    } else if lower.contains("x64") || lower.contains("x86_64") || lower.contains("amd64") {
        "x64"
    } else if lower.contains("x86") || lower.contains("i686") || lower.contains("i386") {
        "x86"
    } else {
        // 未标注架构的资产（历史 Windows 安装包）按 x64 处理。
        "x64"
    }
}

fn classify_asset(name: &str) -> AssetInfo {
    let lower = name.to_ascii_lowercase();
    let kind = if lower.ends_with(".exe") {
        if lower.contains("setup") {
            KIND_SETUP
        } else if lower.contains("portable") {
            KIND_PORTABLE
        } else {
            KIND_UNKNOWN
        }
    } else if lower.ends_with(".msi") {
        KIND_SETUP
    } else if lower.ends_with(".appimage") {
        KIND_APPIMAGE
    } else if lower.ends_with(".deb") {
        KIND_DEB
    } else if lower.ends_with(".rpm") {
        KIND_RPM
    } else if lower.ends_with(".dmg") || lower.ends_with(".pkg") {
        KIND_DMG
    } else if lower.ends_with(".tar.gz")
        || lower.ends_with(".tgz")
        || lower.ends_with(".tar.xz")
        || lower.ends_with(".zip")
    {
        KIND_ARCHIVE
    } else {
        KIND_UNKNOWN
    };
    AssetInfo {
        platform: infer_platform(&lower),
        arch: infer_arch(&lower),
        kind,
    }
}

/// 安装版（交给系统包管理器 / 安装器）支持的形态。
fn installer_kind_supported(kind: &str, platform: &str) -> bool {
    matches!(
        (kind, platform),
        (KIND_SETUP, "windows") | (KIND_DEB, "linux") | (KIND_RPM, "linux")
    )
}

/// 便携版（启动器自替换）支持的形态。
fn portable_kind_supported(kind: &str, platform: &str) -> bool {
    matches!(
        (kind, platform),
        (KIND_PORTABLE, "windows") | (KIND_APPIMAGE, "linux")
    )
}

fn installer_kind_hint() -> &'static str {
    if cfg!(windows) {
        "请选择安装版（setup）"
    } else if cfg!(target_os = "linux") {
        "请选择 .deb 或 .rpm 安装包"
    } else {
        "当前系统暂不支持自动安装"
    }
}

fn portable_kind_hint() -> &'static str {
    if cfg!(windows) {
        "请选择便携版（portable）"
    } else if cfg!(target_os = "linux") {
        "请选择 AppImage 便携包"
    } else {
        "当前系统暂不支持自动替换"
    }
}

/// 磁盘上真正可被替换的程序文件：Linux AppImage 内运行时 `current_exe`
/// 指向临时挂载目录，真实文件是 `$APPIMAGE`；其余情况用 `current_exe`。
fn self_program_path() -> Option<PathBuf> {
    if let Some(appimage) = std::env::var_os("APPIMAGE").map(PathBuf::from) {
        if appimage.is_file() {
            return Some(appimage);
        }
    }
    std::env::current_exe().ok()
}

fn same_file(left: &Path, right: &Path) -> bool {
    let canonical = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    canonical(left) == canonical(right)
}

/// SHA256SUMS.txt（`<sha256>  <文件名>`，sha256sum 标准格式）里找资产的
/// 哈希；格式不合法的行忽略。
fn sha256_for_asset(sums: &str, asset_name: &str) -> Option<String> {
    for line in sums.lines() {
        let mut parts = line.splitn(2, ' ');
        let hash = parts.next()?.trim();
        let file = parts.next()?.trim();
        if file == asset_name
            && hash.len() == 64
            && hash.chars().all(|c| c.is_ascii_hexdigit())
        {
            return Some(hash.to_lowercase());
        }
    }
    None
}

/// 最新 Release 里 `SHA256SUMS.txt` 资产的下载地址。
fn sums_asset_url(value: &serde_json::Value) -> Option<&str> {
    value
        .get("assets")?
        .as_array()?
        .iter()
        .find(|asset| {
            asset.get("name").and_then(|name| name.as_str()) == Some("SHA256SUMS.txt")
        })?
        .get("browser_download_url")?
        .as_str()
}

/// 下载地址里的 release tag（`.../releases/download/<tag>/<asset>`）；
/// CDN 直链（objects.githubusercontent.com）拿不到，返回 None 让调用方回退到最新 Release。
fn release_tag_from_url(url: &str) -> Option<&str> {
    const MARKER: &str = "/releases/download/";
    let rest = url.split_once(MARKER)?.1;
    let tag = rest.split('/').next().filter(|tag| !tag.is_empty())?;
    // 只放行常规 tag 字符集，畸形值一律回退到最新 Release 的清单。
    if tag
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-._".contains(c))
    {
        Some(tag)
    } else {
        None
    }
}

/// 取官方校验清单。拿不到就报错，让下载侧 fail-closed——
/// 不能退化成「清单缺失 → 不校验也照下照装」。
/// 按资产 URL 对应的 tag 取清单，避免用户拿着旧一轮的检查结果重下时被误拒。
async fn fetch_release_sums(client: &reqwest::Client, asset_url: &str) -> Result<String, String> {
    let endpoint = match release_tag_from_url(asset_url) {
        Some(tag) => format!(
            "https://api.github.com/repos/xcqm12/aurora-launcher/releases/tags/{tag}"
        ),
        None => LATEST_RELEASE_API.to_string(),
    };
    let response = send_github_request(client, &endpoint).await?;
    if !response.status().is_success() {
        return Err(format!(
            "校验清单获取失败：GitHub 返回 HTTP {}",
            response.status().as_u16()
        ));
    }
    let value: serde_json::Value = response
        .json()
        .await
        .map_err(|e| format!("Release 响应解析失败：{e}"))?;
    let url =
        sums_asset_url(&value).ok_or("对应 Release 未附带 SHA256SUMS.txt，无法校验更新包")?;
    let sums = send_github_request(client, url).await?;
    if !sums.status().is_success() {
        return Err("SHA256SUMS.txt 下载失败".into());
    }
    sums.text()
        .await
        .map_err(|e| format!("SHA256SUMS.txt 读取失败：{e}"))
}

/// 期望摘要只认官方清单，前端回传值仅做交叉核对：清单里没有该资产即拒绝，
/// 两边都有但不一致也拒绝（回传值被篡改时不至于照单全收）。
fn expected_update_sha256(
    sums: &str,
    asset_name: &str,
    caller_supplied: Option<&str>,
) -> Result<String, String> {
    let official = sha256_for_asset(sums, asset_name)
        .ok_or_else(|| format!("更新资产 {asset_name} 不在 SHA256SUMS.txt 中，已拒绝下载"))?;
    let Some(value) = caller_supplied.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(official);
    };
    let lowered = value.to_lowercase();
    if lowered.len() != 64 || !lowered.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("回传的更新哈希格式不合法".into());
    }
    if lowered != official {
        return Err(format!(
            "回传的更新哈希与官方 SHA256SUMS.txt 不一致（清单 {official}）"
        ));
    }
    Ok(official)
}

/// 校验通过的摘要写在安装包旁边；执行前再核对一次，覆盖「落盘之后内容被换
/// 或写坏」这段窗口。缺记录就要求重下，绝不静默放行。
fn digest_sidecar_path(target: &Path) -> PathBuf {
    let mut name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    name.push_str(".sha256");
    target.with_file_name(name)
}

fn record_verified_digest(target: &Path, digest: &str) -> Result<(), String> {
    std::fs::write(digest_sidecar_path(target), format!("{digest}\n"))
        .map_err(|e| format!("校验摘要写入失败：{e}"))
}

fn verify_recorded_digest(target: &Path) -> Result<(), String> {
    let recorded = std::fs::read_to_string(digest_sidecar_path(target))
        .map_err(|_| "更新包缺少校验记录，请重新下载后再安装".to_string())?;
    let recorded = recorded.trim().to_lowercase();
    if recorded.len() != 64 || !recorded.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("更新包校验记录不合法，请重新下载".into());
    }
    let actual = hash_file(target)?;
    if actual != recorded {
        return Err(format!(
            "更新包内容与校验记录不一致（记录 {recorded}，实际 {actual}），已拒绝执行"
        ));
    }
    Ok(())
}

fn updates_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let dir = data_dir(app)?.join("updates");
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建更新目录：{e}"))?;
    Ok(dir)
}

#[tauri::command]
pub(crate) async fn check_for_update(app: tauri::AppHandle) -> Result<UpdateCheck, String> {
    let client = crate::http_client(&app)?;
    let response = send_github_request(&client, LATEST_RELEASE_API).await?;
    if !response.status().is_success() {
        return Err(format!("GitHub 返回 HTTP {}", response.status().as_u16()));
    }
    let value: serde_json::Value = response
        .json()
        .await
        .map_err(|e| format!("Release 响应解析失败：{e}"))?;
    let latest = value
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .trim()
        .trim_start_matches('v')
        .to_string();
    if latest.is_empty() {
        return Err("Release 响应缺少 tag_name".into());
    }
    let current = build_version();
    let release_url = value
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    // Release 正文就是 RELEASE_NOTES.md，截一段展示足够。
    let notes: String = value
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .chars()
        .take(1500)
        .collect();
    // 只列当前发行版变体（锁区版 ↔ cn-restricted，标准版 ↔ standard）且
    // 适用于当前平台与架构的资产（Linux 会同时列出 deb / rpm / AppImage）。
    let variant = if crate::region_lock_enabled() {
        "cn-restricted"
    } else {
        "standard"
    };
    let platform = host_platform();
    let arch = host_arch();
    let mut assets = Vec::new();
    let mut sums_text = String::new();
    if let Some(list) = value.get("assets").and_then(|v| v.as_array()) {
        for asset in list {
            let name = asset
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let url = asset
                .get("browser_download_url")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let size = asset.get("size").and_then(|v| v.as_u64()).unwrap_or_default();
            if name == "SHA256SUMS.txt" {
                if let Ok(text) = send_github_request(&client, &url).await {
                    if text.status().is_success() {
                        if let Ok(body) = text.text().await {
                            sums_text = body;
                        }
                    }
                }
                continue;
            }
            if name.contains(variant) && !url.is_empty() {
                let info = classify_asset(&name);
                if info.platform == platform && info.arch == arch && info.kind != KIND_UNKNOWN {
                    assets.push(UpdateAsset {
                        name,
                        url,
                        size,
                        sha256: None,
                        kind: info.kind.to_string(),
                    });
                }
            }
        }
    }
    for asset in &mut assets {
        asset.sha256 = sha256_for_asset(&sums_text, &asset.name);
    }
    let update_available = version_newer(&latest, &current);
    Ok(UpdateCheck {
        current,
        latest,
        update_available,
        release_url,
        notes,
        assets,
    })
}

#[tauri::command]
pub(crate) async fn download_update(
    app: tauri::AppHandle,
    name: String,
    url: String,
    size: u64,
    sha256: Option<String>,
) -> Result<UpdateDownload, String> {
    // 只接受官方 Release 的下载地址，防止把任意 URL 写进本地文件。
    let allowed = url.starts_with("https://github.com/xcqm12/aurora-launcher/releases/download/")
        || url.starts_with("https://objects.githubusercontent.com/");
    if !allowed {
        return Err("更新下载地址不在官方 Release 域名内".into());
    }
    // 文件名只保留安全字符（资产名都是
    // `Aurora-Launcher-<版本>-<变体>-<平台>-<架构>.<扩展名>` 形态）。
    let safe_name: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || "-._".contains(*c))
        .collect();
    if safe_name.is_empty() || safe_name.starts_with('.') {
        return Err("非法的更新文件名".into());
    }
    let dir = updates_dir(&app)?;
    let target = dir.join(&safe_name);
    // 清掉上一轮留下的旧安装包（可能已有校验通过的最终文件则保留）。
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            if entry.path() != target {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    let filename = safe_name.clone();
    let emitter = app.clone();
    let client = crate::http_client_long(&app, UPDATE_DOWNLOAD_TIMEOUT_SECS)?;
    // 先取官方清单再下载：拿不到期望摘要就中止，不把几百 MB 的未校验产物落盘。
    let sums = fetch_release_sums(&client, &url).await?;
    let expected = expected_update_sha256(&sums, &filename, sha256.as_deref())?;
    let sources = update_source_order(&client, &url, &safe_name).await;
    let (downloaded, digest) =
        download_update_file(&client, &sources, &target, size, &filename, &emitter).await?;
    if digest != expected {
        // 哈希不匹配说明内容损坏或被替换：清掉 part 与旧产物，让用户重下。
        let _ = std::fs::remove_file(part_path(&target));
        let _ = std::fs::remove_file(&target);
        let _ = std::fs::remove_file(digest_sidecar_path(&target));
        return Err(format!(
            "更新文件 SHA256 校验失败（期望 {expected}，实际 {digest}）"
        ));
    }
    std::fs::rename(part_path(&target), &target)
        .map_err(|e| format!("更新文件写入失败：{e}"))?;
    record_verified_digest(&target, &digest)?;
    Ok(UpdateDownload {
        path: target.display().to_string(),
        sha256: digest,
        size: downloaded,
    })
}

/// 更新下载整体超时（秒）：慢速链路 7MiB 级资产需要数分钟。
const UPDATE_DOWNLOAD_TIMEOUT_SECS: u64 = 600;
/// 单文件安全上限。
const UPDATE_MAX_BYTES: u64 = 512 * 1024 * 1024;
/// 断点续传重试次数。
const UPDATE_ATTEMPTS: usize = 5;
/// 镜像源的重试次数：失败后还要回退 GitHub，不必重试太多次。
const UPDATE_MIRROR_ATTEMPTS: usize = 2;
/// 更新包镜像：分发站下载目录（与 GitHub Release 同名资产）。
const UPDATE_MIRROR_BASE: &str = "https://aurora.qlm.org.cn/download";

fn part_path(target: &std::path::Path) -> std::path::PathBuf {
    let mut name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    name.push_str(".part");
    target.with_file_name(name)
}

/// 更新包的下载源顺序：分发站镜像优先（国内直连比 GitHub 快），探测失败
/// （5 秒内无响应或返回错误）时改为 GitHub 优先，另一端始终作为兜底。
async fn update_source_order(
    client: &reqwest::Client,
    github: &str,
    asset_name: &str,
) -> Vec<String> {
    let mirror = format!("{UPDATE_MIRROR_BASE}/{asset_name}");
    let mirror_ok = client
        .get(&mirror)
        .header("Range", "bytes=0-0")
        .timeout(std::time::Duration::from_secs(5))
        .send()
        .await
        .map(|response| response.status().is_success())
        .unwrap_or(false);
    if mirror_ok {
        vec![mirror, github.to_string()]
    } else {
        vec![github.to_string(), mirror]
    }
}

fn is_mirror_url(url: &str) -> bool {
    url.starts_with(UPDATE_MIRROR_BASE)
}

/// 镜像源不带 GitHub 令牌（避免把令牌发给分发站），其余与 GitHub 请求一致。
fn update_request(client: &reqwest::Client, url: &str) -> reqwest::RequestBuilder {
    if is_mirror_url(url) {
        github_public_request(client, url)
    } else {
        github_api_request(client, url)
    }
}

/// 文件式下载（支持 HTTP Range 断点续传）：进度写入 `target.part`，
/// 流式喂 SHA-256，整个 45s 全局超时卡死慢速链路的问题由此绕开
/// （专用客户端 600s + 续传从已收字节继续）。返回 (字节数, sha256hex)。
async fn download_update_file(
    client: &reqwest::Client,
    urls: &[String],
    target: &std::path::Path,
    size_hint: u64,
    filename: &str,
    emitter: &tauri::AppHandle,
) -> Result<(u64, String), String> {
    let mut on_progress = move |downloaded: u64, total: u64| {
        let _ = emitter.emit(
            "update-progress",
            UpdateProgress {
                filename: filename.to_string(),
                downloaded,
                total: if total > 0 { total } else { size_hint },
            },
        );
    };
    download_update_from_sources(client, urls, target, size_hint, &mut on_progress).await
}

/// 多源下载：按顺序尝试每个 URL（共享同一个 `.part` 续传进度），全部失败
/// 才报错。镜像部分文件损坏时由命令层的 SHA256 校验兜底。
async fn download_update_from_sources(
    client: &reqwest::Client,
    urls: &[String],
    target: &std::path::Path,
    size_hint: u64,
    on_progress: &mut (dyn FnMut(u64, u64) + Send),
) -> Result<(u64, String), String> {
    let mut last_error = String::new();
    for (index, url) in urls.iter().enumerate() {
        let attempts = if index + 1 < urls.len() {
            UPDATE_MIRROR_ATTEMPTS
        } else {
            UPDATE_ATTEMPTS
        };
        match download_update_file_with(client, url, target, size_hint, attempts, on_progress).await
        {
            Ok(result) => return Ok(result),
            Err(error) => last_error = error,
        }
    }
    Err(last_error)
}

/// 文件式断点续传下载核心（进度回调解耦，便于测试）：请求带 Range 从
/// `target.part` 已收字节继续，流式喂 SHA-256；服务器不支持 Range（200）
/// 自动丢弃重下，Range 越界（416）重置。返回 (字节数, sha256hex)。
async fn download_update_file_with(
    client: &reqwest::Client,
    url: &str,
    target: &std::path::Path,
    size_hint: u64,
    attempts: usize,
    on_progress: &mut (dyn FnMut(u64, u64) + Send),
) -> Result<(u64, String), String> {
    use std::io::Write;
    let part = part_path(target);
    let emit = &mut *on_progress;

    // 已有 part：续传（长度超上限则丢弃重来）。
    let mut received: u64 = match std::fs::metadata(&part) {
        Ok(meta) if meta.len() <= UPDATE_MAX_BYTES => meta.len(),
        _ => {
            let _ = std::fs::remove_file(&part);
            0
        }
    };
    // part 已完整（上次流结束但校验/改名前中断）：直接哈希返回。
    if size_hint > 0 && received == size_hint && received > 0 {
        let digest = hash_file(&part)?;
        return Ok((received, digest));
    }

    let mut last_error = String::new();
    for attempt in 1..=attempts {
        if attempt > 1 {
            tokio::time::sleep(std::time::Duration::from_millis(
                600 * attempt as u64,
            ))
            .await;
        }
        let mut request = update_request(client, url);
        if received > 0 {
            request = request.header("Range", format!("bytes={received}-"));
        }
        let mut response = match request.send().await {
            Ok(item) => item,
            Err(error) => {
                last_error = error.to_string();
                continue;
            }
        };
        // token 过期/失效（401）时改匿名重试同一 Range 请求。
        if response.status().as_u16() == 401 && crate::github_api_token().is_some() {
            let mut retry = github_public_request(client, url);
            if received > 0 {
                retry = retry.header("Range", format!("bytes={received}-"));
            }
            match retry.send().await {
                Ok(item) => response = item,
                Err(error) => {
                    last_error = error.to_string();
                    continue;
                }
            }
        }
        let status = response.status();
        if status.as_u16() == 416 {
            // Range 起点越界（远端文件变小）：丢弃 part 重来。
            received = 0;
            let _ = std::fs::remove_file(&part);
            last_error = "HTTP 416".into();
            continue;
        }
        if !status.is_success() {
            last_error = format!("HTTP {}", status.as_u16());
            if (400..500).contains(&status.as_u16()) && status.as_u16() != 416 {
                return Err(format!("更新下载失败：{last_error}"));
            }
            continue;
        }
        let resumed = status.as_u16() == 206;
        if !resumed && received > 0 {
            // 服务器不支持 Range（200 全量）：重开。
            received = 0;
            let _ = std::fs::remove_file(&part);
        }
        let total = response
            .content_length()
            .map(|len| len + received)
            .unwrap_or(size_hint);
        let mut hasher = Sha256::new();
        let mut file = if resumed && received > 0 {
            // 把已收部分喂进哈希，续写 part。
            let existing = std::fs::read(&part)
                .map_err(|e| format!("续传临时文件读取失败：{e}"))?;
            hasher.update(&existing);
            std::fs::OpenOptions::new()
                .append(true)
                .open(&part)
                .map_err(|e| format!("续传临时文件打开失败：{e}"))?
        } else {
            std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&part)
                .map_err(|e| format!("更新临时文件创建失败：{e}"))?
        };
        let mut response = response;
        let mut chunk_error: Option<String> = None;
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) => {
                    if let Err(e) = file.write_all(&chunk) {
                        chunk_error = Some(format!("更新临时文件写入失败：{e}"));
                        break;
                    }
                    hasher.update(&chunk);
                    received += chunk.len() as u64;
                    if received > UPDATE_MAX_BYTES {
                        chunk_error = Some("更新文件超过 512 MiB 安全上限".into());
                        break;
                    }
                    emit(received, total);
                }
                Ok(None) => break,
                Err(error) => {
                    chunk_error = Some(error.to_string());
                    break;
                }
            }
        }
        drop(file);
        match chunk_error {
            None => {
                let digest = hex::encode(hasher.finalize());
                emit(received, total);
                return Ok((received, digest));
            }
            Some(error) => {
                // part 保留，下一轮从 received 继续。
                last_error = error;
            }
        }
    }
    Err(format!("更新下载失败（已尝试 {attempts} 次）：{last_error}"))
}

fn hash_file(path: &std::path::Path) -> Result<String, String> {
    use std::io::Read;
    let mut file =
        std::fs::File::open(path).map_err(|e| format!("更新临时文件读取失败：{e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("更新临时文件读取失败：{e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

#[tauri::command]
pub(crate) fn open_update_folder(app: tauri::AppHandle) -> Result<(), String> {
    let dir = updates_dir(&app)?;
    tauri_plugin_opener::open_path(dir, None::<&str>)
        .map_err(|e| format!("无法打开目录：{e}"))
}

/// 校验更新包路径：必须位于更新目录内，且文件名能被识别为当前平台的
/// 更新包（安装版 / 便携版的形态由调用方进一步约束）。
fn validate_update_package(dir: &Path, path: &str) -> Result<PathBuf, String> {
    let dir = dir
        .canonicalize()
        .map_err(|e| format!("更新目录不可用：{e}"))?;
    let canonical = PathBuf::from(path)
        .canonicalize()
        .map_err(|e| format!("更新文件不存在：{e}"))?;
    if !canonical.starts_with(&dir) {
        return Err("更新文件不在更新目录内".into());
    }
    let name = canonical
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let info = classify_asset(&name);
    if info.kind == KIND_UNKNOWN || info.platform.is_empty() {
        return Err("更新文件格式无法识别".into());
    }
    if info.platform != host_platform() {
        return Err(format!(
            "该更新包适用于 {}，与当前系统不匹配",
            info.platform
        ));
    }
    Ok(canonical)
}

/// 安装版更新包：Windows 是 `setup` exe，Linux 是 deb/rpm。
fn validate_update_installer(dir: &Path, path: &str) -> Result<PathBuf, String> {
    let canonical = validate_update_package(dir, path)?;
    let name = canonical
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let info = classify_asset(&name);
    if !installer_kind_supported(info.kind, host_platform()) {
        return Err(format!(
            "该文件不是当前系统可用的安装版更新包，{}",
            installer_kind_hint()
        ));
    }
    verify_recorded_digest(&canonical)?;
    Ok(canonical)
}

/// 便携版更新包：Windows 是 `portable` exe，Linux 是 AppImage。
fn validate_update_portable(dir: &Path, path: &str) -> Result<PathBuf, String> {
    let canonical = validate_update_package(dir, path)?;
    let name = canonical
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let info = classify_asset(&name);
    if !portable_kind_supported(info.kind, host_platform()) {
        return Err(format!(
            "该文件不是当前系统可用的便携版更新包，{}",
            portable_kind_hint()
        ));
    }
    verify_recorded_digest(&canonical)?;
    Ok(canonical)
}

/// 静默运行已校验的安装包完成更新：Windows 用 NSIS `/S /R` 就地覆盖旧
/// 版本（原安装位置、快捷方式与注册项沿用）；Linux 用 pkexec 弹一次系统
/// 授权，由 apt/dpkg（deb）或 dnf/rpm（rpm）安装并自动重启新版。用户数据
/// 目录不随升级清理；当前进程随后主动退出，释放主程序文件占用。
#[tauri::command]
pub(crate) fn apply_update(app: tauri::AppHandle, path: String) -> Result<(), String> {
    let target = validate_update_installer(&updates_dir(&app)?, &path)?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut command = std::process::Command::new(&target);
        command.args(["/S", "/R"]);
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
        command
            .spawn()
            .map_err(|e| format!("无法启动更新安装包：{e}"))?;
    }
    #[cfg(target_os = "linux")]
    {
        spawn_linux_package_install(&target)?;
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = &target;
        return Err("当前系统暂不支持自动安装更新，请手动安装下载的更新包".into());
    }
    let handle = app.clone();
    std::thread::spawn(move || {
        // 给安装器留出接管时间；静默模式下它也会主动结束仍在运行的旧进程。
        std::thread::sleep(std::time::Duration::from_millis(800));
        handle.exit(0);
    });
    Ok(())
}

/// Linux 安装包（deb/rpm）：外层 shell 保持当前用户身份，只有包管理器
/// 步骤经 pkexec 提权；安装成功后再拉起新版启动器。日志写到临时目录。
#[cfg(target_os = "linux")]
fn spawn_linux_package_install(package: &Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("无法定位当前程序：{e}"))?;
    let pkexec_available = std::process::Command::new("sh")
        .arg("-c")
        .arg("command -v pkexec >/dev/null 2>&1")
        .status()
        .map(|status| status.success())
        .unwrap_or(false);
    if !pkexec_available {
        return Err("未找到 pkexec（polkit），无法弹出系统授权；请手动安装下载的更新包".into());
    }
    let name = package
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    // 小版本号（0.7.4.4）进不了包版本（tauri 要求 semver，始终是 0.7.4），
    // apt / dnf 会按「版本没变」判定已是最新而跳过，所以先强制安装给定文件，
    // 依赖不满足时再交给包管理器补齐。
    let install = if name.ends_with(".deb") {
        "dpkg -i -- \"$1\" || apt-get install -y -f -- \"$1\""
    } else {
        "rpm -Uvh --replacepkgs -- \"$1\" || dnf install -y -- \"$1\""
    };
    let script = format!(
        "sleep 2; pkexec sh -c '{install}' sh \"$1\"; rc=$?; \
         if [ $rc -eq 0 ]; then exec \"$2\"; fi; exit $rc"
    );
    let mut command = std::process::Command::new("sh");
    command
        .arg("-c")
        .arg(script)
        .arg("aurora-update")
        .arg(package)
        .arg(&exe)
        .stdin(std::process::Stdio::null());
    match std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(std::env::temp_dir().join("aurora-linux-update.log"))
    {
        Ok(file) => {
            command.stdout(file.try_clone().map_err(|e| e.to_string())?);
            command.stderr(file);
        }
        Err(_) => {
            command.stdout(std::process::Stdio::null());
            command.stderr(std::process::Stdio::null());
        }
    }
    command
        .spawn()
        .map_err(|e| format!("无法启动系统安装程序：{e}"))?;
    Ok(())
}

/// 替换助手的启动参数：`--portable-update-swap <下载包> <当前程序>`。
const PORTABLE_SWAP_FLAG: &str = "--portable-update-swap";

/// 同名附加后缀：`Aurora Launcher.exe` → `Aurora Launcher.exe.old`。
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(suffix);
    path.with_file_name(name)
}

/// 用已就位的 `<程序>.new` 顶替原程序：原程序改名 `.old` 备份，新版改名
/// 回原位；任一步失败尝试回滚，保证原程序仍可启动。
fn install_staged_program(dest: &Path, staged: &Path) -> Result<(), String> {
    let old = with_suffix(dest, ".old");
    if old.exists() {
        std::fs::remove_file(&old).map_err(|e| format!("无法清理上次的旧版本备份：{e}"))?;
    }
    std::fs::rename(dest, &old).map_err(|e| format!("无法备份当前程序：{e}"))?;
    if let Err(error) = std::fs::rename(staged, dest) {
        let _ = std::fs::rename(&old, dest);
        return Err(format!("无法写入新版程序：{error}"));
    }
    Ok(())
}

fn spawn_program(path: &Path, work_dir: Option<&Path>) -> std::io::Result<()> {
    let mut command = std::process::Command::new(path);
    if let Some(dir) = work_dir {
        command.current_dir(dir);
    }
    // 不把旧 AppImage 的挂载环境变量带给新进程；新 AppImage 运行时自己会重设。
    command.env_remove("APPIMAGE").env_remove("APPDIR");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.spawn().map(|_| ())
}

/// 替换助手日志：助手没有 Tauri 上下文，排障信息写临时目录。
fn log_swap_event(message: &str) {
    use std::io::Write;
    let path = std::env::temp_dir().join("aurora-portable-update.log");
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{message}");
    }
}

/// 便携版替换助手入口（main 在 Tauri 初始化前调用）：返回 Some(退出码)
/// 表示当前进程是助手、已处理完毕；None 表示正常启动。
pub(crate) fn run_portable_update_helper(args: &[OsString]) -> Option<i32> {
    let index = args
        .iter()
        .position(|arg| arg.to_str() == Some(PORTABLE_SWAP_FLAG))?;
    let (Some(download), Some(dest)) = (args.get(index + 1), args.get(index + 2)) else {
        log_swap_event("便携版更新助手参数缺失");
        return Some(2);
    };
    let download = PathBuf::from(download);
    let dest = PathBuf::from(dest);
    // 助手只允许替换自己所在的程序，防止被当作任意文件改名工具使用。
    // Linux AppImage 内运行时 current_exe 指向临时挂载目录，真实程序是
    // `$APPIMAGE`，两者任一命中 dest 即可。
    let current_ok = std::env::current_exe()
        .map(|current| same_file(&current, &dest))
        .unwrap_or(false)
        || std::env::var_os("APPIMAGE")
            .map(|path| same_file(Path::new(&path), &dest))
            .unwrap_or(false);
    if !current_ok {
        log_swap_event(&format!(
            "便携版更新助手拒绝执行：目标不是当前程序（{}）",
            dest.display()
        ));
        return Some(3);
    }
    log_swap_event(&format!("便携版更新：替换 {}", dest.display()));
    // 旧启动器被要求 800ms 后退出；多等一会儿避免新旧实例的退出/启动
    // 状态交错。运行中的 exe 允许改名，即使旧进程尚未退出也能完成替换。
    std::thread::sleep(std::time::Duration::from_millis(1500));
    if let Err(error) = install_staged_program(&dest, &with_suffix(&dest, ".new")) {
        log_swap_event(&format!("便携版更新失败：{error}"));
        return Some(1);
    }
    if let Err(error) = spawn_program(&dest, dest.parent()) {
        log_swap_event(&format!(
            "便携版已替换但新版启动失败：{error}；旧版本备份保留为 {}",
            with_suffix(&dest, ".old").display()
        ));
        return Some(1);
    }
    let _ = std::fs::remove_file(&download);
    log_swap_event("便携版更新完成：新版已启动，旧版本备份将在下次启动时清理");
    Some(0)
}

/// 便携版自更新（Windows portable exe / Linux AppImage）：先把已校验的
/// 新版复制为 `<当前程序>.new`（目录不可写立即报错，装到系统目录的版本
/// 应改用安装版更新），再拉起自身替换助手完成改名与重启，本进程随后退出。
#[tauri::command]
pub(crate) fn apply_portable_update(app: tauri::AppHandle, path: String) -> Result<(), String> {
    let download = validate_update_portable(&updates_dir(&app)?, &path)?;
    // Linux 只有 AppImage 运行形态能自替换：deb/rpm 装出来的程序由系统包
    // 管理器管理，直接改名覆盖会让包数据库与实际文件对不上。
    #[cfg(target_os = "linux")]
    if std::env::var_os("APPIMAGE").is_none() {
        return Err("当前程序不是 AppImage 便携版，请改用 deb / rpm 安装包更新".into());
    }
    let dest = self_program_path().ok_or_else(|| "无法定位当前程序".to_string())?;
    if download == dest {
        return Err("更新文件与当前程序相同".into());
    }
    let staged = with_suffix(&dest, ".new");
    let _ = std::fs::remove_file(&staged);
    std::fs::copy(&download, &staged).map_err(|e| {
        format!("无法写入当前程序目录（{e}）。安装版请改用对应的安装包，便携版请确认程序目录可写")
    })?;
    let expected = std::fs::metadata(&download)
        .map_err(|e| format!("更新文件不可用：{e}"))?
        .len();
    let staged_len = std::fs::metadata(&staged)
        .map(|m| m.len())
        .unwrap_or_default();
    if staged_len != expected {
        let _ = std::fs::remove_file(&staged);
        return Err("新版程序写入不完整（磁盘空间不足？），请重试".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(error) =
            std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))
        {
            let _ = std::fs::remove_file(&staged);
            return Err(format!("无法设置新版程序执行权限：{error}"));
        }
    }
    let mut command = std::process::Command::new(&dest);
    command.arg(PORTABLE_SWAP_FLAG).arg(&download).arg(&dest);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    if let Err(error) = command.spawn() {
        let _ = std::fs::remove_file(&staged);
        return Err(format!("无法启动更新助手：{error}"));
    }
    let handle = app.clone();
    std::thread::spawn(move || {
        // 给助手留出启动时间后退出；助手在新旧交错前会再等 1.5s 再替换。
        std::thread::sleep(std::time::Duration::from_millis(800));
        handle.exit(0);
    });
    Ok(())
}

/// 启动时清理便携版更新残留：上次替换后旧版本备份 `<程序>.old` 由新进程
/// 删除（替换助手自身还占用着该文件，需等它退出后再删）。
pub(crate) fn cleanup_portable_update_leftovers() {
    std::thread::spawn(|| {
        let Some(exe) = self_program_path() else {
            return;
        };
        let old = with_suffix(&exe, ".old");
        for _ in 0..20 {
            if !old.exists() {
                return;
            }
            if std::fs::remove_file(&old).is_ok() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
    });
}

#[cfg(test)]
mod update_tests {
    use super::*;

    /// 本地 mock HTTP 服务器：按需支持 Range（206）/拒绝 Range（200）/
    /// 越界 416。返回 (地址, 关闭句柄)。
    fn spawn_mock_server(body: Vec<u8>, support_range: bool) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr_str = listener.local_addr().expect("addr").to_string();
        std::thread::spawn(move || {
            // 按连接逐个处理；测试连接数有限，串行足够。
            for stream in listener.incoming() {
                let mut stream = match stream {
                    Ok(s) => s,
                    Err(_) => break,
                };
                let mut buf = Vec::new();
                // 读到请求头结束
                loop {
                    let mut chunk = [0u8; 4096];
                    let n = match stream.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(n) => n,
                        Err(_) => break,
                    };
                    buf.extend_from_slice(&chunk[..n]);
                    if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
                let text = String::from_utf8_lossy(&buf);
                let range = text
                    .to_ascii_lowercase()
                    .lines()
                    .find(|l| l.starts_with("range:"))
                    .and_then(|l| l.split_once("bytes=").map(|(_, v)| v.to_string()));
                if range.is_none() || !support_range {
                    // 无 Range 头，或服务器不支持 Range：一律 200 全量。
                    let _ = stream.write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        )
                        .as_bytes(),
                    );
                    let _ = stream.write_all(&body);
                    continue;
                }
                let start: u64 = range
                    .unwrap()
                    .split('-')
                    .next()
                    .unwrap_or("0")
                    .parse()
                    .unwrap_or(0);
                if start as usize >= body.len() {
                    let _ = stream.write_all(
                        b"HTTP/1.1 416 Range Not Satisfiable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                    continue;
                }
                let slice = &body[start as usize..];
                let _ = stream.write_all(
                    format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        slice.len()
                    )
                    .as_bytes(),
                );
                let _ = stream.write_all(slice);
            }
        });
        format!("http://{addr_str}/file")
    }

    fn test_client() -> reqwest::Client {
        reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .expect("client")
    }

    fn temp_target(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "aurora-update-test-{}-{}",
            std::process::id(),
            name
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        dir.join("asset.exe")
    }

    fn sha256_hex(data: &[u8]) -> String {
        hex::encode(Sha256::digest(data))
    }

    #[tokio::test]
    async fn download_full_file_computes_sha() {
        let body: Vec<u8> = (0..=255u8).cycle().take(300_000).collect();
        let url = spawn_mock_server(body.clone(), true);
        let target = temp_target("full");
        let (n, digest) = download_update_file_with(
            &test_client(),
            &url,
            &target,
            body.len() as u64,
            UPDATE_ATTEMPTS,
            &mut |_, _| {},
        )
        .await
        .expect("download");
        assert_eq!(n as usize, body.len());
        assert_eq!(digest, sha256_hex(&body));
        // 改名发生在命令层校验之后：核心函数保留 .part 且内容完整
        assert!(part_path(&target).exists());
        assert_eq!(std::fs::read(part_path(&target)).unwrap(), body);
        let _ = std::fs::remove_dir_all(target.parent().unwrap());
            }

    #[tokio::test]
    async fn download_resumes_from_existing_part() {
        let body: Vec<u8> = (0..=255u8).cycle().take(200_000).collect();
        let url = spawn_mock_server(body.clone(), true);
        let target = temp_target("resume");
        // 预置 50% 的 part（模拟上次中断），并校验请求确实带了 Range。
        let half = body.len() / 2;
        std::fs::write(part_path(&target), &body[..half]).expect("seed part");
        let client = test_client();
        // 用一个记录 Range 的代理层不可行，这里直接看结果：续传成功且
        // 哈希正确即说明 Range 语义正确（mock 只在 Range 命中时回 206）。
        let (n, digest) = download_update_file_with(
            &client,
            &url,
            &target,
            body.len() as u64,
            UPDATE_ATTEMPTS,
            &mut |_, _| {},
        )
        .await
        .expect("resume download");
        assert_eq!(n as usize, body.len());
        assert_eq!(digest, sha256_hex(&body));
        let _ = std::fs::remove_dir_all(target.parent().unwrap());
            }

    #[tokio::test]
    async fn download_resets_when_server_ignores_range() {
        let body: Vec<u8> = (0..=255u8).cycle().take(120_000).collect();
        // support_range=false：无论带不带 Range 都回 200 全量
        let url = spawn_mock_server(body.clone(), false);
        let target = temp_target("reset");
        std::fs::write(part_path(&target), b"stale-stale-stale").expect("seed part");
        let (n, digest) = download_update_file_with(
            &test_client(),
            &url,
            &target,
            body.len() as u64,
            UPDATE_ATTEMPTS,
            &mut |_, _| {},
        )
        .await
        .expect("download");
        assert_eq!(n as usize, body.len());
        assert_eq!(digest, sha256_hex(&body));
        let _ = std::fs::remove_dir_all(target.parent().unwrap());
            }

    #[tokio::test]
    async fn download_falls_back_to_next_source() {
        let body: Vec<u8> = (0..=255u8).cycle().take(150_000).collect();
        let good = spawn_mock_server(body.clone(), true);
        // 第一个源不可达（连接被拒绝），应自动切换到第二个源。
        let bad = "http://127.0.0.1:9/file".to_string();
        let target = temp_target("fallback");
        let (n, digest) = download_update_from_sources(
            &test_client(),
            &[bad, good],
            &target,
            body.len() as u64,
            &mut |_, _| {},
        )
        .await
        .expect("fallback download");
        assert_eq!(n as usize, body.len());
        assert_eq!(digest, sha256_hex(&body));
        let _ = std::fs::remove_dir_all(target.parent().unwrap());
    }

    #[test]
    fn mirror_url_detection() {
        assert!(is_mirror_url(
            "https://aurora.qlm.org.cn/download/Aurora-Launcher-0.7.4.3-standard-portable.exe"
        ));
        assert!(!is_mirror_url(
            "https://github.com/xcqm12/aurora-launcher/releases/download/v0.7.4.3/a.exe"
        ));
    }

    #[test]
    fn version_compare_four_segments() {
        assert!(version_newer("0.7.1.8", "0.7.1.7"));
        assert!(version_newer("0.7.1.9", "0.7.1.8"));
        assert!(!version_newer("0.7.1.8", "0.7.1.8"));
        assert!(!version_newer("0.7.1.7", "0.7.1.8"));
    }

    #[test]
    fn version_compare_mixed_lengths() {
        // 四段小版本期间 tag 是 0.7.1.x，本地构建回落 0.7.1。
        assert!(version_newer("0.7.1.1", "0.7.1"));
        assert!(!version_newer("0.7.1", "0.7.1.1"));
        // 第三段顺延（0.7.1 系列结束 → 0.7.2）大于所有四段。
        assert!(version_newer("0.7.2", "0.7.1.9"));
        assert!(!version_newer("0.7.1.9", "0.7.2"));
        assert!(version_newer("0.8.0", "0.7.9.9"));
    }

    #[test]
    fn version_compare_tolerates_prefix_and_junk() {
        assert!(version_newer("v0.7.1.8", "0.7.1.7"));
        assert!(!version_newer("v0.7.1.7", "0.7.1.7"));
        // 数字段按数值比较（字符串比较会错判 "10" < "9"）。
        assert!(version_newer("0.7.10", "0.7.9.9"));
        // 预发布后缀所在的段解析失败按 0 计 → 视为不更新（保守正确）。
        assert!(!version_newer("0.7.2-beta", "0.7.1.9"));
        assert!(!version_newer("", "0.7.1"));
    }

    #[test]
    fn sums_lookup_matches_name_exactly() {
        let sums = format!(
            "{}  Aurora-Launcher-0.7.1.8-standard-portable.exe\n{}  Aurora-Launcher-0.7.1.8-standard-x64-setup.exe\n",
            "a".repeat(64),
            "b".repeat(64)
        );
        let hash = sha256_for_asset(&sums, "Aurora-Launcher-0.7.1.8-standard-portable.exe");
        assert_eq!(hash.as_deref(), Some("a".repeat(64).as_str()));
        assert_eq!(sha256_for_asset(&sums, "missing.exe"), None);
        // 哈希长度/字符不合法的行不采信。
        let bad = "zz  Aurora-Launcher-0.7.1.8-standard-portable.exe\n";
        assert_eq!(sha256_for_asset(bad, "Aurora-Launcher-0.7.1.8-standard-portable.exe"), None);
    }

    #[cfg(any(windows, target_os = "linux"))]
    fn host_installer_file_name() -> &'static str {
        if cfg!(windows) {
            "Aurora-Launcher-0.7.4.4-standard-x64-setup.exe"
        } else {
            "Aurora-Launcher-0.7.4.4-standard-linux-x64.deb"
        }
    }

    #[cfg(any(windows, target_os = "linux"))]
    fn host_portable_file_name() -> &'static str {
        if cfg!(windows) {
            "Aurora-Launcher-0.7.4.4-standard-portable.exe"
        } else {
            "Aurora-Launcher-0.7.4.4-standard-linux-x64.AppImage"
        }
    }

    /// 模拟 download_update 校验通过后的落盘状态：包体旁边必须有已登记的摘要记录。
    #[cfg(any(windows, target_os = "linux"))]
    fn seal_verified(target: &std::path::Path) {
        let digest = hash_file(target).expect("hash sidecar source");
        record_verified_digest(target, &digest).expect("record digest");
    }

    #[cfg(any(windows, target_os = "linux"))]
    fn temp_updates_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "aurora-update-{}-{}-{}",
            tag,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        dir
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn validate_update_installer_enforces_dir_and_setup_name() {
        let dir = temp_updates_dir("validate");
        let setup = dir.join(host_installer_file_name());
        std::fs::write(&setup, b"x").expect("write setup");
        seal_verified(&setup);
        assert!(validate_update_installer(&dir, setup.to_str().unwrap()).is_ok());
        // 便携版与目录外的文件都不能交给安装器。
        let portable = dir.join(host_portable_file_name());
        std::fs::write(&portable, b"x").expect("write portable");
        seal_verified(&portable);
        assert!(validate_update_installer(&dir, portable.to_str().unwrap()).is_err());
        let outside = std::env::temp_dir().join(format!(
            "aurora-outside-setup-{}-{}",
            std::process::id(),
            host_installer_file_name()
        ));
        std::fs::write(&outside, b"x").expect("write outside");
        assert!(validate_update_installer(&dir, outside.to_str().unwrap()).is_err());
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_file(&outside);
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn validate_update_portable_enforces_dir_and_name() {
        let dir = temp_updates_dir("portable-validate");
        let portable = dir.join(host_portable_file_name());
        std::fs::write(&portable, b"x").expect("write portable");
        seal_verified(&portable);
        assert!(validate_update_portable(&dir, portable.to_str().unwrap()).is_ok());
        // 安装包与目录外的文件都不能交给便携版替换流程。
        let setup = dir.join(host_installer_file_name());
        std::fs::write(&setup, b"x").expect("write setup");
        seal_verified(&setup);
        assert!(validate_update_portable(&dir, setup.to_str().unwrap()).is_err());
        let outside = std::env::temp_dir().join(format!(
            "aurora-outside-portable-{}-{}",
            std::process::id(),
            host_portable_file_name()
        ));
        std::fs::write(&outside, b"x").expect("write outside");
        assert!(validate_update_portable(&dir, outside.to_str().unwrap()).is_err());
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_file(&outside);
    }

    /// A08：下载后落盘的包被改动（或从未校验）时，执行入口必须拒绝。
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn validate_update_package_requires_and_checks_digest_sidecar() {
        for (installer, validate, name) in [
            (true, validate_update_installer as fn(&Path, &str) -> Result<PathBuf, String>, host_installer_file_name()),
            (false, validate_update_portable as fn(&Path, &str) -> Result<PathBuf, String>, host_portable_file_name()),
        ] {
            let tag = if installer { "sidecar-installer" } else { "sidecar-portable" };
            let dir = temp_updates_dir(tag);
            let target = dir.join(name);
            std::fs::write(&target, b"pristine").expect("write target");

            // 无校验记录 → 拒绝。
            let missing = validate(&dir, target.to_str().unwrap()).unwrap_err();
            assert!(missing.contains("校验记录"), "{missing}");

            // 有记录但内容被替换 → 拒绝，且报出记录值与实际值。
            seal_verified(&target);
            assert!(validate(&dir, target.to_str().unwrap()).is_ok());
            std::fs::write(&target, b"trojan-payload").expect("tamper");
            let mismatch = validate(&dir, target.to_str().unwrap()).unwrap_err();
            assert!(mismatch.contains("不一致"), "{mismatch}");

            // 记录本身被篡改成非法内容 → 同样拒绝。
            std::fs::write(&target, b"pristine").expect("restore");
            std::fs::write(digest_sidecar_path(&target), "not-a-digest\n").expect("write sidecar");
            let malformed = validate(&dir, target.to_str().unwrap()).unwrap_err();
            assert!(malformed.contains("不合法"), "{malformed}");

            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// A08：期望摘要只认官方 SHA256SUMS.txt；前端回传的哈希不能放宽判定。
    #[test]
    fn expected_update_sha256_trusts_only_the_official_manifest() {
        let real = "a".repeat(64);
        let other = "b".repeat(64);
        let sums = format!("{real}  Aurora-Launcher-0.7.4.4-standard-portable.exe\n");
        let asset = "Aurora-Launcher-0.7.4.4-standard-portable.exe";

        // 无回传哈希时以清单为准。
        assert_eq!(expected_update_sha256(&sums, asset, None).unwrap(), real);
        // 回传与清单一致才通过（大小写不敏感，允许首尾空白）。
        assert_eq!(
            expected_update_sha256(&sums, asset, Some(&format!("  {}  ", real.to_uppercase())))
                .unwrap(),
            real
        );
        // 回传一个"看起来合法"但不同的哈希：拒绝，不能拿攻击者指定的值当期望值。
        let conflict = expected_update_sha256(&sums, asset, Some(&other)).unwrap_err();
        assert!(conflict.contains("SHA256SUMS.txt"), "{conflict}");
        // 资产不在清单里 → 直接拒绝下载，而不是退化成"不校验"。
        let absent = expected_update_sha256(&sums, "evil.exe", None).unwrap_err();
        assert!(absent.contains("已拒绝下载"), "{absent}");
        // 清单里哈希格式不合法 → 等价于不在清单，仍然拒绝。
        let bad = expected_update_sha256("zz  x.exe\n", "x.exe", None).unwrap_err();
        assert!(bad.contains("已拒绝下载"), "{bad}");
        // 回传哈希格式不合法 → 拒绝（不能因为格式怪就忽略它）。
        let junk = expected_update_sha256(&sums, asset, Some("sha256:lorem")).unwrap_err();
        assert!(junk.contains("格式不合法"), "{junk}");
    }

    #[test]
    fn sums_asset_url_only_reads_the_checksum_manifest() {
        let release = serde_json::json!({
            "assets": [
                { "name": "Aurora-Launcher-0.7.4.4-standard-x64-setup.exe", "browser_download_url": "https://example.test/setup.exe" },
                { "name": "SHA256SUMS.txt", "browser_download_url": "https://example.test/SHA256SUMS.txt" }
            ]
        });
        assert_eq!(
            sums_asset_url(&release),
            Some("https://example.test/SHA256SUMS.txt")
        );
        assert_eq!(sums_asset_url(&serde_json::json!({ "assets": [] })), None);
        assert_eq!(sums_asset_url(&serde_json::json!(null)), None);
    }

    /// 清单必须按资产所属的 tag 取，且 tag 不能带出 `/`（否则会被拼进 API 路径）。
    #[test]
    fn release_tag_is_taken_from_the_official_download_path_only() {
        assert_eq!(
            release_tag_from_url(
                "https://github.com/xcqm12/aurora-launcher/releases/download/v0.7.5/Aurora-Launcher-0.7.5-standard-portable.exe"
            ),
            Some("v0.7.5")
        );
        // CDN 直链没有 tag，回退到最新 Release。
        assert_eq!(release_tag_from_url("https://objects.githubusercontent.com/x/y"), None);
        assert_eq!(
            release_tag_from_url("https://github.com/xcqm12/aurora-launcher/releases/download/"),
            None
        );
        // 空段与只有目录分隔符的畸形 URL 都不能拼出 `/releases/tags//`。
        assert_eq!(
            release_tag_from_url("https://evil.test/a/releases/download//evil.exe"),
            None
        );
        // 需要转义的字符不当作 tag，避免被拼进 API 路径后改变请求含义。
        assert_eq!(
            release_tag_from_url("https://github.com/x/y/releases/download/v1?repo=z/a.exe"),
            None
        );
        assert_eq!(
            release_tag_from_url("https://github.com/x/y/releases/download/v1%202/a.exe"),
            None
        );
    }

    #[test]
    fn install_staged_program_swaps_and_backs_up() {
        let dir = std::env::temp_dir().join(format!(
            "aurora-update-swap-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let dest = dir.join("Aurora Launcher.exe");
        let staged = with_suffix(&dest, ".new");
        std::fs::write(&dest, b"old-version").expect("write dest");
        std::fs::write(&staged, b"new-version").expect("write staged");
        install_staged_program(&dest, &staged).expect("swap");
        assert_eq!(std::fs::read(&dest).unwrap(), b"new-version");
        assert_eq!(
            std::fs::read(with_suffix(&dest, ".old")).unwrap(),
            b"old-version"
        );
        assert!(!staged.exists());
        // 再次更新：旧备份被替换，不累积多个 .old。
        std::fs::write(&staged, b"newer-version").expect("write staged again");
        install_staged_program(&dest, &staged).expect("second swap");
        assert_eq!(std::fs::read(&dest).unwrap(), b"newer-version");
        assert_eq!(
            std::fs::read(with_suffix(&dest, ".old")).unwrap(),
            b"new-version"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn classify_assets_by_platform_arch_kind() {
        let win_setup = classify_asset("Aurora-Launcher-0.7.4.4-standard-x64-setup.exe");
        assert_eq!(win_setup.platform, "windows");
        assert_eq!(win_setup.arch, "x64");
        assert_eq!(win_setup.kind, KIND_SETUP);

        let win_portable = classify_asset("Aurora-Launcher-0.7.4.3-standard-portable.exe");
        assert_eq!(win_portable.platform, "windows");
        assert_eq!(win_portable.arch, "x64");
        assert_eq!(win_portable.kind, KIND_PORTABLE);

        let cn_portable = classify_asset("Aurora-Launcher-0.7.4.4-cn-restricted-portable.exe");
        assert_eq!(cn_portable.kind, KIND_PORTABLE);

        let arm_portable = classify_asset("Aurora-Launcher-0.7.4.4-standard-windows-arm64-portable.exe");
        assert_eq!(arm_portable.platform, "windows");
        assert_eq!(arm_portable.arch, "arm64");

        let appimage = classify_asset("Aurora-Launcher-0.7.4.4-standard-linux-x64.AppImage");
        assert_eq!(appimage.platform, "linux");
        assert_eq!(appimage.arch, "x64");
        assert_eq!(appimage.kind, KIND_APPIMAGE);

        let deb = classify_asset("Aurora-Launcher-0.7.4.4-cn-restricted-linux-x64.deb");
        assert_eq!(deb.platform, "linux");
        assert_eq!(deb.arch, "x64");
        assert_eq!(deb.kind, KIND_DEB);

        let rpm = classify_asset("Aurora-Launcher-0.7.4.4-standard-linux-aarch64.rpm");
        assert_eq!(rpm.platform, "linux");
        assert_eq!(rpm.arch, "arm64");
        assert_eq!(rpm.kind, KIND_RPM);

        let dmg = classify_asset("Aurora-Launcher-0.7.4.4-standard-macos-arm64.dmg");
        assert_eq!(dmg.platform, "macos");
        assert_eq!(dmg.arch, "arm64");
        assert_eq!(dmg.kind, KIND_DMG);

        let archive = classify_asset("Aurora-Launcher-0.7.4.4-standard-linux-x64.tar.gz");
        assert_eq!(archive.platform, "linux");
        assert_eq!(archive.kind, KIND_ARCHIVE);

        let unknown = classify_asset("SHA256SUMS.txt");
        assert_eq!(unknown.kind, KIND_UNKNOWN);
        assert!(unknown.platform.is_empty());
    }

    #[test]
    fn installer_and_portable_kinds_are_platform_specific() {
        assert!(installer_kind_supported(KIND_SETUP, "windows"));
        assert!(!installer_kind_supported(KIND_PORTABLE, "windows"));
        assert!(installer_kind_supported(KIND_DEB, "linux"));
        assert!(installer_kind_supported(KIND_RPM, "linux"));
        assert!(!installer_kind_supported(KIND_APPIMAGE, "linux"));
        assert!(!installer_kind_supported(KIND_SETUP, "linux"));
        assert!(!installer_kind_supported(KIND_DEB, "windows"));
        assert!(!installer_kind_supported(KIND_DMG, "macos"));

        assert!(portable_kind_supported(KIND_PORTABLE, "windows"));
        assert!(portable_kind_supported(KIND_APPIMAGE, "linux"));
        assert!(!portable_kind_supported(KIND_DEB, "linux"));
        assert!(!portable_kind_supported(KIND_APPIMAGE, "windows"));
        assert!(!portable_kind_supported(KIND_SETUP, "windows"));
    }

    #[test]
    fn host_identifiers_are_canonical() {
        assert!(matches!(host_platform(), "windows" | "linux" | "macos"));
        assert!(matches!(host_arch(), "x64" | "arm64" | "x86" | "arm"));
    }

    #[test]
    fn build_version_falls_back_to_cargo_version() {
        // 测试环境没有注入 AURORA_BUILD_VERSION；至少应与包版本同前三段。
        let version = build_version();
        let cargo = env!("CARGO_PKG_VERSION");
        assert!(version == cargo || version.starts_with(&format!("{cargo}.")));
    }
}
