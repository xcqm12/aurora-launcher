# DPAPI 凭据与令牌存储机制

<cite>
**本文引用的文件**
- [auth.rs](file://src-tauri/src/auth.rs)
- [ai.rs](file://src-tauri/src/ai.rs)
- [lib.rs](file://src-tauri/src/lib.rs)
- [yggdrasil.rs](file://src-tauri/src/yggdrasil.rs)
- [Cargo.toml](file://src-tauri/Cargo.toml)
- [README.md](file://README.md)
</cite>

## 目录
1. [简介](#简介)
2. [项目结构与职责边界](#项目结构与职责边界)
3. [核心数据结构](#核心数据结构)
4. [架构总览](#架构总览)
5. [详细组件分析](#详细组件分析)
6. [依赖关系分析](#依赖关系分析)
7. [性能与实现特征](#性能与实现特征)
8. [常见风险与排查指南](#常见风险与排查指南)
9. [结论](#结论)
10. [附录：字段安全分类表](#附录字段安全分类表)

## 简介

Aurora 启动器使用 Rust + Tauri 2 构建，负责微软设备码登录、LittleSkin（Yggdrasil）账号管理、离线账户、AI 伙伴配置以及实例启动。它明确区分两类敏感信息：

- **密码类数据**：例如 LittleSkin 登录口令。该类数据不应落盘，应用仅在内存中持有并用于发起网络请求。
- **令牌或 API Key 类数据**：例如 Mojang 访问令牌、Microsoft OAuth 刷新令牌、LittleSkin 的 OAuth 刷新令牌，以及 AI 对话 API Key。这类值虽然不能明文落盘，但可以依赖操作系统提供的受保护存储能力进行加密保存。

在 Windows 上，项目通过 Rust FFI 调用 Windows CryptoAPI 的 `CryptProtectData` / `CryptUnprotectData` 完成本机用户级加密；在非 Windows 编译目标上，这些值会退化为普通字符串落盘，这是一种可识别的降级行为，而不是“自动换用其他加密算法”。文档的目标是把这套机制的实现路径、边界、错误处理和替代方案讲清楚。

**本节为概念性说明，未直接分析具体代码行。**

## 项目结构与职责边界

DPAPI 凭据机制分布在两个层次：

| 层次 | 文件 | 职责 |
| --- | --- | --- |
| 原生封装层 | [lib.rs:515-643](file://src-tauri/src/lib.rs#L515-L643) | 提供 `dpapi_encrypt`、`dpapi_decrypt`，并在非 Windows 目标回退到裸字节读写。 |
| 业务策略层 | [auth.rs:264-300](file://src-tauri/src/auth.rs#L264-L300) | 定义 `encrypt_secret`、`decrypt_secret`、`protect`、`unprotect`，决定哪些字段需要封套前缀和基线处理。 |
| 账号持久层 | [auth.rs:209-262](file://src-tauri/src/auth.rs#L209-L262)、[yggdrasil.rs:297-319](file://src-tauri/src/yggdrasil.rs#L297-L319) | 决定账号结构体中的受保护字段如何写入 `accounts.json`。 |
| AI Key 存取层 | [ai.rs:474-480](file://src-tauri/src/ai.rs#L474-L480)、[ai.rs:686-690](file://src-tauri/src/ai.rs#L686-L690) | 从 `AppSettings` 解密出 AI Key，并在保存时加密写回。 |
| 设置暴露层 | [lib.rs:2140-2145](file://src-tauri/src/lib.rs#L2140-L2145)、[lib.rs:2236-2245](file://src-tauri/src/lib.rs#L2236-L2245) | 读取设置时主动清空 AI Key，避免通过通用设置接口泄露密文。 |

```mermaid
graph TB
    A["前端界面"] --> B["Tauri 命令<br/>lib.rs 设置接口"]
    B --> C["业务策略层<br/>auth.rs protect 与 unprotect"]
    C --> D["系统凭据封装<br/>lib.rs dpapi_encrypt / dpapi_decrypt"]
    D --> E["Windows CryptoAPI<br/>CryptProtectData / CryptUnprotectData"]
    B --> F["账号持久化<br/>auth.rs accounts.json"]
    B --> G["AI 设置接口<br/>ai.rs save_settings"]
    G --> C
```

**图表来源**
- [lib.rs:515-643](file://src-tauri/src/lib.rs#L515-L643)
- [auth.rs:264-300](file://src-tauri/src/auth.rs#L264-L300)
- [auth.rs:209-262](file://src-tauri/src/auth.rs#L209-L262)
- [ai.rs:474-480](file://src-tauri/src/ai.rs#L474-L480)
- [ai.rs:686-690](file://src-tauri/src/ai.rs#L686-L690)
- [lib.rs:2140-2145](file://src-tauri/src/lib.rs#L2140-L2145)

**本节来源**
- [auth.rs:209-300](file://src-tauri/src/auth.rs#L209-L300)
- [lib.rs:515-643](file://src-tauri/src/lib.rs#L515-L643)
- [ai.rs:474-480](file://src-tauri/src/ai.rs#L474-L480)
- [ai.rs:686-690](file://src-tauri/src/ai.rs#L686-L690)

## 核心数据结构

### `Account` 字段与安全定位

`Account` 是账户主持久模型。其中只有少数几个字段承载密钥材料：

| 字段 | 安全含义 | 存储形式 |
| --- | --- | --- |
| `id`、`kind`、`name`、`uuid` | 身份标识 | 明文 |
| `xuid` | Xbox 关联标识 | 明文 |
| `access_token` | Mojang 访问令牌或 Yggdrasil 会话令牌 | 密文，需先解码再解包 |
| `expires_at` | 过期时间戳 | 明文 |
| `refresh_token_enc` | OAuth 刷新令牌 | 密文 |
| `server`、`client_token`、`metadata` | 服务器地址与客户端元数据 | 明文 |

注意 `refresh_token_enc` 名称中的 `_enc` 后缀本身就是设计契约：它永远携带已加密的内容。而 `access_token` 没有后缀，因此需要通过 `protect` / `unprotect` 的前缀判断来区分。

### `AccountView`：面向界面的脱敏视图

`AccountView` 只输出 `id`、`kind`、`name`、`uuid`、`active`、`server`，不包含任何令牌、刷新令牌、用户名之外的私人标记。它是列表、选择等只读场景的唯一合法来源。

### `LaunchAccount`：启动管线专用模型

`LaunchAccount` 代表真正交给 Minecraft 加载流程使用的凭证。它的 `access_token` 一定是当前可用、已经解码后的明文字符串；其余字段包括名称、UUID、用户类型、Xbox UID、Minecraft 客户端 ID 及可选的 authlib-injector 配置。这个结构体不经过 JSON 长期落盘，只作为一次启动会话的数据载体。

```mermaid
classDiagram
    class Account {
        +string id
        +string kind
        +string name
        +string uuid
        +string xuid
        +string access_token
        +u64 expires_at
        +string refresh_token_enc
        +string server
        +string client_token
        +string metadata
    }

    class AccountView {
        +string id
        +string kind
        +string name
        +string uuid
        +bool active
        +string server
    }

    class LaunchAccount {
        +string name
        +string uuid
        +string access_token
        +string user_type
        +string client_id
        +string xuid
        +LaunchAuthlib authlib
    }

    Account --> AccountView : "创建脱敏视图"
    Account --> LaunchAccount : "解密后用于启动"
```

**图表来源**
- [auth.rs:7-61](file://src-tauri/src/auth.rs#L7-L61)

**本节来源**
- [auth.rs:7-61](file://src-tauri/src/auth.rs#L7-L61)
- [auth.rs:209-235](file://src-tauri/src/auth.rs#L209-L235)

## 架构总览

DPAPI 凭据流的关键点是“写入路径不同、读取路径不同”，但都围绕两条主线：

1. **Microsoft 账户主线路**：登录完成后把 Mojang 访问令牌和 OAuth 刷新令牌写入 `accounts.json`，下次读取时按需刷新并生成 `LaunchAccount`。
2. **AI 助手钥匙线路**：AI Key 保存在全局设置中，调用 LLM 接口前才一次性解密并使用。

```mermaid
sequenceDiagram
    participant UI as "用户界面"
    participant Auth as "账号服务<br/>auth.rs"
    participant Ygg as "Yggdrasil 代理<br/>yggdrasil.rs"
    participant Set as "设置模块<br/>ai.rs"
    participant Sys as "Windows 凭据子系统"

    UI->>Auth: "Microsoft 登录"
    Auth->>Sys: "dpapi_encrypt 刷新令牌"
    Sys-->>Auth: "已加密字节序列"
    Auth->>Auth: "base64 编码并存入 accounts.json"

    UI->>Set: "配置 AI Key"
    Set->>Sys: "dpapi_encrypt 写入设置"
    Sys-->>Set: "已加密值"

    Note over UI,Set: "密码类数据仅进入 HTTP 请求，不落盘"

    Auth->>Sys: "dpapi_decrypt 读取令牌"
    Sys-->>Auth: "原始令牌"
    Auth-->>UI: "LaunchAccount 明文凭据"
```

**图表来源**
- [auth.rs:755-779](file://src-tauri/src/auth.rs#L755-L779)
- [auth.rs:860-870](file://src-tauri/src/auth.rs#L860-L870)
- [yggdrasil.rs:297-319](file://src-tauri/src/yggdrasil.rs#L297-L319)
- [ai.rs:474-480](file://src-tauri/src/ai.rs#L474-L480)
- [ai.rs:686-690](file://src-tauri/src/ai.rs#L686-L690)
- [lib.rs:515-643](file://src-tauri/src/lib.rs#L515-L643)

**本节来源**
- [auth.rs:755-779](file://src-tauri/src/auth.rs#L755-L779)
- [auth.rs:860-870](file://src-tauri/src/auth.rs#L860-L870)
- [yggdrasil.rs:297-319](file://src-tauri/src/yggdrasil.rs#L297-L319)
- [ai.rs:474-480](file://src-tauri/src/ai.rs#L474-L480)
- [ai.rs:686-690](file://src-tauri/src/ai.rs#L686-L690)
- [lib.rs:515-643](file://src-tauri/src/lib.rs#L515-L643)

## 详细组件分析

### Windows DPAPI 封装：`dpapi_encrypt` 与 `dpapi_decrypt`

加密和解密入口位于 `lib.rs`。它在 Windows 上直接引入 `Crypt32.dll` 的 `CryptProtectData` / `CryptUnprotectData`，并通过 `Kernel32.dll` 的 `LocalFree` 释放系统分配的输出缓冲区。参数中传入的标志位是 `0x1`，不使用额外熵输入，也不显示交互提示，因此加解密过程不会弹出凭据对话框。

错误返回形式不是 Rust 标准异常，而是字符串化错误。这是本仓库多处共用的失败表达风格，对上层来说表现为字符串类型的错误消息。若调用底层 API 返回失败，会统一返回“Windows 凭据加密调用失败”或“Windows 凭据解密调用失败”。

非 Windows 分支不做任何系统级保护，直接把字节原样返回，这带来一个重要约束：**跨平台产物在非 Windows 上并不具备等价安全性**。

```mermaid
flowchart TD
    Start(["调用 dpapi_encrypt"]) --> BuildInput["构造输入缓冲长度与指针"]
    BuildInput --> CallProtect["调用 CryptProtectData"]
    CallProtect --> IsOk{"返回值是否成功"}
    IsOk -->|否| ErrEnc["返回 Windows 凭据加密调用失败"]
    IsOk -->|是| ReadOut["复制输出缓冲区内容"]
    ReadOut --> FreeOut["释放系统分配的缓冲区"]
    FreeOut --> Done(["返回已加密字节数组"])

    Start2(["调用 dpapi_decrypt"]) --> BuildInput2["构造解密输入缓冲"]
    BuildInput2 --> CallUnprotect["调用 CryptUnprotectData"]
    CallUnprotect --> IsOk2{"返回值是否成功"}
    IsOk2 -->|否| ErrDec["返回 Windows 凭据解密调用失败"]
    IsOk2 -->|是| FromUtf8["转换 UTF-8 字符串"]
    FromUtf8 --> UtfOk{"UTF-8 是否有效"}
    UtfOk -->|否| ErrUtf["返回解码错误"]
    UtfOk -->|是| Done2(["返回原始密钥"])
```

**图表来源**
- [lib.rs:515-643](file://src-tauri/src/lib.rs#L515-L643)

**本节来源**
- [lib.rs:515-643](file://src-tauri/src/lib.rs#L515-L643)

### 业务加密包装层：`protect` 与 `unprotect`

`auth.rs` 中的 `encrypt_secret` / `decrypt_secret` 承担两个职责：

- Windows：调用 `dpapi_encrypt`，并对结果做 Base64 编码后再落盘。这样做让二进制 DPAPI 数据可以安全放入 JSON。
- 非 Windows：直接对 UTF-8 字节做 Base64 编码，保留可读性并避免破坏 JSON 结构。

`protect(value)` 会为明文加上 `enc:` 前缀；`unprotect(value)` 则检测该前缀，存在时才走解密，不存在时直接原样返回。这种前缀约定让“明文字段”和“密文字段”在同一结构中共享同一命名空间，而不需要大量类型标注。

需要注意的是，`protect` 只对空值快速返回空字符串；如果外层传入空值，后续也不会形成无效密文。

**本节来源**
- [auth.rs:264-300](file://src-tauri/src/auth.rs#L264-L300)

### Microsoft 账号令牌的加密写入与刷新

Microsoft 登录完成后，刷新令牌通过 `encrypt_secret` 写入 `refresh_token_enc`，Mojang 访问令牌通过 `protect` 写入 `access_token`。这两处都在账号对象装配阶段完成。

刷新逻辑有两个关键点：

1. 如果账户类型不是 `microsoft`，或者 `refresh_token_enc` 为空，则返回无法刷新的错误，要求重新登录。
2. 刷新过程中会先尝试获取新刷新令牌；即使服务端没有返回新的刷新令牌，旧值仍可作为后备值参与后续刷新调用。

当刷新令牌本身已经失效时，HTTP 层会返回明确的错误状态；内部再把 `invalid_grant` 或包含 AADSTS70000 的错误描述转译为清晰的重新登录提示。

```mermaid
flowchart TD
    Enter(["进入刷新流程"]) --> KindCheck{"账户类型是否为 microsoft"}
    KindCheck -->|否| FailEmpty["返回无法刷新<br/>请重新登录"]
    KindCheck -->|是| EncCheck{"refresh_token_enc 是否为空"}
    EncCheck -->|是| FailEmpty
    EncCheck -->|否| Decrypt["解密刷新令牌"]
    Decrypt --> PostToken["调用 Microsoft 令牌刷新接口"]
    PostToken --> Success{"响应是否成功"}
    Success -->|否| ParseErr["解析错误或描述"]
    ParseErr --> InvalidGrant{"是否 invalid_grant<br/>或包含 AADSTS70000"}
    InvalidGrant -->|是| ExpireMsg["提示凭据已过期"]
    InvalidGrant -->|否| GenericFail["返回具体错误摘要"]
    Success -->|是| Update["更新访问令牌与新刷新令牌"]
    Update --> Persist["写回 accounts.json"]
    Persist --> Done(["刷新完成"])
```

**图表来源**
- [auth.rs:765-785](file://src-tauri/src/auth.rs#L765-L785)
- [auth.rs:790-845](file://src-tauri/src/auth.rs#L790-L845)

**本节来源**
- [auth.rs:755-845](file://src-tauri/src/auth.rs#L755-L845)

### LittleSkin 与 Yggdrasil 令牌的加密路径

Yggdrasil 账户装配时使用同样的 `auth::protect`，把 Mojang 侧访问令牌和可选的 OAuth 刷新令牌一起写入 `accounts.json`。由于 `refresh_token_enc` 字段名称本身就表示“已加密”，这部分也遵循 `decry pt_secret` / `unprotect` 的双层约定。

准备启动时，若验证失效且本地没有可复用的刷新令牌，会立即提示“请重新登录”；若有刷新令牌，则执行 OAuth 授权流、重建 Minecraft 令牌，再把刷新令牌回写。整个失败链路通过字符串错误向上抛出，而不是吞掉细节。

需要特别强调的是：**LittleSkin 密码只在登录函数中作为参数进入 HTTP 请求，没有被写入账户结构体或 `accounts.json`**。真正的长期凭证是服务端返回的访问令牌、刷新令牌和客户端令牌。

**本节来源**
- [yggdrasil.rs:297-319](file://src-tauri/src/yggdrasil.rs#L297-L319)
- [yggdrasil.rs:810-848](file://src-tauri/src/yggdrasil.rs#L810-L848)

### AI API Key 的 DPAPI 加密读写路径

AI Key 的存储位置与普通设置相同，但它不参与通用设置的前端响应。

写入时，`ai.rs` 中的 `save_settings` 收到前端提交的新 Key，裁剪空白后通过 `auth::protect` 加密写回 `AppSettings.ai_key`，然后整体保存设置。

读取时，`chat_reply` 通过 `auth::unprotect` 解密，并用解密结果构造 Bearer 认证头。若原始密文为空，则返回明确提示，让用户先到设置页配置。

同时，`get_settings_view` 只显示 `key_set: !settings.ai_key.trim().is_empty()`，而通用 `get_settings` 会在返回前强制清空 `ai_key`。这两个点共同构成防止前端意外拿到密文的屏障。

```mermaid
sequenceDiagram
    participant Frontend as "前端设置面板"
    participant AiSave as "ai.rs save_settings"
    participant Auth as "auth.rs protect"
    participant Dpapi as "lib.rs dpapi_encrypt"
    participant Settings as "AppSettings 配置文件"
    participant Chat as "ai.rs chat_reply"

    Frontend->>AiSave: "提交 ai_base_url、model、key"
    AiSave->>Auth: "protect(明文 API Key)"
    Auth->>Dpapi: "windows 分支调用 dpapi_encrypt"
    Dpapi-->>Auth: "Base64 密文"
    Auth-->>AiSave: "enc: 前缀密文"
    AiSave->>Settings: "写回 AppSettings"

    Frontend->>Chat: "发送对话请求"
    Chat->>Auth: "unprotect(settings.ai_key)"
    Auth-->>Chat: "原始 AI API Key"
    Chat->>Frontend: "返回聊天回复"
```

**图表来源**
- [ai.rs:474-480](file://src-tauri/src/ai.rs#L474-L480)
- [ai.rs:686-690](file://src-tauri/src/ai.rs#L686-L690)
- [lib.rs:2140-2145](file://src-tauri/src/lib.rs#L2140-L2145)
- [auth.rs:290-300](file://src-tauri/src/auth.rs#L290-L300)

**本节来源**
- [ai.rs:474-480](file://src-tauri/src/ai.rs#L474-L480)
- [ai.rs:686-690](file://src-tauri/src/ai.rs#L686-L690)
- [lib.rs:2140-2145](file://src-tauri/src/lib.rs#L2140-L2145)

### 为什么“密码不落盘”

本项目对“密码”采取的是严格最小持久化原则。以 Yggdrasil 登录为例，口令是请求参数之一，最终落盘的只是服务端签发的会话令牌、刷新令牌和元数据。

这样设计的实际效果是：

- 文件复制到其他机器后，即使拿到 `accounts.json`，也无法获得 LittleSkin 原始口令。
- 在其他机器上直接解密刷新令牌通常也会失败，因为它由当前 Windows 用户的 DPAPI 上下文绑定。
- 即使将来某个会话令牌泄露，其有效期通常远短于用户口令的有效期，从而缩小攻击窗口。

不过必须指出：如果当前 Windows 登录用户不变，恶意进程可以在同一会话内调用 `CryptUnprotectData`。因此 DPAPI 在这里主要防御的是“静态文件被盗取”和“非本用户视角下的批量窃取”，而不是可信进程内的任意访问。

**本节来源**
- [yggdrasil.rs:297-319](file://src-tauri/src/yggdrasil.rs#L297-L319)
- [auth.rs:755-779](file://src-tauri/src/auth.rs#L755-L779)
- [README.md:1-100](file://README.md#L1-L100)

## 依赖关系分析

依赖主要体现在四个方向：

| 方向 | 依赖方 | 被依赖方 |
| --- | --- | --- |
| 调用方向 | `auth.rs` | `lib.rs::dpapi_encrypt`、`dpapi_decrypt` |
| 调用方向 | `ai.rs` | `auth.rs::protect`、`unprotect` |
| 调用方向 | `yggdrasil.rs` | `auth.rs::protect`、`unprotect` |
| 外部平台 | `lib.rs` | Windows `Crypt32.dll`、`Kernel32.dll` |

```mermaid
graph LR
    Lib["lib.rs<br/>dpapi_encrypt / dpapi_decrypt"] --> Win["Windows CryptoAPI"]
    Auth["auth.rs<br/>protect / unprotect"] --> Lib
    Ygg["yggdrasil.rs<br/>Yggdrasil 账户"] --> Auth
    Ai["ai.rs<br/>AI Key 设置"] --> Auth
```

**图表来源**
- [lib.rs:515-643](file://src-tauri/src/lib.rs#L515-L643)
- [auth.rs:264-300](file://src-tauri/src/auth.rs#L264-L300)
- [yggdrasil.rs:297-319](file://src-tauri/src/yggdrasil.rs#L297-L319)
- [ai.rs:474-480](file://src-tauri/src/ai.rs#L474-L480)
- [ai.rs:686-690](file://src-tauri/src/ai.rs#L686-L690)

**本节来源**
- [lib.rs:515-643](file://src-tauri/src/lib.rs#L515-L643)
- [auth.rs:264-300](file://src-tauri/src/auth.rs#L264-L300)
- [yggdrasil.rs:297-319](file://src-tauri/src/yggdrasil.rs#L297-L319)
- [ai.rs:474-480](file://src-tauri/src/ai.rs#L474-L480)
- [ai.rs:686-690](file://src-tauri/src/ai.rs#L686-L690)

## 性能与实现特征

从存储角度看，DPAPI 加解密是每次读取或写入时的短期操作，不会在高频路径上反复执行：

- 账号加载一次，随后在内存中按需要解码。
- `launch_account` 只解码启动所需令牌。
- AI Key 只在发起对话测试或直接调用聊天时解密。
- 刷新流程会再次写出，但只在令牌轮换时发生。

加密成本来自一次系统调用和若干次内存复制；JSON 序列化、Base64 编码、目录创建和原子替换才是更常见的 I/O 瓶颈。当前实现采用临时文件加重命名的方式写入账户文件，有助于降低半写损坏的风险。

`LibreSSL` / `rustls` 等网络栈由依赖声明提供，DPAPI 部分只连接 Win32 系统库，不引入额外的平台加密库。

**本节来源**
- [auth.rs:209-262](file://src-tauri/src/auth.rs#L209-L262)
- [auth.rs:755-845](file://src-tauri/src/auth.rs#L755-L845)
- [auth.rs:860-880](file://src-tauri/src/auth.rs#L860-L880)
- [ai.rs:686-690](file://src-tauri/src/ai.rs#L686-L690)
- [lib.rs:515-643](file://src-tauri/src/lib.rs#L515-L643)
- [Cargo.toml:1-37](file://src-tauri/Cargo.toml#L1-L37)

## 常见风险与排查指南

### 风险一：备份泄露导致凭证暴露

若将带 `accounts.json` 或秘密文件的磁盘映像、云同步文件夹、ZIP 压缩包备份出去，即使不是当前登录用户，也可能通过其他 Windows 账户或恢复工具尝试解密。更危险的情况是多人共用同一个 Windows 账户：DPAPI 默认以当前用户为主键，同账户下其他程序仍可尝试解密。

**建议**

- 不要把应用数据目录加入个人网盘、Dropbox 或系统自动备份。
- 备份时只保留配置骨架，不要备份 `accounts.json` 和秘密文件。
- 启用磁盘级加密和 Windows 屏幕锁定，减少运行时进程读取机会。
- 在多用户电脑上定期更换 Microsoft 账号令牌和小皮肤账号令牌。

### 风险二：手动编辑后解密失败

如果直接修改文件，可能出现以下情况：

| 现象 | 可能原因 | 处理方式 |
| --- | --- | --- |
| 刷新令牌解密失败 | Base64 文本被截断、换行或多余空格 | 删除对应账户，重新登录 |
| `enc:` 前缀被破坏 | 使用了非 UTF-8 编辑器或 JSON 格式化器 | 清理后重新配置 |
| AI Key 解密失败 | 文件格式改变或内容混入不可见字符 | 清除后重新输入 |
| Linux/macOS 下始终失败 | 当前分支未调用 DPAPI | 重新登录或使用环境变量途径 |

**排查步骤**

1. 打开数据目录，确认 `accounts.json` 是否存在且能正常作为 JSON 解析。
2. 检查密文字段是否符合 `enc:` 前缀 + Base64 字符集。
3. 检查错误消息是否包含“Windows 凭据解密调用失败”或“解码错误”。
4. 若错误来自刷新路径，优先尝试完整重新登录；刷新令牌本身可能已在 Microsoft 侧失效。
5. 若 AI Key 无法使用，先关闭“已设置”的视觉状态，重新保存一遍。

**本节来源**
- [auth.rs:264-300](file://src-tauri/src/auth.rs#L264-L300)
- [auth.rs:790-845](file://src-tauri/src/auth.rs#L790-L845)
- [ai.rs:474-480](file://src-tauri/src/ai.rs#L474-L480)
- [lib.rs:568-643](file://src-tauri/src/lib.rs#L568-L643)

### 风险三：非 Windows 平台不具备等价加密

`not(windows)` 分支仅做 Base64 编码，没有替换为 `keyring`、`macOS keychain`、`GNOME Secret Service`、`DPAPI-CNG` 等价封装或其他硬件绑定存储。因此：

- Linux/macOS 上这些值以 Base64 形式保存在配置文件中。
- Tauri Webview 本身不提供操作系统凭据存储，不能直接绕过这个问题。
- 发布版本若支持多平台，应在配置中明确标注安全等级差异。

**替代方案建议**

| 平台 | 推荐方案 | 实施要点 |
| --- | --- | --- |
| Linux | `secret-service-rs` 对接 Secret Service 协议 | 将密文存入桌面环境，而非明文 JSON |
| macOS | `security-framework` 或 `security-interface` 调用 Keychain | 与用户登录会话绑定 |
| Windows | 现有 DPAPI 封装 | 增加加密版本号和元数据前缀 |
| 通用抽象层 | 新增平台特性开关 | 保持前端只看到“已配置 / 未配置” |
| 离线或无密钥环环境 | 用户口令派生密钥 + 本地密文 | 明确告知风险，不得替代操作系统级隔离 |

**本节来源**
- [auth.rs:264-294](file://src-tauri/src/auth.rs#L264-L294)
- [lib.rs:515-568](file://src-tauri/src/lib.rs#L515-L568)

## 结论

Aurora 启动器的 DPAPI 凭据机制围绕三个约定运行：

1. **密码不落盘**：口令仅用于网络请求，长期凭证落在令牌和刷新令牌中。
2. **令牌与 API Key 使用系统级凭据存储**：Windows 上使用 `CryptProtectData` / `CryptUnprotectData`，非 Windows 上降级为可读形式。
3. **通过前缀与视图层控制可见性**：`enc:` 前缀区分密文，`AccountView` 屏蔽令牌，通用设置返回时清空 AI Key。

这套设计能有效阻止静态文件被简单复制到其他机器后直接还原，但在单用户 Windows 环境中仍不是进程级零信任保护。对于需要更高保证的场景，应补齐非 Windows 平台的等价凭据存储，并为密文增加格式版本和校验信息，以便未来平滑迁移到更强的系统级加密后端。

[本节为总结性内容，不直接分析具体代码行]

## 附录：字段安全分类表

| 数据来源 | 字段 | 落盘类型 | 是否需要 DPAPI | 典型用途 |
| --- | --- | --- | --- | --- |
| Microsoft 账户 | `access_token` | 密文 | 是 | 调用 Mojang 服务 |
| Microsoft 账户 | `refresh_token_enc` | 密文 | 是 | 续期 Microsoft 登录态 |
| LittleSkin 账户 | `access_token` | 密文 | 是 | 调用外置登录体系 |
| LittleSkin 账户 | `refresh_token_enc` | 密文 | 是 | 重新签发 OAuht/Mojang 令牌 |
| LittleSkin 登录 | 用户口令 | 不落盘 | 不适用 | 单次登录请求 |
| AI 助手 | `ai_key` | 密文 | 是 | OpenAI 兼容接口 Bearer 认证 |
| 公开元数据 | `name`、`uuid`、`kind` | 明文 | 否 | 展示、选择、匹配 |
| 启动会话 | `LaunchAccount.access_token` | 内存 | 读取后立即使用 | 交给 Minecraft 加载器 |
| CurseForge | 本地 API Key | 密文或非 Windows 明文 | 同平台约定 | 配置下载代理 |

**本节来源**
- [auth.rs:7-61](file://src-tauri/src/auth.rs#L7-L61)
- [auth.rs:264-300](file://src-tauri/src/auth.rs#L264-L300)
- [auth.rs:755-785](file://src-tauri/src/auth.rs#L755-L785)
- [yggdrasil.rs:297-319](file://src-tauri/src/yggdrasil.rs#L297-L319)
- [yggdrasil.rs:810-848](file://src-tauri/src/yggdrasil.rs#L810-L848)
- [ai.rs:474-480](file://src-tauri/src/ai.rs#L474-L480)
- [lib.rs:500-518](file://src-tauri/src/lib.rs#L500-L518)
- [lib.rs:515-643](file://src-tauri/src/lib.rs#L515-L643)
- [lib.rs:2140-2145](file://src-tauri/src/lib.rs#L2140-L2145)