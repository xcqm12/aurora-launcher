# Fabric 版 Aurora Companion 模组技术文档（1.21.1）

<cite>
**本文档引用的文件**
- [AuroraCompanionMod.java](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java)
- [AuroraCompanionClient.java](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java)
- [XiaoqiEntity.java](file://mod/companion/src/main/java/me/aurora/companion/XiaoqiEntity.java)
- [CompanionBot.java](file://mod/companion/src/client/java/me/aurora/companion/CompanionBot.java)
- [XiaoqiGeoModel.java](file://mod/companion/src/client/java/me/aurora/companion/XiaoqiGeoModel.java)
- [XiaoqiGeoRenderer.java](file://mod/companion/src/client/java/me/aurora/companion/XiaoqiGeoRenderer.java)
- [XiaoqiMeshLayer.java](file://mod/companion/src/client/java/me/aurora/companion/XiaoqiMeshLayer.java)
- [fabric.mod.json](file://mod/companion/src/main/resources/fabric.mod.json)
- [build.gradle](file://mod/companion/build.gradle)
- [gradle.properties](file://mod/companion/gradle.properties)
- [ai.rs](file://src-tauri/src/ai.rs)
</cite>

## 目录

1. [简介](#简介)
2. [项目结构](#项目结构)
3. [入口与实体注册](#入口与实体注册)
4. [客户端初始化与事件](#客户端初始化与事件)
5. [银铃模型渲染](#银铃模型渲染)
6. [实体行为与动画](#实体行为与动画)
7. [自动执行 CompanionBot](#自动执行-companionbot)
8. [构建、依赖与发布](#构建依赖与发布)

## 简介

`mod/companion`（mod id `aurora-companion`）是 Aurora Companion 的 Fabric 1.21.1 版本，运行于客户端（`environment: client`）。主要职责：

- 单人世界生成客户端幽灵实体小七，外观为银铃（GLM 狐娘）GeckoLib 3D 模型；
- 监听 `#ai` 聊天、生命/维度/系统消息，经本地回环服务与启动器通信；
- 接收 `/chat` 返回的 `action / target / count`，通过 `CompanionBot` 真实执行收集材料、打怪、合成与自主游玩。

## 项目结构

```
mod/companion
├── build.gradle                     # Loom + Fabric API + GeckoLib modImplementation/include
├── gradle.properties                # minecraft_version=1.21.1, geckolib_version=4.8.4
└── src
    ├── main/java/me/aurora/companion
    │   ├── AuroraCompanionMod.java  # 注册实体类型与属性
    │   └── XiaoqiEntity.java        # 小七实体 + GeckoLib 动画控制器
    ├── main/resources
    │   ├── fabric.mod.json          # main + client 入口、geckolib 依赖
    │   └── assets/aurora-companion/ # icon、geo、animations、textures
    └── client/java/me/aurora/companion
        ├── AuroraCompanionClient.java
        ├── CompanionBot.java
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
   - `ClientPlayConnectionEvents.DISCONNECT`：清理状态、`CompanionBot.reset()`、丢弃实体、清空观察缓冲。
   - `ClientTickEvents.END_CLIENT_TICK`：执行 `onTick`（观察统计、跟随实体、`CompanionBot.tick`、每 400 tick 上报一次 `/observe`）。
   - `ClientSendMessageEvents.ALLOW_CHAT`：拦截 `#ai` 消息并调用 `ask()`；普通消息记入事件缓冲。
   - `ClientReceiveMessageEvents.GAME`：截断到 120 字符后记入系统消息缓冲。

跟随实体（`tickFollower`）：

- 仅 `client.isSingleplayer()` 时生成；通过 `AuroraCompanionMod.XIAOQI.create(client.level)` 创建，`setId(95270001)`，命名为 `§d小七`，调用 `client.level.addEntity(follower)`。
- 每 tick 设置锚点：玩家朝向的 `back = (-sin(yaw), 0, cos(yaw)) × -2.2`，`side = (cos(yaw), 0, sin(yaw)) × 0.9`；`lookTicks ≤ 0` 时朝向与玩家一致；传入 `player.isSprinting()` 决定跑步动画，调用 `clientTick(eyePos)`。
- `#ai` 响应的 `action` 在 `runOnClient` 中执行：显示回复并把 `action/target/count` 交给 `CompanionBot.handleAction`。

## 银铃模型渲染

- `XiaoqiGeoModel extends GeoModel<XiaoqiEntity>`：在 1.21.1 GeckoLib 中覆写单参 `getModelResource` / `getTextureResource` / `getAnimationResource` 与 `getRenderType`，资源全部位于 `aurora-companion:` 命名空间：
  - `geo/silver_bell.geo.json`
  - `textures/entity/silver_bell.png`
  - `animations/silver_bell.animation.json`
- `XiaoqiGeoRenderer extends GeoEntityRenderer<XiaoqiEntity>`：构造时传入 `XiaoqiGeoModel`，`shadowRadius = 0.5F`，并 `addRenderLayer(new XiaoqiMeshLayer(this))`。
- `XiaoqiMeshLayer extends GeoRenderLayer<XiaoqiEntity>`：首次使用时从资源管理器读取 `mesh/silver_bell_mesh.json` 并缓存（不能放 `geo/`，GeckoLib 会把该目录全部 JSON 当骨骼模型解析）；在 `renderForBone` 中按 `GeoBone.getName()` 取四边形数组，按贴图索引选择 `silver_bell.png` / `silver_bell_mesh.png`，使用 1.21 的 `VertexConsumer.addVertex(pose, x, y, z).setColor(...).setUv(...).setOverlay(...).setLight(...).setNormal(pose, nx, ny, nz)` 绘制。

## 实体行为与动画

`XiaoqiEntity extends Mob implements GeoEntity`：

- 构造时设置 `setNoGravity(true)`、`setSilent(true)`、`setInvulnerable(true)`、`setPersistenceRequired()`；`registerGoals()` 为空，`aiStep()` 为空实现，不参与原版 AI 与物理。
- 客户端控制接口：`mode()` / `setMode`、`setAnchor(Vec3)`、`setLookingAtPlayer`、`setRunning`、`setWork(int, int)` / `clearWork()`。
- `clientTick(Vec3 lookTarget)`：
  - 递增 `animTicks` 并返回（若不在客户端侧则直接返回）；
  - 以每 tick 最多 0.45 格向锚点平滑移动，`moving = 距离 > 0.06`；
  - 需要看玩家时 `faceToward(lookTarget)`，否则把 `yBodyRot / yHeadRot` 对齐 `getYRot()`；
  - 递减 `workTicks`，归零后清除工作状态。
- `getTick(Object)` 返回 `animTicks`，保证 GeckoLib 动画时钟独立推进。
- 控制器：`movement`（4 tick 过渡）与 `work`（3 tick 过渡），工作状态常量 `WORK_NONE/MINE/HAMMER/WATER/ATTACK`。

## 自动执行 CompanionBot

静态工具类，状态机 `NONE / COLLECT / FIGHT / CRAFT`，另有 `autoMode`：

- `handleAction`：`follow/stop` 切换跟随模式并重置任务；`come/look` 操作小七；`collect/fight/craft/auto` 进入对应任务或切换自主模式。
- **合成（1.21.1）**：遍历 `mc.level.getRecipeManager().getRecipes()` 得到 `RecipeHolder<?>`，过滤 `CraftingRecipe`、`getResultItem(registry)` 匹配目标物品且 `canCraftInDimensions(2, 2)`（优先 `minecraft` 命名空间）；发送 `mc.gameMode.handlePlaceRecipe(player.inventoryMenu.containerId, recipe, false)`，等待 5 tick 后读取 `InventoryMenu.RESULT_SLOT`，再发 `handleInventoryMouseClick(..., ClickType.QUICK_MOVE, player)`。
- **物品解析**：通过 `BuiltInRegistries.ITEM.containsKey` / `get` 与 `ResourceLocation.tryParse` 解析 `minecraft:stick` 等 ID；`countItem` 遍历 `player.getInventory()`。
- **方块匹配**：BlockTags（`LOGS`、`BASE_STONE_OVERWORLD`、`COAL_ORES`、`IRON_ORES`、`DIAMOND_ORES`、`DIRT`、`SAND`）加 `BuiltInRegistries.BLOCK.getKey` 路径回退；跳过 `getDestroySpeed < 0` 的不可破坏方块。
- 移动/挖掘/攻击/自主循环与通用超时、卡死检测逻辑见 [AI 伙伴「小七」](AI%20伙伴「小七」.md) 的 CompanionBot 章节。

## 构建、依赖与发布

- `build.gradle` 添加 GeckoLib maven（`https://dl.cloudsmith.io/public/geckolib3/geckolib/maven/`），依赖：
  - `modImplementation "software.bernie.geckolib:geckolib-fabric-1.21.1:${geckolib_version}"`
  - `include "software.bernie.geckolib:geckolib-fabric-1.21.1:${geckolib_version}"`，将已为 intermediary 的 GeckoLib jar 以 JiJ 形式打入 `META-INF/jars/`，玩家无需另装。
- Gradle 9.8.2 + Loom 1.19.7 要求 JVM ≥ 25，构建命令：

```bash
cd mod/companion
JAVA_HOME='C:\Program Files\Java\jdk-25' ./gradlew build
```

- 产物 `build/libs/aurora-companion-1.0.1.jar`（约 1.0 MiB，内置 GeckoLib 653 KB），随 GitHub Release v0.7.4.6 发布为 `aurora-companion-1.0.1.jar`，启动器 `COMPANION_PACKAGES` 按 SHA-256 `c611a50e…c11733` 校验安装到 `<实例>/mods`。
