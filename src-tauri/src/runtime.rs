//! 内置 Java 运行时：按 Mojang 官方 `javaRuntime` 清单下载并缓存 JRE，
//! 让没装 Java（或版本不匹配）的机器也能启动游戏。
//!
//! 数据源与原版启动器完全一致（同一条 `all.json` → 每个平台的
//! `manifest.json` → 逐文件 sha1），所以拿到的就是官方调优过的那份运行时，
//! 不需要额外分发任何第三方 JDK。清单里每个文件都有 `raw` / `lzma`
//! 两个变体，这里只取 `raw`：省下的带宽不到 25%，却要为此引入 lzma 解码器。

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::Emitter;

use crate::launch::{self, DownloadItem, Pipeline};

/// Mojang 的运行时产品清单，由原版启动器内置；只在 Mojang 轮换时变化。
/// 取不到时整体退化为「继续用系统 Java」，不影响启动。
pub(crate) const RUNTIME_INDEX: &str =
    "https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";

/// 跑游戏用不到的条目：`ct.sym` 是 javac 的类型符号表，`src.zip` 是 JDK 源码。
const SKIP_PREFIXES: &[&str] = &["lib/ct.sym", "lib/src.zip"];

/// (组件, 界面标签, Java 主版本)。组件名来自 Mojang 清单。
pub(crate) const COMPONENTS: [(&str, &str, u32); 3] = [
    ("java-runtime-delta", "Java 21", 21),
    ("java-runtime-gamma", "Java 17", 17),
    ("jre-legacy", "Java 8", 8),
];

/// 旧版本 JSON 只给 `majorVersion` 时的兜底组件名。
pub(crate) fn component_for_major(major: u32) -> &'static str {
    match major {
        0..=8 => "jre-legacy",
        9..=16 => "java-runtime-alpha",
        17..=20 => "java-runtime-gamma",
        21..=24 => "java-runtime-delta",
        _ => "java-runtime-epsilon",
    }
}

/// 设置里的运行时策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RuntimeMode {
    /// 系统 Java 不满足要求时才下载（默认）。
    Auto,
    /// 只要该版本声明了运行时组件就优先用内置运行时。
    Managed,
    /// 只用系统 Java。
    Off,
}

pub(crate) fn normalize_runtime_mode(value: &str) -> RuntimeMode {
    match value.trim() {
        "managed" => RuntimeMode::Managed,
        "off" => RuntimeMode::Off,
        _ => RuntimeMode::Auto,
    }
}

pub(crate) fn runtime_mode_value(mode: RuntimeMode) -> &'static str {
    match mode {
        RuntimeMode::Auto => "auto",
        RuntimeMode::Managed => "managed",
        RuntimeMode::Off => "off",
    }
}

/// Mojang 清单里的平台键。当前 CI 只产出 windows-x64 与 linux。
pub(crate) fn os_key(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("windows", "x86_64") => Some("windows-x64"),
        ("windows", "aarch64") => Some("windows-arm64"),
        ("windows", "x86") => Some("windows-x86"),
        ("linux", "x86_64") => Some("linux"),
        ("linux", "x86") => Some("linux-i386"),
        ("macos", "x86_64") => Some("mac-os"),
        ("macos", "aarch64") => Some("mac-os-arm64"),
        _ => None,
    }
}

fn current_os_key() -> Option<&'static str> {
    os_key(std::env::consts::OS, std::env::consts::ARCH)
}

/// `21.0.13.1-1` → 21，`8u51-cacert462b08` → 8，`1.8.0_51` → 8。
pub(crate) fn major_from_name(name: &str) -> Option<u32> {
    let digits: String = name.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return None;
    }
    if digits == "1" {
        let rest = name.trim_start_matches("1.");
        let second: String = rest.chars().take_while(char::is_ascii_digit).collect();
        return second.parse().ok();
    }
    digits.parse().ok()
}

/// 把清单里的相对路径安全地映射到缓存目录内：拒绝绝对路径、盘符、`..`
/// 与空段，其余原样保留（清单来自远端，等同于不可信输入）。
fn safe_rel(key: &str) -> Option<PathBuf> {
    if key.starts_with('/') || key.contains(':') || key.contains('\\') {
        return None;
    }
    let mut out = PathBuf::new();
    for part in key.split('/') {
        match part {
            "" | "." => continue,
            ".." => return None,
            other => out.push(other),
        }
    }
    if out.as_os_str().is_empty() {
        return None;
    }
    match out.components().next()? {
        Component::Normal(_) => {}
        _ => return None,
    }
    Some(out)
}

