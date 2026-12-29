//! 模组兼容性转换器：把一个桌面 Minecraft 模组 jar 变成安卓运行层能加载的形式。
//!
//! 「把模组自动转换成手机能识别的语言」在字节码层面其实不存在——`.class` 在任何
//! JVM 上都能直接跑。真正让模组在手机上崩溃的是四类**平台相关**内容，本模块逐层
//! 检测并给出可执行的改写方案：
//!
//! 1. 原生库：jar 里内嵌的 `.dll` / Windows-x64、Linux-x64 的 `.so`。手机上只能加载
//!    `aarch64`（或 `armv7`）的 ELF，其余必须剔除并换成对应架构的产物。
//! 2. AWT/Swing 配置界面：Fabric 的 `modmenu`、Forge 的 `clientGuiClass` 一旦引用
//!    `java/awt`、`javax/swing`，在没有 Caciocavallo 之类替身的运行层里会直接抛
//!    `NoClassDefFoundError`，需要在启动参数与实例记录里降级。
//! 3. Mixin：桌面输入相关目标（`org/glfw`、`com/mojang/blaze3d/platform/Window` 等）
//!    由运行层自己实现，模组若 mixin 这些类，注入点必须重新映射，属于「有风险」。
//! 4. 性能/兼容模组注入：按 MC 版本与加载器给出应当自动补装的模组清单（只出数据，
//!    下载复用现有 Modrinth 搜索与安装链路）。
//!
//! 核心函数只吃字节、不碰文件系统，可在桌面上完整单测；`*_instance_*` 命令层
//! 才负责定位实例目录并落盘。

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::path::Path;

/// 原生库的指令集。`Unknown` 表示头部无法识别（可能是压缩包、脚本或占位文件）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NativeArch {
    Aarch64,
    Arm,
    X86,
    X64,
    Unknown,
}

impl NativeArch {
    pub fn label(self) -> &'static str {
        match self {
            NativeArch::Aarch64 => "arm64",
            NativeArch::Arm => "armv7",
            NativeArch::X86 => "x86",
            NativeArch::X64 => "x86_64",
            NativeArch::Unknown => "unknown",
        }
    }

    /// 安卓（Termux/主流 SoC）能直接 dlopen 的架构。
    pub fn android_usable(self) -> bool {
        matches!(self, NativeArch::Aarch64 | NativeArch::Arm)
    }
}

/// 原生库的容器格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NativeFormat {
    Elf,
    Pe,
    MachO,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeKind {
    pub format: NativeFormat,
    pub arch: NativeArch,
}

fn u16le(b: &[u8], at: usize) -> Option<u16> {
    b.get(at..at + 2).map(|w| u16::from_le_bytes([w[0], w[1]]))
}

fn u32le(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4)
        .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
}

fn arch_from_elf_machine(machine: u16) -> NativeArch {
    match machine {
        3 => NativeArch::X86,
        40 => NativeArch::Arm,
        62 => NativeArch::X64,
        183 => NativeArch::Aarch64,
        _ => NativeArch::Unknown,
    }
}

fn arch_from_pe_machine(machine: u16) -> NativeArch {
    match machine {
        0x014c => NativeArch::X86,
        0x01c0 | 0x01c4 => NativeArch::Arm,
        0x8664 => NativeArch::X64,
        0xaa64 => NativeArch::Aarch64,
        _ => NativeArch::Unknown,
    }
}

fn arch_from_macho_cputype(cpu: u32) -> NativeArch {
    // 只关心小端序（0xfeedfacf / 0xfeedface）的常见值；大端 fat 头按 Unknown 处理。
    match cpu & 0x00ff_ffff {
        7 => NativeArch::X86,
        12 => NativeArch::Arm,
        0x0100_0007 | 0x0000_0107 => NativeArch::X64,
        0x0100_000c => NativeArch::Aarch64,
        _ => NativeArch::Unknown,
    }
}

/// 识别一段原生库字节属于哪种格式/指令集。只需读头部，允许截断的 buffer。
pub fn classify_native(bytes: &[u8]) -> NativeKind {
    if bytes.starts_with(b"\x7fELF") {
        // e_machine 在偏移 18（32/64 位布局一致）。
        let arch = u16le(bytes, 18).map(arch_from_elf_machine);
        return NativeKind {
            format: NativeFormat::Elf,
            arch: arch.unwrap_or(NativeArch::Unknown),
        };
    }
    if bytes.starts_with(b"MZ") {
        if let Some(lfanew) = u32le(bytes, 0x3c) {
            let off = lfanew as usize;
            if bytes.len() >= off + 6 && &bytes[off..off + 4] == b"PE\0\0" {
                if let Some(machine) = u16le(bytes, off + 4) {
                    return NativeKind {
                        format: NativeFormat::Pe,
                        arch: arch_from_pe_machine(machine),
                    };
                }
            }
        }
        return NativeKind {
            format: NativeFormat::Pe,
            arch: NativeArch::Unknown,
        };
    }
    if bytes.starts_with(b"\xfe\xed\xfa\xcf") || bytes.starts_with(b"\xfe\xed\xfa\xce") {
        let cpu = bytes
            .get(4..8)
            .map(|w| u32::from_be_bytes([w[0], w[1], w[2], w[3]]));
        return NativeKind {
            format: NativeFormat::MachO,
            arch: cpu.map(arch_from_macho_cputype).unwrap_or(NativeArch::Unknown),
        };
    }
    if bytes.starts_with(b"\xcf\xfa\xed\xfe") || bytes.starts_with(b"\xce\xfa\xed\xfe") {
        let cpu = bytes
            .get(4..8)
            .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]));
        return NativeKind {
            format: NativeFormat::MachO,
            arch: cpu.map(arch_from_macho_cputype).unwrap_or(NativeArch::Unknown),
        };
    }
    NativeKind {
        format: NativeFormat::Unknown,
        arch: NativeArch::Unknown,
    }
}

