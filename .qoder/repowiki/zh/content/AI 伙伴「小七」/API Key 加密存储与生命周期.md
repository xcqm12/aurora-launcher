# API Key 加密存储与生命周期

<cite>
**本文档引用的文件**
- [ai.rs](file://src-tauri/src/ai.rs)
- [auth.rs](file://src-tauri/src/auth.rs)
- [lib.rs](file://src-tauri/src/lib.rs)
- [api.ts](file://src/api.ts)
- [CompanionResults.java](file://mod/companion/src/main/java/me/aurora/companion/CompanionResults.java)
- [CompanionResults.java](file://mod/companion-forge/src/main/java/me/aurora/companion/forge/CompanionResults.java)
</cite>

## 目录
1. [简介](#简介)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [详细组件分析](#详细组件分析)
6. [依赖关系分析](#依赖关系分析)
7. [性能考量](#性能考量)
8. [故障排查指南](#故障排查指南)
9. [结论](#结论)

## 简介
本文档说明 Aurora 启动器内建 AI 伙伴「小七」的 **API Key（LLM 接口密钥）加密存储机制**。实现位于 `src-tauri/src/ai.rs`，通过 `auth::protect` / `auth::unprotect` 复用底层 DPAPI 封装，把密钥以 `enc:` + Base64 密文的形式写入应用数据目录 `settings.json` 的 `ai_key` 字段。前端仅通过 Tauri Command 参数和只读视图 `AiSettingsView.key_set` 交互，密文永不进入 IPC 协议栈。本文同时对比 `auth.rs` 中账号令牌的 DPAPI 落盘方式、Key 的有效期与手动清除机制，并补充命令块执行完成后的结果回灌路径——该路径用于把模组侧动作执行结果注入对话上下文，不改变 API Key 本身的生命周期。

## 项目结构
- `src-tauri/src/ai.rs`：AI 设置与对话命令（`get_settings_view`、`save_settings`、`test_chat`）、LLM 调用入口 `chat_reply`、本地回环 HTTP Server（`/hello`、`/observe`、`/chat`、`/result`）、Companion 包解析与安装、命令块解析与执行流程。
- `src-tauri/src/lib.rs`：`AppSettings` 结构体及其默认值、`read_settings` / `write_settings`、DPAPI 系统调用封装 `dpapi_encrypt` / `dpapi_decrypt`、全局设置读写 Tauri Command。
- `src-tauri/src/auth.rs`：`protect` / `unprotect` 加解密封装、`encrypt_secret` / `decrypt_secret`、账号令牌相关逻辑。
- `src/api.ts`：前端类型定义 `AiSettingsView` / `AiSettingsInput` 及对应的 `invoke("ai_get_settings")` / `invoke("ai_save_settings", ...)` / `invoke("ai_test_chat", ...)` 调用入口。
- `mod/*/CompanionResults.java`：模组侧「动作执行结果」暂存队列（上限 8 条），由客户端 tick 定期 `drain()` 后 POST 给启动器的 `/result`。

```mermaid
graph TB
    subgraph "前端"
        Front["前端 (React)"]
        ApiTs["src/api.ts<br/>AiSettingsView / AiSettingsInput"]
    end

    subgraph "Tauri 后端"
        CmdLib["lib.rs<br/>ai_get_settings / ai_save_settings / ai_test_chat"]
        AiMod["ai.rs<br/>get_settings_view / save_settings / test_chat<br/>ensure_server / accept_loop / handle_connection<br/>chat_reply / chat_command / parse_command_block"]
        AuthMod["auth.rs<br/>protect / unprotect / encrypt_secret / decrypt_secret"]
        DpApi["lib.rs<br/>dpapi_encrypt / dpapi_decrypt"]
    end

    subgraph "系统与磁盘"
        SettingsJson["data_dir/settings.json<br/>字段: ai_enabled / ai_base_url / ai_model / ai_key / ai_name"]
        MemoryJson["data_dir/ai/memory/<player>.json<br/>turns / summary / events"]
    end

    subgraph "游戏模组"
        CompRes["CompanionResults<br/>push/drain/publishState"]
        Mod["伴生模组<br/>fabric / forge"]
    end

    subgraph "外部服务"
        LLM["OpenAI 兼容 LLM<br/>/v1/chat/completions 或 /chat/completions"]
    end

    Front --> ApiTs
    ApiTs --> CmdLib
    CmdLib --> AiMod
    AiMod --> AuthMod
    AuthMod --> DpApi
    AiMod --> SettingsJson
    AiMod --> MemoryJson
    AiMod --> LLM
    Mod --> CompRes
    CompRes -->|HTTP POST /result| AiMod
```

**图源**
- [ai.rs:879-953](file://src-tauri/src/ai.rs#L879-L953)
- [ai.rs:1110-1180](file://src-tauri/src/ai.rs#L1110-L1180)
- [ai.rs:1320-1375](file://src-tauri/src/ai.rs#L1320-L1375)
- [CompanionResults.java:1-54](file://mod/companion/src/main/java/me/aurora/companion/CompanionResults.java#L1-L54)

**章节来源**
- [ai.rs:1-20](file://src-tauri/src/ai.rs#L1-L20)
- [ai.rs:879-953](file://src-tauri/src/ai.rs#L879-L953)
- [lib.rs:306-328](file://src-tauri/src/lib.rs#L306-L328)

## 核心组件
- `AppSettings`（`lib.rs`）：持有全部应用设置，其中与 AI 相关的字段为 `ai_enabled`、`ai_base_url`、`ai_model`、`ai_key`、`ai_name`，均标注 `#[serde(default)]` 保证旧配置向后兼容。
- `AiSettingsView`（`ai.rs`）：暴露给前端的只读视图，含 `enabled`、`base_url`、`model`、`key_set`、`name`。`key_set` 由 `!settings.ai_key.trim().is_empty()` 推导，避免将密文传给前端。
- DPAPI 封装（`lib.rs`）：`dpapi_encrypt(&str) -> Result<Vec<u8>, String>` 与 `dpapi_decrypt(&[u8]) -> Result<String, String>`，Windows 下使用 `CryptProtectData` / `CryptUnprotectData`，非 Windows 分支降级为明文。
- 账号令牌封装（`auth.rs`）：`protect(value) -> Result<String,String>` 输出 `"enc:" + base64(...)`，`unprotect(value)` 带前缀剥离；内部调用 `encrypt_secret` / `decrypt_secret`，再走同一套 DPAPI。
- 本地回环 HTTP Server（`ai.rs`）：绑定 `127.0.0.1:0`，在 `ensure_server` 中生成随机 `token` 并通过 `-Daurora.ai.port/token/player` JVM 参数传给模组；`accept_loop` 分派 `/hello`、`/observe`、`/chat`、`/result`。
- 命令块执行与结果回灌：`chat_command` 解析出指令后返回 `ChatOutcome`（含 `action`），模组侧通过 `CompanionResults.push` 入队；客户端 tick `drain()` 后 POST 到 `/result`，由 `handle_connection` 调用 `push_turn` 作为 `system` 轮次记入记忆 JSON，供下一轮对话取用。

**章节来源**
- [lib.rs:86-95](file://src-tauri/src/lib.rs#L86-L95)
- [lib.rs:141-158](file://src-tauri/src/lib.rs#L141-L158)
- [ai.rs:22-32](file://src-tauri/src/ai.rs#L22-L32)
- [ai.rs:1110-1180](file://src-tauri/src/ai.rs#L1110-L1180)
- [ai.rs:1320-1375](file://src-tauri/src/ai.rs#L1320-L1375)
- [ai.rs:1640-1660](file://src-tauri/src/ai.rs#L1640-L1660)

## 架构总览
AI Key 的生命周期分为四个阶段：**前端写入 → 后端保护 → 加密落盘 → 运行时解密**；与之并行的是「命令块执行完成后」的结果回灌路径，它仅向对话记忆追加一条 system 消息，不改变 Key 本身。

```mermaid
sequenceDiagram
    participant FE as "前端 (React)"
    participant Cmd as "Tauri Command (ai_save_settings)"
    participant Mod as "ai.rs save_settings"
    participant Auth as "auth::protect"
    participant DP as "lib.rs dpapi_encrypt"
    participant Disk as "data_dir/settings.json"

    FE->>Cmd: "invoke('ai_save_settings', { enabled, base_url, model, key?, name })"
    Cmd->>Mod: "save_settings(app, input)"
    Mod->>Mod: "read_settings(app)"
    Mod->>Auth: "auth::protect(trimmed_key)"
    Auth->>DP: "encrypt_secret → dpapi_encrypt(value)"
    DP-->>Auth: "Vec<u8>"
    Auth-->>Mod: "\"enc:\" + base64(密文)"
    Mod->>Disk: "write_settings(settings)"
    Disk-->>Mod: "ok"
    Mod-->>Cmd: "AiSettingsView(key_set=true)"
    Cmd-->>FE: "AiSettingsView"
```

**图源**
- [ai.rs:916-938](file://src-tauri/src/ai.rs#L916-L938)
- [auth.rs:267-310](file://src-tauri/src/auth.rs#L267-L310)
- [lib.rs:306-328](file://src-tauri/src/lib.rs#L306-L328)

## 详细组件分析

### 1. 密钥持久化路径与字段命名
密钥最终存放在应用数据目录下的 `settings.json` 中，键名为 `ai_key`。文件路径由 `lib.rs::settings_file` 返回 `data_dir(app)?.join("settings.json")`；读写采用「临时文件 + rename」原子写入策略，失败时抛出可诊断的 `String` 错误而非 `panic`。

```mermaid
flowchart TD
    Start(["获取设置路径"]) --> GetDataDir["data_dir(app)"]
    GetDataDir --> Join["join('settings.json')"]
    Join --> Read{"文件存在?"}
    Read -->|否| Default["返回 AppSettings::default()"]
    Read -->|是| Parse["fs::read_to_string → serde_json::from_str"]
    Parse --> Ok{"解析成功?"}
    Ok -->|是| Return["返回已解析设置"]
    Ok -->|否| Default
```

**图源**
- [lib.rs:306-318](file://src-tauri/src/lib.rs#L306-L318)

`AppSettings` 中与 AI 相关的字段及默认值如下：

| 字段名 | 类型 | 默认值 | 说明 |
|---|---|---|---|
| `ai_enabled` | `bool` | `true` | 是否启用 AI 伙伴服务 |
| `ai_base_url` | `String` | 空串 | OpenAI 兼容服务端点；`get_settings_view` 展示时用内置 `https://api.deepseek.com` 填充 |
| `ai_model` | `String` | 空串 | 模型名；为空时对智谱（`bigmodel.cn`）返回 `glm-5.4`，否则返回 `deepseek-chat` |
| `ai_key` | `String` | 空串 | `enc:` 开头的 DPAPI 保护密文 |
| `ai_name` | `String` | 空串 | 伙伴名称；为空时使用 `小七` |

**章节来源**
- [lib.rs:86-95](file://src-tauri/src/lib.rs#L86-L95)
- [lib.rs:141-158](file://src-tauri/src/lib.rs#L141-L158)
- [lib.rs:306-328](file://src-tauri/src/lib.rs#L306-L328)
- [ai.rs:58-72](file://src-tauri/src/ai.rs#L58-L72)

### 2. DPAPI 加解密实现
`lib.rs` 在 `#[cfg(windows)]` 下直接链接 Win32 `Crypt32.dll` 的 `CryptProtectData` / `CryptUnprotectData`，输入字符串包装为本地 `Blob` 结构体传入；解密成功后用 `LocalFree` 释放系统分配内存。非 Windows 分支返回明文。

- 加密入口：`dpapi_encrypt(&str) -> Result<Vec<u8>, String>`
- 解密入口：`dpapi_decrypt(&[u8]) -> Result<String, String>`
- 失败文本：`"Windows 凭据加密调用失败"` / `"Windows 凭据解密调用失败"`。

调用链示例（写入阶段）：`save_settings` → `auth::protect(trimmed)` → `encrypt_secret` → `dpapi_encrypt` → 磁盘密文。

调用链示例（读取阶段）：`chat_reply` → `auth::unprotect(&settings.ai_key)` → `decrypt_secret` → `dpapi_decrypt` → 明文 Key。

```mermaid
classDiagram
    class LibDpapi {
        +dpapi_encrypt(value) Vec~u8~
        +dpapi_decrypt(value) String
        -CryptProtectData(...)
        -CryptUnprotectData(...)
        -LocalFree(memory)
    }

    class AuthProtect {
        +protect(value) String
        +unprotect(value) String
        -encrypt_secret(value)
        -decrypt_secret(bytes)
    }

    class AiModule {
        +get_settings_view(app) AiSettingsView
        +save_settings(app, input) AiSettingsView
        +test_chat(app, message) AiReply
        +chat_reply(app, player, instruction) String
        +ensure_server(app, player) Vec~String~
        +accept_loop(listener, app, stop)
    }

    class CompanionResults {
        +push(message) void
        +drain() List~String~
        +publishState(state) void
        +state() String
    }

    class AppSettings {
        +ai_enabled bool
        +ai_base_url String
        +ai_model String
        +ai_key String
        +ai_name String
    }

    AiModule --> AuthProtect : "保护/还原 Key"
    AuthProtect --> LibDpapi : "底层 DPAPI"
    AiModule --> AppSettings : "读取/写入 settings.json"
    CompanionResults --> AiModule : "POST /result 回灌执行结果"
```

**图源**
- [lib.rs:558-620](file://src-tauri/src/lib.rs#L558-L620)
- [auth.rs:267-310](file://src-tauri/src/auth.rs#L267-L310)
- [ai.rs:1110-1180](file://src-tauri/src/ai.rs#L1110-L1180)
- [CompanionResults.java:1-54](file://mod/companion/src/main/java/me/aurora/companion/CompanionResults.java#L1-L54)

**章节来源**
- [lib.rs:558-620](file://src-tauri/src/lib.rs#L558-L620)

### 3. 前端与后端的 Key 传输方式
前端通过 `src/api.ts` 的 `AiSettingsView` / `AiSettingsInput` 类型与 Tauri 命令交互：

- `get_settings_view`：返回 `AiSettingsView`，**不含 `ai_key`**，仅提供 `key_set: true/false`；这是安全设计——密文永不进入 IPC。
- `save_settings`：接收 `AiSettingsInput`（`enabled`、`base_url`、`model`、`key: Option<String>`、`name`）。当 `key` 为 `Some` 且去空白后非空时才执行 `auth::protect` 写盘；传空串或未传 `key` 则不覆盖已有密文。
- `test_chat`：发起一次真实 LLM 请求并回显结果，用于设置页连通性校验。

```mermaid
flowchart TD
    A(["前端 AiSettingsInput"]) --> B{"input.key 是否为 Some 且非空?"}
    B -->|是| C["auth::protect(trimmed)"]
    C --> D["dpapi_encrypt(value)"]
    D --> E["写入 settings.json"]
    B -->|否| F["保留已有 ai_key"]
    F --> E
    E --> G["返回 AiSettingsView(key_set = !ai_key.isEmpty())"]
```

**图源**
- [ai.rs:916-938](file://src-tauri/src/ai.rs#L916-L938)
- [ai.rs:940-953](file://src-tauri/src/ai.rs#L940-L953)

**章节来源**
- [ai.rs:916-953](file://src-tauri/src/ai.rs#L916-L953)

### 4. 命令块执行结果的回灌链路
本节说明「命令块执行完成后」这一关键路径，它是 API Key 生命周期之外的独立子流程。

模组侧使用 `CompanionResults.push(message)` 把动作执行结果放入静态同步队列（上限 8 条，超过丢弃最旧的；每条最长 160 字符）。Java 端 tick 循环 `drain()` 取出批量结果，拼接成 JSON POST 给启动器绑定的回环地址 `/result`。Rust 侧 `handle_connection` 在 `/result` 分支中从 `parsed.get("result")` 取出字符串，若非空则调用 `push_turn(&app, &player, "system", "（自动播报）{result}")`，把结果作为一条 `system` 角色轮次追加到玩家记忆 `data_dir/ai/memory/<player>.json` 的 `turns` 数组末尾，随后做 `compact_turns` 压缩并落盘。

这个链路的设计要点：

- **仅作为本轮上下文反馈**：结果写入内存中的记忆 JSON，不参与 Key 加密、也不影响 `settings.json`。
- **无显式 emit 通道**：本次提交引入的并非 Rust 侧主动 `emit` 到内存队列再由启动器消费，而是由模组进程发起 HTTP 请求被动触发 `push_turn`。
- **空结果被静默丢弃**：`if !result.is_empty()` 判断决定了无内容时不调 `push_turn`。
- **模型未输出有效命令块时的分支**：`chat_command` 若 `parse_command_block` 返回 `None`，会直接把纯文本回复写入对话记录并返回 `AiAction::none()`，此时不会走到模组侧执行分支，自然也不会产生任何 `/result` 回灌。

```mermaid
sequenceDiagram
    participant Mod as "伴生模组 (Fabric/Forge)"
    participant CR as "CompanionResults<br/>push / drain"
    participant Srv as "ai.rs handle_connection (/result)"
    participant Mem as "memory/<player>.json"

    Mod->>CR: "push('成功了' | '失败了')"
    Note over CR: "队列上限 8，单条 ≤160 字符"
    Mod->>CR: "drain()"
    CR-->>Mod: "List<String>"
    Mod->>Srv: "POST http://127.0.0.1:{port}/result"
    Srv->>Srv: "解析 parsed.result"
    alt result 非空
        Srv->>Mem: "push_turn(system, '(自动播报){result}')"
        Mem-->>Srv: "写入 turns 并 compact_turns"
        Srv-->>Mod: '{"ok":true}'
    else result 为空
        Srv-->>Mod: '{"ok":true}'
    end
```

**图源**
- [ai.rs:1320-1375](file://src-tauri/src/ai.rs#L1320-L1375)
- [ai.rs:947-1020](file://src-tauri/src/ai.rs#L947-L1020)
- [CompanionResults.java:1-54](file://mod/companion/src/main/java/me/aurora/companion/CompanionResults.java#L1-L54)

**章节来源**
- [ai.rs:1110-1180](file://src-tauri/src/ai.rs#L1110-L1180)
- [ai.rs:1320-1375](file://src-tauri/src/ai.rs#L1320-L1375)
- [ai.rs:1661-1735](file://src-tauri/src/ai.rs#L1661-L1735)
- [CompanionResults.java:1-54](file://mod/companion/src/main/java/me/aurora/companion/CompanionResults.java#L1-L54)

### 5. 密钥有效期与手动清除机制
当前实现**没有独立的过期时间字段**，Key 的有效性由两个维度判定：

- **存在性判定**：`ai_key` 非空即视为已配置，`AiSettingsView.key_set` 据此置 `true`。
- **可用性判定**：首次进行对话时若 `ai_key` 为空，`chat_reply` 返回 `"还没有配置 AI 接口密钥（设置 → AI 伙伴）"`，提示用户补配。

手动清除语义：前端在设置页清空 Key 并提交后，由于 `AiSettingsInput.key` 传的是空 `String`（`Some("")`），`save_settings` 会进入 `if !trimmed.is_empty()` 判断分支外，**不会修改已有 `ai_key`**。因此真正要清除已保存的 Key，需要前端在提交时省略 `key` 字段（使 `key: None`），从而让代码段直接跳过后半段。此外，对于 CurseForge 这类独立密钥，另有显式 Tauri 命令删除对应 `curseforge.key` 文件；AI Key 则只能通过重新提交的方式间接更新。

```mermaid
stateDiagram-v2
    [*] --> 未配置
    未配置 --> 已配置 : "保存非空 key"
    已配置 --> 未配置 : "清空提交后重新启动会话"
    已配置 --> 已配置 : "更新 base_url / model / name"
    未配置 --> 尝试请求 : "发起 chat/test_chat"
    尝试请求 --> 已配置 : "ai_key 非空且 unprotect 成功"
    尝试请求 --> 报错 : "ai_key 为空 → 提示用户补配"
```

**图源**
- [ai.rs:916-938](file://src-tauri/src/ai.rs#L916-L938)
- [ai.rs:694-720](file://src-tauri/src/ai.rs#L694-L720)

**章节来源**
- [ai.rs:916-938](file://src-tauri/src/ai.rs#L916-L938)
- [ai.rs:694-720](file://src-tauri/src/ai.rs#L694-L720)

### 6. DPAPI 与 `auth.rs` 账号令牌的异同与复用关系
两者共用同一套底层 `dpapi_encrypt` / `dpapi_decrypt`，但应用层职责不同：

| 维度 | AI API Key（`ai.rs`） | 账号令牌（`auth.rs`） |
|---|---|---|
| 存储位置 | `settings.json` 的 `ai_key` 字段 | `accounts.json` 的 `refresh_token_enc` |
| 加解密封装 | `ai.rs` 直接调用 `auth::protect` / `auth::unprotect` | 模块内 `protect` / `unprotect` 封装 |
| 前缀标记 | `auth::protect` 输出 `enc:<base64>` | 同样输出 `enc:<base64>` |
| 解密入口 | `chat_reply` 中 `auth::unprotect(&settings.ai_key)` | `decrypt_secret(&account.refresh_token_enc)` |
| 用途 | 调用 LLM `/v1/chat/completions` 或 `/chat/completions` | Minecraft 账户刷新令牌续期 |
| 额外校验 | 无，仅判空 | 登录流程中需 `kind != "microsoft"` 或为空才跳过 |

复用关键点：`auth.rs` 的 `protect` / `unprotect` 内部依次调用 `encrypt_secret` / `decrypt_secret`，后者再委托 `lib.rs` 的 `dpapi_encrypt` / `dpapi_decrypt`。因此 AI Key 与账号令牌本质上复用同一 DPAPI 通道，差异仅在持久化载体（`settings.json` vs `accounts.json`）与解析入口上。

```mermaid
flowchart LR
    Dpapi["lib.rs dpapi_encrypt / dpapi_decrypt"] --> AuthFn["auth.rs protect / unprotect"]
    AuthFn --> AiKey["ai.rs ai_key"]
    AuthFn --> AccToken["auth.rs refresh_token_enc"]
```

**图源**
- [auth.rs:267-310](file://src-tauri/src/auth.rs#L267-L310)

**章节来源**
- [auth.rs:267-310](file://src-tauri/src/auth.rs#L267-L310)

### 7. AI Key 写入失败：常见原因与解决方案
以下场景都会导致 `save_settings` 的 `write_settings` 或 `dpapi_encrypt` 返回 `Err(String)`，前端收到该错误。

| 常见原因 | 表现 | 解决方案 |
|---|---|---|
| **权限不足** | `fs::create_dir_all` 或 `fs::write` 抛错，信息为目录操作失败 | 确保运行用户对 `data_dir` 所在分区有写权限，必要时以管理员身份重启启动器 |
| **磁盘已满 / 介质只读** | `fs::write` 报错，通常伴随 I/O 错误码 | 检查目标磁盘剩余空间与挂载选项，更换可写磁盘 |
| **Windows 域环境限制** | `CryptProtectData` 返回值非零，返回 `"Windows 凭据加密调用失败"` | 该错误来自 `lib.rs` 的 `dpapi_encrypt`；域控策略禁用 DPAPI 时需联系管理员开放 |
| **解密失败（上下文不一致）** | `CryptUnprotectData` 返回非零，返回 `"Windows 凭据解密调用失败"` | 确认运行用户与加密时的用户一致；重装运行环境会导致 DPAPI 上下文变化 |
| **代理地址格式非法** | `normalized_proxy` 处报 `"代理地址必须是完整 URL"` | 填入合法 `http://` 或 `https://` 地址 |
| **Key 被静默丢弃** | 提交空 `key` 或未传 `key` 后 `ai_key` 不变 | 提交非空值才会触发 `auth::protect`；若要覆盖，请传有效密钥字符串 |

```mermaid
flowchart TD
    Start(["save_settings 调用"]) --> Protect["dpapi_encrypt 保护 Key"]
    Protect --> POk{"成功?"}
    POk -->|否| ErrEnc["返回 Windows 凭据加密调用失败"]
    POk -->|是| WriteTmp["写临时 settings.json.tmp"]
    WriteTmp --> WOk{"写入成功?"}
    WOk -->|否| ErrWrite["返回 I/O 错误"]
    WOk -->|是| Rename["rename tmp → settings.json"]
    Rename --> ROk{"重命名成功?"}
    ROk -->|否| ErrRename["返回重命名错误"]
    ROk --> Done(["设置生效"])
```

**图源**
- [lib.rs:320-328](file://src-tauri/src/lib.rs#L320-L328)
- [lib.rs:558-620](file://src-tauri/src/lib.rs#L558-L620)
- [ai.rs:916-938](file://src-tauri/src/ai.rs#L916-L938)

**章节来源**
- [lib.rs:320-328](file://src-tauri/src/lib.rs#L320-L328)
- [lib.rs:558-620](file://src-tauri/src/lib.rs#L558-L620)
- [ai.rs:916-938](file://src-tauri/src/ai.rs#L916-L938)

## 依赖关系分析
AI Key 的依赖链自上而下可分为四层：前端 API 调用 → Tauri Command → 业务模块 → DPAPI 系统调用；命令块结果回灌则构成一条横跨「模组 ↔ 启动器」的 HTTP 旁路。

```mermaid
graph TB
    ApiTs["src/api.ts"] --> CmdGet["lib.rs ai_get_settings"]
    ApiTs --> CmdSave["lib.rs ai_save_settings"]
    ApiTs --> CmdTest["lib.rs ai_test_chat"]
    CmdGet --> AiGet["ai.rs get_settings_view"]
    CmdSave --> AiSave["ai.rs save_settings"]
    CmdTest --> AiTest["ai.rs test_chat → chat_reply"]
    AiSave --> AuthP["auth.rs protect"]
    AiTest --> ChatR["ai.rs chat_reply"]
    ChatR --> AuthU["auth.rs unprotect"]
    AuthP --> DpEnc["lib.rs dpapi_encrypt"]
    AuthU --> DpDec["lib.rs dpapi_decrypt"]
    AiGet --> ReadSet["lib.rs read_settings"]
    ReadSet --> SettingsFile["data_dir/settings.json"]
    AiGet --> SettingsFile
    Mod["伴生模组"] -->|HTTP /result| HttpConn["ai.rs handle_connection"]
    HttpConn --> PushTurn["ai.rs push_turn"]
    PushTurn --> MemoryFile["data_dir/ai/memory/<player>.json"]
```

**图源**
- [ai.rs:879-953](file://src-tauri/src/ai.rs#L879-L953)
- [ai.rs:1110-1180](file://src-tauri/src/ai.rs#L1110-L1180)
- [ai.rs:1320-1375](file://src-tauri/src/ai.rs#L1320-L1375)
- [lib.rs:5743-5770](file://src-tauri/src/lib.rs#L5743-L5770)

**章节来源**
- [ai.rs:879-953](file://src-tauri/src/ai.rs#L879-L953)
- [lib.rs:5743-5770](file://src-tauri/src/lib.rs#L5743-L5770)

## 性能考量
- DPAPI 加解密属于内核级调用，单次开销较小，但每次 `save_settings` 都会执行一次 `dpapi_encrypt`；应避免高频重复写入相同 Key。
- `settings.json` 始终采用「临时文件 + rename」原子写入，代价是每次保存生成 `.json.tmp` 中间文件。
- `chat_reply` 每次请求都重新调用 `auth::unprotect` 解密密文，不缓存明文，安全性优先于极致性能。
- `AiSettingsView` 只做轻量映射，不涉及网络 IO，渲染成本可忽略。
- 结果回灌链路中，`CompanionResults` 的队列上限为 8 条且单条截断至 160 字符，天然防止长日志刷屏；`push_turn` 通过 `MEMORY_EVENT_CAP = 60` 控制记忆事件数量，并对超出的历史轮次执行确定性摘要压缩。
- 本地 HTTP 处理线程在收到 `Authorization: Bearer <token>` 后才放行，避免外部进程误触 `/result` 或注入无效状态。

## 故障排查指南
- **现象：设置页显示 `key_set` 为 false，但之前已保存**
  - 检查 `data_dir/settings.json` 中 `ai_key` 是否存在且以 `enc:` 开头；为空即为未配置。
- **现象：保存时报 "Windows 凭据加密调用失败"**
  - 该错误来自 `dpapi_encrypt`，通常是 DPAPI 被域策略禁用或运行上下文切换；可在非 Windows 环境验证（会走明文分支）。
- **现象：对话时报 "还没有配置 AI 接口密钥（设置 → AI 伙伴）"**
  - `ai_key` 为空；请在设置页填入 Key 并通过省略 `key` 字段之外的方式重新提交有效密钥。
- **现象：CurseForge Key 解密失败**
  - 该错误由 `curseforge_key` 上报，提示 `无法解密 CurseForge 配置`；同样可能源于 DPAPI 上下文变化。
- **现象：模组侧执行了动作，但下一轮对话不知道执行结果**
  - 排查模组是否成功把结果推入 `CompanionResults` 队列并 POST 到 `/result`；若 `result` 为空字符串，`push_turn` 会被静略过，对话历史中不会出现 `(自动播报)` 条目。
- **现象：`/result` 请求返回 401 或 404**
  - 401 表示 Authorization token 不匹配（端口正确但令牌失效）；404 表示模组访问的不是本机回环端口，应核对 JVM 传入的 `-Daurora.ai.port` 实际值。

**章节来源**
- [ai.rs:694-720](file://src-tauri/src/ai.rs#L694-L720)
- [ai.rs:916-938](file://src-tauri/src/ai.rs#L916-L938)
- [ai.rs:1320-1375](file://src-tauri/src/ai.rs#L1320-L1375)

## 结论
AI 伙伴「小七」的 API Key 通过 `auth::protect` 包裹为 `enc:` 前缀密文，最终经 `lib.rs` 的 `dpapi_encrypt` 使用 Windows DPAPI 加密并存入 `settings.json` 的 `ai_key` 字段。前端仅能看到 `key_set` 布尔标志，密文永不离开后端。与账号令牌相比，两者复用了同一 DPAPI 通道，仅在持久化载体（`settings.json` vs `accounts.json`）与解析入口（`chat_reply` vs 令牌续期）上有所区别。当前实现以「存在性 + 调用时可用性」判定 Key 有效性，不引入过期时间；手动清除受 `AiSettingsInput.key` 的 `Option<String>` 语义约束——只有传入非空 `Some(value)` 才覆写，`None` 或不传 `key` 都不会变更已有密文。

在 Key 生命周期之外，本仓库引入了「命令块执行结果回灌」机制：模组侧 `CompanionResults.push` 把执行结果入队（上限 8 条），客户端 tick 取出后 POST 到启动器的 `/result`，由 `handle_connection` 调用 `push_turn` 作为 system 轮次写入玩家记忆 JSON。该路径仅用于构建下一轮对话的上下文，**不参与 API Key 的任何生命周期阶段**；当模型未输出有效命令块时，流程停留在纯文本回复分支，不会产生新的执行状态。常见问题集中在磁盘权限、域环境 DPAPI 限制、运行上下文一致性，以及模组端结果未能成功投递到 `/result` 等几个方面。