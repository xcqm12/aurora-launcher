# 在线更新机制（含版本比较、Release 发现、SHA256、安装流程、内置日志解析）

<cite>
**本文档引用的文件**
- [update.rs](file://src-tauri/src/update.rs)
- [changelog.rs](file://src-tauri/src/changelog.rs)
- [lib.rs](file://src-tauri/src/lib.rs)
- [main.rs](file://src-tauri/src/main.rs)
- [build.rs](file://src-tauri/build.rs)
- [Cargo.toml](file://src-tauri/Cargo.toml)
- [tauri.conf.json](file://src-tauri/tauri.conf.json)
- [api.ts](file://src/api.ts)
- [App.tsx](file://src/App.tsx)
- [index.html](file://server/distribution-site/index.html)
- [RELEASE_NOTES.md](file://RELEASE_NOTES.md)
</cite>

## 目录

1. [概述](#概述)
2. [项目结构与模块划分](#项目结构与模块划分)
3. [核心组件与数据结构](#核心组件与数据结构)
4. [系统架构总览](#系统架构总览)
5. [详细实现分析](#详细实现分析)
6. [依赖关系分析](#依赖关系分析)
7. [性能与可靠性特性](#性能与可靠性特性)
8. [错误处理与故障排查](#错误处理与故障排查)
9. [完整调用链示例](#完整调用链示例)
10. [结论](#结论)

## 概述

Aurora 启动器的在线更新机制由 Rust/Tauri 后端与前端 React 界面共同实现，覆盖“检查新版本 → 拉取版本差异 → 下载安装包 → 校验 SHA256 → 执行安装 → 展示内置更新日志”的完整闭环。该机制的核心设计目标是把用户从“手动去文件夹找 exe 双击替换”的操作方式，升级为一次点击即可完成的自动更新。

整体工作流可分为五个阶段：入口触发、版本发现与比较、资产筛选、下载校验、安装执行。其中：

- **版本比较**：不使用普通字符串比较，而是把版本号按 `.` 切分成数字段后逐位比较，缺失段补 0，从而兼容 `v0.7.3`、`0.7.3`、`0.7.1.9` 等多种写法，并正确判断 `0.7.2 > 0.7.1.9`、`0.7.1.9 > 0.7.1.8`。
- **Release 发现**：固定请求 GitHub Releases API 的 `/releases/latest`，安全地抽取 `tag_name`、`html_url`、`body`、`assets` 等字段；资产列表会按发行变体过滤——国内受限版对应 `cn-restricted`，标准版对应 `standard`。
- **SHA256 校验**：先下载 Release 中的 `SHA256SUMS.txt` 文本，再用首个空格分割行并校验哈希长度为 64 且全部为十六进制字符，随后在下载过程中对每个数据块增量计算 SHA256，最终与预期值比对。
- **安装流程**：通过 `validate_update_installer` 严格限定安装包必须位于更新目录内、必须是 `.exe`、文件名需包含 `setup`（用于区分 NSIS 安装版与便携版），再以 `/S /R` 参数静默启动安装器；主进程在 800ms 后主动退出以释放被占用的二进制文件，由安装器就地覆盖旧版本并重启。
- **内置更新日志解析**：`RELEASE_NOTES.md` 在编译期被 `include_str!` 直接嵌入二进制，运行时由 `changelog.rs` 解析为结构化条目，最多保留最近 8 个版本，并通过 Tauri Command 暴露给前端。

分发侧还提供与 Release 同步的独立入口：`server/distribution-site/index.html` 是构建产物中发布的 Windows 优先下载页，其 JSON-LD 中的 `downloadUrl`、`softwareVersion`、页面正文展示的当前版本与校验命令均指向最新版本。

本机制只针对 Windows 发布形态进行验证，因为安装器调用使用 Windows 特有的进程标志常量；但版本比较、Release 发现和 SHA256 校验逻辑本身不依赖平台。

## 项目结构与模块划分

在线更新逻辑主要分布在以下位置，职责边界清晰：

| 职责 | 文件 | 说明 |
|---|---|---|
| 更新命令集合 | `src-tauri/src/update.rs` | 检查更新、下载更新、打开更新目录、应用更新 |
| 内置更新日志解析 | `src-tauri/src/changelog.rs` | 解析 `RELEASE_NOTES.md` 并生成结构化更新条目 |
| HTTP 客户端与 GitHub 请求封装 | `src-tauri/src/lib.rs` | `http_client`、`http_client_long`、`github_api_request`、`region_lock_enabled` |
| Tauri 能力注册与命令路由 | `src-tauri/src/lib.rs` | 把 update 与 changelog 命令挂载到 Tauri |
| 前端 API 调用封装 | `src/api.ts` | 定义 UpdateCheck / UpdateAsset / Changelog 等类型，并调用 Tauri 命令 |
| 更新界面与交互状态 | `src/App.tsx` | “设置 → 关于”中触发检查更新、订阅进度事件、展示结果 |
| 构建版本与打包配置 | `src-tauri/tauri.conf.json` | 产品名、包版本号、NSIS / MSI 打包目标 |
| 构建期注入与监听 | `src-tauri/build.rs`、`src-tauri/Cargo.toml` | `CARGO_PKG_VERSION` 注入、构建产物依赖声明 |
| 分发站点下载索引页 | `server/distribution-site/index.html` | JSON-LD 软件版本与 downloadUrl、下载分块链接、校验指引 |

```mermaid
graph TB
    UI["前端 App.tsx<br/>设置 → 关于"] --> API["前端 api.ts<br/>invoke 调用"]
    API --> TauriLib["Tauri lib.rs<br/>命令路由"]
    TauriLib --> Check["update.rs<br/>check_for_update"]
    TauriLib --> Download["update.rs<br/>download_update"]
    TauriLib --> Apply["update.rs<br/>apply_update"]
    TauriLib --> OpenDir["update.rs<br/>open_update_folder"]
    TauriLib --> ChangeLog["changelog.rs<br/>app_changelog"]
    Check --> Net["lib.rs<br/>github_api_request"]
    Download --> NetLong["lib.rs<br/>http_client_long"]
    Check --> GitHub["GitHub Release API<br/>releases/latest + assets"]
    Download --> UpdatesDir["数据目录 updates/"]
    Apply --> Installer["Windows 安装包<br/>NSIS / MSI"]
    ChangeLog --> Notes["RELEASE_NOTES.md<br/>编译期内嵌"]
    Index["分发站点索引页<br/>server/distribution-site/index.html"] -.->|"downloadUrl / softwareVersion"| Release
```

**图示来源**
- [update.rs:107-200](file://src-tauri/src/update.rs#L107-L200)
- [update.rs:201-625](file://src-tauri/src/update.rs#L201-L625)
- [changelog.rs:110-135](file://src-tauri/src/changelog.rs#L110-L135)
- [lib.rs:346-390](file://src-tauri/src/lib.rs#L346-L390)
- [api.ts:357-366](file://src/api.ts#L357-L366)
- [App.tsx:3595-3609](file://src/App.tsx#L3595-L3609)

**章节来源**
- [update.rs:1-200](file://src-tauri/src/update.rs#L1-L200)
- [changelog.rs:1-181](file://src-tauri/src/changelog.rs#L1-L181)
- [lib.rs:346-390](file://src-tauri/src/lib.rs#L346-L390)
- [index.html:22-34](file://server/distribution-site/index.html#L22-L34)

## 核心组件与数据结构

更新链路对外暴露四类序列化数据结构，构成前后端之间的稳定契约：

| 结构 | 位置 | 字段 | 语义 |
|---|---|---|---|
| `UpdateAsset` | `update.rs` | `name`、`url`、`size`、`sha256` | 单个待下载资产，`sha256` 可选，来自 `SHA256SUMS.txt` |
| `UpdateCheck` | `update.rs` | `current`、`latest`、`update_available`、`release_url`、`notes`、`assets` | 一次更新检查的完整响应 |
| `UpdateDownload` | `update.rs` | `path`、`sha256`、`size` | 下载完成后的本地路径、实际摘要与字节数 |
| `UpdateProgress` | `update.rs` | `filename`、`downloaded`、`total` | 流式推送的下载进度 |
| `ChangelogEntry` | `changelog.rs` | `version`、`current`、`history`、`items` | 单个版本的更新条目 |
| `Changelog` | `changelog.rs` | `version`、`entries` | 一次查询结果，`version` 为包版本号 |

此外还有三个辅助导出函数：`build_version()` 决定参与比较的版本号，`parse_version()` 把字符串拆成数字段，`version_newer()` 执行逐段比较。

```mermaid
classDiagram
    class UpdateAsset {
        +string name
        +string url
        +uint64 size
        +string sha256
    }
    class UpdateCheck {
        +string current
        +string latest
        +bool update_available
        +string release_url
        +string notes
        +UpdateAsset[] assets
    }
    class UpdateDownload {
        +string path
        +string sha256
        +uint64 size
    }
    class UpdateProgress {
        +string filename
        +uint64 downloaded
        +uint64 total
    }
    class Changelog {
        +string version
        +ChangelogEntry[] entries
    }
    class ChangelogEntry {
        +string version
        +bool current
        +bool history
        +string[] items
    }
    UpdateCheck "1" o-- "*" UpdateAsset : "列出可下载资产"
    Changelog "1" o-- "*" ChangelogEntry : "最多保留 8 条"
```

**图示来源**
- [update.rs:21-52](file://src-tauri/src/update.rs#L21-L52)
- [changelog.rs:15-35](file://src-tauri/src/changelog.rs#L15-L35)

**章节来源**
- [update.rs:21-52](file://src-tauri/src/update.rs#L21-L52)
- [changelog.rs:15-35](file://src-tauri/src/changelog.rs#L15-L35)

## 系统架构总览

更新流程跨越前端、Tauri IPC、外部 HTTP 服务和本地磁盘四类参与者，可分为五个阶段：入口触发、版本比较、资产筛选、下载校验、安装执行。

```mermaid
flowchart TD
    Start(["用户在“设置→关于”点击检查更新"]) --> Check["调用 check_for_update"]
    Check --> Release["请求 GitHub Release 最新发布"]
    Release --> ParseTags["提取 tag_name、html_url、body、assets"]
    ParseTags --> Compare["四段版本号全量比较"]
    Compare --> HasUpdate{"有更新？"}
    HasUpdate -- "否" --> ShowCurrent["显示已是最新"]
    HasUpdate -- "是" --> FilterAssets["按发行变体筛选资产"]
    FilterAssets --> LoadSums["下载 SHA256SUMS.txt 并匹配哈希"]
    LoadSums --> ReturnCheck["返回 UpdateCheck 到前端"]
    ReturnCheck --> UserConfirm["用户确认下载或安装"]
    UserConfirm --> Download["download_update"]
    Download --> ValidateUrl["校验下载地址与文件名"]
    ValidateUrl --> WritePart["写入 updates/*.part 并流式计算 SHA256"]
    WritePart --> Verify{"SHA256 与预期一致？"}
    Verify -- "否" --> Cleanup["删除 part 与目标文件"]
    Cleanup --> FailReturn["返回校验失败"]
    Verify -- "是" --> Rename["重命名为正式安装包"]
    Rename --> Progress["前端展示下载进度"]
    UserConfirm -- "选择安装" --> Apply["apply_update"]
    Apply --> ValidateInstaller["校验更新目录与 setup 文件名"]
    ValidateInstaller --> Spawn["/S /R 静默运行安装包"]
    Spawn --> ExitSelf["主进程 800ms 后主动退出"]
    ExitSelf --> Done(["安装器覆盖旧版本并自动重启"])
```

**图示来源**
- [update.rs:107-200](file://src-tauri/src/update.rs#L107-L200)
- [update.rs:201-315](file://src-tauri/src/update.rs#L201-L315)
- [update.rs:316-465](file://src-tauri/src/update.rs#L316-L465)
- [update.rs:466-560](file://src-tauri/src/update.rs#L466-L560)

## 详细实现分析

### 1. 版本比较与 Release 发现

`check_for_update` 命令是整个更新链路的入口。它依次执行以下步骤：

1. 用 `http_client(&app)` 取得共享网络客户端；
2. 请求 `https://api.github.com/repos/xcqm12/aurora-launcher/releases/latest`；
3. 如果 HTTP 失败则直接返回错误；
4. 将响应体解析为 JSON；
5. 取出 `tag_name`，空值时报错“Release 响应缺少 tag_name”；
6. 通过 `build_version()` 得到当前版本；
7. 取出 `html_url` 作为发布页地址；
8. 截取 `body` 的前 1500 个字符作为更新说明；
9. 根据 `region_lock_enabled()` 决定筛选标准：国内受限版筛选含 `cn-restricted` 的资产，否则筛选 `standard`；
10. 遍历 `assets`，先收集 `SHA256SUMS.txt` 的下载地址并单独拉取，再保留同变体的安装包资产；
11. 为每个资产从 `SHA256SUMS.txt` 查找对应行并提取 64 位十六进制哈希；
12. 调用 `version_newer(&latest, &current)` 判断是否有新版本；
13. 返回 `UpdateCheck`。

构建期版本号由 `build_version()` 决定：优先使用 `option_env!("AURORA_BUILD_VERSION")`（去除首字符 `v`，为空时丢弃），未注入时回落 `CARGO_PKG_VERSION`。这一设计保证 CI 打 tag 时用 tag 全量版本参与比较，避免大版本号不变而小版本递增时被判定为“已是最新”。

版本号解析 `parse_version()` 对非数字片段容错为 `0`，因此 `v0.7.3`、`0.7.3`、`0.7` 都能被正确切分。`version_newer()` 采用“逐段比较、左对齐补零”的策略：只要任一段不同即分出大小，完全相等返回假。由此 `0.7.2 > 0.7.1.9`、`0.7.1.9 > 0.7.1.8` 都能正确得出新更结论。

```mermaid
flowchart TD
    Start(["build_version"]) --> CheckEnv{"AURORA_BUILD_VERSION<br/>是否已注入？"}
    CheckEnv -- "是" --> TrimV["去除首尾空白并去掉开头 v"]
    CheckEnv -- "否" --> Fallback["回退 CARGO_PKG_VERSION"]
    TrimV --> Result(["返回构建版本"])
    Fallback --> Result
```

**图示来源**
- [update.rs:55-75](file://src-tauri/src/update.rs#L55-L75)

`SHA256SUMS.txt` 被当作普通二进制资产处理：当某个资产名为 `SHA256SUMS.txt` 时记录其 `browser_download_url`，随后用独立请求加载全文；每行用首个空格切分，要求哈希长度为 64 且全部为十六进制字符，匹配成功后才写入资产。这种宽松解析方式能够容忍 Windows 上常见的 `\r\n` 与多个连续空格。

| JSON 字段 | 解析方式 | 缺失行为 |
|---|---|---|
| `tag_name` | 取字符串、去空白、去掉首字符 `v` | 为空时返回错误“Release 响应缺少 tag_name” |
| `html_url` | 取字符串 | 落空字符串 |
| `body` | 取字符串并截 1500 字符 | 落空字符串 |
| `assets` | 取数组 | 资产列为空 |
| `name` | 字符串字段 | 落空字符串 |
| `browser_download_url` | 字符串字段 | 空 URL 不参与筛选 |
| `size` | 数字字段，缺失回退 `0` | — |

**章节来源**
- [update.rs:100-196](file://src-tauri/src/update.rs#L100-L196)
- [update.rs:55-88](file://src-tauri/src/update.rs#L55-L88)

### 2. SHA256 校验与断点续传下载

`download_update` 负责安全限制、断点续传和哈希校验，是更新链路中最复杂的组件。

#### 同源镜像与 URL 白名单

`download_update` 只允许两类下载地址：

1. 官方 Release 下载链接 `https://github.com/xcqm12/aurora-launcher/releases/download/...`；
2. GitHub 的对象存储域名 `https://objects.githubusercontent.com/...`。

任意其他 URL 直接拒绝，防止将前端传入的恶意地址落盘到更新目录。

同时，文件名仅保留 ASCII 字母、数字以及 `-._`，空名或以 `.` 开头的名称也被拒绝。这样能避免相对路径穿越、隐藏文件或命令注入风险。

#### 下载目录与临时文件策略

下载目标位于应用数据目录下的 `updates/` 子目录，若不存在则创建。所有下载统一写入 `<文件名>.part`，校验通过后再重命名为正式安装包。这种“原子替换”策略可以避免半下载文件被误识别为可用安装包。

下载过程存在一个幂等保护：如果 `target` 本身已是合法的最终安装包（不是 .part 结尾），则会保留而不被清理。这是为了兼容“上次流结束但校验/改名前中断”的场景——此时可以直接对已有 part 重新计算哈希返回，无需重下。

#### 断点续传与重试策略

`download_update_file_with` 是文件式下载核心，支持 HTTP Range 断点续传：

- 如果 `target.part` 已存在且长度未超过 512 MiB 上限，则读取其长度作为 `received`，并在请求头附加 `Range: bytes={received}-`；
- 如果 part 已完整（长度等于 `size_hint` 且大于 0），则直接计算并返回该文件的 SHA256；
- 最多尝试 `UPDATE_ATTEMPTS = 5` 次；除第一次外，每次重试前有指数型延迟 `600 * attempt ms`；
- 遇到 401（Token 过期/失效）时，改用匿名请求重试同一 Range 请求；
- 遇到 416（Range 越界，远端文件变小）时，清空 `received` 并丢弃 part 从头重下；
- 服务器不支持 Range（返回 200 全量）时，丢弃 part 从头重下；
- 单文件大小超过 512 MiB 立即报错中止，避免磁盘被撑爆；
- 整个下载调用专用长超时客户端 `http_client_long(... UPDATE_DOWNLOAD_TIMEOUT_SECS=600)`，避免 45s 全局超时卡死慢速链路。

SHA256 的计算是流式的：每次收到数据块就调用 `hasher.update(&chunk)`，只在结束时 `finalize()`。续传场景下会先把已有 part 内容喂入 hasher，保证断点续传后哈希仍等价于从 0 开始下载的累计值。

#### 失败处理

- 校验不匹配时，删除 `target.part` 与目标文件，返回“更新文件 SHA256 校验失败”错误，让用户重新下载；
- 多次重试仍失败时返回聚合错误，提示已尝试次数；
- 4xx（不含 416）直接报错，不做重试。

```mermaid
sequenceDiagram
    participant UI as "更新界面"
    participant Backend as "Tauri 更新后端"
    participant GHAPI as "GitHub Release API"
    participant Mirror as "GitHub 或对象存储镜像"
    participant FS as "本地更新目录"

    UI->>Backend: 请求检查更新
    Backend->>GHAPI: 获取最新 Release 元数据
    GHAPI-->>Backend: tag_name、html_url、正文、assets
    Backend->>GHAPI: 获取 SHA256SUMS.txt
    GHAPI-->>Backend: hash 与文件名映射
    Backend->>Backend: 按变体筛选 asset 并回填 sha256
    Backend-->>UI: 当前版本、最新标签、更新项列表

    UI->>Backend: 选择 asset 并下载
    Backend->>Mirror: 带 Range 头请求部分文件
    Mirror-->>Backend: 206 或部分失败返回
    Backend->>FS: 写入 target.part 并流式计算 SHA256
    alt 下载成功
        Backend->>Backend: 用完整数据计算最终 SHA256
        Backend->>Backend: 与期望摘要对比
        alt 一致
            Backend->>FS: 重命名为 .exe
            Backend-->>UI: 返回安装包 path
        else 不一致
            Backend->>FS: 删除临时文件与已完成文件
            Backend-->>UI: 抛出 SHA256 校验失败
        end
    else 网络或服务器错误
        Backend->>Mirror: 指数退避后重试最多 5 次
        Backend-->>UI: 返回聚合错误信息
    end

    UI->>Backend: 确认后执行应用更新
    Backend->>FS: 验证安装包位于更新目录且含 setup
    Backend->>FS: 以 /S /R 参数静默启动安装包
    Backend-->>UI: 主进程随后退出
```

**图示来源**
- [update.rs:116-200](file://src-tauri/src/update.rs#L116-L200)
- [update.rs:201-470](file://src-tauri/src/update.rs#L201-L470)
- [.github/workflows/build-windows.yml:104-133](file:.github/workflows/build-windows.yml#L104-L133)

**章节来源**
- [update.rs:201-470](file://src-tauri/src/update.rs#L201-L470)
- [update.rs:201-315](file://src-tauri/src/update.rs#L201-L315)

### 3. 安装流程与安全检查

`apply_update` 是更新的最后一步，其职责是启动已下载的安装包并释放自身占用。

在启动前，`validate_update_installer` 执行三项严格校验：

1. 更新目录与目标文件都必须能被规范化解析，否则报错；
2. 目标路径必须以更新目录为前缀，防止任意文件被安装器执行；
3. 扩展名必须是 `.exe`，且文件名（转小写后）必须包含 `setup`。

第三项是区分 NSIS 安装版与便携版的关键：便携版是单文件 exe，没有安装器可调用，只能由用户手动替换。因此包含 `setup` 的判断不仅用于放行，还用来输出“便携版不支持自动更新，请退出启动器后手动替换文件”的提示。

安装器启动时使用 `Command::new(&target)` 并追加参数 `/S /R`。其中 `/S` 表示静默模式，不弹出用户界面；`/R` 让安装完成后自动重新拉起启动器。在当前平台标记为 Windows 时，还会添加 `CREATE_NO_WINDOW` 进程标志以避免弹出控制台窗口。

启动完成后，主进程在一个独立线程中睡眠 800ms 后调用 `handle.exit(0)` 主动退出。这段等待是给安装器留出接管时间——静默模式下安装器也会主动结束仍在运行的旧进程，随后覆盖 `Aurora-Launcher.exe` 及其快捷方式与注册项；数据目录（实例、账户、设置）不受影响。

```mermaid
flowchart TD
    Start(["apply_update(path)"]) --> GetDir["取得更新目录"]
    GetDir --> Canonicalize["规范化目录与目标路径"]
    Canonicalize --> Prefix{"目标路径<br/>位于更新目录内？"}
    Prefix -- "否" --> ErrNotInDir["返回“更新文件不在更新目录内”"]
    Prefix -- "是" --> IsExe{"扩展名为 exe？"}
    IsExe -- "否" --> ErrNotExe["返回“更新文件不是可执行安装包”"]
    IsExe -- "是" --> HasSetup{"文件名含 setup？"}
    HasSetup -- "否" --> ErrPortable["返回便携版不支持提示"]
    HasSetup -- "是" --> Spawn["以 /S /R 静默启动安装包"]
    Spawn --> Thread["独立线程休眠 800ms"]
    Thread --> ExitSelf["主进程 exit(0) 释放占用"]
    ExitSelf --> Done(["安装器覆盖旧版本并重启"])
```

**图示来源**
- [update.rs:466-560](file://src-tauri/src/update.rs#L466-L560)

**章节来源**
- [update.rs:466-560](file://src-tauri/src/update.rs#L466-L560)

### 4. 内置更新日志解析与展示

`changelog.rs` 的职责是把仓库根目录的 `RELEASE_NOTES.md` 在编译期内嵌进二进制，然后解析成结构化版本列表供前端“更新内容”页面展示。

#### 编译期资源注入

解析器使用标准宏 `include_str!` 把 `../../RELEASE_NOTES.md` 的内容直接编译进静态 `&'static str` 常量 `NOTES`。这样做有三个明确收益：

1. 安装后不再需要访问原仓库目录，仅依赖二进制；
2. 发布说明与版本强绑定于构建输入，修改 Markdown 后重新构建即可同步；
3. 前端看到的是经过 Rust 严格校验的结构化数据，而非自由文本。

`build.rs` 显式声明当 `AURORA_BUILD_VERSION` 与 `AURORA_REGION_LOCK` 变化时需要重编译，避免构建缓存命中旧产物时出现版本信息与在线更新不一致的问题。

#### Markdown 格式约定

解析器期望 `RELEASE_NOTES.md` 遵守以下约定：

1. 每个版本以 `# Aurora Launcher v<版本号>` 作为一级标题；
2. 标题也可使用二级形式，解析器会剥离二级前缀；
3. 标题中可包含 `(历史)` 或 `（历史）`，解析后会设置对应条目的 `history` 标志；
4. 版本号支持四段小版本，例如 `0.7.1.1`。如果包版本号为三段，则仍能通过“当前版本字符串作为前缀匹配”识别；
5. 版本号必须以数字开头，非标题行或非数字开头的文本不会被当作版本条目；
6. 顶层更新项以 `- ` 开头；
7. 缩进至少两个空格的续行视为上一行的子项，解析器将其转换为 `· ` 前缀的内联子条目；
8. 不是 `- ` 开头的非空行，会被追加到上一条目之后，避免长段落丢失；
9. 空行、无关标题、空 `- ` 行会被忽略。

```mermaid
flowchart TD
    Start(["开始解析一行"]) --> Trim["去除首尾空白"]
    Trim --> IsVersion{"是否匹配<br/>Aurora Launcher v 标题"}
    IsVersion -->|"是"| CreateEntry["创建新版本条目<br/>解析 version、history"]
    IsVersion -->|"否"| LastEntry{"是否存在最近版本"}
    LastEntry -->|"否"| NextLine["跳过该行"]
    LastEntry -->|"是"| CheckItem{"行是否以 - 开头"}
    CheckItem -->|"是"| Indent{"缩进 ≥ 2 个空格？"}
    Indent -->|"是"| AppendChild["把内容并入上一项<br/>作为 · 子项"]
    Indent -->|"否"| AddTop["添加顶层 items 项"]
    CheckItem -->|"否"| AppendContinuation["把非空行追加到最后一项"]
    AppendChild --> NextLine
    AddTop --> NextLine
    AppendContinuation --> NextLine
    CreateEntry --> NextLine
    NextLine --> End(["继续下一行"])
```

**图示来源**
- [changelog.rs:27-42](file://src-tauri/src/changelog.rs#L27-L42)
- [changelog.rs:44-91](file://src-tauri/src/changelog.rs#L44-L91)

#### 排序与截断规则

解析完成后，解析器先对 `current` 进行标记，再统一截取至最多八个版本：

- 第一个满足下列任一条件的条目会被标记为 `current`：
  - `version` 与当前包版本号精确相等；
  - `version` 以当前包版本号加 `.` 开头。
- 只标记首个匹配条目，后续相同前缀不会重复高亮。
- 最后调用截断逻辑，保证前端只渲染最近的若干版本，而不是把整个发布历史全部展开。

版本号判定上的关键细节是：小版本以四段 tag 递增（如 `0.7.1.1`），而 `package` 版本号保持三段（如 `0.7.1`）。因此当前版本判定使用“前缀匹配”，使得四段条目也能被识别为当前版本；同时由于只标记首个匹配，历史段中恰好精确相等的条目不会被重复高亮。

```mermaid
flowchart TD
    Parse(["已完成逐行解析"]) --> MarkLoop[\"遍历 entries\"]
    MarkLoop --> CheckCurrent{\"version 等于<br/>当前版本或以<br/>当前版本+点为前缀？\"}
    CheckCurrent -->|\"是且尚未标记\"| SetCurrent[\"设置 current = true<br/>并记录已标记\"]
    CheckCurrent -->|\"否则\"| Keep[\"保持 history 与原始 order\"]
    SetCurrent --> Continue[\"继续下一项\"]
    Keep --> Continue
    Continue --> Truncate{\"条目数超过上限？\"}
    Truncate -->|\"是\"| Cut[\"保留前 N 个版本\"]
    Truncate -->|\"否\"| Return[\"返回 entries\"]
    Cut --> Return
```

**图示来源**
- [changelog.rs:44-91](file://src-tauri/src/changelog.rs#L44-L91)

#### 测试保障

模块内附带单元测试，覆盖：基础多行标题与嵌套子项的解析、四段小版本标签标记为当前版本、真实 `RELEASE_NOTES.md` 中确实包含当前版本条目、非版本标题被忽略等情况。这些测试构成了格式的隐式契约，一旦发布说明格式被破坏会在构建期暴露。

**章节来源**
- [changelog.rs:1-181](file://src-tauri/src/changelog.rs#L1-L181)

## 依赖关系分析

更新模块与其他模块之间存在清晰的单向依赖：`update.rs` 依赖 `lib.rs` 提供的 HTTP 工具与区域锁判断，`changelog.rs` 不依赖任何运行时模块，仅通过 Tauri 命令桥接暴露能力。

```mermaid
graph LR
    AppTs["App.tsx"] --> ApiTs["api.ts"]
    ApiTs --> LibRs["lib.rs"]
    LibRs --> UpdateRs["update.rs"]
    LibRs --> ChangelogRs["changelog.rs"]
    UpdateRs --> LibHttp["lib.rs HTTP 工具"]
    UpdateRs --> DataDir["data_dir / updates 目录"]
    ChangelogRs --> IncludeStr["RELEASE_NOTES.md<br/>include_str!"]
    UpdateRs --> GhApi["GitHub Release API"]
    UpdateRs --> Sums["SHA256SUMS.txt"]
```

**图示来源**
- [update.rs:1-10](file://src-tauri/src/update.rs#L1-L10)
- [changelog.rs:1-11](file://src-tauri/src/changelog.rs#L1-L11)
- [lib.rs:346-390](file://src-tauri/src/lib.rs#L346-L390)

**章节来源**
- [update.rs:1-10](file://src-tauri/src/update.rs#L1-L10)
- [changelog.rs:1-11](file://src-tauri/src/changelog.rs#L1-L11)

## 性能与可靠性特性

本节汇总在线更新机制中与性能和可靠性直接相关的设计决策。

| 特性 | 实现方式 | 收益 |
|---|---|---|
| 版本号比较 | `version_newer()` 逐段比较，缺位补 0 | 兼容 `v` 前缀、三段/四段混用，避免字符串比较陷阱 |
| 构建期版本注入 | `build_version()` 优先取 `AURORA_BUILD_VERSION`，回退 `CARGO_PKG_VERSION` | CI tag 全量版本参与比较，避免大版本不变导致漏升级 |
| 变体资产过滤 | 依据 `region_lock_enabled()` 选择 `cn-restricted` 或 `standard` | 锁区版与标准版互不干扰 |
| 哈希来源 | 从 Release 的 `SHA256SUMS.txt` 动态匹配文件名 | 不硬编码哈希，随发布自动更新 |
| 哈希校验粒度 | 数据块流式更新 `Sha256`，结束后 `finalize()` | 内存占用恒定，适合大文件 |
| 下载超时 | 专用客户端 600s 超时 | 绕过 45s 全局超时，适应慢速网络 |
| 最大文件大小 | 512 MiB 安全上限 | 防止磁盘被恶意大包撑爆 |
| 断点续传 | HTTP Range + `*.part` 中间文件 | 网络中断后可恢复下载 |
| 重试退避 | 最多 5 次，延迟 `600 × attempt ms` | 缓解瞬时抖动，避免雪崩重试 |
| Token 降级 | 401 时改用匿名请求 | 提升可用性，不过度敏感 |
| 资源内嵌 | `include_str!` 把更新日志编译进二进制 | 离线可用、加载快、无需额外 I/O |
| 日志条目上限 | `MAX_VERSIONS = 8` | 控制前端渲染体积 |

值得注意的是，下载过程中的 401 处理存在一种特殊分支：当携带 token 的请求返回 401 时，代码会用匿名请求再次发起同一 Range 请求。这避免了因临时认证失效而导致的下载中断，但也意味着该分支仅在 token 已存在时才触发。

另外，`check_for_update` 中对 `body` 做 1500 字符截取，既保证了展示文案足够阅读，也避免了巨大的发布说明拖累 JSON 序列化和传输。

**章节来源**
- [update.rs:55-88](file://src-tauri/src/update.rs#L55-L88)
- [update.rs:201-470](file://src-tauri/src/update.rs#L201-L470)
- [changelog.rs:44-91](file://src-tauri/src/changelog.rs#L44-L91)

## 错误处理与故障排查

在线更新机制在各环节都有明确的错误回报，下面按错误类别整理常见问题与定位思路。

| 错误信息 | 发生位置 | 可能原因 | 排查建议 |
|---|---|---|---|
| “GitHub 返回 HTTP xxx” | `check_for_update` | 网络不通、DNS 解析失败、GitHub 限流 | 检查网络连通性与 DNS；必要时启用 IP 兜底脚本 |
| “Release 响应缺少 tag_name” | `check_for_update` | Release 元数据不完整 | 检查 GitHub Release 页面是否填写完整 |
| “更新下载地址不在官方 Release 域名内” | `download_update` | 传入非白名单 URL | 不要绕过更新流程手动拼接 URL |
| “非法的更新文件名” | `download_update` | 资产名含危险字符或以 `.` 开头 | 属于上游资产命名问题 |
| “更新文件不在更新目录内” | `validate_update_installer` | 目标路径被篡改或位于更新目录之外 | 检查是否为更新目录内产物 |
| “更新文件不是可执行安装包” | `validate_update_installer` | 文件名不包含 `setup`（便携版） | 便携版需退出启动器后手动替换 |
| “更新文件 SHA256 校验失败（期望 xxx，实际 xxx）” | `download_update` | 文件损坏或被中途替换 | 删除 `updates/` 下残留文件后重新下载 |
| “更新文件写入失败” | `download_update` | 磁盘写权限不足 | 检查更新目录写权限 |
| “无法启动更新安装包” | `apply_update` | 安装器文件损坏或被杀毒软件拦截 | 确认文件未被拦截；重新下载 |
| “无法打开目录” | `open_update_folder` | 目录不存在或权限不足 | 先执行一次下载以创建目录 |

排查顺序建议：

1. 先看“检查更新”是否能返回 `UpdateCheck`，若不行则定位到网络层；
2. 若能返回但始终提示已是最新，核对 `build_version()` 返回值与 GitHub tag 是否一致；
3. 若下载失败，查看 `updates/` 目录下是否存在残存的 `.part` 文件——它们会被下一次续传复用；
4. 若校验失败，核对 `SHA256SUMS.txt` 中的哈希与 Release 附件是否正确配对；
5. 若安装器无法启动，确认产物是否被 Windows Defender 或其他安全软件隔离；
6. 若更新内容页空白，检查 `RELEASE_NOTES.md` 是否符合 `# Aurora Launcher v` 标题约定。

**章节来源**
- [update.rs:107-196](file://src-tauri/src/update.rs#L107-L196)
- [update.rs:201-470](file://src-tauri/src/update.rs#L201-L470)
- [update.rs:466-560](file://src-tauri/src/update.rs#L466-L560)

## 完整调用链示例

以下时序图描述一次典型更新流程：从前端点击“检查更新”到最终安装完成并重启。

```mermaid
sequenceDiagram
    participant Client as "App.tsx"
    participant API as "api.ts"
    participant Tauri as "Tauri 命令路由"
    participant Update as "update.rs"
    participant Changelog as "changelog.rs"
    participant GH as "GitHub Release API"

    Client->>API: checkForUpdate()
    API->>Tauri: invoke("check_for_update")
    Tauri->>Update: check_for_update(app)
    Update->>GH: GET releases/latest
    GH-->>Update: tag_name / html_url / body / assets
    Update->>GH: GET SHA256SUMS.txt
    GH-->>Update: hash + filename
    Update->>Update: version_newer(latest, current)
    Update-->>Client: UpdateCheck

    Client->>API: download_update(name, url, size, sha256)
    API->>Tauri: invoke("download_update")
    Tauri->>Update: download_update(...)
    Update->>GH: GET with Range
    GH-->>Update: 206 Partial Content
    Update->>Update: 流式 Sha256 累计
    Update-->>Client: emit("update-progress")
    Update-->>API: UpdateDownload {path, sha256, size}

    Client->>API: apply_update(path)
    API->>Tauri: invoke("apply_update")
    Tauri->>Update: apply_update(app, path)
    Update->>Update: validate_update_installer
    Update->>Update: spawn("/S", "/R")
    Update-->>Client: Ok(())
    Note over Client,Update: 主进程 800ms 后主动退出，安装器覆盖旧版本并重启
```

**图示来源**
- [update.rs:107-200](file://src-tauri/src/update.rs#L107-L200)
- [update.rs:201-470](file://src-tauri/src/update.rs#L201-L470)
- [update.rs:466-560](file://src-tauri/src/update.rs#L466-L560)
- [changelog.rs:110-135](file://src-tauri/src/changelog.rs#L110-L135)

**章节来源**
- [update.rs:107-200](file://src-tauri/src/update.rs#L107-L200)
- [update.rs:201-470](file://src-tauri/src/update.rs#L201-L470)
- [update.rs:466-560](file://src-tauri/src/update.rs#L466-L560)

## 结论

Aurora 启动器的在线更新机制是一套前后端协同、覆盖完整生命周期的方案。它以 `update.rs` 与 `changelog.rs` 为核心，分别承担“在线增量更新”和“离线更新日志展示”两类职责，并通过 Tauri 命令与前端 React 界面稳定对接。

这套设计的几个关键优势值得强调：

1. **版本比较无歧义**：四段数字逐位比较 + 左对齐补零，彻底规避了字符串比较导致的 `0.7.10 < 0.7.2` 类陷阱，并能正确处理四段 tag 与三段包版本号的共存。
2. **资产筛选与哈希来源动态化**：根据区域锁开关自动切换 `cn-restricted` 或 `standard`，哈希则来自 Release 的 `SHA256SUMS.txt`，二者都不硬编码，减少维护成本。
3. **下载安全三重防护**：URL 白名单限制到官方域名、文件名白名单限制到安全字符、大小上限 512 MiB 阻止恶意大包；三者组合有效降低了攻击面。
4. **断点续传与幂等恢复**：`*.part` + HTTP Range + 指数退避重试，使弱网环境具备自愈能力；且已完整 part 可直接重算哈希，避免重复下载。
5. **安装安全边界严密**：路径前缀校验、扩展名与文件名双重校验，确保只有更新目录内的有效安装包才能被执行。
6. **更新日志离线可用**：`include_str!` 把发布说明直接编译进二进制，配合严格的 Markdown 格式约束与单元测试，保证解析结果稳定可靠。

对于未来演进，现有代码已经预留了清晰的扩展点：新增资产变体只需修改 `region_lock_enabled()` 分支；新增版本号比较维度只需改动 `parse_version()`；新增更新步骤可通过新的 `#[tauri::command]` 接入，无需扰动既有链路。