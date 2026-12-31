# AI 伙伴「小七」

<cite>
**本文引用的文件**
- [ai.rs](file://src-tauri/src/ai.rs)
- [auth.rs](file://src-tauri/src/auth.rs)
- [api.ts](file://src/api.ts)
- [AuroraCompanionMod.java（Fabric）](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java)
- [AuroraCompanionClient.java（Fabric）](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java)
- [fabric.mod.json（Fabric）](file://mod/companion/src/main/resources/fabric.mod.json)
- [AuroraCompanionMod.java（Forge）](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java)
- [ClientCompanion.java（Forge）](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java)
- [CompanionEvents.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionEvents.java)
- [CompanionNetwork.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionNetwork.java)
- [CompanionServer.java（Forge）](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionServer.java)
- [CompanionResults.java（Fabric）](file://mod/companion/src/main/java/me/aurora/companion/CompanionResults.java)
- [XiaoqiEntity.java（实验版）](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java)
- [XiaoqiRenderer.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java)
- [XiaoqiClient.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java)
- [README.md](file://README.md)
- [RELEASE_NOTES.md](file://RELEASE_NOTES.md)
</cite>

## 目录

1. [设计目标与术语](#设计目标与术语)
2. [整体架构](#整体架构)
3. [本地 AI 回环服务](#本地-ai-回环服务)
4. [OpenAI 兼容接口调用](#openai-兼容接口调用)
5. [命令块行动空间](#命令块行动空间)
6. [对话历史、消息格式与记忆存储](#对话历史消息格式与记忆存储)
7. [密钥 DPAPI 加密与配置流程](#密钥-dpapi-加密与配置流程)
8. [动作协议：action / target / count / params](#动作协议action--target--count--params)
9. [结果回灌队列与 /result 端点](#结果回灌队列与-result-端点)
10. [Fabric Companion 模组行为](#fabric-companion-模组行为)
11. [Forge 1.20.1 Companion 模组行为](#forge-1201-companion-模组行为)
12. [服务端实体 AI（取代旧 CompanionBot）](#服务端实体-ai取代旧-companionbot)
13. [实验版 Xiaoqi 实体与渲染](#实验版-xiaoqi-实体与渲染)
14. [游戏内 #ai 指令触发链](#游戏内-ai-指令触发链)
15. [模组自动安装与校验](#模组自动安装与校验)
16. [完整配置示例与 API 报文](#完整配置示例与-api-报文)
17. [依赖关系分析](#依赖关系分析)
18. [性能与超时策略](#性能与超时策略)
19. [常见问题排查](#常见问题排查)
20. [结论](#结论)

## 设计目标与术语

“小七”是 Aurora 启动器内置的 AI 伙伴。它的设计定位很明确：**不代替玩家操作游戏**。核心职责是：

- 观察玩家在游戏里的动作；
- 把事件压缩后交给本地回环代理；
- 由启动器负责向 OpenAI 兼容后端请求回复；
- 以聊天框文本、轻量跟随实体或银铃（GLM 狐娘）GeckoLib 模型的形似回应玩家；
- 在玩家明确授权下，按模型生成的指令块通过玩家自己的客户端输入与数据包执行收集、打怪、合成与自主游玩。

关键术语如下表。

| 术语 | 含义 | 主要实现位置 |
|---|---|---|
| BaseURL | OpenAI 兼容接口的根地址，默认 `https://api.deepseek.com` | `src-tauri/src/ai.rs` |
| Model | 传给 LLM 的模型名，默认 `deepseek-chat`；智谱场景回退到 `glm-5.4` | `src-tauri/src/ai.rs` |
| API Key | 后端鉴权令牌，仅在启动器进程内存使用 | `src-tauri/src/ai.rs`、`src-tauri/src/auth.rs` |
| 本地回环端口 | 只监听 `127.0.0.1` 的动态端口 | `src-tauri/src/ai.rs` |
| 会话令牌 | 由启动器按纳秒时间戳和进程 ID 生成的短期凭据 | `src-tauri/src/ai.rs` |
| 记忆路径 | 每个玩家的哈希文件名位于数据目录 `ai/memory` 下 | `src-tauri/src/ai.rs` |
| 指令块 | 模型在回复末尾写出的 ```command 代码块，唯一被执行的行动载体 | `src-tauri/src/ai.rs` |
| 命令块协议 | 由 `COMMANDS` 表定义的 18 条带类型域的动作规范 | `src-tauri/src/ai.rs` |
| Fabric Companion | 面向 `mod/companion/`，适配 Fabric 1.21.x | `mod/companion/` |
| Forge Companion | 面向 `mod/companion-forge/`，明确适配 Forge 1.20.1 | `mod/companion-forge/` |
| 实验版实体 | `mod/companion-exp/` 中的 `XiaoqiEntity` + `XiaoqiRenderer` | `mod/companion-exp/` |
| 观察刷新周期 | 约每 400 tick 缓冲一次观察日志 | `AuroraCompanionClient.java`、`ClientCompanion.java` |
| 主动吐槽冷却 | 至少积累 3 条事件且间隔大于 240 秒才发送 remark | `src-tauri/src/ai.rs` |
| 最大请求体 | 本地回环接口限制 256 KB | `src-tauri/src/ai.rs` |
| 结果回灌 | 模组侧执行结果经 `/result` 端点写回对话的机制 | `CompanionResults.java`、`ai.rs` |

## 整体架构

本功能跨越前端 Tauri 应用、Rust 后端服务和 Minecraft Java 模组三部分。前端不直接持有大模型密钥；Java 模组也不直接访问公网 LLM。所有公开网络调用集中在 Rust 层，从而允许 API Key 被 DPAPI 加密落盘，而不是进入 JAR 包或普通 JSON 配置文件。

```mermaid
graph TB
    Player["Minecraft 玩家"] --> ChatInput["游戏内聊天输入<br/>#ai 开头"]
    FabricMod["Fabric 客户端模组<br/>AuroraCompanionClient"] --> Loopback["启动器本地回环<br/>127.0.0.1:随机端口"]
    ForgeMod["Forge 客户端模组<br/>ClientCompanion"] --> Loopback
    ExpClient["实验版 XiaoqiClient"] --> Loopback
    Loopback --> TauriCommand["Tauri 命令<br/>ai_test_chat / ai_install_companion"]
    TauriCommand --> LocalProxy["AiRuntime 本地代理线程"]
    LocalProxy --> DpApi["DPAPI 解密 API Key"]
    DpApi --> OpenAI["OpenAI 兼容后端<br/>/chat/completions 或 /v1/chat/completions"]
    LocalProxy --> Memory["Player 记忆<br/>data_dir/ai/memory/*.json"]
    LocalProxy --> Reply["JSON 回复<br/>greeting / reply / action / params"]
    Reply --> FabricMod
    Reply --> ForgeMod
    Reply --> ExpClient
    ServerAction["动作执行结果"] --> ResultLoop["CompanionResults 队列<br/>→ POST /result"]
    ResultLoop --> Memory
    ExpClient --> Entity["XiaoqiEntity<br/>客户端幽灵实体"]
    Entity --> Renderer["XiaoqiRenderer<br/>Slim 模型 + 专属皮肤"]
    Singleplayer["单人世界"] --> ServerEntity["CompanionServer<br/>+ XiaoqiEntity 服务端状态机"]
    ForgeMod -.->|"SimpleChannel actions"| ServerEntity
```

**图表来源**
- [ai.rs:1200-1380](file://src-tauri/src/ai.rs#L1200-L1380)
- [ai.rs:1450-1540](file://src-tauri/src/ai.rs#L1450-L1540)
- [CompanionResults.java:1-54](file://mod/companion/src/main/java/me/aurora/companion/CompanionResults.java#L1-L54)
- [ClientCompanion.java:250-300](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L250-L300)

## 本地 AI 回环服务

Rust 侧通过一个全局 `OnceLock<Mutex<Option<Arc<AiRuntime>>>>` 管理唯一运行时。首次调用 `ensure_server` 时：

1. 在 `127.0.0.1:0` 绑定操作系统分配的动态端口；
2. 基于当前纳秒时间和 `std::process::id()` 计算 SHA-256，再截取前 32 位十六进制作为会话令牌；
3. 在新线程执行 accept loop；
4. 生成三个 JVM 系统属性 `-Daurora.ai.port=端口`、`-Daurora.ai.token=令牌`、`-Daurora.ai.player=玩家名`（必须是单个 `-Dkey=value` 参数，拆成两个会让端口号被 JVM 当作主类名）；
5. 返回这些参数给启动器注入逻辑，随后交由 JVM 属性传递给下游 Java 模组。

服务端对每个连接的请求读取整个 body，最大长度限制为 256 KB；超过则返回 HTTP 413。未携带合法 token 的请求返回 401；已停止的服务返回 503。

内部路由开放四条语义清晰的路径：

| 路径 | 请求字段 | 响应字段 | 说明 |
|---|---|---|---|
| `/hello` | `player`、`singleplayer`、`state` | `greeting` | 进入游戏后打招呼，单机模式标签为“单机”，否则为“多人服务器” |
| `/observe` | `eventsJson`、`position`、`health`、`state` | `remark` | 写入玩家记忆，并可能触发主动关心回复 |
| `/chat` | `message`、`state` | `reply`、`action`、`target`、`count`、`params` | 玩家向小七提问；若模型写出有效指令块，一并下发动作字段 |
| `/result` | `player`、`result` | `ok` | 模组把动作执行结果回灌，写入为一条 `system` 轮次 |

注意：`AiSettingsView` 暴露 `enabled`、`base_url`、`model`、`key_set`、`name`。这表示前端可以判断是否需要提示用户填写密钥，但真实调用仍由 Rust 后端统一完成。

**本节来源**
- [ai.rs:1150-1330](file://src-tauri/src/ai.rs#L1150-L1330)
- [ai.rs:1290-1360](file://src-tauri/src/ai.rs#L1290-L1360)

## OpenAI 兼容接口调用

当玩家发起对话或需要主动 remark 时，Rust 侧执行 `chat_turn`。它从应用设置中读取 BaseURL、Model、名称，并使用 `read_settings` 中持有的 `ai_key`，经过 `auth::unprotect` 解出原始 API Key。如果设置中的键为空，直接返回错误“还没有配置 AI 接口密钥（设置 → AI 伙伴）”。

BaseURL 处理规则支持两种常见写法：

- 若 BaseURL 本身带有非空且非根路径路径段，则拼接 `/chat/completions`；
- 若没有指定路径，则追加 `/v1/chat/completions`；
- 智谱 BigModel 裸域名会补全为 `/api/paas/v4/chat/completions`；
- 若 BaseURL 已经以 `/chat/completions` 结尾，则原样使用，避免二次拼接。

因此，以 `/api/v1` 结尾的地址会拼接成 `/api/v1/chat/completions`，而普通域名如 `https://api.deepseek.com` 会追加 `/v1/chat/completions`。

最终 POST 请求包含固定结构：

| 字段 | 类型 | 值 |
|---|---|---|
| `model` | 字符串 | 用户配置或默认 `deepseek-chat`（智谱未填时为 `glm-5.4`） |
| `messages` | 数组 | 一条 system 消息加最近若干轮历史 |
| `max_tokens` | 数字 | 需要动作时 500，纯说话时 300 |
| `temperature` | 数字 | 0.8 |

system 消息由启动器组装，内容包含“小七”的名字、性格设定、对玩家的称呼、更早对话摘要、模组实时上报的世界状态、最近 20 条游戏事件摘要，以及明确的边界说明：人格只是角色扮演，不会代替玩家操作角色；可做的是收集、打怪、合成与自主游玩等有限动作。user 消息根据场景分别构造“进入世界打招呼”“玩家对你说 xxx”或“测试消息”。

HTTP 客户端使用 `crate::http_client(app)`，因此复用启动器的通用代理配置。成功响应会从 `choices[0].message.content` 提取内容；失败响应优先取嵌套 `error.message`，再退回“接口返回错误”。该分支会组装形如“HTTP 状态码：详情”的错误信息。

```mermaid
sequenceDiagram
    participant Client as "Java 模组"
    participant Server as "本地回环服务"
    participant Tauri as "Rust 后端"
    participant Key as "DPAPI 解密"
    participant Api as "OpenAI 兼容后端"
    participant Memory as "玩家记忆文件"

    Client->>Server: 打开 TCP 连接<br/>Bearer Token
    Server->>Server: 校验请求体不超过 256 KB
    Server->>Server: 校验 Token 是否为 32 位十六进制
    alt "/hello"
        Server->>Tauri: chat_reply(player, 打招呼指令)
    else "/chat"
        Server->>Memory: load_memory(player)
        Server->>Tauri: chat_command(message)
        Tauri->>Api: POST /v1/chat/completions
        Api-->>Tauri: choices[0].message.content
        Tauri->>Memory: parse_command_block + build_command
    end
    Tauri->>Key: unprotect(ai_key)
    Key-->>Tauri: 明文 API Key
    Tauri-->>Server: reply + action + params
    Server-->>Client: { reply, action, target, count, params }
```

**图表来源**
- [ai.rs:1470-1540](file://src-tauri/src/ai.rs#L1470-L1540)
- [ai.rs:1540-1650](file://src-tauri/src/ai.rs#L1540-L1650)
- [auth.rs](file://src-tauri/src/auth.rs)

**本节来源**
- [ai.rs:1470-1650](file://src-tauri/src/ai.rs#L1470-L1650)

## 命令块行动空间

这是本次迁移的核心。旧版由 Rust 侧 `plan_action` 做关键词路由决定动作；新版改为**模型自己生成指令块**：模型在回复正文末尾追加一个语言标记为 `command` 的代码块，块内是一行 JSON。只有这个块会被执行，正文里举例或谈论指令并不会真的动手——这样模型可以在正文随便聊，不会因为幻觉而误操作。

### 指令表（`COMMANDS`，共 18 条）

每条指令定义名字、发给模组的动作令牌、描述，以及带类型域的 `ParamSpec` 列表。`ParamKind` 分为 `Int`、`Num`、`Text`；`ParamSpec` 提供 `min`/`max` 取值域、`optional` 与 `default`。下表列出全部条目及其动作令牌：

| 指令名 | 动作令牌 | 必填参数 | 可选参数（类型·取值域·缺省） |
|---|---|---|---|
| `follow` | `follow` | — | — |
| `stop` | `stop` | — | — |
| `come` | `come` | — | — |
| `look` | `look` | — | `seconds`（int 1~60，默认 5） |
| `explore` | `explore` | — | `radius`（int 8~48，默认 24） |
| `collectBlocks` | `collect` | `kind`（text，方块 id 片段） | `num`（int 1~64，默认 4） |
| `pickupItems` | `pickup` | — | `num`（int 1~64，默认 8） |
| `craftItem` | `craft` | `item`（text，物品 id） | `num`（int 1~16，默认 1） |
| `smeltItem` | `smelt` | `item`（text，原料 id） | `num`（int 1~16，默认 1） |
| `placeHere` | `place` | `type`（text，方块 id） | `num`（int 1~16，默认 1） |
| `goTo` | `goto` | `x`/`y`/`z`（float，各有限域） | — |
| `putInChest` | `chest_put` | — | `item`（text）、`num`（int 0~512，默认 0） |
| `takeFromChest` | `chest_take` | `item`（text，物品 id） | `num`（int 1~64，默认 1） |
| `viewChest` | `chest_view` | — | — |
| `givePlayer` | `give` | — | `item`（text）、`num`（int 0~512，默认 0） |
| `discard` | `discard` | `item`（text，物品 id） | `num`（int 1~512，默认 512） |
| `fight` | `fight` | — | `mob`（text，实体 id） |
| `say` | `say` | `message`（text，不超过 60 字） | — |

### 别名与容错

`find_command` 先按名字查表，再把 `COMMAND_ALIASES` 里的近义词映射到正式名字，等价于 mindcraft 的键名宽容。常见别名包括 `mine`/`chop`/`gather` → `collectBlocks`、`auto`/`wander` → `explore`、`build`/`placeblock` → `placeHere`、`move` → `goTo`、`deposit`/`store` → `putInChest`、`take` → `takeFromChest`、`throw`/`drop` → `discard`、`attack`/`kill` → `fight`、`speak` → `say`。

### 解析与校验

- `parse_command_block` 找出回复里**最后一个** ```` ```command ```` / ```` ```json ```` / 无标签代码块；其它语言标签（`minecraft`、`text` 等）一律不执行，因此模型谈论指令是安全的。块内必须是一个对象，键名宽容接受 `name`/`command` 与 `params`/`parameters`/`args`/`arguments`。
- `build_command` 按 `ParamSpec` 逐项校验：未知参数名报错、必填缺失报错、数值越界报错（例如 `num` 得在 1 到 64 之间），并把错误信息组织成完整句子回灌给模型重试（最多 `MAX_COMMAND_ATTEMPTS = 3` 次）。
- `derive_action` 在结构化 `params` 之外还要填旧版模组读的 `target`/`count`：`target` 依次从 `kind`/`type`/`item`/`mob`/`message` 取值；`goto` 把 `x,y,z` 拼成 `"x, y, z"`；`craft` 的目标若无命名空间会自动补 `minecraft:` 前缀；`count` 从 `num`/`seconds`/`radius` 取整数。
- 每次成功安排动作都会记录一条 `{ type: "指令", detail: ... }` 事件（`record_action`），供后续主动吐槽引用。

### 记忆窗口与确定性压缩

对话历史不再只保留事件摘要，而是维护一个**滚动轮次窗口**：

- `MAX_TURNS = 30`：保留最近 30 轮原文；
- 超出上限时，最早的一批轮次被压进 `summary` 字符串，每轮截断到 90 个字符、总长不超过 `SUMMARY_CHAR_CAP = 4000`；
- 压缩是**确定性**的（只做裁剪与拼接），不额外花一次补全调用；
- 写入受 `memory_lock()` 互斥保护，避免并发覆盖。

### 每轮注入现状

每次请求都重新拼装上下文：更早对话摘要 + 模组实时上报的世界状态（`state_text`，来自 `!stats`/`!entities`/`!nearbyBlocks`/`!inventory` 的合体，最长 2600 字符）+ 最近 20 条操作记录。`with_actions` 为真时在 system 尾部注入完整的 `command_docs()` 动作说明与指令块书写规则。

**本节来源**
- [ai.rs:290-520](file://src-tauri/src/ai.rs#L290-L520)
- [ai.rs:520-780](file://src-tauri/src/ai.rs#L520-L780)
- [ai.rs:780-1150](file://src-tauri/src/ai.rs#L780-L1150)
- [ai.rs:1540-1650](file://src-tauri/src/ai.rs#L1540-L1650)

## 对话历史、消息格式与记忆存储

### 观察事件格式

Java 模组把玩家行为缓存成 `type|detail` 形式的短字符串，最大缓冲区长度为 40 条；超出时丢弃最早记录。每次观察刷新会把这些行转换为 JSON 事件数组，并序列化后提交给本地服务的 `/observe` 接口。

服务端收到后读取名为 `eventsJson` 的数组，把新事件追加到玩家记忆文件中。单个事件只保留：

| 字段 | 类型 | 说明 |
|---|---|---|
| `type` | 字符串 | 如“聊天”“死亡”“受伤”“维度切换”“系统消息”“指令”等 |
| `detail` | 字符串 | 观察具体内容 |

空 detail 的事件会被跳过。

### 玩家记忆文件

每个玩家由用户名的 SHA-256 的前 24 位十六进制命名，存放路径形如：

`data_dir/ai/memory/<sha24>.json`

文件结构是一个对象，核心字段包括：

| 字段 | 类型 | 用途 |
|---|---|---|
| `events` | 数组 | 最多保留 60 条近期事件 |
| `turns` | 数组 | 最近 30 轮对话原文（`role` + `content`） |
| `summary` | 字符串 | 超出窗口的早期轮次压缩摘要 |
| `last_remark` | 数字 | 上次主动关心时间戳，单位秒 |

超过 60 条时，旧事件被移出；超过 30 轮时，最早轮次转入 `summary`。两者共同保证 prompt 长度可控。

### 严格格式化

`strict_format` 统一了各家 OpenAI 兼容接口对“中间出现 system 角色”的处理差异：`system` 轮折成 `user` 角色并加 `SYSTEM:` 前缀；连续 `user` 轮合并成一条；连续 `assistant` 轮之间插入占位。这与 mindcraft 的 strictFormat 一致。

### 主动 remark 流程

`handle_observe` 先保存事件，然后检查两条冷约束：

1. 新增条目数小于 3；
2. 当前时间与 `last_remark` 的差值小于 240 秒。

两者都不满足时才拼装 prompt，询问是否用一句不超过 25 个字的话表达关心或吐槽。完成后更新 `last_remark` 并再次保存记忆。若实际回复为空串，也会返回 `None`。

```mermaid
flowchart TD
    Start(["接收 /observe"]) --> ParseEvents["解析 eventsJson"]
    ParseEvents --> Append["追加 type/detail 到 events"]
    Append --> Save["保存玩家记忆文件"]
    Save --> Added{"新增条数 >= 3 ?"}
    Added -->|否| ReturnNone["返回 None"]
    Added -->|是| Cooldown{"距上次 remark > 240 秒 ?"}
    Cooldown -->|否| ReturnNone
    Cooldown -->|是| UpdateRemark["更新 last_remark 时间戳"]
    UpdateRemark --> BuildPrompt["拼接最近 12 条事件和当前位置"]
    BuildPrompt --> CallLLM["调用 chat_reply"]
    CallLLM --> Empty{"回复为空 ?"}
    Empty -->|是| ReturnNone
    Empty -->|否| Emit["发送 ai-log 主动提醒"]
    Emit --> ReturnRemark["返回 remark"]
    ReturnNone --> End(["结束"])
    ReturnRemark --> End
```

**图表来源**
- [ai.rs:1380-1450](file://src-tauri/src/ai.rs#L1380-L1450)

**本节来源**
- [ai.rs:1380-1450](file://src-tauri/src/ai.rs#L1380-L1450)
- [ai.rs:880-990](file://src-tauri/src/ai.rs#L880-L990)

## 密钥 DPAPI 加密与配置流程

API Key 的安全设计遵循“最小暴露”原则：

1. 用户在界面设置页输入 Key；
2. Tauri 前端通过 `api.ts` 的 `aiSaveSettings` 调用 Rust 命令 `ai_save_settings`；
3. Rust 侧对非空 Key 调用 `auth::protect`，将结果保存在应用设置的 `ai_key` 字段；
4. 运行时读取时使用 `auth::unprotect` 临时解密；
5. 解密结果只参与 reqwest 请求的 bearer 头，不落日志，也不会回到 Java 进程。

Windows 平台使用 Crypt32 的 `CryptProtectData` 进行加密，解密使用 `CryptUnprotectData`。解密失败时返回明确的中文错误“Windows 凭据解密调用失败”。非 Windows 平台目前把密文按原字节转为 UTF-8 字符串，这是一种平台相关实现，跨平台迁移时应特别注意。

与之类似的 CurseForge Key 也在 `curseforge.key` 中使用相同加密通道，读取时会优先尝试环境变量 `CURSEFORGE_API_KEY`。

### 配置项对照

| 配置 | 前端类型字段 | Rust 存储字段 | 默认行为 |
|---|---|---|---|
| 启用开关 | `enabled` | `ai_enabled` | 控制设置视图显示状态 |
| 基础地址 | `base_url` | `ai_base_url` | 未填时显示 `https://api.deepseek.com` |
| 模型 | `model` | `ai_model` | 未填时回退到供应商默认模型 |
| 昵称 | `name` | `ai_name` | 未填时显示“小七” |
| API Key | `key` | `ai_key` | 可为空；为空时请求会报错 |

**本节来源**
- [ai.rs:1650-1740](file://src-tauri/src/ai.rs#L1650-L1740)

## 动作协议：action / target / count / params

`POST /chat` 的请求体为 `{ "player": "...", "message": "...", "state": "..." }`，响应包含五条字段：

```json
{
  "reply": "好，我去砍几棵树收集木头。",
  "action": "collect",
  "target": "oak_log",
  "count": 8,
  "params": { "kind": "oak_log", "num": 8 }
}
```

其中 `reply` 是让玩家阅读的回复文本，`action`、`target`、`count`、`params` 才是真正由模组落地执行的契约。三端模组都按相同约定读取这些字段：

- `action`：取自 `COMMANDS` 表的 `action` 列，值为 `none`、`follow`、`stop`、`come`、`look`、`explore`、`collect`、`pickup`、`craft`、`smelt`、`place`、`goto`、`chest_put`、`chest_take`、`chest_view`、`give`、`discard`、`fight`、`say`、`auto`；
- `target`：采集时是方块类别（`log` / `stone` / `coal_ore` / …），合成为物品 id（`minecraft:stick` 等），其余为空串；`goto` 为 `"x, y, z"`；
- `count`：由 `derive_action` 从 `num`/`seconds`/`radius` 解析出的正整数；
- `params`：模型给出的结构化参数对象，1.0.3 起的模组读这个字段；旧模组解析时会忽略多余键。

### 向后兼容

`AiAction` 同时保留 `target` 与 `count` 两个旧字段（注释明确写着“兼容旧模组（1.0.2）”），`params` 是 1.0.3 起新增的结构化参数。Forge 侧 `CompanionServer.handleAction` 保留了四个参数的重载，第四个参数 `params` 为 `JsonObject`；客户端发来的 `paramsJson` 若为空串或解析失败，`ActionMessage.params()` 返回 `null`，服务端即回退到只用 `target`/`count` 执行。这意味着**同一套服务端可同时接纳新旧两代客户端**，不必强制同步升级。

### 本地关键词兜底

`plan_action` 仍然保留，但它现在是**离线兜底**而非主路径：只有在 `chat_turn` 调 LLM 失败（接口不可用）时才会走它，此时回复形如“（线上脑子暂时联系不上，不过这个我听得懂——…）”。在线时动作完全由模型按 `COMMANDS` 表决定。这一改动意味着：以前靠关键词硬编码的行为（如 `come` 同义词表、`explore`/`look` 优先级、`pickup`/`collect` 顺序）不再直接影响在线体验，只影响离线降级表现。

**本节来源**
- [ai.rs:60-120](file://src-tauri/src/ai.rs#L60-L120)
- [ai.rs:780-900](file://src-tauri/src/ai.rs#L780-L900)
- [CompanionNetwork.java:60-90](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionNetwork.java#L60-L90)
- [CompanionServer.java:95-115](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionServer.java#L95-L115)

## 结果回灌队列与 /result 端点

动作被安排后，模型下一轮并不知道到底做成没有。为此新增了**结果回灌链路**：

1. 服务端 AI 线程执行完动作后调用 `CompanionResults.push(message)` 把结果入队；
2. 队列上限 `MAX_PENDING = 8`，超了丢最旧的；单条消息截断到 160 字符；
3. 客户端每 60 tick 调用一次 `flushResults()`，把 `drain()` 出来的结果拼成 `result` 字段 POST 到 `/result`；
4. 服务端把它写成一条 `role = "system"` 的轮次，内容形如 `（自动播报）...`；
5. 下一轮对话模型就能看到这条系统消息，从而知道动作确实完成了，而不是永远说“我这就去”。

`CompanionResults` 还维护一个 `latestState` 快照（模式 + 随身栏），由服务端 AI 线程定期 `publishState`，客户端在 `/chat`、`/observe`、`/hello` 请求里以 `state` 字段带上，供模型了解“我现在在哪、背包里有什么”。多人服务器上客户端没有真实实体，`companionState()` 会退化为“小七只能跟随、待命、探索、看你、说话”的说明。

```mermaid
flowchart LR
    ServerAI["服务端 AI 线程<br/>执行动作完成"] --> Push["CompanionResults.push"]
    Push --> Queue["PENDING 队列<br/>上限 8，单条 ≤160 字符"]
    Tick["客户端每 60 tick"] --> Drain["CompanionResults.drain()"]
    Drain --> Post["POST /result<br/>{ player, result }"]
    Post --> Turn["push_turn(system, （自动播报）...)"]
    Turn --> NextTurn["下一轮模型可见"]
```

**图表来源**
- [CompanionResults.java:1-54](file://mod/companion/src/main/java/me/aurora/companion/CompanionResults.java#L1-L54)
- [ClientCompanion.java:290-300](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L290-L300)
- [ai.rs:1340-1360](file://src-tauri/src/ai.rs#L1340-L1360)

**本节来源**
- [CompanionResults.java:1-54](file://mod/companion/src/main/java/me/aurora/companion/CompanionResults.java#L1-L54)
- [ClientCompanion.java:250-300](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L250-L300)
- [ai.rs:1330-1360](file://src-tauri/src/ai.rs#L1330-L1360)

## Fabric Companion 模组行为

Fabric 入口类 `AuroraCompanionMod` 实现 `ModInitializer`，注释明确表示该模组只在客户端环境工作，不注册服务器端逻辑。真正的实体类型在这里注册：使用 `aurora-companion:xiaoqi` 资源定位符，尺寸宽 0.6、高 1.85，客户端追踪距离 10，归类为 `MobCategory.MISC`。属性通过 `FabricDefaultAttributeRegistry.register` 注册，由 `XiaoqiEntity.createAttributes()` 提供移动速度与健康上限。

`fabric.mod.json` 声明 `environment = client`、`main` 入口为 `me.aurora.companion.AuroraCompanionMod`、`client` 入口为 `me.aurora.companion.AuroraCompanionClient`，并依赖 `fabricloader >= 0.20.0`、`fabric-api`、`minecraft ~1.21.1`、`java >= 21`、`geckolib >= 4.8.4`。这意味着 GeckoLib 由 JiJ 机制随包引入，无需用户另行安装。

真正的行为集中在 `AuroraCompanionClient`：

1. 初始化时读取 JVM 属性 `aurora.ai.port`、`aurora.ai.token`、`aurora.ai.player`；
2. 只有端口和令牌都不为空时才激活；
3. 连接成功时发送 `/hello`，收到 `greeting` 后发送到聊天频道；
4. 断线时清除跟随者与结果队列；
5. 每 tick 检查生命值骤降、死亡、维度切换；
6. 每 400 tick 刷新观察缓冲；
7. 拦截以 `#ai` 开头的消息，将其作为对话发给本地回环；
8. 普通聊天和游戏系统消息作为观察素材上报；
9. 在单机模式下生成不可移动、无声、无敌的 Allay，名称设为“小七”，围绕玩家做圆周环绕，并按玩家视线旋转角度。

需要注意：`OBSERVE_FLUSH_TICKS` 是 400，而 `MEMORY_EVENT_CAP` 是 60，这两个阈值共同决定提示的粒度与频率。

```mermaid
classDiagram
    class AuroraCompanionMod {
        +LOGGER Logger
        +MOD_ID String
        +XIAOQI_ID ResourceLocation
        +XIAOQI EntityType~XiaoqiEntity~
        +onInitialize() void
    }

    class AuroraCompanionClient {
        -HTTP HttpClient
        -port String
        -token String
        -playerName String
        -active boolean
        -inWorld boolean
        -eventBuffer ArrayDeque~String~
        -follower Allay
        +onInitializeClient() void
        -onTick(client) void
        -ask(question) void
        -flushObservations(client) void
        -tickFollower(client) void
        -record(type, detail) void
    }

    class CompanionResults {
        -MAX_PENDING int
        -PENDING List~String~
        +push(message) void
        +drain() List~String~
        +clear() void
        +state() String
    }

    AuroraCompanionMod ..> AuroraCompanionClient : "Fabric 客户端模组驱动"
    AuroraCompanionClient --> CompanionResults : "定时 flushResults()"
```

**图表来源**
- [AuroraCompanionMod.java:1-37](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java#L1-L37)
- [AuroraCompanionClient.java:30-90](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L30-L90)
- [CompanionResults.java:1-54](file://mod/companion/src/main/java/me/aurora/companion/CompanionResults.java#L1-L54)

**本节来源**
- [AuroraCompanionMod.java:1-37](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java#L1-L37)
- [AuroraCompanionClient.java:30-215](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L30-L215)
- [fabric.mod.json:1-32](file://mod/companion/src/main/resources/fabric.mod.json#L1-L32)

## Forge 1.20.1 Companion 模组行为

Forge 入口类 `AuroraCompanionMod` 定义模组 ID `aurora_companion`，并通过 `DeferredRegister<EntityType<?>>` 注册实体 `xiaoqi`，尺寸宽 0.6、高 1.85，客户端追踪距离 10。构造函数中判断 `FMLEnvironment.dist.isClient()`，只有客户端才调用 `ClientCompanion.init()`；属性则通过 `EntityAttributeCreationEvent` 回调注册。

源码结构由四部分组成，分工已经明确：

| 类 | 职责 |
|---|---|
| `AuroraCompanionMod` | 模组生命周期与实体类型、属性、网络通道注册 |
| `ClientCompanion` | 客户端观察、聊天拦截、结果回灌、多人本地幽灵回退、`#ai` 转发 |
| `CompanionEvents` | 服务端玩家登录 / 退出 / 重生 / 换维度事件，委托 `CompanionServer` |
| `CompanionNetwork` | `aurora_companion:actions` 的 `SimpleChannel`，PLAY_TO_SERVER 动作包（含 params） |
| `CompanionServer` | 服务端小七管理：生成、迁移、动作分发、退出交付 |
| `CompanionResults` | 结果暂存队列与现状快照 |
| `XiaoqiEntity` / `XiaoqiGeoModel` / `XiaoqiGeoRenderer` / `XiaoqiMeshLayer` | 实体模型、骨骼网格、几何渲染与 mesh 图层 |

`ClientCompanion` 的逻辑与 Fabric 版本非常接近，差异主要体现在事件总线机制和部分 API：

| 对比维度 | Fabric | Forge 1.20.1 |
|---|---|---|
| 聊天监听 | `ClientSendMessageEvents.ALLOW_CHAT` | `ClientChatEvent` |
| 系统消息监听 | `ClientReceiveMessageEvents.GAME` | `ClientChatReceivedEvent` |
| 进服生命周期 | `ClientPlayConnectionEvents.JOIN` | `ClientPlayerNetworkEvent.LoggingIn` |
| 登出清理 | `ClientPlayConnectionEvents.DISCONNECT` | `ClientPlayerNetworkEvent.LoggingOut`（额外清空 `CompanionResults`） |
| Tick 回调 | `ClientTickEvents.END_CLIENT_TICK` | `TickEvent.ClientTickEvent` |
| 放置跟随实体 | Level 1.21 `addEntity` | 1.20.1 private 等价 `putNonPlayerEntity` |
| 自定义名称可见性 | 未强制开启 | 显式开启 |
| 登出清理范围 | 只移除跟随者 | 重置最后血量、维度、清空事件缓冲与结果队列 |

Forge 实现还维护静态 `GHOST_ENTITY_ID = 95270001`，用于避免与真实实体冲突。1.20.1 无法调用带 int ID 的 `Level.addEntity`，因此改用 `putNonPlayerEntity`。

多人在集成服务端上的动作链路如下：`ClientCompanion.ask()` 解析响应后调 `CompanionNetwork.sendAction(action, target, count, paramsJson)`，`SimpleChannel` 经 `ActionMessage.encode/decode` 编码为 `FriendlyByteBuf`（action 占 64 字节 utf8，target 占 128 字节 utf8，count 为 varint，paramsJson 占 2048 字节 utf8 且超长截断），服务端消费回调取出 `ServerPlayer` 并交给 `CompanionServer.handleAction`，后者再调用 `XiaoqiEntity.handleServerAction`。

```mermaid
flowchart LR
    Ask["ClientCompanion.ask()"] --> Resp["POST /chat<br/>reply + action + params"]
    Resp --> Dispatch["dispatchAction"]
    Dispatch --> Single["单人：sendAction(...)<br/>paramsJson 序列化为字符串"]
    Dispatch --> Multi["多人：handleGhostAction<br/>只处理 follow/stop/come/look/say/explore"]
    Single --> Channel["CompanionNetwork<br/>ActionMessage(64/128/varint/2048)"]
    Channel --> Handler["CompanionServer.handleAction"]
    Handler --> Entity["XiaoqiEntity.handleServerAction"]
```

**图表来源**
- [ClientCompanion.java:400-470](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L400-L470)
- [CompanionNetwork.java:35-60](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionNetwork.java#L35-L60)
- [CompanionServer.java:95-115](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionServer.java#L95-L115)

**本节来源**
- [AuroraCompanionMod.java:1-46](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java#L1-L46)
- [ClientCompanion.java:20-200](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L20-L200)
- [ClientCompanion.java:200-400](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L200-L400)
- [CompanionEvents.java:1-41](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionEvents.java#L1-L41)
- [CompanionNetwork.java:1-98](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionNetwork.java#L1-L98)
- [CompanionServer.java:1-135](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionServer.java#L1-L135)

## 服务端实体 AI（取代旧 CompanionBot）

旧版 `CompanionBot`（客户端模拟玩家按键/挖掘/攻击/背包操作）已从三端全部删除；现在由服务端 `XiaoqiEntity` 在自身状态机里运行行为，模式枚举 `FOLLOW / STOP / EXPLORE / COLLECT / PICKUP / FIGHT`，同步到客户端驱动动画。

| 模式 | 行为 |
|---|---|
| `FOLLOW` | 用 `PathfinderMob` 导航走向玩家身后 2.1 格 + 侧向 0.9 格；距离 > 16 格自动传送；顺手捡起 6 格内掉落物并在靠近玩家 3.2 格时交付。 |
| `STOP` | 停止寻路原地待命。 |
| `EXPLORE` | 每轮在玩家周围 4–12 格选可行走目标点闲逛，顺手拾取附近掉落物；离玩家 > 22 格回收；可被打断或 `come` 召回。 |
| `COLLECT` | 按 BlockTags 在玩家周围搜索目标方块（`log / stone / ore / coal_ore / iron_ore / diamond_ore / dirt / sand` 等），寻路靠近后按方块硬度计算挖掘时间，用 `destroyBlockProgress` 显示裂纹，到期 `destroyBlock` 并生成掉落，再拾取进随身物品栏；累计达到数量后回到玩家身边交付并提示。 |
| `PICKUP` | 在玩家附近找掉落物逐个拾取，交回玩家。 |
| `FIGHT` | 找 16 格内最近的 `Monster`，寻路接近后按冷却造成伤害，目标死亡/消失后回跟随。 |
| `craft` 指令 | 2×2 随身配方服务端查找并消耗玩家材料，直接产出物品；1.21.4 当前仅提示（配方 API 重写留待后续）。 |

### 新增的可执行动作

配合指令块协议，三端模组新增了一批可落地执行的动作，各自能力如下：

| 动作 | Fabric 1.21.x | Forge 1.20.1 | 实验版 1.21.4 |
|---|---|---|---|
| `goto`（走到坐标） | ✅ | ✅ | ✅ |
| `chest_put`（往箱子里放） | ✅ | ✅ | ✅ |
| `chest_take`（从箱子里取） | ✅ | ✅ | ✅ |
| `chest_view`（查看箱子内容） | ✅ | ✅ | ✅ |
| `place`（脚下放方块） | ✅ | ✅ | ✅ |
| `smelt`（熔炉烧炼） | ✅ | ✅ | ✅ |
| `fight` 指定目标怪物 | ✅（`mob` 参数） | ✅（`mob` 参数） | ✅（`mob` 参数） |
| `give` / `discard` | ✅ | ✅ | ✅ |
| `say`（发到聊天栏） | ✅ | ✅（多人幽灵也可用） | ✅ |

其中 `chest_view` 的结果会通过结果回灌链路送回启动器，作为下一条系统消息告诉模型“箱子里有什么”，从而形成“查看 → 汇报 → 下一步决策”的闭环。`goto` 的距离太远时会先传送靠近玩家再走过去，避免跨世界长途寻路导致卡死。

Forge 侧的维护链路由三个文件协作完成：

- `CompanionEvents` 订阅 `PlayerLoggedInEvent` / `PlayerLoggedOutEvent` / `PlayerRespawnEvent` / `PlayerChangedDimensionEvent`，在 `server.execute(() -> CompanionServer.ensureCompanion(player))` 中保证在服务端线程调度；
- `CompanionServer.ensureCompanion` 按玩家 UUID 收集世界中所有属于该玩家的小七实体，优先保留与玩家同维度的实例，缺失时调用 `spawnNew` 创建，并用 `absorbCarriedFrom` / `copyCarriedFrom` 合并携带物品；`relocateForOwner` 用于跨维度/重生时的迁移；`removeFor` 在登出时交付物品并移除；
- `CompanionServer.handleAction(ServerPlayer, String, String, int, JsonObject)` 是客户端动作包的终点，再委派给 `XiaoqiEntity.handleServerAction`。

```mermaid
flowchart TD
    Login["CompanionEvents.onLogin"] --> Ensure["CompanionServer.ensureCompanion"]
    Respawn["onRespawn / onChangeDimension"] --> Ensure
    Ensure --> Collect["collectOwned(server, player)<br/>遍历所有 ServerLevel"]
    Collect --> Keep{"已有同维度实体?"}
    Keep -->|是| Merge["absorbCarriedFrom(旧)"]
    Keep -->|否| Spawn["spawnNew → addFreshEntity"]
    Merge --> DistCheck{"距离 > 10?"}
    Spawn --> DistCheck
    DistCheck -->|是| Tele["teleportNearOwner"]
    DistCheck -->|否| Done["保持现有实体"]
    Login --> Remove["CompanionEvents.onLogout<br/>removeFor 交付物品并 discard"]
```

**图表来源**
- [CompanionEvents.java:1-41](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionEvents.java#L1-L41)
- [CompanionServer.java:30-135](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionServer.java#L30-L135)

**本节来源**
- [CompanionEvents.java:1-41](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionEvents.java#L1-L41)
- [CompanionServer.java:1-135](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionServer.java#L1-L135)

## 实验版 Xiaoqi 实体与渲染

`XiaoqiMod` 注册实体类型 `mcne:xiaoqi`，尺寸为宽 0.6、高 1.85，客户端追踪距离 10。它把实体分类为 `MobCategory.MISC`，并把属性注册委托给 `XiaoqiEntity.createAttributes()`。

`XiaoqiEntity` 继承 `Mob implements GeoEntity`，刻意关闭重力、保持静音、设置无敌，并通过 `setPersistenceRequired()` 防止客户端 tick 时被清理。它的关键行为如下：

- `anchor` 字段由外部驱动，不在实体自身计算；
- `clientTick(Vec3 lookTarget)` 每 tick 把当前位置平滑移动到锚点，单 tick 最远 0.45 格，距离极小时直接对齐；
- `lookingAtPlayer` 为真时，眼睛朝向最近玩家或自身上方，同时同步 `yBodyRot` 与 `yHeadRot`；
- `registerGoals()` 空实现，完全禁用原版 AI；
- `aiStep()` 覆盖为空，避免原版移动、重力、水、岩浆逻辑；
- `isPushable()` 和 `canBeCollidedWith()` 返回 `false`；
- `defineSynchedData()` 调父类，避免基础同步字段异常；
- 动作通过 `WORK_NONE / WORK_MINE / WORK_HAMMER / WORK_WATER / WORK_ATTACK` 与 `workTicks` 驱动，动画时钟由客户端独立推进 `animTicks`。

`XiaoqiRenderer` 继承 `GeoEntityRenderer<XiaoqiEntity>`，构造函数中设置阴影半径 0.5，并向渲染管线追加 `XiaoqiMeshLayer`，从而把 Blockbench 导出的 mesh 网格（脸颊、眼片、裙侧垂链等元素）叠加到银铃骨骼模型上。

`XiaoqiClient` 的行为分支更丰富：

1. 优先加载 `mcne.ai.*` 属性；如果不存在，回退到旧 `aurora.ai.*`；
2. 没有桥接时可以执行本地指令，并打印“启动器未开启 AI 桥”的提示信息；
3. `#ai 跟随`、`#ai 停下`、`#ai 过来`、`#ai 看我` 立即生效；
4. 其余文本交给启动器本地 AI 桥；
5. 跟随模式下，锚点在玩家身后 2.2 格、右肩侧 0.9 格，高度与玩家一致；
6. “看我”持续 100 tick 强制看向玩家；
7. 响应的 `action/target/count/params` 经 `handleAction(...)` 落地执行，同样支持 `goto`、开箱 put/take/view、放置、熔炼与指定战斗目标。

```mermaid
classDiagram
    class XiaoqiMod {
        +MOD_ID String
        +XIAOQI_ID ResourceLocation
        +XIAOQI EntityType~XiaoqiEntity~
        +onInitialize() void
    }

    class XiaoqiEntity {
        +mode Mode
        +anchor Vec3
        +lookingAtPlayer boolean
        +moving boolean
        +running boolean
        +work int
        +workTicks int
        +animTicks int
        +clientTick(lookTarget) void
        +setAnchor(anchor) void
        +setLookingAtPlayer(looking) void
        +setRunning(running) void
        +setWork(work, ticks) void
        +clearWork() void
        +aiStep() void
        +isPushable() boolean
        +canBeCollidedWith() boolean
    }

    class XiaoqiRenderer {
        +shadowRadius float
        +createRenderState() PlayerRenderState
        +extractRenderState(entity, state, partialTick) void
        +getTextureLocation(state) ResourceLocation
    }

    class Mode {
        <<enumeration>>
        FOLLOW
        STOP
    }

    XiaoqiMod --> XiaoqiEntity : "注册实体类型"
    XiaoqiRenderer --> XiaoqiEntity : "GeckoLib 渲染"
    XiaoqiEntity --> Mode : "使用跟随模式"
```

**图表来源**
- [XiaoqiEntity.java:20-134](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L20-L134)
- [XiaoqiRenderer.java:12-17](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L12-L17)

**本节来源**
- [XiaoqiEntity.java:20-237](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L20-L237)
- [XiaoqiRenderer.java:12-17](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L12-L17)
- [XiaoqiClient.java:52-200](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L52-L200)

## 游戏内 #ai 指令触发链

`#ai` 前缀在所有三种客户端分支中都被视为特殊通道，但三条链路分工不同：

| 组件 | 拦截位置 | 行为 |
|---|---|---|
| Fabric | `ClientSendMessageEvents.ALLOW_CHAT` | 若为非空问题，交给本地桥；普通聊天继续转发 |
| Forge | `ClientChatEvent` | 问题交给本地桥，并取消原聊天事件 |
| 实验版 | `ClientSendMessageEvents.ALLOW_CHAT` | 先匹配本地命令，再交给 AI 桥 |

对于 Fabric 和 Forge，非 `#ai` 聊天会被作为“聊天”类型事件缓冲上报。系统消息也会被截断到 120 字符并上报。实验版则把 `#ai 跟随/停下/过来/看我` 作为纯本地规则，不需要网络也能响应。

### 玩家侧可使用的行为描述

由于 AI 后端会收到格式化 prompt，“小七”的实际语言回答能力取决于其人格设定而非代码硬编码交互。模组侧提供的稳定指令是：

- `#ai 跟随`：实验版进入跟随模式。
- `#ai 停下`：实验版进入待命模式。
- `#ai 过来`：实验版把锚点移到玩家当前位置。
- `#ai 看我`：实验版短暂（100 tick）看向玩家。
- `#ai 帮我挖 8 个橡木原木`、`#ai 打僵尸`、`#ai 合成 minecraft:torch`、`#ai 自己去玩`：交给模型按 `COMMANDS` 表生成指令块后下发 `{action,target,count,params}`。

其余 `#ai` 文本会被打包发送给本地回环服务的 `/chat` 接口。

```mermaid
flowchart TD
    Input["玩家输入 #ai 文本"] --> Fabric{"Fabric?"}
    Input --> Forge{"Forge?"}
    Input --> Exp{"实验版?"}
    Fabric --> FabricAsk["AuroraCompanionClient.ask()"]
    Forge --> ForgeAsk["ClientCompanion.ask()"]
    Exp --> LocalCheck{"命中本地命令?"}
    LocalCheck -->|是| LocalCmd["跟随 / 停下 / 过来 / 看我"]
    LocalCheck -->|否| Bridge{"有 AI 桥?"}
    Bridge -->|否| NoBridge["提示只能用本地指令"]
    Bridge -->|是| Ask["POST /chat"]
    FabricAsk --> Ask
    ForgeAsk --> Ask
    Ask --> Model["模型生成指令块"]
    Model --> Validate{"解析 + 参数校验通过?"}
    Validate -->|否| Retry["错误回灌，最多重试 3 次"]
    Retry --> Model
    Validate -->|是| Action{"action == none?"}
    Action -->|是| ReplyOnly["只发 reply"]
    Action -->|否| ReplyWithAction["返回 reply + action + target + count + params"]
    ReplyOnly --> Chat["聊天框显示回复"]
    ReplyWithAction --> Chat
    ReplyWithAction --> Bot["handleAction(...)"]
    Bot --> Result["执行结果经 /result 回灌"]
```

**图表来源**
- [AuroraCompanionClient.java:125-145](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L125-L145)
- [ClientCompanion.java:80-120](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L80-L120)
- [ai.rs:1540-1650](file://src-tauri/src/ai.rs#L1540-L1650)

**本节来源**
- [AuroraCompanionClient.java:125-145](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L125-L145)
- [ClientCompanion.java:80-120](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L80-L120)
- [XiaoqiClient.java:120-190](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L120-L190)

## 模组自动安装与校验

自动安装逻辑位于 `install_companion`，流程如下：

```mermaid
flowchart TD
    Find["根据实例 ID 查找实例"] --> Pick["按 loader 和 minecraft_version 挑选 Companion 包"]
    Pick --> ValidHost{"HTTPS 且主机为 github.com 或 objects.githubusercontent.com ?"}
    ValidHost -->|否| ErrorHost["下载地址不受信任"]
    ValidHost -->|是| Download["下载 JAR"]
    Download --> Success{"HTTP 成功 ?"}
    Success -->|否| ErrorHttp["下载返回非成功状态"]
    Success -->|是| SizeCheck{"大小 < 4 MB ?"}
    SizeCheck -->|否| ErrorSize["模组体积异常"]
    SizeCheck -->|是| MagicCheck{"ZIP PK 魔数有效 ?"}
    MagicCheck -->|否| ErrorJar["不是有效的 JAR"]
    MagicCheck -->|是| ShaCheck{"SHA-256 匹配 ?"}
    ShaCheck -->|否| ErrorHash["SHA-256 校验失败"]
    ShaCheck -->|是| Write["原子写入实例 mods/"]
    Write --> Done["返回安装结果"]
    ErrorHost --> End(["结束"])
    ErrorHttp --> End
    ErrorSize --> End
    ErrorJar --> End
    ErrorHash --> End
    Done --> End
```

**图表来源**
- [ai.rs:1780-1870](file://src-tauri/src/ai.rs#L1780-L1870)

`pick_companion_package` 的匹配规则严格限定；`COMPANION_PACKAGES` 共三项，**版本前缀更长者在前**，这是 Fabric 1.21.4 专用包不被 1.21 通用前缀抢走的关键：

| 条件 | Fabric 1.21.4 专用 | Fabric 1.21.x 通用 | Forge 1.20.1 |
|---|---|---|---|
| loader | `fabric` | `fabric` | `forge` |
| 版本前缀 | `1.21.4` | `1.21` | `1.20.1` |
| 下载地址 | GitHub Release v0.7.4.7 | GitHub Release v0.7.4.7 | GitHub Release v0.7.4.7 |
| 产物文件名 | `xiaoqi-companion-1.0.2.jar` | `aurora-companion-1.0.2.jar` | `aurora-companion-forge-1.20.1-1.0.2.jar` |
| SHA-256 | `a3e6c6d8998c335a05ea37b1d56dfd663e9d495bb1ba3da7ff6570030a6dc660` | `a841734b003be9b9d5e3208bc37a890bedcc4fa10131fc357b4a54bcb14c7302` | `903e15fc55948ba15a67e5ce70ce901869b62f5f5c3b5e5aac1d718e312f7435` |

单元测试也确认了重要边界：

- `forge 1.20.1-47.4.28` 仍能命中；
- `fabric 1.20.1` 应返回 `None`；
- `forge 1.21.1` 应返回 `None`；
- `neoforge 1.20.1` 应返回 `None`；
- 每个包的 SHA-256 必须恰好为 64 位十六进制。

因此“模组版本不匹配”最常见的原因是实例的 loader 并非 `fabric` 或 `forge`，或者 MC 主版本不符合两个白名单前缀。

**本节来源**
- [ai.rs:1740-1870](file://src-tauri/src/ai.rs#L1740-L1870)

## 完整配置示例与 API 报文

### 启动器设置页字段

| 字段 | 是否必填 | 推荐值 | 后端行为 |
|---|---|---|---|
| 启用 | 否 | true | 仅供 UI 展示 |
| 基础地址 | 否 | `https://api.deepseek.com` | 未提供默认值，但在设置视图返回默认地址 |
| 模型 | 否 | `deepseek-chat` | 直接放入 `model` 字段；空时回退到供应商默认 |
| API Key | 选填 | 服务商提供的 OpenAI 兼容 Key | 非空时 DPAPI 加密存储 |
| 昵称 | 否 | `小七` | 进入 system message 的角色名 |

### 典型 BaseURL 组合

| 期望拼接结果 | 建议填入 BaseURL |
|---|---|
| `/v1/chat/completions` | `https://api.deepseek.com` |
| `/chat/completions` | `https://api.example.com/chat` |
| `/api/openai/chat/completions` | `https://api.example.com/api/openai` |
| `/api/paas/v4/chat/completions` | `https://open.bigmodel.cn/api/paas/v4` |

### 启动期注入参数

| JVM 属性 | 作用 |
|---|---|
| `-Daurora.ai.port=随机端口` | 告诉模组本地回环端口 |
| `-Daurora.ai.token=32 位十六进制` | 校验本地接口身份 |
| `-Daurora.ai.player=玩家名` | 记忆文件和提示词的用户标识 |

实验版还支持兼容参数：`mcne.ai.port`、`mcne.ai.token`、`mcne.ai.player`，回退读取旧的 `aurora.ai.*` 变量。

### Hello 请求与应答

**请求**

```text
POST http://127.0.0.1:<port>/hello
Authorization: Bearer <token>
Content-Type: application/json

{
  "player": "AuroraUser",
  "singleplayer": true,
  "state": "小七正在跟随玩家"
}
```

**成功响应**

```text
HTTP/1.1 200 OK
Content-Type: application/json
Content-Length: ...

{
  "greeting": "小七的欢迎语"
}
```

### Chat 请求与应答

**请求**

```text
POST http://127.0.0.1:<port>/chat
Authorization: Bearer <token>
Content-Type: application/json

{
  "player": "AuroraUser",
  "message": "帮我在附近挖 8 个橡木原木",
  "state": "小七正在跟随玩家"
}
```

**纯聊天响应（action 为空）**

```text
HTTP/1.1 200 OK
Content-Type: application/json
Content-Length: ...

{
  "reply": "小七的建议",
  "action": "none",
  "target": "",
  "count": 0,
  "params": {}
}
```

**带动作响应**

```text
HTTP/1.1 200 OK
Content-Type: application/json
Content-Length: ...

{
  "reply": "好，我去砍几棵树收集木头。",
  "action": "collect",
  "target": "oak_log",
  "count": 8,
  "params": { "kind": "oak_log", "num": 8 }
}
```

### Result 请求与应答

**请求**

```text
POST http://127.0.0.1:<port>/result
Authorization: Bearer <token>
Content-Type: application/json

{
  "player": "AuroraUser",
  "result": "已收集 oak_log x8，已放到你的脚下"
}
```

**成功响应**

```text
HTTP/1.1 200 OK
Content-Type: application/json
Content-Length: ...

{
  "ok": true
}
```

### Observe 请求要点

- `eventsJson` 必须是合法 JSON 数组；
- 每个元素需含 `type` 和 `detail`；
- `position` 可选，用于备注位置上下文；
- 单次 body 超过 256 KB 会收到 413；
- 缺少授权会收到 401。

### 错误响应示例

| 响应 | 触发原因 |
|---|---|
| `401 unauthorized` | 本地接口缺少正确 Bearer Token |
| `404 not found` | 路径不是 `/hello`、`/observe`、`/chat` 或 `/result` |
| `413 Payload Too Large` | 请求体超过 256 KB |
| `503 shutting down` | 本地服务已停止 |
| HTTP 非成功状态 | OpenAI 后端拒绝或超时 |
| HTTP 状态加详情 | 后端返回 `error.message` |

**本节来源**
- [ai.rs:1290-1360](file://src-tauri/src/ai.rs#L1290-L1360)
- [ai.rs:1470-1650](file://src-tauri/src/ai.rs#L1470-L1650)
- [ai.rs:1650-1740](file://src-tauri/src/ai.rs#L1650-L1740)

## 依赖关系分析

```mermaid
graph LR
    Frontend["前端 api.ts"] --> TauriCommands["Rust Tauri 命令"]
    TauriCommands --> AiModule["ai.rs"]
    AiModule --> AuthModule["auth.rs<br/>保护/解密"]
    AiModule --> Settings["应用设置"]
    AiModule --> MemoryDir["ai/memory/player_hash.json"]
    AiModule --> JavaModules["Java Companion 模组"]
    JavaModules --> Backends["OpenAI 兼容后端"]
    JavaModules --> Results["CompanionResults<br/>结果回灌队列"]
    Results --> AiModule
    Fabric["Fabric Companion"] --> Runtime["127.0.0.1 回环服务"]
    Forge["Forge Companion"] --> Runtime
    Exp["XiaoqiClient"] --> Runtime
    Runtime --> TauriCommands
```

**图表来源**
- [ai.rs:1200-1360](file://src-tauri/src/ai.rs#L1200-L1360)
- [CompanionResults.java:1-54](file://mod/companion/src/main/java/me/aurora/companion/CompanionResults.java#L1-L54)

### 耦合要点

1. **Java 模组只信任本地回环地址。** 所有 Java 模组都通过 `127.0.0.1` 通信，且服务端要求 Bearer Token。Java 进程不会获得 API Key。
2. **Java 模组之间无相互引用。** Fabric 模块与 Forge 模块是平行产物；实验版模块独立注册 `mcne` 命名空间。
3. **自动安装依赖准确的 loader 与版本。** 任何不在白名单的组合都会返回清晰的版本不匹配错误；1.21.4 专用包必须排在 1.21 通用前缀之前才能正确匹配。
4. **记忆文件属于玩家级状态。** 用户名哈希隔离不同存档用户的观察数据。
5. **DPAPI 是平台相关实现。** Windows 通过系统凭据库，其他平台只是明文解码，不适合简单理解为强加密方案。
6. **模型资源分离。** GeckoLib 的骨骼几何放在 `geo/`，Blockbench 导出的四边形网格放在 `mesh/`——后者不能放进 `geo/`，否则 GeckoLib 会把所有 JSON 都当作骨骼模型解析并抛 `GeckoLibException`。
7. **指令块协议是单向的。** 模型只能通过代码块下达意图，不能直接操控实体；执行结果又通过 `/result` 反向回流到对话，形成闭环。
8. **旧模组兼容靠字段冗余。** `target`/`count` 与 `params` 并存，旧包忽略 `params`，新包优先读 `params`。

## 性能与超时策略

| 环节 | 超时或容量限制 | 设计原因 |
|---|---|---|
| Java 客户端连接 | 5 秒 | 避免卡顿，找不到本地回环就静默 |
| Java 客户端单次请求 | 30 秒 | 避免长阻塞拖住 tick |
| 本地接口请求体 | 256 KB | 防止过大请求阻塞 accept loop |
| LLM 请求 | 40 秒 | 平衡慢速链路和响应可用性 |
| 指令块重试次数 | 最多 3 次 | 一次幻觉只多花一次补全，不会变成一次失败的动手 |
| 模组自动安装 | 120 秒 | 兼容低带宽下载 |
| 观察刷新 | 400 tick | 减少频繁网络写盘 |
| 观察缓冲 | 40 条 | 覆盖最近一阶段游戏节奏 |
| 玩家记忆 | 60 条 | 控制提示词长度 |
| 对话轮次窗口 | 30 轮 | 与 mindcraft 的 `max_messages` 同量级 |
| 摘要长度 | 4000 字符 | 压缩后的历史占用上限 |
| 世界状态注入 | 2600 字符 | 控制 system 提示词膨胀 |
| 主动 remark 冷却 | 240 秒 | 避免刷屏 |
| 结果回灌队列 | 8 条，单条 160 字符 | 防刷屏，超了丢最旧的 |
| 结果回灌周期 | 60 tick | 与观察刷新错开，避免挤占 tick |
| 每次提示词 | 最多 20 条最近事件 | 控制上下文窗口占用 |
| LLM 回复 | 带动作 500 token / 纯说话 300 token | 控制网络和输出长度 |
| 模组跟随实体位移步长 | 单 tick ≤ 0.45 格 | 实验版；Fabric/Forge 的 Allay 环绕更平滑 |
| 模组跟随锚点计算 | 每 tick | 保持在玩家身后约 2.2 格、右肩侧约 0.9 格 |

观察刷新采用周期方式，即使玩家长时间安静也不产生空请求。主动 remark 同时要求事件数和冷却时间，适合陪伴体验，而不适合高频战斗场景。指令块重试会在本地循环内进行，不增加额外的网络往返开销（每次重试仍是一次 LLM 调用），因此最坏情况下一次对话会产生 3 倍 LLM 延迟；`plain_speech` 会把围栏外的正文剥掉，避免把原始代码块泄露到聊天框。

**本节来源**
- [ai.rs:880-990](file://src-tauri/src/ai.rs#L880-L990)
- [ai.rs:1150-1360](file://src-tauri/src/ai.rs#L1150-L1360)
- [ClientCompanion.java:250-300](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L250-L300)
- [CompanionResults.java:1-54](file://mod/companion/src/main/java/me/aurora/companion/CompanionResults.java#L1-L54)

## 常见问题排查

### 问题一：提示 Key 无效或未配置

**现象**

- 设置页测试时报错；
- 游戏进入后提示联系不上思绪；
- 出现“还没有配置 AI 接口密钥（设置 → AI 伙伴）”。

**原因**

`chat_turn` 从 `settings.ai_key` 解密出的值为空，或直接返回缺少密钥错误。也可能存在以下情况：

- 设置了 BaseURL 但没有填写 API Key；
- 上一次保存时 Key 字段被清空；
- `auth::unprotect` 在非 Windows 环境下解密失败或转 UTF-8 失败；
- 服务商返回 401/403 并被封装为“HTTP 状态码：error.message”。

**排查步骤**

1. 打开“设置 → AI 伙伴”；
2. 填写 BaseURL、Model、API Key；
3. 使用测试消息验证；
4. 查看启动器日志中是否出现 `[AI] 伙伴服务已就绪：127.0.0.1:...` 信息；
5. 如果是 Linux/macOS，注意 DPAPI 目前是平台相关实现，建议先确认当前环境是否符合预期。

### 问题二：响应超时

**现象**

错误信息类似“请求 AI 接口失败”“请求超时”或附带 HTTP 状态码和接口返回详情。

**原因**

可能包括：

- 公网或代理链路过慢；
- 服务商限流或排队；
- BaseURL 拼接到错误的子路径；
- 服务端返回非成功 HTTP 状态；
- 40 秒请求超时到达后端仍未响应；
- 指令块反复校验失败，最多三次重试拉长整体耗时。

**排查步骤**

1. 确认 BaseURL 不带多余尾部斜杠；
2. 确认服务端的 chat completions 路径与 `chat_endpoint` 推导一致；
3. 检查启动器通用代理设置；
4. 使用较短、无工具字段的测试消息；
5. 区分“本机网络超时”与“后端返回错误”，前者通常是网络链路问题，后者多为权限或服务端状态码问题；
6. 如果总是拿到“想了三次也没想明白”，说明模型输出的指令块参数一直不合格，可换更强的模型或简化表述。

### 问题三：模组版本不匹配

**现象**

安装时提示“AI 伙伴当前适配 XXX，当前实例是 XXX X.X.X”。

**原因**

当前只白名单两个加载器与三个版本前缀：

- Fabric + `1.21.4`（专用包 `xiaoqi-companion-1.0.2.jar`）；
- Fabric + `1.21` 前缀（通用包 `aurora-companion-1.0.2.jar`）；
- Forge + `1.20.1`（包 `aurora-companion-forge-1.20.1-1.0.2.jar`）。

`neoforge`、旧版本 Fabric、MC 1.20.x 的其他主版本都不会自动安装。1.21.4 专用条目必须排在 1.21 通用前缀之前才能匹配。

**排查步骤**

1. 查看实例的 `loader` 字段和 `minecraft_version`；
2. 若确实是 Forge 1.20.1，确保 loader 为 `forge` 而不是 `neoforge`；
3. 若是其他版本，不要手动把 Forge 模组丢进 Fabric 实例，反之亦然；
4. 不要随意改名 JAR，因为自动安装写入的是 `package.filename` 指定名称；
5. 如需在其他环境使用实验版 `XiaoqiEntity`，需单独部署 `mod/companion-exp/`，而不是依赖 companion 或 companion-forge 包；
6. 老包（1.0.2 及更早）不认识 `params` 字段，会出现“动作能触发但参数不对”的表现——请升级到 1.0.3 及以上。

### 问题四：进入世界后没有任何对话

**现象**

聊天框没有收到问候，也没有跟随实体。

**排查步骤**

1. 检查 `AuroraCompanionClient` 日志中的“未由启动器注入”提示；
2. 确认 `-Daurora.ai.port` 和 `-Daurora.ai.token` 同时存在；
3. 确认模组安装在对应 loader 目录下；
4. 确认登录成功后触发了连接事件；
5. 如果使用了实验版模组，检查 `mcne.ai.*` 是否存在，且桥接状态不是 `bridge=false`。

### 问题五：XPack 模组被误报为损坏或非 JAR

**现象**

自动安装时报“AI 伙伴模组不是有效的 JAR”。

**原因**

校验以 ZIP 魔数 `PK` 开头为基础判定。损坏下载、代理重定向后的 HTML 页面或部分压缩格式都不能通过。

**排查步骤**

1. 重试下载；
2. 检查代理或防火墙是否替换了响应体；
3. 确认下载地址未被重写；
4. 如果 SHA-256 与常量不一致，程序会拒绝写入，这是受保护的防护行为。

### 问题六：Windows 上 DPAPI 解密失败

**现象**

错误中包含“Windows 凭据解密调用失败”。

**原因**

当前用户账户的凭据保护状态发生变动，例如换用户登录、重装系统或使用不同 SID 的账户读写加密文件。

**排查步骤**

1. 备份 `data_dir/ai/memory` 下的记忆文件；
2. 重新在设置页保存 Key，生成新的 DPAPI 密文；
3. 同一账户下不应交叉复制该加密文件；
4. 非 Windows 环境请另行评估敏感数据存储策略。

### 问题七：银铃 3D 模型加载失败（GeckoLibException）

**现象**

游戏卡在加载界面或启动即崩溃，日志出现 `GeckoLibException`。

**原因**

Silver Bell 的网格数据（`silver_bell_mesh.json`）原先放在 `geo/` 目录，GeckoLib 会把 `geo/` 下所有 JSON 都当作骨骼模型解析而抛出异常。

**排查步骤**

1. 升级模组至当前 Release 附带的版本；
2. 确认网格文件位于各自模组的 `assets/<namespace>/mesh/silver_bell_mesh.json`；
3. 确认 `XiaoqiRenderer` 已追加 `XiaoqiMeshLayer`；
4. 确认 `build.gradle` 中的构建脚本会遍历 `mesh/` 目录输出。

### 问题八：动作语义不符合预期

**现象**

模型理解错了指令，或者明明说了话却迟迟不动手。

**原因**

新协议下动作由模型按 `COMMANDS` 表决定，不再走旧关键词路由。可能的情况包括：

- 模型在正文里举例提到某个指令，但没写代码块——正文举例**不会**执行，这是安全属性；
- 模型写了代码块但缺必填参数，例如 `collectBlocks` 少 `kind`；
- 参数越界，例如 `num` 给了 500（要求在 1~64 之间）；
- 用了未知动作名且不在别名表里；
- 模型连续写了两个指令块，只有最后一个生效。

**排查步骤**

1. 用自然语言短句表达，例如“帮我挖 8 个橡木原木”“打掉附近的僵尸”“把 torch 塞进最近的箱子”；
2. 明确要求时用英文 id，方块与物品一律用不带命名空间的英文 id；
3. 如果一直返回“想了三次也没想明白”，换更强的模型或把请求拆得更具体；
4. 若希望模型不做动作，直接问问题即可——正文不提指令就不会有代码块。

### 问题九：动作执行完却没有“自动播报”

**现象**

模型下一次对话仍说“我这就去”，好像没看见执行结果。

**原因**

结果回灌依赖客户端每 60 tick 调一次 `flushResults()`。如果队列被清空（例如刚登出触发 `CompanionResults.clear()`），或消息内容为空，就不会产生 `/result` 请求。

**排查步骤**

1. 确认客户端在活跃状态下运行（`active == true`）；
2. 检查服务端 AI 线程是否正常调用了 `CompanionResults.push`；
3. 单条结果超过 160 字符会被截断，不影响送达但会丢失尾部；
4. 结果队列上限为 8 条，密集操作时较早的结果会被丢弃。

**本节来源**
- [ai.rs:880-990](file://src-tauri/src/ai.rs#L880-L990)
- [ai.rs:1540-1650](file://src-tauri/src/ai.rs#L1540-L1650)
- [ClientCompanion.java:250-300](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L250-L300)
- [CompanionResults.java:1-54](file://mod/companion/src/main/java/me/aurora/companion/CompanionResults.java#L1-L54)

## 结论

“小七”的技术边界已经比较清晰：

- Java 模组只做观察、缓冲、简单本地指令、动作落地与结果回灌；
- Tauri 后端集中持有 API Key，并使用 DPAPI 降低长期泄露风险；
- 本地回环服务承担路由、玩家记忆、冷却控制、指令块校验与提示词组装；
- 动作决策已从 Rust 关键词路由迁移到**模型生成的命令块协议**，`plan_action` 只保留为离线兜底；
- `COMMANDS` 表定义了 18 条带类型域的动作，配合 30 轮滚动窗口与确定性压缩控制上下文；
- 新增的 `/result` 端点与 `CompanionResults` 队列让模型能看到自己的执行结果，而不是永远声称“我这就去”；
- OpenAI 兼容后端只提供文本生成，不获得任何游戏操作权限；
- Fabric 与 Forge 模组以不同事件机制实现相似行为，Forge 的 `CompanionNetwork` 额外透传 `params` 并保留旧包兼容；
- 实验版通过 `XiaoqiEntity` 和 `XiaoqiRenderer` 提供带 GeckoLib 骨骼模型的可视化陪伴；
- 自动安装使用白名单、HTTPS 域名白名单、JAR 魔数与 SHA-256 三重校验；
- 旧的 `CompanionBot` 已从三端删除，现在由服务端 `XiaoqiEntity` 的状态机承担跟随 / 待命 / 探索 / 收集 / 拾取 / 战斗行为，Forge 侧由 `CompanionEvents` + `CompanionServer` + `CompanionNetwork` 三路文件协同完成登录态管理与动作分发。

如果需要扩展，优先考虑在 `COMMANDS` 表中补充新指令，而不是让模组直接操控实体。对于密钥存储，建议在非 Windows 环境引入更通用的安全后端，而不是继续使用 UTF-8 直读。若后续增加多人服务器共享逻辑，还需要明确玩家记忆文件的并发写入约束，当前实现依赖 `write_atomic` 和简单文件 IO，在高并发场景仍需进一步审计。