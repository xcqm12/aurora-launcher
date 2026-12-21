# 实验版 XiaoqiEntity 实体与渲染（Fabric 1.21.4）


**本文档引用的文件**

- [XiaoqiMod.java](../../mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java)
- [XiaoqiEntity.java](../../mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java)
- [XiaoqiClient.java](../../mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java)
- [XiaoqiRenderer.java](../../mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java)
- [XiaoqiGeoModel.java](../../mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiGeoModel.java)
- [XiaoqiMeshLayer.java](../../mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiMeshLayer.java)
- [CompanionServer.java](../../mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionServer.java)
- [build.gradle](../../mod/companion-exp/build.gradle)
- [fabric.mod.json](../../mod/companion-exp/src/main/resources/fabric.mod.json)
- [ai.rs](../../src-tauri/src/ai.rs)



## 目录

1. [简介](#简介)
2. [项目结构](#项目结构)
3. [实体与注册](#实体与注册)
4. [客户端逻辑与动作分发](#客户端逻辑与动作分发)
5. [银铃模型渲染与 1.21.4 适配](#银铃模型渲染与-1214-适配)
6. [服务端实体与 1.21.4 适配](#服务端实体与-1214-适配)
7. [构建与安装](#构建与安装)

## 简介

`mod/companion-exp`（mod id `mcne`，产物名 `xiaoqi-companion-1.0.2.jar`）是 AI 伙伴在 Fabric 1.21.4 上的实验版。当前版本已与 1.21.1/Forge 同步：银铃（GLM 狐娘）GeckoLib 模型与动画、由服务端 `CompanionServer` + `XiaoqiEntity` 驱动的独立实体 AI（跟随/待命/探索/收集/拾取/战斗），多人无服务端模组时退化为本地幽灵；1.21.4 配方 API 重写，随身合成暂以提示替代。

## 项目结构

```
mod/companion-exp
├── build.gradle / gradle.properties     # MC 1.21.4 + Fabric API 0.119.4 + GeckoLib 4.8.4 (JiJ)
└── src
    ├── main/java/me/aurora/companionexp
    │   ├── XiaoqiMod.java               # 注册 mcne:xiaoqi 与属性
    │   ├── CompanionServer.java         # 服务端生成/迁移/动作分发/退出交付
    │   └── XiaoqiEntity.java            # PathfinderMob + GeoEntity 服务端 AI
    ├── main/resources
    │   ├── fabric.mod.json              # main + client 入口、geckolib 依赖
    │   └── assets/mcne/{geo,mesh,animations,textures/entity}
    └── client/java/me/aurora/companionexp
        ├── XiaoqiClient.java
        ├── XiaoqiRenderer.java          # GeckoLib 渲染器
        ├── XiaoqiGeoModel.java
        └── XiaoqiMeshLayer.java
```

## 实体与注册

`XiaoqiMod`：

- `MOD_ID = "mcne"`，`XIAOQI_ID = mcne:xiaoqi`；
- 通过 `EntityType.Builder.<XiaoqiEntity>of(XiaoqiEntity::new, MobCategory.MISC).sized(0.6f, 1.85f).clientTrackingRange(10).build(ResourceKey.create(Registries.ENTITY_TYPE, XIAOQI_ID))` 注册（1.21.4 使用 `ResourceKey` 重载）；
- `onInitialize()` 中 `FabricDefaultAttributeRegistry.register(XIAOQI, XiaoqiEntity.createAttributes())`。

`XiaoqiEntity extends PathfinderMob implements GeoEntity`，与另外两版同构：

- 1.21.4 覆写 `customServerAiStep(ServerLevel serverLevel)` 运行服务端状态机（`FOLLOW/STOP/EXPLORE/COLLECT/PICKUP/FIGHT`），`hurt` 返回 `void`；`defineSynchedData(SynchedEntityData.Builder)` 必须调用 `super`；
- 跟随/探索/收集/拾取/战斗/动作分发逻辑与 1.21.1 版同源；多人回退幽灵使用 `clientTick()` 与 `getTick(Object)`；
- GeckoLib 控制器：`movement`（`idle_whale` / `walk` / `run`）与 `work`（`mine` / `hammer` / `water`）。

## 客户端逻辑与动作分发

`XiaoqiClient implements ClientModInitializer`：

- 注册渲染器：`EntityRendererRegistry.register(XiaoqiMod.XIAOQI, XiaoqiRenderer::new)`。
- 读取系统属性 `mcne.ai.port/token/player`，缺失时回退 `aurora.ai.*`；端口或令牌缺失时 `bridge = false`，但仍注册事件以支持本地 `#ai 跟随/停下/过来/看我`。
- 事件：
  - `ClientPlayConnectionEvents.JOIN / DISCONNECT`：初始化/清理并调用 `/hello`（仅 `bridge` 时）；
  - `ClientTickEvents.END_CLIENT_TICK`：单人每 20 tick 通过集成服务端 `CompanionServer.ensureCompanion` 维护服务端实体；多人维护本地幽灵；
  - `ClientSendMessageEvents.ALLOW_CHAT`：拦截 `#ai` 消息，本地规则优先，其余转 `/chat`。
- 单人：`dispatchAction` 通过 `CompanionServer.handleAction` 把动作直接交给服务端小七实体；多人：客户端幽灵（`XiaoqiMod.XIAOQI.create(level, EntitySpawnReason.COMMAND)`、id `95270001`）只响应跟随/待命/探索/传送。
- `/chat` 响应解析 `reply / action / target / count`，在 `client.execute` 中显示回复并交给 `dispatchAction`。

## 银铃模型渲染与 1.21.4 适配

资源位于 `assets/mcne/`：`geo/silver_bell.geo.json`、`mesh/silver_bell_mesh.json`、`animations/silver_bell.animation.json`、`textures/entity/silver_bell.png`、`textures/entity/silver_bell_mesh.png`。

与 1.21.1 版 GeckoLib 4.8.4 的 API 差异：

| 项目 | 1.21.1（`mod/companion`） | 1.21.4（`mod/companion-exp`） |
| --- | --- | --- |
| `GeoModel` 资源方法 | 单参 `getModelResource(T)` / `getTextureResource(T)` | 双参 `getModelResource(T, GeoRenderer<T>)` / `getTextureResource(T, GeoRenderer<T>)` |
| `GeoRenderLayer.renderForBone` | 末尾 `(float, int, int)` | 末尾 `(float, int, int, int renderColor)` |
| `XiaoqiRenderer` 基类 | `GeoEntityRenderer<T>`（旧渲染管线） | `GeoEntityRenderer<T>`（1.21.4 渲染状态管线，仍由 GeckoLib 封装） |
| 顶点写入 | `addVertex(pose, x, y, z).setColor(...).setUv(...).setOverlay(...).setLight(...).setNormal(pose, nx, ny, nz)` | 同左（1.21.4 `VertexConsumer` API 相同） |
| 物品获取 | `BuiltInRegistries.ITEM.get(id)` 返回 `Item` | 返回 `Optional<Holder.Reference<Item>>`，需 `.map(Holder.Reference::value)` |
| `Direction.getNearest` | 支持 `(double, double, double)` | 仅 `(int, int, int, Direction)` 与 `(Vec3i, Direction)`，需放大后取整 |
| 实体创建 | `EntityType.create(Level)` | `EntityType.create(Level, EntitySpawnReason)` |

`XiaoqiMeshLayer` 与 1.21.1 版相同地读取 `mesh/silver_bell_mesh.json`（不能放 `geo/`，GeckoLib 会把 `geo/*.json` 全部当骨骼模型解析），按骨骼名绘制四边形并使用双贴图；1.21.4 多出的 `renderColor` 参数当前被忽略，统一使用不透明白色顶点色。

## 服务端实体与 1.21.4 适配

- 服务端 AI 与 1.21.1/Forge 同构（跟随/探索/收集/拾取/战斗/`come` 传送/随身物品交付）；1.21.4 差异：`customServerAiStep(ServerLevel)`、`hurt` 返回 `void`、`BuiltInRegistries.ITEM.get(key)` 返回 `Optional<Holder.Reference<Item>>`、`EntityType.create(level, EntitySpawnReason.COMMAND)`。
- 1.21.4 配方系统重写（`RecipeManager` 不再挂在 `Level`，`CraftingRecipe` 结果/材料接口变更），因此 `craftForOwner` 当前只提示「这个版本的小七还不会合成，不过我可以帮你把材料收集好」，其余动作不受影响。
- 旧客户端 `CompanionBot`（配方书 `RecipeDisplayId` 摆放路径）已删除。

## 构建与安装

- `build.gradle` 添加 GeckoLib maven，并写入：

```groovy
modImplementation "software.bernie.geckolib:geckolib-fabric-1.21.4:${project.geckolib_version}"
include "software.bernie.geckolib:geckolib-fabric-1.21.4:${project.geckolib_version}"
```

- Loom 1.19.7 需要 JDK 25：

```bash
cd mod/companion-exp
JAVA_HOME='C:\Program Files\Java\jdk-25' ./gradlew build
```

- 产物 `build/libs/xiaoqi-companion-1.0.2.jar`（SHA-256 `a3e6c6d8998c335a05ea37b1d56dfd663e9d495bb1ba3da7ff6570030a6dc660`，随 v0.7.4.7 发布）；jar 内 `META-INF/jars/geckolib-fabric-1.21.4-4.8.4.jar` 作为 JiJ 随包分发。
- 由于 1.21.4 同时以 `1.21` 开头，安装匹配时必须先命中该专用条目。
