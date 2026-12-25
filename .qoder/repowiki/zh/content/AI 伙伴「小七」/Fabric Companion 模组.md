# Fabric 版 Aurora Companion 模组技术文档

<cite>
**本文档引用的文件**   
- [AuroraCompanionMod.java](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java)
- [AuroraCompanionClient.java](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java)
- [CompanionBot.java](file://mod/companion/src/client/java/me/aurora/companion/CompanionBot.java)
- [XiaoqiGeoModel.java](file://mod/companion/src/client/java/me/aurora/companion/XiaoqiGeoModel.java)
- [XiaoqiGeoRenderer.java](file://mod/companion/src/client/java/me/aurora/companion/XiaoqiGeoRenderer.java)
- [XiaoqiMeshLayer.java](file://mod/companion/src/client/java/me/aurora/companion/XiaoqiMeshLayer.java)
- [fabric.mod.json](file://mod/companion/src/main/resources/fabric.mod.json)
- [build.gradle](file://mod/companion/build.gradle)
- [gradle.properties](file://mod/companion/gradle.properties)
- [settings.gradle](file://mod/companion/settings.gradle)
- [ai.rs](file://src-tauri/src/ai.rs)
- [launch.rs](file://src-tauri/src/launch.rs)
- [lib.rs](file://src-tauri/src/lib.rs)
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

Aurora Companion（“小七”）是 Aurora 启动器配套的 Minecraft 游戏内 AI 伙伴模组。它采用 **Fabric 加载器**，仅运行在客户端侧，通过启动器注入的 JVM 参数获取本地回环服务地址与令牌，进而把玩家的观察事件（聊天、死亡、受伤、维度切换等）以及玩家主动提问发送到启动器侧的 HTTP 服务，由大模型生成回复并回显到游戏聊天框中；同时支持自动收集材料、打怪、合成与自主游玩等动作。

模组的设计要点包括：

- **纯客户端模组**：`fabric.mod.json` 中 `environment` 声明为 `client`，服务端无需部署任何代码。
- **启动器驱动**：模组的端口号、认证令牌、玩家名均由启动器以 `-Daurora.ai.*` 系统属性的方式传入。
- **AI 人格**：模组本身没有真正意识，也不会替玩家操作游戏，所有对话能力来源于启动器侧调用 OpenAI 兼容接口。
- **自动安装**：启动器可根据实例的加载器（Fabric / Forge）与 Minecraft 版本号，自动挑选对应 jar 包写入实例 `game/mods/` 目录。
- **3D 模型跟随者**：单人在世界内会召唤一个名为“小七”的银铃（GLM 狐娘）实体围绕玩家环绕行走，其外观基于 GeckoLib 的 geo/mesh 资源与自定义网格层渲染。

## 项目结构

Fabric 版 Companion 模组位于 `mod/companion/` 目录，是一个标准的 Loom + Gradle 工程，源码按环境拆分到 `main` 与 `client` 两个 source set。Loom 配置使用 `splitEnvironmentSourceSets()` 开启环境分源，并以 `aurora-companion` 模组名聚合 `sourceSets.main` 与 `sourceSets.client`。

```mermaid
graph TB
    subgraph "mod/companion"
        subgraph src_main["src/main/java"]
            mod["AuroraCompanionMod.java<br/>公共入口 + XiaoqiEntity 类型注册"]
            entity["XiaoqiEntity.java<br/>实体基类"]
            res["src/main/resources<br/>fabric.mod.json<br/>assets/aurora-companion/"]
        end
        subgraph src_client["src/client/java"]
            client["AuroraCompanionClient.java<br/>注册与事件监听"]
            bot["CompanionBot.java<br/>collect / fight / craft / auto 执行器"]
            model["XiaoqiGeoModel.java<br/>geo / texture / animation 入口"]
            renderer["XiaoqiGeoRenderer.java<br/>GeckoLib 骨骼 + 网格层"]
            layer["XiaoqiMeshLayer.java<br/>mesh 四边形渲染"]
        end
        cfg["build.gradle<br/>gradle.properties<br/>settings.gradle"]
    end

    subgraph "src-tauri (启动器)"
        ai_rs["ai.rs<br/>回环服务 + 模组安装"]
        launch_rs["launch.rs<br/>启动管线"]
        lib_rs["lib.rs<br/>Tauri Command 编排"]
    end

    res --> mod
    cfg --> mod
    cfg --> client
    cfg --> bot
    cfg --> model
    cfg --> renderer
    cfg --> layer
    mod --> client
    client --> bot
    client --> model
    model --> renderer
    renderer --> layer
    ai_rs --> lib_rs
    lib_rs --> launch_rs
    ai_rs -.->|"注入 -Daurora.ai.* 参数"| client
    ai_rs -.->|"下载 JAR 到 mods/"| res
```

**图表来源**
- [AuroraCompanionMod.java:1-37](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java#L1-L37)
- [AuroraCompanionClient.java:1-75](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L1-L75)
- [fabric.mod.json:1-32](file://mod/companion/src/main/resources/fabric.mod.json#L1-L32)
- [build.gradle:1-30](file://mod/companion/build.gradle#L1-L30)

**本节来源**
- [AuroraCompanionMod.java:1-37](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java#L1-L37)
- [fabric.mod.json:1-32](file://mod/companion/src/main/resources/fabric.mod.json#L1-L32)

## 核心组件

### 模组入口 — `AuroraCompanionMod`

该类实现了 Fabric 的 `ModInitializer` 接口，承担**公共入口**职责：注册 `XiaoqiEntity` 实体类型及其属性，并提供常量 `MOD_ID = "aurora-companion"`、`LOGGER` 与 `XIAOQI_ID` 供全模组共享。它的 `onInitialize()` 只负责调用 `FabricDefaultAttributeRegistry.register(XIAOQI, XiaoqiEntity.createAttributes())` 并打印一条日志，真正的客户端驱动全部由 `AuroraCompanionClient` 承担。`XIAOQI` 实体类型为 `MobCategory.MISC`、尺寸 `(0.6F, 1.85F)`、`clientTrackingRange(10)`，且只在客户端世界生成——服务端不可见。

该类的关键设计点：

- 使用固定的 logger 名称 `"aurora-companion"`，便于在控制台输出中过滤。
- `onInitialize()` 体量为常量级时间复杂度 O(1)，无 I/O、无网络访问。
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
| 本地 HTTP 通信 | 使用 Java `HttpClient` 向 `http://127.0.0.1:<port>` 发起 `/observe`、`/chat`、`/hello` 请求 |
| 渲染器注册 | 通过 `EntityRendererRegistry.register(AuroraCompanionMod.XIAOQI, XiaoqiGeoRenderer::new)` 挂载 GeckoLib 渲染 |
| 任务委派 | 将收集/打怪/合成/自主游玩逻辑交由 `CompanionBot` 在每 tick 推进 |

关键常量定义如下：

| 常量 | 值 | 作用 |
| --- | --- | --- |
| `PREFIX` | `"#ai"` | 私聊指令前缀 |
| `COMPANION_ENTITY_ID` | `95270001` | 跟随实体的唯一标识 |
| `OBSERVE_FLUSH_TICKS` | `400` | 约每 20 秒（tick=20）批量刷新一次观察事件 |
| `MAX_BUFFER` | `40` | 事件环形缓冲区最大条目数 |

**本节来源**
- [AuroraCompanionClient.java:1-75](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L1-L75)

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

下图展示了启动器、回环服务与游戏内模组三者的交互关系。

```mermaid
sequenceDiagram
    participant User as "玩家"
    participant Game as "Minecraft 客户端"
    participant Mod as "AuroraCompanionClient"
    participant Bot as "CompanionBot"
    participant Server as "本地回环服务<br/>127.0.0.1:port"
    participant Launcher as "Aurora 启动器"

    Note over Launcher,Server: 启动阶段：启动器绑定端口、生成令牌
    Launcher->>Server: 绑定 127.0.0.1:0
    Launcher->>Launcher: 随机生成 token
    Launcher->>Game: 附加 -Daurora.ai.port/token/player
    Game-->>Mod: 解析 JVM 系统属性
    Mod->>Mod: active = port 非空 && token 非空

    Note over Mod,Server: 游戏阶段：加入世界后发 hello
    Mod->>Server: POST /hello {player, singleplayer}
    Server-->>Mod: {greeting}
    Mod->>Game: 游戏内打出问候语

    Note over Mod,Server: 玩家发送 #ai 指令
    User->>Game: 输入 "#ai 你好"
    Game-->>Mod: ALLOW_CHAT 回调
    Mod->>Server: POST /chat {player, message}
    Server-->>Mod: {reply, action, target, count}
    Mod->>Bot: handleAction(action, target, count)

    Note over Mod,Server: 后台持续上报观察事件
    loop 每 OBSERVE_FLUSH_TICKS 次 tick
        Mod->>Mod: 收集死亡/受伤/维度切换/聊天等事件
        Mod->>Server: POST /observe {player, position, health, eventsJson}
        Server-->>Mod: {remark}
        Mod->>Game: 如有 remark 则播报
    end
```

**图表来源**
- [AuroraCompanionClient.java:76-160](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L76-L160)
- [CompanionBot.java:1-80](file://mod/companion/src/client/java/me/aurora/companion/CompanionBot.java#L1-L80)
- [ai.rs:80-160](file://src-tauri/src/ai.rs#L80-L160)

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

该类承载了模组的全部运行时逻辑，包含 HTTP 客户端、事件缓冲、实体管理等成员变量，并把玩家动作委派给 `CompanionBot`。

```mermaid
classDiagram
    class AuroraCompanionClient {
        -GSON : Gson
        -LOGGER : Logger
        -PREFIX : String
        -COMPANION_ENTITY_ID : int
        -OBSERVE_FLUSH_TICKS : int
        -MAX_BUFFER : int
        -HTTP : HttpClient
        -port : String
        -token : String
        -playerName : String
        -active : boolean
        -inWorld : boolean
        -awaitingReply : boolean
        -tickCounter : int
        -lastHealth : int
        -lastDimension : String
        -lookTicks : int
        -eventBuffer : ArrayDeque~String~
        -follower : XiaoqiEntity
        +onInitializeClient() void
        +onTick(Minecraft) void
        +ask(String) void
        +flushObservations(Minecraft) void
        +post(String, JsonObject) CompletableFuture~JsonObject~
        +say(String) void
        +setFollowerMode(Mode) void
        +bringFollowerToPlayer() void
        +lookAtPlayer(int) void
        -describePosition(Minecraft) String
        -record(String, String) void
        -stringField(JsonObject, String) String
        -escape(String) String
    }
    class ClientModInitializer {
        <<interface>>
        +onInitializeClient() void
    }
    AuroraCompanionClient ..|> ClientModInitializer : "实现"
```

**图表来源**
- [AuroraCompanionClient.java:1-75](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L1-L75)

### AI 设置解析与启动器通信

启动器侧通过 `ensure_server()` 函数负责创建回环 TCP 服务、生成随机令牌，并返回供 JVM 注入的参数列表。每个参数形如 `-Daurora.ai.<key>=<value>`，注意它们必须是**单个字符串元素**，否则会因被 JVM 当作主类名而导致启动失败。

关键流程如下：

1. 检查全局 `RUNTIME` 槽位是否已有存活的服务；若存在则复用同一端口与令牌。
2. 否则绑定 `127.0.0.1:0` 获得随机空闲端口，生成随机 token。
3. 在新线程中启动 accept 循环处理 HTTP 请求。
4. 返回形如 `-Daurora.ai.port=<port>`、`-Daurora.ai.token=<token>`、`-Daurora.ai.player=<player>` 的三个参数。

`LaunchContext` 中的 `ai_args: Vec<String>` 字段即保存这些参数，并在 `launch.rs` 中通过 `args.extend(ctx.ai_args.iter().cloned())` 追加到游戏进程启动参数。

**本节来源**
- [ai.rs:80-160](file://src-tauri/src/ai.rs#L80-L160)
- [launch.rs:1-70](file://src-tauri/src/launch.rs#L1-L70)
- [launch.rs:1610-1620](file://src-tauri/src/launch.rs#L1610-L1620)

### 观察者事件结构

模组端将观察事件序列化为一维字符串数组，每项形如 `"类型|详情"`，例如 `"死亡|在 dimension (x,y,z) 倒下了"`。flush 时统一拼装成 JSON 数组对象 `{"type": "...", "detail": "..."}` 序列化为字符串后作为 `eventsJson` 字段发送。为防止反引号与双引号污染 JSON，`escape()` 会对 `\` 与 `"` 做转义。

**本节来源**
- [AuroraCompanionClient.java:161-235](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L161-L235)

### 实体跟随者与模型渲染

在单人游戏中，模组会在进入世界时创建一个名为“§d小七”的 `XiaoqiEntity` 实体，为其设置 `ID = COMPANION_ENTITY_ID`、模式 `FOLLOW`、并添加到当前世界；之后每次 tick 根据玩家朝向计算锚点坐标，使其实体始终绕玩家旋转移动，并根据玩家视线方向调整实体朝向。

实体外观由三个新类协同完成：

- `XiaoqiGeoModel`：扩展 `GeoModel<XiaoqiEntity>`，提供三项资源位置——`geo/silver_bell.geo.json`（几何）、`textures/entity/silver_bell.png`（纹理）、`animations/silver_bell.animation.json`（动画），并将 `getRenderType()` 固定为 `RenderType.entityCutoutNoCull(texture)`。
- `XiaoqiGeoRenderer`：继承 `GeoEntityRenderer<XiaoqiEntity>`，在构造时传入上述模型，设置阴影半径 `shadowRadius = 0.5F`，并注册 `XiaoqiMeshLayer` 作为附加渲染层。
- `XiaoqiMeshLayer`：扩展 `GeoRenderLayer<XiaoqiEntity>`，加载 `mesh/silver_bell_mesh.json` 中按骨骼分组的四边形网格，按纹理索引选取两张贴图（原版贴图和网格贴图），逐面调用 `consumer.addVertex(...).setNormal(...)` 绘制出脸颊、眼片、裙侧垂链、迷你蓝鲸等 mesh 元素。网格数据缺失或读取异常时以 warn 级别记录日志并使用空数据兜底。

渲染链路为：`AuroraCompanionClient.onInitializeClient()` → `EntityRendererRegistry.register(AuroraCompanionMod.XIAOQI, XiaoqiGeoRenderer::new)` → `XiaoqiGeoRenderer` → `XiaoqiGeoModel` → `XiaoqiMeshLayer.renderForBone(...)`。

**本节来源**
- [AuroraCompanionClient.java:76-90](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L76-L90)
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

    ai_rs["ai.rs"] --> companion_pkg["CompanionPackage[] 版本映射表"]
```

**图表来源**
- [fabric.mod.json:1-32](file://mod/companion/src/main/resources/fabric.mod.json#L1-L32)
- [build.gradle:1-52](file://mod/companion/build.gradle#L1-L52)
- [gradle.properties:1-19](file://mod/companion/gradle.properties#L1-L19)
- [ai.rs:530-600](file://src-tauri/src/ai.rs#L530-L600)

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
./gradlew build -Pproject.version=1.0.1   # 指定版本号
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
| `gradle.properties` | `version` | `1.0.1` | 模组版本 |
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

### 启动器自动安装流程

启动器侧在 `ai.rs` 中维护了一个 `COMPANION_PACKAGES` 数组，每条记录包含加载器类型、MC 版本前缀、下载地址、SHA-256 校验值与落盘文件名。安装时按以下步骤执行：

1. **选择包**：`pick_companion_package(loader, minecraft_version)` 遍历数组，匹配 `loader` 完全相等且 `minecraft_version` 以 `version_prefix` 开头。
2. **校验安全性**：要求 URL 必须为 HTTPS，且 host 只能是 `github.com` 或 `objects.githubusercontent.com`。
3. **下载并限流**：超时 120 秒，且响应体不得超过 4 MB。
4. **有效性校验**：文件头必须以 `PK`（ZIP/JAR 魔术字）开头。
5. **完整性校验**：计算 SHA-256 并与预置值比对，不一致则中止。
6. **落盘**：写入 `<instance_dir>/game/mods/<filename>`，父目录不存在则自动创建。

```mermaid
flowchart TD
    Start(["install_companion(instance_id)"]) --> Find["read_instances() 查找实例"]
    Find --> Found{"找到实例?"}
    Found -->|否| ErrInstance["报错: 实例不存在"]
    Found -->|是| Pick["pick_companion_package(loader, mc_version)"]
    Pick --> PickOk{"命中可用包?"}
    PickOk -->|否| ErrPick["报错: 当前适配 X, 实例是 Y Z"]
    PickOk -->|是| UrlCheck{"URL 协议 & 主机合法?"}
    UrlCheck -->|否| ErrUrl["报错: 下载地址不受信任"]
    UrlCheck -->|是| Download["HTTP GET 下载"]
    Download --> Status{"HTTP 成功?"}
    Status -->|否| ErrHttp["报错: HTTP 状态码"]
    Status -->|是| Size{"体积 <= 4MB ?"}
    Size -->|否| ErrSize["报错: 模组体积异常"]
    Size -->|是| Magic{"头部为 PK ?"}
    Magic -->|否| ErrJar["报错: 不是有效 JAR"]
    Magic -->|是| Sha{"SHA-256 匹配?"}
    Sha -->|否| ErrSha["报错: SHA-256 校验失败"]
    Sha -->|是| Write["写入 game/mods/"]
    Write --> Done(["安装成功"])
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
- [ai.rs:530-600](file://src-tauri/src/ai.rs#L530-L600)
- [ai.rs:600-660](file://src-tauri/src/ai.rs#L600-L660)

### 版本号约定

| 规则 | 说明 |
| --- | --- |
| Fabric 包 | 命名格式 `aurora-companion-<jar_version>.jar` |
| Forge 包 | 命名格式 `aurora-companion-forge-<mc_version>-<jar_version>.jar` |
| MC 版本匹配 | 使用 `starts_with(version_prefix)`，因此 `1.21.1`、`1.21.x-y` 均可命中 `1.21` 前缀 |
| 缺失情况 | Forge 1.21.1、Fabric 1.20.1、Neoforge 1.20.1 均返回 `None`，提示用户当前未适配 |

相关单元测试覆盖了上述边界场景，包括 Forge 子版本（`1.20.1-47.4.28`）也应命中。

**本节来源**
- [ai.rs:530-600](file://src-tauri/src/ai.rs#L530-L600)
- [ai.rs:139-160](file://src-tauri/src/ai.rs#L139-L160)

## 性能考虑

- **事件批量化**：观察事件不会逐条上报，而是累积在一个 `ArrayDeque` 中（最多 40 条），每 `OBSERVE_FLUSH_TICKS`（400 tick ≈ 20 秒）打包一次。这大幅降低了网络请求频率，避免对服务器与启动器造成压力。
- **异步网络**：所有 HTTP 调用通过 `HttpClient.sendAsync` 异步发起，并用 `CompletableFuture` 链式处理回调，不阻塞游戏主线程的 tick。
- **线程安全**：事件缓冲区使用 `synchronized` 保护，保证并发写入安全。
- **心跳冷却**：启动器侧设置了 `REMARK_COOLDOWN = 240` 秒，防止伙伴频繁插话；内存事件上限 `MEMORY_EVENT_CAP = 60`，避免无限增长。
- **资源释放**：断开世界时通过 `removeFollower()` 调用 `follower.discard()` 移除跟随实体，避免内存泄漏。
- **请求限长**：启动器侧接受的消息体最大为 256 KB，模组端记录消息最长取 120 个字符，双方共同限制 payload 大小。
- **网格数据缓存**：`XiaoqiMeshLayer.meshData()` 将解析后的网格数据缓存在静态字段中，只在第一次渲染时读取 `mesh/silver_bell_mesh.json`，后续直接复用。
- **任务超时**：`CompanionBot` 的任务最长持续 `TASK_TIMEOUT_TICKS = 20 * 45` tick，超时后自动结束，避免长时间占用 tick。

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

### 日志与定位

- **模组侧日志**：通过固定 logger 名称 `aurora-companion` 输出，可在控制台快速过滤。例如“模组已加载”“伙伴保持沉默”“请求失败”等。
- **模型资源日志**：若 `mesh/silver_bell_mesh.json` 缺失或读取失败，会通过 `AuroraCompanionMod.LOGGER.warn` 打印“小七网格数据缺失：...”或“小七网格数据读取失败：...”，并降级为空白网格。
- **启动器侧日志**：通过 Tauri `ai-log` 事件推送 `[AI] 伙伴服务已就绪：127.0.0.1:<port>`；服务启动失败则通过 `game-log` 事件推送错误。
- **失败兜底**：HTTP 请求异常时，`post()` 会记录 warn 级别日志并返回空 `JsonObject`，模组端据此显示“联系不上思绪：检查启动器 AI 设置”，而不是崩溃。

**本节来源**
- [AuroraCompanionClient.java:76-90](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L76-L90)
- [AuroraCompanionClient.java:236-300](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L236-L300)
- [XiaoqiMeshLayer.java:85-110](file://mod/companion/src/client/java/me/aurora/companion/XiaoqiMeshLayer.java#L85-L110)
- [ai.rs:80-160](file://src-tauri/src/ai.rs#L80-L160)
- [lib.rs:3650-3720](file://src-tauri/src/lib.rs#L3650-L3720)

## 总结

Fabric 版 Aurora Companion 模组遵循“最小化模组、最大化启动器”的设计理念：模组自身只做轻量级的客户端观察与本地 HTTP 通信，所有大模型能力与安全凭据都集中在启动器侧。这一分工带来若干好处：

- **零服务端成本**：模组声明 `environment=client`，无需搭建任何服务端代码。
- **高可扩展性**：新增 MC 版本只需在 `COMPANION_PACKAGES` 中添加映射项即可。
- **强安全保障**：JAR 包通过 HTTPS + 魔数头 + SHA-256 三重校验，禁止不可信主机。
- **良好的容错**：模组与服务端任一环节异常都不会导致游戏崩溃，均以友好的聊天提示反馈。
- **完整模型生态**：借助 GeckoLib 4.8.4 与自实现的 mesh 层，小七拥有独立的 geo/texture/animation 资源与额外网格元素渲染。

开发者在扩展时需注意：修改 AI 交互逻辑应优先改动 `ai.rs`；修改模组行为时应同时确保 `fabric.mod.json` 的依赖约束（特别是 `geckolib` 版本）与 `gradle.properties` 的版本保持一致。新增客户端资源需在 `resources/assets/aurora-companion/` 下放置对应的 geo、mesh、textue 与 animation 文件，并在 `XiaoqiGeoModel` 与 `XiaoqiMeshLayer` 中以 `AuroraCompanionMod.MOD_ID` 作为命名空间引用。

[本小节为总结性内容，不涉及具体文件分析，故不列出章节来源]