fn is_native_entry(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".dll") || lower.ends_with(".so") || lower.ends_with(".dylib")
}

/// jar 里的一个原生库条目。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NativeEntry {
    pub path: String,
    pub size: u64,
    pub format: NativeFormat,
    pub arch: NativeArch,
    /// 手机上可直接加载（arm/arm64 ELF）。
    pub usable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Loader {
    Fabric,
    Quilt,
    Forge,
    NeoForge,
    /// Liteloader / 独立 class / 数据包等识别不了的形态。
    Unknown,
}

/// AWT/Swing 与桌面输入相关的引用证据。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReferenceHit {
    /// 出现引用的 class（jar 内路径）。
    pub class: String,
    /// 命中的符号列表（去重、排序）。
    pub symbols: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MixinRisk {
    /// mixins.json 在 jar 里的路径。
    pub config: String,
    pub package: String,
    /// 引用了桌面输入/窗口类的 mixin（含目标类符号）。
    pub desktop_input: Vec<ReferenceHit>,
    /// client/server 注入条目数，用于判断「只影响服务端」这种情况。
    pub client_count: usize,
    pub server_count: usize,
}

/// 综合结论。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CompatVerdict {
    /// 直接可用。
    Ready,
    /// 可通过剔除原生库/降级配置界面解决。
    Rewritable,
    /// 触碰桌面输入或 mixin 目标，需要运行层配合，风险自负。
    Risky,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompatReport {
    pub file_name: String,
    pub size: u64,
    pub loader: Loader,
    /// fabric.mod.json / mods.toml / quilt.mod.json 里声明的 MC 版本范围（原文）。
    pub declared_versions: Vec<String>,
    pub signed: bool,
    pub natives: Vec<NativeEntry>,
    /// 需要替换掉的原生库（非 arm 或格式未知）。
    pub blocking_natives: Vec<NativeEntry>,
    pub awt: Vec<ReferenceHit>,
    pub desktop_input: Vec<ReferenceHit>,
    pub mixins: Vec<MixinRisk>,
    pub verdict: CompatVerdict,
    /// 人类可读的处置计划，前端直接展示。
    pub actions: Vec<String>,
}

const AWT_SYMBOLS: &[&str] = &["java/awt/", "javax/swing/", "java/awt.", "sun/awt"];
const DESKTOP_INPUT_SYMBOLS: &[&str] = &[
    "org/glfw",
    "org/lwjgl/glfw",
    "com/mojang/blaze3d/platform/Window",
    "com/mojang/blaze3d/platform/MouseHelper",
    "com/mojang/blaze3d/platform/KeyboardHandler",
    "com/mojang/blaze3d/platform/GLFW",
    "net/minecraft/client/InputConstants",
];

fn scan_symbols(bytes: &[u8], symbols: &[&str]) -> Vec<String> {
    let mut hits: BTreeSet<String> = BTreeSet::new();
    for symbol in symbols {
        if contains_slice(bytes, symbol.as_bytes()) {
            hits.insert((*symbol).to_string());
        }
    }
    hits.into_iter().collect()
}

/// `memchr` 级别的朴素子串查找（避免为此再加依赖）。
fn contains_slice(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return haystack == needle;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn declared_versions_from_fabric(value: &serde_json::Value) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(map) = value.get("depends").and_then(|d| d.as_object()) {
        for key in ["minecraft", "java"] {
            if let Some(range) = map.get(key).and_then(|v| v.as_str()) {
                out.push(format!("{key} {range}"));
            }
        }
    }
    out
}

