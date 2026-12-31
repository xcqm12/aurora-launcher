//! 手机端进程内渲染的第一块砖：Kotlin 的 `Surface` → `ANativeWindow` → Rust 自己建 EGL 上下文画帧。
//!
//! 为什么不用 `GLSurfaceView`：它的渲染线程归框架管，而 Minecraft 的 LWJGL 后端要自己
//! 持有 EGLDisplay / EGLContext，上下文还必须和 `eglMakeCurrent` 同线程绑定。所以这里从
//! 一开始就是「Surface 交给 native，native 自己开线程」的形状，跑通一帧之后要换的只是
//! 把 `glClear` 变成真游戏的命令流。
//!
//! 图形部分只依赖 NDK 里现成的 `libEGL` / `libGLESv2` / `libandroid`，不需要任何权限，
//! 也不额外链 `libGLESv3`：GLES 3 才有的入口点一律用 `eglGetProcAddress` 现取，
//! 这样 GLES 2.0-only 的机器（系统里没有 libGLESv3.so）也不会连库都装不上。

/// EGL / GLES 的裸符号。手写声明而不是拉 `khronos-egl` + `gl` crate：
/// 离线构建里多一个依赖就多一次解析风险，而这里用到的只有十几个函数。
#[cfg(target_os = "android")]
mod ffi {
    use std::ffi::c_void;

    pub type EGLDisplay = *mut c_void;
    pub type EGLConfig = *mut c_void;
    pub type EGLSurface = *mut c_void;
    pub type EGLContext = *mut c_void;
    pub type EGLBoolean = u32;
    pub type EGLint = i32;
    pub type GLenum = u32;

    pub const EGL_NONE: i32 = 0x3038;
    // 这四个不是按「红绿蓝透明」排的，是按 Khronos 的号码排的：ALPHA 最小，RED 最大。
    // 凭印象写成 3021/3022/3023/3024 顺下去，等于把红通道当成 alpha 提要求——驱动不会报
    // 「你要的红色太多」，只会在整张属性表里撞见不认识的 token 时回 EGL_BAD_ATTRIBUTE。
    // 值全部对过 NDK 26.1 的 `sysroot/usr/include/EGL/egl.h`，改动请跑
    // `bash /c/aurora-android/check-egl-tokens.sh`。
    pub const EGL_ALPHA_SIZE: i32 = 0x3021;
    pub const EGL_BLUE_SIZE: i32 = 0x3022;
    pub const EGL_GREEN_SIZE: i32 = 0x3023;
    pub const EGL_RED_SIZE: i32 = 0x3024;
    pub const EGL_DEPTH_SIZE: i32 = 0x3025;
    pub const EGL_STENCIL_SIZE: i32 = 0x3026;
    pub const EGL_SURFACE_TYPE: i32 = 0x3033;
    pub const EGL_WINDOW_BIT: i32 = 0x0004;
    pub const EGL_RENDERABLE_TYPE: i32 = 0x3040;
    pub const EGL_OPENGL_ES3_BIT: i32 = 0x0040;
    /// 是 `0x0004` 不是 `0x0020`（那是 `EGL_SWAP_BEHAVIOR_PRESERVED_BIT`）。写错的后果不是
    /// 编译不过，而是这台 PowerVR 上四档候选齐刷刷 `EGL_BAD_ATTRIBUTE`——看不出是驱动不支持
    /// 还是我们自己填错了 token。
    pub const EGL_OPENGL_ES2_BIT: i32 = 0x0004;
    pub const EGL_CONTEXT_CLIENT_VERSION: i32 = 0x3098;
    pub const EGL_OPENGL_ES_API: i32 = 0x30A0;
    pub const EGL_WIDTH: i32 = 0x3057;
    pub const EGL_HEIGHT: i32 = 0x3056;
    pub const EGL_NO_CONTEXT: EGLContext = std::ptr::null_mut();
    /// `eglGetDisplay` 失败时返回的是 EGL_NO_DISPLAY，即全 1 指针而不是 null。
    pub const EGL_NO_DISPLAY: EGLDisplay = -1_isize as *mut c_void;

