# 实验版 Xiaoqi 实体与渲染

<cite>
**本文引用的文件**   
- [mod/companion-exp/build.gradle](file://mod/companion-exp/build.gradle)
- [mod/companion-exp/gradle.properties](file://mod/companion-exp/gradle.properties)
- [mod/companion-exp/settings.gradle](file://mod/companion-exp/settings.gradle)
- [mod/companion-exp/src/main/resources/fabric.mod.json](file://mod/companion-exp/src/main/resources/fabric.mod.json)
- [mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java)
- [mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java)
- [mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionServer.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionServer.java)
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java)
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java)
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiGeoModel.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiGeoModel.java)
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiMeshLayer.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiMeshLayer.java)
- [mod/companion/build.gradle](file://mod/companion/build.gradle)
</cite>

## 目录

1. [简介](#简介)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [组件详细分析](#组件详细分析)
6. [依赖与装配耦合](#依赖与装配耦合)
7. [性能考量](#性能考量)
8. [常见问题排查](#常见问题排查)
9. [结论与部署建议](#结论与部署建议)

## 简介

`mod/companion-exp/` 是「小七」AI 伙伴的**实验性 Fabric Mod**（工程名 `xiaoqi-companion`）。它在服务端生成一个独立注册的实体，默认跟随玩家、可自主寻路、挖矿、拾取掉落物并把物品交给玩家；多人服务器未加载该模组时，客户端会退化为本地幽灵实体，仅保留跟随、待命、探索行为。

它与 `mod/companion/` 正式版共享 Gradle + Loom + Fabric 基础工程形态，但在 Mod ID、导出产物名称、API 契约和稳定性承诺上保持独立。这种设计让实验特性不会干扰正式发布流程，也能在失败时直接删除模块而不影响主线模组。

## 项目结构

### 目录与职责

| 层级 | 内容 | 职责 |
|---|---|---|
| 工程配置 | `build.gradle`、`gradle.properties`、`settings.gradle` | 声明 `fabric-loom-remap` 插件、Java 21、Fabric API、Mod ID、归档名、GeckoLib 依赖 |
| Mod 清单 | `src/main/resources/fabric.mod.json` | 声明 `client` 环境、入口类、描述与依赖项 |
| 服务端与公共侧 | `XiaoqiMod`、`XiaoqiEntity`、`CompanionServer` | 注册实体类型与属性、同步数据定义、服务端生命周期与动作指令分发 |
| 客户端侧 | `XiaoqiClient`、`XiaoqiRenderer`、`XiaoqiGeoModel`、`XiaoqiMeshLayer` | 绑定渲染器、进世界接入 AI 桥、跟随锚点与事件上报、骨骼模型与网格层 |
| 纹理与网格资源 | `assets/mcne/geo/…`、`textures/entity/…`、`mesh/silver_bell_mesh.json`、`animations/…` | GeckoLib 几何体、贴图、动画与 Blockbench mesh 数据 |

### 源码文件清单

| 文件 | 运行侧 | 主要职责 |
|---|---|---|
| `XiaoqiMod.java` | main | 常量、Mod ID、`EntityType.Builder` + `ResourceKey` 注册、`FabricDefaultAttributeRegistry.register` |
| `XiaoqiEntity.java` | main | 实体基类、Mode/WOK_* 状态枚举、`SynchedEntityData` 字段、寻路/采集/战斗/传送 |
| `CompanionServer.java` | main | 单人/跨维度实体生成、物品转移、动作转发、离线清理 |
| `XiaoqiClient.java` | client | 进入世界时 `/hello` 与 `ensureServerCompanion`、事件上报缓冲、`#ai` 拦截、幽灵回退 |
| `XiaoqiRenderer.java` | client | `GeoEntityRenderer<XiaoqiEntity>` 构造、阴影半径、`XiaoqiMeshLayer` |
| `XiaoqiGeoModel.java` | client | geo / texture / animation 三路资源路径 |
| `XiaoqiMeshLayer.java` | client | 读取 `mesh/silver_bell_mesh.json` 并按骨骼分组绘制四边形 |

### 工程与正式版对照

| 维度 | 实验版 `xiaoqi-companion` | 正式版 `aurora-companion` |
|---|---|---|
| 根项目名 | `xiaoqi-companion` | `aurora-companion` |
| Mod ID | `xiaoqi-companion`（清单） | `aurora-companion`（构建脚本） |
| Mod 内注册命名空间 | `mcne`，实体为 `mcne:xiaoqi` | 由正式版包管理 |
| 运行环境 | `client`（Fabric 清单），但 main 源集同时含服务端逻辑 | 更贴近双端稳定运行 |
| 主实体归属 | `me.aurora.companionexp` | 正式版对应包 |
| 导出 artifact 名 | `archives_base_name=xiaoqi-companion` | 由正式版构建配置决定 |
| 渲染管线 | GeckoLib `GeoEntityRenderer` + GeoModel + MeshLayer | 由正式版实现 |
| 目标用途 | 沙盒、快速验证、特定版本试验 | 稳定玩家分发 |

```mermaid
graph TB
    Build["Gradle 工程<br/>fabric-loom-remap"] --> Settings["settings.gradle<br/>根项目名称 xiaoqi-companion"]
    Build --> Properties["gradle.properties<br/>Java 21 / Fabric API / GeckoLib"]
    Build --> Manifest["fabric.mod.json<br/>id=xiaoqi-companion / environment=client"]
    Manifest --> MainMod["XiaoqiMod<br/>注册 mcne:xiaoqi 实体类型"]
    MainMod --> Entity["XiaoqiEntity<br/>PathfinderMob + GeoEntity"]
    MainMod --> CompanionServer["CompanionServer<br/>服务端生存与动作分发"]
    Manifest --> ClientInit["XiaoqiClient.onInitializeClient()"]
    ClientInit --> Renderer["XiaoqiRenderer<br/>GeoEntityRenderer"]
    Renderer --> Model["XiaoqiGeoModel<br/>geo / texture / animation"]
    Renderer --> Layer["XiaoqiMeshLayer<br/>mesh JSON 四边形图层"]
    ClientInit --> Bridge["本地 HTTP Bearer 到启动器服务"]
```

**图表来源**  
- [mod/companion-exp/build.gradle:1-40](file://mod/companion-exp/build.gradle#L1-L40)
- [mod/companion-exp/gradle.properties:1-15](file://mod/companion-exp/gradle.properties#L1-L15)
- [mod/companion-exp/src/main/resources/fabric.mod.json:1-20](file://mod/companion-exp/src/main/resources/fabric.mod.json#L1-L20)

**分节来源**  
- [mod/companion-exp/build.gradle:1-91](file://mod/companion-exp/build.gradle#L1-L91)
- [mod/companion-exp/settings.gradle:1-9](file://mod/companion-exp/settings.gradle#L1-L9)
- [mod/companion-exp/gradle.properties:1-15](file://mod/companion-exp/gradle.properties#L1-L15)
- [mod/companion-exp/src/main/resources/fabric.mod.json:1-20](file://mod/companion-exp/src/main/resources/fabric.mod.json#L1-L20)

## 核心组件

### `XiaoqiMod`：Mod 入口与实体注册

`XiaoqiMod` 实现 Fabric `ModInitializer`，承担三件事：

1. 定义 Mod 内部命名空间 `MOD_ID = "mcne"`。
2. 通过 `ResourceLocation.fromNamespaceAndPath(MOD_ID, "xiaoqi")` 构造 `XIAOQI_ID`，并调用 `Registry.register(BuiltInRegistries.ENTITY_TYPE, XIAOQI_ID, EntityType.Builder.<XiaoqiEntity>of(XiaoqiEntity::new, MobCategory.MISC).sized(0.6f, 1.85f).clientTrackingRange(10).build(ResourceKey.create(Registries.ENTITY_TYPE, XIAOQI_ID)))` 注册实体。
3. 在 `onInitialize` 中调用 `FabricDefaultAttributeRegistry.register(XIAOQI, XiaoqiEntity.createAttributes())`，把健康值、移速与跟随距离等属性写入 Fabric 默认属性表。

它不承载业务逻辑；真正的交互放在客户端初始化阶段与服务端管理器。

| 内容 | 含义 |
|---|---|
| Mod 标识 | `MOD_ID = "mcne"` |
| 实体资源位置 | `"mcne:xiaoqi"` |
| 实体类别 | `MobCategory.MISC` |
| 可见尺寸 | 宽 `0.6`，高 `1.85` |
| 客户端追踪距离 | `10` 格 |
| 存活策略 | 实体构造函数调用 `setPersistenceRequired()` |
| 无重力 | 实体构造函数调用 `setNoGravity(true)` |
| 静默 | `setSilent(true)` |
| 无敌 | `setInvulnerable(true)` |

Forge 侧的等价写法使用 `DeferredRegister<EntityType<?>>` 完成注册，并在 `EntityAttributeCreationEvent` 中把属性加入 `AttributeSupplier.builder()` 返回的对象；而当前实验版直接使用 Fabric 提供的 `Registry.register` + `FabricDefaultAttributeRegistry.register`，因此没有 Forge 专用的注册入口。两端的运行时结果一致——都能被服务端生成——但初始化时机与报错方式不同。

**分节来源**  
- [mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java:1-37](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java#L1-L37)
- [mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java:160-171](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L160-L171)

### `XiaoqiEntity`：实体基类与状态机

`XiaoqiEntity` 继承 `PathfinderMob` 并实现 `GeoEntity`，是目前整个模组中最重的单一类。它的职责包括：

| 成员 | 作用 |
|---|---|
| `Mode` | 行为模式：`FOLLOW`（跟随）、`STOP`（待命）、`EXPLORE`（探索）、`COLLECT`（收集）、`PICKUP`（拾取）、`FIGHT`（战斗） |
| `WORK_*` | 工作通道常量：`WORK_NONE=0`、`WORK_MINE=1`、`WORK_HAMMER=2`、`WORK_WATER=3`、`WORK_ATTACK=4` |
| `DATA_MODE`、`DATA_WORK`、`DATA_MOVING`、`DATA_RUNNING` | `SynchedEntityData` 公开状态位 |
| `anchor`、`lookingAtPlayer`、`animTicks` | 多人回退时的客户端幽灵状态 |
| `workTicks`、`lookAtOwnerTicks`、`taskTicks`、`attackCooldown` | 服务端计时与冷却 |
| `collectKind`、`targetBlock`、`miningNeeded`、`blockAttemptTicks` | 采集任务进度 |
| `targetItem`、`pickupIdleTicks` | 拾取掉落物 |
| `fightTarget`、`noTargetTicks` | 战斗目标与寻敌冷却 |
| `wanderTarget`、`wanderTimer`、`wanderCooldown` | 游荡目标与计时 |
| `navTarget`、`lastX/Y/Z`、`hasLastPos`、`moveCheckTicks`、`stuckTicks` | 位移检测、粘滞检测 |
| `carried` | 固定 27 格的随身背包 |

#### 数据帧与合成值

`defineSynchedData` 先调用 `super.defineSynchedData(builder)`，再追加四个 `SynchedEntityData` 值：`DATA_MODE`、`DATA_WORK`、`DATA_MOVING`、`DATA_RUNNING`。它们分别以 `Mode.FOLLOW`、`WORK_NONE`、`false`、`false` 作为默认值。

需要同步的行为集中在 `handleServerAction(ServerPlayer owner, String action, String target, int count)`，由 `CompanionServer.handleAction` 在服务端调用，然后设置 `DATA_WORK` 或驱动对应计时器，从而改变播放的动画与寻路目标。**不要假设 `mcne:xiaoqi` 的 NBT 或任意未标注字段的网络帧具有长期稳定的语义**；这些值是实验阶段的内部约定，升级后可能调整。

#### 合成 API 改写后的行为

`craftForOwner` 当前只向所有者发送提示信息，说明这个版本的小七还不会合成，但可以把材料收集好。也就是说，配方（recipe）API 的重写并不在这个模块中体现具体合成实现，而是用提示语替代了实际的合成流程。需要配合合成能力的功能应视为“计划中”，不要把它当作可用契约。

**分节来源**  
- [mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java:60-135](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L60-L135)
- [mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java:173-246](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L173-L246)
- [mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java:1176-1182](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L1176-L1182)
- [mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java:1360-1370](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L1360-L1370)

### `CompanionServer`：服务端实体生命周期

`CompanionServer` 是一个纯工具类，负责在真实服务端一侧保障每个 `ServerPlayer` 最多有一只活跃的小七：

| 方法 | 触发场景 | 行为 |
|---|---|---|
| `ensureCompanion(player)` | 登录、重生、换维度 | 扫描全服所有 `ServerLevel`，保留与玩家同维度的实例；找不到则 `spawnNew`，并把旧实体的携带物品转移到新实体 |
| `relocateForOwner(owner, old)` | 跨维度迁移 | 合并携带物品并丢弃旧实体 |
| `handleAction(player, action, target, count)` | 客户端动作请求 | 调用 `ensureCompanion` 后再调 `companion.handleServerAction(...)` |
| `removeFor(player)` | 退出世界 | 结算并丢弃全部跟随玩家的小七 |
| `spawnNew` | 首次出现 | 通过 `XiaoqiMod.XIAOQI.create(level, EntitySpawnReason.COMMAND)` 创建，写入拥有者 UUID 并初始化为跟随 |

该方法还会检查已有实体是否在玩家 10 格之外，若是则调用 `teleportNearOwner` 拉回。它是理解“服务端实体”的关键：只要服务端加载本模组，小七就是真实实体，不再退回本地幽灵。

**分节来源**  
- [mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionServer.java:1-129](file://mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionServer.java#L1-L129)

### `XiaoqiClient`：客户端注册与事件驱动

这是实验版的交互中枢。主要职责包括：

1. 通过 `EntityRendererRegistry.register(XiaoqiMod.XIAOQI, XiaoqiRenderer::new)` 绑定渲染器。
2. 从 JVM 系统属性读取 AI 桥参数：
   - `aurora.ai.port` / `aurora.ai.token` / `aurora.ai.player`
3. 当 `aurora.ai.port` 与 `aurora.ai.token` 至少有一个为空时打印“Aurora AI 未由启动器注入”，并在聊天中保持沉默。
4. 在 `ClientPlayConnectionEvents.JOIN` 进入世界时重置状态，向 `/hello` 提交 `{player, singleplayer}`，并根据回复中的 `greeting` 显示问候。
5. 单人世界每 20 tick 调用 `ensureServerCompanion(client)`，保证服务端实体存在、重生或换维度后仍被拉起。
6. 在非单人世界执行 `tickGhost`：维护 `ghostWanderTarget` 与 `ghostWanderCooldown`，对幽灵实体做简单游荡。
7. 在 `ClientTickEvents.END_CLIENT_TICK` 中统计生命值变化、维度切换、`lookTicks` 衰减、观察缓冲冲刷。
8. 在 `ClientSendMessageEvents.ALLOW_CHAT` 中拦截 `#ai` 消息，非本地指令经 HTTP POST 发送到 `127.0.0.1:<port>/chat`。

**分节来源**  
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java:1-481](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L481)

### `XiaoqiRenderer` 与 `XiaoqiGeoModel`、`XiaoqiMeshLayer`：自定义渲染管线

渲染器继承 `GeoEntityRenderer<XiaoqiEntity>`，不是基于 `PlayerModel Slim`。

| 要素 | 实现方式 |
|---|---|
| 基类 | `GeoEntityRenderer<XiaoqiEntity>` |
| 模型对象 | `new XiaoqiGeoModel()` |
| 阴影半径 | `this.shadowRadius = 0.5F` |
| 附加图层 | `addRenderLayer(new XiaoqiMeshLayer(this))` |
| 模型资源 | `mcne:geo/silver_bell.geo.json` |
| 主纹理 | `mcne:textures/entity/silver_bell.png` |
| 副纹理 | `mcne:textures/entity/silver_bell_mesh.png` |
| 动画资源 | `mcne:animations/silver_bell.animation.json` |
| 渲染剔除 | `entityCutoutNoCull(texture)` |

`XiaoqiGeoModel` 暴露 `getModelResource`、`getTextureResource`、`getAnimationResource` 三个地址，以及 `getRenderType`；`XiaoqiMeshLayer` 按骨骼名查表，逐个顶点调用 `VertexConsumer.addVertex/setUv/setNormal`，并跳过隐藏的骨骼。若网格数据缺失或解析失败，会通过 `XiaoqiMod.LOGGER.warn` 记录告警并缓存空数据，避免每 tick 都抛异常。

由于 Geckolib 4.8.4 能反序列化 `poly_mesh` 但渲染路径不读取它，网格坐标来自模型转换脚本导出的 `mesh/silver_bell_mesh.json`，单位是“格”，UV 已归一化，法线通过顶点绕序叉积计算。

**分节来源**  
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java:1-17](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L1-L17)
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiGeoModel.java:1-41](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiGeoModel.java#L1-L41)
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiMeshLayer.java:1-111](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiMeshLayer.java#L1-L111)

## 架构总览

```mermaid
graph TB
    subgraph "客户端进程"
        Minecraft["Minecraft 客户端"]
        Events["Fabric 客户端事件"]
        Tick["ClientTickEvents.END_CLIENT_TICK"]
        ChatEvent["ALLOW_CHAT 拦截 #ai"]
        ClientInit["XiaoqiClient.onInitializeClient()"]
        Companion["XiaoqiEntity<br/>PathfinderMob + GeoEntity"]
        Render["XiaoqiRenderer<br/>GeoEntityRenderer"]
        Model["XiaoqiGeoModel<br/>silver_bell.geo.json"]
        Layer["XiaoqiMeshLayer<br/>silver_bell_mesh.json"]
        Http["本地 HTTP 客户端"]
    end

    subgraph "单人间集成服务端"
        ServerSide["CompanionServer.ensureCompanion"]
        RealEntity["服务端真实 XiaoqiEntity"]
    end

    subgraph "外部启动器本地服务"
        Bridge["127.0.0.1:<port> /hello 与 /chat"]
        Ai["Rust 侧 LLM 或规则引擎"]
    end

    ClientInit --> Events
    Events --> Tick
    Events --> ChatEvent
    Events --> Companion
    Render --> Companion
    Render --> Model
    Render --> Layer
    ChatEvent --> Http
    Http --> Bridge
    Bridge --> Ai
    ClientInit --> ServerSide
    ServerSide --> RealEntity
    RealEntity --> Companion
```

**图表来源**  
- [mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java:20-37](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java#L20-L37)
- [mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionServer.java:30-129](file://mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionServer.java#L30-L129)
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java:70-200](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L70-L200)
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java:12-17](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L12-L17)

## 组件详细分析

### 实体生命周期

```mermaid
stateDiagram-v2
    [*] --> 已注册 : "fabric.mod.json 加载"
    已注册 --> 已注册属性 : "onInitialize 中 register 属性"
    已注册属性 --> 已实例化 : "XiaoqiMod 创建 EntityType"
    已实例化 --> 已加入世界 : "ClientPlayConnectionEvents.JOIN"
    已加入世界 --> 服务端实体 : "单人世界 ensureServerCompanion"
    已加入世界 --> 客户端幽灵 : "非单人世界 tickGhost"
    服务端实体 --> 跟随 : "MODE FOLLOW"
    服务端实体 --> 采集 : "WORK_MINE / WORK_HAMMER"
    服务端实体 --> 战斗 : "WORK_ATTACK / FIGHT"
    服务端实体 --> 游荡 : "no target / wander"
    客户端幽灵 --> 游荡 : "ghostWanderCooldown 到期"
    跟随 --> 服务端实体
    客户端幽灵 --> 已断开 : "DISCONNECT removeGhost"
    服务端实体 --> 已移除 : "DISCONNECT 或 removeFor"
    已移除 --> [*]
```

**图表来源**  
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java:70-115](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L70-L115)
- [mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionServer.java:30-129](file://mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionServer.java#L30-L129)

### 服务端实体与 1.21.4 适配

当前实现运行在 `minecraft_version = ~1.21.4` 之上，并通过 `mappings loom.officialMojangMappings()` 使用官方映射；编译选项固定为 Java Release 21。与之相关的重要行为有两处：

1. **实体注册**：使用 `net.fabricmc.fabric.api.object.builder.v1.entity.FabricDefaultAttributeRegistry` 和 `net.minecraft.core.registries.Registries` 下的 `ResourceKey` 注册实体类型。这比早期 Fabric 直接操作 `BuiltInRegistries.ENTITY_TYPE` 更明确地表达注册位置。
2. **配方能力暂回退**：`craftForOwner` 不调用任何合成 API，只是通知所有者“这个版本的小七还不会合成，不过我可以帮你把材料收集好”。这说明配方 API 改写之后，此版本并未引入完整合成流程，而是以提示替代。若要测试自动合成，应当等待显式实现，不要把这条日志当作成功标志。

**分节来源**  
- [mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java:1176-1182](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L1176-L1182)
- [mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java:4-10](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java#L4-L10)
- [mod/companion-exp/build.gradle:28-40](file://mod/companion-exp/build.gradle#L28-L40)

### 跟随与锚点计算

跟随分支的锚点由客户端在 `onTick` 内按玩家偏航角计算并向后偏移约 2.0 格；服务端真实实体则由自身的 `navigateTo` + Pathfinder 移动。两者区别如下：

| 分支 | 依据 | 表现 |
|---|---|---|
| 单人世界 | `XiaoqiClient` 每 20 tick 调用 `ensureServerCompanion` | 真实 `PathfinderMob` 通过导航器移动，具备完整的粘滞与寻路判定 |
| 多人服务器 | `tickGhost` 维持 `ghostWanderTarget` | 只有简单的游荡逻辑，不参与原版碰撞与物理交换 |

关闭渲染或在延迟高的情况下，客户端幽灵可能出现视觉滞后；此时应以服务端真实实体的位置为准。

**分节来源**  
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java:180-260](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L180-L260)
- [mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java:1184-1220](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L1184-L1220)

### 命令处理与 AI 桥

| 指令关键词 | 本地处理 | 是否必须开启 AI 桥 |
|---|---|---|
| 跟随、跟着、跟上、follow | 切换到 `FOLLOW` | 否 |
| 停下、待命、stop、stay | 切换到 `STOP` | 否 |
| 过来、come | 立即移动到玩家附近 | 否 |
| 看我、look | 启动注视计数 | 否 |
| 其它文本 | 走启动器 AI 桥 | 是 |

如果 AI 桥未注入，其余指令只会提示无法连接。错误路径会输出请求失败警告，并在聊天中给出引导信息。

**分节来源**  
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java:117-200](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L117-L200)

### 渲染管线

```mermaid
classDiagram
    class GeoEntityRenderer {
        +extractRenderState(entity, state, partialTick)
        +getTextureLocation(state)
    }

    class XiaoqiRenderer {
        +shadowRadius = 0.5
        +XiaoqiRenderer(context)
        +addRenderLayer(XiaoqiMeshLayer)
    }

    class XiaoqiGeoModel {
        +MODEL
        +TEXTURE
        +ANIMATION
        +getModelResource(...)
        +getTextureResource(...)
        +getAnimationResource(...)
        +getRenderType(...)
    }

    class XiaoqiMeshLayer {
        +renderForBone(poseStack, entity, bone, ...)
        +meshData()
        +MESH_DATA
        +TEXTURES[]
    }

    class XiaoqiEntity {
        +mode() Mode
        +handleServerAction(action, target, count)
        +isOwnedBy(uuid)
    }

    GeoEntityRenderer <|-- XiaoqiRenderer
    XiaoqiRenderer --> XiaoqiGeoModel : "构造时传入"
    XiaoqiRenderer --> XiaoqiMeshLayer : "附加渲染层"
    XiaoqiGeoModel ..> XiaoqiEntity : "泛型 T"
    XiaoqiMeshLayer ..> XiaoqiEntity : "泛型 T"
```

**图表来源**  
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java:12-17](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L12-L17)
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiGeoModel.java:16-40](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiGeoModel.java#L16-L40)
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiMeshLayer.java:35-111](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiMeshLayer.java#L35-L111)

### 与正式版的差异

| 差异点 | 实验版 | 正式版 |
|---|---|---|
| Mod ID | `xiaoqi-companion`（Fabric 清单） | `aurora-companion` |
| Mod 内实体注册命名空间 | `mcne` | 由正式版维护 |
| 运行环境 | 清单声明 `client`，main 含服务端逻辑 | 更贴近可双端稳定运行 |
| 打包产物名 | `archives_base_name=xiaoqi-companion` | 由正式版构建脚本控制 |
| 实体存在方式 | 真实服务端实体 + 客户端幽灵回退 | 依正式版实现 |
| 稳定性 | 明确标注实验性质 | 对外发布目标 |
| API 契约 | 随开发演进，不承诺兼容 | 通常更稳定 |
| 适用场景 | 沙盒、版本验证、新功能探测 | 玩家正常使用 |

尽管两者构建风格接近——都是 Loom、`splitEnvironmentSourceSets`、`minecraft`、`fabric-api`、Java 21 ——但它们是两个独立 Mod。安装实验版不会影响正式版 Mod ID 的运行时组合；反之亦然。

**分节来源**  
- [mod/companion-exp/build.gradle:1-40](file://mod/companion-exp/build.gradle#L1-L40)
- [mod/companion-exp/gradle.properties:1-15](file://mod/companion-exp/gradle.properties#L1-L15)
- [mod/companion-exp/src/main/resources/fabric.mod.json:1-20](file://mod/companion-exp/src/main/resources/fabric.mod.json#L1-L20)
- [mod/companion/build.gradle:1-40](file://mod/companion/build.gradle#L1-L40)

## 依赖与装配耦合

### 依赖关系

| 依赖 | 用途 | 约束 |
|---|---|---|
| Fabric Loader | 游戏模组加载框架 | `>=0.16` |
| Minecraft | 目标游戏 | `~1.21.4` |
| Java | 编译和目标平台 | `>=21` |
| Fabric API | 事件、实体、渲染扩展点 | 任意匹配版本号 |
| GeckoLib 4 | 银铃 3D 模型与动画 | 已由 `include` 打包进 JiJ，无需玩家额外安装 |
| Gson | JSON 请求、响应与网格数据解析 | 来自 Fabric API / Mojang 库 |

编译选项固定为 Java Release 21，源码也统一使用 `sourcesCompatibility` / `targetCompatibility` 与 `options.release = 21` 确保一致性。

### 装配与开关方式

| 装配层次 | 现状 | 开关建议 |
|---|---|---|
| Fabric 清单 | `environment="client"` | 仅加载到客户端 |
| Mod ID | `xiaoqi-companion` | 可通过 Fabric 模列表禁用，无需改动代码 |
| 生成时机 | JOIN 世界时 | 单人世界由 `ensureServerCompanion` 持续保障；多人由 `tickGhost` 维持 |
| AI 功能 | `-Daurora.ai.port` 与 `-Daurora.ai.token` | 缺少任一项即退回本地指令 |
| 跟随行为 | 始终受 tick 驱动 | 可通过停止指令暂停跟随 |
| 渲染 | `XiaoqiRenderer` 绑定 `XiaoqiMod.XIAOQI` | 禁用 Mod 后不再加载渲染器 |

推荐做法：

- **调试 AI 桥**：保留实验 Mod，注入端口与 token。
- **只测试跟随**：不注入 AI 桥，仅用 `#ai` 本地指令。
- **准备上线正式版**：关闭并删除实验 Mod，避免额外实体、GeckoLib 与 HTTP 重试开销。
- **多版本验证**：保留该 Mod，但不要与正式版一起作为生产包的一部分混发，除非确认 Mod ID、实体注册名与资产路径不会冲突。

### 升级迁移注意事项

| 风险 | 说明 | 建议 |
|---|---|---|
| Mod ID 变更 | `xiaoqi-companion` 与 `mcne:xiaoqi` 是实验版契约 | 升级前先备份世界存档；不要把实验版当作永久 Mod ID 迁移 |
| 纹理与模型依赖 | 渲染需要 geo、texture、animation、mesh 四份资源 | 升级资源时要同时检查是否存在同名资源 |
| JVM 参数键 | 当前代码读取 `aurora.ai.*` 而非 `mcne.ai.*` | 升级到新的启动器传参方式 |
| 聊天前缀 | `#ai` 是当前约定 | 升级后先验证指令能被拦截 |
| 网络协议 | 请求带 `player` / `singleplayer`，响应含 `reply` / `action` | 不要将此 API 视为稳定 SDK；升级后端后应先做回归 |
| 客户端追踪 | 跟踪半径 10 | 远距离可能提前卸载；如需稳定观察可适当调整注册设置 |
| 合成能力 | 当前以提示替代 | 不要把它当作可用特性；待显式实现后再编写上游消费代码 |
| 同步框架 | 只包含四个 `SynchedEntityData` 值 | 不要依赖未实现的持久化字段 |

**分节来源**  
- [mod/companion-exp/gradle.properties:1-15](file://mod/companion-exp/gradle.properties#L1-L15)
- [mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java:20-37](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java#L20-L37)
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java:60-115](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L60-L115)
- [mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java:1176-1182](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L1176-L1182)

## 性能考量

实验版会增加三类成本：

1. **服务端或客户端实体实例**：`XiaoqiEntity` 是 `PathfinderMob`，拥有寻路、碰撞、天气与动画状态机，即使处于待命也会参与 per-tick 更新。
2. **GeckoLib 渲染**：每个实体每 tick 都要查询骨骼、动画控制器与网格数据；虽然目前只有一个实体，但仍属于非空闲渲染路径。
3. **AI 桥请求**：长于普通聊天，可能达数十秒。请求失败会写日志；短时间内重复提问会被缓冲区保护屏蔽。

其他注意点：

- 关注计数使用固定 `lookTicks` 计数器，不会无限期增加开销。
- 本体没有原版 AI 目标树的全部节点，比完整生物轻量得多，但仍不属于 idle 对象。
- 网格数据 `mesh/silver_bell_mesh.json` 会在第一次 `meshData()` 时被反序列化并缓存；JSON 缺失或损坏会记一条 `warn`，不会反复抛异常。
- 长时间挂机、低配设备或多账号并行运行场景下，建议在不需要时禁用该 Mod，或至少在调试结束后退出实验版本。

[本节为通用性能指导，不涉及特定代码片段]

## 常见问题排查

| 现象 | 可能原因 | 处理方法 |
|---|---|---|
| 聊天只出现本地提示 | 未注入 `aurora.ai.port` 或 `aurora.ai.token` | 在启动器参数中添加两个属性 |
| `/chat` 报错联系不上 AI | 启动器服务未监听或 token 错误 | 检查本地服务状态、端口和密钥配置 |
| 七小不移动 | 仍在待命模式或未生效 | 重新发送 `#ai 跟随`，确保世界已加入 |
| 七小瞬移 | 使用了 `#ai 过来` | 该指令会直接重置位置 |
| 一直不看向玩家 | `lookTicks` 已归零 | 再次执行 `#ai 看我` |
| 模型颜色或细节异常 | 缺少 geo / texture / mesh 资源 | 恢复对应资源，或改用其他稳定路径 |
| 网格元素不显示 | `mesh/silver_bell_mesh.json` 缺失或损坏 | 查看日志中的 `小七网格数据缺失` / `读取失败` 提示 |
| 断线后仍残留 | 实体未在断开事件中清理 | 确认 `DISCONNECT` 事件仍有效，必要时重启游戏 |
| 与其他 Mod 冲突 | 实验 Mod 与正式版共存 | 分别测试，生产环境只保留一个 |
| 想自动合成但未触发 | 当前 `craftForOwner` 只返回提示 | 等待显式实现；先把材料收集好 |
| 服务端实体丢失 | 服务端未加载本模组 | 多人服务器需安装该 Mod，否则退回幽灵 |

```mermaid
flowchart TD
    Problem["问题发生"] --> Type{"是哪一类问题"}
    Type -->|无 AI 桥| CheckParam["检查 aurora.ai.port / aurora.ai.token"]
    Type -->|指令无效| CheckMode["检查跟随 / 待命 / 注视状态"]
    Type -->|渲染异常| CheckSkin["检查 geo / texture / mesh / animation 资源"]
    Type -->|网络失败| CheckBridge["检查本地服务与 Bearer token"]
    Type -->|合成未生效| CheckCraft["确认 craftForOwner 仅返回提示"]
    CheckParam --> Retry["重试 / 重新启动实例"]
    CheckMode --> TryCommand["发送对应指令"]
    CheckSkin --> Replace["替换或恢复资源"]
    CheckBridge --> Verify["验证 Rust 服务可用性"]
    CheckCraft --> WaitImpl["等待显式合成实现"]
    Retry --> Solved["问题解决"]
    TryCommand --> Solved
    Replace --> Solved
    Verify --> Solved
    WaitImpl --> Solved
```

[该图为概念性诊断流程，不对应单一源文件结构]

## 结论与部署建议

实验版 `mod/companion-exp` 的核心价值在于**隔离风险**：

- 它具有独立的 Fabric Mod ID `xiaoqi-companion`、实体标识 `mcne:xiaoqi` 和 `archives_base_name=xiaoqi-companion`。
- 它把 AI 能力包装在客户端钩子、本地 HTTP 请求、`CompanionServer` 服务端管理与 `#ai` 指令后面。
- 它既能在单人世界生成真正服务端实体，也能在多人世界回退为本地幽灵。
- 它的渲染基于 GeckoLib 骨骼模型，而不是简化的 `PlayerModel`。
- 它对配方能力暂持保守态度：当前只提供“收集材料”的回退提示，不进行实际合成。

**为什么走实验路径而不是直接并入正式版？**

因为当前实体验证涉及多个尚未稳定的环节：聊天指令语义、Rust AI 桥接口、本地皮肤与网格资源、客户端专属与真实服务端双路径实体生命周期、GeckoLib 网格层兼容性、以及与新版 Minecraft 1.21.4 的适配细节。此外，配方 API 重写后合成功能仍以提示替代。把这些放进正式版会增加发布面、破坏稳定性边界，并要求上游保证跨版本网络与实体协议不变。实验 Mod 允许在不改主线发布物的前提下快速试错、单独发布快照、以及在失败时一键删除。

**部署决策建议**

| 场景 | 建议 |
|---|---|
| 验证新版本 Minecraft 适配 | 启用实验 Mod，配合最小必要资源与 `aurora.ai.*` 参数注入 |
| 内测 AI 对话 | 启用实验 Mod，并确保本地 AI 桥正常 |
| 生产服务器 | 不建议启用；如要测试请明确区分构建变体 |
| 生产客户端 | 仅在确需 AI 演示时启用，并准备禁用方案 |
| 日常稳定游玩 | 建议使用正式版；关闭并移除实验 Mod |
| 持续集成与版本快照 | 可将实验 Mod 用于灰度测试，但不要发布为最终制品 |

最后一条关键原则：**不要把 `#ai`、`/chat`、`mcne:xiaoqi`、GeckoLib 资源路径或当前 `SynchedEntityData` 集合当作长期兼容 API。** 它们是实验阶段的临时契约。若后续要迁移到正式版，应在首次稳定后建立变更日志，并对 Mod ID、实体注册位置、Geo 模型与纹理路径、聊天命令关键字、AI 桥协议及合成行为逐一记录。

[本节总结整体发现，不直接分析单一代码文件]