/// 单个 jar 的完整体检。`bytes` 是 jar 全文。
pub fn analyze_jar(file_name: &str, bytes: &[u8]) -> Result<CompatReport, String> {
    let cursor = std::io::Cursor::new(bytes.to_vec());
    let mut archive = zip::ZipArchive::new(cursor).map_err(|e| format!("JAR 解析失败：{e}"))?;

    let mut natives: Vec<NativeEntry> = Vec::new();
    let mut awt: Vec<ReferenceHit> = Vec::new();
    let mut desktop_input: Vec<ReferenceHit> = Vec::new();
    let mut mixin_configs: Vec<(String, serde_json::Value)> = Vec::new();
    let mut loader = Loader::Unknown;
    let mut declared_versions: Vec<String> = Vec::new();
    let mut signed = false;
    let mut entry_points: Vec<String> = Vec::new();

    for index in 0..archive.len() {
        let mut file = archive
            .by_index(index)
            .map_err(|e| format!("读取条目失败：{e}"))?;
        let name = file.name().to_string();
        let size = file.size();
        let lower = name.to_ascii_lowercase();

        if lower.starts_with("meta-inf/")
            && (lower.ends_with(".sf") || lower.ends_with(".rsa") || lower.ends_with(".dsa"))
        {
            signed = true;
        }

        if is_native_entry(&name) {
            // 只需头部 64 KiB 判定格式，读全部反而慢。
            let mut head = Vec::new();
            file.by_ref()
                .take(64 * 1024)
                .read_to_end(&mut head)
                .map_err(|e| e.to_string())?;
            let kind = classify_native(&head);
            let usable = kind.format == NativeFormat::Elf && kind.arch.android_usable();
            let entry = NativeEntry {
                path: name.clone(),
                size,
                format: kind.format,
                arch: kind.arch,
                usable,
            };
            natives.push(entry);
            continue;
        }

        if lower.ends_with(".mixins.json") || lower.ends_with("-mixins.json") {
            let mut text = String::new();
            if file.read_to_string(&mut text).is_ok() {
                if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
                    mixin_configs.push((name.clone(), value));
                }
            }
            continue;
        }

        if lower.ends_with(".class") {
            let mut buf = Vec::new();
            // 超大 class（生成代码、shade 进来的依赖）不逐个扫，避免几十 MB 的模组卡住。
            if size > 4 * 1024 * 1024 {
                continue;
            }
            buf.reserve(size.min(256 * 1024) as usize);
            file.read_to_end(&mut buf).map_err(|e| e.to_string())?;
            let awt_hits = scan_symbols(&buf, AWT_SYMBOLS);
            if !awt_hits.is_empty() {
                awt.push(ReferenceHit {
                    class: name.clone(),
                    symbols: awt_hits,
                });
            }
            let input_hits = scan_symbols(&buf, DESKTOP_INPUT_SYMBOLS);
            if !input_hits.is_empty() {
                desktop_input.push(ReferenceHit {
                    class: name.clone(),
                    symbols: input_hits,
                });
            }
            continue;
        }

        if lower.ends_with("fabric.mod.json") || lower.ends_with("quilt.mod.json") {
            let mut text = String::new();
            if file.read_to_string(&mut text).is_ok() {
                if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
                    if lower.ends_with("quilt.mod.json") {
                        loader = Loader::Quilt;
                    } else {
                        loader = Loader::Fabric;
                    }
                    declared_versions.extend(declared_versions_from_fabric(&value));
                    if let Some(entrypoints) = value.get("entrypoints").and_then(|e| e.as_object()) {
                        for (kind, list) in entrypoints {
                            if let Some(items) = list.as_array() {
                                for item in items {
                                    entry_points.push(format!("{kind}:{item}"));
                                }
                            }
                        }
                    }
                }
            }
            continue;
        }

        if lower.ends_with("meta-inf/mods.toml") {
            let mut text = String::new();
            if file.read_to_string(&mut text).is_ok() {
                loader = if contains_slice(text.as_bytes(), b"neoforge") {
                    Loader::NeoForge
                } else {
                    Loader::Forge
                };
                for line in text.lines() {
                    let line = line.trim();
                    if line.starts_with("minecraftVersion") || line.starts_with("javaVersion") {
                        declared_versions.push(line.to_string());
                    }
                    if line.starts_with("clientGuiClass") {
                        entry_points.push(line.to_string());
                    }
                }
            }
            continue;
        }

        if lower.ends_with("fabric-refmap.json") || lower.ends_with("refmap.json") {
            // refmap 本身不需要单独处理，mixin 风险由目标类判定。
            continue;
        }
    }

    // mixin 配置里声明的类，逐个查它是否触碰桌面输入。
    let mut mixins: Vec<MixinRisk> = Vec::new();
    for (config, value) in &mixin_configs {
        let package = value
            .get("package")
            .and_then(|p| p.as_str())
            .unwrap_or_default()
            .to_string();
        let mut names: Vec<String> = Vec::new();
        for key in ["client", "server", "mixins"] {
            if let Some(list) = value.get(key).and_then(|v| v.as_array()) {
                for item in list.iter().filter_map(|v| v.as_str()) {
                    names.push(item.to_string());
                }
            }
        }
        let client_count = value
            .get("client")
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        let server_count = value
            .get("server")
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(0);

        let mut desktop: Vec<ReferenceHit> = Vec::new();
        let cursor = std::io::Cursor::new(bytes.to_vec());
        if let Ok(mut again) = zip::ZipArchive::new(cursor) {
            for name in names {
                let path = if package.is_empty() {
                    format!("{name}.class")
                } else {
                    format!("{}.class", package.replace('.', "/") + "/" + name.strip_prefix('.').unwrap_or(&name))
                };
                if let Ok(mut file) = again.by_name(&path) {
                    let mut buf = Vec::new();
                    if file.read_to_end(&mut buf).is_ok() {
                        let symbols = scan_symbols(&buf, DESKTOP_INPUT_SYMBOLS);
                        if !symbols.is_empty() {
                            desktop.push(ReferenceHit {
                                class: path.clone(),
                                symbols,
                            });
                        }
                    }
                }
            }
        }
        mixins.push(MixinRisk {
            config: config.clone(),
            package,
            desktop_input: desktop,
            client_count,
            server_count,
        });
    }

    let blocking_natives: Vec<NativeEntry> = natives.iter().cloned().filter(|n| !n.usable).collect();
    let risky = mixins.iter().any(|m| !m.desktop_input.is_empty())
        || desktop_input.iter().any(|h| {
            h.symbols
                .iter()
                .any(|s| s.starts_with("org/glfw") || s.contains("blaze3d/platform"))
        });

    let mut actions: Vec<String> = Vec::new();
    if !blocking_natives.is_empty() {
        let list = blocking_natives
            .iter()
            .map(|n| format!("{}（{} {}）", n.path, n.format_label(), n.arch.label()))
            .collect::<Vec<_>>()
            .join("、");
        // 桌面端也能预扫实例，那时不知道该实例最终跑在哪种机型上；真机上按指针宽度判定。
        let want = if cfg!(target_os = "android") {
            if cfg!(target_pointer_width = "64") {
                "arm64"
            } else {
                "armv7"
            }
        } else {
            "arm64（32 位机型是 armv7）"
        };
        actions.push(format!("剔除桌面原生库并尝试补装 {want} 版本：{list}"));
    }
    if !awt.is_empty() {
        actions.push(format!(
            "检测到 {} 个类引用 AWT/Swing，配置界面在手机上不可用：启动时注入 AWT 替身并关闭模组配置入口（{}）",
            awt.len(),
            awt.iter()
                .take(3)
                .map(|h| h.class.clone())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    for mixin in &mixins {
        if !mixin.desktop_input.is_empty() {
            actions.push(format!(
                "Mixin 配置 {} 有 {} 个注入点触碰桌面窗口/输入类，需运行层的 GLFW 替身配合",
                mixin.config,
                mixin.desktop_input.len()
            ));
        }
    }
    if signed {
        actions.push("该 jar 已签名：任何改写都会使签名失效，改写前会先移除 META-INF 签名块并在报告里标注".to_string());
    }
    for plan in compat_mod_plan(&declared_versions, loader) {
        actions.push(format!("补装兼容/性能模组：{}（{}）", plan.name, plan.reason));
    }

    // 「原生库全是 x86」不算 Blocked：剔除后大多数模组仍能跑，只是掉功能；
    // 真正跑不起来的是 mixin 了运行层自己实现的窗口/输入类，那必须由运行层配合。
    let verdict = if risky {
        CompatVerdict::Risky
    } else if !blocking_natives.is_empty() || !awt.is_empty() {
        CompatVerdict::Rewritable
    } else {
        CompatVerdict::Ready
    };

    Ok(CompatReport {
        file_name: file_name.to_string(),
        size: bytes.len() as u64,
        loader,
        declared_versions,
        signed,
        natives,
        blocking_natives,
        awt,
        desktop_input,
        mixins,
        verdict,
        actions,
    })
}

impl NativeEntry {
    pub fn format_label(&self) -> &'static str {
        match self.format {
            NativeFormat::Elf => "ELF",
            NativeFormat::Pe => "PE",
            NativeFormat::MachO => "Mach-O",
            NativeFormat::Unknown => "未知",
        }
    }
}

/// 重写结果：新 jar 字节 + 实际做的事。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RewriteSummary {
    pub dropped_entries: Vec<String>,
    pub replaced_entries: Vec<String>,
    pub signature_stripped: bool,
    pub record_added: bool,
    pub output_size: u64,
}

