//! 安卓端的输入注入层（只在安卓上编）。
//!
//! 为什么必须自己注入：MC 26.4 在安卓上仍然是**桌面那套输入模型**。把
//! `com/mojang/blaze3d/platform/SDLEventHandler.pollEvents()` 的 `lookupswitch` 分派表逐条读出来，
//! 它只认这十二种事件——`768/769`（KEY_DOWN/UP）、`770`（TEXT_EDITING）、`771`（TEXT_INPUT）、
//! `772`（KEYMAP_CHANGED）、`1024..1027`（MOUSE_MOTION / BUTTON_DOWN / BUTTON_UP / WHEEL）、
//! `4096/4098/4099`（DROP_*），其余全交给 `Window.handleEvent`。**没有任何 finger/touch 分支**：
//! SDL 的触屏事件（`SDL_EVENT_FINGER_*`）MC 根本不读，所以手指点在屏幕上什么都不会发生。
//! 结论只有一条路可走——把触屏变成鼠标 + 键盘，喂进 MC 已经在听的那两个通道。
//!
//! 三条状态通道都得喂，缺一条就有一半功能静默失灵（都对着 `client2641.jar` 的字节码核过）：
//!
//! 1. **事件流**：`MouseHandler.onMove(window, x, y, dx, dy)` 在没抓鼠标时用绝对增量
//!    `x - xpos`，抓了鼠标（`InputConstants.grabMouse` → `SDL_SetWindowRelativeMouseMode`）
//!    之后只用 `dx/dy`。所以我们每个 motion 事件**同时**填绝对坐标和相对增量，两种状态都吃得下。
//!    `window == 0` 是被接受的（`if (window != 0 && window != handle()) return;`），但这里照旧
//!    填真实 windowID，免得 `Window.handleEvent` 那条兜底分支把我们的事件当别人的窗口丢掉。
//! 2. **键盘状态数组**：`InputConstants.isKeyDown(int)` 读的是 `SDL_GetKeyboardState()`，
//!    而 `SDL_PushEvent` **不更新** SDL 内部的按键数组（更新它的是 SDL 自己的内部 send 路径，
//!    那些符号在这个版本没导出，`exports.txt` 里只有 `SDL_SendAndroidBackButton` 之类）。
//!    MC 用它算 Shift/Ctrl 有没有按下——不写数组，背包的 Shift 快速转移这类操作就是死的。
//!    所以按下/抬起时直接把数组里那一格写成 1/0，与真键盘的写法一致。
//! 3. **修饰键掩码**：`SDLEventHandler.handleMouseButtonEvent` 构造 `MouseButtonInfo` 时取的是
//!    `SDLKeyboard.SDL_GetModState()`（现问，不看事件体），所以鼠标按键要带 Shift，必须
//!    `SDL_SetModState`。
//!
//! 文本走 `SDL_EVENT_TEXT_INPUT`：MC 从 `event.text().textString()` 取字符串，而
//! `SDL_AddEvent` 里的 `SDL_TransferTemporaryMemoryToEvent` 会把这个指针**接管**过去、
//! 事件出队时用 `SDL_free` 释放。所以字符串必须用 SDL 自己的 `SDL_malloc` 分配，且我们
//! 绝对不能再用完就 free——那是双重释放。
//!
//! 注入这件事本身不碰游戏本体：不改字节码、不打 mixin、不装 agent，MC 收到的就是
//! 一份「桌面上那种」鼠标键盘事件流。

#[cfg(target_os = "android")]
use core::ffi::{c_char, c_int, c_void};
use std::collections::BTreeMap;

/// 与崩溃目击者同一套 logcat 通道，前缀 `aurora-input`，方便和 `[aurora-boot]` 对齐着看。
#[cfg(target_os = "android")]
const LOG_INFO: c_int = 4;
#[cfg(target_os = "android")]
const LOG_ERROR: c_int = 6;
#[cfg(target_os = "android")]
const TAG: [u8; 13] = *b"aurora-input\0";

// ---------------------------------------------------------------------------
// 事件结构：照 SDL3 `include/SDL3/SDL_events.h`（我们重编时钉的那份 `4efb4a0`）
// ---------------------------------------------------------------------------

pub const EV_KEY_DOWN: u32 = 0x300;
pub const EV_KEY_UP: u32 = 0x301;
// 770 = TEXT_EDITING（输入法候选词的临时串）只列在这儿当契约说明：我们没有候选词窗口，
// 发它反而会让 MC 的聊天框留一段永远不消失的预览文本，所以一个常量都不留。
pub const EV_TEXT_INPUT: u32 = 0x303;
pub const EV_MOUSE_MOTION: u32 = 0x400;
pub const EV_MOUSE_BUTTON_DOWN: u32 = 0x401;
pub const EV_MOUSE_BUTTON_UP: u32 = 0x402;
pub const EV_MOUSE_WHEEL: u32 = 0x403;

/// `SDL_BUTTON_MASK(X) = 1u << ((X)-1)`（`SDL_mouse.h`）：左=1、中=2、右=4。
/// `MOTION.state` 里放的是**掩码**而不是按钮号，所以整层只留这一条算式，不留三份常量。
pub const fn button_mask(button: u8) -> u32 {
    1u32 << (button as u32 - 1)
}

pub const BTN_LEFT: u8 = 1;
pub const BTN_MIDDLE: u8 = 2;
pub const BTN_RIGHT: u8 = 3;

/// `SDL_Keymod` 里我们用得上的几位（`SDL_keycode.h:330` 起）。
pub const KMOD_LSHIFT: u16 = 0x0001;
pub const KMOD_RSHIFT: u16 = 0x0002;
pub const KMOD_LCTRL: u16 = 0x0040;
pub const KMOD_RCTRL: u16 = 0x0080;
pub const KMOD_LALT: u16 = 0x0100;

/// `SDL_Event` 的固定宽度：头文件末尾用 `Uint8 padding[128]` 钉死了 `sizeof(SDL_Event) == 128`，
/// 而 `SDL_AddEvent` 是按这个宽度 `SDL_copyp` 的，所以我们给的缓冲区必须整 128 字节。
pub const EVENT_BYTES: usize = 128;

/// `SDL_CommonEvent`：所有事件共有的头。`timestamp` 留 0，`SDL_PushEvent` 会自己填
/// （`if (!event->common.timestamp) event->common.timestamp = SDL_GetTicksNS();`）。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CommonEvent {
    pub kind: u32,
    pub reserved: u32,
    pub timestamp: u64,
    pub window_id: u32,
    pub which: u32,
}

/// `SDL_MouseMotionEvent`：`state` 是 `SDL_MouseButtonFlags`（Uint32），四个坐标都是 float。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct MotionEvent {
    pub kind: u32,
    pub reserved: u32,
    pub timestamp: u64,
    pub window_id: u32,
    pub which: u32,
    pub state: u32,
    pub x: f32,
    pub y: f32,
    pub xrel: f32,
    pub yrel: f32,
}

/// `SDL_MouseButtonEvent`：`button`(u8) + `down`(bool) + `clicks`(u8) + `padding`(u8)，然后才是坐标。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ButtonEvent {
    pub kind: u32,
    pub reserved: u32,
    pub timestamp: u64,
    pub window_id: u32,
    pub which: u32,
    pub button: u8,
    pub down: bool,
    pub clicks: u8,
    pub padding: u8,
    pub x: f32,
    pub y: f32,
}

/// `SDL_KeyboardEvent`。`mod` 在这个版本是 `Uint16`（`SDL_keycode.h:327`），后面紧跟
/// `raw`(Uint16) 与两个 bool——LWJGL 的绑定也是按 short 读的，这里必须对齐宽度，
/// 否则 MC 读到的 `repeat` 会偏两字节。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct KeyboardEvent {
    pub kind: u32,
    pub reserved: u32,
    pub timestamp: u64,
    pub window_id: u32,
    pub which: u32,
    pub scancode: i32,
    pub key: i32,
    pub mod_state: u16,
    pub raw: u16,
    pub down: bool,
    pub repeat: bool,
}

/// `SDL_TextInputEvent`：`text` 是指向 UTF-8 的裸指针，所有权交给事件队列（见文件头）。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TextInputEvent {
    pub kind: u32,
    pub reserved: u32,
    pub timestamp: u64,
    pub window_id: u32,
    pub text: *const u8,
}

/// `SDL_MouseWheelEvent`：MC 只读 `y`（`MouseHandler.onScroll(window, x, y)`，滚轮切快捷栏），
/// 但结构体宽度必须按整份布局给；`direction` 填 `SDL_MOUSEWHEEL_NORMAL = 0`（`SDL_mouse.h:129`），
/// `integer_*` 是 3.2.12 新加的「累计到整格」版本，一起填上免得游戏走另一条读取路径时拿到 0。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WheelEvent {
    pub kind: u32,
    pub reserved: u32,
    pub timestamp: u64,
    pub window_id: u32,
    pub which: u32,
    pub x: f32,
    pub y: f32,
    pub direction: i32,
    pub mouse_x: f32,
    pub mouse_y: f32,
    pub integer_x: i32,
    pub integer_y: i32,
}

/// `SDL_Event` 联合体。`bytes` 那一格既是 128 字节的占位，也是「先清零再按字段填」的入口。
#[repr(C)]
#[derive(Clone, Copy)]
pub union Event {
    pub kind: u32,
    pub common: CommonEvent,
    pub motion: MotionEvent,
    pub button: ButtonEvent,
    pub key: KeyboardEvent,
    pub text: TextInputEvent,
    pub wheel: WheelEvent,
    pub bytes: [u8; EVENT_BYTES],
}

const _: () = assert!(core::mem::size_of::<Event>() == EVENT_BYTES);