fn skipped(rel: &str) -> bool {
    SKIP_PREFIXES.iter().any(|prefix| rel.starts_with(prefix))
}

/// 目录名里的版本号只保留安全字符，避免远端字符串影响落盘路径。
fn sanitize_version(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
                ch
            } else {
                '_'
            }
        })
        .take(48)
        .collect();
    if cleaned.is_empty() { "unknown".into() } else { cleaned }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FileSpec {
    pub rel: String,
    pub url: String,
    pub sha1: String,
    pub size: u64,
    pub executable: bool,
}

/// `all.json[os][component]` → (manifest URL, 版本名)。同组件可能有多个
/// 灰度条目，优先取 `availability.progress == 100` 的那条。
pub(crate) fn manifest_ref(index: &Value, os: &str, component: &str) -> Result<(String, String), String> {
    let entries = index
        .get(os)
        .and_then(|plat| plat.get(component))
        .and_then(Value::as_array)
        .ok_or_else(|| format!("该平台没有 {component} 运行时"))?;
    let mut fallback: Option<(&Value, i64)> = None;
    for entry in entries {
        let progress = entry
            .get("availability")
            .and_then(|item| item.get("progress"))
            .and_then(Value::as_i64)
            .unwrap_or(0);
        if progress >= 100 {
            fallback = Some((entry, progress));
            break;
        }
        if fallback.map(|(_, best)| best) < Some(progress) {
            fallback = Some((entry, progress));
        }
    }
    let entry = fallback.ok_or_else(|| format!("{component} 在本平台暂无可用发布"))?;
    let url = entry
        .0
        .get("manifest")
        .and_then(|item| item.get("url"))
        .and_then(Value::as_str)
        .filter(|text| text.starts_with("https://"))
        .ok_or_else(|| "运行时清单缺少 manifest.url".to_string())?
        .to_string();
    let version = entry
        .0
        .get("version")
        .and_then(|item| item.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();
    Ok((url, version))
}

/// 每个平台 `manifest.json` 的 `files` 映射 → 待下载文件列表。
pub(crate) fn manifest_files(value: &Value) -> Vec<FileSpec> {
    let mut specs: Vec<FileSpec> = Vec::new();
    let Some(files) = value.get("files").and_then(Value::as_object) else {
        return specs;
    };
    for (key, entry) in files {
        if entry.get("type").and_then(Value::as_str) != Some("file") {
            continue;
        }
        // 只取 raw 变体：无需 lzma 解码器。
        let Some(raw) = entry
            .get("downloads")
            .and_then(|item| item.get("raw"))
            .and_then(Value::as_object)
        else {
            continue;
        };
        let pick = |field: &str| raw.get(field).and_then(Value::as_str).map(str::to_string);
        let (Some(url), Some(sha1)) = (pick("url"), pick("sha1")) else {
            continue;
        };
        if !url.starts_with("https://") {
            continue;
        }
        specs.push(FileSpec {
            rel: key.clone(),
            url,
            sha1,
            size: raw.get("size").and_then(Value::as_u64).unwrap_or(0),
            executable: entry
                .get("executable")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        });
    }
    specs.sort_by(|a, b| a.rel.cmp(&b.rel));
    specs
}

/// 生成下载计划：路径安全 + 跳过无关条目 + 统计体积。
pub(crate) fn plan(specs: &[FileSpec], root: &Path) -> (Vec<DownloadItem>, Vec<FileSpec>, u64) {
    let mut items: Vec<DownloadItem> = Vec::new();
    let mut kept: Vec<FileSpec> = Vec::new();
    let mut bytes = 0u64;
    for spec in specs {
        if skipped(&spec.rel) {
            continue;
        }
        let Some(rel) = safe_rel(&spec.rel) else { continue };
        bytes = bytes.saturating_add(spec.size);
        kept.push(spec.clone());
        items.push(DownloadItem {
            url: spec.url.clone(),
            path: root.join(rel),
            sha1: Some(spec.sha1.clone()),
            size: spec.size,
        });
    }
    (items, kept, bytes)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Marker {
    component: String,
    version: String,
    major: u32,
    files: usize,
    bytes: u64,
    source: String,
    installed_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct RuntimeInfo {
    pub component: String,
    pub version: String,
    pub major: u32,
    pub files: usize,
    pub bytes: u64,
    pub java: String,
    /// `java -version` 实测能跑起来（下载完成但缺 dll 时会暴露在这里）。
    pub working: bool,
}

fn java_bin_name() -> &'static str {
    if cfg!(windows) {
        "java.exe"
    } else {
        "java"
    }
}

/// 组件目录：<data>/runtime/<os>/<component>-<version>/
pub(crate) fn component_dir(root: &Path, os: &str, component: &str, version: &str) -> PathBuf {
    root.join(os)
        .join(format!("{component}-{}", sanitize_version(version)))
}

fn marker_path(dir: &Path) -> PathBuf {
    dir.join(".aurora-runtime.json")
}

/// 已装且标记完整的那个组件目录（取版本号最新的）。
fn installed_dir(root: &Path, os: &str, component: &str) -> Option<(PathBuf, Marker)> {
    let base = root.join(os);
    let entries = fs::read_dir(&base).ok()?;
    let mut best: Option<(PathBuf, Marker)> = None;
    for entry in entries.flatten() {
        let dir = entry.path();
        let Ok(text) = fs::read_to_string(marker_path(&dir)) else {
            continue;
        };
        let Ok(marker) = serde_json::from_str::<Marker>(&text) else {
            continue;
        };
        if marker.component != component {
            continue;
        }
        if !dir.join("bin").join(java_bin_name()).exists() {
            continue;
        }
        let newer = best
            .as_ref()
            .map(|(_, old)| marker.installed_at > old.installed_at)
            .unwrap_or(true);
        if newer {
            best = Some((dir, marker));
        }
    }
    best
}

fn write_marker(dir: &Path, marker: &Marker) -> Result<(), String> {
    let text = serde_json::to_string_pretty(marker).map_err(|e| e.to_string())?;
    let tmp = dir.join(".aurora-runtime.json.tmp");
    fs::write(&tmp, text).map_err(|e| e.to_string())?;
    fs::rename(&tmp, marker_path(dir)).map_err(|e| e.to_string())?;
    Ok(())
}

fn build_client(proxy: &str) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .user_agent(crate::launcher_user_agent())
        .timeout(Duration::from_secs(600))
        .connect_timeout(Duration::from_secs(15));
    let proxy = crate::normalized_proxy(proxy)?;
    if !proxy.is_empty() {
        builder = builder
            .proxy(reqwest::Proxy::all(&proxy).map_err(|e| format!("代理配置失败：{e}"))?);
    }
    builder.build().map_err(|e| e.to_string())
}

/// 抓取远端 JSON：按下载源给出的候选顺序逐个尝试（镜像 404 立即换下一个）。
async fn fetch_json(client: &reqwest::Client, url: &str, source: &str) -> Result<Value, String> {
    let mut last = String::from("没有可用地址");
    for candidate in launch::candidates(url, source, "") {
        match client.get(&candidate).send().await {
            Ok(response) if response.status().is_success() => {
                match response.json::<Value>().await {
                    Ok(value) => return Ok(value),
                    Err(error) => last = format!("清单解析失败：{error}"),
                }
            }
            Ok(response) => last = format!("HTTP {}", response.status().as_u16()),
            Err(error) => last = error.to_string(),
        }
    }
    Err(format!("运行时清单获取失败：{last}"))
}

/// 同一时刻只让一个安装/删除流程跑，避免设置页按钮和启动流程抢同一目录。
/// 用 tokio 的互斥锁：安装会跨 `.await` 持锁，std 的锁会让命令 future 不 Send。
fn install_mutex() -> &'static tokio::sync::Mutex<()> {
    static INSTALL_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    &INSTALL_LOCK
}

