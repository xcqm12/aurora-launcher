# OpenAI 兼容聊天接口与消息格式

<cite>
**本文引用的文件**
- [ai.rs](file://src-tauri/src/ai.rs)
- [api.ts](file://src/api.ts)
- [AuroraCompanionMod.java](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java)
- [XiaoqiEntity.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java)
- [XiaoqiMod.java](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java)
</cite>

## 目录

1. [简介](#简介)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [详细组件分析](#详细组件分析)
6. [依赖关系分析](#依赖关系分析)
7. [性能考虑](#性能考虑)
8. [故障排查指南](#故障排查指南)
9. [结论](#结论)

## 简介

本文面向 Aurora 启动器中的 AI 伙伴「小七」，说明其内置 OpenAI 兼容聊天接口的实现方式、请求与响应格式、配置获取与校验流程、超时策略以及异常分支。该接口由 Rust 侧的本地回环服务接收游戏内的对话事件，再通过 Tauri 暴露给前端 TypeScript 调用；同时解释模组如何通过系统属性把端口和令牌注入游戏进程，以及对话上下文历史如何以玩家为单位累积在本地记忆中。

该文档不直接粘贴大段源码，而是通过文件路径引用实现位置，方便开发者快速定位对应代码。

## 项目结构

AI 相关能力分布在三个层次：

| 层次 | 文件 | 职责 |
|---|---|---|
| Rust 后端 | `src-tauri/src/ai.rs` | 本地 TCP 回环服务、鉴权、路由、记忆存储、OpenAI 兼容请求发送 |
| 前端类型与封装 | `src/api.ts` | 暴露 `aiSettings`、`aiSaveSettings`、`aiTestChat`、`aiInstallCompanion` 等命令 |
| Minecraft 模组 | `mod/companion/` 与 `mod/companion-exp/` | 注册客户端实体、提供观察事件来源、通过 JVM 参数获取回环地址 |

```mermaid
graph TB
    UI["Tauri 前端<br/>src/api.ts"]
    Runtime["Rust Tauri 服务<br/>src-tauri/src/ai.rs"]
    MCP["Minecraft Companion 模组<br/>mod/companion / mod/companion-exp"]
    Model["OpenAI 兼容模型服务"]

    UI --> Runtime
    MCP --> Runtime
    Runtime --> Model
```

**图表来源**
- [ai.rs:201-360](file://src-tauri/src/ai.rs#L201-L360)
- [api.ts:202-330](file://src/api.ts#L202-L330)
- [AuroraCompanionMod.java:1-17](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java#L1-L17)
- [XiaoqiMod.java:1-34](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java#L1-L34)

**小节来源**
- [ai.rs:1-120](file://src-tauri/src/ai.rs#L1-L120)
- [api.ts:200-340](file://src/api.ts#L200-L340)
- [XiaoqiMod.java:1-34](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java#L1-L34)

## 核心组件

### Rust 端 AI 运行时

`ai.rs` 定义了一个进程级 `OnceLock` 持有的运行态，包含监听端口、随机令牌和停止标志。首次请求时绑定 `127.0.0.1:0`，取出操作系统分配的本地端口，生成随机安全令牌，并在独立线程中进入接受循环；后续同一实例会复用已有监听器和令牌。

该模块还负责：

- 向 Java 进程传递 `-Daurora.ai.port`、`-Daurora.ai.token`、`-Daurora.ai.player` 三个 JVM 系统属性。
- 为 MCP 模组选择 Fabric 或 Forge 发行包，并进行下载、大小检查、JAR 签名校验。
- 以 SHA256 的玩家名称摘要作为本地记忆文件名。

**小节来源**
- [ai.rs:1-120](file://src-tauri/src/ai.rs#L1-L120)
- [ai.rs:145-190](file://src-tauri/src/ai.rs#L145-L190)

### 前端 API 封装

`api.ts` 导出前端可直接调用的对象。其中与 AI 对话相关的部分包括：

| 方法 | 返回类型 | 用途 |
|---|---|---|
| `aiSettings` | `AiSettingsView` | 读取当前 AI 名称、BaseURL、模型名、Key 是否已设置 |
| `aiSaveSettings` | `AiSettingsView` | 保存启用状态、BaseURL、模型名、API Key、伙伴名称 |
| `aiTestChat` | `AiReply` | 发送测试消息并返回小七的回复 |
| `aiInstallCompanion` | `string` | 按实例加载器和版本安装 Companion 模组 |

对应的请求体类型位于同一文件中：

| TypeScript 类型 | 字段 | 含义 |
|---|---|---|
| `AiSettingsView` | `enabled`、`base_url`、`model`、`key_set`、`name` | 服务端返回的 AI 设置视图 |
| `AiSettingsInput` | `enabled`、`base_url`、`model`、`key`、`name` | 前端提交的新设置 |
| `AiReply` | `reply` | AI 文本回复 |

**小节来源**
- [api.ts:202-235](file://src/api.ts#L202-L235)
- [api.ts:424-440](file://src/api.ts#L424-L440)

### Minecraft 侧入口与实体

`AuroraCompanionMod.java` 是 Fabric 客户端模组的空初始化入口，主要负责打印加载日志；实际驱动逻辑位于客户端侧。

`XiaoqiMod.java` 注册名为 `mcne:xiaoqi` 的 `Misc` 实体类型和实体属性。实体被声明为只在客户端存在的幽灵假玩家，因此服务端不可见，可跨服务器使用。

`XiaoqiEntity.java` 覆盖移动与朝向更新，使“小七”根据每 tick 设置的锚点平滑跟随，可选择面向玩家。它不提供原版 AI，也不参与物理、重力或受伤逻辑，从而避免干扰世界状态。

**小节来源**
- [AuroraCompanionMod.java:1-17](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java#L1-L17)
- [XiaoqiMod.java:1-34](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java#L1-L34)
- [XiaoqiEntity.java:1-134](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L1-L34)

## 架构总览

下图展示从游戏内行为到 AI 回复的完整链路。游戏模组通过系统属性获得回环端口与令牌；Rust 端服务处理鉴权后，把玩家动作和聊天输入转换为系统提示词与用户消息，发送给 OpenAI 兼容接口；最后把回复发回前端或游戏内。

```mermaid
sequenceDiagram
    participant Game as "Minecraft 游戏"
    participant Mod as "Aurora Companion 模组"
    participant Local as "Rust 本地回环服务"
    participant Tauri as "Tauri 前端封装"
    participant LLM as "OpenAI 兼容接口"

    Game->>Mod: 产生玩家操作或 #ai 指令
    Mod->>Local: 通过 -Daurora.ai.port 连接 127.0.0.1:port
    Local->>Local: 校验 Authorization Token
    Local->>Local: 解析 /chat 或 /observe
    Local->>LLM: POST chat/completions 或 v1/chat/completions
    LLM-->>Local: JSON 返回 choices/0/message/content
    Local-->>Mod: { reply } 或 { greeting }、{ remark }
    Mod-->>Game: 在小七界面显示回复
    Tauri->>Local: ai_test_chat message
    Local->>LLM: 使用相同 BaseURL、Model 与 API Key
    LLM-->>Tauri: AiReply.reply
```

**图表来源**
- [ai.rs:230-360](file://src-tauri/src/ai.rs#L230-L360)
- [ai.rs:520-620](file://src-tauri/src/ai.rs#L520-L620)
- [api.ts:426-437](file://src/api.ts#L426-L437)

## 详细组件分析

### 本地回环服务与请求路由

`ensure_server` 负责保证 AI 服务正在运行。如果已有未停止的运行态，则直接生成 JVM 参数返回；否则创建新的监听器、令牌和停止原子标志，并把接受循环放入线程中运行。`jvm_args` 只返回三个单个 `-Dkey=value` 参数，防止 JVM 把端口号误识别为主类。

`accept_loop` 持续接受连接，每个连接通过 `handle_connection` 独立处理。连接层的读取超时为 15 秒；请求行解析完成后，会逐行读取头部，提取 `Content-Length` 和 `Authorization: Bearer <token>`。正文长度上限为 256 KiB，超出直接返回 413。

**小节来源**
- [ai.rs:96-145](file://src-tauri/src/ai.rs#L96-L145)
- [ai.rs:201-270](file://src-tauri/src/ai.rs#L201-L270)

#### HTTP 路由与状态码

| 路由 | 触发场景 | 请求关键字段 | 成功响应 | 失败响应 |
|---|---|---|---|---|
| `/hello` | 进入游戏世界 | `singleplayer`、`player` | `{ greeting }` | 鉴权失败、网络异常 |
| `/observe` | 记录玩家操作事件 | `eventsJson`、`position`、`player` | `{ remark }` | 鉴权失败、JSON 解析失败 |
| `/chat` | 玩家发起聊天 | `message`、`player` | `{ reply }` | 鉴权失败、模型返回错误 |
| 其他路径 | — | — | — | `{"error": "not found"}` |

所有本地响应统一由 `respond` 写出 `HTTP/1.1` 响应头，内容类型为 `application/json`，并关闭连接。当前已知状态字段的语义如下：

| 状态码 | 含义 |
|---|---|
| 200 | 成功 |
| 401 | 缺少或未匹配 Bearer Token |
| 404 | 路由不存在 |
| 413 | 请求体超过 256 KiB |
| 503 | 服务即将关闭 |

**小节来源**
- [ai.rs:230-330](file://src-tauri/src/ai.rs#L230-L330)
- [ai.rs:332-352](file://src-tauri/src/ai.rs#L332-L352)

#### `/chat` 请求体与返回值

`/chat` 从 JSON 主体中提取 `player`（默认 `Player`）和 `message`。内部再把消息包装为一句“玩家对你说……”形式的指令，交给 `chat_reply` 生成最终提示词。

`chat_reply` 的关键处理逻辑如下：

```mermaid
flowchart TD
    Start(["开始"]) --> ReadSettings["读取 AI 设置"]
    ReadSettings --> DecryptKey["解密 ai_key"]
    DecryptKey --> EmptyKey{"AI Key 是否为空？"}
    EmptyKey -->|是| ErrNoKey["返回未配置密钥"]
    EmptyKey -->|否| LoadMemory["按玩家读取本地记忆"]
    LoadMemory --> BuildSystem["拼接系统设定和历史事件"]
    BuildSystem --> BuildPayload["构造 model、messages、max_tokens、temperature"]
    BuildPayload --> SendRequest["使用 http_client 发送 POST"]
    SendRequest --> Timeout{"40 秒内收到响应？"}
    Timeout -->|否| NetworkErr["返回网络或超时错误"]
    Timeout --> IsSuccess{"HTTP 是否成功？"}
    IsSuccess -->|否| HttpError["返回 HTTP 状态与 error.message"]
    IsSuccess -->|是| ExtractText["从 choices/0/message/content 取文本"]
    ExtractText --> TrimText["去掉首尾空白"]
    TrimText --> EmptyCheck{"文本是否为空？"}
    EmptyCheck -->|是| DefaultReply["返回默认提醒文本"]
    EmptyCheck -->|否| Done(["返回实际回复"])
    NetworkErr --> Done
    HttpError --> Done
    ErrNoKey --> Done
```

**图表来源**
- [ai.rs:520-620](file://src-tauri/src/ai.rs#L520-L620)

##### OpenAI 兼容请求体

Rust 构造的请求体包含以下关键字段：

| 字段 | 来源 | 说明 |
|---|---|---|
| `model` | `settings.ai_model` | 模型名称，例如 DeepSeek 系列或其他兼容命名 |
| `messages` | 固定数组 | 第一项为 `system`，第二项为 `user` |
| `max_tokens` | 常量 300 | 限制单条回复的最大 token 数 |
| `temperature` | 常量 0.8 | 控制回复随机性 |

其中 `messages[0].content` 由名字、玩家名、人格设定、行为规则、最近操作记录共同构成；`messages[1].content` 来自上游调用方传入的指令。

##### BaseURL 与终结点拼接

`chat_endpoint` 对配置的 `ai_base_url` 做简单规范化：先去掉末尾斜杠，再尝试解析 URL。如果已包含非根路径，则追加 `/chat/completions`；否则追加 `/v1/chat/completions`。这样既能兼容 `https://api.deepseek.com/v1/chat/completions`，也能兼容 `https://your-proxy/base/chat/completions`。

**小节来源**
- [ai.rs:480-520](file://src-tauri/src/ai.rs#L480-L520)
- [ai.rs:520-620](file://src-tauri/src/ai.rs#L520-L620)

#### `/observe` 与对话历史累积

`/observe` 用于让模组上报玩家游戏事件。它会从 `eventsJson` 字段中读取事件数组，并逐项提取 `type` 与 `detail`；若 `detail` 为空则跳过。新增事件会被追加到玩家记忆的 `events` 数组中，并在条目数量超过 60 时裁剪旧记录。

此外，主动吐槽有冷却保护：至少写入 3 个新事件，且距上次主动 remark 超过 240 秒，才会再次调用 AI 生成一句不超过 25 字的关心或调侃。评论成功后会通过 `ai-log` 事件通知前端。

历史事件读取时最多取最近 12 条形成可读字符串；而系统提示词中会加入最近 20 条历史，从而形成“短期记忆窗口”。

```mermaid
flowchart TD
    ObserveStart["收到 /observe"] --> LoadMemory["读取玩家记忆文件"]
    LoadMemory --> ParseEvents["解析 eventsJson 数组"]
    ParseEvents --> LoopEvent{"是否有有效事件？"}
    LoopEvent -->|无| SaveOnly["保存可能存在的旧数据"]
    SaveOnly --> NoRemark(["返回空 remark"])
    LoopEvent -->|有| Append["追加 type 与 detail"]
    Append --> CapCheck{"事件数是否超过 60？"}
    CapCheck -->|是| TrimOld["裁剪最早事件"]
    CapCheck -->|否| CoolDownCheck
    TrimOld --> CoolDownCheck{"累计超过 3 条且冷却结束？"}
    CoolDownCheck -->|否| SaveMemory["保存记忆"]
    SaveMemory --> NoRemark
    CoolDownCheck -->|是| UpdateLastRemark["记录 last_remark 时间戳"]
    UpdateLastRemark --> BuildPrompt["拼装最近 12 条事件 + 当前位置"]
    BuildPrompt --> CallReply["调用 chat_reply 生成 remark"]
    CallReply --> EmitLog{"是否返回有效文本？"}
    EmitLog -->|是| EmitNotice["触发 ai-log 主动 remark"]
    EmitLog -->|否| NoRemark
```

**图表来源**
- [ai.rs:360-478](file://src-tauri/src/ai.rs#L360-L478)

#### BaseURL、Model 与 API Key 的获取与校验

| 步骤 | 来源 | 处理方式 |
|---|---|---|
| 读取设置 | 应用设置 | `read_settings(app)` |
| 解密 Key | `auth::unprotect` | 使用 DPAPI 解密 `settings.ai_key` |
| 校验 Key | 调用层 | 明文为空时返回明确的“未配置 AI 接口密钥”错误 |
| BaseURL | `settings.ai_base_url` | 通过 `chat_endpoint` 自动补全后缀 |
| Model | `settings.ai_model` | 原样传入请求体 `model` 字段 |
| 名称 | `settings.ai_name` | 为空时使用默认名称“小七” |
| 网络代理 | `crate::http_client(app)` | 共享 Tauri 应用全局的网络客户端 |

API Key 仅保存在 Tauri 的加密应用中，不会写入日志；401 仅表示上游接口认证失败，而不是本端泄露 Key。

**小节来源**
- [ai.rs:520-620](file://src-tauri/src/ai.rs#L520-L620)

#### 错误码与异常分支

| 场景 | 本地状态码或错误形式 | 上层错误信息形态 |
|---|---|---|
| 无 Authorization 或缺失 Token | 401 | 上游调用层返回网络或接口异常 |
| 请求体超过 256 KiB | 413 | 直接返回 `body too large` |
| 服务已停止 | 503 | 返回 `shutting down` |
| 路由不存在 | 404 | 返回 `not found` |
| 上游返回 401 | 保持 HTTP 状态 | `HTTP 401：<error.message>` |
| 上游返回 404 | 保持 HTTP 状态 | `HTTP 404：<error.message>` |
| 上游请求阶段失败 | — | `请求 AI 接口失败：<reqwest 错误>` |
| 上游响应中无可用内容 | 仍为 200 | 返回默认提示文本 |

值得注意的是，`chat_reply` 在读取上游响应时，会把 JSON 反序列化中的失败转换为占位值，但不会让错误静默消失：只要 `status.is_success()` 为 false，就会组合出 `HTTP 状态码：error.message` 的错误串。这便于排查“Key 无效”“模型名不存在”等问题。

**小节来源**
- [ai.rs:250-330](file://src-tauri/src/ai.rs#L250-L330)
- [ai.rs:600-620](file://src-tauri/src/ai.rs#L600-L620)

### HTTP 请求示例

#### curl 调用本地回环服务

本地服务需要满足以下条件：

1. 目标地址为 `127.0.0.1:<aurora.ai.port>`。
2. Header 必须携带 `Authorization: Bearer <aurora.ai.token>`。
3. Content-Type 设为 `application/json`。
4. body 必须包含 `message` 和可选的 `player`。

```text
curl --location --request POST "http://127.0.0.1:PORT/chat" \
  --header "Authorization: Bearer YOUR_TOKEN" \
  --header "Content-Type: application/json" \
  --data "{\"player\":\"YourPlayerName\",\"message\":\"今天能帮我找到钻石矿吗\"}"
```

成功时返回：

```json
{
  "reply": "可以，我们先挖一层横向隧道，靠近水源处更容易看到黑石下面的亮灰方块。"
}
```

若 Token 无效：

```text
HTTP/1.1 401 Unauthorized
Content-Type: application/json
Content-Length: 21
Connection: close

{"error":"unauthorized"}
```

若路由不支持：

```text
HTTP/1.1 404 Not Found
Content-Type: application/json
Content-Length: 21
Connection: close

{"error":"not found"}
```

#### Rust reqwest 调用上游 OpenAI 兼容接口

Rust 侧使用 `chat_reply` 中的请求模式：通过 `crate::http_client(app)` 构建客户端，按 BaseURL 组装终结点，写入 `Authorization: Bearer <api_key>`，设置 40 秒超时，然后把整个 JSON 作为请求体发送。上游正常响应的关键字段路径为：

```text
/data/choices/0/message/content
```

#### 前端封装调用方式

`api.ts` 暴露的方法采用 Tauri `invoke` 方式调用 Rust 命令，调用顺序如下：

```mermaid
sequenceDiagram
    participant Page as "Tauri 页面"
    participant Api as "src/api.ts"
    participant TauriCore as "tauri-core invoke"
    participant Backend as "src-tauri ai.rs"

    Page->>Api: aiTestChat(message)
    Api->>TauriCore: invoke("ai_test_chat", { message })
    TauriCore->>Backend: ai_test_chat 命令
    Backend->>Backend: 读取设置、拼接 system 与 user 消息
    Backend->>Backend: 发送至 BaseURL + /chat/completions 或 /v1/chat/completions
    Backend-->>Page: AiReply.reply
```

**图表来源**
- [api.ts:426-437](file://src/api.ts#L426-L437)
- [ai.rs:520-620](file://src-tauri/src/ai.rs#L520-L620)

调用建议：

1. 先调用 `aiSettings` 判断 `key_set`。
2. 若未配置，引导用户填写 `base_url`、`model`、`name` 和 `key`。
3. 调用 `aiSaveSettings` 保存。
4. 再用 `aiTestChat` 验证 Key 和模型是否可用。

**小节来源**
- [api.ts:202-235](file://src/api.ts#L202-L235)
- [api.ts:426-437](file://src/api.ts#L426-L437)

### 模组如何触发聊天

Rust 侧 `ensure_server` 会输出 `-Daurora.ai.port`、`-Daurora.ai.token`、`-Daurora.ai.player` 三个 JVM 参数。游戏进程启动后，模组可通过这些属性获得本地回环地址和安全令牌，并把观察事件和对话请求发送到 `http://127.0.0.1:<port>`。

`/hello` 支持检测 `singleplayer`，用于区分单机和多人服务器；当玩家进入世界时，会生成一段一两句话的开场白，并要求不直接列出功能。模组中的 `XiaoqiEntity` 负责渲染与跟随，“小七”实体本身不包含任何网络逻辑，只呈现 AI 给出的位置和外观结果。

```mermaid
stateDiagram-v2
    [*] --> 未启动
    未启动 --> 运行中 : "ensure_server 绑定端口"
    运行中 --> 已关闭 : "stop 标志置位"
    运行中 --> 已关闭 : "服务退出"
    已关闭 --> 未启动 : "重启实例后重新建立"
```

**图表来源**
- [ai.rs:96-145](file://src-tauri/src/ai.rs#L96-L145)

**小节来源**
- [ai.rs:120-190](file://src-tauri/src/ai.rs#L120-L190)
- [AuroraCompanionMod.java:1-17](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java#L1-L17)
- [XiaoqiEntity.java:1-134](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiEntity.java#L1-L30)

### 配置面板与设置校验

`AiSettingsView` 反映当前状态：

| 字段 | 含义 |
|---|---|
| `enabled` | 是否启用 AI 伙伴 |
| `base_url` | OpenAI 兼容服务 BaseURL |
| `model` | 目标模型名 |
| `key_set` | API Key 是否已通过 DPAPI 落盘 |
| `name` | 伙伴称呼 |

`AiSettingsInput` 用于写入新值，其中 `key` 是可选项。前端应在保存前校验 `base_url` 不为空、`model` 不为空，并在保存后用 `aiTestChat` 做一次最小可用性验证。

**小节来源**
- [ai.rs:40-65](file://src-tauri/src/ai.rs#L40-L65)
- [api.ts:202-218](file://src/api.ts#L202-L218)

## 依赖关系分析

```mermaid
graph LR
    ApiTs["src/api.ts"]
    TauriRuntime["src-tauri/src/ai.rs"]
    Auth["src-tauri/auth.rs"]
    Settings["Rust 应用设置层"]
    Memory["玩家记忆 JSON"]
    ModelService["OpenAI 兼容接口"]

    ApiTs --> TauriRuntime
    TauriRuntime --> Auth
    TauriRuntime --> Settings
    TauriRuntime --> Memory
    TauriRuntime --> ModelService
```

**图表来源**
- [api.ts:424-440](file://src/api.ts#L424-L440)
- [ai.rs:1-15](file://src-tauri/src/ai.rs#L1-L15)
- [ai.rs:470-520](file://src-tauri/src/ai.rs#L470-L520)

关键依赖特征：

- `ai.rs` 直接依赖 `auth` 解密 API Key。
- 对话历史读写位于应用数据目录下的 `ai/memory/<玩家摘要>.json`。
- 对外网络请求通过统一的 `http_client(app)` 发出，因此受 Tauri 代理配置影响。
- MCP 模组通过 JVM 属性与服务解耦，不需要知道 BaseURL 与 API Key。

**小节来源**
- [ai.rs:455-520](file://src-tauri/src/ai.rs#L455-L520)
- [ai.rs:520-620](file://src-tauri/src/ai.rs#L520-L620)

## 性能考虑

| 方面 | 当前策略 | 影响 |
|---|---|---|
| 请求连接 | 每个 TCP 连接独立线程处理 | 适合少量对话并发，不会阻塞主服务循环 |
| 连接读取超时 | 15 秒 | 防止畸形请求长期占用读通道 |
| 上游请求超时 | 40 秒 | 防止单次 LLM 调用拖慢界面 |
| 请求体上限 | 256 KiB | 避免大体积模组上传或恶意 body 耗尽内存 |
| 历史记录上限 | `events` 最多 60 条 | 控制提示词长度与磁盘占用 |
| 主动 remark 冷却 | 至少 3 条新事件且 240 秒间隔 | 减少高频打扰和重复 LLM 调用 |
| 单条回复长度 | `max_tokens` 300 | 控制输出成本与网络耗时 |
| 附件下载 | Companion JAR 最大 4 MiB，强制 ZIP 头与 SHA256 校验 | 防止伪造模组或超大文件造成资源问题 |

优化建议：

1. 如果 LLM 平均延迟超过 40 秒，应优先检查代理链、DNS 和远端服务负载。
2. 对话频繁时建议合并 `/observe` 上报频率，避免短时间内反复唤醒系统级提醒。
3. 大量玩家同时对话会导致多个 LLM 请求并行；可根据部署规模降低 `temperature` 或收紧 `max_tokens`。

[本节为通用指导，不直接分析具体源码行]

## 故障排查指南

### Key 无效导致 401

**现象**

- 上游返回 `HTTP 401：<错误消息>`。
- 本地服务已成功鉴权并转发请求。
- 模型设置没有明显拼写错误。

**排查顺序**

1. 打开 `aiSettings`，确认 `key_set` 为 true。
2. 使用 `aiSaveSettings` 重新写入一次 Key，不要复制多余空格。
3. 使用 `aiTestChat` 执行最小化测试。
4. 若仍 401，说明问题在 API Key、代理重定向或上游账号配额，而非 `ai.rs` 本地鉴权。

**对应实现位置**

- `chat_reply` 中先解密 Key，再显式判断 Key 为空时的错误信息。
- 上游失败时组合 HTTP 状态码与 `error.message`。

**小节来源**
- [ai.rs:520-620](file://src-tauri/src/ai.rs#L520-L620)

### 模型名不匹配

**现象**

- 返回 `HTTP 404` 或上游模型不存在错误。
- `base_url` 正确，Key 正确，但请求体无法命中可用模型。

**排查顺序**

1. 核对 `AiSettingsView.model` 与实际支持模型完全一致。
2. 如果是国内镜像或自建代理，确认是否要求 `deepseek-chat`、`qwen-max` 等不同命名。
3. 检查 BaseURL 末端是否带有额外路径；`chat_endpoint` 会自动补上 `/chat/completions` 或 `/v1/chat/completions`。
4. 用 `aiTestChat` 对比不同 `model` 的值。

**小节来源**
- [ai.rs:480-520](file://src-tauri/src/ai.rs#L480-L520)

### 请求体缺失 messages 字段

**现象**

- `aiTestChat` 返回空回复或默认提示文本。
- 上游返回的内容无法通过 `choices/0/message/content` 取得。
- 上游返回 400 或 500，但本地错误只显示普通网络失败。

**原因**

`chat_reply` 始终写入 `model`、`messages`、`max_tokens`、`temperature`，因此正常分支不会出现 messages 为空。如果上游仍然报错，通常是第三方代理做了中间压缩、JSON 重写或丢弃部分字段。

**排查顺序**

1. 确认 `model` 属于该上游支持的模型列表。
2. 检查是否经过反向代理、企业网关或 WAF。
3. 使用 curl 直接向配置的 BaseURL 发送相同结构的消息体。
4. 观察上游返回的 `error.message`，它通常包含缺失字段的具体名称。

**小节来源**
- [ai.rs:520-620](file://src-tauri/src/ai.rs#L520-L620)

### 网络代理导致的连接失败

**现象**

- 返回 `请求 AI 接口失败：<错误>`。
- 浏览器或外部工具可以访问，但应用内超时。
- 长时间等待后 40 秒超时。

**排查顺序**

1. 确认 Tauri 设置中 `proxy` 字段指向可用代理。
2. 使用 `testProxy` 或外部命令验证同一代理能否解析 DNS、建立 TCP、完成 TLS。
3. 注意 40 秒超时发生在 `send().await` 之后；如果出现连接被拒绝、TLS 握手失败或 DNS 解析失败，都会在 reqwest 层抛出错误。
4. 如果 BaseURL 走代理域名，确认代理是否允许 HTTPS 升级。

**小节来源**
- [api.ts:204-215](file://src/api.ts#L204-L215)
- [ai.rs:520-620](file://src-tauri/src/ai.rs#L520-L620)

### 常见问题速查表

| 症状 | 最可能的根因 | 建议动作 |
|---|---|---|
| 401 Unauthorized | API Key 无效、账号过期、代理鉴权拦截 | 重置 Key 并用 `aiTestChat` 验证 |
| 404 Not Found | 模型不存在或 BaseURL 拼接异常 | 校正 `model`，检查 BaseURL 是否带尾斜杠 |
| Payload Too Large | 请求体超过 256 KiB | 减少历史事件或关闭不必要的日志上报 |
| Service Unavailable | 服务已关闭或停止标记置位 | 重新启动实例 |
| 网络失败 | 代理不可用、DNS、证书或上游拒绝 | 先测代理，再测 curl，再测应用内请求 |
| 总是返回默认提示文本 | 上游返回 JSON 中没有有效 content | 检查上游 `choices` 结构 |

[本节汇总排查流程，不再重复引用源文件行号]

## 结论

AI 伙伴「小七」的聊天能力以 Tauri 本地回环服务为核心：游戏模组通过 JVM 参数获得安全的本地回环地址，无需了解 AI 服务配置；Rust 层集中处理鉴权、历史记忆、BaseURL 拼接和上游错误归一；前端通过 `api.ts` 的命令封装完成设置、测试和交互。

要稳定使用该接口，需要重点关注四件事：API Key 是否有效、模型名是否与上游一致、请求体是否完整，以及代理是否能成功转发 OpenAI 兼容流量。只要这四个环节都校验通过，`/chat`、`/observe`、`/hello` 即可正常工作，并把轻量回复安全地送到玩家眼前。

[本节为总结，不直接分析具体源码文件]