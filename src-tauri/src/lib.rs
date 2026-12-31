mod ai;
mod android_boot;
#[cfg(target_os = "android")]
mod android_crash_witness;
mod android_gl;
/// 触屏 → SDL 鼠标/键盘事件的注入层。事件结构与映射在桌面上也编（`cargo test` 能钉住
/// 字段偏移和摇杆算式），只有真正 dlopen SDL3 的那一段是 `#[cfg(target_os = "android")]`。
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod android_input;
mod android_renderer;
mod android_runtime;
mod android_sdl;
mod auth;
mod cache;
mod changelog;
mod compat;
mod content;
mod device;
mod handoff;
mod launch;
mod loaders;
mod lyrics;
mod moddb;
mod music;
mod multiplayer;
mod packs;
mod picker;
mod playlists;
mod runtime;
mod update;
mod yggdrasil;
mod worlds;

use base64::Engine;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{Emitter, Manager};

#[derive(Debug, Serialize)]
struct AppInfo {
    name: String,
    version: String,
    data_dir: String,
    curseforge_configured: bool,
    curseforge_mode: String,
    region_locked: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub(crate) struct Instance {
    id: String,
    name: String,
    minecraft_version: String,
    loader: String,
    loader_version: Option<String>,
    directory: String,
    state: String,
    #[serde(default)]
    java_path: Option<String>,
    #[serde(default = "default_memory")]
    memory_mb: u32,
    #[serde(default)]
    created_at: u64,
    #[serde(default)]
    launch_version_id: Option<String>,
}

fn default_memory() -> u32 {
    4096
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub(crate) struct AppSettings {
    #[serde(default)]
    pub(crate) proxy: String,
    #[serde(default)]
    pub(crate) sakura_enabled: bool,
    #[serde(default)]
    pub(crate) shared_game_dir: String,
    #[serde(default)]
    pub(crate) download_source: String,
    #[serde(default)]
    pub(crate) ms_client_id: String,
    #[serde(default)]
    pub(crate) active_account: String,
    #[serde(default)]
    pub(crate) mp_peers: String,
    #[serde(default)]
    pub(crate) instances_dir: String,
    #[serde(default)]
    pub(crate) data_dir: String,
    #[serde(default)]
    pub(crate) sakura_source: String,
    #[serde(default = "default_true")]
    pub(crate) ai_enabled: bool,
    #[serde(default)]
    pub(crate) ai_base_url: String,
    #[serde(default)]
    pub(crate) ai_model: String,
    #[serde(default)]
    pub(crate) ai_key: String,
    #[serde(default)]
    pub(crate) ai_name: String,
    /// 启动管线：native（Rust 原生快速管线，默认）| compat（兼容模式，沿用旧逻辑）。
    #[serde(default = "default_pipeline")]
    pub(crate) launch_pipeline: String,
    /// JVM 优化预设开关（仅 native 管线生效）。
    #[serde(default = "default_true")]
    pub(crate) jvm_optimize: bool,
    /// GC 预设：g1（默认）| zgc | off。
    #[serde(default = "default_jvm_gc")]
    pub(crate) jvm_gc: String,
    /// 追加的 JVM 参数（空白分隔）与游戏参数。
    #[serde(default)]
    pub(crate) extra_jvm_args: String,
    #[serde(default)]
    pub(crate) extra_game_args: String,
    /// 默认游戏窗口尺寸与全屏（替换旧硬编码 854×480）。
    #[serde(default = "default_window_width")]
    pub(crate) window_width: u32,
    #[serde(default = "default_window_height")]
    pub(crate) window_height: u32,
    #[serde(default)]
    pub(crate) window_fullscreen: bool,
    /// 界面主题：dark（默认）| light | system（跟随系统深浅色）。
    #[serde(default)]
    pub(crate) ui_theme: String,
    /// 每次启动前给 saves/ 下的世界自动留快照。
    #[serde(default = "default_true")]
    pub(crate) world_backup_enabled: bool,
    /// 每个世界保留的快照份数。
    #[serde(default = "default_world_keep")]
    pub(crate) world_backup_keep: u32,
    /// 超过该体积的世界跳过自动快照（仍可手动备份）。
    #[serde(default = "default_world_max_mb")]
    pub(crate) world_backup_max_mb: u32,
    /// 检测到崩档时自动回退到最近快照。
    #[serde(default = "default_true")]
    pub(crate) world_rollback_auto: bool,
    /// 内置 Java 运行时策略：auto（缺 Java 时自动下载，默认）| managed（始终优先内置）| off（只用系统 Java）。
    #[serde(default = "default_runtime_mode")]
    pub(crate) runtime_mode: String,
}

fn default_runtime_mode() -> String {
    "auto".into()
}

fn default_world_keep() -> u32 {
    8
}

fn default_world_max_mb() -> u32 {
    1024
}

fn default_true() -> bool {
    true
}

fn default_pipeline() -> String {
    "native".into()
}

fn default_jvm_gc() -> String {
    "g1".into()
}

fn default_window_width() -> u32 {
    854
}

fn default_window_height() -> u32 {
    480
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            proxy: String::new(),
            sakura_enabled: false,
            shared_game_dir: String::new(),
            download_source: "official".into(),
            ms_client_id: String::new(),
            mp_peers: String::new(),
            instances_dir: String::new(),
            data_dir: String::new(),
            sakura_source: String::new(),
            ai_enabled: true,
            ai_base_url: String::new(),
            ai_model: String::new(),
            ai_key: String::new(),
            ai_name: String::new(),
            active_account: String::new(),
            launch_pipeline: "native".into(),
            jvm_optimize: true,
            jvm_gc: "g1".into(),
            extra_jvm_args: String::new(),
            extra_game_args: String::new(),
            window_width: 854,
            window_height: 480,
            window_fullscreen: false,
            ui_theme: String::new(),
            world_backup_enabled: true,
            world_backup_keep: 8,
            world_backup_max_mb: 1024,
            world_rollback_auto: true,
            runtime_mode: "auto".into(),
        }
    }
}

#[derive(Debug, Serialize)]
struct JavaRuntime {
    path: String,
    version: String,
    vendor: String,
}

#[derive(Debug, Serialize)]
struct SearchResult {
    source: String,
    #[serde(default)]
    precise: bool,
    id: String,
    name: String,
    description: String,
    icon_url: Option<String>,
    downloads: u64,
    url: String,
}

#[derive(Debug, Serialize)]
struct LoaderInfo {
    id: String,
    name: String,
    kind: String,
    support: String,
}

#[derive(Debug, Serialize)]
struct VersionEntry {
    id: String,
    kind: String,
    url: String,
    release_time: String,
}

#[derive(Debug, Serialize)]
struct VersionManifest {
    latest_release: String,
    latest_snapshot: String,
    versions: Vec<VersionEntry>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
struct ResourceFile {
    filename: String,
    url: String,
    primary: bool,
    size: u64,
    hashes: serde_json::Value,
}

/// 版本对象里的依赖声明（只保留前端需要的两个字段）。
#[derive(Debug, Serialize, Deserialize, Clone)]
struct VersionDependency {
    #[serde(default)]
    project_id: String,
    #[serde(default)]
    dependency_type: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct ResourceVersion {
    id: String,
    name: String,
    version_number: String,
    game_versions: Vec<String>,
    loaders: Vec<String>,
    files: Vec<ResourceFile>,
    #[serde(default)]
    dependencies: Vec<VersionDependency>,
    #[serde(default)]
    version_type: Option<String>,
    #[serde(default)]
    date_published: Option<String>,
    #[serde(default)]
    project_id: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct CurseForgeFile {
    id: u64,
    mod_id: u64,
    display_name: String,
    file_name: String,
    file_length: u64,
    download_url: Option<String>,
    release_type: String,
    game_versions: Vec<String>,
    mod_loader: Option<String>,
    sha1: Option<String>,
    #[serde(default)]
    file_fingerprint: Option<u64>,
    #[serde(default)]
    file_date: Option<String>,
}

/// 引导目录固定在默认位置（AppData），其中的 settings.json 存放
/// `data_dir` 指针；其余数据（账户、实例索引、缓存）都可以整体迁移。
pub(crate) fn bootstrap_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path().app_data_dir().map_err(|e| e.to_string())
}

/// Parse the `data_dir` pointer out of a raw settings.json body.
fn effective_data_dir(base: &Path, pointer_text: Option<&str>) -> PathBuf {
    let Some(text) = pointer_text else {
        return base.to_path_buf();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return base.to_path_buf();
    };
    let Some(dir) = value.get("data_dir").and_then(|item| item.as_str()) else {
        return base.to_path_buf();
    };
    let trimmed = dir.trim();
    if trimmed.is_empty() {
        return base.to_path_buf();
    }
    let custom = PathBuf::from(trimmed);
    let _ = fs::create_dir_all(&custom);
    custom
}

pub(crate) fn data_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let base = bootstrap_dir(app)?;
    let pointer = base.join("settings.json");
    let text = fs::read_to_string(&pointer).ok();
    Ok(effective_data_dir(&base, text.as_deref()))
}

fn instances_file(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    Ok(data_dir(app)?.join("instances.json"))
}

fn settings_file(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    Ok(data_dir(app)?.join("settings.json"))
}

pub(crate) fn read_settings(app: &tauri::AppHandle) -> AppSettings {
    let Ok(path) = settings_file(app) else {
        return AppSettings::default();
    };
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub(crate) fn write_settings(app: &tauri::AppHandle, settings: &AppSettings) -> Result<(), String> {
    let dir = data_dir(app)?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = settings_file(app)?;
    let tmp = path.with_extension("json.tmp");
    fs::write(
        &tmp,
        serde_json::to_vec_pretty(settings).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    fs::rename(tmp, path).map_err(|e| e.to_string())
}

pub(crate) fn normalized_proxy(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let parsed = reqwest::Url::parse(trimmed).map_err(|_| "代理地址必须是完整 URL".to_string())?;
    match parsed.scheme() {
        "http" | "https" => Ok(trimmed.to_string()),
        _ => Err("代理目前支持 http:// 或 https://".into()),
    }
}

fn build_client(proxy: &str) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .user_agent(&launcher_user_agent())
        .timeout(Duration::from_secs(45))
        .connect_timeout(Duration::from_secs(15));
    let proxy = normalized_proxy(proxy)?;
    if !proxy.is_empty() {
        builder =
            builder.proxy(reqwest::Proxy::all(&proxy).map_err(|e| format!("代理配置失败：{e}"))?);
    }
    builder.build().map_err(|e| e.to_string())
}

pub(crate) fn http_client(app: &tauri::AppHandle) -> Result<reqwest::Client, String> {
    build_client(&read_settings(app).proxy)
}

/// 更新下载等大文件专用客户端：共用客户端 45s 整体超时会卡死慢速
/// 国际链路（本机实测 GitHub 资产 ~50-90KB/s，7.2MiB 需要 90-150s），
/// 这里放宽整体超时、保留连接超时，代理设置照常生效。
pub(crate) fn http_client_long(
    app: &tauri::AppHandle,
    total_secs: u64,
) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .user_agent(&launcher_user_agent())
        .timeout(Duration::from_secs(total_secs))
        .connect_timeout(Duration::from_secs(15));
    let proxy = normalized_proxy(&read_settings(app).proxy)?;
    if !proxy.is_empty() {
        builder =
            builder.proxy(reqwest::Proxy::all(&proxy).map_err(|e| format!("代理配置失败：{e}"))?);
    }
    builder.build().map_err(|e| e.to_string())
}

/// 可选的 GitHub API 令牌：绕开匿名 60 次/小时的限流（认证后 5000/h）。
/// 优先运行时环境变量 `AURORA_GITHUB_TOKEN`，其次编译期注入（option_env!，
/// 与 AURORA_REGION_LOCK 同一模式）；都没有返回 None，请求保持匿名。
/// 令牌只用于 `Authorization` 头，不落盘、不进日志。
pub(crate) fn github_api_token() -> Option<String> {
    let from_env = std::env::var("AURORA_GITHUB_TOKEN").ok().map(|v| v.trim().to_string());
    (from_env.filter(|v| !v.is_empty()))
        .or_else(|| option_env!("AURORA_GITHUB_TOKEN").map(|v| v.trim().to_string()).filter(|v| !v.is_empty()))
}

/// 启动器 User-Agent（MCIM 镜像登记格式「名称/版本号」，名称固定、版本随
/// 发布更新；2026-11-29 已在 mcim-rust-api issue #12 登记）。
pub(crate) fn launcher_user_agent() -> String {
    format!("AuroraLauncher/{}", env!("CARGO_PKG_VERSION"))
}

/// 给 GitHub API 请求挂认证头（有 token 才挂）。
pub(crate) fn github_api_request(client: &reqwest::Client, url: &str) -> reqwest::RequestBuilder {
    let builder = github_public_request(client, url);
    match github_api_token() {
        Some(token) => builder.header("Authorization", format!("Bearer {token}")),
        None => builder,
    }
}

/// 匿名 GitHub 请求（不带 Authorization），供 token 失效时兜底。
pub(crate) fn github_public_request(client: &reqwest::Client, url: &str) -> reqwest::RequestBuilder {
    client
        .get(url)
        .header("User-Agent", launcher_user_agent())
        .header("Accept", "application/vnd.github+json")
}

/// 带 token 请求 GitHub；token 过期/被吊销返回 401 时自动改用匿名重试，
/// 避免「检查更新」因本地配置了失效令牌而整体失败。
pub(crate) async fn send_github_request(
    client: &reqwest::Client,
    url: &str,
) -> Result<reqwest::Response, String> {
    let token = github_api_token();
    let Some(token) = token else {
        return github_public_request(client, url)
            .send()
            .await
            .map_err(|e| format!("无法访问 GitHub：{e}"));
    };
    let response = github_public_request(client, url)
        .header("Authorization", format!("Bearer {token}"))
        .send()
        .await
        .map_err(|e| format!("无法访问 GitHub：{e}"))?;
    if response.status().as_u16() == 401 {
        return github_public_request(client, url)
            .send()
            .await
            .map_err(|e| format!("无法访问 GitHub：{e}"));
    }
    Ok(response)
}

pub(crate) fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

pub(crate) fn region_lock_enabled() -> bool {
    option_env!("AURORA_REGION_LOCK") == Some("CN")
}

#[cfg(windows)]
fn current_region() -> Option<String> {
    #[link(name = "Kernel32")]
    extern "system" {
        fn GetUserDefaultGeoName(geonames: *mut u16, count: i32) -> i32;
    }
    let mut buffer = [0u16; 32];
    let length = unsafe { GetUserDefaultGeoName(buffer.as_mut_ptr(), buffer.len() as i32) };
    if length <= 1 {
        return None;
    }
    Some(String::from_utf16_lossy(&buffer[..(length as usize - 1)]))
}

#[cfg(not(windows))]
fn current_region() -> Option<String> {
    None
}

fn region_blocked() -> bool {
    region_lock_enabled() && current_region().as_deref() == Some("CN")
}

pub(crate) fn ensure_download_allowed() -> Result<(), String> {
    if region_blocked() {
        return Err("此发行版在你所在地区不提供资源下载".into());
    }
    Ok(())
}

pub(crate) fn write_instance_meta(instance: &Instance) -> Result<(), String> {
    let root = PathBuf::from(&instance.directory);
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let path = root.join("instance.json");
    let tmp = path.with_extension("json.tmp");
    fs::write(
        &tmp,
        serde_json::to_vec_pretty(instance).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    fs::rename(tmp, path).map_err(|e| e.to_string())
}

pub(crate) fn read_instances(app: &tauri::AppHandle) -> Result<Vec<Instance>, String> {
    let path = instances_file(app)?;
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

pub(crate) fn write_instances(
    app: &tauri::AppHandle,
    instances: &[Instance],
) -> Result<(), String> {
    let dir = data_dir(app)?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = instances_file(app)?;
    let tmp = path.with_extension("json.tmp");
    fs::write(
        &tmp,
        serde_json::to_vec_pretty(instances).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    fs::rename(tmp, path).map_err(|e| e.to_string())
}

fn safe_id(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect()
}

fn secret_file(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    Ok(data_dir(app)?.join("curseforge.key"))
}

pub(crate) fn curseforge_key(app: &tauri::AppHandle) -> Result<String, String> {
    if let Ok(key) = std::env::var("CURSEFORGE_API_KEY") {
        if !key.trim().is_empty() {
            return Ok(key);
        }
    }
    let path = secret_file(app)?;
    if !path.exists() {
        return Err("未配置 CurseForge API Key。请在设置中添加你有权使用的 Key。".into());
    }
    let encrypted = fs::read(path).map_err(|e| format!("无法读取 CurseForge 配置：{e}"))?;
    #[cfg(windows)]
    {
        dpapi_decrypt(&encrypted).map_err(|e| format!("无法解密 CurseForge 配置：{e}"))
    }
    #[cfg(not(windows))]
    {
        String::from_utf8(encrypted).map_err(|e| e.to_string())
    }
}

#[cfg(windows)]
pub(crate) fn dpapi_encrypt(value: &str) -> Result<Vec<u8>, String> {
    use std::{ffi::c_void, ptr};
    #[repr(C)]
    struct Blob {
        size: u32,
        data: *mut u8,
    }
    #[link(name = "Crypt32")]
    extern "system" {
        fn CryptProtectData(
            input: *const Blob,
            description: *const u16,
            entropy: *const Blob,
            reserved: *mut c_void,
            prompt: *mut c_void,
            flags: u32,
            output: *mut Blob,
        ) -> i32;
    }
    #[link(name = "Kernel32")]
    extern "system" {
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
    }
    let mut output = Blob {
        size: 0,
        data: ptr::null_mut(),
    };
    let input = Blob {
        size: value.len() as u32,
        data: value.as_ptr() as *mut u8,
    };
    let ok = unsafe {
        CryptProtectData(
            &input,
            ptr::null(),
            ptr::null(),
            ptr::null_mut(),
            ptr::null_mut(),
            0x1,
            &mut output,
        )
    };
    if ok == 0 {
        return Err("Windows 凭据加密调用失败".into());
    }
    let bytes = unsafe { std::slice::from_raw_parts(output.data, output.size as usize).to_vec() };
    unsafe {
        LocalFree(output.data as *mut c_void);
    }
    Ok(bytes)
}

#[cfg(windows)]
pub(crate) fn dpapi_decrypt(value: &[u8]) -> Result<String, String> {
    use std::{ffi::c_void, ptr};
    #[repr(C)]
    struct Blob {
        size: u32,
        data: *mut u8,
    }
    #[link(name = "Crypt32")]
    extern "system" {
        fn CryptUnprotectData(
            input: *const Blob,
            description: *mut *mut u16,
            entropy: *const Blob,
            reserved: *mut c_void,
            prompt: *mut c_void,
            flags: u32,
            output: *mut Blob,
        ) -> i32;
    }
    #[link(name = "Kernel32")]
    extern "system" {
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
    }
    let mut output = Blob {
        size: 0,
        data: ptr::null_mut(),
    };
    let input = Blob {
        size: value.len() as u32,
        data: value.as_ptr() as *mut u8,
    };
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            ptr::null_mut(),
            ptr::null(),
            ptr::null_mut(),
            ptr::null_mut(),
            0x1,
            &mut output,
        )
    };
    if ok == 0 {
        return Err("Windows 凭据解密调用失败".into());
    }
    let bytes = unsafe { std::slice::from_raw_parts(output.data, output.size as usize).to_vec() };
    unsafe {
        LocalFree(output.data as *mut c_void);
    }
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

fn curseforge_proxy() -> Option<String> {
    std::env::var("AURORA_CURSEFORGE_PROXY")
        .ok()
        .map(|value| value.trim().trim_end_matches('/').to_string())
        .filter(|value| value.starts_with("https://"))
}

#[tauri::command]
fn app_info(app: tauri::AppHandle) -> Result<AppInfo, String> {
    let dir = data_dir(&app)?;
    let env_key = std::env::var("CURSEFORGE_API_KEY")
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false);
    let local_key = secret_file(&app)?.exists();
    let mode = if curseforge_proxy().is_some() {
        "proxy"
    } else if env_key {
        "environment"
    } else if local_key {
        "local"
    } else {
        "disabled"
    };
    Ok(AppInfo {
        name: "Aurora Launcher".into(),
        version: update::build_version(),
        data_dir: dir.display().to_string(),
        curseforge_configured: mode != "disabled",
        curseforge_mode: mode.into(),
        region_locked: region_blocked(),
    })
}

#[tauri::command]
fn set_curseforge_key(app: tauri::AppHandle, key: String) -> Result<(), String> {
    let trimmed = key.trim();
    if trimmed.len() < 20 || trimmed.len() > 512 {
        return Err("API Key 格式无效".into());
    }
    let dir = data_dir(&app)?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = secret_file(&app)?;
    #[cfg(windows)]
    let bytes = dpapi_encrypt(trimmed)?;
    #[cfg(not(windows))]
    let bytes = trimmed.as_bytes().to_vec();
    fs::write(path, bytes).map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn clear_curseforge_key(app: tauri::AppHandle) -> Result<(), String> {
    let path = secret_file(&app)?;
    if path.exists() {
        fs::remove_file(path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn list_instances(app: tauri::AppHandle) -> Result<Vec<Instance>, String> {
    read_instances(&app)
}

#[tauri::command]
fn create_instance(
    app: tauri::AppHandle,
    name: String,
    minecraft_version: String,
    loader: String,
    loader_version: Option<String>,
) -> Result<Instance, String> {
    if name.trim().is_empty() || minecraft_version.trim().is_empty() {
        return Err("名称和 Minecraft 版本不能为空".into());
    }
    let allowed = [
        "vanilla",
        "fabric",
        "legacyfabric",
        "forge",
        "neoforge",
        "optifine",
        "cleanroom",
        "labymod",
        "liteloader",
    ];
    if !allowed.contains(&loader.as_str()) {
        return Err("不支持的加载器类型".into());
    }
    let id = format!("{}-{}", safe_id(&name.to_lowercase()), chrono_like_stamp());
    let configured = read_settings(&app).instances_dir;
    let base = if configured.trim().is_empty() {
        data_dir(&app)?.join("instances")
    } else {
        PathBuf::from(configured.trim())
    };
    fs::create_dir_all(&base).map_err(|e| format!("实例存储目录不可用（{}）：{e}", base.display()))?;
    let root = base.join(&id);
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    for dir in [
        "mods",
        "resourcepacks",
        "shaderpacks",
        "saves",
        "datapacks",
        "game/versions",
        "game/libraries",
        "game/assets",
        "logs",
        "config",
        "downloads",
    ] {
        fs::create_dir_all(root.join(dir)).map_err(|e| e.to_string())?;
    }
    let instance = Instance {
        id,
        name,
        minecraft_version,
        loader,
        loader_version,
        directory: root.display().to_string(),
        state: "ready".into(),
        java_path: None,
        memory_mb: default_memory(),
        created_at: unix_now(),
        launch_version_id: None,
    };
    write_instance_meta(&instance)?;
    let mut all = read_instances(&app)?;
    all.push(instance.clone());
    write_instances(&app, &all)?;
    Ok(instance)
}

#[tauri::command]
fn update_instance(
    app: tauri::AppHandle,
    id: String,
    name: Option<String>,
    loader_version: Option<String>,
    java_path: Option<String>,
    memory_mb: Option<u32>,
) -> Result<Instance, String> {
    let mut all = read_instances(&app)?;
    let instance = all
        .iter_mut()
        .find(|item| item.id == id)
        .ok_or_else(|| "实例不存在".to_string())?;
    if let Some(name) = name {
        if name.trim().is_empty() {
            return Err("实例名称不能为空".into());
        }
        instance.name = name;
    }
    if let Some(version) = loader_version {
        instance.loader_version = Some(version);
    }
    if let Some(path) = java_path {
        instance.java_path = Some(path);
    }
    if let Some(memory) = memory_mb {
        instance.memory_mb = memory.clamp(512, 32768);
    }
    let updated = instance.clone();
    write_instances(&app, &all)?;
    write_instance_meta(&updated)?;
    Ok(updated)
}

#[tauri::command]
fn open_external(url: String) -> Result<(), String> {
    let parsed = reqwest::Url::parse(&url).map_err(|_| "链接无效".to_string())?;
    if parsed.scheme() != "https" {
        return Err("只允许打开 HTTPS 链接".into());
    }
    tauri_plugin_opener::open_url(&url, None::<&str>).map_err(|e| format!("无法打开链接：{e}"))
}

#[tauri::command]
fn open_instance_folder(app: tauri::AppHandle, id: String) -> Result<(), String> {
    let instance = read_instances(&app)?
        .into_iter()
        .find(|item| item.id == id)
        .ok_or_else(|| "实例不存在".to_string())?;
    tauri_plugin_opener::open_path(instance.directory, None::<&str>)
        .map_err(|e| format!("无法打开实例目录：{e}"))
}

fn chrono_like_stamp() -> String {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs().to_string())
        .unwrap_or_else(|_| "0".into())
}

#[tauri::command]
fn delete_instance(app: tauri::AppHandle, id: String) -> Result<(), String> {
    let mut all = read_instances(&app)?;
    let found = all
        .iter()
        .find(|x| x.id == id)
        .cloned()
        .ok_or_else(|| "实例不存在".to_string())?;
    all.retain(|x| x.id != id);
    write_instances(&app, &all)?;
    let dir = PathBuf::from(found.directory);
    if dir.exists() {
        fs::remove_dir_all(dir).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn list_loaders() -> Vec<LoaderInfo> {
    vec![
        LoaderInfo {
            id: "vanilla".into(),
            name: "原版 Minecraft".into(),
            kind: "official".into(),
            support: "official metadata".into(),
        },
        LoaderInfo {
            id: "fabric".into(),
            name: "Fabric".into(),
            kind: "loader".into(),
            support: "official Fabric meta API".into(),
        },
        LoaderInfo {
            id: "legacyfabric".into(),
            name: "Legacy Fabric".into(),
            kind: "loader".into(),
            support: "adapter / import".into(),
        },
        LoaderInfo {
            id: "forge".into(),
            name: "Forge".into(),
            kind: "loader".into(),
            support: "installer adapter".into(),
        },
        LoaderInfo {
            id: "neoforge".into(),
            name: "NeoForge".into(),
            kind: "loader".into(),
            support: "installer adapter".into(),
        },
        LoaderInfo {
            id: "optifine".into(),
            name: "OptiFine".into(),
            kind: "special".into(),
            support: "manual import / official installer".into(),
        },
        LoaderInfo {
            id: "cleanroom".into(),
            name: "Cleanroom".into(),
            kind: "special".into(),
            support: "manual import".into(),
        },
        LoaderInfo {
            id: "labymod".into(),
            name: "LabyMod".into(),
            kind: "client".into(),
            support: "official installer".into(),
        },
        LoaderInfo {
            id: "liteloader".into(),
            name: "LiteLoader".into(),
            kind: "legacy".into(),
            support: "manual import / legacy".into(),
        },
    ]
}

pub(crate) fn hide_console(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    {
        let _ = command;
    }
}

#[tauri::command]
fn detect_java() -> Vec<JavaRuntime> {
    let mut command = Command::new("java");
    command.arg("-version");
    hide_console(&mut command);
    let output = command.output();
    match output {
        Ok(out) => {
            let raw = String::from_utf8_lossy(&out.stderr).to_string();
            let version = raw
                .lines()
                .find(|l| l.contains("version"))
                .unwrap_or("unknown")
                .trim()
                .to_string();
            vec![JavaRuntime {
                path: "java".into(),
                version,
                vendor: "system".into(),
            }]
        }
        Err(_) => Vec::new(),
    }
}

#[tauri::command]
async fn minecraft_manifest(app: tauri::AppHandle) -> Result<VersionManifest, String> {
    // 旧实现直连官方且无重试，弱网下版本列表直接失败；现走镜像候选
    // （与启动管线同一套 candidates 规则）并带重试。
    let client = http_client(&app)?;
    let source = read_settings(&app).download_source;
    let manifest_url = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
    let mut last_error = String::new();
    let mut response: Option<serde_json::Value> = None;
    for candidate in launch::candidates(manifest_url, &source, "") {
        match crate::download_bytes_retry(
            || client.get(&candidate),
            "版本清单",
            DOWNLOAD_ATTEMPTS,
            |_, _| {},
        )
        .await
        {
            Ok(bytes) => match serde_json::from_slice::<serde_json::Value>(&bytes) {
                Ok(value) => {
                    response = Some(value);
                    break;
                }
                Err(error) => last_error = error.to_string(),
            },
            Err(error) => last_error = error,
        }
    }
    let response = response.ok_or_else(|| format!("获取版本清单失败：{last_error}"))?;
    let latest_release = response
        .pointer("/latest/release")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let latest_snapshot = response
        .pointer("/latest/snapshot")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let versions = response
        .get("versions")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .map(|v| VersionEntry {
            id: v
                .get("id")
                .and_then(|x| x.as_str())
                .unwrap_or_default()
                .into(),
            kind: v
                .get("type")
                .and_then(|x| x.as_str())
                .unwrap_or_default()
                .into(),
            url: v
                .get("url")
                .and_then(|x| x.as_str())
                .unwrap_or_default()
                .into(),
            release_time: v
                .get("releaseTime")
                .and_then(|x| x.as_str())
                .unwrap_or_default()
                .into(),
        })
        .collect();
    Ok(VersionManifest {
        latest_release,
        latest_snapshot,
        versions,
    })
}

/// 查询是否包含 CJK 表意文字（含扩展 A 与兼容表意区）：中文模组搜索
/// 走 MCIM（mcimirror.top，PCL2/HMCL 同款社区翻译索引），官方 API 对
/// 中文关键词基本无结果。
fn contains_cjk(query: &str) -> bool {
    query.chars().any(|c| {
        matches!(c as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0xF900..=0xFAFF)
    })
}

const MCIM_SEARCH_BASE: &str = "https://mod.mcimirror.top";
const MODRINTH_SEARCH_URL: &str = "https://api.modrinth.com/v2/search";
const CURSEFORGE_SEARCH_URL: &str = "https://api.curseforge.com/v1/mods/search";

/// Modrinth 搜索 URL 候选：中文查询优先 MCIM（简介按翻译文本索引，
/// 中文名命中最好），自建反代居中，官方兜底；英文查询自建反代优先
/// （国内直连稳定、带 10 分钟缓存），官方兜底。
fn modrinth_search_candidates(query: &str) -> Vec<String> {
    let self_hosted = format!("{MODRINTH_MIRROR_URL}/search");
    if contains_cjk(query) {
        vec![
            format!("{MCIM_SEARCH_BASE}/modrinth/v2/search"),
            self_hosted,
            MODRINTH_SEARCH_URL.to_string(),
        ]
    } else {
        vec![self_hosted, MODRINTH_SEARCH_URL.to_string()]
    }
}

/// CurseForge 搜索 URL 候选：用户自定义代理端点优先；否则中文查询走
/// MCIM（免 API Key），官方兜底。
/// 自建 CurseForge 代理（mcdles 海外机直连官方，服务端注入 key，免用户配置）
const CF_PROXY_BASE: &str = "https://mcdles.us.ci/curseforge";

fn curseforge_search_candidates(query: &str, proxy_base: Option<&str>) -> Vec<String> {
    if let Some(base) = proxy_base {
        return vec![format!("{base}/search")];
    }
    // 自建代理免 Key，官方兜底（需用户自配 Key）；中文查询仍优先 MCIM 翻译索引。
    if contains_cjk(query) {
        vec![
            format!("{MCIM_SEARCH_BASE}/curseforge/v1/mods/search"),
            format!("{CF_PROXY_BASE}/v1/mods/search"),
            CURSEFORGE_SEARCH_URL.to_string(),
        ]
    } else {
        vec![
            format!("{CF_PROXY_BASE}/v1/mods/search"),
            CURSEFORGE_SEARCH_URL.to_string(),
        ]
    }
}

/// CurseForge 搜索响应相关性校验（对所有候选生效：MCIM 镜像 / 官方 /
/// 自定义代理）。镜像对 `searchFilter` 不生效（服务端缓存缺陷，2026-11-29
/// 实测，已反馈 mcim-rust-api issue #12）；官方接口对中文关键词同样返回
/// 无关全量列表（2026-12-02 实测 total=10000+）。响应里若没有任何条目的
/// 名称/摘要包含查询词，判定为垃圾结果直接拒收——否则 JEI/GeckoLib 这类
/// 全站热门模组会淹没真实结果。空查询是浏览模式，不做校验。
fn cf_search_response_relevant(query: &str, value: &serde_json::Value) -> bool {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return true;
    }
    let Some(items) = value.get("data").and_then(|v| v.as_array()) else {
        return false;
    };
    items.iter().any(|item| {
        ["name", "summary"].iter().any(|field| {
            item.get(field)
                .and_then(|v| v.as_str())
                .is_some_and(|text| text.to_lowercase().contains(&needle))
        })
    })
}

/// 为中文查询的 CurseForge 结果叠加 MCIM 中文名（批量按 modId 翻译查询）。
/// 翻译是增强而非依赖：请求失败静默返回空表，不影响搜索本身。
async fn mcim_cf_translation_names(
    client: &reqwest::Client,
    mod_ids: &[u64],
) -> HashMap<u64, String> {
    if mod_ids.is_empty() {
        return HashMap::new();
    }
    let mut names = HashMap::new();
    let attempt = client
        .post(format!("{MCIM_SEARCH_BASE}/translate/curseforge"))
        .header("User-Agent", launcher_user_agent())
        .json(&serde_json::json!({ "modids": mod_ids }))
        .send()
        .await;
    if let Ok(response) = attempt {
        if response.status().is_success() {
            if let Ok(value) = response.json::<serde_json::Value>().await {
                if let Some(list) = value.as_array() {
                    for item in list {
                        if let (Some(id), Some(name)) = (
                            item.get("modId").and_then(|v| v.as_u64()),
                            item.get("name")
                                .and_then(|v| v.as_str())
                                .map(str::trim)
                                .filter(|v| !v.is_empty()),
                        ) {
                            names.insert(id, name.to_string());
                        }
                    }
                }
            }
        }
    }
    names
}

fn modrinth_hit_to_search_result(hit: &serde_json::Value, precise: bool) -> SearchResult {
    SearchResult {
        source: "Modrinth".into(),
        precise,
        id: hit
            .get("project_id")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .into(),
        name: hit
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .into(),
        description: hit
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .into(),
        icon_url: hit
            .get("icon_url")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        downloads: hit
            .get("downloads")
            .and_then(|v| v.as_u64())
            .unwrap_or_default(),
        url: format!(
            "https://modrinth.com/project/{}",
            hit.get("slug").and_then(|v| v.as_str()).unwrap_or_default()
        ),
    }
}

#[tauri::command]
async fn search_modrinth(
    app: tauri::AppHandle,
    query: String,
    project_type: Option<String>,
    game_version: Option<String>,
) -> Result<Vec<SearchResult>, String> {
    let client = http_client(&app)?;

    // 精准反查（moddb 库 + MC百科兜底 + Modrinth 并发反查）与主搜索
    // 并行执行，总耗时取两者较大值而非相加。
    let precise_fut = async {
        if !contains_cjk(&query) {
            return Vec::new();
        }
        precise_hits_cached(&app, &client, &query, project_type.as_deref()).await
    };
    let main_fut = async {
        let mut last_error = String::new();
        let mut response: Option<serde_json::Value> = None;
        for url in modrinth_search_candidates(&query) {
            let mut request = client
                .get(&url)
                .query(&[("query", query.as_str()), ("limit", "24")]);
            if let Some(kind) = project_type.as_deref() {
                request = request.query(&[("facets", format!("[[\"project_type:{}\"]]", kind))]);
            }
            if let Some(version) = game_version.as_deref() {
                request = request.query(&[("facets", format!("[[\"versions:{}\"]]", version))]);
            }
            match request
                .header("User-Agent", launcher_user_agent())
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => match resp.json::<serde_json::Value>().await {
                    Ok(value) => {
                        response = Some(value);
                        break;
                    }
                    Err(error) => last_error = error.to_string(),
                },
                Ok(resp) => last_error = format!("HTTP {}", resp.status().as_u16()),
                Err(error) => last_error = error.to_string(),
            }
        }
        (response, last_error)
    };
    let (precise_hits, (response, last_error)) = tokio::join!(precise_fut, main_fut);
    let response = match response {
        Some(value) => value,
        None => return Err(format!("Modrinth 搜索失败：{last_error}")),
    };
    let mut results: Vec<SearchResult> = Vec::new();
    // 中文精准命中置顶（自建中文名库反查，见 moddb.rs）；失败静默。
    for hit in precise_hits {
        let type_ok = project_type
            .as_deref()
            .map(|kind| modrinth_hit_matches_kind(&hit, kind))
            .unwrap_or(true);
        if type_ok {
            results.push(modrinth_hit_to_search_result(&hit, true));
        }
    }
    for x in response.get("hits").and_then(|v| v.as_array()).into_iter().flatten() {
        let result = modrinth_hit_to_search_result(x, false);
        if !results.iter().any(|r| r.id == result.id) {
            results.push(result);
        }
    }
    Ok(results)
}

#[tauri::command]
async fn search_curseforge(
    app: tauri::AppHandle,
    query: String,
    game_version: Option<String>,
    class_id: Option<u32>,
) -> Result<Vec<SearchResult>, String> {
    let client = http_client(&app)?;
    let mut last_error = String::new();
    let mut response: Option<serde_json::Value> = None;
    for url in curseforge_search_candidates(&query, curseforge_proxy().as_deref()) {
        let mut request = client.get(&url).query(&[
            ("gameId", "432"),
            ("searchFilter", query.as_str()),
            ("pageSize", "24"),
        ]);
        // 官方端点需要 API Key；MCIM 镜像与自建代理免 Key。无 Key 时跳过官方候选。
        if url == CURSEFORGE_SEARCH_URL {
            match curseforge_key(&app) {
                Ok(key) => {
                    request = request.header("x-api-key", key);
                }
                Err(error) => {
                    last_error = error;
                    continue;
                }
            }
        }
        if let Some(v) = game_version.as_deref() {
            request = request.query(&[("gameVersion", v)]);
        }
        if let Some(c) = class_id {
            request = request.query(&[("classId", c.to_string())]);
        }
        match request
            .header("User-Agent", launcher_user_agent())
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => match resp.json::<serde_json::Value>().await {
                Ok(value) => {
                    // 对所有 CurseForge 候选（MCIM 镜像、官方、自定义代理）
                    // 做相关性校验：中文关键词下镜像会忽略 searchFilter、官方
                    // 也返回无关全量列表（2026-12-02 实测 total=10000+），垃圾
                    // 结果一律拒收，视为失败继续下一候选（见
                    // cf_search_response_relevant）。
                    if !cf_search_response_relevant(&query, &value) {
                        last_error = "搜索结果与查询无关，已拒绝展示（CurseForge 对中文检索支持较差，建议改用 Modrinth 来源或英文关键词）".into();
                        continue;
                    }
                    response = Some(value);
                    break;
                }
                Err(error) => last_error = error.to_string(),
            },
            Ok(resp) => last_error = format!("HTTP {}", resp.status().as_u16()),
            Err(error) => last_error = error.to_string(),
        }
    }
    let response = response
        .ok_or_else(|| format!("CurseForge 搜索失败：{last_error}"))?;
    let mut results: Vec<SearchResult> = response
        .get("data")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .map(|x| SearchResult {
            source: "CurseForge".into(),
            precise: false,
            id: x
                .get("id")
                .and_then(|v| v.as_u64())
                .unwrap_or_default()
                .to_string(),
            name: x
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .into(),
            description: x
                .get("summary")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .into(),
            icon_url: x
                .get("logo")
                .and_then(|v| v.get("url"))
                .and_then(|v| v.as_str())
                .map(str::to_string),
            downloads: x
                .get("downloadCount")
                .and_then(|v| v.as_u64())
                .unwrap_or_default(),
            url: x
                .get("links")
                .and_then(|v| v.get("websiteUrl"))
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .into(),
        })
        .collect();
    // 中文查询补一层 MCIM 官方翻译名（英文名保留在括号里，便于对照）。
    if contains_cjk(&query) && !results.is_empty() {
        let client = http_client(&app)?;
        let ids: Vec<u64> = results.iter().filter_map(|x| x.id.parse().ok()).collect();
        let names = mcim_cf_translation_names(&client, &ids).await;
        for result in &mut results {
            if let Ok(id) = result.id.parse::<u64>() {
                if let Some(translated) = names.get(&id) {
                    result.name = format!("{translated}（{}）", result.name);
                }
            }
        }
    }
    Ok(results)
}

#[tauri::command]
async fn curseforge_files(
    app: tauri::AppHandle,
    mod_id: u64,
    game_version: Option<String>,
    mod_loader_type: Option<u32>,
) -> Result<Vec<CurseForgeFile>, String> {
    let client = http_client(&app)?;
    let cf_key = curseforge_key(&app).ok();
    fetch_curseforge_files(
        &client,
        cf_key.as_deref(),
        mod_id,
        game_version.as_deref(),
        mod_loader_type,
    )
    .await
}

/// CurseForge 文件列表：自定义代理 > 自建免 Key 代理（服务端注入 key）> 官方（需 Key）。
/// 自定义代理的契约是 `GET {proxy}/files/{modId}`；自建代理转发到官方
/// `/v1/mods/{modId}/files`（`{CF_PROXY_BASE}` 不带 `/v1`，需显式拼接）。
async fn fetch_curseforge_files(
    client: &reqwest::Client,
    cf_key: Option<&str>,
    mod_id: u64,
    game_version: Option<&str>,
    mod_loader_type: Option<u32>,
) -> Result<Vec<CurseForgeFile>, String> {
    let proxy = curseforge_proxy();
    let mut endpoints: Vec<(String, bool)> = Vec::new();
    if let Some(base) = proxy.as_ref() {
        endpoints.push((format!("{base}/files/{mod_id}"), false));
    }
    endpoints.push((format!("{CF_PROXY_BASE}/v1/mods/{mod_id}/files"), false));
    endpoints.push((
        format!("https://api.curseforge.com/v1/mods/{mod_id}/files"),
        true,
    ));
    let mut last_error = String::new();
    for (endpoint, needs_key) in &endpoints {
        let mut request = client.get(endpoint).query(&[
            ("gameId", "432"),
            ("pageSize", "50"),
            ("sortField", "3"),
            ("sortOrder", "desc"),
        ]);
        if *needs_key {
            match cf_key {
                Some(key) => request = request.header("x-api-key", key),
                None => {
                    if last_error.is_empty() {
                        last_error =
                            "未配置 CurseForge API Key。请在设置中添加你有权使用的 Key。".into();
                    }
                    continue;
                }
            }
        }
        if let Some(version) = game_version {
            request = request.query(&[("gameVersion", version)]);
        }
        if let Some(loader) = mod_loader_type {
            request = request.query(&[("modLoaderType", loader.to_string())]);
        }
        let resp = match request
            .header("User-Agent", launcher_user_agent())
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                last_error = format!(
                    "CurseForge 文件接口返回 HTTP {}。请检查 API Key 是否有效。",
                    r.status().as_u16()
                );
                continue;
            }
            Err(e) => {
                last_error = format!("CurseForge 文件请求失败：{e}");
                continue;
            }
        };
        let response: serde_json::Value = match resp.json().await {
            Ok(v) => v,
            Err(e) => {
                last_error = format!("无法解析 CurseForge 文件响应：{e}");
                continue;
            }
        };
        let files = parse_curseforge_files(&response, mod_id);
        if !files.is_empty() {
            return Ok(files);
        }
        last_error = "CurseForge 文件列表为空".into();
    }
    Err(last_error)
}

/// 取单个 CurseForge 文件（升级时在服务端重新获取，不信任前端传入的 URL）。
async fn fetch_curseforge_file(
    client: &reqwest::Client,
    cf_key: Option<&str>,
    mod_id: u64,
    file_id: u64,
) -> Result<CurseForgeFile, String> {
    // 自定义代理契约只覆盖文件列表：先取列表再按 id 查找。
    if curseforge_proxy().is_some() {
        if let Ok(files) = fetch_curseforge_files(client, cf_key, mod_id, None, None).await {
            if let Some(file) = files.into_iter().find(|f| f.id == file_id) {
                return Ok(file);
            }
        }
    }
    let endpoints: Vec<(String, bool)> = vec![
        (
            format!("{CF_PROXY_BASE}/v1/mods/{mod_id}/files/{file_id}"),
            false,
        ),
        (
            format!("https://api.curseforge.com/v1/mods/{mod_id}/files/{file_id}"),
            true,
        ),
    ];
    let mut last_error = String::new();
    for (endpoint, needs_key) in &endpoints {
        let mut request = client.get(endpoint);
        if *needs_key {
            match cf_key {
                Some(key) => request = request.header("x-api-key", key),
                None => {
                    if last_error.is_empty() {
                        last_error =
                            "未配置 CurseForge API Key。请在设置中添加你有权使用的 Key。".into();
                    }
                    continue;
                }
            }
        }
        let resp = match request
            .header("User-Agent", launcher_user_agent())
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                last_error = format!("CurseForge 文件接口返回 HTTP {}", r.status().as_u16());
                continue;
            }
            Err(e) => {
                last_error = format!("CurseForge 文件请求失败：{e}");
                continue;
            }
        };
        let value: serde_json::Value = match resp.json().await {
            Ok(v) => v,
            Err(e) => {
                last_error = format!("无法解析 CurseForge 文件响应：{e}");
                continue;
            }
        };
        let wrapped = serde_json::json!({
            "data": [value.get("data").cloned().unwrap_or(serde_json::Value::Null)]
        });
        let mut files = parse_curseforge_files(&wrapped, mod_id);
        if let Some(file) = files.pop() {
            if file.id != 0 {
                return Ok(file);
            }
        }
        last_error = "CurseForge 未返回文件信息".into();
    }
    Err(last_error)
}

