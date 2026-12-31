//! 安卓渲染后端预设：把 FCL / Zalith / Amethyst 三家共用的那套做法——「换渲染后端 = 换一组
//! `-Dorg.lwjgl.*.libname` 属性 + 一组环境变量 + 一个能被 dlopen 到的 `.so`，游戏本体一个字节
//! 都不改」——接到我们自己的进程内启动链上。
//!
//! 这是**数据表，不是移植代码**。三个上游分别是 GPL-3.0 / LGPL-3.0，本仓库是 MIT，能共享的只有
//! 协议事实：LWJGL 的配置属性名、Mesa 的 `MESA_*` / `GALLIUM_DRIVER`、ANGLE 的 `libEGL_angle.so`
//! 这类 soname 和清单路径。表里每一个 soname 都是实测出来的，来源是 Termux main 的
//! `mesa 26.3.3` / `libglvnd 1.7.1` / `angle-android 2.1.24923` / `mesa-vulkan-icd-*` /
//! `vulkan-loader-android 30` / `openal-soft 1.25.2` 这几个 deb 的文件清单，不是照抄别家的字符串。
//!
//! 最重要的一条天花板（也是三家共同的停步点）：MC **26.4 起把 `org.lwjgl:lwjgl-glfw` 换成了
//! `org.lwjgl:lwjgl-sdl`**（26.3-snapshot-3 及以前还是 glfw，实测版本 JSON 对比）。上游的窗口层是
//! 各自重写的 `org.lwjgl.glfw` Java 实现（GPL，我们不能搬），所以他们的「最高 26.3」不是 GPU 或
//! Java 的限制，是**窗口后端换家**。我们的解法是随 APK 带一颗自己为 bionic 编的 `libSDL3.so`，
//! 由 SDL 官方 Java 胶水（`android_sdl` 模块 + `SdlMinecraftActivity`）先 `System.loadLibrary`
//! 装上，LWJGL 再按 soname dlopen 命中同一份实例——**不下发 `org.lwjgl.sdl.libname`、也不往实例
//! 目录复制那颗文件**，否则会出现两份 SDL3 全局状态（见 `launch.rs` 的 `LWJGL_LIB_PROPS`）。
//! 拿不到 SDL 时这一档直接报「不可用 + 缺什么」，而不是摆一个按下去没反应的假开关。

use std::path::{Path, PathBuf};

/// 版本 JSON 用哪个窗口层，决定这一档在 26.4+ 还能不能用。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowBackend {
    Glfw,
    Sdl,
}

impl WindowBackend {
    /// 从 classpath / 缺库清单里认窗口层是哪个。
    ///
    /// 判据来自实测的版本 JSON：26.3-snapshot-3 及以前列的是 `org.lwjgl:lwjgl-glfw`，
    /// 26.4 起换成 `org.lwjgl:lwjgl-sdl`。两个都认不出（老版本或加载器自带窗口层）时按
    /// GLFW 处理——那是覆盖面更广的一档，猜错的代价只是多报一次「缺 SDL」。
    pub fn from_jars<'a>(names: impl Iterator<Item = &'a str>) -> Self {
        if names
            .filter(|name| name.contains("lwjgl-sdl") || name.contains("lwjgl3-sdl"))
            .next()
            .is_some()
        {
            WindowBackend::Sdl
        } else {
            WindowBackend::Glfw
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            WindowBackend::Glfw => "GLFW",
            WindowBackend::Sdl => "SDL",
        }
    }
}