/// 造一个全零、只填了类型与 windowID 的事件。全零不是随手写的：`timestamp = 0` 是让
/// `SDL_PushEvent` 自己去取当前时间，`which = 0` 表示「不知道是哪个设备」，真虚拟设备也这么报。
///
/// 往联合体字段里**写**不需要 `unsafe`（这几个类型都是 `Copy`、没有 Drop），读才需要——
/// 所以下面这些构造函数是安全函数，测试里取字段时才写 `unsafe`。
fn blank(kind: u32, window_id: u32) -> Event {
    let mut ev = Event { bytes: [0u8; EVENT_BYTES] };
    ev.common = CommonEvent {
        kind,
        reserved: 0,
        timestamp: 0,
        window_id,
        which: 0,
    };
    ev
}

/// 鼠标移动：**绝对坐标与相对增量同时填**。MC 抓没抓鼠标走的是不同分支（见文件头第 1 条），
/// 只有两套都填才能在菜单里点得准、在游戏里也转得动视角。
pub fn motion_event(window_id: u32, x: f32, y: f32, dx: f32, dy: f32, held: u32) -> Event {
    let mut ev = blank(EV_MOUSE_MOTION, window_id);
    ev.motion.state = held;
    ev.motion.x = x;
    ev.motion.y = y;
    ev.motion.xrel = dx;
    ev.motion.yrel = dy;
    ev
}

/// 鼠标按键。`clicks` 填 1：MC 不读它（只读 `button`/`down`），但真鼠标也是单次点击就报 1。
pub fn button_event(window_id: u32, button: u8, down: bool, x: f32, y: f32) -> Event {
    let kind = if down { EV_MOUSE_BUTTON_DOWN } else { EV_MOUSE_BUTTON_UP };
    let mut ev = blank(kind, window_id);
    ev.button.button = button;
    ev.button.down = down;
    ev.button.clicks = 1;
    ev.button.x = x;
    ev.button.y = y;
    ev
}

/// 滚轮。`dy` 为正 = 向前推 = MC 里「向下翻」的符号约定按 SDL 原样传（MC 直接把它加到
/// `scrollY` 上，热键栏取模），所以「切下一格」在 Kotlin 侧给 -1。
pub fn wheel_event(window_id: u32, dx: f32, dy: f32, x: f32, y: f32) -> Event {
    let mut ev = blank(EV_MOUSE_WHEEL, window_id);
    ev.wheel.x = dx;
    ev.wheel.y = dy;
    ev.wheel.direction = 0; // SDL_MOUSEWHEEL_NORMAL
    ev.wheel.integer_x = dx.round() as i32;
    ev.wheel.integer_y = dy.round() as i32;
    ev.wheel.mouse_x = x;
    ev.wheel.mouse_y = y;
    ev
}

/// 键盘。`kind` 由 `down` 决定，`repeat` 只在下行时有意义——MC 的 `getKeyAction` 会把
/// 「下行且 repeat」报成 `-1`，这样按住不放不会重复触发一次性动作（比如 E 开背包）。
pub fn key_event(window_id: u32, scancode: u16, down: bool, repeat: bool, mod_state: u16) -> Event {
    let mut ev = blank(if down { EV_KEY_DOWN } else { EV_KEY_UP }, window_id);
    ev.key.scancode = i32::from(scancode);
    ev.key.key = keycode_of(scancode) as i32;
    ev.key.mod_state = mod_state;
    ev.key.raw = scancode;
    ev.key.down = down;
    ev.key.repeat = repeat;
    ev
}

/// 文本输入。`text` 必须是 `SDL_malloc` 出来的、以 0 结尾的 UTF-8，所有权交给事件队列。
pub fn text_event(window_id: u32, text: *const u8) -> Event {
    let mut ev = blank(EV_TEXT_INPUT, window_id);
    ev.text.text = text;
    ev
}

// ---------------------------------------------------------------------------
// scancode → keycode
// ---------------------------------------------------------------------------

/// `SDL_Keycode` 的高位基址：`SDLK_F3 = 0x4000003c = 0x40000000 | SDL_SCANCODE_F3`。
const KSCODE_BASE: u32 = 0x4000_0000;

/// 我们只会合成这批键，所以表里逐条写死、表外按 SDL 的规则回落到 `0x40000000 | scancode`。
/// 可打印的那几个是 ASCII（`SDLK_SPACE = 0x20`、`SDLK_RETURN = 0x0d`、`SDLK_a = 0x61`），
/// 直接按 scancode 算会算错，所以字母/数字这两段单独列出来。
pub fn keycode_of(scancode: u16) -> u32 {
    // 字母：SDL_SCANCODE_A=4 .. SDL_SCANCODE_Z=29 对应 'a'..='z'（HID 使用表就是字母序）。
    if (4..=29).contains(&scancode) {
        return u32::from(b'a') + (u32::from(scancode) - 4);
    }
    // 主键盘数字：SDL_SCANCODE_1=30 .. _9=38 是 '1'..'9'，而 _0=39 是 '0'——不能连着算，
    // 否则 39 会算出 0x3a（冒号）。
    if (30..=38).contains(&scancode) {
        return u32::from(b'1') + (u32::from(scancode) - 30);
    }
    match scancode {
        sc::ZERO => 0x30,
        sc::RETURN => 0x0d,
        sc::ESCAPE => 0x1b,
        sc::BACKSPACE => 0x08,
        sc::TAB => 0x09,
        sc::SPACE => 0x20,
        sc::SLASH => 0x2f,
        _ => KSCODE_BASE | u32::from(scancode),
    }
}

/// `SDL_Scancode` 里我们用到的那些，数值全抄自 `SDL_scancode.h`（`SDL_SCANCODE_1 = 30` 这种
/// 名字在别的 SDL3 快照里叫 `SDL_SCANCODE_KEY_1`，所以数值只能从钉死的那份头文件里取）。
pub mod sc {
    pub const A: u16 = 4;
    pub const C: u16 = 6;
    pub const D: u16 = 7;
    pub const E: u16 = 8;
    pub const F: u16 = 9;
    pub const Q: u16 = 20;
    pub const R: u16 = 21;
    pub const S: u16 = 22;
    pub const T: u16 = 23;
    pub const W: u16 = 26;
    pub const X: u16 = 27;
    pub const Z: u16 = 29;
    pub const ONE: u16 = 30;
    pub const TWO: u16 = 31;
    pub const THREE: u16 = 32;
    pub const FOUR: u16 = 33;
    pub const FIVE: u16 = 34;
    pub const SIX: u16 = 35;
    pub const SEVEN: u16 = 36;
    pub const EIGHT: u16 = 37;
    pub const NINE: u16 = 38;
    /// 头文件里叫 `SDL_SCANCODE_0`，Rust 标识符不能以数字开头，所以这里换个名字——
    /// 数值仍是 39，紧跟在 `_9 = 38` 后面（不是 40，40 是 RETURN）。
    pub const ZERO: u16 = 39;
    pub const RETURN: u16 = 40;
    pub const ESCAPE: u16 = 41;
    pub const BACKSPACE: u16 = 42;
    pub const TAB: u16 = 43;
    pub const SPACE: u16 = 44;
    /// `/`——聊天框里输指令就是它（`SDL_SCANCODE_SLASH = 56`，keycode 走 ASCII 0x2f）。
    pub const MINUS: u16 = 45;
    pub const EQUALS: u16 = 46;
    pub const SLASH: u16 = 56;
    pub const F3: u16 = 60;
    pub const F5: u16 = 62;
    pub const RIGHT: u16 = 79;
    pub const LEFT: u16 = 80;
    pub const DOWN: u16 = 81;
    pub const UP: u16 = 82;
    pub const LCTRL: u16 = 224;
    pub const LSHIFT: u16 = 225;
    pub const LALT: u16 = 226;
    pub const RCTRL: u16 = 228;
    pub const RSHIFT: u16 = 229;
}

// ---------------------------------------------------------------------------
// 触屏 → 鼠标/摇杆的映射（纯算术，桌面 cargo test 覆盖）
// ---------------------------------------------------------------------------

/// 视角拖拽 → 相对增量。这里做三件事：灵敏度缩放、单帧上限、以及把亚像素余数攒起来。
///
/// 为什么要有余数累加：手指一小段拖动经灵敏度缩常后常常不足 1.0，而 MC 的
/// `turnPlayer` 拿到的是 double，理论上不怕小数——但我们的坐标最终要进 `f32`，
/// 而且单帧步长越大越容易一次转过几十度。真正必须限幅的理由是**丢帧**：Android 的
/// `MotionEvent` 在快速拖动时会合批，一次回调能代表几百像素，不夹的话视角直接甩飞。
#[derive(Default)]
pub struct LookAccum {
    pub rest_x: f32,
    pub rest_y: f32,
}

pub fn look_step(
    raw_dx: f32,
    raw_dy: f32,
    sensitivity: f32,
    max_step: f32,
    accum: &mut LookAccum,
) -> (f32, f32) {
    let want_x = raw_dx * sensitivity + accum.rest_x;
    let want_y = raw_dy * sensitivity + accum.rest_y;
    let out_x = want_x.clamp(-max_step, max_step);
    let out_y = want_y.clamp(-max_step, max_step);
    accum.rest_x = want_x - out_x;
    accum.rest_y = want_y - out_y;
    (out_x, out_y)
}

