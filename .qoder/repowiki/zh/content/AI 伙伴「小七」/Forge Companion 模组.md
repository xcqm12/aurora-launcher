# Forge Companion 模组

<cite>
**本文档引用的文件**
- [AuroraCompanionMod.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java)
- [ClientCompanion.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java)
- [mods.toml](file://mod/companion-forge/src/main/resources/META-INF/mods.toml)
- [build.gradle（Forge）](file://mod/companion-forge/build.gradle)
- [gradle.properties（Forge）](file://mod/companion-forge/gradle.properties)
- [AuroraCompanionMod.java（Fabric）](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java)
- [AuroraCompanionClient.java（Fabric）](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java)
- [ai.rs](file://src-tauri/src/ai.rs)
- [launch.rs](file://src-tauri/src/launch.rs)
</cite>

## 目录
1. [简介](#简介)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [组件详解](#组件详解)
6. [依赖关系分析](#依赖关系分析)
7. [性能考量](#性能考量)
8. [兼容性说明与常见问题](#兼容性说明与常见问题)
9. [结论](#结论)
10. [附录：构建与调试要点](#附录构建与调试要点)

## 简介

Aurora Companion「小七」是 Aurora 启动器配套的游戏内 AI 伙伴模组。它在玩家进入世界时随同出现，观察玩家操作（聊天内容、生命值变化、维度切换等），并通过本地回环服务与启动器内的 LLM 代理对话——玩家在聊天框输入以 `#ai` 开头的消息即可提问。

本技术文档聚焦 **Forge 版 Companion 模组**（位于 `mod/companion-forge`），并与其 Fabric 版（`mod/companion`）及启动器侧（`src-tauri`）进行对照，涵盖模组入口注册、聊天命令解析转发、数据交互方式、编译配置要点、差异对照表以及 1.20.1 兼容性说明与常见故障排查。

「自我意识」是角色扮演设定：小七有名字、性格和对玩家习惯的记忆，但它并不真的拥有意识，也不会替玩家操作游戏——它只观察、陪伴和聊天，所有游戏操作仍由玩家自己完成。

## 项目结构

Forge 版 Companion 采用标准的 Forge 项目布局，模块目录为 `mod/companion-forge`，其核心结构如下：

```mermaid
graph TB
    subgraph "mod/companion-forge"
        CFG["gradle.properties<br/>版本号 / group / archives_base_name"]
        BUILD["build.gradle<br/>ForgeGradle + mappings<br/>Java 17 / UTF-8 / reobfJar"]
        TOML["META-INF/mods.toml<br/>modId / 依赖声明 side=CLIENT"]
        modjava["src/main/java/me/aurora/companion/forge/<br/>AuroraCompanionMod.java<br/>ClientCompanion.java"]
        mcmeta["resources/pack.mcmeta"]
    end
    subgraph "mod/companion（Fabric 参照）"
        fab_mod["AuroraCompanionMod.java"]
        fab_client["AuroraCompanionClient.java"]
        fab_json["fabric.mod.json"]
    end
    subgraph "src-tauri（启动器侧）"
        ai_rs["ai.rs<br/>ensure_server / jvm_args<br/>AiSettingsView"]
        launch_rs["launch.rs<br/>LaunchContext.ai_args"]
    end
    CFG --> BUILD
    BUILD --> TOML
    BUILD --> modjava
    modjava --> TOML
    ai_rs -.->|"注入 -Daurora.ai.* JVM 属性"| modjava
    fab_client -.->|"逻辑等价"| modjava
```

**图表来源**
- [build.gradle（Forge）:1-63](file://mod/companion-forge/build.gradle#L1-L63)
- [gradle.properties（Forge）:1-14](file://mod/companion-forge/gradle.properties#L1-L14)
- [mods.toml:1-31](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L1-L31)
- [AuroraCompanionMod.java:1-22](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java#L1-L22)
- [ClientCompanion.java:1-324](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L1-L324)

**Section sources**
- [build.gradle（Forge）:1-63](file://mod/companion-forge/build.gradle#L1-L63)
- [gradle.properties（Forge）:1-14](file://mod/companion-forge/gradle.properties#L1-L14)

## 核心组件

Forge 版仅包含两个 Java 源文件，职责清晰分离：

| 组件 | 文件 | 职责 |
| --- | --- | --- |
| 模组入口 | [AuroraCompanionMod.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java) | 使用 `@Mod` 注解注册模组 ID；在构造函数中通过 `FMLEnvironment.dist.isClient()` 判断仅客户端加载，并调用 `ClientCompanion.init()` |
| 客户端主体 | [ClientCompanion.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java) | 读取启动器注入的 JVM 属性、注册 FML 事件总线监听器、实现 `#ai` 命令拦截转发、观察事件缓冲上报、跟随实体（Allay）绘制、HTTP 本地回环通信 |

模组的运行时行为完全由 `ClientCompanion.init()` 驱动：若启动器未注入 `-Daurora.ai.port` 或 `-Daurora.ai.token`，则记录日志并保持沉默，不阻塞游戏运行。

**Section sources**
- [AuroraCompanionMod.java:1-22](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java#L1-L22)
- [ClientCompanion.java:1-110](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L1-L110)

## 架构总览

Forge 版 Companion 与启动器之间采用「纯 HTTP 本地回环」设计，不涉及网络端口暴露：

```mermaid
graph LR
    subgraph "JVM 进程（Minecraft 客户端）"
        MC["Minecraft 客户端"]
        MOD["AuroraCompanionMod（@Mod 入口）"]
        CC["ClientCompanion<br/>事件总线 / 观察上报 / #ai 转发"]
    end
    subgraph "同源浏览器策略"
        LOOP["http://127.0.0.1:<port>"]
    end
    subgraph "Aurora 启动器（Tauri/Rust）"
        Svc["AI 本地服务<br/>accept_loop()"]
        LLM["LLM 代理<br/>OpenAI 兼容接口"]
        MEM["data_dir/ai/memory/<player>.json<br/>记忆持久化"]
    end
    MOD --> MC
    CC --> LOOP
    LOOP --> Svc
    Svc --> LLM
    Svc --> MEM
    Svc -.->|"回复 remark/reply"| MC
    CC --"抛出异常时提示"<-.-> MC
```

**图表来源**
- [ClientCompanion.java:110-324](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L110-L324)
- [ai.rs:1-200](file://src-tauri/src/ai.rs#L1-L200)
- [launch.rs:3933-3941](file://src-tauri/src/launch.rs#L3933-L3941)

### 关键流程时序

```mermaid
sequenceDiagram
    participant JVM as "JVM"
    participant Mod as "AuroraCompanionMod"
    participant CC as "ClientCompanion"
    participant Bus as "FML EVENT_BUS"
    participant Net as "HTTP 127.0.0.1:port"
    participant Tauri as "Tauri AI 服务"

    JVM->>Mod: new AuroraCompanionMod()
    Mod->>CC: init()
    CC->>CC: 读取 -Daurora.ai.port/token/player
    alt 端口/令牌为空
        CC-->>JVM: 记录日志并静默退出
    else 配置有效
        CC->>Bus: register(Object)
        Note over CC,Bus: 注册 onClientChat / onChatReceived<br/>onLoggingIn / onLoggingOut / onClientTick
        CC-->>JVM: active=true
        Bus->>CC: onLoggingIn
        CC->>Net: POST /hello {player, singleplayer}
        Net->>Tauri: 回环请求
        Tauri-->>Net: {greeting}
        Net-->>CC: 回调 -> say(greeting)
        note over CC,Tauri: 此后每 400 tick 批量上报观察事件
    end
```

**图表来源**
- [AuroraCompanionMod.java:12-22](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java#L12-L22)
- [ClientCompanion.java:58-110](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L58-L110)
- [ClientCompanion.java:260-324](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L260-L324)
- [ai.rs:70-140](file://src-tauri/src/ai.rs#L70-L140)

## 组件详解

### AuroraCompanionMod：Forge 模组入口

入口类使用 `net.minecraftforge.fml.common.Mod` 注解，模组 ID 常量定义在类内部。构造函数内通过 `FMLEnvironment.dist.isClient()` 做环境判别，确保只在客户端侧初始化 `ClientCompanion`——这与 Fabric 版的 `environment=client` 语义保持一致。

关键点：
- 不持有静态实例引用，生命周期由 FML 管理；
- 除 `init()` 调用外不做任何注册，把全部运行时行为交给 `ClientCompanion`。

**Section sources**
- [AuroraCompanionMod.java:1-22](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java#L1-L22)

### ClientCompanion：客户端主体

该类是一个 `final` 工具类（私有构造），以静态字段集中管理状态，包括：`active`、`inWorld`、`awaitingReply`、事件缓冲 `eventBuffer`、跟随实体 `follower`，以及一个共享的 `HttpClient`（连接超时 5 秒）。

#### 初始化与 JVM 属性注入

`init()` 负责：
1. 从系统属性读取 `aurora.ai.port`、`aurora.ai.token`、`aurora.ai.player`，默认值分别为空串、空串、`Player`；
2. 计算 `active = !port.isEmpty() && !token.isEmpty()`，失败时直接返回并输出提示信息；
3. 通过 `MinecraftForge.EVENT_BUS.register(new Object(){ ... })` 一次性注册五个匿名监听器对象，利用 Java 匿名类的 `@SubscribeEvent` 方法名约定完成事件绑定。

这种「匿名对象 + 反射注册」写法是 Forge 在不引入额外包的前提下快速注册多事件的常用技巧。

**Section sources**
- [ClientCompanion.java:58-110](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L58-L110)

#### 聊天命令 `#ai` 的解析与转发

`ClientChatEvent` 监听器以 `EventPriority.HIGHEST` 优先级注册，确保能先于其他插件处理聊天事件：
- 若在世界内且消息以 `#ai` 开头，截取剩余部分作为问题；
- 非空时调用 `ask(question)`；
- 最后 `event.setCanceled(true)` 阻断原消息上屏，避免重复显示；
- 普通聊天消息则写入 `record("聊天", message)` 作为观察素材。

`ask()` 实现了防抖与排队语义：
- 若已处于等待回复状态（`awaitingReply == true`），立即输出「小七还在想上一句话，稍等…」；
- 否则置位 `awaitingReply`，先输出「小七正在思考…」，再 POST `/chat`；
- 成功回调中根据 `reply` 是否为空分别输出回答或走神提示，并复位 `awaitingReply`；
- 异常分支输出「检查启动器 AI 设置」并复位标志位。

```mermaid
flowchart TD
    Start(["收到 Chat 事件"]) --> CheckWorld{"在世界内？"}
    CheckWorld -->|否| RecordChat["record 聊天 → 观察缓冲"]
    CheckWorld -->|是| Prefix{"消息以 #ai 开头？"}
    Prefix -->|否| RecordChat
    Prefix -->|是| Trim["截取 #ai 之后文本并去空白"]
    Trim --> NonEmpty{"问题非空？"}
    NonEmpty -->|否| Cancel["setCanceled(true) 后返回"]
    NonEmpty -->|是| Ask["ask(question)"]
    Ask --> Waiting{"正在等待回复？"}
    Waiting -->|是| Busy["说：小七还在想上一句话…"] --> Cancel
    Waiting -->|否| Thinking[" awaitingReply=true<br/>说：小七正在思考…"]
    Thinking --> PostChat["POST /chat {player, message}"]
    PostChat --> Ok{"请求成功？"}
    Ok -->|是| Reply["根据 reply 决定是否说回答"] --> Reset["awaitingReply=false"] --> Cancel
    Ok -->|否| Error["说：联系不上思绪…<br/>检查启动器 AI 设置"] --> Cancel
    RecordChat --> End(["事件结束"])
    Cancel --> End
    Reset --> End
```

**图表来源**
- [ClientCompanion.java:64-90](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L64-L90)
- [ClientCompanion.java:260-286](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L260-L286)

#### 观察事件缓冲与批量上报

`record(type, detail)` 将事件按 `type\|detail` 格式追加到容量上限为 `MAX_BUFFER = 40` 的 `ArrayDeque`；当超出上限时丢弃最旧的一条（先进先出），并加锁保护并发安全。

`flushObservations(Minecraft)` 每 400 tick（`OBSERVE_FLUSH_TICKS`）且在缓冲非空时触发：
- 复制缓冲并清空，避免长时间持锁；
- 组装 JSON 对象 `{player, position, health, eventsJson}`，其中 `eventsJson` 是手动拼接的 JSON 数组字符串（对 `\` 和 `"` 做转义）；
- POST `/observe`，成功后提取 `remark` 字段并通过 `say()` 播报。

`onTick()` 中还维护了生命周期观察：
- 生命值为 0 且上一条大于 0 时记录「死亡」；
- 生命值一次下降超过 4 时记录「受伤」；
- 维度标识变化时记录「维度切换」。

**Section sources**
- [ClientCompanion.java:112-200](file://mod/companion-forge/src/main/java/me/auroma/companion/forge/ClientCompanion.java#L112-L200)
- [ClientCompanion.java:202-260](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L202-L260)

#### 跟随实体（单机 Allay）

仅在 `isSingleplayer()` 时生成 `Allay` 实体：
- 固定实体 ID `COMPANION_ENTITY_ID = 95270001`，避免与真实实体冲突；
- 设置 `NoAI`、`Silent`，并赋予自定义名称 `«小七»` 可见；
- Forge 版本通过 `putNonPlayerEntity(id, entity)` 加入世界，源码注释指出 `ClientLevel.addEntity` 在 1.20.1 为 private 成员；
- 每个 tick 计算环绕锚点（基于 `tickCounter` 的正余弦），并朝向玩家视线方向旋转。

该功能使单机模式下玩家能看到一个围绕自身移动的小伴生实体。

#### 与本地服务的 HTTP 通信

`post(path, body)` 统一发起请求：
- 目标地址 `http://127.0.0.1:{port}{path}`；
- 请求头携带 `Authorization: Bearer {token}` 与 `Content-Type: application/json`；
- 30 秒超时；
- 响应体反序列化为 `JsonObject`；
- 失败时写 Warn 日志并返回空 `JsonObject`（上层据此判断无回复）。

`stringField(obj, field)` 是安全的字段取值辅助，空对象或空字段均返回空串。

**Section sources**
- [ClientCompanion.java:286-324](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L286-L324)

## 依赖关系分析

Forge 版本的依赖声明集中在 `mods.toml` 与 `build.gradle` 两处。

```mermaid
graph TB
    FG["ForgeGradle 6.x"]
    MCP["Mojang Official Mappings"]
    MC["Minecraft 1.20.1"]
    FORGE["net.minecraftforge:forge:1.20.1-47.4.28"]
    MOD["aurora-companion-forge.jar"]
    JDK["JDK 17（强制语言等级）"]
    GSON["Gson（运行时）"]
    SLF4J["SLF4J（Logger）"]

    FG --> FORGE
    FG --> MCP
    FORGE --> MC
    MOD --> FORGE
    MOD --> JDK
    MOD --> GSON
    MOD --> SLF4J
```

**图表来源**
- [build.gradle（Forge）:1-63](file://mod/companion-forge/build.gradle#L1-L63)
- [gradle.properties（Forge）:1-14](file://mod/companion-forge/gradle.properties#L1-L14)
- [mods.toml:1-31](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L1-L31)

| 依赖项 | 声明位置 | 版本约束 | 作用 |
| --- | --- | --- | --- |
| Forge 模组加载器 | [mods.toml:1-5](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L1-L5) | `loaderVersion="[47,)"` | 要求 Forge 47+ |
| Forge 运行时 | [mods.toml:18-22](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L18-L22) | `[47,)`，`side="CLIENT"` | 强制客户端依赖 |
| Minecraft | [mods.toml:24-28](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L24-L28) | `[1.20.1,1.21)` | 限定主版本区间 |
| Forge 依赖库 | [build.gradle:43](file://mod/companion-forge/build.gradle#L43) | `${minecraft_version}-${forge_version}` | `1.20.1-47.4.28` |
| ForgeGradle | [build.gradle:3-7](file://mod/companion-forge/build.gradle#L3-L7) | `[6.0,6.2)` | 构建脚本依赖 |
| Mappings | [build.gradle:36-39](file://mod/companion-forge/build.gradle#L36-L39) | `channel='official'` | 官方映射，与 Fabric 版一致 |
| Java | [build.gradle:24](file://mod/companion-forge/build.gradle#L24) | 17 | 源码编译等级 |

**Section sources**
- [mods.toml:1-31](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L1-L31)
- [build.gradle（Forge）:1-63](file://mod/companion-forge/build.gradle#L1-L63)
- [gradle.properties（Forge）:1-14](file://mod/companion-forge/gradle.properties#L1-L14)

## 性能考量

- **观察事件批量上报**：`OBSERVE_FLUSH_TICKS = 400` 使得即使每秒大量聊天消息，也最多每 20 秒发送一次 `/observe`，避免过度请求。
- **环形缓冲**：`eventBuffer` 最大 40 条，超出即丢弃最旧者，内存占用恒定。
- **异步 HTTP**：`HttpClient.sendAsync` 配合 `CompletableFuture`，不阻塞渲染线程；仅在 tick 末尾执行副作用。
- **单例 HttpClient**：类级别 `static final` 实例复用连接，减少握手开销。
- **连接超时而不断开主流程**：网络错误仅记 Warn 日志并返回空对象，保证游戏可继续游玩。
- **JVM 堆分配**：Gradle 默认 `-Xmx3G`，避免大型 world 下 GC 抖动。

[本节为通用指导，不涉及具体代码片段]

## 兼容性说明与常见问题

### Forge 1.20.1 兼容性

- Minecraft 版本：`gradle.properties` 中 `minecraft_version=1.20.1`，`mods.toml` 中 `versionRange="1.20.1,1.21)"`。
- Forge 版本：`forge_version=47.4.28`，对应 `net.minecraftforge:forge:1.20.1-47.4.28`。
- Mappings：使用 Mojang 官方映射（`channel: 'official'`），与 Fabric 版同一套类名体系，保证 `Allay`、`ClientLevel` 等 API 一致。
- 源码编码：`JavaCompile.options.encoding = 'UTF-8'` 且 `processResources.filteringCharset = 'UTF-8'`，用于规避 Windows javac 默认 GBK 导致的中文乱码。
- 实体注册差异：Forge 1.20.1 中 `ClientLevel.addEntity` 为 `private`，改用公开等价方法 `putNonPlayerEntity(int id, Entity)`；Fabric 版则可直接调用 `addEntity`。

### Forge 版本冲突

**症状**：模组无法加载或提示 `modLoader` 版本不匹配。

**原因**：`mods.toml` 声明 `loaderVersion="[47,)"` 与 `[[dependencies.aurora_companion]]` 中 `modId="forge"`、`versionRange="[47,)"`，若服务端或其他模组安装了低于 47 的 Forge 内核会出现校验失败。

**排查**：
1. 检查 `launcher logs` 中 `modLoader` / `loaderVersion` 相关警告行；
2. 确认游戏实际使用的 Forge 主版本不低于 47（与 `1.20.1-47.4.28` 对应）；
3. 排除混用 Fabric 与 Forge 实例的情况。

### 模组重复注册

**症状**：同时安装 Fabric 版与 Forge 版导致加载异常。

**原因**：两者共享相同的 `modId` 字符串 `aurora_companion`，但被各自加载器识别。Forge 的 `mods.toml` 与 Fabric 的 `fabric.mod.json` 分别定义同名模组。

**排查**：
1. 确保单个实例只使用一种加载器（Forge 或 Fabric），不要混装；
2. 检查 `mods.toml` 与 `fabric.mod.json` 是否在同一 `mods` 目录下共存；
3. 清理 `mods` 目录中非当前加载器的 jar 包后再启动。

### AI 服务未启动

**症状**：聊天框反复出现「小七暂时联系不上思绪：检查启动器 AI 设置」。

**原因**：`-Daurora.ai.port` 或 `-Daurora.ai.token` 未由启动器注入，或回环服务绑定端口失败。

**排查**：
1. 查看控制台日志中的 `Aurora AI 未由启动器注入（-Daurora.ai.port/token 缺失），伙伴保持沉默` 或 `Aurora Companion active: 127.0.0.1:{port} player={name}`；
2. 确认 Tauri 侧 `ensure_server()` 返回的 `jvm_args()` 已成功拼装并传递；
3. 在 Tauri 前端日志中查找 `[AI] 伙伴服务已就绪：127.0.0.1:{port}` 确认端口。

**Section sources**
- [gradle.properties（Forge）:1-14](file://mod/companion-forge/gradle.properties#L1-L14)
- [mods.toml:1-31](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L1-L31)
- [ClientCompanion.java:58-70](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L58-L70)
- [ClientCompanion.java:286-324](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L286-L324)
- [ai.rs:70-140](file://src-tauri/src/ai.rs#L70-L140)

## 结论

Forge 版 Companion 模组遵循最小侵入原则：模组入口仅负责声明 ID 与客户端分派，所有运行时逻辑集中在 `ClientCompanion` 中。它以 JVM 系统属性作为与启动器的唯一契约，通过本地回环 HTTP 与 Tauri AI 服务对话；`#ai` 聊天命令以最高优先级拦截并转发，观察事件以定时批量方式上报，既保证了交互实时性又避免了频繁请求。与 Fabric 版相比，核心行为（`#ai` 前缀、观察上报、跟随 Allay、HTTP 通信）高度对齐，主要差异在于事件注册 API、实体添加方式与配置文件命名（`mods.toml` vs `fabric.mod.json`）。

[本节总结观点，不引用具体代码文件]

## 附录：构建与调试要点

### Forge 模组编译配置要点

| 要点 | 位置 | 说明 |
| --- | --- | --- |
| ForgeGradle 版本范围 | [build.gradle:3-7](file://mod/companion-forge/build.gradle#L3-L7) | `'[6.0,6.2)'`，需 Maven 镜像可达 |
| Java 语言等级 | [build.gradle:24](file://mod/companion-forge/build.gradle#L24) | `languageVersion = 17` |
| 源码与资源 UTF-8 | [build.gradle:25-34](file://mod/companion-forge/build.gradle#L25-L34) | 规避 Windows GBK 乱码 |
| Mappings | [build.gradle:36-39](file://mod/companion-forge/build.gradle#L36-L39) | `official` 映射，与 Fabric 统一 |
| Forge 依赖 | [build.gradle:43](file://mod/companion-forge/build.gradle#L43) | `minecraft:${mc}-${forge}` |
| 重混淆 | [build.gradle:59](file://mod/companion-forge/build.gradle#L59) | `finalizedBy 'reobfJar'` |
| Gradle 堆与缓存 | [gradle.properties:1-2](file://mod/companion-forge/gradle.properties#L1-L2) | `-Xmx3G`，关闭守护进程 |
| 仓库镜像 | [build.gradle:2-6](file://mod/companion-forge/build.gradle#L2-L6) | maven.minecraftforge.net、BMCLAPI、mavenCentral |

### 与 Fabric 版差异对照表

| 对比维度 | Forge 版 | Fabric 版 |
| --- | --- | --- |
| 模组入口 | `AuroraCompanionMod` 使用 `@Mod(MOD_ID)` | `AuroraCompanionMod` 实现 `ModInitializer`，`onInitialize()` 仅打日志 |
| 客户端分发 | 构造函数内 `FMLEnvironment.dist.isClient()` 判断 | 独立 `AuroraCompanionClient` 实现 `ClientModInitializer` |
| 事件总线 | `MinecraftForge.EVENT_BUS.register(...)` | `ClientPlayConnectionEvents` / `ClientSendMessageEvents` / `ClientReceiveMessageEvents` / `ClientTickEvents` |
| 聊天拦截 | `@SubscribeEvent(priority = HIGHEST) onClientChat(ClientChatEvent)` | `ClientSendMessageEvents.ALLOW_CHAT.register(...)` |
| 系统消息接收 | `ClientChatReceivedEvent` | `ClientReceiveMessageEvents.GAME` |
| 跟随实体加入 | `client.level.putNonPlayerEntity(id, follower)`（1.20.1 因 `addEntity` 为 private） | `client.level.addEntity(follower)` |
| 世界进出事件 | `ClientPlayerNetworkEvent.LoggingIn` / `LoggingOut` | `ClientPlayConnectionEvents.JOIN` / `DISCONNECT` |
| 配置文件 | `META-INF/mods.toml` | `fabric.mod.json` |
| 构建插件 | `net.minecraftforge.gradle` | Fabric Loom（见 `mod/companion/build.gradle`） |
| 版本约束 | Forge `[47,)`、MC `[1.20.1,1.21)` | 由 `fabric.mod.json` 声明 |

### 启动器侧 AI 设置数据交互

数据经由 JVM 系统属性单向注入，契约如下：

| JVM 属性 | 含义 | 示例值 |
| --- | --- | --- |
| `aurora.ai.port` | 本地回环监听端口（`127.0.0.1`） | `8123` |
| `aurora.ai.token` | 鉴权 Bearer Token（SHA-256 前 32 位 hex） | 随机短令牌 |
| `aurora.ai.player` | 当前玩家名，用作记忆文件名 | `Player` |

参数拼装函数保证每个 `-Dkey=value` 为完整单一参数（避免因拆分导致端口被当作主类名）；启动成功后向 Tauri 前端广播 `[AI] 伙伴服务已就绪：127.0.0.1:{port}`。

**Section sources**
- [build.gradle（Forge）:1-63](file://mod/companion-forge/build.gradle#L1-L63)
- [gradle.properties（Forge）:1-14](file://mod/companion-forge/gradle.properties#L1-L14)
- [mods.toml:1-31](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L1-L31)
- [AuroraCompanionMod.java（Fabric）:1-17](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java#L1-L17)
- [AuroraCompanionClient.java（Fabric）:1-295](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L1-L295)
- [ai.rs:70-140](file://src-tauri/src/ai.rs#L70-L140)