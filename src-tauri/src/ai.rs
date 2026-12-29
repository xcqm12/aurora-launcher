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

/// 智能伙伴可执行的游戏动作（Rust 侧解析，模组侧落地执行）。
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct AiAction {
    /// 动作令牌，见 `COMMANDS` 表；`none` 表示这轮只要说话、不做动作。
    pub action: String,
    /// 兼容旧模组（1.0.2 及更早）的目标字段：方块类别或物品 id。
    pub target: String,
    /// 兼容旧模组的数量字段。
    pub count: u32,
    /// 结构化参数，1.0.3 起的模组读这个字段；旧模组解析时会忽略多余键。
    pub params: Value,
}

impl AiAction {
    fn none() -> Self {
        Self {
            action: "none".to_string(),
            target: String::new(),
            count: 0,
            params: json!({}),
        }
    }

    fn of(action: &str) -> Self {
        Self {
            action: action.to_string(),
            target: String::new(),
            count: 0,
            params: json!({}),
        }
    }

    fn describe(&self) -> String {
        let n = self.count.max(1);
        match self.action.as_str() {
            "follow" => "跟随玩家".to_string(),
            "stop" => "原地待命".to_string(),
            "come" => "传送回玩家身边".to_string(),
            "look" => "看向玩家".to_string(),
            "explore" => "在附近自行探索".to_string(),
            "pickup" => format!("拾取附近掉落物（最多 {n} 组）"),
            "collect" => {
                let what = if self.target.is_empty() {
                    "附近材料".to_string()
                } else {
                    self.target.clone()
                };
                format!("收集材料「{what}」x{n}")
            }
            "fight" => {
                if self.target.is_empty() {
                    "攻击附近怪物".to_string()
                } else {
                    format!("攻击附近的「{}」", self.target)
                }
            }
            "craft" => format!("合成「{}」x{}", self.target, n),
            "smelt" => format!("烧炼「{}」x{}", self.target, n),
            "place" => format!("在脚下放置「{}」x{}", self.target, n),
            "goto" => format!("走到 {}", self.target),
            "chest_put" => "把随身物品放进箱子".to_string(),
            "chest_take" => format!("从箱子里取出「{}」", self.target),
            "chest_view" => "查看附近箱子里有什么".to_string(),
            "give" => format!("把「{}」交给玩家", if self.target.is_empty() { "随身全部物品" } else { &self.target }),
            "discard" => format!("丢掉「{}」x{}", self.target, n),
            "say" => format!("在聊天栏说：{}", self.target),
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

/// 本地关键词兜底：AI 接口连不上时仍能让「过来」「砍树」这类话有反应。
/// 在线时不用它——动作由模型自己按 `COMMANDS` 表决定。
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

// ---------- 指令表：伙伴能做什么，由这张表说了算 ----------
//
// 参考 mindcraft（mindcraft-bots/mindcraft，`src/agent/commands`）的做法：不用各家
// OpenAI 兼容接口质量参差的 tool calling，而是让模型把要做的事写进回复末尾的
// ```command 代码块。只有这个块会被执行，所以模型可以在正文里随便聊、随便举例，
// 说到「你可以用 !placeHere」并不会真的去放方块。参数在发给模组之前按类型和取值域
// 校验，错误用完整句子回灌给模型重试——一次幻觉只多花一次补全，不会变成一次失败的动手。

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamKind {
    Int,
    Num,
    Text,
}

#[derive(Debug, Clone, Copy)]
pub struct ParamSpec {
    pub name: &'static str,
    pub kind: ParamKind,
    pub desc: &'static str,
    /// 取值域下界（含）；文本参数忽略。
    pub min: f64,
    /// 取值域上界（含）；文本参数忽略。
    pub max: f64,
    pub optional: bool,
    /// 缺省值（文本形式，渲染进提示词并按类型解析）；空串表示没有缺省。
    pub default: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct CommandSpec {
    /// 模型要写的名字（不带 `!`）。
    pub name: &'static str,
    /// 发给模组的动作令牌。
    pub action: &'static str,
    pub desc: &'static str,
    pub params: &'static [ParamSpec],
}

const fn req_text(name: &'static str, desc: &'static str) -> ParamSpec {
    ParamSpec { name, kind: ParamKind::Text, desc, min: 0.0, max: 0.0, optional: false, default: "" }
}

const fn opt_text(name: &'static str, desc: &'static str, default: &'static str) -> ParamSpec {
    ParamSpec { name, kind: ParamKind::Text, desc, min: 0.0, max: 0.0, optional: true, default }
}

const fn opt_int(name: &'static str, desc: &'static str, min: f64, max: f64, default: &'static str) -> ParamSpec {
    ParamSpec { name, kind: ParamKind::Int, desc, min, max, optional: true, default }
}

const fn req_num(name: &'static str, desc: &'static str, min: f64, max: f64) -> ParamSpec {
    ParamSpec { name, kind: ParamKind::Num, desc, min, max, optional: false, default: "" }
}

/// 方块/物品类别类参数的统一写法说明。
const BLOCK_HINT: &str = "英文方块 id 片段，不带命名空间，例如 oak_log、cobblestone、coal_ore";
const ITEM_HINT: &str = "英文物品 id，不带命名空间，例如 oak_planks、iron_pickaxe、cooked_beef";

pub static COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        name: "follow",
        action: "follow",
        desc: "开始跟随玩家。已经在跟随时不必重复调用。",
        params: &[],
    },
    CommandSpec {
        name: "stop",
        action: "stop",
        desc: "立刻停下手头任务并原地待命。玩家说「别动」「等一下」用它。",
        params: &[],
    },
    CommandSpec {
        name: "come",
        action: "come",
        desc: "瞬移到玩家身边并恢复跟随。只有玩家明确要你过去时用。",
        params: &[],
    },
    CommandSpec {
        name: "look",
        action: "look",
        desc: "转头看向玩家，用来回应打招呼或卖萌。",
        params: &[opt_int("seconds", "看向玩家的秒数。", 1.0, 60.0, "5")],
    },
    CommandSpec {
        name: "explore",
        action: "explore",
        desc: "在玩家附近自主探索、顺手捡有价值的东西。玩家让你「自己玩」时用。",
        params: &[opt_int("radius", "以玩家为圆心的探索半径（格）。", 8.0, 48.0, "24")],
    },
    CommandSpec {
        name: "collectBlocks",
        action: "collect",
        desc: "采集附近指定类别的方块，放进随身栏，攒够或超时后交给玩家。砍树、挖矿都走这里。",
        params: &[
            req_text("kind", BLOCK_HINT),
            opt_int("num", "要采集的方块个数，不是掉落物个数。", 1.0, 64.0, "4"),
        ],
    },
    CommandSpec {
        name: "pickupItems",
        action: "pickup",
        desc: "捡起地上已有的掉落物。方块还长在世界里时应该用 collectBlocks。",
        params: &[opt_int("num", "最多捡几组。", 1.0, 64.0, "8")],
    },
    CommandSpec {
        name: "craftItem",
        action: "craft",
        desc: "用玩家的背包和随身栏里的材料合成物品，成品直接给玩家。只能做 2×2 随身配方，工作台配方做不了。",
        params: &[
            req_text("item", ITEM_HINT),
            opt_int("num", "合成次数，不是产出个数（一次可能出多个）。", 1.0, 16.0, "1"),
        ],
    },
    CommandSpec {
        name: "smeltItem",
        action: "smelt",
        desc: "把附近的熔炉装上燃料和原料开始烧炼。需要 24 格内有熔炉，烧好要等游戏时间。",
        params: &[
            req_text("item", "要烧的原料，例如 raw_iron、sand、cobblestone"),
            opt_int("num", "放多少组原料。", 1.0, 16.0, "1"),
        ],
    },
    CommandSpec {
        name: "placeHere",
        action: "place",
        desc: "从随身栏取方块放在自己脚下附近。用于插火把、垫一格这种单方块；不要用它盖建筑。",
        params: &[
            req_text("type", BLOCK_HINT),
            opt_int("num", "放几个（会优先垫成一条直线）。", 1.0, 16.0, "1"),
        ],
    },
    CommandSpec {
        name: "goTo",
        action: "goto",
        desc: "寻路走到世界坐标 (x, y, z)。距离太远会先传送靠近玩家再走。",
        params: &[
            req_num("x", "目标 X 坐标。", -30000000.0, 30000000.0),
            req_num("y", "目标 Y 坐标。", -64.0, 320.0),
            req_num("z", "目标 Z 坐标。", -30000000.0, 30000000.0),
        ],
    },
    CommandSpec {
        name: "putInChest",
        action: "chest_put",
        desc: "走到 24 格内最近的箱子/木桶，把随身栏（或指定物品）放进去。",
        params: &[
            opt_text("item", "只放这种物品；留空表示把随身栏全放进去。", ""),
            opt_int("num", "放多少个；0 表示全部。", 0.0, 512.0, "0"),
        ],
    },
    CommandSpec {
        name: "takeFromChest",
        action: "chest_take",
        desc: "从最近的箱子/木桶里取出物品，放进随身栏。",
        params: &[
            req_text("item", ITEM_HINT),
            opt_int("num", "取多少个。", 1.0, 64.0, "1"),
        ],
    },
    CommandSpec {
        name: "viewChest",
        action: "chest_view",
        desc: "查看最近的箱子/木桶里有什么，结果会作为下一条系统消息告诉你。",
        params: &[],
    },
    CommandSpec {
        name: "givePlayer",
        action: "give",
        desc: "把随身栏里的东西交给玩家。背包满了会掉在玩家脚下。",
        params: &[
            opt_text("item", "只给这种物品；留空表示把随身栏全给出去。", ""),
            opt_int("num", "给多少个；0 表示全部。", 0.0, 512.0, "0"),
        ],
    },
    CommandSpec {
        name: "discard",
        action: "discard",
        desc: "把随身栏里的指定物品丢在地上。玩家让你「扔掉」「别留着」时用。",
        params: &[
            req_text("item", ITEM_HINT),
            opt_int("num", "丢多少个。", 1.0, 512.0, "512"),
        ],
    },
    CommandSpec {
        name: "fight",
        action: "fight",
        desc: "攻击附近怪物，打完自动回到跟随。会把自己置于危险中，玩家有明确指示或真有威胁时才用。",
        params: &[opt_text("mob", "只打这类生物（英文实体 id，如 zombie）；留空表示任何敌对生物。", "")],
    },
    CommandSpec {
        name: "say",
        action: "say",
        desc: "把一句话发到游戏聊天栏，让服务器里其他人也看得到。平时直接回话即可，不必用它。",
        params: &[req_text("message", "要说的一句话，不超过 60 个字。")],
    },
];

/// 模型爱写的近义词 → 表里的正式名字（等价于 mindcraft 的键名宽容）。
const COMMAND_ALIASES: &[(&str, &str)] = &[
    ("stay", "stop"),
    ("wait", "stop"),
    ("idle", "stop"),
    ("auto", "explore"),
    ("wander", "explore"),
    ("chop", "collectBlocks"),
    ("mine", "collectBlocks"),
    ("collect", "collectBlocks"),
    ("gather", "collectBlocks"),
    ("pickup", "pickupItems"),
    ("craft", "craftItem"),
    ("smelt", "smeltItem"),
    ("build", "placeHere"),
    ("place", "placeHere"),
    ("placeblock", "placeHere"),
    ("goto", "goTo"),
    ("move", "goTo"),
    ("chest", "putInChest"),
    ("deposit", "putInChest"),
    ("store", "putInChest"),
    ("take", "takeFromChest"),
    ("give", "givePlayer"),
    ("throw", "discard"),
    ("drop", "discard"),
    ("attack", "fight"),
    ("kill", "fight"),
    ("chat", "say"),
    ("speak", "say"),
    ("lookatplayer", "look"),
];

fn find_command(name: &str) -> Option<&'static CommandSpec> {
    let key = name.trim().trim_start_matches('!').replace(' ', "_").to_ascii_lowercase();
    if key.is_empty() {
        return None;
    }
    COMMANDS
        .iter()
        .find(|cmd| cmd.name.eq_ignore_ascii_case(&key))
        .or_else(|| {
            let alias = COMMAND_ALIASES
                .iter()
                .find(|(from, _)| *from == key)
                .map(|(_, to)| *to)?;
            COMMANDS.iter().find(|cmd| cmd.name.eq_ignore_ascii_case(alias))
        })
}

fn kind_label(kind: ParamKind) -> &'static str {
    match kind {
        ParamKind::Int => "int",
        ParamKind::Num => "float",
        ParamKind::Text => "string",
    }
}

