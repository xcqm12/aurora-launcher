# AI 伙伴「小七」


**本文档引用的文件**

- [ai.rs](../../src-tauri/src/ai.rs)
- [lib.rs](../../src-tauri/src/lib.rs)
- [launch.rs](../../src-tauri/src/launch.rs)
- [App.tsx](../../src/App.tsx)
- [api.ts](../../src/api.ts)
- [mod/companion](../../mod/companion)
- [mod/companion-forge](../../mod/companion-forge)
- [mod/companion-exp](../../mod/companion-exp)



## 目录

1. [简介](#简介)
2. [整体架构](#整体架构)
3. [启动器侧：本地回环 AI 服务](#启动器侧本地回环-ai-服务)
4. [智谱 GLM 与其他 OpenAI 兼容服务](#智谱-glm-与其他-openai-兼容服务)
5. [动作协议：action / target / count](#动作协议action--target--count)
6. [三端 Companion 模组](#三端-companion-模组)
7. [银铃（GLM 狐娘）模型与动画](#银铃glm-狐娘模型与动画)
8. [服务端实体 AI（取代旧 CompanionBot）](#服务端实体-ai取代旧-companionbot)
9. [模组自动安装与校验](#模组自动安装与校验)
10. [配置与安全边界](#配置与安全边界)
11. [常见问题](#常见问题)

## 简介

「小七」是 Aurora Launcher 的名称化 AI 伙伴，由两部分组成：

- **启动器侧（Rust + React）**：`src-tauri/src/ai.rs` 在 `127.0.0.1` 上启动本地回环 HTTP 服务，持有 API Key 并调用大模型；React 设置页负责选择服务商预设、填写 Key 与开关 AI。
- **游戏内模组**：三个加载器版本 `mod/companion`（Fabric 1.21.1）、`mod/companion-exp`（Fabric 1.21.4）、`mod/companion-forge`（Forge 1.20.1）。小七是独立注册的伙伴实体，外观是「银铃 · GLM 狐娘」3D 模型：单人世界由集成服务端生成并由实体自己寻路、采集、拾取、探索、战斗，把战利品交给玩家，不会操控玩家角色；多人服务器未安装本模组时客户端退化为只跟随/待命/探索的本地幽灵。

与早期版本相比，当前版本的关键变化：

- 模型由占位实体/玩家皮肤升级为 GeckoLib 4.8.4 骨骼模型 + 双贴图网格层，带待机、走路、跑步、挖矿、敲打、浇水、攻击动画。
- `#ai` 不再只是聊天：启动器把玩家话语解析为 `collect / pickup / fight / craft / explore / auto / follow / stop / come / look` 动作，单人世界由服务端小七实体自行完成移动、挖掘、拾取、交付与战斗，`come` 会直接传送到玩家身边；玩家始终保持完全自主。
- 新增智谱 BigModel（`glm-5.4`）预设与模型回退，同时兼容 DeepSeek 等 OpenAI 兼容接口。

## 整体架构

```mermaid
graph LR
    Player["玩家 #ai 消息"] --> Mod["Companion 模组（客户端）"]
    Mod -->|"POST /chat Bearer token"| Loop["ai.rs 本地回环服务 127.0.0.1"]
    Loop -->|"HTTPS OpenAI 兼容"| LLM["DeepSeek / 智谱 GLM 等"]
    LLM --> Loop
    Loop -->|"{reply, action, target, count}"| Mod
    Mod -->|"单人：动作包 / 多人：本地幽灵"| Server["CompanionServer / XiaoqiEntity 服务端 AI"]
    Server -->|"寻路 / 挖掘 / 拾取 / 交付 / 战斗"| Entity["小七实体 银铃模型"]
    Server -->|"跨维度 / 登录 / 退出管理"| Entity
    Mod -->|"POST /observe"| Loop
```

## 启动器侧：本地回环 AI 服务

`ai.rs` 中的 `ensure_server` 会绑定回环端口并生成随机 Bearer token，启动器再把地址注入游戏 JVM：

- `-Daurora.ai.port=<port>`
- `-Daurora.ai.token=<token>`
- `-Daurora.ai.player=<player>`

本地服务路由（`handle_connection` 对所有路径统一校验 `Authorization: Bearer <token>`，未通过返回 401；关闭中返回 503；未知路径返回 404）：

| 路由 | 请求体要点 | 响应 |
| --- | --- | --- |
| `POST /hello` | `{player, singleplayer}` | `{greeting}`：按单机/多人模式生成打招呼 |
| `POST /observe` | `{player, position, health, eventsJson}` | `{remark}`：记录观察事件与玩家记忆，可选返回短评 |
| `POST /chat` | `{player, message}` | `{reply, action, target, count}` |

设置页的「测试」按钮在 Rust 侧直接调用 `chat_reply`（`ai::test_chat` 命令），不经过本地 HTTP 路由。

模组通过 Java `HttpClient` 访问 `http://127.0.0.1:<port>`，请求超时 30 秒或 45 秒（各模组略有差异），所有网络失败都降级为聊天栏提示，不阻塞游戏线程。

## 智谱 GLM 与其他 OpenAI 兼容服务

设置页提供两个快捷预设按钮：

| 预设 | Base URL | 默认模型 |
| --- | --- | --- |
| 智谱 GLM · 狐娘 | `https://open.bigmodel.cn/api/paas/v4` | `glm-5.4` |
| DeepSeek | `https://api.deepseek.com` | `deepseek-chat` |

关键实现：

- `is_zhipu_base(base)` 判断主机是否属于智谱；`default_model_for(base)` 在用户未填模型时返回供应商默认模型。
- `effective_model(settings)` 在模型为空时回退：智谱 → `glm-5.4`，其他 → 既有默认模型。
- `chat_endpoint(base)` 规范化终结点：已以 `/chat/completions` 结尾则原样使用；有路径则补 `/chat/completions`；智谱裸域名补 `/api/paas/v4/chat/completions`；其余补 `/v1/chat/completions`。
- 智谱 BigModel 是 OpenAI 兼容接口，但不支持 assistant 预填充（prefill）与 `json_schema`，因此动作解析在 Rust 侧用规则完成（`plan_action`），而非依赖模型返回结构化 JSON。

## 动作协议：action / target / count

`POST /chat` 的请求体为 `{ "player": "...", "message": "..." }`，响应：

```json
{
  "reply": "好，我去砍树收集木头。",
  "action": "collect",
  "target": "log",
  "count": 3
}
```

Rust 侧 `plan_action(message)` 按固定优先级做关键词路由（先匹配先返回）：

| 顺序 | action | 触发关键词（示例） | target / count |
| --- | --- | --- | --- |
| 1 | `auto` | 自己玩、自己去玩、自行、自动、挂机、自由活动、随便玩、auto、free play | 无 |
| 2 | `stop` | 停下、停止、别动、待命、stop、stay | 无 |
| 3 | `follow` | 跟随、跟着、跟上、follow | 无 |
| 4 | `come` | 过来、回来、回我、回到我、回身边、come here、come | 无（小七传送到玩家身边） |
| 5 | `explore` | 探索、逛逛、转转、四处看看、探险、explore、wander | 无 |
| 6 | `look` | 看我、look | 无 |
| 7 | `craft` | 合成、制作、做一把、做一个、做点、craft、make a | 物品 ID（显式 `minecraft:` 优先，否则查 `CRAFT_TARGETS`，如木棍→`minecraft:stick`、工作台、木/石镐、木/石剑、火把、箱子、熔炉等） |
| 8 | `fight` | 打怪、攻击、战斗、杀怪、打僵尸、怪物、fight、attack、kill | 无 |
| 9 | `pickup` | 拾取、捡起、捡东西、捡物品、捡掉落、收集物品、收集掉落、pickup、pick up | 数量由 `first_number` 给出，缺省 4 |
| 10 | `collect` | 收集、采集、砍树、砍木头、挖矿、挖石头、挖方块、collect、gather、mine | `log / stone / coal_ore / iron_ore / diamond_ore / ore / dirt / sand` 等（`矿/矿石/ore` 映射为 `ore`） |
| — | `none` | 其余聊天 | 仅聊天 |

- 数量解析 `first_number` 读取话语里的第一个正整数并夹在 `1..=64`；`craft` 缺省为 1，`collect`/`pickup` 缺省为 4。
- `craft` 若既没有显式 `minecraft:` 物品 ID 也没有命中 `CRAFT_TARGETS`，则降级为 `none` 纯聊天。
- `plan_action` 生成 `AiAction`，其 `describe()` 会写进给 LLM 的指令，要求模型用一两句话确认正在执行，不再拒绝或推辞。
- 当 `action != none` 时，模组把 `action/target/count` 交给服务端小七实体（单人经 `CompanionServer.handleAction` / Forge `CompanionNetwork` 动作包；多人仅对客户端幽灵执行 `follow/stop/come/explore`）。

## 三端 Companion 模组

| 变体 | 目录 | Mod ID / 实体 ID | MC / 加载器 | 模型实现 |
| --- | --- | --- | --- | --- |
| Forge 1.20.1 | `mod/companion-forge` | `aurora_companion` / `aurora_companion:xiaoqi` | Forge 47.4.x | GeckoLib 4.8.4 Forge（另装依赖） |
| Fabric 1.21.1 | `mod/companion` | `aurora-companion` / `aurora-companion:xiaoqi` | Fabric Loader 0.20.x | GeckoLib 4.8.4 Fabric（JiJ 内置） |
| Fabric 1.21.4 | `mod/companion-exp` | `mcne` / `mcne:xiaoqi` | Fabric Loader 0.20.x | GeckoLib 4.8.4 Fabric（JiJ 内置） |

共同点：

- 服务端真实实体：`XiaoqiEntity extends PathfinderMob implements GeoEntity`，单人世界由 `CompanionServer.ensureCompanion` 在玩家登录/重生/换维度时生成并归属玩家，退出时交付随身物品后移除；跨维度通过 `relocateForOwner` 迁移。
- 玩家角色完全由玩家控制：模组不再改写玩家按键、游戏模式、背包或挖掘/攻击发包；所有劳动都由小七实体自己寻路（`PathfinderMob` 导航）与采集完成。
- 随身 27 格物品栏（`ContainerHelper` 存档）用于收集战利品，回到玩家 3.2 格内自动交付；背包放不下时掉在玩家脚下；玩家下线时也会交付。
- 多人服务器（服务端无本模组）回退：客户端本地幽灵实体 id `95270001`，只支持跟随/待命/探索/传送，不参与存档与采集。
- `#ai` 前缀消息被聊天拦截并转发本地 `/chat`，普通聊天继续发送并作为观察素材；Forge 版通过 `SimpleChannel`（`aurora_companion:actions`）把动作发到服务端。
- 三端均保留 `environment=client`（Forge 版仅客户端逻辑），Fabric 两版通过 `FabricDefaultAttributeRegistry` 注册属性，Forge 通过 `EntityAttributeCreationEvent` 注册。

## 银铃（GLM 狐娘）模型与动画

三端共享同一套资源（分别放在各自 `assets/<namespace>/` 下）：

| 资源 | 路径 | 说明 |
| --- | --- | --- |
| 主模型 | `geo/silver_bell.geo.json` | Bedrock 几何（256×256 贴图，30+ 骨骼） |
| 网格层 | `mesh/silver_bell_mesh.json` | Blockbench mesh 导出：按骨骼分组的四边形、归一化 UV、绕序叉积法线（不能放 `geo/`：GeckoLib 会把 `geo/*.json` 全部当骨骼模型解析） |
| 动画 | `animations/silver_bell.animation.json` | 待机 `idle_whale`、`walk`、`run`、`mine`、`hammer`、`water` 等 |
| 主贴图 | `textures/entity/silver_bell.png` | 主体纹理 |
| 网格贴图 | `textures/entity/silver_bell_mesh.png` | 脸颊、眼片、裙侧垂链、迷你蓝鲸等 mesh 元素 |

Animation 控制器（`XiaoqiEntity`）：

- `movement`：有明显位移时按 `running` 播放 `run`（速度 1.15）或 `walk`；静止时循环 `idle_whale`；处于挖矿/敲打/浇水工作动作时停止移动动画。
- `work`：`WORK_MINE → mine`、`WORK_HAMMER / WORK_ATTACK → hammer`、`WORK_WATER → water`，其余停止。
- 动画时钟由客户端每 tick 调用 `clientTick()` 递增 `animTicks`，并通过覆写 `getTick(Object)` 提供给 GeckoLib，不依赖客户端实体是否被世界 tick。
- `XiaoqiMeshLayer` 在 `renderForBone` 中按当前骨骼名查找 mesh 四边形，用 `RenderType.entityCutoutNoCull` 按贴图索引分别绘制。

## 服务端实体 AI（取代旧 CompanionBot）

旧版 `CompanionBot`（客户端模拟玩家按键/挖掘/攻击/背包操作）已从三端全部删除；现在由服务端 `XiaoqiEntity` 在 `customServerAiStep` 里运行自身状态机，模式枚举 `FOLLOW / STOP / EXPLORE / COLLECT / PICKUP / FIGHT`，同步到客户端驱动动画。

| 模式 | 行为 |
| --- | --- |
| `FOLLOW` | 用 `PathfinderMob` 导航走向玩家身后 2.1 格 + 侧向 0.9 格；距离 > 16 格自动传送；顺手捡起 6 格内掉落物并在靠近玩家 3.2 格时交付。 |
| `STOP` | 停止寻路原地待命。 |
| `EXPLORE` | 每轮在玩家周围 4–12 格选可行走目标点闲逛，顺手拾取附近掉落物；离玩家 > 22 格回收；可被打断或 `come` 召回。 |
| `COLLECT` | 按 BlockTags 在玩家周围搜索目标方块（`log / stone / ore / coal_ore / iron_ore / diamond_ore / dirt / sand` 等），寻路靠近后按方块硬度计算挖掘时间，用 `destroyBlockProgress` 显示裂纹，到期 `destroyBlock` 并生成掉落，再拾取进随身物品栏；累计达到数量后回到玩家身边交付并提示。 |
| `PICKUP` | 在玩家附近找掉落物逐个拾取，交回玩家。 |
| `FIGHT` | 找 16 格内最近的 `Monster`，寻路接近后按冷却造成伤害，目标死亡/消失后回跟随。 |
| `craft` 指令 | 2×2 随身配方服务端查找并消耗玩家材料，直接产出物品；1.21.4 当前仅提示（配方 API 重写留待后续）。 |

- 服务端实体受 `CompanionEvents`（Forge）或客户端每 20 tick 的集成服务端 `ensureCompanion`（Fabric）维护；世界切换/重载时保留并迁移随身物品。
- 动画状态：`DATA_WORK` 由服务端同步（`WORK_MINE/HAMMER/WATER/ATTACK`），`DATA_MOVING/DATA_RUNNING` 驱动 `movement` 控制器；`getTick(Object)` 在客户端幽灵回退时使用本地 `animTicks`。
- 所有行为只修改小七实体自身（导航、挖掘方块、拾取实体、伤害怪物、给玩家物品），不修改玩家输入或客户端发包。

## 模组自动安装与校验

`ai::install_companion(app, instance_id)`：

1. 读取实例列表并按 `loader` + `minecraft_version` 选择 `COMPANION_PACKAGES` 中匹配项（`pick_companion_package`），匹配规则为 `loader` 相等且版本 `starts_with(version_prefix)`。**1.21.4 专用项排在 1.21 通用项之前**，避免 Fabric 1.21.4 误装 1.21.1 包。
2. 只允许 `https://github.com/...` 或 `objects.githubusercontent.com` 的下载地址。
3. 下载后校验 JAR 头 `PK`、体积上限与 SHA-256；校验失败直接中止。
4. 写入 `<实例目录>/mods/<filename>`（注意不是 `<实例目录>/game/mods`——启动器 `game_directory` 实际是实例根目录）。

当前发布包指向 v0.7.4.7 Release：

| 匹配 | 文件名 | 说明 |
| --- | --- | --- |
| Fabric 1.21.4 | `xiaoqi-companion-1.0.2.jar` | mod id `mcne`，SHA-256 `a3e6c6d8…0a6dc660` |
| Fabric 1.21.x | `aurora-companion-1.0.2.jar` | mod id `aurora-companion`，SHA-256 `a841734b…b14c7302` |
| Forge 1.20.1 | `aurora-companion-forge-1.20.1-1.0.2.jar` | mod id `aurora_companion`，SHA-256 `903e15fc…312f7435` |

## 配置与安全边界

- API Key 仅由 Rust 侧保存，桌面端使用 Windows DPAPI 加密；模组永远拿不到 Key，只拿到回环端口与一次性 Bearer token。
- 本地回环服务只监听 `127.0.0.1`，请求需携带 `Authorization: Bearer <token>`，避免其他本机程序或网页直接调用。
- 单人世界由集成服务端运行真实小七实体并完成寻路/挖掘/拾取/交付/战斗，不模拟玩家输入、不修改玩家背包（交付通过正常背包接口放入并广播）；玩家角色始终可自主操作。
- 多人服务器若未安装本模组，客户端退化为本地幽灵，只提供跟随/待命/探索/聊天，不进行采集、挖掘或战斗；联机使用时应遵守目标服务器规则。

## 常见问题

- **游戏里看不到小七**：单人世界登录/重生后由 `CompanionServer.ensureCompanion` 自动生成；确认已安装新版模组 jar（旧版是客户端幽灵）。
- **聊天有回复但不动**：检查启动器版本是否包含 `action/target/count` 协议，以及小七是否处于 `stop` 模式或距离过远（距离 > 16 格跟随模式会自动传送；也可说「过来」触发 `come` 立即传送）。
- **合成失败提示 3×3**：随身 2×2 合成不了需要工作台的配方；Fabric 1.21.4 版暂时只提示不会合成，1.20.1/1.21.1 已支持服务端 2×2 合成。
- **智谱请求报 4xx**：确认 Base URL 填 `https://open.bigmodel.cn/api/paas/v4`、模型建议 `glm-5.4`，并在设置页用「测试」按钮检查 Key；`ai.rs` 会自动补全 `/chat/completions`。
