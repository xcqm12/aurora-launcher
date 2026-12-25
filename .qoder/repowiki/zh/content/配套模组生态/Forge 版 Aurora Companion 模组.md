# Forge 版 Aurora Companion 模组

<cite>
**本文档引用的文件**
- [build.gradle](file://mod/companion-forge/build.gradle)
- [gradle.properties](file://mod/companion-forge/gradle.properties)
- [settings.gradle](file://mod/companion-forge/settings.gradle)
- [AuroraCompanionMod.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java)
- [ClientCompanion.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java)
- [CompanionEvents.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionEvents.java)
- [CompanionNetwork.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionNetwork.java)
- [CompanionServer.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionServer.java)
- [XiaoqiEntity.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiEntity.java)
- [mods.toml](file://mod/companion-forge/src/main/resources/META-INF/mods.toml)
- [pack.mcmeta](file://mod/companion-forge/src/main/resources/pack.mcmeta)
- [.gitignore](file://mod/companion-forge/.gitignore)
- [gradle-wrapper.properties](file://mod/companion-forge/gradle/wrapper/gradle-wrapper.properties)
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
本文档面向希望理解并维护 **Forge 版 Aurora Companion（「小七」）** 的开发者。Forge 版是 Aurora 启动器的游戏内 AI 伙伴，运行在 **Forge 1.20.1（Forge 47.4.x）** 上；它是注册在服务端的独立实体（基于 GeckoLib 渲染银铃 / GLM 狐娘模型），负责跟随、观察、拾取与把物品交付给玩家。所有动作均来自启动器对聊天命令的解析，不再直接操控玩家角色。

文档覆盖以下主题：
- ForgeGradle 6.x 工程配置、源码编码、映射渠道；
- Jar Manifest 元数据与 `reobfJar` 重混淆流程；
- `@Mod` 注解入口与客户端生命周期回调；
- 服务端事件订阅、网络通道与随行物品的生成 / 迁移 / 清理闭环；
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
        EVT["CompanionEvents.java"]
        NET["CompanionNetwork.java"]
        SRV["CompanionServer.java"]
        CLI["ClientCompanion.java"]
        ENT["XiaoqiEntity.java"]
        TOML["META-INF/mods.toml"]
        META["pack.mcmeta"]
    end

    subgraph "构建期"
        FG["ForgeGradle 6.0.54"]
        JAC["javac(UTF-8)"]
        REO["reobfJar"]
    end

    subgraph "运行时"
        FML["FML 加载器<br/>1.20.1"]
        MCR["Minecraft Client"]
        LP["本地回环服务<br/>127.0.0.1:port"]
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
    EVT --> FML
    NET --> FML
    SRV --> FML
    CLI --> MCR
    CLI --> LP
    SRV --> ENT
    TOML --> FML
    META --> MCR
```

**图表来源**
- [build.gradle:1-67](file://mod/companion-forge/build.gradle#L1-L67)
- [gradle.properties:1-14](file://mod/companion-forge/gradle.properties#L1-L14)
- [settings.gradle:1-16](file://mod/companion-forge/settings.gradle#L1-L16)
- [gradle-wrapper.properties:1-6](file://mod/companion-forge/gradle/wrapper/gradle-wrapper.properties#L1-L6)
- [mods.toml:1-31](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L1-L31)
- [AuroraCompanionMod.java:1-46](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java#L1-L46)

**章节来源**
- [build.gradle:1-67](file://mod/companion-forge/build.gradle#L1-L67)
- [gradle.properties:1-14](file://mod/companion-forge/gradle.properties#L1-L14)
- [settings.gradle:1-16](file://mod/companion-forge/settings.gradle#L1-L16)

## 核心组件

### 构建脚本与工程配置（build.gradle）
`build.gradle` 是整个 Forge 版工程的组装中心，主要职责包括：

- **仓库源声明**：在 `buildscript.repositories` 中依次声明 maven.minecraftforge.net、bmclapi2.bangbang93.com、mavenCentral()，用于获取 ForgeGradle 插件；同时通过顶层 `repositories` 再次声明官方源与 BMCLAPI 镜像，保证依赖下载链路可用。当前使用固定版本 `net.minecraftforge.gradle:ForgeGradle:6.0.54`（动态范围 `[6.0,6.2)` 在离线或缓存构建时可能无法解析）。
- **导入 ForgeGradle 插件**：`buildscript.dependencies` 中引入 ForgeGradle，随后 `apply plugin: 'net.minecraftforge.gradle'` 启用 ForgeGradle 扩展能力（如 `minecraft {}`、`mappings`）。
- **项目坐标**：`version = mod_version`、`group = group`、`base.archivesName = "${archives_base_name}-${minecraft_version}"`，最终产出形如 `aurora-companion-forge-1.20.1.jar` 的文件名。
- **JDK 工具链**：`java.toolchain.languageVersion = JavaLanguageVersion.of(17)`，确保使用 JDK 17 编译目标为 Java 17 字节码。
- **源码与资源编码**：`tasks.withType(JavaCompile).configureEach { options.encoding = 'UTF-8' }`、`processResources { filteringCharset = 'UTF-8' }`，避免 Windows 平台 `javac` 默认 GBK 导致中文注释与字符串乱码。
- **运行环境打印**：构建时输出当前 Java/JVM 信息便于排错。
- **Minecraft 与映射**：`minecraft { mappings channel: 'official', version: minecraft_version; copyIdeResources = true }`，即使用 **Mojang 官方映射**，从而与 Aurora Fabric 版共享同一套类名体系。
- **生成资源源集**：`sourceSets.main.resources { srcDir 'src/generated/resources' }`。
- **依赖声明**：`dependencies { minecraft "net.minecraftforge:forge:${minecraft_version}-${forge_version}" }`，从 Forge 官方 Maven 库拉取 1.20.1 对应的服务端 + 客户端 stub；同时以 `fg.deobf("software.bernie.geckolib:geckolib-forge-1.20.1:${geckolib_version}")` 引入 GeckoLib 作为模型渲染依赖。
- **Jar Manifest 与重混淆**：`jar.manifest` 写入 Specification / Implementation 系列的 Title、Version、Vendor 属性，并通过 `finalizedBy 'reobfJar'` 调用 ForgeGradle 的重混淆任务，使正式发布包的类名恢复为 Mojang / Minecraft 原始命名规范。
- **末尾仓库兜底**：顶层 `repositories` 再次列出 bmclapi2.bangbang93.com/maven，注释明确指出其用途是“对海外节点可能 403”时的兜底。

**章节来源**
- [build.gradle:1-67](file://mod/companion-forge/build.gradle#L1-L67)

### Gradle 版本与参数（gradle.properties / settings.gradle）
- `gradle.properties` 定义 JVM 参数（`-Xmx3G`，关闭守护进程）、Minecraft 与 Forge 版本常量（`minecraft_version=1.20.1`、`forge_version=47.4.28`）、模组坐标（`mod_id=aurora_companion`、`group=me.aurora`、`archives_base_name=aurora-companion-forge`）以及 GeckoLib 版本（`geckolib_version=4.8.4`），并附带了弱网下全局 SOCKS 代理的配置示例注释。
- `settings.gradle` 通过 `pluginManagement.repositories` 声明 Forge 插件主源与 BMCLAPI 镜像，确保 ForgeGradle 插件本身也能被解析，最后以 `rootProject.name = 'aurora-companion-forge'` 固定工程名。

**章节来源**
- [gradle.properties:1-14](file://mod/companion-forge/gradle.properties#L1-L14)
- [settings.gradle:1-16](file://mod/companion-forge/settings.gradle#L1-L16)

### 打包产物信息（pack.mcmeta）
`pack.mcmeta` 描述该模组作为数据包/资源包的元信息：`pack_format: 15`（对应 Minecraft 1.20.x），`description` 为 `"Aurora Companion resources"`，使模组资源能被 MC 识别并随世界打包。

**章节来源**
- [pack.mcmeta:1-6](file://mod/companion-forge/src/main/resources/pack.mcmeta#L1-L6)

## 架构总览

Forge 版的运行时分为三层：**加载层**（Forge/FML 读取 `mods.toml` 并实例化 `@Mod`，`DeferredRegister` 注册 `xiaoqi` 实体与属性）、**服务端侧生命周期层**（`CompanionEvents` 订阅登录/退出/重生/换维度事件、`CompanionServer` 管理实体生成迁移与动作分发）、**客户端通信层**（`ClientCompanion` 监听聊天/系统消息、发起 `/hello` `/chat` `/observe` HTTP 请求，并把动作指令经 `CompanionNetwork` 发给服务端）。

```mermaid
graph TB
    subgraph "加载层"
        TOML["mods.toml<br/>modId=aurora_companion"]
        MOD["AuroraCompanionMod<br/>@Mod(MOD_ID)<br/>DeferredRegister&lt;EntityType&gt;"]
    end

    subgraph "服务端侧"
        EVT["CompanionEvents<br/>PlayerLoggedIn / PlayerLoggedOut<br/>PlayerRespawn / PlayerChangedDimension"]
        SRV["CompanionServer<br/>ensureCompanion / relocateForOwner<br/>handleAction / removeFor"]
        NET["CompanionNetwork<br/>SimpleChannel aurora_companion:actions"]
        ENT["XiaoqiEntity<br/>PathfinderMob + GeoEntity"]
    end

    subgraph "客户端侧"
        CC["ClientCompanion.init()<br/>注册 @SubscribeEvent"]
        CT["Tick 循环<br/>生命值/维度/缓冲冲刷"]
        EN["事件处理器<br/>聊天/加入/退出/收到消息"]
    end

    subgraph "外部"
        LG["Launcher / AI 代理"]
    end

    TOML --> MOD
    MOD --> EVT
    MOD --> NET
    MOD -->|isClient| CC
    EVT --> SRV
    NET --> SRV
    CC --> NET
    CC --> CT
    CC --> EN
    SRV --> ENT
    ENT --> LG
```

**图表来源**
- [mods.toml:1-31](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L1-L31)
- [AuroraCompanionMod.java:1-46](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java#L1-L46)
- [CompanionEvents.java:1-41](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionEvents.java#L1-L41)
- [CompanionServer.java:1-128](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionServer.java#L1-L128)
- [CompanionNetwork.java:1-76](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionNetwork.java#L1-L76)

## 详细组件分析

### AuroraCompanionMod —— 模组入口
该类通过 `@Mod(AuroraCompanionMod.MOD_ID)` 标注，由 FML 在加载模组时实例化。构造方法完成三件事：注册 `ENTITY_TYPES`（`aurora_companion:xiaoqi`，尺寸 `0.6 × 1.85`、追踪距离 10）、向 Mod EventBus 注册实体属性监听以填充 `XiaoqiEntity.createAttributes()`、调用 `CompanionNetwork.register()` 建立动作通道；当 `FMLEnvironment.dist.isClient()` 为真时才调用 `ClientCompanion.init()`。模组 ID 常量 `MOD_ID = "aurora_companion"` 必须与 `mods.toml` 中的 `modId` 一致。

**章节来源**
- [AuroraCompanionMod.java:1-46](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java#L1-L46)

### CompanionEvents —— 服务端玩家生命周期事件
`CompanionEvents` 使用 `@Mod.EventBusSubscriber(modid = AuroraCompanionMod.MOD_ID, bus = Mod.EventBusSubscriber.Bus.FORGE)` 在**服务端**订阅四个 `PlayerEvent`，负责在小七实体与玩家之间保持正确性：

| 事件 | 触发时机 | 行为 |
| --- | --- | --- |
| `PlayerLoggedInEvent` | 玩家首次进入世界 | 调用 `player.server.execute(() -> CompanionServer.ensureCompanion(player))` 在服务端线程为其生成小七 |
| `PlayerLoggedOutEvent` | 玩家离开世界 | 调用 `CompanionServer.removeFor(player)`，交付随身物品并移除实体 |
| `PlayerRespawnEvent` | 玩家重生 | 同登录：重新确保其身边有小七 |
| `PlayerChangedDimensionEvent` | 维度切换 | 同登录：确保新维度存在正确的小七 |

**章节来源**
- [CompanionEvents.java:1-41](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionEvents.java#L1-L41)

### CompanionNetwork —— SimpleChannel 动作通道
`CompanionNetwork` 暴露唯一的 `SimpleChannel CHANNEL`，协议名为 `aurora_companion:actions`、版本号固定为 `"1"`，方向 `PLAY_TO_SERVER`，消息类型是私有内部类 `ActionMessage`。客户端仅单向发送，服务端 `consumerMainThread` 拿到 `context.get().getSender()` 后转交 `CompanionServer.handleAction(sender, action, target, count)`。`register()` 使用 `registered` 标志去重，`sendAction(action, target, count)` 对空值做 `null → ""` 防护；`ActionMessage.encode`/`decode` 分别用 `writeUtf(..., 64)`、`writeUtf(..., 128)` 与 `readUtf(64)`、`readUtf(128)` 加变长整数传输 `count`。

**章节来源**
- [CompanionNetwork.java:1-76](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionNetwork.java#L1-L76)

### CompanionServer —— 服务端小七管理
`CompanionServer` 是小七在服务器上的唯一真实管理者，提供以下对外 API：

- `ensureCompanion(ServerPlayer player)`：玩家登录/重生/换维度后调用的“幂等”入口——先收集该玩家在所有维度的所有小七（`collectOwned` 遍历 `server.getAllLevels()`），保留一个仍在玩家所在维度的实体；若不存在则 `spawnNew` 新建一只并设置拥有者 UUID、模式 `FOLLOW`、通过 `findSpawnSpot` 定位安全落点，再把旧实体的随身物品全部 `copyCarriedFrom` 到新实体；否则把所有旧物品 `absorbCarriedFrom` 合并到已有实体上，并在距离 > 10.0D 时调用 `teleportNearOwner(player)` 归位；最后 discard 掉多余旧实体。
- `relocateForOwner(ServerPlayer owner, XiaoqiEntity old)`：跨维度/重生时的专用迁移路径，同样合并物品后丢弃旧实体。
- `handleAction(ServerPlayer player, String action, String target, int count)`：接收来自 `CompanionNetwork` 的动作指令，先 `ensureCompanion` 保证实体存在，再委派 `companion.handleServerAction(...)` 交给 `XiaoqiEntity` 的具体动作实现。
- `removeFor(ServerPlayer player)`：玩家退出世界时，遍历本维度所有 owned 实体，逐条 `deliverCarried(player)` 交出物品后再 `discard()`。

```mermaid
flowchart TD
    Start(["玩家登录 / 重生 / 换维度"]) --> Call["CompanionEvents 分发到<br/>CompanionServer.ensureCompanion(player)"]
    Call --> Collect["collectOwned(server, player)<br/>扫描所有 ServerLevel"]
    Collect --> Find{"有实体仍位于玩家所在维度？"}
    Find -->|否| Spawn["spawnNew(player, server)<br/>create(level) → setOwnerUUID → setMode(FOLLOW)<br/>findSpawnSpot → moveTo → addFreshEntity"]
    Spawn --> Copy["对每个旧实体 copyCarriedFrom(old)"]
    Find -->|是| Merge["对每个旧实体 absorbCarriedFrom(old)"]
    Merge --> Near{"distanceTo(player) > 10.0D？"}
    Near -->|是| TP["teleportNearOwner(player)"]
    Near -->|否| Done
    TP --> Clean["discard 多余旧实体"]
    Copy --> Clean
    Clean --> Done(["返回当前唯一小七"])
```

**图表来源**
- [CompanionServer.java:1-128](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionServer.java#L1-L128)

**章节来源**
- [CompanionServer.java:1-128](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionServer.java#L1-L128)

### ClientCompanion —— 客户端主体
这是 Forge 版的核心类，承担以下职责：

| 职责 | 说明 |
| --- | --- |
| 启动期配置 | 从 JVM 属性 `aurora.ai.port/token/player` 读取本地回环端口、Token 与玩家名；任一缺失则记录日志并保持沉默 |
| 事件注册 | 向 `MinecraftForge.EVENT_BUS` 匿名对象注册多个 `@SubscribeEvent` 处理器（聊天拦截、系统消息接收、登录登出、客户端 Tick） |
| 观察缓冲 | 以 `ArrayDeque<String>` 缓存事件，上限 `MAX_BUFFER=40`；每 `OBSERVE_FLUSH_TICKS=400` tick 批量 flush |
| 网络通信 | 使用 JDK 内置 `HttpClient` 异步 POST JSON 到 `http://127.0.0.1:{port}`，携带 `Authorization: Bearer {token}` |
| 聊天输出 | 通过 `Minecraft.gui.getChat().addMessage(...)` 输出带着色前缀 `[小七]` |
| 动作派发 | 把 Chat/Observe 以外的响应拼装为 `action/target/count`，经 `CompanionNetwork.sendAction(...)` 发往服务端执行 |

关键字段与常量一览（见源码行 1–75）：`COMPANION_ENTITY_ID`、`OBSERVE_FLUSH_TICKS`、`MAX_BUFFER`、`PREFIX="#ai"`、`eventBuffer`、HTTP 客户端等。

#### 时序流程：玩家聊天 → 本地回环 → 回答 → 派发动作
```mermaid
sequenceDiagram
    participant P as "玩家"
    participant M as "Minecraft Client"
    participant E as "MinecraftForge EVENT_BUS"
    participant C as "ClientCompanion"
    participant H as "HttpClient"
    participant N as "CompanionNetwork"
    participant S as "CompanionServer"
    participant L as "本地回环服务"

    P->>M: 在聊天框输入 #ai <问题>
    M->>E: ClientChatEvent(message)
    E->>C: onClientChat()
    C->>C: 校验 inWorld 且 message.startsWith("#ai")
    C->>H: post("/chat", {player,message})
    H->>L: HTTP 127.0.0.1:port/chat
    L-->>H: {"reply":"...","action?":true}
    H-->>C: CompletableFuture
    C->>C: say(reply)
    alt 远端要求服务端动作
        C->>N: sendAction(action,target,count)
        N->>S: PLAY_TO_SERVER ActionMessage
        S->>S: handleAction(...)
    else 纯聊天回复
        Note over C,L: awaitingReply 防抖：重复提问显示提示
    end
```

**图表来源**
- [ClientCompanion.java:76-190](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L76-L190)
- [ClientCompanion.java:245-324](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L245-L324)
- [CompanionNetwork.java:44-76](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionNetwork.java#L44-L76)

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
该文件声明模组的 Loader 为 `javafml`，`loaderVersion="[47,)"`，以及两条强制依赖：Forge `"[47,)"` 与 Minecraft `"1.20.1"–"1.21)"`，`side="CLIENT"` 表明这是一个需要客户端参与但包含服务端逻辑的模组。模组元数据（作者、描述、Issue Tracker URL）由 Forge 包装器统一展示。

**章节来源**
- [mods.toml:1-31](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L1-L31)

### Jar Manifest 与 reobfJar 重混淆
`build.gradle` 的 `jar` 任务中定义了 Manifest 属性：`Specification-Title`、`Specification-Vendor`、`Specification-Version` 与 `Implementation-Title`、`Implementation-Version`、`Implementation-Vendor`。随后通过 `finalizedBy 'reobfJar'` 把 Jar 构建委托给 ForgeGradle 的重混淆任务，使正式发布包的类名恢复为 Mojang/Minecraft 原始命名规范，而非开发期反混淆后的名称。这一点对 Forge 分发的兼容性至关重要。

**章节来源**
- [build.gradle:40-56](file://mod/companion-forge/build.gradle#L40-L56)

### 旧 CompanionBot 已删除
当前源码中**不再存在** `CompanionBot` 类，也**没有**任何基于 `KeyMapping` 按键绑定或 `GameSettings/gameMode` 对玩家角色进行操控的代码。所有玩家的主动行为都改为聊天命令（`follow` / `stop` / `come` / `explore` / `pickup` / `collect` / `fight` / `craft` / `auto` / `look`），经由 `CompanionNetwork` → `CompanionServer.handleAction` → `XiaoqiEntity.handleServerAction` 转交给服务端 AI 执行；客户端仅负责聊天交互、观察上报与指令转发。

**章节来源**
- [CompanionNetwork.java:44-76](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionNetwork.java#L44-L76)
- [CompanionServer.java:75-84](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionServer.java#L75-L84)

## 依赖关系分析

Forge 版的依赖图相对简单：构建期依赖 ForgeGradle 插件，运行期依赖 Forge 1.20.1 的客户端 stub（含 `net.minecraftforge.*`）、GeckoLib 模型渲染库与 Minecraft 本体。

```mermaid
graph LR
    GG["Gradle 8.1.1"] --> FG["ForgeGradle 6.0.54"]
    BG["build.gradle"] --> FG
    BG --> FF["net.minecraftforge:forge:1.20.1-47.4.28"]
    BG --> GK["geckolib-forge-1.20.1:4.8.4"]
    FG --> FF
    BG --> GM["Mojang Official Mappings"]
    FF --> MM["Minecraft 1.20.1 客户端"]
    GK --> MM
    MM --> API["net.minecraftforge.client.event<br/>net.minecraftforge.common.MinecraftForge"]
    API --> CC["ClientCompanion"]
    API --> EVT["CompanionEvents"]
    API --> NET["CompanionNetwork"]
    MM --> MODC["AuroraCompanionMod"]
    CC --> MODC
```

**图表来源**
- [build.gradle:1-67](file://mod/companion-forge/build.gradle#L1-L67)
- [gradle.properties:1-14](file://mod/companion-forge/gradle.properties#L1-L14)
- [gradle-wrapper.properties:1-6](file://mod/companion-forge/gradle/wrapper/gradle-wrapper.properties#L1-L6)

**章节来源**
- [build.gradle:1-67](file://mod/companion-forge/build.gradle#L1-L67)
- [gradle-wrapper.properties:1-6](file://mod/companion-forge/gradle/wrapper/gradle-wrapper.properties#L1-L6)

## 性能考虑
- **HTTP 连接超时**：`HttpClient.newBuilder().connectTimeout(Duration.ofSeconds(5))`，避免长时间阻塞客户端线程。
- **异步请求**：所有 `/hello`、`/chat`、`/observe` 均通过 `HttpClient.sendAsync` + `CompletableFuture` 执行，不占用渲染线程。
- **请求超时**：单条请求 `HttpRequest.timeout(Duration.ofSeconds(30))`。
- **观察缓冲**：`MAX_BUFFER = 40` 限制队列长度，`flush` 时用新的 `ArrayList` 拷贝后清空原缓冲，既避免并发竞争又降低锁持有时间。
- **刷新周期**：`OBSERVE_FLUSH_TICKS = 400`（约 20 秒），平衡了上报频率与网络开销。
- **日志级别**：失败路径使用 `LOGGER.warn`，正常活动仅 `info`，避免频繁日志导致的 I/O 压力。
- **内存占用**：`gradle.properties` 设置 `-Xmx3G`，为 Gradle + ForgeGradle 的依赖解压与索引预留充足堆空间。
- **网络负载**：`CompanionNetwork.ActionMessage` 以 `Utf(64)` / `Utf(128)` 限制最大传输长度，配合 `Consumer` 在服务端主线程只做一次 `CompanionServer.handleAction` 派发，避免重复解码与串行阻塞。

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
- [build.gradle:61-67](file://mod/companion-forge/build.gradle#L61-L67)
- [settings.gradle:1-12](file://mod/companion-forge/settings.gradle#L1-L12)
- [gradle.properties:9-12](file://mod/companion-forge/gradle.properties#L9-L12)

### Forge 与 Fabric 混装限制
**现象**：同一游戏内同时安装 Forge 版与 Fabric 版 Aurora Companion 时报冲突或行为异常。
**原因**：两者都声称 `modId=aurora_companion`；Forge 端要求 `modLoader="javafml"` 与 `modId="forge"` 依赖，Fabric 端通过 `fabric.mod.json` 加载。Forge 与 Fabric 是两个互不相容的加载器，无法在同一 `mods.toml` 下共存，更无法共用同一个 modId。
**建议**：一个游戏只使用一种加载器下的版本；若需在不同启动场景间切换，应分别部署 Forge 版与 Fabric 版，不要同时安装。

**章节来源**
- [mods.toml:1-31](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L1-L31)
- [AuroraCompanionMod.java:1-46](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java#L1-L46)

### 服务端实体未生成 / 退出后物品丢失
**现象**：多人服务器无服务端模组时玩家看不到小七，或离线时随身物品不见。
**原因**：只有安装了本模组的服务端才会在 `CompanionEvents.onLogin` 中创建实体，`CompanionServer.collectOwned` 会遍历 `server.getAllLevels()` 并按拥有者 UUID 筛选；未安装时客户端只能退化为本地幽灵。另外，`CompanionServer.removeFor` 只在 `player.level() == companion.level()` 时才 `deliverCarried`，多实体/多维度情况下需在 `ensureCompanion` 阶段先把旧物品合并。
**建议**：检查服务端是否加载了 `aurora_companion`；若出现多实体残留，优先走 `ensureCompanion` 的单例合并路径而不是多次直接 spawn。

**章节来源**
- [CompanionEvents.java:22-40](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionEvents.java#L22-L40)
- [CompanionServer.java:26-101](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionServer.java#L26-L101)
- [CompanionServer.java:113-127](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionServer.java#L113-L127)

### 行动指令无效 / 客户端不发动作
**排查路径**：确认 `CompanionNetwork.PROTOCOL` 与服务端 `NetworkRegistry.newSimpleChannel` 的版本判定一致（均为 `"1"`）；检查 `CHANNEL.messageBuilder(ActionMessage.class, 0, NetworkDirection.PLAY_TO_SERVER)` 的 consumer 是否能拿到 `context.get().getSender()`，若为空则不会调用 `CompanionServer.handleAction`。此外 `/chat` 请求返回空 `reply` 时也会给出提示文案，可据此判断是网络不通还是远端返回为空。

**章节来源**
- [CompanionNetwork.java:19-43](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionNetwork.java#L19-L43)
- [ClientCompanion.java:76-105](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L76-L105)
- [ClientCompanion.java:245-265](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L245-L265)

## 结论
Forge 版以清晰的分层实现了与 Fabric 版等价的行为：`AuroraCompanionMod` 作为 `@Mod` 入口只负责注册实体、属性和客户端初始化；`CompanionEvents` 专注服务端玩家生命周期，`CompanionServer` 负责单一实体的幂等生成与物品迁移，`CompanionNetwork` 负责客户端 → 服务端的动作指令通道，真正的实体 AI 收敛在 `XiaoqiEntity` 中。它通过 ForgeGradle 6.0.54 与 Mojang 官方映射与 Fabric 版共享类名体系，借助 Manifest 与 `reobfJar` 保证发布产物正确；对外仅暴露一个 modId，内部通过 JVM 属性完成与启动器的装配。对于开发者而言，最大的注意事项是 **UTF-8 编码设置、BMCLAPI 兜底可用性、以及 Forge 与 Fabric 的互斥关系**。

## 附录：双实现分支对比

| 维度 | Forge 版 | Fabric 版 |
| --- | --- | --- |
| 加载框架 | Forge / FML (`javafml`) | Fabric Loader |
| Minecraft 版本 | 1.20.1 | 1.21.1 |
| Gradle 插件 | `net.minecraftforge.gradle` 6.0.54 | Fabric Loom (`fabric-loom-remap`) |
| 映射渠道 | Mojang official (`channel: 'official'`) | Loom official mappings |
| Java 版本 | JDK 17 (`languageVersion = of(17)`) | Java 21 (`release = 21`) |
| 模组入口 | `@Mod(MOD_ID)` + 构造方法 | `ModInitializer` / `ClientModInitializer` |
| 事件总线 | `MinecraftForge.EVENT_BUS.register(...)` | `ClientPlayConnectionEvents` / `ClientSendMessageEvents` 等 |
| 服务端实体生命周期 | `CompanionEvents` + `CompanionServer.ensureCompanion` | 由 Fabric 侧单独处理 |
| 客户端 → 服务端通信 | `CompanionNetwork.SimpleChannel` (`aurora_companion:actions`) | 由 Fabric 版自行实现 |
| 实体注册 | `DeferredRegister<EntityType<?>>` + `EntityAttributeCreationEvent` | `RegistryObject` / 早期 Forge 风格 |
| HTTP 客户端 | JDK `HttpClient` 静态实例 + `sendAsync` | JDK `HttpClient` 实例 + `sendAsync` |
| Manifest | Specification / Implementation 系列 + `finalizedBy 'reobfJar'` | 由 Loom 处理 remap，无手写 Manifest |
| 模组清单 | `META-INF/mods.toml` | `resources/fabric.mod.json` |
| 旧键鼠操控 | 已删除（无 `KeyMapping` / `gameMode`） | 已删除（无 `KeyMapping` / `gameMode`） |

**章节来源**
- [AuroraCompanionMod.java:1-46](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java#L1-L46)
- [CompanionEvents.java:1-41](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionEvents.java#L1-L41)
- [CompanionNetwork.java:1-76](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionNetwork.java#L1-L76)
- [CompanionServer.java:1-128](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionServer.java#L1-L128)
- [ClientCompanion.java:1-324](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L1-L324)
- [build.gradle:1-67](file://mod/companion-forge/build.gradle#L1-L67)
- [gradle.properties:1-14](file://mod/companion-forge/gradle.properties#L1-L14)
- [XiaoqiEntity.java:69-105](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiEntity.java#L69-L105)