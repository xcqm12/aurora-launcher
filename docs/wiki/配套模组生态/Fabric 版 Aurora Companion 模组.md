# Fabric 版 Aurora Companion 模组


**本文档引用的文件**

- [build.gradle](../../mod/companion/build.gradle)
- [gradle.properties](../../mod/companion/gradle.properties)
- [fabric.mod.json](../../mod/companion/src/main/resources/fabric.mod.json)
- [AuroraCompanionMod.java](../../mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java)
- [AuroraCompanionClient.java](../../mod/companion/src/client/java/me/aurora/companion/AuroraCompanionClient.java)
- [CompanionServer.java](../../mod/companion/src/main/java/me/aurora/companion/CompanionServer.java)
- [XiaoqiEntity.java](../../mod/companion/src/main/java/me/aurora/companion/XiaoqiEntity.java)



## 简介

`mod/companion` 是面向 Minecraft 1.21.1 的 Fabric 版 Aurora Companion（mod id `aurora-companion`）。当前版本已与 Forge 版同步：银铃（GLM 狐娘）GeckoLib 模型与动画、服务端独立实体 `XiaoqiEntity`（`PathfinderMob`，`CompanionServer` 生成/迁移/分发动作）、`/chat` 动作协议全部具备，并内置 GeckoLib。详细实现见「AI 伙伴『小七』」专题的《Fabric Companion 模组技术文档》。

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
| `XiaoqiEntity` | `PathfinderMob` + `GeoEntity`：服务端 AI（跟随/探索/收集/拾取/战斗）、27 格随身物品栏与交付、动画控制器 |
| `CompanionServer` | 单人服务端生成/迁移小七、动作分发、退出交付与清理 |
| `AuroraCompanionClient` | 启动器参数读取、事件订阅、单人调用集成服务端 `CompanionServer`、多人幽灵回退、观察上报 |
| `XiaoqiGeoModel` / `XiaoqiGeoRenderer` / `XiaoqiMeshLayer` | 银铃 geo / 贴图 / 动画与 mesh 层渲染 |
| `assets/aurora-companion/` | 模型资源与原 icon |

## 行为要点

- 单人世界通过 `Minecraft.getSingleplayerServer()` 每 20 tick 调用 `CompanionServer.ensureCompanion`，小七是服务端真实实体（`PathfinderMob`），自己寻路、挖掘、拾取并把战利品交付给玩家；玩家角色不被操控。
- `#ai` 响应里的 `action` 经 `dispatchAction` 直接传给集成服务端 `CompanionServer.handleAction`；多人服务器无本模组时退化为客户端幽灵（id `95270001`，只跟随/待命/探索/传送）。
- 服务端合成遍历 `RecipeManager.getRecipes()` 匹配 2×2 配方并消耗玩家材料直接产出；`come` 立即传送并交付随身物品。
- 观察事件每 400 tick 通过 `/observe` 上报。

## 构建与发布

```bash
cd mod/companion
JAVA_HOME='C:\Program Files\Java\jdk-25' ./gradlew build
```

产物 `build/libs/aurora-companion-1.0.1.jar`（含 `META-INF/jars/geckolib-fabric-1.21.1-4.8.4.jar`；当前本地构建 SHA-256 `d9bc2a5b96ff3708667973071a1380d406c41de1eadc960b5ef81bdf27392182`，Release v0.7.4.6 旧资产为 `c611a50e060881d15bf7f6d043cdef4871ea351d47ce821aa83be795e0c11733`）。
