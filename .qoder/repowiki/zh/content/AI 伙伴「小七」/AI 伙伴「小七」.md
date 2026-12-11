# AI 伙伴「小七」

<cite>
**本文引用的文件**
- [ai.rs](file://src-tauri/src/ai.rs)
- [lib.rs](file://src-tauri/src/lib.rs)
- [auth.rs](file://src-tauri/src/auth.rs)
- [api.ts](file://src/api.ts)
- [AuroraCompanionMod.java](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java)
- [AuroraCompanionClient.java](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java)
- [aurora-companion 模块配置](file://mod/companion/src/main/resources/fabric.mod.json)
- [AuroraCompanionForgeMod.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java)
- [ClientCompanion.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java)
- [mods.toml](file://mod/companion-forge/src/main/resources/META-INF/mods.toml)
- [XiaoqiEntity.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java)
- [XiaoqiRenderer.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java)
- [XiaoqiClient.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java)
- [XiaoqiMod.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java)
</cite>

## 目录

1. [设计目标与术语](#设计目标与术语)
2. [整体架构](#整体架构)
3. [本地 AI 回环服务](#本地-ai-回环服务)
4. [OpenAI 兼容接口调用](#openai-兼容接口调用)
5. [对话历史、消息格式与记忆存储](#对话历史消息格式与记忆存储)
6. [密钥 DPAPI 加密与配置流程](#密钥-dpapi-加密与配置流程)
7. [Fabric Companion 模组行为](#fabric-companion-模组行为)
8. [Forge 1.20.1 Companion 模组行为](#forge-1201-companion-模组行为)
9. [实验版 Xiaoqi 实体与渲染](#实验版-xiaoqi-实体与渲染)
10. [游戏内 #ai 指令](#游戏内-ai-指令)
11. [模组自动安装与校验](#模组自动安装与校验)
12. [完整配置示例与 API 报文](#完整配置示例与-api-报文)
13. [依赖关系分析](#依赖关系分析)
14. [性能与超时特性](#性能与超时特性)
15. [常见问题排查](#常见问题排查)
16. [结论](#结论)

## 设计目标与术语

“小七”是 Aurora 启动器内置的 AI 伙伴。它的核心职责不是操作游戏，而是：

- 观察玩家在游戏里的动作；
- 把事件压缩后交给本地回环代理；
- 由启动器负责向 OpenAI 兼容后端请求回复；
- 以聊天框文本或轻量跟随实体的形式回应玩家。

关键术语如下表。

| 术语 | 含义 | 主要实现位置 |
|---|---|---|
| BaseURL | OpenAI 兼容接口的根地址，默认 `https://api.deepseek.com` | `src-tauri/src/ai.rs` |
| Model | 传给 LLM 的模型名，默认 `deepseek-chat` | `src-tauri/src/ai.rs` |
| API Key | 后端鉴权令牌，仅在启动器进程内存使用 | `src-tauri/src/ai.rs`、`src-tauri/src/auth.rs` |
| 本地回环端口 | 只监听 `127.0.0.1` 的动态端口 | `src-tauri/src/ai.rs` |
| 会话令牌 | 由启动器按纳秒时间戳和进程 ID 生成的短期凭据 | `src-tauri/src/ai.rs` |
| 记忆路径 | 每个玩家的哈希文件名位于数据目录 `ai/memory` 下 | `src-tauri/src/ai.rs` |
| Fabric 模组 | 面向 `companion/`，默认适配 Fabric 1.21.x | `mod/companion/` |
| Forge 模组 | 面向 `companion-forge/`，明确适配 Forge 1.20.1 | `mod/companion-forge/` |
| 实验版实体 | `mod/companion-exp/` 中的 `XiaoqiEntity` + `XiaoqiRenderer` | `mod/companion-exp/` |
| 观察刷新周期 | 约每 400 tick 缓冲一次观察日志 | `mod/companion/.../AuroraCompanionClient.java`、`ClientCompanion.java` |
| 主动吐槽冷却 | 至少积累 3 条事件且间隔大于 240 秒才发送 remark | `src-tauri/src/ai.rs` |
| 最大请求体 | 本地回环接口限制 256 KB | `src-tauri/src/ai.rs` |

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
    LocalProxy --> Reply["JSON 回复<br/>greeting / reply / remark"]
    Reply --> FabricMod
    Reply --> ForgeMod
    Reply --> ExpClient
    ExpClient --> Entity["XiaoqiEntity<br/>客户端幽灵实体"]
    Entity --> Renderer["XiaoqiRenderer<br/>Slim 模型 + 专属皮肤"]
```

**图表来源**
- [ai.rs:77-115](file://src-tauri/src/ai.rs#L77-L115)
- [ai.rs:260-330](file://src-tauri/src/ai.rs#L260-L330)
- [ai.rs:440-470](file://src-tauri/src/ai.rs#L440-L470)
- [AuroraCompanionClient.java:55-125](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L55-L125)
- [ClientCompanion.java:65-140](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L65-L140)
- [XiaoqiClient.java:52-120](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L52-L120)
- [XiaoqiEntity.java:30-50](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L30-L50)
- [XiaoqiRenderer.java:12-40](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L12-L40)

## 本地 AI 回环服务

Rust 侧通过一个全局 `OnceLock<Mutex<Option<Arc<AiRuntime>>>>` 管理唯一运行时。首次调用 `ensure_server` 时：

1. 在 `127.0.0.1:0` 绑定操作系统分配的动态端口；
2. 基于当前纳秒时间和 `std::process::id()` 计算 SHA-256，再截取前 32 位十六进制作为会话令牌；
3. 在新线程执行 accept loop；
4. 生成三个 JVM 系统属性 `-Daurora.ai.port=端口`、`-Daurora.ai.token=令牌`、`-Daurora.ai.player=玩家名`；
5. 返回这些参数给启动器注入逻辑，随后交由 JVM 属性传递给下游 Java 模组。

服务端对每个连接的请求读取整个 body，最大长度限制为 256 KB；超过则返回 HTTP 413。未携带合法 token 的请求返回 401；已停止的服务返回 503。

内部路由仅开放三条语义清晰的路径：

| 路径 | 请求字段 | 响应字段 | 说明 |
|---|---|---|---|
| `/hello` | `player`、`singleplayer` | `greeting` | 进入游戏后打招呼，单机模式标签为“单机”，否则为“多人服务器” |
| `/observe` | `eventsJson`、`position` | `remark` | 写入玩家记忆，并可能触发主动关心回复 |
| `/chat` | `message` | `reply` | 玩家向小七提问 |

注意：`AiSettingsView` 暴露 `enabled`、`base_url`、`model`、`key_set`、`name`。这表示前端可以判断是否需要提示用户填写密钥，但真实调用仍由 Rust 后端统一完成。

**本节来源**
- [ai.rs:35-55](file://src-tauri/src/ai.rs#L35-L55)
- [ai.rs:77-115](file://src-tauri/src/ai.rs#L77-L115)
- [ai.rs:240-257](file://src-tauri/src/ai.rs#L240-L257)
- [ai.rs:260-335](file://src-tauri/src/ai.rs#L260-L335)

## OpenAI 兼容接口调用

当玩家发起对话或需要主动 remark 时，Rust 侧执行 `chat_reply`。它从应用设置中读取 BaseURL、Model、名称，并使用 `read_settings` 中持有的 `ai_key`，经过 `auth::unprotect` 解出原始 API Key。如果设置中的键为空，直接返回错误“还没有配置 AI 接口密钥（设置 → AI 伙伴）”。

BaseURL 处理规则支持两种常见写法：

- 若 BaseURL 本身带有非空且非根路径路径段，则拼接 `/chat/completions`；
- 若没有指定路径，则追加 `/v1/chat/completions`。

因此，以 `/api/v1` 结尾的地址会拼接成 `/api/v1/chat/completions`，而普通域名如 `https://api.deepseek.com` 会追加 `/v1/chat/completions`。

最终 POST 请求包含固定结构：

| 字段 | 类型 | 值 |
|---|---|---|
| `model` | 字符串 | 用户配置或默认 `deepseek-chat` |
| `messages` | 数组 | 一条 system 消息加一条 user 消息 |
| `max_tokens` | 数字 | 300 |
| `temperature` | 数字 | 0.8 |

system 消息由启动器组装，内容包含“小七”的名字、性格设定、对玩家的称呼、最近 20 条游戏事件摘要，以及明确的边界说明：人格只是角色扮演，不会代替玩家操作游戏。user 消息根据场景分别构造“进入世界打招呼”“玩家对你说 xxx”或“测试消息”。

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
        Server->>Tauri: chat_reply(player, 玩家问题)
    end
    Tauri->>Memory: load_memory(player)
    Tauri->>Key: unprotect(ai_key)
    Key-->>Tauri: 明文 API Key
    Tauri->>Api: POST /v1/chat/completions
    Api-->>Tauri: choices[0].message.content
    Tauri-->>Server: reply 或 greeting
    Server-->>Client: JSON 响应
```

**图表来源**
- [ai.rs:440-470](file://src-tauri/src/ai.rs#L440-L470)
- [ai.rs:470-535](file://src-tauri/src/ai.rs#L470-L535)
- [ai.rs:260-335](file://src-tauri/src/ai.rs#L260-L335)
- [auth.rs](file://src-tauri/src/auth.rs)

**本节来源**
- [ai.rs:440-535](file://src-tauri/src/ai.rs#L440-L535)
- [ai.rs:696-713](file://src-tauri/src/ai.rs#L696-L713)

## 对话历史、消息格式与记忆存储

### 观察事件格式

Java 模组把玩家行为缓存成 `type|detail` 形式的短字符串，最大缓冲区长度为 40 条；超出时丢弃最早记录。每次观察刷新会把这些行转换为 JSON 事件数组，并序列化后提交给本地服务的 `/observe` 接口。

服务端收到后读取名为 `events` 的数组，把新事件追加到玩家记忆文件中。单个事件只保留：

| 字段 | 类型 | 说明 |
|---|---|---|
| `type` | 字符串 | 如“聊天”“死亡”“受伤”“维度切换”“系统消息”等 |
| `detail` | 字符串 | 观察具体内容 |

空 detail 的事件会被跳过。

### 玩家记忆文件

每个玩家由用户名的 SHA-256 的前 24 位十六进制命名，存放路径形如：

`data_dir/ai/memory/<sha24>.json`

文件结构是一个对象，核心字段包括：

| 字段 | 类型 | 用途 |
|---|---|---|
| `events` | 数组 | 最多保留 60 条近期事件 |
| `last_remark` | 数字 | 上次主动关心时间戳，单位秒 |

超过 60 条时，旧事件被移出，从而让 prompt 中的“最近 12/20 条”始终可用。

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
- [ai.rs:345-440](file://src-tauri/src/ai.rs#L345-L440)

**本节来源**
- [ai.rs:345-440](file://src-tauri/src/ai.rs#L345-L440)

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
| 模型 | `model` | `ai_model` | 未填时显示 `deepseek-chat` |
| 昵称 | `name` | `ai_name` | 未填时显示“小七” |
| API Key | `key` | `ai_key` | 可为空；为空时请求会报错 |

**本节来源**
- [ai.rs:655-713](file://src-tauri/src/ai.rs#L655-L713)
- [lib.rs:500-580](file://src-tauri/src/lib.rs#L500-L580)
- [lib.rs:645-675](file://src-tauri/src/lib.rs#L645-L675)

## Fabric Companion 模组行为

Fabric 入口 `AuroraCompanionMod` 实现 `ModInitializer`，注释明确表示该模组只在客户端环境工作。它没有注册服务器端逻辑。

真正的行为集中在 `AuroraCompanionClient`：

1. 初始化时读取 JVM 属性 `aurora.ai.port`、`aurora.ai.token`、`aurora.ai.player`；
2. 只有端口和令牌都不为空时才激活；
3. 连接成功时发送 `/hello`，收到 `greeting` 后发送到聊天频道；
4. 断线时清除单机的 Allay 跟随者；
5. 每 tick 检查生命值骤降、死亡、维度切换；
6. 每 400 tick 刷新观察缓冲；
7. 拦截以 `#ai` 开头的消息，将其作为对话发给本地回环；
8. 普通聊天和游戏系统消息作为观察素材上报。

单机模式下还会生成一个不可移动、无声、无敌的 Allay，名称设为“小七”，围绕玩家以极小半径做圆周环绕，并根据玩家视线旋转角度。

需要注意：`OBSERVE_FLUSH_TICKS` 是 400，而 `MEMORY_EVENT_CAP` 是 60，这两个阈值共同决定提示的粒度与频率。

```mermaid
classDiagram
    class AuroraCompanionMod {
        +LOGGER Logger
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

    class Allay {
        +setNoAi(boolean) void
        +setSilent(boolean) void
        +setCustomName(Component) void
        +setPos(Vec3) void
    }

    AuroraCompanionMod ..> AuroraCompanionClient : "Fabric 客户端模组驱动"
    AuroraCompanionClient --> Allay : "单机模式下创建"
```

**图表来源**
- [AuroraCompanionMod.java:1-17](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java#L1-L17)
- [AuroraCompanionClient.java:30-90](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L30-L90)
- [AuroraCompanionClient.java:120-215](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L120-L215)

**本节来源**
- [AuroraCompanionMod.java:1-17](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java#L1-L17)
- [AuroraCompanionClient.java:30-215](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L30-L215)

## Forge 1.20.1 Companion 模组行为

Forge 入口类 `AuroraCompanionMod` 定义模组 ID `aurora_companion`，并在构造函数中判断 `FMLEnvironment.dist.isClient()`。只有客户端才调用 `ClientCompanion.init()`。

`ClientCompanion` 的逻辑与 Fabric 版本非常接近，差异主要体现在事件总线机制和部分 API：

| 对比维度 | Fabric | Forge 1.20.1 |
|---|---|---|
| 聊天监听 | `ClientSendMessageEvents.ALLOW_CHAT` | `ClientChatEvent` |
| 系统消息监听 | `ClientReceiveMessageEvents.GAME` | `ClientChatReceivedEvent` |
| 进服生命周期 | `ClientPlayConnectionEvents.JOIN` | `ClientPlayerNetworkEvent.LoggingIn` |
| 登出清理 | `ClientPlayConnectionEvents.DISCONNECT` | `ClientPlayerNetworkEvent.LoggingOut` |
| Tick 回调 | `ClientTickEvents.END_CLIENT_TICK` | `TickEvent.ClientTickEvent` |
| 放置跟随实体 | Level 1.21 `addEntity` | 1.20.1 private 等价 `putNonPlayerEntity` |
| 自定义名称可见性 | 未强制开启 | 显式开启 |
| 登出清理范围 | 只移除跟随者 | 重置最后血量、维度、清空事件缓冲 |

Forge 实现还维护静态 `COMPANION_ENTITY_ID = 95270001`，用于避免与真实实体冲突。1.20.1 无法调用带 int ID 的 `Level.addEntity`，因此改用 `putNonPlayerEntity`。

**本节来源**
- [AuroraCompanionForgeMod.java:1-22](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java#L1-L22)
- [ClientCompanion.java:20-150](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L20-L150)
- [ClientCompanion.java:150-215](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L150-L215)

## 实验版 Xiaoqi 实体与渲染

`XiaoqiMod` 注册实体类型 `mcne:xiaoqi`，尺寸为宽 0.6、高 1.85，客户端追踪距离 10。它把实体分类为 `MobCategory.MISC`，并把属性注册委托给 `XiaoqiEntity.createAttributes()`。

`XiaoqiEntity` 继承 `Mob`，但刻意关闭重力、保持静音、设置无敌，并通过 `setPersistenceRequired()` 防止客户端 tick 时被清理。它的关键行为如下：

- `anchor` 字段由外部驱动，不在实体自身计算；
- `tick()` 每 tick 把当前位置平滑移动到锚点，单 tick 最远 0.35 格；
- `lookingAtPlayer` 为真时，眼睛朝向最近玩家或自身上方；
- `registerGoals()` 空实现，完全禁用原版 AI；
- `aiStep()` 覆盖为空，避免原版移动、重力、水、岩浆逻辑；
- `isPushable()` 和 `canBeCollidedWith()` 返回 `false`；
- `defineSynchedData()` 调父类，避免基础同步字段异常。

`XiaoqiRenderer` 使用 `LivingEntityRenderer<XiaoqiEntity, PlayerRenderState, PlayerModel>`，采用 Slim 玩家模型。纹理位置来自模组资源下的 `textures/entity/xiaoqi.png`，并且显式命名为 `state.name = "小七"`。渲染不依赖皮肤服务器或正版玩家档案，这是实验版能独立显示的原因。

实验版客户端还有独立的行为分支：

1. 优先加载 `mcne.ai.*` 属性；如果不存在，回退到旧 `aurora.ai.*`；
2. 没有桥接时可以执行本地指令；
3. `#ai 跟随`、`#ai 停下`、`#ai 过来`、`#ai 看我` 立即生效；
4. 其余文本交给启动器本地 AI 桥；
5. 跟随模式下，锚点在玩家身后 2.0 格、右肩侧 0.9 格，高度与玩家一致；
6. “看我”持续 100 tick 强制看向玩家。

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
        +tick() void
        +setAnchor(anchor) void
        +setLookingAtPlayer(looking) void
        +aiStep() void
        +isPushable() boolean
        +canBeCollidedWith() boolean
        -faceToward(target) void
        -playerEyePos() Vec3
    }

    class XiaoqiRenderer {
        +SKIN ResourceLocation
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
    XiaoqiRenderer --> XiaoqiEntity : "渲染"
    XiaoqiEntity --> Mode : "使用跟随模式"
```

**图表来源**
- [XiaoqiMod.java:1-34](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java#L1-L34)
- [XiaoqiEntity.java:20-134](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L20-L134)
- [XiaoqiRenderer.java:12-40](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L12-L40)

**本节来源**
- [XiaoqiMod.java:1-34](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java#L1-L34)
- [XiaoqiEntity.java:20-134](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L20-L134)
- [XiaoqiRenderer.java:12-40](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L12-L40)
- [XiaoqiClient.java:52-200](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L52-L200)

## 游戏内 #ai 指令

`#ai` 前缀在所有三种客户端分支中都被视为特殊通道。

| 组件 | 拦截位置 | 行为 |
|---|---|---|
| Fabric | `ClientSendMessageEvents.ALLOW_CHAT` | 若为非空问题，交给本地桥；普通聊天继续转发 |
| Forge | `ClientChatEvent` | 问题交给本地桥，并取消原聊天事件 |
| 实验版 | `ClientSendMessageEvents.ALLOW_CHAT` | 先匹配本地命令，再交给 AI 桥 |

对于 Fabric 和 Forge，非 `#ai` 聊天会被作为“聊天”类型事件缓冲上报。系统消息也会被截断到 120 字符并上报。实验版则把 `#ai 跟随/停下/过来/看我` 作为纯本地规则，不需要网络也能响应。

### 玩家侧可使用的行为描述

由于 AI 后端会收到格式化 prompt，“小七”的实际能力取决于其人格设定而非代码硬编码交互。模组侧提供的稳定指令是：

- `#ai 跟随`：实验版进入跟随模式。
- `#ai 停下`：实验版进入待命模式。
- `#ai 过来`：实验版把锚点移到玩家当前位置。
- `#ai 看我`：实验版短暂看向玩家。

其余 `#ai` 文本会被打包发送给本地回环服务的 `/chat` 接口。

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
    ShaCheck -->|是| Write["原子写入实例 game/mods/"]
    Write --> Done["返回安装结果"]
    ErrorHost --> End(["结束"])
    ErrorHttp --> End
    ErrorSize --> End
    ErrorJar --> End
    ErrorHash --> End
    Done --> End
```

**图表来源**
- [ai.rs:536-655](file://src-tauri/src/ai.rs#L536-L655)

`pick_companion_package` 的匹配规则严格限定：

| 条件 | Fabric | Forge 1.20.1 |
|---|---|---|
| Loader | `fabric` | `forge` |
| 版本前缀 | `1.21` | `1.20.1` |
| 下载路径 | GitHub Release v0.6.0 | GitHub Release v0.7.1 |
| 文件命名 | `aurora-companion-1.0.0.jar` | `aurora-companion-forge-1.20.1-1.0.0.jar` |

单元测试也确认了重要边界：

- `forge 1.20.1-47.4.28` 仍能命中；
- `fabric 1.20.1` 应返回 `None`；
- `forge 1.21.1` 应返回 `None`；
- `neoforge 1.20.1` 应返回 `None`；
- 每个包的 SHA-256 必须恰好为 64 位十六进制。

因此“模组版本不匹配”最常见的原因是实例的 loader 并非 `fabric` 或 `forge`，或者 MC 主版本不符合两个白名单前缀。

**本节来源**
- [ai.rs:536-655](file://src-tauri/src/ai.rs#L536-L655)
- [ai.rs:115-170](file://src-tauri/src/ai.rs#L115-L170)

## 完整配置示例与 API 报文

### 启动器设置页字段

| 字段 | 是否必填 | 推荐值 | 后端行为 |
|---|---|---|---|
| 启用 | 否 | true | 仅供 UI 展示 |
| 基础地址 | 否 | `https://api.deepseek.com` | 未提供默认值，但在设置视图返回默认地址 |
| 模型 | 否 | `deepseek-chat` | 直接放入 `model` 字段 |
| API Key | 选填 | 服务商提供的 OpenAI 兼容 Key | 非空时 DPAPI 加密存储 |
| 昵称 | 否 | `小七` | 进入 system message 的角色名 |

### 典型 BaseURL 组合

| 期望拼接结果 | 建议填入 BaseURL |
|---|---|
| `/v1/chat/completions` | `https://api.deepseek.com` |
| `/chat/completions` | `https://api.example.com/chat` |
| `/api/openai/chat/completions` | `https://api.example.com/api/openai` |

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
  "singleplayer": true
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
  "message": "我刚刚掉进坑里了，接下来该怎么安全挖矿？"
}
```

**成功响应**

```text
HTTP/1.1 200 OK
Content-Type: application/json
Content-Length: ...

{
  "reply": "小七的建议"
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
| `404 not found` | 路径不是 `/hello`、`/observe` 或 `/chat` |
| `413 Payload Too Large` | 请求体超过 256 KB |
| `503 shutting down` | 本地服务已停止 |
| HTTP 非成功状态 | OpenAI 后端拒绝或超时 |
| HTTP 状态加详情 | 后端返回 `error.message` |

**本节来源**
- [ai.rs:260-335](file://src-tauri/src/ai.rs#L260-L335)
- [ai.rs:440-535](file://src-tauri/src/ai.rs#L440-L535)
- [ai.rs:655-713](file://src-tauri/src/ai.rs#L655-L713)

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
    Fabric["Fabric Companion"] --> Runtime["127.0.0.1 回环服务"]
    Forge["Forge Companion"] --> Runtime
    Exp["XiaoqiClient"] --> Runtime
    Runtime --> TauriCommands
```

**图表来源**
- [api.ts:455-521](file://src/api.ts#L455-L521)
- [ai.rs:77-115](file://src-tauri/src/ai.rs#L77-L115)
- [lib.rs:645-675](file://src-tauri/src/lib.rs#L645-L675)

### 耦合要点

1. **Java 模组只信任本地回环地址。** 所有 Java 模组都通过 `127.0.0.1` 通信，且服务端要求 Bearer Token。Java 进程不会获得 API Key。
2. **Java 模组之间无相互引用。** Fabric 模块与 Forge 模块是平行产物；实验版模块独立注册 `mcne` 命名空间。
3. **自动安装依赖准确的 loader 与版本。** 任何不在白名单的组合都会返回清晰的版本不匹配错误。
4. **记忆文件属于玩家级状态。** 用户名哈希隔离不同存档用户的观察数据。
5. **DPAPI 是平台相关实现。** Windows 通过系统凭据库，其他平台只是明文解码，不适合简单理解为强加密方案。

## 性能与超时特性

| 环节 | 超时或容量限制 | 设计原因 |
|---|---|---|
| Java 客户端连接 | 5 秒 | 避免卡顿，找不到本地回环就静默 |
| 本地接口请求体 | 256 KB | 防止过大请求阻塞 accept loop |
| LLM 请求 | 40 秒 | 平衡慢速链路和响应可用性 |
| 模组自动安装 | 120 秒 | 兼容低带宽下载 |
| 观察刷新 | 400 tick | 减少频繁网络写盘 |
| 观察缓冲 | 40 条 | 覆盖最近一阶段游戏节奏 |
| 玩家记忆 | 60 条 | 控制提示词长度 |
| 主动 remark 冷却 | 240 秒 | 避免刷屏 |
| 每次提示词 | 最多 12/20 条最近事件 | 控制上下文窗口占用 |
| LLM 回复 | 最多 300 token | 控制网络和输出长度 |

观察刷新采用周期方式，即使玩家长时间安静也不产生空请求。主动 remark 同时要求事件数和冷却时间，适合陪伴体验，而不适合高频战斗场景。

## 常见问题排查

### 问题一：提示 Key 无效或未配置

**现象**

- 设置页测试时报错；
- 游戏进入后提示联系不上思绪；
- 出现“还没有配置 AI 接口密钥（设置 → AI 伙伴）”。

**原因**

`chat_reply` 从 `settings.ai_key` 解密出的值为空，或直接返回缺少密钥错误。也可能存在以下情况：

- 设置了 BaseURL 但没有填写 API Key；
- 上一次保存时 Key 字段被清空；
- `auth::unprotect` 在非 Windows 环境下解密失败或转 UTF-8 失败；
- 服务商返回 401/403 并被封装为“HTTP 状态码：error.message”。

**排查步骤**

1. 打开“设置 → AI 伙伴”；
2. 填写 BaseURL、Model、API Key；
3. 使用测试消息验证；
4. 查看启动器日志中是否出现 `[AI]` 本地服务就绪信息；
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
- 40 秒请求超时到达后端仍未响应。

**排查步骤**

1. 确认 BaseURL 不带多余尾部斜杠；
2. 确认服务端的 chat completions 路径与 `chat_endpoint` 推导一致；
3. 检查启动器通用代理设置；
4. 使用较短、无工具字段的测试消息；
5. 区分“本机网络超时”与“后端返回错误”，前者通常是网络链路问题，后者多为权限或服务端状态码问题。

### 问题三：模组版本不匹配

**现象**

安装时提示“AI 伙伴当前适配 XXX，当前实例是 XXX X.X.X”。

**原因**

当前只白名单两个组合：

- Fabric 与 MC 版本前缀 `1.21`；
- Forge 与 MC 版本前缀 `1.20.1`。

`neoforge`、旧版本 Fabric、MC 1.20.x 的其他主版本都不会自动安装。

**排查步骤**

1. 查看实例的 `loader` 字段和 `minecraft_version`；
2. 若确实是 Forge 1.20.1，确保 loader 为 `forge` 而不是 `neoforge`；
3. 若是其他版本，不要手动把 Forge 模组丢进 Fabric 实例，反之亦然；
4. 不要随意改名 JAR，因为自动安装写入的是 `package.filename` 指定名称；
5. 如需在其他环境使用实验版 `XiaoqiEntity`，需单独部署 `mod/companion-exp/`，而不是依赖 companion 或 companion-forge 包。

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

**本节来源**
- [ai.rs:440-535](file://src-tauri/src/ai.rs#L440-L535)
- [ai.rs:610-670](file://src-tauri/src/ai.rs#L610-L670)
- [lib.rs:500-580](file://src-tauri/src/lib.rs#L500-L580)
- [AuroraCompanionClient.java:60-80](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L60-L80)

## 结论

“小七”的技术边界已经比较清晰：

- Java 模组只做观察、缓冲和简单本地指令；
- Tauri 后端集中持有 API Key，并使用 DPAPI 降低长期泄露风险；
- 本地回环服务承担路由、玩家记忆、冷却控制和提示词组装；
- OpenAI 兼容后端只提供文本生成，不获得任何游戏操作权限；
- Fabric 与 Forge 模组以不同事件机制实现相似行为；
- 实验版通过 `XiaoqiEntity` 和 `XiaoqiRenderer` 提供可视化陪伴，但仍是客户端单向可见的幽灵实体；
- 自动安装使用白名单、HTTPS 域名白名单、ZIP 魔数和 SHA-256 三重校验。

如果需要扩展，优先考虑补充更多 MCP 风格指令，而不是让模组直接操控实体。对于密钥存储，建议在非 Windows 环境引入更通用的安全后端，而不是继续使用 UTF-8 直读。若后续增加多人服务器共享逻辑，还需要明确玩家记忆文件的并发写入约束，当前实现依赖 `write_atomic` 和简单文件 IO，在高并发场景仍需进一步审计。