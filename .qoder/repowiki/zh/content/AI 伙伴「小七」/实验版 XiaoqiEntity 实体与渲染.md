# 实验版 XiaoqiEntity 实体与渲染

<cite>
**本文档引用的文件**   
- [XiaoqiEntity.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java)
- [XiaoqiClient.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java)
- [XiaoqiRenderer.java](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java)
- [XiaoqiMod.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java)
- [build.gradle](file://mod/companion-exp/build.gradle)
</cite>

## 目录

1. [引言](#引言)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [关键组件详解](#关键组件详解)
6. [依赖分析](#依赖分析)
7. [性能与可见性控制](#性能与可见性控制)
8. [实体行为示例](#实体行为示例)
9. [常见问题与调试方法](#常见问题与调试方法)
10. [结论](#结论)

## 引言

本技术文档说明实验版「小七」陪伴实体的客户端实现。小七是一个只在客户端生成的“幽灵假玩家”：它不跑原版 AI、不参与存档，位置由客户端每 tick 计算的锚点驱动；渲染使用 Slim 玩家模型加上内置的 `assets/mcne/textures/entity/xiaoqi.png` 皮肤纹理，因此不需要连接真实皮肤服务器或携带正版玩家 ID。

读者可以在不理解 Minecraft Fabric 源码的情况下理解以下要点：

- 服务端只注册实体类型；实体在客户端世界生成并跟随玩家。
- 客户端负责生成实体、每 tick 更新锚点、注册 Renderer、响应本地指令。
- 渲染器把实体绑定到 Slim Player 模型和专属贴图。
- 可选启动器桥接支持通过本地 HTTP 协议向 Rust 侧发送聊天请求。

## 项目结构

实验模组位于 `mod/companion-exp`。公共逻辑放在 `src/main`，客户端逻辑放在 `src/client`。资源路径遵循 Forge / Fabric 通用约定：

```
mod/companion-exp
└── src
    ├── main
    │   ├── java/me/aurora/companionexp
    │   │   ├── XiaoqiMod.java
    │   │   └── XiaoqiEntity.java
    │   └── resources/assets/mcne/textures/entity
    └── client/java/me/aurora/companionexp
        ├── XiaoqiClient.java
        └── XiaoqiRenderer.java
```

其中资源命名空间为 `mcne`，贴图实际应放置于：

```
assets/mcne/textures/entity/xiaoqi.png
```

该贴图是实体皮肤，而不是普通纹理包中的 `player/` 目录贴图。

**章节来源**

- [XiaoqiMod.java:1-34](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java#L1-L34)
- [XiaoqiRenderer.java:1-40](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L1-L40)
- [build.gradle:1-82](file://mod/companion-exp/build.gradle#L1-L82)

```mermaid
graph TB
    Main["主要代码<br/>src/main"]
    ClientCode["客户端代码<br/>src/client"]
    Resources["资源文件<br/>assets/mcne"]
    EntityClass["XiaoqiEntity.java<br/>实体定义"]
    ModClass["XiaoqiMod.java<br/>实体类型注册"]
    ClientClass["XiaoqiClient.java<br/>客户端生命循环"]
    RendererClass["XiaoqiRenderer.java<br/>模型与贴图"]
    TextureFile["xiaoqi.png<br/>实体贴图"]
    BuildConfig["build.gradle<br/>Fabric Loom 配置"]

    Main --> EntityClass
    Main --> ModClass
    ClientCode --> ClientClass
    ClientCode --> RendererClass
    Resources --> TextureFile
    ModClass --> BuildConfig
    ClientClass --> ModClass
    RendererClass --> ModClass
    RendererClass --> TextureFile
    EntityClass --> ModClass
```

**图表来源**

- [XiaoqiMod.java:1-34](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java#L1-L34)
- [XiaoqiEntity.java:1-134](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L1-L134)
- [XiaoqiClient.java:1-200](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L200)
- [XiaoqiRenderer.java:1-40](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L1-L40)

## 核心组件

| 组件 | 所在路径 | 职责 |
|---|---|---|
| `XiaoqiMod` | `src/main/.../XiaoqiMod.java` | 定义模组 ID `mcne`、注册实体类型 `xiaoqi`、注册默认属性。 |
| `XiaoqiEntity` | `src/main/.../XiaoqiEntity.java` | 继承 `Mob`，提供跟随模式、锚点定位、朝向玩家、存活与合成数据空实现。 |
| `XiaoqiClient` | `src/client/.../XiaoqiClient.java` | 客户端生命周期：注册 Renderer、生成实体、每 tick 计算锚点、处理 `#ai` 命令、连接本地 AI 桥。 |
| `XiaoqiRenderer` | `src/client/.../XiaoqiRenderer.java` | 使用 Slim Player 模型，把 `textures/entity/xiaoqi.png` 作为实体纹理渲染。 |
| 贴图文件 | `src/main/resources/assets/mcne/textures/entity/xiaoqi.png` | 128×128 双层皮肤贴图，供实体直接使用。 |

**章节来源**

- [XiaoqiMod.java:1-34](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java#L1-L34)
- [XiaoqiEntity.java:1-134](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L1-L134)
- [XiaoqiClient.java:1-280](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L280)
- [XiaoqiRenderer.java:1-40](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L1-L40)

## 架构总览

小seven 的设计遵循“服务端轻量、客户端执行”的实验式思路：

1. 服务端只注册 `EntityType<XiaoqiEntity>` 和默认属性。
2. 实体属于 `MobCategory.MISC`，大小为宽 `0.6`、高 `1.85`，客户端追踪范围 `10`。
3. 进入世界时，客户端在玩家附近创建实体，并把它交给 `LivingEntityRenderer` 渲染。
4. 渲染器不读取真实玩家档案，而是固定返回 `mcne:textures/entity/xiaoqi.png`。
5. 每 tick 客户端把实体锚点设为玩家背后偏右侧，并允许本地命令切换到待命、靠近或看向玩家。

```mermaid
sequenceDiagram
    participant Game as "Minecraft 客户端"
    participant Client as "XiaoqiClient"
    participant Registry as "实体类型"
    participant World as "客户端世界"
    participant RenderReg as "Renderer 注册表"
    participant Renderer as "XiaoqiRenderer"

    Game->>Client: "加载客户端模组"
    Client->>RenderReg: "注册 XiaoqiRenderer"
    Game->>World: "加入世界"
    World->>Client: "JOIN 事件"
    Client->>Registry: "按 XIAOQI 创建实体"
    Registry-->>Client: "XiaoqiEntity"
    Client->>World: "addEntity"
    World->>Renderer: "使用 XiaoqiRenderer 渲染"
    loop "每 tick"
        Game->>Client: "END_CLIENT_TICK"
        Client->>Client: "计算玩家背后锚点"
        Client->>Renderer: "写入名称等渲染状态"
        Renderer->>Game: "绘制 Slim 模型与 xiaoqi.png"
    end
```

**图表来源**

- [XiaoqiMod.java:1-34](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java#L1-L34)
- [XiaoqiClient.java:1-200](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L200)
- [XiaoqiRenderer.java:1-40](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L1-L40)

## 关键组件详解

### `XiaoqiEntity`：实体类定义

`XiaoqiEntity` 继承 `Mob`，但没有使用原版 `PathfindingGoal` 系列 AI。它的运行方式可以理解为：

- 客户端每 tick 设置一个 `anchor` 目标位置。
- 每次 `tick()` 中，从当前位置平滑移动到锚点，最多步进 `0.35` 格。
- 当处于“看向玩家”状态时，把头部朝向玩家眼睛位置。
- 关闭重力、声音、碰撞、可推挤，使实体表现更像“伴随投影”。

关键点包括：

| 概念 | 说明 |
|---|---|
| 跟随模式 | 使用枚举 `FOLLOW` 和 `STOP` 控制行为开关。 |
| 锚点 | `setAnchor` 设置的 `Vec3` 是真实移动目标。 |
| 朝向 | `faceToward` 根据水平方向算出水平旋转角度，并按垂直距离计算竖直角度。 |
| 重力与体积 | 构造器中调用 `setNoGravity(true)`、`setInvulnerable(true)` 等。 |
| 属性 | `createAttributes()` 添加最大生命值和移动速度。 |
| 物理交互 | `isPushable()` 与 `canBeCollidedWith()` 均返回 `false`。 |
| 数据同步 | `defineSynchedData` 必须调用父类实现；读写 NBT 保留空实现。 |

```mermaid
classDiagram
    class Mob {
        +tick() void
        +position() Vec3
        +getYRot() float
        +setYRot(float) void
        +getX() double
        +setPos(double,double,double) void
        +level() Level
        +getNearestPlayer(...) Player
    }

    class XiaoqiEntity {
        +Mode mode
        +Vec3 anchor
        +boolean lookingAtPlayer
        +setAnchor(anchor) void
        +setMode(mode) void
        +setLookingAtPlayer(looking) void
        +tick() void
        +faceToward(target) void
        +isPushable() boolean
        +canBeCollidedWith() boolean
        +readAdditionalSaveData(tag) void
        +addAdditionalSaveData(tag) void
    }

    class Mode {
        <<enumeration>>
        FOLLOW
        STOP
    }

    XiaoqiEntity --|> Mob
    XiaoqiEntity --> Mode : "使用"
```

**图表来源**

- [XiaoqiEntity.java:1-134](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L1-L134)

**章节来源**

- [XiaoqiEntity.java:1-134](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L1-L134)

### `XiaoqiMod`：实体类型注册

`XiaoqiMod` 是主模组初始化入口之一，它负责：

1. 公开 `MOD_ID = "mcne"`。
2. 公开 `XIAOQI_ID = mcne:xiaoqi`。
3. 使用 `EntityType.Builder.<XiaoqiEntity>of(XiaoqiEntity::new, MobCategory.MISC)` 注册实体类型。
4. 设置尺寸 `0.6 × 1.85`。
5. 设置客户端追踪范围 `clientTrackingRange(10)`。
6. 在初始化回调中调用 `FabricDefaultAttributeRegistry.register`。

由于 `MobCategory.MISC` 不是常规生物类别，并且该实体不在服务端主动创建，因此它是一个适合“任意服务器都可显示”的客户端专属实体。

| 配置项 | 值 | 影响 |
|---|---|---|
| `MOD_ID` | `mcne` | 所有资源与实体标识的统一命名空间前缀。 |
| 实体 ID | `mcne:xiaoqi` | 实体类型注册键。 |
| 尺寸 | 宽 `0.6`、高 `1.85` | 影响包围盒大小，但不参与碰撞。 |
| 追踪范围 | `10` | 超出范围时实体不再在网络层推送给其他客户端。 |
| 类别 | `MobCategory.MISC` | 非标准生物，配合客户端特殊处理。 |

**章节来源**

- [XiaoqiMod.java:1-34](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java#L1-L34)

### `XiaoqiClient`：客户端特殊实体注册与跟随逻辑

`XiaoqiClient` 实现 `ClientModInitializer`，承担客户端全部运行时职责：

| 职责 | 触发点 | 结果 |
|---|---|---|
| 注册 Renderer | 客户端模组初始化 | 渲染引擎把 `XiaoqiMod.XIAOQI` 绑定到 `XiaoqiRenderer`。 |
| 读取启动器参数 | 客户端模组初始化 | 获取端口、token、玩家名；若缺失则提示只能使用本地命令。 |
| 加入世界 | `ClientPlayConnectionEvents.JOIN` | 标记在世界中，必要时重置 companion，尝试问候。 |
| 断开世界 | `ClientPlayConnectionEvents.DISCONNECT` | 清空状态并删除 companion。 |
| 每 tick 更新 | `ClientTickEvents.END_CLIENT_TICK` | 维护实体、计算锚点、切换面向。 |
| 处理聊天命令 | `ClientSendMessageEvents.ALLOW_CHAT` | 拦截以 `#ai` 开头的消息，交给本地规则或 AI 桥。 |

跟随锚点的计算方式是：

1. 取玩家当前俯仰角。
2. 把玩家位置向后移动约 `2.0` 格，再向右移动约 `0.9` 格。
3. 将 `anchor` 传给实体，实体在自身 `tick()` 中平滑移动。

如果启用 AI 桥，`#ai` 的其他内容会被序列化为 JSON，通过 HTTP 发送到 `127.0.0.1:<port>`。Rust 侧可以选择 LLM 回复或规则动作，并可通过 `action` 字段驱动跟随、停下、靠近、查看等行为。

```mermaid
flowchart TD
    Start["进入世界"] --> Join{"是否已接入 AI 桥"}
    Join -->|否| SayOffline["打印离线提示"]
    Join -->|是| SendHello["发送 /hello 请求"]
    SayOffline --> WaitTick["等待游戏 tick"]
    SendHello --> WaitTick
    WaitTick --> HasCompanion{"实体存在"}
    HasCompanion -->|否| Spawn["创建实体并放入世界"]
    HasCompanion -->|是| Move["计算跟随锚点并传入实体"]
    Spawn --> Move
    Move --> Command{"是否收到 #ai 命令"}
    Command -->|跟随| SetFollow["设置跟随模式"]
    Command -->|停下| SetStop["设置待命模式"]
    Command -->|过来| Come["锚点移到玩家处并传送"]
    Command -->|看我| Look["设置持续看玩家的状态"]
    Command -->|其他且未开启桥| OfflineWarn["提示仅支持本地命令"]
    Command -->|其他且开启桥| AskAI["发送到 AI 桥"]
    OfflineWarn --> WaitTick
    SetFollow --> WaitTick
    SetStop --> WaitTick
    Come --> WaitTick
    Look --> WaitTick
    AskAI --> WaitTick
```

**图表来源**

- [XiaoqiClient.java:1-280](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L280)

**章节来源**

- [XiaoqiClient.java:1-280](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L280)

### `XiaoqiRenderer`：模型与贴图渲染逻辑

`XiaoqiRenderer` 继承 `LivingEntityRenderer`，泛型类型为 `XiaoqiEntity`、`PlayerRenderState`、`PlayerModel`。其工作方式如下：

1. 构造器中传入 `PlayerModel`，使用 `ModelLayers.PLAYER_SLIM` 烘焙 Slim 模型。
2. 覆盖 `createRenderState()`，返回一个空的 `PlayerRenderState`。
3. 覆盖 `extractRenderState(...)`，把渲染名称写为“小七”。
4. 覆盖 `getTextureLocation(...)`，固定返回 `mcne:textures/entity/xiaoqi.png`。

这个设计的关键价值是：实体皮肤不再需要 `minecraft:default` 或 `skins` 服务；它直接从模组资源中读取贴图。

| 渲染要素 | 实现方式 |
|---|---|
| 模型 | Slim 玩家模型 `ModelLayers.PLAYER_SLIM`。 |
| 贴图路径 | `textures/entity/xiaoqi.png`。 |
| 渲染名称 | 固定在 `PlayerRenderState.name` 中显示为“小七”。 |
| 渲染器注册 | `XiaoqiClient.onInitializeClient()` 调用 `EntityRendererRegistry.register`。 |

```mermaid
classDiagram
    class LivingEntityRenderer {
        +createRenderState() T
        +extractRenderState(entity,state,partialTick) void
        +getTextureLocation(state) ResourceLocation
    }

    class XiaoqiRenderer {
        -SKIN ResourceLocation
        +XiaoqiRenderer(ctx)
        +createRenderState() PlayerRenderState
        +extractRenderState(entity,state,partialTick) void
        +getTextureLocation(state) ResourceLocation
    }

    class PlayerRenderState {
        +string name
    }

    class PlayerModel {
    }

    XiaoqiRenderer --|> LivingEntityRenderer
    XiaoqiRenderer --> PlayerRenderState : "创建和使用"
    XiaoqiRenderer --> PlayerModel : "渲染 Slim 模型"
```

**图表来源**

- [XiaoqiRenderer.java:1-40](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L1-L40)

**章节来源**

- [XiaoqiRenderer.java:1-40](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L1-L40)

## 依赖分析

构建系统使用 Fabric Loom，并将 `main` 与 `client` 源码集合并进同一个模组条目 `xiaoqi-companion`。Java 版本要求为 21；模组编译会同时产出 `sourceJar`。

```mermaid
graph TB
    Gradle["build.gradle"]
    Mappings["Mojang 官方映射"]
    FabricLoader["fabric-loader"]
    FabricApi["fabric-api"]
    Minecraft["minecraft"]
    XiaoqiMod["XiaoqiMod.java"]
    XiaoqiEntity["XiaoqiEntity.java"]
    XiaoqiClient["XiaoqiClient.java"]
    XiaoqiRenderer["XiaoqiRenderer.java"]

    Gradle --> Minecraft
    Gradle --> Mappings
    Gradle --> FabricLoader
    Gradle --> FabricApi
    FabricApi --> XiaoqiClient
    Mappings --> XiaoqiEntity
    Mappings --> XiaoqiMod
    FabricApi --> XiaoqiRenderer
    XiaoqiMod --> XiaoqiEntity
    XiaoqiClient --> XiaoqiMod
    XiaoqiClient --> XiaoqiEntity
    XiaoqiRenderer --> XiaoqiMod
```

**图表来源**

- [build.gradle:1-82](file://mod/companion-exp/build.gradle#L1-L82)
- [XiaoqiMod.java:1-34](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java#L1-L34)
- [XiaoqiClient.java:1-200](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L200)
- [XiaoqiRenderer.java:1-40](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L1-L40)

**章节来源**

- [build.gradle:1-82](file://mod/companion-exp/build.gradle#L1-L82)

## 性能与可见性控制

### 可见性控制

| 机制 | 作用 |
|---|---|
| `MobCategory.MISC` | 表示该实体不属于常规生物类别。 |
| `clientTrackingRange(10)` | 限制网络同步距离，减少多余推送。 |
| `setNoGravity(true)` | 防止无意义重力计算。 |
| `setSilent(true)` | 关闭声音播放。 |
| `setInvulnerable(true)` | 避免伤害判定开销。 |
| `setPersistenceRequired()` | 防止客户端 tick 期间被清理。 |
| `isPushable() == false` | 减少与其他实体物理互动计算。 |
| `canBeCollidedWith() == false` | 不产生实体碰撞。 |
| `aiStep()` 空实现 | 屏蔽原版移动、水、岩浆等移动逻辑。 |
| `registerGoals()` 空实现 | 不注册任何寻路或战斗 AI。 |

### 性能考虑

1. **实体数量最小化**  
   整个模组只维护一个 `companion` 引用。断开世界或重新加入世界时会先 `discard()` 旧实体。

2. **每 tick 更新成本较低**  
   客户端每 tick 只做一次位移差计算和可选的角度计算。位移上限为 `0.35`，避免每帧大幅瞬移。

3. **动画由 Model 控制**  
   渲染器没有额外自定义着色或几何体，因此渲染分支接近普通玩家。

4. **贴图固定单张**  
   渲染器始终返回同一张实体贴图，不会为每个实例创建动态纹理。

5. **网络层面受限**  
   客户端追踪范围为 `10`，并且服务端不主动生成实体。

6. **AI 桥有超时保护**  
   HTTP 请求使用较短连接超时，并通过 `CompletableFuture` 处理成功、异常与空回复。

**章节来源**

- [XiaoqiEntity.java:1-134](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L1-L134)
- [XiaoqiClient.java:1-280](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L280)
- [XiaoqiMod.java:1-34](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java#L1-L34)

## 实体行为示例

以下为可以直接用于测试的行为组合：

| 用户输入 | 本地实现 | 效果 |
|---|---|---|
| `#ai 跟随` | 设置 `Mode.FOLLOW` | 实体每 tick 回到玩家身后偏右锚点。 |
| `#ai 停下` | 设置 `Mode.STOP` | 实体保持当前锚点不动。 |
| `#ai 过来` | 把 `anchor` 设置为玩家位置并直接 `setPos` | 实体瞬移靠近玩家。 |
| `#ai 看我` | 设置 `lookTicks = 100` | 持续约一百个 tick 让实体面部朝向玩家。 |
| 未在启动器中注入端口或 token | 不转发远程 AI | 仅能执行上述本地命令。 |

`#ai` 命令的执行顺序是：

1. 判断是否以 `#ai` 开头。
2. 如果包含“跟随/停下/过来/看我”，立即执行本地规则。
3. 如果没有启动器桥，提示当前仅支持本地命令。
4. 否则封装 JSON 并调用 AI 桥 `/chat`，再把 `action` 转换回本地行为。

```mermaid
flowchart TD
    Chat["玩家输入 #ai"] --> Prefix{"是否以 #ai 开头"}
    Prefix -->|否| NormalChat["原样发送到聊天频道"]
    Prefix -->|是| Trim["去除前缀并解析问题"]
    Trim --> Follow{"是否跟随"}
    Follow -->|是| ApplyFollow["设置跟随模式"]
    Follow -->|否| Stop{"是否停下"}
    Stop -->|是| ApplyStop["设置待命模式"]
    Stop -->|否| Come{"是否过来"}
    Come -->|是| ApplyCome["锚点到玩家并立即传输"]
    Come -->|否| Look{"是否看我"}
    Look -->|是| ApplyLook["持续看向玩家一段时间"]
    Look -->|否| Bridge{"是否启用 AI 桥"}
    Bridge -->|否| NoBridge["提示仅可执行本地指令"]
    Bridge -->|是| Remote["发送给本地 Rust AI"]
    Remote --> Action{"是否存在 action"}
    Action -->|是| ApplyRemote["应用 follow / stop / come / look"]
    Action -->|否| Empty["返回空回复时提示走神"]
```

**图表来源**

- [XiaoqiClient.java:1-280](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L280)

## 常见问题与调试方法

### 贴图缺失或显示为黑块

可能原因与排查步骤：

| 现象 | 可能原因 | 检查方式 |
|---|---|---|
| 渲染为黑色方块或透明 | 贴图文件名拼写不一致 | 确认资源路径为 `assets/mcne/textures/entity/xiaoqi.png`。 |
| 完全看不到模型 | 贴图命名空间错误 | 渲染器使用的命名空间是 `mcne`。 |
| 贴图显示正确但比例异常 | 贴图像素尺寸不符合预期 | 建议保持 `128 × 128` 双层皮肤格式。 |
| 贴图加载失败但不报错 | 资源未被打包 | 确认资源位于 `src/main/resources` 下。 |
| 实体不存在导致没有渲染 | 客户端未创建实体 | 观察控制台日志是否打印“小七已生成”。 |

修复建议：

1. 确保 `XiaoqiRenderer` 中的贴图路径与资源路径一致。
2. 确保 `xiaoqi.png` 位于 `assets/mcne/textures/entity/` 内。
3. 不要把它放到普通玩家皮肤目录 `assets/*/skins/`，因为渲染器使用的是 `textures/entity/`。

### 闪烁或位置跳跃

闪烁常来自位置更新频率过高、朝向更新过于频繁，或与视角相机、遮挡剔除配合不佳。推荐调整方式：

1. 降低移动步长以减少视觉跳跃。当前每 tick 最大步长为 `0.35` 格，可按需求调低。
2. 仅在确实需要时才开启“看向玩家”模式，避免每 tick 计算面向。
3. 确保实体 `anchor` 与 `position()` 变化尽量平滑。
4. 如果贴图看起来闪烁，优先检查贴图尺寸是否符合双层皮肤规范。

### 遮挡、穿墙与无法看见

| 问题 | 解释 | 解决方法 |
|---|---|---|
| 站在墙后仍能隐约看到贴图 | 实体未参与正常实体碰撞，但仍然会执行简单渲染测试 | 不要依赖碰撞遮挡；把实体放在玩家身后。 |
| 实体穿过物体 | `canBeCollidedWith()` 返回 `false` | 这是预期行为，不应靠它阻挡地形。 |
| 距离远就消失 | 客户端追踪范围被设为 `10` | 提高 `clientTrackingRange`，或调整相机距离与视距。 |
| 在方块内部看不见 | 渲染面深度与方块重叠 | 调整实体 Y 轴偏移，保持在玩家脚底同高位置。 |
| 实体出现在错误维度 | 客户端在 `client.level` 上生成实体 | 保证 `spawnCompanion` 中的 level 始终是当前客户端世界。 |

### 调试方法

1. **查看控制台日志**  
   关注类似“AI 桥未注入”“小七已生成”“小七生成失败”等记录，它们可以直接反映启动器注入、实体生成与网络请求情况。

2. **验证启动器注入参数**  
   检查 JVM 参数中是否存在端口、token 与玩家名。缺少端口或 token 会使 AI 桥处于禁用状态，此时只能使用 `#ai 跟随` 等本地命令。

3. **验证实体是否正确生成**  
   在控制台搜索 `XiaoqiClient` 相关日志；如果只有初始信息而没有任何生成信息，通常说明 JOIN 事件未生效或世界对象为空。

4. **验证 Renderer 是否注册**  
   如果能看到实体但贴图缺失，请确认 `XiaoqiRenderer` 已通过 `EntityRendererRegistry.register` 注册。

5. **断点位置建议**  
   - `onInitializeClient()`：验证 Renderer 注册与启动器参数读取。
   - `ClientPlayConnectionEvents.JOIN`：验证实体是否在 JOIN 时被创建。
   - `onTick(...)`：验证锚点计算与 `lookTicks` 递减。
   - `handleCommand(String)`：验证指令是否落入本地规则或 AI 桥分支。
   - `post(path, body)`：验证 HTTP 请求 URL、Header 与返回值结构。

**章节来源**

- [XiaoqiClient.java:1-280](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiClient.java#L1-L280)
- [XiaoqiRenderer.java:1-40](file://mod/companion-exp/src/client/java/me/aurora/companionexp/XiaoqiRenderer.java#L1-L40)
- [XiaoqiEntity.java:1-134](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L1-L134)

## 结论

`XiaoqiEntity` 是一个典型的实验性客户端实体：它把真实移动交给 `XiaoqiClient` 计算的锚点，用轻量逻辑代替复杂 AI，并用固定的 Slim 模型和模组贴图完成可视化。对使用者而言，它的主要价值是“无需服务端配合即可在任何服务器显示”。

若需进一步稳定产品级表现，建议优先考虑以下改进：

1. 为贴图和名称加入统一资源常量或配置文件。
2. 把跟随距离与步长提取为可调配置。
3. 为 AI 桥增加重试策略与更清晰的失败分类。
4. 在实体远离玩家时显式延迟计算面向。
5. 使用独立的调试命令输出锚点、位置和视角向量，便于还原渲染异常。