    pub const GL_COLOR_BUFFER_BIT: GLenum = 0x0000_4000;
    pub const GL_VERSION: GLenum = 0x1F02;
    pub const GL_RENDERER: GLenum = 0x1F01;
    pub const GL_EXTENSIONS: GLenum = 0x1F03;
    /// GLES 3 起扩展列表只能按索引取，数量问这个。写成 0x82F7 也能编过、链过，
    /// 真机上只会安静地返回 0 个扩展，看起来像「这台机器不支持」，分不出来。
    pub const GL_NUM_EXTENSIONS: GLenum = 0x821D;
    pub const GL_NO_ERROR: GLenum = 0;

    #[link(name = "EGL")]
    extern "C" {
        pub fn eglGetDisplay(native_display_type: *mut c_void) -> EGLDisplay;
        pub fn eglInitialize(dpy: EGLDisplay, major: *mut EGLint, minor: *mut EGLint) -> EGLBoolean;
        pub fn eglTerminate(dpy: EGLDisplay) -> EGLBoolean;
        pub fn eglBindAPI(api: EGLint) -> EGLBoolean;
        pub fn eglChooseConfig(
            dpy: EGLDisplay,
            attrib_list: *const EGLint,
            configs: *mut EGLConfig,
            config_size: EGLint,
            num_config: *mut EGLint,
        ) -> EGLBoolean;
        pub fn eglCreateContext(
            dpy: EGLDisplay,
            config: EGLConfig,
            share_context: EGLContext,
            attrib_list: *const EGLint,
        ) -> EGLContext;
        pub fn eglDestroyContext(dpy: EGLDisplay, ctx: EGLContext) -> EGLBoolean;
        pub fn eglCreateWindowSurface(
            dpy: EGLDisplay,
            config: EGLConfig,
            win: *mut c_void,
            attrib_list: *const EGLint,
        ) -> EGLSurface;
        pub fn eglDestroySurface(dpy: EGLDisplay, surface: EGLSurface) -> EGLBoolean;
        pub fn eglMakeCurrent(
            dpy: EGLDisplay,
            draw: EGLSurface,
            read: EGLSurface,
            ctx: EGLContext,
        ) -> EGLBoolean;
        pub fn eglSwapBuffers(dpy: EGLDisplay, surface: EGLSurface) -> EGLBoolean;
        pub fn eglQuerySurface(
            dpy: EGLDisplay,
            surface: EGLSurface,
            attribute: EGLint,
            value: *mut EGLint,
        ) -> EGLBoolean;
        pub fn eglGetError() -> EGLint;
        /// GLES 3 的入口点（`glGetStringi` 等）只能这样拿，见下面的 `gl_get_stringi`。
        pub fn eglGetProcAddress(procname: *const i8) -> *mut c_void;
    }

    /// `const GLubyte *glGetStringi(GLenum name, GLuint index)`，`GLES3/gl3.h` 里的原型。
    pub type GlGetStringi = unsafe extern "C" fn(name: GLenum, index: u32) -> *const u8;

    #[link(name = "GLESv2")]
    extern "C" {
        pub fn glClearColor(red: f32, green: f32, blue: f32, alpha: f32);
        pub fn glClear(mask: GLenum);
        pub fn glViewport(x: i32, y: i32, width: i32, height: i32);
        pub fn glGetString(name: GLenum) -> *const u8;
        pub fn glGetIntegerv(pname: GLenum, data: *mut i32);
        pub fn glGetError() -> GLenum;
        pub fn glFinish();
    }

    #[link(name = "android")]
    extern "C" {
        /// 驼峰不是笔误：`android/native_window_jni.h` 里就叫 `ANativeWindow_fromSurface`。
        /// 写成下划线版本照样链接得过（NDK stub 里有的话）或至少编译得过，但真机上
        /// `System.loadLibrary` 会直接 `cannot locate symbol` —— 整个启动器一个字节都起不来。
        pub fn ANativeWindow_fromSurface(env: *mut c_void, surface: *mut c_void) -> *mut c_void;
        pub fn ANativeWindow_release(window: *mut c_void);
    }
}

#[cfg(target_os = "android")]
use std::ffi::c_void;
#[cfg(target_os = "android")]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(target_os = "android")]
use std::sync::{Arc, Mutex};

/// 渲染线程退出（含提前失败）都要放掉窗口，交给 Drop 兜住。
#[cfg(target_os = "android")]
struct Window(*mut c_void);

#[cfg(target_os = "android")]
unsafe impl Send for Window {}

#[cfg(target_os = "android")]
impl Drop for Window {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { ffi::ANativeWindow_release(self.0) };
        }
    }
}