/// 按检测报告改写 jar：
/// * 剔除不可用的原生库条目；
/// * `replacements` 里给出的 `jar 内路径 -> 字节` 会写回（例如 arm64 版 lwjgl 原生库）；
/// * 一旦有增删就同步删掉 `META-INF/*.SF|RSA|DSA`，避免签名校验直接崩；
/// * 追加 `aurora/compat.json` 记录本次改写，方便回滚与排查。
///
/// 返回 `None` 表示无需改写（保持原文件不动）。
pub fn rewrite_jar(
    bytes: &[u8],
    report: &CompatReport,
    replacements: &[(String, Vec<u8>)],
) -> Result<Option<(Vec<u8>, RewriteSummary)>, String> {
    let drop: BTreeSet<String> = report
        .blocking_natives
        .iter()
        .map(|n| n.path.clone())
        .chain(replacements.iter().map(|(path, _)| path.clone()))
        .collect();
    if drop.is_empty() {
        return Ok(None);
    }

    let read_cursor = std::io::Cursor::new(bytes.to_vec());
    let mut archive = zip::ZipArchive::new(read_cursor).map_err(|e| e.to_string())?;
    let write_cursor = std::io::Cursor::new(Vec::new());
    let mut out = zip::ZipWriter::new(write_cursor);

    let mut dropped_entries = Vec::new();
    let mut signature_stripped = false;
    let mut written: BTreeSet<String> = BTreeSet::new();

    for index in 0..archive.len() {
        let mut file = archive.by_index(index).map_err(|e| e.to_string())?;
        let name = file.name().to_string();
        let lower = name.to_ascii_lowercase();

        if drop.contains(&name) {
            dropped_entries.push(name.clone());
            continue;
        }
        // 内容变了，签名块留着只会让加载器直接拒载。
        if lower.starts_with("meta-inf/")
            && (lower.ends_with(".sf") || lower.ends_with(".rsa") || lower.ends_with(".dsa"))
        {
            signature_stripped = true;
            continue;
        }
        if written.contains(&name) {
            continue;
        }
        let method = file.compression();
        let options = zip::write::SimpleFileOptions::default().compression_method(method);
        out.start_file(name.clone(), options).map_err(|e| e.to_string())?;
        let mut buf = Vec::new();
        file.read_to_end(&mut buf).map_err(|e| e.to_string())?;
        out.write_all(&buf).map_err(|e| e.to_string())?;
        written.insert(name);
    }

    let mut replaced_entries = Vec::new();
    for (path, data) in replacements {
        if written.contains(path) {
            continue;
        }
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        out.start_file(path.to_string(), options).map_err(|e| e.to_string())?;
        out.write_all(data).map_err(|e| e.to_string())?;
        written.insert(path.clone());
        replaced_entries.push(path.clone());
    }

    let record = serde_json::json!({
        "tool": "aurora-launcher compat",
        "source": report.file_name,
        "verdict": report.verdict,
        "dropped": report.blocking_natives.iter().map(|n| serde_json::json!({
            "path": n.path, "format": n.format_label(), "arch": n.arch.label(), "size": n.size,
        })).collect::<Vec<_>>(),
        "replaced": replaced_entries,
        "awtClasses": report.awt.iter().map(|h| h.class.clone()).collect::<Vec<_>>(),
    });
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    out.start_file("aurora/compat.json", options)
        .map_err(|e| e.to_string())?;
    out.write_all(serde_json::to_vec_pretty(&record).unwrap_or_default().as_slice())
        .map_err(|e| e.to_string())?;

    let finished = out.finish().map_err(|e| e.to_string())?;
    let data = finished.into_inner();
    let output_size = data.len() as u64;
    Ok(Some((
        data,
        RewriteSummary {
            dropped_entries,
            replaced_entries,
            signature_stripped,
            record_added: true,
            output_size,
        },
    )))
}

