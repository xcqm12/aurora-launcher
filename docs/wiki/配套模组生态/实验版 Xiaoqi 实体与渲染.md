# 实验版 Xiaoqi 实体与渲染


**本文档引用的文件**

- [XiaoqiMod.java](../../mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java)
- [XiaoqiEntity.java](../../mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java)
- [XiaoqiClient.java](../../mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java)
- [XiaoqiRenderer.java](../../mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java)
- [XiaoqiGeoModel.java](../../mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiGeoModel.java)
- [XiaoqiMeshLayer.java](../../mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiMeshLayer.java)
- [CompanionServer.java](../../mod/companion-exp/src/main/java/me/aurora/companionexp/CompanionServer.java)
- [fabric.mod.json](../../mod/companion-exp/src/main/resources/fabric.mod.json)



## 简介

`mod/companion-exp`（mod id `mcne`）是 Fabric 1.21.4 的实验版 AI 伙伴，产物名为 `xiaoqi-companion-1.0.1.jar`。当前版本已与 1.21.1/Forge 同步：银铃（GLM 狐娘）GeckoLib 模型、动画与服务端独立实体 `XiaoqiEntity`（`CompanionServer` 生成/迁移/分发动作，支持跟随/探索/采集/拾取/战斗/`come` 传送；1.21.4 随身合成暂以提示替代），并通过 JiJ 内置 `geckolib-fabric-1.21.4-4.8.4.jar`。详细实现见「AI 伙伴『小七』」专题的《实验版 XiaoqiEntity 实体与渲染（Fabric 1.21.4）》。

## 与正式版的差异

| 维度 | `mod/companion`（1.21.1） | `mod/companion-exp`（1.21.4） |
| --- | --- | --- |
| Mod ID | `aurora-companion` | `mcne` |
| 实体创建 | `EntityType.create(Level)` | `EntityType.create(Level, EntitySpawnReason.COMMAND)` |
| 渲染器 | `XiaoqiGeoRenderer`（模型单参） | `XiaoqiRenderer` + `XiaoqiGeoModel`（模型双参 `GeoRenderer`） |
| `renderForBone` | 无 `renderColor` 参数 | 多一个 `int renderColor` 参数（当前忽略，使用纯白） |
| 配方摆放 | 服务端 `RecipeHolder` + `RecipeManager.getRecipes()` 直接消耗材料产出 | 1.21.4 配方 API 重写，暂仅提示不会合成 |
| 物品获取 | `BuiltInRegistries.ITEM.get(id)` 直接返回 `Item` | 返回 `Optional<Holder.Reference<Item>>` |
| 系统属性 | `aurora.ai.*` | `mcne.ai.*`，回退 `aurora.ai.*` |
| 无 AI 桥时 | 完全静默 | 仍可本地执行 `#ai 跟随/停下/过来/看我` |
| 观察上报 | 有 `/observe` | 无 |

## 关键实现

- 实体 `XiaoqiEntity`：`PathfinderMob` + `GeoEntity`，1.21.4 覆写 `customServerAiStep(ServerLevel)` 运行服务端 AI（`FOLLOW/STOP/EXPLORE/COLLECT/PICKUP/FIGHT`）；随身 27 格物品栏、靠近 3.2 格交付、退出/换维度迁移；`hurt` 返回 `void`；多人回退幽灵使用 `clientTick()` 与 `getTick(Object)`。
- 模型资源位于 `assets/mcne/`：`geo/silver_bell.geo.json`、`mesh/silver_bell_mesh.json`、`animations/silver_bell.animation.json`、两张 `textures/entity/silver_bell*.png`。
- `XiaoqiClient`：注册 `XiaoqiRenderer::new`；单人每 20 tick 通过集成服务端 `CompanionServer.ensureCompanion` 维护真实实体，`#ai` 本地规则优先，其余发 `/chat` 并经 `dispatchAction` 交给 `CompanionServer.handleAction`；多人时生成 id `95270001` 的客户端幽灵，仅跟随/待命/探索/传送。
- `CompanionServer`：与 1.21.1 版同源（`EntitySpawnReason.COMMAND`、`BuiltInRegistries.ITEM.get(key).map(Holder.Reference::value)`）；1.21.4 配方 API 重写导致 `craftForOwner` 暂以提示替代，其余动作（跟随/探索/收集/拾取/战斗/`come` 传送）完整可用。

## 构建与发布

```bash
cd mod/companion-exp
JAVA_HOME='C:\Program Files\Java\jdk-25' ./gradlew build
```

产物 `build/libs/xiaoqi-companion-1.0.1.jar`（当前本地构建 SHA-256 `d1e37ce8b881ce0ad71ce10748f55f83dbbf7200eaa6bb9199f945e53bd06e46`，Release v0.7.4.6 旧资产为 `d50880726fc609139f8489cbfd00f55c60e6c8d0e76d12fce1230c3db0e435cc`），内嵌 `META-INF/jars/geckolib-fabric-1.21.4-4.8.4.jar`；`COMPANION_PACKAGES` 的 Fabric `1.21.4` 条目优先于 `1.21` 匹配。