fn parse_curseforge_files(
    response: &serde_json::Value,
    mod_id: u64,
) -> Vec<CurseForgeFile> {
    response
        .get("data")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .map(|file| {
            let sha1 = file
                .get("hashes")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
                .find(|hash| hash.get("algo").and_then(|v| v.as_u64()) == Some(1))
                .and_then(|hash| hash.get("value"))
                .and_then(|v| v.as_str())
                .map(str::to_string);
            CurseForgeFile {
                id: file.get("id").and_then(|v| v.as_u64()).unwrap_or_default(),
                mod_id: file.get("modId").and_then(|v| v.as_u64()).unwrap_or(mod_id),
                display_name: file
                    .get("displayName")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string(),
                file_name: file
                    .get("fileName")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string(),
                file_length: file
                    .get("fileLength")
                    .and_then(|v| v.as_u64())
                    .unwrap_or_default(),
                download_url: file
                    .get("downloadUrl")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                release_type: match file
                    .get("releaseType")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0)
                {
                    1 => "release",
                    2 => "beta",
                    3 => "alpha",
                    _ => "unknown",
                }
                .into(),
                game_versions: file
                    .get("gameVersions")
                    .and_then(|v| v.as_array())
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect(),
                mod_loader: file
                    .get("modLoaderName")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                sha1,
                file_fingerprint: file.get("fileFingerprint").and_then(|v| v.as_u64()),
                file_date: file
                    .get("fileDate")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
            }
        })
        .collect()
}

pub(crate) fn instance_root(app: &tauri::AppHandle, instance_id: &str) -> Result<PathBuf, String> {
    let instance = read_instances(app)?
        .into_iter()
        .find(|item| item.id == instance_id)
        .ok_or_else(|| "实例不存在".to_string())?;
    let root = PathBuf::from(instance.directory);
    if !root.exists() {
        return Err("实例目录不存在".into());
    }
    Ok(root)
}

fn instance_install_dir(
    app: &tauri::AppHandle,
    instance_id: &str,
    category: &str,
) -> Result<PathBuf, String> {
    let folder = match category {
        "mod" => "mods",
        "shader" => "shaderpacks",
        "resourcepack" => "resourcepacks",
        "datapack" => "datapacks",
        _ => return Err("该资源类型暂不支持自动安装，请先下载再手动导入".into()),
    };
    Ok(instance_root(app, instance_id)?.join(folder))
}

pub(crate) fn safe_filename(value: &str) -> Option<String> {
    let name = PathBuf::from(value)
        .file_name()?
        .to_string_lossy()
        .to_string();
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\']) {
        return None;
    }
    Some(
        name.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ' | '(' | ')') {
                    c
                } else {
                    '_'
                }
            })
            .collect(),
    )
}

fn is_allowed_curseforge_download_url(parsed: &reqwest::Url) -> bool {
    let cdn_host = parsed
        .host_str()
        .map(|host| host == "forgecdn.net" || host.ends_with(".forgecdn.net"))
        .unwrap_or(false);
    parsed.scheme() == "https" && cdn_host
}

#[derive(Debug, Clone, Serialize)]
struct ResourceProgress {
    filename: String,
    downloaded: u64,
    total: u64,
}

fn emit_resource_progress(
    app: &tauri::AppHandle,
    filename: &str,
    downloaded: u64,
    total: u64,
) {
    let _ = app.emit(
        "resource-progress",
        ResourceProgress {
            filename: filename.to_string(),
            downloaded,
            total,
        },
    );
}

/// 网络抖动/代理断流很常见（reqwest 报 error decoding response body），
/// 所有流式下载统一按地址重试这么多轮。
pub(crate) const DOWNLOAD_ATTEMPTS: usize = 3;

fn friendly_download_error(error: &reqwest::Error, label: &str) -> String {
    let detail = error.to_string();
    if error.is_decode() {
        // 典型场景：代理断流、CDN 掐断连接；重试通常可恢复。
        format!("{label}：网络连接在传输中中断（{detail}）")
    } else if error.is_timeout() {
        format!("{label}：下载超时")
    } else {
        format!("{label}：{detail}")
    }
}

async fn stream_response_body<P>(
    mut response: reqwest::Response,
    label: &str,
    mut on_progress: P,
) -> Result<Vec<u8>, String>
where
    P: FnMut(u64, u64) + Send,
{
    let total = response.content_length().unwrap_or(0);
    let mut bytes: Vec<u8> = Vec::with_capacity(total.min(64 * 1024 * 1024) as usize);
    let mut last_emit = 0u64;
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                bytes.extend_from_slice(&chunk);
                if bytes.len() as u64 - last_emit >= 262_144 {
                    last_emit = bytes.len() as u64;
                    on_progress(last_emit, total);
                }
            }
            Ok(None) => break,
            Err(error) => return Err(friendly_download_error(&error, label)),
        }
    }
    on_progress(bytes.len() as u64, total);
    Ok(bytes)
}

/// 按地址重试的流式下载：每次尝试重新发起请求并从头接收；4xx 视为
/// 确定性失败不重试，网络/解码/5xx 错误重试，间隔 600ms·attempt。
/// 校验（大小/哈希）由调用方负责，失败可让调用方继续换下一个地址。
pub(crate) async fn download_bytes_retry<F, P>(
    mut build_request: F,
    label: &str,
    attempts: usize,
    mut on_progress: P,
) -> Result<Vec<u8>, String>
where
    F: FnMut() -> reqwest::RequestBuilder + Send,
    P: FnMut(u64, u64) + Send,
{
    let attempts = attempts.max(1);
    let mut last = String::new();
    for attempt in 1..=attempts {
        if attempt > 1 {
            tokio::time::sleep(std::time::Duration::from_millis(600 * attempt as u64)).await;
        }
        let response = match build_request().send().await {
            Ok(item) if item.status().is_success() => item,
            Ok(item) => {
                let status = item.status().as_u16();
                last = format!("HTTP {status}");
                if (400..500).contains(&status) {
                    // 4xx 不会因为重试而改变。
                    return Err(format!("{label}失败：{last}"));
                }
                continue;
            }
            Err(error) => {
                last = friendly_download_error(&error, label);
                continue;
            }
        };
        match stream_response_body(response, label, &mut on_progress).await {
            Ok(bytes) => return Ok(bytes),
            Err(error) => last = error,
        }
    }
    Err(format!("{label}失败（已尝试 {attempts} 次）：{last}"))
}

/// 资源下载（模组/光影/资源包等）专用客户端：公共客户端 45 秒整体超时
/// 会在慢速国际链路中途掐断大文件；这里不设总时长，用连接超时 +
/// 30 秒读空闲判定卡死，配合 `.aurora.part` 断点续传。
fn resource_client(app: &tauri::AppHandle) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .user_agent(&launcher_user_agent())
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30));
    let proxy = normalized_proxy(&read_settings(app).proxy)?;
    if !proxy.is_empty() {
        builder =
            builder.proxy(reqwest::Proxy::all(&proxy).map_err(|e| format!("代理配置失败：{e}"))?);
    }
    builder.build().map_err(|e| e.to_string())
}

#[derive(Clone)]
enum ResourceHash {
    None,
    Sha1(String),
    Sha512(String),
}

enum ResourceFail {
    Terminal(String),
    Retryable(String),
}

impl From<std::io::Error> for ResourceFail {
    fn from(error: std::io::Error) -> Self {
        ResourceFail::Retryable(format!("写入失败：{error}"))
    }
}

fn hex_digest_file(path: &Path, sha512: bool) -> Option<String> {
    use sha1::Digest;
    let mut file = fs::File::open(path).ok()?;
    let mut buffer = [0u8; 65536];
    if sha512 {
        let mut hasher = sha2::Sha512::new();
        loop {
            let read = file.read(&mut buffer).ok()?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        Some(hex::encode(hasher.finalize()))
    } else {
        let mut hasher = sha1::Sha1::new();
        loop {
            let read = file.read(&mut buffer).ok()?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        Some(hex::encode(hasher.finalize()))
    }
}

fn resource_hash_matches(path: &Path, hash: &ResourceHash) -> bool {
    match hash {
        ResourceHash::None => true,
        ResourceHash::Sha1(expected) => {
            hex_digest_file(path, false).is_some_and(|actual| actual == expected.to_lowercase())
        }
        ResourceHash::Sha512(expected) => {
            hex_digest_file(path, true).is_some_and(|actual| actual == expected.to_lowercase())
        }
    }
}

/// 解析 `Content-Range: bytes 100-199/200` 的起始偏移。
fn parse_content_range_start(value: &str) -> Option<u64> {
    let rest = value.trim().strip_prefix("bytes")?.trim();
    let (range, _) = rest.split_once('/')?;
    let (start, _) = range.split_once('-')?;
    start.trim().parse().ok()
}

/// 流式下载单个资源到 `<target>.aurora.part`，边写边算 SHA-1/SHA-512，
/// 传输中断后按 `Range` 续传（续传前把已落盘前缀补进哈希），完成后校验
/// 大小与哈希并原子改名。候选 URL 顺序尝试，每个 URL 最多 `DOWNLOAD_ATTEMPTS` 次。
async fn download_resource(
    app: &tauri::AppHandle,
    client: &reqwest::Client,
    urls: &[String],
    target: &Path,
    expected_size: u64,
    hash: &ResourceHash,
    label: &str,
) -> Result<(), String> {
    let mut sink = |downloaded: u64, total: u64| {
        emit_resource_progress(app, label, downloaded, total);
    };
    download_resource_with(client, urls, target, expected_size, hash, label, &mut sink).await
}

async fn download_resource_with<P>(
    client: &reqwest::Client,
    urls: &[String],
    target: &Path,
    expected_size: u64,
    hash: &ResourceHash,
    label: &str,
    on_progress: &mut P,
) -> Result<(), String>
where
    P: FnMut(u64, u64) + Send,
{
    if expected_size > 2 * 1024 * 1024 * 1024 {
        return Err("文件超过 2 GiB 安全上限".into());
    }
    // 目标已存在且大小/哈希一致：直接复用，避免多实例重复下载。
    if target.is_file() {
        let size_ok = expected_size > 0
            && fs::metadata(target)
                .map(|meta| meta.len() == expected_size)
                .unwrap_or(false);
        if size_ok && resource_hash_matches(target, hash) {
            on_progress(expected_size, expected_size);
            return Ok(());
        }
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let part = target.with_extension("aurora.part");
    let resume_from = fs::metadata(&part).map(|meta| meta.len()).unwrap_or(0);
    on_progress(resume_from, expected_size);
    let mut last_error = String::new();
    for url in urls {
        for attempt in 1..=DOWNLOAD_ATTEMPTS {
            if attempt > 1 {
                tokio::time::sleep(Duration::from_millis(600 * attempt as u64)).await;
            }
            match try_download_resource(
                client,
                url,
                &part,
                expected_size,
                hash,
                label,
                on_progress,
            )
            .await
            {
                Ok(()) => {
                    fs::rename(&part, target).map_err(|e| e.to_string())?;
                    on_progress(expected_size, expected_size);
                    return Ok(());
                }
                Err(ResourceFail::Terminal(message)) => {
                    last_error = message;
                    break;
                }
                Err(ResourceFail::Retryable(message)) => last_error = message,
            }
        }
    }
    Err(format!("{label}失败（已尝试全部下载源）：{last_error}"))
}

async fn try_download_resource<P>(
    client: &reqwest::Client,
    url: &str,
    part: &Path,
    expected_size: u64,
    hash: &ResourceHash,
    label: &str,
    on_progress: &mut P,
) -> Result<(), ResourceFail>
where
    P: FnMut(u64, u64) + Send,
{
    let mut resume_from = fs::metadata(part).map(|meta| meta.len()).unwrap_or(0);
    if expected_size > 0 && resume_from > expected_size {
        let _ = fs::remove_file(part);
        resume_from = 0;
    }
    let mut request = client.get(url);
    if resume_from > 0 {
        request = request.header(reqwest::header::RANGE, format!("bytes={resume_from}-"));
    }
    let response = request
        .send()
        .await
        .map_err(|error| ResourceFail::Retryable(friendly_download_error(&error, label)))?;
    let status = response.status();
    if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE && resume_from > 0 {
        let _ = fs::remove_file(part);
        return Err(ResourceFail::Retryable("断点续传位置失效，重新下载".into()));
    }
    if !status.is_success() {
        let message = format!("HTTP {}", status.as_u16());
        return Err(if status.is_client_error() {
            ResourceFail::Terminal(format!("{label}：{message}"))
        } else {
            ResourceFail::Retryable(format!("{label}：{message}"))
        });
    }
    // 服务器可能忽略 Range 返回 200，或返回与请求不一致的 206 区间。
    let mut append = resume_from > 0;
    if append {
        if status == reqwest::StatusCode::PARTIAL_CONTENT {
            let start = response
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|value| value.to_str().ok())
                .and_then(parse_content_range_start);
            if start != Some(resume_from) {
                append = false;
            }
        } else {
            append = false;
        }
    }
    use sha1::Digest;
    let (mut file, mut sha1, mut sha512) = if append {
        let mut existing = fs::File::open(part)?;
        let mut sha1 = sha1::Sha1::new();
        let mut sha512 = sha2::Sha512::new();
        let mut buffer = [0u8; 65536];
        loop {
            let read = existing.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            sha1.update(&buffer[..read]);
            sha512.update(&buffer[..read]);
        }
        let file = fs::OpenOptions::new().append(true).open(part)?;
        (file, sha1, sha512)
    } else {
        let _ = fs::remove_file(part);
        (
            fs::File::create(part)?,
            sha1::Sha1::new(),
            sha2::Sha512::new(),
        )
    };
    let mut written = resume_from;
    let mut last_emit = written;
    let mut response = response;
    loop {
        let chunk = response
            .chunk()
            .await
            .map_err(|error| ResourceFail::Retryable(friendly_download_error(&error, label)))?;
        let Some(chunk) = chunk else { break };
        sha1.update(&chunk);
        sha512.update(&chunk);
        written += chunk.len() as u64;
        if expected_size > 0 && written > expected_size {
            let _ = fs::remove_file(part);
            return Err(ResourceFail::Retryable("文件大小超出预期".into()));
        }
        file.write_all(&chunk)?;
        if written - last_emit >= 262_144 {
            last_emit = written;
            on_progress(written, expected_size);
        }
    }
    drop(file);
    if expected_size > 0 && written != expected_size {
        return Err(ResourceFail::Retryable(format!(
            "文件大小校验失败（{written}/{expected_size} 字节）"
        )));
    }
    let hash_ok = match hash {
        ResourceHash::None => true,
        ResourceHash::Sha1(expected) => hex::encode(sha1.finalize()) == expected.to_lowercase(),
        ResourceHash::Sha512(expected) => hex::encode(sha512.finalize()) == expected.to_lowercase(),
    };
    if !hash_ok {
        let _ = fs::remove_file(part);
        return Err(ResourceFail::Retryable("文件哈希校验失败".into()));
    }
    Ok(())
}

/// CurseForge 文件下载核心：校验直链来源与 SHA-1 后流式下载（进度回调可注入）。
async fn download_curseforge_resource_with<P>(
    client: &reqwest::Client,
    file: &CurseForgeFile,
    target: &Path,
    on_progress: &mut P,
) -> Result<(), String>
where
    P: FnMut(u64, u64) + Send,
{
    let download_url = file
        .download_url
        .as_deref()
        .ok_or_else(|| "该文件没有可用的官方直链".to_string())?;
    let parsed = reqwest::Url::parse(download_url).map_err(|_| "下载地址无效".to_string())?;
    if !is_allowed_curseforge_download_url(&parsed) {
        return Err("下载地址不是受支持的 CurseForge HTTPS 来源".into());
    }
    let hash = match file.sha1.as_deref() {
        Some(expected) if !expected.is_empty() => ResourceHash::Sha1(expected.to_string()),
        _ => ResourceHash::None,
    };
    download_resource_with(
        client,
        &[download_url.to_string()],
        target,
        file.file_length,
        &hash,
        &file.file_name,
        on_progress,
    )
    .await
}

async fn download_curseforge_resource(
    app: &tauri::AppHandle,
    file: &CurseForgeFile,
    client: &reqwest::Client,
    target: &Path,
) -> Result<(), String> {
    let label = file.file_name.clone();
    let mut sink = |downloaded: u64, total: u64| emit_resource_progress(app, &label, downloaded, total);
    download_curseforge_resource_with(client, file, target, &mut sink).await
}

pub(crate) fn write_atomic(target: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = target.with_extension("aurora.part");
    fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    fs::rename(&tmp, target).map_err(|e| e.to_string())
}

#[tauri::command]
async fn install_curseforge_file(
    app: tauri::AppHandle,
    instance_id: String,
    category: String,
    file: CurseForgeFile,
) -> Result<String, String> {
    ensure_download_allowed()?;
    let filename = safe_filename(&file.file_name).ok_or_else(|| "文件名无效".to_string())?;
    let folder = instance_install_dir(&app, &instance_id, &category)?;
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let target = folder.join(&filename);
    let client = resource_client(&app)?;
    download_curseforge_resource(&app, &file, &client, &target).await?;
    Ok(target.display().to_string())
}

#[tauri::command]
async fn download_curseforge_file(
    app: tauri::AppHandle,
    instance_id: String,
    file: CurseForgeFile,
) -> Result<String, String> {
    ensure_download_allowed()?;
    let filename = safe_filename(&file.file_name).ok_or_else(|| "文件名无效".to_string())?;
    let folder = instance_root(&app, &instance_id)?.join("downloads");
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let target = folder.join(&filename);
    let client = resource_client(&app)?;
    download_curseforge_resource(&app, &file, &client, &target).await?;
    Ok(target.display().to_string())
}

fn is_allowed_modrinth_download_url(parsed: &reqwest::Url) -> bool {
    let host = parsed
        .host_str()
        .map(|host| host == "modrinth.com" || host.ends_with(".modrinth.com"))
        .unwrap_or(false);
    parsed.scheme() == "https" && host
}

/// Modrinth 文件的自建镜像地址：`/modrinth-cdn/` 反代（nginx 缓存 24h，
/// jar 不可变），域名与官方 CDN 路径一一对应。
fn modrinth_mirror_url(url: &str) -> Option<String> {
    url.strip_prefix("https://cdn.modrinth.com/")
        .or_else(|| url.strip_prefix("https://modrinth.com/"))
        .map(|rest| format!("{MODRINTH_MIRROR_URL_CDN}/{rest}"))
}

const MODRINTH_MIRROR_URL_CDN: &str = "https://mc.qlm.org.cn/modrinth-cdn";

fn ordered_modrinth_urls(url: &str, mirror: &str, mirror_first: bool) -> Vec<String> {
    if mirror_first {
        vec![mirror.to_string(), url.to_string()]
    } else {
        vec![url.to_string(), mirror.to_string()]
    }
}

fn pick_mirror_first(official: Option<Duration>, mirror: Option<Duration>) -> bool {
    match (official, mirror) {
        (Some(a), Some(b)) => b < a,
        (None, Some(_)) => true,
        _ => false,
    }
}

async fn probe_first_byte(client: &reqwest::Client, url: &str) -> Option<Duration> {
    let start = Instant::now();
    let response = client
        .get(url)
        .header(reqwest::header::RANGE, "bytes=0-0")
        .timeout(Duration::from_secs(4))
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    Some(start.elapsed())
}

/// 探测官方 CDN 与自建镜像的首字节耗时，先下更快的源；结果缓存 10 分钟
/// （同一网络环境下选择稳定，避免每次下载都付探测开销）。
async fn modrinth_source_order(client: &reqwest::Client, url: &str) -> Vec<String> {
    let Some(mirror_url) = modrinth_mirror_url(url) else {
        return vec![url.to_string()];
    };
    static CACHE: OnceLock<Mutex<Option<(Instant, bool)>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    if let Some((at, mirror_first)) = cache.lock().ok().and_then(|guard| *guard) {
        if at.elapsed() < Duration::from_secs(600) {
            return ordered_modrinth_urls(url, &mirror_url, mirror_first);
        }
    }
    let (official, mirror) = futures::join!(
        probe_first_byte(client, url),
        probe_first_byte(client, &mirror_url)
    );
    let mirror_first = pick_mirror_first(official, mirror);
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((Instant::now(), mirror_first));
    }
    ordered_modrinth_urls(url, &mirror_url, mirror_first)
}

/// Modrinth 文件下载核心：校验来源域名与哈希后流式下载（进度回调可注入）。
async fn download_modrinth_resource_with<P>(
    client: &reqwest::Client,
    file: &ResourceFile,
    target: &Path,
    on_progress: &mut P,
) -> Result<(), String>
where
    P: FnMut(u64, u64) + Send,
{
    let parsed = reqwest::Url::parse(&file.url).map_err(|_| "下载地址无效".to_string())?;
    if !is_allowed_modrinth_download_url(&parsed) {
        return Err("下载地址不是受支持的 Modrinth HTTPS 来源".into());
    }
    let hash = if let Some(expected) = file.hashes.get("sha512").and_then(|value| value.as_str()) {
        ResourceHash::Sha512(expected.to_string())
    } else if let Some(expected) = file.hashes.get("sha1").and_then(|value| value.as_str()) {
        ResourceHash::Sha1(expected.to_string())
    } else {
        ResourceHash::None
    };
    let urls = modrinth_source_order(client, &file.url).await;
    download_resource_with(client, &urls, target, file.size, &hash, &file.filename, on_progress).await
}

async fn download_modrinth_resource(
    app: &tauri::AppHandle,
    file: &ResourceFile,
    client: &reqwest::Client,
    target: &Path,
) -> Result<(), String> {
    let label = file.filename.clone();
    let mut sink = |downloaded: u64, total: u64| emit_resource_progress(app, &label, downloaded, total);
    download_modrinth_resource_with(client, file, target, &mut sink).await
}

#[tauri::command]
async fn install_modrinth_file(
    app: tauri::AppHandle,
    instance_id: String,
    category: String,
    file: ResourceFile,
) -> Result<String, String> {
    ensure_download_allowed()?;
    let filename = safe_filename(&file.filename).ok_or_else(|| "文件名无效".to_string())?;
    let folder = instance_install_dir(&app, &instance_id, &category)?;
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let target = folder.join(&filename);
    let client = resource_client(&app)?;
    download_modrinth_resource(&app, &file, &client, &target).await?;
    Ok(target.display().to_string())
}

#[tauri::command]
async fn download_modrinth_file(
    app: tauri::AppHandle,
    instance_id: String,
    file: ResourceFile,
) -> Result<String, String> {
    ensure_download_allowed()?;
    let filename = safe_filename(&file.filename).ok_or_else(|| "文件名无效".to_string())?;
    let folder = instance_root(&app, &instance_id)?.join("downloads");
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let target = folder.join(&filename);
    let client = resource_client(&app)?;
    download_modrinth_resource(&app, &file, &client, &target).await?;
    Ok(target.display().to_string())
}

/// 自建 Modrinth API 反代（mc.qlm.org.cn，nginx 缓存 10 分钟）。
/// 覆盖 MCIM 缺失的端点，国内直连稳定且大响应不截断。
const MODRINTH_MIRROR_URL: &str = "https://mc.qlm.org.cn/modrinth/v2";

/// 发现页结果缓存：同参数 60 秒内直接复用（切标签/翻回来秒开）。
const DISCOVER_CACHE_TTL: u64 = 60;
/// 精准命中缓存：同 (查询词, 类型) 10 分钟内复用（换版本/加载器筛选、
/// 翻页不再重跑「库查找 + 兜底 + 并发反查」链路）。
const PRECISE_CACHE_TTL: u64 = 600;

fn discover_cache_map() -> &'static std::sync::Mutex<HashMap<String, (u64, DiscoverPage)>> {
    static CACHE: OnceLock<Mutex<HashMap<String, (u64, DiscoverPage)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn precise_cache_map(
) -> &'static std::sync::Mutex<HashMap<String, (u64, Vec<serde_json::Value>)>> {
    static CACHE: OnceLock<Mutex<HashMap<String, (u64, Vec<serde_json::Value>)>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cache_lookup<V: Clone>(map: &Mutex<HashMap<String, (u64, V)>>, key: &str, ttl: u64) -> Option<V> {
    let map = map.lock().ok()?;
    let (at, value) = map.get(key)?;
    (unix_now().saturating_sub(*at) < ttl).then(|| value.clone())
}

/// 满容量时丢弃最旧的一半（键都带时间戳，简单可靠）。
fn cache_store<V>(map: &Mutex<HashMap<String, (u64, V)>>, key: String, value: V, cap: usize) {
    let Ok(mut map) = map.lock() else {
        return;
    };
    if map.len() >= cap {
        let mut keys: Vec<(u64, String)> =
            map.iter().map(|(k, (t, _))| (*t, k.clone())).collect();
        keys.sort();
        let drop = keys.len() / 2;
        for (_, k) in keys.into_iter().take(drop) {
            map.remove(&k);
        }
    }
    map.insert(key, (unix_now(), value));
}

/// 精准命中（moddb 中文名反查 Modrinth）：带缓存包装，两个调用点共用。
async fn precise_hits_cached(
    app: &tauri::AppHandle,
    client: &reqwest::Client,
    query: &str,
    project_type: Option<&str>,
) -> Vec<serde_json::Value> {
    let key = format!("{}|{}", query.trim(), project_type.unwrap_or("all"));
    if let Some(hits) = cache_lookup(precise_cache_map(), &key, PRECISE_CACHE_TTL) {
        return hits;
    }
    let hits = compute_precise_hits(app, client, query, project_type).await;
    if !hits.is_empty() {
        cache_store(precise_cache_map(), key, hits.clone(), 128);
    }
    hits
}

/// 反查链本体：中文名库打分 → 弱命中时 MC百科运行时兜底 → 并发反查。
/// 精准反查只带 project_type、不带版本：目标模组可能不支持当前实例版本。
async fn compute_precise_hits(
    app: &tauri::AppHandle,
    client: &reqwest::Client,
    query: &str,
    project_type: Option<&str>,
) -> Vec<serde_json::Value> {
    let Some(db) = moddb::moddb_entries(app).await else {
        return Vec::new();
    };
    let db_matches = moddb::moddb_lookup(&db, query, project_type);
    let mut names = moddb::collect_english_names(&db_matches);
    // 库里没有精确命中（最高分 < 100）→ 运行时 MC百科搜索兜底。
    // 注意前缀命中（80 分）也算不精确：「背包」会前缀命中一堆
    // 「背包整理/背包显示」衍生模组，却漏掉「旅行者背包」「精妙背包」
    // 这类主模组，所以不能因为 80 分就跳过兜底。兜底的英文名置队首。
    let top_score = db_matches.first().map(|m| m.score).unwrap_or(0);
    if top_score < 100 {
        let mut live = moddb::mcmod_live_english_names(app, query, project_type).await;
        live.extend(names.iter().cloned());
        names = live;
    }
    let facets = project_type.map(|kind| format!("[[\"project_type:{kind}\"]]"));
    moddb::precise_modrinth_hits(client, &names, facets).await
}

fn parse_modrinth_version_value(v: &serde_json::Value) -> ResourceVersion {
    ResourceVersion {
        id: v
            .get("id")
            .and_then(|x| x.as_str())
            .unwrap_or_default()
            .into(),
        name: v
            .get("name")
            .and_then(|x| x.as_str())
            .unwrap_or_default()
            .into(),
        version_number: v
            .get("version_number")
            .and_then(|x| x.as_str())
            .unwrap_or_default()
            .into(),
        game_versions: v
            .get("game_versions")
            .and_then(|x| x.as_array())
            .into_iter()
            .flatten()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect(),
        loaders: v
            .get("loaders")
            .and_then(|x| x.as_array())
            .into_iter()
            .flatten()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect(),
        dependencies: v
            .get("dependencies")
            .and_then(|x| x.as_array())
            .into_iter()
            .flatten()
            .map(|d| VersionDependency {
                project_id: d
                    .get("project_id")
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .into(),
                dependency_type: d
                    .get("dependency_type")
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .into(),
            })
            .filter(|d| !d.project_id.is_empty())
            .collect(),
        files: v
            .get("files")
            .and_then(|x| x.as_array())
            .into_iter()
            .flatten()
            .map(|f| ResourceFile {
                filename: f
                    .get("filename")
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .into(),
                url: f
                    .get("url")
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .into(),
                primary: f.get("primary").and_then(|x| x.as_bool()).unwrap_or(false),
                size: f.get("size").and_then(|x| x.as_u64()).unwrap_or_default(),
                hashes: f.get("hashes").cloned().unwrap_or(serde_json::Value::Null),
            })
            .collect(),
        version_type: v
            .get("version_type")
            .and_then(|x| x.as_str())
            .map(str::to_string),
        date_published: v
            .get("date_published")
            .and_then(|x| x.as_str())
            .map(str::to_string),
        project_id: v
            .get("project_id")
            .and_then(|x| x.as_str())
            .map(str::to_string),
    }
}

async fn fetch_modrinth_versions(
    client: &reqwest::Client,
    project_id: &str,
    game_version: Option<&str>,
    loader: Option<&str>,
) -> Result<Vec<ResourceVersion>, String> {
    let path = format!("/project/{}/version", urlencoding::encode(project_id));
    let mut last_error = String::new();
    for base in [MODRINTH_MIRROR_URL, "https://api.modrinth.com/v2"] {
        let mut request = client.get(format!("{base}{path}"));
        if let Some(v) = game_version {
            request = request.query(&[("game_versions", format!("[\"{v}\"]"))]);
        }
        if let Some(l) = loader {
            request = request.query(&[("loaders", format!("[\"{l}\"]"))]);
        }
        let attempt = request
            .header("User-Agent", launcher_user_agent())
            .send()
            .await;
        let values: Vec<serde_json::Value> = match attempt {
            Ok(resp) if resp.status().is_success() => match resp.json().await {
                Ok(v) => v,
                Err(e) => {
                    last_error = e.to_string();
                    continue;
                }
            },
            Ok(resp) => {
                last_error = format!("HTTP {}", resp.status().as_u16());
                continue;
            }
            Err(e) => {
                last_error = e.to_string();
                continue;
            }
        };
        return Ok(values.iter().map(parse_modrinth_version_value).collect());
    }
    Err(format!("获取文件列表失败：{last_error}"))
}

#[tauri::command]
async fn modrinth_versions(
    app: tauri::AppHandle,
    project_id: String,
    game_version: Option<String>,
    loader: Option<String>,
) -> Result<Vec<ResourceVersion>, String> {
    let client = http_client(&app)?;
    fetch_modrinth_versions(&client, &project_id, game_version.as_deref(), loader.as_deref()).await
}

/// 取单个 Modrinth 版本对象（升级时在服务端重新获取文件 URL 与哈希）。
async fn fetch_modrinth_version(
    client: &reqwest::Client,
    version_id: &str,
) -> Result<ResourceVersion, String> {
    let path = format!("/version/{}", urlencoding::encode(version_id));
    let mut last_error = String::new();
    for base in [MODRINTH_MIRROR_URL, "https://api.modrinth.com/v2"] {
        let attempt = client
            .get(format!("{base}{path}"))
            .header("User-Agent", launcher_user_agent())
            .send()
            .await;
        match attempt {
            Ok(resp) if resp.status().is_success() => match resp.json::<serde_json::Value>().await {
                Ok(value) => {
                    let version = parse_modrinth_version_value(&value);
                    if !version.id.is_empty() {
                        return Ok(version);
                    }
                    last_error = "版本对象为空".into();
                }
                Err(e) => last_error = e.to_string(),
            },
            Ok(resp) => last_error = format!("HTTP {}", resp.status().as_u16()),
            Err(e) => last_error = e.to_string(),
        }
    }
    Err(format!("获取版本信息失败：{last_error}"))
}

/// Modrinth 官方哈希反查：`POST /version_files`，sha512 → 版本对象。
/// 镜像优先，官方兜底。
async fn modrinth_lookup_by_hashes(
    client: &reqwest::Client,
    hashes: &[String],
) -> Result<HashMap<String, serde_json::Value>, String> {
    if hashes.is_empty() {
        return Ok(HashMap::new());
    }
    let body = serde_json::json!({ "hashes": hashes, "algorithm": "sha512" });
    let mut last_error = String::new();
    for base in [MODRINTH_MIRROR_URL, "https://api.modrinth.com/v2"] {
        let attempt = client
            .post(format!("{base}/version_files"))
            .header("User-Agent", launcher_user_agent())
            .json(&body)
            .send()
            .await;
        match attempt {
            Ok(resp) if resp.status().is_success() => {
                match resp.json::<HashMap<String, serde_json::Value>>().await {
                    Ok(map) => return Ok(map),
                    Err(e) => last_error = e.to_string(),
                }
            }
            Ok(resp) => last_error = format!("HTTP {}", resp.status().as_u16()),
            Err(e) => last_error = e.to_string(),
        }
    }
    Err(format!("Modrinth 哈希查询失败：{last_error}"))
}

/// 批量取 Modrinth 项目标题：`GET /projects?ids=[...]`（镜像优先）。
async fn fetch_modrinth_projects(
    client: &reqwest::Client,
    ids: &[String],
) -> Result<Vec<DependencyInfo>, String> {
    let ids: Vec<String> = ids
        .iter()
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty() && id.len() <= 64)
        .collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let ids_json = serde_json::to_string(&ids).unwrap_or_else(|_| "[]".into());
    let mut last_error = String::new();
    for base in [MODRINTH_MIRROR_URL, "https://api.modrinth.com/v2"] {
        let attempt = client
            .get(format!("{base}/projects"))
            .query(&[("ids", ids_json.clone())])
            .header("User-Agent", launcher_user_agent())
            .send()
            .await;
        match attempt {
            Ok(resp) if resp.status().is_success() => {
                match resp.json::<serde_json::Value>().await {
                    Ok(value) => return Ok(parse_dependency_summaries(&value)),
                    Err(e) => last_error = e.to_string(),
                }
            }
            Ok(resp) => last_error = format!("HTTP {}", resp.status().as_u16()),
            Err(e) => last_error = e.to_string(),
        }
    }
    Err(format!("获取项目信息失败：{last_error}"))
}

