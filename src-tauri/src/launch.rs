use crate::{hide_console, launcher_user_agent, safe_filename, write_atomic};
use futures::stream::{self, StreamExt};
use serde::Deserialize;
use serde_json::Value;
use sha1::{Digest, Sha1};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
};
use zip::ZipArchive;

#[derive(Debug, Clone)]
pub struct LaunchContext {
    pub instance_dir: PathBuf,
    pub game_dir: PathBuf,
    pub assets_root: PathBuf,
    pub libraries_root: PathBuf,
    pub shared_root: Option<PathBuf>,
    pub version_id: String,
    pub java: Option<PathBuf>,
    pub memory_mb: u32,
    pub username: String,
    pub uuid: String,
    pub access_token: String,
    pub user_type: String,
    pub client_id: String,
    pub xuid: String,
    pub authlib: Option<crate::yggdrasil::LaunchAuthlib>,
    pub ai_args: Vec<String>,
    pub download_source: String,
    pub proxy: String,
    /// 启动管线：native（默认，Rust 原生快速管线）| compat（兼容模式，
    /// 完全沿用 0.6.9 及之前的下载/参数行为，供出问题时回退对比）。
    pub pipeline: String,
    /// JVM 优化预设与额外参数（仅 native 生效）。
    pub jvm_optimize: bool,
    pub jvm_gc: String,
    pub extra_jvm_args: String,
    pub extra_game_args: String,
    /// 内置 Java 运行时的缓存根目录（`<data>/runtime`），None 表示只用系统 Java。
    pub runtime_root: Option<PathBuf>,
    /// 运行时策略：auto | managed | off。
    pub runtime_mode: String,
    /// 默认窗口尺寸与全屏（替换旧硬编码 854×480）。
    pub window_width: u32,
    pub window_height: u32,
    pub fullscreen: bool,
}

/// 启动管线模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pipeline {
    Native,
    Compat,
}

pub(crate) fn pipeline_of(value: &str) -> Pipeline {
    if value.trim() == "compat" {
        Pipeline::Compat
    } else {
        Pipeline::Native
    }
}

#[derive(Debug)]
pub struct Prepared {
    pub java: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
}

#[derive(Debug, Deserialize, Clone, Default)]
struct VersionJson {
    id: String,
    #[serde(rename = "inheritsFrom")]
    inherits_from: Option<String>,
    #[serde(rename = "mainClass")]
    main_class: Option<String>,
    #[serde(rename = "minecraftArguments")]
    minecraft_arguments: Option<String>,
    arguments: Option<Arguments>,
    libraries: Option<Vec<Library>>,
    #[serde(rename = "assetIndex")]
    asset_index: Option<AssetIndex>,
    assets: Option<String>,
    downloads: Option<VersionDownloads>,
    #[serde(rename = "javaVersion")]
    java_version: Option<JavaVersion>,
    logging: Option<Logging>,
    #[serde(rename = "type")]
    version_type: Option<String>,
    #[serde(skip)]
    client_jar_id: Option<String>,
}

#[derive(Debug, Deserialize, Clone, Default)]
struct Arguments {
    game: Option<Vec<Value>>,
    jvm: Option<Vec<Value>>,
}

#[derive(Debug, Deserialize, Clone)]
struct Library {
    name: String,
    downloads: Option<LibraryDownloads>,
    natives: Option<HashMap<String, String>>,
    rules: Option<Vec<Rule>>,
    extract: Option<Extract>,
    url: Option<String>,
}

#[derive(Debug, Deserialize, Clone, Default)]
struct LibraryDownloads {
    artifact: Option<Artifact>,
    classifiers: Option<HashMap<String, Artifact>>,
}

#[derive(Debug, Deserialize, Clone)]
struct Artifact {
    path: Option<String>,
    sha1: Option<String>,
    size: Option<u64>,
    url: String,
}

#[derive(Debug, Deserialize, Clone)]
struct Extract {
    exclude: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, Clone)]
struct Rule {
    action: String,
    os: Option<OsRule>,
    features: Option<HashMap<String, bool>>,
}

#[derive(Debug, Deserialize, Clone)]
struct OsRule {
    name: Option<String>,
    arch: Option<String>,
}

#[derive(Debug, Deserialize, Clone)]
struct AssetIndex {
    id: String,
    sha1: Option<String>,
    size: Option<u64>,
    url: String,
}

#[derive(Debug, Deserialize, Clone, Default)]
struct VersionDownloads {
    client: Option<Artifact>,
}

#[derive(Debug, Deserialize, Clone)]
struct JavaVersion {
    #[serde(rename = "majorVersion")]
    major_version: u32,
    /// Mojang 的运行时组件名（java-runtime-delta 等），决定内置运行时取哪一份 JRE。
    component: Option<String>,
}

#[derive(Debug, Deserialize, Clone)]
struct Logging {
    client: Option<LoggingClient>,
}

#[derive(Debug, Deserialize, Clone)]
struct LoggingClient {
    argument: Option<String>,
    file: Option<LoggingFile>,
}

#[derive(Debug, Deserialize, Clone)]
struct LoggingFile {
    id: String,
    sha1: Option<String>,
    size: Option<u64>,
    url: String,
}

#[derive(Debug, Deserialize, Clone)]
struct AssetObjects {
    objects: HashMap<String, AssetObject>,
    #[serde(default, rename = "virtual")]
    virtual_: bool,
    #[serde(default)]
    map_to_resources: bool,
}

#[derive(Debug, Deserialize, Clone)]
struct AssetObject {
    hash: String,
    size: u64,
}

pub(crate) struct DownloadItem {
    pub(crate) url: String,
    pub(crate) path: PathBuf,
    pub(crate) sha1: Option<String>,
    pub(crate) size: u64,
}

fn merge_child(mut parent: VersionJson, child: VersionJson) -> VersionJson {
    if let Some(libs) = child.libraries.clone() {
        let mut merged = parent.libraries.take().unwrap_or_default();
        merged.extend(libs);
        parent.libraries = Some(merged);
    }
    if let Some(child_args) = child.arguments.clone() {
        let mut args = parent.arguments.take().unwrap_or_default();
        if let Some(game) = child_args.game {
            args.game.get_or_insert_with(Vec::new).extend(game);
        }
        if let Some(jvm) = child_args.jvm {
            args.jvm.get_or_insert_with(Vec::new).extend(jvm);
        }
        parent.arguments = Some(args);
    }
    if child.minecraft_arguments.is_some() {
        parent.minecraft_arguments = child.minecraft_arguments;
    }
    if child.main_class.is_some() {
        parent.main_class = child.main_class;
    }
    if child.asset_index.is_some() {
        parent.asset_index = child.asset_index;
    }
    if child.assets.is_some() {
        parent.assets = child.assets;
    }
    if let Some(downloads) = child.downloads {
        parent.downloads = Some(downloads);
        parent.client_jar_id = Some(child.id.clone());
    }
    if child.java_version.is_some() {
        parent.java_version = child.java_version;
    }
    if child.logging.is_some() {
        parent.logging = child.logging;
    }
    if child.version_type.is_some() {
        parent.version_type = child.version_type;
    }
    parent.id = child.id;
    // 保留继承来源：合并结果代表的是「继承型」版本，加载器启动时据此
    // 不放原版 client jar（见 json_provides_client）。
    if parent.inherits_from.is_none() {
        parent.inherits_from = child.inherits_from.clone();
    }
    parent
}

/// 版本文件缺失时报「查了哪里、下一步做什么」；只给一个 id 用户无从下手。
fn missing_version_message(id: &str, depth: usize, probed: &[PathBuf]) -> String {
    let paths: Vec<String> = probed
        .iter()
        .map(|path| path.display().to_string())
        .collect();
    // depth == 0 才是用户点启动的那个版本；更深一层说明加载器装了但基版本被清了。
    let hint = if depth == 0 {
        "该实例还没装上这个版本，请先在「安装包」页面安装游戏版本或加载器"
    } else {
        "这是继承链上的基版本，请在「安装包」页面重新安装依赖它的加载器"
    };
    format!("找不到版本 JSON：{id}——{hint}。已查找：{}", paths.join("；"))
}

fn load_version(ctx: &LaunchContext, id: &str, depth: usize) -> Result<VersionJson, String> {
    if depth > 8 {
        return Err("版本继承层级过深".into());
    }
    let instance_path = ctx
        .game_dir
        .join("versions")
        .join(id)
        .join(format!("{id}.json"));
    let shared_path = ctx
        .shared_root
        .as_ref()
        .map(|root| root.join("versions").join(id).join(format!("{id}.json")));
    let shared_existing = shared_path.as_ref().filter(|value| value.exists());
    let path = if instance_path.exists() {
        instance_path
    } else if let Some(shared) = shared_existing.cloned() {
        shared
    } else {
        let mut probed = vec![instance_path];
        if let Some(shared) = shared_path {
            probed.push(shared);
        }
        return Err(missing_version_message(id, depth, &probed));
    };
    let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let mut version: VersionJson =
        serde_json::from_str(&text).map_err(|e| format!("版本 JSON 解析失败：{e}"))?;
    if version.id.is_empty() {
        version.id = id.to_string();
    }
    if version.client_jar_id.is_none() {
        version.client_jar_id = Some(version.id.clone());
    }
    if let Some(parent_id) = version.inherits_from.clone() {
        let parent = load_version(ctx, &parent_id, depth + 1)?;
        version = merge_child(parent, version);
    }
    Ok(version)
}

/// Mojang 的 rules 只认 windows / osx / linux 三个 os.name。以前这里硬编码 windows：
/// 桌面端没错，但安卓的 JVM 把 os.name 报成 Linux，只有 linux allow 规则的库会被判掉，
/// classpath 直接少一截，报出来的错像是「游戏坏了」而不是「我们算错了规则」。
fn host_os_name() -> &'static str {
    match std::env::consts::OS {
        "android" => "linux",
        "macos" => "osx",
        other => other,
    }
}

/// 规则里的 `os.arch` 只有 `x86_64` 这一个值，含义是「要 64 位」。
fn host_arch_token() -> &'static str {
    if cfg!(target_pointer_width = "64") {
        "x86_64"
    } else {
        "x86"
    }
}

fn rule_matches(rule: &Rule, features: &HashMap<String, bool>) -> bool {
    if let Some(os) = &rule.os {
        if let Some(name) = &os.name {
            if name != host_os_name() {
                return false;
            }
        }
        if let Some(arch) = &os.arch {
            if arch != host_arch_token() {
                return false;
            }
        }
    }
    if let Some(required) = &rule.features {
        for (key, value) in required {
            if features.get(key).copied().unwrap_or(false) != *value {
                return false;
            }
        }
    }
    true
}

fn rules_allow(rules: &Option<Vec<Rule>>, features: &HashMap<String, bool>) -> bool {
    let Some(rules) = rules else {
        return true;
    };
    if rules.is_empty() {
        return true;
    }
    let mut allowed = false;
    for rule in rules {
        if rule_matches(rule, features) {
            allowed = rule.action == "allow";
        }
    }
    allowed
}

fn collect_args(items: &[Value], features: &HashMap<String, bool>) -> Vec<String> {
    let mut result = Vec::new();
    for item in items {
        if let Some(value) = item.as_str() {
            result.push(value.to_string());
            continue;
        }
        let rules = item.get("rules").and_then(|value| value.as_array());
        let allowed = match rules {
            None => true,
            Some(rules) => {
                let mut allowed = false;
                for rule in rules {
                    let action = rule
                        .get("action")
                        .and_then(|value| value.as_str())
                        .unwrap_or("allow");
                    let matches = rule
                        .get("os")
                        .and_then(|os| os.get("name"))
                        .and_then(|value| value.as_str())
                        .map(|name| name == host_os_name())
                        .unwrap_or(true)
                        && rule
                            .get("features")
                            .and_then(|value| value.as_object())
                            .map(|required| {
                                required.iter().all(|(key, value)| {
                                    features.get(key).copied().unwrap_or(false)
                                        == value.as_bool().unwrap_or(false)
                                })
                            })
                            .unwrap_or(true);
                    if matches {
                        allowed = action == "allow";
                    }
                }
                allowed
            }
        };
        if !allowed {
            continue;
        }
        if let Some(value) = item.get("value") {
            if let Some(text) = value.as_str() {
                result.push(text.to_string());
            } else if let Some(values) = value.as_array() {
                for text in values {
                    if let Some(text) = text.as_str() {
                        result.push(text.to_string());
                    }
                }
            }
        }
    }
    result
}

pub(crate) fn maven_path(name: &str) -> Option<String> {
    let parts: Vec<&str> = name.split(':').collect();
    if parts.len() < 3 {
        return None;
    }
    let group = parts[0].replace('.', "/");
    let artifact = parts[1];
    let version = parts[2];
    let classifier = parts.get(3).filter(|value| !value.is_empty());
    let file = match classifier {
        Some(classifier) => format!("{artifact}-{version}-{classifier}.jar"),
        None => format!("{artifact}-{version}.jar"),
    };
    Some(format!("{group}/{artifact}/{version}/{file}"))
}

fn library_artifact(library: &Library, classifier: Option<&str>) -> Option<Artifact> {
    if let Some(downloads) = &library.downloads {
        if let Some(classifier) = classifier {
            if let Some(artifact) = downloads
                .classifiers
                .as_ref()
                .and_then(|values| values.get(classifier))
            {
                return Some(artifact.clone());
            }
        } else if let Some(artifact) = &downloads.artifact {
            return Some(artifact.clone());
        }
    }
    let path = match classifier {
        Some(classifier) => maven_path(&format!("{}:{}", library.name, classifier))?,
        None => maven_path(&library.name)?,
    };
    let base = library
        .url
        .clone()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "https://libraries.minecraft.net/".into());
    Some(Artifact {
        url: format!("{}{}", base.trim_end_matches('/'), format!("/{path}")),
        path: Some(path),
        sha1: None,
        size: None,
    })
}

fn native_classifier(library: &Library) -> Option<String> {
    native_classifier_at(library, "windows")
}

/// `${arch}` 在桌面是 64，armv7 的安卓机是 32——写死 64 会让 32 位机器去找
/// 一个根本不存在的 `natives-macos64` 之类分类器。
fn native_classifier_at(library: &Library, os_key: &str) -> Option<String> {
    let template = library.natives.as_ref()?.get(os_key)?;
    let arch = if cfg!(target_pointer_width = "64") {
        "64"
    } else {
        "32"
    };
    Some(template.replace("${arch}", arch))
}

fn resolve_existing(ctx: &LaunchContext, relative: &str) -> Option<PathBuf> {
    let instance = ctx.libraries_root.join(relative);
    if instance.exists() {
        return Some(instance);
    }
    if let Some(shared) = &ctx.shared_root {
        let path = shared.join("libraries").join(relative);
        if path.exists() {
            return Some(path);
        }
    }
    None
}

/// 原版安装还缺哪些库。用与 `plan_android`、桌面 classpath 完全相同的
/// `rules_allow` + `library_artifact` 过一遍，所以装出来的集合就是启动计划会去看的那批，
/// 不会装进一堆计划根本不读的 jar。
///
/// 只列 artifact、不列 natives：安卓上拿得到的只有 glibc 版 `.so`，bionic 在 ELF 类别
/// 这一步就拒（实测 `is 64-bit instead of 32-bit`），下下来纯属占手机存储，
/// 缺它们由 `missing_natives` 那条说明兜着。
pub(crate) fn vanilla_library_items(
    json_text: &str,
    libraries_root: &Path,
) -> Result<Vec<DownloadItem>, String> {
    let parsed: VersionJson = serde_json::from_str(json_text).map_err(|e| e.to_string())?;
    let features: HashMap<String, bool> = HashMap::new();
    let mut items = Vec::new();
    for library in parsed.libraries.clone().unwrap_or_default() {
        if !rules_allow(&library.rules, &features) {
            continue;
        }
        let Some(artifact) = library_artifact(&library, None) else {
            continue;
        };
        let Some(relative) = artifact.path.clone().or_else(|| maven_path(&library.name)) else {
            return Err(format!("无法解析库路径：{}", library.name));
        };
        let target = libraries_root.join(&relative);
        if target.exists() {
            continue;
        }
        items.push(DownloadItem {
            url: artifact.url,
            path: target,
            sha1: artifact.sha1,
            size: artifact.size.unwrap_or(0),
        });
    }
    Ok(items)
}