/// 一个渲染后端档位。字段全是静态数据，真正的路径在 `Resolution` 里现算。
#[derive(Debug, Clone, Copy)]
pub struct Profile {
    pub id: &'static str,
    pub label: &'static str,
    /// 填进 `-Dorg.lwjgl.opengl.libname` 的 soname（空串 = 不覆盖，让 LWJGL 自己找）。
    pub gl: &'static str,
    /// 填进 `-Dorg.lwjgl.egl.libname` 的 soname。
    pub egl: &'static str,
    /// 这一档必须存在的文件，相对各 prefix 根目录（`lib/libGL.so`、`lib/dri/zink_dri.so`、
    /// `share/glvnd/egl_vendor.d/50_mesa.json` 这种写法）。`{abi}` 会换成本机的 Termux 架构名。
    /// 缺任何一个就判定不可用。
    pub needs: &'static [&'static str],
    /// 环境变量模板，`{prefix}` 换成实际命中的根目录、`{abi}` 换成本机架构名。
    pub env: &'static [(&'static str, &'static str)],
    /// 除 libname 之外还要补的 `-D` 属性模板。
    pub props: &'static [(&'static str, &'static str)],
    /// 能不能顶住 MC 26.4+ 的 SDL 窗口层。
    pub sdl_ready: bool,
    /// 这一档的来路，写进 UI 与发布说明，避免让人以为是我们自己测出来的结论。
    pub note: &'static str,
}

/// 按 `needs` 是否齐全排序用，靠前的优先——和上游「列表顺序就是回退顺序」一致。
pub const PROFILES: &[Profile] = &[
    Profile {
        id: "zink",
        label: "Mesa Zink（桌面 GL→Vulkan，走 glvnd 分发）",
        gl: "libGL.so",
        egl: "libEGL.so",
        needs: &[
            "lib/libGL.so",
            "lib/libGLdispatch.so",
            "lib/libGLX.so",
            "lib/libEGL.so",
            "lib/libEGL_mesa.so",
            "lib/dri/zink_dri.so",
            "share/glvnd/egl_vendor.d/50_mesa.json",
        ],
        env: &[
            ("GALLIUM_DRIVER", "zink"),
            ("MESA_GL_VERSION_OVERRIDE", "4.6COMPAT"),
            ("MESA_GLSL_VERSION_OVERRIDE", "460"),
            ("LIBGL_DRIVERS_PATH", "{prefix}/lib/dri"),
            ("EGL_PLATFORM", "surfaceless"),
        ],
        props: &[("glfwstub.initEgl", "false")],
        sdl_ready: false,
        note: "对应上游的 Kopper/Zink 档；glvnd+mesa 都是 MIT，可以随本仓库分发。窗口层仍是 GLFW，\
               26.4+ 需要另给 bionic SDL。",
    },
    Profile {
        id: "turnip",
        label: "Mesa Zink + Turnip（高通 Adreno 的 Vulkan ICD）",
        gl: "libGL.so",
        egl: "libEGL.so",
        needs: &[
            "lib/libGL.so",
            "lib/libGLdispatch.so",
            "lib/libEGL.so",
            "lib/libEGL_mesa.so",
            "lib/dri/zink_dri.so",
            "lib/libvulkan.so",
            "lib/libvulkan_freedreno.so",
            "share/vulkan/icd.d/freedreno_icd.{abi}.json",
        ],
        env: &[
            ("GALLIUM_DRIVER", "zink"),
            ("MESA_GL_VERSION_OVERRIDE", "4.6COMPAT"),
            ("VK_ICD_FILENAMES", "{prefix}/share/vulkan/icd.d/freedreno_icd.{abi}.json"),
        ],
        props: &[],
        sdl_ready: false,
        note: "Turnip 是 Mesa 的一部分（MIT）。清单文件名里的架构段是 `{abi}` 占位，32 位上展开成 \
               arm；Turnip 在 32 位是否可用仍未验证——上游也只给 64 位。",
    },
    Profile {
        id: "llvmpipe",
        label: "Mesa Zink + lavapipe（无 GPU 加速时的 CPU 兜底）",
        gl: "libGL.so",
        egl: "libEGL.so",
        needs: &[
            "lib/libGL.so",
            "lib/libGLdispatch.so",
            "lib/libEGL.so",
            "lib/libEGL_mesa.so",
            "lib/dri/zink_dri.so",
            "lib/libvulkan.so",
            "lib/libvulkan_lvp.so",
            "share/vulkan/icd.d/lvp_icd.{abi}.json",
        ],
        env: &[
            ("GALLIUM_DRIVER", "zink"),
            ("VK_ICD_FILENAMES", "{prefix}/share/vulkan/icd.d/lvp_icd.{abi}.json"),
        ],
        props: &[],
        sdl_ready: false,
        note: "能出画面不代表能玩：软件光栅在手机上只够验证渲染链通不通。",
    },
    Profile {
        id: "angle",
        label: "ANGLE（GLES-on-Vulkan，仅覆盖 opengles 绑定）",
        gl: "",
        egl: "libEGL_angle.so",
        needs: &[
            "opt/angle-android/vulkan/libEGL_angle.so",
            "opt/angle-android/vulkan/libGLESv2_angle.so",
        ],
        env: &[("DISABLE_PITCHING", "false")],
        props: &[("org.lwjgl.opengles.libname", "{prefix}/opt/angle-android/vulkan/libGLESv2_angle.so")],
        sdl_ready: false,
        note: "ANGLE 只给 GLES，MC 桌面版要的是 `org.lwjgl.opengl`（桌面 GL 入口点），\
               所以这一档单独用不起来，必须配一个 GL→GLES 翻译层（gl4es / MobileGlues 那一类）。\
               留着是给自带渲染器和诊断用的。",
    },
    Profile {
        id: "system-gles",
        label: "系统 GLES 直通（不装翻译层）",
        gl: "",
        egl: "",
        needs: &[],
        env: &[],
        props: &[],
        sdl_ready: false,
        note: "什么都不覆盖，让 LWJGL 自己按 `java.library.path` 找。这台机器上必然找不到\
               `libGL.so`，它的价值是让启动日志把「到底缺哪个符号」原样报出来。",
    },
    Profile {
        id: "gl4es",
        label: "GL4ES（桌面 GL→GLES 翻译层，需自备 .so）",
        gl: "libgl4es_114.so",
        egl: "libEGL.so",
        needs: &["lib/libgl4es_114.so", "lib/libEGL.so"],
        env: &[
            ("LIBGL_ES", "3"),
            ("LIBGL_GL", "31"),
            ("LIBGL_NORMALIZE", "1"),
            ("LIBGL_MIPMAP", "3"),
            ("LIBGL_NOERROR", "1"),
            ("LIBGL_NOINTOVLHACK", "1"),
        ],
        props: &[],
        sdl_ready: false,
        note: "Termux main 里没有 gl4es 包（已按索引确认），本仓库也不分发别家编译的产物；\
               自己放进运行层目录的 `lib/` 下就能被这一档认到。上游用它能到 MC 1.21.4。",
    },
];