/// 注入表条目：只描述「该装什么、为什么」，下载仍走现有 Modrinth 搜索/安装链路，
/// 因此这里不放具体的 project id，只放可搜索的查询词与许可提示。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompatMod {
    pub name: &'static str,
    pub query: &'static str,
    pub reason: &'static str,
    pub license: &'static str,
}

/// 第 3 层：按 MC 版本范围与加载器给出应补装的模组。
///
/// 版本号来自 `fabric.mod.json`/`mods.toml` 的原文（形如 `minecraft >=1.21` 或
/// `minecraftVersion="1.20.1"`），解析不出来时返回空表——宁可不给建议，也不要
/// 给一份装不上去的清单。
pub fn compat_mod_plan(declared: &[String], loader: Loader) -> Vec<CompatMod> {
    let Some(major) = declared.iter().find_map(|raw| parse_mc_minor(raw)) else {
        return Vec::new();
    };
    let mut plan: Vec<CompatMod> = Vec::new();
    let rendering = |name, query, reason, license| CompatMod {
        name,
        query,
        reason,
        license,
    };
    match loader {
        Loader::Fabric | Loader::Quilt => {
            plan.push(rendering(
                "Sodium",
                "sodium",
                "手机 GPU 上原版渲染器的着色器与区块上传开销过大",
                "LGPL-3.0",
            ));
            if major >= (1, 16) {
                plan.push(rendering(
                    "Iris",
                    "iris-shaders",
                    "光影需要 Sodium 管线，GL4ES/Zink 后端只支持 GLES 路径",
                    "MIT",
                ));
            }
            plan.push(rendering(
                "Memory Leak Fix",
                "memory-leak-fix",
                "手机可用内存少，直接决定能不能开大整合包",
                "MIT",
            ));
        }
        Loader::Forge | Loader::NeoForge => {
            if major < (1, 17) {
                plan.push(rendering(
                    "Embeddium",
                    "embeddium",
                    "Forge 侧的 Sodium 移植，桌面渲染器在手机上帧率不可用",
                    "LGPL-3.0",
                ));
            } else {
                plan.push(rendering(
                    "Embeddium",
                    "embeddium",
                    "Forge/NeoForge 侧的 Sodium 移植",
                    "LGPL-3.0",
                ));
            }
            if major == (1, 12) || major == (1, 16) {
                plan.push(rendering(
                    "lwjgl3ify",
                    "lwjgl3ify",
                    "1.12/1.16 使用 LWJGL2，安卓运行层只提供 LWJGL3 替身",
                    "LGPL-3.0",
                ));
            }
        }
        Loader::Unknown => {}
    }
    // 虚拟按键只能活在游戏自己的渲染 surface 里：启动器的 WebView 悬浮层无法把
    // 键鼠事件送进另一个进程的 GL 上下文，触屏输入必须由模组承接。
    if loader != Loader::Unknown {
        plan.push(rendering(
            "TouchController",
            "touchcontroller",
            "触屏虚拟按键与摇杆，替代注入不进游戏画面的悬浮键盘",
            "LGPL-3.0",
        ));
    }
    plan
}

/// 从 `"minecraft >=1.21"`、`minecraftVersion="1.20.1"`、`"1.16.5"` 之类的文本里
/// 抠出 `(major, minor)`。
fn parse_mc_minor(raw: &str) -> Option<(u32, u32)> {
    let mut digits: Vec<u32> = Vec::new();
    for token in raw.split(|c: char| !c.is_ascii_digit()) {
        if !token.is_empty() {
            digits.push(token.parse().ok()?);
            if digits.len() == 2 {
                break;
            }
        }
    }
    if digits.len() == 2 {
        Some((digits[0], digits[1]))
    } else {
        None
    }
}

