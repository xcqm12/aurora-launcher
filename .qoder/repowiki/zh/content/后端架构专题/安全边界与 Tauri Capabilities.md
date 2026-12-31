# 安全边界与 Tauri Capabilities

<cite>
**本文档引用的文件**
- [default.json](file://src-tauri/capabilities/default.json)
- [tauri.conf.json](file://src-tauri/tauri.conf.json)
- [tauri.cn.conf.json](file://src-tauri/tauri.cn.conf.json)
- [Cargo.toml](file://src-tauri/Cargo.toml)
- [main.rs](file://src-tauri/src/main.rs)
- [lib.rs](file://src-tauri/src/lib.rs)
- [auth.rs](file://src-tauri/src/auth.rs)
- [ai.rs](file://src-tauri/src/ai.rs)
- [moddb.rs](file://src-tauri/src/moddb.rs)
- [build.rs](file://src-tauri/build.rs)
- [sign-windows.ps1](file://scripts/sign-windows.ps1)
- [trust-codesign-cert.ps1](file://scripts/trust-codesign-cert.ps1)
- [mce-review-application.md](file://docs/mce-review-application.md)
- [build-windows.yml](file://.github/workflows/build-windows.yml)
</cite>

## 目录
1. [简介](#简介)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [详细组件分析](#详细组件分析)
6. [依赖关系分析](#依赖关系分析)
7. [性能注意事项](#性能注意事项)
8. [故障排查指南](#故障排查指南)
9. [结论](#结论)

## 简介
本章聚焦 Aurora Launcher 在 Tauri 2 下的“前端渲染进程 — Rust 后端”权限隔离模型，以及当前工程所采用的最小能力（Capabilities）策略。文档逐项解析：capabilities 白名单、内容安全策略（CSP）、自定义协议与 URL 访问、敏感数据落盘保护、Windows 代码签名与 Mojang MCE 应用审查，并给出常见“权限拒绝”问题的排障思路。目标是帮助开发者在不破坏安全边界的条件下正确扩展功能。

## 项目结构
Aurora Launcher 使用双仓结构：前端由 Vite + TypeScript 构建产物放置于 `dist`，Rust 后端位于 `src-tauri`。安全相关的核心配置集中在 `src-tauri/capabilities/default.json` 与 `src-tauri/tauri.conf.json`，而实际的数据落地与系统级加密逻辑则在 Rust 侧实现。Tauri 后端还承担凭据处理与安全边界职责，并由 `build.rs` 在编译期注入模组中文名数据库的 ECDSA 公钥与 URL 表。

```mermaid
graph TB
    subgraph "前端 (Vite 产物)"
        FE["src/* 及 index.html<br/>Vite 构建为 dist"]
    end
    subgraph "Tauri 配置"
        CAP["capabilities/default.json"]
        CONF["tauri.conf.json"]
        CNG["tauri.cn.conf.json"]
        CTOML["Cargo.toml"]
    end
    subgraph "Rust 后端 (src-tauri/src)"
        MAIN["main.rs"]
        LIB["lib.rs"]
        AUTH["auth.rs"]
        AI["ai.rs"]
        MODDB["moddb.rs<br/>MC 百科全书名索引"]
        BR["build.rs<br/>ECDSA 公钥 / URL 表注入"]
    end
    subgraph "系统能力"
        DPAPI["Windows DPAPI<br/>CryptProtectData / CryptUnprotectData"]
        WVC["WebView2"]
        OPENER["opener 插件"]
    end

    FE -->|通过 IPC| LIB
    CAP -->|限定窗口 + 能力| LIB
    CONF -->|窗口 / CSP / 插件| LIB
    CTOML -->|features: custom-protocol| LIB
    MAIN --> LIB
    LIB --> AUTH
    LIB --> AI
    LIB --> MODDB
    BR --> MODDB
    AUTH --> DPAPI
    LIB --> DPAPI
    LIB --> OPENER
    LIB --> WVC
```

**图示来源**
- [default.json:1-7](file://src-tauri/capabilities/default.json#L1-L7)
- [tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)
- [Cargo.toml:1-38](file://src-tauri/Cargo.toml#L1-L38)
- [main.rs:1-66](file://src-tauri/src/main.rs#L1-L66)
- [lib.rs:4490-4597](file://src-tauri/src/lib.rs#L4490-L4597)

**节内引用来源**
- [tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)
- [default.json:1-7](file://src-tauri/capabilities/default.json#L1-L7)

## 核心组件
本工程的“权限最小化”体现在三层：

1. **编译期能力开关**：`Cargo.toml` 中仅开启 `custom-protocol` 特性，不启用其他可选的 Tauri 功能；`tauri` 与 `tauri-plugin-opener` 是唯二引入的 Tauri crate。
2. **运行时 capability 白名单**：`capabilities/default.json` 将能力绑定到 `identifier: default`，并把 `windows` 数组限制在 `["main"]`，只授予 `core:default`、`core:event:default`、`opener:default` 三项能力。
3. **浏览器端约束**：`tauri.conf.json` 中的 `app.security.csp` 用 `default-src 'self'` + 白名单子指令关闭一切非必要外发。

这三层共同构成“前端只能看到被显式放行的通道”，任何未在白名单中的能力对前端渲染进程默认不可见。此外，`build.rs` 在编译期把模组中文名数据库的 ECDSA 公钥与 URL 表编译进二进制，使运行期无需从远端信任加载校验素材，进一步强化了下载链路的安全性。

**节内引用来源**
- [Cargo.toml:1-38](file://src-tauri/Cargo.toml#L1-L38)
- [default.json:1-7](file://src-tauri/capabilities/default.json#L1-L7)
- [tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)

## 架构总览
下图展示了从前端调用到最终落盘的完整路径，标注了每一步的安全边界。

```mermaid
sequenceDiagram
    participant UI as "前端页面<br/>index.html / src/"
    participant Tauri as "Tauri IPC 层<br/>tauri::Builder"
    participant Cmd as "Rust 命令<br/>#[tauri::command]"
    participant Sec as "安全层<br/>dpapi_encrypt/decrypt"
    participant ModDB as "模组中文名数据库<br/>moddb.rs"
    participant FS as "本地磁盘<br/>data_dir/settings.json"
    participant Sys as "系统能力<br/>Windows DPAPI / opener"

    UI->>Tauri: 调用 tauri invoke(...)
    Tauri->>Cmd: 校验已注册的能力 → 分发命令
    Cmd->>FS: 读写 settings.json（JSON）
    Cmd->>Sec: 写入/读取敏感字段时调用 DPAPI
    Sec->>Sys: CryptProtectData / CryptUnprotectData
    Sys-->>Sec: 返回受系统用户上下文保护的密文
    Sec-->>FS: 以密文回写
    Cmd->>ModDB: 查询模组中文索引与签名材料
    ModDB-->>Cmd: 脱敏结果（不含 key）
    Cmd-->>Tauri: 序列化后的视图对象（不含明文）
    Tauri-->>UI: 响应
```

**图示来源**
- [lib.rs:506-572](file://src-tauri/src/lib.rs#L506-L572)
- [lib.rs:659-675](file://src-tauri/src/lib.rs#L659-L675)
- [auth.rs:264-286](file://src-tauri/src/auth.rs#L264-L286)
- [ai.rs:681-697](file://src-tauri/src/ai.rs#L681-L697)

## 详细组件分析

### 1. Capabilities 白名单机制
`capabilities/default.json` 是当前工程的“权限总表”，其字段含义如下：

| 字段 | 值 | 作用说明 |
| --- | --- | --- |
| `$schema` | `../gen/schemas/desktop-schema.json` | 指向构建期生成的 schema，用于 IDE 校验与格式检查；修改该值不会改变实际能力。 |
| `identifier` | `"default"` | 能力标识名，供窗口声明引用（Tauri 2 下默认即 `default`）。 |
| `description` | `"Default capability for the main window."` | 人类可读注释，说明该能力面向主窗口。 |
| `windows` | `["main"]` | **关键约束**：把能力严格限定在名为 `main` 的窗口上。新增的其他窗口若需同等待遇，必须在额外窗口定义里显式关联对应 capability。 |
| `permissions` | `["core:default", "core:event:default", "opener:default"]` | 仅放行三类底层能力，详见下表。 |

三项开放能力的覆盖范围：

- **`core:default`**：提供 Tauri 核心 API 的最小集合（如窗口创建/销毁、生命周期、菜单、托盘等基础能力）。它不直接打开文件系统任意路径，也不允许执行系统命令。
- **`core:event:default`**：暴露事件总线（`emit` / `listen`），用于 Rust 向 JS 推送日志或状态（例如 AI 服务就绪、启动器信息变化）。事件本身无文件访问权。
- **`opener:default`**：启用 Tauri Plugin Opener，允许通过默认系统浏览器打开外部 URI，这是“下载链接 / 帮助文档 / 更新入口”这类场景的基础。

为什么新增权限要改这里而不是 `tauri.conf.json`？因为 Tauri 2 采用“先声明后校验”的能力模型：前端能否调用某个命令、能否使用某个模块，完全由 capability permissions 决定。`tauri.conf.json` 只描述应用元信息、窗口与 CSP。如果只加配置不加 capability，编译能过但运行时报“权限未授予”；反之如果把不需要的能力放进 `tauri.conf.json` 也不会生效——两者职责不同，必须保持同一份能力清单在 `capabilities/` 目录下作为唯一事实源。

**节内引用来源**
- [default.json:1-7](file://src-tauri/capabilities/default.json#L1-L7)
- [tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)

### 2. Security Policy 与 CSP
`tauri.conf.json` 中 `app.security.csp` 的值为：

`default-src 'self'; img-src 'self' data: https:; media-src 'self' blob: data:; style-src 'self' 'unsafe-inline'; script-src 'self'`

逐条释义与安全意义：

- **`default-src 'self'`**：所有未单独命中的资源类型统一禁止从自身之外加载，形成默认拒审基线。
- **`img-src 'self' data: https:`**：仅允许本地图片与 `data:` 内联图、HTTPS 远程图片。HTTP 远程图片被拒绝，避免中间人劫持。
- **`media-src 'self' blob: data:`**：仅允许本地媒体、`blob:` 与 `data:`，不允许外站音视频直链，防止被注入外部资源流。
- **`style-src 'self' 'unsafe-inline'`**：样式仅加载同源，保留 `'unsafe-inline'` 是因为前端构建产物的 CSS 以 `<style>` 标签内联形式嵌入（Tailwind/Vite 的 inline CSS），若禁用会破坏 UI；同时应避免在业务代码中使用 `@import url(...)` 拉取远端样式。
- **`script-src 'self'`**：**只允许同源脚本**。这意味着任何第三方 `<script src="...">` 都会被 CSP 拒绝，从而阻止外部脚本注入与 XSS 传播链。这是阻止“通过远程 HTML 内容执行任意代码”的最强防线。

与 Tauri 2 的关系：CSP 作用于 WebView2 的加载期，与 Tauri 的 capability 是互补而非替代。CSP 管“浏览器能加载什么”，capability 管“JS 能调用什么”。`trusting-https` 属于 Tauri 的网络 TLS 校验选项，它与 CSP 互不影响：即使 `trusting-https` 宽松，CSP 仍会拦截非白名单脚本；反之即使 HTTPS 校验宽松，也只会放宽网络证书信任，不放宽 CSP。因此不要把“网络安全问题”错误地归因于 CSP，也不要通过放宽 CSP 来绕过网络层面的风险。

此外，`plugins.opener: {}` 表示 Opener 插件已启用，但前端是否可调用仍然受 `opener:default` 能力控制。

**节内引用来源**
- [tauri.conf.json:22-26](file://src-tauri/tauri.conf.json#L22-L26)
- [tauri.conf.json:44-48](file://src-tauri/tauri.conf.json#L44-L48)

### 3. 自定义协议与 URL 访问
`Cargo.toml` 中定义了特性：

- `default = ["custom-protocol"]`
- `custom-protocol = ["tauri/custom-protocol"]`

这开启了 Tauri 的 `tauri/custom-protocol` 能力，使 Tauri 可以为打包的应用程序挂载一个自定义 URI 方案，用于**本地静态资源加载**（即 `dist` 下由前端路由驱动的资源，而不走文件系统直读）。在开发模式下，`tauri.conf.json` 的 `build.devUrl` 指定 `http://localhost:1420`，此时 WebView2 从本地 HTTP 服务器加载资源。

安全影响与建议：

- 生产环境应将 `devUrl` 关闭（不使用本地 dev server），避免安装包里仍携带开发监听地址，降低被意外重定向到本地服务的攻击面。
- 自定义协议仅在应用绑定的窗口内有效，配合 `capabilities/windows: ["main"]` 的限制，不会因为多窗口而意外扩大载荷面。
- 对外部 URIs（如下载链接）应始终通过 `opener` 能力交由默认浏览器处理，不要直接用 WebView 加载用户输入拼接出的 URL，以免被利用进行 SSRF 或钓鱼。

**节内引用来源**
- [Cargo.toml:29-38](file://src-tauri/Cargo.toml#L29-L38)
- [tauri.conf.json:5-11](file://src-tauri/tauri.conf.json#L5-L11)
- [tauri.conf.json:22-26](file://src-tauri/tauri.conf.json#L22-L26)

### 4. 敏感数据落盘边界
Aurora Launcher 的敏感数据分两类，全部在 Rust 侧完成加解密：

**（一）账户刷新令牌与 Secret**
- `auth.rs` 中的 `refresh_token_enc` 字段保存经 DPAPI 加密的刷新令牌，且对外暴露的是脱敏后的 `AccountView`（不含任何 secret 字段），前端拿不到明文。
- `encrypt_secret` / `decrypt_secret` 封装了对 `dpapi_encrypt` / `dpapi_decrypt` 的调用，后者通过 FFI 直接调用 Windows 的 `CryptProtectData` / `CryptUnprotectData`，密钥派生由操作系统基于当前登录用户上下文完成。
- 解密仅在 Rust 内部发生（如发起 Xbox/XSTS 认证、刷新令牌时），返回值绝不进入 JSON 响应。

**（二）CurseForge Key 与 AI Key**
- `set_curseforge_key` 在 Windows 下对传入 Key 做 DPAPI 加密后再写入 `curseforge.key`；`clear_curseforge_key` 支持删除该文件。
- `ai.rs` 中的 `save_settings` 在用户提交新 key 时同样调用 `auth::protect` 加密后落盘；`AiSettingsView` 只暴露 `key_set: bool` 标志位，不输出 key 本体。
- `ai.rs` 在真正发起 LLM 请求前才解密一次，且遵循“只在内存使用、不落盘、不打印”的原则（源码注释明确拒绝写入日志）。

需要强调的安全边界：**DPAPI 的保护依赖 Windows 用户的登录会话与 TPM/CredMgr。** 一旦恶意程序以同一用户身份运行，就能解密这些密文——它防范的是“跨账号窃取”和“离线泄露”，不是防御宿主机上的提权或同机进程。因此不要在日志、调试输出、崩溃上报中包含任何 key、token 或 refresh_token 片段；也不要把这些字段放入 `settings.json` 的明文段（`settings.json` 本身不包含 DPAPI 密文外的 secret）。

```mermaid
flowchart TD
    Start(["前端写入 Key"]) --> Trim["trim 去空白"]
    Trim --> Empty{"是否为空?"}
    Empty -->|否| Protect["auth::protect<br/>dpapi_encrypt"]
    Protect --> Write["write_settings<br/>写入 settings.json"]
    Empty -->|是| Noop["跳过加密写入"]
    Write --> Done(["完成"])
    Noop --> Done

    Use(["AI 调用 / 登录流程"]) --> Read["read_settings"]
    Read --> Unprotect["auth::unprotect<br/>dpapi_decrypt"]
    Unprotect --> InMemory["仅在内存使用<br/>不入日志 / 不回传前端"]
    InMemory --> End(["结束"])
```

**图示来源**
- [auth.rs:264-286](file://src-tauri/src/auth.rs#L264-L286)
- [lib.rs:506-572](file://src-tauri/src/lib.rs#L506-L572)
- [lib.rs:659-675](file://src-tauri/src/lib.rs#L659-L675)
- [ai.rs:681-697](file://src-tauri/src/ai.rs#L681-L697)

**节内引用来源**
- [auth.rs:1-30](file://src-tauri/src/auth.rs#L1-L30)
- [auth.rs:264-286](file://src-tauri/src/auth.rs#L264-L286)
- [lib.rs:506-572](file://src-tauri/src/lib.rs#L506-L572)
- [lib.rs:659-675](file://src-tauri/src/lib.rs#L659-L675)
- [ai.rs:681-697](file://src-tauri/src/ai.rs#L681-L697)

### 5. 审查与合规
**Windows 代码签名**
- `scripts/sign-windows.ps1` 使用 `signtool.exe`（来自 Windows SDK）对安装包进行 SHA-256 时间戳签名，支持 PFX 凭据或证书指纹两种模式，并通过 `/pa` 进行公开信任链验证；自签名证书在未导入根证书的机器上验证失败属预期行为，脚本仅告警不阻断流水线。
- `scripts/trust-codesign-cert.ps1` 要求管理员权限，将证书的公钥导入 `LocalMachine\Root` 与 `LocalMachine\TrustedPublisher` 存储，可用于在 CI Runner 或测试机上让自签名包被视为可信发布者。
- `.github/workflows/build-windows.yml` 在发布阶段以可选方式读取 `WINDOWS_CERT_PFX_BASE64` 与 `WINDOWS_CERT_PASSWORD` 进行签名，未配置则跳过，确保未签名制品也能产出（便于内部验证），但公开发布务必启用。

**Mojang MCE 应用审核**
- `docs/mce-review-application.md` 说明了 Aurora 自有 Azure 公共客户端 `Client ID` 已通过 Mojang Enforcement 白名单审核；文档还明确了**不能复用他人 Client ID**、申请时的应用类型/平台/权限配置要点，以及 `login_with_xbox` 返回 `Invalid app registration` 的典型原因。
- 合规约束直接作用于安全边界：Mojang 的审批绑定具体 `AppID`，意味着“应用身份 — Client ID — 站点/隐私页”是一体三要素。更换 AppID 必须重新走审核，不能在发行版中硬编码未过审的 ID 或冒充他人的应用。

```mermaid
flowchart LR
    A["Azure 应用注册<br/>Web 平台 / 公共客户端流"] --> B["Mojang 应用审核<br/>白名单审批"]
    B --> C["AURORA_MS_CLIENT_ID<br/>设置页 / 环境变量 / 构建注入"]
    C --> D["登录流程<br/>device code → Xbox → XSTS"]
    D --> E{"login_with_xbox / profile"}
    E -->|审批通过| G["成功获取 Minecraft Token"]
    E -->|未通过 / 403| H["提示：应用未获 Mojang 批准"]
```

**图示来源**
- [mce-review-application.md:1-108](file://docs/mce-review-application.md#L1-L108)
- [auth.rs:122-140](file://src-tauri/src/auth.rs#L122-L140)

**节内引用来源**
- [sign-windows.ps1:1-56](file://scripts/sign-windows.ps1#L1-L56)
- [trust-codesign-cert.ps1:1-49](file://scripts/trust-codesign-cert.ps1#L1-L49)
- [build-windows.yml:78-106](file://.github/workflows/build-windows.yml#L78-L106)
- [mce-review-application.md:1-108](file://docs/mce-review-application.md#L1-L108)

### 6. 排障指南
**“权限拒绝”类错误的典型表现**
- 前端调用某项能力时抛出未明确原因的 `denied` 错误（例如尝试调用未授权的 opener 命令，或在非 `main` 窗口中使用该 capability）。
- 常见原因是：`permissions` 未包含所需条目，或 `windows` 数组未包含目标窗口名。

**如何通过 `tauri::Manager` 查看当前生效的 capability**
- 在 Rust 侧可通过 `app.handle().config()` 拿到当前应用的 `AppConfig`，其中包含 `security`（含 `csp` 字符串）等字段；结合 `capabilities` 相关 API 可打印当前绑定到各窗口的 capability identifier，用于定位“为什么这条能力没有生效”。
- 注意 `tauri.conf.json` 与 `capabilities/*.json` 是两套独立配置：前者只负责声明，后者才是权限判定依据。排查时应先确认 `windows` 字段是否正确指向目标窗口名。

**多窗口场景下为额外窗口追加独立 capabilities 的做法**
- 在 `capabilities/` 目录下新增一个文件（如 `extra.json`），为其分配新的 `identifier`（例如 `"extra-window-capability"`），并在 `windows` 数组中列出需要该能力的窗口名。
- 同时在 `tauri.conf.json` 的 `app.windows` 中对每个窗口声明其对应的 `capabilities` 字段，指向上述 `identifier`。
- 如果两个窗口需要不同的权限集合（例如辅助窗口只需事件监听、不需 opener），应拆分成多个 capability，避免为了单点需求把全部能力放开。

**节内引用来源**
- [default.json:1-7](file://src-tauri/capabilities/default.json#L1-L7)
- [tauri.conf.json:13-21](file://src-tauri/tauri.conf.json#L13-L21)

## 依赖关系分析
下面这张依赖图展示了安全相关组件之间的耦合关系：

```mermaid
graph LR
    CAP["capabilities/default.json<br/>identifier + windows + permissions"] --> CORE["tauri 运行时"]
    CONF["tauri.conf.json<br/>windows / csp / plugins"] --> CORE
    CORE --> FRONT["前端渲染进程"]
    CORE --> CMD["Rust #[tauri::command]"]
    CMD --> AUTH["auth.rs<br/>refresh_token_enc"]
    CMD --> AI["ai.rs<br/>ai_key"]
    CMD --> MODDB["moddb.rs<br/>模组中文名索引 / 签名校验"]
    BUILD["build.rs"] --> MODDB
    AUTH --> DPAPI["Windows DPAPI"]
    AI --> DPAPI
    CMD --> OPENER["tauri-plugin-opener"]
```

**图示来源**
- [default.json:1-7](file://src-tauri/capabilities/default.json#L1-L7)
- [tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)
- [auth.rs:1-30](file://src-tauri/src/auth.rs#L1-L30)
- [ai.rs:1-20](file://src-tauri/src/ai.rs#L1-L20)

从耦合角度看，Rust 后端是唯一接触系统 DPAPI 与原生 DLL 的地方，前端仅与已注册的 `#[tauri::command]` 交互，从而把“系统级权限”收敛到单一职责模块，符合最小权限原则。

**节内引用来源**
- [Cargo.toml:15-28](file://src-tauri/Cargo.toml#L15-L28)
- [lib.rs:4490-4597](file://src-tauri/src/lib.rs#L4490-L4597)

## 性能注意事项
本节为通用指导，不针对特定文件：

- **CSP 与静态资源加载**：`default-src 'self'` 会导致首次冷启动时无法动态加载远端脚本或字体。如需新增可信资源域名，优先改为更精确的子指令（如 `font-src`），而不是放宽 `default-src`。
- **DPAPI 调用开销**：每次 `dpapi_encrypt` / `dpapi_decrypt` 都会触发一次 CryptoAPI 调用，应在批量写入场景中进行缓存（例如整个设置对象写入前只加密一次）。
- **`unsafe-inline` 的使用**：`style-src 'unsafe-inline'` 在安全意义上弱于严格的哈希/nonce，应定期审查内联 CSS 来源，确保来自构建产物的稳定哈希集，必要时迁移到 CSP Hash 报告模式。
- **CI 签名链路**：`sign-windows.ps1` 的 `signtool verify /pa` 在非受信机器上总是返回非零码，因此脚本只做警告不做阻断，避免误报造成假失败。

## 故障排查指南
按问题类型整理常见症状、定位方法与安全建议：

| 现象 | 可能原因 | 处理方式 |
| --- | --- | --- |
| 前端报错“权限被拒绝” | 未在当前 capability 的 `permissions` 中加入相应条目，或目标窗口不在 `windows` 列表 | 修改 `capabilities/default.json`，不要只改 `tauri.conf.json` |
| 点击外部链接无反应 | Opener 插件未启用或未授权 | 确认 `tauri.conf.json` 中 `plugins.opener: {}` 且 `permissions` 含 `opener:default` |
| 资源 404 或 CSP 拒绝 | CSP 未放行对应域名/协议 | 在 `app.security.csp` 中新增精确子指令，保留 `default-src 'self'` 基线 |
| DPAPI 解密失败 | 密文由其他用户上下文创建、或 Windows 凭据不可用 | 删除 `curseforge.key` 后重新设置 Key；确认以相同用户运行 |
| `login_with_xbox` 返回 `Invalid app registration` | Client ID 未通过 Mojang 审核或与应用不一致 | 参考 `docs/mce-review-application.md` 重新提交审核 |
| 安装后提示“不受信任的安装商” | 安装包未签名或证书未导入受信发布者 | 使用 `scripts/trust-codesign-cert.ps1` 导入证书，并用 `scripts/sign-windows.ps1` 重签 |
| 日志中出现 key/token 片段 | 上游模块直接打印敏感对象 | 审计所有 `println!` / `emit` 负载，改用脱敏占位 |

补充建议：在多窗口环境中，为每个窗口建立独立的 capability 条目，并在 `tauri.conf.json` 的窗口配置里显式关联，避免“主窗口需要什么就全量放行”的习惯性做法。

**节内引用来源**
- [default.json:1-7](file://src-tauri/capabilities/default.json#L1-L7)
- [tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)
- [mce-review-application.md:88-108](file://docs/mce-review-application.md#L88-L108)

## 结论
Aurora Launcher 在 Tauri 2 下采用了“三层最小权限”设计：编译期 `Cargo.toml` 只开启必要的 `custom-protocol`；运行时 `capabilities/default.json` 以 `identifier` + `windows: ["main"]` 精确划定能力边界，仅授予 `core:default`、`core:event:default`、`opener:default`；浏览器层则通过严格的 CSP 阻止外部脚本注入。与此同时，所有敏感数据（刷新令牌、Secret、CurseForge Key、AI Key）均在 Rust 侧通过 Windows DPAPI 加密落盘，前端只能收到脱敏视图或布尔标记。除此之外，Tauri 后端承担凭据处理与安全边界职责，`build.rs` 在编译期把模组中文名数据库的 ECDSA 公钥与 URL 表注入二进制，进一步收敛信任锚。再加上 Windows 代码签名与 Mojang MCE 应用审查的外部约束，整体形成了一个从“编译期 → 运行时 → 浏览器 → 系统凭据 → 分发渠道”的全链路安全边界。未来新增功能时，应始终遵循同一原则：先在 `capabilities/` 中声明必要能力，再考虑配置项，最后才评估是否放宽 CSP，绝不反过来操作。