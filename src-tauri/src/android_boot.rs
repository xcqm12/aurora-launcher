//! 通用进程内启动机器：真 classpath → URLClassLoader → 反射 `main`，跑在 EGL 已 current 的
//! Surface 线程上。
//!
//! 这一版不分版本、不装游戏：它只回答「这台机器上，从我们自己的进程走到 Minecraft 的
//! `main` 还差哪几步」，并把第一次真实报错原样读回来。所以每个阶段都单独记账，
//! 失败了也保留前面已经过的阶段——`UnsupportedClassVersionError` 和「classpath 根本不全」
//! 是两条完全不同的路，混成一句「启动失败」就白跑了。
//!
//! 线程模型是硬约束：LWJGL 的 EGL 后端要求上下文与调用线程同生共死，而 Surface 到手时
//! `android_gl` 已经在那条线程上 `eglMakeCurrent` 成功过。所以任务不自己起线程，
//! 而是排进 `android_gl::boot_on_surface`，由渲染线程在拿到上下文之后调用。
//! 代价是 `main` 同步跑在那条线程上：游戏真跑起来时这一页会一直占着，退出只能杀进程。

use serde::Serialize;

/// 一次尝试的结果。`ok` 只代表「已排上队」，Java 侧各阶段的结论写在渲染探测那行里。
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BootAttempt {
    pub ok: bool,
    pub stage: String,
    pub message: String,
    pub detail: String,
    pub running_java: String,
    pub plan: Option<crate::launch::AndroidPlan>,
}

/// 上一次 Surface 线程跑出来的 Java 侧结论。命令是异步返回的（排队 → Surface → 反射调用），
/// 前端拿不到返回值，只能事后读这条。
#[cfg(target_os = "android")]
static RESULT: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// 结论落盘的位置。`main` 跑起来之后游戏一退出，`System.exit` 会把整个启动器进程一起带走
/// ——这是进程内起 JVM 的固有代价——内存里那条 RESULT 也就跟着没了，下次打开启动器只能显示
/// 「没有结论」。所以除了内存，还写进运行层目录，重开进程后读得回来。
#[cfg(target_os = "android")]
fn result_file(app: &tauri::AppHandle) -> Option<std::path::PathBuf> {
    crate::android_runtime::runtime_root(app)
        .ok()
        .map(|root| root.join("boot-result.txt"))
}

#[cfg(target_os = "android")]
fn set_result(text: &str, file: Option<&std::path::Path>) {
    *RESULT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = text.to_string();
    // release 包不可调试，logcat 是唯一能当场看到结论的地方；落盘那份是给下一次进程看的。
    println!("[aurora-boot] 游戏线程结论：{text}");
    if let Some(path) = file {
        let _ = std::fs::write(path, text.as_bytes());
    }
}

#[cfg(target_os = "android")]
pub(crate) fn last_result(app: &tauri::AppHandle) -> String {
    let mem = RESULT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    if !mem.is_empty() {
        return mem;
    }
    match result_file(app) {
        Some(path) => std::fs::read_to_string(path).unwrap_or_default(),
        None => String::new(),
    }
}

#[cfg(not(target_os = "android"))]
pub(crate) fn last_result(_app: &tauri::AppHandle) -> String {
    String::new()
}

/// 入口：先出计划，再起 JVM，最后把反射调用交给 Surface 线程。
/// 桌面端不排队（那边是子进程管线），只把计划带回去。
#[cfg_attr(not(target_os = "android"), allow(unused_variables))]
pub(crate) fn attempt(
    app: &tauri::AppHandle,
    ctx: &crate::launch::LaunchContext,
) -> BootAttempt {
    let mut out = BootAttempt::default();
    #[cfg(target_os = "android")]
    set_result("", result_file(app).as_deref());
    out.stage = "计划".into();
    let plan = match crate::launch::plan_android(ctx) {
        Ok(plan) => plan,
        Err(error) => {
            out.message = error;
            return out;
        }
    };
    let mut classpath = Vec::with_capacity(plan.classpath.len() + 1);
    if !plan.client_jar.is_empty() {
        classpath.push(plan.client_jar.clone());
    }
    classpath.extend(plan.classpath.iter().cloned());
    out.detail = plan.notes.join(" ");
    out.plan = Some(plan.clone());
    if classpath.is_empty() {
        out.stage = "classpath".into();
        out.message = format!(
            "版本 {} 的 jar 一个都不在磁盘上（缺 {} 个库）。这个实例还没装完，先去「安装包」页面安装游戏版本或加载器。",
            plan.version_id,
            plan.missing.len()
        );
        return out;
    }
    #[cfg(not(target_os = "android"))]
    {
        out.stage = "平台".into();
        out.message = format!(
            "计划已算出：{} 个 jar、mainClass {}、要求 Java {}。桌面端走子进程管线，进程内启动链只在安卓上有效。",
            classpath.len(),
            plan.main_class,
            plan.required_java
        );
        out
    }
    #[cfg(target_os = "android")]
    boot_android(app, plan, classpath, out)
}