/// 把「虚拟光标」的新位置夹在窗口里，并返回实际走到的增量。
///
/// 光标夹住时增量为 0，MC 那边就是「没动」——这与桌面上光标顶到窗口边缘的行为一致，
/// 但**视角不会因此停**：抓鼠标之后 MC 只用 `dx/dy`，所以我们照旧把限幅后的增量写进
/// `xrel/yrel`，夹的是绝对坐标、不是相对量。
pub fn clamp_cursor(cur: (f32, f32), dx: f32, dy: f32, width: f32, height: f32) -> (f32, f32, f32, f32) {
    let nx = (cur.0 + dx).clamp(0.0, width - 1.0);
    let ny = (cur.1 + dy).clamp(0.0, height - 1.0);
    (nx, ny, nx - cur.0, ny - cur.1)
}

// ---------------------------------------------------------------------------
// 可自定义映射：动作目录、键名、映射读写、按住集合折算（纯逻辑，桌面 cargo test 覆盖）
// ---------------------------------------------------------------------------

/// 一个覆盖层槽位绑定到什么。`Button` 走鼠标（破坏/放置/取方块这类 MC 本来就挂在鼠标上的），
/// `Key` 走 SDL scancode（其余全走键盘，MC 的键位表也是按 scancode 认的）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Binding {
    Button(u8),
    Key(u16),
}

impl Binding {
    pub fn kind_str(self) -> &'static str {
        match self {
            Binding::Button(_) => "button",
            Binding::Key(_) => "key",
        }
    }

    pub fn code(self) -> i64 {
        match self {
            Binding::Button(b) => i64::from(b),
            Binding::Key(k) => i64::from(k),
        }
    }
}

/// 一个可执行操作。`label`/`desc` 是直接显示在手机屏幕上的文案——用户要能在游戏里看到
/// 「这个按钮按下去会发生什么」，而不只是一串字母。
pub struct ActionSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub desc: &'static str,
    pub group: &'static str,
    /// `true` = 按住类（走路、疾跑、破坏方块），`false` = 点按类（背包、聊天、暂停）。
    pub hold: bool,
    pub default: Binding,
}

/// 全部可映射的操作。顺序就是「操作面板」里的显示顺序。
pub const ACTIONS: &[ActionSpec] = &[
    // 移动：摇杆按这四条绑定发键，所以把「前进」改成方向键也真的生效。
    ActionSpec { id: "forward", label: "前进", desc: "摇杆推前，默认 W", group: "移动", hold: true, default: Binding::Key(sc::W) },
    ActionSpec { id: "back", label: "后退", desc: "摇杆拉后，默认 S", group: "移动", hold: true, default: Binding::Key(sc::S) },
    ActionSpec { id: "left", label: "左移", desc: "平移，默认 A", group: "移动", hold: true, default: Binding::Key(sc::A) },
    ActionSpec { id: "right", label: "右移", desc: "平移，默认 D", group: "移动", hold: true, default: Binding::Key(sc::D) },
    // 姿态：飞行/潜行/疾跑都靠按住，MC 每帧读键盘状态数组。
    ActionSpec { id: "jump", label: "跳跃", desc: "跳跃；创造飞行时按住 = 上升", group: "姿态", hold: true, default: Binding::Key(sc::SPACE) },
    ActionSpec { id: "sneak", label: "潜行", desc: "按住不掉落方块边缘；飞行时按住 = 下降", group: "姿态", hold: true, default: Binding::Key(sc::LSHIFT) },
    ActionSpec { id: "sprint", label: "疾跑", desc: "按住加速跑（游泳也算）", group: "姿态", hold: true, default: Binding::Key(sc::LCTRL) },
    // 交互：这三个是鼠标键，「显示可执行操作」里要一眼看清哪个是破坏哪个是放置。
    ActionSpec { id: "attack", label: "破坏 / 攻击", desc: "按住持续挖方块、打怪", group: "交互", hold: true, default: Binding::Button(BTN_LEFT) },
    ActionSpec { id: "use", label: "放置 / 使用", desc: "放置方块、使用物品、和村民交易", group: "交互", hold: true, default: Binding::Button(BTN_RIGHT) },
    ActionSpec { id: "pick_block", label: "取方块", desc: "创造模式下取中 looking 的方块（中键）", group: "交互", hold: false, default: Binding::Button(BTN_MIDDLE) },
    // 界面
    ActionSpec { id: "inventory", label: "背包", desc: "开/关物品栏", group: "界面", hold: false, default: Binding::Key(sc::E) },
    ActionSpec { id: "chat", label: "聊天", desc: "打开聊天框（T）", group: "界面", hold: false, default: Binding::Key(sc::T) },
    ActionSpec { id: "command", label: "指令", desc: "打开聊天框并预填 /", group: "界面", hold: false, default: Binding::Key(sc::SLASH) },
    ActionSpec { id: "enter", label: "回车 / 提交", desc: "聊天框、命名框的确认；发指令的最后一下就是它", group: "界面", hold: false, default: Binding::Key(sc::RETURN) },
    ActionSpec { id: "pause", label: "暂停 / 返回", desc: "游戏内菜单，可从里面开对局域网开放+作弊", group: "界面", hold: false, default: Binding::Key(sc::ESCAPE) },
    ActionSpec { id: "drop", label: "丢弃", desc: "丢出手上物品（Q）", group: "界面", hold: false, default: Binding::Key(sc::Q) },
    ActionSpec { id: "debug", label: "调试屏", desc: "F3，看帧率、坐标、渲染后端", group: "界面", hold: false, default: Binding::Key(sc::F3) },
    ActionSpec { id: "perspective", label: "视角切换", desc: "第一/第三/侧面视角（F5）", group: "界面", hold: false, default: Binding::Key(sc::F5) },
    // 快捷栏
    ActionSpec { id: "slot_1", label: "第 1 格", desc: "切到快捷栏第 1 格", group: "快捷栏", hold: false, default: Binding::Key(sc::ONE) },
    ActionSpec { id: "slot_2", label: "第 2 格", desc: "切到快捷栏第 2 格", group: "快捷栏", hold: false, default: Binding::Key(sc::TWO) },
    ActionSpec { id: "slot_3", label: "第 3 格", desc: "切到快捷栏第 3 格", group: "快捷栏", hold: false, default: Binding::Key(sc::THREE) },
    ActionSpec { id: "slot_4", label: "第 4 格", desc: "切到快捷栏第 4 格", group: "快捷栏", hold: false, default: Binding::Key(sc::FOUR) },
    ActionSpec { id: "slot_5", label: "第 5 格", desc: "切到快捷栏第 5 格", group: "快捷栏", hold: false, default: Binding::Key(sc::FIVE) },
    ActionSpec { id: "slot_6", label: "第 6 格", desc: "切到快捷栏第 6 格", group: "快捷栏", hold: false, default: Binding::Key(sc::SIX) },
    ActionSpec { id: "slot_7", label: "第 7 格", desc: "切到快捷栏第 7 格", group: "快捷栏", hold: false, default: Binding::Key(sc::SEVEN) },
    ActionSpec { id: "slot_8", label: "第 8 格", desc: "切到快捷栏第 8 格", group: "快捷栏", hold: false, default: Binding::Key(sc::EIGHT) },
    ActionSpec { id: "slot_9", label: "第 9 格", desc: "切到快捷栏第 9 格", group: "快捷栏", hold: false, default: Binding::Key(sc::NINE) },
];

/// 分组顺序（面板按这个顺序排）。
pub const GROUPS: &[&str] = &["移动", "姿态", "交互", "界面", "快捷栏"];

pub fn find_action(id: &str) -> Option<&'static ActionSpec> {
    ACTIONS.iter().find(|a| a.id == id)
}

/// 摇杆四个方向对应的动作 id，固定成这四个；映射改的是它们的绑定，不是 id。
pub const STICK_IDS: [&str; 4] = ["forward", "back", "left", "right"];

pub fn is_stick_id(id: &str) -> bool {
    STICK_IDS.contains(&id)
}

/// 可选的鼠标键（映射编辑器里和键盘键一起列出来）。
pub const MOUSE_OPTIONS: &[(u8, &str)] = &[
    (BTN_LEFT, "鼠标左键"),
    (BTN_MIDDLE, "鼠标中键"),
    (BTN_RIGHT, "鼠标右键"),
];

/// 可选的键盘键。只列**映射得过来还说得清**的那些：MC 的键位表里这些都有对应项，
/// 全表 400 多个 scancode 列出来用户也选不动。
pub const KEY_OPTIONS: &[(u16, &str)] = &[
    (sc::W, "W"), (sc::A, "A"), (sc::S, "S"), (sc::D, "D"), (sc::Q, "Q"), (sc::E, "E"),
    (sc::R, "R"), (sc::F, "F"), (sc::T, "T"), (sc::Z, "Z"), (sc::X, "X"), (sc::C, "C"),
    (sc::SPACE, "空格"), (sc::TAB, "Tab"), (sc::ESCAPE, "Esc"), (sc::RETURN, "回车"),
    (sc::BACKSPACE, "退格"), (sc::SLASH, "/"), (sc::MINUS, "-"), (sc::EQUALS, "="),
    (sc::LSHIFT, "左 Shift"), (sc::RSHIFT, "右 Shift"), (sc::LCTRL, "左 Ctrl"), (sc::RCTRL, "右 Ctrl"),
    (sc::LALT, "左 Alt"), (sc::UP, "↑"), (sc::DOWN, "↓"), (sc::LEFT, "←"), (sc::RIGHT, "→"),
    (sc::F3, "F3"), (sc::F5, "F5"),
];

/// scancode → 显示名。不在表里的字母/数字也能显示，因为 HID 使用表里那两段是连续的。
pub fn key_name(scancode: u16) -> String {
    if let Some((_, name)) = KEY_OPTIONS.iter().find(|(c, _)| *c == scancode) {
        return (*name).to_string();
    }
    if (4..=29).contains(&scancode) {
        return ((b'a' + (scancode - 4) as u8) as char).to_uppercase().to_string();
    }
    if (30..=39).contains(&scancode) {
        return if scancode == sc::ZERO {
            "0".to_string()
        } else {
            ((b'1' + (scancode - 30) as u8) as char).to_string()
        };
    }
    format!("键{scancode}")
}

