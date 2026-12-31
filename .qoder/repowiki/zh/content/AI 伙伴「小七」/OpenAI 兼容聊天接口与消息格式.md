# OpenAI 兼容聊天接口与消息格式

<cite>
**本文引用的文件**
- [ai.rs](file://src-tauri/src/ai.rs)
- [api.ts](file://src/api.ts)
- [AuroraCompanionMod.java](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java)
- [XiaoqiEntity.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java)
- [XiaoqiMod.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java)
</cite>

## 目录

1. [简介](#简介)
2. [配置项与默认模型回退](#配置项与默认模型回退)
3. [终结点拼接规则](#终结点拼接规则)
4. [本地回环服务与命令封装](#本地回环服务与命令封装)
5. [对话请求体结构](#对话请求体结构)
6. [命令块协议与 `/result` 端点](#命令块协议与-result-端点)
7. [动作指令表（COMMANDS）](#动作指令表commands)
8. [对话记忆：定长轮次、确定性压缩与现状注入](#对话记忆定长轮次确定性压缩与现状注入)
9. [响应解析与异常分支](#响应解析与异常分支)
10. [动作解析与“不依赖辅助生成”的限制](#动作解析与不依赖辅助生成的限制)
11. [模组触发链路](#模组触发链路)
12. [HTTP 调用示例](#http-调用示例)
13. [常见问题排查](#常见问题排查)
14. [性能与超时策略](#性能与超时策略)
15. [结论](#结论)

## 简介

本文面向 Aurora 启动器中的 AI 伙伴「小七」，说明其内置的 OpenAI 兼容聊天接口实现：Rust 端如何构造并发送聊天请求、如何处理 BaseURL、Model 与 API Key、如何解析 `choices[0].message.content`，以及智谱 BigModel 的特殊默认模型与路径补全逻辑。同时记录前端 Tauri 命令封装、游戏内模组如何通过 JVM 参数发起请求，以及当前的动作路由方式：**模型在回复末尾用 ```command 代码块携带 `{name, params}` 调用契约，只有该代码块会被真正执行；当模型侧解析或参数校验失败时，完整错误句作为 system 轮次回灌重试（最多 3 次），仍不合法时才退回 Rust 侧的本地关键词兜底路径**。

该文档不直接粘贴长源码块，而是通过精确的文件路径与行号引用实现位置，便于开发者对照阅读。

## 配置项与默认模型回退

### 配置字段

| 字段 | 来源 | 含义 | 备注 |
|---|---|---|---|
| `base_url` | `settings.ai_base_url` | OpenAI 兼容接口前缀 | 可为空；为空时使用 DeepSeek 默认值 |
| `model` | `settings.ai_model` | 目标模型名 | 用户留空时会按 BaseURL 自动填充 |
| `key` | `settings.ai_key` | DPAPI 加密落盘的 API Key | 解密后才用于上游认证 |
| `name` | `settings.ai_name` | 伙伴称呼 | 为空时回退为 `小七` |
| `enabled` | `settings.ai_enabled` | 是否启用 AI 伙伴 | 由 `AiSettingsView.enabled` 反映给前端 |

前端类型声明位于 `src/api.ts`：

| TypeScript 类型 | 关键字段 |
|---|---|
| `AiSettingsInput` | `enabled`、`base_url`、`model`、`key?`、`name` |
| `AiSettingsView` | `enabled`、`base_url`、`model`、`key_set`、`name` |
| `AiReply` | `reply` |

后端对应结构体也在同一模块中定义，其中 `AiSettingsView.key_set` 只表示密钥是否已通过 DPAPI 落盘，并不代表当前配置是否真正可用。

**小节来源**
- [ai.rs:36-52](file://src-tauri/src/ai.rs#L36-L52)
- [ai.rs:86-92](file://src-tauri/src/ai.rs#L86-L92)
- [api.ts:209-223](file://src/api.ts#L209-L223)

### 智谱 BigModel 的模型回退

智谱 BigModel 的 GLM 系列在 OpenAI 兼容模式下有两个特殊性：

1. 常量 `ZHIPU_BASE_URL` 固定为 `https://open.bigmodel.cn/api/paas/v4`；
2. 当用户把 BaseURL 设置为智谱域名、但没有填具体 `model` 时，应当回退到 `glm-5.4`。

因此存在以下辅助函数：

| 名称 | 作用 |
|---|---|
| `is_zhipu_base(base_url)` | 大小写不敏感地判断域名是否包含 `bigmodel.cn` |
| `default_model_for(base_url)` | 若命中智谱域名则返回 `glm-5.4`，否则返回 `deepseek-chat` |
| `effective_model(settings)` | 如果 `settings.ai_model` 非空就原样返回；否则交给 `default_model_for` 按 BaseURL 决定 |

测试断言覆盖的关键场景包括：

- 纯域名 `https://open.bigmodel.cn` → 使用 `glm-5.4`。
- `https://api.deepseek.com` → 使用 `deepseek-chat`。
- `ZHIPU_BASE_URL` 本身也能走到 `glm-5.4`。

需要强调的是：**只有 `model` 为空时才回退**。如果用户在设置面板显式填写了任何字符串，哪怕拼错，也会被原样发送给上游——这正是第 404 模型不存在问题的常见根因，排查时应优先核对 `AiSettingsView.model`。

**小节来源**
- [ai.rs:74-92](file://src-tauri/src/ai.rs#L74-L92)
- [ai.rs:675-680](file://src-tauri/src/ai.rs#L675-L680)

## 终结点拼接规则

`chat_endpoint(base_url)` 负责把用户配置的 BaseURL 转为完整聊天路径。其顺序如下：

1. 先去掉末尾 `/`。
2. 如果已经是 `/chat/completions`，则保持不动，不做二次拼接。
3. 尝试解析为 URL；若已带非空且非根路径，则在末尾追加 `/chat/completions`。
4. 若命中 `is_zhipu_base`（不含 `/chat/completions`），补充为 `/api/paas/v4/chat/completions`。
5. 其余情况补充为 `/v1/chat/completions`。

```mermaid
flowchart TD
    Start(["base_url"]) --> Trim["去除末尾斜杠"]
    Trim --> IsFull{"末尾已是 /chat/completions？"}
    IsFull -->|是| Keep["直接使用 base_url"]
    IsFull -->|否| Parse["reqwest::Url::parse"]
    Parse --> HasPath{"URL path 非空或非根？"}
    HasPath -->|是| AppendChat["base + /chat/completions"]
    HasPath -->|否| IsZhipu{"域名含 bigmodel.cn？"}
    IsZhipu -->|是| AppendPaaS["base + /api/paas/v4/chat/completions"]
    IsZhipu -->|否| AppendV1["base + /v1/chat/completions"]
```

测试用例验证了四组行为：

| 输入 | 期望输出 |
|---|---|
| `https://api.deepseek.com` | `.../v1/chat/completions` |
| `https://open.bigmodel.cn/api/paas/v4` | `.../api/paas/v4/chat/completions` |
| `https://open.bigmodel.cn/api/paas/v4/chat/completions` | 原值 |
| `https://open.bigmodel.cn` | `.../api/paas/v4/chat/completions` |

这一设计使三种填写方式都能工作：

- 只填域名，例如 `https://open.bigmodel.cn`。
- 填基础前缀，例如 `https://open.bigmodel.cn/api/paas/v4`。
- 直接填完整 Chat Completions 路径，用于自建代理或其他兼容网关。

**图表来源**
- [ai.rs:655-673](file://src-tauri/src/ai.rs#L655-L673)
- [ai.rs:944-968](file://src-tauri/src/ai.rs#L944-L968)

## 本地回环服务与命令封装

### Rust 运行态

`RUNTIME` 是一个进程级 `OnceLock<Mutex<Option<Arc<AiRuntime>>>>`，保证一个 Tauri 实例最多监听一个本地端口、共用一个安全令牌和停止标志。`ensure_server(app, player)` 的行为是：

- 如果已有未停止的运行态，直接返回 `-Daurora.ai.port`、`-Daurora.ai.token`、`-Daurora.ai.player` 三个 JVM 参数。
- 否则绑定 `127.0.0.1:0` 取操作系统分配的本地端口，生成随机 Token，放入线程运行的 `accept_loop`，并通过 `app.emit("ai-log", ...)` 通知前端服务就绪信息。

`jvm_args` 强制使用单个 `-Dkey=value` 形式：注释明确指出，拆分元素会导致端口号被 JVM 误认为主类名，从而让 Java 进程退出。

**小节来源**
- [ai.rs:145-190](file://src-tauri/src/ai.rs#L145-L190)

### 前端命令封装

`src/api.ts` 的 `api` 对象导出四个 AI 相关命令：

| 方法 | Tauri 命令 | 参数 | 返回 |
|---|---|---|---|
| `aiSettings()` | `ai_get_settings` | 无 | `AiSettingsView` |
| `aiSaveSettings(settings)` | `ai_save_settings` | `AiSettingsInput` | `AiSettingsView` |
| `aiTestChat(message)` | `ai_test_chat` | `{ message }` | `AiReply` |
| `aiInstallCompanion(instanceId)` | `ai_install_companion` | `{ instanceId }` | `string`（安装日志） |

推荐调用顺序为：读取设置 → 校验 `key_set` → 填写 `base_url` / `model` / `name` / `key` → `aiSaveSettings` → `aiTestChat` 做一次最小可用性验证。

需要区分两层语义：`aiTestChat` 走的是“只说话”路径（`with_actions = false`），不会向模型注入指令表，也不会产出动作；真正携带动作协商能力的是游戏内 `/chat` 与 `/result` 端点的 HTTP 通道。若后续要在界面中直接展示小七的动作安排，应新增独立的 `aiChatWithCommandBlocks` / `aiGetResult` 类 Tauri 命令分别对应 `/chat` 与 `/result`，其返回结构与下文 HTTP 报文一致（`reply` + `action` + `target` + `count` + `params`）。

**小节来源**
- [api.ts:493-496](file://src/api.ts#L493-L496)
- [ai.rs:1600-1660](file://src-tauri/src/ai.rs#L1600-L1660)

## 对话请求体结构

### `/chat` 收到的请求

上游模组或测试入口通过 TCP 发给本机的 JSON 只需携带：

| 字段 | 类型 | 是否必填 | 默认行为 |
|---|---|---|---|
| `player` | string | 可选 | 未提供时取 `"Player"` |
| `message` | string | 必需 | 实际指令 |
| `singleplayer` | boolean | 可选 | `/hello` 场景区分单机/多人 |
| `eventsJson` | string | 可选 | `/observe` 事件数组的 JSON 字符串 |

Rust 侧先把所有字段按 `Value` 反序列化失败降级到 `Null`，再逐步 `.get().and_then(as_str)` 取出；任何一层缺失都静默回退默认值，不会在请求层抛错。

### `/chat` 向 LLM 发出的真实请求

进入 `/chat` 后，内部先 `push_turn(user)` 记录本轮玩家发言，再由 `chat_command` 驱动多轮对话循环；每轮通过 `chat_turn(..., with_actions = true)` 组装并发送请求。请求体字段如下：

| 请求字段 | 取值来源 | 说明 |
|---|---|---|
| `model` | `effective_model(&settings)` | 空模型名才会按 BaseURL 回退 |
| `messages` | `[system] + strict_format(turns)` | system 为首轮，随后是历史 `user`/`assistant` 轮次 |
| `max_tokens` | `with_actions ? 500 : 300` | 带指令表时放宽到 500 |
| `temperature` | 字面量 `0.8` | 控制随机性 |
| Authorization | `bearer_auth(key.trim())` | Key 为空时不写入 header |

`system` 内容依次包含：人格设定、说话与指令块规则（带 `with_actions` 时注入完整指令表 `command_docs()`）、更早对话摘要（`summary`）、模组上报的当前世界状态（`state_text`）、以及最近 20 条操作记录的聚合文本。历史轮次不再逐条堆叠，而是经 `strict_format` 归一化后追加。

```mermaid
sequenceDiagram
    participant Mod as "Minecraft 模组"
    participant Local as "本地回环服务"
    participant Loop as "chat_command 循环"
    participant Reply as "chat_turn"
    participant Model as "OpenAI 兼容接口"

    Mod->>Local: POST { player, message }
    Local->>Loop: chat_command(message, state)
    Loop->>Loop: push_turn("user", message)
    loop 最多 MAX_COMMAND_ATTEMPTS(3)
        Loop->>Reply: chat_turn(with_actions=true)
        Reply->>Model: POST { model, messages, max_tokens=500, temperature=0.8 }
        Model-->>Reply: choices[0].message.content
        alt 无指令块
            Reply-->>Loop: 纯正文
            Loop-->>Mod: { reply, action:"none" }
        else 有指令块但非法
            Loop->>Loop: push_turn("system", 错误句)
        else 指令块合法
            Loop-->>Mod: { reply, action, target, count, params }
        end
    end
    Note over Local,Mod: 上游不可用时退回 plan_action 关键词兜底
```

**图表来源**
- [ai.rs:1300-1360](file://src-tauri/src/ai.rs#L1300-L1360)
- [ai.rs:1590-1720](file://src-tauri/src/ai.rs#L1590-L1720)

### `messages` 的累积方式

真正的上下文由三部分构成，而不是把整份记忆塞进单条 `system`：

1. **对话轮次**：`conversation(app, player)` 从玩家记忆文件读出 `turns` 数组（每轮 `{role, content}`）与 `summary` 摘要串，再由 `strict_format` 折成 OpenAI 兼容形状（`system` 折为 `user` + `SYSTEM:` 前缀，同角色连续轮次合并，首个 assistant 之前补一条 `SYSTEM: （对话开始）`）；
2. **系统设定的短期记忆窗口**：`recent_events_text(&memory, 20)` 抽取最近 20 条事件的 `type:detail` 并以中文分号连接，作为 `system` 的一部分注入；
3. **世界现状**：`state_text(parsed)` 把模组随请求上报的 `!stats` / `!entities` / `!nearbyBlocks` / `!inventory` 合成一段状态文本，一并附在 `system` 尾部。

`/observe` 收到事件后，把新条目追加到 `events` 数组，超过 60 条裁剪最早部分；主动吐槽走独立冷却路径，最多参考最近 12 条事件生成不超过 25 字的 remark。

**小节来源**
- [ai.rs:1008-1050](file://src-tauri/src/ai.rs#L1008-L1050)
- [ai.rs:1036-1060](file://src-tauri/src/ai.rs#L1036-L1060)
- [ai.rs:1490-1530](file://src-tauri/src/ai.rs#L1490-L1530)

## 命令块协议与 `/result` 端点

### 协议约定

Rust 侧采用 mindcraft 的做法，不使用各家质量参差的 tool calling，而是让模型把要做的事写进回复**末尾**的代码块：

- 语言标签必须是 `command`（也兼容 `json`、`json5` 与无标签围栏）；其它标签（`minecraft`、`text` 等）**一律不执行**，因此模型可以在正文里谈论指令、举例甚至解释“你可以用 !placeHere”，都不会真的动手。
- 代码块内容是**一行 JSON 对象**：`{"name": "<动作名>", "params": { ... }}`。键名宽容处理：`name` / `command` 均可，参数键支持 `params` / `parameters` / `args` / `arguments`。
- `parse_command_block` 扫描全文，**只取最后一个符合标签要求的围栏**，避免连着写两个块时前面的块抢跑；正文（围栏之前的部分）被剥离为 `speech`，即伙伴要说出口的话。
- 若围栏没有换行或没有闭合，返回一个带完整错误句的 `ParsedBlock`，提示模型重写；JSON 非法、不是对象、缺少 `name` 同样以完整句子告知模型。

由于正文讨论不会触发行为，而“只说不做”的回合（`parse_command_block` 返回 `None`）会直接以 `plain_speech(raw)` 作为回复返回 `action = "none"`，模型的自由发挥空间很大，安全性完全由“仅围栏内执行”这一条约束保证。

### 校验与重试

`build_command(name, raw_params)` 负责把指令块转换为可执行的 `AiAction`：

- `find_command` 对名称做小写、去 `!`、空格转下划线归一化后查 `COMMANDS`，再经 `COMMAND_ALIASES` 映射近义词（如 `stay/wait/idle → stop`、`chop/mine/collect/gather → collectBlocks`、`throw/drop → discard`、`attack/kill → fight` 等）；找不到动作时错误句会列出全部可用动作。
- `params` 允许写成对象、按声明顺序的数组、或裸字符串（当作第一个参数）。未知参数名报错；必填参数缺失时报错并附正确写法示例；可选参数缺省时用 `ParamSpec.default` 补齐。
- `convert_arg` 按 `ParamKind` 做类型转换与范围校验：Int 接受数字/字符串/布尔并四舍五入，Num 接受数字/字符串，Text 经 `normalize_text` 清洗（转小写、空白与连字符统一为下划线）；越界或未匹配类型都返回完整的中文错误句。

这些错误句不会直接抛给用户，而是由 `chat_command` 以 `system` 轮次 `push_turn` 回灌给模型，然后重新请求一次；整个流程受 `MAX_COMMAND_ATTEMPTS = 3` 约束。**三次都失败时**，返回上一次出现的正文（若无则 `(小七想了三次也没想明白该怎么做)`），动作置为 `none`。

```mermaid
flowchart TD
    Msg["玩家消息"] --> PushUser["push_turn(user)"]
    PushUser --> Call["chat_turn(with_actions=true)"]
    Call --> Ok{"请求成功？"}
    Ok -->|否| Fallback["plan_action 关键词兜底<br/>动作描述写入回复"]
    Ok -->|是| Parse["parse_command_block"]
    Parse --> Block{"找到指令块？"}
    Block -->|否| Plain["plain_speech 作为回复<br/>action=none"]
    Block -->|是| ErrCheck{"block.error 非空？"}
    ErrCheck -->|是| Retry["push_turn(system, 错误句) 重试"]
    ErrCheck -->|否| Build["build_command 校验参数"]
    Build --> Valid{"校验通过？"}
    Valid -->|否| Retry
    Valid -->|是| Done["record_action + 返回 ChatOutcome"]
    Retry --> Attempts{"已达 3 次？"}
    Attempts -->|否| Call
    Attempts -->|是| GiveUp["返回 last_speech，action=none"]
```

**图表来源**
- [ai.rs:596-680](file://src-tauri/src/ai.rs#L596-L680)
- [ai.rs:802-879](file://src-tauri/src/ai.rs#L802-L879)
- [ai.rs:1660-1740](file://src-tauri/src/ai.rs#L1660-L1740)

### `/result` 端点

模组在动作执行完成后把结果回灌进来，对标 mindcraft 把 `execute_res` 写成 system 轮次的做法。请求体只有一个字段：

| 字段 | 类型 | 是否必填 | 默认行为 |
|---|---|---|---|
| `result` | string | 必需 | 空串时忽略，不产生轮次 |

服务端把它包成一条 `system` 轮次写入记忆：`（自动播报）{result}`。下一轮对话中，这条轮次经 `strict_format` 折成 `user` + `SYSTEM:` 前缀进入上下文，于是伙伴就知道自己到底做成没有，而不是永远以为“我这就去”。成功响应固定为 `{"ok": true}`。

提示词中明确要求模型“做完会有『（自动播报）』的系统消息告诉你结果，播报到达前不要把成功挂在嘴边”，与该端点形成闭环。

**小节来源**
- [ai.rs:1338-1352](file://src-tauri/src/ai.rs#L1338-L1352)
- [ai.rs:1585-1595](file://src-tauri/src/ai.rs#L1585-L1595)

## 动作指令表（COMMANDS）

`pub static COMMANDS: &[CommandSpec]` 共 **18 条**，是“伙伴能做什么”的唯一权威来源（单元测试断言 `COMMANDS.len() == 18`）。每条包含模型要写的名字、发给模组的动作令牌、人类可读描述，以及一组 `ParamSpec`。

| 指令名（模型写这个名字） | action 令牌 | 参数语义 |
|---|---|---|
| `follow` | `follow` | 无参数。开始跟随玩家；已在跟随时不必重复调用 |
| `stop` | `stop` | 无参数。立刻停下手头任务并原地待命 |
| `come` | `come` | 无参数。瞬移到玩家身边并恢复跟随 |
| `look` | `look` | `seconds`（可选 int，1–60，默认 5）：看向玩家的秒数 |
| `explore` | `explore` | `radius`（可选 int，8–48，默认 24）：以玩家为圆心的探索半径（格） |
| `collectBlocks` | `collect` | `kind`（必填 text）方块 id 片段；`num`（可选 int，1–64，默认 4）采集个数（不是掉落物个数） |
| `pickupItems` | `pickup` | `num`（可选 int，1–64，默认 8）最多捡几组 |
| `craftItem` | `craft` | `item`（必填 text）物品 id；`num`（可选 int，1–16，默认 1）合成次数（不是产出个数） |
| `smeltItem` | `smelt` | `item`（必填 text）要烧的原料；`num`（可选 int，1–16，默认 1）放多少组原料 |
| `placeHere` | `place` | `type`（必填 text）方块 id；`num`（可选 int，1–16，默认 1）放几个（优先垫成一条直线） |
| `goTo` | `goto` | `x`/`y`/`z`（必填 num，Y 限定 −64..320）世界坐标 |
| `putInChest` | `chest_put` | `item`（可选 text，空=随身栏全放）；`num`（可选 int，0–512，默认 0=全部） |
| `takeFromChest` | `chest_take` | `item`（必填 text）；`num`（可选 int，1–64，默认 1） |
| `viewChest` | `chest_view` | 无参数。查看最近箱子内容，结果作为下一条系统消息告知 |
| `givePlayer` | `give` | `item`（可选 text，空=全部）；`num`（可选 int，0–512，默认 0=全部） |
| `discard` | `discard` | `item`（必填 text）；`num`（可选 int，1–512，默认 512）丢掉多少个 |
| `fight` | `fight` | `mob`（可选 text，英文实体 id，空=任何敌对生物） |
| `say` | `say` | `message`（必填 text）发到游戏聊天栏，不超过 60 个字 |

两类参数提示常量贯穿全表：`BLOCK_HINT` 要求写不带命名空间的英文方块 id（如 `oak_log`、`cobblestone`、`coal_ore`），`ITEM_HINT` 要求写不带命名空间的英文物品 id（如 `oak_planks`、`iron_pickaxe`、`cooked_beef`）。

指令表之外还有 `auto` 令牌，它不由模型写出，而是 `plan_action` 关键词兜底路径专用的自主探索模式。

**小节来源**
- [ai.rs:351-490](file://src-tauri/src/ai.rs#L351-L490)
- [ai.rs:523-560](file://src-tauri/src/ai.rs#L523-L560)
- [ai.rs:1965-1975](file://src-tauri/src/ai.rs#L1965-L1975)

## 对话记忆：定长轮次、确定性压缩与现状注入

记忆持久化在 `data_dir/ai/memory/<sha256(player).json>`，每个玩家一份，原子写入。顶层结构为 `{ turns, summary, events, last_remark }`。

### 30 轮定长记忆

`MAX_TURNS = 30` 是 `turns` 数组的硬上限。每次 `push_turn` 追加一轮后立即调用 `compact_turns` 检查是否需要压缩。

### 确定性压缩

压缩**不额外调用 LLM**，是纯粹的字符串裁剪：

1. 当 `turns.len() >= 30` 时，计算 `take = turns.len() - (MAX_TURNS - MAX_TURNS / 3)`，即每溢出约 10 轮就把最早的一批整体移出；
2. 被移出的轮次按 `role: content[:90]` 逐行追加进 `summary` 字符串；
3. `summary` 受 `SUMMARY_CHAR_CAP = 4000` 字符约束，超长时从最早的整行开始丢弃（不足一整行时直接截断）。

因此任意时刻发给模型的 `messages` 长度都有上界：最多 30 轮原文 + 4000 字符摘要 + 最近 20 条操作记录 + 世界现状。这是“确定性压缩”的含义——成本固定、行为可复现，不会出现摘要幻觉。

### 每轮注入小七现状

除了轮次与摘要，`chat_turn` 还会在 `system` 中注入两段动态文本：

- `state_text(&parsed)`：模组随请求上报的 `!stats` + `!entities` + `!nearbyBlocks` + `!inventory` 合体现状，让伙伴知道自己在哪、附近有什么、背包里有什么；
- `recent_events_text(&memory, 20)`：最近 20 条玩家操作记录（`type:detail`，中文分号连接）。

这两段与 30 轮对话共同构成“小七的现状快照”。测试用例 `conversation_is_folded_for_openai_compatible_apis` 专门校验压缩后轮次数落在 `MAX_TURNS` 以内。

**小节来源**
- [ai.rs:937-1050](file://src-tauri/src/ai.rs#L937-L1050)
- [ai.rs:1490-1540](file://src-tauri/src/ai.rs#L1490-L1540)

## 响应解析与异常分支

### 成功路径

正常 HTTP 成功后，`chat_turn` 使用 `value.pointer("/choices/0/message/content")` 取值，去掉首尾空白；结果为空串时返回空字符串，由上层决定兜底文案：

- `/chat` 路径：无指令块且正文为空时回退为 `（小七想了想，没找到合适的词）`；
- `/hello` 路径：`chat_reply` 对空回复返回 `Err("空回复")`，外层包装为 `（小七在线，但有点迷糊：{error}）`；
- 指令块校验成功但正文为空时，回复形如 `好，收集材料「xxx」x8。`。

### 典型错误码与错误信息

| 条件 | 返回形态 | 说明 |
|---|---|---|
| 无 Authorization 或缺失 Bearer token | 401 `{ "error":"unauthorized" }` | 由本地鉴权层返回 |
| 请求体 > 256 KiB | 413 `{ "error":"body too large" }` | 防止畸形 body 耗尽内存 |
| 服务已停止 | 503 `{ "error":"shutting down" }` | `stop.load(SeqCst)` 为 true |
| 路由不存在 | 404 `{ "error":"not found" }` | 仅处理 `/hello`、`/observe`、`/chat`、`/result` |
| AI Key 未配置 | `Err` 消息含 `还没有配置 AI 接口密钥` | 解密后的明文仍为空 |
| upstream 401/404/4xx/5xx | `HTTP {status}：{error.message}` | 组合 HTTP 状态与上游 detail |
| reqwest 阶段失败 | `请求 AI 接口失败：{e}` | DNS、TLS、超时、拒绝等均落入此分支 |
| 上游 200 但无内容 | 空串 / `（小七想了想，没找到合适的词）` | 仍在 `Ok` 分支返回 |
| 指令块 JSON 非法 | 内部重试，最终 `（小七想了三次也没想明白该怎么做）` | 见命令块协议小节 |

注意 `response.json().await.unwrap_or(Value::Null)` 不会中断后续流程，所以即使响应体是 HTML、乱码或截断 JSON，也只是让 error.detail 变成 `接口返回错误`；真正的业务差异还是由 `status.is_success()` 决定。

**小节来源**
- [ai.rs:1300-1380](file://src-tauri/src/ai.rs#L1300-L1380)
- [ai.rs:1660-1745](file://src-tauri/src/ai.rs#L1660-L1745)

## 动作解析与“不依赖辅助生成”的限制

### 数量解析约束（兜底路径）

所有带数量的动作都由 `first_number(text)` 统一提取第一个正整数，并钳制到 `1..=64` 区间；未检测到数字时按动作语义给出缺省值：

| 动作 | 缺省 count | 触发后行为 |
|---|---|---|
| `craft` | 1 | 无法识别目标物品时直接返回 `none` |
| `pickup` | 4 | 仅回填目标数量，不匹配 `COLLECT_TARGETS` |
| `collect` | 4 | 通过 `COLLECT_TARGETS` 表解析目标方块类别 |

`first_number` 遇到首个非 ASCII 数字即停止累加，因此“做 4 个火把”能正确取到 4，而“做 12 个 64 格的箱子”也只取首次出现的 12。

### 兜底路径的匹配顺序与优先级

`plan_action` 自顶向下使用 `contains_any` 硬编码匹配，**第一个命中的分支获胜**，因此顺序本身就是优先级。最新匹配顺序如下：

1. `auto`：自己玩 / 自己去玩 / 自行 / 自动 / 挂机 / 自由活动 / 随便玩 / auto / free play
2. `stop`：停下 / 停止 / 待命 / 别动 / 别跟 / stop / stay / wait
3. `follow`：跟随 / 跟着 / 跟上 / follow
4. `come`：过来 / **回来 / 回我 / 回到我 / 回身边** / come here / come
5. `explore`：探索 / 逛逛 / 转转 / 四处看看 / 探险 / explore / wander
6. `look`：看我 / look
7. `craft`：合成 / 制作 / 做一把 / 做一个 / 做一点 / 做点 / 做个 / craft / make a
8. `fight`：打怪 / 攻击 / 战斗 / 杀怪 / 打僵尸 / 怪物 / fight / attack / kill
9. `pickup`：拾取 / 捡起 / 捡东西 / 捡物品 / 捡掉落 / 收集物品 / 收集掉落 / pickup / pick up
10. `collect`：收集 / 采集 / 砍树 / 砍木头 / 挖矿 / 挖石头 / 挖方块 / collect / gather / mine

由于 `pickup` 排在 `collect` 之前，像 `收集掉落物`、`捡东西` 这类同时命中两个集合的词都会走 `pickup`。`pick up` 的写法会被归一化后以 substring 匹配，因此对 `pickup` 也生效。

`collect` 的目标来自 `COLLECT_TARGETS` 表，新增的 `ore` 条目形如 `(["矿", "矿石", "ore"], "ore")`。它既会命中 `stone`（因为 `collect` 分支同样扫描这些 key），也会命中真正的矿脉——下游模组依据 `target == "ore"` 区分 stone 与 ore 两类方块的开采方式。

### 命令块优先，关键词路由为回退

这是本节相对早期版本最重要的变化：**动作不再默认由 Rust 侧关键词路由完成**。

- **在线时**：动作由模型按 `COMMANDS` 表决定，写在 ```command 代码块里；Rust 只做类型域校验与规范化，错误作为 system 轮次回灌重试（最多 3 次）。
- **离线或请求失败时**：`chat_turn` 返回 `Err`，`chat_command` 捕获后调用 `plan_action(message)` 做本地关键词兜底——`none` 时回复 `（小七联系不上思绪：{error}）`，否则回复 `（线上脑子暂时联系不上，不过这个我听得懂——{describe()}）`，并把动作 `record_action` 记入记忆。

`plan_action` 的定义注释明确写着“本地关键词兜底：AI 接口连不上时仍能让『过来』『砍树』这类话有反应。在线时不用它”。

```mermaid
flowchart LR
    Message["玩家消息"] --> Cmd["chat_command：指令块路径"]
    Cmd --> Online{"LLM 可用？"}
    Online -->|是| Block["parse_command_block + build_command"]
    Online -->|否| Plan["plan_action 关键词兜底"]
    Block --> Action["AiAction(action,target,count,params)"]
    Plan --> Action
    Action --> Mod["返回模组执行"]
```

**图表来源**
- [ai.rs:230-290](file://src-tauri/src/ai.rs#L230-L290)
- [ai.rs:1680-1730](file://src-tauri/src/ai.rs#L1680-L1730)

`AiAction` 的结构保持不变，只是 `params` 成为 1.0.3 起模组读取的主字段，`target` / `count` 作为旧模组的兼容位：

| 字段 | 类型 | 说明 |
|---|---|---|
| `action` | `String` | none / follow / stop / come / look / explore / pickup / collect / fight / craft / smelt / place / goto / chest_* / give / discard / say / auto |
| `target` | `String` | 兼容旧模组（1.0.2）：方块类别或物品 id |
| `count` | `u32` | 兼容旧模组的数量字段 |
| `params` | `Value` | 结构化参数，1.0.3 起的模组读这个字段；旧模组解析时会忽略多余键 |

之所以优先选择代码块而非 tool calling，是因为智谱 BigModel 的 OpenAI 兼容实现**不支持 assistant prefill，也不支持 `json_schema`**；交给大模型生成结构化动作会出现请求被拒或字段静默丢失的问题。代码块方案的好处是：模型可以在正文里随便聊、随便举例（说到“你可以用 !placeHere”并不会真的去放方块），而参数在发给模组之前就按类型和取值域校验，错误用完整句子回灌给模型重试——**一次幻觉只多花一次补全，不会变成一次失败的动手**。

**小节来源**
- [ai.rs:206-290](file://src-tauri/src/ai.rs#L206-L290)
- [ai.rs:90-140](file://src-tauri/src/ai.rs#L90-L140)
- [ai.rs:879-935](file://src-tauri/src/ai.rs#L879-L935)

## 模组触发链路

Rust 端不直接启动 Minecraft，而是通过 `ensure_server` 给出三个 JVM 参数：

- `-Daurora.ai.port=<本地端口>`
- `-Daurora.ai.token=<一次性 Token>`
- `-Daurora.ai.player=<玩家名>`

Java 模组启动时读取这些属性，即可直连 `http://127.0.0.1:<port>`。因为地址是本地回环，外部进程无法访问，Token 充当唯一的身份认证；没有合法 bearer token 的请求统一得到 401。

模组侧职责分工为：

| 文件 | 职责 |
|---|---|
| `AuroraCompanionMod.java` | Fabric 公共入口，注册 `aurora-companion:xiaoqi` 实体类型与属性 |
| `XiaoqiMod.java` | 实验版入口，注册 `mcne:xiaoqi` 幽灵实体 |
| `XiaoqiEntity.java` | 渲染、锚点跟随、朝向更新；不提供原版 AI、物理或受伤逻辑 |

核心要点是：**模组里不包含网络请求和 AI 逻辑**，它只呈现位置和外观结果，以及把玩家的操作事件与 `/result` 执行结果回传给 Rust。对话语义解析、指令块校验、动作分发、OpenAI 请求都在 Rust 的本地回环服务完成。因此修改聊天协议或新增 BaseURL 兼容方式时，通常不需要改动模组源码。

游戏内触发方式是聊天框输入以 `!` 开头的指令（如 `!follow`、`!collect`），模组把消息原文透传给 `/chat`；Rust 侧并不解析 `!` 前缀，它只看文本内容——所以无论是自然语言还是 `!` 指令，都走同一条链。

**小节来源**
- [ai.rs:145-190](file://src-tauri/src/ai.rs#L145-L190)
- [AuroraCompanionMod.java:13-36](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java#L13-L36)
- [XiaoqiMod.java:15-37](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java#L15-L37)

## HTTP 调用示例

### curl 调用本地回环服务

前置条件：

1. 目标为 `http://127.0.0.1:<aurora.ai.port>`。
2. Header 必须包含 `Authorization: Bearer <aurora.ai.token>`。
3. Content-Type 设为 `application/json`。
4. body 至少包含 `message`。

请求示例：

```text
curl --location --request POST "http://127.0.0.1:PORT/chat" \
  --header "Authorization: Bearer YOUR_TOKEN" \
  --header "Content-Type: application/json" \
  --data "{\"player\":\"YourPlayerName\",\"message\":\"帮我砍几棵橡木\"}"
```

成功响应携带完整动作元信息（供模组决定真正调用哪个客户端逻辑）：

```json
{
  "reply": "好，我去附近找几棵橡木。",
  "action": "collect",
  "target": "",
  "count": 8,
  "params": { "kind": "oak_log", "num": 8 }
}
```

回灌执行结果：

```text
curl --location --request POST "http://127.0.0.1:PORT/result" \
  --header "Authorization: Bearer YOUR_TOKEN" \
  --header "Content-Type: application/json" \
  --data "{\"result\":\"已采集 oak_log x8，放进随身栏\"}"
```

响应：

```json
{ "ok": true }
```

鉴权失败：

```text
HTTP/1.1 401 Unauthorized
Content-Type: application/json
Content-Length: 21
Connection: close

{"error":"unauthorized"}
```

路由不存在：

```text
HTTP/1.1 404 Not Found
Content-Type: application/json
Content-Length: 21
Connection: close

{"error":"not found"}
```

### Rust reqwest 调用上游接口

Rust 内部使用的是：

- 由 `crate::http_client(app)` 取得共享客户端；
- `client.post(endpoint).json(&payload).timeout(Duration::from_secs(40))`；
- 可选的 `request.bearer_auth(api_key)`；
- `response.status()` 配合 `response.json().await` 读整个响应体；
- 成功时用 `value.pointer("/choices/0/message/content")` 取值。

这意味着调用方看到的完整上游 JSON 形状，比精简后的 `AiReply.reply` 要多一层 `data.choices[].message` 结构。

### 前端最小使用流程

```text
aiSettings()              → 读基线设置与 key_set
aiSaveSettings({ base_url, model, name, key }) → 保存并回传新视图
aiTestChat("你好")        → 用相同 BaseURL 与 Model 跑一次真实请求（只说话路径）
```

返回类型 `AiReply` 只包含 `reply`，因此上层 UI 应把其它诊断字段视作扩展字段而非契约字段。需要在界面中呈现动作时，参照 `/chat` 的返回结构新增 `aiChatWithCommandBlocks` / `aiGetResult` 命令封装。

**小节来源**
- [api.ts:493-496](file://src/api.ts#L493-L496)
- [ai.rs:1590-1660](file://src-tauri/src/ai.rs#L1590-L1660)
- [ai.rs:1338-1352](file://src-tauri/src/ai.rs#L1338-L1352)

## 常见问题排查

### Key 无效导致 401

**现象**

- `aiTestChat` 抛出类似 `HTTP 401：...`。
- 本地服务仍可接受请求，转发成功。
- `AiSettingsView.key_set` 为 true。

**原因**

Key 已经通过 DPAPI 正确解密并使用，错误发生在上游鉴权层；也可能是代理拦截并重写了响应。

**排查顺序**

1. 重新用 `aiSaveSettings` 写入一次 Key，避免复制隐藏字符。
2. 保持 `base_url` 和 `model` 不变，再用 `aiTestChat` 验证。
3. 如果仍 401，检查账号配额、Key 权限、代理网关鉴权，不要反复清空 AI Key。
4. 注意错误信息格式是 `HTTP {状态}：{error.message}`，其中的 `error.message` 才是上游原话。

**对应实现位置**

- `chat_turn` 先解密 `ai_key`，再判空并返回明确错误文案。
- 上游失败路径把 status 与 `error.message` 组合为新错误串。

**小节来源**
- [ai.rs:1590-1600](file://src-tauri/src/ai.rs#L1590-L1600)
- [ai.rs:1640-1660](file://src-tauri/src/ai.rs#L1640-L1660)

### 模型名不匹配

**现象**

- 返回 `HTTP 404：...` 或上游报告模型不存在。
- `base_url` 与 Key 看起来都没问题。

**原因**

`effective_model` 只在 `settings.ai_model` 空白时才回退；一旦用户填写过模型名，哪怕拼错也会原样发送。

**排查顺序**

1. 对比 `AiSettingsView.model` 与上游控制台列出的可用模型名。
2. 智谱用户的 BaseURL 应使用 `https://open.bigmodel.cn` 或 `.../api/paas/v4`，并把模型改为 `glm-*` 系列。
3. 检查 BaseURL 是否有尾斜杠；`chat_endpoint` 对 `/chat/completions` 结尾做了保护，不会对已完整路径再次拼接。
4. 用 `aiTestChat` 分别替换不同 `model` 快速比对。

**小节来源**
- [ai.rs:655-673](file://src-tauri/src/ai.rs#L655-L673)
- [ai.rs:675-680](file://src-tauri/src/ai.rs#L675-L680)
- [ai.rs:944-968](file://src-tauri/src/ai.rs#L944-L968)

### 请求体缺失 messages 字段

**现象**

- 上游返回 400 或 500，但本地只显示普通网络错误。
- 或用 curl 直接发 BaseURL 时同样报错。

**原因**

`chat_turn` 始终构造 `model`、`messages`、`max_tokens`、`temperature`，正常分支不会出现 messages 为空。如果第三方代理丢弃或重写字段，错误详情会在 `error.message` 中写明。

**排查顺序**

1. 先把 `aiTestChat` 的请求等价地在命令行中向 BaseURL 重放，观察上游原始 JSON。
2. 确认上游要求的是 OpenAI 标准 fields，而不是某些国内 SDK 独有的字段。
3. 检查企业代理、WAF、TLS 终止点是否压缩或改写 JSON body。
4. 看错误串中的 `HTTP {code}` 数字，把它和上游文档的状态码对照。

**小节来源**
- [ai.rs:1620-1660](file://src-tauri/src/ai.rs#L1620-L1660)

### 网络代理导致的连接失败

**现象**

- 返回 `请求 AI 接口失败：...`，或直接看到 `（小七联系不上思绪：...）`。
- 浏览器可以访问该 BaseURL，应用内仍然失败。
- 长时间等待后达到 40 秒。

**排查顺序**

1. 先看 Tauri 设置中的 `proxy` 是否指向可用代理；
2. 用 `testProxy` 或外部命令确认同一代理能解析 DNS、建立 TCP 并完成 TLS；
3. 注意 40 秒超时在 `send().await` 之后发生，DNS、握手失败、连接拒绝都是 reqwest 层的 `SendError`；
4. 若 BaseURL 经过 HTTPS 升级的代理，确认代理允许 tunneling 到目标域名；
5. 兜底路径生效后（`plan_action` 仍能听懂“过来”“砍树”），说明问题在上游连通性而非指令理解。

**小节来源**
- [api.ts:204-215](file://src/api.ts#L204-L215)
- [ai.rs:1650-1660](file://src-tauri/src/ai.rs#L1650-L1660)
- [ai.rs:1700-1725](file://src-tauri/src/ai.rs#L1700-L1725)

### 模型不执行动作 / 动作与数量不符合预期

**现象**

- 模型明明说了“我这就去”，却没有动作。
- 说“回收拾石头上掉的东西”走了 `collect` 而不是 `pickup`。
- “收集 2 块”变成 `collect`，count = 64。

**原因与排查**

1. **模型只说不做**：检查回复里是否真的出现了 ```command 围栏。正文提到指令不会触发行为——这是设计如此；如果确实想要动作，看日志里有没有三次重试后放弃的痕迹（`(小七想了三次也没想明白该怎么做)`）。
2. **指令名不认识**：`build_command` 的错误句会列出全部 18 个可用动作，照着改即可；常用近义词已由 `COMMAND_ALIASES` 自动映射。
3. **参数越界或类型不符**：例如 `num: 500` 超出 `collectBlocks` 的 1–64 上界，会得到完整的中文错误句并被回灌重试。
4. **兜底路径的匹配顺序**：`plan_action` 是自顶向下第一个命中，`pickup` 排在 `collect` 之前，因此“收集掉落”会命中 `collect` 分支；反之，“捡到”“捡起”“捡掉落”才会命中 `pickup`。`craft` 的缺省 count 是 1，`pickup`/`collect` 的缺省 count 是 4，而 `first_number` 一律被钳制到 `1..=64`。
5. **`craft` 找不到目标物品 id 或关键字时直接退化为 `none`**，不会被误当成普通聊天。

**建议动作**

1. 确认语句中的动词出现在哪一行匹配列表中；
2. 想表达“拿地上已有的掉落物”时用“拾取/捡起”等 `pickup` 关键词；
3. 想表达“从方块上敲下来/采下来”时用“收集/采集/挖”等 `collect` 关键词；
4. 明确数量时写成“做 8 个火把”“捡 3 个掉落”，避免自然语言里隐含的数字不被 `first_number` 截取；
5. 对 `craft` 一定要带上物品名或 `minecraft:` 前缀 ID，否则动作会被静默放弃。

**小节来源**
- [ai.rs:206-290](file://src-tauri/src/ai.rs#L206-L290)
- [ai.rs:802-879](file://src-tauri/src/ai.rs#L802-L879)
- [ai.rs:1712-1745](file://src-tauri/src/ai.rs#L1712-L1745)

### 模型回退是否符合预期

**现象**

- 用户未填 `model`，却使用了非智谱模型，收到模型不存在错误。

**原因**

`effective_model` 只在 `ai_model.trim().is_empty()` 为真时才回退；手动填写的空串虽然能被 `trim()` 清除，但前后带有其他不可见字符会保留下来。

**排查顺序**

1. 打印 `AiSettingsView.model`，确认它是真正的空值。
2. 对于智谱用户，BaseURL 要包含 `bigmodel.cn`，否则 `is_zhipu_base` 不命中，默认回退到 `deepseek-chat`。
3. 建议用户留空 `model`，让 `ZHIPU_DEFAULT_MODEL = glm-5.4` 生效。

**小节来源**
- [ai.rs:82-92](file://src-tauri/src/ai.rs#L82-L92)
- [ai.rs:675-680](file://src-tauri/src/ai.rs#L675-L680)

### 常见问题速查表

| 症状 | 最可能的根因 | 建议动作 |
|---|---|---|
| 401 Unauthorized | API Key 无效、过期或被代理拦截 | 重新保存 Key，再用 `aiTestChat` 验证 |
| 404 Not Found | 模型名与上游不一致或 BaseURL 拼接异常 | 核对 `model`，检查 `base_url` 尾斜杠 |
| Payload Too Large | 请求体超过 256 KiB | 减少上报频率或关闭多余日志 |
| Service Unavailable | 服务已关闭或 `stop` 置位 | 重启实例 |
| 网络失败 | 代理、DNS、证书或上游拒绝 | 先测代理，再测 curl，再测应用内请求 |
| 总是返回默认提示文本 | 上游 JSON 中没有有效的 `choices[0].message.content` | 检查上游 `choices` 结构与 field 命名 |
| 模型只答话不做事 | 回复里没有 ```command 围栏，或三次重试均失败 | 检查指令名与参数是否在 COMMANDS 取值域内 |
| 智能回答却重复执行动作 | 动作来自 `plan_action` 硬编码兜底（仅在 LLM 不可用时） | 确认是否为离线兜底；调整关键词 |
| 收集行为与预期不符 | `pickup` 与 `collect` 的匹配顺序与缺省 count 不同 | 用明确的“拾取”或“收集/采集”措辞 |
| 伙伴不知道自己做没做成 | 模组没有调用 `/result` 回灌执行结果 | 检查模组侧执行回调 |

## 性能与超时策略

| 方面 | 当前策略 | 影响 |
|---|---|---|
| TCP 连接处理 | 每个连接独立线程 | 对话并发不会被主循环阻塞 |
| 连接读取超时 | 15 秒 | 防止畸形请求长期占用读通道 |
| 上游请求超时 | 40 秒 | 防止单次 LLM 请求拖慢界面 |
| 请求体上限 | 256 KiB | 限制恶意或异常 body 占用的内存 |
| 操作事件上限 | `events` 最多 60 条 | 控制 `system` 提示长度 |
| 对话轮次上限 | `turns` 最多 30 轮（`MAX_TURNS`） | 超出即确定性压缩，不额外调用 LLM |
| 摘要长度上限 | `summary` 最多 4000 字符（`SUMMARY_CHAR_CAP`） | 保证压缩行为可复现 |
| 系统记忆窗口 | 最近 20 条事件 | 兼顾上下文与 token 成本 |
| 主动吐槽间隔 | `REMARK_COOLDOWN = 240` 秒，且累计至少 3 个新事件 | 减少高频打扰与重复 LLM 调用 |
| 单条回复上限 | `with_actions ? 500 : 300` tokens | 控制输出成本与网络耗时 |
| 指令重试上限 | `MAX_COMMAND_ATTEMPTS = 3` | 一次幻觉只多花一次补全 |
| Companion JAR 下载 | 最大 4 MiB，ZIP 头与 SHA256 校验 | 防止伪造模组或超大文件 |

优化建议：

1. 如果平均延迟接近 40 秒，优先检查代理链、DNS、证书链和远端负载；
2. 频繁对话场景可降低 `temperature` 或收紧 `max_tokens`；
3. 大量玩家同时对话会产生多个并行 LLM 请求，应根据部署规模评估上游限流；
4. 指令块校验失败会消耗最多 3 次补全，如果观察到大量“三次也想不明白”，应先修正指令表描述或参数取值域，而不是提高重试次数；
5. 模组侧可通过合并 `/observe` 上报频率来降低系统提示长度波动。

## 结论

AI 伙伴「小七」的 OpenAI 兼容聊天能力集中在 Rust 本地回环服务：Java 模组只提供 JVM 安全标识，不持有 BaseURL、API Key 或对话逻辑；Rust 端集中负责鉴权、BaseURL 规范化、模型回退、指令表下发、提示词拼接、上游请求、记忆存储、错误归一与动作校验；前端通过 `api.ts` 的命令封装完成配置与测试。

要让它稳定工作，关键不在手写每次请求，而是在五层保持一致：

1. **BaseURL 与终结点**：智谱用户可用 `open.bigmodel.cn` 或 `.../api/paas/v4`，其余场景一般用 `/v1/chat/completions`；
2. **Model 回退**：`effective_model` 仅在用户留空时按 BaseURL 选择默认模型，因此不应随意填写拼错的模型名；
3. **消息结构**：首轮 `system` 注入人格、指令表、对话摘要、世界现状与最近 20 条操作记录；其后是 `strict_format` 归一化的对话轮次，不再逐条堆叠原始历史；
4. **动作与响应**：动作优先来自模型在 ```command 代码块中给出的 `{name, params}`；参数按 `ParamSpec` 的类型与取值域校验，失败时以完整错误句作为 system 轮次回灌重试（最多 3 次）；仅在 LLM 不可用时才退回 `plan_action` 的确定性关键词路由；
5. **上下文预算**：`turns` 最多 30 轮、`summary` 最多 4000 字符、`events` 最多 60 条、最近 20 条操作记录，均为确定性裁剪，不额外消耗补全。

只要以上各层成立，`/hello`、`/observe`、`/chat`、`/result` 就能按既定路径把轻量回复、动作安排与执行播报送到玩家眼前。