/// 当前那次探测的停止位；`surfaceDestroyed` 只置位，不越线程去动 EGL。
#[cfg(target_os = "android")]
static STOP: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);

/// 最近一次探测的结论。前端用命令读回来显示，出问题时不必去翻 logcat。
#[cfg(target_os = "android")]
static REPORT: Mutex<String> = Mutex::new(String::new());

/// 排在「Surface 已就绪、EGL 已 current」那条线程上跑的活儿（进程内启动游戏）。
/// 游戏必须在这条线程上调 `eglMakeCurrent` 之后启动，所以队列只有渲染线程自己取。
#[cfg(target_os = "android")]
static PENDING: Mutex<Option<Box<dyn FnOnce() -> String + Send>>> = Mutex::new(None);

#[cfg(target_os = "android")]
fn pending_job() -> Option<Box<dyn FnOnce() -> String + Send>> {
    PENDING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take()
}

#[cfg(target_os = "android")]
fn clear_pending() {
    *PENDING.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
}

#[cfg(target_os = "android")]
fn set_report(text: String) {
    let mut slot = REPORT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    *slot = text;
}

#[cfg(target_os = "android")]
fn stop_current() {
    let previous = STOP.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
    if let Some(stop) = previous {
        stop.store(true, Ordering::SeqCst);
    }
}

/// 把 GL 返回的以 0 结尾指针变成 String；NULL 和空串都算「没拿到」，不能当成「拿到了 0 个」。
#[cfg(target_os = "android")]
fn gl_cstr(ptr: *const u8) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let mut len = 0usize;
    while unsafe { *ptr.add(len) } != 0 {
        len += 1;
    }
    if len == 0 {
        return None;
    }
    Some(String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(ptr, len) }).into_owned())
}

/// 把 `glGetString` 的以 0 结尾的字节串读成 String。
#[cfg(target_os = "android")]
fn gl_text(name: ffi::GLenum) -> String {
    gl_cstr(unsafe { ffi::glGetString(name) }).unwrap_or_else(|| "—".into())
}

/// GL 的错误位是粘性的：探测里任何一次无效枚举都会一直回给后面的判断，读完才干净。
#[cfg(target_os = "android")]
fn drain_gl_errors() -> usize {
    let mut bad = 0usize;
    loop {
        if unsafe { ffi::glGetError() } == ffi::GL_NO_ERROR {
            return bad;
        }
        bad += 1;
        // 个别驱动在上下文坏掉后会永远回 GL_INVALID_OPERATION，别把探测线程卡死在这。
        if bad >= 16 {
            return bad;
        }
    }
}

/// GLES 3 的 `glGetStringi` 入口点，取不到就返回 None（GLES 2 上下文或驱动没实现）。
///
/// 为什么不直接 extern 链过来：NDK stub 里 `glGetStringi` 只在 `libGLESv3.so`，而系统里有没有
/// 这个库取决于 GPU 支不支持 GLES 3.0——写死一条 DT_NEEDED，在不支持的机器上是
/// `System.loadLibrary` 直接失败、整个启动器一个字节都起不来，而不是「少一个探测信息」。
#[cfg(target_os = "android")]
fn gl_get_stringi() -> Option<ffi::GlGetStringi> {
    let name = b"glGetStringi\0";
    let ptr = unsafe { ffi::eglGetProcAddress(name.as_ptr() as *const i8) };
    if ptr.is_null() {
        return None;
    }
    // 个别驱动对不认识的函数名回一个会置 GL_INVALID_ENUM 的桩，调用方靠错误位判断。
    Some(unsafe { std::mem::transmute::<*mut c_void, ffi::GlGetStringi>(ptr) })
}

