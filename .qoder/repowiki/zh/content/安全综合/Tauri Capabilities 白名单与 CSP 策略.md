# Tauri Capabilities 白名单与 CSP 策略

<cite>
**本文引用的文件**
- [capabilities/default.json](file://src-tauri/capabilities/default.json)
- [tauri.conf.json](file://src-tauri/tauri.conf.json)
- [api.ts](file://src/api.ts)
- [lib.rs](file://src-tauri/src/lib.rs)
- [auth.rs](file://src-tauri/src/auth.rs)
</cite>

## 目录

1. [引言](#引言)
2. [项目结构](#项目结构)
3. [核心安全组件](#核心安全组件)
4. [架构总览](#架构总览)
5. [详细配置分析](#详细配置分析)
6. [前端调用与后端命令映射](#前端调用与后端命令映射)
7. [依赖关系分析](#依赖关系分析)
8. [最小权限原则](#最小权限原则)
9. [新增 Tauri Command 同步清单](#新增-tauri-command-同步清单)
10. [性能与打包影响](#性能与打包影响)
11. [故障排查清单](#故障排查清单)
12. [结论](#结论)

## 引言

本项目的客户端由 Vite + React 构建的前端界面和 Rust 编写的 Tauri 后端组成。Tauri 的安全模型分为两条主线：

- **IPC 能力层**：由 `src-tauri/capabilities/default.json` 声明哪些窗口、哪些命令（或插件）可以被前端访问，这是「程序能否收到前端调用」的第一道门。
- **页面内容安全层**：由 `src-tauri/tauri.conf.json` 中的 `security.csp`、开发期前端地址、插件与安全选项共同决定浏览器侧资源加载、脚本执行与内联代码是否被接受。

本文面向开发者与维护者，说明当前实现中两个白名单的实际含义，解释遗漏声明时的错误表现，并给出新增命令时必须同步修改的配置清单。为避免直接粘贴源码，所有具体实现均以文件路径和行号引用为准。

## 项目结构

与本文目标最相关的目录和文件分布如下。

```mermaid
graph TB
    subgraph "前端"
        API["前端接口层<br/>src/api.ts"]
    end

    subgraph "Tauri 后端"
        CAP["能力配置<br/>src-tauri/capabilities/default.json"]
        CONF["应用配置<br/>src-tauri/tauri.conf.json"]
        LIB["命令注册中心<br/>src-tauri/src/lib.rs"]
        AUTH["认证模块<br/>src-tauri/src/auth.rs"]
    end

    subgraph "运行时"
        WINDOW["Webview 主窗口"]
        OS["操作系统文件系统"]
        NETWORK["外部网络"]
    end

    API --> CAP
    API --> LIB
    CAP --> WINDOW
    CONF --> WINDOW
    WINDOW --> LIB
    LIB --> AUTH
    LIB --> OS
    LIB --> NETWORK
```

**图表来源**
- [capabilities/default.json:1-7](file://src-tauri/capabilities/default.json#L1-L7)
- [tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)
- [api.ts:1-200](file://src/api.ts#L1-L200)
- [lib.rs:1-100](file://src-tauri/src/lib.rs#L1-L100)

### 关键文件职责

| 文件 | 角色 | 与白名单的关系 |
|---|---|---|
| `src-tauri/capabilities/default.json` | 声明默认能力对象，关联主窗口并启用基础插件能力 | 决定 IPC 允许范围 |
| `src-tauri/tauri.conf.json` | 应用名称、版本号、构建参数、CSP、打包目标、`opener` 插件 | 决定 Webview 内容与外链行为 |
| `src/api.ts` | 前端通过 `@tauri-apps/api/core` 的 `invoke` 发起跨进程调用 | 是能力校验的「请求方」 |
| `src-tauri/src/lib.rs` | 注册多个 `#[tauri::command]`，暴露凭据加解密与平台相关能力给前端 | 是 IPC 调用的「服务端」 |
| `src-tauri/src/auth.rs` | Microsoft 设备码登录、账户校验等流程 | 在 Windows 上以条件编译方式调用 DPAPI |

**章节来源**
- [capabilities/default.json:1-7](file://src-tauri/capabilities/default.json#L1-L7)
- [tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)
- [api.ts:1-200](file://src/api.ts#L1-L200)
- [lib.rs:1-100](file://src-tauri/src/lib.rs#L1-L100)
- [auth.rs:1-30](file://src-tauri/src/auth.rs#L1-L30)

## 核心安全组件

Tauri 当前采用两种主要防护机制：

1. **capabilities 白名单**：位于 `src-tauri/capabilities/default.json`。它声明了一个名为 `default` 的能力对象，并将其绑定到主窗口 `main`。当前权限仅启用三个插件集合：`core:default`、`core:event:default`、`opener:default`。
2. **内容安全策略 CSP**：位于 `src-tauri/tauri.conf.json` 的 `app.security.csp`。它控制 `default-src`、图片源、媒体源、样式源和脚本源，从而限制 Webview 可加载的资源域、可执行的脚本来源，以及内联样式的使用方式。

需要注意：`capabilities/default.json` 并未显式列出 `src-tauri/src/lib.rs` 中大量 `#[tauri::command]` 方法。Tauri 2.x 在默认能力下，会依据插件和窗口配置逐步开放对应权限；当命令需要更精确的文件系统或原生插件权限时，才应改为按命令级 scope、domain、path 等条件限定。当前项目仍停留在「默认能力 + 主窗口」这一较宽松阶段。

**章节来源**
- [capabilities/default.json:1-7](file://src-tauri/capabilities/default.json#L1-L7)
- [tauri.conf.json:16-29](file://src-tauri/tauri.conf.json#L16-L29)
- [lib.rs:620-833](file://src-tauri/src/lib.rs#L620-L833)

## 架构总览

下图展示一次典型前端命令调用的完整生命周期，包括能力检查、Tauri 分发、Rust 命令处理以及返回结果。

```mermaid
sequenceDiagram
    participant UI as "React 前端<br/>业务组件"
    participant API as "API 封装层<br/>src/api.ts"
    participant Core as "Tauri Core IPC<br/>@tauri-apps/api/core"
    participant Shell as "Tauri 消息桥"
    participant Cmd as "Rust 命令<br/>src-tauri/src/lib.rs"
    participant Auth as "认证与凭据模块<br/>src-tauri/src/auth.rs"
    participant FS as "本地文件系统"
    participant Net as "外部网络服务"

    UI->>API: "调用实例管理、设置或认证函数"
    API->>Core: "使用 invoke 发出命名命令"
    Core->>Shell: "进入 Tauri 命令路由"
    Shell->>Cap: "校验 default 能力与 window 'main'"
    alt 能力未放行
        Shell-->>API: "返回 Permission Denied"
        API-->>UI: "拒绝调用并抛出异常"
    else 能力已放行
        Shell->>Cmd: "转发到 #[tauri::command] 方法"
        Cmd->>Auth: "需要账号信息时委托认证模块"
        Cmd->>FS: "读取或写入实例目录、设置、缓存"
        Cmd->>Net: "下载资源、搜索 Mod 包、更新信息"
        FS-->>Cmd: "返回文件或状态"
        Net-->>Cmd: "返回远程数据"
        Cmd-->>Shell: "序列化结果"
        Shell-->>Core: "返回 Promise 结果"
        Core-->>API: "Promise 解析为前端类型"
        API-->>UI: "渲染成功状态或错误提示"
    end
```

**图表来源**
- [api.ts:1-200](file://src/api.ts#L1-L200)
- [capabilities/default.json:1-7](file://src-tauri/capabilities/default.json#L1-L7)
- [lib.rs:620-833](file://src-tauri/src/lib.rs#L620-L833)

## 详细配置分析

### capabilities/default.json 字段含义

该能力文件定义如下语义元素：

| 键 | 类型 | 当前值或意义 | 安全含义 |
|---|---|---|---|
| `$schema` | 字符串 | `../gen/schemas/desktop-schema.json` | IDE 与工具链依据此 schema 提供默认能力字段校验，缺失时会降低静态检查质量 |
| `identifier` | 字符串 | `default` | 能力标识，用于在更大项目中区分多窗口或多环境能力 |
| `description` | 字符串 | 默认为主窗口定义的基础能力说明 | 文档用途，不影响运行时行为 |
| `windows` | 数组 | `["main"]` | 仅让主窗口获得该能力；子窗口若未声明，将无法继承 |
| `permissions` | 数组 | `core:default`、`core:event:default`、`opener:default` | 只开放核心命令、事件与 `opener` 插件的默认权限 |

当前能力对象没有使用 Tauri 更细粒度的权限结构，因此无法按命令限定资源路径、域名或插件作用范围。对安全性要求较高的新命令，建议后续迁移到命令级 scope 形式。

关于文档目标中提到的 `allow-*-rename-file`、`default-scope`：这些属于 Tauri 更详细的 command 级别或 filesystem plugin 权限写法。当前仓库没有以该形式声明 `src-tauri/capabilities/default.json`，因此不能声称该项目已经逐项启用了特定文件的 rename 白名单。如果将来改用此类键，其含义应理解为：

| 概念 | 预期含义 |
|---|---|
| `allow-*` 命令型权限 | 明确列出允许前端调用的 Rust 命令名称，未出现的名称会被能力系统拦截 |
| `allow-*-rename-file` | 通常表示允许某个 plugin 或 command 执行重命名操作；若未声明，则对应操作可能报 permission denied |
| `default-scope` | 定义未被具体 scope 命中的命令使用的兜底权限范围；遗漏时可能退化为空权限并触发拒绝 |

由于当前文件使用的是扁平 `permissions` 数组，上述键并非本项目现有字段。新增命令时应优先确认是否需要改用命令级权限。

**章节来源**
- [capabilities/default.json:1-7](file://src-tauri/capabilities/default.json#L1-L7)

### tauri.conf.json 的关键字段

| 配置路径 | 当前含义 | 安全影响 |
|---|---|---|
| `productName`、`version`、`identifier` | 应用元数据 | 影响打包产物、升级逻辑与平台识别；误设可能导致应用标识错乱 |
| `build.frontendDist` | 指向上一级 `dist` | 构建期必须存在构建产物，否则运行时报找不到前端资源 |
| `build.devUrl` | 指向本机 `http://localhost:1420` | 开发期直接加载 Vite dev server；生产打包后不再使用该 URL |
| `build.beforeDevCommand`、`beforeBuildCommand` | npm 脚本入口 | 自动化开发和服务启动流程 |
| `app.windows[0].title` 及其他窗口属性 | 标题、宽高、最小尺寸、全屏开关 | 窗口大小限制不会阻止任意脚本执行 |
| `app.security.csp` | 内容安全策略 | 控制可执行脚本、内联样式、图片、媒体等加载域 |
| `bundle.targets` | 生成 `nsis` 与 `msi` | Windows 安装包目标 |
| `plugins.opener` | 启用 opener 插件 | 使 `open_external` 等外链能力可用 |

#### 内容安全策略

`app.security.csp` 的当前内容为：

```
default-src 'self'; img-src 'self' data: https:; media-src 'self' blob: data:; style-src 'self' 'unsafe-inline'; script-src 'self'
```

逐段解释如下：

| 指令 | 值 | 含义 | 风险与建议 |
|---|---|---|---|
| `default-src` | `'self'` | 未匹配的默认来源回落到 `self` | 合理作为兜底策略，可防止意外资源外泄到其他域名 |
| `img-src` | `'self' data: https:` | 允许同域、data URL 与 HTTPS 图片 | 当前接受 `https:` 来源，说明部分界面可能从网络加载图标 |
| `media-src` | `'self' blob: data:` | 允许同域、blob 与 data 媒体 | 未开启 `https:`，意味着普通网络媒体不会被默认允许 |
| `style-src` | `'self' 'unsafe-inline'` | 允许同域和内联样式 | 内联样式在实际前端工程中较为常见，但它削弱了 CSP 防注入能力 |
| `script-src` | `'self'` | 仅允许同源脚本 | 这是防止任意外部脚本执行的关键项 |

CSP 能阻止的内容主要包括：

- 非受信任外部域名的脚本执行；
- 恶意脚本通过动态注入 `http:` 链接的方式加载；
- 不符合策略的图片、样式或媒体资源；
- 在某些严格模式下阻止内联脚本块或 eval。

但它不能完全消除所有注入风险：

- `style-src` 中的 `unsafe-inline` 仍允许内联样式；
- `img-src` 中的 `https:` 允许任何 HTTPS 图片；
- CSP 本身不是身份认证或命令白名单，不能替代 capabilities 权限控制。

#### 开发期和 SSL 相关选项

当前项目没有在 `tauri.conf.json` 中填写 `sslCertificate`。这意味着项目未在此处声明自定义证书。Windows WebView 通常使用系统或 MSWebView 提供的证书链；生产签名后的安装程序还会参与 Windows 代码签名信任链。部署时仍需关注：

- 是否正确使用有效的安装包签名证书；
- 是否因企业环境中的代理、根证书或 Webview 更新导致证书校验失败；
- 证书更换时是否同步清理旧缓存。

`devUrl` 的作用很明确：开发期 Tauri 将 `http://localhost:1420` 作为前端源加载。此时浏览器同源策略主要由本地回环连接保护，不应把该端口暴露在公网。打包后的生产版本则以 `dist` 目录下资源为主，不应再向用户机器上的任意开发服务发起 IPC 调用。

### 与凭据加解密的条件编译差异

`src-tauri/src/auth.rs` 开头导入了 `dpapi_decrypt` 与 `dpapi_encrypt`，并使用 `#[cfg(windows)]` 将其约束到 Windows 平台：

- `use crate::{dpapi_decrypt, dpapi_encrypt};` 位于 `#[cfg(windows)]` 之下；
- 保存凭据时使用 `#[cfg(windows)]` 调用加密写入，`#[cfg(not(windows))]` 分支则把明文写回；
- 读取凭据时同样按 Windows 与非 Windows 分派。

`#[tauri::command]` 对应的读写命令则定义在 `src-tauri/src/lib.rs`，其中 `dpapi_encrypt` 与 `dpapi_decrypt` 函数均带有 `#[cfg(windows)]`，仅在 Windows 目标中生成符号；其他平台的读取逻辑走 `fs::read(...)` 原文返回分支。

这样做的实际意义是：

| 平台 | 行为 | 对白名单的影响 |
|---|---|---|
| Windows | 凭据经过系统 DPAPI 加解密；能力仍通过 `core` 能力集打开 | 不额外引入网络或插件能力 |
| Linux 及其他非 Windows 平台 | 不编译 DPAPI 导入；凭据存储走明文读取分支 | 避免未实现的 DPAPI 导入引发 Linux 构建失败 |
| 所有平台 | 能力层面仍然只是 `core:default`、`core:event:default`、`opener:default` | 认证功能不依赖新的 capability 类型 |

因此，即使认证涉及敏感凭据，本次更改也不会改变现有 capabilities 白名单内容，也不会扩大 Webview 对外部资源的加载范围。新增跨平台敏感数据存储命令时，应保持同样的模式：仅在目标平台启用平台原生存储，并在 Rust 条件编译范围内暴露命令，而不是放宽通用 IPC 权限。

**章节来源**
- [auth.rs:1-10](file://src-tauri/src/auth.rs#L1-L10)
- [auth.rs:260-290](file://src-tauri/src/auth.rs#L260-L290)
- [lib.rs:538-610](file://src-tauri/src/lib.rs#L538-L610)

**章节来源**
- [tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)

## 前端调用与后端命令映射

前端通过 `src/api.ts` 引入 `@tauri-apps/api/core` 的 `invoke`。TypeScript 类型定义集中在同一文件中，包括：

- `Instance`
- `LoaderInfo`
- `SearchResult`
- `VersionManifest`
- `ResourceFile`
- `ResourceVersion`
- `DependencyInfo`
- `CurseForgeFile`
- `DiscoverItem`
- `UpdateAsset`
- `UpdateCheck`
- `UpdateDownload`
- `UpdateProgress`
- `DiscoverPage`
- `LoaderCatalog`
- `AppSettings`
- `ProxyTest`
- `SakuraBackground`
- `AccountView`
- `DeviceCode`
- `PollResult`
- `ClientIdCheck`
- `YggdrasilProfile`
- `YggdrasilLogin`
- `LittleSkinOauthDevice`
- `MpStatus`

这些类型描述前后端协议，但没有直接暴露每个命令名。与之对应的 Rust 命令集中在 `src-tauri/src/lib.rs`，其中可见大量 `#[tauri::command]` 标记函数，涵盖应用信息、CurseForge 密钥管理、实例列举与创建、实例更新、删除、外部浏览器打开、实例文件夹打开、Java 检测、设置读写、Modrinth/ CurseForge 搜索与发现、更新检查与下载、资源进度事件等。认证相关的 `check_client_id`、设备码与轮询流程由 `src-tauri/src/auth.rs` 提供，并以条件编译方式接入 Windows 的 DPAPI。

```mermaid
flowchart TD
    FE["前端 src/api.ts<br/>定义数据契约"] --> INVOKE["invoke 发起命令"]
    INVOKE --> CAPCHECK["Tauri 校验 default 能力"]
    CAPCHECK --> ROUTE["路由到 #[tauri::command]"]
    ROUTE --> CORE["lib.rs 命令入口"]
    ROUTE --> AUTH["auth.rs 账号与设备码流程"]
    ROUTE --> CONTENT["content.rs 配置与实例处理"]
    ROUTE --> LAUNCH["launch.rs 版本解析与启动参数"]
    ROUTE --> LOADERS["loaders.rs 第三方加载器安装"]
    ROUTE --> UPDATE["update.rs 更新流程"]
    CORE --> RESULT["Promise 返回前端类型"]
    AUTH --> RESULT
    CONTENT --> RESULT
    LAUNCH --> RESULT
    LOADERS --> RESULT
    UPDATE --> RESULT
```

**图表来源**
- [api.ts:1-200](file://src/api.ts#L1-L200)
- [lib.rs:620-833](file://src-tauri/src/lib.rs#L620-L833)

### 能力与实际命令之间的关系

当前 `default.json` 只写明了三个能力集：

| 能力项 | 大致作用 | 对本项目的影响 |
|---|---|---|
| `core:default` | 允许部分 Tauri Core 命令 | 如应用信息、URL 打开、窗口管理等通用命令可被调用 |
| `core:event:default` | 允许事件相关核心功能 | 前端接收进度或日志事件时依赖此能力 |
| `opener:default` | 启用 `opener` 插件默认权限 | 打开外部浏览器的调用可执行 |

这并不意味着所有 `#[tauri::command]` 都已显式出现在 `permissions` 列表中。真实行为取决于 Tauri 2.x 的命令注册表与默认权限表。可以观察到的事实是：

- 前端确实在使用 `invoke`。
- Rust 侧确实注册了大量命令。
- `opener` 在配置和依赖中都出现，且能力中已启用。
- 当前能力文件没有列出具体命令名称，也没有 `default-scope`、`default-domain`、`default-file` 之类的精细化条目。

**章节来源**
- [capabilities/default.json:1-7](file://src-tauri/capabilities/default.json#L1-L7)
- [lib.rs:620-2474](file://src-tauri/src/lib.rs#L620-L2474)
- [auth.rs:235-295](file://src-tauri/src/auth.rs#L235-L295)

## 依赖关系分析

能力、配置与命令三者之间存在以下依赖：

```mermaid
graph LR
    PKG["@tauri-apps/api<br/>package.json"] --> FE["src/api.ts"]
    CONF["tauri.conf.json<br/>csp、plugins、window"] --> RUNTIME["Tauri 运行时"]
    CAP["capabilities/default.json<br/>default 能力"] --> RUNTIME
    CMD["lib.rs<br/>#[tauri::command]"] --> RUNTIME
    FE --> CMD
    RUNTIME --> CMD
    CMD --> AUTH["auth.rs<br/>Windows 条件编译 DPAPI"]
    CMD --> FS["文件系统"]
    CMD --> NET["网络请求"]
```

**图表来源**
- [package.json:1-30](file://package.json#L1-L30)
- [tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)
- [capabilities/default.json:1-7](file://src-tauri/capabilities/default.json#L1-L7)
- [lib.rs:538-610](file://src-tauri/src/lib.rs#L538-L610)

**章节来源**
- [package.json:1-30](file://package.json#L1-L30)
- [Cargo.toml:1-37](file://src-tauri/Cargo.toml#L1-L37)
- [tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)

## 最小权限原则

当前实现遵循了最低权限的部分基础约束：

- `windows` 只绑定到 `main`，避免所有窗口无条件继承默认能力。
- 能力对象使用 `default` 标识，便于后续在多窗口或多环境中拆分。
- `script-src` 仅允许 `'self'`，减少外部 JavaScript 注入面。
- `default-src` 回落到 `'self'`，避免未匹配资源被其他域名随意加载。
- 平台相关敏感逻辑通过 Rust 条件编译收敛到目标平台，不在 Linux 等非 Windows 目标中引入无法运行的 DPAPI 符号。

但仍存在可扩展的最小权限改进点：

| 当前状态 | 建议方向 |
|---|---|
| 能力为扁平 `permissions` 数组 | 按需拆分为命令级 scope |
| 未列出具体命令 | 用命令名白名单约束前端可调用的边界 |
| 未声明 `default-scope` | 若使用 scope 语法，应显式声明未命中规则的兜底权限为空或最小集合 |
| `img-src` 接受任意 `https:` | 如能收敛到具体上游域名，可收紧为只允许的站点 |
| `style-src` 包含 `unsafe-inline` | 如技术条件允许，逐步迁移到 nonce 或 asset hash 方案 |
| `default-domain`、`default-file` 等未使用 | 对网络域名与文件系统路径做更细粒度白名单 |
| `devUrl` 指向 HTTP 本地服务 | 仅限开发环境，不得在公网暴露 1420 端口 |

对于「每个命令应仅申请必要资源范围」这一目标，可参考如下决策过程：

```mermaid
flowchart TD
    Start(["新增或审查命令"]) --> Purpose{"命令是否必须访问磁盘？"}
    Purpose -->|是| ScopePath["使用 file scope 限定目录，而非全量根目录"]
    Purpose -->|否| Network{"是否必须访问远端域名？"}
    Network -->|是| DomainScope["限定域名或使用 default-domain 白名单"]
    Network -->|否| Platform{"是否是平台专属能力？"}
    Platform -->|是| Conditional["使用 #[cfg(windows)] 限制符号"]
    Platform -->|否| Plugin{"是否使用 opener 或其他插件？"}
    Conditional --> KeepMinimal["保持 core 最小权限"]
    Plugin -->|是| AllowPlugin["只启用该插件的最小权限"]
    Plugin -->|否| KeepMinimal
    ScopePath --> Validate["验证未授权调用返回 Permission Denied"]
    DomainScope --> Validate
    AllowPlugin --> Validate
    KeepMinimal --> Validate
    Validate --> End(["提交前通过开发与生产双重测试"])
```

**图表来源**
- [capabilities/default.json:1-7](file://src-tauri/capabilities/default.json#L1-L7)
- [tauri.conf.json:16-29](file://src-tauri/tauri.conf.json#L16-L29)
- [auth.rs:1-10](file://src-tauri/src/auth.rs#L1-L10)

## 新增 Tauri Command 同步清单

每当新增 `#[tauri::command]` 时，至少需要确认并同步以下项：

| 步骤 | 操作位置 | 缺失后果 |
|---|---|---|
| 1 | 在 Rust 模块中定义并注册命令 | 前端调用直接报 `Command not found` |
| 2 | 检查是否需要 `core`、`opener` 或文件系统类插件权限 | 若实际需要但未授权，会报 `permission denied` 或能力拒绝 |
| 3 | 根据能力粒度决定是否修改 `src-tauri/capabilities/default.json` | 未声明对应命令 scope 或 plugin 权限时，IPC 失败 |
| 4 | 检查命令是否会加载远端资源 | 若资源不在 CSP 允许的 `script-src`、`img-src` 或 `media-src` 域，会被阻止 |
| 5 | 检查命令是否会在前端显示内联样式 | 若 `style-src` 拒绝，会出现样式被 CSP 拦截的情况 |
| 6 | 检查是否需要 `core:event` | 使用事件发送的组件可能收不到回调 |
| 7 | 在 `src/api.ts` 中补充或对齐 TypeScript 类型 | 不影响运行时，但会增加类型错误提示，降低维护成本 |
| 8 | 开发期与生产区分别测试 | `devUrl` 与 `dist` 资源路径不同，可能出现开发期成功而生产期失败 |
| 9 | 若是平台相关命令，添加 `#[cfg(windows)]` 等条件编译 | 在非 Windows 目标上产生未解析符号或链接失败 |

常见失败表现对照：

| 错误现象 | 最可能原因 | 排查方向 |
|---|---|---|
| `Command not found` | 命令未在 Rust 侧正确注册或命名不一致 | 核对 `#[tauri::command]` 方法与前端调用名 |
| `permission denied` | 命令依赖的能力、plugin 或 scope 未放行 | 检查 `capabilities/default.json` 与插件启用状态 |
| CSP 拒绝脚本或样式 | `script-src`、`style-src` 不允许相应来源 | 对照 `tauri.conf.json` 中 `app.security.csp` |
| 图片不显示 | `img-src` 不允许对应域名或 `https:` | 检查上游来源是否已被策略接受 |
| 开发期正常、打包后失败 | 前端依赖了未打包资源或 `devUrl` 行为差异 | 以构建产物为准重复复现 |
| 本地网络请求被拒 | 网络请求发生在 Rust 侧时不受 CSP 直接保护 | 检查 Rust 命令是否正确校验目标域名与协议 |
| 非 Windows 构建因 DPAPI 失败 | 跨平台条件编译遗漏或误将 Windows 专属符号暴露到全部目标 | 在 `use`、`fn`、调用点和读取分支同时加上 `#[cfg(windows)]` |

**章节来源**
- [capabilities/default.json:1-7](file://src-tauri/capabilities/default.json#L1-L7)
- [tauri.conf.json:16-29](file://src-tauri/tauri.conf.json#L16-L29)
- [lib.rs:538-610](file://src-tauri/src/lib.rs#L538-L610)
- [auth.rs:1-10](file://src-tauri/src/auth.rs#L1-L10)
- [api.ts:1-200](file://src/api.ts#L1-L200)

## 性能与打包影响

能力与 CSP 不仅影响安全，也会间接影响启动和网络行为：

| 配置 | 性能影响 |
|---|---|
| `style-src 'unsafe-inline'` | 浏览器不需要为内联样式进行复杂的哈希或 nonce 计算，但牺牲防御性 |
| `img-src https:` | 允许任意 HTTPS 图片可能在界面渲染时触发多次远端请求 |
| `core:event:default` | 前端接收进度事件时会产生更多 IPC 与序列化开销 |
| 大量 `#[tauri::command]` | 构建期增加命令注册表，首次 IPC 路由也有极小额外开销 |
| 非 Windows 构建跳过 DPAPI | 不链接 `Kernel32` 的 DPAPI 入口，减小目标文件体积 |
| 同时生成 `nsis`、`msi` | 增大安装包体积，CI 构建时间更长 |
| `downloadBootstrapper` WebView 安装模式 | 首次运行可能需要下载安装 WebView 组件 |

优化建议聚焦在白名单收敛和日志事件节流上：例如对下载进度、日志输出设定合理上限，将图片来源收敛到可信 CDN，并仅在必要时开启宽泛的网络资源来源。

## 故障排查清单

### 常见问题分类

```mermaid
stateDiagram-v2
    [*] --> 前端调用
    前端调用 --> 能力检查 : "Tauri 读取 default 能力"
    能力检查 --> 命令查找 : "能力通过"
    能力检查 --> 拒绝权限 : "命令未在白名单"
    命令查找 --> 执行命令 : "找到 #[tauri::command]"
    命令查找 --> 未找到命令 : "命令不存在或命名不一致"
    执行命令 --> 平台分派 : "Windows 或非 Windows"
    平台分派 --> 返回结果 : "异步成功"
    平台分派 --> 执行失败 : "磁盘、网络或参数错误"
    返回结果 --> 完成 : "Promise 解析"
    执行失败 --> 完成 : "前端捕获错误"
    拒绝权限 --> 完成 : "报告 Permission Denied"
    未找到命令 --> 完成 : "报告 Command not found"
```

**图表来源**
- [capabilities/default.json:1-7](file://src-tauri/capabilities/default.json#L1-L7)
- [lib.rs:538-610](file://src-tauri/src/lib.rs#L538-L610)

### 排障步骤

1. **先区分前端错误与后端错误**
   - 如果控制台出现 `Command not found`，优先检查命令是否在 Rust 侧注册。
   - 如果结果是权限拒绝，优先检查 capabilities 与插件启用。

2. **确认能力对象绑定窗口**
   - 当前 `windows` 只包含 `main`，确保当前页面来自主窗口。
   - 如果使用动态创建的新窗口，需要为其也声明能力。

3. **检查插件依赖与声明**
   - 命令需要 `opener` 时，应同时具备 `tauri-plugin-opener` 依赖、`plugins.opener` 配置和能力中的 `opener:default`。
   - 当前三者在仓库中均已出现。

4. **逐项检查 CSP**
   - 样式不生效：检查 `style-src` 是否允许内联样式或对应来源。
   - 图片不显示：检查 `img-src` 是否包含图片实际域名或协议。
   - 脚本无法执行：检查 `script-src`，尤其不要盲目加入 `unsafe-inline` 或 `*`。

5. **区分开发期和生产期**
   - 开发期前端由 `devUrl` 提供，浏览器上下文与 `localhost` 有关。
   - 生产期由 `dist` 构建产物提供，需确保构建脚本正常运行，且 CSP 策略在生产环境中同样成立。

6. **检查本地文件访问范围**
   - 涉及实例目录、设置文件、资源缓存的命令，应尽量缩小允许目录。
   - 当前能力是全局默认能力，因此不建议让命令直接使用无边界路径。

7. **检查网络请求来源**
   - CSP 主要影响前端资源加载。
   - 若下载和搜索发生在 Rust 侧，还需检查命令内部的目标域名白名单，而不只是 CSP。

8. **检查平台条件编译**
   - Windows 专属 DPAPI 导入、外部库 `link`、调用点都应成对加上 `#[cfg(windows)]`。
   - 非 Windows 分支应保留明确的读写字节路径，避免出现未解析符号导致的编译失败。

### 典型错误对照表

| 错误信息或现象 | 推荐定位文件 |
|---|---|
| `Command not found` | `lib.rs` 中命令定义与前端 `invoke` 名称 |
| `Permission Denied` | `capabilities/default.json`、`Cargo.toml` 与 `tauri.conf.json` 插件配置 |
| CSP 拒绝 `style-src unsafe-inline` | `tauri.conf.json` 的 `app.security.csp` |
| CSP 拒绝 `script-src` | `tauri.conf.json` 的 `app.security.csp` |
| 图片无法加载 | `tauri.conf.json` 的 `img-src` |
| 外部链接无法打开 | `tauri.conf.json` 的 `plugins.opener` 与能力 `opener:default` |
| 开发期成功但生产失败 | `tauri.conf.json` 的 `build.frontendDist`、`devUrl` 与构建脚本 |
| 非 Windows 构建报 DPAPI 未定义 | `auth.rs`、`lib.rs` 中 `#[cfg(windows)]` 导入、函数与调用点 |

**章节来源**
- [capabilities/default.json:1-7](file://src-tauri/capabilities/default.json#L1-L7)
- [tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)
- [lib.rs:538-610](file://src-tauri/src/lib.rs#L538-L610)
- [auth.rs:1-10](file://src-tauri/src/auth.rs#L1-L10)

## 结论

当前 Aurora Launcher 的 Tauri 安全配置采取「默认能力 + 主窗口 + 核心命令 + 事件与 opener 插件 + 较保守 CSP 脚本源 + 平台条件编译敏感逻辑」的组合：

- 能力层面：`default.json` 把权限集中在 `main` 窗口，并开放 `core:default`、`core:event:default`、`opener:default`。
- CSP 层面：`script-src` 只允许同源，`default-src` 回落到 `self`，有助于阻止任意外部脚本执行；`style-src` 保留 `unsafe-inline`，`img-src` 接受 `https:`，为兼容现代前端工程保留了空间。
- 实际命令层：`lib.rs` 暴露了大量 `#[tauri::command]`，但当前能力文件没有逐项列出命令或文件系统路径，因此最小权限仍处于可演进阶段。
- 平台层面：认证与凭据的 Windows DPAPI 入口、调用点与存储分支已通过 `#[cfg(windows)]` 限制，Linux 等非 Windows 构建不再引入未实现的 DPAPI 符号，消除了此前可能导致非 Windows 构建失败的风险。

最佳实践是：每新增一个命令，都评估其是否真的需要当前全部权限；平台专属能力要保持在目标平台条件编译内；能力和 CSP 上收敛到最小可用范围。这样可以显著降低因 XSS、恶意脚本注入、不当文件重写、外部资源劫持或跨平台构建失效引发的安全风险。