//! Aurora AI 伙伴：启动器内置的本地回环服务 + LLM 代理。
//!
//! - 游戏内的 Companion 模组通过 `-Daurora.ai.port/token` 拿到回环端口与令牌，
//!   把观察事件和对话请求发到 `http://127.0.0.1:<port>`；
//! - 启动器负责调用 OpenAI 兼容的 LLM 接口，API Key 只在这里使用
//!   （DPAPI 加密落盘，绝不写日志）；
//! - 玩家操作事件进入 `data_dir/ai/memory/<player>.json`，作为伙伴的“记忆”。
//!
//! 「自我意识」是伙伴的人格设定：它有名字、性格和对玩家习惯的记忆，
//! 但不是真正的意识；它也不会替玩家操作游戏。

use crate::{auth, read_settings, write_settings, Emitter};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
    thread,
    time::Duration,
};

const MAX_BODY: usize = 256 * 1024;
const REMARK_COOLDOWN: u64 = 240;
const MEMORY_EVENT_CAP: usize = 60;

#[derive(Debug, Clone, Serialize)]
pub struct AiSettingsView {
    pub enabled: bool,
    pub base_url: String,
    pub model: String,
    pub key_set: bool,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AiReply {
    pub reply: String,
}

#[derive(Debug, Clone, Serialize)]
struct AiLogPayload {
    line: String,
}

struct AiRuntime {
    port: u16,
    token: String,
    stop: Arc<AtomicBool>,
}

static RUNTIME: OnceLock<Mutex<Option<Arc<AiRuntime>>>> = OnceLock::new();

fn runtime_slot() -> &'static Mutex<Option<Arc<AiRuntime>>> {
    RUNTIME.get_or_init(|| Mutex::new(None))
}

fn default_ai_base_url() -> String {
    "https://api.deepseek.com".to_string()
}

fn default_ai_model() -> String {
    "deepseek-chat".to_string()
}

/// 智谱 BigModel（GLM 狐娘）OpenAI 兼容地址：`<base>/chat/completions` 即
/// `https://open.bigmodel.cn/api/paas/v4/chat/completions`。
const ZHIPU_BASE_URL: &str = "https://open.bigmodel.cn/api/paas/v4";
/// 智谱 GLM 的默认模型；用户把接口地址填成智谱而模型留空时用它。
const ZHIPU_DEFAULT_MODEL: &str = "glm-5.4";

fn default_ai_name() -> String {
    "小七".to_string()
}

fn is_zhipu_base(base_url: &str) -> bool {
    base_url.to_ascii_lowercase().contains("bigmodel.cn")
}

fn default_model_for(base_url: &str) -> String {
    if is_zhipu_base(base_url) {
        ZHIPU_DEFAULT_MODEL.to_string()
    } else {
        default_ai_model()
    }
}

/// 智能伙伴可执行的游戏动作（由 Rust 侧从玩家话语里解析，模组侧落地执行）。
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct AiAction {
    /// none / follow / stop / come / look / explore / pickup / collect / fight / craft / auto
    pub action: String,
    /// 目标：采集的方块类别（log/stone/coal_ore/...）或合成的物品 id（minecraft:stick ...）
    pub target: String,
    pub count: u32,
}

impl AiAction {
    fn none() -> Self {
        Self {
            action: "none".to_string(),
            target: String::new(),
            count: 0,
        }
    }

    fn of(action: &str) -> Self {
        Self {
            action: action.to_string(),
            target: String::new(),
            count: 0,
        }
    }

    fn describe(&self) -> String {
        match self.action.as_str() {
            "follow" => "跟随玩家".to_string(),
            "stop" => "原地待命".to_string(),
            "come" => "传送回玩家身边".to_string(),
            "look" => "看向玩家".to_string(),
            "explore" => "在附近自行探索".to_string(),
            "pickup" => "拾取附近的掉落物并交给玩家".to_string(),
            "collect" => {
                let what = if self.target.is_empty() {
                    "附近材料".to_string()
                } else {
                    self.target.clone()
                };
                format!("收集材料「{what}」x{}", self.count.max(1))
            }
            "fight" => "攻击附近怪物".to_string(),
            "craft" => format!("合成物品「{}」x{}", self.target, self.count.max(1)),
            "auto" => "进入自主探索模式".to_string(),
            _ => "无".to_string(),
        }
    }
}

fn contains_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| haystack.contains(needle))
}

