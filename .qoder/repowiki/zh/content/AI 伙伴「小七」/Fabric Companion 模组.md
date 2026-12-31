# Fabric 版 Aurora Companion 模组技术文档

<cite>
**本文档引用的文件**   
- [AuroraCompanionMod.java](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java)
- [AuroraCompanionClient.java](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java)
- [CompanionBot.java](file://mod/companion/src/client/java/me/aurora/companion/CompanionBot.java)
- [CompanionResults.java](file://mod/companion/src/main/java/me/aurora/companion/CompanionResults.java)
- [CompanionServer.java](file://mod/companion/src/main/java/me/aurora/companion/CompanionServer.java)
- [XiaoqiEntity.java](file://mod/companion/src/main/java/me/aurora/companion/XiaoqiEntity.java)
- [XiaoqiGeoModel.java](file://mod/companion/src/client/java/me/aurora/companion/XiaoqiGeoModel.java)
- [XiaoqiGeoRenderer.java](file://mod/companion/src/client/java/me/aurora/companion/XiaoqiGeoRenderer.java)
- [XiaoqiMeshLayer.java](file://mod/companion/src/client/java/me/aurora/companion/XiaoqiMeshLayer.java)
- [fabric.mod.json](file://mod/companion/src/main/resources/fabric.mod.json)
- [build.gradle](file://mod/companion/build.gradle)
- [gradle.properties](file://mod/companion/gradle.properties)
- [settings.gradle](file://mod/companion/settings.gradle)
- [ai.rs](file://src-tauri/src/ai.rs)
</cite>

## 目录

1. [简介](#简介)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [详细组件分析](#详细组件分析)
6. [依赖关系分析](#依赖关系分析)
7. [构建与发布](#构建与发布)
8. [版本约定与安装流程](#版本约定与安装流程)
9. [性能考虑](#性能考虑)
10. [故障排查指南](#故障排查指南)
11. [总结](#总结)

## 简介

Aurora Companion（“小七”）是 Aurora 启动器配套的 Minecraft 游戏内 AI 伙伴模组。它采用 **Fabric 加载器**，仅运行在客户端侧，通过启动器注入的 JVM 参数获取本地回环服务地址与令牌，进而把玩家的观察事件（聊天、死亡、受伤、维度切换等）以及玩家主动提问发送到启动器侧的 HTTP 服务，由大模型生成回复并回显到游戏聊天框中；同时支持自动收集材料、打怪、合成、放置、冶炼与自主游玩等动作。

模组的设计要点包括：

- **纯客户端模组**：`fabric.mod.json` 中 `environment` 声明为 `client`，服务端无需部署任何代码。
- **启动器驱动**：模组的端口号、认证令牌、玩家名均由启动器以 `-Daurora.ai.*` 系统属性的方式传入。
- **AI 人格**：模组本身没有真正意识，也不会替玩家操作游戏，所有对话能力来源于启动器侧调用 OpenAI 兼容接口。
- **自动安装**：启动器可根据实例的加载器（Fabric / Forge）与 Minecraft 版本号，自动挑选对应 jar 包写入实例 `game/mods/` 目录；升级时会按文件名前缀清理同模组旧包。
- **3D 模型跟随者**：单人在世界内会召唤一个名为“小七”的银铃（GLM 狐娘）实体围绕玩家环绕行走，其外观基于 GeckoLib 的 geo/mesh 资源与自定义网格层渲染。
- **结果回写队列**：`CompanionResults` 作为启动器 ↔ 模组的“执行结果暂存区”，使模型能获知上一次动作是否真的完成，而不是永远停留在“我这就去”。

## 项目结构

Fabric 版 Companion 模组位于 `mod/companion/` 目录，是一个标准的 Loom + Gradle 工程，源码按环境拆分到 `main` 与 `client` 两个 source set。Loom 配置使用 `splitEnvironmentSourceSets()` 开启环境分源，并以 `aurora-companion` 模组名聚合 `sourceSets.main` 与 `sourceSets.client`。

```mermaid
graph TB
    subgraph "mod/companion"
        subgraph src_main["src/main/java"]
            mod["AuroraCompanionMod.java<br/>公共入口 + XiaoqiEntity 类型注册"]
            entity["XiaoqiEntity.java<br/>实体基类 + handleServerAction 指令分发"]
            srv["CompanionServer.java<br/>服务端实体管理 + handleAction"]
            res["res: fabric.mod.json + assets/aurora-companion/"]
        end
        subgraph src_client["src/client/java"]
            client["AuroraCompanionClient.java<br/>注册 / 事件监听 / HTTP / 幽灵回退"]
            bot["CompanionBot.java<br/>collect / fight / craft / auto 执行器"]
            results["CompanionResults.java<br/>结果队列 + 状态发布"]
            model["XiaoqiGeoModel.java<br/>geo / texture / animation 入口"]
            renderer["XiaoqiGeoRenderer.java<br/>GeckoLib 骨骼 + 网格层"]
            layer["XiaoqiMeshLayer.java<br/>mesh 四边形渲染"]
        end
        cfg["build.gradle<br/>gradle.properties<br/>settings.gradle"]
    end

    subgraph "src-tauri (启动器)"
        ai_rs["ai.rs<br/>回环服务 + 模组安装<br/>COMPANION_PACKAGES + prune_legacy_companion_jars"]
        launch_rs["launch.rs<br/>启动管线"]
        lib_rs["lib.rs<br/>Tauri Command 编排"]
    end

    cfg --> mod
    cfg --> client
    cfg --> bot
    cfg --> results
    cfg --> model
    cfg --> renderer
    cfg --> layer
    mod --> entity
    mod --> srv
    client --> srv
    client --> results
    client --> bot
    client --> model
    model --> renderer
    renderer --> layer
    srv --> entity
    ai_rs -.->|"注入 -Daurora.ai.* 参数"| client
    ai_rs -.->|"下载 JAR 到 mods/ + 清旧包"| res
```

**图表来源**
- [AuroraCompanionMod.java:1-37](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java#L1-L37)
- [AuroraCompanionClient.java:1-200](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L1-L200)
- [CompanionResults.java:1-54](file://mod/companion/src/main/java/me/aurora/companion/CompanionResults.java#L1-L54)
- [CompanionServer.java:82-97](file://mod/companion/src/main/java/me/aurora/companion/CompanionServer.java#L82-L97)
- [fabric.mod.json:1-32](file://mod/companion/src/main/resources/fabric.mod.json#L1-L32)
- [build.gradle:1-30](file://mod/companion/build.gradle#L1-L30)
- [ai.rs:1780-2050](file://src-tauri/src/ai.rs#L1780-L2050)

**本节来源**
- [AuroraCompanionMod.java:1-37](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java#L1-L37)
- [fabric.mod.json:1-32](file://mod/companion/src/main/resources/fabric.mod.json#L1-L32)

## 核心组件

### 模组入口 — `AuroraCompanionMod`

该类实现了 Fabric 的 `ModInitializer` 接口，承担**公共入口**职责：注册 `XiaoqiEntity` 实体类型及其属性，并提供常量 `MOD_ID = "aurora-companion"`、`LOGGER` 与 `XIAOQI_ID` 供全模组共享。它的 `onInitialize()` 只负责调用 `FabricDefaultAttributeRegistry.register(XIAOQI, XiaoqiEntity.createAttributes())` 并打印一条日志，真正的客户端驱动全部由 `AuroraCompanionClient` 承担。`XIAOQI` 实体类型为 `MobCategory.MISC`、尺寸 `(0.6F, 1.85F)`、`clientTrackingRange(10)`，且只在客户端世界生成——服务端不可见。

该类的关键设计点：

- 使用固定的 logger 名称 `"aurora-companion"`，便于在控制台输出中过滤。
- `onInitialize()` 体量为常量时间复杂度 O(1)，无 I/O、无网络访问。
- `resourceLocation` 统一使用 `AuroraCompanionMod.MOD_ID` 与 `"xiaoqi"` 拼接，与资源路径保持一致。

**本节来源**
- [AuroraCompanionMod.java:1-37](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java#L1-L37)

### 客户端注册与事件监听 — `AuroraCompanionClient`

这是模组的核心类，实现了 Fabric 的 `ClientModInitializer`，在 `onInitializeClient()` 中完成全部注册工作。

主要功能可分为以下几块：

| 功能 | 说明 |
| --- | --- |
| 系统属性读取 | 从 `-Daurora.ai.port`、`-Daurora.ai.token`、`-Daurora.ai.player` 三个 JVM 参数读取回环端口、令牌与玩家名 |
| 激活判断 | 仅当端口与令牌均非空时才进入活跃状态，否则静默退出并打印“伙伴保持沉默”日志 |
| 连接生命周期 | 注册 `ClientPlayConnectionEvents.JOIN` 与 `DISCONNECT` 事件，维护 `inWorld` 与 `greeted` 状态 |
| 聊天拦截 | 通过 `ClientSendMessageEvents.ALLOW_CHAT` 拦截以 `#ai` 开头的私聊消息，转调 `/chat` 接口 |
| 观察事件采集 | 通过 `ClientReceiveMessageEvents.GAME` 记录系统消息；通过 tick 循环检测死亡、受伤、维度切换 |
| 实体跟随者 | 单人模式下创建一个名为“小七”的 Allay 实体围绕玩家环绕行走，并在断开时回收 |
| 本地 HTTP 通信 | 使用 Java `HttpClient` 向 `http://127.0.0.1:<port>` 发起 `/observe`、`/chat`、`/result`、`/hello` 请求 |
| 渲染器注册 | 通过 `EntityRendererRegistry.register(AuroraCompanionMod.XIAOQI, XiaoqiGeoRenderer::new)` 挂载 GeckoLib 渲染 |
| 任务委派 | 将收集/打怪/合成/自主游玩逻辑交由 `CompanionBot` 在每 tick 推进 |
| 执行结果回写 | 每 60 tick 调用 `flushResults()` 拉取 `CompanionResults.drain()` 并通过 POST `/result` 回传给启动器 |

关键常量定义如下：

| 常量 | 值 | 作用 |
| --- | --- | --- |
| `PREFIX` | `"#ai"` | 私聊指令前缀 |
| `GHOST_ENTITY_ID` | `95270001` | 多人回退幽灵实体的固定 id（仅客户端，避免与真实实体冲突） |
| `OBSERVE_FLUSH_TICKS` | `400` | 约每 20 秒（tick=20）批量刷新一次观察事件 |
| `MAX_BUFFER` | `40` | 事件环形缓冲区最大条目数 |

**本节来源**
- [AuroraCompanionClient.java:1-100](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L1-L100)

### 执行结果回写队列 — `CompanionResults`

这是新版引入的结果通道，用于把“动作执行结果”从模组端写回启动器侧。服务端（AI 线程）只 push，客户端 tick 定期 drain 并 POST 给启动器的 `/result`，启动器把它写成对话里的一条系统消息——这样伙伴下一轮就知道自己到底做成没有，而不是永远以为「我这就去」。

| 成员 | 行为 |
| --- | --- |
| `PENDING` | 静态 `List<String>`，最多保留 `MAX_PENDING = 8` 条最新结果 |
| `latestState` | 最近一次的小七现状快照（模式 + 随身栏），客户端只读，初始为空串 |
| `push(String message)` | 入队，长度截断到 160 字符，超限时丢弃最旧一条 |
| `drain()` | 一次性取出全部并清空当前队列，无新结果返回空列表 |
| `clear()` | 清空队列并重置 `latestState`，在玩家退出世界时由 `AuroraCompanionClient.DISCONNECT` 调用 |
| `publishState(state)` | 由服务端线程发布新的现状字符串 |
| `state()` | 返回当前现状，空串表示还未生成 |

**本节来源**
- [CompanionResults.java:1-54](file://mod/companion/src/main/java/me/aurora/companion/CompanionResults.java#L1-L54)
- [AuroraCompanionClient.java:42-90](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L42-L90)

### 模组元数据 — `fabric.mod.json`

该 JSON 文件定义了模组的身份信息与依赖约束。新增对 GeckoLib 的依赖声明，使其成为模组运行所必需的模块。

| 字段 | 取值 | 含义 |
| --- | --- | --- |
| `schemaVersion` | `1` | 元数据 Schema 版本 |
| `id` | `"aurora-companion"` | Fabric 模组 ID |
| `version` | `"${version}"` | 由 Gradle 占位符替换为实际版本 |
| `name` | `"Aurora Companion"` | 显示名称 |
| `description` | 详见原文 | 中文描述 |
| `authors` | `["SevenZeroMeowTeam"]` | 作者列表 |
| `license` | `"MIT"` | 许可证 |
| `icon` | `assets/aurora-companion/icon.png` | 模组图标资源路径 |
| `environment` | `"client"` | **仅客户端生效** |
| `entrypoints.main` | `me.aurora.companion.AuroraCompanionMod` | 主（公共）入口 |
| `entrypoints.client` | `me.aurora.companion.AuroraCompanionClient` | 客户端初始化入口 |
| `depends.fabricloader` | `">=0.20.0"` | Fabric Loader 最低要求 |
| `depends.fabric-api` | `"*"` | 需要 Fabric API |
| `depends.minecraft` | `"~1.21.1"` | 匹配 1.21.1 系列（含补丁修复） |
| `depends.java` | `">=21"` | 最低 Java 21 |
| `depends.geckolib` | `">=4.8.4"` | 需要 GeckoLib 4.8.4 及以上 |

**本节来源**
- [fabric.mod.json:1-32](file://mod/companion/src/main/resources/fabric.mod.json#L1-L32)

## 架构总览

下图展示了启动器、回环服务与游戏内模组三者的交互关系。**新版本把原先纯转发式的 `action/target/count` 协议升级为“消息播报 + 现状 + 结构化参数”的结构**：模型响应中包含 `params` 对象，`handleAction` 透传到 Java 端后由 `XiaoqiEntity` 的 `handleServerAction(action, target, count, params)` 根据参数内容分发到不同可执行动作；同时每次动作完成后通过 `CompanionResults.push(...)` 与 `flushResults()` 回写结果，形成闭环。

```mermaid
sequenceDiagram
    participant User as "玩家"
    participant Game as "Minecraft 客户端"
    participant Client as "AuroraCompanionClient"
    participant Bot as "CompanionBot"
    participant Srv as "CompanionServer"
    participant Entity as "XiaoqiEntity"
    participant Server as "本地回环服务<br/>127.0.0.1:port"
    participant Launcher as "Aurora 启动器"
    participant Results as "CompanionResults"

    Note over Launcher,Server: 启动阶段：启动器绑定端口、生成令牌
    Launcher->>Server: 绑定 127.0.0.1:0
    Launcher->>Launcher: 随机生成 token
    Launcher->>Game: 附加 -Daurora.ai.port/token/player
    Game-->>Client: 解析 JVM 系统属性
    Client->>Client: active = port 非空 && token 非空

    Note over Client,Server: 游戏阶段：加入世界后发 hello
    Client->>Server: POST /hello {player, singleplayer}
    Server-->>Client: {greeting}
    Client->>Game: 游戏内打出问候语

    Note over Client,Server: 玩家发送 #ai 指令
    User->>Game: 输入 "#ai 你好"
    Game-->>Client: ALLOW_CHAT 回调
    Client->>Server: POST /chat {player, message, state}
    Server-->>Client: {reply, action, target, count, params}
    Client->>Srv: dispatchAction -> handleAction(player, action, target, count, params)
    Srv->>Entity: handleServerAction(player, action, target, count, params)
    Entity->>Entity: 解析 params / fallback 到 target+count
    Entity->>Results: push("xxx 已完成")   （动作执行完）
    Note over Client,Srv: 每 60 tick 回写结果
    Client->>Results: drain()
    Client->>Server: POST /result {player, result}
    Server-->>Launcher: 写入对话系统消息

    Note over Client,Server: 后台持续上报观察事件
    loop 每 OBSERVE_FLUSH_TICKS 次 tick
        Client->>Client: 收集死亡/受伤/维度切换/聊天等事件
        Client->>Server: POST /observe {player, position, health, state, eventsJson}
        Server-->>Client: {remark}
        Client->>Game: 如有 remark 则播报
    end
```

**图表来源**
- [AuroraCompanionClient.java:42-100](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L42-L100)
- [AuroraCompanionClient.java:214-241](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L214-L241)
- [AuroraCompanionClient.java:433-470](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L433-L470)
- [CompanionServer.java:82-97](file://mod/companion/src/main/java/me/aurora/companion/CompanionServer.java#L82-L97)
- [XiaoqiEntity.java:1163-1280](file://mod/companion/src/main/java/me/aurora/companion/XiaoqiEntity.java#L1163-L1280)
- [CompanionResults.java:1-54](file://mod/companion/src/main/java/me/aurora/companion/CompanionResults.java#L1-L54)

## 详细组件分析

### 模组入口类 `AuroraCompanionMod`

该类是最轻量的公共入口，用作模组标识、全局 logger 与实体类型的注册点。其行为符合 `net.fabricmc.api.ModInitializer` 契约。

```mermaid
classDiagram
    class AuroraCompanionMod {
        +String MOD_ID : "aurora-companion"
        +Logger LOGGER
        +ResourceLocation XIAOQI_ID
        +EntityType XiaoqiEntity XIAOQI
        +onInitialize() void
    }
    class ModInitializer {
        <<interface>>
        +onInitialize() void
    }
    AuroraCompanionMod ..|> ModInitializer : "实现"
```

**图表来源**
- [AuroraCompanionMod.java:1-37](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java#L1-L37)

### 客户端类 `AuroraCompanionClient`

该类承载了模组的全部运行时逻辑，包含 HTTP 客户端、事件缓冲、实体管理等成员变量，并把玩家动作委派给 `CompanionBot`。新版增加了结果回写分支。

```mermaid
classDiagram
    class AuroraCompanionClient {
        -GSON : Gson
        -LOGGER : Logger
        -PREFIX : String
        -GHOST_ENTITY_ID : int
        -OBSERVE_FLUSH_TICKS : int
        -MAX_BUFFER : int
        -HTTP : HttpClient
        -static port : String
        -static token : String
        -static playerName : String
        -static active : boolean
        -static inWorld : boolean
        -static awaitingReply : boolean
        -static tickCounter : int
        -static lastHealth : int
        -static lastDimension : String
        -static lookTicks : int
        -static eventBuffer : ArrayDeque~String~
        -static ghost : XiaoqiEntity
        -static ghostWanderTarget : Vec3
        -static ghostWanderCooldown : int
        +onInitializeClient() void
        +onTick(Minecraft) void
        +ask(String) void
        +flushObservations(Minecraft) void
        +flushResults() void
        +post(String, JsonObject) CompletableFuture~JsonObject~
        +say(String) void
        +describePosition(Minecraft) String
        +record(String, String) void
        +companionState(Minecraft) String
        +dispatchAction(String, String, int, JsonObject) void
        +handleGhostAction(String, String, int, JsonObject) void
        -ensureServerCompanion(Minecraft) void
        -stringField(JsonObject, String) String
        -stringParam(JsonObject, String) String
        -intParam(JsonObject, String, int) int
        -objectField(JsonObject, String) JsonObject
        -escape(String) String
        -runOnClient(Runnable) void
        -client() Minecraft
    }
    class ClientModInitializer {
        <<interface>>
        +onInitializeClient() void
    }
    AuroraCompanionClient ..|> ClientModInitializer : "实现"
```

**图表来源**
- [AuroraCompanionClient.java:1-100](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L1-L100)
- [AuroraCompanionClient.java:200-241](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L200-L241)

### 服务端指令中转 — `CompanionServer`

服务端负责保证“每个登录玩家身边都有一只真小七实体”，并把客户端发来的动作进一步委托给实体。最新版增加了一个接受 `params` 的重载：

- `handleAction(ServerPlayer player, String action, String target, int count)` —— 旧版签名，等价于 `handleAction(player, action, target, count, null)`。
- `handleAction(ServerPlayer player, String action, String target, int count, JsonObject params)` —— 接收来自模型的结构化参数，缺省时回退到 legacy 的 `target` / `count`。

两者最终都会走到 `companion.handleServerAction(player, action, target, count, params)`，从而让 Java 端可以消费 `params` 中的关键字段。

**本节来源**
- [CompanionServer.java:82-97](file://mod/companion/src/main/java/me/aurora/companion/CompanionServer.java#L82-L97)

### 指令分发与可执行动作 — `XiaoqiEntity.handleServerAction`

`XiaoqiEntity.handleServerAction(owner, action, target, count, params)` 是新版的“动作总入口”，其核心思路是：**先看 `params` 中是否存在对应字段；不存在才用 legacy 的 `target` / `count` 做兜底**。

新增及扩大的可执行动作清单如下：

| action | 触发条件 | 语义与参数 |
| --- | --- | --- |
| `follow` | 无参数 | 关闭自动模式、重置任务、跟随者设为 `FOLLOW` 模式 |
| `stop` | 无参数 | 关闭自动模式、重置任务、跟随者设为 `STOP` 模式 |
| `come` | 无参数 | 把跟随者传送到玩家身边 |
| `look` | `params.seconds` 或 `count` | 让跟随者面向指定时长（受 1–60 秒限制） |
| `goto` | `params.x/y/z` 或旧版坐标串 `"120, 71, -44"` | 移动到目标坐标，坐标缺失走兜底解析 `parseCoords(raw)` |
| `chest_put` | `params.item` 或 `target`；`params.num` 或 `count` | 从随身栏/背包取出物品放入箱子 |
| `chest_get` | `params.item` 或 `target`；`params.num` 或 `count` | 从箱子取回物品到随身栏 |
| `chest_view` | 无参数 | 查看当前箱子内物品种类与数量，推送状态 |
| `place` | `params.type` 或 `target`；`params.num` 或 `count` | 把方块放在地面上 |
| `smelt` | `params.item` 或 `target`；`params.num` 或 `count` | 烧炼材料 |
| `give` | `params.item` 或 `target`；`params.num` 或 `count` | 把随身物品交给玩家 |
| `discard` | `params.item` 或 `target`；`params.num` 或 `count` | 丢弃随身物品 |
| `say` | `params.message` 或 `target` | 说出提示语 |
| `collect` | `params.kind` 或 `target`；`params.num` 或 `count` | 进入 `COLLECT` 任务，寻找附近可采集方块并按种类挖掘拾取 |
| `fight` | `params.mob` 或 `target`；`count` 限定次数 | 进入 `FIGHT` 任务，寻找敌对生物按攻击冷却挥砍 |
| `craft` | `params.item` 或 `target`；`params.num` 或 `count` | 用客户端配方书摆放 2×2 配方并点击结果槽合成 |
| `auto` | 无参数 | 切换自动游玩模式——自行打怪、砍树挖石、用木板合成木棍/工作台 |

参数读取由三个私有辅助函数提供安全解析：

- `param(params, key)`：返回空串当 `params == null` / 缺少键 / 值为 null。
- `intParam(params, key, fallback, min, max)`：解析并做区间钳制，不合法时用 fallback。
- `numParam(params, key, fallback)`：解析 double，不合法返回 fallback。

对于 `goto`，还会额外用 `parseCoords(legacyTarget)` 解析形如 `"120, 71, -44"` 的旧坐标串。

**本节来源**
- [XiaoqiEntity.java:1155-1280](file://mod/companion/src/main/java/me/aurora/companion/XiaoqiEntity.java#L1155-L1280)
- [XiaoqiEntity.java:1287-1320](file://mod/companion/src/main/java/me/aurora/companion/XiaoqiEntity.java#L1287-L1320)
- [XiaoqiEntity.java:1492-1520](file://mod/companion/src/main/java/me/aurora/companion/XiaoqiEntity.java#L1492-L1520)

### 客户端派发与多人回退 — `dispatchAction` / `handleGhostAction`

`AuroraCompanionClient.dispatchAction(action, target, count, params)` 决定指令落点：

1. 若客户端为单人世界且有服务端实例，则通过 `server.execute()` 调度到服务端，调用 `CompanionServer.handleAction(player, action, target, count, params)`。
2. 否则走 `handleGhostAction(action, target, count, params)`，即多人服务器上的“幽灵回退模式”，只做跟随 / 待命 / 探索 / 看人 / 说话，无法动手。

`handleGhostAction` 中的默认分支会友好提示“在多人服务器里小七只能跟随、探索和陪你聊天，收集物品需要单人世界哦”。

**本节来源**
- [AuroraCompanionClient.java:214-241](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L214-L241)
- [AuroraCompanionClient.java:300-400](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L300-L400)

### AI 设置解析与启动器通信

启动器侧通过 `ensure_server()` 函数负责创建回环 TCP 服务、生成随机令牌，并返回供 JVM 注入的参数列表。每个参数形如 `-Daurora.ai.<key>=<value>`，注意它们必须是**单个字符串元素**，否则会因被 JVM 当作主类名而导致启动失败。

关键流程如下：

1. 检查全局 `RUNTIME` 槽位是否已有存活的服务；若存在则复用同一端口与令牌。
2. 否则绑定 `127.0.0.1:0` 获得随机空闲端口，生成随机 token。
3. 在新线程中启动 accept 循环处理 HTTP 请求。
4. 返回形如 `-Daurora.ai.port=<port>`、`-Daurora.ai.token=<token>`、`-Daurora.ai.player=<player>` 的三个参数。

这些参数保存在 `LaunchContext` 的 `ai_args: Vec<String>` 字段中，并在 `launch.rs` 中通过 `args.extend(ctx.ai_args.iter().cloned())` 追加到游戏进程启动参数。

**本节来源**
- [ai.rs:80-160](file://src-tauri/src/ai.rs#L80-L160)
- [ai.rs:1880-1940](file://src-tauri/src/ai.rs#L1880-L1940)
- [launch.rs:1610-1620](file://src-tauri/src/launch.rs#L1610-L1620)

### 观察者事件结构

模组端将观察事件序列化为一维字符串数组，每项形如 `"类型|详情"`，例如 `"死亡|在 dimension (x,y,z) 倒下了"`。flush 时统一拼装成 JSON 数组对象 `{"type": "...", "detail": "..."}` 序列化为字符串后作为 `eventsJson` 字段发送。为防止反引号与双引号污染 JSON，`escape()` 会对 `\` 与 `"` 做转义。

观察请求中还新增了 `state` 字段，内容为 `companionState(client)`：单人时直接取 `CompanionResults.state()`，空串时会报告“小七还没生成（刚进世界），状态未知”；多人时给出幽灵模式的说明文字。

**本节来源**
- [AuroraCompanionClient.java:201-213](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L201-L213)
- [AuroraCompanionClient.java:300-350](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L300-L350)

### 结果回写通道 — `flushResults`

`flushResults()` 是结果闭环的关键：

1. 若未激活则直接返回。
2. 调用 `CompanionResults.drain()` 取出本次所有结果并清空队列。
3. 若结果为空直接返回，避免多余的 HTTP 请求。
4. 把所有结果用中文分号 `；` 连接成一个长串，作为 `body.result` 通过 `POST /result` 发送。

`CompanionResults` 内部有上限保护 `MAX_PENDING = 8`，超出时丢弃最旧一项，配合每秒一次的 flush（`tickCounter % 60 == 0`），既防止刷屏又保证模型尽快收到反馈。

**本节来源**
- [AuroraCompanionClient.java:370-390](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L370-L390)
- [CompanionResults.java:1-54](file://mod/companion/src/main/java/me/aurora/companion/CompanionResults.java#L1-L54)

### 模型响应解析与向后兼容

`/chat` 响应中新加入了 `params` 字段，而旧的 `action/target/count` 字段仍然保留以保持兼容：

- `ask()` 中依次读取 `reply`、`action`、`target`、`count`，再通过 `objectField(reply, "params")` 拿到结构化参数。
- 只有 `!action.isEmpty() && !"none".equalsIgnoreCase(action)` 时才进入 `dispatchAction`。
- `objectField` 在 `params` 字段缺失、非对象时为 `null`；随后 `handleAction(player, action, target, count, null)` 的 `params` 为 null，Java 端的 `param(params, key)` / `intParam(params, ...)` / `numParam(params, ...)` 会自动走 `target` / `count` 兜底路径。

因此这条链路对两类旧版启动器都是安全的：**旧包不含 `params` → Java 端退回 `target+count`；新包带 `params` → Java 端优先取 `params` 中的关键字段**。

**本节来源**
- [AuroraCompanionClient.java:433-470](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L433-L470)
- [AuroraCompanionClient.java:500-545](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L500-L545)

### 实体跟随者与模型渲染

在单人游戏中，模组会在进入世界时创建一个名为“§d小七”的 `XiaoqiEntity` 实体，为其设置 `ID = COMPANION_ENTITY_ID`、模式 `FOLLOW`、并添加到当前世界；之后每次 tick 根据玩家朝向计算锚点坐标，使其实体始终绕玩家旋转移动，并根据玩家视线方向调整实体朝向。

实体外观由三个新类协同完成：

- `XiaoqiGeoModel`：扩展 `GeoModel<XiaoqiEntity>`，提供三项资源位置——`geo/silver_bell.geo.json`（几何）、`textures/entity/silver_bell.png`（纹理）、`animations/silver_bell.animation.json`（动画），并将 `getRenderType()` 固定为 `RenderType.entityCutoutNoCull(texture)`。
- `XiaoqiGeoRenderer`：继承 `GeoEntityRenderer<XiaoqiEntity>`，在构造时传入上述模型，设置阴影半径 `shadowRadius = 0.5F`，并注册 `XiaoqiMeshLayer` 作为附加渲染层。
- `XiaoqiMeshLayer`：扩展 `GeoRenderLayer<XiaoqiEntity>`，加载 `mesh/silver_bell_mesh.json` 中按骨骼分组的四边形网格，按纹理索引选取两张贴图（原版贴图和网格贴图），逐面调用 `consumer.addVertex(...).setNormal(...)` 绘制出脸颊、眼片、裙侧垂链、迷你蓝鲸等 mesh 元素。网格数据缺失或读取异常时以 warn 级别记录日志并使用空数据兜底。

渲染链路为：`AuroraCompanionClient.onInitializeClient()` → `EntityRendererRegistry.register(AuroraCompanionMod.XIAOQI, XiaoqiGeoRenderer::new)` → `XiaoqiGeoRenderer` → `XiaoqiGeoModel` → `XiaoqiMeshLayer.renderForBone(...)`。

**本节来源**
- [AuroraCompanionClient.java:42-52](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L42-L52)
- [AuroraCompanionClient.java:236-300](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L236-L300)
- [XiaoqiGeoModel.java:1-40](file://mod/companion/src/client/java/me/aurora/companion/XiaoqiGeoModel.java#L1-L40)
- [XiaoqiGeoRenderer.java:1-17](file://mod/companion/src/client/java/me/aurora/companion/XiaoqiGeoRenderer.java#L1-L17)
- [XiaoqiMeshLayer.java:1-111](file://mod/companion/src/client/java/me/aurora/companion/XiaoqiMeshLayer.java#L1-L111)

### 自动化行为执行器 — `CompanionBot`

`CompanionBot` 是新版引入的“帮忙干活”执行器，负责真实地操作本地玩家的客户端输入与数据包。它接收来自启动器 Rust 侧对玩家话语解析后的结果（`/chat` 响应里的 `action/target/count`），并维护四种状态的内部任务机：

| action | 行为 |
| --- | --- |
| `follow` | 关闭自动模式、重置任务、跟随者设为 `FOLLOW` 模式 |
| `stop` | 关闭自动模式、重置任务、跟随者设为 `STOP` 模式 |
| `come` | 把跟随者传送到玩家身边 |
| `look` | 让跟随者面向玩家指定时长 |
| `collect` | 进入 `COLLECT` 任务，寻找附近可采集方块（木头默认归类为 `log`），走向方块后用玩家自身挖掘流程挖取并拾取掉落物 |
| `fight` | 进入 `FIGHT` 任务，寻找附近敌对生物并按攻击冷却挥砍 |
| `craft` | 进入 `CRAFT` 任务，用客户端配方书摆放 2×2 配方并点击结果槽合成，无需打开背包界面 |
| `auto` | 切换自动游玩模式——自行打怪、砍树挖石、用木板合成木棍/工作台；首次进入时给予 10 tick 冷却 |

状态机通过 `task` 枚举（`NONE` / `COLLECT` / `FIGHT` / `CRAFT`）与 `tick(Minecraft)` 方法推进，每项任务设有 `TASK_TIMEOUT_TICKS = 20 * 45` tick 的超时保护，超时后输出提示并结束任务。此外还维护 `stuckCheckPos`、`stuckTicks`、`moveCheckTicks`、`jumpTicks` 等用于防卡死和位移校验的状态字段。

**本节来源**
- [CompanionBot.java:1-80](file://mod/companion/src/client/java/me/aurora/companion/CompanionBot.java#L1-L80)
- [CompanionBot.java:100-200](file://mod/companion/src/client/java/me/aurora/companion/CompanionBot.java#L100-L200)

## 依赖关系分析

```mermaid
graph TB
    fabric_mod_json["fabric.mod.json<br/>depends 声明"] --> minecraft["minecraft ~1.21.1"]
    fabric_mod_json --> fabric_loader["fabric-loader >=0.20.0"]
    fabric_mod_json --> fabric_api["fabric-api *"]
    fabric_mod_json --> java["java >=21"]
    fabric_mod_json --> geckolib_dep["geckolib >=4.8.4"]

    build_gradle["build.gradle"] --> lomo_plugin["fabric-loom-remap"]
    build_gradle --> mc_dep["com.mojang:minecraft:${minecraft_version}"]
    build_gradle --> loader_dep["net.fabricmc:fabric-loader:${loader_version}"]
    build_gradle --> api_dep["fabric-api:${fabric_api_version}"]
    build_gradle --> geckolib_impl["software.bernie.geckolib:<br/>geckolib-fabric-1.21.1:${geckolib_version}"]

    gradle_props["gradle.properties"] --> mc_ver["minecraft_version=1.21.1"]
    gradle_props --> loader_ver["loader_version=0.20.1"]
    gradle_props --> loom_ver["loom_version=1.19-SNAPSHOT"]
    gradle_props --> api_ver["fabric_api_version=0.116.17+1.21.1"]
    gradle_props --> geckolib_ver["geckolib_version=4.8.4"]
    gradle_props --> jdk_ver["Java 21"]

    ai_rs["ai.rs"] --> companion_pkg["CompanionPackage[] 版本映射表<br/>prune_legacy_companion_jars<br/>companion_jar_stem"]
```

**图表来源**
- [fabric.mod.json:1-32](file://mod/companion/src/main/resources/fabric.mod.json#L1-L32)
- [build.gradle:1-52](file://mod/companion/build.gradle#L1-L52)
- [gradle.properties:1-19](file://mod/companion/gradle.properties#L1-L19)
- [ai.rs:1780-2050](file://src-tauri/src/ai.rs#L1780-L2050)

**本节来源**
- [fabric.mod.json:1-32](file://mod/companion/src/main/resources/fabric.mod.json#L1-L32)
- [build.gradle:1-52](file://mod/companion/build.gradle#L1-L52)
- [gradle.properties:1-19](file://mod/companion/gradle.properties#L1-L19)

## 构建与发布

### 构建方式

模组使用 Gradle + Fabric Loom 插件构建，产物为可直装进 `mods/` 目录的普通 Jar 包。

常用命令：

```
./gradlew build          # 编译 + 测试（Windows 用 gradlew.bat）
./gradlew build -Pproject.version=1.0.3   # 指定版本号
```

`processResources` 任务会把 `fabric.mod.json` 中的 `${version}` 占位符替换为 `project.version`。同时 `tasks.withType(JavaCompile).configureEach { it.options.release = 21 }` 强制使用 Java 21 目标字节码，`withSourcesJar()` 确保生成源码包。

依赖方面，除 Minecraft、Fabric Loader、Fabric API 外，新增 GeckoLib 4（银铃 3D 模型与动画）依赖，声明于 `dependencies` 块并通过 `include` 把已映射为 intermediary 的 jar 打入 JiJ，让玩家无需单独安装 GeckoLib。仓库源使用 Cloudsmith 上的 `https://dl.cloudsmith.io/public/geckolib3/geckolib/maven/`。

**本节来源**
- [build.gradle:1-52](file://mod/companion/build.gradle#L1-L52)

### 版本与属性

| 配置文件 | 键 | 值 | 说明 |
| --- | --- | --- | --- |
| `gradle.properties` | `minecraft_version` | `1.21.1` | Minecraft 版本号 |
| `gradle.properties` | `loader_version` | `0.20.1` | Fabric Loader 版本 |
| `gradle.properties` | `loom_version` | `1.19-SNAPSHOT` | Loom 插件版本 |
| `gradle.properties` | `fabric_api_version` | `0.116.17+1.21.1` | Fabric API 版本 |
| `gradle.properties` | `version` | `1.0.3` | 模组版本 |
| `gradle.properties` | `group` | `me.aurora` | Maven Group ID |
| `gradle.properties` | `archives_base_name` | `aurora-companion` | 输出 jar 文件名前缀 |
| `gradle.properties` | `geckolib_version` | `4.8.4` | GeckoLib 版本 |

**本节来源**
- [gradle.properties:1-19](file://mod/companion/gradle.properties#L1-L19)

### 典型 `fabric.mod.json` 配置样例

以下为一个最小可用的 Fabric 模组元数据片段（展示必需字段与依赖段写法，具体数值需与 `gradle.properties` 对齐）：

- `id`：模组唯一标识，建议以小写字母、连字符组成。
- `version`：由 Gradle 在资源处理阶段填充，保持 `${version}` 形式。
- `environment`：设为 `client`，避免服务端误加载。
- `entrypoints.main` / `entrypoints.client`：分别指向 `ModInitializer` 与 `ClientModInitializer` 的实现类。
- `depends.minecraft`：使用波浪号语法 `~X.Y.Z` 表示匹配主版本 + 次要版本下的补丁升级，避免跨主版本冲突。
- `depends.geckolib`：声明所需的最小 GeckoLib 版本，与 `gradle.properties` 中的 `geckolib_version` 保持一致。

**本节来源**
- [fabric.mod.json:1-32](file://mod/companion/src/main/resources/fabric.mod.json#L1-L32)

## 版本约定与安装流程

### 发行包映射表 `COMPANION_PACKAGES`

启动器侧在 `ai.rs` 中维护一个 `COMPANION_PACKAGES` 数组，每条 `CompanionPackage` 记录包含加载器类型、MC 版本前缀、下载地址、SHA-256 校验值与落盘文件名，以及一段人类可读的 `note`。目前共有三条条目，按“版本前缀更长者优先”的顺序书写，防止 `1.21.4` 这种同时以 `"1.21"` 开头的包被通用前缀抢先命中：

| loader | version_prefix | url | sha256 | filename | note |
| --- | --- | --- | --- | --- | --- |
| `fabric` | `1.21.4` | github …/v0.7.5.3/xiaoqi-companion-1.0.3.jar | ae80cd3…ffcc82a | xiaoqi-companion-1.0.3.jar | Fabric 1.21.4 |
| `fabric` | `1.21` | github …/v0.7.5.3/aurora-companion-1.0.3.jar | 4578895…cf6bf97 | aurora-companion-1.0.3.jar | Fabric 1.21.1 |
| `forge` | `1.20.1` | github …/v0.7.5.3/aurora-companion-forge-1.20.1-1.0.3.jar | 707f11f…f6f6244 | aurora-companion-forge-1.20.1-1.0.3.jar | Forge 1.20.1 |

这三条均自 v0.7.5.3 起生效（此前为 v0.7.4.7/1.0.2），SHA-256 对应本地构建出的正式发布产物，单元测试要求每条记录的 `sha256` 长度为 64 位十六进制。

选择逻辑由 `pick_companion_package(loader, minecraft_version)` 实现：遍历 `COMPANION_PACKAGES`，仅当 `loader` 完全相等且 MC 版本以 `version_prefix` 开头（`starts_with`）时视为命中。由此衍生出两条边界规则：

- Forge 子版本（如 `1.20.1-47.4.28`）也能命中 `1.20.1` 前缀。
- `forge + 1.21.1`、`fabric + 1.20.1`、`neoforge + 1.20.1` 均返回 `None`，向上抛出一条“AI 伙伴当前适配 X，当前实例是 Y Z”的提示信息，列举出全部 `note` 供用户参考。

**本节来源**
- [ai.rs:1780-1845](file://src-tauri/src/ai.rs#L1780-L1845)

### 下载与校验流水线

`install_companion(app, instance_id)` 是对外暴露的安装函数，整体流程如下：

1. 通过 `read_instances()` 查实例，找不到返回 `实例不存在`。
2. 用 `pick_companion_package` 挑选包，找不到返回上一条“当前适配 X，当前实例是 Y Z”错误。
3. 解析 URL，非法时返回 `下载地址无效`。
4. 校验协议必须为 HTTPS，host 仅限 `github.com` 或 `objects.githubusercontent.com`，其余返回 `AI 伙伴下载地址不受信任`。
5. 通过 `crate::http_client(app)` 发起 GET，超时 120 秒，失败返回 `下载 AI 伙伴模组失败：{err}`。
6. HTTP 状态非成功返回 `下载 AI 伙伴模组返回 HTTP {code}`。
7. 读取 body 为 `bytes`；长度超过 `COMPANION_MAX_BYTES = 4 MiB` 返回 `AI 伙伴模组体积异常`。
8. 长度小于 4 字节或前两个字节不是 ZIP 魔数 `PK`，返回 `AI 伙伴模组不是有效的 JAR`。
9. 计算 SHA-256 并与预置值比较，不一致返回 `AI 伙伴模组 SHA-256 校验失败，已中止`。
10. 创建 `<instance_dir>/mods`（父目录不存在则递归建目录）。
11. **调用 `prune_legacy_companion_jars(&mods_dir, package.filename)`，删除同名同 mod 的旧包**（详见下文）。
12. 用原子写入 `write_atomic(&target, &bytes)` 覆盖落盘文件。
13. 组装返回消息：若 `removed` 非空，则在末尾追加 `，已移除旧包 A、B` 字样，整体格式为：

   ```
   已安装 AI 伙伴（{note}）到 {target_path}；启动游戏后它会自动出现[，已移除旧包 xxx]
   ```

```mermaid
flowchart TD
    Start(["install_companion(instance_id)"]) --> Find["read_instances() 查找实例"]
    Find --> Found{"找到实例?"}
    Found -->|否| ErrInstance["报错: 实例不存在"]
    Found -->|是| Pick["pick_companion_package(loader, mc_version)"]
    Pick --> PickOk{"命中可用包?"}
    PickOk -->|否| ErrPick["报错: 当前适配 X, 实例是 Y Z"]
    PickOk -->|是| UrlParse["解析 URL"]
    UrlParse --> UrlOk{"URL 合法?"}
    UrlOk -->|否| ErrUrl["报错: 下载地址不受信任"]
    UrlOk -->|是| Download["HTTP GET 超时 120s"]
    Download --> Status{"HTTP 成功?"}
    Status -->|否| ErrHttp["报错: HTTP 状态码"]
    Status -->|是| Size{"体积 <= 4MB ?"}
    Size -->|否| ErrSize["报错: 模组体积异常"]
    Size -->|是| Magic{"头部为 PK ?"}
    Magic -->|否| ErrJar["报错: 不是有效 JAR"]
    Magic -->|是| Sha{"SHA-256 匹配?"}
    Sha -->|否| ErrSha["报错: SHA-256 校验失败"]
    Sha -->|是| CreateDir["mkdir <instance>/mods"]
    CreateDir --> Prune["prune_legacy_companion_jars<br/>按 stem 前缀删旧包"]
    Prune --> Write["原子写入 filename"]
    Write --> Done(["返回安装结果<br/>附带已移除旧包列表"])
    ErrInstance --> End(["结束"])
    ErrPick --> End
    ErrUrl --> End
    ErrHttp --> End
    ErrSize --> End
    ErrJar --> End
    ErrSha --> End
    Done --> End
```

**图表来源**
- [ai.rs:1880-2050](file://src-tauri/src/ai.rs#L1880-L2050)

### 旧包清理机制 `prune_legacy_companion_jars` 与 `companion_jar_stem`

同一个 mod id 的 jar 在 `mods/` 里出现两份时，Fabric/Forge 会直接拒绝启动；而升级包换了文件名（例如从 `aurora-companion-1.0.2.jar` 变为 `aurora-companion-1.0.3.jar`）时，原文件不会被覆盖。因此安装前需要先清除“旧的同门包”，再写入新包。

**`companion_jar_stem(filename)`** 负责提取“模组身份前缀”：先去掉尾部 `.jar`，再用 `rsplit_once('-')` 做一次分割——

- `aurora-companion-1.0.3.jar` → `aurora-companion-`
- `aurora-companion-forge-1.20.1-1.0.3.jar` → `aurora-companion-forge-1.20.1-`

若文件名不带 `-`，则整体加 `-` 作为兜底。这个 stem 就是“属于本模组的所有 jar 名前缀”。

**`prune_legacy_companion_jars(mods_dir, filename)`** 的判定规则非常严格，目的是**绝不误删其他模组**：

1. 先用 `fs::read_dir` 列出目录；**目录不存在或不存在的错误直接 `return Ok(Vec::new())`**，不做任何报错——这保证了“目录缺失不会中断整个安装流程”。
2. 逐个取文件名 `name`，跳过无法转为 string 的条目。
3. 立即短路排除三类情况：
   - `name == filename`（正在安装的目标文件本身）；
   - 不以 `.jar` 结尾的文件（`.disabled` 后缀一律保留）；
   - 不以 `stem` 开头的文件（其他模组的一律保留）。
4. 取 `name[stem.len() .. name.len()-4]` 得到“前缀之后的剩余部分”，并额外校验两段：

   - 剩余部分的第一个字符**必须是 ASCII 数字**；
   - 剩余部分的所有字符**都必须只包含 ASCII 数字或 `.`**。

   这一步专门用来区分 `aurora-companion-forge-1.20.1-1.0.2.jar` 这类“同源但另一平台”的包名：它们的剩余部分以 `f`（来自 `forge`）开头，不满足“以数字开头”，因此**不会被 Fabric 包的升级误删**。同理，`xiaoqi-companion-1.0.3.jar` 也不影响 `aurora-companion-*` 家族的清理。
5. 对符合条件的旧 jar 执行 `fs::remove_file`；若删除失败则 `Err` 并携带 `{name} 移除旧版 AI 伙伴模组 失败：{e}` 信息。
6. 无论成功与否，都把已删除的名字记录进 `removed`，最后返回该列表。

单元测试 `companion_upgrade_removes_only_its_own_old_jar` 覆盖了完整断言：

| 输入文件名 | 应被删除？ | 原因 |
| --- | --- | --- |
| `aurora-companion-1.0.2.jar` | ✅ | stem=`aurora-companion-`，剩余 `1.0.2` 全是 ASCII 数字 |
| `aurora-companion-1.0.1.jar` | ✅ | 同上 |
| `aurora-companion-1.0.3.jar` | ❌ | `== filename`，目标文件 |
| `aurora-companion-1.0.0.jar.disabled` | ❌ | 不是 `.jar` 后缀 |
| `aurora-companion-forge-1.20.1-1.0.2.jar` | ❌ | 同模组不同平台，剩余部分 `1.0.2` 前的 `forge` 不是数字 |
| `geckolib-fabric-1.21-4.8.4.jar` | ❌ | 不以 `aurora-companion-` 开头，属第三方模组 |
| 目录不存在 | `Ok([])` | 静默返回，安装继续 |

安装成功后，`installed` 返回值会用中文顿号把 `removed` 拼接成 `已移除旧包 A、B`，拼接到提示文案尾部，让用户知道自己从哪里看到了哪些旧版本被清理。

**本节来源**
- [ai.rs:1844-1892](file://src-tauri/src/ai.rs#L1844-L1892)
- [ai.rs:1170-1218](file://src-tauri/src/ai.rs#L1170-L1218)

### 版本号约定

| 规则 | 说明 |
| --- | --- |
| Fabric 包 | 命名格式 `aurora-companion-<jar_version>.jar` |
| Forge 包 | 命名格式 `aurora-companion-forge-<mc_version>-<jar_version>.jar` |
| MC 版本匹配 | 使用 `starts_with(version_prefix)`，因此 `1.21.1`、`1.21.x-y` 均可命中 `1.21` 前缀 |
| 专用包优先 | `1.21.4` 写在 `1.21` 之前，避免被通用前缀抢走 |
| 缺失情况 | Forge 1.21.1、Fabric 1.20.1、Neoforge 1.20.1 均返回 `None`，提示用户当前未适配 |

相关单元测试覆盖了上述边界场景，包括 Forge 子版本（`1.20.1-47.4.28`）也应命中。

**本节来源**
- [ai.rs:530-600](file://src-tauri/src/ai.rs#L530-L600)
- [ai.rs:139-160](file://src-tauri/src/ai.rs#L139-L160)

### 兼容性说明

| 对比项 | 旧协议 | 新协议（本次改动） |
| --- | --- | --- |
| 动作参数 | 仅靠 `action` / `target` / `count` | `params` 对象为主，`target` / `count` 做兼容兜底 |
| 结果反馈 | 无 | `CompanionResults.push(...)` → `flushResults()` → `POST /result` |
| 新增动作 | `follow` / `come` / `stop` / `look` / `collect` / `fight` / `craft` / `auto` | 在上述基础上新增 `goto`、`chest_put` / `chest_get` / `chest_view`、`place`、`smelt`、`give`、`discard` 等 |
| 向下兼容 | 不适用 | Java 端 `param()` / `intParam()` / `numParam()` 对 `params == null` 静默降级，`objectField(reply, "params")` 字段缺失时返回 `null` |
| 安装行为 | 直接覆盖同名 jar | 先按 stem 前缀删除旧包（仅当剩余版本号以 ASCII 数字开头），再原子写入 |
| 返回结果 | 仅返回安装路径 | 额外附带 `，已移除旧包 A、B` 字样 |
| 目录缺失 | 未覆盖 | `prune_legacy_companion_jars` 返回空结果，不让安装失败 |

客户端在接收到模型响应时需要做“字段是否存在”的判断：如果 `params` 字段缺失，就走旧版 `target` / `count` 分支；如果存在则以 `params` 中的 `kind` / `mob` / `item` / `message` / `num` / `seconds` / `radius` / `x` / `y` / `z` 等键为准，`target` / `count` 仅作为 fallback。这一判断在 Java 端的 `param(params, key)`、`intParam(params, key, fallback, min, max)` 和 `numParam(params, key, fallback)` 三处集中完成，不需要修改调用点。

## 性能考虑

- **事件批量化**：观察事件不会逐条上报，而是累积在一个 `ArrayDeque` 中（最多 40 条），每 `OBSERVE_FLUSH_TICKS`（400 tick ≈ 20 秒）打包一次。这大幅降低了网络请求频率，避免对服务器与启动器造成压力。
- **异步网络**：所有 HTTP 调用通过 `HttpClient.sendAsync` 异步发起，并用 `CompletableFuture` 链式处理回调，不阻塞游戏主线程的 tick。
- **线程安全**：事件缓冲区使用 `synchronized` 保护，保证并发写入安全。
- **心跳冷却**：启动器侧设置了 `REMARK_COOLDOWN = 240` 秒，防止伙伴频繁插话；内存事件上限 `MEMORY_EVENT_CAP = 60`，避免无限增长。
- **资源释放**：断开世界时通过 `removeGhost()` 调用 `follower.discard()` 移除跟随实体，避免内存泄漏；同时 `CompanionResults.clear()` 清空结果队列。
- **请求限长**：启动器侧接受的消息体最大为 256 KB，模组端记录消息最长取 120 个字符，双方共同限制 payload 大小。
- **网格数据缓存**：`XiaoqiMeshLayer.meshData()` 将解析后的网格数据缓存在静态字段中，只在第一次渲染时读取 `mesh/silver_bell_mesh.json`，后续直接复用。
- **任务超时**：`CompanionBot` 的任务最长持续 `TASK_TIMEOUT_TICKS = 20 * 45` tick，超时后自动结束，避免长时间占用 tick。
- **结果队列上限**：`CompanionResults.MAX_PENDING = 8` 防止刷屏，超长消息截断到 160 字符。

## 故障排查指南

### 常见安装失败原因

| 现象 | 可能原因 | 排查方法 |
| --- | --- | --- |
| 启动时报错 “找不到或无法加载主类 8123” | JVM 参数被拆成了两个元素，端口被当作主类名 | 检查 `jvm_args()` 返回的是单个 `-Dkey=value` 字符串 |
| 模组未生效，控制台仅输出 “Aurora AI 未由启动器注入” | 缺少 `-Daurora.ai.port` 或 `-Daurora.ai.token` | 确认 `ai_enabled` 为真，且 `ensure_server()` 调用成功 |
| 加载器不支持 | 实例的 loader 与 MC 版本不在 `COMPANION_PACKAGES` 中 | 查看错误信息中“AI 伙伴当前适配 X，当前实例是 Y Z” |
| 下载失败 | 非 HTTPS 或 host 不被信任 | 检查 URL scheme 与 host 是否在白名单 |
| JAR 校验失败 | 文件大小超限 / 头部非 ZIP / SHA-256 不匹配 | 确认网络稳定、源站文件未被篡改 |
| Minecraft 版本不匹配 | `depends.minecraft` 为 `~1.21.1`，低/高主版本不兼容 | 使用 1.21.1 系列实例 |
| Fabric 加载器缺失 | `depends.fabricloader >=0.20.0` 不满足 | 升级到新版 Fabric Loader |
| Java 版本过低 | `depends.java >=21` 不满足 | 使用 Java 21 及以上 |
| GeckoLib 缺失或版本过低 | `depends.geckolib >=4.8.4` 不满足 | 确保随 JAR 一起安装的 GeckoLib 满足最小版本（模组已 include 4.8.4） |
| 模型响应中的动作不生效 | 新协议缺少 `params` 时走了旧 `target` / `count` 分支，但 `target` 为空 | 检查模型输出的 `action` 是否有对应的 `target` 或 `params.xxx` 值 |
| 动作完成看不到反馈 | `CompanionResults.push` 被调用但结果未 flush | 检查是否处于 `active` 状态且 `tickCounter % 60 == 0` 周期未到 |
| 升级后 `mods/` 仍有旧包残留 | 旧包名不以 `.jar` 结尾，或以 `forge` 等非数字开头，被 `prune_legacy_companion_jars` 刻意保留 | 属预期行为；`.disabled` 与跨平台包（Forge）不应被 Fabric 包升级误删 |
| 安装报“移出旧版 AI 伙伴模组 xxx 失败” | 目标 jar 被其他进程锁定 | 先退出游戏或杀毒软件扫描后重试 |
| 目录不存在时安装报错 | 现已修复 | `prune_legacy_companion_jars` 对缺失目录直接返回空列表，不再失败 |

### 日志与定位

- **模组侧日志**：通过固定 logger 名称 `aurora-companion` 输出，可在控制台快速过滤。例如“模组已加载”“伙伴保持沉默”“请求失败”等。
- **模型资源日志**：若 `mesh/silver_bell_mesh.json` 缺失或读取失败，会通过 `AuroraCompanionMod.LOGGER.warn` 打印“小七网格数据缺失：...”或“小七网格数据读取失败：...”，并降级为空白网格。
- **启动器侧日志**：通过 Tauri `ai-log` 事件推送 `[AI] 伙伴服务已就绪：127.0.0.1:<port>`；服务启动失败则通过 `game-log` 事件推送错误。
- **失败兜底**：HTTP 请求异常时，`post()` 会记录 warn 级别日志并返回空 `JsonObject`，模组端据此显示“联系不上思绪：检查启动器 AI 设置”，而不是崩溃。
- **动作诊断**：若某 action（如 `goto` / `chest_view`）不执行，先确认 `action` 是否为空且不为 `"none"`；其次确认 `params` 中的对应键是否存在；最后确认 `target` / `count` 是否为空——Java 端的 `param` / `intParam` / `numParam` 在三者皆空时会落到空串 / 默认值，从而出现“看起来没动”的现象。

**本节来源**
- [AuroraCompanionClient.java:76-90](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L76-L90)
- [AuroraCompanionClient.java:236-300](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L236-L300)
- [AuroraCompanionClient.java:370-390](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L370-L390)
- [XiaoqiMeshLayer.java:85-110](file://mod/companion/src/client/java/me/aurora/companion/XiaoqiMeshLayer.java#L85-L110)
- [XiaoqiEntity.java:1287-1320](file://mod/companion/src/main/java/me/aurora/companion/XiaoqiEntity.java#L1287-L1320)
- [ai.rs:80-160](file://src-tauri/src/ai.rs#L80-L160)

## 总结

Fabric 版 Aurora Companion 模组遵循“最小化模组、最大化启动器”的设计理念：模组自身只做轻量级的客户端观察与本地 HTTP 通信，所有大模型能力与安全凭据都集中在启动器侧。这一分工带来若干好处：

- **零服务端成本**：模组声明 `environment=client`，无需搭建任何服务端代码。
- **高可扩展性**：新增 MC 版本只需在 `COMPANION_PACKAGES` 中添加映射项即可（版本前缀更长者优先匹配）。
- **强安全保障**：JAR 包通过 HTTPS + 魔数头 + SHA-256 三重校验，禁止不可信主机；下载体积限制在 4 MiB。
- **良好的容错**：模组与服务端任一环节异常都不会导致游戏崩溃，均以友好的聊天提示反馈；安装期 `prune_legacy_companion_jars` 对缺失 `mods/` 目录静默放行。
- **干净的升级体验**：按 stem 前缀 + “剩余版本号以 ASCII 数字开头”的两级判定，精准清理旧包、保留 `.disabled` 与其他模组；成功时返回列表告知用户。
- **完整模型生态**：借助 GeckoLib 4.8.4 与自实现的 mesh 层，小七拥有独立的 geo/texture/animation 资源与额外网格元素渲染。
- **结果闭环**：`CompanionResults` 提供了“动作执行结果”回写通道，使模型能够感知动作是否真正实现，不再停留在假设态。

开发者在扩展时需注意：修改 AI 交互逻辑应优先改动 `ai.rs`；新增可执行动作则在 `XiaoqiEntity.handleServerAction` 中补充 `case` 分支，并在 `handleGhostAction` 的多人回退分支中加入友好提示。同时要确保 `fabric.mod.json` 的依赖约束（特别是 `geckolib` 版本）与 `gradle.properties` 的版本保持一致；若发布新 MC 版本，务必同步更新 `COMPANION_PACKAGES` 中 `version_prefix` 的顺序（专用前缀在前）与 `sha256`（64 位十六进制，由构建脚本填入真实值）。新增客户端资源需在 `resources/assets/aurora-companion/` 下放置对应的 geo、mesh、texture 与 animation 文件，并在 `XiaoqiGeoModel` 与 `XiaoqiMeshLayer` 中以 `AuroraCompanionMod.MOD_ID` 作为命名空间引用。

[本小节为总结性内容，不涉及具体文件分析，故不列出章节来源]