/// 扫描实例 `mods/` 下所有 jar，逐份给出兼容体检报告（只读，不改文件）。
#[tauri::command]
pub(crate) fn analyze_instance_compat(
    app: tauri::AppHandle,
    instance_id: String,
) -> Result<Vec<CompatReport>, String> {
    let mods = crate::instance_root(&app, &instance_id)?.join("mods");
    scan_dir(&mods)
}

/// `mods` 目录的体检；目录不存在返回空表。
pub fn scan_dir(mods: &Path) -> Result<Vec<CompatReport>, String> {
    if !mods.is_dir() {
        return Ok(Vec::new());
    }
    let mut reports = Vec::new();
    for entry in std::fs::read_dir(mods).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.to_ascii_lowercase().ends_with(".jar") || !path.is_file() {
            continue;
        }
        // 整份读进内存：jar 内要来回扫 class，流式解压反而更慢。
        let bytes = std::fs::read(&path).map_err(|e| format!("{name} 读取失败：{e}"))?;
        reports.push(analyze_jar(name, &bytes)?);
    }
    reports.sort_by(|a, b| a.file_name.cmp(&b.file_name));
    Ok(reports)
}

fn loader_from_setting(value: &str) -> Loader {
    let lower = value.to_ascii_lowercase();
    if lower.contains("neoforge") {
        Loader::NeoForge
    } else if lower.contains("forge") {
        Loader::Forge
    } else if lower.contains("quilt") {
        Loader::Quilt
    } else if lower.contains("fabric") {
        Loader::Fabric
    } else {
        Loader::Unknown
    }
}

/// 第 3 层的落地入口：以实例自身的 MC 版本/加载器为准，结合各 jar 声明的版本范围，
/// 给出应补装的性能与兼容模组清单（只给查询词，下载复用现有 Modrinth 链路）。
#[tauri::command]
pub(crate) fn compat_suggestions(
    app: tauri::AppHandle,
    instance_id: String,
) -> Result<Vec<CompatMod>, String> {
    let instance = crate::read_instances(&app)?
        .into_iter()
        .find(|item| item.id == instance_id)
        .ok_or_else(|| "实例不存在".to_string())?;
    let mut declared = vec![format!("minecraft {}", instance.minecraft_version)];
    let mut loader = loader_from_setting(&instance.loader);
    for report in scan_dir(&std::path::PathBuf::from(&instance.directory).join("mods"))? {
        declared.extend(report.declared_versions);
        if loader == Loader::Unknown {
            loader = report.loader;
        }
    }
    let mut plan = compat_mod_plan(&declared, loader);
    let mut seen = BTreeSet::new();
    plan.retain(|item| seen.insert(item.query));
    Ok(plan)
}

/// 单个 jar 的落盘处置结果。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompatOutcome {
    pub file_name: String,
    pub verdict: CompatVerdict,
    /// 已就地改写。
    pub changed: bool,
    pub summary: Option<RewriteSummary>,
    /// 改写前原文件的备份路径；没备份或没改动时为 `None`。
    pub backup: Option<String>,
    pub error: Option<String>,
}

/// 备份目录名。加载器只扫 `mods/*.jar`，子目录里的副本不会被当成模组加载。
pub const BACKUP_DIR: &str = ".aurora-compat";

/// 就地修复 `mods` 目录：剔除失效原生库、去掉失效签名，原件可选备份。
/// 单个文件失败只记录在 `error` 里，不影响其余模组。
pub fn apply_dir(mods: &Path, backup: bool) -> Result<Vec<CompatOutcome>, String> {
    if !mods.is_dir() {
        return Ok(Vec::new());
    }
    let mut jars = Vec::new();
    for entry in std::fs::read_dir(mods).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let is_jar = path.is_file()
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.to_ascii_lowercase().ends_with(".jar"))
                .unwrap_or(false);
        if is_jar {
            jars.push(path);
        }
    }
    jars.sort();
    let backup_dir = mods.join(BACKUP_DIR);
    let mut outcomes = Vec::new();
    for path in jars {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        outcomes.push(rewrite_in_place(&path, &name, &backup_dir, backup));
    }
    outcomes.sort_by(|a, b| a.file_name.cmp(&b.file_name));
    Ok(outcomes)
}

