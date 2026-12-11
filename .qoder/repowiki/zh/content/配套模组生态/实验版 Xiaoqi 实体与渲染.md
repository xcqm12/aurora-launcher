# 实验版 Xiaoqi 实体与渲染

<cite>
**本文引用的文件**   
- [mod/companion-exp/build.gradle](file://mod/companion-exp/build.gradle)
- [mod/companion-exp/gradle.properties](file://mod/companion-exp/gradle.properties)
- [mod/companion-exp/settings.gradle](file://mod/companion-exp/settings.gradle)
- [mod/companion-exp/src/main/resources/fabric.mod.json](file://mod/companion-exp/src/main/resources/fabric.mod.json)
- [mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java)
- [mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java)
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java)
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java)
- [mod/companion/build.gradle](file://mod/companion/build.gradle)
</cite>

## 目录

1. [简介](#简介)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [组件详细分析](#组件详细分析)
6. [依赖与装配耦合](#依赖与装配耦合)
7. [性能考量](#性能考量)
8. [常见问题排查](#常见问题排查)
9. [结论与部署建议](#结论与部署建议)

## 简介

`mod/companion-exp/` 是「小七」AI 伙伴的**实验性 Fabric Mod**。它在客户端世界生成一个“幽灵”实体，不依赖服务端、不与原版物理系统完全兼容，主要用于沙盒测试、新 Minecraft 版本验证、以及验证与启动器 AI 桥接逻辑。

它与 `mod/companion/` 正式版共享 Gradle + Loom + Fabric 基础工程形态，但在 Mod ID、打包产物名称、行为范围上保持独立。这种设计让实验特性不会干扰正式版发布流程，也能在失败时直接删除模块而不影响主线模组。

## 项目结构

### 目录与职责

| 层级 | 内容 | 职责 |
|---|---|---|
| 工程配置 | `build.gradle`、`gradle.properties`、`settings.gradle` | 声明 Loom 插件、Java 21、Fabric API、Mod ID、归档名称 |
| Mod 清单 | `src/main/resources/fabric.mod.json` | 声明 `client` 环境、入口类、依赖项 |
| 服务端与公共侧 | `XiaoqiMod`、`XiaoqiEntity` | 注册实体类型、属性、同步字段骨架；实体仅客户端可用 |
| 客户端侧 | `XiaoqiClient`、`XiaoqiRenderer` | 绑定渲染、进世界生成实体、聊天指令处理、本地跟随逻辑 |
| 纹理资源 | `assets/mcne/textures/entity/xiaoqi.png` | 专属皮肤纹理，由渲染器加载 |

### 工程与正式版对照

| 维度 | 实验版 `xiaoqi-companion` | 正式版 `aurora-companion` |
|---|---|---|
| 根项目名 | `xiaoqi-companion` | `aurora-companion` |
| Mod ID | `xiaoqi-companion`（清单） | `aurora-companion`（构建脚本） |
| Mod 内注册标识 | `mcne:xiaoqi` | 由正式版包管理 |
| 运行环境 | `client` | 通常为 `any` / 双端 |
| 主实体归属 | `me.aurora.companionexp` | 正式版对应包 |
| 导出 artifact 名 | `archives_base_name=xiaoqi-companion` | 由正式版构建配置决定 |
| 渲染管线 | 自定义 `PlayerModel Slim` 渲染器 | 由正式版实现 |
| 目标用途 | 沙盒、快速验证、特定版本试验 | 稳定玩家分发 |

```mermaid
graph TB
    Build["Gradle 工程<br/>fabric-loom-remap"] --> Settings["settings.gradle<br/>根项目名称 xiaoqi-companion"]
    Build --> Properties["gradle.properties<br/>Java 21 / Fabric API"]
    Build --> Manifest["fabric.mod.json<br/>id=xiaoqi-companion / environment=client"]
    Manifest --> MainMod["XiaoqiMod<br/>注册实体类型 mcne:xiaoqi"]
    Manifest --> ClientMod["XiaoqiClient<br/>客户端初始化"]
    MainMod --> Entity["XiaoqiEntity<br/>仅客户端存在的幽灵实体"]
    ClientMod --> Renderer["XiaoqiRenderer<br/>Slim 模型 + 专属皮肤"]
    ClientMod --> Bridge["本地 AI 桥<br/>HTTP Bearer 到启动器服务"]
```

**图表来源**  
- [mod/companion-exp/build.gradle:1-22](file://mod/companion-exp/build.gradle#L1-L22)
- [mod/companion-exp/gradle.properties:1-15](file://mod/companion-exp/gradle.properties#L1-L15)
- [mod/companion-exp/src/main/resources/fabric.mod.json:1-20](file://mod/companion-exp/src/main/resources/fabric.mod.json#L1-L20)

**分节来源**  
- [mod/companion-exp/build.gradle:1-82](file://mod/companion-exp/build.gradle#L1-L82)
- [mod/companion-exp/settings.gradle:1-9](file://mod/companion-exp/settings.gradle#L1-L9)
- [mod/companion-exp/gradle.properties:1-15](file://mod/companion-exp/gradle.properties#L1-L15)
- [mod/companion-exp/src/main/resources/fabric.mod.json:1-20](file://mod/companion-exp/src/main/resources/fabric.mod.json#L1-L20)

## 核心组件

### `XiaoqiMod`：Mod 入口与实体注册

`XiaoqiMod` 实现 Fabric `ModInitializer`，承担三件事：

1. 定义 Mod 内部命名空间为 `mcne`。
2. 使用 `ResourceLocation.fromNamespaceAndPath("mcne", "xiaoqi")` 注册 `EntityType<XiaoqiEntity>`。
3. 在 `onInitialize` 中把实体默认属性注入 Fabric 默认属性注册表。

它不承载业务逻辑；真正的交互放在客户端初始化阶段。

| 内容 | 含义 |
|---|---|
| Mod 标识 | `MOD_ID = "mcne"` |
| 实体资源位置 | `"mcne:xiaoqi"` |
| 实体类别 | `MobCategory.MISC` |
| 可见尺寸 | 宽 `0.6`，高 `1.85` |
| 客户端追踪距离 | `10` 格 |
| 存活策略 | `setPersistenceRequired()` 避免客户端自动清理 |
| 无重力 | `setNoGravity(true)` |
| 静默 | `setSilent(true)` |
| 无敌 | `setInvulnerable(true)` |

**分节来源**  
- [mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java:1-34](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java#L1-L34)

### `XiaoqiEntity`：客户端幽灵实体

`XiaoqiEntity` 继承 `Mob`，但刻意剥离原版生命体移动语义：

| 成员 | 作用 |
|---|---|
| `Mode` | 当前状态枚举：`FOLLOW`（跟随）、`STOP`（待命） |
| `anchor` | 目标锚点，由客户端每 tick 设置 |
| `lookingAtPlayer` | 是否持续面向玩家 |
| `tick()` | 计算平滑位移，最多每 tick 移动 `0.35` 格 |
| `aiStep()` | 覆盖为空，避免执行原版水、岩浆、移动等副作用 |
| `registerGoals()` | 不注册任何 AI 目标，避免冲突 |
| `isPushable()` / `canBeCollidedWith()` | 返回 `false`，不参与碰撞交换 |
| `defineSynchedData()` | 调用父类注册，避免缺少同步值时报错 |

**重要提醒**：该实体的数据帧并不包含完整 AI、血量或状态位。文档只记录实际实现——`sync` 部分只有父类必需的合成数据注册和空保存实现；具体 MCP 通道数据帧不在该模块中维护，因此其他程序不应假定 `mcne:xiaoqi` 的 NBT 或网络帧具有长期稳定的语义。

**分节来源**  
- [mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java:1-134](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L1-L134)

### `XiaoqiClient`：客户端注册与事件驱动

这是实验版的交互中枢。主要职责包括：

1. 通过 `EntityRendererRegistry.register` 绑定 `XiaoqiRenderer`。
2. 从 JVM 系统属性读取 AI 桥参数：
   - `mcne.ai.port` / `aurora.ai.port`
   - `mcne.ai.token` / `aurora.ai.token`
   - `mcne.ai.player` / `aurora.ai.player`
3. 在 `ClientPlayConnectionEvents.JOIN` 进入世界时生成实体，并可选发送 `/hello`。
4. 在 `ClientTickEvents.END_CLIENT_TICK` 中更新跟随锚点。
5. 在 `ClientSendMessageEvents.ALLOW_CHAT` 拦截以 `#ai` 开头的消息，优先按本地规则处理。
6. 非本地指令经 HTTP POST 发送到 `127.0.0.1:<port>/chat`，携带 `Bearer <token>`。

#### 聊天指令优先级

```mermaid
flowchart TD
    Start["收到 #ai 消息"] --> Local["检查本地规则"]
    Local --> Follow{"是否跟随相关"}
    Local --> Stop{"是否停下相关"}
    Local --> Come{"是否过来相关"}
    Local --> Look{"是否看我相关"}
    Follow --> SetFollow["切换跟随模式"]
    Stop --> SetStop["切换待命模式"]
    Come --> MoveHere["移动锚点到玩家位置"]
    Look --> StartLook["启动持续看玩家约 100 tick"]
    SetFollow --> ChatReply["返回提示语"]
    SetStop --> ChatReply
    MoveHere --> ChatReply
    StartLook --> ChatReply
    ChatReply --> End
    Look --> NotBridge{"AI 桥是否启用"}
    NotBridge -->|否| NoBridgeMessage["说明只能执行本地指令"]
    NotBridge -->|是| PostChat["POST 127.0.0.1:<port>/chat"]
    PostChat --> ApplyAction["按 action 应用 follow / stop / come / look"]
    ApplyAction --> End
    NoBridgeMessage --> End
```

**图表来源**  
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java:95-180](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L95-L180)

#### 数据请求格式

| 字段 | 方向 | 说明 |
|---|---|---|
| `player` | 请求 | 用户名，用于区分不同 MC 会话 |
| `message` | 请求 | 用户输入，不含 `#ai` 前缀 |
| `reply` | 响应 | 显示给玩家的回复文本 |
| `action` | 响应 | 控制实体行为，可选 `follow`、`stop`、`come`、`look` |

请求通过 `HttpClient.sendAsync` 发出，超时约 45 秒。若 Rust 启动器未监听端口，日志中会输出请求失败警告，且回退到空结果对象。

**分节来源**  
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java:1-200](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L200)
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java:201-280](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L201-L280)

### `XiaoqiRenderer`：自定义渲染

渲染器基于 `LivingEntityRenderer<XiaoqiEntity, PlayerRenderState, PlayerModel>`，使用 `PlayerModel` Slim 模型。

| 要素 | 实现方式 |
|---|---|
| 模型层 | `ModelLayers.PLAYER_SLIM` |
| 构造缩放 | `0.5f` |
| 实体状态类 | `PlayerRenderState` |
| 纹理地址 | `mcne:textures/entity/xiaoqi.png` |
| 名称 | 硬编码为 `小七` |
| 皮肤来源 | 本地资源，不请求皮肤服务器 |

该渲染器只绑定固定纹理，因此可以离线工作；但它也意味着皮肤外观只在资源目录中存在该图片时才正确。升级或删除纹理文件可能导致渲染回退或贴图缺失。

**分节来源**  
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java:1-40](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L1-L40)

## 架构总览

```mermaid
graph TB
    subgraph "客户端进程"
        Minecraft["Minecraft 客户端"]
        Events["Fabric 客户端事件"]
        Tick["ClientTickEvents"]
        ChatEvent["ALLOW_CHAT 拦截"]
        ClientInit["XiaoqiClient.onInitializeClient()"]
        Companion["XiaoqiEntity<br/>客户端幽灵实体"]
        Render["XiaoqiRenderer<br/>Slim 模型 + 本地皮肤"]
        Http["本地 HTTP 客户端"]
    end

    subgraph "启动器本地服务"
        Bridge["127.0.0.1:<port> /hello 与 /chat"]
        Ai["Rust 侧 LLM 或规则引擎"]
    end

    ClientInit --> Events
    Events --> Tick
    Events --> ChatEvent
    Tick --> Companion
    ChatEvent --> Companion
    Render --> Companion
    ChatEvent --> Http
    Http --> Bridge
    Bridge --> Ai
```

**图表来源**  
- [mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java:1-34](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java#L1-L34)
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java:1-200](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L200)
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java:1-40](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L1-L40)

## 组件详细分析

### 实体生命周期

```mermaid
stateDiagram-v2
    [*] --> 已注册 : "fabric.mod.json 加载"
    已注册 --> 已实例化 : "XiaoqiMod 注册 EntityType"
    已实例化 --> 已加入世界 : "ClientPlayConnectionEvents.JOIN"
    已加入世界 --> 每周期刷新 : "END_CLIENT_TICK"
    每周期刷新 --> 跟随模式 : "#ai 跟随"
    每周期刷新 --> 待命模式 : "#ai 停下"
    每周期刷新 --> 靠近 : "#ai 过来"
    每周期刷新 --> 注视模式 : "#ai 看我"
    注视模式 --> 跟随模式 : "lookTicks 归零"
    跟随模式 --> 待命模式 : "#ai 停下"
    待命模式 --> 跟随模式 : "#ai 跟随"
    每周期刷新 --> 已断开 : "DISCONNECT"
    已断开 --> 已移除 : "discard()"
    已移除 --> [*]
```

**图表来源**  
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java:70-115](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L70-L115)
- [mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java:15-34](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java#L15-L34)

### 跟随与锚点计算

每次客户端 tick，当处于跟随模式时，锚点按玩家视角偏移：

1. 取玩家朝向偏航角。
2. 向背后偏移约 2.0 格。
3. 向右肩偏移约 0.9 格。
4. Y 轴与玩家相同。
5. 传入 `setAnchor`，实体每 tick 最多平移 `0.35` 格，实现柔和移动。

注意：这是**客户端数学近似**，不是服务器权威物理。关闭渲染或在延迟高的情况下可能出现视觉延迟。

```mermaid
flowchart LR
    Yaw["玩家视角偏航角"] --> Back["后退 2.0 格"]
    Yaw --> Right["右侧 0.9 格"]
    Back --> Anchor["合成锚点"]
    Right --> Anchor
    Anchor --> Entity["实体 per-tick 平滑逼近"]
```

**图表来源**  
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java:117-155](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L117-L155)
- [mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java:70-115](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L70-L115)

### 命令处理与 AI 桥

| 指令关键词 | 本地处理 | 是否必须开启 AI 桥 |
|---|---|---|
| 跟随、跟着、跟上、follow | 切换到 FOLLOW | 否 |
| 停下、待命、stop、stay | 切换到 STOP | 否 |
| 过来、come | 立即移动到玩家坐标 | 否 |
| 看我、look | 启动约 100 tick 注视 | 否 |
| 其它文本 | 走启动器 AI 桥 | 是 |

如果 AI 桥未注入，其余指令只会提示无法连接。错误路径会打印请求失败日志，并在聊天中给出引导信息。

**分节来源**  
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java:95-180](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L95-L180)
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java:201-280](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L201-L280)

### 渲染管线

```mermaid
classDiagram
    class LivingEntityRenderer {
        +extractRenderState(entity, state, partialTick)
        +getTextureLocation(state)
    }

    class XiaoqiRenderer {
        +SKIN
        +XiaoqiRenderer(context)
        +createRenderState() PlayerRenderState
        +extractRenderState(entity, state, partialTick)
        +getTextureLocation(state) ResourceLocation
    }

    class XiaoqiEntity {
        +setAnchor(anchor)
        +setLookingAtPlayer(looking)
        +mode() Mode
    }

    LivingEntityRenderer <|-- XiaoqiRenderer
    XiaoqiRenderer ..> XiaoqiEntity : "渲染实体"
```

**图表来源**  
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java:1-40](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L1-L40)
- [mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java:1-134](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L1-L134)

### 与正式版的差异

| 差异点 | 实验版 | 正式版 |
|---|---|---|
| Mod ID | `xiaoqi-companion`（Fabric 清单） | `aurora-companion` |
| Mod 内实体注册命名空间 | `mcne` | 由正式版维护 |
| 运行环境 | 声明为 `client` | 更贴近可双端稳定运行 |
| 打包产物名 | `archives_base_name=xiaoqi-companion` | 由正式版构建脚本控制 |
| 实体存在方式 | 客户端幽灵假玩家 | 依正式版实现 |
| 稳定性 | 明确标注实验性质 | 对外发布目标 |
| API 契约 | 随开发演进，不承诺兼容 | 通常更稳定 |
| 适用场景 | 沙盒、版本验证、新功能探测 | 玩家正常使用 |

尽管两者构建风格接近——都是 Loom、`splitEnvironmentSourceSets`、`minecraft`、`fabric-api`、Java 21 ——但它们是两个独立 Mod。安装实验版不会影响正式版 Mod ID 的运行时组合；反之亦然。

**分节来源**  
- [mod/companion-exp/build.gradle:1-22](file://mod/companion-exp/build.gradle#L1-L22)
- [mod/companion-exp/gradle.properties:1-15](file://mod/companion-exp/gradle.properties#L1-L15)
- [mod/companion-exp/src/main/resources/fabric.mod.json:1-20](file://mod/companion-exp/src/main/resources/fabric.mod.json#L1-L20)
- [mod/companion/build.gradle:1-40](file://mod/companion/build.gradle#L1-L40)

## 依赖与装配耦合

### 依赖关系

| 依赖 | 用途 | 约束 |
|---|---|---|
| Fabric Loader | 游戏模组加载框架 | `>=0.16` |
| Minecraft | 目标游戏 | `~1.21.4` |
| Java | 编译和目标平台 | `>=21` |
| Fabric API | 事件、实体、渲染扩展点 | 任意匹配版本号 |
| Gson | JSON 请求与解析 | 来自 Fabric API / Mojang 库 |

编译选项固定为 Java Release 21，与源码注释中对齐实验项目实例一致。

### 装配与开关方式

| 装配层次 | 现状 | 开关建议 |
|---|---|---|
| Fabric 清单 | `environment="client"` | 仅加载到客户端 |
| Mod ID | `xiaoqi-companion` | 可通过 Fabric 模列表禁用，无需改动代码 |
| 生成时机 | JOIN 世界时 | 断线时删除实体，防止残留 |
| AI 功能 | `-Dmcne.ai.port` 与 `-Dmcne.ai.token` | 缺少这两个值即退回本地指令 |
| 跟随行为 | 始终受 tick 驱动 | 可通过停止指令暂停跟随 |
| 渲染 | 绑定到 `XiaoqiRenderer` | 禁用 Mod 后不再加载渲染器 |

推荐做法：

- **调试 AI 桥**：保留实验 Mod，注入端口与 token。
- **只测试跟随**：不注入 AI 桥，仅用 `#ai` 本地指令。
- **准备上线正式版**：关闭并删除实验 Mod，避免额外实体与 HTTP 重试开销。
- **多版本验证**：保留该 Mod，但不要与正式版一起作为生产包的一部分混发，除非确认 Mod ID 与资产路径不会冲突。

### 升级迁移注意事项

| 风险 | 说明 | 建议 |
|---|---|---|
| Mod ID 变更 | `xiaoqi-companion` 与 `mcne:xiaoqi` 是实验版契约 | 升级前先备份世界存档；不要把实验版当作永久 Mod ID 迁移 |
| 纹理依赖 | 渲染需要 `mcne:textures/entity/xiaoqi.png` | 升级资源时要同时检查是否存在同名资源 |
| JVM 参数键 | 支持新旧两套键 | 升级到新的 `mcne.ai.*` 键，同时暂时保留旧键以便回退 |
| 聊天前缀 | `#ai` 是当前约定 | 升级后先验证指令是否能被拦截 |
| 网络协议 | `player`、`message`、`reply`、`action` 为当前格式 | 不要将此 API 视为稳定 SDK；升级后端后应先做回归 |
| 客户端追踪 | 跟踪半径 10 | 远距离可能提前卸载；如需稳定观察可适当调整注册设置 |
| 同步框架 | 只调用父类合成数据注册 | 不要依赖未实现的持久化字段 |

**分节来源**  
- [mod/companion-exp/gradle.properties:1-15](file://mod/companion-exp/gradle.properties#L1-L15)
- [mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java:15-34](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java#L15-L34)
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java:60-95](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L60-L95)
- [mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java:201-280](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L201-L280)

## 性能考量

实验版会增加客户端渲染和网络请求两类成本：

1. **每 tick 实体运动**：计算锚点和位置插值，对 CPU 占用很小，但会维持额外 entity 实例。
2. **渲染器开销**：每个世界实例最多一个实体，但仍会参与渲染循环。
3. **AI 桥请求**：长于普通聊天，可能达数十秒。请求失败会写日志；短时间内重复提问会被并发保护屏蔽。
4. **关注计数**：看玩家指令使用固定 `100 tick` 计数器，不会无限期增加开销。
5. **无原生 AI**：本体没有原版 AI 目标树，比完整生物轻量得多，但仍不属于空闲对象。

对于长时间挂机、低配设备或多账号并行运行的情况，建议在不需要时禁用该 Mod，或至少在调试结束后退出实验版本。

[本节为通用性能指导，不涉及特定代码片段]

## 常见问题排查

| 现象 | 可能原因 | 处理方法 |
|---|---|---|
| 聊天只出现本地提示 | 未注入 `mcne.ai.port` 或 `mcne.ai.token` | 在启动器参数中添加两个属性 |
| `/chat` 报错联系不上 AI | 启动器服务未监听或 token 错误 | 检查本地服务状态、端口和密钥配置 |
| 七小不移动 | 仍在待命模式或未生效 | 重新发送 `#ai 跟随`，确保世界已加入 |
| 七小瞬移 | 使用了 `#ai 过来` | 该指令直接重置位置，跟随模式下会使用锚点恢复 |
| 一直不看向玩家 | `lookTicks` 已归零 | 再次执行 `#ai 看我` |
| 模型颜色异常 | 缺少 `xiaoqi.png` 资源 | 恢复纹理或改用其他稳定模型路径 |
| 断开后仍残留 | 实体未在断开事件中删除 | 确认 `DISCONNECT` 事件仍有效，必要时重启游戏 |
| 与其他 Mod 冲突 | 实验 Mod 与正式版共存 | 分别测试，生产环境只保留一个 |

```mermaid
flowchart TD
    Problem["问题发生"] --> Type{"是哪一类问题"}
    Type -->|无 AI 桥| CheckParam["检查 mcne.ai.port / mcne.ai.token"]
    Type -->|指令无效| CheckMode["检查跟随 / 待命 / 注视状态"]
    Type -->|渲染异常| CheckSkin["检查 mcne 皮肤资源"]
    Type -->|网络失败| CheckBridge["检查本地服务与 Bearer token"]
    CheckParam --> Retry["重试 / 重新启动实例"]
    CheckMode --> TryCommand["发送对应指令"]
    CheckSkin["检查 mcne 皮肤资源"] --> Replace["替换或恢复资源"]
    CheckBridge["检查本地服务与 Bearer token"] --> Verify["验证 Rust 服务可用性"]
    Retry --> Solved["问题解决"]
    TryCommand --> Solved
    Replace --> Solved
    Verify --> Solved
```

[该图为概念性诊断流程，不对应单一源文件结构]

## 结论与部署建议

实验版 `mod/companion-exp` 的核心价值在于**隔离风险**：

- 它具有独立的 Fabric Mod ID `xiaoqi-companion` 和实体标识 `mcne:xiaoqi`。
- 它把 AI 能力包装在客户端钩子、本地 HTTP 请求和简单 `#ai` 指令后面。
- 它的实体只做客户端可见的跟随、停步、靠近、注视，不提供完整的网络同步与持久化。
- 它的渲染依赖本地皮肤纹理，便于离线验证，但也限制外部皮肤依赖。

**为什么不走正式版直连路径？**

因为当前实体验证涉及多个尚未稳定的环节：聊天指令语义、Rust AI 桥接口、本地皮肤纹理、客户端专属实体生命周期、以及与新版 Minecraft 的兼容性。将这些放进正式版会增加发布面、破坏稳定性边界，并要求上游保证跨版本网络与实体协议不变。而实验 Mod 允许在不改主线发布物的前提下快速试错。

**部署决策建议**

| 场景 | 建议 |
|---|---|
| 验证新版本 Minecraft 适配 | 启用实验 Mod，配合最小必要纹理与端口注入 |
| 内测 AI 对话 | 启用实验 Mod，并确保本地 AI 桥正常 |
| 生产服务器 | 不建议启用 |
| 生产客户端 | 仅在确需 AI 演示时启用，并准备禁用方案 |
| 日常稳定游玩 | 建议使用正式版；关闭实验 Mod |
| 持续集成与版本快照 | 可将实验 Mod 用于灰度测试，但不要发布为最终制品 |

最后一条关键原则：**不要把 `#ai`、`/chat`、`mcne:xiaoqi` 或当前渲染假设当作长期兼容 API。** 它们是实验阶段的临时契约。若后续要迁移到正式版，应在首次稳定后建立变更日志，并对 Mod ID、实体注册位置、纹理路径、聊天命令关键字与 AI 桥协议逐一记录。

[本节总结整体发现，不直接分析单一代码文件]