fn domain_label(spec: &ParamSpec) -> String {
    match spec.kind {
        ParamKind::Int | ParamKind::Num => format!("{}~{}", spec.min, spec.max),
        _ => String::new(),
    }
}

/// 渲染成提示词里的动作说明（对标 mindcraft 的 `getCommandDocs()`）。
pub fn command_docs() -> String {
    let mut out = String::new();
    for cmd in COMMANDS {
        out.push_str(&format!("!{} — {}\n", cmd.name, cmd.desc));
        for p in cmd.params {
            let domain = domain_label(p);
            let mut meta = kind_label(p.kind).to_string();
            if !domain.is_empty() {
                meta.push(' ');
                meta.push_str(&domain);
            }
            if p.optional {
                let tail = if p.default.is_empty() {
                    "，可选".to_string()
                } else {
                    format!("，可选，默认 {}", p.default)
                };
                meta.push_str(&tail);
            } else {
                meta.push_str("，必填");
            }
            out.push_str(&format!("    {} ({}): {}\n", p.name, meta, p.desc));
        }
    }
    out
}

/// 一条已解析出来的指令块。
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedBlock {
    /// 去掉指令块之后的正文（就是伙伴要说出口的话）。
    pub speech: String,
    pub name: String,
    pub params: Value,
    /// 解析层面的问题（标签不认识 / JSON 坏 / 块没闭合），交给模型自己修。
    pub error: Option<String>,
}