fn rewrite_in_place(path: &Path, name: &str, backup_dir: &Path, backup: bool) -> CompatOutcome {
    let mut outcome = CompatOutcome {
        file_name: name.to_string(),
        verdict: CompatVerdict::Ready,
        changed: false,
        summary: None,
        backup: None,
        error: None,
    };
    let rewritten = (|| -> Result<Option<(Vec<u8>, RewriteSummary, CompatVerdict)>, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("读取失败：{e}"))?;
        let report = analyze_jar(name, &bytes)?;
        let verdict = report.verdict;
        match rewrite_jar(&bytes, &report, &[])? {
            Some((next, summary)) => Ok(Some((next, summary, verdict))),
            None => Ok(None),
        }
    })();
    let (next, summary, verdict) = match rewritten {
        Ok(Some(v)) => v,
        Ok(None) => return outcome,
        Err(e) => {
            outcome.error = Some(e);
            return outcome;
        }
    };
    outcome.verdict = verdict;
    if backup {
        if let Err(e) = std::fs::create_dir_all(backup_dir) {
            outcome.error = Some(format!("创建备份目录失败：{e}"));
            return outcome;
        }
        let target = backup_dir.join(format!("{name}.bak"));
        if let Err(e) = std::fs::copy(path, &target) {
            outcome.error = Some(format!("备份失败：{e}"));
            return outcome;
        }
        outcome.backup = Some(target.display().to_string());
    }
    // 先写临时文件再改名，中途失败也不会留下半截 jar；后缀不是 .jar，加载器会忽略。
    let tmp = path.with_extension("jar.aurora-part");
    let done = std::fs::write(&tmp, &next)
        .map_err(|e| format!("写入临时文件失败：{e}"))
        .and_then(|_| std::fs::rename(&tmp, path).map_err(|e| format!("替换失败：{e}")));
    if let Err(e) = done {
        let _ = std::fs::remove_file(&tmp);
        outcome.error = Some(e);
        return outcome;
    }
    outcome.changed = true;
    outcome.summary = Some(summary);
    outcome
}