#[cfg(target_os = "android")]
fn boot_android(
    app: &tauri::AppHandle,
    plan: crate::launch::AndroidPlan,
    classpath: Vec<String>,
    mut out: BootAttempt,
) -> BootAttempt {
    out.stage = "运行层".into();
    // 版本要求决定用哪一份自带运行层：26.4.1 要 Java 25，老版本要 21，两份可以并存。
    let java_home = match crate::android_runtime::installed_java_home(app, plan.required_java) {
        Ok(path) => path,
        Err(error) => {
            out.message = error;
            return out;
        }
    };
    // 渲染档位。只碰文件系统，而且必须赶在起 JVM 之前——Mesa 那些变量是它自己初始化时才
    // getenv 的，等 Java 侧跑起来再设就晚了。（`LD_LIBRARY_PATH` 更特殊：linker 在进程启动时
    // 就缓存过了，运行期改了没用，所以库的位置只能走 `-D` 属性，见 android_runtime 模块头。）
    let abi = crate::android_runtime::abi_key();
    let backend = crate::android_renderer::WindowBackend::from_jars(
        classpath
            .iter()
            .map(|path| path.as_str())
            .chain(plan.missing_natives.iter().map(|coord| coord.as_str())),
    );
    // 26.4 起版本 JSON 用 `org.lwjgl:lwjgl-sdl` 顶掉了 glfw，窗口层只能交给 SDL：那条线程由
    // 官方 Java 胶水起（见 `android_sdl` 模块头），游戏跑在 SDLThread 上，EGL 归 SDL 管。
    // 老的 SurfaceView 自绘档只服务 GLFW 那一代（以及「渲染自测」那三帧），两条不能并存。
    let uses_sdl = matches!(backend, crate::android_renderer::WindowBackend::Sdl);
    let renderer = match (crate::android_runtime::runtime_root(app), abi) {
        (Ok(root), Some(abi)) => {
            crate::android_renderer::select(&root.to_string_lossy(), Some(abi), backend)
        }
        _ => None,
    };
    let chosen = renderer.as_ref().and_then(|item| item.chosen.as_ref());
    let mut extra_dirs: Vec<String> = abi.map(crate::android_renderer::system_dirs).unwrap_or_default();
    if let Some(res) = chosen {
        for (key, value) in &res.env {
            crate::android_runtime::set_env(key, value);
        }
        // 命中的 .so 所在目录（Termux 形状下的 `<prefix>/lib`）要进 java.library.path：
        // Mesa 的兄弟依赖（libgallium-*.so 那一堆）是靠 linker 在同一个目录里找的。
        for (_, path) in &res.found {
            if let Some(dir) = std::path::Path::new(path).parent() {
                extra_dirs.push(dir.to_string_lossy().to_string());
            }
        }
    }
    // ② 的属性清单在这里算好：纯字符串逻辑，主机上就能测；JNI 那侧只逐条 setProperty。
    let mut sys_props: Vec<(String, String)> = Vec::new();
    // MC 26.4.1 实际带的 lwjgl-3.4.3-mojang.jar 里 `SharedLibraryLoader` 和
    // `org.lwjgl.librarypath` 都还在，所以搜索目录这条不能省；渲染档位给的是绝对路径的
    // `org.lwjgl.*.libname`，它盖在搜索之上，两条一起下发才对得上「有 preset 用 preset、
    // 没 preset 至少把找不到哪个符号报清楚」。
    sys_props.push((
        "org.lwjgl.librarypath".to_string(),
        plan.natives_dir.clone(),
    ));
    sys_props.push((
        "java.library.path".to_string(),
        crate::android_renderer::library_path(&plan.natives_dir, &extra_dirs),
    ));
    sys_props.push(("org.lwjgl.util.Debug".to_string(), "true".to_string()));
    // 内存分配器钉成 libc 那套。真机 26.4.1 上，MC 走到 `STBImage.<clinit>` → `LibSTB.<clinit>`
    // 时要分配器，LWJGL 3.4.3 的默认顺序是 mimalloc → rpmalloc → jemalloc，三个 jar 都在
    // classpath 上（Mojang 带着），于是选中 jemalloc 并去 dlopen `libjemalloc.so`——上游
    // LWJGL 在 Maven Central 没有 android 分类器，Mojang 只发 glibc 版，这颗根本不存在，
    // 报的是 `UnsatisfiedLinkError: Failed to locate library: libjemalloc.so`，栈顶写着
    // 「Loading library STB」，看上去像 stb 那颗的问题。`MemoryManage.getInstance` 里
    // `"system".equals(allocator)` 这条支路直接返回 `StdlibAllocator`，用的是 `liblwjgl.so`
    // 已经带上的 `MemoryAccessJNI.malloc/free`，不需要任何额外原生库。
    sys_props.push(("org.lwjgl.system.allocator".to_string(), "system".to_string()));
    // OpenGL 的「上下文管理 API」要显式指到 EGL。真机 26.4.1 上 MC 走到
    // `NativeLibrariesBootstrap.loadOpenGL` → `org.lwjgl.opengl.GL.<clinit>` → `GL.create()`，
    // 三条支路全空，报 `IllegalStateException: There is no OpenGL context management API available.`；
    // DebugLoader 打出来的是逐颗 `not found`：`libGLX.so.0`/`libGL.so.1`/`libGL.so`（桌面 GL，
    // 安卓没有）、`libEGL.so.1`（**安卓这颗叫 `libEGL.so`，没有 `.1` 后缀**）、`libOSMesa.so.*`。
    // 根因是 LWJGL 3.4.3 的 `Platform` 枚举只有 FREEBSD/LINUX/MACOSX/WINDOWS，安卓被当成 LINUX，
    // 于是 `Configuration.EGL_LIBRARY_NAME_DEFAULTS()` 给的是桌面发行版的 `libEGL.so.1`。
    // `contextAPI=EGL` 让 `create()` 第一步就走 `loadEGL()`（否则先白试三颗桌面 GL），
    // `org.lwjgl.egl.libname` 给出真实名字；这颗是 NDK 公开库，`loadNativeFromSystem`
    // 用 dlopen 按名字取，不需要我们带文件。两个属性都是懒读（`GL.<clinit>` 里才第一次
    // `get()`），所以走 `sys_props` 的 `System.setProperty` 来得及，不必塞进 JVM 创建参数。
    sys_props.push(("org.lwjgl.opengl.contextAPI".to_string(), "EGL".to_string()));
    sys_props.push(("org.lwjgl.egl.libname".to_string(), "libEGL.so".to_string()));
    // 工作目录只能走 JVM 创建参数。log4j2.xml 里那个 `logs/latest.log` 是相对路径，而 Linux 上
    // `java.io.UnixFileSystem` 把 `user.dir` 收在构造期读到的 `private final String userDir`
    // （`StaticProperty.userDir()`）里，起完 JVM 再 `System.setProperty("user.dir", …)` 改不动
    // 解析结果——只有建 VM 时的 `-D` 压得住。真机上进程的工作目录是 `/`，所以刷了一屏
    // `Could not create directory /logs` → RollingRandomAccessFileAppender 建不出来 →
    // `Unable to locate appender "File"`。取 MC 自己那对 `--gameDir`，和桌面端「启动器 cd
    // 到游戏目录再 spawn」是同一个语义。
    // 注意 `ensure_jvm` 只建一次：若这一轮之前自检已经把 JVM 起起来了，这条 `-D` 就进不去，
    // 日志还是会往 `/logs` 去——那是自检路径的既有代价，不影响启动本身。
    let mut vm_opts: Vec<String> = Vec::new();
    if let Some(idx) = plan.game_args.iter().position(|arg| arg == "--gameDir") {
        if let Some(dir) = plan.game_args.get(idx + 1) {
            vm_opts.push(format!("-Duser.dir={dir}"));
        }
    }
    // HotSpot 的崩溃报告默认落在**进程 CWD**，而安卓 app 的 CWD 是 `/`，写不进去。test14 的现场
    // 就是这个：`Reloading ResourceManager` 之后 signal 11，logcat 里只有 libsigchain 那六行
    // 「reverting to SIG_DFL」和两条 `#03 pc 00286f2c (+0)`（帧落在无名映射里），HotSpot 一句
    // 话都没有——不是它没跑，是它那份东西没有能落盘的地方。指到实例自己的 `<game>/tmp`，
    // 下一轮启动开头再把它转进 logcat（release 包不可调试、adb 也进不来 app 数据目录）。
    vm_opts.push(format!("-XX:ErrorFile={}/hs_err_pid%p.log", plan.tmp_dir));
    // test18 起的参数注入口。放在这里而不是文件里，理由有两层：一是建 VM 之前就定死的东西
    // `System.setProperty` 补不上（`-Xint` 这类只能进 `JavaVMOption`）；二是外部数据目录
    // app 自己读不到（`shell:ext_data_rw 660`，test17 实测），而属性口已经跑通。
    // 一轮只塞一个变量，例如 `setprop debug.aurora.jvmopts -Xint`。
    #[cfg(target_os = "android")]
    {
        let injected = crate::debug_prop("debug.aurora.jvmopts");
        if !injected.is_empty() {
            for opt in injected.split_whitespace() {
                vm_opts.push(opt.to_string());
            }
            println!("[aurora-boot] 属性注入 JVM 参数：{injected}");
        }
    }
    // JNA 要把自带的 `libjnidispatch.so` 解到一个可写目录，取的是 `java.io.tmpdir`。那颗
    // Termux JVM 的默认值是 `/data/data/com.termux/files/usr/tmp`，机上没装 Termux 时这个
    // 目录不存在，真机原样报 `JNA temporary directory '…' does not exist`，MC 的 crash
    // report 直接写「Description: Loading JNA」然后进程死。指回实例自己的目录并当场建出来，
    // `jna.tmpdir` 一起钉住，免得 JNA 自己探测又挑回那个不存在的路径。
    if let Err(error) = std::fs::create_dir_all(&plan.tmp_dir) {
        out.detail = format!("{} JVM 临时目录建不出来：{error}", out.detail);
    }
    sys_props.push(("java.io.tmpdir".to_string(), plan.tmp_dir.clone()));
    sys_props.push(("jna.tmpdir".to_string(), plan.tmp_dir.clone()));
    // 但把 tmpdir 钉对只是让 JNA 能解文件，解出来的还是 glibc 那颗，dlopen 照样死。JNA 找
    // 原生层的顺序是 `jna.boot.library.path`（逐目录 `System.load(绝对路径)`）→ 系统路径 →
    // 从 classpath 抽 jar 里那份，所以把 natives 目录喂给第一条就能盖住后面两条：
    // 预取那步已经往那儿放了一颗 JNA 官方 aar 里的 bionic `libjnidispatch.so`。走绝对路径
    // 而不是 `System.loadLibrary` 也是必要的——JNA 的类挂在我们自己造的 URLClassLoader 上，
    // 那个加载器没有 nativeLibraryDirectories，loadLibrary 只会去找 `/system/lib64`。
    sys_props.push((
        "jna.boot.library.path".to_string(),
        plan.natives_dir.clone(),
    ));
    // `jna.boot.library.path` 只管 JNA 自己那颗 `libjnidispatch.so`；应用层按名字加载的库
    // （MC 的 text2speech 就是 `NativeLibrary.getInstance("flite")`）看的是
    // `jna.library.path`。不钉这一条，JNA 在系统路径里找不到时会退到 `ldconfig -p` 那条兜底
    // 搜索，而那条搜索在真机上把宿主进程撞成了 SIGSEGV（test13：最后一行 Java 输出是
    // `Looking for library 'flite'`，narrator 的两条日志一行都没有，进程 signal 11 死）。
    // 指到 natives 目录，flite 那两颗桩就在里面，第一次 dlopen 即命中。
    sys_props.push((
        "jna.library.path".to_string(),
        plan.natives_dir.clone(),
    ));
    // 放不到就让它干脆地失败：`jna.noclasspath` 关掉「从 jar 抽内置 so」这条退路，
    // 否则报出来的又是那句误导性的 `library "libc.so.6" not found`（抽的是 glibc 那颗）。
    // `jna.debug_load` 把 JNA 逐目录查找的过程写进日志，真机上这是唯一能看清它去了哪的通道。
    sys_props.push(("jna.noclasspath".to_string(), "true".to_string()));
    sys_props.push(("jna.debug_load".to_string(), "true".to_string()));
    if let Some(res) = chosen {
        sys_props.extend(res.props.iter().cloned());
    }
    let renderer_note = match &renderer {
        Some(item) => format!("；{}", item.line),
        None => "；本机架构不是 aarch64/arm，没有对应的渲染预设".to_string(),
    };
    // 命中那一档的来路和缺项进 detail（实例日志），不挤进度卡片那行：上游用这档能到哪个版本、
    // 这档在这台机器上差什么，是要留着回看的东西。
    if let Some(res) = chosen {
        out.detail = format!(
            "{} 渲染档位 {label}：{note}",
            out.detail,
            label = res.label,
            note = res.note
        );
    }
    if let Err(error) = crate::launch::unpack_android_natives(&plan, &|_| {}) {
        out.detail = format!("{} natives 解压失败：{error}", out.detail);
    }
    // LWJGL 核心那四颗 `liblwjgl.so` / `liblwjgl_opengl.so` / `liblwjgl_stb.so` /
    // `liblwjgl_vma.so` 都是我们自己从上游源码为 bionic 编的（LWJGL 3.4.3 是 BSD-3-Clause；
    // 编法与哈希见 `scripts/lwjgl-core-pack.sh` 与 `scripts/vma-pack.sh`），随 APK 一起装。
    // 另外两颗 `libflite.so` / `libflite_cmu_us_kal16.so` 是**桩**，不是上游 flite：MC 26.4 的
    // text2speech 在 `os.name=Linux` 上必走 flite，机上没有那颗时 JNA 的兜底搜索会把进程撞成
    // SIGSEGV（test13）。桩让第一次 dlopen 就成功，MC 于是走它自己写好的 Java 兜底换成
    // NarratorDummy。编法见 `scripts/flite-stub-pack.sh`。
    // LWJGL 找它们只看
    // `org.lwjgl.librarypath` 和 `java.library.path`，这两条的头一项都是 natives 目录，
    // 所以复制进 natives 目录就命中——真机原样报的是 `Failed to locate library: liblwjgl.so`，
    // 栈顶在 `org.lwjgl.system.Library.loadSystem`。放在 natives 解压之后：解压会往同一个目录
    // 写同名文件，我们这颗要压它一头。两条来路（真目录 / 还在 APK 里）都走，结果无论成败都写进
    // detail，不再静默跳过——上一次真机就是因为 `!/` 那条路径 `is_file()` 为假而什么都没做。
    // 上一版只取 maps 里第一条 `.apk` 映射，结果在这台 HyperOS 上撞进了 WebView 的包——
    // 内核打的是 fd 对应的文件，本进程那颗 `.so` 在 maps 里就是裸 `base.apk`，没有 `!/lib/…` 尾巴。
    // 所以来路按本包名排到最前，逐个试到真的解出这一颗为止，并把试过的数量写进 detail。
    //
    // `libSDL3.so` 从这份复制清单里拿掉了，而且**旧实例里的那颗要删掉**：窗口层换到 SDL 之后，
    // 那颗只能有「随 APK 装的这一份」，实例目录里留一份同名文件，LWJGL 就会 dlopen 出第二个
    // SDL3 实例（详见 `launch.rs` 的 `LWJGL_LIB_PROPS`）。test9 的实例目录里已经躺了一颗。
    let stale_sdl = std::path::Path::new(&plan.natives_dir).join("libSDL3.so");
    if stale_sdl.is_file() {
        out.detail = match std::fs::remove_file(&stale_sdl) {
            Ok(()) => format!("{} 已删掉实例目录里旧的 libSDL3.so（窗口层用 APK 那一份）", out.detail),
            Err(error) => format!("{} 实例目录里的旧 libSDL3.so 删不掉：{error}", out.detail),
        };
    }
    match bundled_sources() {
        Err(reason) => out.detail = format!("{reason}；{detail}", reason = reason, detail = out.detail),
        Ok(sources) => {
            for name in [
                "liblwjgl.so",
                "liblwjgl_opengl.so",
                "liblwjgl_stb.so",
                "liblwjgl_vma.so",
                "libflite.so",
                "libflite_cmu_us_kal16.so",
            ] {
                let mut placed = None;
                let mut trouble = String::new();
                for source in &sources {
                    match install_bundled_library(source, std::path::Path::new(&plan.natives_dir), name)
                    {
                        Ok(Some(path)) => {
                            placed = Some(path);
                            break;
                        }
                        Ok(None) => {}
                        Err(error) => trouble = format!("{trouble} {error}"),
                    }
                }
                out.detail = match placed {
                    Some(path) => format!("{} 已放好 {path}", out.detail),
                    None => format!(
                        "{} 试了 {} 个来路都没能放下 {name}{trouble}",
                        out.detail,
                        sources.len(),
                        trouble = if trouble.is_empty() {
                            String::new()
                        } else {
                            format!("：{trouble}")
                        }
                    ),
                };
            }
        }
    }
    // JNA 那颗就位没有，是要留在日志里的结论：缺了它，MC 在 `NativeLibrariesBootstrap`
    // 第一步就判死，报出来的只是 `dlopen failed: library "libc.so.6" not found`。
    let jna_so = std::path::Path::new(&plan.natives_dir).join("libjnidispatch.so");
    out.detail = match std::fs::metadata(&jna_so) {
        Ok(meta) => format!(
            "{} JNA 原生层就位 {} B → {jna_so}",
            out.detail,
            meta.len(),
            jna_so = jna_so.display()
        ),
        Err(_) => format!(
            "{} natives 目录里没有 libjnidispatch.so，MC 会在加载 JNA 那步判死（下不到 jna 的 Android aar）",
            out.detail
        ),
    };
    // 六颗实体库的绝对路径属性。放在这里而不是上面的属性块里：那条只讲「去哪找」，这几条讲的是
    // 「已经落到了哪」，必须等 natives 解压、APK 里那几颗复制好、组件包取完之后再算，
    // 而且要跳过磁盘上不存在的那些——`Library.loadSystem` 的 METHOD 1 收到绝对路径就只认绝对
    // 路径，指向不存在的文件比不下发更难查。`org.lwjgl.util.DebugLoader=true` 是同一条规则里
    // 要求一起给的：真机上它是唯一能看到 LWJGL 逐条 loader 决策的通道。
    sys_props.extend(crate::launch::lwjgl_lib_props(&plan.natives_dir));
    // Vulkan 这条属性不在 `lwjgl_lib_props` 里：那一张表讲的是「natives 目录里我们自己的那颗」，
    // 而 vulkan 要用的是**系统**那颗 loader。为什么值得单列：MC 26.4 的 renderpearl 先试 Vulkan
    // （`Minecraft.java:522`）再试 OpenGL（`:525`），而 OpenGL 那半在真机上必死——
    // `GlBackend.createWindow` 逐条 `SDL_GL_SetAttribute` 要的是 17/18 = 3/3（桌面 GL 3.3）、
    // 20 = 1（`SDL_GL_CONTEXT_PROFILE_CORE`）、19 = 2（FORWARD_COMPATIBLE），SDL 的 EGL 侧因此
    // 带着 `EGL_OPENGL_BIT` 去 `eglChooseConfig`，安卓驱动只发布 ES 那几位，当场
    // `EGL_BAD_ATTRIBUTE`（test11 真机原文）。所以第一帧只能走 Vulkan。
    // `VulkanBackend.loadLibrary` 的字节码是：`VK.getFunctionProvider()` 不抛 →
    // 把 `provider.getPath()` 原样交给 `SDL_Vulkan_LoadLibrary` → 再比对
    // `SDL_Vulkan_GetVkGetInstanceProcAddr`。整条链只卡一件事：LWJGL 能不能 dlopen 到 loader。
    //
    // 首选我们自己那颗垫片 `libaurora_vk_surface.so`（随 APK 装在 nativeLibraryDir，源码见
    // `scripts/vk-surface-pack.sh`）。它 dlopen 真 loader 并原样转发一切，只在
    // `vkGetPhysicalDeviceSurfaceCapabilities{,2}KHR` 上把「竖直面板 + 90°/270° 预旋转」改写成
    // 桌面那个形状（横屏尺寸 + IDENTITY）。改这一步的理由和现场数据都写在那颗脚本的抬头里。
    // 属性给 soname 而不是绝对路径：这样 LWJGL 与 `SDL_Vulkan_LoadLibrary` 两条路都走本进程命名
    // 空间的 soname 搜索，命中的是同一份已装上的实例（同 `libSDL3.so` 那条规则），而 MC 转手给
    // SDL 的 `provider.getPath()` 也还是这个名字，两边拿到的 `vkGetInstanceProcAddr` 是同一个地址。
    //
    // 开不了就退回系统 loader 的绝对路径，行为与 test20 一致：LWJGL 3.4.3 的 `VK` 在 LINUX 分支
    // （它没有 ANDROID，把安卓当 LINUX）默认名写死成 `libvulkan.so.1`，而安卓的公开名没有 `.1`。
    // 仍然遵守「只对能加载的名字下发」——`Library.loadSystem` 的绝对路径分支不回退，
    // 指一颗开不了的比不下发更难查。
    let shim = std::path::Path::new("libaurora_vk_surface.so");
    if crate::android_runtime::open_lib(shim).is_ok() {
        sys_props.push(("org.lwjgl.vulkan.libname".to_string(), "libaurora_vk_surface.so".to_string()));
    } else {
        for cand in ["/system/lib64/libvulkan.so", "/system/lib/libvulkan.so"] {
            let path = std::path::Path::new(cand);
            if path.is_file() && crate::android_runtime::open_lib(path).is_ok() {
                sys_props.push(("org.lwjgl.vulkan.libname".to_string(), cand.to_string()));
                break;
            }
        }
    }
    // 十颗库逐个 dlopen，缺哪颗当场说哪颗。这一步必须在起 JVM 之前：MC 的七个 loader 里六个
    // 致命（只有 tryLoadingVulkan 自己 catch Throwable），少一颗的现场是一份看不懂的游戏崩溃报告，
    // 而原因其实是启动器给的包不完整。绝对路径 dlopen **不会**带上同目录的兄弟依赖：bionic
    // 解析 DT_NEEDED 只看命名空间的搜索路径和「已经装上的库」，所以 `preflight_native_libs`
    // 先把整目录按不动点过一遍挂进全局组，再逐颗验那十颗。
    // libffi 的闭包内存必须落在「能 mmap 出 PROT_EXEC 的文件」上：`src/closures.c` 的查找顺序是
    // `LIBFFI_TMPDIR` → `TMPDIR` → /tmp → /var/tmp → /dev/shm → HOME，而 bionic 上 /tmp 不存在、
    // TMPDIR 又可能指着没建过的 Termux 目录（JNA 那步就是栽在同一件事上，见上面的 tmpdir）。
    // 钉到 natives 目录的理由不是「这里能写」，而是「这一轮已经证明这里能执行」——同一批文件里
    // 的 .so 刚刚被链接器映射成代码段（`preflight_native_libs` 逐个 dlopen 过），
    // 同一套挂载属性自然也能让 libffi 映射它的 trampoline。
    crate::android_runtime::set_env("LIBFFI_TMPDIR", &plan.natives_dir);
    match preflight_native_libs(&plan.natives_dir) {
        Ok(note) => out.detail = format!("{} {note}", out.detail),
        Err(error) => {
            out.stage = "原生层".into();
            out.message = error;
            return out;
        }
    }
    // 上一轮 HotSpot 落的那份崩溃报告先转进 logcat，再起 JVM：一个进程只有一份 hs_err 的机会，
    // 崩掉之后我们自己也跟着没了，只能靠下一轮回头读。
    dump_crash_reports(&plan.tmp_dir);
    // JVM 只能有一个：自检起过就直接复用，没起过就在这条线程建好，
    // Surface 线程只负责 attach 之后跑 Java。
    let vm = match crate::android_runtime::ensure_jvm(&java_home, &vm_opts) {
        Ok(vm) => vm,
        Err(error) => {
            out.stage = "JVM".into();
            out.message = error;
            return out;
        }
    };
    out.running_java = crate::android_runtime::property(vm, "java.version");
    // `java.vm.info` 是「注入的参数到底生效没有」最省事的回执：`-Xint` 会让它从 `mixed mode`
    // 变成解释模式，而 `ignore_unrecognized = 1` 意味着认不下的参数是**静默丢弃**的，
    // 不打这一行就只能靠崩溃与否反推 `setprop` 有没有真的进到 `JavaVMOption`。
    #[cfg(target_os = "android")]
    println!(
        "[aurora-boot] 运行时回执：java.vm.info={} name={}",
        crate::android_runtime::property(vm, "java.vm.info"),
        crate::android_runtime::property(vm, "java.vm.name")
    );
    // test16：崩溃现场只能自己取。装在被调走的上一行之后 —— HotSpot 的 `set_signal_handlers()`
    // 就在 `JNI_CreateJavaVM` 里，装晚了才能把「它到底装没装」这件事从 old action 里读出来
    // （test15 已证明 `ErrorFile` 这条路是死的：两轮崩溃后目录里没有 hs_err，而 stderr 转发是通的）。
    // 处理函数只观察、不改结局，见 `src/android_crash_witness.rs` 的三条约束。
    let witness_note = crate::android_crash_witness::install();
    println!("[aurora-boot] 崩溃目击者：{witness_note}");
    // 版本要求对运行时：这一步就能预感到结果，比事后猜强。看的是**实际在跑的那个 JVM**，
    // 不是磁盘上选中的目录——一个进程只能有一个 JVM，先前点过「自检」的话这里复用的就是它。
    let java_note = match crate::android_runtime::java_major_of(&out.running_java) {
        Some(running) if running < plan.required_java => format!(
            "；运行时 Java {running} 低于版本要求的 {plan_java}，主类大概率报 UnsupportedClassVersionError。\
             已经装了 {plan_java} 也换不上：一个进程只能起一个 JVM，要把启动器从最近任务里划掉重开",
            plan_java = plan.required_java
        ),
        Some(_) => format!("；运行时满足版本要求的 Java {}", plan.required_java),
        None => String::new(),
    };
    let main_class = plan.main_class.clone();
    let args = plan.game_args.clone();
    let result_path = result_file(app);
    out.stage = "已排队".into();
    out.message = format!(
        "已排队：classpath {} 条（缺 {} 个库）、游戏参数 {} 个、mainClass {}{}{}。{}就绪后自动执行，分阶段结论几秒后写进这个实例的日志。",
        classpath.len(),
        plan.missing.len(),
        args.len(),
        main_class,
        java_note,
        renderer_note,
        if uses_sdl { "SDL 窗口 " } else { "Surface " }
    );
    let job = move || {
        let text = boot_body(vm, &classpath, &main_class, &args, &sys_props);
        set_result(&text, result_path.as_deref());
        text
    };
    // 两条窗口层各走各的线程：SDL 那档排在 SDLThread 上，GLFW 那档排在自绘 EGL 的 Surface 线程上。
    let queued = if uses_sdl {
        crate::android_sdl::boot_on_sdl(job)
    } else {
        crate::android_gl::boot_on_surface(job)
    };
    match queued {
        Ok(text) => {
            out.ok = true;
            out.detail = format!("{} {text}", out.detail);
        }
        Err(error) => {
            out.stage = if uses_sdl { "SDL" } else { "Surface" }.into();
            out.message = format!("起不来{}页：{error}", if uses_sdl { " SDL 窗口 " } else { " Surface " });
        }
    }
    out
}