/// 找出回复里**最后一个** ```` ```command ```` / ```` ```json ```` / 无标签代码块。
/// 其它语言标签（`minecraft`、`text`…）一律不执行，所以模型谈论指令是安全的。
pub fn parse_command_block(source: &str) -> Option<ParsedBlock> {
    let mut best: Option<(usize, usize, String)> = None; // (块起点, 块终点(含闭合), 正文)
    let mut unterminated: Option<(usize, String)> = None;
    let mut cursor = 0usize;
    while let Some(rel) = source[cursor..].find("```") {
        let start = cursor + rel;
        let after_label = start + 3;
        let Some(nl) = source[after_label..].find('\n') else {
            // 围栏后连换行都没有，肯定被截断了。
            unterminated = Some((start, source[after_label..].trim().to_ascii_lowercase()));
            break;
        };
        let label = source[after_label..after_label + nl].trim().to_ascii_lowercase();
        let body_start = after_label + nl + 1;
        match source[body_start..].find("```") {
            Some(body_rel) => {
                let body_end = body_start + body_rel;
                let closed = body_end + 3;
                if matches!(label.as_str(), "" | "command" | "json" | "json5") {
                    best = Some((start, closed, source[body_start..body_end].to_string()));
                }
                cursor = closed;
            }
            None => {
                if matches!(label.as_str(), "" | "command" | "json" | "json5") {
                    unterminated = Some((start, source[body_start..].to_string()));
                }
                break;
            }
        }
    }
    if let Some((start, _body)) = unterminated {
        return Some(ParsedBlock {
            speech: source[..start].trim().to_string(),
            name: String::new(),
            params: json!({}),
            error: Some("你的指令代码块没有写完就结束了，没有生效。请重新完整地写一次。".to_string()),
        });
    }
    let (start, _end, body) = best?;
    let speech = source[..start].trim().to_string();
    let trimmed = body.trim();
    let value: Value = match serde_json::from_str(trimmed) {
        Ok(value) => value,
        Err(_) => {
            return Some(ParsedBlock {
                speech,
                name: String::new(),
                params: json!({}),
                error: Some(format!(
                    "指令代码块里的内容不是合法 JSON：{trimmed}\n要写成 {{\"name\": \"follow\", \"params\": {{}}}} 这种形式。"
                )),
            })
        }
    };
    let obj = match value.as_object() {
        Some(obj) => obj.clone(),
        None if value.is_null() => return None,
        None => {
            return Some(ParsedBlock {
                speech,
                name: String::new(),
                params: json!({}),
                error: Some(
                    "指令代码块必须是一个对象，形如 {\"name\": \"collectBlocks\", \"params\": {\"kind\": \"oak_log\"}}。"
                        .to_string(),
                ),
            })
        }
    };
    // 宽容几种键名写法（同 mindcraft）。
    let name = ["name", "command"]
        .iter()
        .filter_map(|key| obj.get(*key))
        .find_map(|item| item.as_str().map(|text| text.to_string()))
        .unwrap_or_default();
    if name.is_empty() {
        return Some(ParsedBlock {
            speech,
            name: String::new(),
            params: json!({}),
            error: Some(
                "指令代码块缺少 name 字段，看不出你要做哪个动作。要写成 {\"name\": \"follow\", \"params\": {}}。"
                    .to_string(),
            ),
        });
    }
    let params = ["params", "parameters", "args", "arguments"]
        .iter()
        .filter_map(|key| obj.get(*key))
        .cloned()
        .next()
        .unwrap_or_else(|| json!({}));
    Some(ParsedBlock {
        speech,
        name,
        params,
        error: None,
    })
}

fn sample_value(spec: &ParamSpec) -> Value {
    match spec.kind {
        ParamKind::Int => json!(spec.default.parse::<i64>().unwrap_or(1)),
        ParamKind::Num => json!(spec.default.parse::<f64>().unwrap_or(0.0)),
        ParamKind::Text => json!(if spec.default.is_empty() { "oak_log" } else { spec.default }),
    }
}

pub fn one_line_json(name: &str, params: &Value) -> String {
    let mut text = params.to_string();
    if text == "{}" {
        text = "{ }".to_string();
    }
    format!("{{\"name\": \"{name}\", \"params\": {text}}}")
}

fn example_params(spec: &CommandSpec) -> Value {
    let mut map = serde_json::Map::new();
    for p in spec.params {
        if !p.optional {
            map.insert(p.name.to_string(), sample_value(p));
        }
    }
    Value::Object(map)
}

fn normalize_text(raw: &str) -> String {
    let mut out = String::new();
    let mut pending_space = false;
    for ch in raw.trim().chars() {
        if ch.is_whitespace() {
            pending_space = !out.is_empty();
            continue;
        }
        if ch == '-' {
            pending_space = true;
            continue;
        }
        if pending_space {
            if !out.is_empty() {
                out.push('_');
            }
            pending_space = false;
        }
        for lower in ch.to_lowercase() {
            out.push(lower);
        }
    }
    // 模型偶尔会带上命名空间，模组侧也能吃下，这里保留原样只做清洗。
    out
}