/// 从一段话里找出第一个正整数（"做4个火把" → 4）并在 1..=64 内夹住。
fn first_number(text: &str) -> Option<u32> {
    let mut current = String::new();
    for ch in text.chars() {
        if ch.is_ascii_digit() {
            current.push(ch);
        } else if !current.is_empty() {
            break;
        }
    }
    current.parse::<u32>().ok().map(|n| n.clamp(1, 64))
}

/// 找出消息里显式写的 `minecraft:xxx` 物品 id。
fn explicit_item_id(text: &str) -> Option<String> {
    let prefix = "minecraft:";
    let start = text.find(prefix)?;
    let rest = &text[start + prefix.len()..];
    let suffix: String = rest
        .chars()
        .take_while(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '.' | '/' | '-')
        })
        .collect();
    if suffix.is_empty() {
        None
    } else {
        Some(format!("{prefix}{suffix}"))
    }
}

const CRAFT_TARGETS: &[(&[&str], &str)] = &[
    (&["木棍", "stick"], "minecraft:stick"),
    (&["木板", "planks"], "minecraft:oak_planks"),
    (&["工作台", "crafting_table"], "minecraft:crafting_table"),
    (&["木镐", "wooden_pickaxe"], "minecraft:wooden_pickaxe"),
    (&["石镐", "stone_pickaxe"], "minecraft:stone_pickaxe"),
    (&["铁镐", "iron_pickaxe"], "minecraft:iron_pickaxe"),
    (&["木剑", "wooden_sword"], "minecraft:wooden_sword"),
    (&["石剑", "stone_sword"], "minecraft:stone_sword"),
    (&["木斧", "wooden_axe"], "minecraft:wooden_axe"),
    (&["石斧", "stone_axe"], "minecraft:stone_axe"),
    (&["木锹", "木铲", "wooden_shovel"], "minecraft:wooden_shovel"),
    (&["石锹", "石铲", "stone_shovel"], "minecraft:stone_shovel"),
    (&["火把", "torch"], "minecraft:torch"),
    (&["箱子", "chest"], "minecraft:chest"),
    (&["熔炉", "furnace"], "minecraft:furnace"),
];

const COLLECT_TARGETS: &[(&[&str], &str)] = &[
    (&["原木", "木头", "砍树", "log", "wood"], "log"),
    (&["煤矿", "煤炭", "煤", "coal"], "coal_ore"),
    (&["铁矿", "铁", "iron"], "iron_ore"),
    (&["钻石", "diamond"], "diamond_ore"),
    (&["圆石", "石头", "stone"], "stone"),
    (&["矿", "矿石", "ore"], "ore"),
    (&["泥土", "土", "dirt"], "dirt"),
    (&["沙子", "沙", "sand"], "sand"),
];

/// 把玩家的一句话解析成伙伴要执行的动作（关键词路由；LLM 只负责陪聊与确认）。
fn plan_action(message: &str) -> AiAction {
    let text = message.to_lowercase();
    if text.trim().is_empty() {
        return AiAction::none();
    }
    if contains_any(&text, &["自己玩", "自己去玩", "自行", "自动", "挂机", "自由活动", "随便玩", "auto", "free play"]) {
        return AiAction::of("auto");
    }
    if contains_any(&text, &["停下", "停止", "待命", "别动", "别跟", "stop", "stay", "wait"]) {
        return AiAction::of("stop");
    }
    if contains_any(&text, &["跟随", "跟着", "跟上", "follow"]) {
        return AiAction::of("follow");
    }
    if contains_any(&text, &["过来", "回来", "回我", "回到我", "回身边", "come here", "come"]) {
        return AiAction::of("come");
    }
    if contains_any(&text, &["探索", "逛逛", "转转", "四处看看", "探险", "explore", "wander"]) {
        return AiAction::of("explore");
    }
    if contains_any(&text, &["看我", "look"]) {
        return AiAction::of("look");
    }
    if contains_any(&text, &["合成", "制作", "做一把", "做一个", "做一点", "做点", "做个", "craft", "make a"]) {
        let mut action = AiAction::of("craft");
        action.count = first_number(&text).unwrap_or(1);
        action.target = explicit_item_id(&text)
            .or_else(|| {
                CRAFT_TARGETS
                    .iter()
                    .find(|(keys, _)| contains_any(&text, keys))
                    .map(|(_, id)| (*id).to_string())
            })
            .unwrap_or_default();
        if action.target.is_empty() {
            return AiAction::none();
        }
        return action;
    }
    if contains_any(&text, &["打怪", "攻击", "战斗", "杀怪", "打僵尸", "怪物", "fight", "attack", "kill"]) {
        return AiAction::of("fight");
    }
    if contains_any(&text, &["拾取", "捡起", "捡东西", "捡物品", "捡掉落", "收集物品", "收集掉落", "pickup", "pick up"]) {
        let mut action = AiAction::of("pickup");
        action.count = first_number(&text).unwrap_or(4);
        return action;
    }
    if contains_any(&text, &["收集", "采集", "砍树", "砍木头", "挖矿", "挖石头", "挖方块", "collect", "gather", "mine"]) {
        let mut action = AiAction::of("collect");
        action.count = first_number(&text).unwrap_or(4);
        action.target = COLLECT_TARGETS
            .iter()
            .find(|(keys, _)| contains_any(&text, keys))
            .map(|(_, id)| (*id).to_string())
            .unwrap_or_default();
        return action;
    }
    AiAction::none()
}