fn existing_version_file(ctx: &LaunchContext, id: &str, name: &str) -> Option<PathBuf> {
    let instance = ctx.game_dir.join("versions").join(id).join(name);
    if instance.exists() {
        return Some(instance);
    }
    if let Some(shared) = &ctx.shared_root {
        let path = shared.join("versions").join(id).join(name);
        if path.exists() {
            return Some(path);
        }
    }
    None
}

/// 把官方 URL 映射到自定义镜像（BMCLAPI 兼容布局）上的路径。
/// 返回 None 表示该 URL 在镜像上没有对应路径，调用方应只用官方。
pub(crate) fn mirror_url_at(base: &str, original: &str, version_id: &str) -> Option<String> {
    let base = base.trim_end_matches('/');
    let url = reqwest::Url::parse(original).ok()?;
    let host = url.host_str()?;
    let path = url.path();
    let mapped = match host {
        // 版本清单 / 版本 JSON / asset index：piston-meta → /mc/game、/v1/packages
        "piston-meta.mojang.com" | "launchermeta.mojang.com" => {
            Some(format!("{base}{path}"))
        }
        // client jar 等：piston-data /v1/objects/{hash}/client.jar
        "piston-data.mojang.com" => Some(format!("{base}{path}")),
        // assets：/assets/{2}/{hash}
        "resources.download.minecraft.net" => {
            let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
            if parts.len() == 2 {
                Some(format!("{base}/assets/{}/{}", parts[0], parts[1]))
            } else {
                None
            }
        }
        // libraries 与 Forge：/maven/...（Forge 官方 URL 自带 /maven/ 前缀）
        "libraries.minecraft.net" => Some(format!("{base}/maven{path}")),
        // Fabric 的库和 installer jar 都在它自己的 maven 上，BMCLAPI 兼容镜像
        // 把它并入 /maven/（实测重定向到教育网节点后 200，字节数一致）。
        "maven.fabricmc.net" => Some(format!("{base}/maven{path}")),
        "maven.minecraftforge.net" => Some(format!("{base}{path}")),
        // NeoForge：镜像布局去掉 /releases 前缀，补 /maven/
        "maven.neoforged.net" => Some(format!(
            "{base}/maven{}",
            path.trim_start_matches("/releases")
        )),
        _ => None,
    };
    let _ = version_id;
    mapped
}

pub(crate) fn mirror_url(original: &str, version_id: &str) -> Option<String> {
    let url = reqwest::Url::parse(original).ok()?;
    let host = url.host_str()?;
    let path = url.path();
    match host {
        "piston-meta.mojang.com" | "launchermeta.mojang.com" => {
            Some(format!("https://bmclapi2.bangbang93.com{path}"))
        }
        "piston-data.mojang.com" => {
            if path.ends_with("/client.jar") {
                Some(format!(
                    "https://bmclapi2.bangbang93.com/version/{version_id}/client"
                ))
            } else {
                Some(format!("https://bmclapi2.bangbang93.com{path}"))
            }
        }
        "resources.download.minecraft.net" => {
            let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
            if parts.len() == 2 {
                Some(format!(
                    "https://bmclapi2.bangbang93.com/assets/{}/{}",
                    parts[0], parts[1]
                ))
            } else {
                None
            }
        }
        "libraries.minecraft.net" => Some(format!("https://bmclapi2.bangbang93.com/maven{path}")),
        "maven.fabricmc.net" => Some(format!("https://bmclapi2.bangbang93.com/maven{path}")),
        // BMCLAPI also mirrors the Forge/NeoForge maven repositories (verified
        // by redirect to their mirror nodes). NeoForge lives under the
        // repository's /releases/ prefix, which BMCLAPI drops when proxying.
        "maven.minecraftforge.net" => {
            Some(format!("https://bmclapi2.bangbang93.com/maven{path}"))
        }
        "maven.neoforged.net" => Some(format!(
            "https://bmclapi2.bangbang93.com/maven{}",
            path.trim_start_matches("/releases")
        )),
        _ => None,
    }
}

pub(crate) fn candidates(url: &str, source: &str, version_id: &str) -> Vec<String> {
    // custom:<base>：自定义镜像（BMCLAPI 兼容布局）优先，官方兜底。
    if let Some(base) = source.strip_prefix("custom:") {
        if !base.trim().is_empty() {
            return match mirror_url_at(base.trim(), url, version_id) {
                Some(mirror) => vec![mirror, url.to_string()],
                None => vec![url.to_string()],
            };
        }
    }
    let mirror = mirror_url(url, version_id);
    match source {
        "bmclapi" => mirror
            .map(|mirror| vec![mirror, url.to_string()])
            .unwrap_or_else(|| vec![url.to_string()]),
        "auto" => mirror
            .map(|mirror| vec![url.to_string(), mirror])
            .unwrap_or_else(|| vec![url.to_string()]),
        _ => vec![url.to_string()],
    }
}

/// Probe both download sources and return the effective one for `auto`.
/// Result is cached for 10 minutes so a launch only pays for one probe.
pub(crate) async fn resolve_download_source(
    client: &reqwest::Client,
    setting: &str,
) -> String {
    match setting {
        "bmclapi" => return "bmclapi".into(),
        "official" => return "official".into(),
        other => {
            if other.starts_with("custom:") {
                return other.to_string();
            }
        }
    }
    static CACHE: std::sync::OnceLock<Mutex<Option<(std::time::Instant, String)>>> =
        std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    if let Some((at, source)) = cache.lock().ok().and_then(|guard| guard.clone()) {
        if at.elapsed() < std::time::Duration::from_secs(600) {
            return source;
        }
    }
    let official_probe = probe_source(
        client,
        "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json",
    );
    let mirror_probe = probe_source(
        client,
        "https://bmclapi2.bangbang93.com/mc/game/version_manifest_v2.json",
    );
    let (official, mirror) = futures::join!(official_probe, mirror_probe);
    let source = pick_download_source(official, mirror);
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((std::time::Instant::now(), source.clone()));
    }
    source
}

async fn probe_source(client: &reqwest::Client, url: &str) -> Option<std::time::Duration> {
    let start = std::time::Instant::now();
    let response = client
        .get(url)
        .timeout(std::time::Duration::from_secs(5))
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    Some(start.elapsed())
}

/// Prefer whichever source answered (and answered faster); fall back to the
/// official endpoint when both fail.
fn pick_download_source(
    official: Option<std::time::Duration>,
    mirror: Option<std::time::Duration>,
) -> String {
    match (official, mirror) {
        (Some(a), Some(b)) => {
            if b < a {
                "bmclapi".into()
            } else {
                "official".into()
            }
        }
        (Some(_), None) => "official".into(),
        (None, Some(_)) => "bmclapi".into(),
        (None, None) => "official".into(),
    }
}

/// 单候选 URL 的流式下载结果：Terminal 表示该 URL 不值得重试（4xx），
/// Retryable 表示网络/校验类瞬时错误。
enum DownloadFail {
    Terminal(String),
    Retryable(String),
}

impl From<std::io::Error> for DownloadFail {
    fn from(error: std::io::Error) -> Self {
        DownloadFail::Retryable(error.to_string())
    }
}

/// 原生管线单 URL 下载：流式写 `.aurora.part` + 边写边算 SHA-1，
/// 4xx 终止、5xx/网络/校验错误重试（3 次，线性退避）。
/// 与 write_atomic 同名约定，rename 前文件不可见，无半成品落盘。
async fn download_streaming(
    client: &reqwest::Client,
    url: &str,
    item: &DownloadItem,
) -> Result<(), String> {
    let mut last_error = String::new();
    for attempt in 1..=3 {
        if attempt > 1 {
            tokio::time::sleep(std::time::Duration::from_millis(600 * attempt as u64)).await;
        }
        match try_download_stream(client, url, item).await {
            Ok(()) => return Ok(()),
            Err(DownloadFail::Terminal(message)) => return Err(message),
            Err(DownloadFail::Retryable(message)) => last_error = message,
        }
    }
    Err(last_error)
}

/// 下载中的临时文件名。必须保留原始后缀：`with_extension` 会把 `bin/java.exe`
/// 和 `bin/java.dll` 都映射成 `bin/java.aurora.part`，并行下载时先完成的一方
/// rename 走临时文件，另一方就报 os error 2（内置运行时清单里正好有这 5 对同名文件）。
fn part_path(target: &Path) -> PathBuf {
    let name = target
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    target.with_file_name(format!("{name}.aurora.part"))
}

async fn try_download_stream(
    client: &reqwest::Client,
    url: &str,
    item: &DownloadItem,
) -> Result<(), DownloadFail> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|error| DownloadFail::Retryable(error.to_string()))?;
    let status = response.status();
    if !status.is_success() {
        let message = format!("HTTP {}", status.as_u16());
        return Err(if (400..500).contains(&status.as_u16()) {
            DownloadFail::Terminal(message)
        } else {
            DownloadFail::Retryable(message)
        });
    }
    let part = part_path(&item.path);
    if let Some(parent) = item.path.parent() {
        fs::create_dir_all(parent).map_err(DownloadFail::from)?;
    }
    let mut file = File::create(&part).map_err(|error| {
        DownloadFail::Retryable(format!("写入失败：{error}"))
    })?;
    let mut hasher = Sha1::new();
    let mut downloaded: u64 = 0;
    let mut response = response;
    loop {
        let chunk = response
            .chunk()
            .await
            .map_err(|error| DownloadFail::Retryable(error.to_string()))?;
        let Some(chunk) = chunk else { break };
        hasher.update(&chunk);
        downloaded += chunk.len() as u64;
        file.write_all(&chunk).map_err(|error| {
            DownloadFail::Retryable(format!("写入失败：{error}"))
        })?;
    }
    drop(file);
    if item.size > 0 && downloaded != item.size {
        let _ = fs::remove_file(&part);
        return Err(DownloadFail::Retryable("文件大小校验失败".into()));
    }
    if let Some(expected) = &item.sha1 {
        let actual = hex::encode(hasher.finalize());
        if actual != expected.to_lowercase() {
            let _ = fs::remove_file(&part);
            return Err(DownloadFail::Retryable("SHA-1 校验失败".into()));
        }
    }
    fs::rename(&part, &item.path)
        .map_err(|error| DownloadFail::Terminal(format!("写入失败：{error}")))?;
    Ok(())
}

async fn download_one(
    client: &reqwest::Client,
    item: &DownloadItem,
    source: &str,
    version_id: &str,
    pipeline: Pipeline,
) -> Result<bool, String> {
    if item.path.exists() {
        if item.size > 0 {
            if let Ok(meta) = fs::metadata(&item.path) {
                if meta.len() == item.size {
                    return Ok(false);
                }
            }
        } else if item.sha1.is_none() {
            return Ok(false);
        }
    }
    let urls = candidates(&item.url, source, version_id);
    let mut last_error = String::new();
    match pipeline {
        // 原生管线：每候选 URL 独立重试 + 流式校验；候选仍按顺序兜底
        //（镜像 404 立即切官方，不浪费时间重试坏 URL）。
        Pipeline::Native => {
            for url in urls {
                match download_streaming(client, &url, item).await {
                    Ok(()) => return Ok(true),
                    Err(error) => last_error = error,
                }
            }
        }
        // 兼容管线：0.6.9 及之前的旧逻辑——整块缓冲、每候选一次尝试。
        Pipeline::Compat => {
            for url in urls {
                match client.get(&url).send().await {
                    Ok(response) => {
                        if !response.status().is_success() {
                            last_error = format!("HTTP {}", response.status().as_u16());
                            continue;
                        }
                        let bytes = match response.bytes().await {
                            Ok(bytes) => bytes,
                            Err(error) => {
                                last_error = error.to_string();
                                continue;
                            }
                        };
                        if item.size > 0 && bytes.len() as u64 != item.size {
                            last_error = "文件大小校验失败".into();
                            continue;
                        }
                        if let Some(expected) = &item.sha1 {
                            let actual = hex::encode(Sha1::digest(&bytes));
                            if actual != expected.to_lowercase() {
                                last_error = "SHA-1 校验失败".into();
                                continue;
                            }
                        }
                        if let Some(parent) = item.path.parent() {
                            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                        }
                        write_atomic(&item.path, &bytes)?;
                        return Ok(true);
                    }
                    Err(error) => {
                        last_error = error.to_string();
                    }
                }
            }
        }
    }
    Err(format!(
        "下载失败：{}（{}）",
        item.path.display(),
        last_error
    ))
}

pub(crate) async fn download_all(
    client: &reqwest::Client,
    items: Vec<DownloadItem>,
    source: &str,
    version_id: &str,
    pipeline: Pipeline,
    report: &(dyn Fn(&str) + Send + Sync),
) -> Result<(), String> {
    let total = items.len();
    if total == 0 {
        return Ok(());
    }
    // 原生管线并发翻倍/提三倍（官方源文件小、数量多，瓶颈在请求数）；
    // 兼容管线保持旧值。bmclapi 有节点限流，适度提升。
    let concurrency = match pipeline {
        Pipeline::Native => {
            if source == "bmclapi" {
                6
            } else {
                16
            }
        }
        Pipeline::Compat => {
            if source == "bmclapi" {
                2
            } else {
                8
            }
        }
    };
    let done = Arc::new(AtomicUsize::new(0));
    report(&format!("需要检查/下载 {total} 个文件"));
    let results = stream::iter(items.into_iter().map(|item| {
        let client = client.clone();
        let done = done.clone();
        let source = source.to_string();
        let version_id = version_id.to_string();
        async move {
            let result = download_one(&client, &item, &source, &version_id, pipeline).await;
            let current = done.fetch_add(1, Ordering::Relaxed) + 1;
            if current % 25 == 0 || current == total {
                report(&format!("下载进度 {current}/{total}"));
            }
            result
        }
    }))
    .buffer_unordered(concurrency)
    .collect::<Vec<Result<bool, String>>>()
    .await;
    for result in results {
        result?;
    }
    Ok(())
}

fn extract_natives(
    archive_path: &Path,
    natives_dir: &Path,
    exclude: &[String],
    report: &(dyn Fn(&str) + Send + Sync),
) -> Result<(), String> {
    let file = File::open(archive_path).map_err(|e| e.to_string())?;
    let mut archive = ZipArchive::new(file).map_err(|e| format!("natives 压缩包打开失败：{e}"))?;
    fs::create_dir_all(natives_dir).map_err(|e| e.to_string())?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|e| e.to_string())?;
        let name = entry.name().to_string();
        if name.ends_with('/') {
            continue;
        }
        if exclude
            .iter()
            .any(|prefix| name.starts_with(prefix.trim_start_matches('/')))
        {
            continue;
        }
        let Some(file_name) = safe_filename(&name) else {
            continue;
        };
        let target = natives_dir.join(file_name);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut output = File::create(&target).map_err(|e| e.to_string())?;
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let read = entry.read(&mut buffer).map_err(|e| e.to_string())?;
            if read == 0 {
                break;
            }
            output
                .write_all(&buffer[..read])
                .map_err(|e| e.to_string())?;
        }
    }
    report(&format!("已解压 natives 到 {}", natives_dir.display()));
    Ok(())
}

pub(crate) fn java_major(path: &Path) -> Option<u32> {
    let mut command = Command::new(path);
    command.arg("-version");
    hide_console(&mut command);
    let output = command.output().ok()?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let start = text.find("version \"")? + "version \"".len();
    let rest = &text[start..];
    let end = rest.find('"')?;
    let version = &rest[..end];
    let mut parts = version.split('.');
    let first = parts.next()?;
    if first == "1" {
        parts.next()?.parse().ok()
    } else {
        first.parse().ok()
    }
}

