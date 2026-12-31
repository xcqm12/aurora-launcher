# Fabric / LegacyFabric 自动安装

<cite>
**本文引用的文件**
- [loaders.rs](file://src-tauri/src/loaders.rs)
- [launch.rs](file://src-tauri/src/launch.rs)
- [Cargo.toml](file://src-tauri/Cargo.toml)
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

Fabric 与 LegacyFabric 是 Minecraft 上常用的第三方加载器。该加载器的自动安装由 Rust 侧的加载器模块驱动：先准备原版版本元数据，再根据运行环境选择两条路径——在有可用 JVM 的桌面端走“官方安装器”分支，在无可用 JVM（APK 必然如此、桌面端也可能未安装 Java）或 Android 目标上走“版本清单直写”兜底分支。

本技术文档聚焦以下目标：

- 说明 `install_inner` 中 `loader == "fabric"` 与 `loader == "legacyfabric"` 分支的命令拼装语义：`java -jar installer.jar client -dir <game_dir> -mcversion <minecraft> -loader <version>`。
- 解释其与 Forge 分支的差异点——Fabric 不使用 `--installClient`，也不使用 `-loader` 以外的 Forge 系选项。
- 详细说明 Fabric/LegacyFabric **无 JVM 时的兜底路径**：通过 `meta.<fabric,legacyfabric>.net/v2/versions/loader/<mc>/<v>/profile/json` 拉取版本清单，校验后原样写入 `<game>/versions/<id>/<id>.json`，并按 maven_path 抓齐约 8 个库，不再需要 `java -jar fabric-installer`。
- 说明 `validate_fabric_profile` 如何防止把错误的 `inheritsFrom` / 缺失 `mainClass` / 空 `libraries` 落盘进实例。
- 解释 Fabric/LegacyFabric 为何不走 predownload（因为其安装器没有 install_profile.json），但同样享受 `download_to_progressing` 的重试保证。
- 给出可操作的典型配置片段、常见问题及其解决方案。

## 项目结构

Fabric / LegacyFabric 自动安装相关的实现集中在 `src-tauri/src/loaders.rs`，并与以下模块协作：

| 模块 | 职责 |
|---|---|
| `src-tauri/src/loaders.rs` | 提供 `LoaderInstallResult`、`LoaderProgress`、`installer_url`、`find_installed_version`、`install`、`install_inner`、`install_fabric_profile`、`validate_fabric_profile`；负责 Fabric/LegacyFabric 安装命令拼装、安装器下载、超时执行与结果收敛。 |
| `src-tauri/src/launch.rs` | 提供 `candidates`、`resolve_download_source`、`find_java`、`maven_path`，以及版本 JSON 模型；Fabric/LegacyFabric 的安装器下载、预置安装库下载以及缺失库补下载都会复用其下载能力。 |
| `src-tauri/Cargo.toml` | 声明运行期依赖，包括 `sha1`、`hex`、`zip`、`tokio`（含 time/process/io-util/macros/rt）、`reqwest` 等，供安装器 ZIP 解析、SHA-1 校验、进程超时代码链使用。 |

```mermaid
graph TB
    Install["install<br/>按实例加锁"] --> InstallInner["install_inner<br/>Fabric 主流程"]
    InstallInner --> EnsureVanilla["ensure_vanilla<br/>确保 vanilla 版本 JSON 与本体的存在"]
    InstallInner --> FindJava["find_java<br/>检测可运行 Java"]
    FindJava --> Branch{"Android 或 find_java 失败"}
    Branch -->|"是"| ProfilePath["install_fabric_profile<br/>拉版本清单 + 写 JSON + 下库"]
    Branch -->|"否"| InstallerPath["installer_url<br/>选择 fabric 或 legacyfabric 元数据端点"]
    InstallerPath --> DownloadInstaller["下载安装器<br/>download_to_progressing"]
    InstallerPath --> PreloadLibraries["prefetch forge/neoforge/cleanroom 安装库"]
    ProfilePath --> WriteJson["write_atomic 写入版本 JSON"]
    ProfilePath --> FetchLibs["按 maven_path 抓取类路径库"]
    WriteJson --> Done(["返回版本 id"])
    FetchLibs --> Done
    PreloadLibraries --> BuildCommand["构建 java -jar installer.jar client"]
    BuildCommand --> RunInstaller["run_installer_with_timeout"]
    RunInstaller --> FindVersion["find_installed_version<br/>扫描 versions 目录"]
    FindVersion --> UpdateInstance["更新实例 loader_version<br/>与 launch_version_id"]
```

**图表来源**
- [loaders.rs:556-675](file://src-tauri/src/loaders.rs#L556-L675)
- [loaders.rs:681-960](file://src-tauri/src/loaders.rs#L681-L960)
- [launch.rs:1115-1125](file://src-tauri/src/launch.rs#L1115-L1125)

**章节来源**
- [loaders.rs:20-60](file://src-tauri/src/loaders.rs#L20-L60)
- [loaders.rs:681-740](file://src-tauri/src/loaders.rs#L681-L740)
- [loaders.rs:556-675](file://src-tauri/src/loaders.rs#L556-L675)
- [launch.rs:1115-1125](file://src-tauri/src/launch.rs#L1115-L1125)
- [Cargo.toml:16-35](file://src-tauri/Cargo.toml#L16-L35)

## 核心组件

### 加载器安装状态

| 名称 | 类型 | 作用 |
|---|---|---|
| `LoaderInstallResult` | 结构体 | 返回 `version_id`、`installer` 路径与尾部日志，供界面展示。在“版本清单路径”中 `installer` 指向生成的 `<id>.json`，而非安装器 JAR。 |
| `LoaderProgress` | 结构体 | 向 UI 广播 `stage`、`filename`、`downloaded`、`total`，用于显示当前进度。 |
| `INSTALL_IN_FLIGHT` | 静态互斥集合 | 按键名 `instance_id` 阻止同一实例并发安装。 |
| `INSTALLER_ATTEMPT_TIMEOUT` | 超时常量 | 对官方安装器子进程施加约 900 秒超时，防止官方无超时下载器长期挂起。 |
| `find_installed_version` | 扫描函数 | 在 `<game>/versions` 中按 `fabric-loader` + 版本号模式识别刚生成的版本目录。 |
| `allowed_installer_url` | 校验函数 | 校验 Fabric / LegacyFabric 元数据端点和 Maven 域名是否属于白名单。 |

**章节来源**
- [loaders.rs:24-59](file://src-tauri/src/loaders.rs#L24-L59)
- [loaders.rs:63-68](file://src-tauri/src/loaders.rs#L63-L68)
- [loaders.rs:92-95](file://src-tauri/src/loaders.rs#L92-L95)
- [loaders.rs:455-470](file://src-tauri/src/loaders.rs#L455-L470)
- [loaders.rs:630-675](file://src-tauri/src/loaders.rs#L630-L675)

### Fabric / LegacyFabric 双路径安装流程

`install` 通过 `OnceLock<Mutex<HashSet<String>>>` 实现按实例互斥，随后把实际工作委派给 `install_inner`。`install_inner` 的核心步骤如下：

1. 快速拒绝 OptiFine、LiteLoader 等非目标加载器。
2. 校验加载器必须属于 `fabric`、`legacyfabric`、`forge`、`neoforge`、`cleanroom`。
3. 校验版本不能为空。
4. 读取实例，得到 `<实例目录>/game` 作为 `game_dir`，并保留 `minecraft_version` 作为 `-mcversion` 的实际值。
5. 调用 `ensure_vanilla` 保证原版版本 JSON 与客户端 JAR 存在。
6. 调用 `crate::launch::find_java(instance.java_path.as_deref(), 8)` 探测可用 Java。
7. **当 target_os 为 Android，或者 `find_java` 返回错误时，进入 `install_fabric_profile` 兜底路径。**
8. 否则继续走“官方安装器”路径：`installer_url` → 下载到 `<instance>/downloads/{loader}-installer.jar`。
9. 仅在 Forge / NeoForge / Cleanroom 安装器上触发预置安装库；Fabric/LegacyFabric 跳过。
10. 拼装 `java -jar installer.jar client -dir ... -mcversion ... -loader ...` 启动安装器。
11. 等待完成，允许最多 3 次重试；若退出码非 0，会把缺失库尝试补齐后再做最终判定。
12. 通过后用 `find_installed_version` 定位新增版本 ID，更新实例 `loader_version`、`launch_version_id`、`state = ready`。

```mermaid
flowchart TD
    Start(["install_inner 开始"]) --> Validate{"loader 是否受支持"}
    Validate -->|否| ErrUnsupported["返回不支持错误"]
    Validate -->|是| VersionEmpty{"version 是否为空"}
    VersionEmpty -->|是| ErrEmpty["返回版本为空"]
    VersionEmpty -->|否| ReadInstance["读取实例，计算 game_dir 与 minecraft"]
    ReadInstance --> Vanilla["ensure_vanilla"]
    Vanilla --> ProbeJava["find_java(java_path, 8)"]
    ProbeJava --> AndroidCheck{"target_os=android 或 find_java 失败"}
    AndroidCheck -->|"是"| Profile["install_fabric_profile<br/>拉 profile/json + 写 JSON + 下库"]
    AndroidCheck -->|"否"| Url["installer_url 选择 fabric/legacyfabric 元数据端点"]
    Url --> Allowed{"URL 在白名单内"}
    Allowed -->|否| ErrUrl["返回来源不在白名单"]
    Allowed -->|"是"| Download["download_to_progressing 下载安装器"]
    Download --> SkipPref["Fabric/LegacyFabric 跳过预置安装库"]
    SkipPref --> BuildCmd["拼装 java -jar installer.jar client -dir -mcversion -loader"]
    BuildCmd --> RunJar["run_installer_with_timeout，最多 3 次"]
    RunJar --> ExitOk{"退出码是否成功"}
    ExitOk -->|否| FailedLib["尝试下载缺失库，再次判定"]
    FailedLib --> ExitOk
    ExitOk -->|"是"| FindId["find_installed_version 扫描 versions"]
    FindId --> Update["更新 loader_version / launch_version_id / state=ready"]
    Update --> Return(["返回 LoaderInstallResult"])
    Profile --> ValidateProfile["validate_fabric_profile 校验 id/mainClass/inheritsFrom/libraries"]
    ValidateProfile --> WriteJson["create_dir_all + write_atomic 写版本 JSON"]
    WriteJson --> DownLibs["按 maven_path 遍历 libraries 并逐个下载"]
    DownLibs --> UpdateInst["update_instance_loader"]
    UpdateInst --> Return
```

**图表来源**
- [loaders.rs:556-675](file://src-tauri/src/loaders.rs#L556-L675)
- [loaders.rs:681-960](file://src-tauri/src/loaders.rs#L681-L960)

**章节来源**
- [loaders.rs:556-675](file://src-tauri/src/loaders.rs#L556-L675)
- [loaders.rs:681-760](file://src-tauri/src/loaders.rs#L681-L760)
- [loaders.rs:900-960](file://src-tauri/src/loaders.rs#L900-L960)

## 架构总览

Fabric / LegacyFabric 自动安装可以拆分为四层：

| 层次 | 组件 | 行为 |
|---|---|---|
| 接口层 | `install` | 按实例加锁、调度 `install_inner`。 |
| 装配层 | `install_inner`、`installer_url`、`install_fabric_profile` | 组装参数、选择元数据源、根据 JVM 可用性切换直写清单路径。 |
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
    EnsureVanilla --> ProbeJava["探测 Java 是否可用"]
    ProbeJava --> NoJvm{"Android 或 Java 不可用"}
    NoJvm -->|"是"| ProfileBranch["拉取 meta.../v2/versions/loader/{mc}/{v}/profile/json"]
    ProfileBranch --> ValidateProfile["校验 id / inheritsFrom / mainClass / libraries"]
    ValidateProfile -->|"失败"| ProfileErr["返回版本清单校验失败"]
    ValidateProfile -->|"成功"| WriteJson["原子写入 versions/<id>/<id>.json"]
    WriteJson --> DownloadLibs["按 maven_path 抓取类路径库"]
    DownloadLibs --> Finish1(["返回版本 id"])
    NoJvm -->|"否"| ChooseMetadata{"loader 是 fabric 还是 legacyfabric"}
    ChooseMetadata -->|"fabric"| FabricMeta["meta.fabricmc.net/v2/versions/installer"]
    ChooseMetadata -->|"legacyfabric"| LegacyMeta["meta.legacyfabric.net/v2/versions/installer"]
    FabricMeta --> DownloadInstaller["下载 installer.jar"]
    LegacyMeta --> DownloadInstaller
    DownloadInstaller --> SkipPre["跳过 install_profile.json 预置"]
    SkipPre --> RunJar["运行 java -jar installer.jar"]
    RunJar --> ExitCheck{"退出码是否成功"}
    ExitCheck -->|否| FailExit["构造安装失败信息"]
    ExitCheck -->|是| FindJson["扫描 versions 目录找最新版本 json"]
    FindJson --> UpdateMeta["更新实例装载信息"]
    UpdateMeta --> Finish2(["返回版本 id"])
```

**图表来源**
- [loaders.rs:556-675](file://src-tauri/src/loaders.rs#L556-L675)
- [loaders.rs:681-760](file://src-tauri/src/loaders.rs#L681-L760)
- [loaders.rs:370-470](file://src-tauri/src/loaders.rs#L370-L470)

## 关键流程分析

### 无 JVM 兜底路径：`install_fabric_profile`

这是本次变更的核心补充。当 `target_os == "android"` 或 `find_java(...)` 返回错误时，代码不再生成 `java -jar` 命令，而是直接通过 Fabric/LegacyFabric 的 `/v2/versions/loader/<mc>/<v>/profile/json` 接口拿到官方版本清单并自行落地。

具体逻辑：

1. 根据 `loader` 决定 `(meta, maven)` 两组基址：
   - `fabric` → `https://meta.fabricmc.net` / `https://maven.fabricmc.net`
   - `legacyfabric` → `https://meta.legacyfabric.net` / `https://maven.legacyfabric.net`
2. 拼接 `"{base}/v2/versions/loader/{minecraft}/{version}/profile/json"` 并交由 `allowed_installer_url` 白名单校验。
3. 通过 `fetch_first` + `crate::launch::candidates(...)` 从多个候选镜像拉取该 JSON。
4. 交给 `validate_fabric_profile(profile, minecraft)` 自证身份，全部通过才继续。
5. 创建 `<game>/versions/<id>` 目录，以 `write_atomic` 原子写出 `{id}.json` 原始内容（不做任何修改）。
6. 遍历 `profile.libraries`：
   - 跳过字段缺失的条目。
   - 通过 `crate::launch::maven_path(name)` 解析为相对路径，找不到对应 Maven 布局的条目也跳过。
   - 本地已存在的库跳过。
   - 优先使用库条目中自带的 `url`，否则回落到 `maven` 基址。
   - 每个库都经 `download_to_progressing(app, client, candidates(&url, source, minecraft), &target, None, 0, "下载加载器库", name)` 下载。
7. 最后调用 `update_instance_loader(app, instance_id, version, &id)` 完成实例更新，并返回 `LoaderInstallResult { version_id: id, installer: json_path, log }`。

这条路径下 `installer` 字段保存的是生成的版本 JSON 路径，而不是安装器 JAR 路径。

**章节来源**
- [loaders.rs:556-675](file://src-tauri/src/loaders.rs#L556-L675)

### 版本清单校验：`validate_fabric_profile`

在把版本清单原样落盘前，必须先证明它属于当前实例期望的版本，否则会污染实例的 `launch_version_id`。校验要点：

| 检查项 | 通过条件 | 失败含义 |
|---|---|---|
| `id` | 存在且去掉空白后非空 | 无法确定要覆盖哪个 `versions/<id>` 目录 |
| `inheritsFrom` | 存在且等于 `minecraft` | 如果继承的不是当前实例的 Minecraft 版本，会把整个启动链指向别处 |
| `mainClass` | 存在且非空 | 没有入口类，运行时直接崩溃 |
| `libraries` | 数组非空 | 没有类路径依赖的版本清单不完整 |

只有四项都通过，才认为该 profile 是安全的。这样避免了“Fabric 版本与 Minecraft 不匹配”这类只在第一次报错的错误，因为校验会提前拦截。

**章节来源**
- [loaders.rs:670-745](file://src-tauri/src/loaders.rs#L670-L745)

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
    Spawn --> Timeout["等待执行或 900 秒超时"]
```

**图表来源**
- [loaders.rs:840-880](file://src-tauri/src/loaders.rs#L840-L880)

**章节来源**
- [loaders.rs:830-900](file://src-tauri/src/loaders.rs#L830-L900)

### 与 Forge 分支的差异

Forge、NeoForge、Cleanroom 属于同一安装策略组；Fabric 与 LegacyFabric 属于另一组。主要差异如下：

| 对比维度 | Fabric / LegacyFabric | Forge / NeoForge / Cleanroom |
|---|---|---|
| 元数据端点 | `meta.fabricmc.net/v2/versions/installer` 或 `meta.legacyfabric.net/v2/versions/installer` | Forge 使用固定 Maven 路径，NeoForge 使用 NeoForge Maven，Cleanroom 读取 GitHub Release。 |
| 安装器参数 | `client -dir <game_dir> -mcversion <minecraft> -loader <version>` | 通常通过 `--installClient` 等官方安装器选项进行安装。 |
| 预置安装库 | 跳过 | 若安装器含 `install_profile.json`，则预置所有 declared libraries。 |
| install_profile.json 处理 | Fabric 安装器不包含该文件，因此跳过解析。 | 解析后逐个下载至 `<game>/libraries`。 |
| JVM 兜底 | Android 或无 Java 时用 `/v2/versions/loader/{mc}/{v}/profile/json` 直写版本 JSON 并拉齐库 | 仍通过官方安装器生成。 |
| 已安装版本识别 | 按 `fabric-loader` + 版本号匹配目录名。 | 按 `forge`/`NeoForge`/`cleanroom`/`OptiFine`/`LiteLoader` 等模式匹配。 |

关键点在于：Fabric 安装器本身会创建 Fabric Loader 版本目录，并不使用 Forge 安装器体系中的 `--installClient`。如果传入 `--installClient`，Fabric 安装器不会识别该参数，可能导致安装行为不符合预期。因此代码中对 Fabric/LegacyFabric 只拼接 `client -dir -mcversion -loader` 参数，而 Forge/NeoForge 则走 `--installClient <game_dir>`。

**章节来源**
- [loaders.rs:830-900](file://src-tauri/src/loaders.rs#L830-L900)
- [loaders.rs:681-760](file://src-tauri/src/loaders.rs#L681-L760)

### Fabric 版本 JSON 与 KnotClient 的含义

虽然版本 JSON 的实际文本由 Fabric/LegacyFabric 安装器或在无 JVM 时被原样写入，但本程序通过 `find_installed_version` 识别出该 JSON 所在目录，并将其 id 记入 `launch_version_id`。该版本 JSON 的典型语义是：

| 字段 | 含义 |
|---|---|
| `id` | Fabric Loader 版本 id，例如 `31.1.15-minecraft-1.20.1`。 |
| `mainClass` | Fabric Loader 引导类，常见值为 `net.fabricmc.loader.launch.knot.KnotClient`。 |
| `arguments.jvm` 与 `arguments.game` | Fabric Launch Wrapper 注入的参数，包含 Fabric Loader 初始化所需的 JVM 参数与游戏参数。 |
| `libraries` | Fabric Loader 运行所需的类路径依赖。 |

`net.fabricmc.loader.launch.knot.KnotClient` 是 Fabric 客户端引导入口。它并非简单替代 `Main.class`，而是作为 launch wrapper 的一部分参与 Minecraft 启动：Fabric 通过该类接管资源加载、模组发现与模组生命周期，从而在不修改原版启动链的前提下完成模组加载。这意味着版本 JSON 不是仅声明一个 class 名称，还承担了 JVM 参数和游戏参数的注入位置。

在本实现中：

- “有 JVM”的路径由 Fabric/LegacyFabric 安装器生成并写入该 JSON。
- “无 JVM”的路径通过 `serde_json::to_vec_pretty` 原样写出官方 profile JSON，不手工改 mainClass 或 arguments，再由 `find_installed_version` 记录其 id。
- `validate_fabric_profile` 强制要求 `mainClass` 非空，间接保证了不会出现无效 JSON。

```mermaid
flowchart LR
    InstallJson["Fabric 安装器 / profile/json 落地 版本 JSON"] --> MainClass["mainClass = KnotClient"]
    InstallJson --> JvmArgs["jvm 参数：Fabric 初始化参数"]
    InstallJson --> GameArgs["game 参数：Fabric 注入的游戏参数"]
    InstallJson --> Libs["fabric-loader 与相关依赖"]
    MainClass --> Launch["Minecraft 以 KnotClient 启动"]
    JvmArgs --> Launch
    GameArgs --> Launch
    Libs --> Launch
```

**章节来源**
- [loaders.rs:630-675](file://src-tauri/src/loaders.rs#L630-L675)
- [loaders.rs:556-675](file://src-tauri/src/loaders.rs#L556-L675)

### 为何 Fabric/LegacyFabric 不走 predownload

预制安装库的逻辑位于 `preload_installer_libraries`（内部实现打开 ZIP 查找 `install_profile.json`，找不到即早返回成功），其行为是：

1. 打开安装器 ZIP。
2. 查找 `install_profile.json`。
3. 若找不到，则直接返回成功，视为非 Forge 系安装器，跳过预置。
4. 若有 `libraries`，则对每个 artifact 判断本地是否已有且 SHA-1 正确。
5. 对需要下载的条目调用 `download_to_progressing`，并通过镜像候选替换下载地址。

Fabric 与 LegacyFabric 安装器不包含 `install_profile.json`，因此该分支总是早返回，不产生任何前置网络请求。这样避免了 Fabric 场景下的无效下载开销。

同时注意：`preload_installer_libraries` 只有在 `loader` 为 `forge` / `neoforge` / `cleanroom` 时才被调用，Fabric 路径根本不会进入该判断。所以 Fabric/LegacyFabric 既没有 predownload，也不会误触发 Forge 系预置。

不过，即使没有 predownload，Fabric 安装器自身的下载链路仍会通过 `download_to_progressing` 获得重试保障；此外 `install_fabric_profile` 路径中的所有库也统一走 `download_to_progressing`。

**章节来源**
- [loaders.rs:60-160](file://src-tauri/src/loaders.rs#L60-L160)
- [loaders.rs:840-860](file://src-tauri/src/loaders.rs#L840-L860)

### 下载重试与进度推送

`download_to_progressing` 的行为要点如下：

- 若目标文件已存在且 size 不为 0，则用文件大小做快速跳过。
- 遍历候选 URL。
- 每个候选 URL 都独立调用底层 retry 下载，遇到断流、代理切换或网络抖动时可在同一条候选内重试。
- 收到字节后，可选做大小校验与 SHA-1 校验。
- 将结果原子写入目标路径。
- 每 256 KiB 推送一次 `loader-progress`，`total` 取首个候选响应头中的 `Content-Length`。

由于 Fabric 安装器下载和无 JVM 路径中的库下载都走同一个函数，因此 Fabric/LegacyFabric 虽然没有 predownload，但仍然具备统一的下载重试机制。

```mermaid
flowchart TD
    Entry(["进入 download_to_progressing"]) --> TargetExists{"目标存在且 size 已知"}
    TargetExists -->|"是且大小相同"| ExitOK["直接返回成功"]
    TargetExists -->|否| LoopUrls["遍历候选 URL"]
    LoopUrls --> RetryEach["对单个 URL 使用底层下载重试"]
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
    Cargo["Cargo.toml"] --> Loaders
    Cargo --> Launch
```

- `loaders.rs` 依赖 `lib.rs` 提供的 `read_instances`、`http_client`、`write_instances`、`safe_filename`、`write_instance_meta`、`write_atomic` 与 `fetch_first`。
- `loaders.rs` 依赖 `launch.rs` 提供的 `candidates`、`resolve_download_source`、`find_java`、`maven_path` 以及版本 JSON 数据结构。
- `Cargo.toml` 中引入的 `sha1`、`hex`、`zip`、`tokio`（time/process/io-util/macros/rt）支撑安装器 ZIP 解析、SHA-1 校验和安装器超时终止。

**图表来源**
- [loaders.rs:1-20](file://src-tauri/src/loaders.rs#L1-L20)
- [launch.rs:1115-1125](file://src-tauri/src/launch.rs#L1115-L1125)
- [launch.rs:436-470](file://src-tauri/src/launch.rs#L436-L470)
- [Cargo.toml:16-35](file://src-tauri/Cargo.toml#L16-L35)

**章节来源**
- [loaders.rs:1-20](file://src-tauri/src/loaders.rs#L1-L20)
- [launch.rs:436-470](file://src-tauri/src/launch.rs#L436-L470)
- [Cargo.toml:16-35](file://src-tauri/Cargo.toml#L16-L35)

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
| `minecraft_version` | `"1.20.1"` | 传入 Fabric 安装器的 `-mcversion`，以及在无 JVM 路径中拼出 `/v2/versions/loader/{mc}/{v}/profile/json`。 |
| `loader` | `"fabric"` | 选择 Fabric 自动安装。 |
| `loader_version` | `"0.15.6"` | 安装后写入字段，代表 Fabric Loader 版本。 |
| `directory` | `"<Aurora 实例目录>"` | 安装器会以 `.../game` 作为工作目录，无 JVM 路径同样在此目录下写入 `versions/<id>` 与 `libraries/<relative>`。 |
| `java_path` | `null` / 系统 Java | 为空时会使用全局 Java 探测；Android 上探测必然失败，自动切到 `install_fabric_profile`。 |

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
- [loaders.rs:681-760](file://src-tauri/src/loaders.rs#L681-L760)
- [loaders.rs:556-675](file://src-tauri/src/loaders.rs#L556-L675)

## 常见问题与解决方案

### Fabric 版本与 Minecraft 不匹配

**现象**

- 安装成功，但进入游戏时报模组和 Fabric Loader 版本不一致。
- Fabric 模组要求 `1.20.1-Fabric`，但安装的是 `1.21.x` 对应版本。

**原因**

`-mcversion` 来自 `instance.minecraft_version`。如果用户在创建实例时填错 Minecraft 版本，Fabric 安装器会按照该版本查找对应的 Fabric Loader 版本，从而生成不兼容的版本 JSON；在无 JVM 路径下，`validate_fabric_profile` 还会因为 `inheritsFrom != minecraft` 而直接抛错，不会写坏实例。

**解决方案**

1. 检查实例的 `minecraft_version`。
2. 重新创建或修正实例的 Minecraft 版本。
3. 删除冲突的 `<game>/versions/<id>` 目录。
4. 重新执行 Fabric 自动安装。
5. 在无 JVM 路径下若看到“版本清单的基版本是 X，与实例的 Y 不符”，说明传入的 `-mcversion` 确实与官方 profile 的继承版本冲突。

**章节来源**
- [loaders.rs:556-675](file://src-tauri/src/loaders.rs#L556-L675)
- [loaders.rs:681-760](file://src-tauri/src/loaders.rs#L681-L760)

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
| 无 Java 时使用 | 两者都走 `install_fabric_profile`，由元数据端点决定是否接受该 `<mc>/<v>` 组合。 |

**章节来源**
- [loaders.rs:370-430](file://src-tauri/src/loaders.rs#L370-L430)

### `-mcversion` 传错导致版本 JSON 缺失

**现象**

- 安装完成后未找到新生成的版本 JSON。
- 实例仍然处于未完成或未就绪状态。

**原因**

Fabric 安装器会在 `<game>/versions` 中创建一个包含 `fabric-loader` 与 Minecraft 版本信息的目录。如果 `-mcversion` 传入错误的 Minecraft 版本，安装器可能无法匹配预期坐标，或者最终生成目录名与 `find_installed_version` 匹配规则不一致。

在无 JVM 路径中，`validate_fabric_profile` 会对 `inheritsFrom`、`mainClass` 和 `libraries` 做强校验，任何一项都不合格都不会落盘 JSON，因此不会出现“半生不死的版本 JSON”。

**解决方案**

1. 确认 `minecraft_version` 是稳定的正式发布版本号。
2. 打开 `<game>/versions`，查看实际生成的目录名。
3. 删除残留不完整目录。
4. 重新运行 Fabric 自动安装。
5. 检查安装日志中的 `-mcversion` 实际取值与 `profile/json` 最终使用的 `<mc>/<v>` 参数。

**章节来源**
- [loaders.rs:630-675](file://src-tauri/src/loaders.rs#L630-L675)
- [loaders.rs:670-745](file://src-tauri/src/loaders.rs#L670-L745)

### Android 或无 Java 环境下 Fabric 安装更慢的原因

**现象**

- 在 APK/Android 或没有安装 Java 的桌面机上，Fabric 安装时间明显更长，并且日志中出现较多“下载加载器库”。
- 界面上出现“下载加载器库”阶段。

**原因**

此时 `find_java(...)` 返回错误，`install_inner` 转调 `install_fabric_profile`。该路径不执行任何 `java -jar`，而是直接把官方版本清单写下来，然后逐条解析 `libraries`、通过 `maven_path` 解析坐标并各自下载。若该版本清单的 `libraries` 数量较多，就会有多次单独下载，比官方安装器一次性托管下载更慢，但好处是不依赖 JVM。

**解决方案**

1. 桌面端建议在应用设置中指明 `java_path`，使 `find_java` 能直接返回可用 JVM，从而走更快的“官方安装器”路径。
2. 清理 `<game>/libraries` 中残破或部分下载的文件，避免重复下载。
3. 更换 `download_source`，让 `candidates` 命中更快的 Maven 镜像。
4. 等待 `下载加载器库` 阶段结束，不要中断安装。

**章节来源**
- [loaders.rs:556-675](file://src-tauri/src/loaders.rs#L556-L675)
- [loaders.rs:740-760](file://src-tauri/src/loaders.rs#L740-L760)

### 安装器超时但未输出有用日志

**现象**

- 日志中出现安装器超时提示。
- 日志末尾仅有少量内容，难以定位根本原因。

**原因**

官方 Fabric 安装器自身网络请求没有本项目可控制的超时；当连接僵死时会长时间占用子进程。为此本项目设置了约 900 秒的超时，并在超时时终止进程，并把 stdout/stderr 的最后部分带回错误信息。该超时**仅适用于“官方安装器”路径**；`install_fabric_profile` 路径本身不含子进程，不会因为安装器卡住而触发超时。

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

### Fabric 版本清单被误改写导致 mainClass 丢失

**现象**

- 日志出现 `版本清单缺少 mainClass`。
- 或出现 `版本清单的基版本是 X，与实例的 Y 不符`。

**原因**

这发生在 `install_fabric_profile` 路径的 `validate_fabric_profile`。正常情况下不应该发生，除非元数据端点返回了损坏或非预期的 profile，或 `minecraft` 参数与 `inheritsFrom` 不一致。

**解决方案**

1. 直接访问 `https://meta.fabricmc.net/v2/versions/loader/{minecraft}/{version}/profile/json`，检查 `id`、`inheritsFrom`、`mainClass`、`libraries` 四个字段是否齐全。
2. 修正 `minecraft_version` 使其与官方 profile 的继承版本一致。
3. 删除已落盘的 `<game>/versions/{invalid}` 目录并重试。

**章节来源**
- [loaders.rs:670-745](file://src-tauri/src/loaders.rs#L670-L745)

## 性能注意事项

- Fabric/LegacyFabric 安装器不会触发预置安装库。这避免了对 `install_profile.json` 的额外解析开销，也使 Fabric 场景更快。
- 预置安装库只在 Forge、NeoForge、Cleanroom 路径中调用，因此 Fabric 不会被误纳入该循环。
- 所有网络下载统一经过底层重试逻辑，单次失败的候选可在内部多次重试后再切下一个地址，减少整体重试次数。
- 每个候选地址都有独立重试，能够应对传输中途暴露的网络抖动或代理断流。
- 安装器子进程有独立超时，避免因底层 Java 安装器网络问题导致任务无限期挂起；该超时不适用于 `install_fabric_profile`，后者没有子进程。
- 大文件进度事件以 256 KiB 为单位上报，既保持界面刷新流畅，又避免过度频繁的事件派发。
- 无 JVM 路径中每条库都是一次独立的 `download_to_progressing` 调用，`total` 为 libraries 总数，适合在界面上展示“第 N/M 个库已下载”。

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
| 8 | 检查 `launcher.log` 中的 `loader-progress` 阶段 | 无 JVM 时应出现“读取版本清单”“下载加载器库”，不应出现“运行安装器”。 |

### 日志关键字

| 关键字 | 含义 |
|---|---|
| `下载安装器` | 官方安装器路径正在下载安装器。 |
| `校验安装器` | 安装器下载完成后的准备步骤。 |
| `下载 MC 本体` | ensure_vanilla 正在下载原版客户端。 |
| `预置安装库` | 仅 Forge 系安装器会使用该阶段。 |
| `预下载缺失库` | Forge 安装后修复缺失库。 |
| `安装器退出码` | 安装子进程返回值，配合尾日志排查。 |
| `所有下载源都失败` | 所有候选 URL 均不可用。 |
| `读取版本清单` | `install_fabric_profile` 拉取 `profile/json`。 |
| `下载加载器库` | `install_fabric_profile` 按 `maven_path` 拉取类路径库。 |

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
- [loaders.rs:455-470](file://src-tauri/src/loaders.rs#L455-L470)

## 结论

Fabric 与 LegacyFabric 自动安装遵循一条清晰的主线：先用 `ensure_vanilla` 准备好原版版本文件，再从 Fabric 或 LegacyFabric 专属元数据端点安装相应安装器，然后以 `java -jar installer.jar client -dir <game_dir> -mcversion <minecraft> -loader <version>` 启动安装器。安装器负责生成 Fabric Loader 版本 JSON、KnotClient 入口与 launch wrapper 参数注入；本程序则负责超时控制、下载重试、预置安装库决策、安装器输入参数拼装、安装结果收敛和实例状态更新。

本次更新带来的两个关键变化是：

1. **无 JVM 兜底路径**。当 `target_os == android` 或 `find_java(...)` 返回错误时，不再抛出“找不到 Java”之类的安装失败，而是改为通过 `meta.<fabric,legacyfabric>.net/v2/versions/loader/<mc>/<v>/profile/json` 拉取官方版本清单，用 `validate_fabric_profile` 校验 `id`、`inheritsFrom`、`mainClass`、`libraries` 四要素后原子写盘，再通过 `maven_path` 解析类路径坐标并逐条下载，最终调用 `update_instance_loader` 完成实例标记。`LoaderInstallResult.installer` 在此路径下保存的是生成的 `<id>.json` 路径。
2. **更严格的清单合法性检查**。`validate_fabric_profile` 在落盘前先自我审查，避免因错误的 `inheritsFrom` 或空的 `mainClass` / `libraries` 破坏实例的启动版本。

与 Forge 的关键区别有三点：Fabric/LegacyFabric 不使用 `--installClient`；它们不带有 `install_profile.json`，因此不触发预置安装库；但它们仍能受益于同样的 `download_to_progressing` 重试与候选地址回退能力。此外，Android 与无 Java 环境不再阻塞于安装器阶段，而是直接原地生成等效的 Fabric Loader 版本 JSON 与库目录。掌握 `-mcversion` 与实际 Fabric 版本的对应关系、以及 `validate_fabric_profile` 的四项准入条件，可以避免绝大多数“版本 JSON 缺失”或“启动时报 Fabric Loader 版本不符”的问题。