/// Surface 线程上的正事。返回一串「阶段 → 阶段 → 结论」，任何一步失败都带上已经走过的路。
#[cfg(target_os = "android")]
fn boot_body(
    vm: &jni::JavaVM,
    classpath: &[String],
    main_class: &str,
    args: &[String],
    sys_props: &[(String, String)],
) -> String {
    use jni::objects::{JObject, JValue};

    let mut steps: Vec<String> = Vec::new();
    let mut env = match vm.attach_current_thread() {
        Ok(guard) => guard,
        Err(error) => return format!("①附加线程 ✗ {error}"),
    };
    // 成功也要留一行：Surface 线程能 attach 是「main 跑在 EGL current 的线程上」这个前提本身。
    steps.push("①附加线程 ✓".to_string());

    // ② 系统属性。清单在 boot_android 里算好（渲染档位、java.library.path 的追加项都在那边），
    // 这里只逐条下发；`java.library.path` 是启动时快照下来的，改它只为照顾自己读属性的库，
    // dlopen 走的是 linker 和 `org.lwjgl.*.libname`。
    let mut props = String::new();
    for (key, value) in sys_props {
        match set_property(&mut env, key, value) {
            Ok(()) => props.push_str(&format!("{key}✓ ")),
            Err(error) => props.push_str(&format!("{key}✗（{error}） ")),
        }
    }
    steps.push(format!("②属性 {props}"));

    // ③ URLClassLoader：把真 jar 挂成一个加载器。JVM 已经跑起来了（自检用过同一个实例），
    // 所以 -cp 这条路是走不通的，只能自己造加载器。
    let loader = match build_loader(&mut env, classpath) {
        Ok(loader) => loader,
        Err(error) => {
            steps.push(format!("③类加载器 ✗ {error}"));
            return steps.join(" → ");
        }
    };
    steps.push(format!("③类加载器 ✓ {} 个 jar", classpath.len()));

    // ④ Class.forName(mainClass, false, loader)。initialize=false：先把「类在不在」和
    // 「静态块跑不跑得起来」分开，后者是下一步 main 里的事。
    let name = match env.new_string(main_class) {
        Ok(value) => value,
        Err(error) => {
            steps.push(format!("④主类 ✗ 类名转字符串失败：{error}"));
            return steps.join(" → ");
        }
    };
    let class = match env.call_static_method(
        "java/lang/Class",
        "forName",
        "(Ljava/lang/String;ZLjava/lang/ClassLoader;)Ljava/lang/Class;",
        &[(&name).into(), JValue::Bool(0), (&loader).into()],
    ) {
        Ok(value) => match value.l() {
            Ok(obj) if !obj.is_null() => obj,
            _ => {
                let (chain, frames) = take_throwable(&mut env);
                steps.push(format!("④主类 ✗ {chain}"));
                if !frames.is_empty() {
                    steps.push(format!("堆栈 {frames}"));
                }
                return steps.join(" → ");
            }
        },
        Err(_) => {
            let (chain, frames) = take_throwable(&mut env);
            steps.push(format!("④主类 ✗ {chain}"));
            if !frames.is_empty() {
                steps.push(format!("堆栈 {frames}"));
            }
            return steps.join(" → ");
        }
    };
    // 谁加载的：确认这个类真的来自我们的 jar，而不是父加载器里的同名残留。
    let ours = match env
        .call_method(&class, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
        .and_then(|value| value.l())
    {
        Ok(found) => env.is_same_object(&found, &loader).unwrap_or(false),
        Err(_) => false,
    };
    let _ = crate::handoff::take_exception(&mut env);
    steps.push(format!("④主类 {} ✓（我们的加载器：{ours}）", if ours { "命中" } else { "另有其人" }));

    // ⑤ getMethod("main", String.class)。
    let method = match find_main(&mut env, &class) {
        Ok(method) => method,
        Err(error) => {
            steps.push(format!("⑤main 方法 ✗ {error}"));
            return steps.join(" → ");
        }
    };
    steps.push("⑤main 方法 ✓".to_string());

    // ⑥ main.invoke(null, String[])。静态初始化和整场游戏都发生在这一句里。
    let argv = match env.new_object_array(args.len() as i32, "java/lang/String", JObject::null()) {
        Ok(array) => array,
        Err(error) => {
            steps.push(format!("⑥调用 ✗ 造参数数组失败：{error}"));
            return steps.join(" → ");
        }
    };
    for (index, arg) in args.iter().enumerate() {
        let value = match env.new_string(arg) {
            Ok(value) => value,
            Err(error) => {
                steps.push(format!("⑥调用 ✗ 参数转字符串失败：{error}"));
                return steps.join(" → ");
            }
        };
        if let Err(error) = env.set_object_array_element(&argv, index as i32, &value) {
            steps.push(format!("⑥调用 ✗ 写参数数组失败：{error}"));
            return steps.join(" → ");
        }
    }
    let null = JObject::null();
    // `invoke(Object obj, Object... args)` 是变长参数：第二个 JNI 实参必须是 **Object[]**，
    // 里面放那一个 String[]。直接把 String[] 当 varargs 传进去，Java 会把它摊成 20 个实参，
    // 报 IllegalArgumentException: wrong number of arguments: 20 expected: 1。
    let holder = match env.new_object_array(1, "java/lang/Object", JObject::null()) {
        Ok(array) => array,
        Err(error) => {
            steps.push(format!("⑥调用 ✗ 造 Object[] 失败：{error}"));
            return steps.join(" → ");
        }
    };
    if let Err(error) = env.set_object_array_element(&holder, 0, &argv) {
        steps.push(format!("⑥调用 ✗ 装参数数组失败：{error}"));
        return steps.join(" → ");
    }
    match env.call_method(
        &method,
        "invoke",
        "(Ljava/lang/Object;[Ljava/lang/Object;)Ljava/lang/Object;",
        &[JValue::Object(&null), JValue::Object(holder.as_ref())],
    ) {
        Ok(_) => {
            let (chain, _) = take_throwable(&mut env);
            steps.push(if chain.is_empty() {
                "⑥调用 ✓ main 正常返回（游戏自己退出了）".to_string()
            } else {
                format!("⑥调用 ✓ 但挂着异常：{chain}")
            });
        }
        Err(_) => {
            let (chain, frames) = take_throwable(&mut env);
            steps.push(format!("⑥调用 ✗ {chain}"));
            if !frames.is_empty() {
                steps.push(format!("堆栈 {frames}"));
            }
        }
    }
    let _ = crate::handoff::take_exception(&mut env);
    steps.join(" → ")
}

#[cfg(target_os = "android")]
fn set_property(env: &mut jni::JNIEnv, key: &str, value: &str) -> Result<(), String> {
    let name = env.new_string(key).map_err(|error| error.to_string())?;
    let body = env.new_string(value).map_err(|error| error.to_string())?;
    match env.call_static_method(
        "java/lang/System",
        "setProperty",
        "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
        &[(&name).into(), (&body).into()],
    ) {
        Ok(_) => {
            let _ = crate::handoff::take_exception(env);
            Ok(())
        }
        Err(_) => Err(take_throwable(env).0),
    }
}

/// `new URLClassLoader(new URL[]{ file:///… })`，逐个 jar 走 `File.toURI().toURL()`。
/// 不直接拼 `file://` 字符串：那条路会把路径里的 `%` 当转义解，实例名一旦带中文或空格
/// 就可能加载到别的文件，而报错只说「找不到类」。
#[cfg(target_os = "android")]
fn build_loader<'a>(
    env: &mut jni::JNIEnv<'a>,
    classpath: &[String],
) -> Result<jni::objects::JObject<'a>, String> {
    use jni::objects::JObject;

    let urls = env
        .new_object_array(classpath.len() as i32, "java/net/URL", JObject::null())
        .map_err(|error| format!("建 URL[] 失败：{error}"))?;
    // 每条 jar 借 3 个局部引用（File / URI / URL）。ART 的局部引用表是按需增长的链表，
    // 60 多个 jar 也就 200 来个；而 PushLocalFrame 在安卓上直接返回 ENOSYS，用不了。
    for (index, path) in classpath.iter().enumerate() {
        let text = env
            .new_string(path)
            .map_err(|error| format!("路径转字符串失败：{error}"))?;
        let file = env
            .new_object("java/io/File", "(Ljava/lang/String;)V", &[(&text).into()])
            .map_err(|error| format!("new File 失败：{error}"))?;
        let uri = env
            .call_method(&file, "toURI", "()Ljava/net/URI;", &[])
            .and_then(|value| value.l())
            .map_err(|error| format!("File.toURI 失败：{error}"))?;
        let url = env
            .call_method(&uri, "toURL", "()Ljava/net/URL;", &[])
            .and_then(|value| value.l())
            .map_err(|error| format!("URI.toURL 失败：{error}"))?;
        env.set_object_array_element(&urls, index as i32, &url)
            .map_err(|error| format!("写 URL[] 失败：{error}"))?;
    }
    // 用静态工厂而不是构造器：构造器在 Java 21+ 被标了 deprecated-for-removal，
    // newInstance 还稳。父加载器取默认的系统加载器（java.* 与 JDK 模块在那边）。
    // 返回描述符必须是 URLClassLoader 而不是 ClassLoader：这条工厂方法是协变返回，
    // libcore 与 JDK 都这么声明，写 ClassLoader 的话 ART 直接 NoSuchMethodError。
    let loader = env
        .call_static_method(
            "java/net/URLClassLoader",
            "newInstance",
            "([Ljava/net/URL;)Ljava/net/URLClassLoader;",
            &[(&urls).into()],
        )
        .and_then(|value| value.l())
        .map_err(|error| format!("URLClassLoader.newInstance 失败：{error}"))?;
    if loader.is_null() {
        let (chain, _) = take_throwable(env);
        return Err(if chain.is_empty() {
            "newInstance 返回 null".to_string()
        } else {
            chain
        });
    }
    Ok(loader)
}

