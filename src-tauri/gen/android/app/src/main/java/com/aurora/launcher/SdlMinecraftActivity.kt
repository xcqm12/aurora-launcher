package com.aurora.launcher

import android.content.pm.ActivityInfo
import android.os.Bundle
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
  private var overlay: AuroraInputOverlay? = null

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

    /**
     * 触屏注入层的 JNI 入口，实现在 `src-tauri/src/android_input.rs`。
     *
     * 名字必须严格是 `Java_com_aurora_launcher_SdlMinecraftActivity_nativeXxx`，所以这些声明只能待在本类里；
     * `@JvmStatic` 是必需的——`MinecraftActivity.kt` 那份已经验证过这个写法能对上短名 JNI 符号。
     * 全部方法都只往 SDL3 的事件队列与状态数组里写东西（`SDL_PushEvent` / `SDL_SetModState`），
     * 不改 MC 一个字节，也不依赖任何 GPL 衍生实现的方案。
     *
     * 调用方是 [AuroraInputOverlay]，它在 `.so` 装载完成前会探测重试（SDL 装载晚于 `onCreate`），
     * 所以现在这些函数在任何时刻被调都可能返回 false／null，调用方都不该当成错误。
     */
    @JvmStatic external fun nativeInputReady(): Boolean

    /** 一行中文诊断：窗口 ID、窗口尺寸、光标、按住中的槽位、改过的键位数、灵敏度。 */
    @JvmStatic external fun nativeInputState(): String?

    /** `(宽 << 32) | 高`，取不到窗口时为 0。用来换算 View 像素 → 窗口像素。 */
    @JvmStatic external fun nativeWindowSize(): Long

    /** `(高位 float 位 x) | (低位 float 位 y)`，注入层当前认为的鼠标光标位置。 */
    @JvmStatic external fun nativeCursorGet(): Long

    /** 视角灵敏度 / 单次拖动上限 / 摇杆死区 / 上下反转（0 或 1）。 */
    @JvmStatic external fun nativeSetTuning(
      sensitivity: Float,
      maxStep: Float,
      deadZone: Float,
      invertY: Int,
    ): Boolean

    /** 摇杆向量，分量已归一到 -1..1；内部折算成「前进/后退/左移/右移」四条绑定。 */
    @JvmStatic external fun nativeStickMove(vecX: Float, vecY: Float): Boolean

    /** 手指位移（View 像素）→ 鼠标绝对 + 相对 motion，转视角用。 */
    @JvmStatic external fun nativeLook(rawDx: Float, rawDy: Float): Boolean

    /** 指针模式：按位移挪光标，钳在窗口内。 */
    @JvmStatic external fun nativeCursorMove(dx: Float, dy: Float): Boolean

    @JvmStatic external fun nativeWheel(dx: Float, dy: Float): Boolean

    /** 按动作 id（`attack`／`jump`／`slot_3`…）按下或松开，具体发什么键由映射表决定。 */
    @JvmStatic external fun nativeAction(id: String, down: Boolean): Boolean

    /** 松开全部按住项并清修饰键——退到后台、失焦、换键位前都要走一次。 */
    @JvmStatic external fun nativeReleaseAll(): Boolean

    /** 「屏幕上显示可执行操作」的数据源：分组、动作、说明、当前绑定、候选键位。 */
    @JvmStatic external fun nativeActionCatalog(): String?

    /** 改一条绑定。`kind` 0 = 键盘 scancode，1 = 鼠标键。未知 id 抛 IllegalArgumentException。 */
    @JvmStatic external fun nativeSetBinding(id: String, kind: Int, code: Int): Boolean

    /** 当前生效的覆盖表（只含与默认不同的条目），存 SharedPreferences 用。 */
    @JvmStatic external fun nativeKeymapJson(): String?

    /** 整份替换覆盖表；换之前先松开按住的东西，避免旧键卡在下行状态。 */
    @JvmStatic external fun nativeKeymapApply(json: String): Boolean

    /** 直接把一段文本发进 `TEXT_INPUT` 事件（打字走的是这条，不是逐键 KEY_DOWN）。 */
    @JvmStatic external fun nativePushText(text: String): Boolean
  }

  override fun getLibraries(): Array<String> {
    return arrayOf("SDL3", "aurora_launcher_lib")
  }

  /**
   * 在游戏画面之上盖一层自绘的虚拟按键／光标。
   *
   * MC 26.4 的 `SDLEventHandler.pollEvents()` 只认键盘、文本、鼠标、拖放这几类事件，没有触屏分支，
   * 所以「能点、能挖、能打怪」只能靠合成鼠标 + 键盘事件——这就是这层存在的全部理由。
   * 挂在 `mLayout`（父类 `onCreate` 里建好的那个 RelativeLayout）上，`elevation` 高于 `mSurface`；
   * 收起状态下除了那颗「唤出」角标，触摸都返回 false 透传给 SDLSurface。
   *
   * 建不起来也不该拦住建页面：整个 attach 包在 try 里，失败就退回纯触屏无按键的原样行为。
   */
  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    try {
      val layer = AuroraInputOverlay(this)
      // 挂在 content 帧上，也就是 `setContentView(mLayout)` 的那个 FrameLayout，排在 mLayout 之后
      // → 绘制与触摸都在 SDLSurface 之上。不去碰 `mLayout`／`mSurface` 那两个 protected static 字段：
      // Kotlin 拿 Java 父类的静态成员本来就是坑，少一处依赖少一处坑。
      val content = findViewById<android.view.ViewGroup>(android.R.id.content)
      content.addView(
        layer,
        android.widget.FrameLayout.LayoutParams(
          android.view.ViewGroup.LayoutParams.MATCH_PARENT,
          android.view.ViewGroup.LayoutParams.MATCH_PARENT,
        ),
      )
      overlay = layer
      layer.attach()
      Log.v("aurora-sdl", "屏上按键层已挂到 content 帧，子 View 数 ${content.childCount}")
    } catch (e: Throwable) {
      Log.w("aurora-sdl", "挂屏上按键层失败，本次没有虚拟按键：${e.message}")
      overlay = null
    }
  }

  override fun onWindowFocusChanged(hasFocus: Boolean) {
    super.onWindowFocusChanged(hasFocus)
    // 下拉通知栏、切后台、弹权限框时 MC 收不到 UP，按键会永远卡住；这里统一兜底松手。
    if (!hasFocus) overlay?.releaseAll()
  }

  override fun onPause() {
    overlay?.releaseAll()
    super.onPause()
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