pub fn binding_name(binding: Binding) -> String {
    match binding {
        Binding::Button(b) => MOUSE_OPTIONS
            .iter()
            .find(|(n, _)| *n == b)
            .map(|(_, s)| (*s).to_string())
            .unwrap_or_else(|| format!("鼠标键{b}")),
        Binding::Key(k) => key_name(k),
    }
}

/// scancode 对应的修饰键掩码；非修饰键返回 0。按住 Shift/Ctrl 时既要用它当键（MC 的
/// `InputConstants.isKeyDown`），也要它进 `SDL_SetModState`（鼠标事件现问这个），
/// 所以这一份折算表是两条通道共用的依据。
pub fn kmod_of(scancode: u16) -> u16 {
    match scancode {
        sc::LSHIFT => KMOD_LSHIFT,
        sc::RSHIFT => KMOD_RSHIFT,
        sc::LCTRL => KMOD_LCTRL,
        sc::RCTRL => KMOD_RCTRL,
        sc::LALT => KMOD_LALT,
        _ => 0,
    }
}

/// 摇杆向量折算成方向。返回 `(x, y)`，取值 -1/0/1：`y = -1` 是前（屏幕坐标向下才是后），
/// `x = 1` 是右。死区按向量长度算，所以手指抖在原点附近不会误触发走路。
pub fn stick_axes(vec_x: f32, vec_y: f32, dead_zone: f32) -> (i8, i8) {
    if vec_x * vec_x + vec_y * vec_y <= dead_zone * dead_zone {
        return (0, 0);
    }
    let x = if vec_x.abs() >= dead_zone {
        if vec_x > 0.0 {
            1
        } else {
            -1
        }
    } else {
        0
    };
    let y = if vec_y.abs() >= dead_zone {
        if vec_y < 0.0 {
            -1
        } else {
            1
        }
    } else {
        0
    };
    (x, y)
}

/// 摇杆该按住哪两个移动动作。映射改的是 id 对应的 scancode，这里只出 id，所以改成方向键也走同一条路。
pub fn stick_target_ids(vec_x: f32, vec_y: f32, dead_zone: f32) -> Vec<&'static str> {
    let (x, y) = stick_axes(vec_x, vec_y, dead_zone);
    let mut out = Vec::with_capacity(2);
    match y {
        -1 => out.push("forward"),
        1 => out.push("back"),
        _ => {}
    }
    match x {
        -1 => out.push("left"),
        1 => out.push("right"),
        _ => {}
    }
    out
}

/// 目标按住集合 vs 当前按住集合，算出要新按下和要松开的（都按 id 顺序稳定，方便日志对账）。
pub fn press_diff(desired: &[&'static str], held: &[&'static str]) -> (Vec<&'static str>, Vec<&'static str>) {
    let press: Vec<&'static str> = desired.iter().copied().filter(|d| !held.contains(d)).collect();
    let release: Vec<&'static str> = held.iter().copied().filter(|h| !desired.contains(h)).collect();
    (press, release)
}

/// 默认映射（`overrides` 为空时的生效表）。
pub fn default_keymap() -> BTreeMap<&'static str, Binding> {
    ACTIONS.iter().map(|a| (a.id, a.default)).collect()
}

/// 生效映射 = 默认 + 覆盖。
pub fn effective_keymap(overrides: &BTreeMap<&'static str, Binding>) -> BTreeMap<&'static str, Binding> {
    let mut map = default_keymap();
    for (id, b) in overrides {
        if find_action(id).is_some() {
            map.insert(id, *b);
        }
    }
    map
}

/// 存档用的映射：只写和默认不一样的条目，这样默认表改了旧存档也不会把过时的键塞回来。
pub fn keymap_json(overrides: &BTreeMap<&'static str, Binding>) -> String {
    let obj: serde_json::Map<String, serde_json::Value> = overrides
        .iter()
        .map(|(id, b)| {
            (
                (*id).to_string(),
                serde_json::json!({ "kind": b.kind_str(), "code": b.code() }),
            )
        })
        .collect();
    serde_json::Value::Object(obj).to_string()
}

/// 读存档。认不出的动作名、认不出的 kind、越界的 code 一律丢掉——键位表是用户能改的，
/// 改坏了最多是「这个键没反应」，不该让整份映射失效。
pub fn parse_keymap(text: &str) -> BTreeMap<&'static str, Binding> {
    let mut out = BTreeMap::new();
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(text) else {
        return out;
    };
    for (name, value) in map {
        let Some(spec) = find_action(&name) else { continue };
        let kind = value.get("kind").and_then(|v| v.as_str()).unwrap_or("");
        let code = value.get("code").and_then(|v| v.as_i64()).unwrap_or(-1);
        let binding = match kind {
            "button" if (1..=31).contains(&code) => Binding::Button(code as u8),
            "key" if (1..768).contains(&code) => Binding::Key(code as u16),
            _ => continue,
        };
        if binding != spec.default {
            out.insert(spec.id, binding);
        }
    }
    out
}

/// 「显示可执行操作」的数据源：每个动作一行，带分组、说明、当前绑定与全部候选项。
/// Kotlin 侧只管渲染这份 JSON，语义都在 Rust，换键逻辑才有 `cargo test` 兜着。
pub fn catalog_json(overrides: &BTreeMap<&'static str, Binding>) -> String {
    let map = effective_keymap(overrides);
    let options: Vec<serde_json::Value> = MOUSE_OPTIONS
        .iter()
        .map(|(b, name)| serde_json::json!({ "kind": "button", "code": i64::from(*b), "name": name }))
        .chain(
            KEY_OPTIONS
                .iter()
                .map(|(c, name)| serde_json::json!({ "kind": "key", "code": i64::from(*c), "name": name })),
        )
        .collect();
    let actions: Vec<serde_json::Value> = ACTIONS
        .iter()
        .map(|a| {
            let bound = map.get(a.id).copied().unwrap_or(a.default);
            serde_json::json!({
                "id": a.id,
                "label": a.label,
                "desc": a.desc,
                "group": a.group,
                "hold": a.hold,
                "kind": bound.kind_str(),
                "code": bound.code(),
                "name": binding_name(bound),
                "default": { "kind": a.default.kind_str(), "code": a.default.code(), "name": binding_name(a.default) },
            })
        })
        .collect();
    serde_json::json!({
        "groups": GROUPS,
        "actions": actions,
        "options": options,
        "stick": STICK_IDS,
    })
    .to_string()
}

// ---------------------------------------------------------------------------
// 安卓侧：找 SDL、注入、JNI 出口
// ---------------------------------------------------------------------------

#[cfg(target_os = "android")]
mod imp {
    use super::*;
    use std::sync::{Mutex, OnceLock};

    extern "C" {
        fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
        fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }

    const RTLD_NOW: c_int = 0x2;
    const RTLD_NOLOAD: c_int = 0x4;

    type PushEventFn = unsafe extern "C" fn(*mut Event) -> bool;
    type GetKeyboardFocusFn = unsafe extern "C" fn() -> *mut c_void;
    type GetWindowIdFn = unsafe extern "C" fn(*mut c_void) -> u32;
    type GetKeyboardStateFn = unsafe extern "C" fn(*mut i32) -> *mut u8;
    type GetWindowSizeFn = unsafe extern "C" fn(*mut c_void, *mut c_int, *mut c_int);
    type SetModStateFn = unsafe extern "C" fn(u16);
    type SdlMallocFn = unsafe extern "C" fn(usize) -> *mut c_void;

    /// 一次解析、之后只读。`None` 表示「已经试过，没成」，不会反复重试——注入层在
    /// 每个触摸回调上都会被调，解析失败要立刻说得清楚，而不是每帧重新 dlopen。
    static API: std::sync::OnceLock<Option<Api>> = std::sync::OnceLock::new();

    struct Api {
        push: PushEventFn,
        keyboard_focus: GetKeyboardFocusFn,
        window_id: GetWindowIdFn,
        keyboard_state: GetKeyboardStateFn,
        window_size: GetWindowSizeFn,
        set_mods: SetModStateFn,
        malloc: SdlMallocFn,
        /// 是「已在进程里的同一份 SDL3」（RTLD_NOLOAD 命中）还是新加载的一份。
        /// 前者才是对的：两份 SDL3 会有两个事件队列，游戏永远读不到我们的事件。
        reused: bool,
    }

    fn sym(handle: *mut c_void, name: &[u8]) -> *mut c_void {
        let mut buf = [0u8; 40];
        let n = name.len().min(buf.len() - 1);
        buf[..n].copy_from_slice(&name[..n]);
        unsafe { dlsym(handle, buf.as_ptr().cast::<c_char>()) }
    }

    fn log(prio: c_int, msg: &str) {
        let mut buf = [0u8; 256];
        let n = msg.len().min(buf.len() - 1);
        buf[..n].copy_from_slice(&msg.as_bytes()[..n]);
        unsafe {
            __android_log_write(prio, TAG.as_ptr().cast::<c_char>(), buf.as_ptr().cast::<c_char>());
        }
    }