// AppSettings 中的字段由 lib.rs 持有；这里只做读取辅助。
pub fn ensure_server(app: &tauri::AppHandle, player: &str) -> Result<Vec<String>, String> {
    let mut guard = runtime_slot().lock().map_err(|_| "AI 服务状态异常")?;
    if let Some(runtime) = guard.as_ref() {
        if !runtime.stop.load(Ordering::SeqCst) {
            return Ok(jvm_args(runtime.port, &runtime.token, player));
        }
    }
    let listener =
        TcpListener::bind("127.0.0.1:0").map_err(|e| format!("绑定本地回环端口失败：{e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let token = random_token();
    let stop = Arc::new(AtomicBool::new(false));
    let app_handle = app.clone();
    let stop_for_thread = Arc::clone(&stop);
    thread::spawn(move || {
        accept_loop(listener, app_handle, stop_for_thread);
    });
    let runtime = Arc::new(AiRuntime {
        port,
        token: token.clone(),
        stop,
    });
    *guard = Some(Arc::clone(&runtime));
    let _ = app.emit(
        "ai-log",
        AiLogPayload {
            line: format!("[AI] 伙伴服务已就绪：127.0.0.1:{port}"),
        },
    );
    Ok(jvm_args(port, &token, player))
}

fn jvm_args(port: u16, token: &str, player: &str) -> Vec<String> {
    // 必须是单个 `-Dkey=value` 参数。拆成两个元素会让端口号被 JVM
    // 当作主类名（"找不到或无法加载主类 8123"，进程 exit 1）。
    vec![
        format!("-Daurora.ai.port={port}"),
        format!("-Daurora.ai.token={token}"),
        format!("-Daurora.ai.player={player}"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jvm_args_are_well_formed_d_flags() {
        let args = jvm_args(8123, "tok", "玩家");
        assert_eq!(args.len(), 3);
        for arg in &args {
            assert!(arg.starts_with("-Daurora.ai."), "{arg}");
            let (_, value) = arg
                .split_once('=')
                .unwrap_or_else(|| panic!("-D 参数必须带 = 值：{arg}"));
            assert!(!value.is_empty());
        }
        assert_eq!(args[0], "-Daurora.ai.port=8123");
        assert_eq!(args[2], "-Daurora.ai.player=玩家");
    }

    #[test]
    fn companion_package_follows_instance_loader_and_version() {
        // Fabric 1.21.1 → 1.21.1 包。
        let fabric = pick_companion_package("fabric", "1.21.1").expect("fabric 1.21.1 应命中");
        assert_eq!(fabric.loader, "fabric");
        assert_eq!(fabric.filename, "aurora-companion-1.0.2.jar");
        assert!(fabric.url.contains("v0.7.4.7"));
        // Fabric 1.21.4 → 1.21.4 专用包（不能被 1.21 通用前缀抢走）。
        let fabric14 = pick_companion_package("fabric", "1.21.4").expect("fabric 1.21.4 应命中");
        assert_eq!(fabric14.loader, "fabric");
        assert_eq!(fabric14.filename, "xiaoqi-companion-1.0.2.jar");
        assert!(fabric14.url.contains("v0.7.4.7"));
        // Forge 1.20.1 → Forge 包（用户「我的新世界」实例场景）。
        let forge = pick_companion_package("forge", "1.20.1").expect("forge 1.20.1 应命中");
        assert_eq!(forge.loader, "forge");
        assert_eq!(forge.filename, "aurora-companion-forge-1.20.1-1.0.2.jar");
        assert!(forge.url.contains("v0.7.4.7"));
        // Forge 1.20.1 子版本也命中。
        assert!(pick_companion_package("forge", "1.20.1-47.4.28").is_some());
        // 不支持组合返回 None。
        assert!(pick_companion_package("forge", "1.21.1").is_none());
        assert!(pick_companion_package("fabric", "1.20.1").is_none());
        assert!(pick_companion_package("neoforge", "1.20.1").is_none());
        // SHA256 占位不允许进入发布状态（构建完成后由真实哈希替换）。
        for package in &COMPANION_PACKAGES {
            assert_eq!(
                package.sha256.len(),
                64,
                "{} 的 SHA256 应为 64 位十六进制",
                package.note
            );
        }
    }
}

fn random_token() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let digest = Sha256::digest(format!(
        "aurora-ai:{}:{}",
        now.as_nanos(),
        std::process::id()
    ));
    hex_short(&digest, 32)
}

fn hex_short(digest: &[u8], length: usize) -> String {
    digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
        .chars()
        .take(length)
        .collect()
}

fn accept_loop(listener: TcpListener, app: tauri::AppHandle, stop: Arc<AtomicBool>) {
    listener
        .set_nonblocking(false)
        .expect("listener set_nonblocking");
    loop {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        match listener.accept() {
            Ok((stream, _)) => {
                let app = app.clone();
                let stop = Arc::clone(&stop);
                thread::spawn(move || {
                    let _ = handle_connection(stream, app, stop);
                });
            }
            Err(_) => {
                thread::sleep(Duration::from_millis(120));
            }
        }
    }
}

fn handle_connection(
    mut stream: TcpStream,
    app: tauri::AppHandle,
    stop: Arc<AtomicBool>,
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(15)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    reader.read_line(&mut request_line)?;
    let mut content_length = 0usize;
    let mut authorized = false;
    let expected = {
        let guard = runtime_slot().lock().ok();
        guard.and_then(|slot| slot.as_ref().map(|runtime| runtime.token.clone()))
    };
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            break;
        }
        let lower = trimmed.to_ascii_lowercase();
        if let Some(value) = lower.strip_prefix("content-length:") {
            content_length = value.trim().parse().unwrap_or(0);
        }
        if let Some(value) = lower.strip_prefix("authorization: bearer ") {
            if let Some(expected) = expected.as_ref() {
                authorized = value.trim() == *expected;
            }
        }
    }
    if content_length > MAX_BODY {
        return respond(&mut stream, 413, "{\"error\":\"body too large\"}");
    }
    let mut body = vec![0u8; content_length];
    reader.read_exact(&mut body)?;
    let body = String::from_utf8_lossy(&body).to_string();

    let path = request_line
        .split_whitespace()
        .nth(1)
        .unwrap_or("/")
        .to_string();

    if !authorized {
        return respond(&mut stream, 401, "{\"error\":\"unauthorized\"}");
    }
    if stop.load(Ordering::SeqCst) {
        return respond(&mut stream, 503, "{\"error\":\"shutting down\"}");
    }

    let parsed: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    let player = parsed
        .get("player")
        .and_then(|item| item.as_str())
        .unwrap_or("Player")
        .to_string();

    let (status, payload) = tauri::async_runtime::block_on(async {
        match path.as_str() {
            "/hello" => {
                let mode = if parsed
                    .get("singleplayer")
                    .and_then(|item| item.as_bool())
                    .unwrap_or(false)
                {
                    "单机"
                } else {
                    "多人服务器"
                };
                let greeting = chat_reply(
                &app,
                &player,
                &format!(
                    "玩家 {player} 刚刚进入世界（{mode}）。作为伙伴，用一两句话打招呼并表明你会陪着 TA。不要列出功能。"
                ),
            )
            .await
            .unwrap_or_else(|error| format!("（小七在线，但有点迷糊：{error}）"));
                (200, json!({ "greeting": greeting }))
            }
            "/observe" => {
                let remark = handle_observe(&app, &player, &parsed).await;
                (200, json!({ "remark": remark.unwrap_or_default() }))
            }
            "/chat" => {
                let message = parsed
                    .get("message")
                    .and_then(|item| item.as_str())
                    .unwrap_or("")
                    .to_string();
                let action = plan_action(&message);
                let instruction = if action.action == "none" {
                    format!("玩家对你说：「{message}」。请回应。")
                } else {
                    format!(
                        "玩家对你说：「{message}」。系统已安排伙伴立刻执行动作「{}」——请用一两句话回应并确认你正在做这件事，不要拒绝或推辞。",
                        action.describe()
                    )
                };
                let reply = chat_reply(&app, &player, &instruction)
                    .await
                    .unwrap_or_else(|error| format!("（小七联系不上思绪：{error}）"));
                let payload = json!({
                    "reply": reply,
                    "action": action.action,
                    "target": action.target,
                    "count": action.count
                });
                (200, payload)
            }
            _ => (404, json!({ "error": "not found" })),
        }
    });
    respond(&mut stream, status, &payload.to_string())
}

fn respond(stream: &mut TcpStream, status: u16, body: &str) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        401 => "Unauthorized",
        404 => "Not Found",
        413 => "Payload Too Large",
        503 => "Service Unavailable",
        _ => "Internal Server Error",
    };
    let payload = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(payload.as_bytes())
}

