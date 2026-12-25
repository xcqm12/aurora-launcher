# Forge Companion 模组

<cite>
**本文档引用的文件**
- [AuroraCompanionMod.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java)
- [ClientCompanion.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java)
- [ClientSetup.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientSetup.java)
- [CompanionBot.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionBot.java)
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

Aurora Companion「小七」是 Aurora 启动器配套的游戏内 AI 伙伴模组。它在玩家进入世界时随同出现，观察玩家操作（聊天内容、生命值变化、维度切换等），并通过本地回环服务与启动器内的 LLM 代理对话——玩家在聊天框输入以 `#ai` 开头的消息即可提问；收到响应后还可驱动「帮忙干活」逻辑（收集材料、打怪、合成、自主游玩），所有动作均走玩家自身客户端输入与数据包，不修改服务端规则。

本技术文档聚焦 **Forge 版 Companion 模组**（位于 `mod/companion-forge`），并与其 Fabric 版（`mod/companion`）及启动器侧（`src-tauri`）进行对照，涵盖模组入口注册、GeckoLib 模型渲染管线、聊天命令解析转发、数据交互方式、编译配置要点、差异对照表以及 1.20.1 兼容性说明与常见故障排查。

「自我意识」是角色扮演设定：小七有名字、性格和对玩家习惯的记忆，但它并不真的拥有意识，也不会替玩家操作游戏——它只观察、陪伴和聊天，所有游戏操作仍由玩家自己完成。

## 项目结构

Forge 版 Companion 采用标准的 Forge 项目布局，模块目录为 `mod/companion-forge`。1.0.1 版本起引入 GeckoLib 模型渲染与 `@Mod.EventBusSubscriber` 渲染管线类，源码结构如下：

```mermaid
graph TB
    subgraph "mod/companion-forge"
        CFG["gradle.properties<br/>mod_version=1.0.1 / geckolib_version"]
        BUILD["build.gradle<br/>ForgeGradle 6.0.54 + geckolib-forge<br/>Java 17 / UTF-8 / reobfJar"]
        TOML["META-INF/mods.toml<br/>modId=aurora_companion<br/>dependencies: forge / minecraft / geckolib"]
        MOD["AuroraCompanionMod.java<br/>@Mod 入口 / DeferredRegister ENTITY_TYPES"]
        CS["ClientSetup.java<br/>EntityRenderersEvent.RegisterRenderers"]
        CC["ClientCompanion.java<br/>JVM 属性 / 事件总线 / #ai 转发 / 观察上报"]
        CB["CompanionBot.java<br/>collect/fight/craft/auto 执行器"]
        E["XiaoqiEntity.java<br/>GeoEntity / 锚点跟随 / work 动画时钟"]
        M["XiaoqiGeoModel.java<br/>geo / texture / animation 资源"]
        R["XiaoqiGeoRenderer.java<br/>GeoEntityRenderer + XiaoqiMeshLayer"]
        res["resources/pack.mcmeta<br/>assets/{model geo}/…"]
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
    MOD --> E
    CC --> CB
    CB --> E
    CS --> R
    R --> M
    ai_rs -.->|"注入 -Daurora.ai.* JVM 属性"| CC
    fab_client -.->|"逻辑等价"| CC
```