/// 一键转换：对实例 `mods/` 就地改写，返回每份模组的处置结果。
#[tauri::command]
pub(crate) fn apply_instance_compat(
    app: tauri::AppHandle,
    instance_id: String,
    backup: bool,
) -> Result<Vec<CompatOutcome>, String> {
    let mods = crate::instance_root(&app, &instance_id)?.join("mods");
    apply_dir(&mods, backup)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn elf(arch_machine: u16) -> Vec<u8> {
        let mut b = vec![0u8; 64];
        b[0..4].copy_from_slice(b"\x7fELF");
        b[18..20].copy_from_slice(&arch_machine.to_le_bytes());
        b
    }

    fn pe(machine: u16) -> Vec<u8> {
        let mut b = vec![0u8; 512];
        b[0..2].copy_from_slice(b"MZ");
        b[0x3c..0x40].copy_from_slice(&64u32.to_le_bytes());
        b[64..68].copy_from_slice(b"PE\0\0");
        b[68..70].copy_from_slice(&machine.to_le_bytes());
        b
    }

    #[test]
    fn classifies_native_headers() {
        assert_eq!(
            classify_native(&elf(183)),
            NativeKind {
                format: NativeFormat::Elf,
                arch: NativeArch::Aarch64
            }
        );
        assert_eq!(
            classify_native(&elf(62)),
            NativeKind {
                format: NativeFormat::Elf,
                arch: NativeArch::X64
            }
        );
        assert_eq!(
            classify_native(&pe(0x8664)),
            NativeKind {
                format: NativeFormat::Pe,
                arch: NativeArch::X64
            }
        );
        assert_eq!(
            classify_native(&pe(0xaa64)),
            NativeKind {
                format: NativeFormat::Pe,
                arch: NativeArch::Aarch64
            }
        );
        assert_eq!(
            classify_native(b"not a binary at all").arch,
            NativeArch::Unknown
        );
        assert!(NativeArch::Aarch64.android_usable());
        assert!(!NativeArch::X64.android_usable());
    }

    /// 造一个 mod jar：fabric.mod.json + 一个引用 AWT 与 GLFW 的 class + 桌面原生库。
    fn sample_jar(class_body: &[u8]) -> Vec<u8> {
        use zip::write::SimpleFileOptions;
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let opt = SimpleFileOptions::default();
        w.start_file("fabric.mod.json", opt).unwrap();
        w.write_all(
            br#"{"id":"demo","entrypoints":{"main":["demo.DemoMod"],"modmenu":["demo.Menu"]},"depends":{"minecraft":">=1.21"}}"#,
        )
        .unwrap();
        w.start_file("demo/DemoMod.class", opt).unwrap();
        w.write_all(class_body).unwrap();
        w.start_file("assets/demo/mods.json", opt).unwrap();
        w.write_all(b"{}").unwrap();
        w.start_file("natives/windows-x64/lwjgl.dll", opt).unwrap();
        w.write_all(&pe(0x8664)).unwrap();
        w.start_file("META-INF/MANIFEST.MF", opt).unwrap();
        w.write_all(b"Manifest-Version: 1.0\n").unwrap();
        w.start_file("META-INF/DEMO.SF", opt).unwrap();
        w.write_all(b"Signature-Version: 1.0\n").unwrap();
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn report_flags_desktop_only_content() {
        let mut body = b"demo/DemoMod".to_vec();
        body.extend_from_slice(b"javax/swing/JFrame");
        body.extend_from_slice(b"org/glfw/GLFW");
        let jar = sample_jar(&body);
        let report = analyze_jar("demo.jar", &jar).unwrap();

        assert_eq!(report.loader, Loader::Fabric);
        assert!(report.signed);
        assert_eq!(report.blocking_natives.len(), 1);
        assert_eq!(report.blocking_natives[0].arch, NativeArch::X64);
        assert_eq!(report.awt.len(), 1, "javax/swing 应被记为 AWT 引用");
        assert!(!report.desktop_input.is_empty());
        assert_eq!(report.verdict, CompatVerdict::Risky);
        assert!(report
            .actions
            .iter()
            .any(|a| a.contains("lwjgl.dll") && a.contains("x86_64")));
        // 1.21 Fabric 需要 Sodium + Iris + Memory Leak Fix + TouchController
        assert_eq!(compat_mod_plan(&report.declared_versions, Loader::Fabric).len(), 4);
    }

    #[test]
    fn clean_arm64_jar_is_ready() {
        use zip::write::SimpleFileOptions;
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let opt = SimpleFileOptions::default();
        w.start_file("fabric.mod.json", opt).unwrap();
        w.write_all(br#"{"id":"pure","depends":{"minecraft":">=1.21"}}"#)
            .unwrap();
        w.start_file("pure/Thing.class", opt).unwrap();
        w.write_all(b"net/minecraft/world/level/Level plain bytecode")
            .unwrap();
        w.start_file("natives/linux-arm64/libpure.so", opt).unwrap();
        w.write_all(&elf(183)).unwrap();
        let jar = w.finish().unwrap().into_inner();
        let report = analyze_jar("pure.jar", &jar).unwrap();
        assert!(report.blocking_natives.is_empty());
        assert!(report.awt.is_empty());
        assert_eq!(report.verdict, CompatVerdict::Ready);
        assert!(rewrite_jar(&jar, &report, &[]).unwrap().is_none());
    }

    #[test]
    fn rewrite_drops_desktop_native_and_signature() {
        let jar = sample_jar(b"demo/DemoMod javax/swing/JFrame");
        let report = analyze_jar("demo.jar", &jar).unwrap();
        let replacement = (
            "natives/linux-arm64/lwjgl.so".to_string(),
            elf(183),
        );
        let (bytes, summary) = rewrite_jar(&jar, &report, &[replacement])
            .unwrap()
            .expect("有桌面原生库就必须改写");

        assert_eq!(summary.dropped_entries, vec!["natives/windows-x64/lwjgl.dll".to_string()]);
        assert_eq!(summary.replaced_entries, vec!["natives/linux-arm64/lwjgl.so".to_string()]);
        assert!(summary.signature_stripped);

        // 改写后的 jar 能被重新解析，且不再包含被剔除的条目。
        let again = analyze_jar("demo.jar", &bytes).unwrap();
        assert!(again
            .blocking_natives
            .iter()
            .all(|n| n.arch.android_usable()));
        assert!(!again.signed);
        let cursor = std::io::Cursor::new(bytes);
        let mut archive = zip::ZipArchive::new(cursor).unwrap();
        assert!(archive.by_name("aurora/compat.json").is_ok());
        assert!(archive.by_name("natives/windows-x64/lwjgl.dll").is_err());
        assert!(archive.by_name("META-INF/DEMO.SF").is_err());
    }

    #[test]
    fn apply_dir_rewrites_in_place_and_backs_up() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let dir = std::env::temp_dir().join(format!(
            "aurora-compat-apply-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let jar = sample_jar(b"demo/DemoMod javax/swing/JFrame org/glfw/GLFW");
        std::fs::write(dir.join("demo.jar"), &jar).unwrap();
        // 不是 zip 的伪 jar：只标记错误，不能中断整批。
        std::fs::write(dir.join("broken.jar"), elf(183)).unwrap();

        let outcomes = apply_dir(&dir, true).unwrap();
        assert_eq!(outcomes.len(), 2);
        let demo = outcomes.iter().find(|o| o.file_name == "demo.jar").unwrap();
        assert!(demo.changed);
        assert_eq!(demo.verdict, CompatVerdict::Risky);
        assert!(demo.error.is_none());
        let broken = outcomes.iter().find(|o| o.file_name == "broken.jar").unwrap();
        assert!(!broken.changed);
        assert!(broken.error.is_some());

        let backup = demo.backup.clone().unwrap();
        assert_eq!(std::fs::read(&backup).unwrap(), jar);
        let rewritten = std::fs::read(dir.join("demo.jar")).unwrap();
        assert_ne!(rewritten, jar);
        assert!(analyze_jar("demo.jar", &rewritten)
            .unwrap()
            .blocking_natives
            .is_empty());

        // 幂等：第二次没有可剔除的东西，就不该再动文件。
        let again = apply_dir(&dir, true).unwrap();
        let demo = again.iter().find(|o| o.file_name == "demo.jar").unwrap();
        assert!(!demo.changed);
        assert_eq!(std::fs::read(dir.join("demo.jar")).unwrap(), rewritten);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn version_plan_table() {
        let forge = Loader::Forge;
        let plan = compat_mod_plan(&["minecraftVersion=\"1.16.5\"".to_string()], forge);
        assert!(plan.iter().any(|m| m.query == "lwjgl3ify"), "1.16 Forge 需要 LWJGL3 替身");
        assert!(
            plan.iter().any(|m| m.query == "touchcontroller"),
            "虚拟按键必须由模组承接"
        );
        assert!(compat_mod_plan(&[], Loader::Fabric).is_empty(), "版本未知就不给建议");
        assert!(compat_mod_plan(&["java >=17".to_string()], Loader::Unknown).is_empty());
    }

    #[test]
    fn parses_mc_minor() {
        assert_eq!(parse_mc_minor("minecraft >=1.21"), Some((1, 21)));
        assert_eq!(parse_mc_minor("1.12.2"), Some((1, 12)));
        assert_eq!(parse_mc_minor("minecraft"), None);
    }
}
