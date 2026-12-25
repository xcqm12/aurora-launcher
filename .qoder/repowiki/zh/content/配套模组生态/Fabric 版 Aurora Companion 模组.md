# Fabric 版 Aurora Companion 模组

<cite>
**本文引用的文件**
- [fabric.mod.json](file://mod/companion/src/main/resources/fabric.mod.json)
- [build.gradle](file://mod/companion/build.gradle)
- [gradle.properties](file://mod/companion/gradle.properties)
- [settings.gradle](file://mod/companion/settings.gradle)
- [AuroraCompanionMod.java](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java)
- [AuroraCompanionClient.java](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java)
- [CompanionServer.java](file://mod/companion/src/main/java/me/aurora/companion/CompanionServer.java)
- [launch.rs](file://src-tauri/src/launch.rs)
- [loaders.rs](file://src-tauri/src/loaders.rs)
</cite>

## 目录

1. [引言](#引言)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [组件详解](#组件详解)
6. [启动器装配耦合](#启动器装配耦合)
7. [依赖分析](#依赖分析)
8. [性能与资源特征](#性能与资源特征)
9. [常见问题排查](#常见问题排查)
10. [结论](#结论)

## 引言

Aurora Companion（模组 id `aurora-companion`）是 Aurora 启动器的游戏内 AI 伙伴模组。它并不具备独立意识，也不替玩家操作：它在客户端环境中加载，随玩家进入世界，观察聊天、系统消息、生命值变化与维度切换等行为；在单人世界中，它把动作指令转发给集成服务端 `CompanionServer`，由后者在服务端生成并驱动真实实体，实现跟随、探索、收集与物品交付；多人服务器上若没有本模组，则退化为仅本地渲染的幽灵实体（id `95270001`）。模组通过 JVM 注入参数连接启动器暴露的本地回环服务，最终与大模型对话，并把回复以私聊消息的形式反馈给玩家。模组使用 Fabric Loader、Fabric API 与 Minecraft 1.21.1 构建，并要求 Java 21。

该文档面向希望理解“AI 伴侣链路中这个模组的位置”的开发者，重点说明清单字段含义、Gradle 工程组织、双源集职责划分、集成服务端驱动机制、与启动器的装配方式，以及常见环境问题排查。

## 项目结构

模组位于 `mod/companion`，采用标准 Fabric Loom 工程结构。关键路径如下：

| 路径 | 作用 |
|---|---|
| `src/main` | 服务端/主线程源集，放置模组类、通用常量与服务端辅助类 |
| `src/client` | 客户端专属源集，放置只允许在客户端运行的初始化逻辑、网络监听与渲染相关代码 |
| `src/main/resources/fabric.mod.json` | Fabric 模组清单，声明 ID、版本、环境、入口点与依赖约束 |
| `build.gradle` | 编译脚本，启用 `fabric-loom-remap`、源码分离、Java 21 目标、maven-publish |
| `gradle.properties` | 提供 `version`、`archives_base_name`、Minecraft/Fabric/Loom 等变量 |
| `settings.gradle` | 定义根项目名称为 `aurora-companion` 并配置 Fabric Maven 仓库 |

```mermaid
graph TB
    A["mod/companion<br/>（Gradle 工程）"] --> B["src/main/java<br/>AuroraCompanionMod.java"]
    A --> C["src/main/java<br/>CompanionServer.java"]
    A --> D["src/main/resources<br/>fabric.mod.json"]
    A --> E["src/client/java<br/>AuroraCompanionClient.java"]
    A --> F["build.gradle"]
    A --> G["gradle.properties"]
    A --> H["settings.gradle"]
    F --> I["fabric-loom-remap<br/>splitEnvironmentSourceSets()"]
    F --> J["processResources<br/>注入 version"]
    F --> K["JavaCompile.options.release = 21"]
    G --> L["version=1.0.0<br/>archives_base_name=aurora-companion"]
    G --> M["minecraft_version=1.21.1"]
    M --> N["~1.21.1 版本约束"]
```

**图表来源**
- [build.gradle:1-40](file://mod/companion/build.gradle#L1-L40)
- [fabric.mod.json:1-28](file://mod/companion/src/main/resources/fabric.mod.json#L1-L28)
- [gradle.properties:1-18](file://mod/companion/gradle.properties#L1-L18)
- [settings.gradle:1-13](file://mod/companion/settings.gradle#L1-L13)

**本节来源**
- [settings.gradle:1-13](file://mod/companion/settings.gradle#L1-L13)
- [build.gradle:1-40](file://mod/companion/build.gradle#L1-L40)
- [gradle.properties:1-18](file://mod/companion/gradle.properties#L1-L18)

## 核心组件

模组由三个主要类型构成，它们按 Fabric 源集机制拆分：

| 类型 | 所在源集 | 实现接口 / 角色 | 职责 |
|---|---|---|---|
| `me.aurora.companion.AuroraCompanionMod` | `main` | `ModInitializer` | 注册实体类型 `xiaoqi` 与属性；`onInitialize()` 仅打印加载信息 |
| `me.aurora.companion.CompanionServer` | `main` | 服务端工具类 | 在玩家身边生成小七实体、跨维度迁移、离线清理、接收动作指令 |
| `me.aurora.companion.AuroraCompanionClient` | `client` | `ClientModInitializer` | 读取 JVM 参数、注册连接/聊天/_tick_ 事件、记录观察数据、调用本地回环服务、协调单人对局中的真实实体或多人回退的本地幽灵 |

`AuroraCompanionMod` 虽然实现 `ModInitializer` 并提供日志对象，但 `onInitialize()` 仅做实体注册与一条加载日志。模组真正驱动一切的是 `AuroraCompanionClient.onInitializeClient()`，而运行期的真实实体行为完全由 `CompanionServer` 在服务端持有与维护。这种“主源集轻量 + 客户端源集重业务 + 服务端协同”的组织方式，使模组既满足 Fabric 对模组类的要求，又能把全部客户端逻辑隔离到仅客户端可用源集中。

```mermaid
classDiagram
    class ModInitializer {
        <<interface>>
        +onInitialize() void
    }

    class ClientModInitializer {
        <<interface>>
        +onInitializeClient() void
    }

    class AuroraCompanionMod {
        +MOD_ID : String
        +LOGGER : Logger
        +XIAOQI : EntityType
        +onInitialize() void
    }

    class CompanionServer {
        <<final>>
        +ensureCompanion(player) XiaoqiEntity
        +relocateForOwner(owner, old) void
        +handleAction(player, action, target, count) void
        +removeFor(player) void
        -spawnNew(player, server) XiaoqiEntity
        -collectOwned(server, player) List~XiaoqiEntity~
    }

    class AuroraCompanionClient {
        -http : HttpClient
        -port : String
        -token : String
        -playerName : String
        -active : boolean
        -inWorld : boolean
        -awaitingReply : boolean
        -tickCounter : int
        -lastHealth : int
        -lastDimension : String
        -eventBuffer : ArrayDeque
        -ghost : XiaoqiEntity
        +onInitializeClient() void
        +onTick(client) void
        +ensureServerCompanion(client) void
        +dispatchAction(action, target, count) void
        +tickGhost(client) void
        +record(type, detail) void
        +ask(question) void
        +flushObservations(client) void
    }

    ModInitializer <|.. AuroraCompanionMod : "实现"
    ClientModInitializer <|.. AuroraCompanionClient : "实现"
    AuroraCompanionClient ..> CompanionServer : "调用 ensureCompanion / handleAction"
    AuroraCompanionClient ..> AuroraCompanionMod : "共享 XIAOQI / MOD_ID"
```

**图表来源**
- [AuroraCompanionMod.java:1-37](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java#L1-L37)
- [CompanionServer.java:1-128](file://mod/companion/src/main/java/me/aurora/companion/CompanionServer.java#L1-L128)
- [AuroraCompanionClient.java:1-200](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L1-L200)

**本节来源**
- [AuroraCompanionMod.java:1-37](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java#L1-L37)
- [CompanionServer.java:1-128](file://mod/companion/src/main/java/me/aurora/companion/CompanionServer.java#L1-L128)
- [AuroraCompanionClient.java:1-200](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L1-L200)

## 架构总览

Aurora Companion 处于 “玩家 — Fabric 客户端 — 启动器本地服务 — 大模型” 链路的中间层。Fabric Loader 加载模组后，客户端模块从 JVM 参数获取回环端口与令牌，在加入游戏后发送问候消息；`#ai` 前缀的普通聊天被拦截并转为对话请求。每次请求响应可附带 `action/target/count`，客户端据此分派：

- **单人世界**：把指令提交给 `Minecraft.getSingleplayerServer()` 上的 `CompanionServer.handleAction`，由服务端真实实体完成跟随、移动等动作——玩家角色完全自主。
- **多人服务器**：由于服务端未安装本模组，客户端创建本地幽灵实体 `GHOST_ENTITY_ID = 95270001`，仅支持跟随、待命、探索与传送语义。

此外，模组会定期把聊天、系统消息、生命值与维度变化整理成事件缓冲，并通过 `/observe` 批量提交给启动器暴露的本地 HTTP 服务。

```mermaid
sequenceDiagram
    participant MC as "Minecraft 客户端"
    participant AC as "AuroraCompanionClient"
    participant LA as "启动器本地回环服务"
    participant SS as "集成服务端 (SP)"
    participant CS as "CompanionServer"
    participant LM as "大模型服务"

    MC->>AC: Fabric Loader 加载 aurora-companion
    AC->>AC: 读取 aurora.ai.port / token / player
    AC-->>AC: 校验参数，决定是否激活
    MC->>AC: JOIN 世界
    AC->>LA: POST /hello
    LA->>LM: 转发问候请求
    LM-->>LA: 返回 greeting
    LA-->>AC: 问候响应
    AC->>MC: 发送欢迎消息

    note over AC,SS: 每 20 tick 或在 JOIN 后确保服务端实体存在
    AC->>SS: execute(ensureCompanion(player))
    SS->>CS: ensureCompanion(player)
    CS->>CS: spawnNew / copyCarriedFrom

    loop 玩家输入 #ai
        MC->>AC: ALLOW_CHAT 拦截 #ai
        AC->>LA: POST /chat (message)
        LA->>LM: 转发
        LM-->>LA: reply + action
        LA-->>AC: 回调
        alt 单人世界
            AC->>SS: execute(handleAction(player, action, target, count))
            SS->>CS: handleAction(...)
            CS->>CS: 执行真实实体动作
        else 多人服务器
            AC->>AC: dispatchAction → handleGhostAction
        end
    end

    loop 每 400 tick
        MC->>AC: 状态变化写入 eventBuffer
        AC->>LA: POST /observe (eventsJson)
    end
```

**图表来源**
- [AuroraCompanionClient.java:66-200](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L66-L200)
- [AuroraCompanionClient.java:201-320](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L201-L320)
- [CompanionServer.java:1-128](file://mod/companion/src/main/java/me/aurora/companion/CompanionServer.java#L1-L128)

## 组件详解

### fabric.mod.json 清单字段

`fabric.mod.json` 控制 Fabric Loader 如何识别和加载模组。字段含义如下：

| 字段 | 取值 | 含义 |
|---|---|---|
| `schemaVersion` | `1` | 模组清单 schema 版本号 |
| `id` | `aurora-companion` | 模组唯一标识，应与 Gradle 中的模组名称一致 |
| `version` | `${version}` | 占位符，由 Gradle 的 `processResources` 在执行期间替换为 `gradle.properties` 中的 `version` |
| `name` | `Aurora Companion` | 向玩家展示的名称 |
| `description` | 中文描述 | 说明这是 Aurora 启动器的游戏内 AI 伙伴 |
| `authors` | `SevenZeroMeowTeam` | 作者列表 |
| `contact.homepage` / `sources` | 页面地址与源码仓库 | 帮助页面与源码位置 |
| `license` | `MIT` | 许可协议 |
| `icon` | `assets/aurora-companion/icon.png` | 模组图标资源路径 |
| `environment` | `client` | 仅限客户端加载 |
| `entrypoints.client[0]` | `me.aurora.companion.AuroraCompanionClient` | 客户端模组初始入口点 |
| `depends.fabricloader` | `>=0.20.0` | 要求 Fabric Loader 不低于 0.20.0 |
| `depends.fabric-api` | `*` | 需要任意版本的 Fabric API |
| `depends.minecraft` | `~1.21.1` | 兼容范围 1.21.1 的同次修订版本族 |
| `depends.java` | `>=21` | 要求 Java 21 及以上 |

需要注意：当前清单仅声明 `entrypoints.client`，并未声明 `entrypoints.main`。因此 `AuroraCompanionMod` 是通过 `splitEnvironmentSourceSets()` 挂载到 `mods."aurora-companion"` 模组条目下的公共类（包含实体注册），而不是一个独立的 `main` 入口点。发布产物中的清单 `version` 同样由构建期替换得到，不是固定文本。

**本节来源**
- [fabric.mod.json:1-28](file://mod/companion/src/main/resources/fabric.mod.json#L1-L28)
- [build.gradle:36-45](file://mod/companion/build.gradle#L36-L45)
- [gradle.properties:10-18](file://mod/companion/gradle.properties#L10-L18)

### Gradle 工程结构

`build.gradle` 使用 `net.fabricmc.fabric-loom-remap` 插件与 `maven-publish` 插件，并按如下方式组织编译过程：

1. **插件声明**：引入 Loom 与 maven-publish。
2. **Loom 设置**：
   - `splitEnvironmentSourceSets()` 把环境与客户端源码分开处理，让 `src/main` 中的非客户端类仍能被打包进模组。
   - `mods."aurora-companion"` 将 `sourceSets.main` 与 `sourceSets.client` 一起挂载到名为 `aurora-companion` 的模组条目上。
3. **依赖项**：
   - `minecraft com.mojang:minecraft:${project.minecraft_version}`，其中 `minecraft_version=1.21.1`。
   - `loom.officialMojangMappings()` 使用 Mojang 官方映射。
   - `net.fabricmc:fabric-loader:${project.loader_version}`，`loader_version=0.20.1`。
   - `net.fabricmc.fabric-api:fabric-api:${project.fabric_api_version}`，`fabric_api_version=0.116.17+1.21.1`。
4. **资源处理**：`processResources` 向 `fabric.mod.json` 注入 `version`。
5. **Java 编译目标**：
   - `tasks.withType(JavaCompile).configureEach { options.release = 21 }`。
   - `java.sourceCompatibility` 与 `targetCompatibility` 均为 `VERSION_21`。
6. **JAR 输出**：
   - `archives_base_name=aurora-companion`（见 `gradle.properties`），决定打包产物基础名称。
   - `withSourcesJar()` 生成 sources jar。
   - `jar` 任务把 `LICENSE` 重命名为含 `project.name` 的文件。
7. **发布配置**：定义名为 `mavenJava` 的 `MavenPublication`，从 `components.java` 发布，供远程仓库使用。

```mermaid
flowchart TD
    A["gradle.properties<br/>version / archives_base_name / minecraft_version"] --> B["processResources"]
    B --> C["fabric.mod.json<br/>${version} → 1.0.0"]
    A --> D["JavaCompile.options.release = 21"]
    D --> E["构建 Java 21 字节码"]
    A --> F["fabric-loader / fabric-api / minecraft / mappings"]
    F --> G["Fabric Loom 依赖解析"]
    G --> H["Remap 类名与资源"]
    H --> I["archives_base_name=aurora-companion<br/>生成 .jar 与 sources.jar"]
    I --> J["maven-publish<br/>mavenJava 构件"]
```

**图表来源**
- [build.gradle:1-82](file://mod/companion/build.gradle#L1-L82)
- [gradle.properties:1-18](file://mod/companion/gradle.properties#L1-L18)

**本节来源**
- [build.gradle:1-82](file://mod/companion/build.gradle#L1-L82)
- [gradle.properties:1-18](file://mod/companion/gradle.properties#L1-L18)
- [settings.gradle:1-13](file://mod/companion/settings.gradle#L1-L13)

### AuroraCompanionMod：main 源集的模组类

`AuroraCompanionMod` 位于 `src/main/java/me/aurora/companion`，实现 `ModInitializer`，提供日志对象 `LOGGER` 并使用 SLF4J 以 `aurora-companion` 作为 logger name，同时暴露模组标识 `MOD_ID` 与实体类型常量 `XIAOQI`。其 `onInitialize()` 中通过 `FabricDefaultAttributeRegistry.register(XIAOQI, XiaoqiEntity.createAttributes())` 注册实体属性，再打印“模组已加载”。这样设计的目的是：

- 保留合法的模组入口，保证 Fabric Loader 可正常识别模组元数据与资源。
- 明确表达“运行时一切由客户端入口点驱动”，避免在主/客户端边界上产生难以定位的副作用。

该类还提供 `XIAOQI_ID`（`aurora-companion:xiaoqi`）与尺寸为 `0.6×1.85`、`clientTrackingRange(10)` 的 `EntityType<MobCategory.MISC>`，供客户端与服务端共享引用。

**本节来源**
- [AuroraCompanionMod.java:1-37](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java#L1-L37)

### AuroraCompanionClient：客户端频道、事件监听与 AI 对话流程

`AuroraCompanionClient` 位于 `src/client/java/me/aurora/companion`，实现 `ClientModInitializer`。它的初始化流程可拆解为以下几个步骤：

1. **读取 JVM 注入参数**：`aurora.ai.port`、`aurora.ai.token`、`aurora.ai.player`（默认 `Player`）。
2. **激活判定**：只有 `port` 与 `token` 同时非空，模组才置 `active=true`。否则仅记录“未由启动器注入”的日志，并退出初始化，不注册任何运行时监听。
3. **注册连接生命周期**：
   - `JOIN`：`inWorld=true`、清空计数器、重置 `awaitingReply`，清除旧幽灵，POST 到 `/hello`；收到 `greeting` 字段后通过 `say()` 广播；随后调用 `ensureServerCompanion(client)`。
   - `DISCONNECT`：`inWorld=false`、清理计时器与 `awaitingReply`，移除幽灵并清空观察缓冲区。
4. **注册 tick 轮询**：`ClientTickEvents.END_CLIENT_TICK` 调用 `onTick()`。
5. **拦截聊天**：`ClientSendMessageEvents.ALLOW_CHAT`：
   - 若消息以 `#ai` 开头，截取其后内容并调用 `ask()`，同时返回 `false` 阻止普通发送。
   - 否则当作普通聊天消息记录到观察缓冲区。
6. **接收系统消息**：`ClientReceiveMessageEvents.GAME` 在 `inWorld` 且非 overlay 时截取最多 120 字符的记录。
7. **tick 逻辑**：每 tick 更新计数器，比较生命值变化，判断死亡与较大伤害；比较维度变化；在单人世界中每 20 tick 调用 `ensureServerCompanion`，多人世界调用 `tickGhost`；每 `OBSERVE_FLUSH_TICKS=400` tick 且缓冲区非空时，`flushObservations()` 提交事件。
8. **动作分发**：`dispatchAction` 在单人世界直接提交给 `CompanionServer.handleAction`；多人世界交给 `handleGhostAction`。
9. **跟随实体**：
   - 单人世界：真实 `XiaoqiEntity` 由 `CompanionServer.spawnNew` 创建于玩家身边，自身寻路。
   - 多人世界：创建标记幽灵的实体，`markGhost()` 后用固定 id `95270001`，支持 FOLLOW / EXPLORE / STOP 三种模式。
10. **缓冲策略**：`MAX_BUFFER=40` 条，超出时队首先出队；`flushObservations()` 会把事件拼接为 `eventsJson` JSON 数组后一次性上传。

```mermaid
flowchart TD
    Start(["onInitializeClient"]) --> Params["读取 port / token / playerName"]
    Params --> Active{"port 与 token 均非空?"}
    Active -->|否| Silent["记录未注入日志并结束"]
    Active -->|是| Register["注册 JOIN / DISCONNECT / TICK / CHAT 监听"]
    Register --> Join{"加入世界?"}
    Join -->|是| Hello["POST /hello 并等待问候"]
    Hello --> Say{"有 greeting?"}
    Say -->|是| ShowSay["发送欢迎消息"]
    Say -->|否| WaitChat["等待聊天输入"]
    ShowSay --> WaitChat
    Join -->|否| WaitChat
    WaitChat --> Chat{"消息以 #ai 开头?"}
    Chat -->|是| Ask["ask(question)"]
    Chat -->|否| RecordChat["record('聊天', message)"]
    Ask --> Tick["END_CLIENT_TICK"]
    RecordChat --> Tick
    Tick --> Health{"生命值或维度变化?"}
    Health -->|是| RecordState["record('受伤'/'死亡'/'维度切换')"]
    Health -->|否| ModeCheck{"是否单人世界?"}
    RecordState --> ModeCheck
    ModeCheck -->|是| Ensure["ensureServerCompanion → 服务端真实实体"]
    ModeCheck -->|否| Ghost["tickGhost 本地幽灵"]
    Ensure --> Flush{"每 400 tick 且缓冲区非空?"}
    Ghost --> Flush
    Flush -->|是| SendObs["flushObservations() 提交数据"]
    Flush -->|否| Loop["继续下一 tick"]
```

**图表来源**
- [AuroraCompanionClient.java:66-200](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L66-L200)
- [AuroraCompanionClient.java:201-320](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L201-L320)

**本节来源**
- [AuroraCompanionClient.java:66-200](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L66-L200)
- [AuroraCompanionClient.java:201-481](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L201-L481)

### CompanionServer：由集成服务端驱动真实实体

`CompanionServer` 位于 `src/main/java/me/aurora/companion`，是一个不可继承的工具类（私有构造），对外提供四个静态方法，作为客户端与服务端的桥接面：

| 方法 | 触发时机 | 行为 |
|---|---|---|
| `ensureCompanion(ServerPlayer)` | 登录、重生、换维度后 | 若玩家身边无同维度小七则 `spawnNew` 新建，携带旧实体的随身物品到新实体；距离 > 10 格时回传靠近；丢弃陈旧实体 |
| `relocateForOwner(ServerPlayer, XiaoqiEntity)` | 跨维度或重生时 | 把旧实体上的随身物品合并到新实体并回收旧实体 |
| `handleAction(ServerPlayer, String, String, int)` | 客户端通过 `/chat` 返回的 `action` 指令 | 委托 `XiaoqiEntity.handleServerAction` 执行真实动作 |
| `removeFor(ServerPlayer)` | 玩家退出世界 | 把每个小七个体的随身物品交还玩家并 `discard()` |

内部实现要点：

- `collectOwned` 遍历服务端所有层级（`server.getAllLevels()`），匹配 `isOwnedBy(player)` 的全部小七，因此能正确关联跨维度迁移产生的副本。
- `spawnNew` 通过 `XiaqiEntity.findSpawnSpot` 计算出生点，调用 `setOwnerUUID`、`setMode(FOLLOW)` 与 `level.addFreshEntity` 创建真正在服务端注册的实体。
- 所有方法都做了 `null` 与非客户端世界校验，保证在客户端调用或上下文缺失时不会崩溃。

**本节来源**
- [CompanionServer.java:1-128](file://mod/companion/src/main/java/me/aurora/companion/CompanionServer.java#L1-L128)

### 行为要点

- 单人世界中，`AuroraCompanionClient` 每 20 tick 通过 `getSingleplayerServer().execute(...)` 调用 `CompanionServer.ensureCompanion`，由集成服务端生成 `XiaoqiEntity`，小七是服务端真实实体（`PathfinderMob`），自己寻路、挖掘、拾取并把战利品交付给玩家；玩家角色完全不被操控。
- `#ai` 响应里的 `action` 经 `dispatchAction` 直接提交到 `CompanionServer.handleAction`；`follow` / `stop` / `come` / `look` / `explore` 等语义在多人服务器中退化为客户端幽灵（id `95270001`，只跟随/待命/探索/传送），并在无法支持的操作上提示只能跟随、探索和聊天。
- 多人回退场景下，`tickGhost` 维护 `anchor` 与随机漫游半径（4–12 格），超过 20 格直接瞬移回玩家附近。
- 观察事件每 400 tick 通过 `/observe` 上报，附带玩家名、坐标、生命值与事件 JSON 数组。

## 启动器装配耦合

Aurora Companion 并不是用户手动复制进 `mods` 目录的传统模组。它与 Aurora 启动器（Rust 后端）深度耦合，装配关系体现在以下方面：

1. **通过 JVM 参数接入启动器服务**  
   模组没有内置服务发现或硬编码地址，而是读取 `aurora.ai.port`、`aurora.ai.token`、`aurora.ai.player`。这些参数由启动器在游戏进程启动时注入。若缺少任一参数，模组会保持沉默，只记录日志，并完全不注册任何运行时监听。这实现了“模组本身无启动期网络风险、完全依赖宿主启动器安全注入”的设计。

2. **本地回环通信**  
   模组内部使用 Java `HttpClient` 发起 HTTP 请求，连接目标是 `127.0.0.1:{port}`，超时 30 秒，带 `Authorization: Bearer <token>` 头；由启动器提供的本地服务承担鉴权与对外网络转发。模组侧只持有短寿命本地连接，不直接向外暴露大模型凭据。

3. **实例中的模组装配**  
   按照 Aurora 项目的模块化思路，启动器在准备实例时会：
   - 确认目标 Minecraft 版本与 `~1.21.1` 兼容。
   - 确认 Fabric Loader 满足 `>=0.20.0`。
   - 安装对应 Fabric Loader。
   - 把 `aurora-companion` 的构建产物放入实例的 `mods` 目录。
   - 写入与 `archives_base_name` 一致的归档命名，便于识别和清理。

   `loaders.rs` 负责 Fabric/Forge/NeoForge/Cleanroom 的加载器安装、URL 候选选择、超时保护、预下载库、哈希校验和进度回调。它会把官方 meta 或 Maven 地址映射到镜像候选源，并对大体积下载进行分阶段进度推送。

4. **版本约束检查**  
   模组本身通过 `fabric.mod.json` 声明 `minecraft=~1.21.1`、`fabricloader>=0.20.0`、`java>=21`。启动器还会检查版本 JSON、继承关系、必要资产与 Java 版本，从而在 Launcher 层面提前拦截不兼容组合。`loaders.rs` 还实现了 `ensure_vanilla`，确保 `versions/<id>/<id>.json` 与 `<id>.jar` 存在并可用于后续加载。

5. **卸载与清理**  
   启动器在下载和安装阶段普遍使用原子写入与大小/SHA-1 校验；失败时可重试或回滚。模组侧则在 `DISCONNECT` 中释放幽灵实体并清空观察缓冲；服务端侧的 `removeFor` 会在玩家退出世界时把随身物品交还玩家并销毁对应实体。模组自身的清理依赖启动器实例销毁时删除相应 `mods` 文件及对应版本缓存。

```mermaid
flowchart LR
    User["用户在启动器选择游戏"] --> Prep["启动器读取实例与版本 JSON"]
    Prep --> Check["检查 Fabric 版本<br/>LOADER >=0.20.0<br/>JAVA >=21<br/>MINECRAFT ~1.21.1"]
    Check -->|通过| Install["安装 Fabric Loader<br/>并校验必要库"]
    Install --> Place["复制 aurora-companion.jar<br/>到实例 mods 目录"]
    Place --> Inject["注入 JVM 参数<br/>aurora.ai.port / token / player"]
    Inject --> Launch["启动 Minecraft"]
    Launch --> Loader["Fabric Loader 加载模组"]
    Loader --> Ready["AuroraCompanionClient 就绪"]
```

**图表来源**
- [fabric.mod.json:10-28](file://mod/companion/src/main/resources/fabric.mod.json#L10-L28)
- [loaders.rs:100-220](file://src-tauri/src/loaders.rs#L100-L220)
- [launch.rs:1-80](file://src-tauri/src/launch.rs#L1-L80)

**本节来源**
- [fabric.mod.json:1-28](file://mod/companion/src/main/resources/fabric.mod.json#L1-L28)
- [loaders.rs:1-439](file://src-tauri/src/loaders.rs#L1-L439)
- [launch.rs:1-80](file://src-tauri/src/launch.rs#L1-L80)

## 依赖分析

模组的外部依赖可分为三层：

| 层级 | 依赖 | 版本来源 | 用途 |
|---|---|---|---|
| Minecraft | `com.mojang:minecraft:1.21.1` | `minecraft_version` | 游戏类型、实体、网络包、客户端 API |
| Fabric 基础 | `fabric-loader:0.20.1` | `loader_version` | 模组生命周期、入口点加载 |
| Fabric 扩展 | `fabric-api:0.116.17+1.21.1` | `fabric_api_version` | 客户端事件、网络连接工具类 |
| 运行时 | Java 21 | `java>=21` | `java.net.http.HttpClient` 与现代语言特性 |

```mermaid
graph LR
    App["Aurora 启动器"] --> Fabric["Fabric Loader >=0.20.0"]
    Fabric --> MCP["Minecraft ~1.21.1"]
    Fabric --> API["Fabric API *"]
    API --> Event["客户端事件 API"]
    API --> Net["网络 API"]
    MCP --> Entity["Allay 等实体"]
    MCP --> NetCore["Minecraft 网络协议"]
    Java["Java >=21"] --> Http["java.net.http.HttpClient"]
    App -.注入 JVM 参数 .-> App2["aurora-companion.jar"]
    App2 --> MCP
```

**图表来源**
- [build.gradle:27-40](file://mod/companion/build.gradle#L27-L40)
- [gradle.properties:6-18](file://mod/companion/gradle.properties#L6-L18)
- [fabric.mod.json:19-28](file://mod/companion/src/main/resources/fabric.mod.json#L19-L28)

**本节来源**
- [build.gradle:27-40](file://mod/companion/build.gradle#L27-L40)
- [gradle.properties:6-18](file://mod/companion/gradle.properties#L6-L18)
- [fabric.mod.json:19-28](file://mod/companion/src/main/resources/fabric.mod.json#L19-L28)

## 性能与资源特征

Aurora Companion 的行为设计整体偏向低开销，但仍需注意以下几点：

- **事件缓冲有限制**：`eventBuffer` 最大容量为 40 条，超出后进先进出，避免无限增长。
- **批量刷新的 tick 间隔**：每次 `OBSERVE_FLUSH_TICKS=400` tick 才会尝试批量提交，降低网络往返频率。
- **HTTP 客户端超时**：`HttpClient` 显式设置 5 秒连接超时，聊天请求超时 30 秒，避免长时间阻塞。
- **跟随实体仅多人回退时生效**：`tickGhost()` 在非单人或玩家/关卡不可用时直接返回；单人世界由服务端真实实体自行活动。
- **日志级别谨慎**：未激活时只记一次提示信息，激活后以玩家行为与观察为主。
- **系统消息截断**：长于 120 字符的消息被截断，防止过长文本成为观察噪声。
- **幽灵漫游冷却**：`ghostWanderCooldown` 在 10–70 tick 区间退避，避免高频重新计算漫游目标。

优化建议包括：按需调整 `OBSERVE_FLUSH_TICKS` 与 `MAX_BUFFER`；对频繁发生的观察事件增加去重策略；当网络不可达时在 tick 中退避重试而非持续同步等待；为跟随实体增加可见性开关以便玩家关闭。

[本节为通用性能讨论，不直接分析具体文件]

## 常见问题排查

### Minecraft 版本不匹配

现象：Fabric Loader 提示找不到模组或无法解析依赖；模组未出现在模组列表中。

原因：`fabric.mod.json` 中 `depends.minecraft` 为 `~1.21.1`，而实例使用的是其他 1.21.x 或 1.21.1 之外的版本。

排查：

1. 核对 `gradle.properties` 的 `minecraft_version=1.21.1`。
2. 核对实例使用的 Minecraft 版本。
3. 修改实例版本或重新构建模组。

**本节来源**
- [fabric.mod.json:23-27](file://mod/companion/src/main/resources/fabric.mod.json#L23-L27)
- [gradle.properties:10-12](file://mod/companion/gradle.properties#L10-L12)

### Fabric Loader 过低

现象：模组依赖校验失败，或直接报 Fabric Loader 版本不兼容。

原因：`depends.fabricloader` 要求 `>=0.20.0`，而当前实例使用的 Loader 低于该版本。

排查：

1. 确认 `gradle.properties` 中 `loader_version=0.20.1`。
2. 让启动器安装符合要求的 Fabric Loader。
3. 若需升级，更新 `fabric_api_version` 并与新 Loader 匹配。

**本节来源**
- [fabric.mod.json:24-26](file://mod/companion/src/main/resources/fabric.mod.json#L24-L26)
- [gradle.properties:11-13](file://mod/companion/gradle.properties#L11-L13)

### Java 21 缺失

现象：游戏无法启动，或编译时报 Java 版本过低、找不到 `java.net.http.HttpClient`。

原因：模组编译目标为 Java 21，清单也声明 `java>=21`，而运行环境使用旧版 JDK。

排查：

1. 检查 `build.gradle` 中 `options.release = 21`、`sourceCompatibility` 与 `targetCompatibility`。
2. 使用 JDK 21 或更高版本执行构建与运行。
3. 检查 Java 版本是否通过版本 JSON、Launch 参数或系统环境变量正确选择。

**本节来源**
- [fabric.mod.json:27](file://mod/companion/src/main/resources/fabric.mod.json#L27)
- [build.gradle:46-58](file://mod/companion/build.gradle#L46-L58)

### 映射冲突或未解引用

现象：运行时出现类找不到的错误，特别是涉及 Minecraft 类型、实体或 Fabric 客户端 API。

原因：

- 使用了错误的 Mojang 映射。
- Fabric API 版本与 Minecraft 版本不匹配。
- 未启用 Loom 的 remap。

排查：

1. 确认 `mappings loom.officialMojangMappings()` 已生效。
2. 检查 `fabric_api_version` 是否为 `0.116.17+1.21.1`。
3. 确认使用 `./gradlew build` 或 Loom 提供的 `remapJar`/`runClient` 任务链。
4. 清理 `.gradle` 与 `loom-cache` 后重新构建。

**本节来源**
- [build.gradle:27-40](file://mod/companion/build.gradle#L27-L40)
- [gradle.properties:10-18](file://mod/companion/gradle.properties#L10-L18)

### 模组未激活：无问候、无观察记录

现象：模组已加载，但没有与本地回环服务通信。

原因：`AuroraCompanionClient` 要求 `aurora.ai.port` 和 `aurora.ai.token` 同时非空。

排查：

1. 确认启动器确实注入了 JVM 参数。
2. 查看模组日志中是否存在“未由启动器注入”的信息。
3. 若手工运行测试，补充 `-Daurora.ai.port=...` 与 `-Daurora.ai.token=...`。

**本节来源**
- [AuroraCompanionClient.java:66-90](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L66-L90)

### 本地回环请求失败

现象：加入世界后没有问候，或观察到大量请求错误。

原因：`port` 指向的服务未启动、IP 不是 `127.0.0.1`，或服务端拒绝连接。

排查：

1. 用外部工具访问 `127.0.0.1:{port}` 验证服务可用性。
2. 确认令牌与玩家名的注入值与服务端期望一致。
3. 检查防火墙与代理设置是否干扰本地环回地址。

**本节来源**
- [AuroraCompanionClient.java:20-45](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L20-L45)

### 单人世界无实体 / 换维度后丢失小七

现象：单人世界看不到小七，或换维度后实体残留/消失。

原因：`CompanionServer.ensureCompanion` 只在同维度的 owned 列表中选择 keep，不在当前维度存在时才新建；`relocateForOwner` 用于迁移时合并随身物品；`removeFor` 在玩家退出时清理。

排查：

1. 确认 `ensureServerCompanion` 已被每 20 tick 调用一次（`onTick` 中的分支）。
2. 检查服务端是否成功创建实体（实体注册在 `AuroraCompanionMod`）。
3. 确认 `spawnNew` 的 `findSpawnSpot` 没有返回空位置，且 `addFreshEntity` 成功。

**本节来源**
- [CompanionServer.java:1-128](file://mod/companion/src/main/java/me/aurora/companion/CompanionServer.java#L1-L128)
- [AuroraCompanionClient.java:160-200](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L160-L200)

### 多人服务器中小七无法行动

现象：多人服务器上小七只跟随，不能收集物品或执行动作。

原因：多人场景中 `dispatchAction` 走 `handleGhostAction` 分支，仅支持 follow / stop / come / look / explore / auto 语义，其余动作会提示只能跟随、探索和聊天；原因是服务端未安装本模组，不存在 `CompanionServer`。

排查：

1. 确认是否确为多人服务器（`client.isSingleplayer()` 返回值）。
2. 如需完整动作能力，需在多人服务端安装本模组。
3. 多人回退时幽灵实体 id 固定为 `95270001`，避免与服务端真实实体冲突。

**本节来源**
- [AuroraCompanionClient.java:201-320](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L201-L320)

### 清单中版本号未更新

现象：构建产物的模组版本仍为占位符或与预期不符。

原因：`fabric.mod.json` 的 `version` 由 `processResources` 的 `expand` 替换；如果 Gradle 未执行该任务或输入属性缺失，替换可能未发生。

排查：

1. 确认 `gradle.properties` 中 `version` 已设置。
2. 确认 `processResources` 正在运行并被标记为依赖。
3. 使用 clean-build 重新生成清单后再发布。

**本节来源**
- [fabric.mod.json:3-4](file://mod/companion/src/main/resources/fabric.mod.json#L3-L4)
- [build.gradle:36-45](file://mod/companion/build.gradle#L36-L45)

### 清单未声明 main 入口点导致误解

现象：文档或调用方误以为存在 `entrypoints.main` 对应的服务端模组入口。

原因：当前清单只声明了 `entrypoints.client[0] = me.aurora.companion.AuroraCompanionClient`；`src/main` 中的类（`AuroraCompanionMod`、`CompanionServer`）是通过 `splitEnvironmentSourceSets()` 挂入同一模组条目，并非 `main` 入口。

排查：

1. 直接核对 `fabric.mod.json` 的 `entrypoints` 部分。
2. 阅读 `build.gradle` 的 `mods."aurora-companion"` 挂载方式。
3. 若需要新增 `main` 入口点，须同步修改清单与构建配置。

**本节来源**
- [fabric.mod.json:10-17](file://mod/companion/src/main/resources/fabric.mod.json#L10-L17)
- [build.gradle:18-26](file://mod/companion/build.gradle#L18-L26)

## 结论

Aurora Companion 是一个职责清晰、与启动器高度配合的客户端 Fabric 模组：

- 清单通过 `id=aurora-companion`、`environment=client`、`entrypoints.client` 与严格 `depends` 声明了模组的身份与运行边界；当前版本不声明 `entrypoints.main`，`main` 源集中的类仅作为公共代码参与模组条目。
- `version=${version}` 体现了构建期注入的工程实践，使同一源码树可生成不同发布编号的模组。
- `AuroraCompanionMod` 充当主源集最小化占位（实体注册 + 日志），真实交互集中在 `AuroraCompanionClient`。
- `CompanionServer` 是运行时的集成服务端桥接面：单人世界由集成服务端驱动真实的小七实体，玩家完全自主，模组不再模拟按键；多人服务器则退化为本地幽灵实体。
- 模组把 JVM 注入参数作为与启动器协作的唯一契约，从而把安全敏感的网络对接委托给启动器。
- 对于版本、Loader、Java 与映射等环境约束，模组既有静态 `fabric.mod.json` 约束，也有构建脚本的目标强制，形成双重保障。

开发者在定位该模组时，可以先从 `fabric.mod.json` 与 `build.gradle` 确认环境契约，再阅读 `AuroraCompanionClient` 中的 `onInitializeClient()` 与 `onTick()`，最后结合 `CompanionServer` 理解单人对局下的真实实体驱动路径，即可完整把握它在“玩家行为 → 观察缓冲 → 本地回环服务 → 大模型 → 消息与动作反馈”链路中的作用。