/// 确保某组件的运行时可用，返回 `bin/java` 路径。已缓存时不联网。
pub(crate) async fn ensure_java(
    root: &Path,
    proxy: &str,
    source: &str,
    component: &str,
    required_major: u32,
    report: &(dyn Fn(&str) + Send + Sync),
) -> Result<PathBuf, String> {
    let _serial = install_mutex().lock().await;
    // 组件名会进入目录名，只接受清单里出现过的那类 ASCII 标识。
    if component.is_empty()
        || !component
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        return Err(format!("运行时组件名不合法：{component}"));
    }
    let os = current_os_key().ok_or("该平台没有官方运行时，请自行安装 Java")?;
    if let Some((dir, marker)) = installed_dir(root, os, component) {
        if marker.major >= required_major {
            let java = dir.join("bin").join(java_bin_name());
            if let Some(major) = launch::java_major(&java) {
                if major >= required_major {
                    report(&format!(
                        "使用内置运行时 {component}（Java {major}，已缓存）"
                    ));
                    return Ok(java);
                }
            }
            report(&format!("内置运行时 {component} 校验失败，重新下载…"));
        }
    }
    let client = build_client(proxy)?;
    let index = fetch_json(&client, RUNTIME_INDEX, source).await?;
    let (manifest_url, version) = manifest_ref(&index, os, component)?;
    let dir = component_dir(root, os, component, &version);
    fs::create_dir_all(&dir).map_err(|e| format!("创建运行时目录失败：{e}"))?;
    let manifest = fetch_json(&client, &manifest_url, source).await?;
    let specs = manifest_files(&manifest);
    if specs.is_empty() {
        let _ = fs::remove_dir_all(&dir);
        return Err("运行时清单里没有可用文件".into());
    }
    let (items, kept, bytes) = plan(&specs, &dir);
    if items.is_empty() {
        let _ = fs::remove_dir_all(&dir);
        return Err("运行时清单的条目都不合法".into());
    }
    report(&format!(
        "正在下载内置运行时 {component}（Java {}，{} 个文件，约 {} MiB）…",
        major_from_name(&version).unwrap_or(required_major),
        items.len(),
        bytes.div_ceil(1_048_576)
    ));
    // 大文件（lib/modules 约 60 MiB）走的是启动同款并行下载 + 逐个 SHA-1 校验。
    launch::download_all(&client, items, source, "", Pipeline::Native, report).await?;
    apply_executable_bits(&dir, &kept)?;
    let java = dir.join("bin").join(java_bin_name());
    let Some(major) = launch::java_major(&java) else {
        return Err(format!(
            "内置运行时 {component} 下载完成但无法运行 {}，请改用系统 Java",
            java.display()
        ));
    };
    if major < required_major {
        return Err(format!(
            "内置运行时 {component} 是 Java {major}，低于该版本要求的 Java {required_major}"
        ));
    }
    let marker = Marker {
        component: component.to_string(),
        version: version.clone(),
        major,
        files: kept.len(),
        bytes,
        source: source.to_string(),
        installed_at: crate::unix_now() as i64,
    };
    write_marker(&dir, &marker)?;
    report(&format!(
        "内置运行时就绪：Java {major}（{}），占用约 {} MiB",
        version,
        bytes.div_ceil(1_048_576)
    ));
    Ok(java)
}