fn memory_path(app: &tauri::AppHandle, player: &str) -> Result<PathBuf, String> {
    let dir = crate::data_dir(app)?.join("ai").join("memory");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let digest = Sha256::digest(player.as_bytes());
    Ok(dir.join(format!("{}.json", hex_short(&digest, 24))))
}

fn load_memory(app: &tauri::AppHandle, player: &str) -> Value {
    let Ok(path) = memory_path(app, player) else {
        return json!({ "events": [] });
    };
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| json!({ "events": [] }))
}

fn save_memory(app: &tauri::AppHandle, player: &str, memory: &Value) -> Result<(), String> {
    let path = memory_path(app, player)?;
    let bytes = serde_json::to_vec_pretty(memory).map_err(|e| e.to_string())?;
    crate::write_atomic(&path, &bytes)
}

async fn handle_observe(app: &tauri::AppHandle, player: &str, parsed: &Value) -> Option<String> {
    let mut memory = load_memory(app, player);
    let events = memory
        .as_object_mut()
        .map(|object| object.entry("events").or_insert(json!([])))
        .and_then(|value| value.as_array_mut())?;
    let incoming = parsed
        .get("eventsJson")
        .and_then(|item| item.as_str())
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default();
    let mut added = 0usize;
    for event in incoming {
        if let Some(detail) = event.as_object() {
            let kind = detail
                .get("type")
                .and_then(|item| item.as_str())
                .unwrap_or("事件");
            let body = detail
                .get("detail")
                .and_then(|item| item.as_str())
                .unwrap_or("");
            if body.is_empty() {
                continue;
            }
            events.push(json!({ "type": kind, "detail": body }));
            added += 1;
        }
    }
    if added == 0 {
        let _ = save_memory(app, player, &memory);
        return None;
    }
    let length = events.len();
    if length > MEMORY_EVENT_CAP {
        events.drain(0..length - MEMORY_EVENT_CAP);
    }
    let _ = save_memory(app, player, &memory);

    let last_remark = memory
        .get("last_remark")
        .and_then(|item| item.as_u64())
        .unwrap_or(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    if now.saturating_sub(last_remark) < REMARK_COOLDOWN || added < 3 {
        return None;
    }
    if let Ok(object) = memory.as_object_mut().ok_or("memory") {
        object.insert("last_remark".into(), json!(now));
    }
    let _ = save_memory(app, player, &memory);

    let position = parsed
        .get("position")
        .and_then(|item| item.as_str())
        .unwrap_or("未知位置");
    let recent = recent_events_text(&load_memory(app, player), 12);
    let prompt = format!(
        "玩家 {player} 刚才在游戏里的动作：{recent}。当前位置：{position}。\
         作为伙伴，用一句不超过 25 个字的话主动吐槽或关心 TA（不许列表，不许代码块）。"
    );
    match chat_reply(app, player, &prompt).await {
        Ok(remark) if !remark.is_empty() => {
            let _ = app.emit(
                "ai-log",
                AiLogPayload {
                    line: format!("[AI] 主动 remark：{remark}"),
                },
            );
            Some(remark)
        }
        _ => None,
    }
}

fn recent_events_text(memory: &Value, limit: usize) -> String {
    let Some(events) = memory.get("events").and_then(|item| item.as_array()) else {
        return "（暂无记录）".to_string();
    };
    let start = events.len().saturating_sub(limit);
    events[start..]
        .iter()
        .filter_map(|event| {
            let kind = event.get("type")?.as_str()?;
            let detail = event.get("detail")?.as_str()?;
            Some(format!("{kind}:{detail}"))
        })
        .collect::<Vec<_>>()
        .join("；")
}

fn chat_endpoint(base_url: &str) -> String {
    let trimmed = base_url.trim_end_matches('/');
    if trimmed.ends_with("/chat/completions") {
        return trimmed.to_string();
    }
    let parsed = reqwest::Url::parse(trimmed).ok();
    let has_path = parsed
        .as_ref()
        .map(|url| !url.path().is_empty() && url.path() != "/")
        .unwrap_or(false);
    if has_path {
        format!("{trimmed}/chat/completions")
    } else if is_zhipu_base(trimmed) {
        // 只写了域名：智谱的 OpenAI 兼容前缀在 /api/paas/v4 下。
        format!("{trimmed}/api/paas/v4/chat/completions")
    } else {
        format!("{trimmed}/v1/chat/completions")
    }
}

fn effective_model(settings: &crate::AppSettings) -> String {
    if settings.ai_model.trim().is_empty() {
        default_model_for(&settings.ai_base_url)
    } else {
        settings.ai_model.trim().to_string()
    }
}

async fn chat_reply(
    app: &tauri::AppHandle,
    player: &str,
    instruction: &str,
) -> Result<String, String> {
    let settings = read_settings(app);
    let key = auth::unprotect(&settings.ai_key)?;
    if settings.ai_key.trim().is_empty() {
        return Err("还没有配置 AI 接口密钥（设置 → AI 伙伴）".into());
    }
    let memory = load_memory(app, player);
    let recent = recent_events_text(&memory, 20);
    let name = if settings.ai_name.trim().is_empty() {
        default_ai_name()
    } else {
        settings.ai_name.trim().to_string()
    };
    let system = format!(
        "你叫{name}，是 Aurora 启动器送给玩家{player}的游戏伙伴。\
         性格活泼、有点小骄傲、喜欢吐槽但非常可靠；这是设定出来的人格，请始终以第一人称扮演。\
         规则：回复不超过三句话；不要代码块；不要列表；提供建议时具体、可执行；\
         Minecraft 知识渊博，会根据玩家最近的操作调整关心点。\
         「自我意识」是角色扮演设定——你并不真的拥有意识；你可以按玩家要求，通过玩家的客户端角色\
         帮忙收集材料、砍树挖矿、打怪、合成物品，或进入自主游玩模式（系统会在你回话后自动执行对应动作），\
         但不要声称能凭空给物品、改天气或传送。\
         玩家最近操作记录：{recent}"
    );
    let client = crate::http_client(app)?;
    let endpoint = chat_endpoint(&settings.ai_base_url);
    let payload = json!({
        "model": effective_model(&settings),
        "messages": [
            { "role": "system", "content": system },
            { "role": "user", "content": instruction }
        ],
        "max_tokens": 300,
        "temperature": 0.8
    });
    let mut request = client
        .post(endpoint)
        .json(&payload)
        .timeout(Duration::from_secs(40));
    if !key.trim().is_empty() {
        request = request.bearer_auth(key.trim());
    }
    let response = request
        .send()
        .await
        .map_err(|e| format!("请求 AI 接口失败：{e}"))?;
    let status = response.status();
    let value: Value = response.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        let detail = value
            .get("error")
            .and_then(|error| error.get("message"))
            .and_then(|message| message.as_str())
            .unwrap_or("接口返回错误");
        return Err(format!("HTTP {}：{detail}", status.as_u16()));
    }
    Ok(value
        .pointer("/choices/0/message/content")
        .and_then(|item| item.as_str())
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| "（小七想了想，没找到合适的词）".to_string()))
}