fn convert_arg(spec: &ParamSpec, value: &Value) -> Result<Value, String> {
    match spec.kind {
        ParamKind::Int => {
            let raw = match value {
                Value::Number(n) => n.as_f64(),
                Value::String(s) => s.trim().parse::<f64>().ok(),
                Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
                _ => None,
            };
            let Some(raw) = raw else {
                return Err(format!("参数 {} 需要整数，你给的是 {value}。", spec.name));
            };
            let n = raw.round() as i64;
            if n < spec.min as i64 || n > spec.max as i64 {
                return Err(format!(
                    "参数 {} 得在 {} 到 {} 之间，你给了 {n}。",
                    spec.name, spec.min, spec.max
                ));
            }
            Ok(json!(n))
        }
        ParamKind::Num => {
            let raw = match value {
                Value::Number(n) => n.as_f64(),
                Value::String(s) => s.trim().parse::<f64>().ok(),
                _ => None,
            };
            let Some(raw) = raw else {
                return Err(format!("参数 {} 需要数字，你给的是 {value}。", spec.name));
            };
            if raw < spec.min || raw > spec.max {
                return Err(format!(
                    "参数 {} 得在 {} 到 {} 之间，你给了 {raw}。",
                    spec.name, spec.min, spec.max
                ));
            }
            Ok(json!(raw))
        }
        ParamKind::Text => {
            let raw = match value {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => b.to_string(),
                _ => {
                    return Err(format!("参数 {} 需要一段文本，你给的是 {value}。", spec.name));
                }
            };
            Ok(json!(normalize_text(&raw)))
        }
    }
}

/// 按指令表校验并规范化参数；错误是完整句子，直接回灌给模型。
pub fn build_command(name: &str, raw_params: &Value) -> Result<AiAction, String> {
    let Some(spec) = find_command(name) else {
        return Err(format!(
            "没有「{}」这个动作。可以用的动作有：{}。",
            name.trim().trim_start_matches('!'),
            COMMANDS
                .iter()
                .map(|cmd| cmd.name)
                .collect::<Vec<_>>()
                .join(", ")
        ));
    };
    // 允许 params 写成数组（按声明顺序）或裸字符串（当成第一个参数）。
    let given: serde_json::Map<String, Value> = match raw_params {
        Value::Object(map) => map.clone(),
        Value::Array(items) => spec
            .params
            .iter()
            .zip(items.iter())
            .map(|(p, v)| (p.name.to_string(), v.clone()))
            .collect(),
        Value::Null => serde_json::Map::new(),
        Value::String(text) if !text.trim().is_empty() => {
            let mut map = serde_json::Map::new();
            if let Some(first) = spec.params.first() {
                map.insert(first.name.to_string(), json!(text.trim()));
            }
            map
        }
        other => {
            return Err(format!(
                "{} 的 params 要写成对象，你给的是 {other}。正确写法：{}",
                spec.name,
                one_line_json(spec.name, &example_params(spec))
            ))
        }
    };
    for key in given.keys() {
        if !spec.params.iter().any(|p| p.name.eq_ignore_ascii_case(key)) {
            return Err(format!(
                "{} 没有名为 {key} 的参数，它接受：{}。",
                spec.name,
                spec.params
                    .iter()
                    .map(|p| p.name)
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }
    let mut out = serde_json::Map::new();
    for p in spec.params {
        let found = given
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(p.name))
            .map(|(_, value)| value);
        match found {
            None => {
                if p.optional {
                    if !p.default.is_empty() {
                        out.insert(p.name.to_string(), sample_value(p));
                    }
                } else {
                    return Err(format!(
                        "{} 缺少必填参数 {}（{}）。正确写法：{}",
                        spec.name,
                        p.name,
                        p.desc,
                        one_line_json(spec.name, &example_params(spec))
                    ));
                }
            }
            Some(value) => {
                out.insert(p.name.to_string(), convert_arg(p, value)?);
            }
        }
    }
    Ok(derive_action(spec, out))
}

fn text_of(params: &Value, keys: &[&str]) -> String {
    for key in keys {
        if let Some(value) = params.get(*key) {
            if let Some(text) = value.as_str() {
                if !text.is_empty() {
                    return text.to_string();
                }
            }
        }
    }
    String::new()
}

fn int_of(params: &Value, keys: &[&str]) -> Option<u32> {
    for key in keys {
        if let Some(value) = params.get(*key) {
            if let Some(n) = value.as_f64() {
                return Some(n.max(0.0) as u32);
            }
        }
    }
    None
}

/// 除了结构化 params，还要填旧版模组读的 target/count。
fn derive_action(spec: &'static CommandSpec, params: serde_json::Map<String, Value>) -> AiAction {
    let params = Value::Object(params);
    let mut target = text_of(&params, &["kind", "type", "item", "mob", "message"]);
    if spec.action == "goto" {
        let x = params.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let y = params.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let z = params.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0);
        target = format!("{}, {}, {}", x as i64, y as i64, z as i64);
    }
    if spec.action == "craft" && !target.is_empty() && !target.contains(':') {
        target = format!("minecraft:{target}");
    }
    let count = int_of(&params, &["num", "seconds", "radius"]).unwrap_or(0);
    AiAction {
        action: spec.action.to_string(),
        target,
        count,
        params,
    }
}

// ---------- 对话历史：把「一句话记忆」变成一段对话 ----------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Turn {
    pub role: String,
    pub content: String,
}

/// 与 mindcraft 的 `settings.max_messages` 同量级：留 30 轮原文，更早的压进 summary。
const MAX_TURNS: usize = 30;
const SUMMARY_CHAR_CAP: usize = 4000;

fn memory_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn push_turn(app: &tauri::AppHandle, player: &str, role: &str, content: &str) {
    let content = content.trim();
    if content.is_empty() {
        return;
    }
    let _guard = memory_lock();
    let mut memory = load_memory(app, player);
    let Some(root) = memory.as_object_mut() else {
        return;
    };
    let turns = root
        .entry("turns")
        .or_insert_with(|| json!([]))
        .as_array_mut();
    let Some(turns) = turns else {
        root.insert("turns".into(), json!([{ "role": role, "content": content }]));
        let _ = save_memory(app, player, &memory);
        return;
    };
    turns.push(json!({ "role": role, "content": content }));
    compact_turns(root);
    let _ = save_memory(app, player, &memory);
}

