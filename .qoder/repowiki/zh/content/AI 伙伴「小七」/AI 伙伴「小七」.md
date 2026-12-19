# AI 伙伴「小七」

<cite>
**本文档引用的文件**
- [ai.rs](file://src-tauri/src/ai.rs)
- [lib.rs](file://src-tauri/src/lib.rs)
- [launch.rs](file://src-tauri/src/launch.rs)
- [App.tsx](file://src/App.tsx)
- [api.ts](file://src/api.ts)
- [mod/companion](file://mod/companion)
- [mod/companion-forge](file://mod/companion-forge)
- [mod/companion-exp](file://mod/companion-exp)
</cite>

## 目录

1. [简介](#简介)
2. [整体架构](#整体架构)
3. [启动器侧：本地回环 AI 服务](#启动器侧本地回环-ai-服务)
4. [智谱 GLM 与其他 OpenAI 兼容服务](#智谱-glm-与其他-openai-兼容服务)
5. [动作协议：action / target / count](#动作协议action--target--count)
6. [三端 Companion 模组](#三端-companion-模组)
7. [银铃（GLM 狐娘）模型与动画](#银铃glm-狐娘模型与动画)
8. [自动执行 CompanionBot](#自动执行-companionbot)
9. [模组自动安装与校验](#模组自动安装与校验)
10. [配置与安全边界](#配置与安全边界)
11. [常见问题](#常见问题)

## 简介

「小七」是 Aurora Launcher 的名称化 AI 伙伴，由两部分组成：

- **启动器侧（Rust + React）**：`src-tauri/src/ai.rs` 在 `127.0.0.1` 上启动本地回环 HTTP 服务，持有 API Key 并调用大模型；React 设置页负责选择服务商预设、填写 Key 与开关 AI。
- **游戏内模组（客户端）**：三个加载器版本 `mod/companion`（Fabric 1.21.1）、`mod/companion-exp`（Fabric 1.21.4）、`mod/companion-forge`（Forge 1.20.1）。模组创建只存在于客户端世界的幽灵实体小七，外观是「银铃 · GLM 狐娘」3D 模型，并在 `#ai` 对话后执行启动器解析出的动作。

与早期版本相比，当前版本的关键变化：

- 模型由占位实体/玩家皮肤升级为 GeckoLib 4.8.4 骨骼模型 + 双贴图网格层，带待机、走路、跑步、挖矿、敲打、浇水、攻击动画。
- `#ai` 不再只是聊天：启动器把玩家话语解析为 `collect / fight / craft / auto / follow / stop / come / look` 动作，模组通过玩家自己的客户端输入与数据包真实执行（收集材料、打怪、合成、自主游玩）。
- 新增智谱 BigModel（`glm-5.4`）预设与模型回退，同时兼容 DeepSeek 等 OpenAI 兼容接口。

## 整体架构

```mermaid
graph LR
    Player["玩家 #ai 消息"] --> Mod["Companion 模组（客户端）"]
    Mod -->|"POST /chat Bearer token"| Loop["ai.rs 本地回环服务 127.0.0.1"]
    Loop -->|"HTTPS OpenAI 兼容"| LLM["DeepSeek / 智谱 GLM 等"]
    LLM --> Loop
    Loop -->|"{reply, action, target, count}"| Mod
    Mod --> Bot["CompanionBot 自动执行"]
    Bot -->|"按键 / 挖掘 / 攻击 / 合成发包"| PlayerClient["本地玩家客户端"]
    Mod -->|"跟随锚点 / 动画"| Entity["XiaoqiEntity 银铃模型"]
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
| 4 | `come` | 过来、come | 无 |
| 5 | `look` | 看我、look | 无 |
| 6 | `craft` | 合成、制作、做一把、做一个、做点、craft、make a | 物品 ID（显式 `minecraft:` 优先，否则查 `CRAFT_TARGETS`，如木棍→`minecraft:stick`、工作台、木/石镐、木/石剑、火把、箱子、熔炉等） |
| 7 | `fight` | 打怪、攻击、战斗、杀怪、打僵尸、怪物、fight、attack、kill | 无 |
| 8 | `collect` | 收集、采集、砍树、挖矿、挖石头、挖方块、拾取、collect、gather、mine | `log / stone / coal_ore / iron_ore / diamond_ore / dirt / sand` 等 |
| — | `none` | 其余聊天 | 仅聊天 |

- 数量解析 `first_number` 读取话语里的第一个正整数并夹在 `1..=64`；`craft` 缺省为 1，`collect` 缺省为 4。
- `craft` 若既没有显式 `minecraft:` 物品 ID 也没有命中 `CRAFT_TARGETS`，则降级为 `none` 纯聊天。
- `plan_action` 生成 `AiAction`，其 `describe()` 会写进给 LLM 的指令，要求模型用一两句话确认正在执行，不再拒绝或推辞。
- 当 `action != none` 时，模组在客户端线程调用 `CompanionBot.handleAction(action, target, count)`。

## 三端 Companion 模组

| 变体 | 目录 | Mod ID / 实体 ID | MC / 加载器 | 模型实现 |
| --- | --- | --- | --- | --- |
| Forge 1.20.1 | `mod/companion-forge` | `aurora_companion` / `aurora_companion:xiaoqi` | Forge 47.4.x | GeckoLib 4.8.4 Forge（另装依赖） |
| Fabric 1.21.1 | `mod/companion` | `aurora-companion` / `aurora-companion:xiaoqi` | Fabric Loader 0.20.x | GeckoLib 4.8.4 Fabric（JiJ 内置） |
| Fabric 1.21.4 | `mod/companion-exp` | `mcne` / `mcne:xiaoqi` | Fabric Loader 0.20.x | GeckoLib 4.8.4 Fabric（JiJ 内置） |

共同点：

- 纯客户端幽灵实体：不跑原版 AI、不受重力/伤害、不参与存档，位置由客户端每 tick 的跟随锚点驱动。
- 实体 id 固定为 `95270001`；跟随锚点为玩家身后约 2.2 格、右肩侧约 0.9 格。
- `#ai` 前缀消息被聊天拦截并转发本地 `/chat`，普通聊天继续发送并作为观察素材。
- 位于 `environment=client`，`Fabric` 两版通过 `FabricDefaultAttributeRegistry` 注册属性；Forge 通过 `EntityAttributeCreationEvent` 注册。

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

## 自动执行 CompanionBot

`CompanionBot` 在三端各自维护一份实现（包名随模组变化），对外入口相同：`handleAction(action, target, count)`、`tick(Minecraft)`、`reset()`。

| Task | 行为 |
| --- | --- |
| `COLLECT` | 在玩家周围半径 14 格内按 BlockTags 找最近目标方块（`LOGS`、`BASE_STONE_OVERWORLD`、各类矿石、`DIRT`、`SAND` 等），用 `KeyMapping.setDown(true)` 控制 `keyUp/keyJump` 走向目标；到达后转向，调用 `gameMode.startDestroyBlock` / `continueDestroyBlock` 持续挖掘；方块破坏后走到掉落点拾取；小七播放 `mine` 动作。卡住 8 次检查周期后换目标。 |
| `FIGHT` | 找 16 格内最近的 `Monster`，距离 > 2.9 格时走近；靠近后 `lookAtPoint` 瞄准，攻击冷却 `getAttackStrengthScale(0.5F) >= 0.9F` 时调用 `gameMode.attack(player, target)` 与 `player.swing`，并让小七播放 `hammer` 攻击动作。生命值 ≤ 5 时撤退。 |
| `CRAFT` | 查找 2×2 可合成的目标物品配方，通过配方书发包摆放材料并点击结果槽 `QUICK_MOVE` 取出；循环制作直至达到数量。Fabric 1.21.4 使用 `RecipeDisplayId` 路径（详见实验版文档），1.21.1 与 Forge 使用 `RecipeHolder`。 |
| `AUTO` | 自主游玩循环：有怪先打（≤10 格），其次找原木砍 2 个，再找石头挖 2 个；物品栏满足条件时自动合成木棍（4 根）与工作台（1 个）。每轮动作结束冷却 40 tick；玩家生命值 ≤ 6 时退出自主模式。 |

通用机制：

- 任务超时 `20 * 45` tick。
- 移动采用 `walkToward`：水平到达阈值 + 高度差容忍（向上 3.0 / 向下 2.5），每 15 tick 检查位移，若无进展则累积 `stuckTicks` 并触发跳跃。
- 所有动作只调用本地玩家的客户端 API（`Minecraft.getInstance()`、`LocalPlayer`、`MultiPlayerGameMode`、`KeyMapping`），不直接改服务端规则；多人服务器中同样受目标服务器规则约束。

## 模组自动安装与校验

`ai::install_companion(app, instance_id)`：

1. 读取实例列表并按 `loader` + `minecraft_version` 选择 `COMPANION_PACKAGES` 中匹配项（`pick_companion_package`），匹配规则为 `loader` 相等且版本 `starts_with(version_prefix)`。**1.21.4 专用项排在 1.21 通用项之前**，避免 Fabric 1.21.4 误装 1.21.1 包。
2. 只允许 `https://github.com/...` 或 `objects.githubusercontent.com` 的下载地址。
3. 下载后校验 JAR 头 `PK`、体积上限与 SHA-256；校验失败直接中止。
4. 写入 `<实例目录>/mods/<filename>`（注意不是 `<实例目录>/game/mods`——启动器 `game_directory` 实际是实例根目录）。

当前发布包指向 v0.7.4.6 Release：

| 匹配 | 文件名 | 说明 |
| --- | --- | --- |
| Fabric 1.21.4 | `xiaoqi-companion-1.0.1.jar` | mod id `mcne` |
| Fabric 1.21.x | `aurora-companion-1.0.1.jar` | mod id `aurora-companion` |
| Forge 1.20.1 | `aurora-companion-forge-1.20.1-1.0.1.jar` | mod id `aurora_companion` |

## 配置与安全边界

- API Key 仅由 Rust 侧保存，桌面端使用 Windows DPAPI 加密；模组永远拿不到 Key，只拿到回环端口与一次性 Bearer token。
- 本地回环服务只监听 `127.0.0.1`，请求需携带 `Authorization: Bearer <token>`，避免其他本机程序或网页直接调用。
- 模组仅客户端运行，服务端不可见幽灵实体；收集/打怪/合成/自主游玩均为模拟玩家输入与发包，不注入、不修改游戏内存或服务端逻辑。
- 联机使用时应遵守目标服务器反作弊与规则；相关风险已写入 README 免责声明。

## 常见问题

- **游戏里看不到小七**：确认实例是单机存档（Forge 1.21.1 与 Fabric 1.21.1 的跟随实体仅在单人世界生成，实验版 1.21.4 任意世界均可）；确认启动器已开启 AI 且游戏由启动器启动（缺少 `-Daurora.ai.*` 参数时 `AuroraCompanionClient` 会直接保持沉默）。
- **聊天有回复但不动**：检查启动器版本为 v0.7.4.5 及以上（`/chat` 需要返回 `action/target/count`），且模组 jar 为新版（旧版只渲染 Allay/玩家皮肤、没有 CompanionBot）。
- **合成失败提示 3×3**：随身 2×2 合成不了需要工作台的配方；Fabric 1.21.4 通过客户端配方书查找 `RecipeDisplayId`，若服务器未同步该配方也会提示找不到。
- **智谱请求报 4xx**：确认 Base URL 填 `https://open.bigmodel.cn/api/paas/v4`、模型建议 `glm-5.4`，并在设置页用「测试」按钮检查 Key；`ai.rs` 会自动补全 `/chat/completions`。