/// unix 下补可执行位；清单里 `executable` 为 true 的就是 bin/ 下的启动器
/// 与工具，缺了权限会「下载成功但无法启动」。
fn apply_executable_bits(root: &Path, specs: &[FileSpec]) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for spec in specs {
            if !spec.executable {
                continue;
            }
            let Some(rel) = safe_rel(&spec.rel) else { continue };
            let path = root.join(rel);
            if !path.exists() {
                return Err(format!("运行时文件缺失：{}", spec.rel));
            }
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
                .map_err(|e| format!("设置可执行权限失败：{e}"))?;
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (root, specs);
    }
    Ok(())
}

fn describe(dir: &Path, marker: &Marker) -> RuntimeInfo {
    let java = dir.join("bin").join(java_bin_name());
    RuntimeInfo {
        component: marker.component.clone(),
        version: marker.version.clone(),
        major: marker.major,
        files: marker.files,
        bytes: marker.bytes,
        java: java.to_string_lossy().to_string(),
        working: launch::java_major(&java).is_some(),
    }
}

/// 列出本机已缓存的运行时（按主版本降序）。
pub(crate) fn list_installed(root: &Path) -> Vec<RuntimeInfo> {
    let Some(os) = current_os_key() else {
        return Vec::new();
    };
    let base = root.join(os);
    let Ok(entries) = fs::read_dir(&base) else {
        return Vec::new();
    };
    let mut out: Vec<RuntimeInfo> = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        let Ok(text) = fs::read_to_string(marker_path(&dir)) else {
            continue;
        };
        let Ok(marker) = serde_json::from_str::<Marker>(&text) else {
            continue;
        };
        out.push(describe(&dir, &marker));
    }
    out.sort_by(|a, b| b.major.cmp(&a.major).then_with(|| a.component.cmp(&b.component)));
    out
}

