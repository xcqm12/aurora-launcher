package com.aurora.launcher

import android.app.Activity
import android.app.AlertDialog
import android.content.Context
import android.content.SharedPreferences
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.PointF
import android.graphics.RectF
import android.text.InputType
import android.util.Log
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.CheckBox
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import org.json.JSONArray
import org.json.JSONObject
import kotlin.math.sqrt

/**
 * 安卓端的屏上操作层：虚拟摇杆、鼠标指针、可自定义的键盘/鼠标映射，外加一份列在屏幕上的
 * 「可执行操作」面板。
 *
 * 它盖在 SDL 的 `SDLSurface` 之上（同一个 `mLayout` 里的兄弟 View），**不改 vendor 的
 * `org.libsdl.app` 那 12 个文件**：上游 `SDLActivity` 已经把 `mLayout` 开成
 * `protected static ViewGroup`（SDLActivity.java:218 声明、:460 建、:486 `setContentView`），
 * 加一个自己的 View 就够了。之所以画得到游戏上面：MC 26.4 的窗口后端是 `lwjgl-sdl`，
 * SurfaceView 默认在窗口层之下，后加的同级 View 自然压在画面上。
 *
 * 为什么要自己写一层、而不是等 SDL 认触屏：`SDLEventHandler.pollEvents()` 的分派表里只有
 * 键盘（768/769）、文本（770/771）、鼠标（1024..1027）与丢文件（4096..4099），
 * **一条 `SDL_EVENT_FINGER_*` 都不读**——手指点屏幕对 MC 来说就是什么都没发生。所以这里把触屏
 * 折算成鼠标 + 键盘喂回 MC 本来就在听的通道。折算规则、动作目录、映射与手感参数全在
 * `android_input.rs`（纯逻辑，`cargo test` 钉得住），本文件只管几何、绘制与控件。
 *
 * 两种模式各解决一半问题：
 * - 指针模式：菜单、背包这类**要绝对坐标**的界面。拖动 = 移光标，单击 = 左键，另有左/中/右
 *   三颗专用键，双指上下滑 = 滚轮。
 * - 操作模式：进了世界之后。左摇杆走路（走路/奔跑/游泳共用），右侧空白拖动转视角，
 *   破坏/放置/跳跃/潜行/疾跑/飞行在右手拇指区，快捷栏与界面键沿边排。
 *
 * 「哪个槽位发哪个键」由 Rust 的动作目录给出，面板里当场能改、能存、能恢复默认——发事件时
 * 是按 id 现查绑定的，所以改完立刻生效，不需要重启游戏。
 */
class AuroraInputOverlay(private val owner: Activity) : View(owner) {

  enum class Mode { POINTER, PLAY }

  private val prefs: SharedPreferences = owner.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
  private var mode = if (prefs.getString(KEY_MODE, null) == Mode.POINTER.name) Mode.POINTER else Mode.PLAY

  /** 整层可见性：隐藏后触摸必须原样交给 SDL，不然游戏里点不动任何东西。 */
  private var shown = prefs.getBoolean(KEY_SHOWN, true)

  private var uiScale = prefs.getFloat(KEY_SCALE, 1.0f)
  private var sensitivity = prefs.getFloat(KEY_SENS, 0f)
  private var maxStep = prefs.getFloat(KEY_MAX_STEP, 0f)
  private var deadZone = prefs.getFloat(KEY_DEAD_ZONE, 0f)
  private var invertY = prefs.getBoolean(KEY_INVERT_Y, false)