#[cfg(target_os = "android")]
fn find_main<'a>(
    env: &mut jni::JNIEnv<'a>,
    class: &jni::objects::JObject<'_>,
) -> Result<jni::objects::JObject<'a>, String> {
    use jni::objects::JObject;

    // 要找的是 `main(String[])`，所以参数类型数组里放的是 **String[].class**，描述符写成
    // `[Ljava/lang/String;`（FindClass 认数组描述符）。放 String.class 的话 ART/JDK 都只会
    // 报 NoSuchMethodException: main(java.lang.String)，看着像游戏没有 main，其实是我们查错了。
    let args_class = env
        .find_class("[Ljava/lang/String;")
        .map_err(|error| format!("找不到 String[].class：{error}"))?;
    let params = env
        .new_object_array(1, "java/lang/Class", JObject::null())
        .map_err(|error| format!("建 Class[] 失败：{error}"))?;
    env.set_object_array_element(&params, 0, &args_class)
        .map_err(|error| format!("写 Class[] 失败：{error}"))?;
    let name = env
        .new_string("main")
        .map_err(|error| format!("方法名转字符串失败：{error}"))?;
    let method = env
        .call_method(
            class,
            "getMethod",
            "(Ljava/lang/String;[Ljava/lang/Class;)Ljava/lang/reflect/Method;",
            &[(&name).into(), (&params).into()],
        )
        .and_then(|value| value.l())
        .map_err(|_| take_throwable(env).0)?;
    if method.is_null() {
        let (chain, _) = take_throwable(env);
        return Err(if chain.is_empty() {
            "getMethod 返回 null".to_string()
        } else {
            chain
        });
    }
    Ok(method)
}