    /// 先 `RTLD_NOLOAD` 按 soname 找**已经装上**的那一份（`SDLActivity.getLibraries()` 已经
    /// `System.loadLibrary("SDL3")` 过），找不到才退化成真加载，并把走了哪条路写进日志——
    /// 「拿到第二份 SDL3」的表现是所有事件都注入成功但游戏一点反应都没有，必须一眼能分辨。
    fn resolve() -> Option<Api> {
        let name = b"libSDL3.so\0";
        let (handle, reused) = unsafe {
            let h = dlopen(name.as_ptr().cast::<c_char>(), RTLD_NOW | RTLD_NOLOAD);
            if h.is_null() {
                (dlopen(name.as_ptr().cast::<c_char>(), RTLD_NOW), false)
            } else {
                (h, true)
            }
        };
        if handle.is_null() {
            log(LOG_ERROR, "dlopen libSDL3.so 失败：输入注入层没装上，触屏不会有反应");
            return None;
        }
        let api = unsafe {
            let push = sym(handle, b"SDL_PushEvent\0");
            let focus = sym(handle, b"SDL_GetKeyboardFocus\0");
            let wid = sym(handle, b"SDL_GetWindowID\0");
            let kstate = sym(handle, b"SDL_GetKeyboardState\0");
            let wsize = sym(handle, b"SDL_GetWindowSize\0");
            let mods = sym(handle, b"SDL_SetModState\0");
            let malloc = sym(handle, b"SDL_malloc\0");
            if push.is_null()
                || focus.is_null()
                || wid.is_null()
                || kstate.is_null()
                || wsize.is_null()
                || mods.is_null()
                || malloc.is_null()
            {
                // 七个符号少一个都不干：少了 keyboard_state 就是「按键事件推进去了但
                // InputConstants.isKeyDown 永远是 false」，走路没反应却看不出原因。
                log(
                    LOG_ERROR,
                    &format!(
                        "SDL3 符号缺失 push={} focus={} wid={} kstate={} wsize={} mods={} malloc={}",
                        !push.is_null(),
                        !focus.is_null(),
                        !wid.is_null(),
                        !kstate.is_null(),
                        !wsize.is_null(),
                        !mods.is_null(),
                        !malloc.is_null()
                    ),
                );
                return None;
            }
            Api {
                push: core::mem::transmute::<*mut c_void, PushEventFn>(push),
                keyboard_focus: core::mem::transmute::<*mut c_void, GetKeyboardFocusFn>(focus),
                window_id: core::mem::transmute::<*mut c_void, GetWindowIdFn>(wid),
                keyboard_state: core::mem::transmute::<*mut c_void, GetKeyboardStateFn>(kstate),
                window_size: core::mem::transmute::<*mut c_void, GetWindowSizeFn>(wsize),
                set_mods: core::mem::transmute::<*mut c_void, SetModStateFn>(mods),
                malloc: core::mem::transmute::<*mut c_void, SdlMallocFn>(malloc),
                reused,
            }
        };
        log(
            LOG_INFO,
            &format!(
                "输入注入层已接上 SDL3（{}），七个符号齐",
                if reused { "RTLD_NOLOAD 命中同一份" } else { "注意：新加载了一份" }
            ),
        );
        Some(api)
    }

