# LittleSkin Yggdrasil 协议兼容

<cite>
**本文引用的文件**
- [yggdrasil.rs](file://src-tauri/src/yggdrasil.rs)
- [auth.rs](file://src-tauri/src/auth.rs)
- [launch.rs](file://src-tauri/src/launch.rs)
- [App.tsx](file://src/App.tsx)
</cite>

## 目录

1. [项目背景与适用范围](#项目背景与适用范围)
2. [模块定位与依赖关系](#模块定位与依赖关系)
3. [核心数据结构](#核心数据结构)
4. [服务器地址归一化规则](#服务器地址归一化规则)
5. [认证设备码登录流程](#认证设备码登录流程)
6. [密码模式认证与令牌处理](#密码模式认证与令牌处理)
7. [元数据请求与校验策略](#元数据请求与校验策略)
8. [预取凭证缓存与临时会话](#预取凭证缓存与临时会话)
9. [启动参数注入机制](#启动参数注入机制)
10. [账户保存与模型转换](#账户保存与模型转换)
11. [导出函数清单与用途](#导出函数清单与用途)
12. [依赖与边界条件分析](#依赖与边界条件分析)
13. [常见问题排查](#常见问题排查)
14. [维护建议与扩展方向](#维护建议与扩展方向)

## 项目背景与适用范围

Aurora Launcher 通过 `yggdrasil.rs` 实现了与 authlib-injector 兼容的 LittleSkin Yggdrasil 服务交互逻辑。该模块并非实现完整 Yggdrasil 服务端，而是作为客户端桥接 Aurora 内部账户体系与外部 Yggdrasil 兼容身份提供方。

其作用可概括为四个职责：

- 将用户输入的服务器地址归一化为标准的 `/api/yggdrasil/` 根地址。
- 支持密码模式登录，并提取访问令牌、客户端令牌和可用角色列表。
- 支持基于设备码的 OAuth 授权流程，完成 LittleSkin 授权后换取 Minecraft 访问令牌。
- 在启动游戏前生成 `LaunchAuthlib`，交由 `launch.rs` 注入 `-javaagent` 与相关 JVM 参数。

本文件中的设计对普通用户表现为“输入邮箱或用户名、密码即可登录外置账号”，对开发者则体现为一组异步登录函数、一个临时凭据状态槽以及一个向启动管线暴露的纯信息结构体。

当前设备代码流白名单已进入测试阶段，前端不再提供手工填写小部件 ID、复制白名单申请表或直接跳转工单的入口；应用名称 aurora-launcher 的内置 OAuth 客户端 ID 仍为 `800`，回调地址必须保持为 `https://open.littleskin.cn/oauth/callback`，后续问题应反馈给 Aurora 开发者而非由用户在界面内手动处理白名单申请。

## 模块定位与依赖关系

`yggdrasil.rs` 位于 Tauri Rust 后端中，主要依赖 `auth.rs`、`launch.rs`、HTTP 客户端、文件系统、序列化库、加密工具和时间类型。

```mermaid
graph TB
    Launch["launch.rs<br/>启动管线"] --> Yggdrasil["yggdrasil.rs<br/>Yggdrasil 客户端"]
    Yggdrasil --> Auth["auth.rs<br/>Account 持久化"]
    Yggdrasil --> Net["reqwest HTTP 客户端"]
    Yggdrasil --> Store["进程内哈希表<br/>PendingAuth 暂存"]
    Net --> LittleSkin["LittleSkin 授权与 Yggdrasil 服务"]
    Net --> AuthLibLatest["authlib-injector 最新版本接口"]
    Store --> TempSession["TTL 临时会话键值"]
```

**图表来源**
- [yggdrasil.rs:1-937](file://src-tauri/src/yggdrasil.rs#L1-L937)
- [launch.rs:1148-1163](file://src-tauri/src/launch.rs#L1148-L1163)
- [launch.rs:2118-2136](file://src-tauri/src/launch.rs#L2118-L2136)
- [auth.rs:1-936](file://src-tauri/src/auth.rs#L1-L936)

`launch.rs` 并不直接访问网络，只使用 `LaunchAuthlib` 提供的 jar 路径、服务器地址与预取元数据。真正发起 Yggdrasil 调用的入口集中在 `yggdrasil.rs`，从而降低启动阶段的网络耦合度。

**小节来源**
- [yggdrasil.rs:1-937](file://src-tauri/src/yggdrasil.rs#L1-L937)
- [launch.rs:1-200](file://src-tauri/src/launch.rs#L1-L200)

## 核心数据结构

### LaunchAuthlib

`LaunchAuthlib` 是 Yggdrasil 认证组件与启动管线的唯一契约对象。它不包含凭据，只包含：

| 字段 | 含义 | 是否包含敏感信息 |
|---|---|---|
| `jar` | 已获取并校验过的 `authlib-injector` 包路径 | 否 |
| `server` | 归一化后的 Yggdrasil API 根地址 | 否 |
| `prefetched` | base64 编码的 authlib-injector 元数据内容 | 否 |

该结构体的设计目的是让启动流程可以在不进入 `yggdrasil.rs` 的前提下，直接向 JVM 注入 javaagent 和元数据。

### ProfileView

`ProfileView` 是角色视图，仅包含角色 ID 和名称。它的职责是把远端响应中的可选 `selectedProfile`、可选多个 `availableProfiles` 统一成 UI 可读的多账户选择模型。

| 字段 | 类型 | 用途 |
|---|---|---|
| `id` | 字符串 | 用于后续选号查询与 UUID 归一化 |
| `name` | 字符串 | 显示给用户的角色名 |

### LoginOutcome

`LoginOutcome` 表示一次登录尝试的结果，可能返回三种情况之一：

| 分支 | `account` | `pending_id` | `profiles` |
|---|---|---|---|
| 只有一个角色且自动选中 | 非空 | `None` | 全部可用角色 |
| 有多个角色但无选中项 | `None` | 非空 | 全部可用角色 |
| 无任何角色 | 登录失败 | `None` | 空集合 |

### PendingAuth

`PendingAuth` 是进程内的临时登录中间态，字段包括：

| 字段 | 含义 |
|---|---|
| `server` | 当前使用的 Yggdrasil 根地址 |
| `access_token` | 刚刚换取的 Minecraft 访问令牌 |
| `client_token` | 客户端令牌 |
| `metadata` | 经过校验的 base64 元数据 |
| `profiles` | 多角色选择集 |
| `created` | 创建时间 |

### Account 与 AccountView 的关系

`auth.rs` 中的 `Account` 是持久化主对象，包含 ID、账户类型、UUID、访问令牌、刷新令牌、服务器地址、客户端令牌和元数据。`AccountView` 是其对外视图，额外带有一个 `active` 标志。

两者的转换由 `AccountView::of` 完成。对于 Yggdrasil 账户，`kind` 固定为 `"yggdrasil"`，UUID 由 `dash_uuid` 生成。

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
        +of(account, active) AccountView
    }

    class ProfileView {
        +string id
        +string name
    }

    class LaunchAuthlib {
        +PathBuf jar
        +string server
        +string prefetched
    }

    Account --> AccountView : "转换为"
    LaunchAuthlib : "从 yggdrasil::prepare_launch 得到"
```

**图表来源**
- [auth.rs:1-200](file://src-tauri/src/auth.rs#L1-L200)
- [yggdrasil.rs:30-95](file://src-tauri/src/yggdrasil.rs#L30-L95)
- [yggdrasil.rs:230-270](file://src-tauri/src/yggdrasil.rs#L230-L270)

**小节来源**
- [yggdrasil.rs:30-95](file://src-tauri/src/yggdrasil.rs#L30-L95)
- [auth.rs:1-200](file://src-tauri/src/auth.rs#L1-L200)

## 服务器地址归一化规则

`normalize_server` 负责把用户可能输入的多种格式统一成安全的标准根 URL。其规则如下：

1. 去除首尾空白。
2. 如果为空，默认使用 `DEFAULT_SERVER`，即 `https://littleskin.cn/api/yggdrasil/`。
3. 如果是 `http://`，直接拒绝，错误消息明确提示只支持 HTTPS。
4. 如果没有 `https://` 前缀，自动补全。
5. 循环移除末尾斜杠。
6. 如果已经以 `/api/yggdrasil` 结尾，先剥离这个后缀，避免重复拼接。
7. 重新拼接 `/api/yggdrasil/`。
8. 解析 URL；若无法解析，返回无效地址错误。
9. 最终校验 scheme 必须为 `https`，且 host 不为空。

这意味着以下等价输入都会被规范化到同一合法根地址：

| 用户输入 | 结果性质 |
|---|---|
| `littleskin.cn` | 自动补 `https://` |
| `https://littleskin.cn/api/yggdrasil/` | 去尾部斜杠后重新拼接 |
| 空字符串 | 回到 `DEFAULT_SERVER` |
| `http://example.com` | 报错 |

该函数的测试结果还覆盖空字符串、默认服务器和 http 拒绝三类用例。

```mermaid
flowchart TD
    Start(["调用 normalize_server"]) --> Trim["去除首尾空白"]
    Trim --> Empty{"是否为空?"}
    Empty -->|"是"| UseDefault["使用 DEFAULT_SERVER"]
    Empty -->|"否"| UseInput["使用用户输入"]
    UseDefault --> CheckHttp["检查 http 前缀"]
    UseInput --> CheckHttp
    CheckHttp --> IsHttp{"是否为 http?"}
    IsHttp -->|"是"| Reject["返回不允许 HTTP 的错误"]
    IsHttp -->|"否"| Base["补齐 https 前缀"]
    Base --> RemoveSlashes["去除末尾所有斜杠"]
    RemoveSlashes --> StripSuffix{"是否以 /api/yggdrasil 结尾"}
    StripSuffix -->|"是"| RestoreBase["去掉该后缀"]
    StripSuffix -->|"否"| KeepBase["保持当前 base"]
    RestoreBase --> Rebuild["拼接 /api/yggdrasil/"]
    KeepBase --> Rebuild
    Rebuild --> Parse["解析 URL"]
    Parse --> Valid{"scheme 为 https<br/>且有主机名"}
    Valid -->|"否"| Invalid["返回无效的 Yggdrasil 地址"]
    Valid -->|"是"| ReturnOk["返回标准根 URL"]
```

**图表来源**
- [yggdrasil.rs:105-145](file://src-tauri/src/yggdrasil.rs#L105-L145)

**小节来源**
- [yggdrasil.rs:20-26](file://src-tauri/src/yggdrasil.rs#L20-L26)
- [yggdrasil.rs:105-145](file://src-tauri/src/yggdrasil.rs#L105-L145)
- [yggdrasil.rs:840-870](file://src-tauri/src/yggdrasil.rs#L840-L870)

## 认证设备码登录流程

设备码流程对应 OpenID Connect Device Code Grant 的简化变体，适用于没有图形浏览器嵌入能力的环境。

```mermaid
sequenceDiagram
    participant UI as "Aurora 登录界面"
    participant Ygg as "yggdrasil.rs"
    participant Open as "open.littleskin.cn"
    participant YgApi as "LittleSkin Yggdrasil API"

    UI->>Ygg: oauth_start
    Ygg->>Open: POST 设备码请求
    Open-->>Ygg: device_code、user_code、verification_uri
    UI->>UI: 引导用户在浏览器访问链接并确认
    UI->>Ygg: oauth_poll
    Ygg->>Open: 轮询 token
    alt 等待授权
        Open-->>Ygg: authorization_pending
        Ygg-->>UI: pending
    else 授权成功
        Open-->>Ygg: access_token、refresh_token、id_token
        Ygg->>YgApi: 用 access_token 申请 Minecraft 令牌
        YgApi-->>Ygg: accessToken、clientToken、selectedProfile
        Ygg->>Ygg: fetch_metadata
        Ygg->>UI: success、AccountView
    end
```

**图表来源**
- [yggdrasil.rs:410-700](file://src-tauri/src/yggdrasil.rs#L410-L700)

关键细节如下：

| 步骤 | 端点或行为 | 说明 |
|---|---|---|
| 获取设备码 | `POST https://open.littleskin.cn/oauth/device_code` | 携带 `client_id=800` 和授权范围 |
| 展示用户代码 | `user_code` 与 `verification_uri` | 可由前端渲染为扫码或链接页面 |
| 轮询令牌 | `POST https://open.littleskin.cn/oauth/token` | grant_type 为设备码授权 |
| 切换应用 | 浏览器打开 `verification_uri` 或 `verification_uri_complete` | 由远端决定是否附带完整 URI |
| 获取 Minecraft 令牌 | `https://littleskin.cn/api/yggdrasil/authserver/oauth` | 需要 Bearer 令牌并传入 UUID |
| 刷新授权令牌 | `refresh_token` + `client_id` | 成功后可选择替换 refresh token |

常量部分的关键配置包括：

| 常量 | 值 | 用途 |
|---|---|---|
| `DEFAULT_SERVER` | `https://littleskin.cn/api/yggdrasil/` | 默认 Yggdrasil 根地址 |
| `OAUTH_CLIENT_ID` | `800` | 内置 OAuth 应用标识 |
| `OAUTH_DEVICE_URL` | `https://open.littleskin.cn/oauth/device_code` | 设备码请求地址 |
| `OAUTH_TOKEN_URL` | `https://open.littleskin.cn/oauth/token` | 令牌请求地址 |
| `OAUTH_SCOPE` | `openid offline_access Yggdrasil.PlayerProfiles.Select Yggdrasil.MinecraftToken.Create` | 默认授权范围 |
| `OAUTH_WHITELIST_HINT` | 设备代码流白名单已通过（测试阶段）提示文本 | invalid_client 时展示给用户 |

当 `invalid_client` 时，错误提示不再要求用户手工填写应用名称和小部件 ID，也不再提供复制白名单申请模板的操作。它会告知设备代码流白名单已通过，但仍需确认客户端 ID `800` 的回调保持为 `https://open.littleskin.cn/oauth/callback`；如果问题仍然存在，应交给开发者处理。

此外，scope 出现 `Yggdrasil.PlayerProfiles.Select` 冲突时会给出明确的 scope 调整提示；`unauthorized_client` 会走同类 hint，其他异常则由通用错误分支处理。

前端 SettingsPage 也已同步：安全提示段落改为说明应用回调地址、白名单测试阶段状态和问题反馈渠道，不再提供“复制白名单申请”按钮或指向 `copyWhitelistTemplate` 的控制流。

**小节来源**
- [yggdrasil.rs:20-26](file://src-tauri/src/yggdrasil.rs#L20-L26)
- [yggdrasil.rs:410-700](file://src-tauri/src/yggdrasil.rs#L410-L700)
- [App.tsx:4203-4218](file://src/App.tsx#L4203-L4218)

## 密码模式认证与令牌处理

密码模式面向仍使用本地邮箱/密码登录的小白用户。核心调用链是：

1. 校验用户名和密码不为空。
2. 调用 `normalize_server`。
3. 调用 `fetch_metadata`。
4. 随机生成 `clientToken`。
5. 调用内部 `authenticate` 请求 `<server>authserver/authenticate`。
6. 解析 `accessToken`、`clientToken` 与 `availableProfiles`。
7. 若无任何角色则返回“需要先创建角色”的错误。
8. 优先使用 `selectedProfile`，其次取唯一角色，否则进入 `pending_store` 多角色选择流程。

`authenticate` 的请求体包含：

| 字段 | 用途 |
|---|---|
| `username` | 用户名或邮箱 |
| `password` | 密码 |
| `clientToken` | 本次登录生成的客户端令牌 |
| `requestUser` | 固定为 `false` |
| `agent` | 名称为 `Minecraft`、版本编号为 `1` |

当响应状态不是成功状态时，代码读取 JSON 中的 `errorMessage`；若缺少则回退到“用户名或密码错误”。状态码 `403` 被识别为凭据错误，其它非成功状态视为服务器错误。这个区分能让前端决定是直接提示“用户名或密码错误”，还是提示服务不可用。

`validate` 和 `refresh` 随后被 `prepare_launch` 用于令牌健康检查与续期。`validate` 的成功、`403`、其他失败分别对应不同分支：

- 成功：继续使用现有令牌。
- `403`：走 `refresh`；刷新失败再走 OAuth refresh token 流程。
- 其他错误：不阻断后续步骤，继续尝试准备 launch。

```mermaid
flowchart TD
    Enter(["调用 authenticate"]) --> Post["POST authenticate 端点"]
    Post --> Success{"HTTP 成功?"}
    Success -->|"否"| ReadError["读取 errorMessage"]
    ReadError --> Is403{"状态是 403?"}
    Is403 -->|"是"| CredentialError["提示凭据错误"]
    Is403 -->|"否"| ServerError["提示服务器错误"]
    Success -->|"是"| Extract["提取 accessToken、clientToken、availableProfiles"]
    Extract --> CheckProfiles{"是否有可用角色?"}
    CheckProfiles -->|"无"| FailProfiles["返回创建角色错误"]
    CheckProfiles -->|"有"| ReturnTokens["返回令牌和角色集"]
```

**图表来源**
- [yggdrasil.rs:160-235](file://src-tauri/src/yggdrasil.rs#L160-L235)
- [yggdrasil.rs:200-235](file://src-tauri/src/yggdrasil.rs#L200-L235)

**小节来源**
- [yggdrasil.rs:160-235](file://src-tauri/src/yggdrasil.rs#L160-L235)
- [yggdrasil.rs:200-275](file://src-tauri/src/yggdrasil.rs#L200-L275)

## 元数据请求与校验策略

`fetch_metadata` 承担两部分职责：获取 authlib-injector 元数据，并对数据进行严格的安全过滤。

流程如下：

| 阶段 | 动作 |
|---|---|
| GET 根地址 | 设置 `Accept: application/json` |
| 超时限制 | 最多 20 秒 |
| 状态校验 | 非成功状态抛出带 HTTP 状态的错误 |
| 大小限制 | 响应字节超过 512KB 直接拒绝 |
| UTF-8 校验 | 非 UTF-8 文本拒绝 |
| JSON 校验 | 不能反序列化为 JSON 则报错 |
| meta 校验 | 必须存在 `meta.serverName` |
| 返回值 | 原始文本经 base64 编码后返回 |

`meta.serverName` 是区分普通 HTTP JSON 接口与 authlib-injector 服务器的关键标记。自建 Yggdrasil 服务器若未返回该字段，会被统一判定为“该地址不是 authlib-injector 服务器”。

这一约束非常重要，因为 `authlib-injector` 依赖该元数据动态加载皮肤、资源与签名服务；缺少时 JVM 可能无法正确解析皮肤或验证签名。

```mermaid
flowchart TD
    GetStart(["调用 fetch_metadata"]) --> GetRequest["GET 服务器根地址"]
    GetRequest --> StatusCheck{"HTTP 成功?"}
    StatusCheck -->|"否"| StatusError["返回含 HTTP 状态码的错误"]
    StatusCheck -->|"是"| ReadBytes["读取响应字节"]
    ReadBytes --> SizeCheck{"小于等于 512KB?"}
    SizeCheck -->|"否"| SizeError["返回元数据过大"]
    SizeCheck -->|"是"| Utf8Check["尝试转 UTF-8"]
    Utf8Check --> Utf8Valid{"UTF-8 有效?"}
    Utf8Valid -->|"否"| Utf8Error["返回不是 UTF-8"]
    Utf8Valid -->|"是"| JsonParse["反序列化为 JSON"]
    JsonParse --> JsonValid{"解析成功?"}
    JsonValid -->|"否"| JsonError["返回不是 JSON"]
    JsonValid -->|"是"| MetaCheck{"存在 meta.serverName?"}
    MetaCheck -->|"否"| MetaError["提示缺少 meta.serverName"]
    MetaCheck -->|"是"| Base64Encode["base64 编码并返回"]
```

**图表来源**
- [yggdrasil.rs:145-190](file://src-tauri/src/yggdrasil.rs#L145-L190)

**小节来源**
- [yggdrasil.rs:145-190](file://src-tauri/src/yggdrasil.rs#L145-L190)

## 预取凭证缓存与临时会话

`pending_store()` 返回全局静态 `OnceLock<Mutex<HashMap<String, PendingAuth>>>`。这是一个进程生命周期内的内存哈希表，不会跨重启保留。

键生成方式由 `random_token` 负责：

1. 取当前系统时间与 Unix 纪元的时间差，单位为纳秒。
2. 拼接当前进程号。
3. 拼接结果为 seed。
4. 计算 MD5。
5. 按字节转为两位十六进制字符串。

因此键的构成是“纳秒时间戳 + 进程号 + MD5 摘要”。其特点是每次调用都会产生新值，且即使两个进程同时运行也不会轻易碰撞。这种键只用于进程内临时路由登录中间态，不对外暴露真实凭据。

TTL 策略定义在常量 `PENDING_TTL` 中，为 600 秒。选择 `select(pending_id, profile_id)` 时会执行两重校验：

| 检查 | 行为 |
|---|---|
| pending_id 不存在 | 返回“登录会话已过期，请重新登录” |
| 已过期 | 返回相同提示 |
| profile_id 不在列表中 | 返回“角色不存在，请重新登录” |
| 通过 | 构建 `Account` 并调用 `auth::upsert` |

这保证了用户在多角色登录后不会因为页面长时间停留而误用旧凭据。

```mermaid
stateDiagram-v2
    [*] --> 登录完成
    登录完成 --> 已存储 : "插入 PendingAuth"
    已存储 --> 已选择 : "提供 pending_id 与 profile_id"
    已存储 --> 过期 : "超过 PENDING_TTL"
    已选择 --> 已持久化 : "写入 Account"
    过期 --> [*]
    已持久化 --> [*]
```

**图表来源**
- [yggdrasil.rs:55-95](file://src-tauri/src/yggdrasil.rs#L55-L95)
- [yggdrasil.rs:290-350](file://src-tauri/src/yggdrasil.rs#L290-L350)

**小节来源**
- [yggdrasil.rs:55-95](file://src-tauri/src/yggdrasil.rs#L55-L95)
- [yggdrasil.rs:290-350](file://src-tauri/src/yggdrasil.rs#L290-L350)

## 启动参数注入机制

`prepare_launch` 是启动前准备的集中入口。它对 Yggdrasil 账户的处理顺序为：

1. 校验账户 `kind == "yggdrasil"`。
2. 再次 `normalize_server` 保证持久化地址安全。
3. 用现有 `accessToken` 调用 `validate`。
4. 若 `403`，先用本地 `clientToken` 刷新。
5. 刷新失败且没有 refresh token，直接要求重新登录。
6. 若有 refresh token，则走 OAuth refresh 并重新申请 Minecraft 令牌。
7. 若账户没有元数据，调用 `fetch_metadata` 并回填。
8. 下载或复用 `authlib-injector` jar。
9. 返回持久化变更和 `LaunchAuthlib`。

`ensure_jar` 在下载前先请求 `AUTHLIB_LATEST`，期望获得：

| 字段 | 用途 |
|---|---|
| `version` | 构造缓存文件名 |
| `download_url` | 下载位置 |
| `checksums/sha256` | SHA-256 校验值 |

若源可达，它会强制要求下载域名必须是 `authlib-injector.yushi.moe`，并把内容大小限制在 8MB 以内，再用 SHA-256 严格校验后再写盘。若源不可达，则回退到扫描目录下的任意 `.jar`。

启动阶段真正参与 JVM 参数拼接的是 `authlib_args`：

| 注入项 | 形式 | 说明 |
|---|---|---|
| Java agent | `-javaagent:<jar>=<server>` | 使 authlib-injector 代理 Minecraft 认证请求 |
| 预取元数据 | `-Dauthlibinjector.yggdrasil.prefetched=<base64>` | 避免启动期再次读取远端元数据 |

测试覆盖了两种关键行为：存在 `prefetched` 时注入元数据键，传入 `None` 时返回空参数数组。

```mermaid
sequenceDiagram
    participant Launcher as "launch.rs"
    participant Ygg as "yggdrasil.rs"
    participant Fs as "文件系统"
    participant Net as "网络服务"

    Launcher->>Ygg: prepare_launch(Account)
    Ygg->>Ygg: normalize_server(server)
    Ygg->>Net: validate accessToken
    alt 令牌有效
        Net-->>Ygg: 成功
    else 403
        Ygg->>Net: refresh
        Net-->>Ygg: 新 accessToken
    else 其他失败
        Ygg->>Net: 重试失败但不阻断
    end
    Ygg->>Ygg: 必要时 fetch_metadata
    Ygg->>Fs: ensure_jar
    Ygg-->>Launcher: LaunchAuthlib
    Launcher->>Launcher: 注入 -javaagent 与 prefetched
```

**图表来源**
- [yggdrasil.rs:745-937](file://src-tauri/src/yggdrasil.rs#L745-L937)
- [launch.rs:1148-1163](file://src-tauri/src/launch.rs#L1148-L1163)

**小节来源**
- [yggdrasil.rs:745-937](file://src-tauri/src/yggdrasil.rs#L745-L937)
- [launch.rs:1148-1163](file://src-tauri/src/launch.rs#L1148-L1163)
- [launch.rs:2118-2136](file://src-tauri/src/launch.rs#L2118-L2136)

## 账户保存与模型转换

密码登录成功后，`login` 调用 `build_account`。`build_account` 的核心转换逻辑为：

| 目标字段 | 来源 |
|---|---|
| `id` | `ygg-` 加上 dash UUID |
| `kind` | 硬编码为 `yggdrasil` |
| `name` | `ProfileView.name` |
| `uuid` | dash UUID |
| `xuid` | 始终为空 |
| `access_token` | 保护后的 Minecraft 访问令牌 |
| `expires_at` | 固定为 `0` |
| `refresh_token_enc` | OAuth 流程才填写，其余为空 |
| `server` | 当前 Yggdrasil 根地址 |
| `client_token` | 服务端返回或回退令牌 |
| `metadata` | base64 编码的元数据 |

`dash_uuid` 会把连续 32 位十六进制数字拆成 `8-4-4-4-12` 风格的标准 UUID。输入长度不是 32 时，会原样小写返回，从而对已有乱序或非法 ID 保持降级兼容。

`unsigned_uuid` 只过滤十六进制字符并转小写，主要用于向 Yggdrasil API 发送不带连字符的 UUID。

```mermaid
flowchart LR
    Profile["ProfileView"] --> Dash["dash_uuid"]
    Dash --> YggId["ygg-{uuid}"]
    Access["accessToken"] --> Protect["protect"]
    Refresh["refresh_token"] --> Protect2["protect"]
    Protect --> Account["Account"]
    Protect2 --> Account
    Metadata["meta.json"] --> Account
    YggId --> Account
    Server["归一化服务器"] --> Account
    ClientToken["clientToken"] --> Account
```

**图表来源**
- [yggdrasil.rs:240-270](file://src-tauri/src/yggdrasil.rs#L240-L270)
- [yggdrasil.rs:100-110](file://src-tauri/src/yggdrasil.rs#L100-L110)

**小节来源**
- [yggdrasil.rs:100-270](file://src-tauri/src/yggdrasil.rs#L100-L270)
- [auth.rs:1-200](file://src-tauri/src/auth.rs#L1-L200)

## 导出函数清单与用途

| 函数或结构 | 可见性 | 用途 |
|---|---|---|
| `DEFAULT_SERVER` | `pub const` | 默认 LittleSkin Yggdrasil 根地址 |
| `OAUTH_CLIENT_ID` | `const` | 内置 OAuth 应用标识 |
| `OAUTH_SCOPE` | `const` | 默认授权范围 |
| `OAUTH_WHITELIST_HINT` | `const` | invalid_client 时的设备代码流白名单提示 |
| `LaunchAuthlib` | `pub struct` | 启动所需 jar、服务器与预取元数据 |
| `ProfileView` | `pub struct` | 多角色视图 |
| `LoginOutcome` | `pub struct` | 登录结果 |
| `normalize_server` | `pub fn` | 服务器地址归一化 |
| `authenticate` | `async fn` | 密码模式登录 |
| `profile_views` | `fn` | 批量映射角色 |
| `fetch_metadata` | `async fn` | 获取并校验 authlib-injector 元数据 |
| `dash_uuid` | `fn` | 把 32 位十六进制转为 UUID 格式 |
| `oauth_start` | `pub async fn` | 设备码登录起点 |
| `oauth_poll` | `pub async fn` | 轮询授权结果 |
| `login` | `pub async fn` | 密码登录主流程 |
| `select` | `pub fn` | 多角色选择并生成账户 |
| `prepare_launch` | `pub async fn` | 启动前令牌检查、元数据与 agent 包准备 |

其中 `authenticate`、`fetch_metadata`、`profile_views`、`dash_uuid` 目前不是公开符号，但它们构成 `login`、`oauth_poll` 与账户构建的内部骨架。对上层而言，真正应依赖的是 `login`、`oauth_start`、`oauth_poll`、`select` 和 `prepare_launch`。

**小节来源**
- [yggdrasil.rs:1-937](file://src-tauri/src/yggdrasil.rs#L1-L937)

## 依赖与边界条件分析

### 耦合关系

| 依赖方 | 被依赖方 | 耦合方式 | 风险 |
|---|---|---|---|
| `launch.rs` | `yggdrasil.rs` | 结构体 `LaunchAuthlib` 与 `prepare_launch` | 若 jar 下载失败或地址失效，整个启动链路失败 |
| `yggdrasil.rs` | `auth.rs` | 使用 `Account`、`AccountView`、`upsert`、`protect`、`unprotect` | 持久化异常会导致登录中断 |
| `yggdrasil.rs` | `reqwest` | 所有网络调用 | 网络抖动会触发连接错误或超时 |
| `yggdrasil.rs` | 进程内状态 | `OnceLock` + `HashMap` | 多线程下加锁，崩溃可能导致状态残留 |

### 并发与性能特性

- 元数据请求最大 20 秒。
- 密码认证请求最大 30 秒。
- 令牌验证最大 15 秒。
- 刷新令牌最大 30 秒。
- 设备码轮询最大 30 秒。
- 最新 jar 描述符请求最大 20 秒。
- jar 下载最大 120 秒。
- 元数据体积上限 512KB。
- jar 体积上限 8MB。

这些限制共同控制了冷启动期间可能出现的挂起时长。由于 `OnceLock` 只在首次初始化 `pending_store` 时构造互斥量，后续访问只会进行哈希查找与锁操作，时间复杂度近似 O(1)。

### 安全边界

| 边界 | 实现 |
|---|---|
| 禁止明文 http | `normalize_server` 与 URL scheme 校验 |
| 防止大响应 | 元数据 512KB 限制、jar 8MB 限制 |
| 防止伪造元数据 | base64 前再做 JSON 和 `meta.serverName` 校验 |
| 防止伪造 jar | SHA-256 校验 + 域名白名单 |
| 凭据不落库 | access token 与 refresh token 均经 `protect` 加密 |
| 临时凭据不过久 | 600 秒 TTL 和删除式选取 |

**小节来源**
- [yggdrasil.rs:105-190](file://src-tauri/src/yggdrasil.rs#L105-L190)
- [yggdrasil.rs:745-937](file://src-tauri/src/yggdrasil.rs#L745-L937)

## 常见问题排查

### 自建服务器缺少 meta

症状：提示“该地址不是 authlib-injector 服务器（缺少 meta.serverName）”。

原因：`fetch_metadata` 使用 JSON Pointer 检查 `/meta/serverName`，缺失则直接拒绝。

解决：

1. 确认自建服务器确实实现了 authlib-injector 元数据协议。
2. 确保返回的是 JSON 且包含 `meta.serverName`。
3. 检查 JSON 体大小是否在 512KB 以内。
4. 确认响应可正确解码为 UTF-8。

### Yggdrasil 证书或网络层问题

症状：提示连接 Yggdrasil 服务器失败，或响应失败。

可能的根因：

| 现象 | 排查重点 |
|---|---|
| TLS 握手失败 | 系统证书链或服务器证书是否过期 |
| HTTP 非成功 | 查看返回的 HTTP 状态码和 `errorMessage` |
| 超时 | 检查 DNS、代理和网络延迟 |
| 持续 403 | 可能是 accessToken 已失效，需进入 refresh 或重新登录 |
| 启动时报找不到 Java agent | 检查 jar 是否成功下载到本地 authlib 目录 |

### 回调 URL 未设为 open.littleskin.cn/oauth/callback

当前 LittleSkin 设备代码流白名单已通过（测试阶段），前端不再要求用户手工填写应用名称 aurora-launcher、客户端 ID `800` 或小部件 ID，也不再提供复制白名单申请模板的按钮。排查重点应转向回调和权限配置：

1. 在 LittleSkin OAuth 应用中确认回调 URL 为 `https://open.littleskin.cn/oauth/callback`。
2. 确认客户端 ID 与授权范围满足 `openid offline_access Yggdrasil.PlayerProfiles.Select Yggdrasil.MinecraftToken.Create`。
3. 若 `invalid_client` 仍然出现，不应自行反复提交小部件申请，而应向 Aurora 开发者反馈。
4. 若出现 `Yggdrasil.PlayerProfiles.Select` 冲突或 scope 错误，按错误提示调整应用授权范围。
5. 若授权成功却无 `selectedProfile`，检查是否已在授权页选择角色。

**小节来源**
- [yggdrasil.rs:20-26](file://src-tauri/src/yggdrasil.rs#L20-L26)
- [yggdrasil.rs:410-700](file://src-tauri/src/yggdrasil.rs#L410-L700)
- [App.tsx:4203-4218](file://src/App.tsx#L4203-L4218)

### Minecraft 令牌创建失败

症状：OAuth 授权成功，但创建 Minecraft 令牌失败。

常见原因是 `Yggdrasil.MinecraftToken.Create` 权限缺失。当状态码为 `401` 或 `403` 时，错误提示会专门追加权限确认建议。

### 启动时 Java agent 未生效

排查顺序：

1. 检查 `LaunchAuthlib.jar` 是否存在且可访问。
2. 检查 `LaunchAuthlib.server` 是否为标准 `/api/yggdrasil/` 地址。
3. 检查 `prefetched` 是否为空。
4. 确认 `-javaagent` 和 `-Dauthlibinjector.yggdrasil.prefetched` 都被注入。
5. 确认 `launch.rs` 中 `authlib_args` 没有被空 `Option` 跳过。

**小节来源**
- [yggdrasil.rs:145-190](file://src-tauri/src/yggdrasil.rs#L145-L190)
- [yggdrasil.rs:745-937](file://src-tauri/src/yggdrasil.rs#L745-L937)
- [launch.rs:1148-1163](file://src-tauri/src/launch.rs#L1148-L1163)

## 维护建议与扩展方向

当前实现偏保守，优点是容错清晰、错误提示明确，缺点是部分错误分类仍依赖 HTTP 状态字面量。随着设备代码流白名单进入测试阶段，后续维护应以“减少用户手工申请成本”为导向，而不是扩大前端白名单操作入口。

| 改进点 | 理由 | 影响 |
|---|---|---|
| 显式区分 403 语义 | 当前只判断状态数值 | 更易区分凭据错误和服务故障 |
| 扩展自定义代理错误提示 | 当前对未知 error 使用通用提示 | 提升自托管部署排障效率 |
| 为 `authlib-injector` 提供手动安装入口 | 当前仅支持自动下载或目录回退 | 提高企业内网可用性 |
| 分离 OAuth refresh 与 Yggdrasil refresh | 当前逻辑较长 | 降低 `prepare_launch` 控制流复杂度 |
| 增加 pending store 清理任务 | 当前只做 TTL 检查，不主动清理陈旧条目 | 避免长期驻留进程中占用内存 |
| 记录关键网络状态码 | 当前多数错误只透传 message | 便于日志采集和问题复盘 |
| 完善鉴权失败的可选项提示 | 某些错误缺乏 hint | 减少客服重复解释 |
| 为白名单变化增加后端状态探针 | 当前提示文案基于常量 | 可减少人工反复反馈 |

整体来看，该实现已经提供了足够的分层：URL 归一化、元数据校验、密码登录、设备码授权、临时会话、账户转换和启动参数注入各自职责清晰。对外暴露的最小接口仍是 `login`、`oauth_start`、`oauth_poll`、`select` 和 `prepare_launch`，其它辅助函数更适合被视作内部实现契约而非公共 API。

当前前端 SettingsPage 的 LittleSkin 区域不再展示“复制白名单申请”按钮，安全提示也不应再引用旧的 invalid_client 处理步骤；若将来需要新的反馈入口，应在后端统一形成状态字段，而不宜继续在界面内暴露客户端 ID `800` 的手动填写流程。

**小节来源**
- [yggdrasil.rs:1-937](file://src-tauri/src/yggdrasil.rs#L1-L937)
- [launch.rs:1148-1163](file://src-tauri/src/launch.rs#L1148-L1163)
- [App.tsx:4203-4218](file://src/App.tsx#L4203-L4218)