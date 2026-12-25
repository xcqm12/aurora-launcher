# 实验版 XiaoqiEntity 实体与渲染

<cite>
**本文档引用的文件**   
- [XiaoqiEntity.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java)
- [XiaoqiClient.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java)
- [XiaoqiRenderer.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java)
- [XiaoqiGeoModel.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiGeoModel.java)
- [XiaoqiMeshLayer.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiMeshLayer.java)
- [CompanionBot.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/CompanionBot.java)
- [XiaoqiMod.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java)
- [build.gradle](file://mod/companion-exp/build.gradle)
- [fabric.mod.json](file://mod/companion-exp/src/main/resources/fabric.mod.json)
</cite>

## 目录

1. [引言](#引言)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [关键组件详解](#关键组件详解)
6. [依赖分析](#依赖分析)
7. [性能与可见性控制](#性能与可见性控制)
8. [实体行为示例](#实体行为示例)
9. [常见问题与调试方法](#常见问题与调试方法)
10. [结论](#结论)

## 引言

本技术文档说明实验版「小七」陪伴实体的客户端实现。小七是一个只在客户端生成的“幽灵假玩家”：它不跑原版 AI、不参与存档，位置由 `XiaoqiClient` 每 tick 计算的锚点驱动；渲染使用 GeckoLib（银铃 GLM）的骨骼模型，并叠加从 `mesh/silver_bell_mesh.json` 导出的四边形网格层来绘制脸颊、眼片、围裙刺绣鲸鱼等装饰元素，因此不需要连接真实皮肤服务器或携带正版玩家 ID。

读者可以在不理解 Minecraft Fabric 源码的情况下理解以下要点：

- 服务端只注册实体类型；实体在客户端世界生成并跟随玩家。
- 客户端负责生成实体、每 tick 更新锚点、注册 Renderer、响应本地指令。
- 渲染器使用 GeckoLib 骨骼模型 + `silver_bell.png` 贴图，并额外绘制 `mesh/` 导出的网格。
- 可选启动器桥接支持通过本地 HTTP 协议向 Rust 侧发送聊天请求，并把 action 交给 `CompanionBot` 执行收集、打怪、合成等动作。

版本 `1.0.1` 起引入 `geckolib-fabric-1.21.4` 依赖及 mesh 重定向修复；GitHub commit `97dbea85fdd0` 把 mesh 数据从 GeckoLib geo 目录移出，避免 Forge 客户端启动崩溃。

## 项目结构

实验模组位于 `mod/companion-exp`。公共逻辑放在 `src/main`，客户端逻辑放在 `src/client`。资源路径遵循 Fabric / Forge 通用约定：

```
mod/companion-exp
└── src
    ├── main
    │   ├── java/me/aurora/companionexp
    │   │   ├── XiaoqiMod.java
    │   │   └── XiaoqiEntity.java
    │   └── resources/assets/mcne
    │       ├── geo/silver_bell.geo.json
    │       ├── animations/silver_bell.animation.json
    │       ├── textures/entity/silver_bell.png
    │       ├── textures/entity/silver_bell_mesh.png
    │       └── mesh/silver_bell_mesh.json
    └── client/java/me/aurora/companionexp
        ├── XiaoqiClient.java
        ├── XiaoqiRenderer.java
        ├── XiaoqiGeoModel.java
        ├── XiaoqiMeshLayer.java
        └── CompanionBot.java
```

其中资源命名空间为 `mcne`，模型、贴图与动画实际应放置于：

| 资源 | 相对路径 | 用途 |
|---|---|---|
| 几何体定义 | `assets/mcne/geo/silver_bell.geo.json` | GeckoLib 骨骼骨架 |
| 动画清单 | `assets/mcne/animations/silver_bell.animation.json` | idle / walk / run / mine / hammer / water |
| 主纹理 | `assets/mcne/textures/entity/silver_bell.png` | 角色主体皮肤 |
| 网格纹理 | `assets/mcne/textures/entity/silver_bell_mesh.png` | 脸颊、眼片、垂链、蓝鲸等独立贴图 |
| 网格数据 | `assets/mcne/mesh/silver_bell_mesh.json` | 按骨骼分组的四边形，供 `XiaoqiMeshLayer` 绘制 |

**章节来源**

- [XiaoqiGeoModel.java:1-41](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiGeoModel.java#L1-L41)
- [XiaoqiMeshLayer.java:1-111](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiMeshLayer.java#L1-L111)
- [build.gradle:1-91](file://mod/companion-exp/build.gradle#L1-L91)

```mermaid
graph TB
    Main["主要代码<br/>src/main"]
    ClientCode["客户端代码<br/>src/client"]
    Resources["资源文件<br/>assets/mcne"]
    EntityClass["XiaoqiEntity.java<br/>实体定义 + GeckoLib 动画"]
    ModClass["XiaoqiMod.java<br/>实体类型注册"]
    ClientClass["XiaoqiClient.java<br/>客户端生命循环 + #ai 指令"]
    RendererClass["XiaoqiRenderer.java<br/>GeckoLib 渲染器"]
    GeoModelClass["XiaoqiGeoModel.java<br/>geo / texture / animation 入口"]
    MeshLayer["XiaoqiMeshLayer.java<br/>mesh 四边形图层"]
    BotClass["CompanionBot.java<br/>action 执行：收集/打怪/合成"]
    GeoFile["geo/silver_bell.geo.json"]
    AnimFile["animations/silver_bell.animation.json"]
    SkinFile["textures/entity/silver_bell.png"]
    MeshFile["textures/entity/silver_bell_mesh.png"]
    MeshJson["mesh/silver_bell_mesh.json"]
    BuildConfig["build.gradle<br/>Fabric Loom + GeckoLib"]

    Main --> EntityClass
    Main --> ModClass
    ClientCode --> ClientClass
    ClientCode --> RendererClass
    ClientCode --> GeoModelClass
    ClientCode --> MeshLayerClass
    ClientCode --> BotClass
    Resources --> GeoFile
    Resources --> AnimFile
    Resources --> SkinFile
    Resources --> MeshFile
    Resources --> MeshJson
    ModClass --> BuildConfig
    ClientClass --> ModClass
    ClientClass --> BotClass
    RendererClass --> GeoModelClass
    RendererClass --> MeshLayer
    GeoModelClass --> GeoFile
    GeoModelClass --> SkinFile
    GeoModelClass --> AnimFile
    MeshLayer --> MeshJson
    MeshLayer --> MeshFile
    EntityClass --> GeoModelClass
```

**图表来源**

- [XiaoqiMod.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java)
- [XiaoqiEntity.java:1-237](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L1-L237)
- [XiaoqiClient.java:1-323](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L323)
- [XiaoqiRenderer.java:1-17](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L1-L17)

## 核心组件

| 组件 | 所在路径 | 职责 |
|---|---|---|
| `XiaoqiMod` | `src/main/.../XiaoqiMod.java` | 定义模组 ID `mcne`、实体 ID `xiaoqi`、常量日志 logger。 |
| `XiaoqiEntity` | `src/main/.../XiaoqiEntity.java` | 继承 `Mob implements GeoEntity`，提供跟随模式、锚点定位、朝向玩家、存活与合成数据空实现，并集成 GeckoLib 两个控制器。 |
| `XiaoqiClient` | `src/client/.../XiaoqiClient.java` | 客户端生命周期：注册 Renderer、生成实体、每 tick 计算锚点、处理 `#ai` 命令、连接本地 AI 桥、委托 `CompanionBot` 执行 action。 |
| `XiaoqiRenderer` | `src/client/.../XiaoqiRenderer.java` | 继承 `GeoEntityRenderer<XiaoqiEntity>`，注入 `XiaoqiGeoModel`，添加阴影半径 `0.5F` 和 `XiaoqiMeshLayer`。 |
| `XiaoqiGeoModel` | `src/client/.../XiaoqiGeoModel.java` | 返回 `geo/silver_bell.geo.json`、`textures/entity/silver_bell.png`、`animations/silver_bell.animation.json`，并使用 `entityCutoutNoCull` 渲染。 |
| `XiaoqiMeshLayer` | `src/client/.../XiaoqiMeshLayer.java` | 从 `mesh/silver_bell_mesh.json` 读取按骨骼分组的四边形，并在对应 `GeoBone` 上绘制到 `silver_bell_mesh.png`。 |
| `CompanionBot` | `src/client/.../CompanionBot.java` | 解析来自 AI 桥 `action/target/count`，驱动收集、打怪、合成与自主游玩等行为。 |
| 贴图文件 | `assets/mcne/textures/entity/silver_bell*.png` | 主角色贴图与 mesh 装饰贴图。 |

**章节来源**

- [XiaoqiEntity.java:1-237](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L1-L237)
- [XiaoqiClient.java:1-323](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L323)
- [XiaoqiRenderer.java:1-17](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L1-L17)
- [XiaoqiGeoModel.java:1-41](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiGeoModel.java#L1-L41)
- [XiaoqiMeshLayer.java:1-111](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiMeshLayer.java#L1-L111)

## 架构总览

小seven 的设计遵循“服务端轻量、客户端执行”的实验式思路，并在 1.0.1 中升级到 GeckoLib 骨骼模型：

1. 服务端只注册 `EntityType<XiaoqiEntity>` 和默认属性。
2. 实体属于 `MobCategory.MISC`，大小为宽 `0.6`、高 `1.85`，客户端追踪范围 `10`。
3. 进入世界时，客户端在玩家附近创建实体，交给 `XiaoqiRenderer`（`GeoEntityRenderer`）渲染。
4. 渲染器使用 GeckoLib `silver_bell.geo.json` + `silver_bell.png`，并由 `XiaoqiMeshLayer` 追加 mesh 层。
5. 每 tick 客户端把实体锚点设为玩家背后偏右侧，并允许本地命令切换到待命、靠近或看向玩家。
6. AI 桥通过 `/chat` 返回 `action/target/count`，再由 `CompanionBot` 执行真实操作。

```mermaid
sequenceDiagram
    participant Game as "Minecraft 客户端"
    participant Client as "XiaoqiClient"
    participant Registry as "实体类型"
    participant World as "客户端世界"
    participant Renderer as "XiaoqiRenderer"
    participant Model as "XiaoqiGeoModel"
    participant Layer as "XiaoqiMeshLayer"
    participant Bot as "CompanionBot"

    Game->>Client: "加载客户端模组"
    Client->>Registry: "register(XIAOQI, XiaoqiRenderer)"
    Game->>World: "加入世界"
    World->>Client: "JOIN 事件"
    Client->>Registry: "create(level, COMMAND)"
    Registry-->>Client: "XiaoqiEntity"
    Client->>World: "addEntity(entity)"
    loop "每 tick"
        Game->>Client: "END_CLIENT_TICK"
        Client->>Client: "计算玩家身后 2.2 / 右肩 0.9 锚点"
        Client->>Entity: "clientTick(lookTarget)"
        Entity->>Model: "movementAnimation / workAnimation"
        Model->>Renderer: "geo.json + silver_bell.png"
        Renderer->>Layer: "renderForBone(...) → silver_bell_mesh.png"
        Layer->>Game: "绘制四边形网格"
    end
    Client->>Bot: "handleAction(action, target, count)"
```

**图表来源**

- [XiaoqiMod.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java)
- [XiaoqiClient.java:1-323](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L323)
- [XiaoqiRenderer.java:1-17](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L1-L17)

## 关键组件详解

### `XiaoqiEntity`：实体类定义

`XiaoqiEntity` 继承 `Mob implements GeoEntity`，不再使用原版 `PathfindingGoal` 系列 AI。它把位移交给客户端锚点驱动，同时通过 GeckoLib 的两条控制器走骨骼动画：

- 跟随模式使用枚举 `Mode.FOLLOW` 和 `Mode.STOP` 控制行为开关。
- 锚点由 `setAnchor` 设置 `Vec3`；`clientTick(Vec3 lookTarget)` 每 tick 被 `XiaoqiClient` 调用，做位置平滑、朝向计算与 `workTicks` 递减。
- 当 `lookingAtPlayer` 且 `lookTarget != null` 时调用 `faceToward`；否则 `yBodyRot = yHeadRot = yRot`。
- 关闭重力（`setNoGravity(true)`）、静音、无敌与持久化，使实体表现更像伴随投影。
- `getTick(Object entity)` 返回自己的 `animTicks`，使 GeckoLib 动画时钟独立于实体是否被世界 tick。
- `isPushable()`、`canBeCollidedWith()` 均返回 `false`。
- `defineSynchedData` 必须调用父类实现；读写 NBT 保留空实现。

工作动作由 `work` 与 `workTicks` 控制：`WORK_NONE=0`、`WORK_MINE=1`、`WORK_HAMMER=2`、`WORK_WATER=3`、`WORK_ATTACK=4`。`movementAnimation` 在非 `WORK_ATTACK` 工作时直接停掉移动控制器；`workAnimation` 根据 `work` 切到 `mine` / `hammer` / `water` 循环。

| 概念 | 说明 |
|---|---|
| 跟随模式 | `Mode.FOLLOW` / `Mode.STOP`，各带中文 label。 |
| 锚点 | `anchor` 是真实移动目标，每 tick 最多趋近 `0.45` 格。 |
| 朝向 | `faceToward` 以 `(0, 1.6, 0)` 为观察原点算水平 yaw 与竖直 xRot。 |
| 重力与体积 | 构造器调用 `setNoGravity(true)`、`setSilent(true)`、`setInvulnerable(true)`、`setPersistenceRequired()`。 |
| 属性 | `createAttributes()` 添加最大生命值 `20.0` 与移动速度 `0.3`。 |
| 物理交互 | `isPushable() == false`、`canBeCollidedWith() == false`。 |
| 动画时钟 | `getTick(entity) -> animTicks`，由客户端主动推进。 |

```mermaid
classDiagram
    class Mob {
        +tick() void
        +position() Vec3
        +getYRot() float
        +setYRot(float) void
        +getX() double
        +setPos(double,double,double) void
        +level() Level
        +getNearestPlayer(...) Player
    }

    class GeoEntity {
        +getAnimatableInstanceCache() AnimatableInstanceCache
        +registerControllers(controllers) void
    }

    class XiaoqiEntity {
        +Mode mode
        +int work
        +int workTicks
        +int animTicks
        +Vec3 anchor
        +boolean lookingAtPlayer
        +boolean moving
        +boolean running
        +setAnchor(anchor) void
        +setMode(mode) void
        +setLookingAtPlayer(looking) void
        +setRunning(running) void
        +clientTick(lookTarget) void
        +faceToward(target) void
        +setWork(work,ticks) void
        +clearWork() void
        +isPushable() boolean
        +canBeCollidedWith() boolean
        +readAdditionalSaveData(tag) void
        +addAdditionalSaveData(tag) void
        +getTick(entity) double
        -movementAnimation(state) PlayState
        -workAnimation(state) PlayState
    }

    class Mode {
        <<enumeration>>
        FOLLOW
        STOP
    }

    XiaoqiEntity --|> Mob
    XiaoqiEntity ..|> GeoEntity
    XiaoqiEntity --> Mode : "使用"
```

**图表来源**

- [XiaoqiEntity.java:1-237](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L1-L237)

**章节来源**

- [XiaoqiEntity.java:1-237](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L1-L237)

### `XiaoqiMod`：实体类型注册

`XiaoqiMod` 是主模组初始化入口之一，它负责：

1. 公开 `MOD_ID = "mcne"` 以及日志 logger。
2. 公开 `XIAOQI_ID = mcne:xiaoqi`。
3. 使用 `EntityType.Builder.<XiaoqiEntity>of(XiaoqiEntity::new, MobCategory.MISC)` 注册实体类型。
4. 设置尺寸 `0.6 × 1.85`。
5. 设置客户端追踪范围 `clientTrackingRange(10)`。
6. 在初始化回调中调用 `FabricDefaultAttributeRegistry.register`。

由于 `MobCategory.MISC` 不是常规生物类别，并且该实体不在服务端主动创建，因此它是一个适合“任意服务器都可显示”的客户端专属实体。

| 配置项 | 值 | 影响 |
|---|---|---|
| `MOD_ID` | `mcne` | 所有资源与实体标识的统一命名空间前缀。 |
| 实体 ID | `mcne:xiaoqi` | 实体类型注册键。 |
| 尺寸 | 宽 `0.6`、高 `1.85` | 影响包围盒大小，但不参与碰撞。 |
| 追踪范围 | `10` | 超出范围时实体不再在网络层推送给其他客户端。 |
| 类别 | `MobCategory.MISC` | 非标准生物，配合客户端特殊处理。 |

**章节来源**

- [XiaoqiMod.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java)

### `XiaoqiClient`：客户端特殊实体注册与跟随逻辑

`XiaoqiClient` 实现 `ClientModInitializer`，承担客户端全部运行时职责：

| 职责 | 触发点 | 结果 |
|---|---|---|
| 注册 Renderer | 客户端模组初始化 | 渲染引擎把 `XiaoqiMod.XIAOQI` 绑定到 `XiaoqiRenderer`。 |
| 读取启动器参数 | 客户端模组初始化 | 获取端口、token、玩家名；若缺失则提示只能使用本地命令。 |
| 加入世界 | `ClientPlayConnectionEvents.JOIN` | 标记在世界中，必要时重置 companion，尝试问候。 |
| 断开世界 | `ClientPlayConnectionEvents.DISCONNECT` | 清空状态并删除 companion。 |
| 每 tick 更新 | `ClientTickEvents.END_CLIENT_TICK` | 维护实体、计算锚点、切换面向、推动 `companion.clientTick(...)`。 |
| 处理聊天命令 | `ClientSendMessageEvents.ALLOW_CHAT` | 拦截以 `#ai` 开头的消息，交给本地规则或 AI 桥。 |

跟随锚点的计算方式是：取玩家当前俯仰角，向后移动约 `2.2` 格、再向右移动约 `0.9` 格，Y 轴保持与玩家同高。如果启用 AI 桥，`#ai` 的其他内容会被序列化为 JSON，通过 HTTP 发送到 `127.0.0.1:<port>/chat`；Rust 侧可选择 LLM 回复或返回 `action/target/count`，最终由 `CompanionBot.handleAction` 驱动真实行为。

```mermaid
flowchart TD
    Start["进入世界"] --> Join{"是否已接入 AI 桥"}
    Join -->|否| SayOffline["打印离线提示"]
    Join -->|是| SendHello["发送 /hello 请求"]
    SayOffline --> WaitTick["等待游戏 tick"]
    SendHello --> WaitTick
    WaitTick --> HasCompanion{"实体存在"}
    HasCompanion -->|否| Spawn["创建实体并放入世界"]
    HasCompanion -->|是| Move["计算跟随锚点并传入实体"]
    Spawn --> Move
    Move --> Command{"是否收到 #ai 命令"}
    Command -->|跟随| SetFollow["设置跟随模式"]
    Command -->|停下| SetStop["设置待命模式"]
    Command -->|过来| Come["锚点移到玩家处并传送"]
    Command -->|看我| Look["设置持续看玩家的状态"]
    Command -->|其他且未开启桥| OfflineWarn["提示仅支持本地命令"]
    Command -->|其他且开启桥| AskAI["发送给 AI 桥 /chat"]
    OfflineWarn --> WaitTick
    SetFollow --> WaitTick
    SetStop --> WaitTick
    Come --> WaitTick
    Look --> WaitTick
    AskAI --> Action{"是否存在 action"}
    Action -->|是| ApplyRemote["CompanionBot.handleAction"]
    Action -->|否| Empty["返回空回复时提示走神"]
```

**图表来源**

- [XiaoqiClient.java:1-323](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L323)

**章节来源**

- [XiaoqiClient.java:1-323](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L323)

### `XiaoqiRenderer`、`XiaoqiGeoModel` 与 `XiaoqiMeshLayer`：模型、贴图与网格渲染

1.0.1 之后，渲染链路改为 GeckoLib 三件套：

**`XiaoqiRenderer`** 继承 `GeoEntityRenderer<XiaoqiEntity>`，构造器中把 `new XiaoqiGeoModel()` 传给超类，设置 `shadowRadius = 0.5F`，并调用 `addRenderLayer(new XiaoqiMeshLayer(this))`。相比旧版 `LivingEntityRenderer` 自定义 `PlayerRenderState` 的方式，这里不再手写名称提取与纹理返回，而是由 `GeoEntityRenderer` + `GeoModel` 统一接管。

**`XiaoqiGeoModel`** 暴露三份资源位置：

| 资源 | 资源位置 | 作用 |
|---|---|---|
| 模型 | `mcne:geo/silver_bell.geo.json` | GeckoLib 骨骼骨架 |
| 纹理 | `mcne:textures/entity/silver_bell.png` | 角色主体皮肤 |
| 动画 | `mcne:animations/silver_bell.animation.json` | idle / walk / run / mine / hammer / water |

`getRenderType(...)` 返回 `RenderType.entityCutoutNoCull(texture)`，保证半透明像素不被剔除。

**`XiaoqiMeshLayer`** 在 `renderForBone(...)` 中被 GeckoLib 逐骨骼回调。它懒加载 `mesh/silver_bell_mesh.json`，按 `bone.getName()` 取到 `{纹理索引 : float[][]}`，再把每个 `float[5]` 顶点写出：位置（x,y,z）、UV(u,v)、normal(x,y,z)，共 4 个顶点组成一个四边形。纹理索引直接映射到 `TEXTURES[0..1]`，即 `silver_bell.png` 与 `silver_bell_mesh.png`。当资源不存在或反序列化失败时，记录 `warn` 并以 `MeshData.EMPTY` 兜底，不会崩溃。

> 关于 mesh 目录位置的重要变更：原本 `mesh/silver_bell_mesh.json` 放在 GeckoLib geo 目录下，会与 GeckoLib 的资源解析发生冲突，导致 Forge 客户端启动阶段加载失败而崩溃。GitHub commit `97dbea85fdd0` 将其迁移到模组的独立 `assets/mcne/mesh/` 目录下，由 `XiaoqiMeshLayer` 通过 `ResourceLocation.fromNamespaceAndPath("mcne", "mesh/silver_bell_mesh.json")` 显式获取，从而绕开 GeckoLib 的 geo 查找路径。渲染逻辑保持不变，只是资源发现方式不同。

```mermaid
classDiagram
    class GeoEntityRenderer {
        +createRenderState() T
        +extractRenderState(entity,state,partialTick) void
        +getTextureLocation(state) ResourceLocation
    }

    class XiaoqiRenderer {
        -shadowRadius float
        +XiaoqiRenderer(ctx)
    }

    class XiaoqiGeoModel {
        -MODEL ResourceLocation
        -TEXTURE ResourceLocation
        -ANIMATION ResourceLocation
        +getModelResource(...) ResourceLocation
        +getTextureResource(...) ResourceLocation
        +getAnimationResource(...) ResourceLocation
        +getRenderType(...) RenderType
    }

    class XiaoqiMeshLayer {
        +renderForBone(poseStack,...) void
        -meshData() MeshData
    }

    class MeshData {
        -textureSize int[]
        -bones Map~String, Map~String,float[][]~~
    }

    class GeoRenderLayer {
    }

    XiaoqiRenderer --|> GeoEntityRenderer
    XiaoqiRenderer --> XiaoqiGeoModel : "作为默认模型"
    XiaoqiRenderer --> XiaoqiMeshLayer : "附加图层"
    XiaoqiMeshLayer --|> GeoRenderLayer
    XiaoqiMeshLayer --> MeshData : "缓存"
```

**图表来源**

- [XiaoqiRenderer.java:1-17](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L1-L17)
- [XiaoqiGeoModel.java:1-41](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiGeoModel.java#L1-L41)
- [XiaoqiMeshLayer.java:1-111](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiMeshLayer.java#L1-L111)

**章节来源**

- [XiaoqiRenderer.java:1-17](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L1-L17)
- [XiaoqiGeoModel.java:1-41](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiGeoModel.java#L1-L41)
- [XiaoqiMeshLayer.java:1-111](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiMeshLayer.java#L1-L111)

### `CompanionBot`：来自 AI 桥的动作执行

`XiaoqiClient` 在收到 AI 桥 `/chat` 响应后，先输出 reply，再判断 `action` 是否为空且非 `"none"`：

- 为空或非 none：直接调用 `CompanionBot.handleAction(action, target, count)`。
- `action/target/count` 由 Rust 侧填充，分别表示动作类型、目标对象与数量。

`CompanionBot` 持有静态引用（`static`），`XiaoqiClient.DISCONNECT` 中会调用其 `reset()` 清理状态，避免跨世界残留。典型 action 包括收集方块、打怪、合成与自主游玩，由调用方（启动器内桥）决定具体语义。

**章节来源**

- [XiaoqiClient.java:200-323](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L200-L323)
- [CompanionBot.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/CompanionBot.java)

## 依赖分析

构建系统使用 Fabric Loom，并将 `main` 与 `client` 源码集合并进同一个模组条目 `xiaoqi-companion`。Java 版本要求为 21；模组编译会同时产出 `sourceJar`。

1.0.1 的 `build.gradle` 引入了 GeckoLib maven 仓库与 `geckolib-fabric-1.21.4`，并通过 `include` 把已映射为 intermediary 的 jar 打入 JiJ，使玩家无需单独安装 GeckoLib。同时保留原版 `net.fabricmc.fabric-api:fabric-api` 与 Mojang Mappings。

```mermaid
graph TB
    Gradle["build.gradle"]
    Mappings["Mojang 官方映射"]
    FabricLoader["fabric-loader"]
    FabricApi["fabric-api"]
    GeckoLib["geckolib-fabric-1.21.4"]
    CloudSmith["cloudsmith io/geckolib3 geckolib maven"]
    Minecraft["minecraft"]
    XiaoqiMod["XiaoqiMod.java"]
    XiaoqiEntity["XiaoqiEntity.java"]
    XiaoqiClient["XiaoqiClient.java"]
    XiaoqiRenderer["XiaoqiRenderer.java"]
    GeoModel["XiaoqiGeoModel.java"]
    MeshLayer["XiaoqiMeshLayer.java"]
    Bot["CompanionBot.java"]

    Gradle --> Minecraft
    Gradle --> Mappings
    Gradle --> FabricLoader
    Gradle --> FabricApi
    Gradle --> GeckoLib
    GeckoLib --> CloudSmith
    FabricApi --> XiaoqiClient
    Mappings --> XiaoqiEntity
    Mappings --> XiaoqiMod
    XiaoqiMod --> XiaoqiEntity
    XiaoqiClient --> XiaoqiMod
    XiaoqiClient --> XiaoqiEntity
    XiaoqiClient --> Bot
    XiaoqiRenderer --> XiaoqiMod
    XiaoqiRenderer --> GeoModel
    XiaoqiRenderer --> MeshLayer
    GeoModel --> XiaoqiMod
    MeshLayer --> XiaoqiMod
```

**图表来源**

- [build.gradle:1-91](file://mod/companion-exp/build.gradle#L1-L91)
- [XiaoqiMod.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java)
- [XiaoqiClient.java:1-323](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L323)
- [XiaoqiRenderer.java:1-17](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L1-L17)

**章节来源**

- [build.gradle:1-91](file://mod/companion-exp/build.gradle#L1-L91)

## 性能与可见性控制

### 可见性控制

| 机制 | 作用 |
|---|---|
| `MobCategory.MISC` | 表示该实体不属于常规生物类别。 |
| `clientTrackingRange(10)` | 限制网络同步距离，减少多余推送。 |
| `setNoGravity(true)` | 防止无意义重力计算。 |
| `setSilent(true)` | 关闭声音播放。 |
| `setInvulnerable(true)` | 避免伤害判定开销。 |
| `setPersistenceRequired()` | 防止客户端 tick 期间被清理。 |
| `isPushable() == false` | 减少与其他实体物理互动计算。 |
| `canBeCollidedWith() == false` | 不产生实体碰撞。 |
| `aiStep()` 空实现 | 屏蔽原版移动、水、岩浆等移动逻辑。 |
| `registerGoals()` 空实现 | 不注册任何寻路或战斗 AI。 |

### 性能考虑

1. **实体数量最小化**  
   整个模组只维护一个静态 `companion` 引用。断开世界或重新加入世界时会先 `discard()` 旧实体。

2. **每 tick 更新成本较低**  
   客户端每 tick 只做一次位移差计算和可选的角度计算。锚点移动上限为 `0.45` 格，并仅在距离大于 `0.06` 时标记 `moving`。

3. **动画时钟独立于世界 tick**  
   `clientTick` 中固定先 `animTicks++`，随后用 `if (!level().isClientSide) return;` 提前退出服务端分支，确保客户端动画始终推进。

4. **GeckoLib 控制器按需停止**  
   `movementAnimation` 在工作动画（除 `WORK_ATTACK`）时返回 `STOP`，避免走路动画与挖矿/浇水/锤击动画叠加干扰。

5. **贴图固定两张**  
   `XiaoqiGeoModel` 返回单一主贴图；`XiaoqiMeshLayer` 再从 `TEXTURES[1]` 取第二张 mesh 贴图。不会为每个实例创建动态纹理。

6. **network 层面受限**  
   客户端追踪范围为 `10`，并且服务端不主动生成实体。

7. **AI 桥有超时保护**  
   `post(...)` 使用 `Duration.ofSeconds(45)` 请求超时与 `Duration.ofSeconds(5)` 连接超时；通过 `CompletableFuture` 的 `thenAccept`、`exceptionally` 处理成功、异常与空回复，并设置 `awaitingReply` 防止并发重复请求。

**章节来源**

- [XiaoqiEntity.java:1-237](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L1-L237)
- [XiaoqiClient.java:1-323](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L323)
- [XiaoqiGeoModel.java:1-41](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiGeoModel.java#L1-L41)
- [XiaoqiMeshLayer.java:1-111](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiMeshLayer.java#L1-L111)

## 实体行为示例

以下为可以直接用于测试的行为组合：

| 用户输入 | 本地实现 | 效果 |
|---|---|---|
| `#ai 跟随` | 设置 `Mode.FOLLOW` | 实体每 tick 回到玩家身后偏右锚点。 |
| `#ai 停下` | 设置 `Mode.STOP` | 实体保持当前锚点不动。 |
| `#ai 过来` | 把锚点设置为玩家位置并直接 `setPos` | 实体瞬移靠近玩家。 |
| `#ai 看我` | 设置 `lookTicks = 100` | 持续约一百个 tick 让实体面部朝向玩家。 |
| 未在启动器中注入端口或 token | 不转发远程 AI | 仅能执行上述本地命令。 |
| Rust 返回 `action=target&count=n` | `CompanionBot.handleAction` | 执行收集、打怪、合成或自主游玩等动作。 |

`#ai` 命令的执行顺序是：

1. 判断是否以 `#ai` 开头。
2. 如果包含“跟随/跟上/stay/停下/coming/过来/看我”，立即执行本地规则。
3. 如果没有启动器桥，提示当前仅支持本地命令。
4. 否则封装 JSON 并调用 AI 桥 `/chat`，再把 `action/target/count` 交给 `CompanionBot`。

```mermaid
flowchart TD
    Chat["玩家输入 #ai"] --> Prefix{"是否以 #ai 开头"}
    Prefix -->|否| NormalChat["原样发送到聊天频道"]
    Prefix -->|是| Trim["去除前缀并解析问题"]
    Trim --> Follow{"是否跟随"}
    Follow -->|是| ApplyFollow["设置跟随模式"]
    Follow -->|否| Stop{"是否停下"}
    Stop -->|是| ApplyStop["设置待命模式"]
    Stop -->|否| Come{"是否过来"}
    Come -->|是| ApplyCome["锚点到玩家并立即传输"]
    Come -->|否| Look{"是否看我"}
    Look -->|是| ApplyLook["持续看向玩家一段时间"]
    Look -->|否| Bridge{"是否启用 AI 桥"}
    Bridge -->|否| NoBridge["提示仅可执行本地指令"]
    Bridge -->|是| Remote["发送给本地 Rust /chat"]
    Remote --> Action{"是否存在 action"}
    Action -->|是| ApplyRemote["CompanionBot.handleAction"]
    Action -->|否| Empty["返回空回复时提示走神"]
```

**图表来源**

- [XiaoqiClient.java:1-323](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L323)

## 常见问题与调试方法

### 贴图缺失或模型不显示

可能原因与排查步骤：

| 现象 | 可能原因 | 检查方式 |
|---|---|---|
| 渲染为黑色方块或完全透明 | 贴图文件名拼写不一致 | 确认资源路径为 `assets/mcne/textures/entity/silver_bell.png`。 |
| 完全看不到骨骼模型 | 缺少 geo / animation 资源 | 确认 `geo/silver_bell.geo.json` 与 `animations/silver_bell.animation.json` 都在 `assets/mcne/` 下。 |
| 模型可见但装饰元素缺失 | `mesh/silver_bell_mesh.json` 丢失 | 查看控制台是否有“小七网格数据缺失”告警。 |
| 贴图显示正确但比例异常 | 贴图像素尺寸不符合预期 | 建议保持皮肤与 mesh 贴图的规范尺寸。 |
| 贴图加载失败但不报错 | 资源未被打包 | 确认资源位于 `src/main/resources` 下的对应 `assets/mcne` 树中。 |
| 实体不存在导致没有渲染 | 客户端未创建实体 | 观察控制台日志是否打印“小七已生成”。 |

修复建议：

1. 确保 `XiaoqiGeoModel` 中的三个资源位置与文件系统一致。
2. 确保贴图位于 `assets/mcne/textures/entity/` 内。
3. 不要把主皮肤放进普通玩家皮肤目录 `assets/*/skins/`。
4. 确保 `mesh/silver_bell_mesh.json` 位于 `assets/mcne/mesh/`（自 97dbea85fdd0 迁移后）。

### 闪烁、遮挡与无法看见

闪烁常来自位置更新频率过高、朝向更新过于频繁，或与视角相机、遮挡剔除配合不佳。推荐调整方式：

1. 降低移动步长以减少视觉跳跃。当前每 tick 最大步长为 `0.45` 格，可按需求调低。
2. 仅在确实需要时才开启“看向玩家”模式，避免每 tick 计算面向。
3. 确保实体 `anchor` 与 `position()` 变化尽量平滑。
4. 贴图闪烁时优先检查贴图尺寸是否符合双层皮肤/贴图规范。
5. 使用 `entityCutoutNoCull` 避免半透明像素被剔除造成闪烁。

| 问题 | 解释 | 解决方法 |
|---|---|---|
| 站在墙后仍能隐约看到贴图 | 实体未参与正常实体碰撞，但仍然会执行简单渲染测试 | 不要依赖碰撞遮挡；把实体放在玩家身后。 |
| 实体穿过物体 | `canBeCollidedWith()` 返回 `false` | 这是预期行为，不应靠它阻挡地形。 |
| 距离远就消失 | 客户端追踪范围被设为 `10` | 提高 `clientTrackingRange`，或调整相机距离与视距。 |
| 在方块内部看不见 | 渲染面深度与方块重叠 | 调整实体 Y 轴偏移，保持在玩家脚底同高位置。 |
| 实体出现在错误维度 | 客户端在 `client.level` 上生成实体 | 保证 `spawnCompanion` 中的 level 始终是当前客户端世界。 |
| mesh 元素在 Forge 端丢失 | 旧版放在 GeckoLib geo 目录导致加载崩溃 | 已由 97dbea85fdd0 迁移到 `assets/mcne/mesh/` 解决。 |

### 网格图层渲染相关问题

由于 `XiaoqiMeshLayer` 是基于 `renderForBone(...)` 的 GeckoLib 扩展，可能出现以下特性：

| 现象 | 解释 | 处理建议 |
|---|---|---|
| 脸颊、眼片等细节缺失 | `bone.isHidden()` 为真，或该骨骼在 geo.json 中不存在 | 检查模型骨架一致性。 |
| 网格位置与骨骼不同步 | mesh 坐标按“格”单位，由转换脚本导出 | 不要手动改 json，用模型工程重新导出。 |
| 控制台出现“网格数据读取失败” | json 格式非法或编码错误 | 检查 UTF-8 与 JSON 结构，尤其 `texture_size` 与 `bones` 字段。 |

### 调试方法

1. **查看控制台日志**  
   关注类似“AI 桥未注入”“小七已生成”“小七生成失败”“小七网格数据缺失/读取失败”等记录，它们可以直接反映启动器注入、实体生成、网络请求与 mesh 资源情况。

2. **验证启动器注入参数**  
   检查 JVM 参数中是否存在 `mcne.ai.port`、`mcne.ai.token`、`mcne.ai.player`（兼容旧的 `aurora.ai.*`）。缺少端口或 token 会使 AI 桥处于禁用状态，此时只能使用 `#ai 跟随` 等本地命令。

3. **验证实体是否正确生成**  
   在控制台搜索 `xiaoqi-companion` 相关日志；如果只有初始信息而没有任何生成信息，通常说明 JOIN 事件未生效或世界对象为空。

4. **验证 Renderer 是否注册**  
   如果能看到实体但贴图缺失，请确认 `XiaoqiRenderer` 已通过 `EntityRendererRegistry.register` 注册，并且 `XiaoqiGeoModel` 的三个资源都已打包。

5. **断点位置建议**  
   - `onInitializeClient()`：验证 Renderer 注册与启动器参数读取。
   - `ClientPlayConnectionEvents.JOIN`：验证实体是否在 JOIN 时被创建。
   - `onTick(...)`：验证锚点计算、`lookTicks` 递减与 `clientTick` 调用。
   - `handleCommand(String)`：验证指令是否落入本地规则或 AI 桥分支。
   - `ask(path, body)`：验证 HTTP 请求 URL、Header 与返回值结构。
   - `XiaoqiMeshLayer.meshData()`：验证 mesh json 是否加载成功及 `cache` 状态。

**章节来源**

- [XiaoqiClient.java:1-323](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L323)
- [XiaoqiRenderer.java:1-17](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L1-L17)
- [XiaoqiGeoModel.java:1-41](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiGeoModel.java#L1-L41)
- [XiaoqiMeshLayer.java:1-111](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiMeshLayer.java#L1-L111)
- [XiaoqiEntity.java:1-237](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L1-L237)

## 结论

`XiaoqiEntity` 是一个典型的实验性客户端实体：它把真实移动交给 `XiaoqiClient` 计算的锚点，用轻量逻辑代替复杂 AI，并用 GeckoLib 骨骼模型、固定贴图与独立 mesh 图层完成可视化。对使用者而言，它的主要价值是“无需服务端配合即可在任何服务器显示”，并能通过 AI 桥联动启动器侧的收集、打怪、合成等自动化能力。

自 1.0.1 起，模组引入 `geckolib-fabric-1.21.4` 并通过 `include` 内置到 JiJ，渲染管线全面切换到 `GeoEntityRenderer` + `XiaoqiGeoModel` + `XiaoqiMeshLayer`；commit `97dbea85fdd0` 把 mesh 数据从 GeckoLib geo 目录移至 `assets/mcne/mesh/`，修复了 Forge 客户端启动崩溃。包产物仍保持 `xiaoqi-companion-1.0.1.jar`，版本依赖为 `1.21.4` 专用。

若需进一步稳定产品级表现，建议优先考虑以下改进：

1. 为贴图和名称加入统一资源常量或配置文件。
2. 把跟随距离（`2.2`）、步长（`0.45`）与追踪范围提取为可调配置。
3. 为 AI 桥增加重试策略与更清晰的失败分类。
4. 在实体远离玩家时显式延迟计算面向。
5. 使用独立的调试命令输出锚点、位置和视角向量，便于还原渲染异常。
6. 为 mesh 图层增加资源校验与降级图，避免单个 json 损坏影响整体展示。