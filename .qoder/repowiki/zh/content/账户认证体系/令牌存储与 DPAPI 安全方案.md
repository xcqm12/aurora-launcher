# 令牌存储与 DPAPI 安全方案

<cite>
**本文档引用的文件**
- [auth.rs](file://src-tauri/src/auth.rs)
- [lib.rs](file://src-tauri/src/lib.rs)
- [yggdrasil.rs](file://src-tauri/src/yggdrasil.rs)
</cite>

## 目录
1. [引言](#引言)
2. [项目结构定位](#项目结构定位)
3. [核心数据结构：Account 与 AccountView](#核心数据结构account-与-accountview)
4. [令牌生命周期与刷新流程](#令牌生命周期与刷新流程)
5. [DPAPI 加密调用约定与降级行为](#dpapi-加密调用约定与降级行为)
6. [账号增删改查数据流](#账号增删改查数据流)
7. [配置落盘与 JSON 示例](#配置落盘与-json-示例)
8. [跨机器迁移限制](#跨机器迁移限制)
9. [依赖关系分析](#依赖关系分析)
10. [故障排查指南](#故障排查指南)
11. [结论](#结论)

## 引言

Aurora Launcher 的登录态与账号信息持久化集中在 `src-tauri` 端的 Rust 后端（`auth.rs`、`lib.rs`）。本章聚焦于令牌的持久化与安全存储策略，作为后续第 18 章「安全综合」的桥梁。核心要点如下：

- `access_token` 以**明文**形式保存在账户文件中，用于启动时快速读取并构造 `LaunchAccount`，避免每次都发起网络请求。
- `refresh_token_enc` 通过 `encrypt_secret` / `decrypt_secret` 包装，在 Windows 上经 DPAPI（`CryptProtectData` / `CryptUnprotectData`）加密后落盘，解密失败返回空串或错误，不崩溃。
- `client_token`、`metadata`、`expires_at`、`server` 等辅助字段用于标识账户来源、兼容旧版协议以及判断令牌有效期。
- 令牌刷新在启动时按 `expires_at <= unix_now()` 判定触发，依次走 XSTS → Mojang 换票链路。
- `AppSettings.active_account` 以字符串形式的 `Account.id` 引用当前激活账号，账号增删改后自动同步该标记。

## 项目结构定位

本节关注 Aurora Launcher 中与令牌持久化直接相关的模块边界：

```mermaid
graph TB
    subgraph "前端层"
        UI["React 界面"]
    end
    subgraph "Tauri 后端"
        LIB["lib.rs<br/>设置读写 / DPAPI 封装 / Tauri 命令注册"]
        AUTH["auth.rs<br/>Account / AccountView / 登录与刷新 / 账户列表"]
        YGG["yggdrasil.rs<br/>自建 Yggdrasil 服务器适配"]
    end
    subgraph "磁盘文件"
        ACCOUNTS["accounts.json<br/>Account 数组"]
        SETTINGS["settings.json<br/>AppSettings.active_account"]
    end
    subgraph "外部服务"
        MS["login.microsoftonline.com"]
        XBOX["user.auth.xboxlive.com"]
        MOJANG["authserver.mojang.com"]
    end

    UI --> LIB
    LIB --> AUTH
    AUTH --> ACCOUNTS
    LIB --> SETTINGS
    AUTH --> MS
    AUTH --> XBOX
    AUTH --> MOJANG
    LIB --> YGG
```

**图表来源**
- [auth.rs:1-40](file://src-tauri/src/auth.rs#L1-L40)
- [lib.rs:62-160](file://src-tauri/src/lib.rs#L62-L160)
- [lib.rs:237-265](file://src-tauri/src/auth.rs#L237-L265)

关键路径说明：
- `auth.rs` 定义 `Account`、`AccountView`、`LaunchAccount`，实现登录、轮询、刷新、账号读写。
- `lib.rs` 提供 `read_settings` / `write_settings` / `data_dir` / `unix_now` / `dpapi_encrypt` / `dpapi_decrypt` 等基础设施。
- `accounts.json` 存放 `Vec<Account>`；`settings.json` 存放 `AppSettings`，其中含 `active_account`。

**小节来源**
- [auth.rs:1-40](file://src-tauri/src/auth.rs#L1-L40)
- [lib.rs:62-160](file://src-tauri/src/lib.rs#L62-L160)

## 核心数据结构：Account 与 AccountView

### Account 字段对照表

`Account` 是账户的完整持久化模型，所有字段均带 `#[serde(default)]`，保证旧文件缺失字段时能安全反序列化。

| 字段名 | 类型 | 是否加密 | 默认值语义 | 用途 |
|---|---|---|---|---|
| `id` | `String` | 否 | 无 | 账户唯一键，微软账号形如 `ms-{uuid}`，离线账号形如 `offline-{uuid}` |
| `kind` | `String` | 否 | 无 | 账户种类，取值 `"microsoft"` / `"offline"` / `"yggdrasil"` |
| `name` | `String` | 否 | 无 | 显示用户名 |
| `uuid` | `String` | 否 | 无 | Minecraft UUID |
| `xuid` | `String` | 否 | 空串 | Xbox 用户 ID（微软账户） |
| `access_token` | `String` | 否 | 空串 | **明文保存**，启动时经 `unprotect` 解析前缀 `enc:` 后还原或直接使用 |
| `expires_at` | `u64` | 否 | `0` | Unix 秒时间戳，`<= unix_now()` 表示已过期 |
| `refresh_token_enc` | `String` | Base64 + DPAPI | 空串 | 刷新令牌，Windows 上经 DPAPI 加密后 Base64 落盘 |
| `server` | `String` | 否 | 空串 | 自定义服务端地址（自建 Yggdrasil 场景） |
| `client_token` | `String` | 否 | 空串 | 客户端令牌（旧版 Yggdrasil 兼容字段） |
| `metadata` | `String` | 否 | 空串 | 扩展元数据占位字段 |

**小节来源**
- [auth.rs:10-30](file://src-tauri/src/auth.rs#L10-L30)

### AccountView 字段对照表

`AccountView` 是面向前端的精简视图，**不包含任何令牌与敏感字段**，仅暴露展示所需信息：

| 字段名 | 类型 | 说明 |
|---|---|---|
| `id` | `String` | 账户 ID，供切换 active 使用 |
| `kind` | `String` | 账户种类 |
| `name` | `String` | 用户名 |
| `uuid` | `String` | UUID |
| `active` | `bool` | 是否为当前激活账号 |
| `server` | `String` | 服务端地址 |

`AccountView::of` 由 `Account` 转换而来，`active` 参数由调用方根据 `settings.active_account` 比对 `account.id` 计算。

**小节来源**
- [auth.rs:32-50](file://src-tauri/src/auth.rs#L32-L50)
- [auth.rs:338-342](file://src-tauri/src/auth.rs#L338-L342)

### 类关系图

```mermaid
classDiagram
    class Account {
        +String id
        +String kind
        +String name
        +String uuid
        +String xuid
        +String access_token
        +u64 expires_at
        +String refresh_token_enc
        +String server
        +String client_token
        +String metadata
    }

    class AccountView {
        +String id
        +String kind
        +String name
        +String uuid
        +bool active
        +String server
        +of(account, active) AccountView
    }

    class LaunchAccount {
        +String name
        +String uuid
        +String access_token
        +String user_type
        +String client_id
        +String xuid
        +Option~LaunchAuthlib~ authlib
    }

    class AppSettings {
        +String active_account
        +String proxy
        +String download_source
        +String ms_client_id
    }

    AccountView --> Account : "由 Account 构造"
    LaunchAccount --> Account : "从 Account 派生访问令牌"
    AppSettings --> Account : "通过 id 引用活跃账号"
```

**图表来源**
- [auth.rs:10-50](file://src-tauri/src/auth.rs#L10-L50)
- [lib.rs:62-80](file://src-tauri/src/lib.rs#L62-L80)

## 令牌生命周期与刷新流程

令牌的完整生命周期包含三个环节：**获取（写入）→ 判活（过期检查）→ 刷新（续期）**。

### 过期判断与启动时的刷新触发

启动时 `launch_account` 会：
1. 从 `settings.json` 读取 `active_account`，在账户数组中查找对应条目；
2. 若 `kind == "microsoft"` 且 `expires_at <= unix_now()`，则调用 `refresh` 重新换票；
3. 对 `yggdrasil` 类型账户调用 `yggdrasil::prepare_launch` 进行校验与续期；
4. 最后对 `access_token` 执行 `unprotect` 还原，构造 `LaunchAccount`。

```mermaid
flowchart TD
    Start(["启动 launch_account"]) --> Load["读取 settings.json 与 accounts.json"]
    Load --> HasAccounts{"是否有账户?"}
    HasAccounts -->|否| ReturnOffline["返回离线账户 Player (legacy)"]
    HasAccounts -->|是| FindActive["按 active_account 定位账号"]
    FindActive --> CheckKind{"kind 为 microsoft ?"}
    CheckKind -->|否| Unprotect["解密密文 access_token"]
    CheckKind -->|是| Expired{"expires_at <= unix_now() ?"}
    Expired -->|否| Unprotect
    Expired -->|是| Refresh["调用 refresh 刷新令牌"]
    Refresh --> RefreshOk{"刷新成功?"}
    RefreshOk -->|是| UpdateArray["写回 accounts.json"]
    RefreshOk -->|否| ReturnError["抛出错误终止启动"]
    UpdateArray --> Unprotect
    Unprotect --> Build["构造 LaunchAccount 并返回"]
    ReturnOffline --> End(["结束"])
    Build --> End
    ReturnError --> End
```

**图表来源**
- [auth.rs:828-900](file://src-tauri/src/auth.rs#L828-L900)
- [lib.rs:397-402](file://src-tauri/src/lib.rs#L397-L402)

### 刷新令牌有效期判断

`expires_at` 在创建账户时写入 `unix_now() + mc_expires.max(60) - 30`，即预留约 30 秒缓冲，提前失效以避免临界区竞争。刷新逻辑 `refresh` 要求：
- `kind == "microsoft"` 且 `refresh_token_enc` 非空，否则直接返回 `"该账户无法刷新，请重新登录"`；
- 向 `login.microsoftonline.com/consumers/oauth2/v2.0/token` 发起 `grant_type=refresh_token` 请求；
- 响应中的 `error` 若为 `invalid_grant` 或描述含 `AADSTS70000`，提示凭据过期需重新登录。

### 换票链路：XSTS → Mojang

`finish_login` 完成完整的认证链：
1. 将 Microsoft 的 `access_token` 规范化为 `d={token}` 票据；
2. 调用 `user.auth.xboxlive.com/user/authenticate` 换取 XBox Live 令牌；
3. 随后通过 XSTS 票据向 Mojang 申请 Java 版访问令牌，得到最终的 `access_token`。

```mermaid
sequenceDiagram
    participant App as "Aurora Launcher"
    participant MS as "login.microsoftonline.com"
    participant XBL as "user.auth.xboxlive.com"
    participant MJ as "authserver.mojang.com"

    App->>MS: POST token (grant_type=refresh_token)
    MS-->>App: access_token + refresh_token
    App->>XBL: POST authenticate (RPS ticket)
    XBL-->>App: XSTS JWT
    App->>MJ: POST exchange (MSTicket)
    MJ-->>App: access_token + profile
    App->>App: 加密 refresh_token 并写出 accounts.json
```

**图表来源**
- [auth.rs:556-600](file://src-tauri/src/auth.rs#L556-L600)
- [auth.rs:700-800](file://src-tauri/src/auth.rs#L700-L800)

### AppSettings.active_account 的引用语义

`AppSettings.active_account` 是一个字符串字段，其值为某个 `Account.id`（例如 `ms-{uuid}`）。它不持有对象引用，因此：
- 账号列表变更时不会因对象被回收而失效；
- 删除当前激活账号时，`remove` 会自动把 `active_account` 重置为剩余第一个账号，为空时置为空串，从而避免悬垂引用。

`list` 函数读取 `active_account`，对每个账户比对 `account.id == active` 生成 `AccountView` 的 `active` 标记，这是前端高亮显示当前账号的依据。

**小节来源**
- [lib.rs:74-75](file://src-tauri/src/lib.rs#L74-L75)
- [auth.rs:346-356](file://src-tauri/src/auth.rs#L346-L356)
- [auth.rs:390-418](file://src-tauri/src/auth.rs#L390-L418)

## DPAPI 加密调用约定与降级行为

### 调用约定

DPAPI 相关功能集中在 `lib.rs`，并在 `auth.rs` 中通过 `use crate::{..., dpapi_decrypt, dpapi_encrypt, ...}` 导入。

| 函数 | 输入 | 输出 | 平台 | 行为 |
|---|---|---|---|---|
| `dpapi_encrypt(value: &str)` | UTF-8 明文 | `Result<Vec<u8>, String>` | Windows 专用 | 调用 `CryptProtectData`，失败返回错误 |
| `dpapi_decrypt(value: &[u8])` | 密文字节 | `Result<String, String>` | Windows 专用 | 调用 `CryptUnprotectData`，失败返回错误 |
| `encrypt_secret(value: &str)` | 明文 | `Result<String, String>` | 全平台 | 明文经 Base64 编码；Windows 再经 DPAPI 加密 |
| `decrypt_secret(value: &str)` | Base64 文本 | `Result<String, String>` | 全平台 | Base64 解码后按平台选择 DPAPI 或纯转码 |
| `protect(value: &str)` | 明文 | `Result<String, String>` | 全平台 | 返回 `enc:<密文>` 格式，空串原样返回 |
| `unprotect(value: &str)` | 可能带前缀的文本 | `Result<String, String>` | 全平台 | 去掉 `enc:` 前缀后解密，无前缀直接返回原文 |

`protect` / `unprotect` 是一组对称的前缀标注机制：只有真正需要隐藏的字段（如 `access_token` 与刷新令牌）才加 `enc:` 前缀，从而允许同一字段在不同场景下既支持明文也支持密文共存。

### Windows 上的 CryptProtectData 调用细节

`dpapi_encrypt` / `dpapi_decrypt` 通过 `#[link(name = "Crypt32")]` 链接系统库，内部构造一个 `Blob` 结构体（`size` + `data`），调用成功后用 `LocalFree` 释放 DLL 分配的内存。加密标志位传入 `0x1`。

**小节来源**
- [lib.rs:515-566](file://src-tauri/src/lib.rs#L515-L566)
- [lib.rs:568-620](file://src-tauri/src/lib.rs#L568-L620)
- [auth.rs:276-290](file://src-tauri/src/auth.rs#L276-L290)

### 非 Windows 平台的降级行为

在非 Windows 平台上，`dpapi_encrypt` / `dpapi_decrypt` 不参与编译，`encrypt_secret` / `decrypt_secret` 走纯 Base64 路径。这意味着：
- 配置文件依然可读写，但**不做系统级保护**；
- 其他程序可以直接 Base64 解码拿到明文。这是刻意的跨平台兼容折衷。

### 失败时为何不崩溃

所有 DPAPI 调用均以 `Result` 上报错误：
- `dpapi_encrypt` 调用失败返回 `Err("Windows 凭据加密调用失败")`；
- `dpapi_decrypt` 调用失败返回 `Err("Windows 凭据解密调用失败")`；
- `decrypt_secret` 在解密失败后向上返回错误，使上层（如 `refresh`、`launch_account`）获得明确原因而非 panic。

值得注意的是，`launch_account` 中对 `unprotect` 的调用是 `?` 传播错误，因此一旦密文无法还原，启动流程会失败并返回错误提示，而不是静默使用空串。但 `refresh` 中解密失败同样会向上抛出错误，形成一致的错误处理风格。

### 为什么密码不落盘

- 设计原则：只持久化**必要最小集合**。`Account` 中根本没有 `password` 字段。
- 微软登录走设备码（Device Code）与 OAuth2 授权流程，用户凭证只在浏览器会话中处理，Launcher 始终拿到的是令牌（access/refresh token），从未接触原始密码。
- 即便将来接入账户管理，也应复用 `dpapi_encrypt` 进行保护，而不是裸存明文。

**小节来源**
- [auth.rs:276-290](file://src-tauri/src/auth.rs#L276-L290)
- [auth.rs:754-778](file://src-tauri/src/auth.rs#L754-L778)
- [auth.rs:845-860](file://src-tauri/src/auth.rs#L845-L860)

## 账号增删改查数据流

账户数据的入口函数位于 `auth.rs`，全部基于两个持久化位置：`accounts.json`（`Vec<Account>`）与 `settings.json`（`AppSettings`）。

```mermaid
flowchart LR
    Caller["调用方"] --> List["list / upsert / add_offline / remove"]
    List --> ReadAcc["read_accounts"]
    ReadAcc --> Mutate["内存中修改 Vec<Account>"]
    Mutate --> WriteAcc["write_accounts 原子写入"]
    Mutate --> Active{"需要更新 active_account ?"}
    Active -->|是| SetActive["set_active 写 settings.json"]
    Active -->|否| Done(["完成"])
    WriteAcc --> Done
    SetActive --> Done
```

**图表来源**
- [auth.rs:237-265](file://src-tauri/src/auth.rs#L237-L265)
- [auth.rs:346-418](file://src-tauri/src/auth.rs#L346-L418)

### read_accounts 与 write_accounts 的实现语义

- `read_accounts`：若文件或父目录不存在，返回**空向量**而非错误，保证程序在无账户状态下也能正常启动（进而进入 `launch_account` 的离线兜底分支）。
- `write_accounts`：先写入 `.json.tmp` 临时文件，再 `fs::rename` 覆盖目标文件，确保原子落盘，避免半截 JSON 导致下次无法解析。

### list：列出账户并标记 active

`list` 读取 `active_account`，将每个 `Account` 映射为 `AccountView`，`active` 由 `account.id == active` 决定。这是 UI 渲染账户列表的唯一数据来源。

### upsert：新增或更新账户

`upsert` 会先从列表中 `retain` 掉同 `id` 的老记录，再追加新记录，然后 `write_accounts`，最后强制 `set_active`，把刚插入的账户设为活跃。

### add_offline：创建离线账户

`add_offline` 对名称做严格校验（长度 1-16、仅字母数字下划线），并用 MD5 计算符合 Java 算法的 UUID。新账户的 `access_token` 固定为 `"0"`，`expires_at` 固定为 `u64::MAX`，其余加密字段为空串。之后插入并 `set_active`。

### remove：删除账户并清理 active

`remove` 先 `retain` 剔除目标账号，`write_accounts` 后检查 `settings.active_account` 是否等于被删 ID；若是，则重置为剩余首个账号的 ID，否则保持空串。这一逻辑保证不会出现 `active_account` 指向不存在账号的情况。

### set_active：验证有效性后再写设置

`set_active` 先遍历账户列表确认 ID 存在，不存在直接报错；然后通过 `read_settings` / `write_settings` 更新 `active_account`。

**小节来源**
- [auth.rs:237-265](file://src-tauri/src/auth.rs#L237-L265)
- [auth.rs:338-418](file://src-tauri/src/auth.rs#L338-L418)
- [lib.rs:298-315](file://src-tauri/src/lib.rs#L298-L315)

## 配置落盘与 JSON 示例

### accounts.json 的结构

账户文件路径为 `<data_dir>/accounts.json`，内容是 `Vec<Account>` 的 pretty-printed JSON。由于所有字段都带 `#[serde(default)]`，旧文件缺少字段也不会导致解析失败。

### 典型片段示意

以下给出 `accounts.json` 中一个微软账户的典型片段结构（不含真实密文）：

```json
[
  {
    "id": "ms-xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx",
    "kind": "microsoft",
    "name": "Player",
    "uuid": "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
    "xuid": "0xXXXXXXXXXXXXXXXX",
    "access_token": "enc:BASE64_OR_BASE64_OF_DPAPI_BLOB",
    "expires_at": 1798765432,
    "refresh_token_enc": "BASE64(DPAPI_ENCRYPTED_REFRESH_TOKEN)",
    "server": "",
    "client_token": "",
    "metadata": ""
  },
  {
    "id": "offline-xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
    "kind": "offline",
    "name": "Player",
    "uuid": "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
    "xuid": "",
    "access_token": "0",
    "expires_at": 18446744073709551615,
    "refresh_token_enc": "",
    "server": "",
    "client_token": "",
    "metadata": ""
  }
]
```

### settings.json 中 active_account 的关系

`AppSettings` 中对应的字段为：

| 字段 | 含义 |
|---|---|
| `active_account` | 形如 `ms-{uuid}` 的 `Account.id`，指向当前激活账号 |
| `ms_client_id` | 可选覆盖的 Azure 应用 Client ID |
| `download_source` | 下载源（`official` 为默认） |
| `proxy` | HTTP 代理字符串 |

`save_settings` 会显式复制 `active_account`、`ms_client_id`、`download_source`、`proxy` 等字段到新设置对象，避免遗漏。

**小节来源**
- [lib.rs:62-80](file://src-tauri/src/lib.rs#L62-L80)
- [lib.rs:2222-2253](file://src-tauri/src/lib.rs#L2222-L2253)
- [auth.rs:237-265](file://src-tauri/src/auth.rs#L237-L265)

## 跨机器迁移限制

DPAPI 的最大约束在于：**密文的加解密绑定到 Windows 用户的加密上下文**。

- `CryptProtectData` 在加密时使用调用者的用户 SID 与 master key，`CryptUnprotectData` 必须由**同一个用户账户**在**同一台机器**（至少 master key 可用）上调用才能成功。
- 如果用户把 `accounts.json` 复制到另一台机器的相同路径，`dpapi_decrypt` 会失败并返回 `Err("Windows 凭据解密调用失败")`。
- 后果层面：由于 `refresh_token_enc` 解密失败会沿调用链上抛，刷新流程将中断；但 `access_token` 若仍携带 `enc:` 前缀也会解密失败，启动过程同样报错。因此迁移后通常仍需重新登录一次。

**缓解建议**：
- 跨机器迁移应视为「重新登录」流程的一部分，不应期望自动恢复在线账号；
- 离线账户不依赖 DPAPI，可以平滑迁移；
- `data_dir` 指针本身是可移植的，迁移时可借助 `data_dir` 调整引导配置，让 `settings.json` 指向新位置，从而整体迁移账户与缓存。

**小节来源**
- [lib.rs:568-620](file://src-tauri/src/lib.rs#L568-L620)
- [lib.rs:258-287](file://src-tauri/src/lib.rs#L258-L287)

## 依赖关系分析

```mermaid
graph TB
    AUTH["auth.rs"]
    LIB["lib.rs"]
    YGG["yggdrasil.rs"]
    BASE64["base64 crate"]
    MD5["md5 crate"]
    SERDE["serde / serde_json"]
    SYS["Crypt32 / Kernel32"]

    AUTH --> LIB
    AUTH --> BASE64
    AUTH --> MD5
    AUTH --> SERDE
    LIB --> SYS
    AUTH --> YGG
```

**图表来源**
- [auth.rs:1-5](file://src-tauri/src/auth.rs#L1-L5)
- [lib.rs:515-620](file://src-tauri/src/lib.rs#L515-L620)

依赖特征说明：
- `auth.rs` 对内依赖 `lib.rs` 的文件 I/O 与 DPAPI 封装，对外依赖 `yggdrasil.rs` 处理自建服务器类型账户；
- `lib.rs` 是唯一的 DPAPI 原生 FFI 入口，被 `auth.rs` 和其他配置模块（CurseForge Key 等）复用；
- 第三方依赖 `base64`、`md5`、`serde` 分别服务于令牌编解码、离线 UUID 生成与 JSON 序列化。

**小节来源**
- [auth.rs:1-5](file://src-tauri/src/auth.rs#L1-L5)
- [lib.rs:515-620](file://src-tauri/src/lib.rs#L515-L620)

## 故障排查指南

| 现象 | 可能原因 | 处理方式 |
|---|---|---|
| 启动时报「无法解密 XX」 | `access_token` 或 `refresh_token_enc` 的密文损坏，或跨机器迁移 | 删除损坏的 `accounts.json` 并重新登录 |
| 刷新失败提示「凭据已过期，请重新进行微软登录」 | refresh token 已失效（`invalid_grant` 或含 `AADSTS70000`） | 走 `start_login` → `poll_login` 重新完成设备码授权 |
| 列表为空但界面仍可运行 | 首次启动，无账户文件 | 正常进入离线模式，可添加离线账号 |
| 删除当前账号后 UI 卡住 | `active_account` 未更新 | `remove` 已自动回落为第一个账号；若仍异常，手动清空 `settings.json` 的 `active_account` |
| 非 Windows 平台密文可读 | `dpapi_encrypt` 未编译，退化为 Base64 | 属预期行为，如需加密请使用 Windows 环境 |
| 「账户不存在」错误 | `set_active` 传入的 id 不在 `accounts.json` 中 | 先确认 `accounts.json` 内是否存在该 `id` |

排查要点：
- 优先检查 `accounts.json` 是否包含 `refresh_token_enc` 的 `enc:` 前缀（微软账户）；
- 注意 `expires_at` 是绝对时间戳，若系统时间不正确会导致频繁误刷新；
- `update` / `add_offline` / `remove` 都会 `write_accounts`，可通过文件时间戳确认最近一次写入点。

**小节来源**
- [auth.rs:346-418](file://src-tauri/src/auth.rs#L346-L418)
- [auth.rs:754-815](file://src-tauri/src/auth.rs#L754-L815)
- [auth.rs:828-900](file://src-tauri/src/auth.rs#L828-L900)

## 结论

Aurora Launcher 的令牌持久化采用了一种**分层安全策略**：

1. **最小可见面**：`AccountView` 不包含任何令牌字段，前端只能看到 `id`、`kind`、`name`、`uuid`、`active`、`server`。
2. **按需加密**：`access_token` 与 `refresh_token_enc` 通过 `protect` / `unprotect` 统一处理 `enc:` 前缀；Windows 上使用 DPAPI 提供用户级保护，非 Windows 退化为 Base64 以保证可用性。
3. **可恢复性**：所有 DPAPI 调用都走 `Result` 错误通道，不产生 panic；同时以空向量 / 空串兜底，保证程序在缺少资源时仍能启动。
4. **可审计性**：`expires_at` 用 `unix_now()` 作比较，配合固定缓冲（`-30` 秒）避免临界竞争；`active_account` 以字符串 id 弱引用，天然避免对象生命周期问题。
5. **迁移可预期**：跨机器迁移不可解密是 DPAPI 的已知限制，文档明确将其归入重新登录范畴，避免用户产生困惑。

以上设计在保证安全性的同时兼顾了跨平台兼容性与容错能力，为第 18 章的安全综合提供了清晰的分析基础。