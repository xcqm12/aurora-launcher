# 实验版 XiaoqiEntity 实体与渲染（Fabric 1.21.4）

<cite>
**本文档引用的文件**
- [XiaoqiMod.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java)
- [XiaoqiEntity.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java)
- [XiaoqiClient.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java)
- [XiaoqiRenderer.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java)
- [XiaoqiGeoModel.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiGeoModel.java)
- [XiaoqiMeshLayer.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiMeshLayer.java)
- [CompanionBot.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/CompanionBot.java)
- [build.gradle](file://mod/companion-exp/build.gradle)
- [fabric.mod.json](file://mod/companion-exp/src/main/resources/fabric.mod.json)
- [ai.rs](file://src-tauri/src/ai.rs)
</cite>

## 目录

1. [简介](#简介)
2. [项目结构](#项目结构)
3. [实体与注册](#实体与注册)
4. [客户端逻辑与动作分发](#客户端逻辑与动作分发)
5. [银铃模型渲染与 1.21.4 适配](#银铃模型渲染与-1214-适配)
6. [CompanionBot 的 1.21.4 合成路径](#companionbot-的-1214-合成路径)
7. [构建与安装](#构建与安装)

## 简介

`mod/companion-exp`（mod id `mcne`，产物名 `xiaoqi-companion-1.0.1.jar`）是 AI 伙伴在 Fabric 1.21.4 上的实验版。早期版本使用玩家 Slim 皮肤模型与简单跟随；当前版本已同步银铃（GLM 狐娘）GeckoLib 模型、动画与完整 `CompanionBot` 自动执行逻辑，并由启动器 `COMPANION_PACKAGES` 的 `Fabric 1.21.4` 专用条目自动安装。

## 项目结构

```
mod/companion-exp
├── build.gradle / gradle.properties     # MC 1.21.4 + Fabric API 0.119.4 + GeckoLib 4.8.4 (JiJ)
└── src
    ├── main/java/me/aurora/companionexp
    │   ├── XiaoqiMod.java               # 注册 mcne:xiaoqi 与属性
    │   └── XiaoqiEntity.java            # GeoEntity 实体
    ├── main/resources
    │   ├── fabric.mod.json              # main + client 入口、geckolib 依赖
    │   └── assets/mcne/{geo,mesh,animations,textures/entity}
    └── client/java/me/aurora/companionexp
        ├── XiaoqiClient.java
        ├── CompanionBot.java
        ├── XiaoqiRenderer.java          # GeckoLib 渲染器
        ├── XiaoqiGeoModel.java
        └── XiaoqiMeshLayer.java
```

## 实体与注册

`XiaoqiMod`：

- `MOD_ID = "mcne"`，`XIAOQI_ID = mcne:xiaoqi`；
- 通过 `EntityType.Builder.<XiaoqiEntity>of(XiaoqiEntity::new, MobCategory.MISC).sized(0.6f, 1.85f).clientTrackingRange(10).build(ResourceKey.create(Registries.ENTITY_TYPE, XIAOQI_ID))` 注册（1.21.4 使用 `ResourceKey` 重载）；
- `onInitialize()` 中 `FabricDefaultAttributeRegistry.register(XIAOQI, XiaoqiEntity.createAttributes())`。

`XiaoqiEntity` 与另外两版同构：

- `extends Mob implements GeoEntity`，构造时 `setNoGravity(true)` / `setSilent(true)` / `setInvulnerable(true)` / `setPersistenceRequired()`；
- `defineSynchedData(SynchedEntityData.Builder)` 必须调用 `super`（1.21.4 使用 Builder）；
- `clientTick(Vec3 lookTarget)` 处理锚点趋近（每 tick ≤ 0.45 格）、朝向、跑步标记与工作计时；`getTick(Object)` 返回 `animTicks`；
- GeckoLib 控制器：`movement`（`idle_whale` / `walk` / `run`）与 `work`（`mine` / `hammer` / `water`）。

## 客户端逻辑与动作分发

`XiaoqiClient implements ClientModInitializer`：

- 注册渲染器：`EntityRendererRegistry.register(XiaoqiMod.XIAOQI, XiaoqiRenderer::new)`。
- 读取系统属性 `mcne.ai.port/token/player`，缺失时回退 `aurora.ai.*`；端口或令牌缺失时 `bridge = false`，但仍注册事件以支持本地 `#ai 跟随/停下/过来/看我`。
- 事件：
  - `ClientPlayConnectionEvents.JOIN / DISCONNECT`：初始化/清理并调用 `/hello`（仅 `bridge` 时）；
  - `ClientTickEvents.END_CLIENT_TICK`：生成并驱动实体、调用 `CompanionBot.tick(client)`；
  - `ClientSendMessageEvents.ALLOW_CHAT`：拦截 `#ai` 消息，本地规则优先，其余转 `/chat`。
- 实体生成：`XiaoqiMod.XIAOQI.create(level, EntitySpawnReason.COMMAND)`，`setId(95270001)`，命名为 `§d小七`，`level.addEntity(entity)`；与 1.21.1/Forge 的单机限制不同，实验版在任何世界都会尝试生成客户端幽灵实体。
- 跟随锚点：玩家朝向的 `back = (-sin(yaw), 0, cos(yaw)) × -2.2`、`right = (cos(yaw), 0, sin(yaw)) × 0.9`；每 tick 设置 `setRunning(player.isSprinting())` 并调用 `clientTick(lookTicks > 0 ? player.getEyePosition() : null)`。
- `/chat` 响应解析 `reply / action / target / count`，在 `client.execute` 中显示回复并交给 `CompanionBot.handleAction`。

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

## CompanionBot 的 1.21.4 合成路径

1.21.4 移除了按 `RecipeHolder` 的客户端摆放接口，`MultiPlayerGameMode.handlePlaceRecipe` 改为 `(int containerId, RecipeDisplayId, boolean)`。因此 `findCraftDisplay(player, item)` 从客户端配方书查找：

- 遍历 `player.getRecipeBook().getCollections()` 的 `RecipeCollection`，再遍历 `getRecipes()` 得到 `RecipeDisplayEntry`；
- 取 `entry.display()`：
  - `ShapedCraftingRecipeDisplay`：要求 `width() <= 2 && height() <= 2`，结果取 `result()`；
  - `ShapelessCraftingRecipeDisplay`：要求 `ingredients().size() <= 4`，结果取 `result()`；
- 结果 `SlotDisplay` 为 `SlotDisplay.ItemSlotDisplay` 且 `item().value() == 目标物品` 时返回 `entry.id()`（`RecipeDisplayId`）。

执行流程：`handlePlaceRecipe(containerId, displayId, false)` → 等待 5 tick → 读取 `InventoryMenu.RESULT_SLOT` → `handleInventoryMouseClick(containerId, 0, 0, ClickType.QUICK_MOVE, player)` → 等待 4 tick 后继续下一轮，直到达到数量。

其余动作（collect / fight / auto / follow / stop / come / look）的直接逐 tick 逻辑与 1.21.1 版一致：按键移动、`startDestroyBlock/continueDestroyBlock`、`attack`、`lookAtPoint`、900 tick 超时与卡死跳跃。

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

- 产物 `build/libs/xiaoqi-companion-1.0.1.jar`；jar 内 `META-INF/jars/geckolib-fabric-1.21.4-4.8.4.jar` 作为 JiJ 随包分发。
- Release v0.7.4.6 已上传该文件并以 SHA-256 `d5088072…0e435cc` 记录在 `COMPANION_PACKAGES` 的 `Fabric 1.21.4` 条目中；由于 1.21.4 同时以 `1.21` 开头，安装匹配时必须先命中该专用条目。
