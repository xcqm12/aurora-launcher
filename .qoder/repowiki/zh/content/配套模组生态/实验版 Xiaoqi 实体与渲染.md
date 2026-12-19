# 实验版 Xiaoqi 实体与渲染

<cite>
**本文档引用的文件**
- [XiaoqiMod.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java)
- [XiaoqiEntity.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java)
- [XiaoqiClient.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java)
- [XiaoqiRenderer.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java)
- [XiaoqiGeoModel.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiGeoModel.java)
- [XiaoqiMeshLayer.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiMeshLayer.java)
- [CompanionBot.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/CompanionBot.java)
- [fabric.mod.json](file://mod/companion-exp/src/main/resources/fabric.mod.json)
</cite>

## 简介

`mod/companion-exp`（mod id `mcne`）是 Fabric 1.21.4 的实验版 AI 伙伴，产物名为 `xiaoqi-companion-1.0.1.jar`。早期实验版只使用玩家 Slim 皮肤模型与简单跟随；当前版本已同步银铃（GLM 狐娘）GeckoLib 模型、动画与 `CompanionBot` 自动执行，并通过 JiJ 内置 `geckolib-fabric-1.21.4-4.8.4.jar`。详细实现见「AI 伙伴『小七』」专题的《实验版 XiaoqiEntity 实体与渲染（Fabric 1.21.4）》。

## 与正式版的差异

| 维度 | `mod/companion`（1.21.1） | `mod/companion-exp`（1.21.4） |
| --- | --- | --- |
| Mod ID | `aurora-companion` | `mcne` |
| 实体创建 | `EntityType.create(Level)` | `EntityType.create(Level, EntitySpawnReason.COMMAND)` |
| 渲染器 | `XiaoqiGeoRenderer`（模型单参） | `XiaoqiRenderer` + `XiaoqiGeoModel`（模型双参 `GeoRenderer`） |
| `renderForBone` | 无 `renderColor` 参数 | 多一个 `int renderColor` 参数（当前忽略，使用纯白） |
| 配方摆放 | `RecipeHolder` + `RecipeManager.getRecipes()` | 配方书 `RecipeCollection` → `RecipeDisplayEntry.display()` → `RecipeDisplayId` |
| 物品获取 | `BuiltInRegistries.ITEM.get(id)` 直接返回 `Item` | 返回 `Optional<Holder.Reference<Item>>` |
| 系统属性 | `aurora.ai.*` | `mcne.ai.*`，回退 `aurora.ai.*` |
| 无 AI 桥时 | 完全静默 | 仍可本地执行 `#ai 跟随/停下/过来/看我` |
| 观察上报 | 有 `/observe` | 无 |

## 关键实现

- 实体 `XiaoqiEntity`：`GeoEntity` + 幽灵 `Mob`，`clientTick(Vec3 lookTarget)` 驱动锚点移动（≤0.45 格/tick）、朝向与 `work` 倒计时；`getTick(Object)` 返回 `animTicks`。
- 模型资源位于 `assets/mcne/`：`geo/silver_bell.geo.json`、`mesh/silver_bell_mesh.json`、`animations/silver_bell.animation.json`、两张 `textures/entity/silver_bell*.png`。
- `XiaoqiClient`：注册 `XiaoqiRenderer::new`；生成固定 id `95270001` 的实体（任何世界）；跟随锚点身后 2.2 + 侧向 0.9；`#ai` 本地规则优先，其余发 `/chat` 并执行 `CompanionBot.handleAction`。
- `CompanionBot`：与 1.21.1 版相同的 collect / fight / auto / 移动挖掘逻辑；合成走客户端配方书 `RecipeDisplayId` 路径：
  - 收集 `RecipeDisplayEntry`，过滤 `ShapedCraftingRecipeDisplay`（`width<=2 && height<=2`）或 `ShapelessCraftingRecipeDisplay`（材料数 `<=4`）；
  - 结果 `SlotDisplay.ItemSlotDisplay.item().value()` 匹配目标物品后返回 `entry.id()`；
  - `gameMode.handlePlaceRecipe(containerId, displayId, false)` + `QUICK_MOVE` 结果槽。

## 构建与发布

```bash
cd mod/companion-exp
JAVA_HOME='C:\Program Files\Java\jdk-25' ./gradlew build
```

产物 `build/libs/xiaoqi-companion-1.0.1.jar`（SHA-256 `d50880726fc609139f8489cbfd00f55c60e6c8d0e76d12fce1230c3db0e435cc`），内嵌 `META-INF/jars/geckolib-fabric-1.21.4-4.8.4.jar`；已随 Release v0.7.4.6 发布，`COMPANION_PACKAGES` 的 Fabric `1.21.4` 条目优先于 `1.21` 匹配。
