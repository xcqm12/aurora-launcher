# Forge 版 Aurora Companion 模组

<cite>
**本文档引用的文件**
- [build.gradle](file://mod/companion-forge/build.gradle)
- [gradle.properties](file://mod/companion-forge/gradle.properties)
- [mods.toml](file://mod/companion-forge/src/main/resources/META-INF/mods.toml)
- [AuroraCompanionMod.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/AuroraCompanionMod.java)
- [ClientCompanion.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientCompanion.java)
- [ClientSetup.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/ClientSetup.java)
- [CompanionBot.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionBot.java)
</cite>

## 简介

`mod/companion-forge` 是 Minecraft 1.20.1 / Forge 47.4.x 版本的 Aurora Companion（mod id `aurora_companion`，Java 17）。它使用 GeckoLib 4.8.4 Forge 渲染银铃（GLM 狐娘）模型，并通过 `CompanionBot` 执行启动器解析出的动作；当前活跃实例「我的新世界」即运行此版本。详细实现见「AI 伙伴『小七』」专题的《Forge Companion 模组（1.20.1）》。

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
| `ClientCompanion` | 事件总线订阅（聊天拦截/接收、登录/登出、客户端 tick）；单机生成实体（`putNonPlayerEntity(95270001, ...)`）；`/hello` `/observe` `/chat` 通信；动作分发 |
| `XiaoqiEntity` | `GeoEntity` 幽灵实体与动画控制器（`movement` / `work`） |
| `XiaoqiGeoModel` / `XiaoqiGeoRenderer` / `XiaoqiMeshLayer` | 银铃模型与 mesh 层渲染 |
| `CompanionBot` | 自动执行：用 `ForgeRegistries` 解析物品/方块，1.20.1 配方 `RecipeManager.getRecipes()` + `handlePlaceRecipe` |

## 行为要点

- 跟随锚点为玩家身后 2.2 格 + 右侧 0.9 格；`lookTicks > 0` 时看向玩家；`running` 跟随玩家疾跑状态。
- 动作同 Fabric 版：`collect / fight / craft / auto / follow / stop / come / look`。
- 模型资源位于 `assets/aurora_companion/`（`geo/silver_bell.geo.json`、`mesh/silver_bell_mesh.json`、animations、textures/entity）。

## 构建与发布

```bash
cd mod/companion-forge
./gradlew build --offline   # JDK 17（~/.gradle/jdks/jdk-17）
```

产物 `build/libs/aurora-companion-forge-1.20.1-1.0.1.jar`（SHA-256 `529ab0be4b22c751d8fd2bef049ea3c94a7b63347bd4424fbcce712609dd0026`）。随 Release v0.7.4.6 发布，并由 `COMPANION_PACKAGES` 的 Forge `1.20.1` 条目分发到 `<实例>/mods/`。