/// 这台 GPU 在 GLES 上下文里报了多少个扩展。
///
/// 为什么不能只用 `glGetString(GL_EXTENSIONS)`：GLES 3.0 起这个查询被废弃，很多驱动直接回
/// NULL 或只回 `GL_ES_3_0_prediction`，看着像「没扩展」；正解是 GLES 3 的索引式枚举。
/// 反过来，纯 GLES 2 上下文里 `glGetStringi` 会回 GL_INVALID_ENUM，所以两条路都要走，
/// 并把错误位清掉——探测结论要写进发布说明，不能靠猜。
#[cfg(target_os = "android")]
fn gl_extension_count() -> usize {
    let mut count: i32 = 0;
    unsafe {
        ffi::glGetIntegerv(ffi::GL_NUM_EXTENSIONS, &mut count);
    }
    let invalid = drain_gl_errors();
    if invalid == 0 && count > 0 {
        if let Some(stringi) = gl_get_stringi() {
            let mut listed = 0usize;
            for index in 0..count.min(8192) as u32 {
                if gl_cstr(unsafe { stringi(ffi::GL_EXTENSIONS, index) }).is_some() {
                    listed += 1;
                }
            }
            drain_gl_errors();
            if listed > 0 {
                return listed;
            }
        }
    }
    // GLES 2 上下文 / 不肯按索引答话的驱动：整串是空格分隔的列表。
    gl_text(ffi::GL_EXTENSIONS)
        .split_whitespace()
        .filter(|token| *token != "—")
        .count()
}

#[cfg(target_os = "android")]
fn egl_error(code: ffi::EGLint) -> String {
    let known = match code {
        0x3000 => "EGL_SUCCESS",
        0x3001 => "EGL_NOT_INITIALIZED",
        0x3002 => "EGL_BAD_ACCESS",
        0x3003 => "EGL_BAD_ALLOC",
        0x3004 => "EGL_BAD_ATTRIBUTE",
        0x3005 => "EGL_BAD_CONFIG",
        0x3006 => "EGL_BAD_CONTEXT",
        0x3007 => "EGL_BAD_CURRENT_SURFACE",
        0x3008 => "EGL_BAD_DISPLAY",
        0x3009 => "EGL_BAD_MATCH",
        0x300B => "EGL_BAD_NATIVE_WINDOW",
        0x300D => "EGL_BAD_SURFACE",
        _ => "未知错误",
    };
    format!("{known}(0x{code:04X})")
}

/// Kotlin `SurfaceHolder.Callback.surfaceCreated` 的落点。
///
/// 这里只「取 ANativeWindow + 起线程」：EGL 上下文必须和 `eglMakeCurrent` 同线程，
/// 在 JNI 调用线程上建好再交给渲染线程是错的。
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "system" fn Java_com_aurora_launcher_MinecraftActivity_nativeSurfaceCreated(
    env: jni::JNIEnv<'_>,
    _class: jni::objects::JClass<'_>,
    surface: jni::objects::JObject<'_>,
) {
    if surface.is_null() {
        set_report("surfaceCreated 收到空 Surface".into());
        return;
    }
    let raw = ffi::ANativeWindow_fromSurface(
        env.get_native_interface() as *mut std::ffi::c_void,
        surface.as_raw() as *mut std::ffi::c_void,
    );
    if raw.is_null() {
        set_report("ANativeWindow_fromSurface 拿不到窗口（Surface 无效）".into());
        return;
    }
    stop_current();
    // 先包成 Window 再交给线程：裸指针本身不是 Send，且起线程失败时靠 Drop 归还引用计数。
    let window = Window(raw);
    let stop = Arc::new(AtomicBool::new(false));
    *STOP.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(stop.clone());
    if std::thread::Builder::new()
        .name("aurora-gl".into())
        .spawn(move || render_probe(window, stop))
        .is_err()
    {
        set_report("起不来渲染线程".into());
    }
}

/// `surfaceChanged`：宽高从 `EGL_WIDTH` / `EGL_HEIGHT` 现问，这里不需要留。
#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_aurora_launcher_MinecraftActivity_nativeSurfaceChanged(
    _env: jni::JNIEnv<'_>,
    _class: jni::objects::JClass<'_>,
    _width: i32,
    _height: i32,
) {
}

/// `surfaceDestroyed`：Surface 没了还继续 swap 会被系统杀掉，只能停线程。
#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_aurora_launcher_MinecraftActivity_nativeSurfaceDestroyed(
    _env: jni::JNIEnv<'_>,
    _class: jni::objects::JClass<'_>,
) {
    stop_current();
}