fn collect_java_candidates(preferred: Option<&str>) -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    let mut push = |path: PathBuf| {
        if path.exists() && !candidates.contains(&path) {
            candidates.push(path);
        }
    };
    if let Some(preferred) = preferred {
        push(PathBuf::from(preferred));
    }
    if let Ok(home) = std::env::var("JAVA_HOME") {
        push(PathBuf::from(home).join("bin").join("java.exe"));
    }
    let mut roots = vec![
        PathBuf::from("C:\\Program Files\\Java"),
        PathBuf::from("C:\\Program Files\\Eclipse Adoptium"),
        PathBuf::from("C:\\Program Files\\Microsoft"),
        PathBuf::from("C:\\Program Files\\BellSoft"),
    ];
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        roots.push(PathBuf::from(local).join("Programs").join("Java"));
    }
    for root in roots {
        if let Ok(entries) = fs::read_dir(root) {
            for entry in entries.flatten() {
                let java = entry.path().join("bin").join("java.exe");
                push(java);
            }
        }
    }
    candidates.push(PathBuf::from("java"));
    candidates
}

/// 候选 Java 探测缓存（5 分钟 TTL）：旧实现每次启动都串行 spawn 每个
/// 候选的 `java -version`，多 JDK 机器上白白花 1–3 秒；现并发探测且
/// 进程内缓存，命中后零开销。
fn probe_java_map(candidates: &[PathBuf]) -> HashMap<PathBuf, Option<u32>> {
    static CACHE: std::sync::OnceLock<
        Mutex<Option<(std::time::Instant, HashMap<PathBuf, Option<u32>>)>>,
    > = std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    let mut missing: Vec<PathBuf> = Vec::new();
    {
        let guard = cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((at, map)) = guard.as_ref() {
            if at.elapsed() < std::time::Duration::from_secs(300) {
                for candidate in candidates {
                    if !map.contains_key(candidate) {
                        missing.push(candidate.clone());
                    }
                }
            } else {
                missing.extend(candidates.iter().cloned());
            }
        } else {
            missing.extend(candidates.iter().cloned());
        }
    }
    if !missing.is_empty() {
        // 候选数量有限（个位数到十几），scoped 线程并发 spawn 探测。
        let results: Vec<(PathBuf, Option<u32>)> = std::thread::scope(|scope| {
            let handles: Vec<_> = missing
                .iter()
                .map(|path| {
                    let path = path.clone();
                    scope.spawn(move || (path.clone(), java_major(&path)))
                })
                .collect();
            handles
                .into_iter()
                .filter_map(|handle| handle.join().ok())
                .collect()
        });
        let mut guard = cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let expired = match guard.as_ref() {
            Some((at, _)) => at.elapsed() >= std::time::Duration::from_secs(300),
            None => true,
        };
        if expired {
            *guard = Some((std::time::Instant::now(), HashMap::new()));
        }
        let map = &mut guard.as_mut().unwrap().1;
        for (path, major) in results {
            map.entry(path).or_insert(major);
        }
    }
    let guard = cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let empty = HashMap::new();
    let map = guard
        .as_ref()
        .map(|(_, map)| map)
        .unwrap_or(&empty);
    candidates
        .iter()
        .map(|candidate| (candidate.clone(), map.get(candidate).copied().flatten()))
        .collect()
}

pub(crate) fn find_java(preferred: Option<&str>, required: u32) -> Result<PathBuf, String> {
    let candidates = collect_java_candidates(preferred);
    let probed = probe_java_map(&candidates);
    let mut detected: Vec<(u32, PathBuf)> = Vec::new();
    for candidate in candidates {
        if let Some(Some(major)) = probed.get(&candidate) {
            detected.push((*major, candidate));
        }
    }
    if detected.is_empty() {
        return Err("没有找到可用的 Java，请安装 Java 17/21 或在实例中指定 java.exe".into());
    }
    if let Some(preferred) = preferred {
        let preferred = PathBuf::from(preferred);
        if let Some((major, path)) = detected.iter().find(|(_, path)| {
            path == &preferred || path.to_string_lossy() == preferred.to_string_lossy()
        }) {
            if *major >= required {
                return Ok(path.clone());
            }
        }
    }
    if let Some((_, path)) = detected.iter().find(|(major, _)| *major == required) {
        return Ok(path.clone());
    }
    let mut higher: Vec<&(u32, PathBuf)> = detected
        .iter()
        .filter(|(major, _)| *major > required)
        .collect();
    higher.sort_by_key(|(major, _)| *major);
    if let Some((_, path)) = higher.first() {
        return Ok(path.clone());
    }
    let listed = detected
        .iter()
        .map(|(major, path)| format!("Java {major} ({})", path.display()))
        .collect::<Vec<_>>()
        .join("；");
    Err(format!(
        "需要 Java {required} 或更高版本，但只找到：{listed}"
    ))
}

fn replace_placeholders(value: &str, map: &HashMap<&str, String>) -> String {
    let mut result = value.to_string();
    for (key, replacement) in map {
        result = result.replace(&format!("${{{key}}}"), replacement);
    }
    result
}

fn build_classpath(client_jar: Option<&Path>, libraries: &[PathBuf]) -> String {
    let mut entries = Vec::new();
    if let Some(jar) = client_jar {
        entries.push(jar.display().to_string());
    }
    for library in libraries {
        entries.push(library.display().to_string());
    }
    entries.join(";")
}

/// 继承型版本 JSON（inheritsFrom，即各加载器安装器生成）是否需要把原版
/// client jar 放上 classpath。分加载器处理：
///
/// - Forge/NeoForge/Cleanroom：不放。BootstrapLauncher/modlauncher 用
///   模块层自己装配客户端（SRG 化 client 不在 libraries 里，由 installer
///   的 patch 体系在运行时生成）；原版 jar 若在 classpath 上会被它们
///   提升为自动模块 `_1._20._1`，与生成的 `minecraft` 模块导出同样的包，
///   触发 ResolutionException。这些启动器按 mainClass 特征识别。
/// - Fabric/LegacyFabric（Knot）：必须放。Knot 没有自装配逻辑，游戏定位
///   靠扫描 classpath 找原版 jar，缺了直接抛 “Minecraft game provider
///   couldn't locate the game”。（v0.6.x 曾误把 Fabric 一并按 Forge 处理，
///   导致所有 Fabric 实例启动崩溃。）
/// - Launchwrapper 系（老 Forge ≤1.12、LiteLoader）与 OptiFine（原版
///   mainClass + tweakClass）：也必须放，安装器生成的 JSON 不含原版 jar。
/// - 原版（无 inheritsFrom）显式放上 client jar；未知继承型默认放——
///   找不到游戏（couldn't locate the game）比模块冲突更致命。
fn json_provides_client(version: &VersionJson) -> bool {
    if version.inherits_from.is_none() {
        // 原版 JSON 需要 client jar；防御：若其 libraries 已引用
        // net.minecraft:client（未来格式变化），也不重复放。
        return !version
            .libraries
            .iter()
            .flatten()
            .any(|library| library.name.starts_with("net.minecraft:client"));
    }
    // 继承型只有 forge 系自装配启动器不放原版 jar；Knot/Launchwrapper/
    // OptiFine 等都依赖 classpath 上的原版 jar 才能定位游戏。
    let main_class = version
        .main_class
        .as_deref()
        .unwrap_or_default()
        .to_ascii_lowercase();
    const SELF_ASSEMBLING: [&str; 5] = [
        "net.minecraftforge",
        "net.neoforged",
        "cpw.mods.modlauncher",
        "bootstraplauncher",
        "cleanroom",
    ];
    !SELF_ASSEMBLING.iter().any(|marker| main_class.contains(marker))
}

fn authlib_args(authlib: Option<&crate::yggdrasil::LaunchAuthlib>) -> Vec<String> {
    let Some(authlib) = authlib else {
        return Vec::new();
    };
    let mut args = vec![format!(
        "-javaagent:{}={}",
        authlib.jar.display(),
        authlib.server
    )];
    if !authlib.prefetched.is_empty() {
        args.push(format!(
            "-Dauthlibinjector.yggdrasil.prefetched={}",
            authlib.prefetched
        ));
    }
    args
}

/// GC 优化预设（HMCL 社区长期验证的 MC 调优集合，含 fml 证书容忍
/// flags，修复著名的老 Forge 警告）。ZGC 在 Windows 需 JDK 15+，
/// 21+ 追加 ZGenerational，不满足时回退 G1。返回 None 表示不注入。
/// 堆参数：-Xmx 按实例内存设置；-Xms = Xmx/2 夹在 512..2048，
/// 固定初始堆减少启动期堆扩容（仅 native 管线 + JVM 优化开启时注入）。
fn heap_args(memory_mb: u32) -> Vec<String> {
    let heap = memory_mb.max(512);
    vec![format!("-Xmx{heap}M"), format!("-Xms{}M", (heap / 2).clamp(512, 2048))]
}

pub(crate) fn gc_preset_args(gc: &str, java_major: u32) -> Option<Vec<String>> {
    let common: Vec<String> = vec![
        "-XX:-OmitStackTraceInFastThrow".into(),
        "-Dfml.ignoreInvalidMinecraftCertificates=true".into(),
        "-Dfml.ignorePatchDiscrepancies=true".into(),
    ];
    match gc {
        "g1" => {
            let mut flags = vec![
                // G1NewSizePercent/G1ReservePercent 是实验选项，解锁开关必须
                // 在其之前（冒烟实测 JVM 拒绝启动：The unlock option must
                // precede）。
                "-XX:+UnlockExperimentalVMOptions".into(),
                "-XX:+UseG1GC".into(),
                "-XX:-UseAdaptiveSizePolicy".into(),
                "-XX:G1NewSizePercent=20".into(),
                "-XX:G1ReservePercent=20".into(),
                "-XX:MaxGCPauseMillis=50".into(),
                // 启动与内存调优：16M 大区减少 Forge 大对象跨区；引用并行
                // 处理缩短 Full GC 触发时的停顿；字符串去重省内存；
                // metaspace 预分配避免 Forge 巨量类加载反复扩容；禁用
                // System.gc() 显式调用（模组启动期常触发拖慢）。
                "-XX:G1HeapRegionSize=16M".into(),
                "-XX:+ParallelRefProcEnabled".into(),
                "-XX:+UseStringDeduplication".into(),
                "-XX:MetaspaceSize=256M".into(),
                "-XX:+DisableExplicitGC".into(),
            ];
            flags.extend(common);
            Some(flags)
        }
        "zgc" => {
            if java_major < 15 {
                return gc_preset_args("g1", java_major);
            }
            let mut flags = vec!["-XX:+UseZGC".into()];
            if java_major >= 21 {
                flags.push("-XX:+ZGenerational".into());
            }
            // metaspace 预分配与 G1 同理；UseStringDeduplication 是 G1
            // 特性，ZGC 下不注入。
            flags.push("-XX:MetaspaceSize=256M".into());
            flags.extend(common);
            Some(flags)
        }
        _ => None,
    }
}

/// 已存在的 asset index 解析；不存在返回 None（调用方按旧行为兜底）。
fn parse_asset_index_if_exists(path: &Path) -> Result<Option<AssetObjects>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|e| format!("资源索引解析失败：{e}"))
}

/// 从索引对象生成缺失的资源下载清单（已存在的按哈希路径跳过）。
fn build_asset_items(parsed: &AssetObjects, assets_root: &Path) -> Vec<DownloadItem> {
    let mut items = Vec::new();
    for (name, object) in &parsed.objects {
        if object.hash.len() < 2 {
            continue;
        }
        let relative = format!("objects/{}/{}", &object.hash[..2], object.hash);
        let target = assets_root.join(&relative);
        if target.exists() {
            continue;
        }
        items.push(DownloadItem {
            url: format!(
                "https://resources.download.minecraft.net/{}/{}",
                &object.hash[..2],
                object.hash
            ),
            path: target,
            sha1: Some(object.hash.clone()),
            size: object.size,
        });
        let _ = name;
    }
    items
}

/// 安卓进程内启动前的资源索引预取。MC 只读本地 `<assets>/indexes/<id>.json`，缺了就在
/// `Bootstrap` 里崩掉，报的是「Unable to download assets」这种看不出根因的话；索引只有
/// 1–3 MB，先取回来，剩下的资源对象这一版仍交给游戏自己。
///
/// 放在起 JVM 之前、而不是写进 `AndroidPlan`：计划是「一个字节都不下载」的只读快照，
/// 而且排队之后再去下载就赶不上 Surface 线程上的 `main`。
pub(crate) async fn prefetch_asset_index(
    ctx: &LaunchContext,
    client: &reqwest::Client,
) -> Result<String, String> {
    let version = load_version(ctx, &ctx.version_id, 0)?;
    let index = version
        .asset_index
        .as_ref()
        .ok_or_else(|| "版本 JSON 没有 assetIndex 段".to_string())?;
    let target = ctx
        .assets_root
        .join("indexes")
        .join(format!("{}.json", index.id));
    if target.exists() {
        return Ok(format!("资源索引 {} 已在本地", index.id));
    }
    let bytes = crate::loaders::fetch_first(
        client,
        &candidates(&index.url, &ctx.download_source, &ctx.version_id),
    )
    .await
    .map_err(|e| format!("取资源索引 {} 失败：{e}", index.id))?;
    if let Some(expected) = &index.sha1 {
        let actual = hex::encode(Sha1::digest(&bytes));
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(format!(
                "资源索引 {} 校验失败（期望 {expected}，实际 {actual}）",
                index.id
            ));
        }
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("建 indexes 目录失败：{e}"))?;
    }
    std::fs::write(&target, &bytes).map_err(|e| format!("写 {} 失败：{e}", target.display()))?;
    Ok(format!(
        "资源索引 {} 已下载 {} B → {}",
        index.id,
        bytes.len(),
        target.display()
    ))
}

/// 安卓进程内启动前的资源对象预取。上一版把对象留给「游戏自己」，test18 证明这条路在安卓上
/// 是死的：MC 26.x 的 `LinkFS` 把 `<assets>/objects/xx/<sha1>` 直接挂成虚拟文件树，它只读不下载，
/// 缺哪一颗就在 `CubemapTextureProvider.prepareState` 那里抛
/// `NoSuchFileException: …/assets/objects/47/479543f53a23f5efc73f0e5791fc21611a90095b`
/// ——窗口、Vulkan 后端、swapchain 都已经建好，死在第一次资源重载。
/// 索引 36 是 5404 个对象 / 485,408,223 B（`minecraft/sounds` 一家占 366 MiB），
/// 所以只补真缺的，每颗按 sha1 验，下不动也照样放行，让游戏的报错告诉我们缺哪一颗。
pub(crate) async fn prefetch_asset_objects(
    ctx: &LaunchContext,
    client: &reqwest::Client,
    report: &(dyn Fn(&str) + Send + Sync),
) -> Result<String, String> {
    let version = load_version(ctx, &ctx.version_id, 0)?;
    let index = version
        .asset_index
        .as_ref()
        .ok_or_else(|| "版本 JSON 没有 assetIndex 段".to_string())?;
    let index_path = ctx
        .assets_root
        .join("indexes")
        .join(format!("{}.json", index.id));
    let parsed = parse_asset_index_if_exists(&index_path)?
        .ok_or_else(|| format!("本地没有资源索引 {}", index.id))?;
    let items = build_asset_items(&parsed, &ctx.assets_root);
    if items.is_empty() {
        return Ok(format!("资源对象已齐（索引 {}）", index.id));
    }
    let total_bytes: u64 = items.iter().map(|item| item.size).sum();
    let total_files = items.len();
    report(&format!(
        "资源对象缺 {} 个 / {} B，开始下载",
        total_files, total_bytes
    ));
    download_all(
        client,
        items,
        &ctx.download_source,
        &ctx.version_id,
        Pipeline::Native,
        report,
    )
    .await?;
    Ok(format!(
        "资源对象补齐 {} 个（{} B）",
        total_files, total_bytes
    ))
}

