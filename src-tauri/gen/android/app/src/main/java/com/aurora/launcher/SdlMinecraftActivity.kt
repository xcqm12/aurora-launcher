package com.aurora.launcher

import org.libsdl.app.SDLActivity

/**
 * 26.4+ 的窗口层（路线 S1）：直接继承 SDL 官方的 `org.libsdl.app.SDLActivity`。
 *
 * 为什么不是我们自己的 Activity 转发：MC 26.4 把窗口后端从 `org.lwjgl:lwjgl-glfw` 换成了
 * `org.lwjgl:lwjgl-sdl`，而 SDL 的原生层是用**类名硬编码**回连 Java 的——`libSDL3.so` 里那 67 个
 * `Java_org_libsdl_app_*` 符号对应 `SDLActivity` 声明的 67 个 `static native` 方法，Surface 也是
 * 它按反射找 `org/libsdl/app/SDLActivity.getNativeSurface()` 取的（SDLActivity.java:1544 读
 * :216 的 `protected static SDLSurface mSurface`）。自己写一层壳只会把这 67 项契约复制一遍还容易漏，
 * 所以整包 vendor 上游那 12 个文件（6,152 行，zlib，归属见同目录树下的 `org/libsdl/app/NOTICE.txt`），
 * 这里只填三个钩子。
 *
 * 三个钩子的语义（都对过上游源码）：
 * - [getLibraries]：SDL 依次 `System.loadLibrary`。`"SDL3"` 必须是第一颗；最后一颗会被
 *   `getMainSharedObject()` 当成「应用入口所在的那颗 `.so`」——也就是
 *   `nativeLibraryDir/libaurora_launcher_lib.so`。因此不需要再单独编一颗桩 `libaurora_sdlmain.so`，
 *   SDL 会直接在我们那颗里 `dlsym("SDL_main")`（`SDL_android.c:851`）。
 * - 入口函数名用默认的 `SDL_main`（`getMainFunction()`），实现在 `android_sdl.rs`，
 *   游戏 boot 就跑在这条 SDLThread 上，`SDL_CreateWindow` / `SDL_GL_MakeCurrent` 与 MC 的渲染循环
 *   同线程——这正是桌面端的形状，也是我们把 Surface 交给 SDL 之后能少掉一整层自绘 EGL 代码的原因。
 * - Surface 由父类建（`createSDLSurface` + `mLayout`），我们不调 `setContentView`。
 *
 * 装机前置条件：`org.lwjgl.sdl.libname` 不下发、实例 natives 目录里也不放 `libSDL3.so`，
 * LWJGL 才会 dlopen 到**这一份**已经登记好 JNI 的 SDL3；理由见 `launch.rs` 的 `LWJGL_LIB_PROPS`。
 * Java 侧的 `SDL_MAJOR/MINOR/MICRO_VERSION = 3.4.22` 和随包 `.so` 必须同源，否则父类在
 * `onCreate` 里比对 `nativeGetVersion()` 不符，会直接弹「SDL C/Java version mismatch」并停下。
 */
class SdlMinecraftActivity : SDLActivity() {
  override fun getLibraries(): Array<String> {
    return arrayOf("SDL3", "aurora_launcher_lib")
  }
}