/// 前置依赖的项目摘要（供安装对话框展示与自动安装）。
#[derive(Debug, Serialize, Clone)]
struct DependencyInfo {
    project_id: String,
    slug: String,
    title: String,
    description: String,
    icon_url: Option<String>,
}

fn parse_dependency_summaries(value: &serde_json::Value) -> Vec<DependencyInfo> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| DependencyInfo {
            project_id: p
                .get("project_id")
                .and_then(|x| x.as_str())
                .or_else(|| p.get("id").and_then(|x| x.as_str()))
                .unwrap_or_default()
                .into(),
            slug: p
                .get("slug")
                .and_then(|x| x.as_str())
                .unwrap_or_default()
                .into(),
            title: p
                .get("title")
                .and_then(|x| x.as_str())
                .unwrap_or_default()
                .into(),
            description: p
                .get("description")
                .and_then(|x| x.as_str())
                .unwrap_or_default()
                .into(),
            icon_url: p
                .get("icon_url")
                .and_then(|x| x.as_str())
                .filter(|x| !x.is_empty())
                .map(str::to_string),
        })
        .filter(|d| !d.project_id.is_empty() && !d.title.is_empty())
        .collect()
}

/// 批量取依赖项目摘要：`GET /v2/projects?ids=[...]`（自建镜像优先）。
#[tauri::command]
async fn modrinth_dependency_summaries(
    app: tauri::AppHandle,
    ids: Vec<String>,
) -> Result<Vec<DependencyInfo>, String> {
    let ids: Vec<String> = ids
        .into_iter()
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty() && id.len() <= 64)
        .collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let ids_json = serde_json::to_string(&ids).unwrap_or_else(|_| "[]".into());
    let mut last_error = String::new();
    for base in [MODRINTH_MIRROR_URL, "https://api.modrinth.com/v2"] {
        let attempt = http_client(&app)?
            .get(format!("{base}/projects"))
            .query(&[("ids", ids_json.clone())])
            .header("User-Agent", launcher_user_agent())
            .send()
            .await;
        match attempt {
            Ok(resp) if resp.status().is_success() => match resp.json::<serde_json::Value>().await {
                Ok(value) => return Ok(parse_dependency_summaries(&value)),
                Err(e) => last_error = e.to_string(),
            },
            Ok(resp) => last_error = format!("HTTP {}", resp.status().as_u16()),
            Err(e) => last_error = e.to_string(),
        }
    }
    Err(format!("获取前置依赖失败：{last_error}"))
}

// ===================== 模组升级（按实例检查更新、备份后替换） =====================

/// 升级时缺失的必需前置（Modrinth）。
#[derive(Debug, Serialize, Clone)]
struct ModUpgradeDep {
    project_id: String,
    title: String,
}

/// 一条可升级模组：同一模组的重复副本合并进 `names`。
#[derive(Debug, Serialize, Clone)]
struct ModUpdateEntry {
    names: Vec<String>,
    enabled: bool,
    source: String,
    project_id: String,
    title: String,
    current_version: String,
    latest_version: String,
    latest_version_id: String,
    filename: String,
    size: u64,
    downloadable: bool,
    dependencies: Vec<ModUpgradeDep>,
}

#[derive(Debug, Serialize, Clone)]
struct ModUpdateReport {
    updates: Vec<ModUpdateEntry>,
    up_to_date: usize,
    not_found: Vec<String>,
    errors: Vec<String>,
}

#[derive(Debug, Serialize, Clone)]
struct ModUpgradeResult {
    installed: Vec<String>,
    backup_dir: Option<String>,
    warnings: Vec<String>,
}

/// 升级备份清单：记录本次升级前保留了哪些旧文件、替换/新增了哪些文件。
#[derive(Debug, Serialize, Deserialize, Clone)]
struct ModUpgradeManifest {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    created_at: i64,
    #[serde(default)]
    source: String,
    #[serde(default)]
    project_id: String,
    #[serde(default)]
    old_files: Vec<String>,
    #[serde(default)]
    new_files: Vec<String>,
    #[serde(default)]
    added_dependencies: Vec<String>,
    #[serde(default)]
    rolled_back: bool,
}

const MOD_BACKUP_MANIFEST: &str = "mod-upgrade-manifest.json";

/// 一条可回退的模组升级备份（无清单的旧备份由 modId / 文件名自动识别对应新文件）。
#[derive(Debug, Serialize, Clone)]
struct ModBackupInfo {
    id: String,
    created_at: i64,
    legacy: bool,
    rolled_back: bool,
    old_files: Vec<String>,
    new_files: Vec<String>,
    added_dependencies: Vec<String>,
    total_bytes: u64,
}

#[derive(Debug, Serialize, Clone)]
struct ModRollbackResult {
    restored: Vec<String>,
    removed: Vec<String>,
    warnings: Vec<String>,
}

struct InstalledModFile {
    name: String,
    enabled: bool,
    path: PathBuf,
}

/// 枚举实例 mods/ 顶层的 `.jar` 与 `.jar.disabled`（子目录跳过）。
fn list_installed_mod_files(mods_dir: &Path) -> Vec<InstalledModFile> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(mods_dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        let lower = name.to_lowercase();
        if lower.ends_with(".jar") {
            out.push(InstalledModFile {
                name,
                enabled: true,
                path,
            });
        } else if lower.ends_with(".jar.disabled") {
            out.push(InstalledModFile {
                name,
                enabled: false,
                path,
            });
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

/// MurmurHash2（32 位，Appleby 参考实现）。
#[cfg(test)]
fn murmur2_32(data: &[u8], seed: u32) -> u32 {
    const M: u32 = 0x5bd1_e995;
    const R: u32 = 24;
    let mut h: u32 = seed ^ (data.len() as u32);
    let mut i = 0usize;
    let n = data.len();
    while n - i >= 4 {
        let mut k = u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
        k = k.wrapping_mul(M);
        k ^= k >> R;
        k = k.wrapping_mul(M);
        h = h.wrapping_mul(M);
        h ^= k;
        i += 4;
    }
    let tail = n - i;
    if tail >= 3 {
        h ^= (data[i + 2] as u32) << 16;
    }
    if tail >= 2 {
        h ^= (data[i + 1] as u32) << 8;
    }
    if tail >= 1 {
        h ^= data[i] as u32;
        h = h.wrapping_mul(M);
    }
    h ^= h >> 13;
    h = h.wrapping_mul(M);
    h ^= h >> 15;
    h
}

/// CurseForge 文件指纹：剔除 tab/LF/CR/空格（0x09/0x0A/0x0D/0x20）后
/// 做 MurmurHash2(seed=1)。注意**不做**反斜杠转换（实测 4 个官方文件哈希一致）。
#[cfg(test)]
fn curseforge_fingerprint_bytes(data: &[u8]) -> u32 {
    let stripped: Vec<u8> = data
        .iter()
        .copied()
        .filter(|b| !matches!(b, 9 | 10 | 13 | 32))
        .collect();
    murmur2_32(&stripped, 1)
}

/// 流式版本：两遍读取（先统计剔除空白后的长度，再分段哈希），避免把大 jar 读进内存。
fn curseforge_fingerprint_file(path: &Path) -> Option<u32> {
    use std::io::{Seek, SeekFrom};
    let mut file = fs::File::open(path).ok()?;
    let mut buf = [0u8; 65536];
    let mut len: u32 = 0;
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        let kept = buf[..n]
            .iter()
            .filter(|b| !matches!(**b, 9 | 10 | 13 | 32))
            .count() as u32;
        len = len.wrapping_add(kept);
    }
    file.seek(SeekFrom::Start(0)).ok()?;
    const M: u32 = 0x5bd1_e995;
    let mut h: u32 = 1u32 ^ len;
    let mut tail = [0u8; 4];
    let mut tail_len = 0usize;
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        for &b in &buf[..n] {
            if matches!(b, 9 | 10 | 13 | 32) {
                continue;
            }
            tail[tail_len] = b;
            tail_len += 1;
            if tail_len == 4 {
                let mut k = u32::from_le_bytes(tail);
                k = k.wrapping_mul(M);
                k ^= k >> 24;
                k = k.wrapping_mul(M);
                h = h.wrapping_mul(M);
                h ^= k;
                tail_len = 0;
            }
        }
    }
    if tail_len >= 3 {
        h ^= (tail[2] as u32) << 16;
    }
    if tail_len >= 2 {
        h ^= (tail[1] as u32) << 8;
    }
    if tail_len >= 1 {
        h ^= tail[0] as u32;
        h = h.wrapping_mul(M);
    }
    h ^= h >> 13;
    h = h.wrapping_mul(M);
    h ^= h >> 15;
    Some(h)
}

fn primary_jar_file(version: &ResourceVersion) -> Option<&ResourceFile> {
    let file = version
        .files
        .iter()
        .find(|f| f.primary)
        .or_else(|| version.files.first())?;
    if !file.filename.to_lowercase().ends_with(".jar") || file.url.is_empty() {
        return None;
    }
    Some(file)
}

/// 选 Modrinth 目标版本：仅保留适配当前 MC 版本/加载器且带主 JAR 的版本；
/// 当前装的是正式版时只在正式版里挑，否则在全部版本里挑；取发布日期最新者。
/// 目标与当前相同或发布日期不更新 → None（不降级、不重复提示）。
fn pick_modrinth_target<'a>(
    versions: &'a [ResourceVersion],
    mc_version: &str,
    loader: Option<&str>,
    current_type: &str,
    current_date: &str,
    current_id: &str,
) -> Option<&'a ResourceVersion> {
    let releases_only = current_type == "release";
    let mut best: Option<&ResourceVersion> = None;
    for version in versions {
        if !version.game_versions.iter().any(|g| g == mc_version) {
            continue;
        }
        if let Some(l) = loader {
            if !version.loaders.iter().any(|x| x == l) {
                continue;
            }
        }
        if primary_jar_file(version).is_none() {
            continue;
        }
        if releases_only && version.version_type.as_deref() != Some("release") {
            continue;
        }
        let date = version.date_published.as_deref().unwrap_or("");
        if date.is_empty() {
            continue;
        }
        let better = match best {
            None => true,
            Some(b) => date > b.date_published.as_deref().unwrap_or(""),
        };
        if better {
            best = Some(version);
        }
    }
    let target = best?;
    if target.id == current_id {
        return None;
    }
    if !current_date.is_empty() && target.date_published.as_deref().unwrap_or("") <= current_date {
        return None;
    }
    Some(target)
}

/// 补装前置时选最新可用版本：优先正式版，没有正式版再退回全部版本。
fn pick_latest_modrinth_release<'a>(
    versions: &'a [ResourceVersion],
    mc_version: &str,
    loader: Option<&str>,
) -> Option<&'a ResourceVersion> {
    let compatible: Vec<&ResourceVersion> = versions
        .iter()
        .filter(|v| v.game_versions.iter().any(|g| g == mc_version))
        .filter(|v| match loader {
            Some(l) => v.loaders.iter().any(|x| x == l),
            None => true,
        })
        .filter(|v| primary_jar_file(v).is_some())
        .collect();
    if compatible.is_empty() {
        return None;
    }
    let releases: Vec<&ResourceVersion> = compatible
        .iter()
        .copied()
        .filter(|v| v.version_type.as_deref() == Some("release"))
        .collect();
    let pool = if releases.is_empty() {
        compatible
    } else {
        releases
    };
    pool.into_iter().max_by(|a, b| {
        a.date_published
            .as_deref()
            .unwrap_or("")
            .cmp(b.date_published.as_deref().unwrap_or(""))
    })
}

fn cf_file_loader_matches(file: &CurseForgeFile, loader_name: &str) -> bool {
    file.game_versions
        .iter()
        .any(|g| g.eq_ignore_ascii_case(loader_name))
        || file
            .mod_loader
            .as_deref()
            .map(|m| m.eq_ignore_ascii_case(loader_name))
            .unwrap_or(false)
}

/// 选 CurseForge 目标文件：规则同 Modrinth（当前正式版只在正式版里挑）。
fn pick_curseforge_target<'a>(
    files: &'a [CurseForgeFile],
    mc_version: &str,
    loader_name: Option<&str>,
    current_release_type: &str,
    current_date: &str,
    current_id: u64,
) -> Option<&'a CurseForgeFile> {
    let mut candidates: Vec<&CurseForgeFile> = files
        .iter()
        .filter(|f| f.id != 0 && f.file_name.to_lowercase().ends_with(".jar"))
        .filter(|f| f.file_date.as_deref().map(|d| !d.is_empty()).unwrap_or(false))
        .filter(|f| f.game_versions.iter().any(|g| g == mc_version))
        .filter(|f| match loader_name {
            Some(name) => cf_file_loader_matches(f, name),
            None => true,
        })
        .collect();
    if candidates.is_empty() {
        return None;
    }
    if current_release_type == "release" {
        let releases: Vec<&CurseForgeFile> = candidates
            .iter()
            .copied()
            .filter(|f| f.release_type == "release")
            .collect();
        if !releases.is_empty() {
            candidates = releases;
        }
    }
    let target = candidates.into_iter().max_by(|a, b| {
        let da = a.file_date.as_deref().unwrap_or("");
        let db = b.file_date.as_deref().unwrap_or("");
        da.cmp(db).then(a.id.cmp(&b.id))
    })?;
    if target.id == current_id {
        return None;
    }
    if !current_date.is_empty() && target.file_date.as_deref().unwrap_or("") <= current_date {
        return None;
    }
    Some(target)
}

#[derive(Debug, Clone)]
struct CurseForgeMatch {
    mod_id: u64,
    file_id: u64,
    release_type: String,
    file_date: String,
}

/// CurseForge 官方指纹反查：自建代理优先（免 Key），官方端点（需 Key）兜底。
async fn curseforge_fingerprint_lookup(
    client: &reqwest::Client,
    cf_key: Option<&str>,
    fingerprints: &[u64],
) -> Result<HashMap<u64, CurseForgeMatch>, String> {
    let body = serde_json::json!({ "fingerprints": fingerprints });
    let endpoints: Vec<(String, bool)> = vec![
        (format!("{CF_PROXY_BASE}/v1/fingerprints/432"), false),
        (
            "https://api.curseforge.com/v1/fingerprints/432".to_string(),
            true,
        ),
    ];
    let mut last_error = String::new();
    for (endpoint, needs_key) in &endpoints {
        let mut request = client
            .post(endpoint)
            .header("User-Agent", launcher_user_agent())
            .json(&body);
        if *needs_key {
            match cf_key {
                Some(key) => request = request.header("x-api-key", key),
                None => {
                    if last_error.is_empty() {
                        last_error =
                            "未配置 CurseForge API Key。请在设置中添加你有权使用的 Key。".into();
                    }
                    continue;
                }
            }
        }
        match request.send().await {
            Ok(resp) if resp.status().is_success() => {
                match resp.json::<serde_json::Value>().await {
                    Ok(value) => {
                        let mut out = HashMap::new();
                        let items = value
                            .get("data")
                            .and_then(|d| d.get("exactMatches"))
                            .and_then(|v| v.as_array());
                        for item in items.into_iter().flatten() {
                            let mod_id = item.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
                            let Some(file) = item.get("file") else { continue };
                            let fp = file
                                .get("fileFingerprint")
                                .and_then(|v| v.as_u64())
                                .unwrap_or(0);
                            let file_id = file.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
                            if mod_id == 0 || file_id == 0 || fp == 0 {
                                continue;
                            }
                            out.insert(
                                fp,
                                CurseForgeMatch {
                                    mod_id,
                                    file_id,
                                    release_type: match file
                                        .get("releaseType")
                                        .and_then(|v| v.as_u64())
                                        .unwrap_or(0)
                                    {
                                        1 => "release",
                                        2 => "beta",
                                        3 => "alpha",
                                        _ => "unknown",
                                    }
                                    .into(),
                                    file_date: file
                                        .get("fileDate")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or_default()
                                        .to_string(),
                                },
                            );
                        }
                        return Ok(out);
                    }
                    Err(e) => last_error = e.to_string(),
                }
            }
            Ok(resp) => last_error = format!("HTTP {}", resp.status().as_u16()),
            Err(e) => last_error = e.to_string(),
        }
    }
    Err(format!("CurseForge 指纹查询失败：{last_error}"))
}

/// 批量取 CurseForge 项目名（POST /v1/mods），失败返回空表（标题回退为文件名）。
async fn fetch_curseforge_mod_names(
    client: &reqwest::Client,
    cf_key: Option<&str>,
    ids: &[u64],
) -> HashMap<u64, String> {
    let mut out = HashMap::new();
    if ids.is_empty() {
        return out;
    }
    let body = serde_json::json!({ "modIds": ids });
    let endpoints: Vec<(String, bool)> = vec![
        (format!("{CF_PROXY_BASE}/v1/mods"), false),
        ("https://api.curseforge.com/v1/mods".to_string(), true),
    ];
    for (endpoint, needs_key) in &endpoints {
        let mut request = client
            .post(endpoint)
            .header("User-Agent", launcher_user_agent())
            .json(&body);
        if *needs_key {
            let Some(key) = cf_key else { continue };
            request = request.header("x-api-key", key);
        }
        let Ok(resp) = request.send().await else { continue };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(value) = resp.json::<serde_json::Value>().await else {
            continue;
        };
        if let Some(items) = value.get("data").and_then(|v| v.as_array()) {
            for item in items {
                if let (Some(id), Some(name)) = (
                    item.get("id").and_then(|v| v.as_u64()),
                    item.get("name").and_then(|v| v.as_str()),
                ) {
                    out.insert(id, name.to_string());
                }
            }
        }
        if !out.is_empty() {
            break;
        }
    }
    out
}

fn launch_status_is_running(state: &tauri::State<'_, LaunchState>, instance_id: &str) -> bool {
    state
        .status
        .lock()
        .ok()
        .and_then(|map| map.get(instance_id).cloned())
        .map(|value| value == "running")
        .unwrap_or(false)
}

/// 校验 `name` 是 mods 目录顶层的安全文件名并返回规范化路径（拒绝 ../ 与目录外链接）。
fn safe_mod_path(mods_dir: &Path, name: &str) -> Option<PathBuf> {
    if name.is_empty() || name.contains(['/', '\\']) || name == "." || name == ".." {
        return None;
    }
    let dir = fs::canonicalize(mods_dir).ok()?;
    let target = dir.join(name);
    let canonical = fs::canonicalize(&target).ok()?;
    if !canonical.starts_with(&dir) {
        return None;
    }
    Some(canonical)
}

/// 备份待替换的旧文件与同名目标文件到 `mods/backup/mod-upgrade-<stamp>/`。
fn backup_upgrade_files(
    mods_dir: &Path,
    old_names: &[String],
    new_name: &str,
) -> Result<PathBuf, String> {
    let stamp = chrono_like_stamp();
    let mut backup_dir = mods_dir.join("backup").join(format!("mod-upgrade-{stamp}"));
    let mut seq = 1;
    while backup_dir.exists() {
        seq += 1;
        backup_dir = mods_dir
            .join("backup")
            .join(format!("mod-upgrade-{stamp}-{seq}"));
    }
    fs::create_dir_all(&backup_dir).map_err(|e| format!("创建备份目录失败：{e}"))?;
    let mut copied = false;
    let mut fail = None;
    for name in old_names {
        let src = mods_dir.join(name);
        if src.is_file() {
            if let Err(e) = fs::copy(&src, backup_dir.join(name)) {
                fail = Some(format!("备份 {name} 失败：{e}"));
                break;
            }
            copied = true;
        }
    }
    if fail.is_none() && !old_names.iter().any(|n| n == new_name) {
        let target = mods_dir.join(new_name);
        if target.is_file() {
            if let Err(e) = fs::copy(&target, backup_dir.join(new_name)) {
                fail = Some(format!("备份 {new_name} 失败：{e}"));
            } else {
                copied = true;
            }
        }
    }
    if let Some(message) = fail {
        let _ = fs::remove_dir_all(&backup_dir);
        return Err(message);
    }
    if !copied {
        let _ = fs::remove_dir_all(&backup_dir);
        return Err("没有可备份的旧文件".into());
    }
    Ok(backup_dir)
}

/// 升级成功后移除旧版本文件（保留新目标本身），返回未能删除的文件说明。
fn remove_old_mod_files(mods_dir: &Path, old_names: &[String], keep_name: &str) -> Vec<String> {
    let mut warnings = Vec::new();
    for name in old_names {
        if name == keep_name {
            continue;
        }
        let path = mods_dir.join(name);
        if path.is_file() {
            if let Err(e) = fs::remove_file(&path) {
                warnings.push(format!("旧文件 {name} 删除失败：{e}"));
            }
        }
    }
    warnings
}

fn now_unix_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 是否为 mods 目录顶层的合法模组文件名（`.jar` / `.jar.disabled`）。
fn is_mod_file_name(name: &str) -> bool {
    if name.is_empty() || name.contains(['/', '\\']) || name == "." || name == ".." {
        return false;
    }
    let lower = name.to_lowercase();
    lower.ends_with(".jar") || lower.ends_with(".jar.disabled")
}

/// 校验 `name` 是 `dir` 顶层的安全文件名并返回路径；目标尚不存在时也允许。
/// 已存在的文件/目录会规范化并确认仍位于 `dir` 内（防止符号链接逃逸）。
fn safe_child_path(dir: &Path, name: &str) -> Option<PathBuf> {
    if name.is_empty() || name.contains(['/', '\\']) || name == "." || name == ".." {
        return None;
    }
    let base = fs::canonicalize(dir).ok()?;
    let target = base.join(name);
    if target.exists() {
        let canonical = fs::canonicalize(&target).ok()?;
        if !canonical.starts_with(&base) {
            return None;
        }
        Some(canonical)
    } else {
        Some(target)
    }
}

fn write_upgrade_manifest(backup_dir: &Path, manifest: &ModUpgradeManifest) -> Result<(), String> {
    let text = serde_json::to_string_pretty(manifest)
        .map_err(|e| format!("序列化升级清单失败：{e}"))?;
    fs::write(backup_dir.join(MOD_BACKUP_MANIFEST), text)
        .map_err(|e| format!("写入升级清单失败：{e}"))
}

fn read_upgrade_manifest(backup_dir: &Path) -> Option<ModUpgradeManifest> {
    let text = fs::read_to_string(backup_dir.join(MOD_BACKUP_MANIFEST)).ok()?;
    serde_json::from_str(&text).ok()
}

/// 备份目录内的实际模组文件（排除清单等辅助文件）。
fn backup_dir_files(backup_dir: &Path) -> Vec<String> {
    let mut files = Vec::new();
    let Ok(entries) = fs::read_dir(backup_dir) else {
        return files;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        if name == MOD_BACKUP_MANIFEST || !is_mod_file_name(&name) {
            continue;
        }
        files.push(name);
    }
    files.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
    files
}

/// 从文件名提取稳定家族前缀（去掉版本数字与分隔符），用于旧备份无清单时配对当前文件。
fn mod_file_family(name: &str) -> Option<String> {
    let lower = name.to_lowercase();
    let base = lower.strip_suffix(".disabled").unwrap_or(&lower);
    let stem = base.strip_suffix(".jar").unwrap_or(base);
    let stem = stem.rsplit("] ").next().unwrap_or(stem).trim();
    let mut prefix = String::new();
    for ch in stem.chars() {
        if ch.is_ascii_digit() {
            break;
        }
        prefix.push(ch);
    }
    let key: String = prefix
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    if key.chars().count() >= 3 {
        Some(key)
    } else {
        None
    }
}

/// 推断旧备份目录对应的当前 mods 文件：优先按 jar 内 modId 匹配，退化为文件名家族前缀。
fn infer_counterpart_files(mods_dir: &Path, backup_dir: &Path, old_files: &[String]) -> Vec<String> {
    let mut old_ids: HashSet<String> = HashSet::new();
    let mut old_families: HashSet<String> = HashSet::new();
    for name in old_files {
        let Some(path) = safe_child_path(backup_dir, name) else {
            continue;
        };
        if !path.is_file() {
            continue;
        }
        let (mod_id, _title) = crate::content::mod_identity(&path);
        if let Some(id) = mod_id {
            let id = id.trim().to_lowercase();
            if !id.is_empty() {
                old_ids.insert(id);
            }
        }
        if let Some(family) = mod_file_family(name) {
            old_families.insert(family);
        }
    }
    if old_ids.is_empty() && old_families.is_empty() {
        return Vec::new();
    }
    let mut matches = Vec::new();
    for file in list_installed_mod_files(mods_dir) {
        if old_files.iter().any(|old| old == &file.name) {
            continue;
        }
        let (mod_id, _title) = crate::content::mod_identity(&file.path);
        let id_match = mod_id
            .map(|id| old_ids.contains(&id.trim().to_lowercase()))
            .unwrap_or(false);
        let family_match = mod_file_family(&file.name)
            .map(|family| {
                old_families.iter().any(|old_family| {
                    old_family == &family
                        || (family.len() >= 6
                            && old_family.len() >= 6
                            && (family.starts_with(old_family.as_str())
                                || old_family.starts_with(family.as_str())))
                })
            })
            .unwrap_or(false);
        if id_match || family_match {
            matches.push(file.name);
        }
    }
    matches.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
    matches.dedup();
    matches
}