/// 把超出上限的最早几轮压成摘要行（确定性压缩，不额外花一次补全）。
fn compact_turns(root: &mut serde_json::Map<String, Value>) {
    let Some(turns) = root.get_mut("turns").and_then(|value| value.as_array_mut()) else {
        return;
    };
    if turns.len() < MAX_TURNS {
        return;
    }
    let take = turns.len() - (MAX_TURNS - MAX_TURNS / 3);
    if take == 0 {
        return;
    }
    let drained: Vec<Value> = turns.drain(0..take).collect();
    let mut lines: Vec<String> = root
        .get("summary")
        .and_then(|value| value.as_str())
        .map(|text| text.lines().map(|line| line.to_string()).collect())
        .unwrap_or_default();
    for item in drained {
        let role = item.get("role").and_then(|v| v.as_str()).unwrap_or("?");
        let content = item.get("content").and_then(|v| v.as_str()).unwrap_or("");
        let clipped: String = content.chars().take(90).collect();
        lines.push(format!("{role}: {clipped}"));
    }
    let mut text = lines.join("\n");
    while text.chars().count() > SUMMARY_CHAR_CAP {
        match text.find('\n') {
            Some(cut) => text = text[cut + 1..].to_string(),
            None => {
                text = text.chars().take(SUMMARY_CHAR_CAP).collect();
                break;
            }
        }
    }
    root.insert("summary".into(), json!(text));
}