/// classpath 里那颗 JNA jar 的版本号。坐标长这样：
/// `…/libraries/net/java/dev/jna/jna/5.19.1-mojang/jna-5.19.1-mojang.jar`。
/// Mojang 重打包时在版本号后挂 `-mojang`，Maven 上没这个坐标，取 `-` 前的主干。
pub(crate) fn jna_version_from_classpath(classpath: &[String]) -> Option<String> {
    const MARK: &str = "/net/java/dev/jna/jna/";
    for raw in classpath {
        let path = raw.replace('\\', "/");
        let Some(rest) = path.split_once(MARK).map(|(_, tail)| tail) else {
            continue;
        };
        let version = rest.split('/').next().unwrap_or_default();
        let base = version.split('-').next().unwrap_or_default();
        if base.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            return Some(base.to_string());
        }
    }
    None
}

/// JNA 官方 aar 的候选源。JNA 在 jar 里只发 glibc/darwin/windows 三形状的 `.so`，
/// Android 那份在 **aar** 的 `jni/<abi>/libjnidispatch.so` 里（bionic 链接），Maven 上两条路径都通。
pub(crate) fn jna_aar_candidates(version: &str) -> Vec<String> {
    let tail = format!("net/java/dev/jna/jna/{version}/jna-{version}.aar");
    [
        "https://maven.aliyun.com/repository/central/",
        "https://repo.huaweicloud.com/repository/maven/",
        "https://repo1.maven.org/maven2/",
    ]
    .into_iter()
    .map(|base| format!("{base}{tail}"))
    .collect()
}

/// 把 JNA 的 Android 原生层落到 natives 目录，供 `jna.boot.library.path` 指过去。
///
/// MC 26.4 的 `NativeLibrariesBootstrap.loadLibraries` 第一件正事就是无条件调 `loadJNA()`
/// （`com.sun.jna.Native.getLastError()`），任何 Throwable 都直接 CrashReport「Loading JNA」。
/// 版本 JSON 只给 jna 留了 glibc 分类器，JNA 于是从 jar 里抽出 `libc.so.6` 那份解到 tmp，
/// dlopen 报 `library "libc.so.6" not found`。这条路绕不过去，只能喂一颗 bionic 的。
pub(crate) async fn prefetch_jna_native(
    plan: &AndroidPlan,
    client: &reqwest::Client,
    abi_dir: &str,
) -> Result<String, String> {
    let target = Path::new(&plan.natives_dir).join("libjnidispatch.so");
    if target.is_file() {
        return Ok(format!("JNA 原生层已在本地：{}", target.display()));
    }
    let version = jna_version_from_classpath(&plan.classpath)
        .ok_or_else(|| "classpath 里没有 net.java.dev.jna:jna，不需要 JNA 原生层".to_string())?;
    let bytes = crate::loaders::fetch_first(client, &jna_aar_candidates(&version))
        .await
        .map_err(|error| format!("取 jna-{version}.aar 失败：{error}"))?;
    let entry = format!("jni/{abi_dir}/libjnidispatch.so");
    let mut archive = ZipArchive::new(std::io::Cursor::new(&bytes))
        .map_err(|error| format!("jna-{version}.aar 读成 zip 失败：{error}"))?;
    let mut found = archive
        .by_name(&entry)
        .map_err(|error| format!("jna-{version}.aar 里没有 {entry}：{error}"))?;
    let mut so = Vec::new();
    found
        .read_to_end(&mut so)
        .map_err(|error| format!("读 {entry} 失败：{error}"))?;
    if !so.starts_with(b"\x7fELF") {
        return Err(format!("{entry} 不是 ELF 文件（{} B）", so.len()));
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|error| format!("建 natives 目录失败：{error}"))?;
    }
    fs::write(&target, &so).map_err(|error| format!("写 {} 失败：{error}", target.display()))?;
    Ok(format!(
        "JNA 原生层 {version}/{abi_dir} 已下载 {} B → {}",
        so.len(),
        target.display()
    ))
}

/// MC 26.4.1 要的四组实体库（OpenAL / FreeType / shaderc / SPIRV-Cross）及其传递依赖，
/// 打成 `aurora-natives-<abi>.zip`，由 `scripts/android-natives-pack.sh` 产出。候选源和
/// JRE 索引同一套：分发站优先，GitHub / Gitee 上的仓库副本兜底。
///
/// 为什么不随 APK 装：这十四颗约 18 MiB，压在 APK 里每改一次界面都要重下整包；而且
/// `libz.so.1`、`libbz2.so.1.0` 这种带版本号尾巴的名字，安卓安装器解 APK 时只认
/// `lib*.so`，不保证落到 `/data/app/…/lib/<abi>/`。所以走「启动前按 manifest 校验后取到
/// 实例 natives 目录」这条，和 JNA 那颗官方 aar 完全同一做法。
pub(crate) fn android_natives_candidates(abi_dir: &str) -> Vec<String> {
    let tail = format!("runtimes/android/aurora-natives-{abi_dir}.zip");
    [
        "https://aurora.qlm.org.cn/download/",
        concat!(
            "https://raw.githubusercontent.com/xcqm12/aurora-launcher/aurora-launcher-android/",
            "server/distribution-site/download/"
        ),
        concat!(
            "https://gitee.com/xcqmtd/aurora-launcher/raw/aurora-launcher-android/",
            "server/distribution-site/download/"
        ),
    ]
    .into_iter()
    .map(|base| format!("{base}{tail}"))
    .collect()
}

/// 组件包里的清单。`name` 就是落位后的文件名（脚本里已经按 MC/LWJGL 期望的名字改过）。
#[derive(Deserialize, serde::Serialize)]
struct NativesManifest {
    abi: String,
    files: Vec<NativesFile>,
}

#[derive(Deserialize, serde::Serialize)]
struct NativesFile {
    name: String,
    size: u64,
    sha256: String,
}

/// manifest 落在 natives 目录里的名字。有它就说明上一轮已经逐颗校验过，可以直接看文件在不在，
/// 不必每次启动都重下 6 MiB。
fn natives_stamp_name(abi_dir: &str) -> String {
    format!(".aurora-natives-{abi_dir}.json")
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = sha2::Sha256::new();
    Digest::update(&mut hasher, bytes);
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>()
}

/// `LWJGL 库属性 → 文件名`。属性名逐个从上游源码核过（`org/lwjgl/system/Configuration.java`）：
/// `LIBRARY_NAME`=`org.lwjgl.libname`、`OPENAL_LIBRARY_NAME`、`SPVC_LIBRARY_NAME`、
/// `FREETYPE_LIBRARY_NAME`、`SHADERC_LIBRARY_NAME`，外加
/// `SPIRV_TOOLS_LIBRARY_NAME`=`org.lwjgl.shaderc.spirv_tools.libname`。
///
/// 最后一条是这轮才补上的：桌面端 Mojang 那颗 `libshaderc.so` 有 9 MiB，因为它把 glslang 和
/// SPIRV-Tools 静态链在了一起，所以 `SPV$Functions` 在属性不设时会退回 `Shaderc::getLibrary()`
/// 去要地址。我们用的是 Termux 那套分开链接的成品（`libshaderc.so` 只有 124 KiB，只导
/// `shaderc_*`），不设属性就会在 `SPV` 那 55 个函数上原地炸掉。MC 26.4.1 确实引用了
/// `org.lwjgl.util.shaderc.SPV`（`GLSLang`/`SPVOptimizer` 没引用，所以那两颗不用管）。
///
/// **SDL 那颗故意不在表里**，而且实例 natives 目录里也不放 `libSDL3.so`：窗口层（S1）用的是
/// 随 APK 装的那颗，`SDLActivity` 早于游戏用 `System.loadLibrary("SDL3")` 把它装进了本进程，
/// JNI 方法（`nativeSetupJNI`、`nativeRunMain` 那 67 颗 `Java_org_libsdl_app_*`）也只登记在
/// 那一份上。LWJGL 的 `SDL.java:12` 是
/// `Library.loadNative(SDL.class, "org.lwjgl.sdl", Configuration.SDL_LIBRARY_NAME.get(
/// Platform.mapLibraryNameBundled("SDL3")), true)`：给了绝对路径、或者 `org.lwjgl.librarypath`
/// 目录里有同名文件，它就会再 dlopen 一份**新的 SDL3 实例**（bionic 只按 realpath 去重，
/// 实例目录那颗和 APK 装的那颗是两个 inode）。两份 SDL3 各有一套全局状态——MC 调
/// `SDL_CreateWindow` 的那份从没拿到 Surface 和 JavaVM，游戏必然起不来。所以这里既不下发
/// `org.lwjgl.sdl.libname`（真机 test9 打过 `Loading library: …/natives/26.4.1/libSDL3.so`，
/// 就是这个坑），也不往实例目录复制那颗文件，让 LWJGL 走到 `loadNativeFromSystem("libSDL3.so")`：
/// 按 soname 的 dlopen 走的是本进程命名空间的搜索路径，命中的正是 `System.loadLibrary` 已经
/// 装上的那一份，天然去重。
const LWJGL_LIB_PROPS: &[(&str, &str)] = &[
    ("org.lwjgl.libname", "liblwjgl.so"),
    ("org.lwjgl.openal.libname", "libopenal.so"),
    ("org.lwjgl.spvc.libname", "libspirv-cross.so"),
    ("org.lwjgl.freetype.libname", "libfreetype.so"),
    ("org.lwjgl.shaderc.libname", "libshaderc.so"),
    ("org.lwjgl.shaderc.spirv_tools.libname", "libSPIRV-Tools-shared.so"),
];

/// 起 JVM 之前要逐个 dlopen 的十颗。顺序按真机 crash report 的 `Loading order` 字段
/// （`OpenAL,SDL,spvc,freetype,OpenGL,shaderc,STB`），`libjnidispatch.so` 再往前——
/// `NativeLibrariesBootstrap.loadLibraries` 第一件正事是无条件 `loadJNA()`，它在
/// `liblwjgl.so` 之前；`liblwjgl_opengl.so` / `liblwjgl_stb.so` 排在 core 之后，
/// 因为 OpenGL 和 STB 是最后两个 loader。
///
/// `liblwjgl_vma.so` 是 test12 真机加进来的：`loadLibraries()` 那八个名字（SDL/OpenGL/OpenAL/
/// STB/freetype/shaderc/spvc/vma）经 `Collections.shuffle` 打乱后逐个 load，vma 也在其中，
/// 缺它当场就是 `UnsatisfiedLinkError: Failed to locate library: liblwjgl_vma.so`，
/// 栈顶 `NativeLibrariesBootstrap.loadVma(…:348)` → `org.lwjgl.util.vma.Vma.<clinit>`。
///
/// 这十颗 loader 六颗致命（只有 `tryLoadingVulkan()` 自己 catch Throwable），所以缺哪颗都
/// 会伪装成「游戏启动失败」。缺库这件事在启动器里就该说清楚：库文件是启动器给的。
pub(crate) const ANDROID_NATIVE_PRECHECK: &[&str] = &[
    "libjnidispatch.so",
    "libopenal.so",
    "libSDL3.so",
    "libspirv-cross.so",
    "libfreetype.so",
    "liblwjgl.so",
    "libshaderc.so",
    "liblwjgl_opengl.so",
    "liblwjgl_stb.so",
    "liblwjgl_vma.so",
];

/// 已经落在 natives 目录里的那些，才下发绝对路径属性。
///
/// 必须挑着发：`Library.loadSystem` 的 METHOD 1 是「名字是绝对路径就直接 load，不兜底」，
/// 给一条指向不存在文件的路径，报出来的会是比「缺库」更难懂的 `UnsatisfiedLinkError`。
/// 没下发的仍然由 `org.lwjgl.librarypath` / `java.library.path` 两条搜索路径兜住。
pub(crate) fn lwjgl_lib_props(natives_dir: &str) -> Vec<(String, String)> {
    let dir = Path::new(natives_dir);
    LWJGL_LIB_PROPS
        .iter()
        .filter(|(_, file)| dir.join(file).is_file())
        .map(|(prop, file)| (prop.to_string(), dir.join(file).display().to_string()))
        .chain(std::iter::once((
            "org.lwjgl.util.DebugLoader".to_string(),
            "true".to_string(),
        )))
        .collect()
}

/// 只看 stamp + 文件在不在、大小对不对。sha256 是在入库那一刻逐颗验过的（下面
/// `prefetch_android_natives`），每次启动再哈希 18 MiB 对手机是白付的几百毫秒。
fn natives_already_ready(natives_dir: &Path, abi_dir: &str) -> Option<(usize, u64)> {
    let raw = fs::read(natives_dir.join(natives_stamp_name(abi_dir))).ok()?;
    let manifest: NativesManifest = serde_json::from_slice(&raw).ok()?;
    let mut total = 0u64;
    for file in &manifest.files {
        // 只看存在与大小：内容已经在校验入库那一刻定死，运行期改这个目录的人等于改游戏本体。
        let meta = fs::metadata(natives_dir.join(&file.name)).ok()?;
        if !meta.is_file() || meta.len() != file.size {
            return None;
        }
        total += file.size;
    }
    Some((manifest.files.len(), total))
}

/// 取原生层组件包并按 manifest 逐颗校验 sha256，落进实例的 natives 目录。
///
/// 这一步只做「有/没有」，不做「能不能用」：能不能 dlopen 由 `android_boot` 起 JVM 之前的
/// 预检负责，那里报出来的是 linker 原文（缺依赖、架构不符都会在那句话里）。
pub(crate) async fn prefetch_android_natives(
    plan: &AndroidPlan,
    client: &reqwest::Client,
    abi_dir: &str,
) -> Result<String, String> {
    let dir = Path::new(&plan.natives_dir);
    if let Some((count, bytes)) = natives_already_ready(dir, abi_dir) {
        return Ok(format!(
            "原生层组件包已就位（{count} 颗共 {bytes} B），跳过下载"
        ));
    }
    let urls = android_natives_candidates(abi_dir);
    let bytes = crate::loaders::fetch_first(client, &urls)
        .await
        .map_err(|error| format!("取 aurora-natives-{abi_dir}.zip 失败：{error}"))?;
    let mut archive = ZipArchive::new(std::io::Cursor::new(&bytes))
        .map_err(|error| format!("aurora-natives-{abi_dir}.zip 读不成 zip：{error}"))?;
    let mut manifest_raw = Vec::new();
    archive
        .by_name("manifest.json")
        .map_err(|error| format!("组件包里没有 manifest.json：{error}"))?
        .read_to_end(&mut manifest_raw)
        .map_err(|error| format!("读 manifest.json 失败：{error}"))?;
    let manifest: NativesManifest =
        serde_json::from_slice(&manifest_raw).map_err(|error| format!("manifest.json 不合法：{error}"))?;
    if manifest.abi != abi_dir {
        return Err(format!(
            "组件包是给 {} 的，本机要 {}",
            manifest.abi, abi_dir
        ));
    }
    if manifest.files.is_empty() {
        return Err("组件包的 manifest 里一个文件都没有".to_string());
    }
    fs::create_dir_all(dir).map_err(|error| format!("建 natives 目录失败：{error}"))?;
    let mut written = 0usize;
    let mut total = 0u64;
    for file in &manifest.files {
        let mut blob = Vec::new();
        archive
            .by_name(&file.name)
            .map_err(|error| format!("组件包里没有 {}：{error}", file.name))?
            .read_to_end(&mut blob)
            .map_err(|error| format!("读 {} 失败：{error}", file.name))?;
        let got = sha256_hex(&blob);
        if got != file.sha256 {
            return Err(format!(
                "{} 哈希不符（want {} got {}）",
                file.name, file.sha256, got
            ));
        }
        if blob.len() as u64 != file.size {
            return Err(format!("{} 大小不符（manifest {}，实际 {}）", file.name, file.size, blob.len()));
        }
        if !blob.starts_with(b"\x7fELF") {
            return Err(format!("{} 不是 ELF 文件", file.name));
        }
        fs::write(dir.join(&file.name), &blob)
            .map_err(|error| format!("写 {} 失败：{error}", file.name))?;
        written += 1;
        total += file.size;
    }
    // stamp 最后写：中途失败时下一轮还会重来，不会把半套当成「已就位」。
    fs::write(dir.join(natives_stamp_name(abi_dir)), manifest_raw)
        .map_err(|error| format!("写组件包 stamp 失败：{error}"))?;
    Ok(format!(
        "原生层组件包已下载并校验 {written} 颗共 {} B → {}",
        total,
        dir.display()
    ))
}

