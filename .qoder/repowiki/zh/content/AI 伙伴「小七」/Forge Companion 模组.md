# Forge Companion 模组（1.20.1）

<cite>
**本文档引用的文件**
- [AuroraCompanionMod.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java)
- [ClientCompanion.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java)
- [ClientSetup.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientSetup.java)
- [XiaoqiEntity.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiEntity.java)
- [CompanionBot.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionBot.java)
- [XiaoqiGeoModel.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiGeoModel.java)
- [XiaoqiGeoRenderer.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiGeoRenderer.java)
- [XiaoqiMeshLayer.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/XiaoqiMeshLayer.java)
- [mods.toml](file://mod/companion-forge/src/main/resources/META-INF/mods.toml)
- [build.gradle](file://mod/companion-forge/build.gradle)
</cite>

## 目录

1. [简介](#简介)
2. [项目结构](#项目结构)
3. [模组入口与客户端注册](#模组入口与客户端注册)
4. [客户端主体 ClientCompanion](#客户端主体-clientcompanion)
5. [银铃模型渲染](#银铃模型渲染)
6. [自动执行 CompanionBot](#自动执行-companionbot)
7. [构建与发布](#构建与发布)

## 简介

`mod/companion-forge` 是 Aurora Companion 的 Forge 1.20.1 版本（mod id `aurora_companion`），面向 Java 17。当前活跃实例「我的新世界」（Forge 47.4.28）即使用此变体。功能与 Fabric 版对齐：

- 单人世界生成客户端幽灵实体 `aurora_companion:xiaoqi`，外观为银铃（GLM 狐娘）GeckoLib 模型；
- `#ai` 对话、观察上报、动作执行（收集材料、打怪、合成、自主游玩）；
- 依赖本机已安装的 GeckoLib 4.8.4（活跃实例 mods 中已有 `geckolib-forge-1.20.1-4.8.4.jar`）。

## 项目结构

```
mod/companion-forge
├── build.gradle / gradle.properties    # ForgeGradle 6.0.54, geckolib_version=4.8.4
└── src/main
    ├── java/me/aurora/companion/forge
    │   ├── AuroraCompanionMod.java    # DeferredRegister 实体 + 属性事件
    │   ├── ClientCompanion.java       # 客户端事件、跟随实体、AI 通信
    │   ├── ClientSetup.java           # RegisterRenderers 独立类
    │   ├── CompanionBot.java          # 自动执行
    │   ├── XiaoqiEntity.java          # GeoEntity 实体
    │   ├── XiaoqiGeoModel.java
    │   ├── XiaoqiGeoRenderer.java
    │   └── XiaoqiMeshLayer.java
    └── resources
        ├── META-INF/mods.toml
        └── assets/aurora_companion/{geo,animations,textures/entity}
```

## 模组入口与客户端注册

`AuroraCompanionMod`：

- 使用 `DeferredRegister<EntityType<?>>` 注册 `aurora_companion:xiaoqi`（`EntityType.Builder.of(XiaoqiEntity::new, MobCategory.MISC).sized(0.6F, 1.85F).clientTrackingRange(10)`）。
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
- `tickFollower`：仅单人世界通过 `AuroraCompanionMod.XIAOQI.get().create(client.level)` 创建实体，`setId(95270001)`，`client.level.putNonPlayerEntity(95270001, follower)`；跟随锚点与 Fabric 版一致（身后 2.2 + 侧向 0.9），每 tick 调用 `follower.clientTick()`。
- `ask`：POST `/chat`，在客户端线程解析 `reply / action / target / count`，显示回复后调用 `CompanionBot.handleAction`。
- 每 400 tick 把缓冲事件 POST `/observe`，日志与提示使用 `[小七]` 聊天前缀。

## 银铃模型渲染

- `XiaoqiGeoModel`：资源 `aurora_companion:geo/silver_bell.geo.json`、`textures/entity/silver_bell.png`、`animations/silver_bell.animation.json`，渲染类型 `RenderType.entityCutoutNoCull`。
- `XiaoqiGeoRenderer`：继承 GeckoLib `GeoEntityRenderer<XiaoqiEntity>`，`shadowRadius = 0.5F`，挂载 `XiaoqiMeshLayer`。
- `XiaoqiMeshLayer`：在 `renderForBone` 中按骨骼绘制 `mesh/silver_bell_mesh.json` 的四边形，双贴图切换；1.20.1 的 `VertexConsumer` 使用 `.vertex(pose, x, y, z).color(255,255,255,255).uv(u,v).overlayCoords(packedOverlay).uv2(packedLight).normal(normal, nx, ny, nz).endVertex()`。网格数据放在 `mesh/` 而非 `geo/`，否则 GeckoLib 会把 `geo/*.json` 当骨骼模型解析并导致客户端崩溃。
- 注意 Forge 版 GeckoLib 4.8.4 的类包为 `software.bernie.geckolib.core.*`（动画控制器、`PlayState`、`AnimatableInstanceCache` 等），与 Fabric 版的 `software.bernie.geckolib.animation.*` 不同。

## 自动执行 CompanionBot

与 Fabric 1.21.1 同构的静态状态机，差异点：

- 物品/方块注册表使用 `ForgeRegistries.ITEMS.getValue(new ResourceLocation(id))` 与 `ForgeRegistries.BLOCKS.getKey(...)`。
- 合成使用 1.20.1 的 `RecipeManager.getRecipes()` + `recipe.getResultItem(registry)` + `gameMode.handlePlaceRecipe(containerId, recipe, false)`。
- 其余 collect / fight / auto / craft 流程、超时（900 tick）、卡死跳跃、`KeyMapping.setDown` 移动、`gameMode.startDestroyBlock/continueDestroyBlock/attack/handleInventoryMouseClick` 与 Fabric 版一致。

## 构建与发布

- `build.gradle`：ForgeGradle `6.0.54`，Minecraft 1.20.1 / Forge 47.4.28，官方 Mojang mappings；添加 cloudsmith maven 与 `implementation fg.deobf("software.bernie.geckolib:geckolib-forge-1.20.1:${geckolib_version}")`。
- Java 17（`~/.gradle/jdks/jdk-17`）构建；Gradle 8.1.1；离线构建可用：

```bash
cd mod/companion-forge
./gradlew build --offline
```

- 产物 `build/libs/aurora-companion-forge-1.20.1-1.0.1.jar`（SHA-256 `529ab0be…d0026`）。随 Release v0.7.4.6 上传，启动器按 `COMPANION_PACKAGES` 下载并安装到 `<实例>/mods/`。已安装到活跃实例 `F:\app\------1793976731\mods\`（旧版备份于 `mods\backup\companion-fix-20261219-183405\`）。