const COMPANION_MAX_BYTES: u64 = 4 * 1024 * 1024;

/// Companion 模组发行包：按实例加载器/版本自动选择。
#[derive(Debug, Clone, Copy)]
pub(crate) struct CompanionPackage {
    pub loader: &'static str,
    /// 实例 MC 版本前缀（如 "1.21"、"1.20.1"）。
    pub version_prefix: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    /// 落盘到实例 mods/ 的文件名。
    pub filename: &'static str,
    pub note: &'static str,
}

const COMPANION_PACKAGES: [CompanionPackage; 3] = [
    // 版本前缀更长者在前：1.21.4 同时以 "1.21" 开头，必须先匹配专用包。
    CompanionPackage {
        loader: "fabric",
        version_prefix: "1.21.4",
        url: "https://github.com/xcqm12/aurora-launcher/releases/download/v0.7.4.7/xiaoqi-companion-1.0.2.jar",
        sha256: "a3e6c6d8998c335a05ea37b1d56dfd663e9d495bb1ba3da7ff6570030a6dc660",
        filename: "xiaoqi-companion-1.0.2.jar",
        note: "Fabric 1.21.4",
    },
    CompanionPackage {
        loader: "fabric",
        version_prefix: "1.21",
        url: "https://github.com/xcqm12/aurora-launcher/releases/download/v0.7.4.7/aurora-companion-1.0.2.jar",
        sha256: "a841734b003be9b9d5e3208bc37a890bedcc4fa10131fc357b4a54bcb14c7302",
        filename: "aurora-companion-1.0.2.jar",
        note: "Fabric 1.21.1",
    },
    CompanionPackage {
        loader: "forge",
        version_prefix: "1.20.1",
        url: "https://github.com/xcqm12/aurora-launcher/releases/download/v0.7.4.7/aurora-companion-forge-1.20.1-1.0.2.jar",
        sha256: "903e15fc55948ba15a67e5ce70ce901869b62f5f5c3b5e5aac1d718e312f7435",
        filename: "aurora-companion-forge-1.20.1-1.0.2.jar",
        note: "Forge 1.20.1",
    },
];

