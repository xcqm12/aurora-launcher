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
2. [配置项与默认模型回退](#配置项与默认模型回退)
3. [终结点拼接规则](#终结点拼接规则)
4. [本地回环服务与命令封装](#本地回环服务与命令封装)
5. [对话请求体结构](#对话请求体结构)
6. [响应解析与异常分支](#响应解析与异常分支)
7. [动作解析与“不依赖辅助生成”的限制](#动作解析与不依赖辅助生成的限制)
8. [模组触发链路](#模组触发链路)
9. [HTTP 调用示例](#http-调用示例)
10. [常见问题排查](#常见问题排查)
11. [性能与超时策略](#性能与超时策略)
12. [结论](#结论)

## 简介

本文面向 Aurora 启动器中的 AI 伙伴「小七」，说明其内置的 OpenAI 兼容聊天接口实现：Rust 端如何构造并发送聊天请求、如何处理 BaseURL、Model 与 API Key、如何解析 `choices[0].message.content`，以及智谱 BigModel 的特殊默认模型与路径补全逻辑。同时记录前端 Tauri 命令封装、游戏内模组如何通过 JVM 参数发起请求，以及为什么当前的动作（follow / craft / collect 等）全部由 Rust 侧关键词路由完成，而不是交给大模型用 assistant prefill 或 `json_schema` 生成。

该文档不直接粘贴长源码块，而是通过精确的文件路径与行号引用实现位置，便于开发者对照阅读。

## 配置项与默认模型回退

### 配置字段

| 字段 | 来源 | 含义 | 备注 |
|---|---|---|---|
| `base_url` | `settings.ai_base_url` | OpenAI 兼容接口前缀 | 可为空；为空时使用 DeepSeek 默认值 |
| `model` | `settings.ai_model` | 目标模型名 | 用户留空时会按 BaseURL 自动填充 |
| `key` | `settings.ai_key` | DPAPI 加密落盘的 API Key | 解密后才用于上游认证 |
| `name` | `settings.ai_name` | 伙伴称呼 | 为空时回退为 `小七` |
| `enabled` | `settings.ai_enabled` | 是否启用 AI 伙伴 | 由 `AiSettingsView.enabled` 反映给前端 |

前端类型声明位于 `src/api.ts`：

| TypeScript 类型 | 关键字段 |
|---|---|
| `AiSettingsInput` | `enabled`、`base_url`、`model`、`key?`、`name` |
| `AiSettingsView` | `enabled`、`base_url`、`model`、`key_set`、`name` |
| `AiReply` | `reply` |

后端对应结构体也在同一模块中定义，其中 `AiSettingsView.key_set` 只表示密钥是否已通过 DPAPI 落盘，并不代表当前配置是否真正可用。

**小节来源**
- [ai.rs:36-52](file://src-tauri/src/ai.rs#L36-L52)
- [ai.rs:86-92](file://src-tauri/src/ai.rs#L86-L92)
- [api.ts:209-223](file://src/api.ts#L209-L223)

### 智谱 BigModel 的模型回退

智谱 BigModel 的 GLM 系列在 OpenAI 兼容模式下有两个特殊性：

1. 常量 `ZHIPU_BASE_URL` 固定为 `https://open.bigmodel.cn/api/paas/v4`；
2. 当用户把 BaseURL 设置为智谱域名、但没有填具体 `model` 时，应当回退到 `glm-5.4`。

因此存在以下辅助函数：

| 名称 | 作用 |
|---|---|
| `is_zhipu_base(base_url)` | 大小写不敏感地判断域名是否包含 `bigmodel.cn` |
| `default_model_for(base_url)` | 若命中智谱域名则返回 `glm-5.4`，否则返回 `deepseek-chat` |
| `effective_model(settings)` | 如果 `settings.ai_model` 非空就原样返回；否则交给 `default_model_for` 按 BaseURL 决定 |

测试断言覆盖的关键场景包括：

- 纯域名 `https://open.bigmodel.cn` → 使用 `glm-5.4`。
- `https://api.deepseek.com` → 使用 `deepseek-chat`。
- `ZHIPU_BASE_URL` 本身也能走到 `glm-5.4`。

需要强调的是：**只有 `model` 为空时才回退**。如果用户在设置面板显式填写了任何字符串，哪怕拼错，也会被原样发送给上游——这正是第 404 模型不存在问题的常见根因，排查时应优先核对 `AiSettingsView.model`。

**小节来源**
- [ai.rs:74-92](file://src-tauri/src/ai.rs#L74-L92)
- [ai.rs:675-680](file://src-tauri/src/ai.rs#L675-L680)

## 终结点拼接规则

`chat_endpoint(base_url)` 负责把用户配置的 BaseURL 转为完整聊天路径。其顺序如下：

1. 先去掉末尾 `/`。
2. 如果已经是 `/chat/completions`，则保持不动，不做二次拼接。
3. 尝试解析为 URL；若已带非空且非根路径，则在末尾追加 `/chat/completions`。
4. 若命中 `is_zhipu_base`（不含 `/chat/completions`），补充为 `/api/paas/v4/chat/completions`。
5. 其余情况补充为 `/v1/chat/completions`。

```mermaid
flowchart TD
    Start(["base_url"]) --> Trim["去除末尾斜杠"]
    Trim --> IsFull{"末尾已是 /chat/completions？"}
    IsFull -->|是| Keep["直接使用 base_url"]
    IsFull -->|否| Parse["reqwest::Url::parse"]
    Parse --> HasPath{"URL path 非空或非根？"}
    HasPath -->|是| AppendChat["base + /chat/completions"]
    HasPath -->|否| IsZhipu{"域名含 bigmodel.cn？"}
    IsZhipu -->|是| AppendPaaS["base + /api/paas/v4/chat/completions"]
    IsZhipu -->|否| AppendV1["base + /v1/chat/completions"]
```

测试用例验证了四组行为：

| 输入 | 期望输出 |
|---|---|
| `https://api.deepseek.com` | `.../v1/chat/completions` |
| `https://open.bigmodel.cn/api/paas/v4` | `.../api/paas/v4/chat/completions` |
| `https://open.bigmodel.cn/api/paas/v4/chat/completions` | 原值 |
| `https://open.bigmodel.cn` | `.../api/paas/v4/chat/completions` |

这一设计使三种填写方式都能工作：

- 只填域名，例如 `https://open.bigmodel.cn`。
- 填基础前缀，例如 `https://open.bigmodel.cn/api/paas/v4`。
- 直接填完整 Chat Completions 路径，用于自建代理或其他兼容网关。

**图表来源**
- [ai.rs:655-673](file://src-tauri/src/ai.rs#L655-L673)
- [ai.rs:944-968](file://src-tauri/src/ai.rs#L944-L968)

## 本地回环服务与命令封装

### Rust 运行态

`RUNTIME` 是一个进程级 `OnceLock<Mutex<Option<Arc<AiRuntime>>>>`，保证一个 Tauri 实例最多监听一个本地端口、共用一个安全令牌和停止标志。`ensure_server(app, player)` 的行为是：

- 如果已有未停止的运行态，直接返回 `-Daurora.ai.port`、`-Daurora.ai.token`、`-Daurora.ai.player` 三个 JVM 参数。
- 否则绑定 `127.0.0.1:0` 取操作系统分配的本地端口，生成随机 Token，放入线程运行的 `accept_loop`，并通过 `app.emit("ai-log", ...)` 通知前端服务就绪信息。

`jvm_args` 强制使用单个 `-Dkey=value` 形式：注释明确指出，拆分元素会导致端口号被 JVM 误认为主类名，从而让 Java 进程退出。

**小节来源**
- [ai.rs:145-190](file://src-tauri/src/ai.rs#L145-L190)

### 前端命令封装

`src/api.ts` 的 `api` 对象导出四个 AI 相关命令：

| 方法 | Tauri 命令 | 参数 | 返回 |
|---|---|---|---|
| `aiSettings()` | `ai_get_settings` | 无 | `AiSettingsView` |
| `aiSaveSettings(settings)` | `ai_save_settings` | `AiSettingsInput` | `AiSettingsView` |
| `aiTestChat(message)` | `ai_test_chat` | `{ message }` | `AiReply` |
| `aiInstallCompanion(instanceId)` | `ai_install_companion` | `{ instanceId }` | `string`（安装日志） |

推荐调用顺序为：读取设置 → 校验 `key_set` → 填写 `base_url` / `model` / `name` / `key` → `aiSaveSettings` → `aiTestChat` 做一次最小可用性验证。

**小节来源**
- [api.ts:493-496](file://src/api.ts#L493-L496)

## 对话请求体结构

### `/chat` 收到的请求

上游模组或测试入口通过 TCP 发给本机的 JSON 只需携带：

| 字段 | 类型 | 是否必填 | 默认行为 |
|---|---|---|---|
| `player` | string | 可选 | 未提供时取 `"Player"` |
| `message` | string | 必需 | 实际指令 |
| `singleplayer` | boolean | 可选 | `/hello` 场景区分单机/多人 |
| `eventsJson` | string | 可选 | `/observe` 事件数组的 JSON 字符串 |

Rust 侧先把所有字段按 `Value` 反序列化失败降级到 `Null`，再逐步 `.get().and_then(as_str)` 取出；任何一层缺失都静默回退默认值，不会在请求层抛错。

### `/chat` 向 LLM 发出的真实请求

进入 `/chat` 后，内部会先用 `plan_action(message)` 做关键词路由；若结果不是 `none`，会把玩家话语连同动作描述拼装成一条更明确的 user 指令；`none` 则包装成 `玩家对你说：「{message}」。请回应。`。随后由 `chat_reply` 发出最终请求。

| 请求字段 | 取值来源 | 说明 |
|---|---|---|
| `model` | `effective_model(&settings)` | 空模型名才会按 BaseURL 回退 |
| `messages` | 定长数组 | 第一项 `system`，第二项 `user` |
| `max_tokens` | 字面量 `300` | 限制单条回复长度 |
| `temperature` | 字面量 `0.8` | 控制随机性 |
| Authorization | `bearer_auth(key.trim())` | Key 为空时不写入 header |

`system` 内容包含名字、玩家名、人格设定、“不要代码块/列表”的规则、可执行动作清单，以及最近 20 条操作记录的聚合文本；`user` 内容是上游传入的指令。

```mermaid
sequenceDiagram
    participant Mod as "Minecraft 模组"
    participant Local as "本地回环服务"
    participant Plan as "plan_action 规则路由"
    participant Reply as "chat_reply"
    participant Model as "OpenAI 兼容接口"

    Mod->>Local: POST { player, message }
    Local->>Plan: plan_action(message)
    Plan-->>Local: AiAction(action,target,count)
    alt action == "none"
        Local->>Local: 组装 "玩家对你说…请回应"
    else action != "none"
        Local->>Local: 加入动作描述与确认提示
    end
    Local->>Reply: chat_reply(player, instruction)
    Reply->>Reply: effective_model + chat_endpoint
    Reply->>Model: POST { model, messages, max_tokens, temperature }
    Model-->>Reply: { choices[0].message.content }
    Reply-->>Local: reply 或错误
    Local-->>Mod: { reply, action, target, count }
```

**图表来源**
- [ai.rs:360-478](file://src-tauri/src/ai.rs#L360-L478)
- [ai.rs:690-746](file://src-tauri/src/ai.rs#L690-L746)

### `messages` 的累积方式

历史消息并不是把整份记忆塞进 `messages`，而是：

1. `recent_events_text(&memory, 20)` 从玩家记忆文件中抽取最近 20 条事件的 `type:detail` 并以中文分号连接；
2. 这段文本作为 `system` 的一部分注入，形成“系统设定的短期记忆窗口”；
3. `/observe` 收到事件后，把新条目追加到 `events` 数组，超过 60 条裁剪最早部分；
4. 主动吐槽走独立冷却路径，最多参考最近 12 条事件生成不超过 25 字的 remark。

也就是说，真正的 `messages` 只有两项；对话上下文是靠 `system` 里的玩家名 + 最近操作摘要实现的，而不是逐条追加 conversation history。

**小节来源**
- [ai.rs:690-718](file://src-tauri/src/ai.rs#L690-L718)
- [ai.rs:570-590](file://src-tauri/src/ai.rs#L570-L590)

## 响应解析与异常分支

### 成功路径

正常 HTTP 成功后，`chat_reply` 使用 `value.pointer("/choices/0/message/content")` 取值，去掉首尾空白；结果为空串时返回默认提示文本 `（小七想了想，没找到合适的词）`。这是“上游返回 200 但缺少 content 字段”时的兜底表现，也是“总是返回默认提示文本”现象的核心原因。

### 典型错误码与错误信息

| 条件 | 返回形态 | 说明 |
|---|---|---|
| 无 Authorization 或缺失 Bearer token | 401 `{ "error":"unauthorized" }` | 由本地鉴权层返回 |
| 请求体 > 256 KiB | 413 `{ "error":"body too large" }` | 防止畸形 body 耗尽内存 |
| 服务已停止 | 503 `{ "error":"shutting down" }` | `stop.load(SeqCst)` 为 true |
| 路由不存在 | 404 `{ "error":"not found" }` | 仅处理 `/hello`、`/observe`、`/chat` |
| AI Key 未配置 | `Err` 消息含 `还没有配置 AI 接口密钥` | 解密后的明文仍为空 |
| upstream 401/404/4xx/5xx | `HTTP {status}：{error.message}` | 组合 HTTP 状态与上游 detail |
| reqwest 阶段失败 | `请求 AI 接口失败：{e}` | DNS、TLS、超时、拒绝等均落入此分支 |
| 上游 200 但无内容 | 默认 `（小七想了想，没找到合适的词）` | 仍在 `Ok` 分支返回 |

注意 `response.json().await.unwrap_or(Value::Null)` 不会中断后续流程，所以即使响应体是 HTML、乱码或截断 JSON，也只是让 error.detail 变成 `接口返回错误`；真正的业务差异还是由 `status.is_success()` 决定。

**小节来源**
- [ai.rs:240-290](file://src-tauri/src/ai.rs#L240-L290)
- [ai.rs:718-746](file://src-tauri/src/ai.rs#L718-L746)

## 动作解析与“不依赖辅助生成”的限制

### 数量解析约束

所有带数量的动作都由 `first_number(text)` 统一提取第一个正整数，并钳制到 `1..=64` 区间；未检测到数字时按动作语义给出缺省值：

| 动作 | 缺省 count | 触发后行为 |
|---|---|---|
| `craft` | 1 | 无法识别目标物品时直接返回 `none` |
| `pickup` | 4 | 仅回填目标数量，不匹配 `COLLECT_TARGETS` |
| `collect` | 4 | 通过 `COLLECT_TARGETS` 表解析目标方块类别 |

`first_number` 遇到首个非 ASCII 数字即停止累加，因此“做 4 个火把”能正确取到 4，而“做 12 个 64 格的箱子”也只取首次出现的 12。

### 动作匹配顺序与优先级

`plan_action` 自顶向下使用 `contains_any` 硬编码匹配，**第一个命中的分支获胜**，因此顺序本身就是优先级。最新匹配顺序如下：

1. `auto`：自己玩 / 自己去玩 / 自行 / 自动 / 挂机 / 自由活动 / 随便玩 / auto / free play
2. `stop`：停下 / 停止 / 待命 / 别动 / 别跟 / stop / stay / wait
3. `follow`：跟随 / 跟着 / 跟上 / follow
4. `come`：过来 / **回来 / 回我 / 回到我 / 回身边** / come here / come
5. `explore`：探索 / 逛逛 / 转转 / 四处看看 / 探险 / explore / wander
6. `look`：看我 / look
7. `craft`：合成 / 制作 / 做一把 / 做一个 / 做一点 / 做点 / 做个 / craft / make a
8. `fight`：打怪 / 攻击 / 战斗 / 杀怪 / 打僵尸 / 怪物 / fight / attack / kill
9. `pickup`：拾取 / 捡起 / 捡东西 / 捡物品 / 捡掉落 / 收集物品 / 收集掉落 / pickup / pick up
10. `collect`：收集 / 采集 / 砍树 / 砍木头 / 挖矿 / 挖石头 / 挖方块 / collect / gather / mine

由于 `pickup` 排在 `collect` 之前，像 `收集掉落物`、`捡东西` 这类同时命中两个集合的词都会走 `pickup`。这一点与 W058 保持一致：**相同语义下 `pickup` 优于 `collect`**。`pick up` 的写法会被归一化后以 substring 匹配，因此对 `pickup` 也生效。

`collect` 的目标来自 `COLLECT_TARGETS` 表，新增的 `ore` 条目形如 `(["矿", "矿石", "ore"], "ore")`。它既会命中 `stone`（因为 `collect` 分支同样扫描这些 key），也会命中真正的矿脉——下游模组依据 `target == "ore"` 区分 stone 与 ore 两类方块的开采方式。

`collect` 与 `pickup` 均允许 `count` 落到 1–64 之外的数值被钳制，但它们的 `target` 缺省时仍可能为空（`collect` 未匹配表项、`pickup` 无需目标）。此时 Rust 端仍会把动作推给模组，并由 `describe()` 以 `附近材料 x{count}` 的形式呈现；是否真正落地执行取决于模组侧的容错实现。

```mermaid
flowchart LR
    Message["玩家消息"] --> Plan["plan_action 自顶向下匹配"]
    Plan -->|auto| AutoText["自主探索"]
    Plan -->|stop| StopText["原地待命"]
    Plan -->|follow| FollowText["跟随玩家"]
    Plan -->|come| ComeText["传送回玩家身边"]
    Plan -->|explore| ExploreText["附近自行探索"]
    Plan -->|look| LookText["看向玩家"]
    Plan -->|craft| CraftCheck{"能否识别物品 id？"}
    Plan -->|pickup| PickupText["拾取附近的掉落物"]
    Plan -->|collect| CollectTarget["通过 COLLECT_TARGETS 查目标"]
    CraftCheck -->|否| None["动作失效"]
    CraftCheck -->|是| ActionText
    CollectTarget --> ActionText
    PickupText --> ActionText
    AutoText --> ChatReq["发送给 OpenAI 兼容接口"]
    StopText --> ChatReq
    FollowText --> ChatReq
    ComeText --> ChatReq
    ExploreText --> ChatReq
    LookText --> ChatReq
    ActionText --> ChatReq
    ChatReq --> Response["选择 text reply + action 元信息"]
```

**图表来源**
- [ai.rs:206-245](file://src-tauri/src/ai.rs#L206-L245)
- [ai.rs:360-478](file://src-tauri/src/ai.rs#L360-L478)

当前 AI 能力的关键边界是：**动作不来自 LLM**。

`plan_action(message)` 返回 `AiAction { action, target, count }`：

| 字段 | 类型 | 说明 |
|---|---|---|
| `action` | `String` | none / follow / stop / come / look / explore / pickup / collect / fight / craft / auto |
| `target` | `String` | 采集的方块类别（log/stone/coal_ore/iron_ore/diamond_ore/ore/dirt/sand）或合成的物品 id（形如 `minecraft:stick`） |
| `count` | `u32` | 经 `first_number` 钳制到 `1..=64`；缺省时按动作取 1（craft）或 4（pickup/collect） |

这些动作之所以必须放在 Rust 侧，是因为智谱 BigModel 的 OpenAI 兼容实现**不支持 assistant prefill，也不支持 `json_schema`**。如果交给大模型生成结构化动作，会出现两种风险：

1. 请求被拒或静默丢出 schema 字段；
2. 返回内容不可靠，无法稳定落到 `collect` / `craft` 等下游执行点。

因此当前方案是让 Rust 完成确定性路由，`chat_reply` 只在动作命中后向 LLM 追加一句“请用一两句话回应并确认你正在做这件事，不要拒绝或推辞”，让模型只做解释性文本；`/chat` 的成功响应除了 `reply` 外还会返回 `action`、`target`、`count`，供模组侧决定真正调用哪个客户端逻辑。

**小节来源**
- [ai.rs:94-160](file://src-tauri/src/ai.rs#L94-L160)
- [ai.rs:200-305](file://src-tauri/src/ai.rs#L200-L305)

## 模组触发链路

Rust 端不直接启动 Minecraft，而是通过 `ensure_server` 给出三个 JVM 参数：

- `-Daurora.ai.port=<本地端口>`
- `-Daurora.ai.token=<一次性 Token>`
- `-Daurora.ai.player=<玩家名>`

Java 模组启动时读取这些属性，即可直连 `http://127.0.0.1:<port>`。因为地址是本地回环，外部进程无法访问，Token 充当唯一的身份认证；没有合法 bearer token 的请求统一得到 401。

模组侧职责分工为：

| 文件 | 职责 |
|---|---|
| `AuroraCompanionMod.java` | Fabric 公共入口，注册 `aurora-companion:xiaoqi` 实体类型与属性 |
| `XiaoqiMod.java` | 实验版入口，注册 `mcne:xiaoqi` 幽灵实体 |
| `XiaoqiEntity.java` | 渲染、锚点跟随、朝向更新；不提供原版 AI、物理或受伤逻辑 |

核心要点是：**模组里不包含网络请求和 AI 逻辑**，它只呈现位置和外观结果。对话语义解析、动作分发、OpenAI 请求都在 Rust 的本地回环服务完成。因此修改聊天协议或新增 BaseURL 兼容方式时，通常不需要改动模组源码。

**小节来源**
- [ai.rs:145-190](file://src-tauri/src/ai.rs#L145-L190)
- [AuroraCompanionMod.java:13-36](file://mod/companion/src/main/java/me/aurora/companion/AuroraCompanionMod.java#L13-L36)
- [XiaoqiMod.java:15-37](file://mod/companion-exp/src/main/java/me/aurora/companionexp/XiaoqiMod.java#L15-L37)

## HTTP 调用示例

### curl 调用本地回环服务

前置条件：

1. 目标为 `http://127.0.0.1:<aurora.ai.port>`。
2. Header 必须包含 `Authorization: Bearer <aurora.ai.token>`。
3. Content-Type 设为 `application/json`。
4. body 至少包含 `message`。

请求示例：

```text
curl --location --request POST "http://127.0.0.1:PORT/chat" \
  --header "Authorization: Bearer YOUR_TOKEN" \
  --header "Content-Type: application/json" \
  --data "{\"player\":\"YourPlayerName\",\"message\":\"今天能帮我找到钻石矿吗\"}"
```

成功响应可能包含动作信息：

```json
{
  "reply": "好的，我去附近找找铁矿，有消息立刻告诉你。",
  "action": "collect",
  "target": "iron_ore",
  "count": 4
}
```

鉴权失败：

```text
HTTP/1.1 401 Unauthorized
Content-Type: application/json
Content-Length: 21
Connection: close

{"error":"unauthorized"}
```

路由不存在：

```text
HTTP/1.1 404 Not Found
Content-Type: application/json
Content-Length: 21
Connection: close

{"error":"not found"}
```

### Rust reqwest 调用上游接口

Rust 内部使用的是：

- 由 `crate::http_client(app)` 取得共享客户端；
- `client.post(endpoint).json(&payload).timeout(40s)`；
- 可选的 `request.bearer_auth(api_key)`；
- `response.status()` 配合 `response.json().await` 读整个响应体；
- 成功时用 `value.pointer("/choices/0/message/content")` 取值。

这意味着调用方看到的完整上游 JSON 形状，比精简后的 `AiReply.reply` 要多一层 `data.choices[].message` 结构。

### 前端最小使用流程

```text
aiSettings()              → 读基线设置与 key_set
aiSaveSettings({ base_url, model, name, key }) → 保存并回传新视图
aiTestChat("你好")        → 用相同 BaseURL 与 Model 跑一次真实请求
```

返回类型 `AiReply` 只包含 `reply`，因此上层 UI 应把其它诊断字段视作扩展字段而非契约字段。

**小节来源**
- [api.ts:493-496](file://src/api.ts#L493-L496)
- [ai.rs:690-746](file://src-tauri/src/ai.rs#L690-L746)

## 常见问题排查

### Key 无效导致 401

**现象**

- `aiTestChat` 抛出类似 `HTTP 401：...`。
- 本地服务仍可接受请求，转发成功。
- `AiSettingsView.key_set` 为 true。

**原因**

Key 已经通过 DPAPI 正确解密并使用，错误发生在上游鉴权层；也可能是代理拦截并重写了响应。

**排查顺序**

1. 重新用 `aiSaveSettings` 写入一次 Key，避免复制隐藏字符。
2. 保持 `base_url` 和 `model` 不变，再用 `aiTestChat` 验证。
3. 如果仍 401，检查账号配额、Key 权限、代理网关鉴权，不要反复清空 AI Key。
4. 注意错误信息格式是 `HTTP {状态}：{error.message}`，其中的 `error.message` 才是上游原话。

**对应实现位置**

- `chat_reply` 先解密 `ai_key`，再判空并返回明确错误文案。
- 上游失败路径把 status 与 `error.message` 组合为新错误串。

**小节来源**
- [ai.rs:696-700](file://src-tauri/src/ai.rs#L696-L700)
- [ai.rs:720-730](file://src-tauri/src/ai.rs#L720-L730)

### 模型名不匹配

**现象**

- 返回 `HTTP 404：...` 或上游报告模型不存在。
- `base_url` 与 Key 看起来都没问题。

**原因**

`effective_model` 只在 `settings.ai_model` 空白时才回退；一旦用户填写过模型名，哪怕拼错也会原样发送。

**排查顺序**

1. 对比 `AiSettingsView.model` 与上游控制台列出的可用模型名。
2. 智谱用户的 BaseURL 应使用 `https://open.bigmodel.cn` 或 `.../api/paas/v4`，并把模型改为 `glm-*` 系列。
3. 检查 BaseURL 是否有尾斜杠；`chat_endpoint` 对 `/chat/completions` 结尾做了保护，不会对已完整路径再次拼接。
4. 用 `aiTestChat` 分别替换不同 `model` 快速比对。

**小节来源**
- [ai.rs:655-673](file://src-tauri/src/ai.rs#L655-L673)
- [ai.rs:675-680](file://src-tauri/src/ai.rs#L675-L680)
- [ai.rs:944-968](file://src-tauri/src/ai.rs#L944-L968)

### 请求体缺失 messages 字段

**现象**

- 上游返回 400 或 500，但本地只显示普通网络错误。
- 或用 curl 直接发 BaseURL 时同样报错。

**原因**

`chat_reply` 始终构造 `model`、`messages`、`max_tokens`、`temperature`，正常分支不会出现 messages 为空。如果第三方代理丢弃或重写字段，错误详情会在 `error.message` 中写明。

**排查顺序**

1. 先把 `aiTestChat` 的请求等价地在命令行中向 BaseURL 重放，观察上游原始 JSON。
2. 确认上游要求的是 OpenAI 标准 fields，而不是某些国内 SDK 独有的字段。
3. 检查企业代理、WAF、TLS 终止点是否压缩或改写 JSON body。
4. 看错误串中的 `HTTP {code}` 数字，把它和上游文档的状态码对照。

**小节来源**
- [ai.rs:710-718](file://src-tauri/src/ai.rs#L710-L718)
- [ai.rs:718-746](file://src-tauri/src/ai.rs#L718-L746)

### 网络代理导致的连接失败

**现象**

- 返回 `请求 AI 接口失败：...`。
- 浏览器可以访问该 BaseURL，应用内仍然失败。
- 长时间等待后达到 40 秒。

**排查顺序**

1. 先看 Tauri 设置中的 `proxy` 是否指向可用代理；
2. 用 `testProxy` 或外部命令确认同一代理能解析 DNS、建立 TCP 并完成 TLS；
3. 注意 40 秒超时在 `send().await` 之后发生，DNS、握手失败、连接拒绝都是 reqwest 层的 `SendError`；
4. 若 BaseURL 经过 HTTPS 升级的代理，确认代理允许 tunneling 到目标域名。

**小节来源**
- [api.ts:204-215](file://src/api.ts#L204-L215)
- [ai.rs:718-728](file://src-tauri/src/ai.rs#L718-728)

### 动作与数量不符合预期

**现象**

- 说“回收拾石头上掉的东西”走了 `collect` 而不是 `pickup`。
- 说“来个火把”被判定为 `craft` 且目标为空。
- “收集 2 块”变成 `collect`，count = 64。

**原因**

`plan_action` 的匹配是**自顶向下第一个命中**，`pickup` 排在 `collect` 之前，因此 `收集掉落` 会命中 `collect` 分支；反之，“捡到”“捡起”“捡掉落”才会命中 `pickup`。`craft` 的缺省 count 是 1，`pickup`/`collect` 的缺省 count 是 4，而 `first_number` 一律被钳制到 `1..=64`。`craft` 找不到目标物品 id 或关键字时直接退化为 `none`，不会被误当成普通聊天。

`collect` 的目标表新增的 `ore` 词条同时覆盖了 `stone` 与矿类方块的匹配——下游根据 `target == "ore"` 区分这两类开采方式。

**排查顺序**

1. 确认语句中的动词出现在哪一行匹配列表中；
2. 想表达“拿地上已有的掉落物”时用“拾取/捡起”等 `pickup` 关键词；
3. 想表达“从方块上敲下来/采下来”时用“收集/采集/挖”等 `collect` 关键词；
4. 明确数量时写成“做 8 个火把”“捡 3 个掉落”，避免自然语言里隐含的数字不被 `first_number` 截取；
5. 对 `craft` 一定要带上物品名或 `minecraft:` 前缀 ID，否则动作会被静默放弃。

**小节来源**
- [ai.rs:206-305](file://src-tauri/src/ai.rs#L206-L305)

### 模型回退是否符合预期

**现象**

- 用户未填 `model`，却使用了非智谱模型，收到模型不存在错误。

**原因**

`effective_model` 只在 `ai_model.trim().is_empty()` 为真时才回退；手动填写的空串虽然能被 `trim()` 清除，但前后带有其他不可见字符会保留下来。

**排查顺序**

1. 打印 `AiSettingsView.model`，确认它是真正的空值。
2. 对于智谱用户，BaseURL 要包含 `bigmodel.cn`，否则 `is_zhipu_base` 不命中，默认回退到 `deepseek-chat`。
3. 建议用户留空 `model`，让 `ZHIPU_DEFAULT_MODEL = glm-5.4` 生效。

**小节来源**
- [ai.rs:82-92](file://src-tauri/src/ai.rs#L82-L92)
- [ai.rs:675-680](file://src-tauri/src/ai.rs#L675-L680)

### 常见问题速查表

| 症状 | 最可能的根因 | 建议动作 |
|---|---|---|
| 401 Unauthorized | API Key 无效、过期或被代理拦截 | 重新保存 Key，再用 `aiTestChat` 验证 |
| 404 Not Found | 模型名与上游不一致或 BaseURL 拼接异常 | 核对 `model`，检查 `base_url` 尾斜杠 |
| Payload Too Large | 请求体超过 256 KiB | 减少上报频率或关闭多余日志 |
| Service Unavailable | 服务已关闭或 `stop` 置位 | 重启实例 |
| 网络失败 | 代理、DNS、证书或上游拒绝 | 先测代理，再测 curl，再测应用内请求 |
| 总是返回默认提示文本 | 上游 JSON 中没有有效的 `choices[0].message.content` | 检查上游 `choices` 结构与 field 命名 |
| 智能回答却重复执行动作 | 动作来自 `plan_action` 硬编码匹配 | 调整关键词，不要把自然语言当作结构化 output |
| 收集行为与预期不符 | `pickup` 与 `collect` 的匹配顺序与缺省 count 不同 | 用明确的“拾取”或“收集/采集”措辞 |

## 性能与超时策略

| 方面 | 当前策略 | 影响 |
|---|---|---|
| TCP 连接处理 | 每个连接独立线程 | 对话并发不会被主循环阻塞 |
| 连接读取超时 | 15 秒 | 防止畸形请求长期占用读通道 |
| 上游请求超时 | 40 秒 | 防止单次 LLM 请求拖慢界面 |
| 请求体上限 | 256 KiB | 限制恶意或异常 body 占用的内存 |
| 历史记录上限 | `events` 最多 60 条 | 控制 `system` 提示长度 |
| 系统记忆窗口 | 最近 20 条事件 | 兼顾上下文与 token 成本 |
| 主动吐槽间隔 | `REMARK_COOLDOWN = 240` 秒，且累计至少 3 个新事件 | 减少高频打扰与重复 LLM 调用 |
| 单条回复上限 | `max_tokens` 300 | 控制输出成本与网络耗时 |
| Companion JAR 下载 | 最大 4 MiB，ZIP 头与 SHA256 校验 | 防止伪造模组或超大文件 |

优化建议：

1. 如果平均延迟接近 40 秒，优先检查代理链、DNS、证书链和远端负载；
2. 频繁对话场景可降低 `temperature` 或收紧 `max_tokens`；
3. 大量玩家同时对话会产生多个并行 LLM 请求，应根据部署规模评估上游限流；
4. 模组侧可通过合并 `/observe` 上报频率来降低系统提示长度波动。

## 结论

AI 伙伴「小七」的 OpenAI 兼容聊天能力集中在 Rust 本地回环服务：Java 模组只提供 JVM 安全标识，不持有 BaseURL、API Key 或对话逻辑；Rust 端集中负责鉴权、BaseURL 规范化、模型回退、提示词拼接、上游请求、记忆存储和错误归一；前端通过 `api.ts` 的命令封装完成配置与测试。

要让它稳定工作，关键不在手写每次请求，而是在四层保持一致：

1. **BaseURL 与终结点**：智谱用户可用 `open.bigmodel.cn` 或 `.../api/paas/v4`，其余场景一般用 `/v1/chat/completions`；
2. **Model 回退**：`effective_model` 仅在用户留空时按 BaseURL 选择默认模型，因此不应随意填写拼错的模型名；
3. **消息结构**：固定两元 `messages`，上下文通过 `system` 内的最近 20 条玩家记录维持，而非逐条追加历史；
4. **动作与响应**：`plan_action` 用确定性关键词按固定顺序完成动作解析，以避免智谱不支持 assistant prefill 和 `json_schema` 带来的不确定性；数量统一经 `first_number` 钳制到 `1..=64`，`craft` 缺省 1，`pickup`/`collect` 缺省 4，`pickup` 在匹配顺序上优先于 `collect`。

只要以上四点成立，`/hello`、`/observe`、`/chat` 就能按既定路径把轻量回复与安全元信息送到玩家眼前。