fn parse_backup_stamp(id: &str) -> i64 {
    id.strip_prefix("mod-upgrade-")
        .and_then(|rest| rest.split('-').next())
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0)
}

fn describe_mod_backup(mods_dir: &Path, backup_dir: &Path, id: &str) -> ModBackupInfo {
    let actual = backup_dir_files(backup_dir);
    let manifest = read_upgrade_manifest(backup_dir);
    let legacy = manifest.is_none();
    let (created_at, old_files, new_files, added_dependencies, rolled_back) = match manifest {
        Some(m) => {
            let listed_old: Vec<String> = m
                .old_files
                .iter()
                .filter(|n| is_mod_file_name(n) && actual.contains(n))
                .cloned()
                .collect();
            let old_files = if listed_old.is_empty() {
                actual.clone()
            } else {
                listed_old
            };
            let new_files = m
                .new_files
                .into_iter()
                .filter(|n| is_mod_file_name(n))
                .collect();
            let added_dependencies = m
                .added_dependencies
                .into_iter()
                .filter(|n| is_mod_file_name(n))
                .collect();
            (
                if m.created_at > 0 {
                    m.created_at
                } else {
                    parse_backup_stamp(id)
                },
                old_files,
                new_files,
                added_dependencies,
                m.rolled_back,
            )
        }
        None => {
            let new_files = infer_counterpart_files(mods_dir, backup_dir, &actual);
            (
                parse_backup_stamp(id),
                actual.clone(),
                new_files,
                Vec::new(),
                false,
            )
        }
    };
    let total_bytes = actual
        .iter()
        .filter_map(|name| fs::metadata(backup_dir.join(name)).ok().map(|m| m.len()))
        .sum();
    ModBackupInfo {
        id: id.to_string(),
        created_at,
        legacy,
        rolled_back,
        old_files,
        new_files,
        added_dependencies,
        total_bytes,
    }
}

fn list_mod_backups(mods_dir: &Path) -> Vec<ModBackupInfo> {
    let backup_root = mods_dir.join("backup");
    let Ok(entries) = fs::read_dir(&backup_root) else {
        return Vec::new();
    };
    let Some(root_canonical) = fs::canonicalize(&backup_root).ok() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(id) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        if !id.starts_with("mod-upgrade-") {
            continue;
        }
        let Some(canonical) = fs::canonicalize(&path).ok() else {
            continue;
        };
        if !canonical.starts_with(&root_canonical) || !canonical.is_dir() {
            continue;
        }
        let info = describe_mod_backup(mods_dir, &canonical, &id);
        if info.old_files.is_empty() && info.new_files.is_empty() {
            continue;
        }
        out.push(info);
    }
    out.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| b.id.cmp(&a.id))
    });
    out
}

/// 回退模组升级：恢复备份中的旧文件到 mods/，并移除对应的新版本文件。
/// 同一模组连续升级多次时按备份时间从新到旧回退，最终落到最早选中的版本。
fn mod_rollback_core(
    mods_dir: &Path,
    backup_ids: &[String],
) -> Result<ModRollbackResult, String> {
    if backup_ids.is_empty() {
        return Err("未选择要回退的备份".into());
    }
    let backup_root = mods_dir.join("backup");
    let root_canonical =
        fs::canonicalize(&backup_root).map_err(|_| "备份目录不存在".to_string())?;
    let mut entries: Vec<(String, PathBuf, ModBackupInfo)> = Vec::new();
    for id in backup_ids {
        if !id.starts_with("mod-upgrade-") || id.contains(['/', '\\']) || id == "." || id == ".." {
            return Err(format!("备份名称无效：{id}"));
        }
        let dir = backup_root.join(id);
        let Some(canonical) = fs::canonicalize(&dir).ok().filter(|p| p.is_dir()) else {
            return Err(format!("备份不存在：{id}"));
        };
        if !canonical.starts_with(&root_canonical) {
            return Err(format!("备份名称无效：{id}"));
        }
        let info = describe_mod_backup(mods_dir, &canonical, id);
        entries.push((id.clone(), canonical, info));
    }
    entries.sort_by(|a, b| {
        b.2.created_at
            .cmp(&a.2.created_at)
            .then_with(|| b.0.cmp(&a.0))
    });

    let mut restored: Vec<String> = Vec::new();
    let mut removed: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    for (id, dir, info) in entries {
        let old_files = &info.old_files;
        let mut candidates = info.new_files.clone();
        for name in infer_counterpart_files(mods_dir, &dir, old_files) {
            if !candidates.contains(&name) {
                candidates.push(name);
            }
        }
        for name in candidates {
            if old_files.contains(&name) {
                continue;
            }
            let Some(target) = safe_child_path(mods_dir, &name) else {
                warnings.push(format!("跳过无效文件名：{name}"));
                continue;
            };
            if target.is_file() {
                match fs::remove_file(&target) {
                    Ok(()) => {
                        if !removed.contains(&name) {
                            removed.push(name);
                        }
                    }
                    Err(e) => warnings.push(format!("移除 {name} 失败：{e}")),
                }
            }
        }
        let mut restored_here = 0usize;
        for name in old_files {
            let Some(src) = safe_child_path(&dir, name) else {
                warnings.push(format!("跳过无效备份文件名：{name}"));
                continue;
            };
            if !src.is_file() {
                warnings.push(format!("备份文件缺失：{name}"));
                continue;
            }
            let Some(dst) = safe_child_path(mods_dir, name) else {
                warnings.push(format!("跳过无效文件名：{name}"));
                continue;
            };
            match fs::copy(&src, &dst) {
                Ok(_) => {
                    restored_here += 1;
                    if !restored.contains(name) {
                        restored.push(name.clone());
                    }
                }
                Err(e) => warnings.push(format!("恢复 {name} 失败：{e}")),
            }
        }
        if !info.added_dependencies.is_empty() {
            warnings.push(format!(
                "备份 {id} 升级时自动补齐的前置 {} 已保留，如不需要可手动删除",
                info.added_dependencies.join("、")
            ));
        }
        // 标记为已回退；旧格式备份顺便补写清单，后续仍可识别。
        let mut manifest = read_upgrade_manifest(&dir).unwrap_or_else(|| ModUpgradeManifest {
            version: 1,
            created_at: info.created_at,
            source: "legacy".into(),
            project_id: String::new(),
            old_files: old_files.clone(),
            new_files: info.new_files.clone(),
            added_dependencies: info.added_dependencies.clone(),
            rolled_back: false,
        });
        manifest.old_files = old_files.clone();
        manifest.new_files = info.new_files.clone();
        manifest.added_dependencies = info.added_dependencies.clone();
        manifest.rolled_back = restored_here > 0;
        if let Err(e) = write_upgrade_manifest(&dir, &manifest) {
            warnings.push(format!("更新备份清单 {id} 失败：{e}"));
        }
    }
    Ok(ModRollbackResult {
        restored,
        removed,
        warnings,
    })
}

/// 网络抖动时重试一次（间隔 700ms）：避免单次瞬时失败漏掉某个模组的更新。
async fn retry_once<T, F, Fut>(mut call: F) -> Result<T, String>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, String>>,
{
    match call().await {
        Ok(value) => Ok(value),
        Err(_) => {
            tokio::time::sleep(Duration::from_millis(700)).await;
            call().await
        }
    }
}

/// 文件名启发式（与市场页依赖跳过逻辑一致）：规范化后是否包含项目 slug 或长标题。
fn mod_name_matches_project(file_name: &str, slug: &str, title: &str) -> bool {
    let norm = |value: &str| -> String {
        value
            .to_lowercase()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect()
    };
    let name = norm(file_name);
    let slug_norm = norm(slug);
    let title_norm = norm(title);
    (!slug_norm.is_empty() && slug_norm.len() >= 4 && name.contains(&slug_norm))
        || (title_norm.len() >= 6 && name.contains(&title_norm))
}

/// 检查 mods/ 更新：Modrinth（SHA-512 反查）与 CurseForge（指纹反查）双源。
/// 不依赖 Tauri AppHandle，便于命令行/测试直接调用。
async fn mod_update_check_core(
    client: &reqwest::Client,
    cf_key: Option<&str>,
    mods_dir: &Path,
    mc_version: &str,
    loader_id: &str,
) -> ModUpdateReport {
    let files = list_installed_mod_files(mods_dir);
    let mut report = ModUpdateReport {
        updates: Vec::new(),
        up_to_date: 0,
        not_found: Vec::new(),
        errors: Vec::new(),
    };
    if files.is_empty() {
        return report;
    }
    let loader = modrinth_loader_name(loader_id).map(str::to_string);

    // ---------- Modrinth ----------
    let mut mr_matched: HashMap<String, ModrinthMatch> = HashMap::new();
    let mut mr_failed = false;
    let mut hash_by_name: HashMap<String, String> = HashMap::new();
    let mut hashes: Vec<String> = Vec::new();
    for f in &files {
        if let Some(h) = hex_digest_file(&f.path, true) {
            hashes.push(h.clone());
            hash_by_name.insert(f.name.clone(), h);
        }
    }
    match retry_once(|| modrinth_lookup_by_hashes(client, &hashes)).await {
        Ok(map) => {
            for f in &files {
                let Some(h) = hash_by_name.get(&f.name) else { continue };
                let Some(value) = map.get(h) else { continue };
                let project_id = value
                    .get("project_id")
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .to_string();
                let version_id = value
                    .get("id")
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .to_string();
                if project_id.is_empty() || version_id.is_empty() {
                    continue;
                }
                mr_matched.insert(
                    f.name.clone(),
                    ModrinthMatch {
                        project_id,
                        version_id,
                        version_number: value
                            .get("version_number")
                            .and_then(|x| x.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        version_type: value
                            .get("version_type")
                            .and_then(|x| x.as_str())
                            .unwrap_or("release")
                            .to_string(),
                        date_published: value
                            .get("date_published")
                            .and_then(|x| x.as_str())
                            .unwrap_or_default()
                            .to_string(),
                    },
                );
            }
        }
        Err(e) => {
            mr_failed = true;
            report.errors.push(format!("Modrinth：{e}"));
        }
    }

    if !mr_matched.is_empty() {
        // 按项目分组（重复副本合并）。
        let mut by_project: HashMap<String, Vec<&InstalledModFile>> = HashMap::new();
        for f in &files {
            if let Some(m) = mr_matched.get(&f.name) {
                by_project.entry(m.project_id.clone()).or_default().push(f);
            }
        }
        let installed_projects: std::collections::HashSet<String> =
            by_project.keys().cloned().collect();
        let project_ids: Vec<String> = by_project.keys().cloned().collect();
        let project_infos: HashMap<String, DependencyInfo> = fetch_modrinth_projects(client, &project_ids)
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|p| (p.project_id.clone(), p))
            .collect();

        let ordered: Vec<(String, Vec<&InstalledModFile>)> = by_project.into_iter().collect();
        let mut results = Vec::new();
        for (project_id, _group_files) in &ordered {
            results.push(
                retry_once(|| async {
                    fetch_modrinth_versions(client, project_id, Some(mc_version), loader.as_deref())
                        .await
                })
                .await,
            );
        }
        let mut pending: Vec<ModUpdateEntry> = Vec::new();
        for ((project_id, group_files), fetched) in ordered.into_iter().zip(results.into_iter()) {
            let current = &mr_matched[&group_files[0].name];
            let versions = match fetched {
                Ok(v) => v,
                Err(e) => {
                    report.errors.push(format!("Modrinth {project_id}：{e}"));
                    continue;
                }
            };
            let Some(target) = pick_modrinth_target(
                &versions,
                mc_version,
                loader.as_deref(),
                &current.version_type,
                &current.date_published,
                &current.version_id,
            ) else {
                continue;
            };
            let Some(file) = primary_jar_file(target) else {
                continue;
            };
            let mut deps: Vec<ModUpgradeDep> = Vec::new();
            for d in &target.dependencies {
                if d.dependency_type == "required"
                    && !d.project_id.is_empty()
                    && d.project_id != project_id.as_str()
                    && !installed_projects.contains(&d.project_id)
                {
                    deps.push(ModUpgradeDep {
                        project_id: d.project_id.clone(),
                        title: String::new(),
                    });
                }
            }
            let entry = ModUpdateEntry {
                names: group_files.iter().map(|f| f.name.clone()).collect(),
                enabled: group_files.iter().any(|f| f.enabled),
                source: "modrinth".into(),
                project_id: project_id.clone(),
                title: project_infos
                    .get(&project_id)
                    .map(|p| p.title.clone())
                    .unwrap_or_else(|| file.filename.clone()),
                current_version: current.version_number.clone(),
                latest_version: target.version_number.clone(),
                latest_version_id: target.id.clone(),
                filename: file.filename.clone(),
                size: file.size,
                downloadable: true,
                dependencies: deps,
            };
            pending.push(entry);
        }
        // 补前置信息：取标题，并用文件名启发式剔除本地已安装的前置（哈希未命中时）。
        let mut all_dep_ids: Vec<String> = pending
            .iter()
            .flat_map(|entry| entry.dependencies.iter().map(|d| d.project_id.clone()))
            .collect();
        all_dep_ids.sort();
        all_dep_ids.dedup();
        if !all_dep_ids.is_empty() {
            let dep_infos: HashMap<String, DependencyInfo> = fetch_modrinth_projects(client, &all_dep_ids)
                .await
                .unwrap_or_default()
                .into_iter()
                .map(|p| (p.project_id.clone(), p))
                .collect();
            for entry in &mut pending {
                entry.dependencies.retain(|dep| match dep_infos.get(&dep.project_id) {
                    Some(info) => !files
                        .iter()
                        .any(|f| mod_name_matches_project(&f.name, &info.slug, &info.title)),
                    None => true,
                });
                for dep in &mut entry.dependencies {
                    if let Some(info) = dep_infos.get(&dep.project_id) {
                        dep.title = info.title.clone();
                    }
                }
            }
        }
        report.updates.extend(pending);
    }

    // ---------- CurseForge ----------
    let mut cf_matched: HashMap<String, CurseForgeMatch> = HashMap::new();
    let mut cf_failed = false;
    let mut fp_by_name: HashMap<String, u64> = HashMap::new();
    let mut fingerprints: Vec<u64> = Vec::new();
    for f in &files {
        if let Some(fp) = curseforge_fingerprint_file(&f.path) {
            let fp = fp as u64;
            fingerprints.push(fp);
            fp_by_name.insert(f.name.clone(), fp);
        }
    }
    let cf_loader_type = cf_loader_id(loader_id);
    let cf_loader_label = cf_loader_type
        .and_then(|id| cf_loader_name(id as u64))
        .map(str::to_string);
    if !fingerprints.is_empty() {
        match retry_once(|| curseforge_fingerprint_lookup(client, cf_key, &fingerprints)).await {
            Ok(map) => {
                for f in &files {
                    let Some(fp) = fp_by_name.get(&f.name) else { continue };
                    if let Some(m) = map.get(fp) {
                        cf_matched.insert(f.name.clone(), m.clone());
                    }
                }
            }
            Err(e) => {
                cf_failed = true;
                report.errors.push(format!("CurseForge：{e}"));
            }
        }
    }
    if !cf_matched.is_empty() {
        // 同一文件 Modrinth 已命中则优先 Modrinth 的结论。
        let mut by_mod: HashMap<u64, Vec<&InstalledModFile>> = HashMap::new();
        for f in &files {
            if mr_matched.contains_key(&f.name) {
                continue;
            }
            if let Some(m) = cf_matched.get(&f.name) {
                by_mod.entry(m.mod_id).or_default().push(f);
            }
        }
        if !by_mod.is_empty() {
            let mod_ids: Vec<u64> = by_mod.keys().cloned().collect();
            let names = fetch_curseforge_mod_names(client, cf_key, &mod_ids).await;
            let ordered: Vec<(u64, Vec<&InstalledModFile>)> = by_mod.into_iter().collect();
            let mut results = Vec::new();
            for mod_id in &mod_ids {
                results.push(
                    retry_once(|| async {
                        fetch_curseforge_files(
                            client,
                            cf_key,
                            *mod_id,
                            Some(mc_version),
                            cf_loader_type,
                        )
                        .await
                    })
                    .await,
                );
            }
            for ((mod_id, group_files), fetched) in ordered.into_iter().zip(results.into_iter()) {
                let current = &cf_matched[&group_files[0].name];
                let files_list = match fetched {
                    Ok(v) => v,
                    Err(e) => {
                        report.errors.push(format!("CurseForge {mod_id}：{e}"));
                        continue;
                    }
                };
                let Some(target) = pick_curseforge_target(
                    &files_list,
                    mc_version,
                    cf_loader_label.as_deref(),
                    &current.release_type,
                    &current.file_date,
                    current.file_id,
                ) else {
                    continue;
                };
                let downloadable = target
                    .download_url
                    .as_deref()
                    .and_then(|url| reqwest::Url::parse(url).ok())
                    .map(|url| is_allowed_curseforge_download_url(&url))
                    .unwrap_or(false);
                let title = names
                    .get(&mod_id)
                    .cloned()
                    .unwrap_or_else(|| target.display_name.clone());
                report.updates.push(ModUpdateEntry {
                    names: group_files.iter().map(|f| f.name.clone()).collect(),
                    enabled: group_files.iter().any(|f| f.enabled),
                    source: "curseforge".into(),
                    project_id: mod_id.to_string(),
                    title,
                    current_version: target.display_name.clone(),
                    latest_version: target.display_name.clone(),
                    latest_version_id: target.id.to_string(),
                    filename: target.file_name.clone(),
                    size: target.file_length,
                    downloadable,
                    dependencies: Vec::new(),
                });
            }
        }
    }

    // ---------- 汇总 ----------
    let updated_names: std::collections::HashSet<String> = report
        .updates
        .iter()
        .flat_map(|e| e.names.iter().cloned())
        .collect();
    let mut matched_names: std::collections::HashSet<String> = mr_matched.keys().cloned().collect();
    matched_names.extend(cf_matched.keys().cloned());
    report.up_to_date = matched_names
        .iter()
        .filter(|n| !updated_names.contains(*n))
        .count();
    if !mr_failed || !cf_failed {
        report.not_found = files
            .iter()
            .map(|f| f.name.clone())
            .filter(|n| !matched_names.contains(n))
            .collect();
    }
    report
}

/// 检查实例 mods/ 的更新：Modrinth 与 CurseForge 双源。
///
/// 只读检查（读 jar 算哈希、查源站），不写 mods/，实例运行中也可以检查；
/// 真正替换文件仍由 `instance_mod_upgrade` 要求先关闭游戏。
#[tauri::command]
async fn instance_mod_update_check(
    app: tauri::AppHandle,
    _state: tauri::State<'_, LaunchState>,
    instance_id: String,
) -> Result<ModUpdateReport, String> {
    let instance = read_instances(&app)?
        .into_iter()
        .find(|item| item.id == instance_id)
        .ok_or_else(|| "实例不存在".to_string())?;
    let client = http_client(&app)?;
    let cf_key = curseforge_key(&app).ok();
    let mods_dir = PathBuf::from(&instance.directory).join("mods");
    Ok(mod_update_check_core(
        &client,
        cf_key.as_deref(),
        &mods_dir,
        &instance.minecraft_version,
        &instance.loader,
    )
    .await)
}

/// 下载并透传进度（给核心函数用，无需 AppHandle）。
async fn download_modrinth_with_emit<P>(
    client: &reqwest::Client,
    file: &ResourceFile,
    target: &Path,
    emit: &mut P,
) -> Result<(), String>
where
    P: FnMut(&str, u64, u64) + Send,
{
    let label = file.filename.clone();
    let mut sink = |downloaded: u64, total: u64| emit(&label, downloaded, total);
    download_modrinth_resource_with(client, file, target, &mut sink).await
}

async fn download_curseforge_with_emit<P>(
    client: &reqwest::Client,
    file: &CurseForgeFile,
    target: &Path,
    emit: &mut P,
) -> Result<(), String>
where
    P: FnMut(&str, u64, u64) + Send,
{
    let label = file.file_name.clone();
    let mut sink = |downloaded: u64, total: u64| emit(&label, downloaded, total);
    download_curseforge_resource_with(client, file, target, &mut sink).await
}

/// 升级核心：服务端重新取目标版本 → 备份旧文件 → 下载替换（保留禁用状态）。
/// 不依赖 Tauri AppHandle，便于在临时目录做端到端测试。
async fn mod_upgrade_core<P>(
    client: &reqwest::Client,
    cf_key: Option<&str>,
    mods_dir: &Path,
    mc_version: &str,
    loader_id: &str,
    names: Vec<String>,
    source: String,
    project_id: String,
    version_id: String,
    dependency_ids: Vec<String>,
    emit: &mut P,
) -> Result<ModUpgradeResult, String>
where
    P: FnMut(&str, u64, u64) + Send,
{
    fs::create_dir_all(mods_dir).map_err(|e| format!("无法创建 mods 目录：{e}"))?;
    let mut old_names: Vec<String> = Vec::new();
    for name in &names {
        let Some(path) = safe_mod_path(mods_dir, name) else {
            return Err(format!("文件名无效：{name}"));
        };
        if path.is_file() {
            old_names.push(name.clone());
        }
    }
    if old_names.is_empty() {
        return Err("要升级的模组文件不存在（可能已被移动或删除）".into());
    }
    let disable = old_names
        .iter()
        .all(|n| n.to_lowercase().ends_with(".disabled"));
    let mut installed: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let backup_dir: PathBuf;

    match source.as_str() {
        "modrinth" => {
            let version = fetch_modrinth_version(client, &version_id).await?;
            let file = primary_jar_file(&version)
                .ok_or_else(|| "目标版本没有可用的 JAR 文件".to_string())?
                .clone();
            let filename = safe_filename(&file.filename).ok_or_else(|| "文件名无效".to_string())?;
            if !filename.to_lowercase().ends_with(".jar") {
                return Err("目标文件不是 JAR".into());
            }
            let new_name = if disable {
                format!("{filename}.disabled")
            } else {
                filename.clone()
            };
            backup_dir = backup_upgrade_files(mods_dir, &old_names, &new_name)?;
            let mut manifest = ModUpgradeManifest {
                version: 1,
                created_at: now_unix_seconds(),
                source: source.clone(),
                project_id: project_id.clone(),
                old_files: old_names.clone(),
                new_files: vec![new_name.clone()],
                added_dependencies: Vec::new(),
                rolled_back: false,
            };
            if let Err(e) = write_upgrade_manifest(&backup_dir, &manifest) {
                warnings.push(format!("升级清单写入失败：{e}"));
            }
            let target = mods_dir.join(&new_name);
            download_modrinth_with_emit(client, &file, &target, emit).await?;
            warnings.extend(remove_old_mod_files(mods_dir, &old_names, &new_name));
            installed.push(new_name);

            // 自动补齐缺失的必需前置（仅 Modrinth 来源）。
            let mut added_dependencies: Vec<String> = Vec::new();
            let loader = modrinth_loader_name(loader_id).map(str::to_string);
            for dep_id in &dependency_ids {
                let fetched = match fetch_modrinth_versions(
                    client,
                    dep_id,
                    Some(mc_version),
                    loader.as_deref(),
                )
                .await
                {
                    Ok(v) => v,
                    Err(e) => {
                        warnings.push(format!("前置 {dep_id} 获取失败：{e}"));
                        continue;
                    }
                };
                let Some(dep_version) =
                    pick_latest_modrinth_release(&fetched, mc_version, loader.as_deref())
                else {
                    warnings.push(format!("前置 {dep_id} 没有适配当前版本的可用文件"));
                    continue;
                };
                let Some(dep_file) = primary_jar_file(dep_version) else {
                    continue;
                };
                let Some(dep_filename) = safe_filename(&dep_file.filename) else {
                    continue;
                };
                if !dep_filename.to_lowercase().ends_with(".jar") {
                    continue;
                }
                let exists = mods_dir.join(&dep_filename).exists()
                    || mods_dir
                        .join(format!("{dep_filename}.disabled"))
                        .exists()
                    || old_names
                        .iter()
                        .any(|n| n.trim_end_matches(".disabled") == dep_filename);
                if exists {
                    continue;
                }
                let dep_target = mods_dir.join(&dep_filename);
                match download_modrinth_with_emit(client, dep_file, &dep_target, emit).await {
                    Ok(()) => {
                        added_dependencies.push(dep_filename.clone());
                        installed.push(dep_filename);
                    }
                    Err(e) => warnings.push(format!("前置 {} 安装失败：{e}", dep_file.filename)),
                }
            }
            if !added_dependencies.is_empty() {
                manifest.added_dependencies = added_dependencies;
                if let Err(e) = write_upgrade_manifest(&backup_dir, &manifest) {
                    warnings.push(format!("升级清单更新失败：{e}"));
                }
            }
        }
        "curseforge" => {
            let mod_id: u64 = project_id
                .parse()
                .map_err(|_| "CurseForge 项目 ID 无效".to_string())?;
            let file_id: u64 = version_id
                .parse()
                .map_err(|_| "CurseForge 文件 ID 无效".to_string())?;
            let file = fetch_curseforge_file(client, cf_key, mod_id, file_id).await?;
            let filename = safe_filename(&file.file_name).ok_or_else(|| "文件名无效".to_string())?;
            if !filename.to_lowercase().ends_with(".jar") {
                return Err("目标文件不是 JAR".into());
            }
            let url = file
                .download_url
                .as_deref()
                .ok_or_else(|| "该文件没有可用的官方直链".to_string())?;
            let parsed = reqwest::Url::parse(url).map_err(|_| "下载地址无效".to_string())?;
            if !is_allowed_curseforge_download_url(&parsed) {
                return Err("下载地址不是受支持的 CurseForge HTTPS 来源".into());
            }
            let new_name = if disable {
                format!("{filename}.disabled")
            } else {
                filename.clone()
            };
            backup_dir = backup_upgrade_files(mods_dir, &old_names, &new_name)?;
            let manifest = ModUpgradeManifest {
                version: 1,
                created_at: now_unix_seconds(),
                source: source.clone(),
                project_id: project_id.clone(),
                old_files: old_names.clone(),
                new_files: vec![new_name.clone()],
                added_dependencies: Vec::new(),
                rolled_back: false,
            };
            if let Err(e) = write_upgrade_manifest(&backup_dir, &manifest) {
                warnings.push(format!("升级清单写入失败：{e}"));
            }
            let target = mods_dir.join(&new_name);
            download_curseforge_with_emit(client, &file, &target, emit).await?;
            warnings.extend(remove_old_mod_files(mods_dir, &old_names, &new_name));
            installed.push(new_name);
        }
        _ => return Err("未知的模组来源".into()),
    }

    Ok(ModUpgradeResult {
        installed,
        backup_dir: Some(backup_dir.display().to_string()),
        warnings,
    })
}

/// 升级一个模组：服务端重新取目标版本 → 备份旧文件 → 下载替换（保留禁用状态）。
#[tauri::command]
async fn instance_mod_upgrade(
    app: tauri::AppHandle,
    state: tauri::State<'_, LaunchState>,
    instance_id: String,
    names: Vec<String>,
    source: String,
    project_id: String,
    version_id: String,
    dependency_ids: Vec<String>,
) -> Result<ModUpgradeResult, String> {
    ensure_download_allowed()?;
    if launch_status_is_running(&state, &instance_id) {
        return Err("实例正在运行，请先关闭游戏再升级模组".into());
    }
    let instance = read_instances(&app)?
        .into_iter()
        .find(|item| item.id == instance_id)
        .ok_or_else(|| "实例不存在".to_string())?;
    let mods_dir = PathBuf::from(&instance.directory).join("mods");
    let client = resource_client(&app)?;
    let cf_key = curseforge_key(&app).ok();
    let mut emit = |label: &str, downloaded: u64, total: u64| {
        emit_resource_progress(&app, label, downloaded, total);
    };
    mod_upgrade_core(
        &client,
        cf_key.as_deref(),
        &mods_dir,
        &instance.minecraft_version,
        &instance.loader,
        names,
        source,
        project_id,
        version_id,
        dependency_ids,
        &mut emit,
    )
    .await
}

/// 列出实例 mods/backup/mod-upgrade-* 升级备份（只读，运行中也可查看）。
#[tauri::command]
fn instance_mod_backups(
    app: tauri::AppHandle,
    instance_id: String,
) -> Result<Vec<ModBackupInfo>, String> {
    let instance = read_instances(&app)?
        .into_iter()
        .find(|item| item.id == instance_id)
        .ok_or_else(|| "实例不存在".to_string())?;
    let mods_dir = PathBuf::from(&instance.directory).join("mods");
    Ok(list_mod_backups(&mods_dir))
}

/// 回退到选中的升级备份：恢复旧版本文件并移除对应的新版本文件。
#[tauri::command]
fn instance_mod_rollback(
    app: tauri::AppHandle,
    state: tauri::State<'_, LaunchState>,
    instance_id: String,
    backup_ids: Vec<String>,
) -> Result<ModRollbackResult, String> {
    if launch_status_is_running(&state, &instance_id) {
        return Err("实例正在运行，请先关闭游戏再回退模组".into());
    }
    let instance = read_instances(&app)?
        .into_iter()
        .find(|item| item.id == instance_id)
        .ok_or_else(|| "实例不存在".to_string())?;
    let mods_dir = PathBuf::from(&instance.directory).join("mods");
    mod_rollback_core(&mods_dir, &backup_ids)
}

struct ModrinthMatch {
    project_id: String,
    version_id: String,
    version_number: String,
    version_type: String,
    date_published: String,
}

#[derive(Debug, Serialize)]
struct ProxyTest {
    ok: bool,
    status: u16,
    latency_ms: u64,
    message: String,
}

#[tauri::command]
fn get_settings(app: tauri::AppHandle) -> AppSettings {
    let mut settings = read_settings(&app);
    // ai_key 的加密串不提供给前端；AI 卡片走 ai_get_settings。
    settings.ai_key = String::new();
    settings
}

fn migrate_data_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if !from.exists() {
        return Ok(());
    }
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    if to.exists() {
        return Ok(());
    }
    fs::copy(from, to).map(|_| ())
}

fn migrate_data_subdir(from: &Path, to: &Path) -> std::io::Result<u32> {
    if !from.is_dir() {
        return Ok(0);
    }
    let mut copied = 0u32;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copied += migrate_data_subdir(&entry.path(), &target)?;
        } else if !target.exists() {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(entry.path(), &target)?;
            copied += 1;
        }
    }
    Ok(copied)
}

/// 下载源白名单：official/bmclapi/auto + custom:<base>。
/// 旧实现会把 custom:<base> 静默重置成 official（导致自定义镜像失效）。
fn normalize_download_source(value: &str) -> String {
    let trimmed = value.trim();
    match trimmed {
        "bmclapi" | "auto" | "official" => trimmed.to_string(),
        other => {
            if other.starts_with("custom:") && other["custom:".len()..].trim().is_empty() {
                "official".into()
            } else if other.starts_with("custom:") {
                other.to_string()
            } else {
                "official".into()
            }
        }
    }
}

fn normalize_pipeline(value: &str) -> String {
    match value.trim() {
        "compat" => "compat".into(),
        _ => "native".into(),
    }
}

fn normalize_jvm_gc(value: &str) -> String {
    match value.trim() {
        "zgc" => "zgc".into(),
        "off" => "off".into(),
        _ => "g1".into(),
    }
}

/// 主题白名单：dark/light/system；空值与未知值回落 dark（旧配置兼容）。
fn normalize_ui_theme(value: &str) -> String {
    match value.trim() {
        "light" => "light".into(),
        "system" => "system".into(),
        _ => "dark".into(),
    }
}

#[tauri::command]
fn save_settings(app: tauri::AppHandle, settings: AppSettings) -> Result<(), String> {
    let proxy = normalized_proxy(&settings.proxy)?;
    let previous_dir = data_dir(&app)?;
    let next = AppSettings {
        proxy,
        sakura_enabled: settings.sakura_enabled,
        shared_game_dir: settings.shared_game_dir.trim().to_string(),
        download_source: normalize_download_source(&settings.download_source),
        ms_client_id: settings.ms_client_id.trim().to_string(),
        active_account: settings.active_account,
        mp_peers: settings.mp_peers.trim().to_string(),
        instances_dir: settings.instances_dir.trim().to_string(),
        data_dir: settings.data_dir.trim().to_string(),
        sakura_source: settings.sakura_source.trim().to_string(),
        ai_enabled: settings.ai_enabled,
        ai_base_url: settings.ai_base_url.trim().trim_end_matches('/').to_string(),
        ai_model: settings.ai_model.trim().to_string(),
        ai_key: settings.ai_key,
        ai_name: settings.ai_name.trim().to_string(),
        launch_pipeline: normalize_pipeline(&settings.launch_pipeline),
        jvm_optimize: settings.jvm_optimize,
        jvm_gc: normalize_jvm_gc(&settings.jvm_gc),
        extra_jvm_args: settings.extra_jvm_args.trim().to_string(),
        extra_game_args: settings.extra_game_args.trim().to_string(),
        window_width: settings.window_width.clamp(100, 7680),
        window_height: settings.window_height.clamp(100, 4320),
        window_fullscreen: settings.window_fullscreen,
        ui_theme: normalize_ui_theme(&settings.ui_theme),
        world_backup_enabled: settings.world_backup_enabled,
        world_backup_keep: settings.world_backup_keep.clamp(1, 50),
        world_backup_max_mb: settings.world_backup_max_mb.clamp(16, 262_144),
        world_rollback_auto: settings.world_rollback_auto,
        runtime_mode: runtime::runtime_mode_value(runtime::normalize_runtime_mode(
            &settings.runtime_mode,
        ))
        .to_string(),
    };
    // 先把带新 data_dir 指针的引导配置写回默认位置，使 data_dir() 立即
    // 指向新目录；然后把旧目录里的数据复制过去（保留原件作备份）。
    write_settings(&app, &next)?;
    let target_dir = data_dir(&app)?;
    if target_dir != previous_dir {
        let mut report = Vec::new();
        for name in ["accounts.json", "instances.json", "sakura.img", "sakura.meta"] {
            match migrate_data_file(&previous_dir.join(name), &target_dir.join(name)) {
                Ok(()) => report.push(name.to_string()),
                Err(error) => report.push(format!("{name} 失败：{error}")),
            }
        }
        for dir in ["authlib", "easytier"] {
            match migrate_data_subdir(&previous_dir.join(dir), &target_dir.join(dir)) {
                Ok(count) if count > 0 => report.push(format!("{dir}/ {count} 个文件")),
                Ok(_) => {}
                Err(error) => report.push(format!("{dir}/ 失败：{error}")),
            }
        }
        // 引导配置也要落在新目录，read_settings 才能读到完整设置。
        write_settings(&app, &next)?;
        let _ = report;
    }
    Ok(())
}