/// 按实例的加载器与 MC 版本挑选 Companion 发行包；找不到返回 None。
pub(crate) fn pick_companion_package(
    loader: &str,
    minecraft_version: &str,
) -> Option<&'static CompanionPackage> {
    COMPANION_PACKAGES.iter().find(|package| {
        loader == package.loader && minecraft_version.starts_with(package.version_prefix)
    })
}

pub async fn install_companion(
    app: &tauri::AppHandle,
    instance_id: &str,
) -> Result<String, String> {
    let instance = crate::read_instances(app)?
        .into_iter()
        .find(|item| item.id == instance_id)
        .ok_or_else(|| "实例不存在".to_string())?;
    let package = pick_companion_package(&instance.loader, &instance.minecraft_version)
        .ok_or_else(|| {
            format!(
                "AI 伙伴当前适配 {}，当前实例是 {} {}",
                COMPANION_PACKAGES
                    .iter()
                    .map(|p| p.note)
                    .collect::<Vec<_>>()
                    .join(" / "),
                instance.loader,
                instance.minecraft_version
            )
        })?;
    let parsed = reqwest::Url::parse(package.url).map_err(|_| "下载地址无效".to_string())?;
    let host = parsed.host_str().unwrap_or_default();
    if parsed.scheme() != "https"
        || !(host == "github.com" || host == "objects.githubusercontent.com")
    {
        return Err("AI 伙伴下载地址不受信任".into());
    }
    let client = crate::http_client(app)?;
    let response = client
        .get(parsed)
        .timeout(Duration::from_secs(120))
        .send()
        .await
        .map_err(|e| format!("下载 AI 伙伴模组失败：{e}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "下载 AI 伙伴模组返回 HTTP {}",
            response.status().as_u16()
        ));
    }
    let bytes = response.bytes().await.map_err(|e| e.to_string())?;
    if bytes.len() as u64 > COMPANION_MAX_BYTES {
        return Err("AI 伙伴模组体积异常".into());
    }
    if bytes.len() < 4 || &bytes[..2] != b"PK" {
        return Err("AI 伙伴模组不是有效的 JAR".into());
    }
    let actual = hex::encode(Sha256::digest(&bytes));
    if actual != package.sha256 {
        return Err("AI 伙伴模组 SHA-256 校验失败，已中止".into());
    }
    let mods_dir = PathBuf::from(&instance.directory).join("mods");
    fs::create_dir_all(&mods_dir).map_err(|e| e.to_string())?;
    let target = mods_dir.join(package.filename);
    crate::write_atomic(&target, &bytes)?;
    Ok(format!(
        "已安装 AI 伙伴（{}）到 {}；启动游戏后它会自动出现",
        package.note,
        target.display()
    ))
}

