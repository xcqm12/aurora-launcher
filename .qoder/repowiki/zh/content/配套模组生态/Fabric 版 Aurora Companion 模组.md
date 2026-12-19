# Fabric 版 Aurora Companion 模组

<cite>
**本文档引用的文件**
- [build.gradle](file://mod/companion/build.gradle)
- [gradle.properties](file://mod/companion/gradle.properties)
- [fabric.mod.json](file://mod/companion/src/main/resources/fabric.mod.json)
- [AuroraCompanionMod.java](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java)
- [AuroraCompanionClient.java](file://mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java)
- [CompanionBot.java](file://mod/companion/src/client/java/me/aurora/companion/CompanionBot.java)
- [XiaoqiEntity.java](file://mod/companion/src/main/java/me/aurora/companion/XiaoqiEntity.java)
</cite>

## 简介

`mod/companion` 是面向 Minecraft 1.21.1 的 Fabric 版 Aurora Companion（mod id `aurora-companion`）。当前版本已与 Forge 版同步：银铃（GLM 狐娘）GeckoLib 模型与动画、`CompanionBot` 自动执行、`/chat` 动作协议全部具备，并内置 GeckoLib。详细实现见「AI 伙伴『小七』」专题的《Fabric Companion 模组技术文档》。

## 工程与清单

- `gradle.properties`：`minecraft_version=1.21.1`、`loader_version=0.20.1`、`fabric_api_version=0.116.17+1.21.1`、`geckolib_version=4.8.4`。
- `build.gradle`：Loom 插件 + Fabric API + cloudsmith GeckoLib maven；关键依赖：

```groovy
modImplementation "software.bernie.geckolib:geckolib-fabric-1.21.1:${project.geckolib_version}"
include "software.bernie.geckolib:geckolib-fabric-1.21.1:${project.geckolib_version}"
```

- `fabric.mod.json`：`environment: client`；`entrypoints.main = me.aurora.companion.AuroraCompanionMod`、`entrypoints.client = me.aurora.companion.AuroraCompanionClient`；`depends` 包含 `fabricloader >=0.20.0`、`fabric-api`、`minecraft ~1.21.1`、`java >=21`、`geckolib >=4.8.4`。

## 源码结构

| 文件 | 作用 |
| --- | --- |
| `AuroraCompanionMod` | 注册 `aurora-companion:xiaoqi` 实体与属性 |
| `XiaoqiEntity` | `GeoEntity` 幽灵实体：锚点移动、朝向、`work` 状态、两套动画控制器 |
| `AuroraCompanionClient` | 启动器参数读取、事件订阅、跟随实体维护、动作分发、观察上报 |
| `CompanionBot` | collect / fight / craft / auto 状态机（1.21.1 配方 API） |
| `XiaoqiGeoModel` / `XiaoqiGeoRenderer` / `XiaoqiMeshLayer` | 银铃 geo / 贴图 / 动画与 mesh 层渲染 |
| `assets/aurora-companion/` | 模型资源与原 icon |

## 行为要点

- 跟随实体仅在单机世界生成，id `95270001`；`level.addEntity` 加入客户端世界。
- `#ai` 响应里的 `action` 在 `runOnClient` 中执行，例如 `collect` 会驱动玩家按下前进键走向方块、调用 `startDestroyBlock/continueDestroyBlock` 挖掘并拾取掉落。
- 合成使用 `RecipeManager.getRecipes()` + `gameMode.handlePlaceRecipe(containerId, holder, false)` + `InventoryMenu.RESULT_SLOT` `QUICK_MOVE`。
- 观察事件每 400 tick 通过 `/observe` 上报。

## 构建与发布

```bash
cd mod/companion
JAVA_HOME='C:\Program Files\Java\jdk-25' ./gradlew build
```

产物 `build/libs/aurora-companion-1.0.1.jar`（含 `META-INF/jars/geckolib-fabric-1.21.1-4.8.4.jar`）随 Release v0.7.4.6 发布；`COMPANION_PACKAGES` 的 Fabric `1.21` 条目指向它，SHA-256 为 `c611a50e060881d15bf7f6d043cdef4871ea351d47ce821aa83be795e0c11733`。
