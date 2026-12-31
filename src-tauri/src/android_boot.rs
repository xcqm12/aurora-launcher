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
    println!("[aurora-boot] Surface 线程结论：{text}");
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
    // JVM 只能有一个：自检起过就直接复用，没起过就在这条线程建好，
    // Surface 线程只负责 attach 之后跑 Java。
    let vm = match crate::android_runtime::ensure_jvm(&java_home, &[]) {
        Ok(vm) => vm,
        Err(error) => {
            out.stage = "JVM".into();
            out.message = error;
            return out;
        }
    };
    out.running_java = crate::android_runtime::property(vm, "java.version");
    if let Err(error) = crate::launch::unpack_android_natives(&plan, &|_| {}) {
        out.detail = format!("{} natives 解压失败：{error}", out.detail);
    }
    // LWJGL 核心那颗 `liblwjgl.so` 与 SDL 那颗 `libSDL3.so` 都是我们自己从上游源码为 bionic
    // 编的（LWJGL 3.4.3 是 BSD-3-Clause、SDL 3.4.x 是 zlib-LICENSE，两者都与 MIT 线兼容；
    // 编法与哈希见 `scripts/lwjgl-core-pack.sh`），随 APK 一起装。LWJGL 找它们只看
    // `org.lwjgl.librarypath` 和 `java.library.path`，这两条的头一项都是 natives 目录，
    // 所以复制进 natives 目录就命中——真机原样报的是 `Failed to locate library: liblwjgl.so`，
    // 栈顶在 `org.lwjgl.system.Library.loadSystem`。放在 natives 解压之后：解压会往同一个目录
    // 写同名文件，我们这颗要压它一头。armv7 目前没有 libSDL3.so，那一条只会写成「没有」。
    if let Some(dir) = own_native_dir() {
        for name in ["liblwjgl.so", "libSDL3.so"] {
            match install_bundled_library(&dir, std::path::Path::new(&plan.natives_dir), name) {
                Ok(Some(path)) => out.detail = format!("{} 已放好 {path}", out.detail),
                Ok(None) => out.detail = format!(
                    "{} APK 的 native 目录 {} 里没有 {name}",
                    out.detail,
                    dir.display()
                ),
                Err(error) => out.detail = format!("{} {error}", out.detail),
            }
        }
    }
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
        "已排队：classpath {} 条（缺 {} 个库）、游戏参数 {} 个、mainClass {}{}{}。Surface 就绪后自动执行，分阶段结论几秒后写进这个实例的日志。",
        classpath.len(),
        plan.missing.len(),
        args.len(),
        main_class,
        java_note,
        renderer_note
    );
    match crate::android_gl::boot_on_surface(move || {
        let text = boot_body(vm, &classpath, &main_class, &args, &sys_props);
        set_result(&text, result_path.as_deref());
        text
    }) {
        Ok(text) => {
            out.ok = true;
            out.detail = format!("{} {text}", out.detail);
        }
        Err(error) => {
            out.stage = "Surface".into();
            out.message = format!("起不来 Surface 页：{error}");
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

/// APK 解出来的 native 库目录。装一次变一次（`/data/app/~~随机=com.aurora.launcher-随机/lib/arm64`），
/// 从包名拼不出来；最稳的事实是 `libaurora_launcher_lib.so` 一定已经映射进本进程，
/// 于是从 `/proc/self/maps` 读它所在的那个目录，省掉一次 JNI 往返。
#[cfg(target_os = "android")]
fn own_native_dir() -> Option<std::path::PathBuf> {
    let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
    maps.lines().find_map(|line| {
        let path = line.split_whitespace().last()?;
        path.ends_with("/libaurora_launcher_lib.so")
            .then(|| std::path::Path::new(path).parent().map(std::path::Path::to_path_buf))?
    })
}

/// 把随 APK 装的原生库复制进 natives 目录。源不在返回 `Ok(None)`（那一档没编，不是错误）；
/// 大小一致就不重写，避免每次启动都刷一遍。
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn install_bundled_library(
    lib_dir: &std::path::Path,
    natives_dir: &std::path::Path,
    name: &str,
) -> Result<Option<String>, String> {
    let src = lib_dir.join(name);
    if !src.is_file() {
        return Ok(None);
    }
    std::fs::create_dir_all(natives_dir).map_err(|e| format!("创建 natives 目录失败：{e}"))?;
    let dst = natives_dir.join(name);
    let len = std::fs::metadata(&src).map_err(|e| e.to_string())?.len();
    if std::fs::metadata(&dst).map(|m| m.len() == len).unwrap_or(false) {
        return Ok(Some(dst.display().to_string()));
    }
    std::fs::copy(&src, &dst).map_err(|e| format!("复制 {name} 失败：{e}"))?;
    Ok(Some(dst.display().to_string()))
}

#[cfg(test)]
mod tests {
    use super::install_bundled_library;
    use std::fs;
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

        let dst = install_bundled_library(&lib, &natives, "liblwjgl.so")
            .unwrap()
            .expect("源在就该给出落点");
        assert!(Path::new(&dst).is_file());
        assert!(dst.ends_with("liblwjgl.so"));
        // 换过一颗之后必须重刷，不能让旧的那颗留在机上继续顶着头一项搜索路径。
        fs::write(lib.join("liblwjgl.so"), b"ELF-longer").unwrap();
        install_bundled_library(&lib, &natives, "liblwjgl.so").unwrap();
        assert_eq!(fs::read(&dst).unwrap(), b"ELF-longer");
        // 这一档没编时是 None，不是错误。
        assert!(install_bundled_library(&lib, &natives, "libSDL3.so")
            .unwrap()
            .is_none());
        let _ = fs::remove_dir_all(&root);
    }
}