**图表来源**
- [build.gradle（Forge）:1-67](file://mod/companion-forge/build.gradle#L1-L67)
- [gradle.properties（Forge）:1-15](file://mod/companion-forge/gradle.properties#L1-L15)
- [mods.toml:1-38](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L1-L38)
- [AuroraCompanionMod.java:1-45](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java#L1-L45)
- [ClientSetup.java:1-18](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientSetup.java#L1-L18)

**Section sources**
- [build.gradle（Forge）:1-67](file://mod/companion-forge/build.gradle#L1-L67)
- [gradle.properties（Forge）:1-15](file://mod/companion-forge/gradle.properties#L1-L15)

## 核心组件

Forge 版在 1.0.1 后由五个 Java 源文件组成，职责按模组生命周期与运行时行为分层：

| 组件 | 文件 | 职责 |
| --- | --- | --- |
| 模组入口 | [AuroraCompanionMod.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java) | 使用 `@Mod(AURORA_MOD_ID)` 注册模组 ID；声明 `DeferredRegister<EntityType<?>>` 注册 `xiaoqi` 实体类型；在构造函数中向 Mod EventBus 登记 `onAttributes`，并在客户端分支调用 `ClientCompanion.init()` |
| 客户端渲染注册 | [ClientSetup.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientSetup.java) | 以 `@Mod.EventBusSubscriber(bus=MOD, value=Dist.CLIENT)` 声明，订阅 `EntityRenderersEvent.RegisterRenderers`，将 `XiaoqiGeoRenderer` 绑定到 `AuroraCompanionMod.XIAOQI` |
| 客户端主体 | [ClientCompanion.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java) | 读取启动器注入的 JVM 属性、注册 FML 事件总线监听器、实现 `#ai` 命令拦截转发、观察事件缓冲上报、控制跟随实体与 `CompanionBot` 任务推进 |
| 行为执行器 | [CompanionBot.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionBot.java) | 解析 `/chat` 响应中的 `action/target/count`，驱动 `collect / fight / craft / auto` 四类真实客户端输入流程，并将工作动作下发给 `XiaoqiEntity` |
| 实体与模型 | [XiaoqiEntity.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiEntity.java)、[XiaoqiGeoModel.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiGeoModel.java)、[XiaoqiGeoRenderer.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiGeoRenderer.java) | `XiaoqiEntity` 继承 `Mob implements GeoEntity`，用 GeckoLib 实例缓存管理动画状态并每 tick 平滑趋近锚点；`XiaoqiGeoModel` 指向 `geo/silver_bell.geo.json` / `textures/entity/silver_bell.png` / `animations/silver_bell.animation.json`；`XiaoqiGeoRenderer` 扩展 `GeoEntityRenderer` 并挂载 `XiaoqiMeshLayer` |

模组的运行时行为完全由 `ClientCompanion.init()` 驱动：若启动器未注入 `-Daurora.ai.port` 或 `-Daurora.ai.token`，则记录日志并保持沉默，不阻塞游戏运行。

**Section sources**
- [AuroraCompanionMod.java:1-45](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java#L1-L45)
- [ClientSetup.java:1-18](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientSetup.java#L1-L18)
- [ClientCompanion.java:1-110](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L1-L110)
- [CompanionBot.java:1-140](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionBot.java#L1-L140)
- [XiaoqiEntity.java:1-100](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiEntity.java#L1-L100)
- [XiaoqiGeoModel.java:1-40](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiGeoModel.java#L1-L40)
- [XiaoqiGeoRenderer.java:1-17](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiGeoRenderer.java#L1-L17)

## 架构总览

Forge 版 Companion 与启动器之间采用「纯 HTTP 本地回环」设计，不涉及网络端口暴露；同时通过 Forge Mod 生命周期对象（DeferredRegister / EventBusSubscriber）完成实体类型与渲染器的注册。

```mermaid
graph LR
    subgraph "JVM 进程（Minecraft 客户端）"
        MC["Minecraft 客户端"]
        MOD["AuroraCompanionMod（@Mod 入口）<br/>ENTITY_TYPES 注册 / onAttributes"]
        CS["ClientSetup<br/>EntityRenderersEvent.RegisterRenderers"]
        CC["ClientCompanion<br/>事件总线 / 观察上报 / #ai 转发"]
        CB["CompanionBot<br/>collect/fight/craft/auto"]
        ENT["XiaoqiEntity<br/>GeoEntity + 锚点跟随"]
    end
    subgraph "GeckoLib 渲染管线"
        MODEL["XiaoqiGeoModel<br/>geo / texture / animation"]
        RENDER["XiaoqiGeoRenderer<br/>GeoEntityRenderer + MeshLayer"]
    end
    subgraph "同源浏览器策略"
        LOOP["http://127.0.0.1:<port>"]
    end
    subgraph "Aurora 启动器（Tauri/Rust）"
        Svc["AI 本地服务<br/>accept_loop()"]
        LLM["LLM 代理<br/>OpenAI 兼容接口"]
        MEM["data_dir/ai/memory/<player>.json<br/>记忆持久化"]
    end
    MOD --> ENT
    MOD --> CC
    CS --> RENDER
    RENDER --> MODEL
    CC --> CB
    CB --> ENT
    CC --> LOOP
    LOOP --> Svc
    Svc --> LLM
    Svc --> MEM
    Svc -.->|"回复 remark/reply"| MC
    CC --"抛出异常时提示"<-.-> MC
```

**图表来源**
- [AuroraCompanionMod.java:20-45](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java#L20-L45)
- [ClientSetup.java:1-18](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientSetup.java#L1-L18)
- [XiaoqiGeoRenderer.java:1-17](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiGeoRenderer.java#L1-L17)
- [ClientCompanion.java:58-110](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L58-L110)
- [ClientCompanion.java:286-393](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L286-L393)
- [ai.rs:1-200](file://src-tauri/src/ai.rs#L1-L200)
- [launch.rs:3933-3941](file://src-tauri/src/launch.rs#L3933-L3941)

### 关键流程时序

```mermaid
sequenceDiagram
    participant JVM as "JVM"
    participant Mod as "AuroraCompanionMod"
    participant Bus as "FML ModEventBus"
    participant Setup as "ClientSetup"
    participant CC as "ClientCompanion"
    participant Net as "HTTP 127.0.0.1:port"
    participant Tauri as "Tauri AI 服务"

    JVM->>Mod: new AuroraCompanionMod()
    Mod->>Bus: ENTITY_TYPES.register(bus)
    Mod->>Bus: addListener(onAttributes)
    alt 客户端环境
        Mod->>CC: init()
        CC->>CC: 读取 -Daurora.ai.port/token/player
        alt 端口/令牌为空
            CC-->>JVM: 记录日志并静默退出
        else 配置有效
            CC->>CC: EVENT_BUS.register(匿名监听器)
            Note over CC,Bus: 注册 onClientChat / onChatReceived<br/>onLoggingIn / onLoggingOut / onClientTick
            Bus->>CC: onLoggingIn → POST /hello
            Net->>Tauri: 回环请求
            Tauri-->>Net: {greeting}
            Net-->>CC: 回调 -> say(greeting)
            note over CC,Tauri: 此后每 400 tick 批量上报观察事件
        end
    end
    Bus->>Setup: EntityRenderersEvent.RegisterRenderers
    Setup->>Setup: registerEntityRenderer(XIAOQI, XiaoqiGeoRenderer::new)
```

**图表来源**
- [AuroraCompanionMod.java:20-45](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java#L20-L45)
- [ClientSetup.java:12-17](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientSetup.java#L12-L17)
- [ClientCompanion.java:58-110](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L58-L110)
- [ClientCompanion.java:260-324](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L260-L324)
- [ai.rs:70-140](file://src-tauri/src/ai.rs#L70-L140)

## 组件详解

### AuroraCompanionMod：Forge 模组入口

入口类使用 `net.minecraftforge.fml.common.Mod` 注解，模组 ID 常量 `MOD_ID = "aurora_companion"` 定义在类内，并提供一个 `static final DeferredRegister<EntityType<?>> ENTITY_TYPES`。构造函数中：

1. 调用 `ENTITY_TYPES.register(FMLJavaModLoadingContext.get().getModEventBus())` 将实体类型注册表挂入 Mod 级事件总线；
2. 向 Mod EventBus 添加 `onAttributes(EntityAttributeCreationEvent)` 监听，写入 `xiaoqi` 实体的属性集合（最大生命 20、移动速度 0.3）；
3. 仅在 `FMLEnvironment.dist.isClient()` 时调用 `ClientCompanion.init()`。

关键点：
- 模组不再持有静态实例引用，生命周期由 FML 管理；
- 除 `init()` 调用外不做任何运行时副作用，把全部客户端行为交给 `ClientCompanion`；
- 实体类型改为 `MobCategory.MISC`，尺寸 `0.6 × 1.85`、追踪距离 10。

**Section sources**
- [AuroraCompanionMod.java:1-45](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java#L1-L45)

### ClientSetup：客户端渲染器注册

新增类，包名与入口一致。以 `@Mod.EventBusSubscriber(modid = AuroraCompanionMod.MOD_ID, bus = Mod.EventBusSubscriber.Bus.MOD, value = Dist.CLIENT)` 标注，私有构造体，公开静态方法 `onRegisterRenderers` 订阅 `EntityRenderersEvent.RegisterRenderers`，调用 `event.registerEntityRenderer(AuroraCompanionMod.XIAOQI.get(), XiaoqiGeoRenderer::new)` 完成映射。注释说明单独成类的目的是避免嵌套类被注解扫描漏掉。

**Section sources**
- [ClientSetup.java:1-18](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientSetup.java#L1-L18)

### CompanionBot：行为执行器

该类是一个 `final` 工具类（私有构造），以静态字段集中管理当前任务状态（`task / targetKind / wanted / done / taskTicks`）、采集阶段变量（目标方块、拾取位置、采矿朝向等）以及自主模式开关与冷却计时。

指令入口 `handleAction(String action, String target, int count)` 对来自 `/chat` 响应的 `action` 做统一分发：

| action | 行为 |
| --- | --- |
| `follow` | 关闭自动模式，复位任务，设置跟随实体模式为 `FOLLOW` |
| `stop` | 关闭自动模式，复位任务，设置跟随实体模式为 `STOP` |
| `come` | 直接传送跟随实体到玩家位置 |
| `look` | 让跟随实体看向玩家 100 tick |
| `collect` | 打开采集任务，目标种类与数量取自参数 |
| `fight` | 打开战斗任务 |
| `craft` | 打开合成任务 |
| `auto` | 切换自主游玩模式（打怪/砍树挖石/自动做工具），输出对应口哨 |
| 其他 | 忽略 |

`tick(Minecraft mc)` 在非空闲任务时推进 `COLLECT / FIGHT / CRAFT` 三个子状态机，并在超时（`TASK_TIMEOUT_TICKS = 20 * 45` tick）后中止并给出提示；处于自动模式时调用 `tickAuto`。采集任务在到达目标后进入挖矿流程（`startDestroyBlock` → `continueDestroyBlock` → 检测空气块后标记拾取），战斗任务在找到附近敌对生物后走向并使用玩家正常攻击节奏挥砍，合成任务则通过 `InventoryMenu` 与配方槽位摆放目标物品——三者都只操控 `LocalPlayer`，不改服务端规则。

每个子任务都会根据进度设置 `ClientCompanion.follower().setWork(...)`，从而驱动 GeckoLib 的挖掘 / 敲打 / 浇水 / 攻击动画通道。

**Section sources**
- [CompanionBot.java:1-140](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionBot.java#L1-L140)
- [CompanionBot.java:200-330](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionBot.java#L200-L330)

### XiaoqiEntity：跟随实体本体

继承 `Mob` 并实现 `software.bernie.geckolib.animatable.GeoEntity`。构造函数中禁用重力、设为无声与无敌并标记持久化要求。提供 `Mode` 枚举（`FOLLOW / STOP`）、若干 `WORK_*` 通道常量（`NONE / MINE / HAMMER / WATER / ATTACK`），并通过 `AnimatableInstanceCache` 管理 GeckoLib 实例缓存。

外部控制接口包括 `mode()` / `setMode()`、`setAnchor(Vec3)`、`setLookingAtPlayer(boolean)`、`setRunning(boolean)`、`setWork(int, int)` / `clearWork()`。`clientTick()` 是主要驱动点：递增内部动画时钟、计算锚点偏移步长并逐 tick 平移到目标位置，按需面向玩家；当 `work` 倒计时归零时切回无动作。

重写了 `registerGoals()`（不做原版 AI）、`aiStep()`（覆盖原版移动/重力/水/岩浆逻辑）、`isPushable()` / `canBeCollidedWith()` 返回 `false`，使实体仅作为受锚点驱动的视觉 + 动作载体，不参与物理与存档同步。`getTick(Object)` 返回内部 `animTicks` 供 GeckoLib 采样。

**Section sources**
- [XiaoqiEntity.java:1-100](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiEntity.java#L1-L100)
- [XiaoqiEntity.java:100-236](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiEntity.java#L100-L236)

### XiaoqiGeoModel：GeckoLib 模型入口

继承 `GeoModel<XiaoqiEntity>`，通过 `ResourceLocation` 定位三类资源：`geo/silver_bell.geo.json`、`textures/entity/silver_bell.png`、`animations/silver_bell.animation.json`，均属于 `AuroraCompanionMod.MOD_ID`。`getRenderType` 返回 `RenderType.entityCutoutNoCull(texture)`，支持带透明通道的皮肤贴图。

**Section sources**
- [XiaoqiGeoModel.java:1-40](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiGeoModel.java#L1-L40)

### XiaoqiGeoRenderer：渲染器

继承 `GeoEntityRenderer<XiaoqiEntity>`，构造时传入 `new XiaoqiGeoModel()`，设置阴影半径 `0.5F`，并调用 `addRenderLayer(new XiaoqiMeshLayer(this))` 叠加脸颊、眼片、围裙刺绣鲸鱼等 mesh 元素层。

**Section sources**
- [XiaoqiGeoRenderer.java:1-17](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiGeoRenderer.java#L1-L17)

### ClientCompanion：客户端主体（更新项）

该类仍是 `final` 工具类（私有构造），以静态字段集中管理状态。相比早期版本，其关注点现在同时覆盖「陪伴对话」与「执行器调度」两条线：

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
- 成功回调中根据 `reply` 是否为空分别输出回答或走神提示，复位 `awaitingReply`，然后取出 `action / target / count` 字段，非空时调用 `CompanionBot.handleAction(action, target, count)`；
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
    Thinking --> PostChat["POST /chat {player, message}"]
    PostChat --> Ok{"请求成功？"}
    Ok -->|是| Reply["根据 reply 决定是否说回答"] --> Reset["awaitingReply=false"]
    Reply --> HasAction{"有 action 且非 none？"}
    HasAction -->|是| Bot["CompanionBot.handleAction(action,target,count)"]
    HasAction -->|否| Cancel
    Bot --> Cancel
    Ok -->|否| Error["说：小七暂时联系不上思绪…<br/>检查启动器 AI 设置"] --> Cancel
    RecordChat --> End(["事件结束"])
    Cancel --> End
    Reset --> End
```

**图表来源**
- [ClientCompanion.java:64-90](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L64-L90)
- [ClientCompanion.java:314-343](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L314-L343)
- [CompanionBot.java:73-140](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionBot.java#L73-L140)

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
- [ClientCompanion.java:112-200](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L112-L200)
- [ClientCompanion.java:202-260](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L202-L260)

#### 跟随实体与 GeckoLib 联动

仅在 `isSingleplayer()` 时创建 `XiaoqiEntity`：
- 固定实体 ID `COMPANION_ENTITY_ID = 95270001`，避免与真实实体冲突；
- 通过 `AuroraCompanionMod.XIAOQI.get().create(client.level)` 生成实体实例，设置 ID、初始位置与跟随模式，赋予自定义名称 `«小七»` 可见；
- 使用 `client.level.putNonPlayerEntity(COMPANION_ENTITY_ID, follower)` 加入世界（1.20.1 下 `ClientLevel.addEntity` 为 private）；
- 跟随模式下基于玩家视角反推后方 + 右侧的环绕锚点，并同步转向玩家视线方向；
- 通过 `follower.setAnchor(...) / setLookingAtPlayer(...) / setRunning(...)` 更新状态，最终调用 `follower.clientTick()` 驱动几何位移与动画；
- 登出时 `removeFollower()` 调用 `discard()` 释放引用。

该功能使单机模式下玩家能看到一个围绕自身移动的银铃（GLM 狐娘）实体，并与采集 / 战斗 / 合成动作的动画通道联动。

#### 与本地服务的 HTTP 通信

`post(path, body)` 统一发起请求：
- 目标地址 `http://127.0.0.1:{port}{path}`；
- 请求头携带 `Authorization: Bearer {token}` 与 `Content-Type: application/json`；
- 30 秒超时；
- 响应体反序列化为 `JsonObject`；
- 失败时记 Warn 日志并返回空 `JsonObject`（上层据此判断无回复）。

辅助方法 `runOnClient(Runnable)` 通过 `Minecraft.getInstance().execute(task)` 切回客户端线程；`stringField` / `intField` 是安全的 JSON 字段取值封装；`escape(value)` 针对 JSON 拼接场景对 `\` 和 `"` 做转义。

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
| Gradle 版本号 | [gradle.properties:6-12](file://mod/companion-forge/gradle.properties#L6-L12) | `1.0.1` / `47.4.28` / `4.8.4` | 由构建阶段读取 |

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
- **GeckoLib 实例缓存**：`XiaoqiEntity` 使用 `AnimatableInstanceCache` 管理动画状态，避免每次渲染重建缓存；`XiaoqiGeoRenderer` 只构造一次 `XiaoqiGeoModel`，共享模型资源。
- **轻量实体**：`XiaoqiEntity` 禁用重力、不可推送且不可碰撞，不参与原版 AI 与物理计算，降低每 tick 负担。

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
- [ClientCompanion.java:286-393](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L286-L393)
- [build.gradle（Forge）:3-8](file://mod/companion-forge/build.gradle#L3-L8)

## 结论

Forge 版 Companion 模组遵循最小侵入原则：模组入口 `AuroraCompanionMod` 仅负责声明模组 ID、注册实体类型与属性，并把全部运行时逻辑委托给 `ClientCompanion`；渲染器交由 `ClientSetup` 在 `EntityRenderersEvent.RegisterRenderers` 阶段统一映射。它以 JVM 系统属性作为与启动器的唯一契约，通过本地回环 HTTP 与 Tauri AI 服务对话；`#ai` 聊天命令以最高优先级拦截并转发，观察事件以定时批量方式上报，既保证了交互实时性又避免了频繁请求。收到 `/chat` 响应后还可驱动 `CompanionBot` 的真实客户端动作链路（采集 / 打怪 / 合成 / 自主游玩），并通过 GeckoLib 的 `XiaoqiEntity` 表现对应的行走、挖掘、攻击等动画。

与 Fabric 版相比，核心行为（`#ai` 前缀、观察上报、跟随实体、HTTP 通信、执行器协议）高度对齐，主要差异集中在：模组入口注册方式、事件总线 API、实体加入方式、配置文件命名与 GeckoLib 渲染管线拆分。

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
| 模组入口 | `AuroraCompanionMod` 使用 `@Mod(MOD_ID)`；构造函数注册 `DeferredRegister` 与 `onAttributes` | `AuroraCompanionMod` 实现 `ModInitializer`，`onInitialize()` 仅打日志 |
| 客户端分发 | 构造函数内 `FMLEnvironment.dist.isClient()` 判断 | 独立 `AuroraCompanionClient` 实现 `ClientModInitializer` |
| 渲染器注册 | `ClientSetup` 订阅 `EntityRenderersEvent.RegisterRenderers` | `AuroraCompanionClient.onInitializeClient()` 内调用 `EntityRendererRegistry.register` |
| 事件总线 | `MinecraftForge.EVENT_BUS.register(...)` | Fabric 各 client event API（`ClientPlayConnectionEvents` 等） |
| 聊天拦截 | `@SubscribeEvent(priority = HIGHEST) onClientChat(ClientChatEvent)` | `ClientSendMessageEvents.ALLOW_CHAT.register(...)` |
| 系统消息接收 | `ClientChatReceivedEvent` | `ClientReceiveMessageEvents.GAME` |
| 跟随实体加入 | `client.level.putNonPlayerEntity(id, follower)`（1.20.1 因 `addEntity` 为 private） | `client.level.addEntity(follower)` |
| 世界进出事件 | `ClientPlayerNetworkEvent.LoggingIn` / `LoggingOut` | `ClientPlayConnectionEvents.JOIN` / `DISCONNECT` |
| 配置文件 | `META-INF/mods.toml` | `fabric.mod.json` |
| 构建插件 | `net.minecraftforge.gradle` | Fabric Loom |
| 版本约束 | Forge `[47,)`、MC `[1.20.1,1.21)`、GeckoLib `[4.8.4,)` | 由 `fabric.mod.json` 声明 |
| 实体注册方式 | `DeferredRegister<EntityType<?>>` + `EntityType.Builder.of(...)` | `EntityType` 经 Fabric registry 机制注册 |

### 启动器侧 AI 设置数据交互

数据经由 JVM 系统属性单向注入，契约如下：

| JVM 属性 | 含义 | 示例值 |
| --- | --- | --- |
| `aurora.ai.port` | 本地回环监听端口（`127.0.0.1`） | `8123` |
| `aurora.ai.token` | 鉴权 Bearer Token（SHA-256 前 32 位 hex） | 随机短令牌 |
| `aurora.ai.player` | 当前玩家名，用作记忆文件名 | `Player` |

`/chat` 响应额外包含 `action / target / count` 三个字段，由 `ClientCompanion.ask()` 取出并传给 `CompanionBot.handleAction(...)`，触发 `follow / stop / come / look / collect / fight / craft / auto` 中的一种客户端动作；响应也可能仅含 `reply` 与 `remark` 用于直接展示给玩家。

参数拼装函数保证每个 `-Dkey=value` 为完整单一参数（避免因拆分导致端口被当作主类名）；启动成功后向 Tauri 前端广播 `[AI] 伙伴服务已就绪：127.0.0.1:{port}`。

**Section sources**
- [build.gradle（Forge）:1-67](file://mod/companion-forge/build.gradle#L1-L67)
- [gradle.properties（Forge）:1-15](file://mod/companion-forge/gradle.properties#L1-L15)
- [mods.toml:1-38](file://mod/companion-forge/src/main/resources/META-INF/mods.toml#L1-L38)
- [AuroraCompanionClient.java（Fabric）:1-120](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java#L1-L120)
- [ClientCompanion.java:314-393](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java#L314-L393)
- [CompanionBot.java:73-140](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionBot.java#L73-L140)
- [ai.rs:70-140](file://src-tauri/src/ai.rs#L70-L140)