/// 建上下文、连画几帧、把结论写进 `REPORT`。跑通之后这里换成真实游戏循环。
#[cfg(target_os = "android")]
fn render_probe(window: Window, stop: Arc<AtomicBool>) {
    let fail = |stage: &str| {
        set_report(format!("{stage} 失败：{}", egl_error(unsafe { ffi::eglGetError() })));
    };

    let dpy = unsafe { ffi::eglGetDisplay(std::ptr::null_mut()) };
    if dpy.is_null() || dpy == ffi::EGL_NO_DISPLAY {
        set_report("eglGetDisplay 拿不到默认 display".into());
        return;
    }
    let (mut major, mut minor) = (0_i32, 0_i32);
    if unsafe { ffi::eglInitialize(dpy, &mut major, &mut minor) } != 1 {
        return fail("eglInitialize");
    }
    if unsafe { ffi::eglBindAPI(ffi::EGL_OPENGL_ES_API) } != 1 {
        return fail("eglBindAPI");
    }

    // 候选 config 从「桌面端最想要的那套」往下退：退到哪一档才成功，就说明这台机器的限制在哪。
    // 一次性要 RGBA8888 + 深度 24 + 模板 8 + ES3，在 PowerVR 上直接 eglChooseConfig 就回来了。
    let candidates: [(&str, &[i32], i32); 5] = [
        (
            "ES3+D24+S8",
            &[
                ffi::EGL_SURFACE_TYPE,
                ffi::EGL_WINDOW_BIT,
                ffi::EGL_RED_SIZE,
                8,
                ffi::EGL_GREEN_SIZE,
                8,
                ffi::EGL_BLUE_SIZE,
                8,
                ffi::EGL_ALPHA_SIZE,
                8,
                ffi::EGL_DEPTH_SIZE,
                24,
                ffi::EGL_STENCIL_SIZE,
                8,
                ffi::EGL_RENDERABLE_TYPE,
                ffi::EGL_OPENGL_ES3_BIT,
                ffi::EGL_NONE,
            ][..],
            3,
        ),
        (
            "ES3+D16",
            &[
                ffi::EGL_SURFACE_TYPE,
                ffi::EGL_WINDOW_BIT,
                ffi::EGL_RED_SIZE,
                8,
                ffi::EGL_GREEN_SIZE,
                8,
                ffi::EGL_BLUE_SIZE,
                8,
                ffi::EGL_ALPHA_SIZE,
                8,
                ffi::EGL_DEPTH_SIZE,
                16,
                ffi::EGL_RENDERABLE_TYPE,
                ffi::EGL_OPENGL_ES3_BIT,
                ffi::EGL_NONE,
            ][..],
            3,
        ),
        (
            "ES3+RGB565",
            &[
                ffi::EGL_SURFACE_TYPE,
                ffi::EGL_WINDOW_BIT,
                ffi::EGL_RED_SIZE,
                5,
                ffi::EGL_GREEN_SIZE,
                6,
                ffi::EGL_BLUE_SIZE,
                5,
                ffi::EGL_RENDERABLE_TYPE,
                ffi::EGL_OPENGL_ES3_BIT,
                ffi::EGL_NONE,
            ][..],
            3,
        ),
        (
            "ES2+RGB565",
            &[
                ffi::EGL_SURFACE_TYPE,
                ffi::EGL_WINDOW_BIT,
                ffi::EGL_RED_SIZE,
                5,
                ffi::EGL_GREEN_SIZE,
                6,
                ffi::EGL_BLUE_SIZE,
                5,
                ffi::EGL_RENDERABLE_TYPE,
                ffi::EGL_OPENGL_ES2_BIT,
                ffi::EGL_NONE,
            ][..],
            2,
        ),
        // 兜底档：不写 RENDERABLE_TYPE，等于「什么 API 都行」。它要是还失败，就一定是驱动
        // 或 token 的问题，而不是我们对硬件提了过高的要求——这一条区分了两种「全不行」。
        (
            "无API要求",
            &[
                ffi::EGL_SURFACE_TYPE,
                ffi::EGL_WINDOW_BIT,
                ffi::EGL_NONE,
            ][..],
            2,
        ),
    ];
    let mut rejected = String::new();
    let mut chosen: Option<(&str, ffi::EGLConfig, i32)> = None;
    for (label, attrs, version) in candidates {
        let mut config: ffi::EGLConfig = std::ptr::null_mut();
        let mut found = 0_i32;
        let ret = unsafe { ffi::eglChooseConfig(dpy, attrs.as_ptr(), &mut config, 1, &mut found) };
        if ret == 1 && found >= 1 && !config.is_null() {
            chosen = Some((label, config, version));
            break;
        }
        // 返回 TRUE 但 num_config=0 是「没有这种 config」，和报错是两件事，混在一起就看不出该退哪。
        let why = if ret == 1 {
            "无匹配".to_string()
        } else {
            egl_error(unsafe { ffi::eglGetError() })
        };
        rejected.push_str(&format!("{label}={why} "));
    }
    let (label, config, gles) = match chosen {
        Some(picked) => picked,
        None => return set_report(format!("eglChooseConfig 全部候选都不行：{rejected}")),
    };

    let ctx_attrs = [ffi::EGL_CONTEXT_CLIENT_VERSION, gles, ffi::EGL_NONE];
    let ctx = unsafe { ffi::eglCreateContext(dpy, config, ffi::EGL_NO_CONTEXT, ctx_attrs.as_ptr()) };
    if ctx.is_null() {
        return fail(&format!("eglCreateContext(GLES {gles}, {label})"));
    }
    let surface = unsafe { ffi::eglCreateWindowSurface(dpy, config, window.0, std::ptr::null()) };
    if surface.is_null() {
        return fail("eglCreateWindowSurface");
    }
    if unsafe { ffi::eglMakeCurrent(dpy, surface, surface, ctx) } != 1 {
        return fail("eglMakeCurrent");
    }

    let (mut w, mut h) = (0_i32, 0_i32);
    unsafe {
        ffi::eglQuerySurface(dpy, surface, ffi::EGL_WIDTH, &mut w);
        ffi::eglQuerySurface(dpy, surface, ffi::EGL_HEIGHT, &mut h);
        ffi::glViewport(0, 0, w, h);
    }
    let version = gl_text(ffi::GL_VERSION);
    let renderer = gl_text(ffi::GL_RENDERER);
    let extensions = gl_extension_count();
    let caps = format!("EGL {major}.{minor} · {version} · {renderer} · 输出 {w}x{h} · 扩展 {extensions} 个");

    // 排了队就先办正事：这条线程已经 EGL current，进程内启动游戏要的前提到这一步才算齐。
    if let Some(job) = pending_job() {
        // 活儿是同步的，跑完才拆上下文——游戏自己会留着这个 current。
        let outcome = job();
        set_report(format!("{caps} · {outcome}"));
        std::thread::sleep(std::time::Duration::from_millis(1500));
        unsafe {
            ffi::eglMakeCurrent(dpy, std::ptr::null_mut(), std::ptr::null_mut(), ffi::EGL_NO_CONTEXT);
            ffi::eglDestroySurface(dpy, surface);
            ffi::eglDestroyContext(dpy, ctx);
            ffi::eglTerminate(dpy);
        }
        return;
    }

    // 三帧不同颜色：截图能分辨「黑屏（没画）」和「画了但没上屏」。
    const FRAMES: [(f32, f32, f32); 3] = [(0.10, 0.72, 0.55), (0.94, 0.55, 0.13), (0.20, 0.42, 0.92)];
    let mut drawn = 0usize;
    let mut bad_swap = 0usize;
    for (index, (r, g, b)) in FRAMES.iter().enumerate() {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        unsafe {
            ffi::glClearColor(*r, *g, *b, 1.0);
            ffi::glClear(ffi::GL_COLOR_BUFFER_BIT);
        }
        // 只算「交换成功」的帧——清屏画进后台缓冲没人看见，和没画一样。
        if unsafe { ffi::eglSwapBuffers(dpy, surface) } == 1 {
            drawn = index + 1;
        } else {
            bad_swap += 1;
        }
        std::thread::sleep(std::time::Duration::from_millis(700));
    }
    unsafe { ffi::glFinish() };

    let tail = if bad_swap == 0 {
        String::new()
    } else {
        format!(" · {} 次上屏失败", bad_swap)
    };
    // 退过档就把退路写出来，否则下次换机器看不出是配置挑高了还是根本不支持。
    let fallback = if rejected.is_empty() {
        String::new()
    } else {
        format!(" · 退到 {label}（{}）", rejected.trim_end())
    };
    set_report(format!(
        "{caps} · 已上屏 {drawn}/{} 帧{tail}{fallback}",
        FRAMES.len()
    ));

    // 拆上下文前先停一会儿：一画完就 eglDestroySurface，屏幕上只剩黑，截图永远证不了「上过屏」。
    std::thread::sleep(std::time::Duration::from_millis(2000));

    // 探测结束就摘掉上下文；真游戏循环接管时这段换成退出清理。
    unsafe {
        ffi::eglMakeCurrent(dpy, std::ptr::null_mut(), std::ptr::null_mut(), ffi::EGL_NO_CONTEXT);
        ffi::eglDestroySurface(dpy, surface);
        ffi::eglDestroyContext(dpy, ctx);
        ffi::eglTerminate(dpy);
    }
}

