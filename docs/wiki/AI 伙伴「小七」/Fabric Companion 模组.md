# Fabric 版 Aurora Companion 模组技术文档（1.21.1）


**本文档引用的文件**

- [AuroraCompanionMod.java](../../mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java)
- [AuroraCompanionClient.java](../../mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java)
- [XiaoqiEntity.java](../../mod/companion/src/main/java/me/aurora/companion/XiaoqiEntity.java)
- [CompanionServer.java](../../mod/companion/src/main/java/me/aurora/companion/CompanionServer.java)
- [XiaoqiGeoModel.java](../../mod/companion/src/client/java/me/aurora/companion/XiaoqiGeoModel.java)
- [XiaoqiGeoRenderer.java](../../mod/companion/src/client/java/me/aurora/companion/XiaoqiGeoRenderer.java)
- [XiaoqiMeshLayer.java](../../mod/companion/src/client/java/me/aurora/companion/XiaoqiMeshLayer.java)
- [fabric.mod.json](../../mod/companion/src/main/resources/fabric.mod.json)
- [build.gradle](../../mod/companion/build.gradle)
- [gradle.properties](../../mod/companion/gradle.properties)
- [ai.rs](../../src-tauri/src/ai.rs)



## 目录

1. [简介](#简介)
2. [项目结构](#项目结构)
3. [入口与实体注册](#入口与实体注册)
4. [客户端初始化与事件](#客户端初始化与事件)
5. [银铃模型渲染](#银铃模型渲染)
6. [实体行为与动画](#实体行为与动画)
7. [服务端实体与服务端 AI](#服务端实体与服务端-ai)
8. [构建、依赖与发布](#构建依赖与发布)

## 简介

`mod/companion`（mod id `aurora-companion`）是 Aurora Companion 的 Fabric 1.21.1 版本，运行于客户端（`environment: client`）。主要职责：

- 单人世界生成服务端真实实体小七，外观为银铃（GLM 狐娘）GeckoLib 3D 模型；
- 监听 `#ai` 聊天、生命/维度/系统消息，经本地回环服务与启动器通信；
- 接收 `/chat` 返回的 `action / target / count`，转发给集成服务端小七实体执行跟随/探索/收集/拾取/战斗/合成/传送；多人无服务端模组时退化为本地幽灵。

## 项目结构

```
mod/companion
├── build.gradle                     # Loom + Fabric API + GeckoLib modImplementation/include
├── gradle.properties                # minecraft_version=1.21.1, geckolib_version=4.8.4
└── src
    ├── main/java/me/aurora/companion
    │   ├── AuroraCompanionMod.java  # 注册实体类型与属性
    │   ├── CompanionServer.java     # 服务端生成/迁移/动作分发/退出交付
    │   └── XiaoqiEntity.java        # PathfinderMob + GeoEntity 服务端 AI
    ├── main/resources
    │   ├── fabric.mod.json          # main + client 入口、geckolib 依赖
    │   └── assets/aurora-companion/ # icon、geo、animations、textures
    └── client/java/me/aurora/companion
        ├── AuroraCompanionClient.java
        ├── XiaoqiGeoModel.java
        ├── XiaoqiGeoRenderer.java
        └── XiaoqiMeshLayer.java
```

## 入口与实体注册

`AuroraCompanionMod implements ModInitializer`：

- 定义 `MOD_ID = "aurora-companion"`、`XIAOQI_ID = aurora-companion:xiaoqi`。
- 通过 `Registry.register(BuiltInRegistries.ENTITY_TYPE, ...)` 注册 `EntityType<XiaoqiEntity>`：尺寸 `0.6 × 1.85`，`MobCategory.MISC`，`clientTrackingRange(10)`；1.21.1 的 `EntityType.Builder.build` 接收字符串 `"aurora-companion:xiaoqi"`。
- 在 `onInitialize()` 中调用 `FabricDefaultAttributeRegistry.register(XIAOQI, XiaoqiEntity.createAttributes())`。
- `fabric.mod.json` 同时声明 `main` 与 `client` 入口（早期版本缺少 `main` 入口会导致实体类型未注册），并声明 `geckolib >= 4.8.4`。

## 客户端初始化与事件

`AuroraCompanionClient implements ClientModInitializer`：

1. 注册渲染器：`EntityRendererRegistry.register(AuroraCompanionMod.XIAOQI, XiaoqiGeoRenderer::new)`（无论是否注入 AI 参数都会注册）。
2. 读取系统属性 `aurora.ai.port`、`aurora.ai.token`、`aurora.ai.player`。缺少端口或令牌时打印日志并直接返回，不注册后续事件。
3. 事件订阅：
   - `ClientPlayConnectionEvents.JOIN`：标记 `inWorld`，调用 `/hello`，把 `greeting` 显示在聊天栏。
   - `ClientPlayConnectionEvents.DISCONNECT`：清理状态、丢弃多人幽灵实体、清空观察缓冲。
   - `ClientTickEvents.END_CLIENT_TICK`：执行 `onTick`（观察统计；单人每 20 tick 通过 `Minecraft.getSingleplayerServer()` 调用 `CompanionServer.ensureCompanion`；多人维护本地幽灵；每 400 tick 上报一次 `/observe`）。
   - `ClientSendMessageEvents.ALLOW_CHAT`：拦截 `#ai` 消息并调用 `ask()`；普通消息记入事件缓冲。
   - `ClientReceiveMessageEvents.GAME`：截断到 120 字符后记入系统消息缓冲。

动作分发与多人回退：

- 单人世界：`dispatchAction` 通过集成服务端 `CompanionServer.handleAction(player, action, target, count)` 直接驱动服务端小七实体；玩家输入与客户端状态不被改写。
- 多人服务器（无服务端模组）：`tickGhost` 维护本地幽灵实体（id `95270001`），只响应 `follow/stop/come/explore` 并做简单跟随/闲逛，不进行采集/挖掘/战斗。
- `#ai` 响应的 `action` 在 `runOnClient` 中执行：显示回复并把 `action/target/count` 交给 `dispatchAction`。

## 银铃模型渲染

- `XiaoqiGeoModel extends GeoModel<XiaoqiEntity>`：在 1.21.1 GeckoLib 中覆写单参 `getModelResource` / `getTextureResource` / `getAnimationResource` 与 `getRenderType`，资源全部位于 `aurora-companion:` 命名空间：
  - `geo/silver_bell.geo.json`
  - `textures/entity/silver_bell.png`
  - `animations/silver_bell.animation.json`
- `XiaoqiGeoRenderer extends GeoEntityRenderer<XiaoqiEntity>`：构造时传入 `XiaoqiGeoModel`，`shadowRadius = 0.5F`，并 `addRenderLayer(new XiaoqiMeshLayer(this))`。
- `XiaoqiMeshLayer extends GeoRenderLayer<XiaoqiEntity>`：首次使用时从资源管理器读取 `mesh/silver_bell_mesh.json` 并缓存（不能放 `geo/`，GeckoLib 会把该目录全部 JSON 当骨骼模型解析）；在 `renderForBone` 中按 `GeoBone.getName()` 取四边形数组，按贴图索引选择 `silver_bell.png` / `silver_bell_mesh.png`，使用 1.21 的 `VertexConsumer.addVertex(pose, x, y, z).setColor(...).setUv(...).setOverlay(...).setLight(...).setNormal(pose, nx, ny, nz)` 绘制。

## 实体行为与动画

`XiaoqiEntity extends PathfinderMob implements GeoEntity`：

- 服务端 AI 在 `customServerAiStep()` 中运行（`FOLLOW / STOP / EXPLORE / COLLECT / PICKUP / FIGHT`），寻路/挖掘/拾取/交付/战斗均只作用于小七实体自己；同步 `DATA_MODE / DATA_WORK / DATA_MOVING / DATA_RUNNING` 给客户端渲染。
- 随身 27 格物品栏用 `ContainerHelper` 存取；靠近玩家 3.2 格自动交付，退出/换维度由 `CompanionServer` 迁移与交还。
- 多人回退幽灵使用 `markGhost()`、`setAnchor(Vec3)`、`setLookingAtPlayer`、`clientTick()`；`getTick(Object)` 在幽灵模式使用 `animTicks`。
- 控制器：`movement`（4 tick 过渡）与 `work`（3 tick 过渡），工作状态常量 `WORK_NONE/MINE/HAMMER/WATER/ATTACK`。

## 服务端实体与服务端 AI

- 旧客户端 `CompanionBot` 已删除，改由 `CompanionServer` + `XiaoqiEntity` 运行服务端状态机（与 Forge 版同源，1.21.1 API 适配：`defineSynchedData(Builder)`、`getEntityData()`、`BuiltInRegistries`、`RecipeHolder`、`levelEvent(null, ...)`）。
- 模式：`FOLLOW / STOP / EXPLORE / COLLECT / PICKUP / FIGHT`；跟随距离 > 16 格自动传送，`come` 立即传送并交付随身物品，`explore` 在附近选点闲逛并顺手拾取，`collect` 按 BlockTags 找方块→寻路→`destroyBlockProgress` 裂纹计时→`destroyBlock`→拾取入随身栏→达标后回玩家身边交付，`pickup` 收集附近掉落物，`fight` 近战攻击 16 格内怪物。
- 合成（1.21.1）：服务端遍历 `RecipeManager.getRecipes()` 过滤 `CraftingRecipe`，匹配 2×2 配方并消耗玩家背包材料后直接给出产物。
- 方块匹配：BlockTags（`LOGS`、`BASE_STONE_OVERWORLD`、各类矿石、`DIRT`、`SAND`）+ 路径回退；跳过 `getDestroySpeed < 0` 的不可破坏方块。
- 多人无服务端模组时客户端幽灵回退只支持跟随/待命/探索/传送。

## 构建、依赖与发布

- `build.gradle` 添加 GeckoLib maven（`https://dl.cloudsmith.io/public/geckolib3/geckolib/maven/`），依赖：
  - `modImplementation "software.bernie.geckolib:geckolib-fabric-1.21.1:${geckolib_version}"`
  - `include "software.bernie.geckolib:geckolib-fabric-1.21.1:${geckolib_version}"`，将已为 intermediary 的 GeckoLib jar 以 JiJ 形式打入 `META-INF/jars/`，玩家无需另装。
- Gradle 9.8.2 + Loom 1.19.7 要求 JVM ≥ 25，构建命令：

```bash
cd mod/companion
JAVA_HOME='C:\Program Files\Java\jdk-25' ./gradlew build
```

- 产物 `build/libs/aurora-companion-1.0.2.jar`（约 1.0 MiB，内置 GeckoLib 653 KB；SHA-256 `a841734b003be9b9d5e3208bc37a890bedcc4fa10131fc357b4a54bcb14c7302`，随 v0.7.4.7 发布）。
