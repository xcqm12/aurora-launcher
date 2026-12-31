package com.aurora.launcher

import android.content.pm.ActivityInfo
import android.util.Log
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
 * 这里只填四个钩子，外加 companion 里一行 Vulkan 垫片的预加载。
 *
 * 四个钩子的语义（都对过上游源码）：
 * - [getLibraries]：SDL 依次 `System.loadLibrary`。`"SDL3"` 必须是第一颗；最后一颗会被
 *   `getMainSharedObject()` 当成「应用入口所在的那颗 `.so`」——也就是
 *   `nativeLibraryDir/libaurora_launcher_lib.so`。因此不需要再单独编一颗桩 `libaurora_sdlmain.so`，
 *   SDL 会直接在我们那颗里 `dlsym("SDL_main")`（`SDL_android.c:851`）。
 * - 入口函数名用默认的 `SDL_main`（`getMainFunction()`），实现在 `android_sdl.rs`，
 *   游戏 boot 就跑在这条 SDLThread 上，`SDL_CreateWindow` / `SDL_GL_MakeCurrent` 与 MC 的渲染循环
 *   同线程——这正是桌面端的形状，也是我们把 Surface 交给 SDL 之后能少掉一整层自绘 EGL 代码的原因。
 * - Surface 由父类建（`createSDLSurface` + `mLayout`），我们不调 `setContentView`。
 * - [setOrientationBis] 把方向钉死成横屏，理由见方法上的注释。
 *
 * 装机前置条件：`org.lwjgl.sdl.libname` 不下发、实例 natives 目录里也不放 `libSDL3.so`，
 * LWJGL 才会 dlopen 到**这一份**已经登记好 JNI 的 SDL3；理由见 `launch.rs` 的 `LWJGL_LIB_PROPS`。
 * Java 侧的 `SDL_MAJOR/MINOR/MICRO_VERSION = 3.4.22` 和随包 `.so` 必须同源，否则父类在
 * `onCreate` 里比对 `nativeGetVersion()` 不符，会直接弹「SDL C/Java version mismatch」并停下。
 */
class SdlMinecraftActivity : SDLActivity() {
  companion object {
    /**
     * 先把 Vulkan Surface 垫片装上，赶在任何 dlopen 之前。
     *
     * `android_boot.rs` 下发的 `org.lwjgl.vulkan.libname=libaurora_vk_surface.so` 是 soname，
     * LWJGL 与 `SDL_Vulkan_LoadLibrary` 都按名字在本进程命名空间里找。这里先 `System.loadLibrary`
     * 一次，让那两条路必然命中同一份已装上的实例（bionic 只在同命名空间内按 soname 去重）。
     * 装不上也只是退回系统 loader 那份原样行为，不该拦住建页面，所以吞掉异常只留一行日志。
     */
    init {
      try {
        System.loadLibrary("aurora_vk_surface")
        Log.v("aurora-sdl", "已装上 libaurora_vk_surface.so")
      } catch (e: Throwable) {
        Log.w("aurora-sdl", "装上 libaurora_vk_surface.so 失败，Vulkan 走系统 loader：${e.message}")
      }
    }
  }

  override fun getLibraries(): Array<String> {
    return arrayOf("SDL3", "aurora_launcher_lib")
  }

  /**
   * 钉死横屏，别让 SDL 替 MC 改方向。
   *
   * 上游 `setOrientationBis` 在「窗口 resizable 且没设 `SDL.AndroidOrientations`」这个组合下算出
   * `SCREEN_ORIENTATION_FULL_USER` 再 `setRequestedOrientation()`。而 MC 26.4 建的正是
   * 854×480 的 resizable 窗口、也不下发那条 hint，所以游戏页一建窗口就把清单里的横屏顶掉了
   * （test19 实机：`V/SDL: setOrientation() requestedOrientation=13 width=854 height=480
   * resizable=true hint=`，紧接着 `Display id=0 rotation changed to 1 from 0 ...
   * request=SCREEN_ORIENTATION_FULL_USER`，第一帧是竖屏的）。
   *
   * 更麻烦的是之后任何一次转屏都只会改 Surface 尺寸：SDL 那边是通的（`surfaceChanged()` →
   * `Window size: 2608x1200`），但 MC 的 Vulkan swapchain 不重建，系统就把旧的竖屏缓冲整幅旋转
   * 再拉伸铺满横屏，菜单变成一排竖着写的字。所以这里不跟随传感器、也不用 `SENSOR_LANDSCAPE`
   * （那个允许 90°↔270° 互翻，翻一次就踩上面这条），而是与清单取同一个固定值
   * `SCREEN_ORIENTATION_LANDSCAPE`：Surface 建好之后尺寸与 transform 都不可能再变，
   * 游戏就没有「需要重建 swapchain」的时刻。代价是手机倒过来拿时画面不会跟过去——
   * 这跟 swapchain 真的能重建之前能做到的上限是一致的。
   */
  override fun setOrientationBis(w: Int, h: Int, resizable: Boolean, hint: String?) {
    Log.v("aurora-sdl", "忽略 SDL 的方向请求 w=$w h=$h resizable=$resizable hint=$hint，钉死 landscape")
    requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE
  }
}