/// 一次求解的结果：命中了哪些文件、缺哪些、该下发什么。
#[derive(Debug, Clone)]
pub struct Resolution {
    pub id: String,
    pub label: String,
    pub usable: bool,
    /// soname -> 实际绝对路径，按 `gl`、`egl`、其余命中项的顺序。
    pub found: Vec<(String, String)>,
    pub missing: Vec<String>,
    pub env: Vec<(String, String)>,
    /// 除 `org.lwjgl.librarypath` 之外要补的 JVM 系统属性（键 -> 值，不含 `-D` 前缀）。
    pub props: Vec<(String, String)>,
    pub sdl_ready: bool,
    pub note: String,
}

/// 运行层的候选 prefix 根目录，按优先级：我们自己的 `renderer/` → Termux 的 `$PREFIX`。
///
/// 目录形状统一按 Termux 的 `$PREFIX` 来（`lib/`、`share/`、`opt/`），这样表里的相对路径
/// 两边通用。我们自己那份排在前面是故意的：同名 `libGL.so` 谁在前面就用谁，随运行层一起
/// 分发的那份版本可控，不该被机器上任意一份 Termux mesa 顶掉。
pub fn prefix_roots(store: &str, termux_prefix: Option<&str>) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if !store.is_empty() {
        roots.push(PathBuf::from(store).join("renderer"));
    }
    roots.push(PathBuf::from(termux_prefix.unwrap_or(
        "/data/data/com.termux/files/usr",
    )));
    roots.dedup();
    roots
}

