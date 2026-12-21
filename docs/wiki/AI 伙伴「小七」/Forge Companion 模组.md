# Forge Companion 模组（1.20.1）


**本文档引用的文件**

- [AuroraCompanionMod.java](../../mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java)
- [ClientCompanion.java](../../mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java)
- [ClientSetup.java](../../mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientSetup.java)
- [XiaoqiEntity.java](../../mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiEntity.java)
- [CompanionServer.java](../../mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionServer.java)
- [CompanionEvents.java](../../mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionEvents.java)
- [CompanionNetwork.java](../../mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionNetwork.java)
- [XiaoqiGeoModel.java](../../mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiGeoModel.java)
- [XiaoqiGeoRenderer.java](../../mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiGeoRenderer.java)
- [XiaoqiMeshLayer.java](../../mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiMeshLayer.java)
- [mods.toml](../../mod/companion-forge/src/main/resources/META-INF/mods.toml)
- [build.gradle](../../mod/companion-forge/build.gradle)



## 目录

1. [简介](#简介)
2. [项目结构](#项目结构)
3. [模组入口与客户端注册](#模组入口与客户端注册)
4. [客户端主体 ClientCompanion](#客户端主体-clientcompanion)
5. [银铃模型渲染](#银铃模型渲染)
6. [服务端实体与服务端 AI](#服务端实体与服务端-ai)
7. [构建与发布](#构建与发布)

## 简介

`mod/companion-forge` 是 Aurora Companion 的 Forge 1.20.1 版本（mod id `aurora_companion`），面向 Java 17。当前活跃实例「我的新世界」（Forge 47.4.28）即使用此变体。功能与 Fabric 版对齐：

- 单人世界由服务端生成并驱动真实实体 `aurora_companion:xiaoqi`，外观为银铃（GLM 狐娘）GeckoLib 模型；
- `#ai` 对话、观察上报，动作转发给服务端实体执行（跟随/待命/探索/采集/拾取/战斗/合成/传送回玩家）；
- 依赖本机已安装的 GeckoLib 4.8.4（活跃实例 mods 中已有 `geckolib-forge-1.20.1-4.8.4.jar`）。

## 项目结构

```
mod/companion-forge
├── build.gradle / gradle.properties    # ForgeGradle 6.0.54, geckolib_version=4.8.4
└── src/main
    ├── java/me/aurora/companion/forge
    │   ├── AuroraCompanionMod.java    # DeferredRegister 实体 + 属性 + 网络通道
    │   ├── ClientCompanion.java       # 客户端事件、AI 通信、多人幽灵回退
    │   ├── ClientSetup.java           # RegisterRenderers 独立类
    │   ├── CompanionServer.java       # 服务端生成/迁移/动作分发/退出交付
    │   ├── CompanionEvents.java       # 登录/退出/重生/换维度事件
    │   ├── CompanionNetwork.java      # SimpleChannel 动作包 PLAY_TO_SERVER
    │   ├── XiaoqiEntity.java          # PathfinderMob + GeoEntity 服务端 AI
    │   ├── XiaoqiGeoModel.java
    │   ├── XiaoqiGeoRenderer.java
    │   └── XiaoqiMeshLayer.java
    └── resources
        ├── META-INF/mods.toml
        └── assets/aurora_companion/{geo,animations,textures/entity}
```

## 模组入口与客户端注册

`AuroraCompanionMod`：

- 使用 `DeferredRegister<EntityType<?>>` 注册 `aurora_companion:xiaoqi`（`EntityType.Builder.of(XiaoqiEntity::new, MobCategory.MISC).sized(0.6F, 1.85F).clientTrackingRange(10)`），`CompanionNetwork.register()` 注册 `aurora_companion:actions` 网络通道。
- 构造时把 `ENTITY_TYPES` 注册到 mod event bus，并添加 `EntityAttributeCreationEvent` 监听器注入 `XiaoqiEntity.createAttributes()`。
- `FMLEnvironment.dist.isClient()` 时调用 `ClientCompanion.init()`。

`ClientSetup` 使用 `@Mod.EventBusSubscriber(modid = MOD_ID, bus = MOD.Bus.MOD, value = Dist.CLIENT)` 单独成类（避免嵌套类被注解扫描遗漏），监听 `EntityRenderersEvent.RegisterRenderers` 并注册 `XiaoqiGeoRenderer::new`。

`mods.toml` 声明对 `geckolib` 的强制依赖（`versionRange="[4.8.4,)"`，`ordering="AFTER"`，`side="CLIENT"`）。

## 客户端主体 ClientCompanion

- 读取 `aurora.ai.port/token/player`，缺失时直接返回（不注册事件）。
- 在 `MinecraftForge.EVENT_BUS` 注册：
  - `ClientChatEvent`（HIGHEST）：拦截 `#ai` 前缀并 `cancel`，其余消息记为观察事件；
  - `ClientChatReceivedEvent`：系统消息记入缓冲；
  - `ClientPlayerNetworkEvent.LoggingIn / LoggingOut`：进世界握手 `/hello`、退世界重置；
  - `TickEvent.ClientTickEvent`（END 阶段）：执行 `onTick`。
- 单人世界不再创建客户端幽灵：实体由服务端 `CompanionEvents`（`PlayerLoggedInEvent` / `PlayerLoggedOutEvent` / `PlayerRespawnEvent` / `PlayerChangedDimensionEvent`）调用 `CompanionServer.ensureCompanion` / `removeFor` / `relocateForOwner` 生成、迁移与清理。
- 多人服务器（无服务端模组）才在客户端 `client.level.putNonPlayerEntity(95270001, ghost)` 创建幽灵实体，只支持跟随/待命/探索/传送。
- `ask`：POST `/chat`，在客户端线程解析 `reply / action / target / count`，显示回复后经 `CompanionNetwork.sendAction` 把动作包发给服务端 `CompanionServer.handleAction`。
- 每 400 tick 把缓冲事件 POST `/observe`，日志与提示使用 `[小七]` 聊天前缀。

## 银铃模型渲染

- `XiaoqiGeoModel`：资源 `aurora_companion:geo/silver_bell.geo.json`、`textures/entity/silver_bell.png`、`animations/silver_bell.animation.json`，渲染类型 `RenderType.entityCutoutNoCull`。
- `XiaoqiGeoRenderer`：继承 GeckoLib `GeoEntityRenderer<XiaoqiEntity>`，`shadowRadius = 0.5F`，挂载 `XiaoqiMeshLayer`。
- `XiaoqiMeshLayer`：在 `renderForBone` 中按骨骼绘制 `mesh/silver_bell_mesh.json` 的四边形，双贴图切换；1.20.1 的 `VertexConsumer` 使用 `.vertex(pose, x, y, z).color(255,255,255,255).uv(u,v).overlayCoords(packedOverlay).uv2(packedLight).normal(normal, nx, ny, nz).endVertex()`。网格数据放在 `mesh/` 而非 `geo/`，否则 GeckoLib 会把 `geo/*.json` 当骨骼模型解析并导致客户端崩溃。
- 注意 Forge 版 GeckoLib 4.8.4 的类包为 `software.bernie.geckolib.core.*`（动画控制器、`PlayState`、`AnimatableInstanceCache` 等），与 Fabric 版的 `software.bernie.geckolib.animation.*` 不同。

## 服务端实体与服务端 AI

`XiaoqiEntity extends PathfinderMob implements GeoEntity`，服务端 `customServerAiStep()` 驱动状态机 `FOLLOW / STOP / EXPLORE / COLLECT / PICKUP / FIGHT`：

- 跟随：导航到玩家身后 2.1 + 侧向 0.9 格，距离 > 16 格传送，顺路捡 6 格内掉落物，靠近 3.2 格交付。
- 探索：在玩家周围 4–12 格随机选点闲逛并拾取掉落物，离玩家 > 22 格回收。
- 收集/拾取：按 BlockTags 找目标方块/掉落物，`PathfinderMob` 寻路，达到后按硬度计时并用 `destroyBlockProgress` 显示裂纹，破坏后拾取进 27 格随身物品栏，达标后回玩家身边交付并聊天提示。
- 战斗：找 16 格内怪物，接近后按冷却造成伤害。
- 合成：服务端遍历 `RecipeManager.getRecipes()`，用 `CraftingRecipe.getResultItem(registry)` 匹配 2×2 配方并消耗玩家材料产出。
- 携带物品通过 `ContainerHelper` 写入实体 NBT，跨维度/重载由 `CompanionServer` 迁移；玩家退出时把随身物品交还或掉在脚下。
- 旧 `CompanionBot` 已删除，不再有 `KeyMapping`/`gameMode` 等任何玩家操控代码。

## 构建与发布

- `build.gradle`：ForgeGradle `6.0.54`，Minecraft 1.20.1 / Forge 47.4.28，官方 Mojang mappings；添加 cloudsmith maven 与 `implementation fg.deobf("software.bernie.geckolib:geckolib-forge-1.20.1:${geckolib_version}")`。
- Java 17（`~/.gradle/jdks/jdk-17`）构建；Gradle 8.1.1；离线构建可用：

```bash
cd mod/companion-forge
./gradlew build --offline
```

- 产物 `build/libs/aurora-companion-forge-1.20.1-1.0.2.jar`（SHA-256 `903e15fc55948ba15a67e5ce70ce901869b62f5f5c3b5e5aac1d718e312f7435`，随 v0.7.4.7 发布）。已安装到活跃实例 `F:\app\------1793976731\mods\`（1.0.1 旧版备份于 `mods\backup\companion-1.0.1-20261221\`）。
