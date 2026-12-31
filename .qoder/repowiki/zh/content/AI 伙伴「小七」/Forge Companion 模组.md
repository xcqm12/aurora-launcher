# Forge Companion 模组

<cite>
**本文档引用的文件**
- [AuroraCompanionMod.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java)
- [ClientCompanion.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java)
- [ClientSetup.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientSetup.java)
- [CompanionNetwork.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionNetwork.java)
- [CompanionResults.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionResults.java)
- [CompanionServer.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionServer.java)
- [XiaoqiEntity.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiEntity.java)
- [XiaoqiGeoModel.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiGeoModel.java)
- [XiaoqiGeoRenderer.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiGeoRenderer.java)
- [mods.toml](file://mod/companion-forge/src/main/resources/META-INF/mods.toml)
- [build.gradle（Forge）](file://mod/companion-forge/build.gradle)
- [gradle.properties（Forge）](file://mod/companion-forge/gradle.properties)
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

Aurora Companion「小七」是 Aurora 启动器配套的游戏内 AI 伙伴模组。它在玩家进入世界时随同出现，观察玩家操作（聊天内容、生命值变化、维度切换等），并通过本地回环服务与启动器内的 LLM 代理对话——玩家在聊天框输入以 `#ai` 开头的消息即可提问；收到响应后还可驱动「帮忙干活」逻辑（收集材料、打怪、合成、放置方块、熔炼物品、定点移动、箱子存取以及指定目标战斗），所有动作均走玩家自身客户端或集成服务端实体，不修改远程服务端规则。

本技术文档聚焦 **Forge 版 Companion 模组**（位于 `mod/companion-forge`，当前 `mod_version=1.0.3`），并与其 Fabric 版（`mod/companion`）及启动器侧（`src-tauri`）进行对照，涵盖模组入口注册、GeckoLib 模型渲染管线、聊天命令解析转发、结构化参数与结果回灌的数据交互方式、编译配置要点、差异对照表以及 1.20.1 兼容性说明与常见故障排查。

「自我意识」是角色扮演设定：小七有名字、性格和对玩家习惯的记忆，但它并不真的拥有意识，也不会替玩家操作游戏——它只观察、陪伴和聊天，所有游戏操作仍由玩家自己完成。

## 项目结构

Forge 版 Companion 采用标准的 Forge 项目布局，模块目录为 `mod/companion-forge`。1.0.3 版本在早期基础上新增**结果队列与启动器回灌**（`CompanionResults`）、将动作从单人的纯本地逻辑拆分为**客户端网络通道 + 服务端实体**的协作（`CompanionNetwork` + `CompanionServer`），并将执行器职责下沉到 `XiaoqiEntity` 自身。源码结构如下：

```mermaid
graph TB
    subgraph "mod/companion-forge"
        CFG["gradle.properties<br/>minecraft_version=1.20.1 / forge_version=47.4.28 / geckolib_version=4.8.4 / mod_version=1.0.3"]
        BUILD["build.gradle<br/>ForgeGradle 6.0.54 + geckolib-forge<br/>Java 17 / UTF-8 / reobfJar"]
        TOML["META-INF/mods.toml<br/>modId=aurora_companion<br/>dependencies: forge / minecraft / geckolib"]
        MOD["AuroraCompanionMod.java<br/>@Mod 入口 / DeferredRegister ENTITY_TYPES / register()"]
        CS["ClientSetup.java<br/>EntityRenderersEvent.RegisterRenderers"]
        CC["ClientCompanion.java<br/>事件总线 / #ai 转发 / 观察上报 / flushResults"]
        CN["CompanionNetwork.java<br/>SimpleChannel / ActionMessage(paramsJson)"]
        CT["CompanionResults.java<br/>推入队列 push / drain / clear / state 发布"]
        E["XiaoqiEntity.java<br/>handleServerAction / tick 执行器<br/>goto/chest/smelt/place/give/discard/say/fight/pickup"]
    end
    subgraph "mod/companion（Fabric 参照）"
        fab_client["AuroraCompanionClient.java"]
    end
    subgraph "src-tauri（启动器侧）"
        ai_rs["ai.rs<br/>ensure_server / jvm_args<br/>AiSettingsView"]
        launch_rs["launch.rs<br/>LaunchContext.ai_args"]
    end
    CFG --> BUILD
    BUILD --> TOML
    BUILD --> MOD
    MOD --> CS
    MOD --> CC
    MOD --> CN
    MOD --> E
    CC --> CT
    CC --> CN
    CN -->|ActionMessage(action,target,count,paramsJson)| E
    E --"executeResult → CT.push"| CT
    ai_rs -.->|"注入 -Daurora.ai.* JVM 属性"| CC
    fab_client -.->|"逻辑等价"| CC
```

**图表来源**
- [build.gradle（Forge）:1-67](file://mod/companion-forge/build.gradle#L1-L67)
- [gradle.properties（Forge）:1-15](file://mod/companion-forge/gradle.properties#L1-L15)
- [mods.toml:1-38](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L1-L38)
- [AuroraCompanionMod.java:1-46](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java#L1-L46)
- [CompanionNetwork.java:1-98](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionNetwork.java#L1-L98)
- [CompanionResults.java:1-54](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionResults.java#L1-L54)

**Section sources**
- [build.gradle（Forge）:1-67](file://mod/companion-forge/build.gradle#L1-L67)
- [gradle.properties（Forge）:1-15](file://mod/companion-forge/gradle.properties#L1-L15)

## 核心组件

Forge 版 1.0.3 由八个 Java 源文件组成，职责按模组生命周期、网络层、运行时行为与渲染层分层：

| 组件 | 文件 | 职责 |
| --- | --- | --- |
| 模组入口 | [AuroraCompanionMod.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java) | `@Mod(MOD_ID)` 注册模组 ID；`DeferredRegister<EntityType<?>>` 注册 `xiaoqi` 实体类型；构造函数内 `ENTITY_TYPES.register(...)`、添加 `onAttributes` 监听、调用 `CompanionNetwork.register()` 并在客户端分支调用 `ClientCompanion.init()` |
| 客户端渲染注册 | [ClientSetup.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientSetup.java) | 以 `@Mod.EventBusSubscriber(bus=MOD, value=Dist.CLIENT)` 声明，订阅 `EntityRenderersEvent.RegisterRenderers`，将 `XiaoqiGeoRenderer` 绑定到 `AuroraCompanionMod.XIAOQI` |
| 客户端主体 | [ClientCompanion.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java) | 读取 JVM 属性、注册 FML 事件监听器、实现 `#ai` 命令拦截转发、观察事件缓冲上报、通过 `flushResults()` 每 60 tick 把执行结果 POST 给 `/result`、控制跟随实体与单人世界的动作网络发送 |
| 结果回灌 | [CompanionResults.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionResults.java) | 线程安全的暂存队列：`push` 上限 8 条（超长截断至 160 字符）、`drain` 取走后清空、`clear` 用于登出清理，同时维护仅客户端可读的 `publishState(state)` / `state()` 字符串快照（模式 + 随身栏） |
| 网络传输 | [CompanionNetwork.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionNetwork.java) | 客户端 → 服务端 `PLAY_TO_SERVER` 的 `SimpleChannel`（命名空间 `aurora_companion:actions`，协议 `"1"`），消息类型 `ActionMessage` 携带 `action/target/count/paramsJson`；服务端 `consumerMainThread` 中转发到 `CompanionServer.handleAction` |
| 服务端管理 | [CompanionServer.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionServer.java) | 确保每个玩家身边一只独立的小七：`ensureCompanion` 去重/重建、`relocateForOwner` 迁移、`removeFor` 退出清理交物，并提供带可选 `JsonObject params` 的 `handleAction` 重载 |
| 行为执行器 | [XiaoqiEntity.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiEntity.java) | `PathfinderMob` + `GeoEntity` 本体：`handleServerAction(action, target, count, params)` 统一分发全部动作（含新动作 `goto/chest_put/take/view/smelt/place/give/discard`），tick 推进各任务状态机 |
| 实体与模型 | [XiaoqiGeoModel.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiGeoModel.java)、[XiaoqiGeoRenderer.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiGeoRenderer.java) | `XiaoqiGeoModel` 指向 `geo/silver_bell.geo.json` / `textures/entity/silver_bell.png` / `animations/silver_bell.animation.json`；`XiaoqiGeoRenderer` 扩展 `GeoEntityRenderer` 并挂载 `XiaoqiMeshLayer` |

模组的运行时行为完全由 `ClientCompanion.init()` 驱动：若启动器未注入 `-Daurora.ai.port` 或 `-Daurora.ai.token`，则记录日志并保持沉默，不阻塞游戏运行。

**Section sources**
- [AuroraCompanionMod.java:1-46](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java#L1-L46)
- [ClientSetup.java:1-18](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientSetup.java#L1-L18)
- [ClientCompanion.java:1-523](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L1-L523)
- [CompanionNetwork.java:1-98](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionNetwork.java#L1-L98)
- [CompanionResults.java:1-54](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionResults.java#L1-L54)
- [CompanionServer.java:1-135](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionServer.java#L1-L135)
- [XiaoqiEntity.java:1-2380](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiEntity.java#L1-L2380)

## 架构总览

Forge 版 Companion 与启动器之间采用「纯 HTTP 本地回环」设计，不涉及网络端口暴露；同时在 Minecraft 进程内使用 Forge 的 Mod 生命周期对象（DeferredRegister / EventBusSubscriber）完成实体类型与渲染器的注册。动作指令走 Forge `SimpleChannel` 在单人集服内收发，结果回灌又回到 HTTP 本地回环写回启动器。

```mermaid
graph LR
    subgraph "JVM 进程（Minecraft 客户端）"
        MC["Minecraft 客户端"]
        MOD["AuroraCompanionMod(@Mod) / ENTITY_TYPES / CompanionNetwork.register()"]
        CS["ClientSetup(EntityRenderersEvent.RegisterRenderers)"]
        CC["ClientCompanion(#ai 转发 / 观察上报 / dispatchAction / flushResults)"]
        CT["CompanionResults(push/drain/clear/state)"]
        CN["CompanionNetwork.sendAction → SimpleChannel :actions"]
        ENT["XiaoqiEntity(handleServerAction / tick 任务机)"]
    end
    subgraph "GeckoLib 渲染管线"
        MODEL["XiaoqiGeoModel(geo/texture/animation)"]
        RENDER["XiaoqiGeoRenderer(GeoEntityRenderer + MeshLayer)"]
    end
    subgraph "同源浏览器策略"
        LOOP["http://127.0.0.1:<port>"]
    end
    subgraph "Aurora 启动器(Tauri/Rust)"
        Svc["AI 本地服务 accept_loop()"]
        LLM["LLM 代理 OpenAI 兼容接口"]
        MEM["data_dir/ai/memory/<player>.json"]
    end
    MOD --> ENT
    MOD --> CC
    MOD --> CN
    CS --> RENDER
    RENDER --> MODEL
    CC --> CT
    CC --> CN
    CN --> ENT
    ENT --"executeResult →"| CT
    CT -.->|"drain"| CC
    CC --> LOOP
    LOOP --> Svc
    Svc --> LLM
    Svc --> MEM
    Svc -.->|"回复 remark/reply/action"| MC
```

**图表来源**
- [AuroraCompanionMod.java:20-46](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java#L20-L46)
- [ClientSetup.java:12-17](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientSetup.java#L12-L17)
- [XiaoqiGeoRenderer.java:1-17](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiGeoRenderer.java#L1-L17)
- [ClientCompanion.java:202-260](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L202-L260)
- [ClientCompanion.java:401-425](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L401-L425)
- [CompanionNetwork.java:20-42](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionNetwork.java#L20-L42)
- [CompanionResults.java:1-54](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionResults.java#L1-L54)

### 关键流程时序

```mermaid
sequenceDiagram
    participant JVM as "JVM"
    participant Mod as "AuroraCompanionMod"
    participant Net as "Forge SimpleChannel :actions"
    participant Server as "CompanionServer"
    participant Entity as "XiaoqiEntity"
    participant CC as "ClientCompanion"
    participant Results as "CompanionResults"
    participant Tauri as "Tauri AI 服务"

    JVM->>Mod: new AuroraCompanionMod()
    Mod->>Net: CompanionNetwork.register() (messageBuilder)
    Mod-->>CC: FMLEnvironment.dist.isClient() ? init()
    CC->>CC: 读取 -Daurora.ai.port/token/player
    Note over CC,Tauri: onLoggingIn → POST /hello
    Tauri-->>CC: {greeting}
    CC-->>Tauri: 此后每 400 tick 批量上报 /observe

    Note over CC: 每 60 tick 调用 flushResults()
    CC->>Results: drain()
    alt 有结果
        CC->>Tauri: POST /result {player,result}
    end

    CC->>CC: ask(question) → POST /chat
    Tauri-->>CC: {reply, action, target, count, params}
    CC->>CC: dispatchAction(action,target,count,params)
    alt 单机 world
        CC->>Net: sendAction(...) 封装 ActionMessage
        Net->>Server: consumerMainThread → handleAction(...)
        Server->>Entity: handleServerAction(owner, action, target, count, params)
        Entity-->>Results: executeResult(...)
        Note over CC: 下一轮 flushResults 带回启动器
    else 多人服务器
        CC->>CC: handleGhostAction(...) 仅更新本地幽灵
    end
```

**图表来源**
- [AuroraCompanionMod.java:20-46](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java#L20-L46)
- [ClientCompanion.java:136-176](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L136-L176)
- [ClientCompanion.java:202-260](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L202-L260)
- [ClientCompanion.java:314-343](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L314-L343)
- [ClientCompanion.java:401-425](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L401-L425)
- [CompanionNetwork.java:20-42](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionNetwork.java#L20-L42)
- [CompanionServer.java:85-100](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionServer.java#L85-L100)

## 组件详解

### AuroraCompanionMod：Forge 模组入口

入口类使用 `net.minecraftforge.fml.common.Mod` 注解，模组 ID 常量 `MOD_ID = "aurora_companion"` 定义在类内，并提供一个 `static final DeferredRegister<EntityType<?>> ENTITY_TYPES` 与配套的 `RegistryObject<EntityType<XiaoqiEntity>> XIAOQI`。构造函数中依次：

1. 调用 `ENTITY_TYPES.register(FMLJavaModLoadingContext.get().getModEventBus())` 把实体类型注册表挂入 Mod 级事件总线；
2. 向 Mod EventBus 添加 `onAttributes(EntityAttributeCreationEvent)` 监听，写入 `xiaoqi` 实体的属性集合（最大生命 20、移动速度 0.3）；
3. 调用 `CompanionNetwork.register()` 建立客户端 → 服务端的动作网络通道；
4. 仅在 `FMLEnvironment.dist.isClient()` 时调用 `ClientCompanion.init()`。

关键点：
- 模组不再持有静态实例引用，生命周期由 FML 管理；
- 除 `init()` 调用外不做任何运行时副作用，把全部客户端行为交给 `ClientCompanion`；
- 实体类型改为 `MobCategory.MISC`，尺寸 `0.6 × 1.85`、追踪距离 10；
- 将网络注册前置，使 `CompanionNetwork` 的 `registered` 守卫能在工作簿加载阶段被正确置位。

**Section sources**
- [AuroraCompanionMod.java:1-46](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java#L1-L46)

### ClientSetup：客户端渲染器注册

单独成类的客户端渲染注册点。以 `@Mod.EventBusSubscriber(modid = AuroraCompanionMod.MOD_ID, bus = Mod.EventBusSubscriber.Bus.MOD, value = Dist.CLIENT)` 标注，私有构造体，公开静态方法 `onRegisterRenderers` 订阅 `EntityRenderersEvent.RegisterRenderers`，调用 `event.registerEntityRenderer(AuroraCompanionMod.XIAOQI.get(), XiaoqiGeoRenderer::new)` 完成映射。注释说明单独成类的目的是避免嵌套类被注解扫描漏掉。

**Section sources**
- [ClientSetup.java:1-18](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientSetup.java#L1-L18)

### CompanionResults：结果队列与启动器回灌（新增）

作为「动作执行结果」返回启动器的暂存队列，`CompanionResults` 是一个 `final` 工具类（私有构造体），内部维护：

- 固定容量 `MAX_PENDING = 8` 的 `ArrayList<String>` `PENDING`；
- 静态 volatile 字符串 `latestState`，供客户端读模式/随身栏快照；
- `push(message)` 安全写入：空串直接丢弃；已满时删除最旧一条（`remove(0)`）；超过 160 字符的消息会被截断；
- `drain()` 取走全部并清空，空时返回 `List.of()`；
- `clear()` 用于登出时一并清零；
- `publishState(state)` / `state()` 用于服务端写入、客户端单向读取的状态文本。

该队列只在 `CompanionServer` 端由 AI 线程 `push`，再由客户端 `ClientCompanion.flushResults()` 每 60 tick 定时 `drain`，拼接为 `{player, result}` JSON POST 给 `/result` 接口。启动器把它写成对话里的一条系统消息——这样伙伴下一轮就知道自己到底做成没有，而不是永远以为「我这就去」。

**Section sources**
- [CompanionResults.java:1-54](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionResults.java#L1-L54)

### CompanionNetwork：动作通道（结构化参数透传）

该类是客户端 → 服务端的动作通道，负责把启动器解析出的动作交给集成服务端上的小七实体执行。关键变更：

- 使用 Forge `SimpleChannel`，协议常量 `PROTOCOL = "1"`，频道名 `ResourceLocation(MOD_ID, "actions")`；
- `register()` 中以 `messageBuilder(ActionMessage.class, 0, PLAY_TO_SERVER).encoder(...).decoder(...).consumerMainThread(...).add()` 注册编码器、解码器与服务端处理器；
- `sendAction(action, target, count, paramsJson)` 由客户端在单人场景下调用，把参数用 `GSON.toJson(params)` 序列化为字符串；
- 内部类 `ActionMessage` 新增可选字段 `paramsJson`：编码时写入（上限 2048 字符，超长截断）；`params()` 方法尝试用 `JsonParser.parseString` 反序列化，失败或为空则返回 `null`，此时上层会退化到使用 `target` / `count` 这两个旧字段。

这条链路的意义是：**旧版启动器仍可通过 `target` / `count` 传参，新版启动器则以 `params` 为准**。

**Section sources**
- [CompanionNetwork.java:1-98](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionNetwork.java#L1-L98)

### CompanionServer：服务端实体管理（附带结构化参数）

`CompanionServer` 提供玩家维度生命周期的实体保障与动作分发两个职责：

- `ensureCompanion(ServerPlayer)`：收集已归属玩家的实体，保留同一维度的那只；无实体则 `spawnNew` 并拷贝随身物品到新实体，并把多余旧实体合并吸收再移除；
- `relocateForOwner(ServerPlayer, XiaoqiEntity)`：跨维度/重生时把随身物品带到新世界并回收旧实体；
- `removeFor(ServerPlayer)`：玩家退出世界时把携带物还给玩家并销毁所有小七实体；
- `handleAction(player, action, target, count)` 保持向后兼容的旧重载；
- **新的 `handleAction(player, action, target, count, JsonObject params)` 重载**：当服务端收到结构化参数时就原样传给 `XiaoqiEntity.handleServerAction`，由实体依据 `params` 决定具体行为，缺失时回退到 `target` / `count`。

**Section sources**
- [CompanionServer.java:1-135](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionServer.java#L1-L135)

### XiaoqiEntity：跟随实体本体与执行器（更新项）

继承 `PathfinderMob` 并实现 `software.bernie.geckolib.animatable.GeoEntity`。它是目前整个 Forge 版的执行中枢，既负责 GeckLib 动画驱动，也负责所有真实玩法动作。

#### Mode 枚举与工作通道

`Mode` 新增 `COLLECT`（收集）、`PICKUP`（拾取）、`FIGHT`（战斗）三个值，对应实体行为状态；工作通道常量包括 `WORK_NONE` / `WORK_MINE` / `WORK_HAMMER` / `WORK_WATER` / `WORK_ATTACK`。实体还维护一组 v1.0.3 新增的任务字段：`placeKind/placeLeft/placePlaced/placeTimer`（放置方块）、`gotoTarget/gotoTeleported`（定点移动）、`chestGoal/chestItem/chestAmount/chestPos`（箱子存取/查看）、`smeltKind/smeltAmount/smeltPos`（熔炉烧炼）、`fightKind`（点名目标）、`pickupWanted/pickupDone`（拾取额度）。

#### 指令入口与已支持的动作

`handleServerAction(ServerPlayer owner, String action, String target, int count, JsonObject params)` 是唯一统一的指令入口（另有只接收四个参数的兼容重载）。参数解析辅助方法包括 `prefer(first, fallback)`、`param(params, key)`、`intParam(params, key, fallback, min, max)`、`numParam`、`parseCoords(raw)`。支持的动作分类如下：

| action | 行为 |
| --- | --- |
| `follow` | 复位任务，`setMode(FOLLOW)` |
| `stop` | 复位任务，`setMode(STOP)` |
| `come` | 复位任务，跟随并传送回主人身边，交付随身物品 |
| `look` | 读取 `seconds`（默认 `count > 0 ? count : 5`，范围 1–60） |
| `explore` / `auto` | 开启探索，读取 `radius`（默认 `count`，范围 8–48） |
| `collect` | 按 `kind`（缺省 `target`）与 `num`（默认 `count`，范围 1–64）进入收集态并拉近距离 |
| `pickup` | 进入拾取态，读取 `num`（默认 0，不限数量） |
| `fight` | 进入战斗态，`mob` 参数为空时匹配任何敌对生物 |
| `craft` | 按 `item` / `num` 做工作台合成 |
| `place` | 开始放置方块，按 `type` / `num`（1–16） |
| `goto` | 按 `x/y/z` 坐标定点移动，失败回退解析 `120, 71, -44` 形式的旧坐标串 |
| `chest_put` / `chest_take` / `chest_view` | 打开箱子目标，读 `item` / `num` |
| `smelt` | 按 `item` / `num` 在熔炉烧炼 |
| `give` | 从随身栏取出物品交给玩家 |
| `discard` | 丢弃指定种类物品 |
| `say` | 输出消息，`message` 为空时使用 `target` |
| 其他 | 忽略 |

#### tick 任务推进

`tickPendingTask(owner)` 在 FOLLOW 模式下优先处理短任务（`goto` → `chest` → `smelt` → `place`）并返回占用标记；`walkUpTo(target, reach, heightTolerance)` 判定到达/导航停滞（70 tick 以上视为卡住，返回 `WALK_STUCK`）；`startGoTo` 接受结构化 `x/y/z` 或旧逗号分隔串，超出加载区块则拒绝提示，超过 64×64 格时原地传送至地面高度。这些新方法与原有的 `collect` / `pickUp` / `fight` / `craft` / `place` 共同组成了 1.0.3 的完整动作族。

**Section sources**
- [XiaoqiEntity.java:86-238](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiEntity.java#L86-L238)
- [XiaoqiEntity.java:1153-1546](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiEntity.java#L1153-L1546)

### XiaoqiGeoModel：GeckoLib 模型入口

继承 `GeoModel<XiaoqiEntity>`，通过 `ResourceLocation` 定位三类资源：`geo/silver_bell.geo.json`、`textures/entity/silver_bell.png`、`animations/silver_bell.animation.json`，均属于 `AuroraCompanionMod.MOD_ID`。`getRenderType` 返回 `RenderType.entityCutoutNoCull(texture)`，支持带透明通道的皮肤贴图。

**Section sources**
- [XiaoqiGeoModel.java:1-40](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiGeoModel.java#L1-L40)

### XiaoqiGeoRenderer：渲染器

继承 `GeoEntityRenderer<XiaoqiEntity>`，构造时传入 `new XiaoqiGeoModel()`，设置阴影半径 `0.5F`，并调用 `addRenderLayer(new XiaoqiMeshLayer(this))` 叠加脸颊、眼片、围裙刺绣鲸鱼等 mesh 元素层。

**Section sources**
- [XiaoqiGeoRenderer.java:1-17](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiGeoRenderer.java#L1-L17)

### ClientCompanion：客户端主体（更新项）

该类仍是 `final` 工具类（私有构造），以静态字段集中管理状态。相比早期版本，其关注点现在同时覆盖「陪伴对话」「执行器调度」「结果回灌」三条线。

#### 初始化与 JVM 属性注入

`init()` 负责：
1. 从系统属性读取 `aurora.ai.port`、`aurora.ai.token`、`aurora.ai.player`，默认值分别为空串、空串、`Player`；
2. 计算 `active = !port.isEmpty() && !token.isEmpty()`，失败时直接返回并输出提示信息；
3. 通过 `MinecraftForge.EVENT_BUS.register(new Object() { ... })` 一次性注册五个匿名监听器对象，利用 Java 匿名类的 `@SubscribeEvent` 方法名约定完成事件绑定。

这种「匿名对象 + 反射注册」写法是 Forge 在不引入额外包的前提下快速注册多事件的常用技巧。

**Section sources**
- [ClientCompanion.java:58-110](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L58-L110)

#### 聊天命令 `#ai` 的解析与转发

`ClientChatEvent` 监听器以 `EventPriority.HIGHEST` 优先级注册，确保能先于其他插件处理聊天事件：
- 若在世界内且消息以 `#ai` 开头，截取剩余部分作为问题；
- 非空时调用 `ask(question)`；
- 最后 `event.setCanceled(true)` 阻断原消息上屏，避免重复显示；
- 普通聊天消息则写入 `record("聊天", message)` 作为观察素材。

`onChatReceived(ClientChatReceivedEvent)` 会把收到的系统消息截断至 120 字符后再记录为「系统消息」类型。

`ask()` 实现了防抖与排队语义，并且是行为执行器链路的入口：
- 若已处于等待回复状态（`awaitingReply == true`），立即输出「小七还在想上一句话，稍等…」；
- 否则置位 `awaitingReply`，先输出「小七正在思考…」，再 POST `/chat`；
- 成功回调中根据 `reply` 是否为空分别输出回答或走神提示，复位 `awaitingReply`，然后取出 `action / target / count / params` 四个字段，非空时调用 `dispatchAction(action, target, count, params)`；
- 异常分支输出「小七暂时联系不上思绪：检查启动器 AI 设置」并复位标志位。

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
    Thinking --> PostChat["POST /chat {player, message, state}"]
    PostChat --> Ok{"请求成功？"}
    Ok -->|是| Reply["根据 reply 决定是否说回答"] --> Reset["awaitingReply=false"]
    Reply --> HasAction{"有 action 且非 none？"}
    HasAction -->|是| Dispatch["dispatchAction(action,target,count,params)"]
    HasAction -->|否| Cancel
    Dispatch --> Done(["事件结束"])
    Ok -->|否| Error["说：小七暂时联系不上思绪…<br/>检查启动器 AI 设置"] --> Cancel
    RecordChat --> End(["事件结束"])
    Cancel --> End
    Reset --> End
```

**图表来源**
- [ClientCompanion.java:64-90](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L64-L90)
- [ClientCompanion.java:314-343](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L314-L343)

#### 观察事件缓冲与批量上报

`record(type, detail)` 将事件按 `type\|detail` 格式追加到容量上限为 `MAX_BUFFER = 40` 的 `ArrayDeque`；当超出上限时丢弃最旧的一条（先进先出），并加锁保护并发安全。

`flushObservations(Minecraft)` 每 400 tick（`OBSERVE_FLUSH_TICKS`）且在缓冲非空时触发：
- 复制缓冲并清空，避免长时间持锁；
- 组装 JSON 对象 `{player, position, health, state, eventsJson}`，其中 `eventsJson` 是手动拼接的 JSON 数组字符串（对 `\` 和 `"` 做转义）；
- POST `/observe`，成功后提取 `remark` 字段并通过 `say()` 播报。

`onTick()` 中还维护了生命周期观察：
- 生命值为 0 且上一条大于 0 时记录「死亡」；
- 生命值一次下降超过 4 时记录「受伤」；
- 维度标识变化时记录「维度切换」。

**Section sources**
- [ClientCompanion.java:112-200](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L112-L200)
- [ClientCompanion.java:202-260](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L202-L260)

#### 执行结果回灌（/result 边）

这是 1.0.3 的新增链路。`onTick()` 中除了每 400 tick 刷新观察外，还增加 `if (tickCounter % 60 == 0) { flushResults(); }`。`flushResults()` 在 `!active` 时直接返回；否则调用 `CompanionResults.drain()` 取走全部结果，无结果则跳过，否则把结果以 `；` 拼接进 `{player, result}` JSON 并 POST 到 `/result`。

`dispatchAction(action, target, count, params)` 承担分发职责：单人世界里通过 `CompanionNetwork.sendAction(action, target, count, params == null ? "" : GSON.toJson(params))` 发给集成服务端；多人服务器（不含本模组）则落到 `handleGhostAction(...)`，只更新本地幽灵状态（`follow / stop / come / look / say / explore / auto`），其余动作提示「多人服务器里小七只能跟随、探索和陪你聊天，收集物品需要单人世界哦」。

`companionState()` 会在多人回退场景返回中文说明，让启动器侧知道当前能力受限。

**Section sources**
- [ClientCompanion.java:234-260](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L234-L260)
- [ClientCompanion.java:401-425](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L401-L425)
- [ClientCompanion.java:427-457](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L427-L457)

#### 跟随实体与 GeckoLib 联动

多人回退场景下的幽灵逻辑由 `tickGhost(Minecraft)` 驱动：首次发现幽灵缺失或不属于当前世界时，通过 `AuroraCompanionMod.XIAOQI.get().create(client.level)` 创建实体并设置 `markGhost()`、固定 ID `GHOST_ENTITY_ID = 95270001`、位置与跟随模式后加入世界。后续每 tick 根据 `FOLLOW` 或 `EXPLORE` 更新锚点（跟随时基于玩家视角推算后方 + 右侧环绕点，探索时随机半径 4–12 的 wander target），并在距离过远（>20 / >22）时重新定位。最终通过 `follower.clientTick()` 驱动几何位移与动画；登出时 `removeGhost()` 调用 `discard()` 释放引用。

单人世界中则交由服务端实体（`XiaoqiEntity`）真正存在并活动；客户端只观测并发起动作。

**Section sources**
- [ClientCompanion.java:202-260](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L202-L260)

#### 与本地服务的 HTTP 通信

`post(path, body)` 统一发起请求：
- 目标地址 `http://127.0.0.1:{port}{path}`；
- 请求头携带 `Authorization: Bearer {token}` 与 `Content-Type: application/json`；
- 30 秒超时；
- 响应体反序列化为 `JsonObject`；
- 失败时记 Warn 日志并返回空 `JsonObject`（上层据此判断无回复）。

辅助方法 `runOnClient(Runnable)` 通过 `Minecraft.getInstance().execute(task)` 切回客户端线程；`stringField` / `intField` / `objectField` 是安全的 JSON 字段取值封装；`escape(value)` 针对 JSON 拼接场景对 `\` 和 `"` 做转义。

**Section sources**
- [ClientCompanion.java:202-260](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L202-L260)
- [ClientCompanion.java:314-393](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L314-L393)

## 依赖关系分析

Forge 版本的依赖声明集中在 `mods.toml`、`build.gradle` 与 `gradle.properties` 三处。

```mermaid
graph TB
    FG["ForgeGradle 6.0.54"]
    MCP["Mojang Official Mappings"]
    MC["Minecraft 1.20.1"]
    FORGE["net.minecraftforge:forge:1.20.1-47.4.28"]
    GECKOLIB["software.bernie.geckolib:geckolib-forge-1.20.1:4.8.4"]
    MOD["aurora-companion-forge.jar"]
    JDK["JDK 17（强制语言等级）"]
    GSON["Gson（运行时）"]
    SLF4J["SLF4J（Logger）"]

    FG --> FORGE
    FG --> MCP
    FORGE --> MC
    MOD --> FORGE
    MOD --> GECKOLIB
    MOD --> JDK
    MOD --> GSON
    MOD --> SLF4J
```

**图表来源**
- [build.gradle（Forge）:1-67](file://mod/companion-forge/build.gradle#L1-L67)
- [gradle.properties（Forge）:1-15](file://mod/companion-forge/gradle.properties#L1-L15)
- [mods.toml:1-38](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L1-L38)

| 依赖项 | 声明位置 | 版本约束 | 作用 |
| --- | --- | --- | --- |
| Forge 模组加载器 | [mods.toml:1-5](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L1-L5) | `loaderVersion="[47,)"` | 要求 Forge 47+ |
| Forge 运行时依赖 | [mods.toml:19-24](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L19-L24) | `[47,)`，`side="CLIENT"` | 强制客户端依赖 |
| Minecraft | [mods.toml:26-31](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L26-L31) | `[1.20.1,1.21)` | 限定主版本区间 |
| GeckoLib | [mods.toml:33-38](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L33-L38) | `[4.8.4,)`，`ordering="AFTER"`，`side="CLIENT"` | 必须安装，后置排序 |
| Forge 依赖库 | [build.gradle:41](file://mod/companion-forge/build.gradle#L41) | `${minecraft_version}-${forge_version}` | `1.20.1-47.4.28` |
| GeckoLib 运行时 | [build.gradle:44](file://mod/companion-forge/build.gradle#L44) | `geckolib-forge-1.20.1:${geckolib_version}` | `4.8.4` |
| ForgeGradle | [build.gradle:3-7](file://mod/companion-forge/build.gradle#L3-L7) | `6.0.54`（固定版本） | 构建脚本依赖 |
| Mappings | [build.gradle:35-38](file://mod/companion-forge/build.gradle#L35-L38) | `channel='official'` | 官方映射，与 Fabric 版一致 |
| Java | [build.gradle:23](file://mod/companion-forge/build.gradle#L23) | 17 | 源码编译等级 |
| Cloudsmith Maven | [build.gradle:62](file://mod/companion-forge/build.gradle#L62) | — | GeckoLib 下载源 |
| Gradle 版本号 | [gradle.properties:6-12](file://mod/companion-forge/gradle.properties#L6-L12) | `mod_version=1.0.3` / `forge_version=47.4.28` / `geckolib_version=4.8.4` | 由构建阶段读取 |

**Section sources**
- [mods.toml:1-38](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L1-L38)
- [build.gradle（Forge）:1-67](file://mod/companion-forge/build.gradle#L1-L67)
- [gradle.properties（Forge）:1-15](file://mod/companion-forge/gradle.properties#L1-L15)

## 性能考量

- **观察事件批量上报**：`OBSERVE_FLUSH_TICKS = 400` 使得即使每秒大量聊天消息，也最多每 20 秒发送一次 `/observe`，避免过度请求。
- **环形缓冲**：`eventBuffer` 最大 40 条，超出即丢弃最旧者，内存占用恒定。
- **异步 HTTP**：`HttpClient.sendAsync` 配合 `CompletableFuture`，不阻塞渲染线程；仅在 tick 末尾执行副作用。
- **单例 HttpClient**：类级别 `static final` 实例复用连接，减少握手开销。
- **连接超时而不断开主流程**：网络错误仅记 Warn 日志并返回空对象，保证游戏可继续游玩。
- **JVM 堆分配**：Gradle 默认 `-Xmx3G`，避免大型 world 下 GC 抖动。
- **结果队列限流**：`CompanionResults.MAX_PENDING = 8`，单条 ≤160 字符，`flushResults()` 每 60 tick 才 drain 一次 POST `/result`，不会刷屏。
- **GeckoLib 实例缓存**：`XiaoqiEntity` 使用 `AnimatableInstanceCache` 管理动画状态，避免每次渲染重建缓存；`XiaoqiGeoRenderer` 只构造一次 `XiaoqiGeoModel`，共享模型资源。
- **轻量实体**：`XiaoqiEntity` 禁用重力、不可推送且不可碰撞，不参与原版 AI 与物理计算，降低每 tick 负担。
- **多段任务串行化**：`tickPendingTask` 只逐项推进 `goto/chest/smelt/place`，任一任务占用则该 tick 不做别的事，避免并发导致的位置撕裂。

[本节为通用指导，不涉及具体代码片段]

## 兼容性说明与常见问题

### Forge 1.20.1 兼容性

- Minecraft 版本：`gradle.properties` 中 `minecraft_version=1.20.1`，`mods.toml` 中 `versionRange="1.20.1,1.21)"`。
- Forge 版本：`forge_version=47.4.28`，对应 `net.minecraftforge:forge:1.20.1-47.4.28`。
- Mappings：使用 Mojang 官方映射（`channel: 'official'`），与 Fabric 版同一套类名体系，保证 `Allay`、`ClientLevel` 等 API 一致。
- 源码编码：`JavaCompile.options.encoding = 'UTF-8'` 且 `processResources.filteringCharset = 'UTF-8'`，用于规避 Windows javac 默认 GBK 导致的中文乱码。
- 实体注册差异：Forge 1.20.1 中 `ClientLevel.addEntity` 为 `private`，改用公开等价方法 `putNonPlayerEntity(int id, Entity)`；Fabric 版则可直接调用 `addEntity`。
- GeckoLib 版本：`geckolib_version=4.8.4`，`mods.toml` 要求 `[[dependencies.aurora_companion]] modId="geckolib"` 且 `versionRange="[4.8.4,)"`、`ordering="AFTER"`，确保先加载基础 GeoLib 后再加载本模组。
- 资源路径：模型/纹理/动画资源使用 `AuroraCompanionMod.MOD_ID`（`aurora_companion`）命名空间，对应 `assets/aurora_companion/{geo,textures/entity,animations}/silver_bell.*`，而非 Fabric 版所用的资源根。

### 模组版本提升（1.0.1 → 1.0.3）带来的兼容面

`mod_version` 由 `1.0.1` 升级为 `1.0.3`，主要引入以下对旧版客户端/启动器保持兼容的设计：

- `CompanionNetwork.ActionMessage.paramsJson` 为空或无效时 `params()` 返回 `null`，实体侧一律回落使用 `target` / `count`（例如 `collect` 的 `num`、`look` 的 `seconds`、`fight` 的 `mob`、`chest_*/smelt/place/give/discard` 的 `num` 与 `item`）；
- `handleServerAction(owner, action, target, count)` 这个四参数重载仍然可用，由五参数重载直接委托；
- `ClientCompanion.dispatchAction` 在 `params` 为 `null` 时会序列化空字符串 `""`，确保编解码两端字段对齐。

因此，**旧版启动器只要仍传递 `target` / `count`，就能继续使用 `follow / stop / come / look / collect / fight / craft / place` 等动作**；而新版启动器应优先写入 `params` 对象。

### Forge 版本冲突

**症状**：模组无法加载或提示 `modLoader` 版本不匹配。

**原因**：`mods.toml` 声明 `loaderVersion="[47,)"` 与 `[[dependencies.aurora_companion]]` 中 `modId="forge"`、`versionRange="[47,)"`，若服务端或其他模组安装了低于 47 的 Forge 内核会出现校验失败。

**排查**：
1. 检查 `launcher logs` 中 `modLoader` / `loaderVersion` 相关警告行；
2. 确认游戏实际使用的 Forge 主版本不低于 47（与 `1.20.1-47.4.28` 对应）；
3. 排除混用 Fabric 与 Forge 实例的情况。

### GeckoLib 缺失或版本不符

**症状**：模组加载时报 `DependencyMissing`，或游戏内只有小七但没有外观。

**原因**：`mods.toml` 声明 GeckoLib 为 `mandatory=true` 且 `ordering="AFTER"`，缺少或低版本都会被拒绝；另外渲染器由 `ClientSetup` 单独注册，若 Mod 事件总线扫描失效会导致实体类型存在但无渲染映射。

**排查**：
1. 确认 `lib/geckolib-forge-1.20.1-4.8.4.jar` 存在于 mods 目录；
2. 确认 `build.gradle` 中 `repositories` 包含 Cloudsmith 的 `dl.cloudsmith.io/public/geckolib3/geckolib/maven/`；
3. 若在 IDE 中仅运行 `ClientCompanion` 而未经历完整 FML 启动，渲染器不会注册，属预期现象；
4. 确认 `ClientSetup` 的 `modid` 与 `AuroraCompanionMod.MOD_ID` 严格一致。

### 模组重复注册

**症状**：同时安装 Fabric 版与 Forge 版导致加载异常。

**原因**：两者共享相同的 `modId` 字符串 `aurora_companion`，但被各自加载器识别。Forge 的 `mods.toml` 与 Fabric 的 `fabric.mod.json` 分别定义同名模组。

**排查**：
1. 确保单个实例只使用一种加载器（Forge 或 Fabric），不要混装；
2. 检查 `mods.toml` 与 `fabric.mod.json` 是否在同一 `mods` 目录下共存；
3. 清理 `mods` 目录中非当前加载器的 jar 包后再启动。

### 动作无效果或多人下报「需要单人世界」

**症状**：聊天框反复提示「多人服务器里小七只能跟随、探索和陪你聊天，收集物品需要单人世界哦」。

**原因**：`dispatchAction` 在 `isSingleplayer()` 为 false 时走 `handleGhostAction` 分支；`handleGhostAction` 只对 `follow / stop / come / look / say / explore` / `auto` 做本地状态更新，其余动作一律返回这段提示文字。

**排查**：
1. 确认服务器端是否安装了本模组；若没装，客户端会自动退化为本地幽灵；
2. 确认该世界确实是单机或局域网（`isSingleplayer() == true`）；
3. 若是服务端没有本模组的联机环境，只能使用跟随/待命/探索/看你/说话四类动作。

### 结果回灌失效（`/result` 无数据）

**症状**：AI 服务端的对话历史中没有执行结果反馈。

**原因**：`flushResults()` 只在 `active == true` 时执行，且依赖 `CompanionResults.drain()` 返回非空列表；如果服务端动作没有调用 `executeResult(...)` 或队列始终为空，就不会触发 POST `/result`。

**排查**：
1. 确认服务端实体收到 `handleServerAction` 时确实走到了对应分支并调用了结果上报；
2. 确认 `CompanionResults.clear()` 只在 `onLoggingOut` 中被调用，未在中间过程被误清；
3. 检查控制台是否出现 `Aurora Companion 动作发送失败` 的 Warn 日志。

### AI 服务未启动

**症状**：聊天框反复出现「小七暂时联系不上思绪：检查启动器 AI 设置」。

**原因**：`-Daurora.ai.port` 或 `-Daurora.ai.token` 未由启动器注入，或回环服务绑定端口失败。

**排查**：
1. 查看控制台日志中的 `Aurora AI 未由启动器注入（-Daurora.ai.port/token 缺失），伙伴保持沉默` 或 `Aurora Companion active: 127.0.0.1:{port} player={name}`；
2. 确认 Tauri 侧 `ensure_server()` 返回的 `jvm_args()` 已成功拼装并传递；
3. 在 Tauri 前端日志中查找 `[AI] 伙伴服务已就绪：127.0.0.1:{port}` 确认端口。

### Forge 版本冲突（离线构建 / 动态范围）

**症状**：在无网络或离线环境下无法解析 `ForgeGradle` 构建脚本依赖。

**原因**：历史版本使用动态范围 `[6.0,6.2)`，离线/缓存构建时无法解析区间。

**排查**：当前 `build.gradle` 已将 ForgeGradle 固定为 `6.0.54`（见第 7 行注释说明变更原因）。如升级 ForgeGradle 版本，需同步核对本地 gradle-wrapper 与缓存，避免跨主版本差异导致增量构建出错。

**Section sources**
- [gradle.properties（Forge）:1-15](file://mod/companion-forge/gradle.properties#L1-L15)
- [mods.toml:1-38](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L1-L38)
- [ClientCompanion.java:58-70](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L58-L70)
- [ClientCompanion.java:401-425](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L401-L425)
- [CompanionResults.java:1-54](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionResults.java#L1-L54)
- [CompanionNetwork.java:20-42](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionNetwork.java#L20-L42)
- [build.gradle（Forge）:3-8](file://mod/companion-forge/build.gradle#L3-L8)

## 结论

Forge 版 Companion 模组遵循最小侵入原则：模组入口 `AuroraCompanionMod` 仅负责声明模组 ID、注册实体类型与属性、建立动作通道，并把全部运行时逻辑委托给 `ClientCompanion`；渲染器交由 `ClientSetup` 在 `EntityRenderersEvent.RegisterRenderers` 阶段统一映射。它以 JVM 系统属性作为与启动器的唯一契约，通过本地回环 HTTP 与 Tauri AI 服务对话；`#ai` 聊天命令以最高优先级拦截并转发，观察事件以定时批量方式上报，既保证了交互实时性又避免了频繁请求。收到 `/chat` 响应后可通过 `CompanionNetwork` 把动作发往集成服务端，由 `XiaoqiEntity` 执行采集、打怪、合成、放置、定点移动、箱子存取、熔炼、点名战斗、交付与丢弃等动作。执行完毕后经 `CompanionResults` 队列回灌到 `/result`，形成完整的闭环。

与 Fabric 版相比，核心行为（`#ai` 前缀、观察上报、跟随/幽灵实体、HTTP 通信）高度对齐，主要差异集中在：模组入口注册方式、事件总线 API、实体加入方式、配置文件命名、GeckoLib 渲染管线拆分、以及 **动作通信机制**（Fabric 走纯本地对象，Forge 走 Forge `SimpleChannel`）。此外 Forge 版把执行器能力下沉到服务端实体 `XiaoqiEntity`，因此 1.0.3 的动作集合（goto / chest_put_take_view / smelt / place / give / discard 等）比 Fabric 版更加完整。

[本节总结观点，不引用具体代码文件]

## 附录：构建与调试要点

### Forge 模组编译配置要点

| 要点 | 位置 | 说明 |
| --- | --- | --- |
| ForgeGradle 版本 | [build.gradle:3-7](file://mod/companion-forge/build.gradle#L3-L7) | 固定为 `6.0.54`，解决离线/缓存构建无法解析 `[6.0,6.2)` 的问题 |
| Java 语言等级 | [build.gradle:23](file://mod/companion-forge/build.gradle#L23) | `languageVersion = 17` |
| 源码与资源 UTF-8 | [build.gradle:24-32](file://mod/companion-forge/build.gradle#L24-L32) | 规避 Windows GBK 乱码 |
| Mappings | [build.gradle:35-38](file://mod/companion-forge/build.gradle#L35-L38) | `official` 映射，与 Fabric 统一 |
| Forge 依赖 | [build.gradle:41](file://mod/companion-forge/build.gradle#L41) | `minecraft:${mc}-${forge}` |
| GeckoLib 依赖 | [build.gradle:44](file://mod/companion-forge/build.gradle#L44) | `geckolib-forge-1.20.1:${geckolib_version}` |
| 重混淆 | [build.gradle:60](file://mod/companion-forge/build.gradle#L60) | `finalizedBy 'reobfJar'` |
| Gradle 堆与缓存 | [gradle.properties:1-2](file://mod/companion-forge/gradle.properties#L1-L2) | `-Xmx3G`，关闭守护进程 |
| 仓库镜像 | [build.gradle:2-6](file://mod/companion-forge/build.gradle#L2-L6) | maven.minecraftforge.net、BMCLAPI、mavenCentral |
| Cloudsmith | [build.gradle:62](file://mod/companion-forge/build.gradle#L62) | GeckoLib 专属下载源 |

### 与 Fabric 版差异对照表

| 对比维度 | Forge 版 | Fabric 版 |
| --- | --- | --- |
| 模组入口 | `AuroraCompanionMod` 使用 `@Mod(MOD_ID)`；构造函数注册 `DeferredRegister` / 监听 / `CompanionNetwork.register()` | `AuroraCompanionMod` 实现 `ModInitializer`，`onInitialize()` 仅打日志 |
| 客户端分发 | 构造函数内 `FMLEnvironment.dist.isClient()` 判断 | 独立 `AuroraCompanionClient` 实现 `ClientModInitializer` |
| 渲染器注册 | `ClientSetup` 订阅 `EntityRenderersEvent.RegisterRenderers` | `AuroraCompanionClient.onInitializeClient()` 内调用 `EntityRendererRegistry.register` |
| 事件总线 | `MinecraftForge.EVENT_BUS.register(...)` | Fabric 各 client event API（`ClientPlayConnectionEvents` 等） |
| 聊天拦截 | `@SubscribeEvent(priority = HIGHEST) onClientChat(ClientChatEvent)` | `ClientSendMessageEvents.ALLOW_CHAT.register(...)` |
| 系统消息接收 | `ClientChatReceivedEvent` | `ClientReceiveMessageEvents.GAME` |
| 跟随实体加入 | `client.level.putNonPlayerEntity(id, follower)`（1.20.1 因 `addEntity` 为 private） | `client.level.addEntity(follower)` |
| 世界进出事件 | `ClientPlayerNetworkEvent.LoggingIn` / `LoggingOut` | `ClientPlayConnectionEvents.JOIN` / `DISCONNECT` |
| 动作通信 | `CompanionNetwork`：`SimpleChannel` `PLAY_TO_SERVER` + `ActionMessage(paramsJson)` | 纯本地对象调用（无反序列化层） |
| 结果回灌 | `CompanionResults` + `flushResults()` POST `/result` | 无此链路（Fabric 版无需结果回灌） |
| 行为执行器 | 下沉至服务端 `XiaoqiEntity.handleServerAction`（含 goto/chest/smelt/place/give/discard 等） | 集中在 `CompanionBot` 工具类 |
| 配置文件 | `META-INF/mods.toml` | `fabric.mod.json` |
| 构建插件 | `net.minecraftforge.gradle` | Fabric Loom |
| 版本约束 | Forge `[47,)`、MC `[1.20.1,1.21)`、GeckoLib `[4.8.4,)` | 由 `fabric.mod.json` 声明 |

### 启动器侧 AI 设置数据交互

数据经由 JVM 系统属性单向注入，契约如下：

| JVM 属性 | 含义 | 示例值 |
| --- | --- | --- |
| `aurora.ai.port` | 本地回环监听端口（`127.0.0.1`） | `8123` |
| `aurora.ai.token` | 鉴权 Bearer Token（SHA-256 前 32 位 hex） | 随机短令牌 |
| `aurora.ai.player` | 当前玩家名，用作记忆文件名 | `Player` |

**请求方向**：

| 接口 | 方向 | 载荷 | 用途 |
| --- | --- | --- | --- |
| `/hello` | 客户端 → 服务端 | `{player, singleplayer}` | 登录时建联并获得问候语 |
| `/chat` | 客户端 → 服务端 | `{player, message, state}` | 提问并获取 `reply/action/target/count/params` |
| `/observe` | 客户端 → 服务端 | `{player, position, health, state, eventsJson}` | 批量上报观察事件，换回 `remark` |
| `/result` | 客户端 → 服务端 | `{player, result}` | 回灌动作执行结果（每 60 tick） |

**请求方向反过来**，`/hello` 的 `greeting` 与 `/observe` 的 `remark` 由服务端回调回显；`/chat` 响应中的 `action / target / count / params` 由 `dispatchAction` 驱动，单人世界转为 Forge 网络消息发送到集成服务端实体，多人世界转为本地幽灵状态更新。

参数拼装函数保证每个 `-Dkey=value` 为完整单一参数（避免因拆分导致端口被当作主类名）；启动成功后向 Tauri 前端广播 `[AI] 伙伴服务已就绪：127.0.0.1:{port}`。

**Section sources**
- [build.gradle（Forge）:1-67](file://mod/companion-forge/build.gradle#L1-L67)
- [gradle.properties（Forge）:1-15](file://mod/companion-forge/gradle.properties#L1-L15)
- [mods.toml:1-38](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L1-L38)
- [AuroraCompanionClient.java（Fabric）:1-120](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L1-L120)
- [ClientCompanion.java:314-393](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L314-L393)
- [ClientCompanion.java:401-425](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L401-L425)
- [CompanionResults.java:1-54](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionResults.java#L1-L54)
- [CompanionNetwork.java:1-98](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionNetwork.java#L1-L98)
- [XiaoqiEntity.java:1153-1546](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiEntity.java#L1153-L1546)
- [ai.rs:70-140](file://src-tauri/src/ai.rs#L70-L140)