fn conversation(app: &tauri::AppHandle, player: &str) -> (Vec<Turn>, String) {
    let _guard = memory_lock();
    let memory = load_memory(app, player);
    let turns = memory
        .get("turns")
        .and_then(|value| value.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    Some(Turn {
                        role: item.get("role")?.as_str()?.to_string(),
                        content: item.get("content")?.as_str()?.to_string(),
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let summary = memory
        .get("summary")
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .to_string();
    (turns, summary)
}

/// 各家 OpenAI 兼容接口对「中间出现 system 角色」的处理并不一致，统一折成
/// `user` + `SYSTEM:` 前缀，同角色的连续轮次合并（同 mindcraft 的 strictFormat）。
pub fn strict_format(turns: &[Turn]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut last_role = "";
    let mut first_done = false;
    for turn in turns {
        let content = if turn.role == "system" {
            format!("SYSTEM: {}", turn.content)
        } else {
            turn.content.clone()
        };
        let role = if turn.role == "assistant" {
            "assistant"
        } else {
            "user"
        };
        if !first_done && role == "assistant" {
            out.push(json!({ "role": "user", "content": "SYSTEM: （对话开始）" }));
        }
        first_done = true;
        if role == "user" && last_role == "user" {
            if let Some(last) = out.last_mut() {
                let joined = match last.get("content").and_then(|v| v.as_str()) {
                    Some(prev) => Some(format!("{prev}\n{content}")),
                    None => None,
                };
                if let Some(joined) = joined {
                    last["content"] = json!(joined);
                    last_role = role;
                    continue;
                }
            }
        } else if role == "assistant" && last_role == "assistant" {
            out.push(json!({ "role": "user", "content": "_" }));
        }
        out.push(json!({ "role": role, "content": content }));
        last_role = role;
    }
    out
}

/// 模组随请求上报的世界状态（`!stats` + `!entities` + `!nearbyBlocks` + `!inventory` 的合体）。
fn state_text(parsed: &Value) -> String {
    let raw = parsed
        .get("state")
        .and_then(|item| item.as_str())
        .unwrap_or("")
        .trim();
    if raw.is_empty() {
        return String::new();
    }
    let clipped: String = raw.chars().take(2600).collect();
    format!("当前状态（模组实时上报）：\n{clipped}")
}

/// 把伙伴自己刚做的事记进「操作记忆」，供后续主动吐槽引用。
fn record_action(app: &tauri::AppHandle, player: &str, action: &AiAction) {
    let _guard = memory_lock();
    let mut memory = load_memory(app, player);
    if let Some(events) = memory
        .get_mut("events")
        .and_then(|value| value.as_array_mut())
    {
        events.push(json!({ "type": "指令", "detail": action.describe() }));
        let length = events.len();
        if length > MEMORY_EVENT_CAP {
            events.drain(0..length - MEMORY_EVENT_CAP);
        }
    }
    let _ = save_memory(app, player, &memory);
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
    fn companion_upgrade_removes_only_its_own_old_jar() {
        assert_eq!(
            companion_jar_stem("aurora-companion-1.0.3.jar"),
            "aurora-companion-"
        );
        assert_eq!(
            companion_jar_stem("aurora-companion-forge-1.20.1-1.0.3.jar"),
            "aurora-companion-forge-1.20.1-"
        );
        let dir = std::env::temp_dir().join(format!(
            "aurora-companion-prune-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        for name in [
            "aurora-companion-1.0.2.jar",
            "aurora-companion-1.0.1.jar",
            "aurora-companion-1.0.3.jar",
            "aurora-companion-1.0.0.jar.disabled",
            "aurora-companion-forge-1.20.1-1.0.2.jar",
            "geckolib-fabric-1.21-4.8.4.jar",
        ] {
            fs::write(dir.join(name), b"PK").expect("write");
        }
        let removed =
            prune_legacy_companion_jars(&dir, "aurora-companion-1.0.3.jar").expect("prune");
        assert_eq!(removed.len(), 2, "只应清掉同前缀旧包：{removed:?}");
        assert!(removed.contains(&"aurora-companion-1.0.2.jar".to_string()));
        assert!(removed.contains(&"aurora-companion-1.0.1.jar".to_string()));
        for keep in [
            "aurora-companion-1.0.3.jar",
            "aurora-companion-1.0.0.jar.disabled",
            "aurora-companion-forge-1.20.1-1.0.2.jar",
            "geckolib-fabric-1.21-4.8.4.jar",
        ] {
            assert!(dir.join(keep).exists(), "{keep} 不该被动");
        }
        // 目录不存在时安静返回，不能让安装流程因此失败。
        let missing = prune_legacy_companion_jars(&dir.join("nope"), "aurora-companion-1.0.3.jar")
            .expect("missing dir is not an error");
        assert!(missing.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn companion_package_follows_instance_loader_and_version() {
        // Fabric 1.21.1 → 1.21.1 包。
        let fabric = pick_companion_package("fabric", "1.21.1").expect("fabric 1.21.1 应命中");
        assert_eq!(fabric.loader, "fabric");
        assert_eq!(fabric.filename, "aurora-companion-1.0.3.jar");
        assert!(fabric.url.contains("v0.7.5.3"));
        // Fabric 1.21.4 → 1.21.4 专用包（不能被 1.21 通用前缀抢走）。
        let fabric14 = pick_companion_package("fabric", "1.21.4").expect("fabric 1.21.4 应命中");
        assert_eq!(fabric14.loader, "fabric");
        assert_eq!(fabric14.filename, "xiaoqi-companion-1.0.3.jar");
        assert!(fabric14.url.contains("v0.7.5.3"));
        // Forge 1.20.1 → Forge 包（用户「我的新世界」实例场景）。
        let forge = pick_companion_package("forge", "1.20.1").expect("forge 1.20.1 应命中");
        assert_eq!(forge.loader, "forge");
        assert_eq!(forge.filename, "aurora-companion-forge-1.20.1-1.0.3.jar");
        assert!(forge.url.contains("v0.7.5.3"));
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
                    &format!("玩家 {player} 刚刚进入世界（{mode}）。用一两句话打招呼并表明你会陪着 TA。不要列出功能，不要指令代码块。"),
                    &state_text(&parsed),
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
                let outcome = chat_command(&app, &player, &message, &state_text(&parsed)).await;
                let payload = json!({
                    "reply": outcome.reply,
                    "action": outcome.action.action,
                    "target": outcome.action.target,
                    "count": outcome.action.count,
                    "params": outcome.action.params
                });
                (200, payload)
            }
            // 模组把动作执行结果回灌进来（对标 mindcraft 把 execute_res 写成 system 轮次）：
            // 下一轮对话伙伴就知道自己到底做成没有，而不是永远以为「我这就去」。
            "/result" => {
                let result = parsed
                    .get("result")
                    .and_then(|item| item.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if !result.is_empty() {
                    push_turn(&app, &player, "system", &format!("（自动播报）{result}"));
                }
                (200, json!({ "ok": true }))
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
         主动说一句不超过 25 个字的话吐槽或关心 TA。"
    );
    match chat_reply(app, player, &prompt, &state_text(parsed)).await {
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

/// 一次 `/chat` 的结果：说出口的话 + 安排给模组的动作。
#[derive(Debug, Clone)]
pub struct ChatOutcome {
    pub reply: String,
    pub action: AiAction,
}

/// 模型可能连着写两个指令块，也可能只说不做；这里只执行最后一个块（同 mindcraft）。
const MAX_COMMAND_ATTEMPTS: usize = 3;

/// 把代码块从「只是说话」的回复里剥掉，避免招呼语/吐槽里冒出 ``` 原文。
fn plain_speech(raw: &str) -> String {
    let mut out = String::new();
    let mut in_fence = false;
    for line in raw.lines() {
        if line.trim_start().starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if !in_fence {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.trim().to_string()
}

async fn chat_turn(
    app: &tauri::AppHandle,
    player: &str,
    state: &str,
    with_actions: bool,
) -> Result<String, String> {
    let settings = read_settings(app);
    if settings.ai_key.trim().is_empty() {
        return Err("还没有配置 AI 接口密钥（设置 → AI 伙伴）".into());
    }
    let key = auth::unprotect(&settings.ai_key)?;
    let memory = load_memory(app, player);
    let recent = recent_events_text(&memory, 20);
    let (turns, summary) = conversation(app, player);
    let name = if settings.ai_name.trim().is_empty() {
        default_ai_name()
    } else {
        settings.ai_name.trim().to_string()
    };
    let persona = format!(
        "你叫{name}，是 Aurora 启动器送给玩家{player}的游戏伙伴，生活在这个世界里、有自己的实体和随身物品栏。\
         性格活泼、有点小骄傲、喜欢吐槽但非常可靠；这是设定出来的人格，请始终以第一人称扮演。\
         「自我意识」是角色扮演设定——你并不真的拥有意识，也不要声称能凭空给物品、改天气或替玩家操作角色。"
    );
    let rules = if with_actions {
        "\n说话规则：正文不超过三句话，不要列表。\n\
         要做事情时，在回复**末尾**追加一个语言标记为 command 的代码块，里面只有一行 JSON，例如：\n\
         ```command\n{\"name\": \"collectBlocks\", \"params\": {\"kind\": \"oak_log\", \"num\": 8}}\n```\n\
         只有这个代码块会真的执行：正文里提到指令、举例子、解释打算做什么都不会动手。\n\
         不想动手就别承诺「我这就去」；一次回复最多安排一个动作。\n\
         做完会有「（自动播报）」的系统消息告诉你结果，播报到达前不要把成功挂在嘴边。\n\n\
         你可以用的动作（参数按类型给，方块与物品一律用不带命名空间的英文 id）：\n{DOCS}"
            .replace("{DOCS}", &command_docs())
    } else {
        "\n说话规则：一到三句话，自然口语，不要列表，不要代码块，不要提「指令」「动作」这些概念。".to_string()
    };
    let mut system = format!("{persona}{rules}");
    if !summary.is_empty() {
        system.push_str(&format!("\n\n更早的对话摘要：\n{summary}"));
    }
    if !state.is_empty() {
        system.push_str(&format!("\n\n{state}"));
    }
    system.push_str(&format!("\n\n玩家最近的操作记录：{recent}"));
    let mut messages = vec![json!({ "role": "system", "content": system })];
    messages.extend(strict_format(&turns));
    let client = crate::http_client(app)?;
    let endpoint = chat_endpoint(&settings.ai_base_url);
    let payload = json!({
        "model": effective_model(&settings),
        "messages": messages,
        "max_tokens": if with_actions { 500 } else { 300 },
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
        .unwrap_or_default())
}

/// 「只说话」的一轮：招呼语、主动吐槽、设置页测试走这里。
async fn chat_reply(
    app: &tauri::AppHandle,
    player: &str,
    instruction: &str,
    state: &str,
) -> Result<String, String> {
    push_turn(app, player, "user", instruction);
    let raw = chat_turn(app, player, state, false).await?;
    let speech = plain_speech(&raw);
    if speech.is_empty() {
        return Err("空回复".into());
    }
    push_turn(app, player, "assistant", &speech);
    Ok(speech)
}

/// 对话主循环：模型写指令 → 校验 → 不合法就把错误当 system 轮次回灌重试。
async fn chat_command(app: &tauri::AppHandle, player: &str, message: &str, state: &str) -> ChatOutcome {
    push_turn(app, player, "user", message);
    let mut pending_note: Option<String> = None;
    let mut last_speech = String::new();
    for _ in 0..MAX_COMMAND_ATTEMPTS {
        if let Some(note) = pending_note.take() {
            push_turn(app, player, "system", &note);
        }
        let raw = match chat_turn(app, player, state, true).await {
            Ok(raw) => raw,
            Err(error) => {
                // 接口不可用时退回本地关键词解析：「过来」「砍树」这种话至少还有反应。
                let action = plan_action(message);
                let reply = if action.action == "none" {
                    format!("（小七联系不上思绪：{error}）")
                } else {
                    format!(
                        "（线上脑子暂时联系不上，不过这个我听得懂——{}）",
                        action.describe()
                    )
                };
                push_turn(app, player, "assistant", &reply);
                record_action(app, player, &action);
                return ChatOutcome { reply, action };
            }
        };
        let block = match parse_command_block(&raw) {
            Some(block) => block,
            None => {
                let speech = plain_speech(&raw);
                let speech = if speech.is_empty() {
                    "（小七想了想，没找到合适的词）".to_string()
                } else {
                    speech
                };
                push_turn(app, player, "assistant", &speech);
                return ChatOutcome {
                    reply: speech,
                    action: AiAction::none(),
                };
            }
        };
        let speech = block.speech.trim().to_string();
        if !speech.is_empty() && speech != last_speech {
            push_turn(app, player, "assistant", &speech);
            last_speech = speech.clone();
        }
        if let Some(error) = block.error {
            pending_note = Some(error);
            continue;
        }
        match build_command(&block.name, &block.params) {
            Ok(action) => {
                let reply = if speech.is_empty() {
                    format!("好，{}。", action.describe())
                } else {
                    speech
                };
                push_turn(
                    app,
                    player,
                    "system",
                    &format!("（系统已安排你执行：{}。完成后会有「（自动播报）」告诉你结果。）", action.describe()),
                );
                record_action(app, player, &action);
                return ChatOutcome { reply, action };
            }
            Err(error) => {
                pending_note = Some(error);
            }
        }
    }
    ChatOutcome {
        reply: if last_speech.is_empty() {
            "（小七想了三次也没想明白该怎么做）".to_string()
        } else {
            last_speech
        },
        action: AiAction::none(),
    }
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
        url: "https://github.com/xcqm12/aurora-launcher/releases/download/v0.7.5.3/xiaoqi-companion-1.0.3.jar",
        sha256: "ae80cd3141161aedd92e9f60e87291d0223ac809f67ce7b58a8366b0cffcc82a",
        filename: "xiaoqi-companion-1.0.3.jar",
        note: "Fabric 1.21.4",
    },
    CompanionPackage {
        loader: "fabric",
        version_prefix: "1.21",
        url: "https://github.com/xcqm12/aurora-launcher/releases/download/v0.7.5.3/aurora-companion-1.0.3.jar",
        sha256: "45788957ce2f15dd5d7de685c45b39aed5446ce00bde0e6ce804db8c7cf6bf97",
        filename: "aurora-companion-1.0.3.jar",
        note: "Fabric 1.21.1",
    },
    CompanionPackage {
        loader: "forge",
        version_prefix: "1.20.1",
        url: "https://github.com/xcqm12/aurora-launcher/releases/download/v0.7.5.3/aurora-companion-forge-1.20.1-1.0.3.jar",
        sha256: "707f11f2235ff28131bf5c1382c3ce6035c3c8789b07a57111382a419f6f6244",
        filename: "aurora-companion-forge-1.20.1-1.0.3.jar",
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

/// 旧包文件名前缀：`aurora-companion-1.0.3.jar` → `aurora-companion-`，
/// `aurora-companion-forge-1.20.1-1.0.3.jar` → `aurora-companion-forge-1.20.1-`。
fn companion_jar_stem(filename: &str) -> String {
    let bare = filename.trim_end_matches(".jar");
    match bare.rsplit_once('-') {
        Some((head, _)) => format!("{head}-"),
        None => format!("{bare}-"),
    }
}

/// 同一个 mod id 在 `mods/` 里出现两份，Fabric/Forge 会直接拒绝启动。
/// 升级包换了文件名（1.0.2 → 1.0.3）时覆盖写不到一起，所以先把同前缀的旧 jar
/// 请出去；只按该模组自己的文件名前缀匹配，别的模组与 `.disabled` 一概不碰。
fn prune_legacy_companion_jars(
    mods_dir: &std::path::Path,
    filename: &str,
) -> Result<Vec<String>, String> {
    let stem = companion_jar_stem(filename);
    let mut removed = Vec::new();
    let entries = match fs::read_dir(mods_dir) {
        Ok(entries) => entries,
        Err(_) => return Ok(removed),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|item| item.to_str()).map(str::to_string)
        else {
            continue;
        };
        if name == filename || !name.ends_with(".jar") || !name.starts_with(&stem) {
            continue;
        }
        // 前缀之后必须正好是个版本号，否则 `aurora-companion-forge-…` 这种同门
        // 别的名号会被 Fabric 包的安装顺手删掉。
        let rest = &name[stem.len()..name.len() - 4];
        let version_like = rest
            .chars()
            .next()
            .map(|head| head.is_ascii_digit())
            .unwrap_or(false)
            && rest.chars().all(|ch| ch.is_ascii_digit() || ch == '.');
        if !version_like {
            continue;
        }
        fs::remove_file(&path)
            .map_err(|e| format!("移除旧版 AI 伙伴模组 {name} 失败：{e}"))?;
        removed.push(name);
    }
    Ok(removed)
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
    let removed = prune_legacy_companion_jars(&mods_dir, package.filename)?;
    crate::write_atomic(&target, &bytes)?;
    let note = if removed.is_empty() {
        String::new()
    } else {
        format!("，已移除旧包 {}", removed.join("、"))
    };
    Ok(format!(
        "已安装 AI 伙伴（{}）到 {}{}；启动游戏后它会自动出现",
        package.note,
        target.display(),
        note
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
            "玩家对你说：「{message}」。请以{name}的身份回应，只说话，不要指令代码块。"
        ),
        "",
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
    fn command_docs_covers_the_whole_action_space() {
        let docs = command_docs();
        assert_eq!(COMMANDS.len(), 18);
        for cmd in COMMANDS {
            assert!(docs.contains(&format!("!{}", cmd.name)), "{} 没进提示词", cmd.name);
        }
        // 参数域要写清楚，模型才知道 num 不能乱给。
        assert!(docs.contains("int 1~64，可选，默认 4"), "{docs}");
    }

    #[test]
    fn only_command_fences_execute() {
        let raw = "我去砍几棵树。\n```command\n{\"name\": \"collectBlocks\", \"params\": {\"kind\": \"oak_log\", \"num\": 8}}\n```";
        let block = parse_command_block(raw).expect("应有指令块");
        assert_eq!(block.error, None);
        assert_eq!(block.name, "collectBlocks");
        assert_eq!(block.speech, "我去砍几棵树。");
        let action = build_command(&block.name, &block.params).expect("合法指令");
        assert_eq!(action.action, "collect");
        assert_eq!(action.target, "oak_log");
        assert_eq!(action.count, 8);
        assert_eq!(action.params["kind"], json!("oak_log"));

        // 谈论指令的其它语言标签不生效（同 mindcraft 的安全属性）。
        let talk = "比如你可以写：\n```minecraft\nplaceHere\n```\n我先等等。";
        assert!(parse_command_block(talk).is_none());

        // 连着写两个块时以最后一个为准。
        let twice = "好。\n```command\n{\"name\":\"follow\"}\n```\n还是先待命。\n```command\n{\"name\":\"stop\"}\n```";
        let block = parse_command_block(twice).expect("应有指令块");
        assert_eq!(block.name, "stop");
    }

    #[test]
    fn parser_forgives_labels_and_key_names() {
        let raw = "```json\n{\"command\": \"come\", \"parameters\": {}}\n```";
        let block = parse_command_block(raw).expect("应解析出来");
        assert_eq!(block.name, "come");
        assert!(build_command(&block.name, &block.params).is_ok());

        // 无标签围栏也算，但没闭合要报错而不是当没写。
        let cut = "我这就去。\n```command\n{\"name\": \"collectBlocks\", \"params\": {\"kind\": \"ore\"";
        let block = parse_command_block(cut).expect("应识别出被截断的块");
        assert!(block.error.as_deref().unwrap_or_default().contains("没有写完"));

        let broken = "```\nnot json\n```";
        let block = parse_command_block(broken).expect("应有指令块");
        assert!(block.error.is_some());
    }

    #[test]
    fn build_command_validates_params() {
        // 近义词别名。
        assert_eq!(build_command("mine", &json!({"kind": "ore"})).unwrap().action, "collect");
        assert_eq!(build_command("!attack", &json!({})).unwrap().action, "fight");

        // 不存在的动作：错误里要列出可用动作。
        let unknown = build_command("flyToMoon", &json!({})).unwrap_err();
        assert!(unknown.contains("collectBlocks") && unknown.contains("没有「flyToMoon」这个动作"), "{unknown}");

        // 必填参数缺失 → 给出正确写法示例。
        let missing = build_command("collectBlocks", &json!({"num": 4})).unwrap_err();
        assert!(missing.contains("缺少必填参数 kind"), "{missing}");
        assert!(missing.contains("\"kind\""), "{missing}");

        // 取值域。
        let over = build_command("collectBlocks", &json!({"kind": "log", "num": 500})).unwrap_err();
        assert!(over.contains("得在 1 到 64 之间"), "{over}");

        // 未知参数名。
        let extra = build_command("follow", &json!({"speed": 3})).unwrap_err();
        assert!(extra.contains("没有名为 speed 的参数"), "{extra}");

        // 数组按声明顺序、裸字符串按第一个参数；数字字符串会被转成整数。
        let positional = build_command("craftItem", &json!(["stick", "4"])).unwrap();
        assert_eq!(positional.target, "minecraft:stick");
        assert_eq!(positional.count, 4);
        let bare = build_command("placeHere", &json!("Torch")).unwrap();
        assert_eq!(bare.target, "torch");
        assert_eq!(bare.count, 1);

        // 坐标类动作把 target 渲染成人话，params 保留原始数字给模组。
        let goto = build_command("goTo", &json!({"x": 120, "y": 71, "z": -44})).unwrap();
        assert_eq!(goto.action, "goto");
        assert_eq!(goto.target, "120, 71, -44");
        assert_eq!(goto.params["z"], json!(-44.0));
    }

    #[test]
    fn conversation_is_folded_for_openai_compatible_apis() {
        let turns = vec![
            Turn { role: "assistant".into(), content: "我先等等".into() },
            Turn { role: "user".into(), content: "去砍树".into() },
            Turn { role: "system".into(), content: "（自动播报）砍了 3 个".into() },
            Turn { role: "user".into(), content: "再来点".into() },
            Turn { role: "assistant".into(), content: "好".into() },
        ];
        let out = strict_format(&turns);
        // 首条不能是 assistant。
        assert_eq!(out[0]["role"], json!("user"));
        // system 轮次折成 user + SYSTEM: 前缀，连续 user 轮次合并。
        let roles: Vec<&str> = out.iter().map(|m| m["role"].as_str().unwrap()).collect();
        assert_eq!(roles, vec!["user", "assistant", "user", "assistant"]);
        // 连续的同角色轮次会并成一条，system 折进同一个 user 消息里。
        let merged = out[2]["content"].as_str().unwrap();
        assert_eq!(merged, "去砍树\nSYSTEM: （自动播报）砍了 3 个\n再来点");
    }

    #[test]
    fn history_is_compacted_deterministically() {
        let mut root = serde_json::Map::new();
        root.insert("turns".into(), json!([]));
        for i in 0..34 {
            root.get_mut("turns")
                .unwrap()
                .as_array_mut()
                .unwrap()
                .push(json!({ "role": if i % 2 == 0 { "user" } else { "assistant" }, "content": format!("第 {i} 句") }));
        }
        compact_turns(&mut root);
        let left = root.get("turns").unwrap().as_array().unwrap().len();
        assert!(left < MAX_TURNS, "压缩后应留 {MAX_TURNS} 轮以内，实际 {left}");
        let summary = root.get("summary").unwrap().as_str().unwrap();
        assert!(summary.contains("user: 第 0 句") && summary.contains("assistant: 第 9 句"), "{summary}");
        assert!(!summary.contains("第 20 句"), "近期轮次不该被摘要吃掉");
    }

    #[test]
    fn every_command_maps_to_a_known_mod_action() {
        let known = [
            "follow", "stop", "come", "look", "explore", "collect", "pickup", "craft", "smelt", "place",
            "goto", "chest_put", "chest_take", "chest_view", "give", "discard", "fight", "say",
        ];
        for cmd in COMMANDS {
            assert!(known.contains(&cmd.action), "{} 映射到未知动作 {}", cmd.name, cmd.action);
        }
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