    fn api() -> Option<&'static Api> {
        API.get_or_init(resolve).as_ref()
    }

    /// 当前拿键盘焦点的窗口 ID；没窗口（游戏还没建窗口）就是 0，而 0 也被 MC 接受。
    fn window_id(a: &Api) -> u32 {
        unsafe {
            let w = (a.keyboard_focus)();
            if w.is_null() {
                0
            } else {
                (a.window_id)(w)
            }
        }
    }

    fn push(a: &Api, ev: &Event) -> bool {
        // SDL3 的 SDL_PushEvent 会往传进来的那块内存里补 timestamp（为 0 时取当前 ticks），
        // 所以不能给只读指针——拷一份可写的给它，顺带让调用方 reuse 同一份模板也安全。
        let mut owned = *ev;
        unsafe { (a.push)(&mut owned) }
    }

    /// `SDL_GetKeyboardState` 返回的是 `SDL_NUM_SCANCODES` 长的 bool 数组，且**同一个进程里就是
    /// 一份**——MC 的 `InputConstants.isKeyDown` 拿到的是同一块内存的视图，所以这里写进去
    /// 它就是读得到。`SDL_PushEvent` 不碰这块，因此必须我们自己写。
    unsafe fn set_key_state(a: &Api, scancode: u16, down: bool) {
        let mut count = 0i32;
        let base = (a.keyboard_state)(&mut count);
        if base.is_null() || count <= 0 {
            return;
        }
        let idx = usize::from(scancode);
        if idx < count as usize {
            *base.add(idx) = u8::from(down);
        }
    }

    /// `mods` 由调用方（Kotlin 覆盖层）给，**不能在这里顺手清零**：MC 的
    /// `handleMouseButtonEvent` 是从全局 mod 状态里取修饰键的，Kotlin 刚 `nativeSetMods`
    /// 完 Shift，这里一发按键就把 Shift 抹掉，「Shift+左键破方块」就永远不成立。
    fn send_key(scancode: u16, down: bool, repeat: bool, mods: u16) -> bool {
        let Some(a) = api() else { return false };
        let ev = key_event(window_id(a), scancode, down, repeat, mods);
        unsafe {
            set_key_state(a, scancode, down);
            (a.set_mods)(mods);
        }
        push(a, &ev)
    }
    // ---- 运行时状态：映射、按住集合、光标、调参 ----

    /// 生效映射、当前按住的槽位、虚拟光标与手感参数放一处。Kotlin 只报「摇杆推到哪、
    /// 手指拖了多少像素、哪个动作被按下/松开」，**具体发什么事件由这里定**——换键这件事
    /// 一旦落到 UI 层就没法用 `cargo test` 兜住了。
    #[derive(Default)]
    struct Runtime {
        overrides: BTreeMap<&'static str, Binding>,
        held: Vec<&'static str>,
        cursor: (f32, f32),
        buttons: u32,
        mods: u16,
        sens: f32,
        max_step: f32,
        dead_zone: f32,
        invert_y: bool,
        look: LookAccum,
    }

    const DEFAULT_SENS: f32 = 0.55;
    const DEFAULT_MAX_STEP: f32 = 45.0;
    const DEFAULT_DEAD_ZONE: f32 = 0.28;

    impl Runtime {
        /// 0 或负数表示「没设过」，退回默认值——Kotlin 的 SharedPreferences 冷启动就是空的。
        fn tuning(&self) -> (f32, f32, f32, bool) {
            (
                if self.sens > 0.0 { self.sens } else { DEFAULT_SENS },
                if self.max_step > 0.0 { self.max_step } else { DEFAULT_MAX_STEP },
                if self.dead_zone > 0.0 { self.dead_zone } else { DEFAULT_DEAD_ZONE },
                self.invert_y,
            )
        }

        fn binding(&self, id: &str) -> Option<Binding> {
            let spec = find_action(id)?;
            Some(self.overrides.get(spec.id).copied().unwrap_or(spec.default))
        }

        /// 掩码每次从 `held` 重算，不搞「按下的时候 |= 、松开的时候 &=」——那种写法一旦
        /// 有一次松开事件丢在后台切换里就永久漂了，而 Android 切后台正是最容易丢回调的地方。
        fn refresh_masks(&mut self) {
            let mut mods = 0u16;
            let mut buttons = 0u32;
            for id in &self.held {
                match self.binding(id) {
                    Some(Binding::Key(k)) => mods |= kmod_of(k),
                    Some(Binding::Button(b)) if b >= 1 => buttons |= button_mask(b),
                    _ => {}
                }
            }
            self.mods = mods;
            self.buttons = buttons;
        }
    }

    fn rt() -> &'static Mutex<Runtime> {
        static RT: OnceLock<Mutex<Runtime>> = OnceLock::new();
        RT.get_or_init(|| Mutex::new(Runtime::default()))
    }

    /// 锁中毒照样用：里面的东西就是几个 `Vec` 和浮点，中毒最坏是「某个键还挂在按住列表里」，
    /// 而 `nativeReleaseAll` 本来就是补这一刀的，没必要因为别处 panic 就把输入整个关掉。
    fn lock() -> std::sync::MutexGuard<'static, Runtime> {
        rt().lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    unsafe fn emit(a: &Api, state: &Runtime, binding: Binding, down: bool) -> bool {
        match binding {
            Binding::Key(k) => send_key(k, down, false, state.mods),
            Binding::Button(b) => {
                // 先摆 mod 状态再推点击：MC 的 `handleMouseButtonEvent` 是现问
                // `SDL_GetModState()` 的，事件体里那个字段它不看。
                (a.set_mods)(state.mods);
                let ev = button_event(window_id(a), b, down, state.cursor.0, state.cursor.1);
                push(a, &ev)
            }
        }
    }

    /// 窗口像素尺寸。MC 建的窗口就是 Surface 尺寸，但**不能拿 View 的尺寸当它**：
    /// 状态栏/挖孔会让两者差一截，光标按 View 尺寸夹就会点不到右下角的按钮。
    fn window_dims(a: &Api) -> (u32, u32) {
        let w = unsafe { (a.keyboard_focus)() };
        if w.is_null() {
            return (0, 0);
        }
        let (mut width, mut height) = (0i32, 0i32);
        unsafe { (a.window_size)(w, &mut width, &mut height) };
        (width.max(0) as u32, height.max(0) as u32)
    }

    fn java_string(env: &mut jni::JNIEnv<'_>, text: String) -> jni::sys::jstring {
        env.new_string(text)
            .map(|s| s.into_raw())
            .unwrap_or(std::ptr::null_mut())
    }

    /// 注入层是否已经接上 SDL3（false 就别摆控件了，摆上去也是死键）。
    #[no_mangle]
    pub extern "system" fn Java_com_aurora_launcher_SdlMinecraftActivity_nativeInputReady(
        _env: jni::JNIEnv<'_>,
        _class: jni::objects::JClass<'_>,
    ) -> bool {
        api().is_some()
    }

    /// 一句话状态，给 logcat 与「输入诊断」那行用：「点了没反应」要能当场分辨是
    /// SDL3 没接上、窗口没焦点，还是事件推进去了但游戏没动。
    #[no_mangle]
    pub extern "system" fn Java_com_aurora_launcher_SdlMinecraftActivity_nativeInputState(
        env: jni::JNIEnv<'_>,
        _class: jni::objects::JClass<'_>,
    ) -> jni::sys::jstring {
        let mut env = env;
        let text = match api() {
            None => "注入层未就绪：SDL3 没接上".to_string(),
            Some(a) => {
                let (width, height) = window_dims(a);
                let state = lock();
                let (sens, max_step, dead, invert) = state.tuning();
                format!(
                    "注入层就绪（{}），windowID={}，窗口={}x{}，光标=({:.0},{:.0})，按住={}，改过的键={}，灵敏度={:.2}/夹幅={:.0}/死区={:.2}/Y反转={}",
                    if a.reused { "同一份 SDL3" } else { "另一份 SDL3！" },
                    window_id(a),
                    width,
                    height,
                    state.cursor.0,
                    state.cursor.1,
                    state.held.join("+"),
                    state.overrides.len(),
                    sens,
                    max_step,
                    dead,
                    invert
                )
            }
        };
        java_string(&mut env, text)
    }

    /// 打包成 `(宽 << 32) | 高`，Kotlin 一次调用拿到窗口尺寸做坐标换算（0 表示还没建窗口）。
    #[no_mangle]
    pub extern "system" fn Java_com_aurora_launcher_SdlMinecraftActivity_nativeWindowSize(
        _env: jni::JNIEnv<'_>,
        _class: jni::objects::JClass<'_>,
    ) -> jni::sys::jlong {
        let Some(a) = api() else { return 0 };
        let (width, height) = window_dims(a);
        ((u64::from(width) << 32) | u64::from(height)) as jni::sys::jlong
    }

    /// 当前虚拟光标位置，把两个 float 的位模式打包进一个 long 送过去
    /// （高 32 = x，低 32 = y）。指针模式要把光标画在屏幕上，而**夹取是在这边做的**，
    /// 所以坐标只能从这里回读——Kotlin 自己算一份就会出现「画的和点的不一致」。
    #[no_mangle]
    pub extern "system" fn Java_com_aurora_launcher_SdlMinecraftActivity_nativeCursorGet(
        _env: jni::JNIEnv<'_>,
        _class: jni::objects::JClass<'_>,
    ) -> jni::sys::jlong {
        let state = lock();
        let x = i64::from(state.cursor.0.to_bits());
        let y = i64::from(state.cursor.1.to_bits());
        (x << 32) | (y & 0xffff_ffff)
    }

    #[no_mangle]
    pub extern "system" fn Java_com_aurora_launcher_SdlMinecraftActivity_nativeSetTuning(
        _env: jni::JNIEnv<'_>,
        _class: jni::objects::JClass<'_>,
        sensitivity: jni::sys::jfloat,
        max_step: jni::sys::jfloat,
        dead_zone: jni::sys::jfloat,
        invert_y: jni::sys::jint,
    ) -> bool {
        let mut state = lock();
        state.sens = sensitivity;
        state.max_step = max_step;
        state.dead_zone = dead_zone;
        state.invert_y = invert_y != 0;
        true
    }

    /// 摇杆。传向量而不是四个 bool：叠键/让位的判断放在这里，斜向推到底就是同时按两个键。
    #[no_mangle]
    pub extern "system" fn Java_com_aurora_launcher_SdlMinecraftActivity_nativeStickMove(
        _env: jni::JNIEnv<'_>,
        _class: jni::objects::JClass<'_>,
        vec_x: jni::sys::jfloat,
        vec_y: jni::sys::jfloat,
    ) -> bool {
        let Some(a) = api() else { return false };
        let mut state = lock();
        let (_, _, dead, _) = state.tuning();
        let target = stick_target_ids(vec_x, vec_y, dead);
        // 只在四个移动键之间做让位，别的槽位（按住疾跑、背包 Shift）不能被子摇杆回中顺手松开。
        let held_stick: Vec<&'static str> = state.held.iter().copied().filter(|h| is_stick_id(h)).collect();
        let (press, release) = press_diff(&target, &held_stick);
        for id in release {
            if let Some(binding) = state.binding(id) {
                state.held.retain(|h| *h != id);
                state.refresh_masks();
                unsafe { emit(a, &state, binding, false) };
            }
        }
        for id in press {
            if let Some(binding) = state.binding(id) {
                state.held.push(id);
                state.refresh_masks();
                unsafe { emit(a, &state, binding, true) };
            }
        }
        true
    }

    /// 视角拖动：灵敏度、单帧夹幅、亚像素余数都在 `look_step` 里，这里只负责发事件。
    /// 绝对坐标照发（光标不动），相对增量是给抓了鼠标的 MC 用的。
    #[no_mangle]
    pub extern "system" fn Java_com_aurora_launcher_SdlMinecraftActivity_nativeLook(
        _env: jni::JNIEnv<'_>,
        _class: jni::objects::JClass<'_>,
        raw_dx: jni::sys::jfloat,
        raw_dy: jni::sys::jfloat,
    ) -> bool {
        let Some(a) = api() else { return false };
        let mut state = lock();
        let (sens, max_step, _, invert_y) = state.tuning();
        let dy = if invert_y { -raw_dy } else { raw_dy };
        let (step_x, step_y) = look_step(raw_dx, dy, sens, max_step, &mut state.look);
        let ev = motion_event(
            window_id(a),
            state.cursor.0,
            state.cursor.1,
            step_x,
            step_y,
            state.buttons,
        );
        push(a, &ev)
    }

    /// 指针模式：虚拟光标挪一格。夹在窗口里，并把**实际走到的**增量写进 `xrel/yrel`。
    #[no_mangle]
    pub extern "system" fn Java_com_aurora_launcher_SdlMinecraftActivity_nativeCursorMove(
        _env: jni::JNIEnv<'_>,
        _class: jni::objects::JClass<'_>,
        dx: jni::sys::jfloat,
        dy: jni::sys::jfloat,
    ) -> bool {
        let Some(a) = api() else { return false };
        let mut state = lock();
        let (width, height) = window_dims(a);
        let (nx, ny, real_dx, real_dy) = if width > 1 && height > 1 {
            clamp_cursor(state.cursor, dx, dy, width as f32, height as f32)
        } else {
            // 窗口还没建（游戏刚起）：先不夹，免得光标被钉在 (0,0) 出不来。
            let nx = state.cursor.0 + dx;
            let ny = state.cursor.1 + dy;
            (nx, ny, nx - state.cursor.0, ny - state.cursor.1)
        };
        state.cursor = (nx, ny);
        let ev = motion_event(window_id(a), nx, ny, real_dx, real_dy, state.buttons);
        push(a, &ev)
    }

    /// 滚轮（两指划、快捷栏 +/- 面板）。坐标用当前光标，MC 的 `onScroll` 只看窗口。
    #[no_mangle]
    pub extern "system" fn Java_com_aurora_launcher_SdlMinecraftActivity_nativeWheel(
        _env: jni::JNIEnv<'_>,
        _class: jni::objects::JClass<'_>,
        dx: jni::sys::jfloat,
        dy: jni::sys::jfloat,
    ) -> bool {
        let Some(a) = api() else { return false };
        let state = lock();
        let ev = wheel_event(window_id(a), dx, dy, state.cursor.0, state.cursor.1);
        push(a, &ev)
    }

    /// 按动作 id 发事件——映射改的是 id 背后的 scancode/鼠标键，所以 Kotlin 那边
    /// 「破坏方块」这个按钮永远不用知道用户把它换成了什么。
    #[no_mangle]
    pub extern "system" fn Java_com_aurora_launcher_SdlMinecraftActivity_nativeAction(
        mut env: jni::JNIEnv<'_>,
        _class: jni::objects::JClass<'_>,
        id: jni::objects::JString<'_>,
        down: jni::sys::jboolean,
    ) -> bool {
        let Some(a) = api() else { return false };
        let Ok(value) = env.get_string(&id) else {
            return false;
        };
        let name = value.to_string_lossy().to_string();
        let Some(spec) = find_action(&name) else {
            log(LOG_ERROR, &format!("未知动作 {name}：映射表里没这条，按钮不会有任何反应"));
            return false;
        };
        let pressed = down != 0;
        let mut state = lock();
        let already = state.held.iter().any(|h| *h == spec.id);
        if pressed && already {
            // 已经按着：Android 的重绘/双指抢占可能把 down 送两遍，重发一遍 down
            // 会让 MC 的按键数组多写一次 1（无害），但日志会被刷满，所以直接吞掉。
            return true;
        }
        let Some(binding) = state.binding(spec.id) else {
            return false;
        };
        if pressed {
            state.held.push(spec.id);
        } else {
            state.held.retain(|h| *h != spec.id);
        }
        state.refresh_masks();
        unsafe { emit(a, &state, binding, pressed) }
    }

    /// 松开所有按住的槽位。切后台、弹窗、失焦、退出游戏前都要调一次，否则会「卡键」：
    /// 玩家回到游戏发现角色一直在往前跑。
    #[no_mangle]
    pub extern "system" fn Java_com_aurora_launcher_SdlMinecraftActivity_nativeReleaseAll(
        _env: jni::JNIEnv<'_>,
        _class: jni::objects::JClass<'_>,
    ) -> bool {
        let Some(a) = api() else { return false };
        let mut state = lock();
        let held = std::mem::take(&mut state.held);
        let mut ok = true;
        for id in held {
            if let Some(binding) = state.binding(id) {
                state.refresh_masks();
                ok &= unsafe { emit(a, &state, binding, false) };
            }
        }
        state.held.clear();
        state.refresh_masks();
        unsafe { (a.set_mods)(0) };
        ok
    }

    /// 「显示可执行操作」面板的数据：动作名、说明、当前绑定、候选键，全在一份 JSON 里。
    #[no_mangle]
    pub extern "system" fn Java_com_aurora_launcher_SdlMinecraftActivity_nativeActionCatalog(
        env: jni::JNIEnv<'_>,
        _class: jni::objects::JClass<'_>,
    ) -> jni::sys::jstring {
        let mut env = env;
        let state = lock();
        java_string(&mut env, catalog_json(&state.overrides))
    }

    /// 改一条绑定。`kind` 0 = 键盘 scancode，1 = 鼠标键。
    /// 换键时如果这个槽位正按着，先用**旧**绑定发一次抬起，否则旧键会永远卡在下行状态。
    #[no_mangle]
    pub extern "system" fn Java_com_aurora_launcher_SdlMinecraftActivity_nativeSetBinding(
        mut env: jni::JNIEnv<'_>,
        _class: jni::objects::JClass<'_>,
        id: jni::objects::JString<'_>,
        kind: jni::sys::jint,
        code: jni::sys::jint,
    ) -> bool {
        let Ok(value) = env.get_string(&id) else {
            return false;
        };
        let name = value.to_string_lossy().to_string();
        let Some(spec) = find_action(&name) else {
            let _ = env.throw_new(
                "java/lang/IllegalArgumentException",
                format!("未知动作 {name}"),
            );
            return false;
        };
        let code = code.max(0);
        let binding = if kind == 1 {
            Binding::Button(code as u8)
        } else {
            Binding::Key(code as u16)
        };
        let mut state = lock();
        if state.held.iter().any(|h| *h == spec.id) {
            if let Some(old) = state.binding(spec.id) {
                state.held.retain(|h| *h != spec.id);
                state.refresh_masks();
                unsafe { emit_raw_binding(&state, old, false) };
            }
        }
        if binding == spec.default {
            state.overrides.remove(spec.id);
        } else {
            state.overrides.insert(spec.id, binding);
        }
        state.refresh_masks();
        log(
            LOG_INFO,
            &format!("映射 {} → {}", spec.label, binding_name(binding)),
        );
        true
    }

    /// 不带 `Api` 的发射（`nativeSetBinding` 里要在改表中途发一个 up，那时 `api()` 已借出）。
    unsafe fn emit_raw_binding(state: &Runtime, binding: Binding, down: bool) -> bool {
        let Some(a) = api() else { return false };
        emit(a, state, binding, down)
    }

    /// 当前映射（只含改过的条目），Kotlin 存进 SharedPreferences。
    #[no_mangle]
    pub extern "system" fn Java_com_aurora_launcher_SdlMinecraftActivity_nativeKeymapJson(
        env: jni::JNIEnv<'_>,
        _class: jni::objects::JClass<'_>,
    ) -> jni::sys::jstring {
        let mut env = env;
        let state = lock();
        java_string(&mut env, keymap_json(&state.overrides))
    }

    /// 恢复映射。先松所有键再换表——旧键位按着不放的话，换完表它就再也松不掉了
    /// （松开要按 id 查新绑定，发出去的是新键）。
    #[no_mangle]
    pub extern "system" fn Java_com_aurora_launcher_SdlMinecraftActivity_nativeKeymapApply(
        mut env: jni::JNIEnv<'_>,
        _class: jni::objects::JClass<'_>,
        json: jni::objects::JString<'_>,
    ) -> bool {
        let Ok(value) = env.get_string(&json) else {
            return false;
        };
        let text = value.to_string_lossy().to_string();
        let parsed = parse_keymap(&text);
        let mut state = lock();
        let stale = std::mem::take(&mut state.held);
        state.overrides = parsed;
        state.refresh_masks();
        unsafe {
            if let Some(a) = api() {
                (a.set_mods)(0);
                let _ = a;
            }
        }
        if !stale.is_empty() {
            log(LOG_ERROR, &format!("换映射时松开了 {} 个按住的槽位", stale.len()));
        }
        true
    }

    /// 送一段文本进 MC 的输入框（聊天/改名/命令）。用 `SDL_EVENT_TEXT_INPUT`，
    /// MC 的 `SDLEventHandler` 分派表里 771 就是它。
    #[no_mangle]
    pub extern "system" fn Java_com_aurora_launcher_SdlMinecraftActivity_nativePushText(
        mut env: jni::JNIEnv<'_>,
        _class: jni::objects::JClass<'_>,
        text: jni::objects::JString<'_>,
    ) -> bool {
        let Some(a) = api() else { return false };
        let read = match env.get_string(&text) {
            Ok(value) => value,
            Err(_) => return false,
        };
        let bytes: Vec<u8> = read.to_string_lossy().as_bytes().to_vec();
        if bytes.is_empty() {
            return false;
        }
        // 用 SDL 的分配器拷一份，然后把所有权交给事件队列（见文件头）：
        // SDL_AddEvent 会把这个指针登记成事件的临时内存，出队时 SDL_free。
        let cap = bytes.len() + 1;
        let slot = unsafe { (a.malloc)(cap) };
        if slot.is_null() {
            log(LOG_ERROR, "SDL_malloc 失败，文本没送进去");
            return false;
        }
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), slot.cast::<u8>(), bytes.len());
            *slot.cast::<u8>().add(bytes.len()) = 0;
        }
        let ev = text_event(window_id(a), slot.cast::<u8>());
        if push(a, &ev) {
            true
        } else {
            // 只有 push 失败时才由我们归还；成功之后这块内存已经归事件队列所有。
            log(LOG_ERROR, "SDL_PushEvent 拒绝了文本事件");
            false
        }
    }
}