  private val fill = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.FILL }
  private val stroke = Paint(Paint.ANTI_ALIAS_FLAG).apply {
    style = Paint.Style.STROKE
    strokeWidth = 2f
  }
  private val label = Paint(Paint.ANTI_ALIAS_FLAG).apply {
    textAlign = Paint.Align.CENTER
    color = Color.WHITE
  }
  private val hint = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = Color.argb(225, 255, 235, 150) }

  /** 一颗屏上按钮。`id` 就是动作目录里的 id，所以按钮和面板说的永远是同一套名字。 */
  private class Slot(val id: String, val text: String, val rect: RectF)

  private val slots = mutableListOf<Slot>()
  private var stickCx = 0f
  private var stickCy = 0f
  private var stickR = 0f
  private val panelRect = RectF()
  private val modeRect = RectF()
  private val hideRect = RectF()
  private val restoreRect = RectF()

  /** 触点归属：谁在按哪颗键、谁是摇杆、谁是视角、谁在拖光标、谁在滚。 */
  private val pressing = HashMap<Int, String>()
  private var stickId = INVALID
  private var lookId = INVALID
  private var dragId = INVALID
  private var wheelId = INVALID
  private val stickVec = PointF()
  private var lastLookX = 0f
  private var lastLookY = 0f
  private var lastDragX = 0f
  private var lastDragY = 0f
  private var dragMoved = false
  private var wheelAcc = 0f
  private var cursorX = 0f
  private var cursorY = 0f

  /**
   * View 像素 → 窗口像素。SDL 建的窗口就是 Surface 尺寸，但状态栏/挖孔会让两者差一截，
   * 差一点就是「点右下角却点中别处」，所以按 `nativeWindowSize()` 的实测值换算。
   */
  private var scaleX = 1f
  private var scaleY = 1f

  private var ready = false
  private var panelDialog: AlertDialog? = null
  private var lastStateLine: String = ""

  init {
    isFocusable = false
    isClickable = true
    setBackgroundColor(Color.TRANSPARENT)
    // 盖在 SDLSurface 上面；SDL 自己的隐藏输入框也在同一个 parent 里，不抢触摸。
    elevation = 24f
  }

  // -------------------------------------------------------------------------
  // 与注入层接头
  // -------------------------------------------------------------------------

  /**
   * `libaurora_launcher_lib.so` 是 SDL 在它自己的线程里按 `getLibraries()` 顺序装上的，
   * 比 `onCreate` 晚，所以这里探测而不是直接调——直接调会在符号还没就位时抛
   * `UnsatisfiedLinkError`。探不上就退回「没有屏上控件」的原样行为，绝不拦住建页面。
   */
  fun attach() {
    probe(0)
  }

  private fun probe(attempt: Int) {
    val alive = try {
      SdlMinecraftActivity.nativeInputReady()
    } catch (t: Throwable) {
      Log.v(TAG, "注入层还没就位（第 $attempt 次）：${t.javaClass.simpleName}")
      false
    }
    if (alive) {
      ready = true
      restoreKeymap()
      applyTuning()
      syncCursor(true)
      lastStateLine = SdlMinecraftActivity.nativeInputState() ?: "注入层未就绪"
      Log.i(TAG, lastStateLine)
      // 收起状态**不能**设成 GONE：GONE 的 View 收不到触摸，那颗「唤出」角标就永远点不到了。
      visibility = VISIBLE
      invalidate()
      return
    }
    if (attempt < PROBE_TRIES) {
      postDelayed({ probe(attempt + 1) }, PROBE_MS)
    } else {
      Log.e(TAG, "注入层始终没接上 SDL3，屏上按键不会有反应")
      ready = false
      visibility = GONE
    }
  }

  private fun applyTuning() {
    if (ready) SdlMinecraftActivity.nativeSetTuning(sensitivity, maxStep, deadZone, if (invertY) 1 else 0)
  }

  /** 冷启动把存好的映射推回注入层。坏 JSON 在 Rust 侧逐条丢弃，这里不用防。 */
  private fun restoreKeymap() {
    if (!ready) return
    prefs.getString(KEY_KEYMAP, null)?.let { SdlMinecraftActivity.nativeKeymapApply(it) }
  }

  /**
   * 光标位置回读。夹取是在 Rust 做的（`clamp_cursor`），画的必须是同一份，否则会出现
   * 「准星在 A、点下去是 B」。`size` 为真时顺带重算像素比例。
   */
  private fun syncCursor(size: Boolean) {
    if (!ready) return
    val packed = SdlMinecraftActivity.nativeCursorGet()
    cursorX = Float.fromBits((packed ushr 32).toInt())
    cursorY = Float.fromBits((packed and 0xffff_ffffL).toInt())
    if (!size) return
    val bits = SdlMinecraftActivity.nativeWindowSize()
    val w = ((bits ushr 32) and 0xffff_ffffL).toInt()
    val h = (bits and 0xffff_ffffL).toInt()
    if (w > 0 && h > 0 && width > 0 && height > 0) {
      scaleX = w.toFloat() / width.toFloat()
      scaleY = h.toFloat() / height.toFloat()
    }
  }

  /** 切后台、弹窗、失焦都要调，否则回来就是「角色一直在往前跑」。 */
  fun releaseAll() {
    pressing.clear()
    stickId = INVALID
    lookId = INVALID
    dragId = INVALID
    wheelId = INVALID
    stickVec.set(0f, 0f)
    if (ready) SdlMinecraftActivity.nativeReleaseAll()
  }

  // -------------------------------------------------------------------------
  // 布局
  // -------------------------------------------------------------------------

  override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
    super.onSizeChanged(w, h, oldw, oldh)
    layout(w.toFloat(), h.toFloat())
    syncCursor(true)
  }

  private fun layout(w: Float, h: Float) {
    slots.clear()
    val s = uiScale
    val unit = minOf(w, h)
    label.textSize = 0.030f * unit * s
    hint.textSize = 0.026f * unit
    val gap = 0.006f * w
    val chipW = 0.060f * w * s
    val chipH = 0.070f * h * s

    // 右上角三颗固定：面板、模式、隐藏。隐藏必须留一颗能再叫出来的地方（见 makeVisible）。
    rectTo(hideRect, w - chipW - gap, gap, chipW, chipH)
    rectTo(modeRect, hideRect.left - chipW - gap, gap, chipW, chipH)
    rectTo(panelRect, modeRect.left - chipW - gap, gap, chipW, chipH)
    // 收起之后只剩这颗角标，位置与「隐藏」重合，摸得熟。
    rectTo(restoreRect, w - 0.062f * w * s, gap, 0.062f * w * s, 0.062f * h * s)

    val iw = 0.044f * w * s
    var ix = panelRect.right + gap
    if (mode == Mode.PLAY) {
      stickCx = 0.115f * w
      stickCy = h - 0.19f * h
      stickR = 0.075f * unit * s
      // 右手拇指区：破坏那颗粒子最大、位置最靠下，其余按用得多的程度往上排。
      slots.add(Slot("attack", "破坏", rr(w - 0.078f * w * s, h - 0.086f * h * s, 0.112f * w * s, 0.150f * h * s)))
      slots.add(Slot("use", "放置", rr(w - 0.196f * w * s, h - 0.128f * h * s, 0.096f * w * s, 0.130f * h * s)))
      slots.add(Slot("jump", "跳跃", rr(w - 0.070f * w * s, h - 0.230f * h * s, 0.096f * w * s, 0.130f * h * s)))
      slots.add(Slot("sneak", "潜行", rr(w - 0.190f * w * s, h - 0.250f * h * s, 0.090f * w * s, 0.120f * h * s)))
      slots.add(Slot("sprint", "疾跑", rr(w - 0.292f * w * s, h - 0.150f * h * s, 0.090f * w * s, 0.120f * h * s)))
      slots.add(Slot("fly", "飞行", rr(w - 0.070f * w * s, h - 0.360f * h * s, 0.090f * w * s, 0.120f * h * s)))
      val hb = 0.032f * w * s
      var hx = 0.30f * w
      for (i in 0 until 9) {
        slots.add(Slot("slot_" + (i + 1), (i + 1).toString(), rr(hx, gap, hb, chipH)))
        hx += hb + gap * 0.6f
      }
      slots.add(Slot("wheel_up", "滚+", rr(hx, gap, hb, chipH)))
      slots.add(Slot("wheel_down", "滚-", rr(hx + hb + gap * 0.6f, gap, hb, chipH)))
      for ((id, name) in INTERFACE_KEYS) {
        slots.add(Slot(id, name, rr(ix, h - chipH - gap, iw, chipH)))
        ix += iw + gap
      }
    } else {
      // 指针模式：左/中/右竖排在右边缘，位置不动，练得出肌肉记忆。
      val mb = 0.052f * w * s
      slots.add(Slot("attack", "左键", rr(w - mb * 2.0f, h * 0.34f, mb * 2.0f, chipH * 1.4f)))
      slots.add(Slot("use", "右键", rr(w - mb * 2.0f, h * 0.34f + chipH * 1.6f, mb * 2.0f, chipH * 1.4f)))
      slots.add(Slot("pick_block", "中键", rr(w - mb * 2.0f, h * 0.34f + chipH * 3.2f, mb * 2.0f, chipH * 1.4f)))
      for ((id, name) in POINTER_KEYS) {
        slots.add(Slot(id, name, rr(ix, h - chipH - gap, iw, chipH)))
        ix += iw + gap
      }
    }
  }

  private fun rr(x: Float, y: Float, w: Float, h: Float) = RectF(x, y, x + w, y + h)

  private fun rectTo(target: RectF, x: Float, y: Float, w: Float, h: Float) {
    target.set(x, y, x + w, y + h)
  }

  // -------------------------------------------------------------------------
  // 绘制
  // -------------------------------------------------------------------------

  override fun onDraw(canvas: Canvas) {
    if (!ready) return
    if (!shown) {
      drawChip(canvas, restoreRect, "唤出")
      return
    }
    for (slot in slots) {
      val held = pressing.containsValue(slot.id)
      fill.color = if (held) Color.argb(205, 90, 190, 255) else Color.argb(105, 24, 28, 36)
      canvas.drawRoundRect(slot.rect, 14f, 14f, fill)
      stroke.color = Color.argb(150, 255, 255, 255)
      canvas.drawRoundRect(slot.rect, 14f, 14f, stroke)
      canvas.drawText(slot.text, slot.rect.centerX(), slot.rect.centerY() + label.textSize / 3f, label)
    }
    drawChip(canvas, panelRect, "面板")
    drawChip(canvas, modeRect, if (mode == Mode.PLAY) "操作" else "指针")
    drawChip(canvas, hideRect, "隐藏")

    if (mode == Mode.PLAY) {
      fill.color = Color.argb(85, 24, 28, 36)
      canvas.drawCircle(stickCx, stickCy, stickR, fill)
      stroke.color = Color.argb(160, 255, 255, 255)
      canvas.drawCircle(stickCx, stickCy, stickR, stroke)
      fill.color = Color.argb(195, 90, 190, 255)
      canvas.drawCircle(stickCx + stickVec.x * stickR, stickCy + stickVec.y * stickR, stickR * 0.42f, fill)
    }

    // 两种模式都画光标：操作模式下破坏/放置也是打在这里，光标偏了手感就全偏了。
    val cx = cursorX / scaleX
    val cy = cursorY / scaleY
    stroke.color = Color.argb(235, 255, 92, 92)
    stroke.strokeWidth = 3f
    val arm = 18f * uiScale
    canvas.drawLine(cx - arm, cy, cx + arm, cy, stroke)
    canvas.drawLine(cx, cy - arm, cx, cy + arm, stroke)
    canvas.drawCircle(cx, cy, arm * 0.55f, stroke)
    stroke.strokeWidth = 2f

    canvas.drawText(
      if (mode == Mode.PLAY) "左摇杆走路 · 空白处拖动转视角 · 「面板」里看可做操作并改键位"
      else "拖动移动光标 · 单击=左键 · 双指上下滑=滚轮",
      width / 2f,
      height - 4f,
      hint
    )
    canvas.drawText(lastStateLine, panelRect.centerX(), panelRect.bottom + hint.textSize + 4f, hint)
  }

  private fun drawChip(canvas: Canvas, r: RectF, name: String) {
    fill.color = Color.argb(150, 20, 60, 40)
    canvas.drawRoundRect(r, 12f, 12f, fill)
    stroke.color = Color.argb(170, 255, 255, 255)
    canvas.drawRoundRect(r, 12f, 12f, stroke)
    canvas.drawText(name, r.centerX(), r.centerY() + label.textSize / 3f, label)
  }

  // -------------------------------------------------------------------------
  // 触摸
  // -------------------------------------------------------------------------

  override fun onTouchEvent(event: MotionEvent): Boolean {
    if (!ready) return false
    if (!shown) {
      // 收起状态下这颗角标之外全交给游戏：返回 false 让父布局把事件发给 SDLSurface。
      if (event.actionMasked == MotionEvent.ACTION_DOWN && restoreRect.contains(event.x, event.y)) {
        makeVisible()
        return true
      }
      return false
    }
    when (event.actionMasked) {
      MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> down(event, event.actionIndex)
      MotionEvent.ACTION_MOVE -> move(event)
      MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP, MotionEvent.ACTION_CANCEL -> up(event)
    }
    invalidate()
    return true
  }

  private fun down(event: MotionEvent, index: Int) {
    val id = event.getPointerId(index)
    val x = event.getX(index)
    val y = event.getY(index)
    hit(x, y)?.let { slot ->
      pressing[id] = slot.id
      pressSlot(slot.id, true)
      return
    }
    if (modeRect.contains(x, y)) {
      mode = if (mode == Mode.PLAY) Mode.POINTER else Mode.PLAY
      prefs.edit().putString(KEY_MODE, mode.name).apply()
      releaseAll()
      layout(width.toFloat(), height.toFloat())
      return
    }
    if (panelRect.contains(x, y)) {
      openPanel()
      return
    }
    if (hideRect.contains(x, y)) {
      shown = false
      prefs.edit().putBoolean(KEY_SHOWN, false).apply()
      releaseAll()
      // 不能设成 GONE——GONE 的 View 收不到触摸，就再也唤不回来了。
      invalidate()
      return
    }
    if (mode == Mode.PLAY) {
      if (inStick(x, y) && stickId == INVALID) {
        stickId = id
        moveStick(x, y)
      } else if (lookId == INVALID) {
        lookId = id
        lastLookX = x
        lastLookY = y
      }
    } else if (dragId == INVALID) {
      dragId = id
      lastDragX = x
      lastDragY = y
      dragMoved = false
      wheelId = INVALID
    } else if (wheelId == INVALID) {
      // 第二根手指落下来 = 滚轮手势，第一根继续拖光标。
      wheelId = id
      wheelAcc = 0f
      lastLookY = y
    }
  }

  private fun move(event: MotionEvent) {
    for (i in 0 until event.pointerCount) {
      val id = event.getPointerId(i)
      val x = event.getX(i)
      val y = event.getY(i)
      when (id) {
        stickId -> moveStick(x, y)
        lookId -> {
          SdlMinecraftActivity.nativeLook(x - lastLookX, y - lastLookY)
          lastLookX = x
          lastLookY = y
        }
        dragId -> {
          val dx = x - lastDragX
          val dy = y - lastDragY
          if (!dragMoved && dx * dx + dy * dy > DRAG_SLOPE * DRAG_SLOPE) dragMoved = true
          SdlMinecraftActivity.nativeCursorMove(dx * scaleX, dy * scaleY)
          lastDragX = x
          lastDragY = y
          syncCursor(false)
        }
        wheelId -> {
          wheelAcc += y - lastLookY
          lastLookY = y
          // 攒够一格的距离才发一次，跟桌面上滚一格的手感对得上。
          while (wheelAcc > WHEEL_PX) {
            SdlMinecraftActivity.nativeWheel(0f, 1f)
            wheelAcc -= WHEEL_PX
          }
          while (wheelAcc < -WHEEL_PX) {
            SdlMinecraftActivity.nativeWheel(0f, -1f)
            wheelAcc += WHEEL_PX
          }
        }
      }
    }
  }

  private fun up(event: MotionEvent) {
    val id = event.getPointerId(event.actionIndex)
    pressing.remove(id)?.let { pressSlot(it, false) }
    when (id) {
      stickId -> {
        stickId = INVALID
        stickVec.set(0f, 0f)
        SdlMinecraftActivity.nativeStickMove(0f, 0f)
      }
      lookId -> lookId = INVALID
      dragId -> {
        dragId = INVALID
        // 没拖动过的按下就是「单击」：菜单里点确认全靠它。
        if (!dragMoved) {
          SdlMinecraftActivity.nativeAction("attack", true)
          SdlMinecraftActivity.nativeAction("attack", false)
        }
        dragMoved = false
      }
      wheelId -> wheelId = INVALID
    }
  }

  /**
   * 一颗按钮落下去该干什么。三个 id 不在动作目录里，是因为 MC 根本没有对应的键：
   * 飞行 = 连点两下跳跃，滚轮 ± = 直接发滚轮事件，聊天/指令 = 先弹我们自己的输入框。
   */
  private fun pressSlot(id: String, down: Boolean) {
    when (id) {
      "fly" -> if (down) flightToggle()
      "wheel_up" -> if (down) SdlMinecraftActivity.nativeWheel(0f, 1f)
      "wheel_down" -> if (down) SdlMinecraftActivity.nativeWheel(0f, -1f)
      "chat" -> if (down) openChatSheet(null)
      "command" -> if (down) openChatSheet("/")
      else -> if (!SdlMinecraftActivity.nativeAction(id, down)) {
        Log.w(TAG, "动作 $id(${if (down) "按下" else "松开"}) 没送出去")
      }
    }
  }

  private fun moveStick(x: Float, y: Float) {
    var vx = (x - stickCx) / stickR
    var vy = (y - stickCy) / stickR
    val len = sqrt(vx * vx + vy * vy)
    if (len > 1f) {
      vx /= len
      vy /= len
    }
    stickVec.set(vx, vy)
    SdlMinecraftActivity.nativeStickMove(vx, vy)
  }

  private fun inStick(x: Float, y: Float): Boolean {
    val dx = x - stickCx
    val dy = y - stickCy
    val r = stickR * 1.4f
    return dx * dx + dy * dy <= r * r
  }

  /** 后画的按钮优先命中，底边那一排不会被大面积的摇杆圈吃掉。 */
  private fun hit(x: Float, y: Float): Slot? = slots.lastOrNull { it.rect.contains(x, y) }

  /** 创造模式飞行开关 = 连点两下跳跃；间隔太短 MC 会并成一次，太长就真跳了一下。 */
  private fun flightToggle() {
    SdlMinecraftActivity.nativeAction("jump", true)
    SdlMinecraftActivity.nativeAction("jump", false)
    postDelayed({
      SdlMinecraftActivity.nativeAction("jump", true)
      SdlMinecraftActivity.nativeAction("jump", false)
    }, 90L)
  }

  /** 面板上那颗「隐藏」被点掉之后，留一颗能被再叫回来的小角标。 */
  fun makeVisible() {
    shown = true
    prefs.edit().putBoolean(KEY_SHOWN, true).apply()
    layout(width.toFloat(), height.toFloat())
    invalidate()
  }

  // -------------------------------------------------------------------------
  // 「可执行操作」面板 + 自定义映射
  // -------------------------------------------------------------------------

  /**
   * 面板干两件事：把当前能做的操作**列在屏幕上**（中文名 + 一句说明 + 现在绑的键 + 按住还是点按），
   * 以及当场改绑定。数据来自 Rust 的动作目录，所以不存在第二套真相——面板写着什么键，
   * 按下去发出去的就是什么键。
   */
  private fun openPanel() {
    val json = SdlMinecraftActivity.nativeActionCatalog() ?: return
    val root = JSONObject(json)
    val actions = root.getJSONArray("actions")
    val options = root.getJSONArray("options")
    val groups = root.getJSONArray("groups")

    val list = LinearLayout(owner).apply {
      orientation = LinearLayout.VERTICAL
      setPadding(28, 8, 28, 8)
    }
    list.addView(TextView(owner).apply {
      text = "点一行改键位，长按一行恢复该条默认。手感参数在下面。"
    })

    for (gi in 0 until groups.length()) {
      val group = groups.getString(gi)
      list.addView(sectionTitle(group))
      for (ai in 0 until actions.length()) {
        val a = actions.getJSONObject(ai)
        if (a.getString("group") != group) continue
        val id = a.getString("id")
        val row = TextView(owner).apply {
          val hold = if (a.getBoolean("hold")) "按住" else "点按"
          text = "${a.getString("label")} · 现在=${a.getString("name")} · $hold\n${a.getString("desc")}"
          textSize = 13f
          setPadding(0, 10, 0, 10)
        }
        row.setOnClickListener { pickKey(id, a.getString("label"), options) }
        row.setOnLongClickListener {
          applyBinding(id, a.getJSONObject("default"))
          true
        }
        list.addView(row)
      }
    }

    list.addView(sectionTitle("手感"))
    list.addView(numberBox("视角灵敏度（默认 0.55，越大转得越快）", KEY_SENS) {
      sensitivity = it
      applyTuning()
    })
    list.addView(numberBox("单次拖动上限（默认 45，防甩飞）", KEY_MAX_STEP) {
      maxStep = it
      applyTuning()
    })
    list.addView(numberBox("摇杆死区（默认 0.28，越小越灵敏）", KEY_DEAD_ZONE) {
      deadZone = it
      applyTuning()
    })
    list.addView(numberBox("按钮与字体大小（默认 1.0）", KEY_SCALE) {
      if (it in 0.6f..2.0f) {
        uiScale = it
        layout(width.toFloat(), height.toFloat())
        invalidate()
      }
    })
    list.addView(CheckBox(owner).apply {
      text = "上下视角反转"
      isChecked = invertY
      setOnCheckedChangeListener { _, on ->
        invertY = on
        prefs.edit().putBoolean(KEY_INVERT_Y, on).apply()
        applyTuning()
      }
    })
    list.addView(Button(owner).apply {
      text = "全部恢复默认键位"
      setOnClickListener {
        if (ready) SdlMinecraftActivity.nativeKeymapApply("{}")
        prefs.edit().putString(KEY_KEYMAP, "{}").apply()
        reopenPanel()
      }
    })
    list.addView(Button(owner).apply {
      text = "注入层状态"
      setOnClickListener {
        lastStateLine = SdlMinecraftActivity.nativeInputState() ?: "注入层未就绪"
        Log.i(TAG, lastStateLine)
        invalidate()
      }
    })

    panelDialog = AlertDialog.Builder(owner)
      .setTitle("可执行操作与键位")
      .setView(ScrollView(owner).apply {
        addView(list, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
      })
      .setNegativeButton("关闭", null)
      .show()
  }

  private fun sectionTitle(title: String) = TextView(owner).apply {
    text = title
    setTextColor(Color.argb(255, 90, 150, 220))
    textSize = 15f
    setPadding(0, 20, 0, 2)
  }

  private fun numberBox(hintText: String, key: String, onValue: (Float) -> Unit) =
    EditText(owner).apply {
      hint = hintText
      inputType = InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_FLAG_DECIMAL
      val saved = prefs.getFloat(key, 0f)
      if (saved > 0f) setText(saved.toString())
      textSize = 13f
      addTextChangedListener(object : android.text.TextWatcher {
        override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
        override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
        override fun afterTextChanged(s: android.text.Editable?) {
          val value = s?.toString()?.toFloatOrNull() ?: return
          prefs.edit().putFloat(key, value).apply()
          onValue(value)
        }
      })
    }

  private fun reopenPanel() {
    panelDialog?.dismiss()
    panelDialog = null
    openPanel()
  }

  /** 选一颗键/鼠标键换上去。JSON 里 kind 是字符串（`key` / `button`），到 JNI 才折成 int。 */
  private fun pickKey(id: String, title: String, options: JSONArray) {
    val names = Array(options.length()) { options.getJSONObject(it).getString("name") }
    AlertDialog.Builder(owner)
      .setTitle("$title 绑定到")
      .setItems(names) { _, which -> applyBinding(id, options.getJSONObject(which)) }
      .setNegativeButton("取消", null)
      .show()
  }

  private fun applyBinding(id: String, choice: JSONObject) {
    val kind = if (choice.getString("kind") == "button") 1 else 0
    if (!ready || !SdlMinecraftActivity.nativeSetBinding(id, kind, choice.getInt("code"))) {
      Log.w(TAG, "改键位失败：$id → $choice")
      return
    }
    prefs.edit().putString(KEY_KEYMAP, SdlMinecraftActivity.nativeKeymapJson()).apply()
    reopenPanel()
  }

  // -------------------------------------------------------------------------
  // 聊天 / 指令 / 开作弊
  // -------------------------------------------------------------------------

  /**
   * 先弹我们自己的输入框，再把「开框 → 文本 → 回车」按顺序排进事件队列。MC 是轮询取事件的，
   * 顺序天然就是这三步，所以不需要等聊天界面真的开出来。文本走 `TEXT_INPUT`（分派表里的 771），
   * 与桌面上用输入法打字是同一通道。
   */
  private fun openChatSheet(prefill: String?) {
    val box = EditText(owner).apply {
      hint = "例：/gamemode creative、/op 你的名字、大家好"
      inputType = InputType.TYPE_CLASS_TEXT
      setText(prefill ?: "")
      setSelection(length())
    }
    val row = LinearLayout(owner).apply { orientation = LinearLayout.HORIZONTAL }
    for ((command, name) in PRESETS) {
      row.addView(Button(owner).apply {
        text = name
        textSize = 11f
        minWidth = 0
        minimumWidth = 0
        setPadding(10, 0, 10, 0)
        setOnClickListener {
          box.setText(command)
          box.setSelection(box.text.length)
        }
      })
    }
    val body = LinearLayout(owner).apply {
      orientation = LinearLayout.VERTICAL
      setPadding(24, 8, 24, 0)
      addView(box)
      // 预设会越加越多，横屏宽度有限——横向滚动比挤成一条细字安全。
      addView(android.widget.HorizontalScrollView(owner).apply { addView(row) })
      addView(TextView(owner).apply {
        text = "生存存档开作弊：暂停 →「对局域网开放」→ 允许作弊 → 创建局域网游戏，之后指令直接可用。"
        textSize = 12f
      })
    }
    AlertDialog.Builder(owner)
      .setTitle(if (prefill?.startsWith("/") == true) "发消息 / 发指令" else "发消息")
      .setView(body)
      .setPositiveButton("发送") { _, _ -> sendLine(box.text.toString()) }
      .setNeutralButton("只开聊天框") { _, _ ->
        // 走到 MC 自己的输入路径上（SDL 会去叫系统输入法），拿来对照我们这条通道好不好用。
        SdlMinecraftActivity.nativeAction("chat", true)
        SdlMinecraftActivity.nativeAction("chat", false)
      }
      .setNegativeButton("取消", null)
      .show()
  }

  /** 送一行文本进游戏并提交。以 `/` 开头的走「指令」键开框，前缀就不必再打一遍。 */
  private fun sendLine(raw: String) {
    val line = raw.trim()
    if (line.isEmpty() || !ready) return
    if (line.startsWith("/")) {
      SdlMinecraftActivity.nativeAction("command", true)
      SdlMinecraftActivity.nativeAction("command", false)
      SdlMinecraftActivity.nativePushText(line.removePrefix("/"))
    } else {
      SdlMinecraftActivity.nativeAction("chat", true)
      SdlMinecraftActivity.nativeAction("chat", false)
      SdlMinecraftActivity.nativePushText(line)
    }
    postDelayed({
      SdlMinecraftActivity.nativeAction("enter", true)
      SdlMinecraftActivity.nativeAction("enter", false)
    }, 40L)
  }

  companion object {
    private const val TAG = "aurora-input"
    private const val PREFS = "aurora_input"
    private const val KEY_MODE = "mode"
    private const val KEY_SHOWN = "shown"
    private const val KEY_SCALE = "ui_scale"
    private const val KEY_SENS = "sensitivity"
    private const val KEY_MAX_STEP = "max_step"
    private const val KEY_DEAD_ZONE = "dead_zone"
    private const val KEY_INVERT_Y = "invert_y"
    private const val KEY_KEYMAP = "keymap"
    private const val INVALID = -1
    private const val PROBE_TRIES = 40
    private const val PROBE_MS = 200L
    private const val WHEEL_PX = 60f
    private const val DRAG_SLOPE = 12f

    /** 底边那排界面键：聊天/指令走自己的输入框，所以这里只留直接发键的那些。 */
    private val INTERFACE_KEYS = listOf(
      "inventory" to "背包", "pause" to "暂停", "drop" to "丢弃", "debug" to "F3",
      "perspective" to "视角", "chat" to "聊天", "command" to "指令"
    )
    private val POINTER_KEYS = listOf(
      "inventory" to "背包", "pause" to "暂停", "chat" to "聊天", "command" to "指令",
      "drop" to "丢弃", "slot_1" to "1", "slot_5" to "5", "slot_9" to "9"
    )

    /** 预设只填进输入框、不直接发——`/op` 要玩家名，看一眼再改比盲发安全。 */
    private val PRESETS = listOf(
      "/gamemode creative" to "创造",
      "/gamemode survival" to "生存",
      "/op " to "op",
      "/gamerule keepInventory true" to "不掉落",
      "/time set day" to "白天",
      "/difficulty peaceful" to "和平",
      "/weather clear" to "晴天",
      "/kill @e[type=!player]" to "清怪"
    )
  }
}