/// 读回上一次探测的结论。桌面端没有 Surface 可接，直接给说明。
pub fn gl_probe_status() -> String {
    #[cfg(target_os = "android")]
    {
        REPORT
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
    #[cfg(not(target_os = "android"))]
    {
        "桌面端不需要进程内渲染，这条探测只在安卓上有效".into()
    }
}

/// 起 `MinecraftActivity`，走的是和交接一样的 ndk-context + `startActivity` 链路。
#[cfg(target_os = "android")]
fn launch_activity() -> Result<String, String> {
    use jni::objects::{JObject, JValue};
    use jni::sys::jobject;

    let ctx = ndk_context::android_context();
    let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| format!("拿不到 JavaVM：{e}"))?;
    let mut guard = vm
        .attach_current_thread()
        .map_err(|e| format!("无法附着 JVM 线程：{e}"))?;
    let env = &mut *guard;
    let context = unsafe { JObject::from_raw(ctx.context() as jobject) };
    if context.is_null() {
        return Err("Android Context 还没就绪".into());
    }

    let action = env
        .new_string("android.intent.action.VIEW")
        .map_err(|e| e.to_string())?;
    let intent = env
        .new_object(
            "android/content/Intent",
            "(Ljava/lang/String;)V",
            &[JValue::Object(action.as_ref())],
        )
        .map_err(|e| e.to_string())?;
    let class = env
        .new_string("com.aurora.launcher.MinecraftActivity")
        .map_err(|e| e.to_string())?;
    // setClassName(Context, String) 这个重载自己取包名，省一次 getPackageName。
    if env
        .call_method(
            &intent,
            "setClassName",
            "(Landroid/content/Context;Ljava/lang/String;)Landroid/content/Intent;",
            &[JValue::Object(&context), JValue::Object(class.as_ref())],
        )
        .is_err()
    {
        crate::handoff::take_exception(env);
        return Err("Intent.setClassName 调用失败".into());
    }
    // 交出去的是 Application Context，它启动 Activity 必须带 NEW_TASK。
    env.call_method(&intent, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(0x1000_0000)])
        .map_err(|e| e.to_string())?;
    env.call_method(
        &context,
        "startActivity",
        "(Landroid/content/Intent;)V",
        &[JValue::Object(&intent)],
    )
    .map_err(|e| e.to_string())?;
    Ok("已打开 Surface 页".into())
}