#[tauri::command]
async fn test_proxy(proxy: String) -> Result<ProxyTest, String> {
    let client = build_client(&proxy)?;
    let started = Instant::now();
    match client.get("https://api.github.com/zen").send().await {
        Ok(response) => {
            let status = response.status().as_u16();
            Ok(ProxyTest {
                ok: response.status().is_success(),
                status,
                latency_ms: started.elapsed().as_millis() as u64,
                message: if response.status().is_success() {
                    "连接正常".into()
                } else {
                    "已连接代理，但目标返回错误状态".into()
                },
            })
        }
        Err(_) => Ok(ProxyTest {
            ok: false,
            status: 0,
            latency_ms: started.elapsed().as_millis() as u64,
            message: "连接失败，请检查代理地址和端口".into(),
        }),
    }
}

#[derive(Debug, Serialize)]
struct SakuraBackground {
    data_url: String,
    cached: bool,
}

fn allowed_image_type(value: &str) -> bool {
    matches!(value, "image/jpeg" | "image/png" | "image/webp")
}

#[tauri::command]
async fn fetch_sakura_background(
    app: tauri::AppHandle,
    refresh: Option<bool>,
) -> Result<SakuraBackground, String> {
    if !read_settings(&app).sakura_enabled {
        return Err("樱花主题未开启".into());
    }
    let dir = data_dir(&app)?;
    let cache_path = dir.join("sakura.img");
    let meta_path = dir.join("sakura.meta");
    if !refresh.unwrap_or(false) && cache_path.exists() {
        let fresh = fs::metadata(&meta_path)
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|time| time.elapsed().ok())
            .map(|age| age < Duration::from_secs(6 * 60 * 60))
            .unwrap_or(false);
        if fresh {
            let content_type = fs::read_to_string(&meta_path)
                .unwrap_or_default()
                .trim()
                .to_string();
            if allowed_image_type(&content_type) {
                let bytes = fs::read(&cache_path).map_err(|e| e.to_string())?;
                return Ok(SakuraBackground {
                    data_url: format!(
                        "data:{content_type};base64,{}",
                        base64::engine::general_purpose::STANDARD.encode(&bytes)
                    ),
                    cached: true,
                });
            }
        }
    }
    // 默认随机图接口（dmoe.cc）；设置页可替换为自己的来源。
    // 随机图接口不受本项目控制：返回内容无法预览，请求也会把本机 IP
    // 暴露给该第三方服务，因此设置页提供风险提示并允许随时关闭。
    let configured = read_settings(&app).sakura_source;
    // 默认源池（全部 https，2026-11-05 实测可用）：每次随机从其中一个开始，
    // 单源失败自动换下一个；设置页配置了自定义来源则只用自定义来源。
    const DEFAULT_SOURCES: [&str; 3] = [
        "https://www.dmoe.cc/random.php",
        "https://api.paugram.com/wallpaper/",
        "https://t.alcy.cc/ycy",
    ];
    let candidates: Vec<String> = if configured.trim().is_empty() {
        let start = (unix_now() as usize) % DEFAULT_SOURCES.len();
        (0..DEFAULT_SOURCES.len())
            .map(|offset| DEFAULT_SOURCES[(start + offset) % DEFAULT_SOURCES.len()].to_string())
            .collect()
    } else {
        vec![configured.trim().to_string()]
    };
    let client = http_client(&app)?;
    let mut last_error = String::new();
    for source in &candidates {
        let parsed = match reqwest::Url::parse(source) {
            Ok(parsed) if parsed.scheme() == "https" && !parsed.host_str().unwrap_or_default().is_empty() => parsed,
            _ => {
                last_error = "樱花图来源地址无效或不是 https，请在设置中检查".into();
                continue;
            }
        };
        let response = match client.get(parsed).send().await {
            Ok(response) if response.status().is_success() => response,
            Ok(response) => {
                last_error = format!("HTTP {}", response.status().as_u16());
                continue;
            }
            Err(error) => {
                last_error = format!("请求失败：{error}");
                continue;
            }
        };
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_lowercase();
        if !allowed_image_type(&content_type) {
            last_error = format!("返回了不支持的图片格式（{content_type}）");
            continue;
        }
        let bytes = match response.bytes().await {
            Ok(bytes) => bytes,
            Err(error) => {
                last_error = format!("读取失败：{error}");
                continue;
            }
        };
        if bytes.len() > 8 * 1024 * 1024 {
            last_error = "图片超过 8 MiB 上限".into();
            continue;
        }
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        fs::write(&cache_path, &bytes).map_err(|e| e.to_string())?;
        fs::write(&meta_path, content_type.as_bytes()).map_err(|e| e.to_string())?;
        return Ok(SakuraBackground {
            data_url: format!(
                "data:{content_type};base64,{}",
                base64::engine::general_purpose::STANDARD.encode(&bytes)
            ),
            cached: false,
        });
    }
    let _ = fs::remove_file(&cache_path);
    let _ = fs::remove_file(&meta_path);
    Err(format!("樱花背景获取失败：{last_error}"))
}

#[derive(Debug, Serialize, Clone)]
struct DiscoverItem {
    source: String,
    id: String,
    slug: String,
    name: String,
    description: String,
    icon_url: Option<String>,
    downloads: u64,
    follows: u64,
    updated: String,
    categories: Vec<String>,
    game_versions: Vec<String>,
    loaders: Vec<String>,
    url: String,
    kind: String,
    #[serde(default)]
    precise: bool,
}

#[derive(Debug, Serialize, Clone)]
struct DiscoverPage {
    items: Vec<DiscoverItem>,
    total: u64,
    offset: u64,
    limit: u64,
    source: String,
    note: Option<String>,
}

fn modrinth_type(kind: &str) -> Option<&'static str> {
    match kind {
        "mod" => Some("mod"),
        "modpack" => Some("modpack"),
        "resourcepack" => Some("resourcepack"),
        "shader" => Some("shader"),
        "datapack" => Some("datapack"),
        _ => None,
    }
}

/// 精准命中是否属于当前类型。Modrinth 的数据包在 API 里 project_type
/// 返回 "mod"（以 datapack loader 发布），但 facets 按 datapack 检索，
/// 这里按 URL 语义放行。
fn modrinth_hit_matches_kind(hit: &serde_json::Value, kind: &str) -> bool {
    let actual = hit
        .get("project_type")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    actual == kind || (kind == "datapack" && actual == "mod")
}

fn modrinth_loader_name(loader: &str) -> Option<&'static str> {
    match loader {
        "fabric" | "legacyfabric" => Some("fabric"),
        "forge" => Some("forge"),
        "neoforge" => Some("neoforge"),
        "quilt" => Some("quilt"),
        "liteloader" => Some("liteloader"),
        "optifine" => Some("optifine"),
        "iris" => Some("iris"),
        _ => None,
    }
}

fn modrinth_index(sort: &str, has_query: bool) -> &'static str {
    match sort {
        "downloads" => "downloads",
        "newest" => "newest",
        "updated" => "updated",
        _ => {
            if has_query {
                "relevance"
            } else {
                "downloads"
            }
        }
    }
}

fn cf_class_id(kind: &str) -> Option<u32> {
    match kind {
        "mod" => Some(6),
        "modpack" => Some(4471),
        "resourcepack" => Some(12),
        "shader" => Some(6552),
        "world" => Some(17),
        "datapack" => Some(6945),
        _ => None,
    }
}

fn cf_loader_id(loader: &str) -> Option<u32> {
    match loader {
        "forge" => Some(1),
        "liteloader" => Some(3),
        "fabric" | "legacyfabric" => Some(4),
        "quilt" => Some(5),
        "neoforge" => Some(6),
        _ => None,
    }
}

fn cf_loader_name(id: u64) -> Option<&'static str> {
    match id {
        1 => Some("Forge"),
        3 => Some("LiteLoader"),
        4 => Some("Fabric"),
        5 => Some("Quilt"),
        6 => Some("NeoForge"),
        _ => None,
    }
}

fn cf_sort_field(sort: &str) -> u32 {
    match sort {
        "downloads" => 6,
        "newest" | "updated" => 3,
        _ => 2,
    }
}

fn modrinth_hit_to_discover_item(
    hit: &serde_json::Value,
    project_type: &str,
    kind: &str,
    precise: bool,
) -> DiscoverItem {
    let categories: Vec<String> = hit
    .get("categories")
    .and_then(|value| value.as_array())
    .into_iter()
    .flatten()
    .filter_map(|value| value.as_str().map(str::to_string))
    .collect();
    let loaders = categories
    .iter()
    .filter(|value| {
    matches!(
    value.as_str(),
    "fabric"
    | "forge"
    | "neoforge"
    | "quilt"
    | "liteloader"
    | "iris"
    | "optifine"
    | "rift"
    )
    })
    .cloned()
    .collect();
    let slug = hit
    .get("slug")
    .and_then(|value| value.as_str())
    .unwrap_or_default()
    .to_string();
    DiscoverItem {
    source: "Modrinth".into(),
    precise,
    id: hit
    .get("project_id")
    .and_then(|value| value.as_str())
    .unwrap_or_default()
    .into(),
    url: format!("https://modrinth.com/{project_type}/{slug}"),
    slug,
    name: hit
    .get("title")
    .and_then(|value| value.as_str())
    .unwrap_or_default()
    .into(),
    description: hit
    .get("description")
    .and_then(|value| value.as_str())
    .unwrap_or_default()
    .into(),
    icon_url: hit
    .get("icon_url")
    .and_then(|value| value.as_str())
    .map(str::to_string),
    downloads: hit
    .get("downloads")
    .and_then(|value| value.as_u64())
    .unwrap_or_default(),
    follows: hit
    .get("follows")
    .and_then(|value| value.as_u64())
    .unwrap_or_default(),
    updated: hit
    .get("date_modified")
    .and_then(|value| value.as_str())
    .unwrap_or_default()
    .into(),
    categories,
    game_versions: hit
    .get("versions")
    .and_then(|value| value.as_array())
    .into_iter()
    .flatten()
    .filter_map(|value| value.as_str().map(str::to_string))
    .collect(),
    loaders,
    kind: kind.into(),
    }

}

async fn modrinth_discover(
    app: &tauri::AppHandle,
    client: &reqwest::Client,
    kind: &str,
    query: &str,
    game_version: &str,
    loader: &str,
    sort: &str,
    offset: u64,
    limit: u64,
) -> Result<(Vec<DiscoverItem>, u64), String> {
    let Some(project_type) = modrinth_type(kind) else {
        return Ok((Vec::new(), 0));
    };
    let mut facets: Vec<String> = vec![format!("[\"project_type:{project_type}\"]")];
    if !loader.is_empty() && (kind == "mod" || kind == "shader") {
        if let Some(tag) = modrinth_loader_name(loader) {
            facets.push(format!("[\"categories:{tag}\"]"));
        }
    }
    if !game_version.is_empty() {
        facets.push(format!("[\"versions:{game_version}\"]"));
    }
    let mut params: Vec<(&str, String)> = vec![
        ("limit", limit.to_string()),
        ("offset", offset.to_string()),
        (
            "index",
            modrinth_index(sort, !query.trim().is_empty()).to_string(),
        ),
        ("facets", format!("[{}]", facets.join(","))),
    ];
    if !query.trim().is_empty() {
        params.push(("query", query.to_string()));
    }
    let candidates = if !query.trim().is_empty() {
        modrinth_search_candidates(&query)
    } else {
        // 热门浏览：自建反代优先（缓存命中毫秒级），官方兜底。
        vec![
            format!("{MODRINTH_MIRROR_URL}/search"),
            MODRINTH_SEARCH_URL.to_string(),
        ]
    };
    let mut last_error = String::new();
    let mut response: Option<serde_json::Value> = None;
    for url in candidates {
        let attempt = client
            .get(&url)
            .query(&params)
            .header("User-Agent", launcher_user_agent())
            .send()
            .await;
        match attempt {
            Ok(resp) if resp.status().is_success() => match resp.json::<serde_json::Value>().await {
                Ok(value) => {
                    response = Some(value);
                    break;
                }
                Err(error) => last_error = error.to_string(),
            },
            Ok(resp) => last_error = format!("Modrinth 返回 HTTP {}", resp.status().as_u16()),
            Err(error) => last_error = format!("Modrinth 请求失败：{error}"),
        }
    }
    let response = response.ok_or_else(|| last_error)?;
    let total = response
        .get("total_hits")
        .and_then(|value| value.as_u64())
        .unwrap_or_default();
    let mut items: Vec<DiscoverItem> = response
        .get("hits")
        .and_then(|value| value.as_array())
        .into_iter()
        .flatten()
        .map(|hit| modrinth_hit_to_discover_item(hit, project_type, kind, false))
        .collect();
    // 中文精准匹配：自建中文名库反查 Modrinth（见 moddb.rs），命中置顶。
    // 失败静默——精准匹配是增强，不阻塞常规浏览。
    if contains_cjk(query) {
        let precise_hits = precise_hits_cached(app, client, query, Some(project_type)).await;
        let mut precise_items: Vec<DiscoverItem> = Vec::new();
        for hit in precise_hits {
            if !modrinth_hit_matches_kind(&hit, project_type) {
                continue;
            }
            let item = modrinth_hit_to_discover_item(&hit, project_type, kind, true);
            if !items.iter().any(|existing| existing.id == item.id)
                && !precise_items.iter().any(|existing| existing.id == item.id)
            {
                precise_items.push(item);
            }
        }
        // 精准命中置顶（常规中文搜索常为空或弱相关）
        if !precise_items.is_empty() {
            precise_items.extend(items);
            items = precise_items;
        }
    }
    Ok((items, total))
}

/// CurseForge 项目 slug 规则：小写；撇号删除（Traveler's → travelers）；
/// 其余非字母数字折叠为单个 '-'。
fn cf_slug(name: &str) -> String {
    let mut slug = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
        } else if ch == '\'' || ch == '’' {
            continue;
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    slug
}

/// 名称归一化（仅小写字母数字），用于严格同名过滤。
fn cf_normalize(text: &str) -> String {
    text.chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .map(|ch| ch.to_ascii_lowercase())
        .collect()
}

/// 英文名首字母缩写（Just Enough Items → jei，Applied Energistics 2 →
/// ae2）：部分项目的 CF slug 就是缩写（JEI），名称式 slug 查不到。
fn cf_acronym(name: &str) -> String {
    let mut out = String::new();
    let mut word_start = true;
    for ch in name.chars() {
        if ch.is_ascii_alphabetic() {
            if word_start {
                out.push(ch.to_ascii_lowercase());
                word_start = false;
            }
        } else if ch.is_ascii_digit() {
            out.push(ch);
            word_start = false;
        } else {
            word_start = true;
        }
    }
    out
}

/// 反查名称与 CF 项目名的宽松匹配：完全相等，或一方是另一方的前缀
/// （IC2 在 CF 叫 Industrial Craft，百科叫 IndustrialCraft 2）。仅用于
/// slug 未命中的兜底，短名（<8 字符）不做前缀匹配防误报。
fn cf_name_matches(want: &str, entry: &str) -> bool {
    if want.is_empty() || entry.is_empty() {
        return false;
    }
    if want == entry {
        return true;
    }
    let shorter = want.len().min(entry.len());
    shorter >= 8 && (want.starts_with(entry) || entry.starts_with(want))
}

/// CurseForge 搜索条目 → DiscoverItem（常规搜索与精准反查共用映射）。
fn cf_item_to_discover_item(item: &serde_json::Value, kind: &str, precise: bool) -> DiscoverItem {
    let categories: Vec<String> = item
        .get("categories")
        .and_then(|value| value.as_array())
        .into_iter()
        .flatten()
        .filter_map(|value| value.get("name"))
        .filter_map(|value| value.as_str().map(str::to_string))
        .collect();
    let mut game_versions: Vec<String> = Vec::new();
    let mut loaders: Vec<String> = Vec::new();
    if let Some(indexes) = item
        .get("latestFilesIndexes")
        .and_then(|value| value.as_array())
    {
        for index in indexes {
            if let Some(version) = index.get("gameVersion").and_then(|value| value.as_str()) {
                if !game_versions.iter().any(|value| value == version) {
                    game_versions.push(version.to_string());
                }
            }
            if let Some(name) = index
                .get("modLoader")
                .and_then(|value| value.as_u64())
                .and_then(cf_loader_name)
            {
                let name = name.to_string();
                if !loaders.contains(&name) {
                    loaders.push(name);
                }
            }
        }
    }
    DiscoverItem {
        source: "CurseForge".into(),
        precise,
        id: item
            .get("id")
            .and_then(|value| value.as_u64())
            .unwrap_or_default()
            .to_string(),
        url: item
            .get("links")
            .and_then(|value| value.get("websiteUrl"))
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .into(),
        slug: item
            .get("slug")
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .to_string(),
        name: item
            .get("name")
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .into(),
        description: item
            .get("summary")
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .into(),
        icon_url: item
            .get("logo")
            .and_then(|value| value.get("url"))
            .and_then(|value| value.as_str())
            .map(str::to_string),
        downloads: item
            .get("downloadCount")
            .and_then(|value| value.as_u64())
            .unwrap_or_default(),
        follows: 0,
        updated: item
            .get("dateModified")
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .into(),
        categories,
        game_versions,
        loaders,
        kind: kind.into(),
    }
}

/// 走自建代理/官方兜底发一次 CF 搜索请求，返回第一份成功 JSON。
async fn cf_search_json(
    app: &tauri::AppHandle,
    client: &reqwest::Client,
    params: &[(&str, String)],
) -> Option<serde_json::Value> {
    for base in [CF_PROXY_BASE, CURSEFORGE_SEARCH_URL] {
        let mut request = client.get(format!("{base}/v1/mods/search")).query(params);
        if base == CURSEFORGE_SEARCH_URL {
            match curseforge_key(app) {
                Ok(key) => request = request.header("x-api-key", key),
                Err(_) => continue,
            }
        }
        let attempt = request
            .header("User-Agent", launcher_user_agent())
            .timeout(Duration::from_secs(8))
            .send()
            .await;
        if let Ok(resp) = attempt {
            if resp.status().is_success() {
                if let Ok(value) = resp.json::<serde_json::Value>().await {
                    return Some(value);
                }
            }
        }
    }
    None
}

/// 中文查询的 CurseForge 精准反查：中文名库/解析服务给出英文名，再按
/// CF slug 等值查询定位项目。CurseForge 的 searchFilter 对中文几乎无
/// 结果、对英文名排序也很差（实测「Sophisticated Core」前 5 条不含
/// 本体），slug 是唯一可靠的精确入口。与 Modrinth 精准反查一致，不带
/// 游戏版本/加载器过滤——目标模组可能不支持当前筛选条件。
async fn curseforge_precise_hits(
    app: &tauri::AppHandle,
    client: &reqwest::Client,
    kind: &str,
    query: &str,
) -> Vec<DiscoverItem> {
    if !contains_cjk(query) || kind == "world" {
        return Vec::new();
    }
    let names = moddb::mcmod_live_english_names(app, query, Some(kind)).await;
    if names.is_empty() {
        return Vec::new();
    }
    let class_id = cf_class_id(kind);
    let kind_owned = kind.to_string();
    // 并发反查所有英文名（串行 8 个名字要数秒；并发后约单次请求耗时）。
    let tasks: Vec<_> = names
        .iter()
        .take(8)
        .cloned()
        .map(|name| {
            let app = app.clone();
            let client = client.clone();
            let kind = kind_owned.clone();
            tokio::spawn(async move {
                let mut found: Vec<DiscoverItem> = Vec::new();
                // 先试名称式 slug，再试首字母缩写（Just Enough Items → jei）。
                let mut tried: Vec<String> = Vec::new();
                for candidate in [cf_slug(&name), cf_acronym(&name)] {
                    if candidate.len() < 2 || tried.contains(&candidate) {
                        continue;
                    }
                    tried.push(candidate.clone());
                    let mut params: Vec<(&str, String)> = vec![
                        ("gameId", "432".into()),
                        ("slug", candidate.clone()),
                        ("pageSize", "5".into()),
                    ];
                    if let Some(class_id) = class_id {
                        params.push(("classId", class_id.to_string()));
                    }
                    if let Some(value) = cf_search_json(&app, &client, &params).await {
                        for entry in value
                            .get("data")
                            .and_then(|v| v.as_array())
                            .into_iter()
                            .flatten()
                        {
                            // slug 参数是等值匹配；仍校验一遍，防镜像忽略参数混入模糊结果。
                            if entry.get("slug").and_then(|v| v.as_str())
                                == Some(candidate.as_str())
                            {
                                found.push(cf_item_to_discover_item(entry, &kind, true));
                            }
                        }
                    }
                    if !found.is_empty() {
                        break;
                    }
                }
                // slug 未命中（标点/别名差异）→ 名称检索 + 宽松同名过滤兜底。
                if found.is_empty() {
                    let mut params: Vec<(&str, String)> = vec![
                        ("gameId", "432".into()),
                        ("searchFilter", name.clone()),
                        ("pageSize", "20".into()),
                        ("sortField", "2".into()),
                        ("sortOrder", "desc".into()),
                    ];
                    if let Some(class_id) = class_id {
                        params.push(("classId", class_id.to_string()));
                    }
                    let want = cf_normalize(&name);
                    if let Some(value) = cf_search_json(&app, &client, &params).await {
                        for entry in value
                            .get("data")
                            .and_then(|v| v.as_array())
                            .into_iter()
                            .flatten()
                        {
                            let entry_name = entry
                                .get("name")
                                .and_then(|v| v.as_str())
                                .unwrap_or_default();
                            if cf_name_matches(&want, &cf_normalize(entry_name)) {
                                found.push(cf_item_to_discover_item(entry, &kind, true));
                            }
                        }
                    }
                }
                found
            })
        })
        .collect();
    let mut items: Vec<DiscoverItem> = Vec::new();
    for found in futures::future::join_all(tasks).await {
        if let Ok(found) = found {
            for item in found {
                if !items.iter().any(|existing| existing.id == item.id) {
                    items.push(item);
                }
            }
        }
    }
    items.truncate(8);
    items
}

async fn curseforge_discover(
    app: &tauri::AppHandle,
    client: &reqwest::Client,
    kind: &str,
    query: &str,
    game_version: &str,
    loader: &str,
    sort: &str,
    offset: u64,
    limit: u64,
) -> Result<(Vec<DiscoverItem>, u64), String> {
    let proxy = curseforge_proxy();
    let mut params: Vec<(&str, String)> = vec![
        ("gameId", "432".into()),
        ("index", offset.to_string()),
        ("pageSize", limit.to_string()),
        ("sortField", cf_sort_field(sort).to_string()),
        ("sortOrder", "desc".into()),
    ];
    if let Some(class_id) = cf_class_id(kind) {
        params.push(("classId", class_id.to_string()));
    }
    if !query.trim().is_empty() {
        params.push(("searchFilter", query.to_string()));
    }
    if !game_version.is_empty() {
        params.push(("gameVersion", game_version.to_string()));
    }
    if !loader.is_empty() {
        if let Some(loader_id) = cf_loader_id(loader) {
            params.push(("modLoaderType", loader_id.to_string()));
        }
    }
    let candidates = curseforge_search_candidates(&query, proxy.as_deref());
    // 中文精准反查与常规搜索并发：反查走中文名库→英文名→slug 等值查询，
    // 常规 searchFilter 对中文基本无结果（见 curseforge_precise_hits）。
    let precise_fut = curseforge_precise_hits(app, client, kind, query);
    let main_fut = async {
        let mut last_error = String::new();
        let mut response: Option<serde_json::Value> = None;
        for url in candidates {
            let mut request = client.get(&url).query(&params);
            // 官方端点需要 API Key；MCIM 镜像免 Key。无 Key 时跳过官方候选。
            if url == CURSEFORGE_SEARCH_URL {
                match curseforge_key(app) {
                    Ok(key) => {
                        request = request.header("x-api-key", key);
                    }
                    Err(error) => {
                        last_error = error;
                        continue;
                    }
                }
            }
            match request
                .header("User-Agent", launcher_user_agent())
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => match resp.json::<serde_json::Value>().await {
                    Ok(value) => {
                        // 对所有 CurseForge 候选（MCIM 镜像、官方、自定义代理）
                        // 做相关性校验：中文关键词下镜像会忽略 searchFilter、官方
                        // 也返回无关全量列表（2026-12-02 实测 total=10000+），垃圾
                        // 结果一律拒收，视为失败继续下一候选（见
                        // cf_search_response_relevant）。
                        if !cf_search_response_relevant(query, &value) {
                            last_error = "搜索结果与查询无关，已拒绝展示（CurseForge 对中文检索支持较差，建议改用 Modrinth 来源或英文关键词）".into();
                            continue;
                        }
                        response = Some(value);
                        break;
                    }
                    Err(error) => last_error = error.to_string(),
                },
                Ok(resp) => {
                    last_error = format!(
                        "CurseForge 返回 HTTP {}。官方端点需在 console.curseforge.com 配置 API Key。",
                        resp.status().as_u16()
                    );
                }
                Err(error) => last_error = format!("CurseForge 请求失败：{error}"),
            }
        }
        (response, last_error)
    };
    let (mut precise_items, (response, last_error)) = tokio::join!(precise_fut, main_fut);
    let response = match response {
        Some(value) => value,
        // 中文常规搜索全军覆没时，精准反查就是全部结果（否则会误报“搜不到”）。
        None if !precise_items.is_empty() => {
            let total = precise_items.len() as u64;
            return Ok((precise_items, total));
        }
        None => return Err(last_error),
    };
    let total = response
        .pointer("/pagination/totalCount")
        .and_then(|value| value.as_u64())
        .unwrap_or_default();
    let mut items: Vec<DiscoverItem> = response
        .get("data")
        .and_then(|value| value.as_array())
        .into_iter()
        .flatten()
        .map(|item| cf_item_to_discover_item(item, kind, false))
        .collect();
    // 精准命中（slug 等值反查）置顶；常规结果里同 id 不重复。
    if !precise_items.is_empty() {
        precise_items.retain(|hit| !items.iter().any(|item| item.id == hit.id));
        if !precise_items.is_empty() {
            precise_items.extend(items);
            items = precise_items;
        }
    }
    // 中文查询补一层 MCIM 官方翻译名（英文名保留在括号里，便于对照）。
    if contains_cjk(query) && !items.is_empty() {
        let ids: Vec<u64> = items.iter().filter_map(|x| x.id.parse().ok()).collect();
        let names = mcim_cf_translation_names(client, &ids).await;
        for item in &mut items {
            if let Ok(id) = item.id.parse::<u64>() {
                if let Some(translated) = names.get(&id) {
                    item.name = format!("{translated}（{}）", item.name);
                }
            }
        }
    }
    Ok((items, total))
}

#[tauri::command]
async fn discover_resources(
    app: tauri::AppHandle,
    kind: String,
    source: Option<String>,
    query: Option<String>,
    game_version: Option<String>,
    loader: Option<String>,
    sort: Option<String>,
    offset: Option<u64>,
    limit: Option<u64>,
) -> Result<DiscoverPage, String> {
    let kind = kind.to_lowercase();
    if !matches!(
        kind.as_str(),
        "mod" | "modpack" | "resourcepack" | "shader" | "world" | "datapack"
    ) {
        return Err("未知资源类型".into());
    }
    let source = source.unwrap_or_else(|| "all".into());
    let query = query.unwrap_or_default();
    let game_version = game_version.unwrap_or_default();
    let loader = loader.unwrap_or_default();
    let sort = sort.unwrap_or_else(|| {
        if query.trim().is_empty() {
            "downloads".into()
        } else {
            "relevance".into()
        }
    });
    let offset = offset.unwrap_or(0);
    let limit = limit.unwrap_or(20).clamp(1, 50);
    // 60s 结果缓存：切标签/翻回来/重复搜索直接秒开。
    let cache_key = format!("{kind}|{source}|{query}|{game_version}|{loader}|{sort}|{offset}|{limit}");
    if let Some(page) = cache_lookup(discover_cache_map(), &cache_key, DISCOVER_CACHE_TTL) {
        return Ok(page);
    }
    let client = http_client(&app)?;
    let mut items = Vec::new();
    let mut total = 0u64;
    let mut notes: Vec<String> = Vec::new();
    if source == "all" || source == "modrinth" {
        if kind == "world" {
            notes.push("Modrinth 没有世界分类，世界请从 CurseForge 或本地导入。".into());
        } else {
            match modrinth_discover(
                &app,
                &client,
                &kind,
                &query,
                &game_version,
                &loader,
                &sort,
                offset,
                limit,
            )
            .await
            {
                Ok((mut list, count)) => {
                    total += count;
                    items.append(&mut list);
                }
                Err(error) => {
                    if source == "modrinth" {
                        return Err(error);
                    }
                    notes.push(error);
                }
            }
        }
    }
    if source == "all" || source == "curseforge" {
        match curseforge_discover(
            &app,
            &client,
            &kind,
            &query,
            &game_version,
            &loader,
            &sort,
            offset,
            limit,
        )
        .await
        {
            Ok((mut list, count)) => {
                total += count;
                items.append(&mut list);
            }
            Err(error) => {
                if source == "curseforge" {
                    return Err(error);
                }
                notes.push(error);
            }
        }
    }
    // 精准命中（moddb 中文名反查）永远排在最前，其余按原排序。
    if sort == "downloads" || sort == "relevance" {
        items.sort_by(|left, right| {
            right
                .precise
                .cmp(&left.precise)
                .then_with(|| right.downloads.cmp(&left.downloads))
        });
    } else {
        items.sort_by(|left, right| {
            right
                .precise
                .cmp(&left.precise)
                .then_with(|| right.updated.cmp(&left.updated))
        });
    }
    let page = DiscoverPage {
        items,
        total,
        offset,
        limit,
        source,
        note: if notes.is_empty() {
            None
        } else {
            Some(notes.join(" "))
        },
    };
    cache_store(discover_cache_map(), cache_key, page.clone(), 64);
    Ok(page)
}

#[derive(Debug, Serialize)]
struct LoaderCatalog {
    id: String,
    name: String,
    game_version: String,
    versions: Vec<String>,
    installer_url: Option<String>,
    installer_template: Option<String>,
    page: String,
    note: String,
}

fn loader_label(id: &str) -> (&'static str, &'static str) {
    match id {
        "fabric" => ("Fabric", "https://fabricmc.net/use/installer/"),
        "legacyfabric" => ("Legacy Fabric", "https://legacyfabric.net/"),
        "forge" => ("Forge", "https://files.minecraftforge.net/"),
        "neoforge" => ("NeoForge", "https://neoforged.net/"),
        "optifine" => ("OptiFine", "https://optifine.net/downloads"),
        "cleanroom" => (
            "Cleanroom",
            "https://github.com/CleanroomMC/Cleanroom/releases",
        ),
        "labymod" => ("LabyMod", "https://www.labymod.net/"),
        "liteloader" => ("LiteLoader", "https://www.liteloader.com/"),
        _ => ("未知加载器", "https://minecraft.net/"),
    }
}

fn xml_versions(text: &str) -> Vec<String> {
    let mut versions = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("<version>") {
        let after = &rest[start + "<version>".len()..];
        let Some(end) = after.find("</version>") else {
            break;
        };
        versions.push(after[..end].trim().to_string());
        rest = &after[end + "</version>".len()..];
    }
    versions
}

fn neoforge_prefix(game_version: &str) -> Option<&'static str> {
    match game_version {
        "1.20.2" => Some("20.2."),
        "1.20.4" => Some("20.4."),
        "1.20.6" => Some("20.6."),
        "1.21" => Some("21.0."),
        "1.21.1" => Some("21.1."),
        "1.21.2" => Some("21.2."),
        "1.21.3" => Some("21.3."),
        "1.21.4" => Some("21.4."),
        "1.21.5" => Some("21.5."),
        _ => None,
    }
}

#[tauri::command]
async fn loader_versions(
    app: tauri::AppHandle,
    id: String,
    game_version: String,
) -> Result<LoaderCatalog, String> {
    let client = http_client(&app)?;
    let source =
        crate::launch::resolve_download_source(&client, &read_settings(&app).download_source)
            .await;
    let (name, page) = loader_label(&id);
    let mut versions = Vec::new();
    let mut installer_url = None;
    let mut installer_template = None;
    let note: String;
    match id.as_str() {
        "fabric" | "legacyfabric" => {
            let base = if id == "fabric" {
                "https://meta.fabricmc.net"
            } else {
                "https://meta.legacyfabric.net"
            };
            let response = client
                .get(format!("{base}/v2/versions/loader/{game_version}"))
                .send()
                .await
                .map_err(|e| format!("{name} 版本请求失败：{e}"))?;
            if !response.status().is_success() {
                return Err(format!("{name} 返回 HTTP {}", response.status().as_u16()));
            }
            let values: Vec<serde_json::Value> =
                response.json().await.map_err(|e| e.to_string())?;
            for value in values {
                if let Some(version) = value
                    .pointer("/loader/version")
                    .and_then(|item| item.as_str())
                {
                    versions.push(version.to_string());
                }
            }
            let installer = client
                .get(format!("{base}/v2/versions/installer"))
                .send()
                .await
                .ok()
                .and_then(|response| response.error_for_status().ok());
            if let Some(response) = installer {
                if let Ok(values) = response.json::<Vec<serde_json::Value>>().await {
                    let chosen = values
                        .iter()
                        .find(|value| {
                            value
                                .get("stable")
                                .and_then(|item| item.as_bool())
                                .unwrap_or(false)
                        })
                        .or_else(|| values.first());
                    installer_url = chosen
                        .and_then(|value| value.get("url"))
                        .and_then(|item| item.as_str())
                        .map(str::to_string)
                        .or_else(|| {
                            chosen
                                .and_then(|value| value.get("version"))
                                .and_then(|item| item.as_str())
                                .map(|version| {
                                    if id == "fabric" {
                                        format!("https://maven.fabricmc.net/net/fabricmc/fabric-installer/{version}/fabric-installer-{version}.jar")
                                    } else {
                                        format!("https://maven.legacyfabric.net/net/legacyfabric/fabric-installer/{version}/fabric-installer-{version}.jar")
                                    }
                                })
                        });
                }
            }
            note = "自动下载官方安装器并执行，安装到本实例。".into();
        }
        "forge" => {
            let response = match crate::launch::candidates(
                "https://maven.minecraftforge.net/net/minecraftforge/forge/maven-metadata.xml",
                &source,
                &game_version,
            )
            .as_slice()
            {
                [only] => client.get(only).send().await.ok(),
                urls => {
                    let mut fetched = None;
                    for url in urls {
                        if let Ok(response) = client.get(url).send().await {
                            if response.status().is_success() {
                                fetched = Some(response);
                                break;
                            }
                        }
                    }
                    fetched
                }
            };
            if let Some(response) = response {
                if response.status().is_success() {
                let text = response.text().await.map_err(|e| e.to_string())?;
                    let prefix = format!("{game_version}-");
                    versions = xml_versions(&text)
                        .into_iter()
                        .filter(|version| version.starts_with(&prefix))
                        .map(|version| version[prefix.len()..].to_string())
                        .collect();
                }
            }
            if versions.is_empty() {
                if let Ok(response) = client
                    .get("https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json")
                    .send()
                    .await
                {
                    if let Ok(value) = response.json::<serde_json::Value>().await {
                        if let Some(promos) = value.get("promos").and_then(|item| item.as_object()) {
                            for key in [
                                format!("{game_version}-recommended"),
                                format!("{game_version}-latest"),
                            ] {
                                if let Some(version) = promos.get(&key).and_then(|item| item.as_str())
                                {
                                    if !versions.iter().any(|value| value == version) {
                                        versions.push(version.to_string());
                                    }
                                }
                            }
                        }
                    }
                }
            }
            versions.reverse();
            versions.truncate(40);
            installer_template = Some("https://maven.minecraftforge.net/net/minecraftforge/forge/{mc}-{version}/forge-{mc}-{version}-installer.jar".into());
            note = "自动下载官方安装器并执行，安装到本实例。".into();
        }
        "neoforge" => {
            let bytes = loaders::fetch_first(
                &client,
                &crate::launch::candidates(
                    "https://maven.neoforged.net/releases/net/neoforged/neoforge/maven-metadata.xml",
                    &source,
                    &game_version,
                ),
            )
            .await
            .map_err(|e| format!("NeoForge 版本请求失败：{e}"))?;
            let text = String::from_utf8(bytes).map_err(|e| e.to_string())?;
            versions = xml_versions(&text);
            if let Some(prefix) = neoforge_prefix(&game_version) {
                versions.retain(|version| version.starts_with(prefix));
            }
            versions.reverse();
            versions.truncate(40);
            installer_template = Some("https://maven.neoforged.net/releases/net/neoforged/neoforge/{version}/neoforge-{version}-installer.jar".into());
            note = "版本按 Minecraft 版本前缀筛选；自动下载官方安装器并执行。".into();
        }
        "optifine" => {
            let response = client
                .get("https://optifine.net/downloads")
                .header(
                    "User-Agent",
                    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AuroraLauncher",
                )
                .send()
                .await;
            if let Ok(response) = response {
                if let Ok(html) = response.text().await {
                    versions = loaders::optifine_versions_for_page(&html, &game_version);
                }
            }
            note = "从 optifine.net 官网下载安装器并无头安装到本实例；版本列表来自官网。".into();
        }
        "liteloader" => {
            note = "按官方元数据（dl.liteloader.com）直接安装到本实例，无需选择版本；仅支持 1.12.2 及更早的 Minecraft。".into();
        }
        "labymod" => {
            note = "LabyMod 4 是独立启动器且官网有反爬保护，无法静默安装；创建实例后将打开官方下载页，请在安装器中选择本实例的 game 目录。".into();
        }
        _ => {
            note = "请从官方页面下载。".into();
        }
    }
    Ok(LoaderCatalog {
        id,
        name: name.into(),
        game_version,
        versions,
        installer_url,
        installer_template,
        page: page.into(),
        note,
    })
}

