# 实验版 XiaoqiEntity 实体与渲染

<cite>
**本文档引用的文件**   
- [XiaoqiEntity.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java)
- [CompanionServer.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionServer.java)
- [CompanionResults.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionResults.java)
- [XiaoqiClient.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java)
- [XiaoqiRenderer.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java)
- [XiaoqiGeoModel.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiGeoModel.java)
- [XiaoqiMeshLayer.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiMeshLayer.java)
- [XiaoqiMod.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java)
- [build.gradle](file://mod/companion-exp/build.gradle)
- [gradle.properties](file://mod/companion-exp/gradle.properties)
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
- 可选启动器桥接支持通过本地 HTTP 协议向 Rust 侧发送聊天请求，并把 `action/target/count/params` 交给执行层处理。
- 动作执行结果不再丢失，而是通过 `CompanionResults` 暂存队列回灌给启动器，让伙伴下一轮对话知道到底做成没有。

版本 `1.0.3` 起引入服务端端 `CompanionServer`、`CompanionResults` 结果队列与结构化 `params` 透传，支持 goto / 放置 / 熔炼 / 点名打怪 / 箱子交互等扩展动作，同时把版本号从 `1.0.1` 提升到 `1.0.3`。

## 项目结构

实验模组位于 `mod/companion-exp`。公共逻辑放在 `src/main`，客户端逻辑放在 `src/client`。资源路径遵循 Fabric / Forge 通用约定：

```
mod/companion-exp
└── src
    ├── main
    │   ├── java/me/aurora/companionexp
    │   │   ├── XiaoqiMod.java
    │   │   ├── XiaoqiEntity.java
    │   │   ├── CompanionServer.java
    │   │   └── CompanionResults.java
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
    ModClass["XiaoqiMod.java<br/>实体类型注册"]
    EntityClass["XiaoqiEntity.java<br/>实体定义 + GeckoLib 动画<br/>服务端 AI / 客户端幽灵"]
    ServerClass["CompanionServer.java<br>/hello 后确保实体存在<br/>跨维度迁移 / 离线清理<br/>handleAction 转发到实体"]
    ResultsClass["CompanionResults.java<br/>结果队列 / 现状回灌"]
    ClientClass["XiaoqiClient.java<br/>客户端生命周期 + #ai 指令<br/>flushResults 回送 /result"]
    RendererClass["XiaoqiRenderer.java<br/>GeckoLib 渲染器"]
    GeoModelClass["XiaoqiGeoModel.java<br/>geo / texture / animation 入口"]
    MeshLayer["XiaoqiMeshLayer.java<br/>mesh 四边形图层"]
    BuildConfig["build.gradle<br/>Fabric Loom + GeckoLib"]
    GradleProps["gradle.properties<br/>version=1.0.3"]

    Main --> ModClass
    Main --> EntityClass
    Main --> ServerClass
    Main --> ResultsClass
    ClientCode --> ClientClass
    ClientCode --> RendererClass
    ClientCode --> GeoModelClass
    ClientCode --> MeshLayer
    Resources --> GeoModelClass
    Resources --> MeshLayer
    ModClass --> BuildConfig
    ModClass --> GradleProps
    ClientClass --> ServerClass
    ClientClass --> EntityClass
    ClientClass --> ResultsClass
    ServerClass --> EntityClass
    ServerClass --> ResultsClass
    RendererClass --> GeoModelClass
    RendererClass --> MeshLayer
    ClientClass --> ModClass
```

**图表来源**

- [XiaoqiMod.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java)
- [XiaoqiEntity.java:1-2253](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L1-L2253)
- [CompanionServer.java:1-136](file://mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionServer.java#L1-L136)
- [CompanionResults.java:1-54](file://mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionResults.java#L1-L54)
- [XiaoqiClient.java:1-537](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L537)

## 核心组件

| 组件 | 所在路径 | 职责 |
|---|---|---|
| `XiaoqiMod` | `src/main/.../XiaoqiMod.java` | 定义模组 ID `mcne`、实体 ID `xiaoqi`、常量日志 logger。 |
| `XiaoqiEntity` | `src/main/.../XiaoqiEntity.java` | 继承 `PathfinderMob implements GeoEntity`，提供跟随、锚点、工作动作、跟随模式、存活与合成数据读写，服务端集成 GeckoLib 控制器。 |
| `CompanionServer` | `src/main/.../CompanionServer.java` | 服务端的小七管理：进世界确保实体存在、跨维度迁移、离线清理、接收动作指令（含新增 `params`）。 |
| `CompanionResults` | `src/main/.../CompanionResults.java` | 动作执行结果的暂存队列与最新现状字符串；服务端线程 push，客户端 tick drain 后 POST 到 `/result`。 |
| `XiaoqiClient` | `src/client/.../XiaoqiClient.java` | 客户端生命周期：注册 Renderer、单人世界调用服务端 ensure、多人回退幽灵、每 tick 更新锚点、处理 `#ai`、解析 `params`、`flushResults` 回灌。 |
| `XiaoqiRenderer` | `src/client/.../XiaoqiRenderer.java` | 继承 `GeoEntityRenderer<XiaoqiEntity>`，注入 `XiaoqiGeoModel`，添加阴影半径 `0.5F` 和 `XiaoqiMeshLayer`。 |
| `XiaoqiGeoModel` | `src/client/.../XiaoqiGeoModel.java` | 返回 `geo/silver_bell.geo.json`、`textures/entity/silver_bell.png`、`animations/silver_bell.animation.json`，并使用 `entityCutoutNoCull` 渲染。 |
| `XiaoqiMeshLayer` | `src/client/.../XiaoqiMeshLayer.java` | 从 `mesh/silver_bell_mesh.json` 读取按骨骼分组的四边形，并在对应 `GeoBone` 上绘制到 `silver_bell_mesh.png`。 |

**章节来源**

- [XiaoqiEntity.java:1-2253](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L1-L2253)
- [CompanionServer.java:1-136](file://mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionServer.java#L1-L136)
- [CompanionResults.java:1-54](file://mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionResults.java#L1-L54)
- [XiaoqiClient.java:1-537](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L537)

## 架构总览

小seven 的设计遵循“服务端轻量、客户端执行”的实验式思路，并在 1.0.1 中升级到 GeckoLib 骨骼模型；1.0.3 进一步完善服务端端动作派发与结果回灌：

1. 服务端只注册 `EntityType<XiaoqiEntity>` 和默认属性。
2. 实体属于 `MobCategory.MISC`，大小为宽 `0.6`、高 `1.85`，客户端追踪范围 `10`。
3. 进入世界时，`CompanionServer.ensureCompanion` 确保身边有一只小七；多人服务器没有本模组则退化为 `XiaoqiClient.tickGhost` 中的幽灵实体。
4. 客户端把实体交给 `XiaoqiRenderer`（`GeoEntityRenderer`）渲染。
5. 渲染器使用 GeckoLib `silver_bell.geo.json` + `silver_bell.png`，并由 `XiaoqiMeshLayer` 追加 mesh 层。
6. 每 tick 客户端把实体锚点设为玩家背后偏右侧，并允许本地命令切换到待命、靠近、看向玩家或探索。
7. `#ai` 消息被 JSON 序列化发给 Rust 侧 `/chat`，Rust 返回 `reply/action/target/count/params`；客户端把前四个交给 `dispatchAction`，`params` 一并透传。
8. 服务端 `CompanionServer.handleAction` 再转发到 `XiaoqiEntity.handleServerAction(..., params)`；`CompanionResults.push(...)` 收集动作执行结果，客户端每 60 tick 通过 `flushResults` POST `/result`，让伙伴下一轮对话知道自己完成与否。

```mermaid
sequenceDiagram
    participant Game as "Minecraft 客户端"
    participant Client as "XiaoqiClient"
    participant Server as "CompanionServer"
    participant Entity as "XiaoqiEntity"
    participant Results as "CompanionResults"
    participant Bridge as "Rust AI 桥 /chat"
    participant Renderer as "XiaoqiRenderer"

    Game->>Client: "加载客户端模组"
    Client->>Client: "register(XIAOQI, XiaoqiRenderer)"
    Game->>Client: "JOIN"
    Client->>Server: "ensureCompanion(player)"
    Server->>Entity: "create(level) + moveTo(spot)"
    Note over Client,Renderer: "后续每 tick 由 Client 计算锚点"
    loop "每 tick"
        Game->>Client: "END_CLIENT_TICK"
        Client->>Entity: "setAnchor(...) + clientTick()"
        Entity->>Renderer: "movementAnimation / workAnimation"
    end
    Game->>Bridge: "POST /chat {player,message,state}"
    Bridge-->>Client: "{reply,action,target,count,params}"
    Client->>Server: "dispatchAction → handleAction(..., params)"
    Server->>Entity: "handleServerAction(..., params)"
    Entity->>Results: "push(执行结果)"
    loop "每 60 tick"
        Client->>Results: "drain() → POST /result"
    end
```

**图表来源**

- [XiaoqiMod.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java)
- [CompanionServer.java:1-136](file://mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionServer.java#L1-L136)
- [CompanionResults.java:1-54](file://mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionResults.java#L1-L54)
- [XiaoqiClient.java:1-537](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L537)
- [XiaoqiRenderer.java:1-17](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L1-L17)

## 关键组件详解

### `XiaoqiEntity`：实体类定义

`XiaoqiEntity` 继承 `PathfinderMob implements GeoEntity`，是一个真正在服务端也能存在的独立实体；多人回退时复用同一份字段作为仅客户端存在的幽灵。

**行为模式**

枚举 `Mode` 包含 `FOLLOW`、`STOP`、`EXPLORE`、`COLLECT`、`PICKUP`、`FIGHT`，各带中文 label，并通过 `byOrdinal(int)` 安全回退到 `FOLLOW`。新状态字段包括：

| 字段 | 含义 |
|---|---|
| `anchor` | 客户端幽灵锚点向量，每 tick 趋近目标最多 `0.45` 格。 |
| `lookingAtPlayer` | 是否持续看向玩家（受 `lookTicks` 控制）。 |
| `work`、`workTicks` | 当前工作动作与剩余时间，`WORK_NONE=0`、`WORK_MINE=1`、`WORK_HAMMER=2`、`WORK_WATER=3`、`WORK_ATTACK=4`。 |
| `animTicks` | 客户端专用动画时钟。 |
| `collectKind`、`collectWanted`、`collectDone`、`collectFinishing` | 收集任务的种类、目标数量、已收集数量与收尾阶段。 |
| `targetBlock`、`miningTicks`、`miningNeeded` | 挖掘目标方块及进度。 |
| `targetItem`、`pickupIdleTicks` | 拾取掉落的物品实体。 |
| `fightTarget`、`noTargetTicks`、`attackCooldown` | 战斗目标与冷却。 |
| `wanderTarget`、`wanderTimer`、`wanderRadius`、`wanderCooldown` | 漫游目标与冷却，`wanderRadius = 10`。 |
| `placeKind`、`placeLeft`、`placePlaced`、`placeTimer` | 放置任务：要放的物品、剩余数、已放置数、计时。 |
| `gotoTarget`、`gotoTeleported` | 定点移动目标与是否已完成传送。 |
| `chestGoal` | `CHEST_NONE=0` / `CHEST_PUT=1` / `CHEST_TAKE=2` / `CHEST_VIEW=3`。 |
| `chestPos`、`chestItem`、`chestAmount` | 箱子坐标、目标物品与数量。 |
| `smeltKind`、`smeltAmount`、`smeltPos` | 熔炼物品、数量与熔炉位置。 |
| `fightKind` | 点名要打的生物类型，空表示任何敌对生物。 |
| `pickupWanted`、`pickupDone` | 拾取额度（0 = 不限）。 |
| `failedBlocks` | 失败区块去重缓存。 |

**构造与属性**

构造器调用 `setSilent(true)`、`setInvulnerable(true)`、`setPersistenceRequired()`，并设置显示名称 `§d小七`。`createAttributes()` 添加最大生命值 `20.0` 与移动速度 `0.3`。同步数据包通过 `defineSynchedData` 暴露 `DATA_MODE`（INT）、`DATA_WORK`（INT）、`DATA_MOVING`（BOOLEAN）、`DATA_RUNNING`（BOOLEAN），读写 NBT 保留 `readAdditionalSaveData` / `addAdditionalSaveData` 用于持久化 mode、work、carried 战利品等。

**服务端生命循环**

- `tick(EntityLivingBase)` 中按 `mode()` 分发：`FOLLOW` → `navigateToOwner`；`STOP` → `stopWork()`；`EXPLORE` → `tickExplore`；`COLLECT` → `tickCollect`；`PICKUP` → `tickPickup`；`FIGHT` → `tickFight`。
- 空闲检测：若未移动超过阈值，`stuckTicks++`，随后 `tryUnstick()` 尝试随机方向脱困。
- `onStoppedLiving()` 中若有随身物品会调用 `deliverCarried(owner)` 归还。
- `copyCarriedFrom` / `absorbCarriedFrom` 在换维度时合并旧实体的 carried 物品到新实体上。
- `findSpawnSpot(owner, this)` 是静态工厂方法，负责在玩家附近寻找安全出生点。

**客户端幽灵分支**

当 `ghost == true` 时，`clientTick()` 只做纯客户端动画推进与锚点平滑：先 `animTicks++`，随后提前 `if (!level().isClientSide) return;` 跳出服务端分支；然后根据 `anchor` 做差值位移与朝向 `faceToward`，最后重置 `work`。`markGhost()` 设置 ghost 标记；`clientTick()` 无参数形式在 `XiaoqiClient.tickGhost` 中直接回调。

**动作入口**

- `handleServerAction(ServerPlayer owner, String action, String target, int count)` 是单参重载，委托给五参版本。
- 新版五参 `handleServerAction(ServerPlayer owner, String action, String target, int count, JsonObject params)` 是真正的分派中枢。

分派规则如下：

| action（小写） | 行为 |
|---|---|
| `follow` | `setMode(FOLLOW)`。 |
| `stop` | `setMode(STOP)`。 |
| `come` | `deliverCarried(owner)` 后设回 FOLLOW。 |
| `explore` / `auto` | `setMode(EXPLORE)`。 |
| `collect` | 设置 `COLLECT`、`collectDone = 0`，`collectWanted` 来自 `params.num`，缺省为 `count > 0 ? count : 2`。 |
| `pickup` | 设置 `PICKUP`，`pickupWanted = intParam(params, "num", count > 0 ? count : 0, 0, 64)`。 |
| `fight` | 设置 `FIGHT`，`fightKind` 来自 `params.target`。 |
| `chest_put` / `chest_take` / `chest_view` | 设置对应 `chestGoal`、`chestItem`、`chestAmount`、`chestPos`。 |
| `smelt` | 设置 `SMELT`，`smeltKind = normalizeKind(prefer(param(params,"item"), target))`。 |
| `goto` | `setGotoPosition(targetBlock)` → 走点到目标。 |
| `place` | 设置 `placeKind`，进入放置流程。 |

`intParam(JsonObject params, String key, int fallback, int min, int max)` 会读 `params` 中的数值并用区间钳制；缺省时回落到形参 `count`。所有动作完成后都调 `finishAllTasks()` 清空 `collectDone`、`placeKind`、`gotoTarget`、`chestGoal`、`smeltKind`、`pickupWanted` 并切回 `FOLLOW`。

**工作动作细节**

- `setWork(work, ticks)` 更新同步数据 `DATA_WORK`；`clearWork()` 清零 `DATA_WORK`。
- `setLookingAtPlayer(boolean)` / `setRunning(boolean)` 通过 `DATA_MOVING` / `DATA_RUNNING` 上报。
- `workAnimation` 根据 `work` 切到 `mine` / `hammer`（含 `WORK_ATTACK`） / `water`；非攻击工作时 `movementAnimation` 返回 `STOP`，避免走路动画干扰。
- `getTick(entity) -> animTicks` 使 GeckoLib 动画时钟独立于世界 tick。
- `isPushable()`、`canBeCollidedWith()` 均返回 `false`；`getDisplayName()` 返回 `DISPLAY_NAME`。

**章节来源**

- [XiaoqiEntity.java:1-2253](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L1-L2253)

### `XiaoqiMod`：实体类型注册

`XiaoqiMod` 是主模组初始化入口之一，它负责：

1. 公开 `MOD_ID = "mcne"` 以及日志 logger。
2. 公开 `XIAOQI_ID = mcne:xiaoqi`。
3. 使用 `EntityType.Builder.<XiaoqiEntity>of(XiaoqiEntity::new, MobCategory.MISC)` 注册实体类型。
4. 设置尺寸 `0.6 × 1.85`。
5. 设置客户端追踪范围 `clientTrackingRange(10)`。
6. 在初始化回调中调用 `FabricDefaultAttributeRegistry.register`。

由于 `MobCategory.MISC` 不是常规生物类别，并且该实体在服务端需要 `ensureCompanion` 主动创建，它既能作为单人世界的真实服务端实体，也可在多人服务器退化为客户端幽灵。

| 配置项 | 值 | 影响 |
|---|---|---|
| `MOD_ID` | `mcne` | 所有资源与实体标识的统一命名空间前缀。 |
| 实体 ID | `mcne:xiaoqi` | 实体类型注册键。 |
| 尺寸 | 宽 `0.6`、高 `1.85` | 影响包围盒大小，但不参与碰撞。 |
| 追踪范围 | `10` | 超出范围时实体不再在网络层推送给其他客户端。 |
| 类别 | `MobCategory.MISC` | 非标准生物，配合客户端特殊处理。 |

**章节来源**

- [XiaoqiMod.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java)

### `CompanionServer`：服务端管理（本次新增）

本次改动新增了 `src/main/.../CompanionServer.java`，把“确保身边有小七”的语义从纯客户端挪到服务端，使单人世界也拥有真正的服务端实体：

- `ensureCompanion(ServerPlayer player)`：若玩家为空、服务端为 null 或在客户端世界则返回 null；遍历全服层级，找出 `owned` 列表中仍在本维度的实体（`keep`）与其他维度的 stale 实体；若 keep 缺失则 `spawnNew` 并 `copyCarriedFrom`；否则用 `absorbCarriedFrom` 合并物品，距离超 `10` 格才 `teleportNearOwner`；最终 discard 所有 stale 实体并返回 keep。
- `relocateForOwner(ServerPlayer owner, XiaoqiEntity old)`：跨维度 / 重生时用 keep 吸收旧物品的 carried，再移除旧实体。
- `handleAction(ServerPlayer player, String action, String target, int count)`：旧参重载。
- `handleAction(ServerPlayer player, String action, String target, int count, JsonObject params)`：新增结构化参数入口，校验服务端非客户端后调用 `ensureCompanion` 然后 `companion.handleServerAction(player, action, target, count, params)`。
- `removeFor(ServerPlayer player)`：退出世界时把所有 owned 的 carried 交还给玩家再 discard。
- 私有辅助：`spawnNew` 用 `EntitySpawnReason.COMMAND` 创建实体、`setOwnerUUID`、`setMode(FOLLOW)`、`moveTo(findSpawnSpot(...), yRot, 0.0F)`、`addFreshEntity`；`collectOwned` 遍历所有 `ServerLevel.getAllEntities()` 匹配 `isOwnedBy(player)`。

这一层的意义在于：`XiaoqiClient` 的 `ensureServerCompanion` 现在只需在服务端线程执行 `CompanionServer.ensureCompanion(player)`，而真正的动作派发与状态回灌都在服务端完成，从而支持多人回退逻辑与结果回灌共享同一份 state。

**章节来源**

- [CompanionServer.java:1-136](file://mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionServer.java#L1-L136)

### `CompanionResults`：结果队列与现状回灌（本次新增）

本次新增 `src/main/.../CompanionResults.java`，解决“伙伴总以为我这就去做，不知道做完没”的历史问题：

- `MAX_PENDING = 8`，`PENDING` 是静态 `List<String>`，`latestState` 是静态 `volatile String`。
- `push(String message)`：过滤 null / blank；队列满时 remove(0) 丢弃最旧的；长度超 160 截断；线程安全 `synchronized`。
- `drain()`：拷贝全部后 clear 原列表并返回副本，保证一次消费不丢包。
- `clear()`：清空队列同时清空 `latestState`，在 `DISCONNECT` 中调用。
- `publishState(String state)` / `state()`：服务端 AI 线程定期刷新，客户端只读，用于 `#ai` 的 `state` 字段上报。

典型用法：服务端动作执行完成后 `CompanionResults.push("把 n 份 xxx 收集好了")`；客户端每 60 tick 调用 `drain()`，若非空则 POST `/result`（body 含 `player` 与 `result` 拼接的文本）；`companionState(client)` 在单人世界中返回 `CompanionResults.state()`，多人服务器返回只读说明提示只能跟随 / 探索。

**章节来源**

- [CompanionResults.java:1-54](file://mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionResults.java#L1-L54)

### `XiaoqiClient`：客户端特殊实体注册与跟随逻辑（含 params 透传）

`XiaoqiClient` 实现 `ClientModInitializer`，承担客户端全部运行时职责：

| 职责 | 触发点 | 结果 |
|---|---|---|
| 注册 Renderer | 客户端模组初始化 | 绑定 `XiaoqiMod.XIAOQI` 到 `XiaoqiRenderer`。 |
| 读取启动器参数 | 客户端模组初始化 | 获取端口、token、玩家名；`active = !port.isEmpty() && !token.isEmpty()`，缺少则打印“Aurora AI 未由启动器注入”后直接 return。 |
| 加入世界 | `ClientPlayConnectionEvents.JOIN` | 标记 inWorld、置零计数与 awaitingReply、清除 ghost / wanderTarget / cooldown、post `/hello`、`ensureServerCompanion(client)`。 |
| 断开世界 | `ClientPlayConnectionEvents.DISCONNECT` | 清空状态、`removeGhost()`、`CompanionResults.clear()`。 |
| 每 tick 更新 | `ClientTickEvents.END_CLIENT_TICK` | 维护事件 buffer、health / dimension、lookTicks、单人 world 的 `ensureServerCompanion`、多人 world 的 `tickGhost`、`flushObservations`、`flushResults`。 |
| 发送聊天 | `ClientSendMessageEvents.ALLOW_CHAT` | `#ai` 开头的拦截进 `ask(question)`；普通聊天记录进观察 buffer。 |
| 收到游戏消息 | `ClientReceiveMessageEvents.GAME` | 截断到 120 字符并入观察 buffer。 |

**新增重点：** `ask(...)` 把回复中 `reply` / `action` / `target` / `count` / `params` 一起取出，`runOnClient` 里 `say(answer)` 后再判断 `!action.isEmpty() && !"none".equalsIgnoreCase(action)`，统一交给 `dispatchAction(action, target, count, params)`。

`dispatchAction` 的逻辑为：

1. 取 `Minecraft.getInstance()` 与当前玩家，无效则直接 return。
2. 若在 `client.isSingleplayer()` 且 `server != null`，通过 `server.execute(...)` 切到服务端线程调用 `CompanionServer.handleAction(player, action, target, count, params)`。
3. 否则转入多人回退分支 `handleGhostAction(action, target, count, params)`。

`handleGhostAction` 支持 `follow`、`stop`、`come`、`look`、`say`、`explore`、`auto`；其中 `look` 和 `say` 显式读 `params.seconds`、`params.message`（`intParam(params, ...)` / `stringField(params, ...)`），其余动作在非单人模式下提示“收集物品需要单人世界”。

**现状回灌**由 `flushResults()` 完成：每 60 tick 调用 `CompanionResults.drain()`，非空则 POST `/result`（body 含 `player` 与 `result` 拼接）；`companionState(client)` 在单人世界返回 `CompanionResults.state()` 并放入每次 `/observe` 上报的 state 字段。

跟随锚点的计算方式与之前一致：取玩家俯仰角，向后约 `2.2` 格、向右约 `0.9` 格，Y 轴保持同高；多人回退时还在距离超 `20` 格处直接瞬移，`EXPLORE` 模式以 `[4,12]` 格半径随机漫游，到达目标后进入 30–70 tick 的等待周期。

```mermaid
flowchart TD
    Start["进入世界"] --> Join{"是否启用 AI 桥"}
    Join -->|否| Silent["打印 Aurora AI 未注入并 return"]
    Join -->|是| Hello["POST /hello"]
    Silent --> Tick["等待游戏 tick"]
    Hello --> EnsureSP{"是否单人世界"}
    EnsureSP -->|是| SPEns["服务端 execute → CompanionServer.ensureCompanion"]
    EnsureSP -->|否| GhostCheck{"幽灵是否存在"}
    SPEns --> Tick
    GhostCheck -->|否| SpawnGhost["create(level) + markGhost"]
    GhostCheck -->|是| Move["计算跟随锚点 / 探索目标"]
    SpawnGhost --> Move
    Move --> Command{"是否收到 #ai 命令"}
    Command -->|跟随/停下/过来/看我/探索| LocalRule["本地规则或 spawn 幽灵"]
    Command -->|其他| AskAI["POST /chat 并解析 params"]
    LocalRule --> Tick
    AskAI --> Dispatch{"action 是否为空或非 none"}
    Dispatch -->|是| Single{"是否单人"}
    Dispatch -->|否| SayEmpty["提示走神"]
    Single -->|是| SPServer["CompanionServer.handleAction(..., params)"]
    Single -->|否| GhostAction["handleGhostAction(..., params)"]
    SPServer --> Tick
    GhostAction --> Tick
    SayEmpty --> Tick
```

**图表来源**

- [XiaoqiClient.java:1-537](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L537)

**章节来源**

- [XiaoqiClient.java:1-537](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L537)

### `XiaoqiRenderer`、`XiaoqiGeoModel` 与 `XiaoqiMeshLayer`：模型、贴图与网格渲染

1.0.1 之后，渲染链路改为 GeckoLib 三件套，1.0.3 沿用这套结构：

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

### 服务端动作派发与结果闭环（本次更新重点）

1.0.3 把动作执行的完整链路补齐了三层：

1. 客户端 `XiaoqiClient.ask(...)` 从 `/chat` 响应中解析出 `params`，并连同 `action/target/count` 一并发给 `dispatchAction`。
2. `dispatchAction` 在单人世界经 `server.execute` 调用 `CompanionServer.handleAction(player, action, target, count, params)`；多人在 `handleGhostAction` 中就地修改幽灵模式。
3. `CompanionServer.handleAction` 再次校验非客户端后转发到 `XiaoqiEntity.handleServerAction(..., params)`。
4. 实体完成某项任务（如收集好、熔炼完成、放置结束）后调用 `CompanionResults.push(message)`；`XiaoqiClient.flushResults` 每 60 tick 调用 `CompanionResults.drain()`，把队列内容 POST 到 `/result`；启动器可据此把结果写成对话中的系统消息，让伙伴下一轮知道自己到底做成没有。

`CompanionResults.publishState(state)` 则在服务端 AI 线程周期性刷新，客户端通过 `companionState(client)` 读取并随 `/observe` 上报，形成“现状回灌”。

**章节来源**

- [XiaoqiClient.java:200-537](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L200-L537)
- [CompanionServer.java:1-136](file://mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionServer.java#L1-L136)
- [CompanionResults.java:1-54](file://mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionResults.java#L1-L54)

## 依赖分析

构建系统使用 Fabric Loom，并将 `main` 与 `client` 源码集合并进同一个模组条目 `xiaoqi-companion`。Java 版本要求为 21；模组编译会同时产出 `sourceJar`。

`gradle.properties` 中 `version=1.0.3`，对应 `archives_base_name=xiaoqi-companion`，得到产物 `xiaoqi-companion-1.0.3.jar`。`geckolib_version=4.8.4`，`fabric_api_version=0.119.4+1.21.4`，`minecraft_version=1.21.4`、`loader_version=0.20.1`、`loom_version=1.19-SNAPSHOT`。

1.0.1 的 `build.gradle` 引入了 GeckoLib maven 仓库与 `geckolib-fabric-1.21.4`，并通过 `include` 把已映射为 intermediary 的 jar 打入 JiJ，使玩家无需单独安装 GeckoLib。同时保留原版 `net.fabricmc.fabric-api:fabric-api` 与 Mojang Mappings。

```mermaid
graph TB
    Gradle["build.gradle"]
    Props["gradle.properties<br/>version=1.0.3"]
    Mappings["Mojang 官方映射"]
    FabricLoader["fabric-loader"]
    FabricApi["fabric-api"]
    GeckoLib["geckolib-fabric-1.21.4"]
    CloudSmith["cloudsmith io/geckolib3 geckolib maven"]
    Minecraft["minecraft"]
    XiaoqiMod["XiaoqiMod.java"]
    XiaoqiEntity["XiaoqiEntity.java"]
    CompanionServer["CompanionServer.java"]
    CompanionResults["CompanionResults.java"]
    XiaoqiClient["XiaoqiClient.java"]
    XiaoqiRenderer["XiaoqiRenderer.java"]
    GeoModel["XiaoqiGeoModel.java"]
    MeshLayer["XiaoqiMeshLayer.java"]

    Gradle --> Minecraft
    Gradle --> Mappings
    Gradle --> FabricLoader
    Gradle --> FabricApi
    Gradle --> GeckoLib
    Props --> Gradle
    GeckoLib --> CloudSmith
    FabricApi --> XiaoqiClient
    Mappings --> XiaoqiEntity
    Mappings --> XiaoqiMod
    XiaoqiMod --> XiaoqiEntity
    XiaoqiClient --> XiaoqiMod
    XiaoqiClient --> XiaoqiEntity
    XiaoqiClient --> CompanionServer
    XiaoqiClient --> CompanionResults
    XiaoqiRenderer --> XiaoqiMod
    XiaoqiRenderer --> GeoModel
    XiaoqiRenderer --> MeshLayer
    GeoModel --> XiaoqiMod
    MeshLayer --> XiaoqiMod
    CompanionServer --> XiaoqiEntity
    CompanionServer --> CompanionResults
```

**图表来源**

- [build.gradle:1-91](file://mod/companion-exp/build.gradle#L1-L91)
- [gradle.properties:1-16](file://mod/companion-exp/gradle.properties#L1-L16)
- [XiaoqiMod.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java)
- [XiaoqiClient.java:1-537](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L537)
- [CompanionServer.java:1-136](file://mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionServer.java#L1-L136)
- [CompanionResults.java:1-54](file://mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionResults.java#L1-L54)

**章节来源**

- [build.gradle:1-91](file://mod/companion-exp/build.gradle#L1-L91)
- [gradle.properties:1-16](file://mod/companion-exp/gradle.properties#L1-L16)

## 性能与可见性控制

### 可见性控制

| 机制 | 作用 |
|---|---|
| `MobCategory.MISC` | 表示该实体不属于常规生物类别。 |
| `clientTrackingRange(10)` | 限制网络同步距离，减少多余推送。 |
| `setSilent(true)` | 关闭声音播放。 |
| `setInvulnerable(true)` | 避免伤害判定开销。 |
| `setPersistenceRequired()` | 防止客户端 tick 期间被清理。 |
| `isPushable() == false` | 减少与其他实体物理互动计算。 |
| `canBeCollidedWith() == false` | 不产生实体碰撞。 |
| `aiStep()` 空实现 | 屏蔽原版移动、水、岩浆等移动逻辑。 |
| `registerGoals()` 空实现 | 不注册任何寻路或战斗 AI。 |
| 幽灵回退 | 多人世界由 `XiaoqiClient.tickGhost` 仅维护单个静态 `ghost` 引用。 |

### 性能考虑

1. **实体数量最小化**  
   整个模组只维护一个 `ghost` 引用；`removeGhost()` 会在断开世界时 `discard()` 并置 null。单人世界则由 `CompanionServer.ensureCompanion` 去重与回收 stale 实体。

2. **每 tick 更新成本较低**  
   客户端每 tick 只做一次位移差计算和可选的角度计算。锚点移动上限为 `0.45` 格，并仅在距离大于 `0.06` 时标记 `moving`。

3. **动画时钟独立于世界 tick**  
   `clientTick` 中固定先 `animTicks++`，随后用 `if (!level().isClientSide) return;` 提前退出服务端分支，确保客户端动画始终推进。

4. **GeckoLib 控制器按需停止**  
   `movementAnimation` 在工作动画（除 `WORK_ATTACK`）时返回 `STOP`，避免走路动画与挖矿/浇水/锤击动画叠加干扰。

5. **贴图固定两张**  
   `XiaoqiGeoModel` 返回单一主贴图；`XiaoqiMeshLayer` 再从 `TEXTURES[1]` 取第二张 mesh 贴图。不会为每个实例创建动态纹理。

6. **network 层面受限**  
   客户端追踪范围为 `10`，并且服务端不主动无差别生成实体。

7. **结果回灌节流**  
   `CompanionResults.MAX_PENDING = 8` 防刷屏；单次 `push` 超长截断到 160；`drain()` 一次读完清空；`XiaoqiClient.flushResults` 每 60 tick 触发一次，不在每个 tick 里都发起 HTTP 请求。

8. **HTTP 超时保护**  
   `post(...)` 使用 `Duration.ofSeconds(30)` 超时；`ask(...)` 通过 `awaitingReply` 防止并发重复请求；`exceptionally` 分支会打印“Aurora AI request failed”并把 `awaitingReply` 置回 false。

**章节来源**

- [XiaoqiEntity.java:1-2253](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L1-L2253)
- [XiaoqiClient.java:1-537](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L537)
- [CompanionResults.java:1-54](file://mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionResults.java#L1-L54)

## 实体行为示例

以下为可以直接用于测试的行为组合：

| 用户输入 | 本地实现 | 效果 |
|---|---|---|
| `#ai 跟随` | 设置 `Mode.FOLLOW` | 实体每 tick 回到玩家身后偏右锚点。 |
| `#ai 停下` | 设置 `Mode.STOP` | 实体保持当前锚点不动。 |
| `#ai 过来` | 把锚点设置为玩家位置并直接 `setPos` | 实体瞬移靠近玩家。 |
| `#ai 看我` | 设置 `lookTicks = 100` | 持续约一百个 tick 让实体面部朝向玩家。 |
| `#ai 探索` | 设置 `Mode.EXPLORE` | 以玩家为中心 [4,12] 格半径漫游。 |
| 未在启动器中注入端口或 token | 不转发远程 AI | 仅能执行上述本地命令。 |
| Rust 返回 `action=target&count=n` | `CompanionServer.handleAction` → `XiaoqiEntity.handleServerAction` | 切换 mode 并执行工作动画。 |
| Rust 返回带 `params` 的 action | `XiaoqiClient.dispatchAction(..., params)` | `params` 继续传入实体，支持 `num`/`seconds`/`message`/`item`/`target`。 |
| 动作执行完成 | `CompanionResults.push(...)` | 下次 `flushResults` 写入 `/result`，让下一轮对话知道结果。 |

`#ai` 命令的执行顺序是：

1. 判断是否以 `#ai` 开头。
2. 如果没有启动器桥，提示当前仅支持本地命令。
3. 封装 JSON 并调用 AI 桥 `/chat`，解析 `reply` / `action` / `target` / `count` / `params`。
4. 先输出 answer，再在非空且非 `none` 时调用 `dispatchAction`。
5. 单人世界进入 `CompanionServer`；多人世界进入 `handleGhostAction`。
6. 实体处理完成后调用 `CompanionResults.push(...)`；每 60 tick 统一 flush。

```mermaid
flowchart TD
    Chat["玩家输入 #ai"] --> Prefix{"是否以 #ai 开头"}
    Prefix -->|否| NormalChat["原样发送到聊天频道"]
    Prefix -->|是| Trim["去除前缀并解析问题"]
    Trim --> Ask["POST /chat {player,message,state}"]
    Ask --> Reply["解析 reply / action / target / count / params"]
    Reply --> Say["输出答案"]
    Say --> HasAction{"action 是否有效"}
    HasAction -->|否| Empty["提示走神"]
    HasAction -->|是| Mode{"是否单人"}
    Mode -->|是| SP["CompanionServer.handleAction(..., params)"]
    Mode -->|否| GH["handleGhostAction(..., params)"]
    SP --> Entity["XiaoqiEntity.handleServerAction(..., params)"]
    GH --> Ghost["修改幽灵模式"]
    Entity --> Result["CompanionResults.push(...)"]
    Result --> Flush["每 60 tick flushResults"]
    Flush --> PostResult["POST /result"]
    Empty --> WaitTick["等待下一次 tick"]
    Ghost --> WaitTick
    PostResult --> WaitTick
```

**图表来源**

- [XiaoqiClient.java:1-537](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L537)
- [CompanionServer.java:1-136](file://mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionServer.java#L1-L136)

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
| 实体不存在导致没有渲染 | 客户端未创建实体 | 观察控制台日志是否打印相关生成信息。 |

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
4. 贴图闪烁时优先检查贴图尺寸是否符合双层皮肤 / 贴图规范。
5. 使用 `entityCutoutNoCull` 避免半透明像素被剔除造成闪烁。

| 问题 | 解释 | 解决方法 |
|---|---|---|
| 站在墙后仍能隐约看到贴图 | 实体未参与正常实体碰撞，但仍然会执行简单渲染测试 | 不要依赖碰撞遮挡；把实体放在玩家身后。 |
| 实体穿过物体 | `canBeCollidedWith()` 返回 `false` | 这是预期行为，不应靠它阻挡地形。 |
| 距离远就消失 | 客户端追踪范围被设为 `10` | 提高 `clientTrackingRange`，或调整相机距离与视距。 |
| 在方块内部看不见 | 渲染面深度与方块重叠 | 调整实体 Y 轴偏移，保持在玩家脚底同高位置。 |
| 实体出现在错误维度 | 客户端在 `client.level` 上生成实体 | 保证 `spawnCompanion` 中的 level 始终是当前客户端世界。 |
| mesh 元素在 Forge 端丢失 | 旧版放在 GeckoLib geo 目录导致加载崩溃 | 已由 97dbea85fdd0 迁移到 `assets/mcne/mesh/` 解决。 |
| 单人世界看不到服务端实体 | `ensureServerCompanion` 仍在等待 JOIN 或 server 为 null | 检查日志“Aurora AI 未由启动器注入”，确认 `aurora.ai.port` / `token`。 |

### 网格图层渲染相关问题

由于 `XiaoqiMeshLayer` 是基于 `renderForBone(...)` 的 GeckoLib 扩展，可能出现以下特性：

| 现象 | 解释 | 处理建议 |
|---|---|---|
| 脸颊、眼片等细节缺失 | `bone.isHidden()` 为真，或该骨骼在 geo.json 中不存在 | 检查模型骨架一致性。 |
| 网格位置与骨骼不同步 | mesh 坐标按“格”单位，由转换脚本导出 | 不要手动改 json，用模型工程重新导出。 |
| 控制台出现“网格数据读取失败” | json 格式非法或编码错误 | 检查 UTF-8 与 JSON 结构，尤其 `texture_size` 与 `bones` 字段。 |

### 结果回灌与 params 相关问题（本次更新相关）

| 现象 | 解释 | 处理建议 |
|---|---|---|
| 伙伴一直问“我做到哪了” | `CompanionResults` 未收到 push | 检查服务端动作分支是否调用了 `CompanionResults.push`；注意 `push` 会忽略 null / blank。 |
| 结果积压不发送 | `flushResults` 每 60 tick 才触发 | 属预期节流；可在日志中搜索 `xiaoqi-companion` 确认请求发出。 |
| `/chat` 返回了 action 但没执行 | Rust 侧未填充 `params` | `dispatchAction` 仍会把 `params`（null）传给 `handleServerAction`；部分分支依赖 `params.num`，需补 `num`。 |
| 多人服务器动作无效果 | 只有 `handleGhostAction` 生效 | 收集、熔炼、放置、点名打怪需要单人世界；多人只会 follow / stop / come / look / say / explore。 |
| 队列溢出丢结果 | `MAX_PENDING = 8`，超了移除最旧的一项 | 缩短上报间隔或精简消息长度（>160 会被截断）。 |

### 调试方法

1. **查看控制台日志**  
   关注类似“Aurora AI 未由启动器注入”“Aurora AI request failed”“小七网格数据缺失 / 读取失败”等记录，它们可以直接反映启动器注入、网络请求与 mesh 资源情况。

2. **验证启动器注入参数**  
   检查 JVM 参数中是否存在 `aurora.ai.port`、`aurora.ai.token`、`aurora.ai.player`。缺少端口或 token 会使 AI 桥处于禁用状态，此时只能使用 `#ai 跟随` 等本地命令。

3. **验证实体是否正确生成**  
   在控制台搜索 `xiaoqi-companion` 相关日志；如果只有初始信息而没有任何生成信息，通常说明 JOIN 事件未生效或世界对象为空。

4. **验证 Renderer 是否注册**  
   如果能看到实体但贴图缺失，请确认 `XiaoqiRenderer` 已通过 `EntityRendererRegistry.register` 注册，并且 `XiaoqiGeoModel` 的三个资源都已打包。

5. **验证结果队列**  
   观察 60 tick 左右的 `/result` 请求；若队列从未非空，说明服务端动作分支缺少 `CompanionResults.push`。

6. **验证 params 透传**  
   在 `XiaoqiClient.ask(...)` 的 `.thenAccept` 与 `dispatchAction`、`handleGhostAction` 中加入日志，确认 `params` 是否从 `/chat` 一路传到最终的 action 处理分支。

7. **断点位置建议**  
   - `onInitializeClient()`：验证 Renderer 注册与启动器参数读取。
   - `ClientPlayConnectionEvents.JOIN`：验证 `/hello` 与 `ensureServerCompanion`。
   - `onTick(...)`：验证锚点计算、`lookTicks` 递减、`flushObservations`、`flushResults`。
   - `ask(path, body)`：验证 HTTP 请求 URL、Header 与返回值结构。
   - `dispatchAction` / `handleGhostAction`：验证 action 分流与 `params` 透传。
   - `CompanionServer.handleAction`：验证服务端参数转发。
   - `XiaoqiEntity.handleServerAction`：验证具体动作分支与 `intParam` 取值。
   - `XiaoqiMeshLayer.meshData()`：验证 mesh json 是否加载成功及 `cache` 状态。

**章节来源**

- [XiaoqiClient.java:1-537](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L537)
- [CompanionServer.java:1-136](file://mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionServer.java#L1-L136)
- [CompanionResults.java:1-54](file://mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionResults.java#L1-L54)
- [XiaoqiRenderer.java:1-17](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L1-L17)
- [XiaoqiGeoModel.java:1-41](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiGeoModel.java#L1-L41)
- [XiaoqiMeshLayer.java:1-111](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiMeshLayer.java#L1-L111)
- [XiaoqiEntity.java:1-2253](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L1-L2253)

## 结论

`XiaoqiEntity` 是一个典型的实验性客户端实体，并已在 1.0.3 中完善为“服务端可用”的真实服务端子实体：它把跟随与锚点交给 `XiaoqiClient` 计算的锚点，用轻量逻辑代替复杂 AI，并用 GeckoLib 骨骼模型、固定贴图与独立 mesh 图层完成可视化。对使用者而言，它的主要价值是“无需服务端配合即可在任何服务器显示”，并能通过 AI 桥联动启动器侧的收集、打怪、合成等自动化能力。

自 1.0.1 起，模组引入 `geckolib-fabric-1.21.4` 并通过 `include` 内置到 JiJ，渲染管线全面切换到 `GeoEntityRenderer` + `XiaoqiGeoModel` + `XiaoqiMeshLayer`；commit `97dbea85fdd0` 把 mesh 数据从 GeckoLib geo 目录移至 `assets/mcne/mesh/`，修复了 Forge 客户端启动崩溃。1.0.3 进一步把 `version` 提升到 `1.0.3`，新增 `CompanionServer` 负责单人世界实体的生命周期管理，新增 `CompanionResults` 提供动作结果队列与最新现状回灌，并把 `XiaoqiClient` 的 `/chat` 响应增加 `params` 透传通道，最终通过 `CompanionServer.handleAction(..., params)` 抵达 `XiaoqiEntity.handleServerAction(..., params)`。包产物保持 `xiaoqi-companion-{version}.jar`，版本依赖为 `1.21.4` 专用。

若需进一步稳定产品级表现，建议优先考虑以下改进：

1. 为贴图和名称加入统一资源常量或配置文件。
2. 把跟随距离（`2.2`）、步长（`0.45`）与追踪范围提取为可调配置。
3. 为 AI 桥增加重试策略与更清晰的失败分类。
4. 在实体远离玩家时显式延迟计算面向。
5. 使用独立的调试命令输出锚点、位置和视角向量，便于还原渲染异常。
6. 为 mesh 图层增加资源校验与降级图，避免单个 json 损坏影响整体展示。
7. 为 `CompanionResults.push` / `CompanionResults.publishState` 增加批量压缩，减少高频短消息的网络与序列化开销。
8. 把 `follow / stop / come / explore` 等本地回退动作统一归入 `MODE` 枚举分支，便于扩展而不散落 `switch` 语句。