/// 把 `{prefix}` 换成命中的根目录；`{abi}` 换成 Termux 口径的架构名。
fn expand(template: &str, root: &Path, abi: &str) -> String {
    let text = template
        .replace("{prefix}", &root.to_string_lossy())
        .replace("{abi}", abi);
    text
}

/// 一次命中：既记下实际文件，也记住它属于哪个根目录——`{prefix}` 要展开成根目录，
/// 不是命中文件本身（写成文件路径的话 `LIBGL_DRIVERS_PATH` 会变成 `.../lib/libGL.so/lib/dri`）。
struct Hit {
    root: PathBuf,
    path: PathBuf,
}

/// 按根目录顺序找一个相对路径，返回展开 `{abi}` 之后的名字和命中项。
///
/// 展开必须在这里做一次、在环境变量模板里再做一次，两边用同一个 `abi`，否则会出现
/// 「文件认到了，VK_ICD_FILENAMES 却指向另一条不存在的路径」——那样驱动加载失败的原因
/// 在日志里完全看不出来。
fn locate(rel: &str, roots: &[PathBuf], abi: &str) -> (String, Option<Hit>) {
    let normalized = rel.replace("{abi}", abi);
    for root in roots {
        let path = root.join(&normalized);
        if path.exists() {
            return (normalized, Some(Hit { root: root.clone(), path }));
        }
    }
    (normalized, None)
}

/// 求解一档：文件在不在、路径是什么、该下发哪些属性和环境变量。
pub fn resolve(profile: &Profile, roots: &[PathBuf], abi: &str) -> Resolution {
    let mut found = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    let mut hit_root: Option<PathBuf> = None;
    for rel in profile.needs {
        let (name, hit) = locate(rel, roots, abi);
        match hit {
            Some(h) => {
                if hit_root.is_none() {
                    hit_root = Some(h.root);
                }
            }
            None => missing.push(name),
        }
    }
    // gl / egl 单独找：`system-gles` 两格都留空，`angle` 只有 egl。
    let mut props: Vec<(String, String)> = Vec::new();
    for (property, soname) in [
        ("org.lwjgl.opengl.libname", profile.gl),
        ("org.lwjgl.egl.libname", profile.egl),
    ] {
        if soname.is_empty() {
            continue;
        }
        let (name, hit) = locate(&format!("lib/{soname}"), roots, abi);
        match hit {
            Some(h) => {
                if hit_root.is_none() {
                    hit_root = Some(h.root.clone());
                }
                found.push((soname.to_string(), h.path.to_string_lossy().to_string()));
                props.push((property.to_string(), h.path.to_string_lossy().to_string()));
            }
            None => missing.push(name),
        }
    }
    // 音频与 GL 档位正交：MC 只认 `org.lwjgl.openal.libname` 这一处，bionic 那份目前只有
    // Termux 的 openal-soft 提供（实测 soname `libopenal.so`，DT_NEEDED 里还挂着
    // `libc++_shared.so`，缺它 dlopen 直接失败）。找到就下发，找不到就不写这个属性——
    // 让 LWJGL 回落到自己的加载器，至少报错信息是它原本的，不是我们指的一条死路。
    // 它不进 `missing`：没声音是可用的降级，不该把整档判成不可用。
    if let Some(h) = locate("lib/libopenal.so", roots, abi).1 {
        if hit_root.is_none() {
            hit_root = Some(h.root.clone());
        }
        found.push(("libopenal.so".to_string(), h.path.to_string_lossy().to_string()));
        props.push((
            "org.lwjgl.openal.libname".to_string(),
            h.path.to_string_lossy().to_string(),
        ));
    }
    let root = hit_root
        .or_else(|| roots.first().cloned())
        .unwrap_or_else(|| PathBuf::from("/"));
    let env: Vec<(String, String)> = profile
        .env
        .iter()
        .map(|(key, value)| (key.to_string(), expand(value, &root, abi)))
        .collect();
    for (key, value) in profile.props {
        props.push((key.to_string(), expand(value, &root, abi)));
    }
    let usable = missing.is_empty();
    let note = if usable {
        profile.note.to_string()
    } else {
        format!(
            "{}｜缺 {} 项：{}",
            profile.note,
            missing.len(),
            missing.join("、")
        )
    };
    Resolution {
        id: profile.id.to_string(),
        label: profile.label.to_string(),
        usable,
        found,
        missing,
        env,
        props,
        sdl_ready: profile.sdl_ready,
        note,
    }
}

