//! S1 窗口层：把「进程内启动游戏」这件事挂到 SDL3 的官方 Java 胶水上。
//!
//! 形状是这样（三处都对过上游源码，见下的引用）：
//!
//! 1. `SdlMinecraftActivity extends org.libsdl.app.SDLActivity`，`getLibraries()` 回
//!    `["SDL3", "aurora_launcher_lib"]`。`SDLActivity.getMainSharedObject()` 取的是
//!    `nativeLibraryDir + "/lib" + getLibraries() 最后一颗 + ".so"`，`getMainFunction()` 回
//!    `"SDL_main"`，所以 SDL 会去 dlopen 我们那颗 Tauri cdylib 并找 `SDL_main`——不需要再单独
//!    编一颗 `libaurora_sdlmain.so`。
//! 2. SDL 在**它自己那条 `SDLThread`** 上调 `SDL_main`（`SDLActivity.java:864` 起线程 →
//!    `nativeRunMain` → `SDL_android.c:903` 的 `SDL_RunApp`）。这条线程正是游戏的渲染线程：
//!    MC 的 `SDL_CreateWindow` / `SDL_GL_MakeCurrent` 全发生在它上面，桌面端「main 跑在窗口线程上」
//!    这个前提在安卓上原样成立，不需要我们另外维护一条 EGL 线程。
//! 3. 起线程前 Java 侧已经卡好条件：`mSurface.mIsSurfaceReady && mHasFocus && mIsResumedCalled`
//!    （`SDLActivity.java:859`）。也就是说 `SDL_main` 被调到时 Surface 已经交给 SDL 了，
//!    不会再出现「先建窗口、Surface 后到」那段竞态。
//!
//! 因此这条路上 Rust 只要做两件事：把排队的启动活儿交给 `SDL_main`，以及把游戏结论写回
//! 原来的 `RESULT`（前端读的那份）。窗口、输入、音频、Surface 生命周期全是上游 zlib 那份胶水的事。
//!
//! 和 `android_gl` 那条 SurfaceView 自绘试验田的区别：那边 EGL 是我们自己建的，只够画三帧；
//! 这边 EGL 归 SDL，游戏接管，两者不能并存，所以按 `WindowBackend` 分岔。

/// 排在 SDLThread 上的活儿。和 `android_gl::PENDING` 一样只有一个槽：连着点两次「进程内启动」时，
/// 后一次必须当场被拒绝，不能静默顶掉前一次。
#[cfg(target_os = "android")]
static SDL_PENDING: std::sync::Mutex<
    Option<Box<dyn FnOnce() -> String + Send>>,
> = std::sync::Mutex::new(None);

#[cfg(target_os = "android")]
fn take_sdl_job() -> Option<Box<dyn FnOnce() -> String + Send>> {
    SDL_PENDING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take()
}

#[cfg(target_os = "android")]
fn clear_sdl_job() {
    *SDL_PENDING.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
}

/// 把启动活儿排到 SDLThread 上，然后打开 SDL 页。
///
/// 返回值只说明「排上了、页起起来了」，真正的结论要事后从 `android_boot::last_result` 读——
/// 和 Surface 那条路一致，因为 `startActivity` 之后游戏在主线程之外跑，同步等不到。
#[cfg(target_os = "android")]
pub(crate) fn boot_on_sdl<F>(job: F) -> Result<String, String>
where
    F: FnOnce() -> String + Send + 'static,
{
    let mut slot = SDL_PENDING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if slot.is_some() {
        return Err(
            "上一次进程内启动还排在 SDL 线程上没跑完，先等它出结论（或回渲染页点「渲染自测」清队列）"
                .to_string(),
        );
    }
    *slot = Some(Box::new(job));
    drop(slot);
    if let Err(error) = launch_sdl_activity() {
        clear_sdl_job();
        return Err(error);
    }
    Ok("已打开 SDL 窗口页，SDL_main 就绪后自动开始".into())
}

#[cfg(not(target_os = "android"))]
#[allow(dead_code)] // 桌面端只是让模块在两条管线上都能编译，调用点在 android cfg 里
pub(crate) fn boot_on_sdl<F>(_job: F) -> Result<String, String>
where
    F: FnOnce() -> String + Send + 'static,
{
    Err("桌面端没有 SDL 窗口页，这条只在安卓上有效".into())
}

/// 起 `SdlMinecraftActivity`，走的是和 Surface 页同一套 ndk-context + `startActivity` 链路。
#[cfg(target_os = "android")]
fn launch_sdl_activity() -> Result<String, String> {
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
        .new_string("com.aurora.launcher.SdlMinecraftActivity")
        .map_err(|e| e.to_string())?;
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
    Ok("已打开 SDL 窗口页".into())
}

/// SDL 的应用入口，由 `libSDL3.so` 在 SDLThread 上调用（`SDL_android.c` 里
/// `dlsym(handle, "SDL_main")` → `SDL_RunApp`）。参数我们不用：游戏参数在计划里算好了。
///
/// 导出名必须是 `SDL_main` 原样——这是 `#[no_mangle] pub extern "C"`，不经过名称改编，
/// 链接后 `nm -D` 里就是 `SDL_main`。上一次 armv7 那颗包是在**引用**侧手写 `#[link]` 且名字被
/// snake_case 过，编得过、链得过，装上去 `System.loadLibrary` 当场死；这里是导出侧，
/// 但同一规矩照走：装机前跑 `scripts/check-native-deps.sh` 逐颗验符号。
#[cfg(target_os = "android")]
#[no_mangle]
pub extern "C" fn SDL_main(
    _argc: std::os::raw::c_int,
    _argv: *mut *mut std::os::raw::c_char,
) -> std::os::raw::c_int {
    let job = match take_sdl_job() {
        Some(job) => job,
        None => {
            // 没有排队的活儿也会走到这里：直接从桌面图标进这一页、或者上一次已经跑完又回到前台。
            // 这时候绝不能返回错误码了事——SDL 会当应用退出了——只能明确说清楚。
            println!("[aurora-boot] SDL_main：队列里没有待跑的启动任务，什么都没做");
            return 0;
        }
    };
    println!("[aurora-boot] SDL_main：SDLThread 已接管，开始进程内启动");
    let text = job();
    println!("[aurora-boot] SDL_main：结论 {text}");
    0
}