/// 安卓进程内启动的「只读计划」：把版本 JSON 的 mainClass、真实 classpath、缺的库、
/// natives 与 Java 要求算出来，一个字节都不下载。
///
/// 桌面端的 `prepare` 是「补齐再启动」，手机上第一步要回答的是「这台机器到底缺哪几块」——
/// 少了安卓原生库这种事，边下载边启动只会把它伪装成游戏崩溃，读不出结论。
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AndroidPlan {
    pub version_id: String,
    pub main_class: String,
    /// 版本 JSON 的 javaVersion.majorVersion，缺失时按 17。
    pub required_java: u32,
    pub runtime_component: String,
    pub client_jar: String,
    /// 绝对路径，只放磁盘上真实存在的那些。
    pub classpath: Vec<String>,
    /// 缺的库：maven 坐标（原版 jar 写成「xxx.jar（原版客户端）」）。
    pub missing: Vec<String>,
    pub native_jobs: Vec<NativeJob>,
    /// 这个平台压根没有对应原生包的库（LWJGL 全线都在这里面）。
    pub missing_natives: Vec<String>,
    /// natives 用的 os 键：android / linux / none。
    pub natives_key: String,
    pub natives_dir: String,
    /// 进程内 JVM 的临时目录（`<game>/tmp`）。那颗 Termux JVM 把 `java.io.tmpdir` 默认成
    /// `/data/data/com.termux/files/usr/tmp`，机上没装 Termux 时那个目录不存在，JNA 解
    /// `libjnidispatch.so` 就直接抛 UnsatisfiedLinkError。
    pub tmp_dir: String,
    pub game_args: Vec<String>,
    pub asset_index: String,
    pub assets_ready: bool,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NativeJob {
    pub jar: String,
    pub exclude: Vec<String>,
}

/// 安卓该按哪个 os 键取 natives。判据是「JSON 里有没有人给 android 留过条目」，
/// 而不是 cfg!(android)：Pojav 系的加载器要是提供了 android 分类器，这里就自动改用它们。
fn android_natives_key(libraries: &[Library]) -> &'static str {
    let has = |key: &str| {
        libraries
            .iter()
            .any(|library| library.natives.as_ref().is_some_and(|n| n.contains_key(key)))
    };
    if has("android") {
        "android"
    } else if has("linux") {
        "linux"
    } else {
        "none"
    }
}

pub(crate) fn plan_android(ctx: &LaunchContext) -> Result<AndroidPlan, String> {
    let version = load_version(ctx, &ctx.version_id, 0)?;
    let main_class = version
        .main_class
        .clone()
        .ok_or_else(|| format!("版本 {} 的 JSON 里没有 mainClass", ctx.version_id))?;
    let required_java = version
        .java_version
        .as_ref()
        .map(|value| value.major_version)
        .unwrap_or(17);
    let runtime_component = version
        .java_version
        .as_ref()
        .and_then(|value| value.component.clone())
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| crate::runtime::component_for_major(required_java).to_string());
    let libraries = version.libraries.clone().unwrap_or_default();
    let mut plan = AndroidPlan {
        version_id: ctx.version_id.clone(),
        main_class,
        required_java,
        runtime_component,
        natives_key: android_natives_key(&libraries).to_string(),
        natives_dir: ctx
            .game_dir
            .join("natives")
            .join(&ctx.version_id)
            .display()
            .to_string(),
        tmp_dir: ctx.game_dir.join("tmp").display().to_string(),
        ..Default::default()
    };

    let client_jar_id = version
        .client_jar_id
        .clone()
        .unwrap_or_else(|| ctx.version_id.clone());
    if json_provides_client(&version) {
        match existing_version_file(ctx, &client_jar_id, &format!("{client_jar_id}.jar")) {
            Some(path) => plan.client_jar = path.display().to_string(),
            None => plan
                .missing
                .push(format!("{client_jar_id}.jar（原版客户端）")),
        }
    }

    let features: HashMap<String, bool> = HashMap::new();
    for library in libraries {
        if !rules_allow(&library.rules, &features) {
            continue;
        }
        if let Some(artifact) = library_artifact(&library, None) {
            let relative = artifact
                .path
                .clone()
                .or_else(|| maven_path(&library.name))
                .ok_or_else(|| format!("无法解析库路径：{}", library.name))?;
            match resolve_existing(ctx, &relative) {
                Some(path) => plan.classpath.push(path.display().to_string()),
                None => plan.missing.push(library.name.clone()),
            }
        }
        // 没有 android 分类器时退回 linux：只为把「缺哪些 .so」列全，能不能加载由
        // natives_key != android 那条说明兜着。
        let classifier = native_classifier_at(&library, &plan.natives_key)
            .or_else(|| native_classifier_at(&library, "linux"));
        let Some(classifier) = classifier else { continue };
        if let Some(artifact) = library_artifact(&library, Some(&classifier)) {
            let relative = artifact
                .path
                .clone()
                .or_else(|| maven_path(&format!("{}:{classifier}", library.name)))
                .ok_or_else(|| format!("无法解析 natives 路径：{}", library.name))?;
            match resolve_existing(ctx, &relative) {
                Some(path) => plan.native_jobs.push(NativeJob {
                    jar: path.display().to_string(),
                    exclude: library
                        .extract
                        .as_ref()
                        .and_then(|value| value.exclude.clone())
                        .unwrap_or_default(),
                }),
                None => plan.missing_natives.push(library.name.clone()),
            }
        }
    }

    plan.asset_index = version
        .asset_index
        .as_ref()
        .map(|value| value.id.clone())
        .or_else(|| version.assets.clone())
        .unwrap_or_default();
    plan.assets_ready = !plan.asset_index.is_empty()
        && ctx.assets_root
            .join("indexes")
            .join(format!("{}.json", plan.asset_index))
            .exists();

    // classpath 用「:」拼：进程内启动把数组交给 main(String[])，没有 shell 参与，
    // 而 os.name=Linux 的运行层也只认冒号。
    let mut entries = Vec::with_capacity(plan.classpath.len() + 1);
    if json_provides_client(&version) && !plan.client_jar.is_empty() {
        entries.push(plan.client_jar.clone());
    }
    entries.extend(plan.classpath.iter().cloned());
    let classpath = entries.join(":");

    let mut placeholders: HashMap<&str, String> = HashMap::new();
    placeholders.insert("auth_player_name", ctx.username.clone());
    placeholders.insert("version_name", ctx.version_id.clone());
    placeholders.insert("game_directory", ctx.instance_dir.display().to_string());
    placeholders.insert("assets_root", ctx.assets_root.display().to_string());
    placeholders.insert("assets_index_name", plan.asset_index.clone());
    placeholders.insert("auth_uuid", ctx.uuid.clone());
    placeholders.insert("auth_access_token", ctx.access_token.clone());
    placeholders.insert("clientid", ctx.client_id.clone());
    placeholders.insert("auth_xuid", ctx.xuid.clone());
    placeholders.insert("user_type", ctx.user_type.clone());
    placeholders.insert(
        "version_type",
        version
            .version_type
            .clone()
            .unwrap_or_else(|| "release".into()),
    );
    placeholders.insert("natives_directory", plan.natives_dir.clone());
    placeholders.insert("launcher_name", "Aurora".into());
    placeholders.insert("launcher_version", env!("CARGO_PKG_VERSION").into());
    placeholders.insert("classpath", classpath);
    placeholders.insert("classpath_separator", ":".into());
    placeholders.insert("library_directory", ctx.libraries_root.display().to_string());
    placeholders.insert("user_properties", "{}".into());
    placeholders.insert("resolution_width", ctx.window_width.to_string());
    placeholders.insert("resolution_height", ctx.window_height.to_string());
    if let Some(game_args) = version
        .arguments
        .as_ref()
        .and_then(|value| value.game.as_ref())
    {
        for arg in collect_args(game_args, &features) {
            plan.game_args.push(replace_placeholders(&arg, &placeholders));
        }
    } else if let Some(legacy) = &version.minecraft_arguments {
        for arg in legacy.split_whitespace() {
            plan.game_args.push(replace_placeholders(arg, &placeholders));
        }
    }

    if plan.natives_key != "android" {
        plan.notes.push(
            "版本 JSON 没给任何库留 android 原生包，能拿到的只有 glibc 版 linux .so，bionic 加载不了。"
                .to_string(),
        );
    }
    if !plan.missing.is_empty() {
        plan.notes.push(format!(
            "版本没装完整：缺 {} 个库，先在「安装包」页面重装这个游戏版本或加载器。",
            plan.missing.len()
        ));
    }
    if !plan.assets_ready {
        plan.notes.push(format!(
            "资源索引 {} 还没下载，进游戏会先报缺资源。",
            if plan.asset_index.is_empty() {
                "未知"
            } else {
                &plan.asset_index
            }
        ));
    }
    Ok(plan)
}

/// 把计划里的 natives 解压出来。安卓上这一步多半空转（没有 android 包），
/// 但这条落盘路径要先跑通——将来接自制的 libglfw.so 就靠它。
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn unpack_android_natives(
    plan: &AndroidPlan,
    report: &(dyn Fn(&str) + Send + Sync),
) -> Result<usize, String> {
    let dir = Path::new(&plan.natives_dir);
    let mut done = 0usize;
    for job in &plan.native_jobs {
        extract_natives(Path::new(&job.jar), dir, &job.exclude, report)?;
        done += 1;
    }
    Ok(done)
}