/// 取走挂着的异常，返回「cause 链」和「最深那一环的栈帧前 5 条」。
/// 反射调用套的是 InvocationTargetException，它的 toString 只有类名，真错在 cause 上；
/// LWJGL 的加载失败又要再多剥一层（ExceptionInInitializerError → UnsatisfiedLinkError）。
#[cfg(target_os = "android")]
fn take_throwable(env: &mut jni::JNIEnv) -> (String, String) {
    use jni::objects::JObject;

    let thrown = match env.exception_occurred() {
        Ok(value) => value,
        Err(_) => return (String::new(), String::new()),
    };
    if thrown.is_null() {
        let _ = env.exception_clear();
        return (String::new(), String::new());
    }
    let _ = env.exception_clear();
    let mut chain: Vec<String> = Vec::new();
    let mut frames = String::new();
    let mut cursor = JObject::from(thrown);
    for _ in 0..4 {
        chain.push(throwable_text(env, &cursor));
        let cause = env
            .call_method(&cursor, "getCause", "()Ljava/lang/Throwable;", &[])
            .and_then(|value| value.l())
            .unwrap_or_else(|_| JObject::null());
        let _ = env.exception_clear();
        if cause.is_null() {
            frames = throwable_frames(env, &cursor);
            break;
        }
        cursor = cause;
    }
    (chain.join(" ← "), frames)
}