fn allowed_installer_host(host: &str) -> bool {
    matches!(
        host,
        "maven.fabricmc.net"
            | "maven.legacyfabric.net"
            | "maven.minecraftforge.net"
            | "maven.neoforged.net"
            | "files.minecraftforge.net"
            | "meta.fabricmc.net"
            | "meta.legacyfabric.net"
    ) || host.ends_with(".fabricmc.net")
        || host.ends_with(".neoforged.net")
        || host.ends_with(".minecraftforge.net")
}

#[tauri::command]
async fn download_loader_installer(
    app: tauri::AppHandle,
    instance_id: String,
    url: String,
) -> Result<String, String> {
    ensure_download_allowed()?;
    let parsed = reqwest::Url::parse(&url).map_err(|_| "安装器地址无效".to_string())?;
    if parsed.scheme() != "https" {
        return Err("安装器只允许 HTTPS".into());
    }
    let host = parsed.host_str().unwrap_or_default();
    if !allowed_installer_host(host) {
        return Err("安装器来源不在官方白名单内".into());
    }
    let filename = parsed
        .path_segments()
        .and_then(|segments| segments.last())
        .and_then(safe_filename)
        .ok_or_else(|| "无法确定安装器文件名".to_string())?;
    let folder = instance_root(&app, &instance_id)?.join("downloads");
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let target = folder.join(filename);
    let client = http_client(&app)?;
    let bytes = download_bytes_retry(
        || client.get(parsed.clone()),
        "下载安装器",
        DOWNLOAD_ATTEMPTS,
        |_, _| {},
    )
    .await?;
    if bytes.len() > 512 * 1024 * 1024 {
        return Err("安装器超过 512 MiB 安全上限".into());
    }
    write_atomic(&target, &bytes)?;
    Ok(target.display().to_string())
}

#[derive(Clone, Debug)]
struct LaunchRun {
    token: u64,
    started_at: i64,
    healthy: bool,
    stop_requested: bool,
    allow_auto_recover: bool,
    recovery_triggered: bool,
}

#[derive(Clone, Default)]
struct LaunchState {
    logs: Arc<Mutex<HashMap<String, Vec<String>>>>,
    status: Arc<Mutex<HashMap<String, String>>>,
    /// instance_id -> (pid, launch token)
    pids: Arc<Mutex<HashMap<String, (u32, u64)>>>,
    runs: Arc<Mutex<HashMap<String, LaunchRun>>>,
    next_token: Arc<AtomicU64>,
}

impl LaunchState {
    fn set_status(&self, instance_id: &str, value: &str) {
        if let Ok(mut status) = self.status.lock() {
            status.insert(instance_id.to_string(), value.to_string());
        }
    }

    fn push_log(&self, instance_id: &str, line: &str) {
        if let Ok(mut logs) = self.logs.lock() {
            let entry = logs.entry(instance_id.to_string()).or_default();
            entry.push(line.to_string());
            if entry.len() > 2000 {
                let overflow = entry.len() - 2000;
                entry.drain(0..overflow);
            }
        }
    }

    fn next_run_token(&self) -> u64 {
        self.next_token.fetch_add(1, Ordering::Relaxed) + 1
    }
}

#[derive(Clone, serde::Serialize)]
struct GameLogPayload {
    instance_id: String,
    line: String,
}

#[derive(Clone, serde::Serialize)]
struct GameExitPayload {
    instance_id: String,
    code: Option<i32>,
    startup_crash: bool,
}

#[derive(Clone, serde::Serialize)]
struct AutoRollbackPayload {
    instance_id: String,
    backups: Vec<String>,
    restored: Vec<String>,
    removed: Vec<String>,
    warnings: Vec<String>,
    message: String,
}

#[tauri::command]
fn get_launch_status(state: tauri::State<'_, LaunchState>, instance_id: String) -> String {
    state
        .status
        .lock()
        .ok()
        .and_then(|status| status.get(&instance_id).cloned())
        .unwrap_or_else(|| "idle".into())
}

#[tauri::command]
fn get_instance_log(state: tauri::State<'_, LaunchState>, instance_id: String) -> Vec<String> {
    state
        .logs
        .lock()
        .ok()
        .and_then(|logs| logs.get(&instance_id).cloned())
        .unwrap_or_default()
}

/// Forge 安装器生成的 patched jar 不在版本 JSON 里，删掉后无法通过重新下载恢复；
/// 启动前检查安装目录是否存在，缺失时给出可操作的提示而不是让它抛 Java 异常。
fn ensure_forge_install_files(instance: &Instance, libraries_root: &Path) -> Result<(), String> {
    if instance.loader.trim().to_ascii_lowercase() != "forge" {
        return Ok(());
    }
    let forge_version = instance
        .loader_version
        .as_deref()
        .map(str::trim)
        .filter(|version| !version.is_empty())
        .map(str::to_string)
        .or_else(|| {
            let id = instance.launch_version_id.as_deref()?;
            let suffix = format!("{}-forge-", instance.minecraft_version);
            id.strip_prefix(suffix.as_str()).map(str::to_string)
        });
    let Some(forge_version) = forge_version else {
        return Ok(());
    };
    let coordinate = format!("{}-{}", instance.minecraft_version, forge_version);
    if libraries_root
        .join("net/minecraftforge/forge")
        .join(&coordinate)
        .is_dir()
    {
        return Ok(());
    }
    Err(format!(
        "Forge 安装文件缺失（{coordinate}，安装器生成的 patched jar 无法重新下载，可能被缓存清理删除）。请在 实例管理 → 设置 → 加载器版本 中重新安装 Forge 后再启动。"
    ))
}

/// 日志中出现这些标记说明游戏已经完成启动（进入主菜单或已进入世界），
/// 之后再崩溃不属于“启动崩溃”，不触发自动回退。
fn line_marks_game_started(line: &str) -> bool {
    [
        "Sound engine started",
        "OpenAL initialized",
        "Started server thread",
        "Saving and pausing game",
    ]
    .iter()
    .any(|marker| line.contains(marker))
}

/// 启动阶段日志中出现这些行，说明游戏已进入 Forge 错误界面或正在发生致命崩溃；
/// 即使进程仍然存活（例如停在错误界面），也应终止并触发自动回退。
fn line_indicates_fatal_startup(line: &str) -> bool {
    [
        "Error during pre-loading phase",
        "Error during loading phase",
        "Crash report saved to",
        "Cowardly refusing to send event",
        "Mixin apply failed",
    ]
    .iter()
    .any(|marker| line.contains(marker))
}

/// 退出码为 0 或日志缺失时的兜底：最近日志里出现明确的模组加载/注册/Mixin 崩溃特征。
fn logs_indicate_startup_crash(lines: &[String]) -> bool {
    lines.iter().rev().take(400).any(|line| {
        [
            "Mixin apply failed",
            "MixinApplyError",
            "ModLoadingException",
            "Detected errors during registry event dispatch",
            "Registry Object not present",
            "Preparing crash report",
            "A fatal error has been detected by the Java Runtime Environment",
            "Exception in thread \"main\"",
        ]
        .iter()
        .any(|marker| line.contains(marker))
    })
}

/// 启动后持续存活达到该时长也视为启动成功（日志事件缺失时的兜底）。
const STARTUP_HEALTHY_GRACE: Duration = Duration::from_secs(240);

#[derive(Debug, Serialize, Deserialize, Default)]
struct LaunchHealth {
    #[serde(default)]
    last_good: HashMap<String, i64>,
}

fn launch_health_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn launch_health_file(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    Ok(data_dir(app)?.join("launch_health.json"))
}

fn read_launch_health(app: &tauri::AppHandle) -> LaunchHealth {
    launch_health_file(app)
        .ok()
        .and_then(|path| fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn last_good_launch_time(app: &tauri::AppHandle, instance_id: &str) -> i64 {
    read_launch_health(app)
        .last_good
        .get(instance_id)
        .copied()
        .unwrap_or(0)
}

/// 记录该实例最近一次成功启动的时间（unix 秒）。升级备份时间晚于该时间才视为“未验证升级”。
fn mark_launch_healthy(app: &tauri::AppHandle, instance_id: &str, started_at: i64) {
    let Ok(path) = launch_health_file(app) else {
        return;
    };
    let _guard = launch_health_lock().lock();
    let mut health = read_launch_health(app);
    let entry = health.last_good.entry(instance_id.to_string()).or_insert(0);
    if started_at > *entry {
        *entry = started_at;
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(&health) {
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, bytes).is_ok() {
            let _ = fs::rename(tmp, path);
        }
    }
}

/// 自动回退候选：尚未回退、且创建时间晚于最近一次成功启动的升级备份。
fn select_auto_rollback_backups(backups: &[ModBackupInfo], last_good: i64) -> Vec<String> {
    backups
        .iter()
        .filter(|backup| !backup.rolled_back && backup.created_at > last_good)
        .map(|backup| backup.id.clone())
        .collect()
}

fn auto_rollback_backup_ids(
    app: &tauri::AppHandle,
    instance_id: &str,
    mods_dir: &Path,
) -> Vec<String> {
    let last_good = last_good_launch_time(app, instance_id);
    let backups = list_mod_backups(mods_dir);
    select_auto_rollback_backups(&backups, last_good)
}

fn emit_game_exit(
    app: &tauri::AppHandle,
    state: &LaunchState,
    instance_id: &str,
    code: Option<i32>,
    startup_crash: bool,
) {
    state.set_status(instance_id, "exited");
    let _ = app.emit(
        "game-exit",
        GameExitPayload {
            instance_id: instance_id.to_string(),
            code,
            startup_crash,
        },
    );
}

/// 日志里出现致命启动错误时（包括进程停在 Forge “Error loading mods” 错误界面的情况），
/// 结束仍在运行的游戏进程并交给恢复流程处理；每次启动只触发一次。
fn handle_fatal_startup_line(
    app: &tauri::AppHandle,
    state: &LaunchState,
    instance_id: &str,
    token: u64,
) {
    let (pid, stop_retry) = {
        let Ok(mut runs) = state.runs.lock() else {
            return;
        };
        let Some(run) = runs.get_mut(instance_id) else {
            return;
        };
        if run.token != token
            || run.healthy
            || run.stop_requested
            || run.recovery_triggered
        {
            return;
        }
        run.recovery_triggered = true;
        if !run.allow_auto_recover {
            (None, true)
        } else {
            // 标记为无需由退出回调再次触发恢复；真正结束进程由恢复线程负责。
            run.stop_requested = true;
            let pid = state
                .pids
                .lock()
                .ok()
                .and_then(|pids| pids.get(instance_id).copied())
                .filter(|(_, pid_token)| *pid_token == token)
                .map(|(pid, _)| pid);
            (pid, false)
        }
    };
    if stop_retry {
        let line = "[Aurora] 自动回退后游戏再次启动失败，已停止自动重试；请查看日志或崩溃报告。";
        state.push_log(instance_id, line);
        let _ = app.emit(
            "game-log",
            GameLogPayload {
                instance_id: instance_id.to_string(),
                line: line.to_string(),
            },
        );
        return;
    }
    state.set_status(instance_id, "preparing");
    let recover_app = app.clone();
    let recover_state = state.clone();
    let recover_id = instance_id.to_string();
    std::thread::spawn(move || {
        let mut pid_to_kill = pid;
        if pid_to_kill.is_none() {
            for _ in 0..10 {
                std::thread::sleep(Duration::from_millis(100));
                pid_to_kill = recover_state
                    .pids
                    .lock()
                    .ok()
                    .and_then(|pids| pids.get(&recover_id).copied())
                    .filter(|(_, pid_token)| *pid_token == token)
                    .map(|(pid, _)| pid);
                if pid_to_kill.is_some() {
                    break;
                }
            }
        }
        // 给日志一点时间把完整的崩溃栈写完，再结束停在错误界面的进程。
        std::thread::sleep(Duration::from_millis(1200));
        if let Some(pid) = pid_to_kill {
            let mut command = Command::new("taskkill");
            command.args(["/PID", &pid.to_string(), "/T", "/F"]);
            hide_console(&mut command);
            let _ = command.output();
            std::thread::sleep(Duration::from_millis(400));
        }
        tauri::async_runtime::block_on(recover_from_startup_crash(
            recover_app,
            recover_state,
            recover_id,
            None,
        ));
    });
}

/// 监视实例的 `logs/latest.log`：标准输出可能因缓冲滞后，直接看日志文件更可靠地
/// 判断启动成功（进入主菜单/世界）或停在错误界面/启动崩溃。
fn spawn_game_log_watcher(
    app: tauri::AppHandle,
    state: LaunchState,
    instance_id: String,
    token: u64,
    log_path: PathBuf,
    launch_time: SystemTime,
) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(400));
        let (alive, healthy, stopped, recovered) = {
            let Ok(runs) = state.runs.lock() else {
                break;
            };
            match runs.get(&instance_id) {
                Some(run) if run.token == token => (
                    true,
                    run.healthy,
                    run.stop_requested,
                    run.recovery_triggered,
                ),
                _ => (false, false, false, false),
            }
        };
        if !alive || healthy || stopped || recovered {
            break;
        }
        let recent = fs::metadata(&log_path)
            .and_then(|meta| meta.modified())
            .map(|modified| match modified.duration_since(launch_time) {
                Ok(_) => true,
                Err(error) => error.duration() < Duration::from_millis(500),
            })
            .unwrap_or(false);
        if !recent {
            continue;
        }
        let Ok(bytes) = fs::read(&log_path) else {
            continue;
        };
        let content = String::from_utf8_lossy(&bytes);
        let lines: Vec<&str> = content.lines().collect();
        // 新一次启动会覆盖 latest.log；行数变少说明文件被重写，从头再看。
        if lines.len() < 2 {
            continue;
        }
        let mut stop = false;
        for line in lines {
            if line_marks_game_started(line) {
                let mut started = None;
                if let Ok(mut runs) = state.runs.lock() {
                    if let Some(run) = runs.get_mut(&instance_id) {
                        if run.token == token && !run.healthy && !run.stop_requested {
                            run.healthy = true;
                            started = Some(run.started_at);
                        }
                    }
                }
                if let Some(started_at) = started {
                    mark_launch_healthy(&app, &instance_id, started_at);
                }
                stop = true;
                break;
            }
            if line_indicates_fatal_startup(line) {
                handle_fatal_startup_line(&app, &state, &instance_id, token);
                stop = true;
                break;
            }
        }
        if stop {
            break;
        }
    });
}

/// 游戏进程在启动阶段崩溃时的恢复流程：回退未验证的模组升级备份，然后自动重新启动一次。
async fn recover_from_startup_crash(
    app: tauri::AppHandle,
    state: LaunchState,
    instance_id: String,
    code: Option<i32>,
) {
    let code_text = code
        .map(|value| value.to_string())
        .unwrap_or_else(|| "错误界面/无退出码".into());
    state.push_log(
        &instance_id,
        &format!("[Aurora] 检测到游戏启动崩溃（退出码 {code_text}），尝试自动回退最近升级的模组…"),
    );
    let _ = app.emit(
        "game-log",
        GameLogPayload {
            instance_id: instance_id.clone(),
            line: format!(
                "[Aurora] 检测到游戏启动崩溃（退出码 {code_text}），尝试自动回退最近升级的模组…"
            ),
        },
    );
    let instance = read_instances(&app)
        .ok()
        .and_then(|list| list.into_iter().find(|item| item.id == instance_id));
    let Some(instance) = instance else {
        state.push_log(&instance_id, "[Aurora] 自动回退失败：实例不存在");
        let _ = app.emit(
            "game-log",
            GameLogPayload {
                instance_id: instance_id.clone(),
                line: "[Aurora] 自动回退失败：实例不存在".into(),
            },
        );
        emit_game_exit(&app, &state, &instance_id, code, true);
        return;
    };
    let mods_dir = PathBuf::from(&instance.directory).join("mods");
    let backup_ids = auto_rollback_backup_ids(&app, &instance_id, &mods_dir);
    if backup_ids.is_empty() {
        let line = "[Aurora] 没有找到可自动回退的模组升级备份；请查看日志或崩溃报告。";
        state.push_log(&instance_id, line);
        let _ = app.emit(
            "game-log",
            GameLogPayload {
                instance_id: instance_id.clone(),
                line: line.into(),
            },
        );
        emit_game_exit(&app, &state, &instance_id, code, true);
        return;
    }
    let start_line = format!(
        "[Aurora] 找到 {} 个未验证的模组升级备份：{}，正在回退…",
        backup_ids.len(),
        backup_ids.join("、")
    );
    state.push_log(&instance_id, &start_line);
    let _ = app.emit(
        "game-log",
        GameLogPayload {
            instance_id: instance_id.clone(),
            line: start_line,
        },
    );
    match mod_rollback_core(&mods_dir, &backup_ids) {
        Ok(result) => {
            let mut parts = vec![format!(
                "已自动回退 {} 个升级备份：恢复 {} 个旧文件，移除 {} 个新文件",
                backup_ids.len(),
                result.restored.len(),
                result.removed.len()
            )];
            if !result.warnings.is_empty() {
                parts.push(result.warnings.join("；"));
            }
            let message = parts.join("；");
            let done_line = format!("[Aurora] {message}");
            state.push_log(&instance_id, &done_line);
            let _ = app.emit(
                "game-log",
                GameLogPayload {
                    instance_id: instance_id.clone(),
                    line: done_line,
                },
            );
            let _ = app.emit(
                "mod-auto-rollback",
                AutoRollbackPayload {
                    instance_id: instance_id.clone(),
                    backups: backup_ids,
                    restored: result.restored,
                    removed: result.removed,
                    warnings: result.warnings,
                    message,
                },
            );
            let relaunch_line = "[Aurora] 自动回退完成，正在重新启动游戏…";
            state.push_log(&instance_id, relaunch_line);
            let _ = app.emit(
                "game-log",
                GameLogPayload {
                    instance_id: instance_id.clone(),
                    line: relaunch_line.into(),
                },
            );
            match launch_instance_inner(app.clone(), state.clone(), instance_id.clone(), false).await
            {
                Ok(_) => {}
                Err(error) => {
                    let fail_line = format!("[Aurora] 自动回退后重新启动失败：{error}");
                    state.push_log(&instance_id, &fail_line);
                    let _ = app.emit(
                        "game-log",
                        GameLogPayload {
                            instance_id: instance_id.clone(),
                            line: fail_line,
                        },
                    );
                    emit_game_exit(&app, &state, &instance_id, code, true);
                }
            }
        }
        Err(error) => {
            let fail_line = format!("[Aurora] 自动回退失败：{error}");
            state.push_log(&instance_id, &fail_line);
            let _ = app.emit(
                "game-log",
                GameLogPayload {
                    instance_id: instance_id.clone(),
                    line: fail_line,
                },
            );
            emit_game_exit(&app, &state, &instance_id, code, true);
        }
    }
}

fn android_boot_log(app: &tauri::AppHandle, state: &LaunchState, instance_id: &str, line: &str) {
    state.push_log(instance_id, line);
    // 安卓上 stdout/stderr 会被系统转进 logcat，这条是 adb 侧唯一能逐字读到分阶段结论的通道；
    // 界面日志面板要翻页，长行读不全。
    eprintln!("[aurora-boot] {line}");
    let _ = app.emit(
        "game-log",
        GameLogPayload {
            instance_id: instance_id.to_string(),
            line: line.to_string(),
        },
    );
}

/// 读一个安卓系统属性。空串就是「没设过 / 读不到」，这两件事在这条路上无法区分，
/// 所以属性通道只当触发口用，不当数据通道。
#[cfg(target_os = "android")]
fn debug_prop(name: &str) -> String {
    let mut buf = [0u8; 92];
    let Ok(cname) = std::ffi::CString::new(name) else {
        return String::new();
    };
    // 属性值上限本来就是 92 字节，`__system_property_get` 返回写进去的字符数（不含 NUL）。
    let n = unsafe {
        libc::__system_property_get(cname.as_ptr(), buf.as_mut_ptr().cast::<libc::c_char>())
    };
    if n <= 0 {
        return String::new();
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..(n as usize).min(end)])
        .trim()
        .to_string()
}

/// test17：把「进程内启动」做成开机自动触发，绕开界面那一下点击。
///
/// 为什么必须绕开：test16 崩溃之后 WebView 会停在旧帧上。连拍两张截图，四秒里只有状态栏
/// 时钟那 48×18 像素在动，页面内容一个像素都没变；`input tap` 又确实是投给了这个窗口
/// （logcat 原文 `MIUIInput ... ViewRootImpl windowName 'com.aurora.launcher/…MainActivity',
/// { action=ACTION_DOWN … }`），可就是换不来一次 invoke。也就是说「点按钮」在崩溃之后不再是
/// 可复现的输入，而后面每一轮都得靠它复现同一个崩溃。这里只换触发方式，调的仍是按钮那条
/// `launch_instance_inner`——崩溃现场若因此变了，那本身就是结论。
///
/// 两条通道：属性不落文件、不受属主影响；文件是给属性被 SELinux 挡住时留的后路。
/// 值可以是实例 id，`1`/空表示「用第一个实例」，`off`/`read` 只回显可读性、不启动。
#[cfg(target_os = "android")]
fn android_auto_launch(app: tauri::AppHandle) {
    // 包名写死，和 `android_sdl.rs` 里那两处 Activity 名同源；这个目录 adb 建得、app 读得，
    // 都不需要任何运行时权限。
    let marker = std::path::PathBuf::from(
        "/storage/emulated/0/Android/data/com.aurora.launcher/files/aurora-auto-launch.txt",
    );
    let prop = debug_prop("debug.aurora.inproc");
    let file = std::fs::read_to_string(&marker)
        .map(|text| text.trim().to_string())
        .unwrap_or_default();
    if prop.is_empty() && file.is_empty() {
        return;
    }
    let wanted = if prop.is_empty() { file.clone() } else { prop.clone() };
    println!(
        "[aurora-boot] 自动触发标记：属性 debug.aurora.inproc={} 文件={} 取用={wanted}",
        if prop.is_empty() { "<空/读不到>" } else { prop.as_str() },
        if file.is_empty() { "<空/读不到>" } else { file.as_str() },
    );
    if matches!(wanted.to_ascii_lowercase().as_str(), "off" | "read") {
        println!("[aurora-boot] 只验通道可读性，不启动");
        return;
    }
    let instances = match read_instances(&app) {
        Ok(list) => list,
        Err(error) => {
            println!("[aurora-boot] 自动启动读不到实例列表：{error}");
            return;
        }
    };
    let instance_id = if wanted.is_empty() || wanted == "1" {
        match instances.first() {
            Some(item) => item.id.clone(),
            None => {
                println!("[aurora-boot] 自动启动：一个实例都没有");
                return;
            }
        }
    } else {
        wanted.clone()
    };
    if !instances.iter().any(|item| item.id == instance_id) {
        println!(
            "[aurora-boot] 自动启动：标记里的实例 {instance_id} 不在列表里（现有 {} 个）",
            instances.len()
        );
        return;
    }
    // 一次性：读完就删，免得以后每次开机都自己往崩溃点上撞。属性要清得另外 `setprop ""`。
    let _ = std::fs::remove_file(&marker);
    println!("[aurora-boot] 自动触发已排上：实例 {instance_id}（与点「进程内启动」同一条链）");
    tauri::async_runtime::spawn(async move {
        // 等 4 秒再动：人点按钮本来也是开机十几秒之后的事，而 `startActivity` 抢在
        // SDL 那侧「Surface 已就绪」之前发出去没有意义。
        tokio::time::sleep(std::time::Duration::from_secs(4)).await;
        let state = app.state::<LaunchState>().inner().clone();
        match launch_instance_inner(app, state, instance_id, true).await {
            Ok(text) => println!("[aurora-boot] 自动启动返回：{text}"),
            Err(error) => println!("[aurora-boot] 自动启动结束：{error}"),
        }
    });
}

