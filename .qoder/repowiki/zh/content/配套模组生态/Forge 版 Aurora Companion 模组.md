# Forge 版 Aurora Companion 模组

<cite>
**本文档引用的文件**
- [build.gradle](file://mod/companion-forge/build.gradle)
- [gradle.properties](file://mod/companion-forge/gradle.properties)
- [settings.gradle](file://mod/companion-forge/settings.gradle)
- [AuroraCompanionMod.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java)
- [ClientCompanion.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java)
- [mods.toml](file://mod/companion-forge/src/main/resources/META-INF/mods.toml)
- [pack.mcmeta](file://mod/companion-forge/src/main/resources/pack.mcmeta)
- [.gitignore](file://mod/companion-forge/.gitignore)
- [gradle-wrapper.properties](file://mod/companion-forge/gradle/wrapper/gradle-wrapper.properties)
- [companion-build.gradle](file://mod/companion/build.gradle)
- [companion-Fabric-AuroraCompanionMod.java](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java)
- [companion-Fabric-AuroraCompanionClient.java](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java)
- [companion-gradle.properties](file://mod/companion/gradle.properties)
</cite>

## 目录
1. [简介](#简介)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [详细组件分析](#详细组件分析)
6. [依赖关系分析](#依赖关系分析)
7. [性能考虑](#性能考虑)
8. [故障排查指南](#故障排查指南)
9. [结论](#结论)
10. [附录：双实现分支对比](#附录双实现分支对比)

## 简介
本文档面向希望理解并维护 **Forge 版 Aurora Companion（「小七」）** 的开发者。Forge 版是 Aurora 启动器的游戏内 AI 伙伴，运行在 **Forge 1.20.1** 上，负责在玩家进入世界后跟随、观察（生命/维度/聊天/系统消息）、并通过本地回环 HTTP 服务与启动器侧的大模型对话。

文档覆盖以下主题：
- ForgeGradle 6.x 工程配置、源码编码、映射渠道；
- Jar Manifest 元数据与 `reobfJar` 重混淆流程；
- `@Mod` 注解入口与客户端生命周期回调；
- 与启动器的装配方式及版本对应关系；
- 常见问题：中文乱码、BMCLAPI 403、Forge/Fabric 混装限制；
- 与 Fabric 版本的取舍说明。

## 项目结构
Forge 版位于 `mod/companion-forge/`，采用标准 ForgeGradle 工程布局：构建脚本集中在模块根目录，Java 源码按包组织在 `src/main/java/me/aurora/companion/forge/`，Forge 的 Mod 清单放在 `src/main/resources/META-INF/mods.toml`。

```mermaid
graph TB
    subgraph "forge 模组"
        BG["build.gradle"]
        GP["gradle.properties"]
        SG["settings.gradle"]
        GW["gradle-wrapper.properties"]
        MOD["AuroraCompanionMod.java"]
        CLIC["ClientCompanion.java"]
        TOML["META-INF/mods.toml"]
        META["pack.mcmeta"]
    end

    subgraph "构建期"
        FG["ForgeGradle 6.x 插件"]
        JAC["javac(UTF-8)"]
        REO["reobfJar"]
    end

    subgraph "运行时"
        FML["FML 加载器<br/>1.20.1"]
        MCR["Minecraft Client"]
        LGY["本地回环服务<br/>127.0.0.1:port"]
    end

    BG --> FG
    BG --> JAC
    BG --> REO
    BP["BMCLAPI / maven.minecraftforge.net"]
    BG -.-> BP
    GP --> BG
    SG --> BG
    GW --> BG
    MOD --> FML
    CLIC --> MCR
    CLIC --> LGY
    TOML --> FML
    META --> MCR
```

**图表来源**
- [build.gradle:1-63](file://mod/companion-forge/build.gradle#L1-L63)
- [gradle.properties:1-14](file://mod/companion-forge/gradle.properties#L1-L14)
- [settings.gradle:1-16](file://mod/companion-forge/settings.gradle#L1-L16)
- [gradle-wrapper.properties:1-6](file://mod/companion-forge/gradle/wrapper/gradle-wrapper.properties#L1-L6)
- [mods.toml:1-31](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L1-L31)

**章节来源**
- [build.gradle:1-63](file://mod/companion-forge/build.gradle#L1-L63)
- [gradle.properties:1-14](file://mod/companion-forge/gradle.properties#L1-L14)
- [settings.gradle:1-16](file://mod/companion-forge/settings.gradle#L1-L16)

## 核心组件

### 构建脚本与工程配置（build.gradle）
`build.gradle` 是整个 Forge 版工程的组装中心，主要职责包括：

- **仓库源声明**：在 `buildscript.repositories` 中依次声明 maven.minecraftforge.net、bmclapi2.bangbang93.com、mavenCentral()，用于获取 ForgeGradle 插件；同时通过顶层 `repositories` 再次声明官方源与 BMCLAPI 镜像，保证依赖下载链路可用。
- **导入 ForgeGradle 插件**：`buildscript.dependencies` 中引入 `net.minecraftforge.gradle:ForgeGradle:[6.0,6.2)`，随后 `apply plugin: 'net.minecraftforge.gradle'` 启用 ForgeGradle 扩展能力（如 `minecraft {}`、`mappings`）。
- **项目坐标**：`version = mod_version`、`group = group`、`base.archivesName = "${archives_base_name}-${minecraft_version}"`，最终产出形如 `aurora-companion-forge-1.20.1.jar` 的文件名。
- **JDK 工具链**：`java.toolchain.languageVersion = JavaLanguageVersion.of(17)`，确保使用 JDK 17 编译目标为 Java 17 字节码。
- **源码与资源编码**：`tasks.withType(JavaCompile).configureEach { options.encoding = 'UTF-8' }`，`processResources { filteringCharset = 'UTF-8' }`。这两个设置在 Windows 环境下尤为关键——`javac` 默认 GBK 会导致中文注释/字符串乱码。
- **运行环境打印**：构建时输出当前 Java/JVM 信息便于排错。
- **Minecraft 与映射**：`minecraft { mappings channel: 'official', version: minecraft_version; copyIdeResources = true }`，即使用 **Mojang 官方映射**，从而与 Aurora Fabric 版共享同一套类名体系，减少双实现的认知成本。
- **生成资源源集**：`sourceSets.main.resources { srcDir 'src/generated/resources' }`。
- **依赖声明**：`dependencies { minecraft "net.minecraftforge:forge:${minecraft_version}-${forge_version}" }`，从 Forge 官方 Maven 库拉取 1.20.1 对应的服务端 + 客户端 stub。
- **Jar Manifest 与重混淆**：`jar.manifest` 写入 Specification/Implementation 系列的 Title、Version、Vendor 属性，并调用 `finalizedBy 'reobfJar'` 将已生成的 class 交由 ForgeGradle 的 reobfuscation 任务重混淆为正式名称。
- **末尾仓库兜底**：顶层 `repositories` 再次列出 bmclapi2.bangbang93.com/maven，注释明确指出其用途是“对海外节点可能 403”时的兜底。

**章节来源**
- [build.gradle:1-63](file://mod/companion-forge/build.gradle#L1-L63)

### Gradle 版本与参数（gradle.properties / settings.gradle）
- `gradle.properties` 定义 JVM 参数（`-Xmx3G`，关闭守护进程）、Minecraft 与 Forge 版本常量（`minecraft_version=1.20.1`、`forge_version=47.4.28`）、模组坐标（`mod_id=aurora_companion`、`group=me.aurora`、`archives_base_name=aurora-companion-forge`），并附带了弱网下全局 SOCKS 代理的配置示例注释。
- `settings.gradle` 通过 `pluginManagement.repositories` 声明 Forge 插件主源与 BMCLAPI 镜像，确保 ForgeGradle 插件本身也能被解析，最后以 `rootProject.name = 'aurora-companion-forge'` 固定工程名。

**章节来源**
- [gradle.properties:1-14](file://mod/companion-forge/gradle.properties#L1-L14)
- [settings.gradle:1-16](file://mod/companion-forge/settings.gradle#L1-L16)

### 打包产物信息（pack.mcmeta）
`pack.mcmeta` 描述该模组作为数据包/资源包的元信息：`pack_format: 15`（对应 Minecraft 1.20.x），`description` 为 `"Aurora Companion resources"`，使模组资源能被 MC 识别并随世界打包。

**章节来源**
- [pack.mcmeta:1-6](file://mod/companion-forge/src/main/resources/pack.mcmeta#L1-L6)

## 架构总览

Forge 版的运行时分为三层：**加载层**（Forge/FML 读取 `mods.toml` 并实例化 `@Mod`）、**逻辑层**（`ClientCompanion` 注册事件总线监听）、**通信层**（HTTP 客户端请求 `http://127.0.0.1:{port}`）。

```mermaid
graph TB
    subgraph "加载层"
        TOML["mods.toml<br/>modId=aurora_companion"]
        MOD["AuroraCompanionMod<br/>@Mod(MOD_ID)"]
    end

    subgraph "逻辑层"
        CC["ClientCompanion.init()<br/>注册事件总线"]
        CT["Tick 循环<br/>生命值/维度/缓冲冲刷"]
        EN["事件处理器<br/>聊天/加入/退出/收到消息"]
    end

    subgraph "通信层"
        HC["HttpClient(Async)<br/>connectTimeout=5s"]
        LP["本地回环 API<br/>/hello /chat /observe"]
    end

    subgraph "外部"
        LG["Launcher / AI 代理"]
    end

    TOML --> MOD
    MOD --> CC
    CC --> CT
    CC --> EN
    CC --> HC
    HC --> LP
    LP --> LG
```

**图表来源**
- [mods.toml:1-31](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L1-L31)
- [AuroraCompanionMod.java:1-22](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java#L1-L22)
- [ClientCompanion.java:1-324](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L1-L324)

## 详细组件分析

### AuroraCompanionMod —— 模组入口
该类通过 `@Mod(AuroraCompanionMod.MOD_ID)` 标注，由 FML 在加载模组时实例化。构造方法内判断 `FMLEnvironment.dist.isClient()`，仅当处于客户端侧时调用 `ClientCompanion.init()`，确保服务端不会尝试初始化客户端逻辑。模组 ID 常量 `MOD_ID` 必须与 `mods.toml` 中的 `modId` 一致。

**章节来源**
- [AuroraCompanionMod.java:1-22](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java#L1-L22)

### ClientCompanion —— 客户端主体
这是 Forge 版的核心类，承担以下职责：

| 职责 | 说明 |
| --- | --- |
| 启动期配置 | 从 JVM 属性 `aurora.ai.port/token/player` 读取本地回环端口、Token 与玩家名；任一缺失则记录日志并保持沉默 |
| 事件注册 | 向 `MinecraftForge.EVENT_BUS` 匿名对象注册多个 `@SubscribeEvent` 处理器（聊天拦截、系统消息接收、登录登出、客户端 Tick） |
| 观察缓冲 | 以 `ArrayDeque<String>` 缓存事件，上限 `MAX_BUFFER=40`；每 `OBSERVE_FLUSH_TICKS=400` tick 批量 flush |
| 实体跟随 | 单人模式下创建 Allay，固定实体 id `95270001`，以三角函数绕玩家画圆并朝向玩家眼睛位置 |
| 网络通信 | 使用 JDK 内置 `HttpClient` 异步 POST JSON 到 `http://127.0.0.1:{port}`，携带 `Authorization: Bearer {token}` |
| 聊天输出 | 通过 `Minecraft.gui.getChat().addMessage(...)` 输出带着色前缀 `[小七]` |

关键字段与常量一览（见源码行 1–75）：`COMPANION_ENTITY_ID`、`OBSERVE_FLUSH_TICKS`、`MAX_BUFFER`、`PREFIX="#ai"`、`eventBuffer`、`follower`、HTTP 客户端等。

#### 时序流程：玩家聊天 → 本地回环 → 回答
```mermaid
sequenceDiagram
    participant P as "玩家"
    participant M as "Minecraft Client"
    participant E as "MinecraftForge EVENT_BUS"
    participant C as "ClientCompanion"
    participant H as "HttpClient"
    participant L as "本地回环服务"

    P->>M: 在聊天框输入 #ai <问题>
    M->>E: ClientChatEvent(message)
    E->>C: onClientChat()
    C->>C: 校验 inWorld 且 message.startsWith("#ai")
    C->>C: ask(question)
    C->>H: post("/chat", {player,message})
    H->>L: HTTP 127.0.0.1:port/chat
    L-->>H: {"reply":"..."}
    H-->>C: CompletableFuture
    C->>M: say(reply)
    Note over C,L: awaitingReply 防抖：重复提问显示提示
```

**图表来源**
- [ClientCompanion.java:76-190](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L76-L190)
- [ClientCompanion.java:245-324](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L245-L324)

#### 观察冲刷算法流程图
```mermaid
flowchart TD
    Start(["onTick 客户端 Tick"]) --> InWorld{"inWorld && player != null && level != null ?"}
    InWorld -->|否| End(["结束本 tick"])
    InWorld -->|是| Inc["tickCounter++"]
    Inc --> Health["读取玩家生命值"]
    Health --> DeadCheck{"health == 0 且 lastHealth > 0 ?"}
    DeadCheck -->|是| RecordDead["record('死亡', 位置)"]
    DeadCheck -->|否| LessCheck{"lastHealth - health > 4 ?"}
    LessCheck -->|是| RecordHit["record('受伤', 数值差)"]
    LessCheck -->|否| DimCheck["继续"]
    RecordDead --> DimCheck
    RecordHit --> DimCheck
    DimCheck["读取维度 location()"] --> DimChanged{"与 lastDimension 不同 ?"}
    DimChanged -->|是| RecordDim["record('维度切换')"]
    DimChanged -->|否| Follower
    RecordDim --> Follower["tickFollower(client)"]
    Follower --> FlushCheck{"tickCounter % 400 == 0 && buffer 非空 ?"}
    FlushCheck -->|是| Flush["flushObservations(client)"]
    FlushCheck -->|否| End
    Flush --> BuildJson["拼接 eventsJson 数组"]
    BuildJson --> PostObs["post('/observe', {player,position,health,eventsJson})"]
    PostObs --> Remark["若有 remark 则 say(...)"]
    Remark --> End
```

**图表来源**
- [ClientCompanion.java:190-300](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L190-L300)

### mods.toml —— Forge Mod 清单
该文件声明模组的 Loader 为 `javafml`，`loaderVersion="[47,)"`，以及两条强制依赖：Forge `"[47,)"` 与 Minecraft `"1.20.1"–"1.21)"`，`side="CLIENT"` 表明这是一个纯客户端模组。模组元数据（作者、描述、Issue Tracker URL）由 Forge 包装器统一展示。

**章节来源**
- [mods.toml:1-31](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L1-L31)

### Jar Manifest 与 reobfJar 重混淆
`build.gradle` 的 `jar` 任务中定义了 Manifest 属性：`Specification-Title`、`Specification-Vendor`、`Specification-Version` 与 `Implementation-Title`、`Implementation-Version`、`Implementation-Vendor`。随后通过 `finalizedBy 'reobfJar'` 把 Jar 构建委托给 ForgeGradle 的重混淆任务，使正式发布包的类名恢复为 Mojang/Minecraft 原始命名规范，而非开发期反混淆后的名称。这一点对 Forge 分发的兼容性至关重要。

**章节来源**
- [build.gradle:40-56](file://mod/companion-forge/build.gradle#L40-L56)

## 依赖关系分析

Forge 版的依赖图相对简单：构建期依赖 ForgeGradle 插件，运行期依赖 Forge 1.20.1 的客户端 stub（含 `net.minecraftforge.*`）与 Minecraft 本体。

```mermaid
graph LR
    GG["Gradle 8.1.1"] --> FG["ForgeGradle 6.x<br/>[6.0,6.2)"]
    BG["build.gradle"] --> FG
    BG --> FF["net.minecraftforge:forge:1.20.1-47.4.28"]
    FG --> FF
    BG --> GM["Mojang Official Mappings"]
    FF --> MM["Minecraft 1.20.1 客户端"]
    MM --> API["net.minecraftforge.client.event<br/>net.minecraftforge.common.MinecraftForge"]
    API --> CC["ClientCompanion"]
    MM --> MODC["AuroraCompanionMod"]
    CC --> MODC
```

**图表来源**
- [build.gradle:1-56](file://mod/companion-forge/build.gradle#L1-L56)
- [gradle.properties:1-14](file://mod/companion-forge/gradle.properties#L1-L14)
- [gradle-wrapper.properties:1-6](file://mod/companion-forge/gradle/wrapper/gradle-wrapper.properties#L1-L6)

**章节来源**
- [build.gradle:1-56](file://mod/companion-forge/build.gradle#L1-L56)
- [gradle-wrapper.properties:1-6](file://mod/companion-forge/gradle/wrapper/gradle-wrapper.properties#L1-L6)

## 性能考虑
- **HTTP 连接超时**：`HttpClient.newBuilder().connectTimeout(Duration.ofSeconds(5))`，避免长时间阻塞客户端线程。
- **异步请求**：所有 `/hello`、`/chat`、`/observe` 均通过 `HttpClient.sendAsync` + `CompletableFuture` 执行，不占用渲染线程。
- **请求超时**：单条请求 `HttpRequest.timeout(Duration.ofSeconds(30))`。
- **观察缓冲**：`MAX_BUFFER = 40` 限制队列长度，`flush` 时用新的 `ArrayList` 拷贝后清空原缓冲，既避免并发竞争又降低锁持有时间。
- **刷新周期**：`OBSERVE_FLUSH_TICKS = 400`（约 20 秒），平衡了上报频率与网络开销。
- **日志级别**：失败路径使用 `LOGGER.warn`，正常活动仅 `info`，避免频繁日志导致的 I/O 压力。
- **内存占用**：`gradle.properties` 设置 `-Xmx3G`，为 Gradle + ForgeGradle 的依赖解压与索引预留充足堆空间。

## 故障排查指南

### 中文注释或字符串编译乱码
**现象**：编译或打包后 `.class` 文件中中文变为乱码。
**原因**：Windows 平台 `javac` 默认字符集为 GBK，而源码与资源均为 UTF-8。
**解决**：确认 `build.gradle` 中存在两处设置——`tasks.withType(JavaCompile).configureEach { options.encoding = 'UTF-8' }` 与 `processResources { filteringCharset = 'UTF-8' }`。修改后清理 Gradle 缓存重试。

**章节来源**
- [build.gradle:17-24](file://mod/companion-forge/build.gradle#L17-L24)

### BMCLAPI 海外节点 403
**现象**：依赖或插件下载失败，返回 403 Forbidden。
**原因**：bmclapi2.bangbang93.com 的部分 CDN 节点在海外地区不可用。
**解决**：已在 `build.gradle` 与 `settings.gradle` 中将 BMCLAPI 放置在官方源之后作为兜底；若仍失败，可在 `gradle.properties` 中取消注释并配置 SOCKS 代理（如 `systemProp.socksProxyHost` / `systemProp.socksProxyPort`），让 Gradle 及 ForgeGradle 的所有下载经代理中转。

**章节来源**
- [build.gradle:2-6](file://mod/companion-forge/build.gradle#L2-L6)
- [build.gradle:57-63](file://mod/companion-forge/build.gradle#L57-L63)
- [settings.gradle:1-12](file://mod/companion-forge/settings.gradle#L1-L12)
- [gradle.properties:9-12](file://mod/companion-forge/gradle.properties#L9-L12)

### Forge 与 Fabric 混装限制
**现象**：同一游戏内同时安装 Forge 版与 Fabric 版 Aurora Companion 时报冲突或行为异常。
**原因**：两者都声称 `modId=aurora_companion`；Forge 端要求 `modLoader="javafml"` 与 `modId="forge"` 依赖，Fabric 端通过 `fabric.mod.json` 加载。Forge 与 Fabric 是两个互不相容的加载器，无法在同一 `mods.toml` 下共存，更无法共用同一个 modId。
**建议**：一个游戏只使用一种加载器下的版本；若需在不同启动场景间切换，应分别部署 Forge 版与 Fabric 版，不要同时安装。

**章节来源**
- [mods.toml:1-31](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L1-L31)
- [AuroraCompanionMod.java:1-22](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java#L1-L22)

### 伙伴不响应 / 保持沉默
**排查路径**：确认启动器是否传入 `-Daurora.ai.port` 与 `-Daurora.ai.token`。`ClientCompanion.init()` 在未读到二者时会直接 `return` 并打印日志；若未看到此类日志，检查启动器命令行参数是否正确注入。此外 `/chat` 请求返回空 `reply` 时也会给出提示文案，可据此判断是网络不通还是远端返回为空。

**章节来源**
- [ClientCompanion.java:76-105](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L76-L105)
- [ClientCompanion.java:245-265](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L245-L265)

## 结论
Forge 版以最小的新增代码量实现了与 Fabric 版等价的行为：**`AuroraCompanionMod` 仅作客户端分发，真正的逻辑集中在 `ClientCompanion`**。它通过 ForgeGradle 6.x 与 Mojang 官方映射与 Fabric 版共享类名体系，借助 Manifest 与 `reobfJar` 保证发布产物正确；对外仅暴露一个 modId，内部通过 JVM 属性完成与启动器的装配。对于开发者而言，最大的注意事项是 **UTF-8 编码设置、BMCLAPI 兜底可用性、以及 Forge 与 Fabric 的互斥关系**。

## 附录：双实现分支对比

| 维度 | Forge 版 | Fabric 版 |
| --- | --- | --- |
| 加载框架 | Forge / FML (`javafml`) | Fabric Loader |
| Minecraft 版本 | 1.20.1 | 1.21.1 |
| Gradle 插件 | `net.minecraftforge.gradle` 6.x | Fabric Loom (`fabric-loom-remap`) |
| 映射渠道 | Mojang official (`channel: 'official'`) | Loom official mappings |
| Java 版本 | JDK 17 (`languageVersion = of(17)`) | Java 21 (`release = 21`) |
| 模组入口 | `@Mod(AURORA_COMPANION_MOD_ID)` + 构造方法 | `ModInitializer` / `ClientModInitializer` |
| 事件总线 | `MinecraftForge.EVENT_BUS.register(...)` | `ClientPlayConnectionEvents` / `ClientSendMessageEvents` 等 |
| 实体注册 | `level.putNonPlayerEntity(id, entity)`（1.20.1 公开等价） | `level.addEntity(entity)` |
| HTTP 客户端 | JDK `HttpClient` 静态实例 + `sendAsync` | JDK `HttpClient` 实例 + `sendAsync` |
| Manifest | Specification / Implementation 系列 + `finalizedBy 'reobfJar'` | 由 Loom 处理 remap，无手写 Manifest |
| 模组清单 | `META-INF/mods.toml` | `resources/fabric.mod.json` |

**章节来源**
- [AuroraCompanionMod.java:1-22](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java#L1-L22)
- [ClientCompanion.java:1-324](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L1-L324)
- [build.gradle:1-63](file://mod/companion-forge/build.gradle#L1-L63)
- [companion-build.gradle:1-82](file://mod/companion/build.gradle#L1-L82)
- [companion-Fabric-AuroraCompanionMod.java:1-17](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java#L1-L17)
- [companion-Fabric-AuroraCompanionClient.java:1-200](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L1-L200)
- [companion-gradle.properties:1-18](file://mod/companion/gradle.properties#L1-L18)