#[cfg(target_os = "android")]
fn throwable_text(env: &mut jni::JNIEnv, throwable: &jni::objects::JObject) -> String {
    let value = env
        .call_method(throwable, "toString", "()Ljava/lang/String;", &[])
        .and_then(|value| value.l());
    let text = match value {
        Ok(obj) if !obj.is_null() => {
            let as_string: &jni::objects::JString = (&obj).into();
            env.get_string(as_string)
                .map(|value| value.to_string_lossy().to_string())
                .unwrap_or_default()
        }
        _ => String::new(),
    };
    let _ = env.exception_clear();
    text
}

/// 栈帧取最深那一环的前 5 条——`Caused by` 的头一帧才是该改代码的地方。
#[cfg(target_os = "android")]
fn throwable_frames(env: &mut jni::JNIEnv, throwable: &jni::objects::JObject) -> String {
    use jni::objects::JObjectArray;

    let array = match env
        .call_method(
            throwable,
            "getStackTrace",
            "()[Ljava/lang/StackTraceElement;",
            &[],
        )
        .and_then(|value| value.l())
    {
        Ok(value) => value,
        Err(_) => {
            let _ = env.exception_clear();
            return String::new();
        }
    };
    let array: &JObjectArray = (&array).into();
    let count = env.get_array_length(array).unwrap_or(0).min(5);
    let mut out = Vec::new();
    for index in 0..count {
        if let Ok(element) = env.get_object_array_element(array, index) {
            out.push(throwable_text(env, &element));
        }
    }
    let _ = env.exception_clear();
    out.join(" · ")
}

/// 随 APK 装的那两颗原生库（`liblwjgl.so` / `libSDL3.so`）从哪儿取。
///
/// 装一次路径变一次（`/data/app/~~随机=com.aurora.launcher-随机/…`），从包名拼不出来；最稳的
/// 事实是 `libaurora_launcher_lib.so` 一定已经映射进本进程，于是从 `/proc/self/maps` 读它的路径。
/// 但 AGP 8 默认 `extractNativeLibs=false`——包里 `.so` 是 STORED 的，maps 里写的是
/// `<base.apk>!/lib/<abi>/xxx.so`，`/data/app/…/lib/arm64` 下只有指向这个内嵌路径的符号链接，
/// 而 `!/` 只有 linker 认识，`Path::is_file()` 对它恒为 false。真机上 LWJGL 报
/// `liblwjgl.so not found in org.lwjgl.librarypath=…` 就是这么来的：复制那一步静默没做。
/// 所以这种形态要回到 APK 这份 zip 里把 `.so` 解出来。
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
enum BundledSource {
    /// 传统形态（`extractNativeLibs=true`）：真目录，直接复制。
    Dir(std::path::PathBuf),
    /// 库还在 APK 里：按 zip 条目 `lib/<abi_dir>/<name>` 解出来。
    Apk {
        path: std::path::PathBuf,
        abi_dir: String,
    },
}

impl BundledSource {
    /// 写进日志的来路，一句话说清「从哪个文件的哪个目录取的」。
    fn label(&self) -> String {
        match self {
            BundledSource::Dir(dir) => dir.display().to_string(),
            BundledSource::Apk { path, abi_dir } => format!("{}!/{abi_dir}", path.display()),
        }
    }
}

/// 取 maps 一行的路径字段。格式是 `起-止 权限 偏移 设备 inode 路径`，路径本身可能含空格，
/// 所以按前五个字段切、剩下的整段当路径；文件被换掉过（覆盖安装后老进程还在跑）会多一个
/// ` (deleted)` 尾巴。匿名映射没有第六段，返回 None。
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn map_path(line: &str) -> Option<&str> {
    let rest = line.splitn(6, char::is_whitespace).nth(5)?;
    let rest = rest.trim().trim_end_matches(" (deleted)").trim_end();
    (!rest.is_empty() && rest.starts_with('/')).then_some(rest)
}

/// 本进程自己的 `.so` 在 maps 里的映射路径。`read_to_string` 会因为一个非 UTF-8 字节整体失败，
/// `/proc` 又什么都可能混进来，所以按字节读再 lossy；读不到就把 OS 错误原样带出去，不再静默 None。
#[cfg(target_os = "android")]
fn self_maps() -> Result<String, String> {
    use std::io::Read;
    let mut file =
        std::fs::File::open("/proc/self/maps").map_err(|e| format!("打开 /proc/self/maps 失败：{e}"))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|e| format!("读 /proc/self/maps 失败：{e}"))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// 把上一轮 HotSpot 写的 `hs_err_pid*.log` 逐行转进 logcat，读完删掉。
///
/// 为什么走这条路：release 包不可调试（`run-as` 直接报 `package not debuggable`），adb 也进不了
/// `/data/user/0/…`，而进程是 signal 11 死的——我们自己那行代码不会再有机会执行。HotSpot 那份报告
/// 是当场唯一能把「signal 11」落到具体哪颗 `.so` 哪个符号的证据：libsigchain 自己打出来的两条栈
/// 只给到 `#03 pc 00286f2c (+0)`，帧落在它认不出的映射里，连库名都没有。
/// 头 160 行覆盖 `# Problematic frame` 到 `Native frames:` 整段；剩下的只在出现帧行时补打，
/// 免得几百行 `Memory:`/`VM Arguments` 把 logcat 冲掉。
#[cfg(target_os = "android")]
fn dump_crash_reports(dir: &str) {
    let mut found: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = match path.file_name().and_then(|n| n.to_str()) {
                Some(name) => name.to_string(),
                None => continue,
            };
            if name.starts_with("hs_err_pid") && name.ends_with(".log") {
                found.push(path);
            }
        }
    }
    if found.is_empty() {
        println!("[aurora-boot] 崩溃报告：{dir} 下没有 hs_err_pid*.log（上一轮没崩，或 HotSpot 的处理器没跑）");
        return;
    }
    found.sort();
    for path in found {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        println!(
            "[aurora-boot] 崩溃报告 {}：{} B / {} 行",
            path.display(),
            text.len(),
            text.lines().count()
        );
        for line in text.lines().take(160) {
            println!("[aurora-boot] hs_err| {line}");
        }
        for line in text.lines().skip(160) {
            let frame = line.starts_with("V ")
                || line.starts_with("C ")
                || line.starts_with("j ")
                || line.starts_with("J ")
                || line.contains("Native frames")
                || line.contains("Problematic");
            if frame {
                println!("[aurora-boot] hs_err+ {line}");
            }
        }
        let _ = std::fs::remove_file(&path);
    }
}