pub async fn prepare(
    ctx: &LaunchContext,
    report: &(dyn Fn(&str) + Send + Sync),
) -> Result<Prepared, String> {
    report(&format!("读取版本 {}", ctx.version_id));
    let bootstrap_client = if ctx.proxy.trim().is_empty() {
        reqwest::Client::builder()
            .user_agent(&launcher_user_agent())
            .timeout(std::time::Duration::from_secs(20))
            .build()
            .map_err(|e| e.to_string())?
    } else {
        reqwest::Client::builder()
            .user_agent(&launcher_user_agent())
            .timeout(std::time::Duration::from_secs(20))
            .proxy(reqwest::Proxy::all(&ctx.proxy).map_err(|e| e.to_string())?)
            .build()
            .map_err(|e| e.to_string())?
    };
    let effective_source = resolve_download_source(&bootstrap_client, &ctx.download_source).await;
    if ctx.download_source == "auto" {
        report(&format!("自动下载源：{}", effective_source));
    }
    let pipeline = pipeline_of(&ctx.pipeline);
    if pipeline == Pipeline::Compat {
        report("兼容模式：沿用旧版启动管线（无并行/重试/JVM 优化）");
    }
    let version = load_version(ctx, &ctx.version_id, 0)?;
    let required_java = version
        .java_version
        .as_ref()
        .map(|value| value.major_version)
        .unwrap_or(17);
    let java_preferred = ctx
        .java
        .as_ref()
        .map(|path| path.to_string_lossy().to_string());
    // 版本 JSON 的 javaVersion.component 决定取哪一份官方运行时；缺失时
    // 按主版本猜（老版本的 JSON 里没写组件名）。
    let runtime_component = version
        .java_version
        .as_ref()
        .and_then(|value| value.component.clone())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| crate::runtime::component_for_major(required_java).to_string());
    let mode = crate::runtime::normalize_runtime_mode(&ctx.runtime_mode);
    // 用户在实例里手动指定过 Java 时不抢方向盘，其余情况才按策略走内置运行时。
    let mut preferred = java_preferred.clone();
    if java_preferred.is_none() && mode == crate::runtime::RuntimeMode::Managed {
        if let Some(root) = ctx.runtime_root.as_deref() {
            match crate::runtime::ensure_java(
                root,
                &ctx.proxy,
                &effective_source,
                &runtime_component,
                required_java,
                report,
            )
            .await
            {
                Ok(java) => preferred = Some(java.to_string_lossy().to_string()),
                Err(error) => report(&format!("内置运行时不可用（{error}），改用系统 Java…")),
            }
        }
    }
    let java_path = match find_java(preferred.as_deref(), required_java) {
        Ok(path) => path,
        Err(error) => {
            let Some(root) = ctx.runtime_root.as_deref() else {
                return Err(error);
            };
            if java_preferred.is_some() || mode == crate::runtime::RuntimeMode::Off {
                return Err(error);
            }
            report(&format!(
                "系统 Java 不满足要求（{error}），尝试下载内置运行时 {runtime_component}…"
            ));
            let java = match crate::runtime::ensure_java(
                root,
                &ctx.proxy,
                &effective_source,
                &runtime_component,
                required_java,
                report,
            )
            .await
            {
                Ok(java) => java,
                // 内置运行时下载失败（无网、镜像抽风、被安全软件拦截等）时，
                // 退回原来的提示，让用户看到「装 Java 17/21」这条可操作的路。
                Err(fallback) => {
                    report(&format!("内置运行时不可用（{fallback}）"));
                    return Err(error);
                }
            };
            find_java(Some(&java.to_string_lossy()), required_java).map_err(|_| {
                format!("内置运行时已下载但未能通过 Java {required_java} 校验，请在设置里改用系统 Java")
            })?
        }
    };
    report(&format!(
        "使用 Java {}：{}",
        required_java,
        java_path.display()
    ));

    let client = if ctx.proxy.trim().is_empty() {
        reqwest::Client::builder()
            .user_agent(&launcher_user_agent())
            .timeout(std::time::Duration::from_secs(120))
            .build()
            .map_err(|e| e.to_string())?
    } else {
        reqwest::Client::builder()
            .user_agent(&launcher_user_agent())
            .timeout(std::time::Duration::from_secs(120))
            .proxy(reqwest::Proxy::all(ctx.proxy.trim()).map_err(|e| e.to_string())?)
            .build()
            .map_err(|e| e.to_string())?
    };

    let mut downloads: Vec<DownloadItem> = Vec::new();
    let client_jar_id = version
        .client_jar_id
        .clone()
        .unwrap_or_else(|| ctx.version_id.clone());
    // client jar 的 SHA-1 用于 natives 缓存标记（见下方 marker 逻辑）。
    let client_jar_sha = version
        .downloads
        .as_ref()
        .and_then(|value| value.client.as_ref())
        .and_then(|artifact| artifact.sha1.clone());
    let client_jar =
        match existing_version_file(ctx, &client_jar_id, &format!("{client_jar_id}.jar")) {
            Some(path) => path,
            None => {
                let artifact = version
                    .downloads
                    .as_ref()
                    .and_then(|value| value.client.clone())
                    .ok_or_else(|| "版本 JSON 没有 client jar 下载信息".to_string())?;
                let target = ctx
                    .game_dir
                    .join("versions")
                    .join(&client_jar_id)
                    .join(format!("{client_jar_id}.jar"));
                downloads.push(DownloadItem {
                    url: artifact.url,
                    path: target.clone(),
                    sha1: artifact.sha1,
                    size: artifact.size.unwrap_or(0),
                });
                target
            }
        };

    let features: HashMap<String, bool> = HashMap::new();
    let mut classpath: Vec<PathBuf> = Vec::new();
    let mut natives_jobs: Vec<(PathBuf, Vec<String>)> = Vec::new();
    for library in version.libraries.clone().unwrap_or_default() {
        if !rules_allow(&library.rules, &features) {
            continue;
        }
        if let Some(artifact) = library_artifact(&library, None) {
            let relative = artifact
                .path
                .clone()
                .or_else(|| maven_path(&library.name))
                .ok_or_else(|| format!("无法解析库路径：{}", library.name))?;
            let existing = resolve_existing(ctx, &relative);
            let path = match existing {
                Some(path) => path,
                None => {
                    let target = ctx.libraries_root.join(&relative);
                    downloads.push(DownloadItem {
                        url: artifact.url,
                        path: target.clone(),
                        sha1: artifact.sha1,
                        size: artifact.size.unwrap_or(0),
                    });
                    target
                }
            };
            classpath.push(path);
        }
        if let Some(classifier) = native_classifier(&library) {
            if let Some(artifact) = library_artifact(&library, Some(&classifier)) {
                let relative = artifact
                    .path
                    .clone()
                    .or_else(|| maven_path(&format!("{}:{classifier}", library.name)))
                    .ok_or_else(|| format!("无法解析 natives 路径：{}", library.name))?;
                let existing = resolve_existing(ctx, &relative);
                let path = match existing {
                    Some(path) => path,
                    None => {
                        let target = ctx.libraries_root.join(&relative);
                        downloads.push(DownloadItem {
                            url: artifact.url,
                            path: target.clone(),
                            sha1: artifact.sha1,
                            size: artifact.size.unwrap_or(0),
                        });
                        target
                    }
                };
                let exclude = library
                    .extract
                    .as_ref()
                    .and_then(|value| value.exclude.clone())
                    .unwrap_or_default();
                natives_jobs.push((path, exclude));
            }
        }
    }

    let asset_index_id = version
        .asset_index
        .as_ref()
        .map(|value| value.id.clone())
        .or_else(|| version.assets.clone())
        .ok_or_else(|| "版本 JSON 没有 assetIndex".to_string())?;
    let assets_root = ctx.assets_root.clone();
    let asset_index_path = assets_root
        .join("indexes")
        .join(format!("{asset_index_id}.json"));
    let mut asset_index_item: Option<DownloadItem> = None;
    if !asset_index_path.exists() {
        let index = version
            .asset_index
            .as_ref()
            .ok_or_else(|| "版本 JSON 缺少 assetIndex 下载信息".to_string())?;
        asset_index_item = Some(DownloadItem {
            url: index.url.clone(),
            path: asset_index_path.clone(),
            sha1: index.sha1.clone(),
            size: index.size.unwrap_or(0),
        });
    }

    if let Some(logging) = &version.logging {
        if let Some(client_logging) = &logging.client {
            if let Some(file) = &client_logging.file {
                let target = assets_root
                    .join("log_configs")
                    .join(format!("{}.xml", file.id));
                if !target.exists() {
                    downloads.push(DownloadItem {
                        url: file.url.clone(),
                        path: target,
                        sha1: file.sha1.clone(),
                        size: file.size.unwrap_or(0),
                    });
                }
            }
        }
    }

    // 下载阶段。native：资源索引单独先取回（绝大多数启动已缓存，
    // miss 时仅 ~1 MB），随后 client jar、libraries 与几千个资源对象
    // 合成一个大批次并行下载，消除旧两阶段间的串行等待；compat：
    // 完全沿用旧的两阶段顺序。
    let parsed_assets = match pipeline {
        Pipeline::Native => {
            if let Some(item) = &asset_index_item {
                download_one(
                    &client,
                    item,
                    &effective_source,
                    &client_jar_id,
                    pipeline,
                )
                .await?;
            }
            let parsed = parse_asset_index_if_exists(&asset_index_path)?;
            let mut batch = downloads;
            if let Some(parsed) = &parsed {
                batch.extend(build_asset_items(parsed, &assets_root));
            }
            download_all(
                &client,
                batch,
                &effective_source,
                &client_jar_id,
                pipeline,
                report,
            )
            .await?;
            parsed
        }
        Pipeline::Compat => {
            let mut batch = downloads;
            if let Some(item) = asset_index_item {
                batch.push(item);
            }
            download_all(
                &client,
                batch,
                &effective_source,
                &client_jar_id,
                pipeline,
                report,
            )
            .await?;
            let parsed = parse_asset_index_if_exists(&asset_index_path)?;
            if let Some(parsed) = &parsed {
                download_all(
                    &client,
                    build_asset_items(parsed, &assets_root),
                    &effective_source,
                    &client_jar_id,
                    pipeline,
                    report,
                )
                .await?;
            }
            parsed
        }
    };
    if let Some(parsed) = &parsed_assets {
        if parsed.virtual_ || parsed.map_to_resources {
            let virtual_dir = assets_root.join(if parsed.map_to_resources {
                "resources"
            } else {
                "virtual/legacy"
            });
            for (name, object) in &parsed.objects {
                let source = assets_root
                    .join("objects")
                    .join(&object.hash[..2])
                    .join(&object.hash);
                let target = virtual_dir.join(name);
                if !target.exists() && source.exists() {
                    if let Some(parent) = target.parent() {
                        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                    }
                    fs::copy(&source, &target).map_err(|e| e.to_string())?;
                }
            }
        }
    }

    let natives_dir = ctx.game_dir.join("natives").join(&ctx.version_id);
    if !natives_jobs.is_empty() {
        let marker = natives_dir.join(".aurora-natives");
        // marker 记录 client jar 的 SHA-1：同版本号但 jar 变化（修复重装
        // 等）时自动重解压。旧版 marker 内容固定 "ok"，升级后首次启动会
        // 重解压一次并迁移到新格式；client jar 无 sha1 信息时保持 "ok"。
        let jar_stamp = client_jar_sha.clone().unwrap_or_else(|| "ok".into());
        let stale = match fs::read_to_string(&marker) {
            Ok(content) => content.trim() != jar_stamp,
            Err(_) => true,
        };
        if stale {
            let _ = fs::remove_dir_all(&natives_dir);
            fs::create_dir_all(&natives_dir).map_err(|e| e.to_string())?;
            for (archive, exclude) in &natives_jobs {
                extract_natives(archive, &natives_dir, exclude, report)?;
            }
            fs::write(&marker, jar_stamp).map_err(|e| e.to_string())?;
        }
    }

    let assets_dir = assets_root.display().to_string();
    let natives = natives_dir.display().to_string();
    let libraries_dir = ctx.libraries_root.display().to_string();
    let classpath = if json_provides_client(&version) {
        build_classpath(Some(&client_jar), &classpath)
    } else {
        // 继承型版本（Forge/NeoForge/Fabric）：不放原版 jar，避免模块冲突。
        build_classpath(None, &classpath)
    };
    let mut placeholders: HashMap<&str, String> = HashMap::new();
    placeholders.insert("auth_player_name", ctx.username.clone());
    placeholders.insert("version_name", ctx.version_id.clone());
    placeholders.insert("game_directory", ctx.instance_dir.display().to_string());
    placeholders.insert("assets_root", assets_dir.clone());
    placeholders.insert("assets_index_name", asset_index_id.clone());
    placeholders.insert("auth_uuid", ctx.uuid.clone());
    placeholders.insert("auth_access_token", ctx.access_token.clone());
    placeholders.insert("clientid", ctx.client_id.clone());
    placeholders.insert("auth_xuid", ctx.xuid.clone());
    placeholders.insert("user_type", ctx.user_type.clone());
    placeholders.insert(
        "version_type",
        version
            .version_type
            .clone()
            .unwrap_or_else(|| "release".into()),
    );
    placeholders.insert("natives_directory", natives.clone());
    placeholders.insert("launcher_name", "Aurora".into());
    placeholders.insert("launcher_version", env!("CARGO_PKG_VERSION").into());
    placeholders.insert("classpath", classpath.clone());
    placeholders.insert("classpath_separator", ";".into());
    placeholders.insert("library_directory", libraries_dir.clone());
    placeholders.insert("user_properties", "{}".into());
    placeholders.insert("resolution_width", ctx.window_width.to_string());
    placeholders.insert("resolution_height", ctx.window_height.to_string());

    let mut args: Vec<String> = Vec::new();
    if let Some(jvm) = version
        .arguments
        .as_ref()
        .and_then(|value| value.jvm.as_ref())
    {
        for arg in collect_args(jvm, &features) {
            args.push(replace_placeholders(&arg, &placeholders));
        }
    }
    if !args.iter().any(|arg| arg == "-cp" || arg == "-classpath") {
        args.push("-cp".into());
        args.push(classpath.clone());
    }
    args.extend(authlib_args(ctx.authlib.as_ref()));
    args.extend(ctx.ai_args.iter().cloned());
    if !args
        .iter()
        .any(|arg| arg.starts_with("-Djava.library.path="))
    {
        args.push(format!("-Djava.library.path={natives}"));
    }
    if !args
        .iter()
        .any(|arg| arg.starts_with("-Dminecraft.launcher.brand="))
    {
        args.push("-Dminecraft.launcher.brand=Aurora".into());
    }
    if !args
        .iter()
        .any(|arg| arg.starts_with("-Dminecraft.launcher.version="))
    {
        args.push(format!("-Dminecraft.launcher.version={}", env!("CARGO_PKG_VERSION")));
    }
    if let Some(logging) = version
        .logging
        .as_ref()
        .and_then(|value| value.client.as_ref())
    {
        if let (Some(argument), Some(file)) = (&logging.argument, &logging.file) {
            let path = assets_root
                .join("log_configs")
                .join(format!("{}.xml", file.id));
            let arg = argument.replace("${path}", &path.display().to_string());
            if !args.iter().any(|value| value == &arg) {
                args.push(arg);
            }
        }
    }
    // JVM 优化预设（仅 native 管线注入）：收集器组合冲突会让 JVM 直接
    // 拒绝启动，注入前先移除版本 JSON 自带的收集器 flags，再补预设；
    // 额外 JVM 参数随后追加。
    if pipeline == Pipeline::Native && ctx.jvm_optimize {
        if let Some(preset) = gc_preset_args(&ctx.jvm_gc, required_java) {
            const COLLECTORS: [&str; 5] = [
                "-XX:+UseG1GC",
                "-XX:+UseZGC",
                "-XX:+UseSerialGC",
                "-XX:+UseParallelGC",
                "-XX:+UseConcMarkSweepGC",
            ];
            args.retain(|arg| !COLLECTORS.contains(&arg.as_str()));
            for flag in preset {
                if !args.contains(&flag) {
                    args.push(flag);
                }
            }
        }
        for arg in ctx.extra_jvm_args.split_whitespace() {
            args.push(arg.to_string());
        }
        // 固定初始堆：启动期省去多次堆扩容与伴随 GC（详见 heap_args）。
        args.extend(heap_args(ctx.memory_mb));
    } else {
        args.push(format!("-Xmx{}M", ctx.memory_mb.max(512)));
    }
    args.push(
        version
            .main_class
            .clone()
            .ok_or_else(|| "版本 JSON 缺少 mainClass".to_string())?,
    );
    if let Some(game_args) = version
        .arguments
        .as_ref()
        .and_then(|value| value.game.as_ref())
    {
        for arg in collect_args(game_args, &features) {
            args.push(replace_placeholders(&arg, &placeholders));
        }
    } else if let Some(legacy) = &version.minecraft_arguments {
        for arg in legacy.split_whitespace() {
            args.push(replace_placeholders(arg, &placeholders));
        }
    }
    if pipeline == Pipeline::Native {
        for arg in ctx.extra_game_args.split_whitespace() {
            args.push(arg.to_string());
        }
        if ctx.fullscreen {
            args.push("--fullscreen".into());
        }
    }

    report("启动参数已生成");
    Ok(Prepared {
        java: java_path,
        args,
        cwd: ctx.instance_dir.clone(),
    })
}

/// 按字节读取子进程输出并用 UTF-8 有损解码：游戏日志可能混入系统编码字符，
/// `BufRead::lines()` 遇到非法 UTF-8 会提前结束，导致读取线程退出、日志面板停更。
fn pump_lines<R: Read>(
    reader: R,
    output_lines: &std::sync::atomic::AtomicUsize,
    on_line: &(dyn Fn(String) + Send + Sync),
) {
    use std::io::BufRead;
    let mut reader = std::io::BufReader::new(reader);
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        match reader.read_until(b'\n', &mut buffer) {
            Ok(0) => break,
            Ok(_) => {
                while matches!(buffer.last(), Some(b'\n') | Some(b'\r')) {
                    buffer.pop();
                }
                output_lines.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                on_line(String::from_utf8_lossy(&buffer).into_owned());
            }
            Err(_) => break,
        }
    }
}

pub fn spawn(
    prepared: &Prepared,
    on_line: Arc<dyn Fn(String) + Send + Sync>,
    on_exit: Arc<dyn Fn(Option<i32>) + Send + Sync>,
) -> Result<u32, String> {
    let mut command = Command::new(&prepared.java);
    command
        .args(&prepared.args)
        .current_dir(&prepared.cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide_console(&mut command);
    let mut child = command.spawn().map_err(|e| format!("无法启动 Java：{e}"))?;
    let pid = child.id();
    let output_lines = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut readers = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        let on_line = on_line.clone();
        let output_lines = Arc::clone(&output_lines);
        readers.push(std::thread::spawn(move || {
            pump_lines(stdout, &output_lines, on_line.as_ref());
        }));
    }
    if let Some(stderr) = child.stderr.take() {
        let on_line = on_line.clone();
        let output_lines = Arc::clone(&output_lines);
        readers.push(std::thread::spawn(move || {
            pump_lines(stderr, &output_lines, on_line.as_ref());
        }));
    }
    std::thread::spawn(move || {
        let status = child.wait();
        let code = status.as_ref().ok().and_then(|value| value.code());
        // 等输出线程把最后一批日志交给 on_line，再执行退出回调，避免崩溃检测漏掉末尾的 FATAL 行。
        for handle in readers {
            let _ = handle.join();
        }
        let _ = on_line(format!(
            "[Aurora] 游戏进程已退出：{}",
            status
                .map(|value| value.to_string())
                .unwrap_or_else(|error| error.to_string())
        ));
        // 非零退出但全程没有游戏输出时，给出排查方向而不是只留一个退出码。
        let failed = code.map(|value| value != 0).unwrap_or(true);
        if failed && output_lines.load(std::sync::atomic::Ordering::Relaxed) == 0 {
            let _ = on_line(
                "[Aurora] 进程退出前没有产生任何输出。常见原因：JVM 参数格式错误（例如 -D 缺少 = 值）、                 Java 与实例不兼容、或崩溃发生在日志系统初始化之前；可在实例管理中检查 Java 与内存设置。"
                    .to_string(),
            );
        }
        on_exit(code);
    });
    Ok(pid)
}

