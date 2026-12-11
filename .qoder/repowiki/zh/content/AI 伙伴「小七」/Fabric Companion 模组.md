# Fabric 版 Aurora Companion 模组技术文档

<cite>
**本文档引用的文件**   
- [AuroraCompanionMod.java](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java)
- [AuroraCompanionClient.java](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java)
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

Aurora Companion（“小七”）是 Aurora 启动器配套的 Minecraft 游戏内 AI 伙伴模组。它采用 **Fabric 加载器**，仅运行在客户端侧，通过启动器注入的 JVM 参数获取本地回环服务地址与令牌，进而把玩家的观察事件（聊天、死亡、受伤、维度切换等）以及玩家主动提问发送到启动器侧的 HTTP 服务，由大模型生成回复并回显到游戏聊天框中。

模组的设计要点包括：

- **纯客户端模组**：`fabric.mod.json` 中 `environment` 声明为 `client`，服务端无需部署任何代码。
- **启动器驱动**：模组的端口号、认证令牌、玩家名均由启动器以 `-Daurora.ai.*` 系统属性的方式传入。
- **AI 人格**：模组本身没有真正意识，也不会替玩家操作游戏，所有对话能力来源于启动器侧调用 OpenAI 兼容接口。
- **自动安装**：启动器可根据实例的加载器（Fabric / Forge）与 Minecraft 版本号，自动挑选对应 jar 包写入实例 `game/mods/` 目录。

## 项目结构

Fabric 版 Companion 模组位于 `mod/companion/` 目录，是一个标准的 Loom + Gradle 工程，源码按环境拆分到 `main` 与 `client` 两个 source set。

```mermaid
graph TB
    subgraph "mod/companion"
        main["src/main/java<br/>主入口类"]
        client["src/client/java<br/>客户端逻辑"]
        resources["src/main/resources<br/>fabric.mod.json"]
        build_cfg["build.gradle<br/>gradle.properties<br/>settings.gradle"]
    end

    subgraph "src-tauri (启动器)"
        ai_rs["ai.rs<br/>回环服务 + 模组安装"]
        launch_rs["launch.rs<br/>启动管线"]
        lib_rs["lib.rs<br/>Tauri Command 编排"]
    end

    main --> client
    resources --> main
    build_cfg --> main
    build_cfg --> client
    ai_rs --> lib_rs
    lib_rs --> launch_rs
    ai_rs -.->|"注入 -Daurora.ai.* 参数"| main
    ai_rs -.->|"下载 JAR 到 mods/"| resources
```