// ---------------------------------------------------------------------------
// 测试：结构布局与映射都是「错了就整条输入报废」的那类，逐条钉住
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// 字段偏移直接对着 C 头写死。64 位平台上 aarch64/x86-64 的 `repr(C)` 布局一致，
    /// 所以这条断言在桌面上就能替真机把关（armv7 是指针 4 字节，布局不同，故只在 64 位上跑）。
    #[cfg(target_pointer_width = "64")]
    #[test]
    fn event_layout_matches_sdl_header() {
        assert_eq!(core::mem::size_of::<CommonEvent>(), 24);
        assert_eq!(core::mem::offset_of!(MotionEvent, state), 24);
        assert_eq!(core::mem::offset_of!(MotionEvent, x), 28);
        assert_eq!(core::mem::offset_of!(MotionEvent, yrel), 40);
        assert_eq!(core::mem::offset_of!(ButtonEvent, button), 24);
        assert_eq!(core::mem::offset_of!(ButtonEvent, down), 25);
        assert_eq!(core::mem::offset_of!(ButtonEvent, x), 28);
        assert_eq!(core::mem::offset_of!(KeyboardEvent, scancode), 24);
        assert_eq!(core::mem::offset_of!(KeyboardEvent, key), 28);
        assert_eq!(core::mem::offset_of!(KeyboardEvent, mod_state), 32);
        assert_eq!(core::mem::offset_of!(KeyboardEvent, raw), 34);
        assert_eq!(core::mem::offset_of!(KeyboardEvent, down), 36);
        assert_eq!(core::mem::offset_of!(KeyboardEvent, repeat), 37);
        assert_eq!(core::mem::offset_of!(WheelEvent, x), 24);
        assert_eq!(core::mem::offset_of!(WheelEvent, direction), 32);
        assert_eq!(core::mem::offset_of!(WheelEvent, integer_y), 48);
        assert_eq!(core::mem::size_of::<WheelEvent>(), 56);
        assert_eq!(core::mem::offset_of!(TextInputEvent, text), 24);
        assert_eq!(core::mem::size_of::<Event>(), 128);
    }

    #[test]
    fn key_event_carries_both_type_and_down() {
        let down = key_event(7, sc::W, true, false, 0);
        let up = key_event(7, sc::W, false, false, 0);
        assert_eq!(unsafe { down.kind }, EV_KEY_DOWN);
        assert_eq!(unsafe { up.kind }, EV_KEY_UP);
        assert_eq!(unsafe { down.key.down }, true);
        assert_eq!(unsafe { up.key.down }, false);
        // windowID 与 scancode 不能互相踩：MC 用 windowID 判归属、用 scancode 找键位。
        assert_eq!(unsafe { down.key.window_id }, 7);
        assert_eq!(unsafe { down.key.scancode }, 26);
    }

    #[test]
    fn keycodes_follow_sdl3_printable_rule() {
        // 可打印的是 ASCII 本体，函数键与修饰键才带 0x40000000 基址。
        assert_eq!(keycode_of(sc::A), 0x61);
        assert_eq!(keycode_of(sc::SPACE), 0x20);
        assert_eq!(keycode_of(sc::RETURN), 0x0d);
        assert_eq!(keycode_of(sc::ESCAPE), 0x1b);
        assert_eq!(keycode_of(sc::SLASH), 0x2f);
        assert_eq!(keycode_of(sc::ONE), 0x31);
        assert_eq!(keycode_of(sc::NINE), 0x39);
        // 数字段是 1..9 连着 0，若按「30..=39 连续算」会把 0 算成 0x3a（冒号）。
        assert_eq!(keycode_of(sc::ZERO), 0x30);
        assert_eq!(keycode_of(sc::F3), 0x4000_003c);
        assert_eq!(keycode_of(sc::LSHIFT), 0x4000_0000 | 225);
    }

    #[test]
    fn stick_axes_point_forward_not_down() {
        // 屏幕上方向是向下的，所以 vec_y < 0 才是「前」。
        assert_eq!(stick_axes(0.0, -1.0, 0.25), (0, -1));
        assert_eq!(stick_axes(0.9, 0.9, 0.25), (1, 1));
        assert_eq!(stick_axes(0.1, -0.1, 0.25), (0, 0));
        // 死区按向量长度算：斜向 0.2/0.2 的抖动不该被当成走路。
        assert_eq!(stick_axes(0.2, 0.2, 0.28), (0, 0));
    }

    #[test]
    fn stick_targets_are_action_ids_not_scancodes() {
        // 关键：摇杆输出的是 id，映射改的是 id 背后的键，所以这两件事互不影响。
        assert_eq!(stick_target_ids(0.0, -1.0, 0.25), vec!["forward"]);
        assert_eq!(stick_target_ids(1.0, 1.0, 0.25), vec!["back", "right"]);
        assert!(stick_target_ids(0.0, 0.0, 0.25).is_empty());
        for id in ["forward", "back", "left", "right"] {
            assert!(is_stick_id(id), "{id} 必须在移动槽位里");
            assert!(matches!(find_action(id).map(|a| a.default), Some(Binding::Key(_))));
        }
        assert!(!is_stick_id("attack"));
    }

    #[test]
    fn press_diff_only_touches_what_changed() {
        let (press, release) = press_diff(&["forward", "right"], &["forward", "sprint"]);
        assert_eq!(press, vec!["right"]);
        // 松开的必须包含别的槽位（疾跑），摇杆回中不能把它顺手松开——这条由调用方
        // 只在移动槽位集合里做差来保证，这里钉的是差集本身算得对。
        assert_eq!(release, vec!["sprint"]);
        let (press, release) = press_diff(&["forward"], &["forward"]);
        assert!(press.is_empty() && release.is_empty());
    }

    #[test]
    fn look_step_clamps_and_keeps_remainder() {
        let mut acc = LookAccum::default();
        // 快速拖动被合批成一大段时，单帧只允许转 max_step，剩下的进余数下一帧继续走。
        let (dx, _) = look_step(600.0, 0.0, 0.5, 40.0, &mut acc);
        assert_eq!(dx, 40.0);
        assert!(acc.rest_x > 200.0);
        let (dx2, _) = look_step(0.0, 0.0, 0.5, 40.0, &mut acc);
        assert_eq!(dx2, 40.0);
        // 夹剩的余数不能丢：下一帧没有新拖动，也要把上一段继续走完。
        let mut acc = LookAccum::default();
        let mut sum = 0.0;
        for _ in 0..3 {
            sum += look_step(0.4, 0.0, 1.0, 40.0, &mut acc).0;
        }
        assert!((sum - 1.2).abs() < 0.01);
    }

    #[test]
    fn cursor_clamps_inside_window() {
        let (x, y, dx, dy) = clamp_cursor((10.0, 10.0), 3000.0, -3000.0, 2608.0, 1200.0);
        assert_eq!(x, 2607.0);
        assert_eq!(y, 0.0);
        assert_eq!(dx, 2597.0);
        assert_eq!(dy, -10.0);
    }

    #[test]
    fn motion_event_fills_both_absolute_and_relative() {
        // 这是整件事的核心：MC 抓没抓鼠标走的是两条不同分支，两者都得有值。
        let ev = motion_event(3, 700.0, 400.0, 12.0, -5.0, button_mask(BTN_LEFT) | button_mask(BTN_RIGHT));
        let m = unsafe { ev.motion };
        assert_eq!(m.kind, EV_MOUSE_MOTION);
        assert_eq!((m.x, m.y), (700.0, 400.0));
        assert_eq!((m.xrel, m.yrel), (12.0, -5.0));
        assert_eq!(m.state, 5);
    }

    #[test]
    fn modifier_scancodes_carry_their_own_keymod_bit() {
        // 掩码是从「按住的动作」现算的（见 imp::Runtime::refresh_masks 的理由），
        // 而算的依据就是这张表——非修饰键必须给 0，否则随便按个 W 都会把 Shift 点亮。
        assert_eq!(kmod_of(sc::LSHIFT), KMOD_LSHIFT);
        assert_eq!(kmod_of(sc::RCTRL), KMOD_RCTRL);
        assert_eq!(kmod_of(sc::LALT), KMOD_LALT);
        assert_eq!(kmod_of(sc::W), 0);
        assert_eq!(kmod_of(sc::SPACE), 0);
    }

    #[test]
    fn every_action_has_a_unique_remappable_default() {
        let mut ids: Vec<&str> = ACTIONS.iter().map(|a| a.id).collect();
        ids.sort_unstable();
        let before = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), before, "动作 id 重复会让 nativeAction 找错槽位");
        assert_eq!(before, 27, "动作总数变了要同步改这里，顺便提醒 Wiki 那一页要重写");
        for spec in ACTIONS {
            assert!(find_action(spec.id).map(|a| a.default).is_some());
            assert!(!spec.label.is_empty() && !spec.desc.is_empty(), "{} 的屏幕文案是空的", spec.id);
            assert!(GROUPS.contains(&spec.group), "{} 的分组不在表里", spec.group);
        }
        // 三个鼠标动作是「破坏/放置/取方块」的默认答案，改了就等于改手感。
        assert_eq!(button_mask(BTN_LEFT), 1, "左键掩码必须是 1，不是按钮号 1<<1");
        assert_eq!(button_mask(BTN_MIDDLE), 2);
        assert_eq!(button_mask(BTN_RIGHT), 4);
        assert_eq!(find_action("attack").map(|a| a.default), Some(Binding::Button(BTN_LEFT)));
        assert_eq!(find_action("use").map(|a| a.default), Some(Binding::Button(BTN_RIGHT)));
        assert_eq!(
            find_action("pick_block").map(|a| a.default),
            Some(Binding::Button(BTN_MIDDLE))
        );
    }

    #[test]
    fn key_names_follow_the_picker_and_the_arithmetic_fallback() {
        assert_eq!(binding_name(Binding::Key(sc::W)), "W");
        assert_eq!(binding_name(Binding::Key(sc::SPACE)), "空格");
        assert_eq!(binding_name(Binding::Key(sc::LSHIFT)), "左 Shift");
        // 表外的字母/数字走算的：字母 4..=29、数字 30..=39，且 39 是 0 不是冒号。
        assert_eq!(key_name(sc::C), "C");
        assert_eq!(key_name(34), "5");
        assert_eq!(key_name(sc::ZERO), "0");
        assert_eq!(binding_name(Binding::Button(BTN_RIGHT)), "鼠标右键");
    }

    #[test]
    fn keymap_roundtrip_keeps_only_the_overrides() {
        let mut map = BTreeMap::new();
        map.insert("attack", Binding::Key(sc::F));
        map.insert("sneak", Binding::Key(sc::LCTRL));
        let text = keymap_json(&map);
        let back = parse_keymap(&text);
        assert_eq!(back, map, "改过的键存出去再读回来必须一模一样");
        // 与默认相同的条目不该留在存档里——默认表改了，存档也不会把过时的键塞回来。
        let mut same = BTreeMap::new();
        same.insert("forward", Binding::Key(sc::W));
        assert!(parse_keymap(&keymap_json(&same)).is_empty());
    }

    #[test]
    fn broken_keymap_entries_are_dropped_not_fatal() {
        // 键位表是用户能改的，也可能被半截写入。坏条目最多是那条没生效，不能整份失效。
        let text = r#"{
            "attack": {"kind": "button", "code": 3},
            "no_such_action": {"kind": "key", "code": 26},
            "chat": {"kind": "mouse", "code": 1},
            "jump": {"kind": "key", "code": -5},
            "drop": {"kind": "key", "code": 20}
        }"#;
        let parsed = parse_keymap(text);
        assert_eq!(parsed.get("attack"), Some(&Binding::Button(BTN_RIGHT)), "合法条目要留下");
        // drop 的默认就是 Q = scancode 20（HID 使用表按字母序，Q 不是 16），同默认就不占存档。
        assert_eq!(sc::Q, 20, "scancode 改了这里要一起改，真机上错一位就是按键串味");
        assert!(!parsed.contains_key("drop"), "与默认相同的条目要丢掉，别占着存档");
        assert!(!parsed.contains_key("no_such_action"));
        assert!(!parsed.contains_key("chat"));
        assert!(!parsed.contains_key("jump"));
        assert!(parse_keymap("不是 JSON").is_empty());
    }

    #[test]
    fn catalog_json_carries_labels_bindings_and_options() {
        // 这是「屏幕上显示可执行操作」的数据源，字段少一个面板就少一列。
        let mut map = BTreeMap::new();
        map.insert("use", Binding::Key(sc::RSHIFT));
        let value: serde_json::Value = serde_json::from_str(&catalog_json(&map)).unwrap();
        assert_eq!(value["groups"].as_array().unwrap().len(), GROUPS.len());
        assert_eq!(value["actions"].as_array().unwrap().len(), ACTIONS.len());
        let use_row = value["actions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == "use")
            .unwrap();
        assert_eq!(use_row["name"], "右 Shift", "已改的槽位要显示生效值而不是默认值");
        assert_eq!(use_row["default"]["name"], "鼠标右键", "同时要给出默认值，面板才有「恢复默认」");
        assert_eq!(use_row["desc"].as_str().unwrap().contains("放置"), true);
        assert!(value["options"].as_array().unwrap().len() > MOUSE_OPTIONS.len() + KEY_OPTIONS.len() - 2);
        assert_eq!(value["stick"].as_array().unwrap().len(), STICK_IDS.len());
    }
}