/// 起 JVM 之前把十颗库逐个 dlopen 一遍。成功返回一句可以写进日志的结论，失败返回的就是要显示给
/// 用户的那句话——「包不完整：缺 libshaderc.so」，带 linker 原话。
///
/// 为什么值得自己先 dlopen 一次：MC 那边七个 loader 有六个致命，缺库的现场是一份只有
/// `Failed to locate library: libopenal.so` 的 crash report，看不出是我们没给还是给了但 linker 不收。
/// 而 `open_lib` 走的是绝对路径，linker 会顺带把传递依赖一起解析——但只解析「已经在内存里或
/// 在命名空间搜索路径上」的那些，所以「libfreetype 在但 libpng16 没落位」这种也算在这一步里
/// 露出来，代价是要先把包内的依赖顺序自己解决（见下）。
///
/// 拿到的句柄故意不 dlclose：这些库 JVM 起来之后本来就要用，同一个进程里同一颗再开一次是
/// refcount +1；反过来若真去 close，反而可能把已经映射的符号表拆了。
#[cfg(target_os = "android")]
fn preflight_native_libs(natives_dir: &str) -> Result<String, String> {
    let dir = std::path::Path::new(natives_dir);
    // 先把整包过一遍，让被依赖的那颗先进全局组。bionic 解析 DT_NEEDED 时只看命名空间的
    // 搜索路径和「已经装上的库」，不会去看调用方那颗 `.so` 旁边的目录，所以真机上第一轮
    // 报的就是 `libopenal.so … library "libc++_shared.so" not found`——两颗明明在同一目录。
    // 依赖图不硬编码（各 ABI 的包内容会变），改成不动点迭代：一轮装不进的，下一轮可能就进了。
    let mut pending: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("读不了 {natives_dir}：{e}"))?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.contains(".so")))
        .collect();
    pending.sort();
    let mut loaded = 0usize;
    let mut errs: Vec<(String, String)> = Vec::new();
    loop {
        let mut still = Vec::new();
        let mut progress = false;
        for path in pending.drain(..) {
            match crate::android_runtime::open_lib(&path) {
                Ok(_) => {
                    loaded += 1;
                    progress = true;
                }
                Err(detail) => {
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("?")
                        .to_string();
                    errs.push((name, detail));
                    still.push(path);
                }
            }
        }
        pending = still;
        if pending.is_empty() || !progress {
            break;
        }
    }
    let mut sizes = Vec::new();
    for name in crate::launch::ANDROID_NATIVE_PRECHECK {
        // SDL 那颗按 soname 验，不拼实例目录：它只随 APK 装在 nativeLibraryDir，由
        // `SDLActivity` 用 `System.loadLibrary` 装上，LWJGL 那边也必须落到同一份实例上
        // （理由见 `launch.rs` 里 `LWJGL_LIB_PROPS` 的注释）。这里能按名字 dlopen 到，
        // 就说明本进程命名空间的搜索路径里有它，MC 那条 `loadNativeFromSystem("libSDL3.so")`
        // 走的是同一条路。
        let by_name = *name == "libSDL3.so";
        let path = if by_name {
            std::path::PathBuf::from(name)
        } else {
            dir.join(name)
        };
        if !by_name && !path.is_file() {
            return Err(format!("包不完整：缺 {name}（{natives_dir} 里没有这颗）"));
        }
        if let Err(detail) = crate::android_runtime::open_lib(&path) {
            // 报最后一轮的错：第一轮那条常常只是「依赖还没进全局组」，最后一轮才是真根因。
            let root = errs
                .iter()
                .rev()
                .find(|(n, _)| n == name)
                .map(|(_, d)| d.clone())
                .unwrap_or(detail);
            return Err(format!("包不完整：{name} 加载失败（{root}）"));
        }
        sizes.push(format!(
            "{name} {}",
            if by_name {
                "按名命中".to_string()
            } else {
                path.metadata().map(|m| m.len()).unwrap_or(0).to_string()
            }
        ));
    }
    Ok(format!(
        "原生层装入 {loaded} 颗、十颗致命库可加载：{}",
        sizes.join(" ")
    ))
}

/// 从 maps 里列出随包原生库的可能来路，按可信度排序，交给调用方逐个试。
///
/// maps 里这一行的写法不止一种：linker 认 `!/lib/<abi>/xxx.so`，但内核打的是 fd 对应的文件，
/// 这台 HyperOS 只给裸 `/data/app/~~…/base.apk`。裸形态下没法从路径区分是哪一颗 `.so`，
/// 所以只能按「本进程的包名」排优先级——maps 里第一条 `.apk` 很可能是 WebView 的包。
#[cfg(target_os = "android")]
fn bundled_sources() -> Result<Vec<BundledSource>, String> {
    let maps = self_maps()?;
    let lines = maps.lines().count();
    let pkg = process_package();
    let mut ours: Vec<BundledSource> = Vec::new();
    let mut others: Vec<BundledSource> = Vec::new();
    let mut sample = String::new();
    for line in maps.lines() {
        // 一条都没认出来时，真机上最想知道的就是我们那颗到底怎么写在 maps 里。
        if sample.is_empty() && line.contains("aurora") {
            sample = line.trim().chars().take(180).collect();
        }
        let Some(path) = map_path(line) else { continue };
        let (apk, entry) = match path.split_once("!/") {
            Some((apk, entry)) => (apk, Some(entry)),
            // extractNativeLibs=true 的老形态：maps 里就是真目录下的 `.so`，直接拿它的父目录。
            None if path.ends_with(".so") && path.contains("aurora_launcher_lib") => {
                let dir = std::path::Path::new(path)
                    .parent()
                    .filter(|p| p.file_name().is_some())
                    .map(|p| BundledSource::Dir(p.to_path_buf()));
                match dir {
                    Some(source) => push_candidate(source, &pkg, &mut ours, &mut others),
                    None => continue,
                };
                continue;
            }
            None if path.ends_with(".apk") && path.starts_with("/data/app/") => (path, None),
            _ => continue,
        };
        let source = match entry {
            Some(entry) => apk_source(apk, entry),
            None => Some(BundledSource::Apk {
                path: std::path::PathBuf::from(apk),
                abi_dir: abi_dir_for_this_process().to_string(),
            }),
        };
        if let Some(source) = source {
            push_candidate(source, &pkg, &mut ours, &mut others);
        }
    }
    let mut out = std::mem::take(&mut ours);
    out.append(&mut others);
    out.truncate(4);
    if out.is_empty() {
        return Err(format!(
            "{lines} 行 maps 里既没有 `!/lib/…` 内嵌映射，也没有 /data/app 下的 .apk 映射（样例「{}」）",
            if sample.is_empty() { "无" } else { sample.as_str() }
        ));
    }
    Ok(out)
}

/// 按「本包优先、其余兜底」把一条来路放进对应桶，同一条只留一次。
#[cfg(target_os = "android")]
fn push_candidate(
    source: BundledSource,
    pkg: &str,
    ours: &mut Vec<BundledSource>,
    others: &mut Vec<BundledSource>,
) {
    let label = source.label();
    // 本进程那颗的映射一定来自本包目录；包名对得上的排前面，其余留作兜底。
    let ours_hit = label.contains("aurora_launcher_lib") || (!pkg.is_empty() && label.contains(pkg));
    let bucket = if ours_hit { ours } else { others };
    if !bucket.iter().any(|seen| seen.label() == label) {
        bucket.push(source);
    }
}

/// 本进程包名，用来在 maps 的裸 `base.apk` 里认出我们自己那份。带 `:service` 后缀的进程名要切掉。
#[cfg(target_os = "android")]
fn process_package() -> String {
    let raw = match std::fs::read("/proc/self/cmdline") {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => return String::new(),
    };
    raw.split('\0')
        .next()
        .unwrap_or_default()
        .split(':')
        .next()
        .unwrap_or_default()
        .to_string()
}

