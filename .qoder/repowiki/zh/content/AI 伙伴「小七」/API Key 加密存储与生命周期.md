# API Key 加密存储与生命周期

<cite>
**本文档引用的文件**
- [ai.rs](file://src-tauri/src/ai.rs)
- [auth.rs](file://src-tauri/src/auth.rs)
- [lib.rs](file://src-tauri/src/lib.rs)
- [api.ts](file://src/api.ts)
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
本技术文档围绕 Aurora 启动器内建 AI 伙伴「小七」的 **API Key（LLM 接口密钥）加密存储机制**展开，涵盖 DPAPI 加解密实现、配置持久化路径与字段命名、前后端 Tauri Command 参数与视图类型传递、Key 的有效性判定与手动清除机制，以及与 `auth.rs` 中账号令牌的异同与复用关系。文档同时给出调用链路示例代码路径、配置文件片段说明、以及密钥写入失败常见原因与解决方案。

## 项目结构
AI 相关能力集中在 `src-tauri/src/ai.rs`；密钥落盘通用原语 `dpapi_encrypt` / `dpapi_decrypt` 定义在 `src-tauri/src/lib.rs`；账号令牌保护封装在 `src-tauri/src/auth.rs`；前端类型与 Tauri 命令调用入口在 `src/api.ts`；`AppSettings` 结构与全局设置读写也在 `src-tauri/src/lib.rs`。

```mermaid
graph TB
    subgraph "前端"
        Front["前端 (react + tauri invoke)"]
        ApiTs["src/api.ts<br/>AiSettingsView / invoke 调用"]
    end

    subgraph "Tauri 后端"
        Lib["src-tauri/src/lib.rs<br/>AppSettings / dpapi_* / settings 读写"]
        AiMod["src-tauri/src/ai.rs<br/>AiSettingsView / save_settings / get_settings_view"]
        AuthMod["src-tauri/src/auth.rs<br/>protect / unprotect / refresh_token_enc"]
    end

    subgraph "系统与磁盘"
        Dpapi["Windows DPAPI<br/>CryptProtectData / CryptUnprotectData"]
        SettingsFile["data_dir/settings.json<br/>字段: ai_enabled / ai_base_url / ai_model / ai_key / ai_name"]
        Secrets["data_dir/curseforge.key<br/>CurseForge API Key（同 DPAPI 落盘）"]
    end

    subgraph "外部服务"
        LLM["OpenAI 兼容 LLM<br/>/v1/chat/completions 或 /chat/completions"]
    end

    Front --> ApiTs
    ApiTs --> Lib
    Lib --> AiMod
    AiMod --> AuthMod
    AiMod --> Dpapi
    AuthMod --> Dpapi
    Lib --> SettingsFile
    Lib --> Secrets
    AiMod --> LLM
```

**图源**
- [ai.rs:24-39](file://src-tauri/src/ai.rs#L24-L39)
- [lib.rs:62-100](file://src-tauri/src/lib.rs#L62-L100)
- [lib.rs:298-315](file://src-tauri/src/lib.rs#L298-L315)
- [auth.rs:290-300](file://src-tauri/src/auth.rs#L290-L300)
- [lib.rs:515-600](file://src-tauri/src/lib.rs#L515-L600)

**章节来源**
- [ai.rs:1-39](file://src-tauri/src/ai.rs#L1-L39)
- [lib.rs:62-100](file://src-tauri/src/lib.rs#L62-L100)
- [lib.rs:298-315](file://src-tauri/src/lib.rs#L298-L315)

## 核心组件
- `AppSettings`：应用级 JSON 配置结构体，包含 `ai_enabled`、`ai_base_url`、`ai_model`、`ai_key`、`ai_name` 五个与 AI 相关的字段，全部通过 `serde(default)` 保持向后兼容。
- `AiSettingsView`：暴露给前端的只读视图，含 `enabled`、`base_url`、`model`、`key_set`、`name`。`key_set` 由 `ai_key` 是否为空推导，避免直接把密文返回给前端。
- DPAPI 封装：`dpapi_encrypt` / `dpapi_decrypt` 通过 Windows `Crypt32` 库函数实现本地凭据保护；非 Windows 平台走明文回退。
- 账号令牌封装：`auth::protect` / `auth::unprotect` 使用统一的 `enc:` 前缀标记，内部复用同一套 DPAPI 加解密通道。
- Tauri Command：`ai_get_settings` / `ai_save_settings` / `ai_test_chat` / `ai_install_companion` 暴露为跨进程 RPC 命令。

**章节来源**
- [lib.rs:62-100](file://src-tauri/src/lib.rs#L62-L100)
- [lib.rs:139-180](file://src-tauri/src/lib.rs#L139-L180)
- [ai.rs:24-39](file://src-tauri/src/ai.rs#L24-L39)
- [ai.rs:659-713](file://src-tauri/src/ai.rs#L659-L713)
- [auth.rs:290-300](file://src-tauri/src/auth.rs#L290-L300)

## 架构总览
AI Key 的生命周期分为四个阶段：**前端写入 → 后端保护 → 加密落盘 → 运行时解密密令**。

```mermaid
sequenceDiagram
    participant FE as "前端 (React)"
    participant Cmd as "Tauri Command (ai_save_settings)"
    participant Mod as "ai.rs save_settings"
    participant Auth as "auth::protect"
    participant DP as "lib.rs dpapi_encrypt"
    participant Disk as "data_dir/settings.json"

    FE->>Cmd: "invoke('ai_save_settings', { enabled, base_url, model, key, name })"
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
- [ai.rs:659-713](file://src-tauri/src/ai.rs#L659-L713)
- [auth.rs:290-300](file://src-tauri/src/auth.rs#L290-L300)
- [lib.rs:298-315](file://src-tauri/src/lib.rs#L298-L315)
- [lib.rs:515-600](file://src-tauri/src/lib.rs#L515-L600)

## 详细组件分析

### 1. 密钥持久化路径与字段命名
密钥最终存放在应用数据目录下的 `settings.json` 中，键名为 `ai_key`。读取路径由 `settings_file` 返回 `data_dir(app)?.join("settings.json")`，读写采用临时文件 + rename 原子写入策略以避免部分写入损坏。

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
- [lib.rs:290-315](file://src-tauri/src/lib.rs#L290-L315)

`AppSettings` 中与 AI 相关的字段及默认值如下：

| 字段名 | 类型 | 默认值 | 说明 |
|---|---|---|---|
| `ai_enabled` | `bool` | `true` | 是否启用 AI 伙伴服务 |
| `ai_base_url` | `String` | 空串 | OpenAI 兼容服务端点，空时取内置 `https://api.deepseek.com` |
| `ai_model` | `String` | 空串 | 模型名，空时取 `deepseek-chat` |
| `ai_key` | `String` | 空串 | DPAPI 保护的加密串，以 `enc:` 开头 |
| `ai_name` | `String` | 空串 | 伙伴名称，空时取 `小七` |

**章节来源**
- [lib.rs:80-95](file://src-tauri/src/lib.rs#L80-L95)
- [lib.rs:151-156](file://src-tauri/src/lib.rs#L151-L156)
- [lib.rs:298-315](file://src-tauri/src/lib.rs#L298-L315)

### 2. DPAPI 加解密实现
`lib.rs` 在 `#[cfg(windows)]` 下直接链接 `Crypt32` 的 `CryptProtectData` / `CryptUnprotectData`，把输入字符串包装为 `Blob` 结构体传入，解密成功后用 `LocalFree` 释放系统分配内存。非 Windows 分支返回明文。

- 加密入口：`dpapi_encrypt(&str) -> Result<Vec<u8>, String>`
- 解密入口：`dpapi_decrypt(&[u8]) -> Result<String, String>`
- 失败时返回 `"Windows 凭据加密调用失败"` / `"Windows 凭据解密调用失败"` 错误文本，便于上层定位。

调用链示例（写入阶段）：
`ai_save_settings` → `auth::protect(trimmed)` → `encrypt_secret` → `dpapi_encrypt` → 磁盘密文。

调用链示例（读取阶段）：
`chat_reply` → `auth::unprotect(settings.ai_key)` → `decrypt_secret` → `dpapi_decrypt` → 明文 Key。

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
        +ensure_server(app, player) Vec~String~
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
```

**图源**
- [lib.rs:515-600](file://src-tauri/src/lib.rs#L515-L600)
- [lib.rs:600-620](file://src-tauri/src/lib.rs#L600-L620)
- [auth.rs:290-300](file://src-tauri/src/auth.rs#L290-L300)
- [ai.rs:659-713](file://src-tauri/src/ai.rs#L659-L713)

**章节来源**
- [lib.rs:515-620](file://src-tauri/src/lib.rs#L515-L620)

### 3. 前端与后端的 Key 传输方式
前端通过 `src/api.ts` 中的 `AiSettingsView` 类型接收后端视图，并使用 `invoke("ai_get_settings")` / `invoke("ai_save_settings", { settings })` / `invoke("ai_test_chat", { message })` 等命令与后端交互。

- **`get_settings_view`** 不返回 `ai_key` 字段本身，只返回 `key_set: true/false`，这是安全设计：密文从不进入 IPC 协议栈。
- **`save_settings`** 接受 `AiSettingsInput`（含 `key: Option<String>`），当 `key` 为非空时才会执行 `auth::protect` 并写盘；清空 Key 时传空字符串或省略即可。
- **`test_chat`** 用于在设置页做连通性校验，会真实调用一次 LLM 接口并返回对话结果。

```mermaid
flowchart TD
    A(["前端 AiSettingsInput"]) --> B{"key 是否为空?"}
    B -->|非空| C["auth::protect(trimmed)"]
    C --> D["dpapi_encrypt(value)"]
    D --> E["写入 settings.json"]
    B -->|为空| F["保留已有 ai_key"]
    F --> E
    E --> G["返回 AiSettingsView(key_set = !ai_key.isEmpty())"]
```

**图源**
- [ai.rs:659-713](file://src-tauri/src/ai.rs#L659-L713)
- [lib.rs:2136-2143](file://src-tauri/src/lib.rs#L2136-L2143)
- [api.ts:203-212](file://src/api.ts#L203-L212)

**章节来源**
- [ai.rs:659-713](file://src-tauri/src/ai.rs#L659-L713)
- [lib.rs:2136-2143](file://src-tauri/src/lib.rs#L2136-L2143)
- [api.ts:203-212](file://src/api.ts#L203-L212)

### 4. 密钥有效期与手动清除机制
当前代码中 **没有独立的「有效期」字段**；Key 的有效性由以下两个维度共同判定：

- **存在性判定**：`ai_key` 非空即视为已配置，`AiSettingsView.key_set` 据此置 `true`。
- **可用性判定**：首次调用人工智能对话时，若 `ai_key` 为空，返回 `"还没有配置 AI 接口密钥（设置 → AI 伙伴）"` 提示用户补配。

手动清除场景体现在：前端在设置页清空 Key 并提交后，`save_settings` 会把 `ai_key` 恢复为空串，随后 `key_set` 自动变回 `false`。此外，对于 CurseForge 这类独立密钥，提供显式 `clear_curseforge_key` Tauri 命令删除对应 `curseforge.key` 文件；AI Key 则通过「清空提交」的方式间接实现清除。

```mermaid
stateDiagram-v2
    [*] --> 未配置
    未配置 --> 已配置 : "保存非空 key"
    已配置 --> 未配置 : "保存空 key / 覆盖为空白"
    已配置 --> 已配置 : "更新 base_url / model / name"
    未配置 --> 尝试请求 : "发起 chat/test_chat"
    尝试请求 --> 已配置 : "调用 auth::unprotect 成功"
    尝试请求 --> 未配置 : "ai_key 为空 → 报错提示"
```

**图源**
- [ai.rs:476-479](file://src-tauri/src/ai.rs#L476-L479)
- [ai.rs:659-713](file://src-tauri/src/ai.rs#L659-L713)
- [lib.rs:705-720](file://src-tauri/src/lib.rs#L705-L720)

**章节来源**
- [ai.rs:476-479](file://src-tauri/src/ai.rs#L476-L479)
- [ai.rs:659-713](file://src-tauri/src/ai.rs#L659-L713)
- [lib.rs:705-720](file://src-tauri/src/lib.rs#L705-L720)

### 5. DPAPI 与 `auth.rs` 账号令牌的异同与复用关系
两者共用同一套底层 `dpapi_encrypt` / `dpapi_decrypt`，但在应用层存在差异：

| 维度 | AI API Key（`ai.rs`） | 账号令牌（`auth.rs`） |
|---|---|---|
| 存储位置 | `settings.json` 的 `ai_key` 字段 | `accounts.json` 的 `refresh_token_enc` |
| 加解密封装 | 直接调用 `auth::protect` / `auth::unprotect` | 模块内 `protect` / `unprotect` 封装 |
| 前缀标记 | `auth::protect` 输出 `enc:<base64>` | 同样输出 `enc:<base64>` |
| 解密入口 | `chat_reply` 中 `auth::unprotect(&settings.ai_key)` | `decrypt_secret(&account.refresh_token_enc)` |
| 用途 | 调用 LLM `/v1/chat/completions` | Minecraft 账户刷新令牌续期 |
| 额外校验 | 无，仅判空 | 登录流程中需 `kind != "microsoft"` 或为空才跳过 |

复用关系关键点：`auth.rs` 的 `protect` / `unprotect` 内部调用 `encrypt_secret` / `decrypt_secret`，后者再调用 `lib.rs` 的 `dpapi_encrypt` / `dpapi_decrypt`。因此 AI Key 与账号令牌本质上复用同一 DPAPI 通道，只是持久化载体不同。

```mermaid
flowchart LR
    Dpapi["lib.rs dpapi_encrypt / dpapi_decrypt"] --> AuthFn["auth.rs protect / unprotect"]
    AuthFn --> AiKey["ai.rs ai_key"]
    AuthFn --> AccToken["auth.rs refresh_token_enc"]
```

**图源**
- [auth.rs:290-300](file://src-tauri/src/auth.rs#L290-L300)
- [auth.rs:260-282](file://src-tauri/src/auth.rs#L260-L282)
- [ai.rs:476-479](file://src-tauri/src/ai.rs#L476-L479)

**章节来源**
- [auth.rs:290-300](file://src-tauri/src/auth.rs#L290-L300)
- [auth.rs:260-282](file://src-tauri/src/auth.rs#L260-L282)
- [ai.rs:476-479](file://src-tauri/src/ai.rs#L476-L479)

### 6. AI Key 写入失败：常见原因与解决方案
以下原因均能导致 `save_settings` 的 `write_settings` 或 `dpapi_encrypt` 返回错误，前端收到 `Result<(), String>` 的 Err。

| 常见原因 | 表现 | 解决方案 |
|---|---|---|
| **权限不足** | `fs::create_dir_all` 或 `fs::write` 抛错，错误信息为目录操作失败 | 确保运行用户对 `data_dir` 所在分区有写权限，必要时以管理员身份重启启动器 |
| **磁盘已满 / 介质只读** | `fs::write` 报错，通常伴随 I/O 错误码 | 检查目标磁盘剩余空间与挂载选项，更换可写磁盘 |
| **Windows 域环境限制** | `CryptProtectData` 返回值非零，返回 `"Windows 凭据加密调用失败"` | 该错误来自 `lib.rs` 的 `dpapi_encrypt`；在域控策略禁用了 DPAPI 的场景，需联系管理员开放，或在非 Windows 环境部署（非 Windows 分支降级为明文） |
| **解密失败（旧版本迁移）** | `CryptUnprotectData` 返回非零，返回 `"Windows 凭据解密调用失败"` | 确认运行用户与加密时的用户一致；重装运行环境会导致 DPAPI 上下文不一致 |
| **代理地址格式非法** | `save_settings` 在 `normalized_proxy` 处直接报 `"代理地址必须是完整 URL"` | 填入合法 `http://` 或 `https://` 地址 |
| **Key 被静默丢弃** | 前端提交了空 `key` 或未传 `key` | 提交非空值才会触发 `auth::protect`；清空请明确提交空串 |

```mermaid
flowchart TD
    Start(["save_settings 调用"]) --> WriteTmp["write tmp settings file"]
    WriteTmp --> Ok{"写入成功?"}
    Ok -->|否| ErrWrite["返回 I/O 错误"]
    Ok -->|是| Rename["rename tmp → settings.json"]
    Rename --> Ok2{"重命名成功?"}
    Ok2 -->|否| ErrRename["返回重命名错误"]
    Ok2 --> Done(["设置生效"])
    Start --> Protect["dpapi_encrypt 保护 Key"]
    Protect --> POk{"成功?"}
    POk -->|否| ErrEnc["返回 Windows 凭据加密调用失败"]
    POk -->|是| WriteTmp
```

**图源**
- [lib.rs:298-315](file://src-tauri/src/lib.rs#L298-L315)
- [lib.rs:515-600](file://src-tauri/src/lib.rs#L515-L600)
- [lib.rs:705-720](file://src-tauri/src/lib.rs#L705-L720)
- [ai.rs:659-713](file://src-tauri/src/ai.rs#L659-L713)

**章节来源**
- [lib.rs:298-315](file://src-tauri/src/lib.rs#L298-L315)
- [lib.rs:515-620](file://src-tauri/src/lib.rs#L515-L620)
- [lib.rs:705-720](file://src-tauri/src/lib.rs#L705-L720)

## 依赖关系分析
AI Key 的依赖链自上而下可分为四层：前端 API 调用 → Tauri Command → 业务模块 → DPAPI 系统调用。

```mermaid
graph TB
    ApiTs["src/api.ts"] --> CmdGet["lib.rs ai_get_settings"]
    ApiTs --> CmdSave["lib.rs ai_save_settings"]
    CmdGet --> AiGet["ai.rs get_settings_view"]
    CmdSave --> AiSave["ai.rs save_settings"]
    AiSave --> AuthP["auth.rs protect"]
    AuthP --> DpEnc["lib.rs dpapi_encrypt"]
    CmdGet --> ReadSet["lib.rs read_settings"]
    ReadSet --> SettingsFile["data_dir/settings.json"]
    AiGet --> SettingsFile
```

**图源**
- [api.ts:203-212](file://src/api.ts#L203-L212)
- [lib.rs:3933-3954](file://src-tauri/src/lib.rs#L3933-L3954)
- [lib.rs:4551-4554](file://src-tauri/src/lib.rs#L4551-L4554)
- [ai.rs:659-713](file://src-tauri/src/ai.rs#L659-L713)

**章节来源**
- [api.ts:203-212](file://src/api.ts#L203-L212)
- [lib.rs:3933-3954](file://src-tauri/src/lib.rs#L3933-L3954)
- [lib.rs:4551-4554](file://src-tauri/src/lib.rs#L4551-L4554)
- [ai.rs:659-713](file://src-tauri/src/ai.rs#L659-L713)

## 性能考量
- DPAPI 加解密属于系统级调用，开销较小但受限于内核调用次数；每次保存都会执行一次 `dpapi_encrypt`，建议避免高频重复写入相同 Key。
- `settings.json` 始终采用「临时文件 + rename」的原子写入，避免并发写入损坏，代价是每次保存都会生成 `.json.tmp` 中间文件。
- `chat_reply` 中先做一次 `auth::unprotect`，后续不再缓存明文，每次请求都重新解密密文，安全性优先于极致性能。
- `AiSettingsView` 只做轻量映射，不涉及网络 IO，渲染性能可忽略。

[本节为通用性能指导，不直接分析具体源码行]

## 故障排查指南
- **现象：设置页显示 `key_set` 为 false，但之前已保存**
  - 检查 `data_dir/settings.json` 中 `ai_key` 是否存在且以 `enc:` 开头；为空即为未配置。
- **现象：保存时报 "Windows 凭据加密调用失败"**
  - 该错误来自 `dpapi_encrypt`，通常是 DPAPI 被域策略禁用或运行上下文切换；可在非 Windows 环境验证（会走明文分支）。
- **现象：对话时报 "还没有配置 AI 接口密钥（设置 → AI 伙伴）"**
  - `ai_key` 为空；请在设置页填入 Key 并保存。
- **现象：CurseForge Key 解密失败**
  - 该错误由 `curseforge_key` 上报，提示 `无法解密 CurseForge 配置`；同样可能源于 DPAPI 上下文变化。

**章节来源**
- [lib.rs:560-600](file://src-tauri/src/lib.rs#L560-L600)
- [ai.rs:476-479](file://src-tauri/src/ai.rs#L476-L479)
- [ai.rs:696-713](file://src-tauri/src/ai.rs#L696-L713)

## 结论
AI 伙伴「小七」的 API Key 通过 `auth::protect` 包裹为 `enc:` 前缀密文，最终经 `lib.rs` 的 `dpapi_encrypt` 使用 Windows DPAPI 加密并存入 `settings.json` 的 `ai_key` 字段。前端仅能看到 `key_set` 布尔标志，密文永不离开后端。与账号令牌相比，两者复用了同一 DPAPI 通道，仅在持久化载体与解析入口上有所区别。当前实现以「存在性 + 调用时可用性」判定 Key 有效期，未引入过期时间；手动清除则通过清空提交实现。常见问题集中在磁盘权限、域环境 DPAPI 限制与运行上下文一致性方面。

[本节为总结性内容，不引用具体源码行]