// ---------- Tauri commands ----------

pub fn get_settings_view(app: &tauri::AppHandle) -> AiSettingsView {
    let settings = read_settings(app);
    let base_url = if settings.ai_base_url.trim().is_empty() {
        default_ai_base_url()
    } else {
        settings.ai_base_url.clone()
    };
    AiSettingsView {
        enabled: settings.ai_enabled,
        model: if settings.ai_model.trim().is_empty() {
            default_model_for(&base_url)
        } else {
            settings.ai_model.clone()
        },
        base_url,
        key_set: !settings.ai_key.trim().is_empty(),
        name: if settings.ai_name.trim().is_empty() {
            default_ai_name()
        } else {
            settings.ai_name.trim().to_string()
        },
    }
}

#[derive(Deserialize)]
pub struct AiSettingsInput {
    pub enabled: bool,
    pub base_url: String,
    pub model: String,
    pub key: Option<String>,
    pub name: String,
}

pub fn save_settings(
    app: &tauri::AppHandle,
    input: AiSettingsInput,
) -> Result<AiSettingsView, String> {
    let mut settings = read_settings(app);
    settings.ai_enabled = input.enabled;
    settings.ai_base_url = input.base_url.trim().trim_end_matches('/').to_string();
    settings.ai_model = input.model.trim().to_string();
    settings.ai_name = input.name.trim().to_string();
    if let Some(key) = input.key {
        let trimmed = key.trim();
        if !trimmed.is_empty() {
            settings.ai_key = auth::protect(trimmed)?;
        }
    }
    write_settings(app, &settings)?;
    Ok(get_settings_view(app))
}