/// 全部档位的求解结果，可用的排在前面、彼此保持表内顺序。
pub fn evaluate(roots: &[PathBuf], abi: &str) -> Vec<Resolution> {
    let mut list: Vec<Resolution> = PROFILES.iter().map(|p| resolve(p, roots, abi)).collect();
    list.sort_by_key(|item| !item.usable);
    list
}

/// 选一档：`auto` 就是「表里第一个可用且能顶住这个窗口后端的」。
///
/// 26.4+ 没有任何一档 `sdl_ready`，所以这里会返回 None，由调用方把原因原样贴给用户——
/// 这正是当前进不去游戏的真实边界，不该被一个默认值糊过去。
pub fn pick<'a>(list: &'a [Resolution], backend: WindowBackend, forced: &str) -> Option<&'a Resolution> {
    let needs_sdl = backend == WindowBackend::Sdl;
    if !forced.is_empty() && forced != "auto" {
        return list.iter().find(|item| item.id == forced);
    }
    list.iter()
        .filter(|item| item.usable)
        .find(|item| !needs_sdl || item.sdl_ready)
}

/// 一次求解的结果：选中的那一档（可能没有）+ 给人看的那行结论。
pub struct Selection {
    pub chosen: Option<Resolution>,
    pub line: String,
}

/// `abi` 认不出来（x86 手机）时返回 None，由调用方把「这台机器的架构没有对应预设」原样说出去，
/// 而不是拿 aarch64 的表去撞一条不存在的路径。
pub fn select(store: &str, abi: Option<&str>, backend: WindowBackend) -> Option<Selection> {
    let abi = abi?;
    let roots = prefix_roots(store, None);
    let list = evaluate(&roots, abi);
    let chosen = pick(&list, backend, "auto").cloned();
    let line = summary(chosen.as_ref(), &list, backend);
    Some(Selection { chosen, line })
}

/// 一行给启动日志的结论。缺什么都要原样写出来——「这台机器没有 mesa」和「mesa 在但 ICD
/// 清单没落地」在真机上是两件事，糊成一句「渲染后端不可用」就白跑了。
pub fn summary(chosen: Option<&Resolution>, list: &[Resolution], backend: WindowBackend) -> String {
    match chosen {
        Some(res) => format!(
            "渲染档位 {label}｜窗口层 {window}｜属性 {props} 条、环境变量 {env} 项",
            label = res.label,
            window = backend.label(),
            props = res.props.len(),
            env = res.env.len()
        ),
        None => {
            let detail = list
                .iter()
                .map(|item| format!("{}缺{}项", item.id, item.missing.len()))
                .collect::<Vec<_>>()
                .join("、");
            format!("没有能顶住 {} 窗口层的渲染档位；探了 {} 档：{}", backend.label(), list.len(), detail)
        }
    }
}

/// 系统库目录，给 `java.library.path` 当追加项（`LD_LIBRARY_PATH` 在运行期改了也没用，
/// linker 早就缓存过了，见 `android_runtime` 模块头）。JVM 里 `System.loadLibrary` 只认
/// `java.library.path`，而 Mesa / ANGLE 的 `DT_NEEDED` 会回落到系统那份 `libEGL.so` /
/// `libGLESv2.so`，所以这几个目录得自己带上。
///
/// 不按 SDK 分档：目录不存在时 linker 直接跳过，多带几条没有代价，而读不到
/// `ro.build.version.sdk` 的机器反而是最需要这一条的。
pub fn system_dirs(abi: &str) -> Vec<String> {
    // 32 位机器的系统库在 /system/lib，写 lib64 等于没加。
    let libdir = if abi == "aarch64" { "lib64" } else { "lib" };
    vec![
        format!("/system/{libdir}"),
        format!("/vendor/{libdir}"),
        format!("/system/{libdir}/egl"),
    ]
}