pub async fn smoke(ctx: &LaunchContext, seconds: u64) -> Result<String, String> {
    let lines: Arc<std::sync::Mutex<Vec<String>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
    let report_lines = lines.clone();
    let prepared = prepare(ctx, &move |message| {
        report_lines.lock().unwrap().push(message.to_string());
    })
    .await?;
    let output = lines.clone();
    let pid = spawn(
        &prepared,
        Arc::new(move |line| {
            let mut output = output.lock().unwrap();
            if output.len() < 400 {
                output.push(line);
            }
        }),
        Arc::new(|_| {}),
    )?;
    std::thread::sleep(std::time::Duration::from_secs(seconds));
    let mut command = Command::new("taskkill");
    command.args(["/PID", &pid.to_string(), "/T", "/F"]);
    hide_console(&mut command);
    let _ = command.output();
    let lines = lines.lock().unwrap().clone();
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jna_version_drops_the_mojang_suffix() {
        // Maven 上没有 `5.19.1-mojang` 这个坐标，aar 要找的是 `-` 前的主干版本。
        let classpath = vec![
            "/game/libraries/org/lwjgl/lwjgl/3.4.3-mojang/lwjgl-3.4.3-mojang.jar".to_string(),
            "/game/libraries/net/java/dev/jna/jna/5.19.1-mojang/jna-5.19.1-mojang.jar".to_string(),
        ];
        assert_eq!(jna_version_from_classpath(&classpath).as_deref(), Some("5.19.1"));
        // 反斜杠（桌面上跑同一段代码时）与没有 jna 两种情况都要有结论。
        let windows = vec!["C:\\game\\libraries\\net\\java\\dev\\jna\\jna\\5.13.0\\jna-5.13.0.jar".to_string()];
        assert_eq!(jna_version_from_classpath(&windows).as_deref(), Some("5.13.0"));
        assert_eq!(jna_version_from_classpath(&[]), None);
    }

    #[test]
    fn jna_aar_candidates_are_plain_maven_paths() {
        let urls = jna_aar_candidates("5.19.1");
        assert_eq!(urls.len(), 3);
        for url in &urls {
            assert!(
                url.ends_with("net/java/dev/jna/jna/5.19.1/jna-5.19.1.aar"),
                "坐标拼错：{url}"
            );
        }
    }

    #[test]
    fn natives_zip_urls_cover_site_and_repo_copies() {
        let urls = android_natives_candidates("arm64-v8a");
        assert_eq!(urls.len(), 3);
        assert!(urls[0].starts_with("https://aurora.qlm.org.cn/"));
        for url in &urls {
            assert!(
                url.ends_with("runtimes/android/aurora-natives-arm64-v8a.zip"),
                "包名拼错：{url}"
            );
        }
        // 仓库副本必须落在安卓线分支：v* tag 的桌面 CI 会重刷发行物，安卓产物不跟它走。
        assert!(urls[1].contains("/aurora-launcher-android/"));
        assert!(urls[2].contains("/aurora-launcher-android/"));
    }

    #[test]
    fn precheck_covers_every_fatal_loader() {
        // crash report 的 Loading order 是 OpenAL,SDL,spvc,freetype,OpenGL,shaderc,STB，
        // 七颗都要在；再加上 loadJNA 那颗、core，以及 test12 真机点名的 vma。
        // 少一颗就是让游戏去报 UnsatisfiedLinkError。
        let need = [
            "libjnidispatch.so",
            "libopenal.so",
            "libSDL3.so",
            "libspirv-cross.so",
            "libfreetype.so",
            "liblwjgl.so",
            "libshaderc.so",
            "liblwjgl_opengl.so",
            "liblwjgl_stb.so",
            "liblwjgl_vma.so",
        ];
        assert_eq!(ANDROID_NATIVE_PRECHECK, &need);
    }

    #[test]
    fn lwjgl_lib_props_only_point_at_files_that_exist() {
        let root = std::env::temp_dir().join("aurora-lwjgl-props");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let dir = root.to_string_lossy().to_string();
        let props = lwjgl_lib_props(&dir);
        // 空目录里只该剩 DebugLoader 一条：绝对路径属性会把 Library.loadSystem 逼进
        // 「METHOD 1: absolute path，不兜底」那条支路，指向不存在的文件比不发属性更糟。
        assert_eq!(props.len(), 1);
        assert_eq!(props[0].0, "org.lwjgl.util.DebugLoader");

        for name in ["libopenal.so", "libshaderc.so", "liblwjgl.so"] {
            fs::write(root.join(name), b"\x7fELFfake").unwrap();
        }
        let props = lwjgl_lib_props(&dir);
        let got: HashMap<String, String> = props.into_iter().collect();
        assert_eq!(
            got.get("org.lwjgl.openal.libname").map(|s| s.as_str()),
            Some(root.join("libopenal.so").to_string_lossy().as_ref())
        );
        assert_eq!(
            got.get("org.lwjgl.shaderc.spirv_tools.libname"),
            None,
            "没落位的库不该下发属性"
        );
        assert!(got.contains_key("org.lwjgl.libname"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn part_paths_stay_unique_per_target() {
        // 官方运行时清单里 java.exe / java.dll 这类同主名文件会并行下载，
        // 临时名若替换掉原后缀就会撞车（先完成的一方 rename 走，另一方 error 2）。
        let dir = PathBuf::from("runtime/bin");
        let exe = part_path(&dir.join("java.exe"));
        let dll = part_path(&dir.join("java.dll"));
        assert_ne!(exe, dll);
        assert_eq!(exe.file_name().unwrap().to_string_lossy(), "java.exe.aurora.part");
        assert_eq!(dll.file_name().unwrap().to_string_lossy(), "java.dll.aurora.part");
        // 无后缀文件也要有稳定临时名。
        assert_eq!(
            part_path(&PathBuf::from("objects/cd/cd1234")).file_name().unwrap().to_string_lossy(),
            "cd1234.aurora.part"
        );
    }

    #[test]
    fn gc_presets_follow_settings_and_java() {
        // g1：完整预设，实验选项解锁开关必须在前。
        let g1 = gc_preset_args("g1", 21).unwrap();
        assert!(g1.contains(&"-XX:+UseG1GC".to_string()));
        assert!(g1.contains(&"-XX:MaxGCPauseMillis=50".to_string()));
        assert!(g1.contains(&"-Dfml.ignoreInvalidMinecraftCertificates=true".to_string()));
        let unlock = g1
            .iter()
            .position(|arg| arg == "-XX:+UnlockExperimentalVMOptions")
            .unwrap();
        let experimental = g1
            .iter()
            .position(|arg| arg.starts_with("-XX:G1NewSizePercent"))
            .unwrap();
        assert!(unlock < experimental);
        // 内存与启动调优 flags（G1）。
        for flag in [
            "-XX:G1HeapRegionSize=16M",
            "-XX:+ParallelRefProcEnabled",
            "-XX:+UseStringDeduplication",
            "-XX:MetaspaceSize=256M",
            "-XX:+DisableExplicitGC",
        ] {
            assert!(g1.contains(&flag.to_string()), "G1 预设缺少 {flag}");
        }
        // off：不注入。
        assert!(gc_preset_args("off", 21).is_none());
        // zgc：21+ 带 ZGenerational；老 JVM（Java 8）回退 G1。
        let zgc21 = gc_preset_args("zgc", 21).unwrap();
        assert!(zgc21.contains(&"-XX:+UseZGC".to_string()));
        assert!(zgc21.contains(&"-XX:+ZGenerational".to_string()));
        // ZGC 只加 metaspace 预分配，无 G1 专属 flags。
        assert!(zgc21.contains(&"-XX:MetaspaceSize=256M".to_string()));
        assert!(!zgc21.contains(&"-XX:+UseStringDeduplication".to_string()));
        let zgc17 = gc_preset_args("zgc", 17).unwrap();
        assert!(zgc17.contains(&"-XX:+UseZGC".to_string()));
        assert!(!zgc17.contains(&"-XX:+ZGenerational".to_string()));
        assert_eq!(
            gc_preset_args("zgc", 8).unwrap(),
            gc_preset_args("g1", 8).unwrap()
        );
    }

    #[test]
    fn heap_args_scale_with_memory_setting() {
        // -Xms = Xmx/2，夹在 512..2048：默认 4096 → Xms 2048；小内存
        // 1024 → Xms 512；上限 32768 → Xms 2048。
        let args = heap_args(4096);
        assert_eq!(args, vec!["-Xmx4096M".to_string(), "-Xms2048M".to_string()]);
        assert_eq!(heap_args(1024), vec!["-Xmx1024M".to_string(), "-Xms512M".to_string()]);
        assert_eq!(heap_args(32768), vec!["-Xmx32768M".to_string(), "-Xms2048M".to_string()]);
        assert_eq!(heap_args(512), vec!["-Xmx512M".to_string(), "-Xms512M".to_string()]);
    }

    #[test]
    fn pipeline_mode_parsing() {
        assert_eq!(pipeline_of("native"), Pipeline::Native);
        assert_eq!(pipeline_of("compat"), Pipeline::Compat);
        // 未知值一律回落 native（设置项已做白名单归一，这里只是防御）。
        assert_eq!(pipeline_of(""), Pipeline::Native);
        assert_eq!(pipeline_of("whatever"), Pipeline::Native);
    }

    #[test]
    fn maven_path_matches_repository_layout() {
        assert_eq!(
            maven_path("net.fabricmc:fabric-loader:0.16.0"),
            Some("net/fabricmc/fabric-loader/0.16.0/fabric-loader-0.16.0.jar".into())
        );
        assert_eq!(
            maven_path("org.lwjgl:lwjgl:3.3.1:natives-windows"),
            Some("org/lwjgl/lwjgl/3.3.1/lwjgl-3.3.1-natives-windows.jar".into())
        );
        assert_eq!(maven_path("broken"), None);
    }

    #[test]
    fn vanilla_library_items_skip_present_and_denied() {
        // 不断言 os.name 相关的取舍：host_os_name() 随构建机器变，写死 windows/linux
        // 的断言会在另一种 runner 上假失败。这里只测与宿主无关的三条。
        let root = std::env::temp_dir().join("aurora-vanilla-items");
        let libs = root.join("libraries");
        let _ = fs::remove_dir_all(&root);
        let json = r#"{
          "id":"1.21.1",
          "libraries":[
            {"name":"com.mojang:present:1.0","downloads":{"artifact":{"path":"com/mojang/present/1.0/present-1.0.jar","url":"https://libraries.minecraft.net/com/mojang/present/1.0/present-1.0.jar","sha1":"aa","size":7}}},
            {"name":"org.lwjgl:lwjgl:3.4.3-mojang","downloads":{"artifact":{"path":"org/lwjgl/lwjgl/3.4.3-mojang/lwjgl-3.4.3-mojang.jar","url":"https://libraries.minecraft.net/org/lwjgl/lwjgl/3.4.3-mojang/lwjgl-3.4.3-mojang.jar","size":4096}}},
            {"name":"net.java.dev.jna:jna-platform:5.13.0","rules":[{"action":"deny"}]},
            {"name":"io.netty:netty-all:4.1.97.Final"}
          ]
        }"#;
        let present = libs.join("com/mojang/present/1.0/present-1.0.jar");
        fs::create_dir_all(present.parent().unwrap()).unwrap();
        fs::write(&present, b"1234567").unwrap();
        let items = vanilla_library_items(json, &libs).unwrap();
        let names: Vec<String> = items
            .iter()
            .map(|item| {
                item.path
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert!(
            !names.iter().any(|name| name == "present-1.0.jar"),
            "磁盘上已有的库不该再下一次：{names:?}"
        );
        assert!(
            !names.iter().any(|name| name.contains("jna-platform")),
            "无 os 限定的 deny 规则要生效：{names:?}"
        );
        assert!(names.iter().any(|name| name == "lwjgl-3.4.3-mojang.jar"));
        // 没有 downloads 的库退回 maven 坐标布局，仍然要能落对路径。
        assert!(
            names
                .iter()
                .any(|name| name == "netty-all-4.1.97.Final.jar"),
            "缺 downloads 时应按 maven_path 组装：{names:?}"
        );
        let lwjgl = items
            .iter()
            .find(|item| {
                item.path
                    .file_name()
                    .map(|value| value.to_string_lossy() == "lwjgl-3.4.3-mojang.jar")
                    .unwrap_or(false)
            })
            .unwrap();
        assert_eq!(lwjgl.size, 4096);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn mirror_maps_mojang_hosts() {
        assert_eq!(
            mirror_url(
                "https://resources.download.minecraft.net/ab/abcdef",
                "1.20.1"
            ),
            Some("https://bmclapi2.bangbang93.com/assets/ab/abcdef".into())
        );
        assert_eq!(
            mirror_url("https://libraries.minecraft.net/a/b/c.jar", "1.20.1"),
            Some("https://bmclapi2.bangbang93.com/maven/a/b/c.jar".into())
        );
        assert!(mirror_url("https://example.com/a", "1.20.1").is_none());
    }

    #[test]
    fn rules_respect_host_os_and_features() {
        // host_os_name 从这一版起跟着宿主平台走（安卓的 JVM 把 os.name 报成 Linux，
        // 只认 windows 会把 linux 专属库整批判掉），所以断言也必须按宿主算：写死
        // "windows" 的话，同一份正确实现在 GitHub 的 Linux runner 上就是红的。
        let features = HashMap::new();
        let here = host_os_name();
        // Mojang 的 os.name 只有 windows / osx / linux，取一个不是宿主的就够。
        let other = if here == "linux" { "windows" } else { "linux" };
        let rule = |action: &str, name: &str| Rule {
            action: action.into(),
            os: Some(OsRule {
                name: Some(name.into()),
                arch: None,
            }),
            features: None,
        };
        assert!(rules_allow(&Some(vec![rule("allow", here)]), &features));
        assert!(!rules_allow(&Some(vec![rule("allow", other)]), &features));
        assert!(!rules_allow(&Some(vec![rule("disallow", here)]), &features));
        // feature 规则与宿主无关：最后一条匹配的说了算，和官方 launcher 一致。
        let mut demo = HashMap::new();
        demo.insert("is_demo_user".to_string(), true);
        assert!(rules_allow(
            &Some(vec![Rule {
                action: "allow".into(),
                os: None,
                features: Some(demo.clone()),
            }]),
            &demo,
        ));
        assert!(!rules_allow(&Some(vec![Rule {
            action: "allow".into(),
            os: None,
            features: Some(demo),
        }]), &features,));
    }

    #[test]
    fn placeholders_are_replaced() {
        let mut map = HashMap::new();
        map.insert("auth_player_name", "Steve".to_string());
        map.insert("classpath", "a.jar;b.jar".to_string());
        assert_eq!(
            replace_placeholders("--username ${auth_player_name} -cp ${classpath}", &map),
            "--username Steve -cp a.jar;b.jar"
        );
    }

    #[test]
    fn json_provides_client_detection() {
        let mk = |name: &str| Library {
            name: name.into(),
            downloads: None,
            natives: None,
            rules: None,
            extract: None,
            url: None,
        };
        let vanilla = |libs: Vec<Library>| VersionJson {
            inherits_from: None,
            libraries: Some(libs),
            ..Default::default()
        };
        let inherited = |main_class: &str, libs: Vec<Library>| VersionJson {
            inherits_from: Some("1.20.1".into()),
            main_class: Some(main_class.into()),
            libraries: Some(libs),
            ..Default::default()
        };
        // 原版 JSON：需要放原版 jar
        assert!(json_provides_client(&vanilla(vec![mk("com.google.code.gson:gson:2.10")])));
        assert!(json_provides_client(&vanilla(vec![])));
        // Forge/NeoForge/Cleanroom：BootstrapLauncher/modlauncher 自己装配
        // 客户端，原版 jar 绝不能上 classpath（_1._20._1 模块冲突）。
        assert!(!json_provides_client(&inherited(
            "net.minecraftforge.bootstrap.BootstrapLauncher",
            vec![mk("net.minecraftforge:forge:1.20.1-47.4.28:universal")],
        )));
        assert!(!json_provides_client(&inherited(
            "cpw.mods.bootstraplauncher.BootstrapLauncher",
            vec![],
        )));
        assert!(!json_provides_client(&inherited(
            "cpw.mods.modlauncher.Launcher",
            vec![],
        )));
        assert!(!json_provides_client(&inherited(
            "com.cleanroommc.bootstrap.BootstrapLauncher",
            vec![],
        )));
        // Fabric/LegacyFabric（Knot）：游戏定位器扫描 classpath 找原版 jar，
        // 必须放（误当 Forge 处理会导致 couldn't locate the game）。
        assert!(json_provides_client(&inherited(
            "net.fabricmc.loader.impl.launch.knot.KnotClient",
            vec![mk("net.fabricmc:fabric-loader:0.16.0")],
        )));
        assert!(json_provides_client(&inherited(
            "net.fabricmc.loader.impl.launch.knot.KnotClient",
            vec![
                mk("net.fabricmc:fabric-loader:0.16.0"),
                mk("net.minecraft:client:1.20.1"),
            ],
        )));
        // 老 Forge/LiteLoader（Launchwrapper）与 OptiFine（原版 mainClass）
        // 同样需要原版 jar。
        assert!(json_provides_client(&inherited(
            "net.minecraft.launchwrapper.Launch",
            vec![mk("net.minecraftforge:forge:1.12.2-14.23.5.2859")],
        )));
        assert!(json_provides_client(&inherited(
            "net.minecraft.client.main.Main",
            vec![mk("optifine:OptiFine:HD_U_I6")],
        )));
    }

    #[test]
    fn missing_version_json_names_probed_paths() {
        let probed = vec![
            PathBuf::from("D:/aurora/instances/a/game/versions/1.21.1/1.21.1.json"),
            PathBuf::from("D:/aurora/shared/versions/1.21.1/1.21.1.json"),
        ];
        let top = missing_version_message("1.21.1", 0, &probed);
        assert!(top.contains("安装游戏版本或加载器"), "{top}");
        assert!(top.contains("instances/a/game"), "{top}");
        assert!(top.contains("shared/versions"), "{top}");
        let inherited = missing_version_message("1.20.1", 1, &probed);
        assert!(inherited.contains("重新安装依赖它的加载器"), "{inherited}");
        assert!(!inherited.contains("还没装上这个版本"), "{inherited}");
    }

    #[test]
    fn merged_inherited_version_keeps_inherits_from() {
        let mk = |name: &str| Library {
            name: name.into(),
            downloads: None,
            natives: None,
            rules: None,
            extract: None,
            url: None,
        };
        let vanilla = VersionJson {
            id: "1.20.1".into(),
            inherits_from: None,
            libraries: Some(vec![mk("com.google.code.gson:gson:2.10")]),
            ..Default::default()
        };
        let child = VersionJson {
            id: "1.20.1-forge-47.4.28".into(),
            inherits_from: Some("1.20.1".into()),
            main_class: Some("cpw.mods.bootstraplauncher.BootstrapLauncher".into()),
            libraries: Some(vec![mk("net.minecraftforge:forge:1.20.1-47.4.28:universal")]),
            ..Default::default()
        };
        // 真实启动路径是 load_version -> merge_child -> json_provides_client；
        // 合并后必须保留继承标记与 forge 的 mainClass，否则原版 jar 会被
        // 放上 classpath，重新触发 _1._20._1 模块冲突。
        let merged = merge_child(vanilla, child);
        assert_eq!(merged.inherits_from.as_deref(), Some("1.20.1"));
        assert!(!json_provides_client(&merged));
    }

    #[test]
    fn build_classpath_omits_absent_client_jar() {
        let libs = vec![PathBuf::from("C:/libs/a.jar")];
        assert_eq!(
            build_classpath(Some(Path::new("C:/versions/1.20.1/1.20.1.jar")), &libs),
            "C:/versions/1.20.1/1.20.1.jar;C:/libs/a.jar"
        );
        assert_eq!(build_classpath(None, &libs), "C:/libs/a.jar");
    }

    #[test]
    fn mirror_url_at_maps_bmclapi_compatible_layout() {
        let base = "https://mc.elingfeng.com";
        assert_eq!(
            mirror_url_at(base, "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json", "1.20.1").as_deref(),
            Some("https://mc.elingfeng.com/mc/game/version_manifest_v2.json")
        );
        assert_eq!(
            mirror_url_at(base, "https://piston-data.mojang.com/v1/objects/abc/client.jar", "1.20.1").as_deref(),
            Some("https://mc.elingfeng.com/v1/objects/abc/client.jar")
        );
        assert_eq!(
            mirror_url_at(base, "https://libraries.minecraft.net/com/google/code/gson/gson/2.10/gson-2.10.jar", "1.20.1").as_deref(),
            Some("https://mc.elingfeng.com/maven/com/google/code/gson/gson/2.10/gson-2.10.jar")
        );
        assert_eq!(
            mirror_url_at(base, "https://maven.minecraftforge.net/maven/net/minecraftforge/forge/1.20.1-47.4.28/forge-1.20.1-47.4.28-installer.jar", "1.20.1").as_deref(),
            Some("https://mc.elingfeng.com/maven/net/minecraftforge/forge/1.20.1-47.4.28/forge-1.20.1-47.4.28-installer.jar")
        );
        // NeoForge 去掉 /releases 前缀
        assert_eq!(
            mirror_url_at(base, "https://maven.neoforged.net/releases/net/neoforged/neoforge/20.4.237/neoforge-20.4.237-installer.jar", "1.20.4").as_deref(),
            Some("https://mc.elingfeng.com/maven/net/neoforged/neoforge/20.4.237/neoforge-20.4.237-installer.jar")
        );
        // assets 双段映射
        assert_eq!(
            mirror_url_at(base, "https://resources.download.minecraft.net/0f/0fabc", "1.20.1").as_deref(),
            Some("https://mc.elingfeng.com/assets/0f/0fabc")
        );
        // 无映射的 host 返回 None
        assert_eq!(mirror_url_at(base, "https://example.com/x", "1.20.1"), None);
    }

    #[test]
    fn candidates_custom_mirror_first_official_fallback() {
        let urls = candidates(
            "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json",
            "custom:https://mc.elingfeng.com",
            "1.20.1",
        );
        assert_eq!(urls.len(), 2);
        assert!(urls[0].starts_with("https://mc.elingfeng.com/"));
        assert!(urls[1].starts_with("https://piston-meta.mojang.com/"));
        // 不可映射的 host 只剩官方
        let urls = candidates("https://example.com/x", "custom:https://mc.elingfeng.com", "1.20.1");
        assert_eq!(urls, vec!["https://example.com/x".to_string()]);
    }

    #[test]
    fn download_source_pick_prefers_faster_alive_source() {
        use std::time::Duration;
        assert_eq!(pick_download_source(Some(Duration::from_millis(50)), Some(Duration::from_millis(20))), "bmclapi");
        assert_eq!(pick_download_source(Some(Duration::from_millis(20)), Some(Duration::from_millis(50))), "official");
        assert_eq!(pick_download_source(Some(Duration::from_millis(20)), None), "official");
        assert_eq!(pick_download_source(None, Some(Duration::from_millis(20))), "bmclapi");
        assert_eq!(pick_download_source(None, None), "official");
    }

    #[test]
    fn loader_mavens_map_to_bmclapi() {
        let url = "https://maven.minecraftforge.net/net/minecraftforge/forge/1.20.1-47.3.0/forge-1.20.1-47.3.0-installer.jar";
        assert_eq!(
            mirror_url(url, "1.20.1").as_deref(),
            Some("https://bmclapi2.bangbang93.com/maven/net/minecraftforge/forge/1.20.1-47.3.0/forge-1.20.1-47.3.0-installer.jar")
        );
        let url = "https://maven.neoforged.net/releases/net/neoforged/neoforge/20.4.237/neoforge-20.4.237-installer.jar";
        assert_eq!(
            mirror_url(url, "20.4.237").as_deref(),
            Some("https://bmclapi2.bangbang93.com/maven/net/neoforged/neoforge/20.4.237/neoforge-20.4.237-installer.jar")
        );
        // Fabric 的 maven 走 /maven/；meta 端点没有镜像，映射过去只会 404。
        assert_eq!(
            mirror_url("https://maven.fabricmc.net/net/fabricmc/fabric-loader/0.16.14/fabric-loader-0.16.14.jar", "1.21.1").as_deref(),
            Some("https://bmclapi2.bangbang93.com/maven/net/fabricmc/fabric-loader/0.16.14/fabric-loader-0.16.14.jar")
        );
        assert_eq!(
            mirror_url(
                "https://meta.fabricmc.net/v2/versions/loader/1.21.1/0.16.14/profile/json",
                "1.21.1"
            ),
            None
        );
        assert_eq!(
            mirror_url("https://maven.legacyfabric.net/net/legacyfabric/legacy-fabric-loader/0.15.11/legacy-fabric-loader-0.15.11.jar", "1.8.9"),
            None
        );
        assert_eq!(
            mirror_url_at("https://mirror.example.com", "https://maven.fabricmc.net/net/fabricmc/intermediary/1.21.1/intermediary-1.21.1.jar", "1.21.1").as_deref(),
            Some("https://mirror.example.com/maven/net/fabricmc/intermediary/1.21.1/intermediary-1.21.1.jar")
        );
    }

    #[test]
    fn authlib_args_inject_agent_and_metadata() {
        let info = crate::yggdrasil::LaunchAuthlib {
            jar: PathBuf::from("C:\\aurora\\authlib-injector-1.2.8.jar"),
            server: "https://littleskin.cn/api/yggdrasil/".into(),
            prefetched: "eyJtZXRhIjp7fX0=".into(),
        };
        let args = authlib_args(Some(&info));
        assert_eq!(args.len(), 2);
        assert!(args[0].starts_with("-javaagent:"));
        assert!(args[0].ends_with("authlib-injector-1.2.8.jar=https://littleskin.cn/api/yggdrasil/"));
        assert!(args[1].starts_with("-Dauthlibinjector.yggdrasil.prefetched="));
        assert!(authlib_args(None).is_empty());
    }

    fn scratch_context(name: &str) -> (PathBuf, LaunchContext) {
        let root = std::env::temp_dir().join(format!("aurora-plan-{name}"));
        let _ = fs::remove_dir_all(&root);
        let game_dir = root.join("game");
        let instance_dir = root.join("instance");
        fs::create_dir_all(&game_dir).unwrap();
        fs::create_dir_all(&instance_dir).unwrap();
        let context = LaunchContext {
            instance_dir,
            game_dir: game_dir.clone(),
            assets_root: game_dir.join("assets"),
            libraries_root: game_dir.join("libraries"),
            shared_root: None,
            version_id: "26.4.1".into(),
            java: None,
            memory_mb: 1024,
            username: "Steve".into(),
            uuid: "0".repeat(32),
            access_token: "0".into(),
            user_type: "msa".into(),
            client_id: String::new(),
            xuid: String::new(),
            authlib: None,
            ai_args: Vec::new(),
            download_source: "official".into(),
            proxy: String::new(),
            pipeline: "native".into(),
            jvm_optimize: false,
            jvm_gc: "default".into(),
            extra_jvm_args: String::new(),
            extra_game_args: String::new(),
            runtime_root: None,
            runtime_mode: "auto".into(),
            window_width: 1280,
            window_height: 720,
            fullscreen: false,
        };
        (root, context)
    }

    #[test]
    fn android_plan_lists_gaps_without_touching_network() {
        let (root, ctx) = scratch_context("gaps");
        let version_dir = ctx.game_dir.join("versions").join("26.4.1");
        fs::create_dir_all(&version_dir).unwrap();
        fs::write(
            version_dir.join("26.4.1.json"),
            r#"{
              "id": "26.4.1",
              "mainClass": "net.minecraft.client.main.Main",
              "javaVersion": { "majorVersion": 25, "component": "java-runtime-epsilon" },
              "assetIndex": { "id": "26", "url": "https://example.com/26.json" },
              "arguments": {
                "game": ["--username", "${auth_player_name}", "--assets", "${assets_index_name}"],
                "jvm": ["-Xmx1G"]
              },
              "libraries": [
                { "name": "com.example:here:1.0",
                  "downloads": { "artifact": { "path": "com/example/here/1.0/here-1.0.jar", "url": "https://example.com/a" } } },
                { "name": "com.example:gone:1.0",
                  "downloads": { "artifact": { "path": "com/example/gone/1.0/gone-1.0.jar", "url": "https://example.com/b" } } },
                { "name": "org.lwjgl:lwjgl:3.4.3-mojang",
                  "natives": { "linux": "natives-linux" },
                  "downloads": { "classifiers": { "natives-linux": { "path": "org/lwjgl/lwjgl/3.4.3-mojang/lwjgl-3.4.3-mojang-natives-linux.jar", "url": "https://example.com/c" } } } }
              ],
              "downloads": { "client": { "path": "net/minecraft/client/26.4.1/client-26.4.1.jar", "url": "https://example.com/client" } }
            }"#,
        )
        .unwrap();
        // 只把「磁盘上真有」的那一个 jar 放上去，其余必须出现在 missing 里。
        let here = ctx.libraries_root.join("com/example/here/1.0/here-1.0.jar");
        fs::create_dir_all(here.parent().unwrap()).unwrap();
        fs::write(&here, b"jar").unwrap();

        let plan = plan_android(&ctx).unwrap();
        assert_eq!(plan.main_class, "net.minecraft.client.main.Main");
        assert_eq!(plan.required_java, 25);
        assert_eq!(plan.runtime_component, "java-runtime-epsilon");
        assert_eq!(plan.classpath, vec![here.display().to_string()]);
        assert!(plan.missing.iter().any(|name| name == "com.example:gone:1.0"));
        assert!(plan
            .missing
            .iter()
            .any(|name| name.starts_with("26.4.1.jar（原版客户端）")));
        // Mojang 没提供 android 原生包，只能退到 linux 并把它记成缺口。
        assert_eq!(plan.natives_key, "linux");
        assert!(plan.native_jobs.is_empty());
        assert_eq!(plan.missing_natives, vec!["org.lwjgl:lwjgl:3.4.3-mojang"]);
        assert!(!plan.assets_ready);
        assert_eq!(
            plan.game_args,
            vec!["--username", "Steve", "--assets", "26"]
        );
        assert!(plan
            .notes
            .iter()
            .any(|note| note.contains("android 原生包") && note.contains("bionic")));
        // JNA 解 native 的那个临时目录必须落在实例里——进程内 JVM 的默认值是
        // `/data/data/com.termux/files/usr/tmp`，没装 Termux 的机上它不存在。
        assert!(plan.tmp_dir.ends_with("tmp"));
        assert!(Path::new(&plan.tmp_dir).starts_with(&ctx.game_dir));
        assert_eq!(unpack_android_natives(&plan, &|_| {}).unwrap(), 0);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn android_plan_joins_classpath_with_colon_and_uses_existing_jars() {
        let (root, ctx) = scratch_context("colon");
        let version_dir = ctx.game_dir.join("versions").join("26.4.1");
        fs::create_dir_all(&version_dir).unwrap();
        fs::write(version_dir.join("26.4.1.jar"), b"client").unwrap();
        fs::write(version_dir.join("26.4.1.json"),
            r#"{
              "id": "26.4.1",
              "mainClass": "net.minecraft.client.main.Main",
              "assets": "26",
              "arguments": { "game": ["--classpath", "${classpath}", "--sep", "${classpath_separator}"] },
              "libraries": [
                { "name": "com.example:here:1.0",
                  "downloads": { "artifact": { "path": "com/example/here/1.0/here-1.0.jar", "url": "https://example.com/a" } } },
                { "name": "org.lwjgl:lwjgl:3.4.3-mojang",
                  "natives": { "android": "natives-android" },
                  "downloads": { "classifiers": { "natives-android": { "path": "org/lwjgl/lwjgl/3.4.3-mojang/lwjgl-3.4.3-mojang-natives-android.jar", "url": "https://example.com/c" } } } }
              ],
              "downloads": { "client": { "path": "net/minecraft/client/26.4.1/client-26.4.1.jar", "url": "https://example.com/client" } }
            }"#).unwrap();
        let jar = ctx.libraries_root.join("com/example/here/1.0/here-1.0.jar");
        fs::create_dir_all(jar.parent().unwrap()).unwrap();
        fs::write(&jar, b"jar").unwrap();
        let native = ctx
            .libraries_root
            .join("org/lwjgl/lwjgl/3.4.3-mojang/lwjgl-3.4.3-mojang-natives-android.jar");
        fs::create_dir_all(native.parent().unwrap()).unwrap();
        // 空 zip（只有中央目录结束记录）：解出 0 个文件，但这条落盘路径必须走通。
        let mut empty_zip = vec![0u8; 22];
        empty_zip[..4].copy_from_slice(&[0x50, 0x4b, 0x05, 0x06]);
        fs::write(&native, empty_zip).unwrap();
        fs::create_dir_all(ctx.assets_root.join("indexes")).unwrap();
        fs::write(ctx.assets_root.join("indexes").join("26.json"), "{}").unwrap();

        let plan = plan_android(&ctx).unwrap();
        // 加载器给了 android 分类器时不再退回 linux，也不写那条「没有安卓原生库」的提示。
        assert_eq!(plan.natives_key, "android");
        assert!(plan.notes.iter().all(|note| !note.contains("bionic")));
        assert!(plan.assets_ready);
        let joined = format!("{}:{}", version_dir.join("26.4.1.jar").display(), jar.display());
        assert_eq!(plan.game_args, vec!["--classpath", &joined, "--sep", ":"]);
        assert_eq!(plan.native_jobs.len(), 1);
        assert_eq!(
            unpack_android_natives(&plan, &|_| {}).unwrap(),
            1,
            "natives 解压要落在计划里的目录"
        );
        assert!(Path::new(&plan.natives_dir).is_dir());
        let _ = fs::remove_dir_all(&root);
    }
}

