# Fabric / LegacyFabric 自动安装

<cite>
**本文引用的文件**
- [loaders.rs](file://src-tauri/src/loaders.rs)
- [lib.rs](file://src-tauri/src/lib.rs)
- [launch.rs](file://src-tauri/src/launch.rs)
</cite>

## 目录

1. [简介](#简介)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [关键流程分析](#关键流程分析)
6. [依赖关系分析](#依赖关系分析)
7. [典型配置示例](#典型配置示例)
8. [常见问题与解决方案](#常见问题与解决方案)
9. [性能注意事项](#性能注意事项)
10. [故障排查指南](#故障排查指南)
11. [结论](#结论)

## 简介

Fabric 与 LegacyFabric 是 Minecraft 上常用的第三方加载器。该加载器的自动安装由 Rust 侧的加载器模块驱动：先准备原版版本元数据，再下载官方安装器，最后以 Java 子进程方式执行 `client -dir ... -mcversion ... -loader ...`，由 Fabric Loader 或 LegacyFabric 生成 `<game>/versions/<id>/<id>.json` 及对应类路径库。

该文档聚焦以下目标：

- 说明 `install_inner` 中 `loader == "fabric"` 与 `loader == "legacyfabric"` 分支的命令拼装语义。
- 解释其与 Forge、NeoForge、Cleanroom 分支的差异点，特别是 Fabric/LegacyFabric 不使用 `--installClient` 的原因。
- 说明安装器如何拉取 Fabric Loader 元数据并生成本地版本 JSON，其中 mainClass 为 `net.fabricmc.loader.launch.knot.KnotClient`，以及 launch wrapper 注入的基本含义。
- 解释 Fabric/LegacyFabric 为何不走 `download_to_progressing` 所服务的 predownload 预置逻辑，但同样享受同一重试保证。
- 给出可操作的典型配置片段、常见问题及其解决方案。

[本节不直接分析具体源码行，因此不提供“章节来源”]

## 项目结构

Fabric / LegacyFabric 自动安装相关的实现集中在 `src-tauri/src/loaders.rs`，并与以下模块协作：

| 模块 | 职责 |
|---|---|
| `src-tauri/src/loaders.rs` | 提供 `LoaderInstallResult`、`LoaderProgress`、`installer_url`、`find_installed_version`、`install`、`install_inner` 等函数；负责 Fabric/LegacyFabric 安装命令拼装、安装器下载、超时执行与结果收敛。 |
| `src-tauri/src/lib.rs` | 声明应用设置、实例结构体 `Instance`、默认值与全局入口；`Instance` 中的 `minecraft_version`、`loader`、`loader_version`、`directory` 字段决定游戏目录、Minecraft 版本和最终写入的 loader version id。 |
| `src-tauri/src/launch.rs` | 提供下载源解析、候选地址转换、Java 查找、版本 JSON 模型，以及 `candidates` 函数；Fabric/LegacyFabric 的安装器下载、预置安装库下载以及缺失库补下载都会复用其下载能力。 |

```mermaid
graph TB
    Install["install<br/>按实例加锁"] --> InstallInner["install_inner<br/>Fabric 主流程"]
    InstallInner --> EnsureVanilla["ensure_vanilla<br/>确保 vanilla 版本 JSON 与本体的存在"]
    InstallInner --> InstallerUrl["installer_url<br/>选择 fabric 或 legacyfabric 元数据端点"]
    InstallerUrl --> DownloadInstaller["下载安装器<br/>download_to_progressing"]
    InstallInner --> PreloadLibraries["prefetch forge/neoforge/cleanroom 安装库"]
    InstallInner --> BuildCommand["构建 java -jar installer.jar client<br/>-dir -mcversion -loader"]
    BuildCommand --> RunInstaller["run_installer_with_timeout"]
    RunInstaller --> FindVersion["find_installed_version<br/>扫描 versions 目录"]
    FindVersion --> UpdateInstance["更新实例 loader_version<br/>与 launch_version_id"]
```

**图表来源**
- [loaders.rs:797-830](file://src-tauri/src/loaders.rs#L797-L830)
- [loaders.rs:830-1020](file://src-tauri/src/loaders.rs#L830-L1020)
- [launch.rs:1-120](file://src-tauri/src/launch.rs#L1-L120)

**章节来源**
- [loaders.rs:20-60](file://src-tauri/src/loaders.rs#L20-L60)
- [loaders.rs:797-830](file://src-tauri/src/loaders.rs#L797-L830)
- [lib.rs:40-80](file://src-tauri/src/lib.rs#L40-L80)

## 核心组件

### 加载器安装状态

| 名称 | 类型 | 作用 |
|---|---|---|
| `LoaderInstallResult` | 结构体 | 返回 `version_id`、`installer` 路径与尾部日志，供界面展示。 |
| `LoaderProgress` | 结构体 | 向 UI 广播 `stage`、`filename`、`downloaded`、`total`，用于显示当前进度。 |
| `INSTALL_IN_FLIGHT` | 静态互斥集合 | 按键名 `instance_id` 阻止同一实例并发安装。 |
| `INSTALLER_ATTEMPT_TIMEOUT` | 超时常量 | 对官方安装器子进程施加约 15 分钟超时，防止官方无超时下载器长期挂起。 |
| `find_installed_version` | 扫描函数 | 在 `<game>/versions` 中按 `fabric-loader` + 版本号模式识别刚生成的版本目录。 |

**章节来源**
- [loaders.rs:24-59](file://src-tauri/src/loaders.rs#L24-L59)
- [loaders.rs:63-68](file://src-tauri/src/loaders.rs#L63-L68)
- [loaders.rs:92-95](file://src-tauri/src/loaders.rs#L92-L95)
- [loaders.rs:630-675](file://src-tauri/src/loaders.rs#L630-L675)

### Fabric / LegacyFabric 安装流程

`install` 通过 `OnceLock<Mutex<HashSet<String>>>` 实现按实例互斥，随后把实际工作委派给 `install_inner`。`install_inner` 的核心步骤包括：

1. 快速拒绝 OptiFine、LiteLoader 等非目标加载器。
2. 校验加载器必须属于 `fabric`、`legacyfabric`、`forge`、`neoforge`、`cleanroom`。
3. 校验版本不能为空。
4. 读取实例，得到 `<实例目录>/game` 作为 `game_dir`，并保留 `minecraft_version` 作为 `-mcversion` 的实际值。
5. 调用 `ensure_vanilla` 保证原版版本 JSON 与客户端 JAR 存在。
6. 调用 `installer_url` 选择 Fabric 或 LegacyFabric 元数据端点并下载安装器。
7. 仅在 Forge 系安装器上触发预置安装库。
8. 使用 `java -jar installer.jar client -dir <game_dir> -mcversion <minecraft>` 启动安装器。
9. 等待完成，校验退出码，然后通过 `find_installed_version` 定位新增版本 ID。
10. 更新实例的 `loader_version`、`launch_version_id` 与 `state`。

```mermaid
sequenceDiagram
    participant Caller as "调用方"
    participant Lock as "INSTALL_IN_FLIGHT"
    participant Inner as "install_inner"
    participant Vanilla as "ensure_vanilla"
    participant Meta as "installer_url"
    participant Down as "download_to_progressing"
    participant Cmd as "java -jar"
    participant Scan as "find_installed_version"

    Caller->>Lock: 插入 instance_id 获取令牌
    Lock-->>Caller: 成功或已存在
    Caller->>Inner: 传入 loader 与 version
    Inner->>Inner: 校验加载器与版本
    Inner->>Vanilla: 准备原版版本 JSON 与 jar
    Vanilla-->>Inner: 准备完成
    Inner->>Meta: 选择 Fabric 或 LegacyFabric 元数据端点
    Meta-->>Inner: installer.jar 下载地址
    Inner->>Down: 下载安装器
    Down-->>Inner: 安装器就绪
    Inner->>Cmd: 执行安装器命令
    Cmd-->>Inner: 退出码与输出
    Inner->>Scan: 按 fabric-loader 与版本号查找新目录
    Scan-->>Inner: 返回版本 id
    Inner-->>Caller: LoaderInstallResult
```

**图表来源**
- [loaders.rs:676-740](file://src-tauri/src/loaders.rs#L676-L740)
- [loaders.rs:740-830](file://src-tauri/src/loaders.rs#L740-L830)

**章节来源**
- [loaders.rs:676-740](file://src-tauri/src/loaders.rs#L676-L740)
- [loaders.rs:830-900](file://src-tauri/src/loaders.rs#L830-L900)

## 架构总览

Fabric / LegacyFabric 自动安装可以拆分为四层：

| 层次 | 组件 | 行为 |
|---|---|---|
| 接口层 | `install` | 按实例加锁、调度 `install_inner`。 |
| 装配层 | `install_inner`、`installer_url` | 组装参数、选择元数据源、决定是否预置安装库。 |
| 基础设施层 | `download_to_progressing`、`fetch_first`、`fetch` | 统一的带重试下载、候选 URL 顺序请求、进度事件。 |
| 外部系统 | Mojang 版本清单、Fabric/LegacyFabric 元数据端点、Maven 仓库、Java 安装器子进程 | 提供原版清单、加载器安装器、版本 JSON 与类执行环境。 |

```mermaid
flowchart TD
    Start(["开始"]) --> LoadInstance["读取实例"]
    LoadInstance --> CheckLoader{"loader 是否受支持"}
    CheckLoader -->|否| FailUnsupported["返回不支持错误"]
    CheckLoader -->|是| VersionCheck{"version 是否为空"}
    VersionCheck -->|是| FailEmpty["返回版本为空"]
    VersionCheck -->|否| EnsureVanilla["确保 vanilla 版本 JSON 与 jar"]
    EnsureVanilla --> ChooseMetadata{"loader 是 fabric 还是 legacyfabric"}
    ChooseMetadata -->|"fabric"| FabricMeta["meta.fabric.net/v2/versions/installer"]
    ChooseMetadata -->|"legacyfabric"| LegacyMeta["meta.legacyfabric.net/v2/versions/installer"]
    FabricMeta --> DownloadInstaller["下载 installer.jar"]
    LegacyMeta --> DownloadInstaller
    DownloadInstaller --> ForgeSkip{"是否为 Forge 系"}
    ForgeSkip -->|是| Preforce["预置安装器所需库"]
    ForgeSkip -->|否| SkipPref["跳过预置"]
    Preforce --> RunJar["运行安装器"]
    SkipPref --> RunJar
    RunJar --> ExitCheck{"退出码是否成功"}
    ExitCheck -->|否| FailExit["构造安装失败信息"]
    ExitCheck -->|是| FindJson["扫描 versions 目录找最新版本 json"]
    FindJson --> UpdateMeta["更新实例装载信息"]
    UpdateMeta --> Done(["返回版本 id"])
```

**图表来源**
- [loaders.rs:797-830](file://src-tauri/src/loaders.rs#L797-L830)
- [loaders.rs:560-630](file://src-tauri/src/loaders.rs#L560-L630)
- [loaders.rs:630-675](file://src-tauri/src/loaders.rs#L630-L675)

## 关键流程分析

### 安装器 URL 选择

Fabric 与 LegacyFabric 使用不同元数据基址：

| loader 值 | 元数据基址 | 安装器 Maven 地址模式 |
|---|---|---|
| `fabric` | `https://meta.fabricmc.net` | `maven.fabricmc.net/net/fabricmc/fabric-installer/{version}/fabric-installer-{version}.jar` |
| `legacyfabric` | `https://meta.legacyfabric.net` | `maven.legacyfabric.net/net/legacyfabric/fabric-installer/{version}/fabric-installer-{version}.jar` |

安装器地址选择流程如下：

1. 从 `<base>/v2/versions/installer` 取得安装器版本列表。
2. 优先挑选 `"stable": true` 项，否则退化为返回列表第一项。
3. 若该项包含 `"url"`，直接使用该地址。
4. 否则组合 `<base>` 所在 Maven 地址加上安装器版本，生成 Maven 下载 URL。
5. 若列表为空、缺少 `url` 或缺少 `version`，则返回明确的错误信息。

```mermaid
flowchart TD
    Enter(["进入 installer_url"]) --> Branch{"loader 等于 fabric 或 legacyfabric"}
    Branch -->|否| OtherLoader["走 forge/neoforge/cleanroom 分支"]
    Branch -->|是| PickBase{"loader 是否等于 fabric"}
    PickBase -->|"是"| UseFabric["base = meta.fabricmc.net"]
    PickBase -->|"否"| UseLegacy["base = meta.legacyfabric.net"]
    UseFabric --> FetchList["请求 base/v2/versions/installer"]
    UseLegacy --> FetchList
    FetchList --> ParseList["解析 JSON 安装器版本列表"]
    ParseList --> ChooseItem["选择 stable 版本或首项"]
    ChooseItem --> HasUrl{"是否存在 url 字段"}
    HasUrl -->|"是"| ReturnUrl["返回该 url"]
    HasUrl -->|"否"| FromVersion["从 version 字段拼出 maven 地址"]
    FromVersion --> ReturnMaven["返回 maven 下载链接"]
```

**图表来源**
- [loaders.rs:560-630](file://src-tauri/src/loaders.rs#L560-L630)

**章节来源**
- [loaders.rs:560-630](file://src-tauri/src/loaders.rs#L560-L630)

### `-jar installer.jar client -dir ... -mcversion ... -loader ...` 命令拼装

Fabric 与 LegacyFabric 共用相同的命令拼装逻辑。实际调用形式由 `tokio::process::Command` 拼装而成，主要包括：

- 使用 `find_java(...)` 选择的 Java 路径。
- `current_dir` 设置为 `<实例目录>/game`。
- `-jar` 指向下载的 `installer.jar`。
- `client` 表明是客户端安装。
- `-dir` 指定 `game_dir`。
- `-mcversion` 传入实例的 `minecraft_version`。
- `-loader` 传入用户填写的加载器版本号。

```mermaid
flowchart TD
    CommandStart(["构建安装器命令"]) --> JarArg["添加 -jar 安装器路径"]
    JarArg --> ClientArg["添加 client 子命令"]
    ClientArg --> DirArg["添加 -dir 游戏目录"]
    DirArg --> McversionArg["添加 -mcversion minecraft 版本"]
    McversionArg --> LoaderArg["添加 -loader 加载器版本号"]
    LoaderArg --> SetCwd["设置工作目录为 game"]
    SetCwd --> Spawn["以 Java 子进程执行"]
    Spawn --> Timeout["等待执行或 15 分钟超时"]
```

**图表来源**
- [loaders.rs:830-900](file://src-tauri/src/loaders.rs#L830-L900)

**章节来源**
- [loaders.rs:830-900](file://src-tauri/src/loaders.rs#L830-L900)

### 与 Forge 分支的差异

Forge、NeoForge、Cleanroom 属于同一安装策略组；Fabric 与 LegacyFabric 属于另一组。主要差异如下：

| 对比维度 | Fabric / LegacyFabric | Forge / NeoForge / Cleanroom |
|---|---|---|
| 元数据端点 | `meta.fabricmc.net/v2/versions/installer` 或 `meta.legacyfabric.net/v2/versions/installer` | Forge 使用固定 Maven 路径，NeoForge 使用 NeoForge Maven，Cleanroom 读取 GitHub Release。 |
| 安装器参数 | `client -dir <game_dir> -mcversion <minecraft> -loader <version>` | 通常通过 `--installClient` 等官方安装器选项进行安装。 |
| 预置安装库 | 跳过 | 若安装器含 `install_profile.json`，则预置所有 declared libraries。 |
| install_profile.json 处理 | 不存在于 Fabric 安装器中，因此跳过解析。 | 解析后逐个下载至 `<game>/libraries`。 |
| 已安装版本识别 | 按 `fabric-loader` + 版本号匹配目录名。 | 按 `forge`/`NeoForge`/`cleanroom`/`OptiFine`/`LiteLoader` 等模式匹配。 |

关键点在于：Fabric 安装器本身会创建 Fabric Loader 版本目录，并不使用 Forge 安装器体系中的 `--installClient`。如果传入 `--installClient`，Fabric 安装器不会识别该参数，可能导致安装行为不符合预期。因此代码中对 Fabric/LegacyFabric 只拼接 `client -dir -mcversion -loader` 参数。

**章节来源**
- [loaders.rs:830-900](file://src-tauri/src/loaders.rs#L830-L900)
- [loaders.rs:60-160](file://src-tauri/src/loaders.rs#L60-L160)
- [loaders.rs:630-675](file://src-tauri/src/loaders.rs#L630-L675)

### Fabric 版本 JSON 与 KnotClient 的含义

虽然版本 JSON 的实际文本由 Fabric/LegacyFabric 安装器生成，但本程序通过 `find_installed_version` 识别出该 JSON 所在目录，并将其 id 记入 `launch_version_id`。该版本 JSON 的典型语义是：

| 字段 | 含义 |
|---|---|
| `id` | Fabric Loader 版本 id，例如 `31.1.15-minecraft-1.20.1`。 |
| `mainClass` | Fabric Loader 引导类，常见值为 `net.fabricmc.loader.launch.knot.KnotClient`。 |
| `arguments.jvm` 与 `arguments.game` | Fabric Launch Wrapper 注入的参数，包含 Fabric Loader 初始化所需的 JVM 参数与游戏参数。 |
| `libraries` | Fabric Loader 运行所需的类路径依赖。 |

`net.fabricmc.loader.launch.knot.KnotClient` 是 Fabric 客户端引导入口。它并非简单替代 `Main.class`，而是作为 launch wrapper 的一部分参与 Minecraft 启动：Fabric 通过该类接管资源加载、模组发现与模组生命周期，从而在不修改原版启动链的前提下完成模组加载。这意味着版本 JSON 不是仅声明一个 class 名称，还承担了 JVM 参数和游戏参数的注入位置。

本程序不直接修改 Fabric 版本 JSON，而是在安装成功后用其 id 更新实例。真正的 JSON 生成与 launch wrapper 注入发生在 Fabric/LegacyFabric 安装器内部。

```mermaid
flowchart LR
    InstallJson["Fabric 安装器生成版本 JSON"] --> MainClass["mainClass = KnotClient"]
    InstallJson --> JvmArgs["jvm 参数：Fabric 初始化参数"]
    InstallJson --> GameArgs["game 参数：Fabric 注入的游戏参数"]
    InstallJson --> Libs["fabric-loader 与相关依赖"]
    MainClass --> Launch["Minecraft 以 KnotClient 启动"]
    JvmArgs --> Launch
    GameArgs --> Launch
    Libs --> Launch
```

[本图为概念性描述，不对应单一源码行，因此不提供“图表来源”]

**章节来源**
- [loaders.rs:630-675](file://src-tauri/src/loaders.rs#L630-L675)
- [launch.rs:70-120](file://src-tauri/src/launch.rs#L70-L120)

### 为何 Fabric/LegacyFabric 不走 predownload

预制安装库的逻辑位于 `prefetch_installer_libraries`，其行为是：

1. 打开安装器 ZIP。
2. 查找 `install_profile.json`。
3. 若找不到，则直接返回成功，视为非 Forge 系安装器，跳过预置。
4. 若有 `libraries`，则对每个 artifact 判断本地是否已有且 SHA-1 正确。
5. 对需要下载的条目调用 `download_to_progressing`，并通过镜像候选替换下载地址。

Fabric 与 LegacyFabric 安装器不包含 `install_profile.json`，因此该分支总是早返回，不产生任何前置网络请求。这样避免了 Fabric 场景下的无效下载开销。

不过，即使没有 predownload，Fabric 安装器自身的下载链路仍会通过 `download_to_progressing` 获得重试保障。这是因为 `download_to_progressing` 是一个通用下载原语，被多处复用，而 Fabric 安装器本身的内置下载逻辑不在本项目的控制范围内。

**章节来源**
- [loaders.rs:60-160](file://src-tauri/src/loaders.rs#L60-L160)

### 下载重试与进度推送

`download_to_progressing` 的行为要点如下：

- 若目标文件已存在且 size 不为 0，则用文件大小做快速跳过。
- 遍历候选 URL。
- 每个候选 URL 都独立调用 `crate::download_bytes_retry`，遇到断流、代理切换或网络抖动时可在同一条候选内重试。
- 收到字节后，可选做大小校验与 SHA-1 校验。
- 将结果原子写入目标路径。
- 每 256 KiB 推送一次 `loader-progress`，`total` 取首个候选响应头中的 `Content-Length`。

由于 Fabric 安装器下载也走同一个函数，因此 Fabric/LegacyFabric 虽然没有 predownload，但仍然具备统一的下载重试机制。

```mermaid
flowchart TD
    Entry(["进入 download_to_progressing"]) --> TargetExists{"目标存在且 size 已知"}
    TargetExists -->|"是且大小相同"| ExitOK["直接返回成功"]
    TargetExists -->|否| LoopUrls["遍历候选 URL"]
    LoopUrls --> RetryEach["对单个 URL 使用 download_bytes_retry"]
    RetryEach --> SizeOk{"大小校验通过"}
    SizeOk -->|否| NextUrl["记录错误并换下一个 URL"]
    SizeOk --> Sha1Check{"是否存在 sha1 校验"}
    Sha1Check -->|存在| Sha1Ok{"SHA-1 一致"}
    Sha1Check -->|不存在| WriteTarget["写入目标文件"]
    Sha1Ok -->|"是"| WriteTarget
    Sha1Ok -->|"否"| NextUrl
    NextUrl --> MoreUrls{"还有候选 URL"}
    MoreUrls -->|是| RetryEach
    MoreUrls -->|否| FailLast["返回最后失败原因"]
    WriteTarget --> Progress["周期性推送 loader-progress"]
    Progress --> ExitOK
```

**图表来源**
- [loaders.rs:201-260](file://src-tauri/src/loaders.rs#L201-L260)

**章节来源**
- [loaders.rs:201-260](file://src-tauri/src/loaders.rs#L201-L260)

## 依赖关系分析

Fabric / LegacyFabric 自动安装对三个源码文件的依赖关系如下：

```mermaid
graph LR
    Loaders["loaders.rs"] --> Lib["lib.rs"]
    Loaders --> Launch["launch.rs"]
    Launch --> Lib
    Lib --> Loaders
```

- `loaders.rs` 依赖 `lib.rs` 提供的 `read_instances`、`http_client`、`write_instances`、`safe_filename`、`write_instance_meta`。
- `loaders.rs` 依赖 `launch.rs` 提供的 `candidates`、`resolve_download_source`、`find_java` 以及版本 JSON 数据结构。
- `lib.rs` 中的 `Instance` 结构体同时被导入和序列化/反序列化，成为实例到文件系统路径的桥梁。

**图表来源**
- [loaders.rs:1-20](file://src-tauri/src/loaders.rs#L1-L20)
- [lib.rs:1-40](file://src-tauri/src/lib.rs#L1-L40)
- [launch.rs:1-25](file://src-tauri/src/launch.rs#L1-L25)

**章节来源**
- [loaders.rs:1-20](file://src-tauri/src/loaders.rs#L1-L20)
- [lib.rs:40-80](file://src-tauri/src/lib.rs#L40-L80)
- [launch.rs:1-40](file://src-tauri/src/launch.rs#L1-L40)

## 典型配置示例

以下配置片段来自 `appsettings.json` 相关字段定义及 `AppSettings` 默认值。请据此理解下载源、共享游戏目录、实例目录、Java、内存、启动管线等常用配置项的含义。

| 配置键 | 默认值 | 说明 |
|---|---|---|
| `instances_dir` | 空字符串 | 实例根目录。 |
| `download_source` | `"official"` | 下载源名称，影响 `resolve_download_source` 与候选地址。 |
| `proxy` | 空字符串 | 可选的 HTTP 代理地址。 |
| `shared_game_dir` | 空字符串 | 多实例共享的游戏目录。 |
| `launch_pipeline` | `"native"` | `"native"` 表示 Rust 原生快速管线；`"compat"` 兼容旧版行为。 |
| `jvm_optimize` | `true` | JVM 优化预设开关（仅 native 管线生效）。 |
| `jvm_gc` | `"g1"` | GC 预设，取值可为 `g1`、`zgc`、`off`。 |
| `extra_jvm_args` | 空字符串 | 追加 JVM 参数。 |
| `extra_game_args` | 空字符串 | 追加游戏参数。 |
| `window_width` | `854` | 默认窗口宽度。 |
| `window_height` | `480` | 默认窗口高度。 |
| `window_fullscreen` | `false` | 是否全屏启动。 |

Fabric 安装的典型实例配置由用户在选择实例时确定：

| 配置项 | 示例值 | 作用 |
|---|---|---|
| `minecraft_version` | `"1.20.1"` | 传入 Fabric 安装器的 `-mcversion`。 |
| `loader` | `"fabric"` | 选择 Fabric 自动安装。 |
| `loader_version` | `"0.15.6"` | 安装后写入字段，代表 Fabric Loader 版本。 |
| `directory` | `"<Aurora 实例目录>"` | 安装器会以 `.../game` 作为工作目录。 |

```json
{
  "instances_dir": "",
  "download_source": "official",
  "proxy": "",
  "shared_game_dir": "",
  "launch_pipeline": "native",
  "jvm_optimize": true,
  "jvm_gc": "g1",
  "extra_jvm_args": "",
  "extra_game_args": "",
  "window_width": 854,
  "window_height": 480,
  "window_fullscreen": false
}
```

[本节中的 JSON 为基于源码字段说明的配置示意，不对应完整真实配置文件]

**章节来源**
- [lib.rs:44-120](file://src-tauri/src/lib.rs#L44-L120)

## 常见问题与解决方案

### Fabric 版本与 Minecraft 不匹配

**现象**

- 安装成功，但进入游戏时报模组和 Fabric Loader 版本不一致。
- Fabric 模组要求 `1.20.1-Fabric`，但安装的是 `1.21.x` 对应版本。

**原因**

`-mcversion` 来自 `instance.minecraft_version`。如果用户在创建实例时填错 Minecraft 版本，Fabric 安装器会按照该版本查找对应的 Fabric Loader 版本，从而生成不兼容的版本 JSON。

**解决方案**

1. 检查实例的 `minecraft_version`。
2. 重新创建或修正实例的 Minecraft 版本。
3. 删除冲突的 `<game>/versions/<id>` 目录。
4. 重新执行 Fabric 自动安装。

**章节来源**
- [loaders.rs:740-830](file://src-tauri/src/loaders.rs#L740-L830)

### LegacyFabric 仅适用于 1.12.x 系列

**现象**

- LegacyFabric 安装成功但无法启动现代版本。
- 选择较新 Minecraft 版本后找不到可用安装器。

**原因**

LegacyFabric 是面向遗留版本的 Fabric 分支，主要用于 `1.12.x` 系列。对于现代 Minecraft 版本，应使用标准 Fabric。

**解决方案**

| 情况 | 建议 |
|---|---|
| 目标为 `1.12.2` | 使用 `loader = "legacyfabric"`。 |
| 目标为 `1.16.5` 及以上 | 改用 `loader = "fabric"`。 |
| 不确定时 | 检查 `minecraft_version` 与推荐加载器。 |

**章节来源**
- [loaders.rs:560-630](file://src-tauri/src/loaders.rs#L560-L630)

### `-mcversion` 传错导致版本 JSON 缺失

**现象**

- 安装完成后未找到新生成的版本 JSON。
- 实例仍然处于未完成或未就绪状态。

**原因**

Fabric 安装器会在 `<game>/versions` 中创建一个包含 `fabric-loader` 与 Minecraft 版本信息的目录。如果 `-mcversion` 传入错误的 Minecraft 版本，安装器可能无法匹配预期坐标，或者最终生成目录名与 `find_installed_version` 匹配规则不一致。

**解决方案**

1. 确认 `minecraft_version` 是稳定的正式发布版本号。
2. 打开 `<game>/versions`，查看实际生成的目录名。
3. 删除残留不完整目录。
4. 重新运行 Fabric 自动安装。
5. 检查安装日志中的 `-mcversion` 实际取值。

**章节来源**
- [loaders.rs:740-830](file://src-tauri/src/loaders.rs#L740-L830)
- [loaders.rs:630-675](file://src-tauri/src/loaders.rs#L630-L675)

### 安装器超时但未输出有用日志

**现象**

- 日志中出现安装器超时提示。
- 日志末尾仅有少量内容，难以定位根本原因。

**原因**

官方 Fabric 安装器自身网络请求没有本项目可控制的超时；当连接僵死时会长时间占用子进程。为此本项目设置了约 15 分钟的超时，并在超时时终止进程，并把 stdout/stderr 的最后部分带回错误信息。

**解决方案**

1. 检查网络代理和下载源可用性。
2. 更换 `download_source`。
3. 手动尝试访问 `meta.fabricmc.net/v2/versions/installer`。
4. 清理 `downloads` 目录后重试。
5. 保存完整日志，查看失败前最后的下载阶段。

**章节来源**
- [loaders.rs:90-130](file://src-tauri/src/loaders.rs#L90-L130)
- [loaders.rs:201-260](file://src-tauri/src/loaders.rs#L201-L260)

### 下载正常但仍提示下载失败

**现象**

- UI 显示多个候选 URL。
- 最终报错包含最后一个候选的错误消息。

**原因**

`download_to_progressing` 对所有候选逐一重试；只有全部候选均失败时才返回错误。错误消息中的 `last` 字段是最后一次失败的具体 URL 与原因。

**解决方案**

1. 查看错误日志中的最后一个 URL。
2. 检查该 URL 的域名是否在白名单。
3. 切换下载源。
4. 检查代理是否拦截特定厂商域名。

**章节来源**
- [loaders.rs:201-260](file://src-tauri/src/loaders.rs#L201-L260)

## 性能注意事项

- Fabric/LegacyFabric 安装器不会触发预置安装库。这避免了对 `install_profile.json` 的额外解析开销，也使 Fabric 场景更快。
- 预置安装库只在 Forge、NeoForge、Cleanroom 路径中调用，因此 Fabric 不会被误纳入该循环。
- 所有网络下载统一经过 `download_bytes_retry`，单次失败的候选可在内部多次重试后再切下一个地址，减少整体重试次数。
- 每个候选地址都有独立重试，能够应对传输中途暴露的网络抖动或代理断流。
- 安装器子进程有独立超时，避免因底层 Java 安装器网络问题导致任务无限期挂起。
- 大文件进度事件以 256 KiB 为单位上报，既保持界面刷新流畅，又避免过度高频的事件派发。

[本节为一般性能说明，不直接分析具体源码行，因此不提供“章节来源”]

## 故障排查指南

### 常见诊断路径

| 步骤 | 操作 | 期望结果 |
|---|---|---|
| 1 | 检查实例是否存在 | `read_instances` 能返回匹配的实例。 |
| 2 | 检查 `minecraft_version` | 与目标 Fabric 版本相匹配。 |
| 3 | 检查 `downloads` 目录 | 存在 `fabric-installer.jar` 或 `legacyfabric-installer.jar`。 |
| 4 | 检查 `<game>/versions` | 存在新的 `fabric-loader` 目录。 |
| 5 | 检查实例状态 | `state` 应为 `ready`。 |
| 6 | 检查 `launch_version_id` | 指向最新生成的版本 id。 |
| 7 | 检查 `loader_version` | 指向用户填写的 Fabric Loader 版本。 |

### 日志关键字

| 关键字 | 含义 |
|---|---|
| `下载安装器` | Fabric 安装器正在下载。 |
| `校验安装器` | 安装器下载完成后的准备步骤。 |
| `下载 MC 本体` | ensure_vanilla 正在下载原版客户端。 |
| `预置安装库` | 仅 Forge 系安装器会使用该阶段。 |
| `预下载缺失库` | Forge 安装后修复缺失库。 |
| `安装器退出码` | 安装子进程返回值，配合尾日志排查。 |
| `所有下载源都失败` | 所有候选 URL 均不可用。 |

### 安全白名单

Fabric/LegacyFabric 安装器 URL 通过后缀或固定域名白名单验证，允许的来源包括：

| 域名 | 说明 |
|---|---|
| `maven.fabricmc.net` | Fabric 安装器与依赖 Maven 地址。 |
| `maven.legacyfabric.net` | LegacyFabric 安装器 Maven 地址。 |
| `*.fabricmc.net` | Fabric 生态后缀域名。 |
| `maven.minecraftforge.net` | Forge Maven。 |
| `maven.neoforged.net` | NeoForge Maven。 |
| `github.com` | Cleanroom 读取最新发布。 |
| `objects.githubusercontent.com` | GitHub raw 对象。 |
| `*.forgecdn.net` | Forge CDN。 |

**章节来源**
- [loaders.rs:630-675](file://src-tauri/src/loaders.rs#L630-L675)

## 结论

Fabric 与 LegacyFabric 自动安装遵循一条清晰的主线：先用 `ensure_vanilla` 准备好原版版本文件，再从 Fabric 或 LegacyFabric 专属元数据端点安装相应安装器，然后以 `java -jar installer.jar client -dir <game_dir> -mcversion <minecraft> -loader <version>` 启动安装器。安装器负责生成 Fabric Loader 版本 JSON、KnotClient 入口与 launch wrapper 参数注入；本程序则负责超时控制、下载重试、预置安装库决策、安装器输入参数拼装、安装结果收敛和实例状态更新。

与 Forge 的关键区别有三点：Fabric/LegacyFabric 不使用 `--installClient`；它们不带有 `install_profile.json`，因此不触发预置安装库；但它们仍能受益于同样的 `download_to_progressing` 重试与候选地址回退能力。掌握 `-mcversion` 与实际 Fabric 版本的对应关系，可以避免大多数“版本 JSON 缺失”或“启动时报 Fabric Loader 版本不符”的问题。