/// 占用总字节（含未记录在标记里的残留目录）。
pub(crate) fn disk_bytes(root: &Path) -> u64 {
    let Some(os) = current_os_key() else {
        return 0;
    };
    walk_bytes(&root.join(os))
}

fn walk_bytes(dir: &Path) -> u64 {
    let mut total = 0u64;
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        if path.is_dir() {
            total += walk_bytes(&path);
        } else {
            total += meta.len();
        }
    }
    total
}

/// 删除某组件的全部缓存目录，返回释放的字节数。
pub(crate) async fn remove_component(root: &Path, component: &str) -> Result<u64, String> {
    let _serial = install_mutex().lock().await;
    let os = current_os_key().ok_or("该平台没有官方运行时")?;
    let base = root.join(os);
    let entries = fs::read_dir(&base).map_err(|e| format!("没有可删除的运行时缓存：{e}"))?;
    let mut freed = 0u64;
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with(&format!("{component}-")) {
            continue;
        }
        let dir = entry.path();
        freed += walk_bytes(&dir);
        fs::remove_dir_all(&dir).map_err(|e| format!("删除失败：{e}"))?;
        removed += 1;
    }
    if removed == 0 {
        return Err(format!("没有已缓存的 {component} 运行时"));
    }
    Ok(freed)
}