**图表来源**
- [AuroraCompanionMod.java:1-17](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java#L1-L17)
- [AuroraCompanionClient.java:1-60](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L1-L60)
- [fabric.mod.json:1-28](file://mod/companion/src/main/resources/fabric.mod.json#L1-L28)
- [ai.rs:1-160](file://src-tauri/src/ai.rs#L1-L160)

**本节来源**
- [AuroraCompanionMod.java:1-17](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java#L1-L17)
- [fabric.mod.json:1-28](file://mod/companion/src/main/resources/fabric.mod.json#L1-L28)

## 核心组件

### 模组入口 — `AuroraCompanionMod`

该类实现了 Fabric 的 `ModInitializer` 接口，但**不实现任何初始化逻辑**。它的职责是提供一个空实现的 `onInitialize()`，并通过 SLF4J 打印一条日志，确认模组已加载——真正的客户端驱动全部由 `AuroraCompanionClient` 承担。这是典型的“只读型入口”模式，让 Fabric 加载器能够正常探测并加载模组。

该类的关键设计点：

- 使用固定的 logger 名称 `"aurora-companion"`，便于在控制台输出中过滤。
- `onInitialize()` 体量为常量级时间复杂度 O(1)，无 I/O、无网络访问。

**本节来源**
- [AuroraCompanionMod.java:1-17](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java#L1-L17)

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
| 实体跟随者 | 单人模式下创建一个名为“小七”的 Allay 实体围绕玩家环绕行走 |
| 本地 HTTP 通信 | 使用 Java `HttpClient` 向 `http://127.0.0.1:<port>` 发起 `/observe`、`/chat`、`/hello` 请求 |

关键常量定义如下：

| 常量 | 值 | 作用 |
| --- | --- | --- |
| `PREFIX` | `"#ai"` | 私聊指令前缀 |
| `COMPANION_ENTITY_ID` | `95270001` | 跟随实体的唯一标识 |
| `OBSERVE_FLUSH_TICKS` | `400` | 约每 20 秒（tick=20）批量刷新一次观察事件 |
| `MAX_BUFFER` | `40` | 事件环形缓冲区最大条目数 |

**本节来源**
- [AuroraCompanionClient.java:1-60](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L1-L60)
- [AuroraCompanionClient.java:61-135](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L61-L135)

### 模组元数据 — `fabric.mod.json`

该 JSON 文件定义了模组的身份信息与依赖约束。

| 字段 | 取值 | 含义 |
| --- | --- | --- |
| `schemaVersion` | `1` | 元数据 Schema 版本 |
| `id` | `"aurora-companion"` | Fabric 模组 ID |
| `version` | `"${version}"` | 由 Gradle 占位符替换为实际版本 |
| `name` | `"Aurora Companion"` | 显示名称 |
| `description` | 详见原文 | 中文描述 |
| `authors` | `["SevenZeroMeowTeam"]` | 作者列表 |
| `environment` | `"client"` | **仅客户端生效** |
| `entrypoints.client` | `me.aurora.companion.AuroraCompanionClient` | 客户端初始化入口 |
| `depends.fabricloader` | `">=0.20.0"` | Fabric Loader 最低要求 |
| `depends.fabric-api` | `"*"` | 需要 Fabric API |
| `depends.minecraft` | `"~1.21.1"` | 匹配 1.21.1 系列（含补丁修复） |
| `depends.java` | `">=21"` | 最低 Java 21 |

**本节来源**
- [fabric.mod.json:1-28](file://mod/companion/src/main/resources/fabric.mod.json#L1-L28)

## 架构总览

下图展示了启动器、回环服务与游戏内模组三者的交互关系。

```mermaid
sequenceDiagram
    participant User as "玩家"
    participant Game as "Minecraft 客户端"
    participant Mod as "AuroraCompanionClient"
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
    Server-->>Mod: {reply}
    Mod->>Game: 在聊天框输出回复

    Note over Mod,Server: 后台持续上报观察事件
    loop 每 OBSERVE_FLUSH_TICKS 次 tick
        Mod->>Mod: 收集死亡/受伤/维度切换/聊天等事件
        Mod->>Server: POST /observe {player, position, health, eventsJson}
        Server-->>Mod: {remark}
        Mod->>Game: 如有 remark 则播报
    end
```

**图表来源**
- [AuroraCompanionClient.java:61-135](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L61-L135)
- [AuroraCompanionClient.java:201-295](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L201-L295)
- [ai.rs:80-160](file://src-tauri/src/ai.rs#L80-L160)

### 模组内部数据流

模组的观察事件通过一个线程安全的队列缓冲，再在 tick 间隔触发批量 flush 上传。

```mermaid
flowchart TD
    Start(["tick 循环"]) --> CheckWorld{"inWorld 且 player/level 有效?"}
    CheckWorld -->|否| End(["结束本次 tick"])
    CheckWorld -->|是| HealthCheck["检测生命值变化"]
    HealthCheck --> DimCheck["检测维度切换"]
    DimCheck --> Follow["更新跟随实体位置"]
    Follow --> FlushCheck{"tickCounter % 400 == 0?"}
    FlushCheck -->|是| Flush["flushObservations()<br/>拼接 eventsJson"]
    FlushCheck -->|否| End
    Flush --> Post["POST /observe"]
    Post --> ReplyCheck{"有 remark ?"}
    ReplyCheck -->|是| Say["say() 输出到聊天"]
    ReplyCheck -->|否| End
    Say --> End
    End --> NextTick(["下一帧"])
```

**图表来源**
- [AuroraCompanionClient.java:136-200](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L136-L200)
- [AuroraCompanionClient.java:201-235](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L201-L235)

## 详细组件分析

### 模组入口类 `AuroraCompanionMod`

该类是最轻量的组件，仅作 Fabric 加载契约的占位实现。其方法签名与行为均符合 `net.fabricmc.api.ModInitializer` 契约。

```mermaid
classDiagram
    class AuroraCompanionMod {
        +LOGGER : Logger
        +onInitialize() void
    }
    class ModInitializer {
        <<interface>>
        +onInitialize() void
    }
    AuroraCompanionMod ..|> ModInitializer : "实现"
```

**图表来源**
- [AuroraCompanionMod.java:1-17](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java#L1-L17)

### 客户端类 `AuroraCompanionClient`

该类承载了模组的全部运行时逻辑，包含 HTTP 客户端、事件缓冲、实体管理等成员变量。

```mermaid
classDiagram
    class AuroraCompanionClient {
        -GSON : Gson
        -LOGGER : Logger
        -PORT_PREFIX : String
        -COMPANION_ENTITY_ID : int
        -OBSERVE_FLUSH_TICKS : int
        -MAX_BUFFER : int
        -http : HttpClient
        -port : String
        -token : String
        -playerName : String
        -active : boolean
        -inWorld : boolean
        -awaitingReply : boolean
        -eventBuffer : ArrayDeque~String~
        -follower : Allay
        +onInitializeClient() void
        +onTick(Minecraft) void
        +ask(String) void
        +flushObservations(Minecraft) void
        +post(String, JsonObject) CompletableFuture~JsonObject~
        +say(String) void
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
- [AuroraCompanionClient.java:1-60](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L1-L60)
- [AuroraCompanionClient.java:236-295](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L236-L295)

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
- [AuroraCompanionClient.java:180-235](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L180-L235)

### 实体跟随者

单人游戏中，模组会创建一个名为“小七”的 Allay 实体，将其 `NoAi` 设为 true（不触发 AI），`Silent` 设为 true（不发声）。随后在每次 tick 中根据当前 tick 计数器计算环绕坐标，使其实体始终绕玩家旋转移动，并根据玩家视线方向调整实体朝向。

**本节来源**
- [AuroraCompanionClient.java:136-180](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L136-L180)

## 依赖关系分析

```mermaid
graph TB
    fabric_mod_json["fabric.mod.json<br/>depends 声明"] --> minecraft["minecraft ~1.21.1"]
    fabric_mod_json --> fabric_loader["fabric-loader >=0.20.0"]
    fabric_mod_json --> fabric_api["fabric-api *"]
    fabric_mod_json --> java["java >=21"]

    build_gradle["build.gradle"] --> lomo_plugin["fabric-loom-remap"]
    build_gradle --> mc_dep["com.mojang:minecraft:${minecraft_version}"]
    build_gradle --> loader_dep["net.fabricmc:fabric-loader:${loader_version}"]
    build_gradle --> api_dep["fabric-api:${fabric_api_version}"]

    gradle_props["gradle.properties"] --> mc_ver["minecraft_version=1.21.1"]
    gradle_props --> loader_ver["loader_version=0.20.1"]
    gradle_props --> api_ver["fabric_api_version=0.116.17+1.21.1"]
    gradle_props --> jdk_ver["Java 21"]

    ai_rs["ai.rs"] --> companion_pkg["CompanionPackage[] 版本映射表"]
```

**图表来源**
- [fabric.mod.json:1-28](file://mod/companion/src/main/resources/fabric.mod.json#L1-L28)
- [build.gradle:1-82](file://mod/companion/build.gradle#L1-L82)
- [gradle.properties:1-18](file://mod/companion/gradle.properties#L1-L18)
- [ai.rs:530-600](file://src-tauri/src/ai.rs#L530-L600)

**本节来源**
- [fabric.mod.json:1-28](file://mod/companion/src/main/resources/fabric.mod.json#L1-L28)
- [build.gradle:1-82](file://mod/companion/build.gradle#L1-L82)
- [gradle.properties:1-18](file://mod/companion/gradle.properties#L1-L18)

## 构建与发布

### 构建方式

模组使用 Gradle + Fabric Loom 插件构建，产物为可直装进 `mods/` 目录的普通 Jar 包。

常用命令：

```
./gradlew build          # 编译 + 测试（Windows 用 gradlew.bat）
./gradlew build -Pproject.version=1.0.1   # 指定版本号
```

`processResources` 任务会把 `fabric.mod.json` 中的 `${version}` 占位符替换为 `project.version`。同时 `tasks.withType(JavaCompile).configureEach { it.options.release = 21 }` 强制使用 Java 21 目标字节码。

**本节来源**
- [build.gradle:40-82](file://mod/companion/build.gradle#L40-L82)

### 版本与属性

| 配置文件 | 键 | 值 | 说明 |
| --- | --- | --- | --- |
| `gradle.properties` | `minecraft_version` | `1.21.1` | Minecraft 版本号 |
| `gradle.properties` | `loader_version` | `0.20.1` | Fabric Loader 版本 |
| `gradle.properties` | `loom_version` | `1.19-SNAPSHOT` | Loom 插件版本 |
| `gradle.properties` | `fabric_api_version` | `0.116.17+1.21.1` | Fabric API 版本 |
| `gradle.properties` | `version` | `1.0.0` | 模组版本 |
| `gradle.properties` | `archives_base_name` | `aurora-companion` | 输出 jar 文件名前缀 |

**本节来源**
- [gradle.properties:1-18](file://mod/companion/gradle.properties#L1-L18)

### 典型 `fabric.mod.json` 配置样例

以下为一个最小可用的 Fabric 模组元数据片段（展示必需字段与依赖段写法，具体数值需与 `gradle.properties` 对齐）：

- `id`：模组唯一标识，建议以小写字母、连字符组成。
- `version`：由 Gradle 在资源处理阶段填充，保持 `${version}` 形式。
- `environment`：设为 `client`，避免服务端误加载。
- `entrypoints.client`：指向 `ClientModInitializer` 的实现类。
- `depends.minecraft`：使用波浪号语法 `~X.Y.Z` 表示匹配主版本 + 次要版本下的补丁升级，避免跨主版本冲突。

**本节来源**
- [fabric.mod.json:1-28](file://mod/companion/src/main/resources/fabric.mod.json#L1-L28)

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

### 日志与定位

- **模组侧日志**：通过固定 logger 名称 `aurora-companion` 输出，可在控制台快速过滤。例如“模组已加载”“伙伴保持沉默”“请求失败”等。
- **启动器侧日志**：通过 Tauri `ai-log` 事件推送 `[AI] 伙伴服务已就绪：127.0.0.1:<port>`；服务启动失败则通过 `game-log` 事件推送错误。
- **失败兜底**：HTTP 请求异常时，`post()` 会记录 warn 级别日志并返回空 `JsonObject`，模组端据此显示“联系不上思绪：检查启动器 AI 设置”，而不是崩溃。

**本节来源**
- [AuroraCompanionClient.java:61-75](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L61-L75)
- [AuroraCompanionClient.java:236-295](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L236-L295)
- [ai.rs:80-160](file://src-tauri/src/ai.rs#L80-L160)
- [lib.rs:3650-3720](file://src-tauri/src/lib.rs#L3650-L3720)

## 总结

Fabric 版 Aurora Companion 模组遵循“最小化模组、最大化启动器”的设计理念：模组自身只做轻量级的客户端观察与本地 HTTP 通信，所有大模型能力与安全凭据都集中在启动器侧。这一分工带来若干好处：

- **零服务端成本**：模组声明 `environment=client`，无需搭建任何服务端代码。
- **高可扩展性**：新增 MC 版本只需在 `COMPANION_PACKAGES` 中添加映射项即可。
- **强安全保障**：JAR 包通过 HTTPS + 魔数头 + SHA-256 三重校验，禁止不可信主机。
- **良好的容错**：模组与服务端任一环节异常都不会导致游戏崩溃，均以友好的聊天提示反馈。

开发者在扩展时需注意：修改 AI 交互逻辑应优先改动 `ai.rs`；修改模组行为时应同时确保 `fabric.mod.json` 的依赖约束与 `gradle.properties` 的版本保持一致。

[本小节为总结性内容，不涉及具体文件分析，故不列出章节来源]