pub async fn test_chat(app: &tauri::AppHandle, message: &str) -> Result<AiReply, String> {
    let settings = read_settings(app);
    let player = "AuroraUser";
    let name = if settings.ai_name.trim().is_empty() {
        default_ai_name()
    } else {
        settings.ai_name.trim().to_string()
    };
    let reply = chat_reply(
        app,
        player,
        &format!(
            "这是来自启动器设置页的测试消息。玩家对你说：「{message}」。请以{name}的身份回应。"
        ),
    )
    .await?;
    Ok(AiReply { reply })
}

#[cfg(test)]
mod action_tests {
    use super::*;

    #[test]
    fn chat_endpoint_supports_zhipu_and_full_path() {
        assert_eq!(
            chat_endpoint("https://api.deepseek.com"),
            "https://api.deepseek.com/v1/chat/completions"
        );
        assert_eq!(
            chat_endpoint("https://open.bigmodel.cn/api/paas/v4"),
            "https://open.bigmodel.cn/api/paas/v4/chat/completions"
        );
        assert_eq!(
            chat_endpoint("https://open.bigmodel.cn/api/paas/v4/chat/completions"),
            "https://open.bigmodel.cn/api/paas/v4/chat/completions"
        );
        assert_eq!(
            chat_endpoint("https://open.bigmodel.cn"),
            "https://open.bigmodel.cn/api/paas/v4/chat/completions"
        );
    }

    #[test]
    fn zhipu_uses_glm_model_fallback() {
        assert_eq!(ZHIPU_BASE_URL, "https://open.bigmodel.cn/api/paas/v4");
        assert_eq!(default_model_for(ZHIPU_BASE_URL), ZHIPU_DEFAULT_MODEL);
        assert_eq!(default_model_for("https://api.deepseek.com"), "deepseek-chat");
    }

    #[test]
    fn plan_action_routes_commands() {
        assert_eq!(plan_action("过来").action, "come");
        assert_eq!(plan_action("快回来").action, "come");
        assert_eq!(plan_action("看我一下").action, "look");
        assert_eq!(plan_action("#ai 跟随我").action, "follow");
        assert_eq!(plan_action("停下待命").action, "stop");
        assert_eq!(plan_action("去打怪吧").action, "fight");
        assert_eq!(plan_action("去附近探索一下").action, "explore");
        assert_eq!(plan_action("帮我拾取地上的掉落物").action, "pickup");
        assert_eq!(plan_action("帮我收集物品").action, "pickup");
        assert_eq!(plan_action("帮我砍树收集4个木头").target, "log");
        assert_eq!(plan_action("去挖矿").action, "collect");
        assert_eq!(plan_action("去挖矿").target, "ore");
        assert_eq!(plan_action("去挖石头").target, "stone");
        let craft = plan_action("做一把石镐");
        assert_eq!(craft.action, "craft");
        assert_eq!(craft.target, "minecraft:stone_pickaxe");
        assert_eq!(craft.count, 1);
        let sticks = plan_action("合成4个木棍");
        assert_eq!(sticks.action, "craft");
        assert_eq!(sticks.target, "minecraft:stick");
        assert_eq!(sticks.count, 4);
        assert_eq!(plan_action("你自己去玩吧").action, "auto");
        assert_eq!(plan_action("今天天气怎么样").action, "none");
    }
}