/// 安卓的进程内启动：真 classpath → URLClassLoader → 在 EGL 已 current 的 Surface 线程上
/// 反射调 Minecraft 的 `main`。它既不下载也不 exec（APK 里不允许），目的就是把这条链走到
/// 哪一步、第一次真实报错是什么，原样写进实例日志。
///
/// 排队之后必须等：命令线程返回时 Surface 还没建，Java 侧的分阶段结论要过一两秒才落。
async fn android_launch_in_process(
    app: &tauri::AppHandle,
    state: &LaunchState,
    instance_id: &str,
    context: launch::LaunchContext,
) -> Result<String, String> {
    state.set_status(instance_id, "preparing");
    // 资源索引先补上：MC 只读本地那份 `<assets>/indexes/<id>.json`，缺了就在 Bootstrap 里崩，
    // 报出来的是「Unable to download assets」这种看不出根因的话。索引 1–3 MB，值得当场取。
    match http_client(app) {
        Ok(client) => {
            let line = match launch::prefetch_asset_index(&context, &client).await {
                Ok(text) => text,
                Err(error) => format!("{error}（继续启动，缺资源会另报）"),
            };
            android_boot_log(app, state, instance_id, &format!("资源：{line}"));
            // JNA 的 Android 原生层。MC 26.4 起 `NativeLibrariesBootstrap.loadLibraries` 第一个
            // 动作就是无条件加载 JNA，而版本 JSON 只给 jna 留了 glibc 分类器——机上缺这颗
            // bionic 的 `libjnidispatch.so`，MC 就只报一句 `library "libc.so.6" not found` 然后
            // 写 crash report。位置要和 boot_android 里 `jna.boot.library.path` 指的那个目录一致，
            // 所以先算一遍只读计划再落文件。
            match launch::plan_android(&context) {
                Ok(plan) => {
                    let abi = crate::android_boot::abi_dir_for_this_process();
                    let jna = match launch::prefetch_jna_native(&plan, &client, abi).await {
                        Ok(text) => text,
                        Err(error) => format!("{error}（继续启动，JNA 会退回 jar 里那颗 glibc 的）"),
                    };
                    android_boot_log(app, state, instance_id, &format!("JNA：{jna}"));
                    // 四组实体库（OpenAL / FreeType / shaderc / SPIRV-Cross）加它们的传递依赖。
                    // 这一步和 JNA 那颗同一套做法：启动前按 manifest 校验 sha256 取到实例 natives
                    // 目录，不进 APK 也不碰 Mojang 的 jar 校验链。取不到也照样往下走，让下面的
                    // 九库预检用 linker 的原话告诉我们缺哪颗。
                    let natives = match launch::prefetch_android_natives(&plan, &client, abi).await {
                        Ok(text) => text,
                        Err(error) => format!("{error}（继续启动，缺的库会在预检里点名）"),
                    };
                    android_boot_log(app, state, instance_id, &format!("组件：{natives}"));
                }
                Err(error) => android_boot_log(
                    app,
                    state,
                    instance_id,
                    &format!("JNA：算启动计划失败，跳过预取：{error}"),
                ),
            }
            // 资源对象。test18 的实机结论：索引齐了也没用，MC 26.x 的 LinkFS 只挂本地
            // `objects/xx/<sha1>`，缺一颗就在第一次资源重载里 `NoSuchFileException`，
            // 而那之前窗口 / Vulkan / swapchain 全建好了。下不动照样放行，让游戏的报错点名。
            let line = match launch::prefetch_asset_objects(
                &context,
                &client,
                &|progress| {
                    android_boot_log(app, state, instance_id, &format!("资源对象：{progress}"))
                },
            )
            .await
            {
                Ok(text) => text,
                Err(error) => format!("{error}（继续启动，缺资源会另报）"),
            };
            android_boot_log(app, state, instance_id, &format!("资源对象：{line}"));
        }
        Err(error) => android_boot_log(
            app,
            state,
            instance_id,
            &format!("资源：建下载客户端失败，跳过索引预取：{error}"),
        ),
    }
    let app_clone = app.clone();
    // 起 JVM 是几十到几百毫秒的 dlopen + 建堆，放到 blocking 线程池里，别占着异步 worker。
    let attempt = tauri::async_runtime::spawn_blocking(move || {
        android_boot::attempt(&app_clone, &context)
    })
    .await
    .map_err(|error| format!("启动任务线程中断：{error}"))?;
    android_boot_log(
        app,
        state,
        instance_id,
        &format!("【进程内启动·{}】{}", attempt.stage, attempt.message),
    );
    // detail 里是「已放好 liblwjgl.so / 没有 / 失败原因」这类根因，只进界面日志的话
    // release 包在 adb 侧就什么都读不到，上一次就是这么空过去的。
    if !attempt.detail.trim().is_empty() {
        android_boot_log(
            app,
            state,
            instance_id,
            &format!("细节：{}", attempt.detail.trim()),
        );
    }
    if let Some(plan) = attempt.plan.as_ref() {
        android_boot_log(
            app,
            state,
            instance_id,
            &format!(
                "计划：mainClass {} · 要求 Java {} · jar {} 条（缺 {}）· natives 可解压 {} 个（缺原生包 {}）· 游戏参数 {} 个 · 资源 {} · natives 目录 {}",
                plan.main_class,
                plan.required_java,
                plan.classpath.len() + if plan.client_jar.is_empty() { 0 } else { 1 },
                plan.missing.len(),
                plan.native_jobs.len(),
                plan.missing_natives.len(),
                plan.game_args.len(),
                if plan.assets_ready { "已就绪" } else { "未下载" },
                plan.natives_dir,
            ),
        );
        if !plan.missing.is_empty() {
            android_boot_log(
                app,
                state,
                instance_id,
                &format!("缺的库：{}", plan.missing.iter().take(8).cloned().collect::<Vec<_>>().join("、")),
            );
        }
        for note in &plan.notes {
            android_boot_log(app, state, instance_id, &format!("提示：{note}"));
        }
    }
    if !attempt.ok {
        state.set_status(instance_id, "exited");
        return Err(attempt.message);
    }
    let mut chain = String::new();
    for _ in 0..30 {
        chain = android_boot::last_result(app);
        if !chain.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
    state.set_status(instance_id, "exited");
    if chain.is_empty() {
        android_boot_log(
            app,
            state,
            instance_id,
            "没等到 Surface 线程的结论：页面没打开，或 main 还占着那条线程。",
        );
        return Err("已排队进程内启动，但没等到 Java 侧结论。".to_string());
    }
    android_boot_log(app, state, instance_id, &format!("【Java 链】{chain}"));
    Err(format!("进程内启动链已跑完，结论见实例日志：{chain}"))
}

#[tauri::command]
async fn launch_instance(
    app: tauri::AppHandle,
    state: tauri::State<'_, LaunchState>,
    instance_id: String,
) -> Result<String, String> {
    launch_instance_inner(app, state.inner().clone(), instance_id, true).await
}

async fn launch_instance_inner(
    app: tauri::AppHandle,
    state: LaunchState,
    instance_id: String,
    allow_auto_recover: bool,
) -> Result<String, String> {
    ensure_download_allowed()?;
    let instance = read_instances(&app)?
        .into_iter()
        .find(|item| item.id == instance_id)
        .ok_or_else(|| "实例不存在".to_string())?;
    let settings = read_settings(&app);
    let account = auth::launch_account(&app).await?;
    let mut ai_args: Vec<String> = Vec::new();
    if settings.ai_enabled {
        match ai::ensure_server(&app, &account.name) {
            Ok(args) => ai_args = args,
            Err(error) => {
                let _ = app.emit(
                    "game-log",
                    GameLogPayload {
                        instance_id: instance_id.clone(),
                        line: format!("[AI] 伙伴服务启动失败：{error}"),
                    },
                );
            }
        }
    }
    let instance_dir = PathBuf::from(&instance.directory);
    let game_dir = instance_dir.join("game");
    let shared_root = if settings.shared_game_dir.trim().is_empty() {
        None
    } else {
        let path = PathBuf::from(settings.shared_game_dir.trim());
        if !path.exists() {
            return Err(format!("共享游戏目录不存在：{}", path.display()));
        }
        Some(path)
    };
    let assets_root = shared_root
        .as_ref()
        .map(|root| root.join("assets"))
        .unwrap_or_else(|| game_dir.join("assets"));
    let libraries_root = game_dir.join("libraries");
    let version_id = instance
        .launch_version_id
        .clone()
        .unwrap_or_else(|| instance.minecraft_version.clone());
    // 安卓 APK 不能 execve 自己 data 目录里的 java（targetSdk 29+），所以那边从来不起子进程：
    // 要么把 .mrpack 交给外部运行层，要么走进程内启动链（下面 context 建好之后分支出去）。
    // 先查版本文件，否则空实例也会被交接走，运行层拿到的只是一具壳。
    if cfg!(target_os = "android") {
        let json = game_dir
            .join("versions")
            .join(&version_id)
            .join(format!("{version_id}.json"));
        if !json.exists() {
            return Err(format!(
                "实例「{}」还没装上版本 {version_id}（找不到 {}），请先在「安装包」页面安装游戏版本或加载器。",
                instance.name,
                json.display()
            ));
        }
    }
    ensure_forge_install_files(&instance, &libraries_root)?;
    let context = launch::LaunchContext {
        instance_dir: instance_dir.clone(),
        game_dir,
        assets_root,
        libraries_root,
        shared_root,
        version_id,
        java: instance.java_path.clone().map(PathBuf::from),
        memory_mb: instance.memory_mb,
        username: account.name,
        uuid: account.uuid,
        access_token: account.access_token,
        user_type: account.user_type,
        client_id: account.client_id,
        xuid: account.xuid,
        authlib: account.authlib,
        ai_args,
        download_source: settings.download_source,
        proxy: settings.proxy,
        pipeline: normalize_pipeline(&settings.launch_pipeline),
        jvm_optimize: settings.jvm_optimize,
        jvm_gc: normalize_jvm_gc(&settings.jvm_gc),
        extra_jvm_args: settings.extra_jvm_args.clone(),
        extra_game_args: settings.extra_game_args.clone(),
        window_width: settings.window_width.clamp(100, 7680),
        window_height: settings.window_height.clamp(100, 4320),
        fullscreen: settings.window_fullscreen,
        runtime_root: Some(data_dir(&app)?.join("runtime")),
        runtime_mode: settings.runtime_mode.clone(),
    };
    if cfg!(target_os = "android") {
        return android_launch_in_process(&app, &state, &instance_id, context).await;
    }
    state.set_status(&instance_id, "preparing");
    state.push_log(&instance_id, "[Aurora] 开始准备启动文件");
    let report_state = state.clone();
    let report_app = app.clone();
    let report_id = instance_id.clone();
    let report = move |message: &str| {
        report_state.push_log(&report_id, message);
        let _ = report_app.emit(
            "game-log",
            GameLogPayload {
                instance_id: report_id.clone(),
                line: message.to_string(),
            },
        );
    };
    let prepared = match launch::prepare(&context, &report).await {
        Ok(prepared) => prepared,
        Err(error) => {
            state.set_status(&instance_id, "exited");
            return Err(error);
        }
    };
    // 启动前先把坏档修掉，再为每个世界留一份快照（指纹未变则跳过）。
    if settings.world_backup_enabled {
        state.push_log(&instance_id, "[Aurora] 正在检查存档并准备回退点…");
        let guard_app = app.clone();
        let guard_dir = instance_dir.clone();
        let guard_id = instance_id.clone();
        let keep = settings.world_backup_keep;
        let max_mb = settings.world_backup_max_mb;
        let auto = settings.world_rollback_auto;
        let guard_report = tauri::async_runtime::spawn_blocking(move || {
            worlds::pre_launch_guard(&guard_dir, keep as usize, max_mb, auto)
        })
        .await
        .map_err(|e| format!("存档快照任务失败：{e}"))?;
        if guard_report.is_empty() {
            state.push_log(&instance_id, "[Aurora] 存档正常，回退点已是最新");
        } else {
            worlds::notify(&guard_app, &guard_id, &guard_report);
        }
    }
    state.push_log(&instance_id, "[Aurora] 启动 Java 进程");
    let token = state.next_run_token();
    let started_at = now_unix_seconds();
    if let Ok(mut runs) = state.runs.lock() {
        runs.insert(
            instance_id.clone(),
            LaunchRun {
                token,
                started_at,
                healthy: false,
                stop_requested: false,
                allow_auto_recover,
                recovery_triggered: false,
            },
        );
    }
    let line_state = state.clone();
    let line_app = app.clone();
    let line_id = instance_id.clone();
    let on_line = Arc::new(move |line: String| {
        if line_marks_game_started(&line) {
            let mut started = None;
            if let Ok(mut runs) = line_state.runs.lock() {
                if let Some(run) = runs.get_mut(&line_id) {
                    if run.token == token && !run.healthy && !run.stop_requested {
                        run.healthy = true;
                        started = Some(run.started_at);
                    }
                }
            }
            if let Some(started_at) = started {
                mark_launch_healthy(&line_app, &line_id, started_at);
            }
        }
        let fatal = line_indicates_fatal_startup(&line);
        line_state.push_log(&line_id, &line);
        let _ = line_app.emit(
            "game-log",
            GameLogPayload {
                instance_id: line_id.clone(),
                line,
            },
        );
        if fatal {
            handle_fatal_startup_line(&line_app, &line_state, &line_id, token);
        }
    });
    let exit_state = state.clone();
    let exit_app = app.clone();
    let exit_id = instance_id.clone();
    let world_dir = instance_dir.clone();
    let world_backup_enabled = settings.world_backup_enabled;
    let world_rollback_auto = settings.world_rollback_auto;
    let world_keep = settings.world_backup_keep;
    let on_exit = Arc::new(move |code: Option<i32>| {
        let run = {
            match exit_state.runs.lock() {
                Ok(mut runs) => {
                    if runs.get(&exit_id).map(|run| run.token == token).unwrap_or(false) {
                        runs.remove(&exit_id)
                    } else {
                        None
                    }
                }
                Err(_) => None,
            }
        };
        if let Ok(mut pids) = exit_state.pids.lock() {
            if pids
                .get(&exit_id)
                .map(|(_, pid_token)| *pid_token == token)
                .unwrap_or(false)
            {
                pids.remove(&exit_id);
            }
        }
        // 本次运行的记录已被恢复流程接管（或已被新启动替换）时不再重复发退出事件。
        let Some(run) = run else {
            return;
        };
        if run.recovery_triggered {
            return;
        }
        let logs = exit_state
            .logs
            .lock()
            .ok()
            .and_then(|logs| logs.get(&exit_id).cloned())
            .unwrap_or_default();
        let failed = code.map(|value| value != 0).unwrap_or(true);
        let startup_crash = !run.healthy
            && !run.stop_requested
            && (failed || logs_indicate_startup_crash(&logs));
        if startup_crash && run.allow_auto_recover {
            // 保持“准备中”状态，恢复流程回退完成后会直接重新启动游戏。
            exit_state.set_status(&exit_id, "preparing");
            let recover_app = exit_app.clone();
            let recover_state = exit_state.clone();
            let recover_id = exit_id.clone();
            std::thread::spawn(move || {
                tauri::async_runtime::block_on(recover_from_startup_crash(
                    recover_app,
                    recover_state,
                    recover_id,
                    code,
                ));
            });
            return;
        }
        if startup_crash && !run.allow_auto_recover {
            let line =
                "[Aurora] 自动回退后游戏再次启动失败，已停止自动重试；请查看日志或崩溃报告。";
            exit_state.push_log(&exit_id, line);
            let _ = exit_app.emit(
                "game-log",
                GameLogPayload {
                    instance_id: exit_id.clone(),
                    line: line.into(),
                },
            );
        }
        emit_game_exit(&exit_app, &exit_state, &exit_id, code, startup_crash);
        // 崩档检测放在退出事件之后，避免压缩/回退拖住界面。
        // 启动崩溃由模组回退流程接管（它会立即重启），这里只处理“进了世界才坏”的情况。
        if world_backup_enabled && !startup_crash {
            let watch_app = exit_app.clone();
            let watch_id = exit_id.clone();
            let watch_dir = world_dir.clone();
            let watch_logs = logs.clone();
            std::thread::spawn(move || {
                let restores = worlds::recover_after_session(
                    &watch_dir,
                    started_at,
                    &watch_logs,
                    world_keep as usize,
                    world_rollback_auto,
                );
                worlds::notify_restores(&watch_app, &watch_id, &restores);
            });
        }
    });
    let launch_time = SystemTime::now();
    let log_path = instance_dir.join("logs").join("latest.log");
    let pid = match launch::spawn(&prepared, on_line, on_exit) {
        Ok(pid) => pid,
        Err(error) => {
            if let Ok(mut runs) = state.runs.lock() {
                runs.remove(&instance_id);
            }
            state.set_status(&instance_id, "exited");
            return Err(error);
        }
    };
    // 先检查本次运行是否仍在进行，避免进程秒退时把退出回调刚设置的“准备中/已退出”覆盖回“运行中”。
    let still_active = if let Ok(runs) = state.runs.lock() {
        if runs
            .get(&instance_id)
            .map(|run| run.token == token && !run.recovery_triggered && !run.stop_requested)
            .unwrap_or(false)
        {
            if let Ok(mut pids) = state.pids.lock() {
                pids.insert(instance_id.clone(), (pid, token));
            }
            state.set_status(&instance_id, "running");
            true
        } else {
            false
        }
    } else {
        false
    };
    if still_active {
        spawn_game_log_watcher(
            app.clone(),
            state.clone(),
            instance_id.clone(),
            token,
            log_path,
            launch_time,
        );
        // 日志标记缺失时的兜底：进程存活超过启动观察期即视为启动成功，避免后续误回退。
        let timer_state = state.clone();
        let timer_app = app.clone();
        let timer_id = instance_id.clone();
        std::thread::spawn(move || {
            std::thread::sleep(STARTUP_HEALTHY_GRACE);
            let mut started = None;
            if let Ok(mut runs) = timer_state.runs.lock() {
                if let Some(run) = runs.get_mut(&timer_id) {
                    if run.token == token && !run.healthy && !run.stop_requested {
                        run.healthy = true;
                        started = Some(run.started_at);
                    }
                }
            }
            if let Some(started_at) = started {
                mark_launch_healthy(&timer_app, &timer_id, started_at);
            }
        });
    }
    Ok(pid.to_string())
}

#[tauri::command]
fn kill_instance(
    state: tauri::State<'_, LaunchState>,
    instance_id: String,
) -> Result<(), String> {
    let pid = state
        .pids
        .lock()
        .ok()
        .and_then(|pids| pids.get(&instance_id).map(|(pid, _)| *pid))
        .ok_or_else(|| "没有正在运行的游戏进程".to_string())?;
    // 标记为用户主动停止，退出回调不会把它当作启动崩溃去自动回退。
    if let Ok(mut runs) = state.runs.lock() {
        if let Some(run) = runs.get_mut(&instance_id) {
            run.stop_requested = true;
        }
    }
    let mut command = Command::new("taskkill");
    command.args(["/PID", &pid.to_string(), "/T", "/F"]);
    hide_console(&mut command);
    if let Err(error) = command.output() {
        // taskkill 没能执行时撤销标记，后续真正的崩溃仍可自动回退。
        if let Ok(mut runs) = state.runs.lock() {
            if let Some(run) = runs.get_mut(&instance_id) {
                run.stop_requested = false;
            }
        }
        return Err(format!("结束进程失败：{error}"));
    }
    state.set_status(&instance_id, "stopped");
    Ok(())
}

#[tauri::command]
async fn install_loader(
    app: tauri::AppHandle,
    instance_id: String,
    loader: String,
    version: String,
) -> Result<loaders::LoaderInstallResult, String> {
    loaders::install(app, instance_id, loader, version).await
}

#[tauri::command]
async fn import_instance_pack(
    app: tauri::AppHandle,
    instance_id: String,
    path: String,
) -> Result<packs::ImportResult, String> {
    packs::import_pack(app, instance_id, path).await
}

#[tauri::command]
fn import_instance_world(
    app: tauri::AppHandle,
    instance_id: String,
    path: String,
) -> Result<String, String> {
    packs::import_world(app, instance_id, path)
}

#[tauri::command]
fn export_instance_pack(
    app: tauri::AppHandle,
    instance_id: String,
    path: String,
) -> Result<String, String> {
    packs::export_pack(app, instance_id, path)
}

#[tauri::command]
fn handoff_instance_pack(app: tauri::AppHandle, instance_id: String) -> Result<handoff::HandoffResult, String> {
    handoff::export_and_share(app, instance_id)
}

#[tauri::command]
fn handoff_share_file(path: String) -> Result<handoff::HandoffResult, String> {
    handoff::share_existing(path)
}

#[tauri::command]
async fn android_runtime_status(
    app: tauri::AppHandle,
) -> Result<android_runtime::RuntimeStatus, String> {
    android_runtime::status(&app).await
}

#[tauri::command]
async fn android_runtime_install(
    app: tauri::AppHandle,
) -> Result<android_runtime::RuntimeStatus, String> {
    android_runtime::install(&app).await
}

#[tauri::command]
async fn android_runtime_selftest(
    app: tauri::AppHandle,
) -> Result<android_runtime::BootReport, String> {
    android_runtime::self_test(&app).await
}

/// 起一次进程内 EGL 渲染探测页（里程碑一：Surface → ANativeWindow → 画得出帧）。
#[tauri::command]
fn android_gl_probe() -> Result<String, String> {
    android_gl::start_gl_probe()
}

/// 读回上一次渲染探测的结论。
#[tauri::command]
fn android_gl_status() -> String {
    android_gl::gl_probe_status()
}

#[tauri::command]
fn device_probe(app: tauri::AppHandle) -> Result<device::DeviceProbe, String> {
    device::probe(&app)
}

#[tauri::command]
fn pick_pack_file() -> Option<String> {
    packs::pick_pack()
}

#[tauri::command]
fn pick_world_file() -> Option<String> {
    packs::pick_world()
}

#[tauri::command]
fn pick_export_file(default_name: String) -> Option<String> {
    packs::pick_export(&default_name)
}

#[tauri::command]
fn pick_folder() -> Option<String> {
    packs::pick_folder()
}

#[tauri::command]
fn pick_java_file() -> Option<String> {
    picker::pick_file("Java", &["exe"])
}

#[tauri::command]
fn pick_save_export(default_name: String) -> Option<String> {
    picker::save_file("备份世界", &["zip"], &format!("{default_name}.zip"))
}

#[tauri::command]
fn pick_content_file(kind: String) -> Option<String> {
    let (title, extensions): (&str, &[&str]) = match kind.as_str() {
        "shader" => ("光影包", &["zip"]),
        "resourcepack" => ("资源包", &["zip"]),
        "schematic" => ("投影原理图", &["litematic", "schem", "schematic", "nbt"]),
        _ => return None,
    };
    picker::pick_file(title, extensions)
}

#[tauri::command]
fn list_accounts(app: tauri::AppHandle) -> Vec<auth::AccountView> {
    auth::list(&app)
}

#[tauri::command]
fn add_offline_account(app: tauri::AppHandle, name: String) -> Result<auth::AccountView, String> {
    auth::add_offline(&app, &name)
}

#[tauri::command]
fn set_active_account(app: tauri::AppHandle, id: String) -> Result<(), String> {
    auth::set_active(&app, &id)
}

#[tauri::command]
fn remove_account(app: tauri::AppHandle, id: String) -> Result<(), String> {
    auth::remove(&app, &id)
}

#[tauri::command]
async fn ms_start_login(app: tauri::AppHandle) -> Result<auth::DeviceCode, String> {
    auth::start_login(&app).await
}

#[tauri::command]
async fn ms_poll_login(
    app: tauri::AppHandle,
    device_code: String,
) -> Result<auth::PollResult, String> {
    auth::poll_login(&app, &device_code).await
}

#[tauri::command]
async fn ms_check_client_id(
    app: tauri::AppHandle,
    client_id: String,
) -> Result<auth::ClientIdCheck, String> {
    auth::check_client_id(&app, &client_id).await
}

#[tauri::command]
fn ai_get_settings(app: tauri::AppHandle) -> Result<ai::AiSettingsView, String> {
    Ok(ai::get_settings_view(&app))
}

#[tauri::command]
async fn ai_save_settings(
    app: tauri::AppHandle,
    settings: ai::AiSettingsInput,
) -> Result<ai::AiSettingsView, String> {
    ai::save_settings(&app, settings)
}

#[tauri::command]
async fn ai_test_chat(
    app: tauri::AppHandle,
    message: String,
) -> Result<ai::AiReply, String> {
    ai::test_chat(&app, &message).await
}

#[tauri::command]
async fn ai_install_companion(
    app: tauri::AppHandle,
    instance_id: String,
) -> Result<String, String> {
    ai::install_companion(&app, &instance_id).await
}

#[tauri::command]
async fn mp_host(
    app: tauri::AppHandle,
    state: tauri::State<'_, multiplayer::MultiplayerState>,
) -> Result<multiplayer::MpStatus, String> {
    multiplayer::host(&app, state.inner()).await
}

#[tauri::command]
async fn mp_join(
    app: tauri::AppHandle,
    state: tauri::State<'_, multiplayer::MultiplayerState>,
    code: String,
) -> Result<multiplayer::MpStatus, String> {
    multiplayer::join(&app, state.inner(), &code).await
}

#[tauri::command]
fn mp_stop(
    state: tauri::State<'_, multiplayer::MultiplayerState>,
) -> Result<multiplayer::MpStatus, String> {
    Ok(multiplayer::stop(state.inner()))
}

#[tauri::command]
fn mp_status(
    state: tauri::State<'_, multiplayer::MultiplayerState>,
) -> Result<multiplayer::MpStatus, String> {
    Ok(multiplayer::status(state.inner()))
}

#[tauri::command]
async fn yggdrasil_login(
    app: tauri::AppHandle,
    server: String,
    username: String,
    password: String,
) -> Result<yggdrasil::LoginOutcome, String> {
    yggdrasil::login(&app, &server, &username, &password).await
}

#[tauri::command]
fn yggdrasil_select(
    app: tauri::AppHandle,
    pending_id: String,
    profile_id: String,
) -> Result<auth::AccountView, String> {
    yggdrasil::select(&app, &pending_id, &profile_id)
}

#[tauri::command]
async fn littleskin_oauth_start(app: tauri::AppHandle) -> Result<yggdrasil::OauthDevice, String> {
    yggdrasil::oauth_start(&app).await
}

#[tauri::command]
async fn littleskin_oauth_poll(
    app: tauri::AppHandle,
    device_code: String,
) -> Result<yggdrasil::OauthPoll, String> {
    yggdrasil::oauth_poll(&app, &device_code).await
}

pub fn smoke_launch(
    shared_root: &str,
    version_id: &str,
    java: &str,
    username: &str,
    seconds: u64,
    pipeline: &str,
    jvm_optimize: bool,
) -> Result<String, String> {
    let shared = PathBuf::from(shared_root);
    if !shared.exists() {
        return Err("共享目录不存在".into());
    }
    let temp = std::env::temp_dir().join(format!("aurora-smoke-{}", unix_now()));
    let instance_dir = temp.join("instance");
    let game_dir = instance_dir.join("game");
    fs::create_dir_all(&game_dir).map_err(|e| e.to_string())?;
    let context = launch::LaunchContext {
        instance_dir: instance_dir.clone(),
        game_dir: game_dir.clone(),
        assets_root: shared.join("assets"),
        libraries_root: game_dir.join("libraries"),
        shared_root: Some(shared),
        version_id: version_id.into(),
        java: Some(PathBuf::from(java)),
        memory_mb: 2048,
        username: username.into(),
        uuid: auth::offline_uuid(username),
        access_token: "0".into(),
        user_type: "legacy".into(),
        client_id: String::new(),
        xuid: String::new(),
        authlib: None,
        ai_args: Vec::new(),
        download_source: "official".into(),
        proxy: String::new(),
        pipeline: pipeline.into(),
        jvm_optimize,
        jvm_gc: "g1".into(),
        extra_jvm_args: String::new(),
        extra_game_args: String::new(),
        window_width: 854,
        window_height: 480,
        fullscreen: false,
        runtime_root: None,
        runtime_mode: "auto".into(),
    };
    let result = tauri::async_runtime::block_on(launch::smoke(&context, seconds));
    result
}

#[cfg(test)]
mod modrinth_download_tests {
    use super::*;

    #[test]
    fn mirror_url_maps_cdn_path() {
        let url = "https://cdn.modrinth.com/data/nmoqTijg/versions/X/x.jar";
        assert_eq!(
            modrinth_mirror_url(url).as_deref(),
            Some("https://mc.qlm.org.cn/modrinth-cdn/data/nmoqTijg/versions/X/x.jar")
        );
        assert_eq!(modrinth_mirror_url("https://example.com/a.jar"), None);
    }

    #[test]
    fn source_order_prefers_faster_probe() {
        let url = "https://cdn.modrinth.com/data/a/versions/1/a.jar";
        let mirror = modrinth_mirror_url(url).unwrap();
        assert!(pick_mirror_first(Some(Duration::from_millis(400)), Some(Duration::from_millis(80))));
        assert!(!pick_mirror_first(Some(Duration::from_millis(80)), Some(Duration::from_millis(400))));
        assert!(pick_mirror_first(None, Some(Duration::from_millis(400))));
        assert!(!pick_mirror_first(Some(Duration::from_millis(400)), None));
        assert!(!pick_mirror_first(None, None));
        assert_eq!(
            ordered_modrinth_urls(url, &mirror, true),
            vec![mirror.clone(), url.to_string()]
        );
        assert_eq!(ordered_modrinth_urls(url, &mirror, false)[0], url);
    }

    #[test]
    fn content_range_start_parses() {
        assert_eq!(parse_content_range_start("bytes 100-199/200"), Some(100));
        assert_eq!(parse_content_range_start("bytes 0-0/12345"), Some(0));
        assert_eq!(parse_content_range_start("bytes */200"), None);
        assert_eq!(parse_content_range_start("garbage"), None);
    }
}

#[cfg(test)]
mod resource_download_tests {
    use super::*;
    use sha1::Digest;

    /// 本地 mock HTTP 服务器：`support_range` 为 false 时忽略 Range 一律 200。
    fn spawn_mock_server(body: Vec<u8>, support_range: bool) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr").to_string();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = match stream {
                    Ok(stream) => stream,
                    Err(_) => break,
                };
                let mut buf = Vec::new();
                loop {
                    let mut chunk = [0u8; 4096];
                    let read = match stream.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(read) => read,
                        Err(_) => break,
                    };
                    buf.extend_from_slice(&chunk[..read]);
                    if buf.windows(4).any(|window| window == b"\r\n\r\n") {
                        break;
                    }
                }
                let text = String::from_utf8_lossy(&buf).to_ascii_lowercase();
                let start = text
                    .lines()
                    .find(|line| line.starts_with("range:"))
                    .and_then(|line| line.split_once("bytes=").map(|(_, value)| value.to_string()))
                    .and_then(|value| value.split('-').next().unwrap_or("0").parse::<usize>().ok());
                if let (Some(start), true) = (start, support_range) {
                    let start = start.min(body.len());
                    let slice = &body[start..];
                    let _ = stream.write_all(
                        format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{}/{}\r\nConnection: close\r\n\r\n",
                            slice.len(),
                            body.len().saturating_sub(1),
                            body.len()
                        )
                        .as_bytes(),
                    );
                    let _ = stream.write_all(slice);
                } else {
                    let _ = stream.write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        )
                        .as_bytes(),
                    );
                    let _ = stream.write_all(&body);
                }
            }
        });
        format!("http://{addr}/file.jar")
    }

    fn test_client() -> reqwest::Client {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .expect("client")
    }

    fn temp_target(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "aurora-resource-test-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        dir.join("mod.jar")
    }

    fn sha1_hex(data: &[u8]) -> String {
        hex::encode(sha1::Sha1::digest(data))
    }

    fn body() -> Vec<u8> {
        (0..=255u8).cycle().take(300_000).collect()
    }

    #[tokio::test]
    async fn download_writes_and_verifies_hash() {
        let body = body();
        let url = spawn_mock_server(body.clone(), true);
        let target = temp_target("full");
        let hash = ResourceHash::Sha1(sha1_hex(&body));
        download_resource_with(
            &test_client(),
            &[url],
            &target,
            body.len() as u64,
            &hash,
            "mod.jar",
            &mut |_, _| {},
        )
        .await
        .expect("download");
        assert_eq!(fs::read(&target).unwrap(), body);
        assert!(!target.with_extension("aurora.part").exists());
        let _ = fs::remove_dir_all(target.parent().unwrap());
    }

    #[tokio::test]
    async fn download_resumes_from_part() {
        let body = body();
        let url = spawn_mock_server(body.clone(), true);
        let target = temp_target("resume");
        let half = body.len() / 2;
        fs::write(target.with_extension("aurora.part"), &body[..half]).expect("seed part");
        let hash = ResourceHash::Sha1(sha1_hex(&body));
        download_resource_with(
            &test_client(),
            &[url],
            &target,
            body.len() as u64,
            &hash,
            "mod.jar",
            &mut |_, _| {},
        )
        .await
        .expect("resume");
        assert_eq!(fs::read(&target).unwrap(), body);
        let _ = fs::remove_dir_all(target.parent().unwrap());
    }

    #[tokio::test]
    async fn download_resets_when_server_ignores_range() {
        let body = body();
        let url = spawn_mock_server(body.clone(), false);
        let target = temp_target("no-range");
        let half = body.len() / 2;
        fs::write(target.with_extension("aurora.part"), &body[..half]).expect("seed part");
        let hash = ResourceHash::Sha1(sha1_hex(&body));
        download_resource_with(
            &test_client(),
            &[url],
            &target,
            body.len() as u64,
            &hash,
            "mod.jar",
            &mut |_, _| {},
        )
        .await
        .expect("full");
        assert_eq!(fs::read(&target).unwrap(), body);
        let _ = fs::remove_dir_all(target.parent().unwrap());
    }

    #[tokio::test]
    async fn download_skips_existing_verified_file() {
        let body = body();
        let target = temp_target("skip");
        fs::write(&target, &body).expect("seed target");
        // 不可达地址：若没有提前跳过会直接失败。
        let hash = ResourceHash::Sha1(sha1_hex(&body));
        download_resource_with(
            &test_client(),
            &["http://127.0.0.1:9/file.jar".to_string()],
            &target,
            body.len() as u64,
            &hash,
            "mod.jar",
            &mut |_, _| {},
        )
        .await
        .expect("skip");
        let _ = fs::remove_dir_all(target.parent().unwrap());
    }
}

#[cfg(test)]
mod dependency_summary_tests {
    use super::*;