/// 单纯画三帧的探测入口。先清队列，免得把上一次没跑成的启动任务捎带上。
#[cfg(target_os = "android")]
pub fn start_gl_probe() -> Result<String, String> {
    clear_pending();
    launch_activity()
}

/// 把「启动游戏」这件活儿排到 Surface 线程上执行：那条线程的 EGL 上下文已经 current，
/// 游戏里 GLFW 之外的一切 GL 调用都要求在这个前提下发生。
/// 活儿同步跑完，返回值就是给人看的那句话（写进 REPORT，不用翻 logcat）。
#[cfg(target_os = "android")]
pub(crate) fn boot_on_surface<F>(job: F) -> Result<String, String>
where
    F: FnOnce() -> String + Send + 'static,
{
    // 队列只有一个槽：连着点两次「进程内启动」时，后一次会静默顶掉前一次，
    // 用户看到的却是「已打开」——所以宁可当场说清楚，也别让活儿凭空消失。
    let mut slot = PENDING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if slot.is_some() {
        return Err(
            "上一次进程内启动还排在 Surface 线程上没跑完，先等它出结论（或回渲染页点「渲染自测」清队列）"
                .to_string(),
        );
    }
    *slot = Some(Box::new(job));
    drop(slot);
    if let Err(error) = launch_activity() {
        clear_pending();
        return Err(error);
    }
    Ok("已打开进程内启动页，Surface 就绪后自动开始".into())
}

#[cfg(not(target_os = "android"))]
pub fn start_gl_probe() -> Result<String, String> {
    Err("桌面端没有 Surface 可接".into())
}