/// 这一档 APK 用的原生库目录名，跟指针宽度一致（32 位那条线是 armeabi-v7a）。APK 里读 `!/lib/…`
/// 和 JNA aar 里的 `jni/…` 用的是同一套 ABI 名，所以预取那步在主机上也要能编，不加 cfg。
pub(crate) fn abi_dir_for_this_process() -> &'static str {
    if cfg!(target_pointer_width = "64") {
        "arm64-v8a"
    } else {
        "armeabi-v7a"
    }
}

/// `base.apk` + `lib/arm64-v8a/xxx.so` 这样一段内嵌路径拆成 APK 与 ABI 目录。条目不是
/// `lib/<abi>/` 形态（比如 resources.arsc 那种直接映射）就不算来路。
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn apk_source(apk: &str, entry: &str) -> Option<BundledSource> {
    let mut parts = entry.split('/');
    if parts.next() != Some("lib") {
        return None;
    }
    let abi_dir = parts.next().filter(|abi| !abi.is_empty() && parts.next().is_some())?;
    Some(BundledSource::Apk {
        path: std::path::PathBuf::from(apk),
        abi_dir: abi_dir.to_string(),
    })
}

/// 把随 APK 装的原生库放进 natives 目录。源里没有这一颗返回 `Ok(None)`（那一档没编，不是错误）；
/// 大小一致就不重写，避免每次启动都刷一遍。
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn install_bundled_library(
    source: &BundledSource,
    natives_dir: &std::path::Path,
    name: &str,
) -> Result<Option<String>, String> {
    std::fs::create_dir_all(natives_dir).map_err(|e| format!("创建 natives 目录失败：{e}"))?;
    let dst = natives_dir.join(name);
    match source {
        BundledSource::Dir(dir) => {
            let src = dir.join(name);
            if !src.is_file() {
                return Ok(None);
            }
            let len = std::fs::metadata(&src).map_err(|e| e.to_string())?.len();
            if std::fs::metadata(&dst).map(|m| m.len() == len).unwrap_or(false) {
                return Ok(Some(dst.display().to_string()));
            }
            std::fs::copy(&src, &dst).map_err(|e| format!("复制 {name} 失败：{e}"))?;
            Ok(Some(dst.display().to_string()))
        }
        BundledSource::Apk { path, abi_dir } => {
            let file = std::fs::File::open(path)
                .map_err(|e| format!("打开 APK {} 失败：{e}", path.display()))?;
            let mut archive =
                zip::ZipArchive::new(file).map_err(|e| format!("APK 读成 zip 失败：{e}"))?;
            let entry = format!("lib/{abi_dir}/{name}");
            let mut src = match archive.by_name(&entry) {
                Ok(item) => item,
                Err(zip::result::ZipError::FileNotFound) => return Ok(None),
                Err(error) => return Err(format!("读 {entry} 失败：{error}")),
            };
            let len = src.size();
            if std::fs::metadata(&dst).map(|m| m.len() == len).unwrap_or(false) {
                return Ok(Some(dst.display().to_string()));
            }
            let mut out = std::fs::File::create(&dst)
                .map_err(|e| format!("建 {} 失败：{e}", dst.display()))?;
            std::io::copy(&mut src, &mut out).map_err(|e| format!("解出 {name} 失败：{e}"))?;
            Ok(Some(dst.display().to_string()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{apk_source, install_bundled_library, map_path, BundledSource};
    use std::fs;
    use std::io::Write;
    use std::path::Path;

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("aurora-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("建临时目录");
        dir
    }

    #[test]
    fn bundled_library_lands_in_natives_and_refreshes_when_size_differs() {
        let root = temp("bundled");
        let lib = root.join("lib");
        let natives = root.join("natives").join("26.4.1");
        fs::create_dir_all(&lib).unwrap();
        fs::write(lib.join("liblwjgl.so"), b"ELF").unwrap();
        let source = BundledSource::Dir(lib.clone());

        let dst = install_bundled_library(&source, &natives, "liblwjgl.so")
            .unwrap()
            .expect("源在就该给出落点");
        assert!(Path::new(&dst).is_file());
        assert!(dst.ends_with("liblwjgl.so"));
        // 换过一颗之后必须重刷，不能让旧的那颗留在机上继续顶着头一项搜索路径。
        fs::write(lib.join("liblwjgl.so"), b"ELF-longer").unwrap();
        install_bundled_library(&source, &natives, "liblwjgl.so").unwrap();
        assert_eq!(fs::read(&dst).unwrap(), b"ELF-longer");
        // 这一档没编时是 None，不是错误。
        assert!(install_bundled_library(&source, &natives, "libSDL3.so")
            .unwrap()
            .is_none());
        let _ = fs::remove_dir_all(&root);
    }

    /// `extractNativeLibs=false` 的形态：库只在 APK 这份 zip 里，`lib/<abi>/` 下是死链。
    /// 真机走的就是这一条，所以它必须自己能把 `.so` 解出来。
    #[test]
    fn bundled_library_is_unpacked_from_the_apk_when_not_extracted() {
        let root = temp("bundled-apk");
        let apk = root.join("base.apk");
        let natives = root.join("natives").join("26.4.1");
        {
            let mut zip = zip::ZipWriter::new(fs::File::create(&apk).unwrap());
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            for (name, body) in [
                ("lib/arm64-v8a/liblwjgl.so", b"ELF-lwjgl".as_slice()),
                ("lib/arm64-v8a/libSDL3.so", b"ELF-sdl".as_slice()),
                ("lib/armeabi-v7a/liblwjgl.so", b"ELF-v7".as_slice()),
            ] {
                zip.start_file(name, options).unwrap();
                zip.write_all(body).unwrap();
            }
            zip.finish().unwrap();
        }
        let source = BundledSource::Apk {
            path: apk.clone(),
            abi_dir: "arm64-v8a".to_string(),
        };
        let dst = install_bundled_library(&source, &natives, "liblwjgl.so")
            .unwrap()
            .expect("APK 里有就该解出来");
        assert_eq!(fs::read(&dst).unwrap(), b"ELF-lwjgl");
        assert!(install_bundled_library(&source, &natives, "libSDL3.so")
            .unwrap()
            .is_some());
        // 只有别的 ABI 有这颗时仍然是 None，不是错误。
        assert!(install_bundled_library(
            &BundledSource::Apk {
                path: apk,
                abi_dir: "x86_64".to_string(),
            },
            &natives,
            "liblwjgl.so"
        )
        .unwrap()
        .is_none());
        let _ = fs::remove_dir_all(&root);
    }

    /// maps 那一行的路径字段不能按「最后一个空白段」取：` (deleted)` 会把尾巴换成
    /// `deleted)`，含空格的路径会被切两半，这两种写法真机都出现过。
    #[test]
    fn map_path_takes_the_sixth_field_whole() {
        let apk = "/data/app/~~n8QfQ=com.aurora.launcher-Ka9x=/base.apk";
        assert_eq!(
            map_path(&format!(
                "7800000000-7800100000 r--p 00000000 fe:12 12345 {apk}!/lib/arm64-v8a/libaurora_launcher_lib.so"
            )),
            Some(&format!("{apk}!/lib/arm64-v8a/libaurora_launcher_lib.so")[..])
        );
        // 覆盖安装之后老映射带 (deleted)。
        assert_eq!(
            map_path(&format!(
                "7800000000-7800100000 r--p 00000000 fe:12 12345 {apk}!/lib/arm64-v8a/libaurora_launcher_lib.so (deleted)"
            )),
            Some(&format!("{apk}!/lib/arm64-v8a/libaurora_launcher_lib.so")[..])
        );
        // 匿名映射没有路径段，别把 inode 当成路径。
        assert_eq!(map_path("7800000000-7800100000 ---p 00000000 fe:12 12345"), None);
        assert_eq!(
            map_path("7c00000000-7c00100000 r-xp 00000000 fe:12 9 /data/app/x-y/lib/arm64/libaurora_launcher_lib.so"),
            Some("/data/app/x-y/lib/arm64/libaurora_launcher_lib.so")
        );
    }

    /// 内嵌条目只有 `lib/<abi>/<name>` 这一种形态算来路，`resources.arsc` 那种直接映射不算。
    #[test]
    fn apk_source_needs_a_lib_shaped_entry() {
        let source = apk_source("/data/app/x/base.apk", "lib/arm64-v8a/libaurora_launcher_lib.so")
            .expect("lib/<abi>/<name> 是来路");
        assert_eq!(source.label(), "/data/app/x/base.apk!/arm64-v8a");
        assert!(apk_source("/data/app/x/base.apk", "resources.arsc").is_none());
        assert!(apk_source("/data/app/x/base.apk", "lib/libaurora_launcher_lib.so").is_none());
    }
}