/// `java.library.path` 要**追加**而不是替换：Termux 的 `$PREFIX/lib` 和系统目录都得在里面，
/// 覆盖写法会让 Mesa 找不到自己的 `libgallium`。
pub fn library_path(store: &str, extra: &[String]) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !store.is_empty() {
        parts.push(store.to_string());
    }
    parts.extend(extra.iter().cloned());
    parts.dedup();
    parts.join(":")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_prefix(root: &Path, files: &[&str]) {
        for rel in files {
            let path = root.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).expect("mkdir");
            std::fs::write(&path, b"ELF").expect("write");
        }
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("aurora-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// 断言里的路径要按和代码一样的方式拼出来：主机是 Windows 时 `Path::join` 上反斜杠、
    /// 模板里的相对路径又是正斜杠，写成字符串常量拼 `/` 测的就不是逻辑而是分隔符了。
    fn joined(root: &Path, rel: &str) -> String {
        root.join(rel).to_string_lossy().to_string()
    }

    #[test]
    fn zink_needs_the_mesa_vendor_dispatch_not_just_libgl() {
        let root = temp("renderer-zink");
        // 只有 glvnd、没有 mesa 的 EGL vendor 时，libGL.so 会加载成功但画不出东西——
        // 这一档必须直接判不可用，不能让用户以为是 GPU 不支持。
        fake_prefix(
            &root,
            &[
                "lib/libGL.so",
                "lib/libGLdispatch.so",
                "lib/libGLX.so",
                "lib/libEGL.so",
            ],
        );
        let profile = PROFILES.iter().find(|p| p.id == "zink").unwrap();
        let out = resolve(profile, &[root.clone()], "aarch64");
        assert!(!out.usable);
        assert!(
            out.missing
                .iter()
                .any(|m| m.ends_with("libEGL_mesa.so") && !m.contains("libGL.so")),
            "缺的应该是 mesa 那几项，实际 {:?}",
            out.missing
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// 音频与 GL 档位正交：有 bionic openal 就下发 `org.lwjgl.openal.libname`，
    /// 没有时既不写属性、也不把它算进「缺项」——没声音是可用的降级，不该拖垮整档。
    #[test]
    fn openal_is_wired_when_present_and_never_blocks_a_tier() {
        let root = temp("renderer-openal");
        fake_prefix(
            &root,
            &[
                "lib/libGL.so",
                "lib/libGLdispatch.so",
                "lib/libGLX.so",
                "lib/libEGL.so",
                "lib/libEGL_mesa.so",
                "lib/dri/zink_dri.so",
                "share/glvnd/egl_vendor.d/50_mesa.json",
            ],
        );
        let profile = PROFILES.iter().find(|p| p.id == "zink").unwrap();
        let out = resolve(profile, &[root.clone()], "aarch64");
        assert!(out.usable, "满配 zink 不该被音频缺项拖垮：{:?}", out.missing);
        assert!(
            !out.props.iter().any(|(k, _)| k == "org.lwjgl.openal.libname"),
            "没有 libopenal.so 时不能凭空指一条路径"
        );

        fake_prefix(&root, &["lib/libopenal.so"]);
        let out = resolve(profile, &[root.clone()], "aarch64");
        assert_eq!(
            out.props
                .iter()
                .find(|(k, _)| k == "org.lwjgl.openal.libname")
                .map(|(_, v)| v.as_str()),
            Some(joined(&root, "lib/libopenal.so").as_str()),
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn resolved_zink_points_lwjgl_at_absolute_paths() {
        let root = temp("renderer-ok");
        let all: Vec<&str> = PROFILES
            .iter()
            .find(|p| p.id == "zink")
            .unwrap()
            .needs
            .to_vec();
        fake_prefix(&root, &all);
        let profile = PROFILES.iter().find(|p| p.id == "zink").unwrap();
        let out = resolve(profile, &[root.clone()], "aarch64");
        assert!(out.usable, "缺 {:?}", out.missing);
        // JNI 那边是逐条 setProperty，所以这里要的就是键值对，不是命令行形式。
        assert_eq!(
            out.props
                .iter()
                .find(|(key, _)| key == "org.lwjgl.opengl.libname")
                .map(|(_, value)| value.clone()),
            Some(joined(&root, "lib/libGL.so"))
        );
        assert!(out
            .props
            .iter()
            .any(|(key, _)| key == "org.lwjgl.egl.libname"));
        // 属性只给绝对路径，LWJGL 才不会再按 soname 去搜一遍。
        let root_text = root.to_string_lossy().to_string();
        assert!(out
            .props
            .iter()
            .filter(|(key, _)| key.ends_with(".libname"))
            .all(|(_, value)| value.starts_with(&root_text)));
        // 非 libname 的那条（zink 的 glfwstub.initEgl）也不能带模板残留。
        assert!(!out.props.iter().any(|(_, value)| value.contains('{')));
        let env = out
            .env
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(" ");
        assert!(env.contains("GALLIUM_DRIVER=zink"));
        assert!(env.contains("MESA_GL_VERSION_OVERRIDE=4.6COMPAT"));
        assert!(env.contains(&format!("LIBGL_DRIVERS_PATH={}/lib/dri", root.display())));
        assert!(!env.contains('{'), "占位符没替换干净：{env}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn icd_manifest_follows_the_device_abi() {
        let root = temp("renderer-icd");
        // 32 位机器上的清单名是 lvp_icd.arm.json，写死 aarch64 会让 armv7 永远报缺文件。
        fake_prefix(
            &root,
            &[
                "lib/libGL.so",
                "lib/libGLdispatch.so",
                "lib/libEGL.so",
                "lib/libEGL_mesa.so",
                "lib/dri/zink_dri.so",
                "lib/libvulkan.so",
                "lib/libvulkan_lvp.so",
                "share/vulkan/icd.d/lvp_icd.arm.json",
            ],
        );
        let profile = PROFILES.iter().find(|p| p.id == "llvmpipe").unwrap();
        let out = resolve(profile, &[root.clone()], "arm");
        assert!(out.usable, "缺 {:?}", out.missing);
        let icd = out
            .env
            .iter()
            .find(|(k, _)| k == "VK_ICD_FILENAMES")
            .map(|(_, v)| v.clone())
            .expect("llvmpipe 必须给出 ICD 清单");
        assert!(icd.ends_with("lvp_icd.arm.json"), "实际 {icd}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn nothing_is_claimed_ready_for_the_sdl_window_layer() {
        let root = temp("renderer-sdl");
        for profile in PROFILES {
            fake_prefix(
                &root,
                &profile
                    .needs
                    .iter()
                    .map(|s| s.to_string())
                    .collect::<Vec<_>>()
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>(),
            );
        }
        fake_prefix(&root, &["lib/libEGL_mesa.so", "lib/libgl4es_114.so"]);
        let list = evaluate(&[root.clone()], "aarch64");
        // 26.4+ 换 SDL：现在一档都顶不住，pick 必须老实返回 None，而不是退回第一个凑数。
        assert_eq!(
            pick(&list, WindowBackend::Sdl, "auto").map(|item| item.id.clone()),
            None
        );
        // 26.3 及以前用 GLFW，就有可用的档。
        assert!(pick(&list, WindowBackend::Glfw, "auto").is_some());
        // 指定 id 时哪怕不可用也返回它——用户手动选的就是要看失败原因。
        let forced = pick(&list, WindowBackend::Sdl, "angle");
        assert_eq!(forced.map(|item| item.id.as_str()), Some("angle"));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn library_path_appends_instead_of_replacing() {
        let path = library_path(
            "/data/user/0/org.example/files/android-runtime/libs",
            &[
                "/data/data/com.termux/files/usr/lib".to_string(),
                "/system/lib64".to_string(),
            ],
        );
        assert_eq!(
            path,
            "/data/user/0/org.example/files/android-runtime/libs:\
             /data/data/com.termux/files/usr/lib:/system/lib64"
        );
        // 重复项去掉，顺序保持：linker 是按顺序找第一个的。
        assert_eq!(
            library_path("/a", &["/a".to_string(), "/b".to_string()]),
            "/a:/b"
        );
        let dirs = system_dirs("aarch64");
        assert!(dirs.contains(&"/system/lib64".to_string()));
        assert!(dirs.contains(&"/system/lib64/egl".to_string()));
        // 32 位的系统库在 /system/lib，追加 lib64 等于什么都没加。
        let arm = system_dirs("arm");
        assert_eq!(
            arm,
            vec![
                "/system/lib".to_string(),
                "/vendor/lib".to_string(),
                "/system/lib/egl".to_string()
            ]
        );
        assert!(!arm.iter().any(|d| d.contains("lib64")));
    }

    #[test]
    fn store_dir_precedes_the_termux_prefix() {
        let roots = prefix_roots("/data/x/files/android-runtime", None);
        assert_eq!(roots.len(), 2);
        // 我们那份按 Termux 的 $PREFIX 形状摆放，表里的相对路径才能两边通用。
        assert_eq!(
            roots[0],
            PathBuf::from("/data/x/files/android-runtime").join("renderer"),
            "自己那份要排在 Termux 之前，否则同名 libGL.so 被机器上任意一份顶掉"
        );
        assert!(roots[1]
            .to_string_lossy()
            .ends_with("com.termux/files/usr"));
        // 没有 store 时只剩 Termux 一条，不能塞空路径进去。
        assert_eq!(prefix_roots("", Some("/prefix")).len(), 1);
        assert_eq!(
            prefix_roots("", Some("/prefix"))[0],
            PathBuf::from("/prefix")
        );
    }

    #[test]
    fn summary_names_what_is_missing_for_the_sdl_layer() {
        // 空目录：什么 preset 都不成立，SDL 那档要给出「探了几档、各缺几项」而不是空话。
        let roots = vec![PathBuf::from("/nonexistent-prefix-dir-9z")];
        let list = evaluate(&roots, "aarch64");
        let line = summary(None, &list, WindowBackend::Sdl);
        assert!(line.contains("SDL"), "实际 {line}");
        assert!(line.contains(&format!("{} 档", PROFILES.len())), "实际 {line}");
        // GLFW 那侧 system-gles 什么都不缺，永远可用——它的价值是让游戏自己报缺哪个符号。
        let glfw = pick(&list, WindowBackend::Glfw, "auto").expect("system-gles 应该总是可用");
        assert_eq!(glfw.id, "system-gles");
        // 给用户看的那行用中文名，不用内部 id——它会直接出现在实例日志和发布说明里。
        assert!(summary(Some(glfw), &list, WindowBackend::Glfw).contains("系统 GLES"));
    }

    #[test]
    fn window_layer_comes_from_the_version_jar_list() {
        // MC 26.4 起版本 JSON 里是 lwjgl-sdl，之前是 lwjgl-glfw——这是三家上游共同的停步点，
        // 判错方向就会把「窗口后端换家」误诊成「GPU 不行」。
        assert_eq!(
            WindowBackend::from_jars(["/jars/lwjgl-sdl-3.4.3-mojang.jar"].into_iter()),
            WindowBackend::Sdl
        );
        assert_eq!(
            WindowBackend::from_jars(
                ["/jars/lwjgl-glfw-3.4.3-mojang.jar", "org.lwjgl:lwjgl:3.4.3"].into_iter()
            ),
            WindowBackend::Glfw
        );
        assert_eq!(WindowBackend::Sdl.label(), "SDL");
    }
}