    #[test]
    fn parse_dependency_summaries_maps_fields() {
        let value = serde_json::json!([
            {
                "id": "nmoqTijg",
                "project_id": "AbC123",
                "slug": "sophisticated-core",
                "title": "Sophisticated Core",
                "description": "Library mod",
                "icon_url": "https://example.com/icon.png"
            },
            { "id": "x", "slug": "no-title" }
        ]);
        let out = parse_dependency_summaries(&value);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].project_id, "AbC123");
        assert_eq!(out[0].title, "Sophisticated Core");
        assert_eq!(out[0].slug, "sophisticated-core");
        assert_eq!(out[0].icon_url.as_deref(), Some("https://example.com/icon.png"));
    }

    #[test]
    fn parse_dependency_summaries_tolerates_garbage() {
        assert!(parse_dependency_summaries(&serde_json::json!(null)).is_empty());
        assert!(parse_dependency_summaries(&serde_json::json!([])).is_empty());
        assert!(parse_dependency_summaries(&serde_json::json!({"a":1})).is_empty());
    }

    #[test]
    fn version_dependency_parse_defaults() {
        let v: VersionDependency =
            serde_json::from_str(r#"{"project_id":"abc","dependency_type":"required"}"#)
                .expect("parse");
        assert_eq!(v.project_id, "abc");
        assert_eq!(v.dependency_type, "required");
        // 缺字段不报错（serde default）
        let v: VersionDependency = serde_json::from_str(r#"{}"#).expect("parse");
        assert!(v.project_id.is_empty());
    }
}

#[cfg(test)]
mod github_token_tests {
    use super::*;
    use std::sync::{Mutex, MutexGuard};

    // 测试会改写进程级环境变量，cargo test 默认并行跑，互相干扰会在 CI 上
    // 偶发「匿名请求带出 Authorization」的误报，这里统一串行。
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn env_guard() -> MutexGuard<'static, ()> {
        ENV_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[test]
    fn github_token_empty_env_is_none() {
        let _guard = env_guard();
        // 未设置时返回 None（匿名请求），不影响默认行为。
        // 不在这里断言具体值——环境可能已有 AURORA_GITHUB_TOKEN；
        // 只验证空字符串被过滤。
        std::env::remove_var("AURORA_GITHUB_TOKEN");
        let saved = std::env::var("AURORA_GITHUB_TOKEN");
        std::env::set_var("AURORA_GITHUB_TOKEN", "");
        assert_eq!(github_api_token(), None);
        match saved {
            Ok(value) => std::env::set_var("AURORA_GITHUB_TOKEN", value),
            Err(_) => std::env::remove_var("AURORA_GITHUB_TOKEN"),
        }
    }

    #[test]
    fn github_api_request_sets_auth_header_only_with_token() {
        let _guard = env_guard();
        let client = reqwest::Client::new();
        // 匿名：只有 UA/Accept，无 Authorization。
        let saved = std::env::var("AURORA_GITHUB_TOKEN");
        std::env::remove_var("AURORA_GITHUB_TOKEN");
        let request = github_api_request(&client, "https://api.github.com/repos/x/y")
            .build()
            .unwrap();
        assert!(request.headers().get("Authorization").is_none());
        assert_eq!(
            request
                .headers()
                .get("User-Agent")
                .and_then(|value| value.to_str().ok()),
            Some(launcher_user_agent().as_str())
        );
        // 有 token：Authorization 为 Bearer 形式。
        std::env::set_var("AURORA_GITHUB_TOKEN", "ghp_test123");
        let request = github_api_request(&client, "https://api.github.com/repos/x/y")
            .build()
            .unwrap();
        assert_eq!(
            request.headers().get("Authorization").unwrap(),
            "Bearer ghp_test123"
        );
        match saved {
            Ok(value) => std::env::set_var("AURORA_GITHUB_TOKEN", value),
            Err(_) => std::env::remove_var("AURORA_GITHUB_TOKEN"),
        }
    }

    #[test]
    fn github_public_request_never_sets_auth_header() {
        let _guard = env_guard();
        let client = reqwest::Client::new();
        std::env::set_var("AURORA_GITHUB_TOKEN", "ghp_test123");
        let request = github_public_request(&client, "https://api.github.com/repos/x/y")
            .build()
            .unwrap();
        assert!(request.headers().get("Authorization").is_none());
        std::env::remove_var("AURORA_GITHUB_TOKEN");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_id_keeps_only_portable_characters() {
        assert_eq!(safe_id("My World!/../x"), "My-World-----x");
    }

    #[test]
    fn safe_filename_rejects_traversal() {
        assert_eq!(safe_filename(".."), None);
        assert_eq!(safe_filename("a/../../b.jar"), Some("b.jar".into()));
        #[cfg(windows)]
        assert_eq!(safe_filename("evil\\..\\x.jar"), Some("x.jar".into()));
        #[cfg(not(windows))]
        assert_eq!(safe_filename("evil\\..\\x.jar"), None);
        assert_eq!(
            safe_filename("ok-mod 1.2.jar"),
            Some("ok-mod 1.2.jar".into())
        );
    }

    #[test]
    fn download_source_keeps_custom_mirror() {
        // 回归：旧 save_settings 会把 custom:<base> 静默重置成 official，
        // 自定义镜像设置保存后即失效。
        assert_eq!(
            normalize_download_source("custom:https://mc.elingfeng.com"),
            "custom:https://mc.elingfeng.com"
        );
        assert_eq!(normalize_download_source("bmclapi"), "bmclapi");
        assert_eq!(normalize_download_source("auto"), "auto");
        assert_eq!(normalize_download_source("official"), "official");
        // 空地址的 custom 视为未配置，回官方。
        assert_eq!(normalize_download_source("custom:"), "official");
        assert_eq!(normalize_download_source("custom:  "), "official");
        // 未知值兜底。
        assert_eq!(normalize_download_source("junk"), "official");
    }

    #[test]
    fn cjk_queries_route_through_mcim() {
        assert!(contains_cjk("背包"));
        assert!(contains_cjk("杰哥的极限整合"));
        assert!(contains_cjk("mixed英文背包"));
        assert!(!contains_cjk("backpack"));
        assert!(!contains_cjk(""));
        assert!(!contains_cjk(" furniture")); // 纯 ASCII 空格

        let urls = modrinth_search_candidates("背包");
        assert_eq!(urls.len(), 3);
        assert!(urls[0].starts_with("https://mod.mcimirror.top/modrinth/v2/search"));
        assert_eq!(urls[1], format!("{MODRINTH_MIRROR_URL}/search"));
        assert_eq!(urls[2], MODRINTH_SEARCH_URL);
        // 英文查询：自建反代优先，官方兜底。
        assert_eq!(
            modrinth_search_candidates("backpack"),
            vec![
                format!("{MODRINTH_MIRROR_URL}/search"),
                MODRINTH_SEARCH_URL.to_string()
            ]
        );

        // CurseForge：中文走 MCIM（免 Key）→ 自建代理（免 Key）→ 官方兜底；
        // 自定义代理端点优先。英文：自建代理 → 官方（需 Key）。
        let cf = curseforge_search_candidates("背包", None);
        assert_eq!(cf.len(), 3);
        assert!(cf[0].starts_with("https://mod.mcimirror.top/curseforge/v1/mods/search"));
        assert_eq!(cf[1], format!("{CF_PROXY_BASE}/v1/mods/search"));
        assert_eq!(cf[2], CURSEFORGE_SEARCH_URL);
        let cf_proxy = curseforge_search_candidates("背包", Some("http://127.0.0.1:9999"));
        assert_eq!(cf_proxy, vec!["http://127.0.0.1:9999/search".to_string()]);
        assert_eq!(
            curseforge_search_candidates("backpack", None),
            vec![
                format!("{CF_PROXY_BASE}/v1/mods/search"),
                CURSEFORGE_SEARCH_URL.to_string()
            ]
        );
    }

    #[test]
    fn mcim_cf_garbage_response_detected() {
        // searchFilter 被服务端忽略时的典型形态：全量热门列表，
        // 没有任何条目的名称/摘要包含查询词（2026-11-29 实测）。
        let garbage = serde_json::json!({
            "pagination": { "totalCount": 10000u64 },
            "data": [
                { "id": 1u64, "name": "GeckoLib", "summary": "A library mod" },
                { "id": 2u64, "name": "Just Enough Items (JEI)", "summary": "Item and recipe viewer" }
            ]
        });
        assert!(!cf_search_response_relevant("背包", &garbage));
        assert!(!cf_search_response_relevant("Create", &garbage));
        // 正常镜像响应：有条目包含查询词，判为可用。
        let good = serde_json::json!({
            "data": [ { "id": 3u64, "name": "旅行背包", "summary": "A backpack mod" } ]
        });
        assert!(cf_search_response_relevant("背包", &good));
        // 匹配大小写不敏感（官方搜索同样不区分大小写）。
        assert!(cf_search_response_relevant("jei", &garbage));
        // 空查询是浏览模式，本来就没有过滤，不判废。
        assert!(cf_search_response_relevant("", &garbage));
        assert!(cf_search_response_relevant("  ", &garbage));
        // data 缺失/非列表 → 视为不相关，走官方兜底。
        assert!(!cf_search_response_relevant("背包", &serde_json::json!({})));
    }

    #[test]
    fn curseforge_slug_matches_project_conventions() {
        assert_eq!(cf_slug("Sophisticated Core"), "sophisticated-core");
        assert_eq!(cf_slug("Traveler's Backpack"), "travelers-backpack");
        assert_eq!(cf_slug("JEI"), "jei");
        assert_eq!(cf_slug("  !!!  "), "");
        assert_eq!(cf_slug("Create: Stuff 'N Additions"), "create-stuff-n-additions");
    }

    #[test]
    fn curseforge_name_normalize_ignores_punctuation() {
        assert_eq!(cf_normalize("Sophisticated Core"), "sophisticatedcore");
        assert_eq!(
            cf_normalize("Sophisticated Core (Unofficial Fabric port)"),
            "sophisticatedcoreunofficialfabricport"
        );
    }

    #[test]
    fn curseforge_acronym_and_name_match() {
        assert_eq!(cf_acronym("Just Enough Items"), "jei");
        assert_eq!(cf_acronym("Applied Energistics 2"), "ae2");
        assert_eq!(cf_acronym("Sophisticated Core"), "sc");
        assert_eq!(cf_acronym("Create"), "c");
        // IC2 在 CF 叫 Industrial Craft（百科英文名多一个 2）。
        assert!(cf_name_matches("industrialcraft2", "industrialcraft"));
        assert!(cf_name_matches("jei", "jei"));
        // 短名不做前缀匹配，防 Core/CoreLib 之类误报。
        assert!(!cf_name_matches("core", "corelib"));
        assert!(cf_name_matches(
            "sophisticatedcore",
            "sophisticatedcorelegacy"
        ));
    }

    #[test]
    fn curseforge_item_maps_to_discover_item() {
        let item = serde_json::json!({
            "id": 618298u64,
            "name": "Sophisticated Core",
            "slug": "sophisticated-core",
            "summary": "Library mod for Sophisticated mods",
            "downloadCount": 123456u64,
            "dateModified": "2026-01-01T00:00:00Z",
            "links": { "websiteUrl": "https://www.curseforge.com/minecraft/mc-mods/sophisticated-core" },
            "logo": { "url": "https://example.com/logo.png" },
            "categories": [ { "name": "Library" } ],
            "latestFilesIndexes": [
                { "gameVersion": "1.20.1", "modLoader": 1u64 },
                { "gameVersion": "1.20.1", "modLoader": 4u64 }
            ]
        });
        let mapped = cf_item_to_discover_item(&item, "mod", true);
        assert!(mapped.precise);
        assert_eq!(mapped.source, "CurseForge");
        assert_eq!(mapped.id, "618298");
        assert_eq!(mapped.slug, "sophisticated-core");
        assert_eq!(mapped.name, "Sophisticated Core");
        assert_eq!(mapped.downloads, 123456);
        assert_eq!(mapped.categories, vec!["Library".to_string()]);
        assert_eq!(mapped.game_versions, vec!["1.20.1".to_string()]);
        assert!(mapped.loaders.contains(&"Forge".to_string()));
        assert!(mapped.loaders.contains(&"Fabric".to_string()));
        assert_eq!(mapped.kind, "mod");
    }

    #[test]
    fn pipeline_and_gc_normalize_to_whitelist() {
        assert_eq!(normalize_pipeline("native"), "native");
        assert_eq!(normalize_pipeline("compat"), "compat");
        assert_eq!(normalize_pipeline("junk"), "native");
        assert_eq!(normalize_jvm_gc("zgc"), "zgc");
        assert_eq!(normalize_jvm_gc("off"), "off");
        assert_eq!(normalize_jvm_gc("g1"), "g1");
        assert_eq!(normalize_jvm_gc("junk"), "g1");
    }

    #[test]
    fn ui_theme_normalize_to_whitelist() {
        assert_eq!(normalize_ui_theme("dark"), "dark");
        assert_eq!(normalize_ui_theme("light"), "light");
        assert_eq!(normalize_ui_theme("system"), "system");
        // 空值（旧 settings.json 无该字段）与未知值回落 dark。
        assert_eq!(normalize_ui_theme(""), "dark");
        assert_eq!(normalize_ui_theme("junk"), "dark");
    }

    #[test]
    fn curseforge_host_allowlist_blocks_other_origins() {
        let allowed = |url: &str| {
            reqwest::Url::parse(url)
                .map(|parsed| is_allowed_curseforge_download_url(&parsed))
                .unwrap_or(false)
        };
        assert!(allowed("https://mediafilez.forgecdn.net/files/1/2/mod.jar"));
        assert!(allowed("https://edge.forgecdn.net/files/1/2/mod.jar"));
        assert!(allowed("https://media.forgecdn.net/files/1/2/mod.jar"));
        assert!(!allowed("https://example.com/mod.jar"));
        assert!(!allowed("http://edge.forgecdn.net/mod.jar"));
        assert!(!allowed("https://forgecdn.net.evil.example/mod.jar"));
    }

    #[test]
    fn installer_hosts_are_restricted() {
        assert!(allowed_installer_host("maven.fabricmc.net"));
        assert!(allowed_installer_host("maven.minecraftforge.net"));
        assert!(allowed_installer_host("maven.neoforged.net"));
        assert!(!allowed_installer_host("example.com"));
        assert!(!allowed_installer_host("fabricmc.net.evil.example"));
    }

    #[test]
    fn image_types_are_restricted() {
        assert!(allowed_image_type("image/jpeg"));
        assert!(allowed_image_type("image/png"));
        assert!(!allowed_image_type("text/html"));
        assert!(!allowed_image_type("image/svg+xml"));
    }

    #[test]
    fn modrinth_host_allowlist_blocks_other_origins() {
        let allowed = |url: &str| {
            reqwest::Url::parse(url)
                .map(|parsed| is_allowed_modrinth_download_url(&parsed))
                .unwrap_or(false)
        };
        assert!(allowed(
            "https://cdn.modrinth.com/data/abc/versions/1/mod.jar"
        ));
        assert!(!allowed("https://modrinth.com.evil.example/mod.jar"));
        assert!(!allowed("http://cdn.modrinth.com/mod.jar"));
    }
}

#[cfg(test)]
mod forge_install_check_tests {
    use super::*;

    fn instance(loader: &str, forge_version: &str) -> Instance {
        Instance {
            id: "test".into(),
            name: "test".into(),
            minecraft_version: "1.20.1".into(),
            loader: loader.into(),
            loader_version: Some(forge_version.into()),
            directory: String::new(),
            state: "ready".into(),
            java_path: None,
            memory_mb: 2048,
            created_at: 0,
            launch_version_id: Some(format!("1.20.1-forge-{forge_version}")),
        }
    }

    #[test]
    fn forge_install_dir_required() {
        let root = std::env::temp_dir().join(format!(
            "aurora-forge-check-{}",
            std::process::id()
        ));
        let libraries = root.join("libraries");
        let instance = instance("forge", "47.4.28");
        assert!(ensure_forge_install_files(&instance, &libraries).is_err());
        std::fs::create_dir_all(
            libraries.join("net/minecraftforge/forge/1.20.1-47.4.28"),
        )
        .unwrap();
        assert!(ensure_forge_install_files(&instance, &libraries).is_ok());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn vanilla_instance_skips_check() {
        assert!(ensure_forge_install_files(&instance("vanilla", ""), Path::new("Z:/none")).is_ok());
    }
}

#[cfg(test)]
mod mod_upgrade_tests {
    use super::*;

    fn mk_version(id: &str, version_type: &str, date: &str) -> ResourceVersion {
        ResourceVersion {
            id: id.into(),
            name: id.into(),
            version_number: id.into(),
            game_versions: vec!["1.20.1".into()],
            loaders: vec!["forge".into()],
            files: vec![ResourceFile {
                filename: format!("mod-{id}.jar"),
                url: format!("https://cdn.modrinth.com/data/p/versions/{id}/mod-{id}.jar"),
                primary: true,
                size: 100,
                hashes: serde_json::json!({ "sha512": "abc" }),
            }],
            dependencies: vec![],
            version_type: Some(version_type.into()),
            date_published: Some(date.into()),
            project_id: Some("proj".into()),
        }
    }

    #[test]
    fn murmur2_matches_reference_vectors() {
        assert_eq!(murmur2_32(b"", 0), 0);
        assert_eq!(murmur2_32(b"", 1), 0x5bd1_5e36);
        assert_eq!(murmur2_32(b"a", 1), 0x2550_b18c);
        assert_eq!(murmur2_32(b"ab", 1), 0x64e1_50ee);
        assert_eq!(murmur2_32(b"abc", 1), 0x60a4_fcc1);
        assert_eq!(murmur2_32(b"abcd", 1), 0xc93f_7a16);
        assert_eq!(murmur2_32(b"abcde", 1), 0xcec8_5d7e);
        assert_eq!(murmur2_32(b"Hello, world!", 1), 0x63a2_7f49);
    }

    #[test]
    fn curseforge_fingerprint_strips_whitespace_only() {
        // 空白字节被剔除，反斜杠不做转换。
        assert_eq!(
            curseforge_fingerprint_bytes(b"a b\tc\r\nd"),
            murmur2_32(b"abcd", 1)
        );
        assert_eq!(curseforge_fingerprint_bytes(b"a\\b"), murmur2_32(b"a\\b", 1));
        assert_ne!(curseforge_fingerprint_bytes(b"a\\b"), murmur2_32(b"a/b", 1));
    }

    #[test]
    fn curseforge_fingerprint_file_matches_bytes() {
        let root = std::env::temp_dir().join(format!("aurora-fp-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let path = root.join("sample.jar");
        let data: Vec<u8> = (0u32..=255).map(|b| b as u8).cycle().take(5000).collect();
        fs::write(&path, &data).unwrap();
        assert_eq!(
            curseforge_fingerprint_file(&path),
            Some(curseforge_fingerprint_bytes(&data))
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn modrinth_target_prefers_newer_release_and_never_downgrades() {
        let versions = vec![
            mk_version("old-release", "release", "2025-01-01T00:00:00Z"),
            mk_version("new-release", "release", "2026-01-01T00:00:00Z"),
            mk_version("newer-beta", "beta", "2026-06-01T00:00:00Z"),
        ];
        // 当前是正式版 → 只挑正式版（即便 beta 更新）。
        let target = pick_modrinth_target(
            &versions,
            "1.20.1",
            Some("forge"),
            "release",
            "2025-01-01T00:00:00Z",
            "old-release",
        )
        .unwrap();
        assert_eq!(target.id, "new-release");
        // 已是最新 → None。
        assert!(pick_modrinth_target(
            &versions,
            "1.20.1",
            Some("forge"),
            "release",
            "2026-01-01T00:00:00Z",
            "new-release"
        )
        .is_none());
        // 当前是 beta → 可在全部版本里取最新，但不会降级到更旧的正式版。
        let target = pick_modrinth_target(
            &versions,
            "1.20.1",
            Some("forge"),
            "beta",
            "2026-05-01T00:00:00Z",
            "older-beta",
        )
        .unwrap();
        assert_eq!(target.id, "newer-beta");
        assert!(pick_modrinth_target(
            &versions,
            "1.20.1",
            Some("forge"),
            "beta",
            "2026-07-01T00:00:00Z",
            "current"
        )
        .is_none());
        // 加载器不匹配 → None。
        assert!(pick_modrinth_target(
            &versions,
            "1.20.1",
            Some("fabric"),
            "release",
            "2025-01-01T00:00:00Z",
            "old-release"
        )
        .is_none());
    }

    #[test]
    fn curseforge_target_filters_loader_and_release() {
        let mk = |id: u64, rt: &str, date: &str, loaders: &[&str]| CurseForgeFile {
            id,
            mod_id: 1,
            display_name: format!("file {id}"),
            file_name: format!("mod-{id}.jar"),
            file_length: 10,
            download_url: Some(format!("https://edge.forgecdn.net/files/{id}/mod-{id}.jar")),
            release_type: rt.into(),
            game_versions: loaders.iter().map(|s| s.to_string()).collect(),
            mod_loader: None,
            sha1: None,
            file_fingerprint: None,
            file_date: Some(date.into()),
        };
        let files = vec![
            mk(1, "release", "2025-01-01T00:00:00Z", &["1.20.1", "Forge"]),
            mk(2, "release", "2026-01-01T00:00:00Z", &["1.20.1", "Forge"]),
            mk(3, "beta", "2026-06-01T00:00:00Z", &["1.20.1", "Forge"]),
            mk(4, "release", "2026-09-01T00:00:00Z", &["1.20.1", "Fabric"]),
        ];
        let target = pick_curseforge_target(
            &files,
            "1.20.1",
            Some("Forge"),
            "release",
            "2025-01-01T00:00:00Z",
            1,
        )
        .unwrap();
        assert_eq!(target.id, 2);
        assert!(pick_curseforge_target(
            &files,
            "1.20.1",
            Some("Forge"),
            "release",
            "2026-01-01T00:00:00Z",
            2
        )
        .is_none());
        let target =
            pick_curseforge_target(&files, "1.20.1", Some("Forge"), "beta", "2026-05-01T00:00:00Z", 9)
                .unwrap();
        assert_eq!(target.id, 3);
    }

    #[test]
    fn backup_replaces_old_files_and_keeps_other_files() {
        let root = std::env::temp_dir().join(format!("aurora-upgrade-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let mods = root.join("mods");
        fs::create_dir_all(&mods).unwrap();
        fs::write(mods.join("mod-1.0.jar"), b"old-jar").unwrap();
        fs::write(mods.join("keep.jar"), b"keep").unwrap();

        let backup = backup_upgrade_files(&mods, &["mod-1.0.jar".into()], "mod-1.0.jar").unwrap();
        assert!(backup.join("mod-1.0.jar").is_file());
        assert_eq!(fs::read(backup.join("mod-1.0.jar")).unwrap(), b"old-jar");

        fs::write(mods.join("mod-2.0.jar"), b"new-jar").unwrap();
        let warnings = remove_old_mod_files(&mods, &["mod-1.0.jar".into()], "mod-2.0.jar");
        assert!(warnings.is_empty());
        assert!(!mods.join("mod-1.0.jar").exists());
        assert!(mods.join("mod-2.0.jar").is_file());
        assert!(mods.join("keep.jar").is_file());

        // 禁用状态：旧 .disabled 文件也在备份范围内，删除时不受保留目标影响。
        fs::write(mods.join("mod-1.0.jar.disabled"), b"old-disabled").unwrap();
        let backup2 =
            backup_upgrade_files(&mods, &["mod-1.0.jar.disabled".into()], "mod-2.0.jar.disabled")
                .unwrap();
        assert!(backup2.join("mod-1.0.jar.disabled").is_file());
        let warnings =
            remove_old_mod_files(&mods, &["mod-1.0.jar.disabled".into()], "mod-2.0.jar.disabled");
        assert!(warnings.is_empty());
        assert!(!mods.join("mod-1.0.jar.disabled").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn safe_mod_path_rejects_traversal() {
        let root = std::env::temp_dir().join(format!("aurora-safe-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("mods")).unwrap();
        fs::write(root.join("mods").join("ok.jar"), b"x").unwrap();
        fs::write(root.join("outside.jar"), b"x").unwrap();
        let mods = root.join("mods");
        assert!(safe_mod_path(&mods, "ok.jar").is_some());
        assert!(safe_mod_path(&mods, "../outside.jar").is_none());
        assert!(safe_mod_path(&mods, "..\\outside.jar").is_none());
        assert!(safe_mod_path(&mods, "sub/ok.jar").is_none());
        let _ = fs::remove_dir_all(&root);
    }

    fn make_test_jar(path: &Path, mod_id: &str, title: &str, version: &str) {
        let file = fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("META-INF/mods.toml", options).unwrap();
        let toml = format!(
            "modLoader=\"javafml\"\nloaderVersion=\"[47,)\"\n[[mods]]\nmodId=\"{mod_id}\"\nversion=\"{version}\"\ndisplayName=\"{title}\"\n"
        );
        zip.write_all(toml.as_bytes()).unwrap();
        zip.finish().unwrap();
    }

    #[test]
    fn mod_rollback_uses_manifest_and_marks_rolled_back() {
        let root = std::env::temp_dir().join(format!("aurora-rollback-manifest-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let mods = root.join("mods");
        let backup = mods.join("backup").join("mod-upgrade-1700000000");
        fs::create_dir_all(&backup).unwrap();
        fs::write(backup.join("demo-1.0.jar"), b"old").unwrap();
        write_upgrade_manifest(
            &backup,
            &ModUpgradeManifest {
                version: 1,
                created_at: 1700000000,
                source: "modrinth".into(),
                project_id: "p".into(),
                old_files: vec!["demo-1.0.jar".into()],
                new_files: vec!["demo-2.0.jar".into()],
                added_dependencies: vec![],
                rolled_back: false,
            },
        )
        .unwrap();
        fs::write(mods.join("demo-2.0.jar"), b"new").unwrap();
        fs::write(mods.join("keep.jar"), b"keep").unwrap();

        let list = list_mod_backups(&mods);
        assert_eq!(list.len(), 1);
        assert!(!list[0].legacy);
        assert_eq!(list[0].old_files, vec!["demo-1.0.jar"]);
        assert_eq!(list[0].new_files, vec!["demo-2.0.jar"]);

        let result = mod_rollback_core(&mods, &["mod-upgrade-1700000000".into()]).unwrap();
        assert!(result.warnings.is_empty(), "warnings: {:?}", result.warnings);
        assert_eq!(fs::read(mods.join("demo-1.0.jar")).unwrap(), b"old");
        assert!(!mods.join("demo-2.0.jar").exists());
        assert!(mods.join("keep.jar").is_file());
        let list = list_mod_backups(&mods);
        assert!(list[0].rolled_back);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn mod_rollback_legacy_backup_infers_by_mod_id_and_family() {
        let root = std::env::temp_dir().join(format!("aurora-rollback-legacy-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let mods = root.join("mods");
        let backup_id = mods.join("backup").join("mod-upgrade-1700000100");
        fs::create_dir_all(&backup_id).unwrap();
        // 改名后的新旧 jar 只能靠 modId 配对。
        make_test_jar(&backup_id.join("renamed-old-1.0.jar"), "examplemod", "Example Mod", "1.0");
        make_test_jar(&mods.join("renamed-new-2.0.jar"), "examplemod", "Example Mod", "2.0");
        // 无元数据的 jar 退化为文件名家族前缀配对。
        let backup_nometa = mods.join("backup").join("mod-upgrade-1700000200");
        fs::create_dir_all(&backup_nometa).unwrap();
        fs::write(backup_nometa.join("kotlinforforge-4.12.0-all.jar"), b"old").unwrap();
        fs::write(mods.join("kotlinforforge-4.13.0-all.jar"), b"new").unwrap();
        // 禁用状态在回退后保留。
        let backup_disabled = mods.join("backup").join("mod-upgrade-1700000300");
        fs::create_dir_all(&backup_disabled).unwrap();
        fs::write(backup_disabled.join("off-1.0.jar.disabled"), b"old-off").unwrap();
        fs::write(mods.join("off-2.0.jar.disabled"), b"new-off").unwrap();

        let list = list_mod_backups(&mods);
        assert_eq!(list.len(), 3);
        let example = list.iter().find(|b| b.id == "mod-upgrade-1700000100").unwrap();
        assert!(example.legacy);
        assert_eq!(example.new_files, vec!["renamed-new-2.0.jar"]);
        let kff = list.iter().find(|b| b.id == "mod-upgrade-1700000200").unwrap();
        assert_eq!(kff.new_files, vec!["kotlinforforge-4.13.0-all.jar"]);
        let off = list.iter().find(|b| b.id == "mod-upgrade-1700000300").unwrap();
        assert_eq!(off.new_files, vec!["off-2.0.jar.disabled"]);

        let result = mod_rollback_core(
            &mods,
            &[
                "mod-upgrade-1700000100".into(),
                "mod-upgrade-1700000200".into(),
                "mod-upgrade-1700000300".into(),
            ],
        )
        .unwrap();
        assert!(result.warnings.is_empty(), "warnings: {:?}", result.warnings);
        assert!(mods.join("renamed-old-1.0.jar").is_file());
        assert!(!mods.join("renamed-new-2.0.jar").exists());
        assert!(mods.join("kotlinforforge-4.12.0-all.jar").is_file());
        assert!(!mods.join("kotlinforforge-4.13.0-all.jar").exists());
        assert!(mods.join("off-1.0.jar.disabled").is_file());
        assert!(!mods.join("off-2.0.jar.disabled").exists());

        assert!(mod_rollback_core(&mods, &["../evil".into()]).is_err());
        assert!(mod_rollback_core(&mods, &["mod-upgrade-missing".into()]).is_err());
        assert!(mod_rollback_core(&mods, &[]).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn startup_crash_helpers_detect_markers_and_select_unproven_backups() {
        assert!(line_marks_game_started(
            "[10:00] [Render thread/INFO] [net.minecraft.client.sounds.SoundEngine/SOUNDS]: Sound engine started"
        ));
        assert!(line_marks_game_started(
            "[10:00] [Render thread/INFO] [com.mojang.blaze3d.audio.Library/]: OpenAL initialized on device OpenAL Soft"
        ));
        assert!(!line_marks_game_started(
            "[10:00] [main/ERROR] [mixin/]: Mixin apply failed mixins.superbwarfare.json:GeoModelAccessor"
        ));
        assert!(logs_indicate_startup_crash(&[
            "[main/INFO] loading".into(),
            "[Render thread/FATAL] [mixin/]: Mixin apply failed".into(),
        ]));
        assert!(logs_indicate_startup_crash(&[
            "java.lang.NullPointerException: Registry Object not present: x:y".into(),
        ]));
        assert!(!logs_indicate_startup_crash(&["[main/INFO] loading".into()]));
        assert!(line_indicates_fatal_startup(
            "[Render thread/FATAL] [net.minecraftforge.fml.ModLoader/CORE]: Error during pre-loading phase"
        ));
        assert!(line_indicates_fatal_startup(
            "[Render thread/ERROR] [net.minecraftforge.fml.ModLoader/]: Cowardly refusing to send event to a broken mod state"
        ));
        assert!(!line_indicates_fatal_startup("[main/INFO] loading"));
        let mk = |id: &str, created_at: i64, rolled_back: bool| ModBackupInfo {
            id: id.into(),
            created_at,
            legacy: false,
            rolled_back,
            old_files: vec![],
            new_files: vec![],
            added_dependencies: vec![],
            total_bytes: 0,
        };
        let backups = vec![
            mk("mod-upgrade-old", 100, false),
            mk("mod-upgrade-new", 200, false),
            mk("mod-upgrade-rolled", 300, true),
            mk("mod-upgrade-same", 150, false),
        ];
        assert_eq!(
            select_auto_rollback_backups(&backups, 150),
            vec!["mod-upgrade-new".to_string()]
        );
        assert_eq!(
            select_auto_rollback_backups(&backups, 0),
            vec![
                "mod-upgrade-old".to_string(),
                "mod-upgrade-new".to_string(),
                "mod-upgrade-same".to_string(),
            ]
        );
    }

    #[test]
    fn dependency_pick_prefers_release() {
        let versions = vec![
            mk_version("dep-old", "release", "2024-01-01T00:00:00Z"),
            mk_version("dep-new", "release", "2025-01-01T00:00:00Z"),
            mk_version("dep-beta", "beta", "2026-01-01T00:00:00Z"),
        ];
        let picked = pick_latest_modrinth_release(&versions, "1.20.1", Some("forge")).unwrap();
        assert_eq!(picked.id, "dep-new");
    }

    #[test]
    fn mod_name_heuristic_detects_installed_dependency() {
        assert!(mod_name_matches_project(
            "TerraBlender-forge-1.20.1-3.0.1.10.jar",
            "terrablender",
            "TerraBlender"
        ));
        assert!(mod_name_matches_project(
            "[实体模型特性] entity_model_features-3.3.12-1.20.1-forge.jar",
            "entity-model-features",
            "Entity Model Features"
        ));
        assert!(!mod_name_matches_project(
            "cloth-config-11.1.136-forge.jar",
            "terrablender",
            "TerraBlender"
        ));
        // 过短的 slug/title 不做匹配，避免误判。
        assert!(!mod_name_matches_project("abc.jar", "ab", "AB"));
    }

    /// 真实接口冒烟（需联网，默认忽略）：
    /// cargo test -- --ignored live_mod_update_check_smoke --nocapture
    #[tokio::test]
    #[ignore]
    async fn live_mod_update_check_smoke() {
        let client = reqwest::Client::builder()
            .user_agent("AuroraLauncher/test")
            .timeout(std::time::Duration::from_secs(45))
            .build()
            .unwrap();
        let mods_dir = PathBuf::from(r"F:\app\------1793976731\mods");
        if !mods_dir.is_dir() {
            eprintln!("skip: 实例 mods 目录不存在");
            return;
        }
        let report = mod_update_check_core(&client, None, &mods_dir, "1.20.1", "forge").await;
        println!(
            "updates={} up_to_date={} not_found={:?} errors={:?}",
            report.updates.len(),
            report.up_to_date,
            report.not_found,
            report.errors
        );
        for u in &report.updates {
            println!(
                "  UPDATE [{}] {} : {} -> {} | {} -> {} | downloadable={} deps={}",
                u.source,
                u.title,
                u.current_version,
                u.latest_version,
                u.names.join(","),
                u.filename,
                u.downloadable,
                u.dependencies
                    .iter()
                    .map(|d| format!("{}({})", d.title, d.project_id))
                    .collect::<Vec<_>>()
                    .join(",")
            );
        }
        assert!(report.errors.is_empty(), "errors: {:?}", report.errors);
        assert!(report.up_to_date > 0, "应至少有已是最新的模组");
    }

    /// 真实升级冒烟（需联网，默认忽略）：在临时目录复制旧 jar 后执行完整升级。
    /// cargo test -- --ignored live_mod_upgrade_smoke_in_temp_dir --nocapture
    #[tokio::test]
    #[ignore]
    async fn live_mod_upgrade_smoke_in_temp_dir() {
        let client = reqwest::Client::builder()
            .user_agent("AuroraLauncher/test")
            .timeout(std::time::Duration::from_secs(120))
            .build()
            .unwrap();
        let source_mods = PathBuf::from(r"F:\app\------1793976731\mods");
        let root = std::env::temp_dir().join(format!("aurora-live-upgrade-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let mods = root.join("mods");
        fs::create_dir_all(&mods).unwrap();
        let mut seeded = 0;
        for name in [
            "wthit-1.20.1-forge-8.21.1.jar",
            "moonlight-1.20-2.16.37-forge.jar",
        ] {
            let src = source_mods.join(name);
            if src.is_file() {
                fs::copy(&src, mods.join(name)).unwrap();
                seeded += 1;
            }
        }
        if seeded < 2 {
            eprintln!("skip: 源实例缺少测试用旧 jar");
            return;
        }

        let report = mod_update_check_core(&client, None, &mods, "1.20.1", "forge").await;
        println!(
            "temp check updates={} up_to_date={} not_found={:?} errors={:?}",
            report.updates.len(),
            report.up_to_date,
            report.not_found,
            report.errors
        );
        assert!(report.errors.is_empty(), "errors: {:?}", report.errors);
        assert!(!report.updates.is_empty(), "应发现可升级模组");

        let mut emit = |_label: &str, _downloaded: u64, _total: u64| {};
        let mut upgraded_modrinth = 0;
        let mut upgraded_curseforge = 0;
        for entry in &report.updates {
            if !entry.downloadable {
                continue;
            }
            println!(
                "upgrading [{}] {} : {:?} -> {}",
                entry.source, entry.title, entry.names, entry.filename
            );
            let result = mod_upgrade_core(
                &client,
                None,
                &mods,
                "1.20.1",
                "forge",
                entry.names.clone(),
                entry.source.clone(),
                entry.project_id.clone(),
                entry.latest_version_id.clone(),
                entry.dependencies.iter().map(|d| d.project_id.clone()).collect(),
                &mut emit,
            )
            .await
            .unwrap_or_else(|e| panic!("升级 {} 失败：{e}", entry.title));
            println!(
                "  installed={:?} backup={:?} warnings={:?}",
                result.installed, result.backup_dir, result.warnings
            );
            assert!(!result.installed.is_empty());
            for name in &entry.names {
                assert!(!mods.join(name).exists(), "旧文件应已移除：{name}");
            }
            assert!(
                mods.join(&result.installed[0]).is_file(),
                "新文件应存在：{}",
                result.installed[0]
            );
            assert!(PathBuf::from(result.backup_dir.unwrap()).is_dir());
            if entry.source == "modrinth" {
                upgraded_modrinth += 1;
            } else if entry.source == "curseforge" {
                upgraded_curseforge += 1;
            }
        }
        println!(
            "upgraded modrinth={} curseforge={}",
            upgraded_modrinth, upgraded_curseforge
        );
        assert!(upgraded_modrinth >= 1, "应至少完成一个 Modrinth 升级");
        assert!(upgraded_curseforge >= 1, "应至少完成一个 CurseForge 升级");
        let _ = fs::remove_dir_all(&root);
    }
}

fn load_local_env() {
    let Ok(text) = fs::read_to_string(".env") else {
        return;
    };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() || std::env::var_os(key).is_some() {
            continue;
        }
        let value = value.trim().trim_matches('"').trim_matches('\'');
        std::env::set_var(key, value);
    }
}

pub fn self_test() -> Result<String, String> {
    load_local_env();
    let appdata = std::env::var("APPDATA").map_err(|_| "APPDATA 未设置".to_string())?;
    let root = PathBuf::from(appdata).join("com.aurora.launcher");
    let mut lines = vec![format!("data_dir={}", root.display())];
    let key_path = root.join("curseforge.key");
    if key_path.exists() {
        let encrypted = fs::read(&key_path).map_err(|e| e.to_string())?;
        #[cfg(windows)]
        {
            let key = dpapi_decrypt(&encrypted)?;
            lines.push(format!(
                "curseforge_local=decrypted_ok(empty={})",
                key.trim().is_empty()
            ));
        }
        #[cfg(not(windows))]
        {
            lines.push(format!(
                "curseforge_local=plain_len={}",
                String::from_utf8_lossy(&encrypted).len()
            ));
        }
    } else {
        lines.push("curseforge_local=absent".into());
    }
    lines.push(format!("curseforge_proxy={}", curseforge_proxy().is_some()));
    lines.push(format!(
        "curseforge_env={}",
        std::env::var("CURSEFORGE_API_KEY")
            .map(|value| !value.trim().is_empty())
            .unwrap_or(false)
    ));
    Ok(lines.join("\n"))
}

/// 便携版自更新助手入口（main 在 Tauri 初始化前调用），详见 update 模块。
pub fn portable_update_helper(args: &[std::ffi::OsString]) -> Option<i32> {
    update::run_portable_update_helper(args)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    update::cleanup_portable_update_leftovers();
    load_local_env();
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(LaunchState::default())
        .manage(multiplayer::MultiplayerState::default())
        .invoke_handler(tauri::generate_handler![
            app_info,
            set_curseforge_key,
            clear_curseforge_key,
            get_settings,
            save_settings,
            test_proxy,
            fetch_sakura_background,
            list_instances,
            create_instance,
            update_instance,
            open_instance_folder,
            open_external,
            delete_instance,
            list_loaders,
            loader_versions,
            download_loader_installer,
            detect_java,
            minecraft_manifest,
            discover_resources,
            search_modrinth,
            modrinth_dependency_summaries,
            search_curseforge,
            curseforge_files,
            update::check_for_update,
            update::download_update,
            update::apply_update,
            update::apply_portable_update,
            cache::clear_game_cache,
            update::open_update_folder,
            install_curseforge_file,
            download_curseforge_file,
            install_modrinth_file,
            download_modrinth_file,
            modrinth_versions,
            instance_mod_update_check,
            instance_mod_upgrade,
            instance_mod_backups,
            instance_mod_rollback,
            get_launch_status,
            get_instance_log,
            launch_instance,
            kill_instance,
            install_loader,
            import_instance_pack,
            import_instance_world,
            export_instance_pack,
            handoff_instance_pack,
            handoff_share_file,
            android_runtime_status,
            android_runtime_install,
            android_runtime_selftest,
            android_gl_probe,
            android_gl_status,
            device_probe,
            pick_pack_file,
            pick_world_file,
            pick_export_file,
            pick_folder,
            pick_java_file,
            compat::analyze_instance_compat,
            compat::apply_instance_compat,
            compat::downgrade_instance_configs,
            compat::compat_suggestions,
            list_accounts,
            add_offline_account,
            set_active_account,
            remove_account,
            ms_start_login,
            ms_poll_login,
            ms_check_client_id,
            mp_host,
            mp_join,
            ai_get_settings,
            ai_save_settings,
            ai_test_chat,
            ai_install_companion,
            mp_stop,
            mp_status,
            yggdrasil_login,
            yggdrasil_select,
            littleskin_oauth_start,
            littleskin_oauth_poll,
            content::instance_content_summary,
            content::instance_content_list,
            content::instance_content_delete,
            content::instance_content_open_folder,
            content::instance_content_upload,
            content::instance_mod_toggle,
            content::instance_mod_toggle_many,
            content::instance_mod_metadata,
            content::instance_save_export,
            content::instance_image_preview,
            content::instance_save_open,
            worlds::instance_world_backups,
            runtime::runtime_status,
            runtime::runtime_install,
            runtime::runtime_remove,
            worlds::instance_world_backup_now,
            worlds::instance_world_restore,
            worlds::instance_world_repair,
            worlds::instance_world_backup_delete,
            content::instance_server_list,
            content::instance_server_set,
            content::instance_config_list,
            content::instance_config_read,
            content::instance_config_write,
            pick_content_file,
            pick_save_export,
            music::pick_music_files,
            music::music_import,
            music::music_list,
            music::music_read,
            music::music_delete,
            music::music_clear,
            lyrics::music_lyrics,
            lyrics::music_lyrics_remote,
            playlists::music_playlist_fetch,
            playlists::music_playlist_save,
            playlists::music_playlists_list,
            playlists::music_playlist_delete,
            playlists::music_stream_open,
            playlists::music_stream_chunk,
            changelog::app_changelog
        ])
        .setup(|app| {
            // 安卓的自动触发口（test17 起）。桌面端这个函数压根不编进去。
            #[cfg(target_os = "android")]
            android_auto_launch(app.handle().clone());
            let _ = app;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Aurora Launcher");
}