#[derive(Debug, Clone, Serialize)]
struct RuntimeProgress {
    component: String,
    line: String,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct RuntimeOption {
    pub component: String,
    pub label: String,
    pub major: u32,
    pub installed: bool,
    pub bytes: u64,
    pub working: bool,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct RuntimeOverview {
    pub os_key: String,
    pub supported: bool,
    pub mode: String,
    pub root: String,
    pub total_bytes: u64,
    pub installed: Vec<RuntimeInfo>,
    pub options: Vec<RuntimeOption>,
}

fn runtime_root(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    Ok(crate::data_dir(app)?.join("runtime"))
}

/// 界面用：平台是否支持、当前策略、已缓存的运行时与可选组件。
/// 异步执行：自检要 spawn 几次 `java -version`，放主线程会卡设置页。
#[tauri::command]
pub(crate) async fn runtime_status(app: tauri::AppHandle) -> Result<RuntimeOverview, String> {
    let settings = crate::read_settings(&app);
    let root = runtime_root(&app)?;
    let os = current_os_key().unwrap_or("unknown");
    let installed = list_installed(&root);
    let options = COMPONENTS
        .iter()
        .map(|(component, label, major)| {
            let found = installed.iter().find(|item| item.component == *component);
            RuntimeOption {
                component: (*component).to_string(),
                label: (*label).to_string(),
                major: *major,
                installed: found.is_some(),
                bytes: found.map(|item| item.bytes).unwrap_or(0),
                working: found.map(|item| item.working).unwrap_or(false),
            }
        })
        .collect();
    Ok(RuntimeOverview {
        os_key: os.to_string(),
        supported: current_os_key().is_some(),
        mode: runtime_mode_value(normalize_runtime_mode(&settings.runtime_mode)).to_string(),
        root: root.to_string_lossy().to_string(),
        total_bytes: disk_bytes(&root),
        installed,
        options,
    })
}

/// 主动下载某个运行时（设置页按钮）。进度通过 `runtime-progress` 事件回报。
#[tauri::command]
pub(crate) async fn runtime_install(
    app: tauri::AppHandle,
    component: String,
) -> Result<RuntimeInfo, String> {
    let component = component.trim().to_string();
    let (_, label, major) = COMPONENTS
        .iter()
        .find(|(name, _, _)| *name == component)
        .ok_or_else(|| format!("不支持的运行时组件：{component}"))?;
    let settings = crate::read_settings(&app);
    let root = runtime_root(&app)?;
    let probe = crate::http_client(&app)?;
    let source = launch::resolve_download_source(&probe, &settings.download_source).await;
    let label = label.to_string();
    let emit_app = app.clone();
    let emit_component = component.clone();
    let report = move |message: &str| {
        let _ = emit_app.emit(
            "runtime-progress",
            RuntimeProgress {
                component: emit_component.clone(),
                line: message.to_string(),
            },
        );
    };
    let java = ensure_java(&root, &settings.proxy, &source, &component, *major, &report).await?;
    let dir = java
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| format!("无法定位 {label} 的运行时目录"))?;
    let text = fs::read_to_string(marker_path(dir)).map_err(|e| format!("读取运行时标记失败：{e}"))?;
    let marker: Marker = serde_json::from_str(&text).map_err(|e| format!("运行时标记损坏：{e}"))?;
    let info = describe(dir, &marker);
    if info.component != component || info.major < *major {
        return Err(format!("{label} 安装校验未通过，请重试或改用系统 Java"));
    }
    Ok(info)
}

#[tauri::command]
pub(crate) async fn runtime_remove(app: tauri::AppHandle, component: String) -> Result<u64, String> {
    let component = component.trim().to_string();
    if !COMPONENTS.iter().any(|(name, _, _)| *name == component) {
        return Err(format!("不支持的运行时组件：{component}"));
    }
    remove_component(&runtime_root(&app)?, &component).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_index() -> Value {
        serde_json::json!({
            "windows-x64": {
                "java-runtime-delta": [{
                    "availability": {"group": 5536, "progress": 100},
                    "manifest": {"sha1": "24da", "size": 148566,
                                 "url": "https://piston-meta.mojang.com/v1/packages/24da/manifest.json"},
                    "version": {"name": "21.0.13.1-1", "released": "2026-11-30T12:10:47+00:00"}
                }],
                "jre-legacy": [],
                "java-runtime-gamma": [{
                    "availability": {"group": 1, "progress": 10},
                    "manifest": {"url": "https://piston-meta.mojang.com/v1/packages/g/manifest.json"},
                    "version": {"name": "17.0.21.1-1"}
                }, {
                    "availability": {"group": 2, "progress": 100},
                    "manifest": {"url": "https://piston-meta.mojang.com/v1/packages/g100/manifest.json"},
                    "version": {"name": "17.0.21.2-1"}
                }]
            },
            "linux": {
                "java-runtime-delta": [{
                    "availability": {"progress": 100},
                    "manifest": {"url": "https://piston-meta.mojang.com/v1/packages/l/manifest.json"},
                    "version": {"name": "21.0.13.1-1"}
                }]
            }
        })
    }

    fn fixture_manifest() -> Value {
        serde_json::json!({
            "files": {
                "bin": {"type": "directory"},
                "bin/java.exe": {
                    "type": "file", "executable": true,
                    "downloads": {"raw": {"sha1": "aa", "size": 518656,
                                          "url": "https://piston-data.mojang.com/v1/objects/aa/java.exe"},
                                  "lzma": {"sha1": "bb", "size": 200000,
                                           "url": "https://piston-data.mojang.com/v1/objects/bb/java.exe"}}
                },
                "lib/modules": {
                    "type": "file",
                    "downloads": {"raw": {"sha1": "cc", "size": 62115840,
                                          "url": "https://piston-data.mojang.com/v1/objects/cc/modules"}}
                },
                "lib/ct.sym": {
                    "type": "file",
                    "downloads": {"raw": {"sha1": "dd", "size": 10700000,
                                          "url": "https://piston-data.mojang.com/v1/objects/dd/ct.sym"}}
                },
                "../escape": {
                    "type": "file",
                    "downloads": {"raw": {"sha1": "ee", "size": 10, "url": "https://piston-data.mojang.com/v1/objects/ee/x"}}
                },
                "C:\\windows\\system32\\evil.dll": {
                    "type": "file",
                    "downloads": {"raw": {"sha1": "ff", "size": 10, "url": "https://piston-data.mojang.com/v1/objects/ff/x"}}
                },
                "no-download-entry": {"type": "file"}
            }
        })
    }

    #[test]
    fn os_key_covers_shipped_targets() {
        assert_eq!(os_key("windows", "x86_64"), Some("windows-x64"));
        assert_eq!(os_key("linux", "x86_64"), Some("linux"));
        assert_eq!(os_key("macos", "aarch64"), Some("mac-os-arm64"));
        assert_eq!(os_key("linux", "aarch64"), None);
        assert!(current_os_key().is_some());
    }

    #[test]
    fn major_parses_mojang_version_names() {
        assert_eq!(major_from_name("21.0.13.1-1"), Some(21));
        assert_eq!(major_from_name("17.0.21.1-1"), Some(17));
        assert_eq!(major_from_name("16.0.1.9.1"), Some(16));
        assert_eq!(major_from_name("8u51-cacert462b08"), Some(8));
        assert_eq!(major_from_name("1.8.0_51"), Some(8));
        assert_eq!(major_from_name(""), None);
        assert_eq!(major_from_name("abc"), None);
    }

    #[test]
    fn manifest_ref_prefers_fully_available_entry() {
        let index = fixture_index();
        let (url, version) = manifest_ref(&index, "windows-x64", "java-runtime-delta").unwrap();
        assert!(url.ends_with("/manifest.json"));
        assert_eq!(version, "21.0.13.1-1");
        // 灰度中的条目（progress 10）要让给 progress 100 的那条。
        let (gamma_url, gamma_version) = manifest_ref(&index, "windows-x64", "java-runtime-gamma").unwrap();
        assert!(gamma_url.contains("g100"));
        assert_eq!(gamma_version, "17.0.21.2-1");
        assert!(manifest_ref(&index, "windows-x64", "jre-legacy").is_err());
        assert!(manifest_ref(&index, "freebsd", "java-runtime-delta").is_err());
    }

    #[test]
    fn safe_rel_blocks_traversal_and_absolute_paths() {
        assert_eq!(safe_rel("bin/java.exe").unwrap(), PathBuf::from("bin/java.exe"));
        assert_eq!(safe_rel("conf//security/./policy").unwrap(), PathBuf::from("conf/security/policy"));
        assert_eq!(safe_rel("../escape"), None);
        assert_eq!(safe_rel("bin/../../escape"), None);
        assert_eq!(safe_rel("C:\\x.dll"), None);
        assert_eq!(safe_rel("bin\\java.exe"), None);
        assert_eq!(safe_rel(""), None);
        assert_eq!(safe_rel("/etc/passwd"), None);    }

    #[test]
    fn plan_skips_compiler_data_and_bad_paths() {
        let specs = manifest_files(&fixture_manifest());
        // 只保留 type=file 且带 raw 下载的条目（含两条恶意路径，由 plan 拦下）。
        assert_eq!(specs.len(), 5);
        let root = Path::new("/tmp/aurora-runtime-plan");
        let (items, kept, bytes) = plan(&specs, root);
        let rels: Vec<&str> = kept.iter().map(|spec| spec.rel.as_str()).collect();
        assert_eq!(rels, ["bin/java.exe", "lib/modules"]);
        assert_eq!(bytes, 518_656 + 62_115_840);
        for item in &items {
            assert!(item.path.starts_with(root), "落盘路径必须在缓存目录内");
            assert!(item.sha1.as_deref().unwrap().len() > 0, "逐个校验 SHA-1");
        }
        assert_eq!(items[0].path, root.join("bin/java.exe"));
        // 可执行位只给清单标了 executable 的文件。
        assert!(specs
            .iter()
            .find(|spec| spec.rel == "bin/java.exe")
            .unwrap()
            .executable);
        assert!(!specs
            .iter()
            .find(|spec| spec.rel == "lib/modules")
            .unwrap()
            .executable);
    }

    #[test]
    fn sanitize_version_keeps_dir_names_plain() {
        assert_eq!(sanitize_version("21.0.13.1-1"), "21.0.13.1-1");
        assert_eq!(sanitize_version("8u51-cacert462b08"), "8u51-cacert462b08");
        assert_eq!(sanitize_version("a/b\\c"), "a_b_c");
        assert_eq!(sanitize_version(""), "unknown");
        // 点号被保留，但目录名总是带组件前缀，拼不出跨越用的那一段。
        assert_eq!(sanitize_version("../x"), ".._x");
        assert_eq!(
            component_dir(Path::new("r"), "windows-x64", "jre-legacy", "../x").to_string_lossy(),
            Path::new("r")
                .join("windows-x64")
                .join("jre-legacy-.._x")
                .to_string_lossy()
        );
        assert!(component_dir(Path::new("r"), "windows-x64", "jre-legacy", "8u51").ends_with("jre-legacy-8u51"));
    }

    #[test]
    fn marker_roundtrip_and_listing() {
        // 删除路径固定走当前平台目录（`remove_component` 不接 os 参数），
        // 所以用例里的 os 键也必须跟着宿主平台走，否则 Linux CI 上找不到目录。
        let os = current_os_key().expect("受支持平台上应能取到 os 键");
        let root = std::env::temp_dir().join(format!("aurora-runtime-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let dir = component_dir(&root, os, "java-runtime-gamma", "17.0.21.1-1");
        fs::create_dir_all(dir.join("bin")).unwrap();
        let java = dir.join("bin").join(java_bin_name());
        fs::write(&java, "fake").unwrap();
        let marker = Marker {
            component: "java-runtime-gamma".into(),
            version: "17.0.21.1-1".into(),
            major: 17,
            files: 402,
            bytes: 89_123_456,
            source: "bmclapi".into(),
            installed_at: 1_700_000_000,
        };
        write_marker(&dir, &marker).unwrap();
        let (found, found_marker) = installed_dir(&root, os, "java-runtime-gamma").unwrap();
        assert_eq!(found, dir);
        assert_eq!(found_marker.major, 17);
        assert_eq!(found_marker.files, 402);
        // 标记损坏/缺 java 时不被认成已安装，但仍能删掉残留目录。
        fs::write(marker_path(&dir), "{ not json").unwrap();
        assert!(installed_dir(&root, os, "java-runtime-gamma").is_none());
        assert_eq!(list_installed(&root).len(), 0);
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let freed = runtime
            .block_on(remove_component(&root, "java-runtime-gamma"))
            .unwrap();
        assert!(freed > 0, "至少清掉了标记与假 java 的字节");
        assert!(!dir.exists());
        let error = runtime
            .block_on(remove_component(&root, "java-runtime-gamma"))
            .unwrap_err();
        assert!(error.contains("没有已缓存"), "{error}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn runtime_mode_and_components() {
        assert_eq!(normalize_runtime_mode("managed"), RuntimeMode::Managed);
        assert_eq!(normalize_runtime_mode("off"), RuntimeMode::Off);
        assert_eq!(normalize_runtime_mode(""), RuntimeMode::Auto);
        assert_eq!(runtime_mode_value(RuntimeMode::Auto), "auto");
        assert_eq!(component_for_major(21), "java-runtime-delta");
        assert_eq!(component_for_major(17), "java-runtime-gamma");
        assert_eq!(component_for_major(8), "jre-legacy");
        assert_eq!(component_for_major(25), "java-runtime-epsilon");
        assert_eq!(COMPONENTS.len(), 3);
    }

    #[test]
    fn ensure_java_rejects_bad_component_names_offline() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let root = std::env::temp_dir().join(format!("aurora-runtime-guard-{}", std::process::id()));
        let report = |_message: &str| {};
        for bad in ["", "../evil", "java runtime", "C:\\x"] {
            let error = runtime
                .block_on(ensure_java(&root, "", "official", bad, 21, &report))
                .unwrap_err();
            assert!(error.contains("不合法"), "{bad} → {error}");
        }
        let _ = fs::remove_dir_all(&root);
    }

    /// 真实下载冒烟（需联网，默认忽略，首次约 85 MiB）：缓存目录固定且保留，复跑走缓存。
    /// cargo test --offline --manifest-path src-tauri/Cargo.toml -- --ignored live_runtime_install_smoke --nocapture
    #[tokio::test]
    #[ignore]
    async fn live_runtime_install_smoke() {
        let root = std::env::temp_dir().join("aurora-runtime-live");
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let sink = seen.clone();
        let report = move |message: &str| {
            println!("[runtime] {message}");
            sink.lock().unwrap().push(message.to_string());
        };
        let java = ensure_java(&root, "", "official", "java-runtime-delta", 21, &report)
            .await
            .expect("官方运行时下载应成功");
        assert!(java.is_file(), "{} 不存在", java.display());
        assert_eq!(launch::java_major(&java), Some(21));
        // 启动管线把内置 java 当作合法首选路径，内置优先模式才能接管。
        assert_eq!(
            launch::find_java(Some(&java.to_string_lossy()), 21).ok(),
            Some(java.clone()),
            "内置运行时未通过 find_java 校验"
        );
        let listing = list_installed(&root);
        assert_eq!(listing.len(), 1, "{listing:?}");
        assert!(listing[0].working, "自检应通过");
        assert!(listing[0].files > 100, "文件数 {:?}", listing[0].files);
        assert!(
            (listing[0].bytes..).contains(&disk_bytes(&root)),
            "标记 {} < 实际磁盘 {}",
            listing[0].bytes,
            disk_bytes(&root)
        );
        // 已缓存时二次调用不再联网，直接复用同一目录。
        let again = ensure_java(&root, "", "official", "java-runtime-delta", 21, &report)
            .await
            .unwrap();
        assert_eq!(again, java);
        assert!(seen.lock().unwrap().iter().any(|m| m.contains("已缓存")));
    }
}
