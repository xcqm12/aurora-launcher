# Forge 版 Aurora Companion 模组


**本文档引用的文件**

- [build.gradle](../../mod/companion-forge/build.gradle)
- [gradle.properties](../../mod/companion-forge/gradle.properties)
- [mods.toml](../../mod/companion-forge/src/main/resources/META-INF/mods.toml)
- [AuroraCompanionMod.java](../../mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java)
- [ClientCompanion.java](../../mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java)
- [ClientSetup.java](../../mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientSetup.java)
- [CompanionServer.java](../../mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionServer.java)
- [CompanionEvents.java](../../mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionEvents.java)
- [CompanionNetwork.java](../../mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionNetwork.java)



## 简介

`mod/companion-forge` 是 Minecraft 1.20.1 / Forge 47.4.x 版本的 Aurora Companion（mod id `aurora_companion`，Java 17）。它使用 GeckoLib 4.8.4 Forge 渲染银铃（GLM 狐娘）模型，由服务端独立实体 `XiaoqiEntity`（`PathfinderMob`）执行启动器解析出的动作（跟随/探索/采集/拾取/战斗/合成/`come` 传送），并自带 27 格随身物品栏把战利品交给玩家；玩家角色完全由玩家操控。当前活跃实例「我的新世界」即运行此版本。详细实现见「AI 伙伴『小七』」专题的《Forge Companion 模组（1.20.1）》。

## 工程与清单

- `gradle.properties`：`minecraft_version=1.20.1`、`forge_version=47.4.28`、`geckolib_version=4.8.4`、`mod_version=1.0.1`。
- `build.gradle`：ForgeGradle `6.0.54`、官方 Mojang mappings、GeckoLib cloudsmith maven 与：

```groovy
implementation fg.deobf("software.bernie.geckolib:geckolib-forge-1.20.1:${geckolib_version}")
```

- `META-INF/mods.toml`：声明 `modId = "aurora_companion"`，`displayTest` 与 `geckolib` 依赖（`mandatory=true`、`versionRange="[4.8.4,)"`、`ordering="AFTER"`、`side="CLIENT"`）。

## 源码结构

| 文件 | 作用 |
| --- | --- |
| `AuroraCompanionMod` | `DeferredRegister<EntityType<?>>` 注册 `aurora_companion:xiaoqi`；`EntityAttributeCreationEvent` 注入属性；客户端调用 `ClientCompanion.init()` |
| `ClientSetup` | `@Mod.EventBusSubscriber` 注册 `EntityRenderersEvent.RegisterRenderers` → `XiaoqiGeoRenderer::new` |
| `ClientCompanion` | 事件总线订阅（聊天拦截/接收、登录/登出、客户端 tick）；`/hello` `/observe` `/chat` 通信；把动作经 `CompanionNetwork` 发往服务端；多人时维护本地幽灵 |
| `CompanionServer` | 服务端维护：登录/重生/换维度生成或迁移小七、动作分发、退出交付与清理 |
| `CompanionEvents` | Forge 服务端事件订阅（登录/退出/重生/换维度） |
| `CompanionNetwork` | SimpleChannel `aurora_companion:actions`，`ActionMessage` PLAY_TO_SERVER |
| `XiaoqiEntity` | `PathfinderMob` + `GeoEntity` 服务端 AI（`FOLLOW/STOP/EXPLORE/COLLECT/PICKUP/FIGHT`）、随身物品栏与动画控制器（`movement` / `work`） |
| `XiaoqiGeoModel` / `XiaoqiGeoRenderer` / `XiaoqiMeshLayer` | 银铃模型与 mesh 层渲染 |

## 行为要点

- 小七是服务端真实实体，跟随点为玩家身后 2.1 格 + 侧向 0.9 格（距离 > 16 格自动传送），顺路拾取 6 格内掉落物，靠近 3.2 格自动交付；`come` 立即传送到玩家身边并交付。
- 动作同 Fabric 版：`follow / stop / come / explore / pickup / collect / fight / craft / auto / look`；`explore` 在玩家附近闲逛并顺手拾取，`collect` 按 BlockTags 找方块→寻路→`destroyBlockProgress` 裂纹→`destroyBlock`→拾取入随身栏→达标后交付。
- 服务端合成使用 1.20.1 `RecipeManager.getRecipes()` 匹配 2×2 配方并消耗玩家材料；不再有 `KeyMapping`/`gameMode` 等玩家操控代码。
- 模型资源位于 `assets/aurora_companion/`（`geo/silver_bell.geo.json`、`mesh/silver_bell_mesh.json`、animations、textures/entity）。

## 构建与发布

```bash
cd mod/companion-forge
./gradlew build --offline   # JDK 17（~/.gradle/jdks/jdk-17）
```

产物 `build/libs/aurora-companion-forge-1.20.1-1.0.1.jar`（当前本地构建 SHA-256 `fcf889febcb58f7c2bdedd6a3f3b796bc6fb9cc91cce0efe0513cf7605af99d4`，已部署到活跃实例 `mods/`；Release v0.7.4.6 上的旧资产仍为 `529ab0be4b22c751d8fd2bef049ea3c94a7b63347bd4424fbcce712609dd0026`）。
