# Cleanroom 自动安装

<cite>
**本文引用的文件**
- [loaders.rs](file://src-tauri/src/loaders.rs)
- [lib.rs](file://src-tauri/src/lib.rs)
- [launch.rs](file://src-tauri/src/launch.rs)
- [README.md](file://README.md)
</cite>

## 目录
1. [引言](#引言)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [详细组件分析](#详细组件分析)
6. [依赖关系分析](#依赖关系分析)
7. [性能与重试机制](#性能与重试机制)
8. [典型配置](#典型配置)
9. [故障排查](#故障排查)
10. [结论](#结论)

## 引言

Cleanroom 是 Aurora Launcher 支持的 Minecraft 加载器之一，用于 **Minecraft 1.12.2** 生态。启动器通过调用官方 `installer.jar` 完成静默安装：先预置 Forge 风格的运行库以绕过安装器内部缺陷下载路径，再以带参数的命令行方式执行安装器；安装完成后扫描 `<game>/versions` 中新增版本 JSON，把实例元数据中的 `loader_version`、`launch_version_id` 和状态更新为可用状态。

Aurora 的加载器自动安装入口为通用流程，`install_inner` 按 `loader == "cleanroom"` 分支构造命令：

```text
java -jar installer.jar --directory <游戏目录> --yes --no-gui
```

该分支与 Forge / NeoForge 的区别在于，Cleanroom 安装器要求显式指定安装目标目录以及静默参数；Forge/NeoForge 则使用 `-jar installer.jar --installClient <游戏目录>`。两个分支均共享前置步骤：解析下载源、确保 vanilla 文件完整、校验白名单 URL、下载并尝试缓存失败库。

本节给出整体概览，具体实现细节见后续章节。

**Section sources**
- [loaders.rs:540-660](file://src-tauri/src/loaders.rs#L540-L660)
- [loaders.rs:731-765](file://src-tauri/src/loaders.rs#L731-L765)
- [README.md:1-105](file://README.md#L1-L105)

## 项目结构

Cleanroom 自动安装相关代码集中在 Tauri Rust 后端：

| 目录与文件 | 职责 |
| --- | --- |
| `src-tauri/src/loaders.rs` | 加载器安装主逻辑、命令拼装、安装后版本发现、进度与日志处理 |
| `src-tauri/src/lib.rs` | 加载器目录信息、Cleanroom 名称与发布页、URL 白名单范围判定、下载源选择 |
| `src-tauri/src/launch.rs` | Java 查找、镜像候选生成、`resolve_download_source`、`candidates`、超时控制 |

```mermaid
graph TB
    InstallEntry["install"] --> InstallInner["install_inner"]
    InstallInner --> WhitelistCheck["allowed_installer_url"]
    InstallInner --> InstallerUrl["installer_url"]
    InstallerUrl --> LatestRelease["获取 Cleanroom 最新 Release"]
    InstallerUrl --> AssetName["筛选 installer.jar"]
    InstallInner --> DownloadInstaller["下载安装器"]
    InstallInner --> PreLibs["prefdownload_installer_libraries"]
    InstallInner --> BuildCmd["build_command"]
    BuildCmd --> CleanroomArgs["--directory<br/>--yes<br/>--no-gui"]
    BuildCmd --> ForgeArgs["--installClient<br/><game_dir>"]
    InstallInner --> RunAttempt["run_installer_with_timeout"]
    RunAttempt --> FailedLibs["failed_libraries_from_log"]
    FailedLibs --> FallbackLibs["prefdownload_failed_libraries"]
    InstallInner --> FindVersion["find_installed_version"]
    FindVersion --> UpdateMeta["更新实例元数据"]
```

**Diagram sources**
- [loaders.rs:374-450](file://src-tauri/src/loaders.rs#L374-L450)
- [loaders.rs:454-500](file://src-tauri/src/loaders.rs#L454-L500)
- [loaders.rs:540-660](file://src-tauri/src/loaders.rs#L540-L660)
- [loaders.rs:731-765](file://src-tauri/src/loaders.rs#L731-L765)
- [lib.rs:840-895](file://src-tauri/src/lib.rs#L840-L895)
- [lib.rs:3290-3325](file://src-tauri/src/lib.rs#L3290-L3325)

**Section sources**
- [loaders.rs:1-80](file://src-tauri/src/loaders.rs#L1-L80)
- [lib.rs:840-895](file://src-tauri/src/lib.rs#L840-L895)
- [README.md:1-105](file://README.md#L1-L105)

## 核心组件

### 加载器自动安装入口

公共函数 `install` 负责按实例 ID 加锁，防止同一实例同时发起多个安装任务；随后委托给 `install_inner`，并在结果返回后释放锁。若另一任务正在运行，会直接返回错误提示，避免出现并发导致的状态错乱。

| 阶段 | 行为 |
| --- | --- |
| 加锁 | 基于 `HashSet` 保存正在安装的 `instance_id` |
| 前置判断 | OptiFine、LiteLoader 走独立安装函数；不支持的加载器直接报错 |
| 实例与目录 | 从实例列表查找到 `instance.id == instance_id` 的记录，并拼接 `<instance.directory>/game` |
| 下载源 | 调用 `resolve_download_source` 选择当前配置的下载源 |
| Vanilla 检查 | 调用 `ensure_vanilla` 保证原版文件齐全 |
| 安装器地址 | 调用 `installer_url`，Cleanroom 读取 GitHub Releases |
| URL 白名单 | 必须为 HTTPS，且主机匹配 Fabric、Forge、NeoForge、GitHub 等 |
| 安装器下载 | 写入 `<instance.directory>/downloads/<文件名>` |
| 前置库 | Forge/NeoForge/Cleanroom 都进入 `prefdownload_installer_libraries` |
| 命令构建 | 根据 loader 分支拼装最终 `java -jar` 命令 |
| 超时重试 | 最多三次，失败库回补后继续重试 |
| 结果处理 | 成功后 `find_installed_version` 定位新版本 JSON 并写回实例 |

**Section sources**
- [loaders.rs:508-560](file://src-tauri/src/loaders.rs#L508-L560)
- [loaders.rs:561-598](file://src-tauri/src/loaders.rs#L561-L598)
- [loaders.rs:660-702](file://src-tauri/src/loaders.rs#L660-L702)

### Cleanroom 安装器命令拼装

`build_command` 闭包为每个重试次数生成一次独立的 `tokio::process::Command`。Cleanroom 分支的指令由以下部分组成：

| 参数 | 含义 |
| --- | --- |
| `-jar` | 以 JAR 模式运行 Java 程序 |
| `installer.jar` | 下载的 Cleanroom 安装器 |
| `--directory <game_dir>` | 指定安装目标为 `<instance.directory>/game` |
| `--yes` | 跳过交互式确认 |
| `--no-gui` | 禁用图形界面，保持静默控制台输出 |

与 Forge/NeoForge 对比：

| 加载器 | 主要命令形式 | 是否显式传递目录参数 |
| --- | --- | --- |
| Fabric / LegacyFabric | `-jar installer.jar client -dir <game_dir> -mcversion <minecraft> -loader <version>` | 使用 `-dir` |
| Forge | `-jar installer.jar --installClient <game_dir>` | 作为安装子命令参数传入 |
| NeoForge | 同 Forge 分支 | 作为安装子命令参数传入 |
| Cleanroom | `-jar installer.jar --directory <game_dir> --yes --no-gui` | 使用 `--directory` 及两个静默开关 |

关键差异体现在：

1. **目标表示不同**：Cleanroom 不接受 Forge 的 `--installClient` 形式，因此必须使用 `--directory`。
2. **静默语义更强**：Forge/NeoForge 分支仅传目标目录；Cleanroom 额外加入 `--yes` 与 `--no-gui`，避免安装器弹出窗口或要求用户交互。
3. **安装成功判定相同**：均以进程退出码是否成功为准，失败统一进入重试与失败库回补逻辑。

**Section sources**
- [loaders.rs:604-660](file://src-tauri/src/loaders.rs#L604-L660)
- [loaders.rs:661-702](file://src-tauri/src/loaders.rs#L661-L702)

### 前置库预下载与失败库回补

Cleanroom 属于 Forge 技术谱系，其安装器在运行时需要依赖一组 Forge 风格运行库。为避免官方安装器内部的无重试、无超时的下载器造成阻塞，启动器在安装前先把这些库下载到本地缓存，使安装器命中本地哈希后直接复用。

| 阶段 | 处理对象 |
| --- | --- |
| 安装前预下载 | `forge`、`neoforge`、`cleanroom` 三个加载器共用 |
| 下载方法 | `prefdownload_installer_libraries` |
| 触发点 | 安装器命令实际执行前 |
| 失败回补 | 解析安装器日志，提取失败库名后调用 `prefdownload_failed_libraries` |

失败库回补发生在每次非零退出码重试之间：如果日志中存在缺失库名称，启动器会逐个提交下载任务、更新进度，再把补充日志追加到合并日志。第三次尝试后无论是否成功，都会返回最终输出；失败时拼接最后一次错误信息。

```mermaid
flowchart TD
    Start(["开始运行安装器"]) --> Attempt{"当前重试次数"}
    Attempt --> Exec["调用 run_installer_with_timeout"]
    Exec --> Success{"退出码成功?"}
    Success -->|是| Done(["安装成功"])
    Success -->|否| ParseLog["解析日志中的失败库"]
    ParseLog --> HasFailed{"是否发现失败库?"}
    HasFailed -->|否| NextTry{"是否还能重试?"}
    HasFailed -->|是| Prefetch["预下载失败库并更新进度"]
    Prefetch --> NextTry
    NextTry -->|是| Attempt
    NextTry -->|否| Fail(["返回安装器最终输出与错误"])
```

**Diagram sources**
- [loaders.rs:604-660](file://src-tauri/src/loaders.rs#L604-L660)
- [loaders.rs:661-702](file://src-tauri/src/loaders.rs#L661-L702)
- [loaders.rs:703-765](file://src-tauri/src/loaders.rs#L703-L765)

**Section sources**
- [loaders.rs:598-604](file://src-tauri/src/loaders.rs#L598-L604)
- [loaders.rs:703-765](file://src-tauri/src/loaders.rs#L703-L765)

### Cleanroom 安装器地址解析与白名单校验

`installer_url` 为 Cleanroom 提供动态安装器地址。它向 `CleanroomMC/Cleanroom` 的 GitHub Release API 请求最新发布内容，从 `assets` 中筛选以 `installer.jar` 结尾的发布资源，再取出 `browser_download_url`。若无法找到，则返回错误，不会继续使用任意默认值。

随后 `allowed_installer_url` 对 URL 做双重限制：

| 校验项 | 规则 |
| --- | --- |
| 协议 | 必须是 `https` |
| 允许主机 | `maven.fabricmc.net`、`maven.legacyfabric.net`、`maven.minecraftforge.net`、`maven.neoforged.net`、`github.com`、`objects.githubusercontent.com` |
| 后缀匹配 | `.forgecdn.net`、`.fabricmc.net`、`.neoforged.net`、`.minecraftforge.net` |

若地址不在白名单内，安装会被提前拒绝，避免下载未知来源的安装器。

**Section sources**
- [loaders.rs:418-450](file://src-tauri/src/loaders.rs#L418-L450)
- [loaders.rs:454-475](file://src-tauri/src/loaders.rs#L454-L475)
- [lib.rs:3295-3325](file://src-tauri/src/lib.rs#L3295-L3325)

### 安装后版本发现与实例元数据更新

安装结束后，`install_inner` 会扫描 `<game_dir>/versions` 目录：

1. 遍历其中目录条目；
2. 仅考虑存在同名 `<name>.json` 的版本目录；
3. 对 Cleanroom 使用大小写不敏感的目录名匹配，要求名称中包含 `cleanroom`；
4. 在所有候选中选择最近修改时间最新的版本 JSON；
5. 找不到时返回错误“安装器完成，但没有找到新生成的版本 JSON”。

找到后，代码按 `instance_id` 更新对应实例记录：

| 字段 | 写入值 |
| --- | --- |
| `loader_version` | 用户请求的加载器版本号 |
| `launch_version_id` | 新发现的 `<game>/versions/<name>` 目录名 |
| `state` | `"ready"` |

随后写入单个实例元数据和全部实例列表，从而让 UI 能够正确列出已就绪的加载器版本。

```mermaid
sequenceDiagram
    participant User as "用户"
    participant Loader as "loaders::install_inner"
    participant FS as "本地文件系统"
    participant Meta as "实例元数据"

    User->>Loader: 安装 Cleanroom
    Loader->>FS: 读取 game/versions 目录
    FS-->>Loader: 版本目录列表
    Loader->>Loader: 筛选 cleanroom 目录与 JSON
    Loader->>FS: 查询最后修改时间
    FS-->>Loader: 最新版本目录名
    Loader->>Meta: 写入 loader_version、launch_version_id、state=ready
    Meta-->>Loader: 写入成功
    Loader-->>User: 返回版本 ID 与安装日志
```

**Diagram sources**
- [loaders.rs:476-507](file://src-tauri/src/loaders.rs#L476-L507)
- [loaders.rs:731-765](file://src-tauri/src/loaders.rs#L731-L765)

**Section sources**
- [loaders.rs:476-507](file://src-tauri/src/loaders.rs#L476-L507)
- [loaders.rs:731-765](file://src-tauri/src/loaders.rs#L731-L765)

## 架构总览

下面的序列图把 Cleanroom 自动安装从外部输入到最终状态落盘的过程串联起来，并与 Forge/NeoForge 分支的关键差异点并列展示。

```mermaid
sequenceDiagram
    participant U as "用户或上层调用方"
    participant I as "loaders::install"
    participant J as "Java"
    participant G as "Cleanroom installer.jar"
    participant V as "game/versions"
    participant M as "实例元数据"

    U->>I: install(instance_id, "cleanroom", version)
    I->>I: 检查实例是否存在
    I->>I: resolver_download_source + ensure_vanilla
    I->>I: installer_url 获取安装器地址
    I->>I: allowed_installer_url 校验白名单
    I->>U: 下载 installer.jar
    I->>I: predownload_installer_libraries
    I->>J: java -jar installer.jar --directory game --yes --no-gui
    J->>G: 执行静默安装
    G-->>J: 写入 game 与 versions
    J-->>I: 退出码
    I->>V: find_installed_version
    V-->>I: 最新版本 JSON 目录名
    I->>M: 更新 loader_version、launch_version_id、state
    I-->>U: LoaderInstallResult
```

**Diagram sources**
- [loaders.rs:508-560](file://src-tauri/src/loaders.rs#L508-L560)
- [loaders.rs:561-660](file://src-tauri/src/loaders.rs#L561-L660)
- [loaders.rs:731-765](file://src-tauri/src/loaders.rs#L731-L765)

## 详细组件分析

### Cleanroom 在加载器系统中的位置

`lib.rs` 将 `cleanroom` 注册为特殊类型加载器，并为它提供显示名称、官方页面和说明。它在加载器目录列表中与其他加载器共存，UI 据此渲染选项。

| 属性 | 值 |
| --- | --- |
| id | `cleanroom` |
| name | `Cleanroom` |
| kind | `special` |
| support | 引导至 Manual Import / GitHub Release 信息页 |

该注册信息与 `loader_label("cleanroom")` 共同决定安装页面中的跳转链接和文案。

**Section sources**
- [lib.rs:840-895](file://src-tauri/src/lib.rs#L840-L895)
- [lib.rs:3295-3325](file://src-tauri/src/lib.rs#L3295-L3325)

### 命令拼装决策表

```mermaid
flowchart TD
    L["加载器分支"] --> F{"Fabric 或 LegacyFabric?"}
    F -->|是| C1["client -dir ..."]
    F -->|否| FN{"Forge 或 NeoForge?"}
    FN -->|是| C2["--installClient <game_dir>"]
    FN -->|否| CN{"Cleanroom?"}
    CN -->|是| C3["--directory <game_dir><br/>--yes<br/>--no-gui"]
    CN -->|否| E["返回不支持的错误"]
```

**Diagram sources**
- [loaders.rs:604-660](file://src-tauri/src/loaders.rs#L604-L660)

### 安装流程边界条件

| 条件 | 当前行为 |
| --- | --- |
| `optifine` | 进入 `install_optifine`，不走通用分支 |
| `liteloader` | 进入 `install_liteloader`，不走通用分支 |
| 其他未识别加载器 | 返回“请通过官方页面手动导入” |
| 加载器版本为空 | 返回“加载器版本不能为空” |
| 实例不存在 | 返回“实例不存在” |
| 安装器 URL 不在白名单 | 返回“安装器来源不在官方白名单内” |
| 安装器三次均失败 | 返回包含退出码与尾部日志的错误 |
| 未检测到新版 JSON | 返回“安装器完成，但没有找到新生成的版本 JSON” |

**Section sources**
- [loaders.rs:540-576](file://src-tauri/src/loaders.rs#L540-L576)
- [loaders.rs:766-780](file://src-tauri/src/loaders.rs#L766-L780)

## 依赖关系分析

Cleanroom 自动安装依赖下列模块：

```mermaid
graph LR
    Loaders["loaders.rs"] --> Lib["lib.rs"]
    Loaders --> Launch["launch.rs"]
    Lib --> Http["reqwest HTTP 客户端"]
    Launch --> Java["本机 java"]
    Launch --> Source["下载源配置"]
    Loaders --> FileSystem["本地文件系统"]
    Loaders --> Process["tokio::process"]
```

| 依赖项 | 用途 |
| --- | --- |
| `loaders.rs` | 主流程、命令拼装、安装后发现 |
| `lib.rs` | 加载器注册、URL 白名单范围、下载源辅助 |
| `launch.rs` | `resolve_download_source`、`candidates`、Java 查找、`run_installer_with_timeout` |
| 文件系统 | 读取 `<game>/versions`、写入安装器与元数据 |
| 进程管理 | 超时运行安装器、收集 stdout/stderr |

**Diagram sources**
- [loaders.rs:540-765](file://src-tauri/src/loaders.rs#L540-L765)
- [lib.rs:3290-3325](file://src-tauri/src/lib.rs#L3290-L3325)
- [launch.rs:574-600](file://src-tauri/src/launch.rs#L574-L600)

**Section sources**
- [loaders.rs:1-560](file://src-tauri/src/loaders.rs#L1-L560)
- [lib.rs:840-895](file://src-tauri/src/lib.rs#L840-L895)

## 性能与重试机制

Cleanroom 分支并未单独定义下载策略，而是继承通用安装器的并发、重放、超时和失败库回补能力。

| 优化点 | 说明 |
| --- | --- |
| 前置库预缓存 | 安装前先下载安装器依赖库，减少官方安装器内网段或 CDN 不可用导致的安装失败 |
| 三次重试 | 安装器执行失败最多重试三次 |
| 失败库回补 | 每次失败解析日志，提取失败库后单独重试下载 |
| 超时保护 | 通过 `run_installer_with_timeout` 防止安装器长期挂起 |
| 合并日志 | 所有尝试的 stdout/stderr 汇总进结果，便于诊断 |
| 进度回调 | 下载安装器、校验安装器、运行安装器、预下载缺失库都有进度事件 |

值得注意的是，失败库回补会在达到最大重试次数后停止。若三次都未能获得成功退出码，返回的最终结果仍包含最后一次输出的退出码与尾部日志。

**Section sources**
- [loaders.rs:598-604](file://src-tauri/src/loaders.rs#L598-L604)
- [loaders.rs:661-765](file://src-tauri/src/loaders.rs#L661-L765)

## 典型配置

Cleanroom 自动安装的使用入口不需要手写复杂 JSON。典型场景下，用户在 Aurora 中创建或编辑实例时，只需确保以下几项成立：

| 配置项 | 建议值或要求 |
| --- | --- |
| Minecraft 版本 | 1.12.2 |
| 加载器 | Cleanroom |
| 实例目录 | 有读写权限的路径 |
| 下载源 | 官方、BMCLAPI、auto 或自定义镜像 |
| Java | 符合安装器要求的已安装运行时 |
| 网络 | 可访问 `github.com`、`objects.githubusercontent.com` 等白名单域名 |

启动器会自动：

1. 确保 vanilla 版本文件存在；
2. 解析 Cleanroom GitHub Release 并挑选 `installer.jar`；
3. 下载并校验安装器；
4. 预下载所需运行库；
5. 使用 `--directory`、`--yes`、`--no-gui` 执行安装；
6. 发现并更新 `<game>/versions` 中的新增版本。

**Section sources**
- [loaders.rs:561-660](file://src-tauri/src/loaders.rs#L561-L660)
- [README.md:1-105](file://README.md#L1-L105)

## 故障排查

### Cleanroom 安装器 URL 失效或找不到 installer.jar

**可能原因**

- GitHub Release API 被限速、限流或无法访问。
- Cleanroom 最新发布页面尚未提供名为 `installer.jar` 的资产。
- 网络代理或企业防火墙阻止了 `github.com` 或 `objects.githubusercontent.com`。

**表现**

启动器安装器地址解析失败，或返回“安装器来源不在官方白名单内”。

**排查建议**

1. 检查网络能否访问 GitHub 正式发布页面。
2. 确认该 Cleanroom Release 确实上传了 `installer.jar`。
3. 核对白名单是否被安全软件拦截；`allowed_installer_url` 仅允许 `github.com`、`objects.githubusercontent.com` 及相关 Maven、ForgeCDN、FabricCDN、NeoForgeCDN 主机。
4. 切换下载源或使用 auto 模式，观察是否仍是 GitHub 发布环节失败。

**Section sources**
- [loaders.rs:418-450](file://src-tauri/src/loaders.rs#L418-L450)
- [loaders.rs:454-475](file://src-tauri/src/loaders.rs#L454-L475)

### 非 1.12.2 版本范围内被拒绝

**可能原因**

Cleanroom 面向 1.12.2 生态。当实例声明的 Minecraft 版本不是 1.12.2 时，`installer_url` 与 GitHub Release 的资源选择策略可能无法产出有效安装器；部分加载器版本也会随主版本变化而变化。此外，启动器在解析失败时只会返回更通用的“安装器地址解析失败”或“没有对应安装器”，并非硬编码的“版本范围拒绝”。

**表现**

- `installer_url` 解析错误。
- 找不到合适的 `installer.jar`。
- 安装器虽然运行，但版本 JSON 中未出现 Cleanroom 相关目录，导致 `find_installed_version` 返回空。

**排查建议**

1. 把实例的 Minecraft 版本固定为 `1.12.2`。
2. 确认选择的 Cleanroom 版本与该生态匹配。
3. 安装完成后检查 `<game>/versions` 是否生成含 `cleanroom` 的目录。
4. 若仍有问题，查看返回日志中的安装器输出末尾。

**Section sources**
- [loaders.rs:540-576](file://src-tauri/src/loaders.rs#L540-L576)
- [loaders.rs:476-507](file://src-tauri/src/loaders.rs#L476-L507)
- [loaders.rs:731-765](file://src-tauri/src/loaders.rs#L731-L765)

### 图形界面模式导致安装挂起

**可能原因**

Cleanroom 安装器本身可能尝试打开 GUI。如果 Aurora 没有在支持弹窗或交互的环境里启动，安装器就会等待用户输入，表现为长时间无响应。

**处理方式**

Aurora 已经通过 `--yes` 和 `--no-gui` 主动关闭交互式行为。若仍存在界面挂起问题，可能是：

- 使用了非标准的 Cleanroom 安装器。
- 第三方代理或替换版安装器忽略该参数。
- 操作系统或终端环境无法正确处理命令行参数。
- 旧版 Cleanroom 安装器未实现相应静默开关。

建议：

1. 始终使用 `installer_url` 拉取的官方安装器。
2. 不要手动修改 `-jar installer.jar --directory <game_dir> --yes --no-gui` 这组参数。
3. 检查 Java 是否在不受干扰的控制台环境中运行。
4. 查看返回日志是否停留在“运行安装器”阶段，并结合末尾日志定位具体卡点。

**Section sources**
- [loaders.rs:604-660](file://src-tauri/src/loaders.rs#L604-L660)
- [loaders.rs:703-765](file://src-tauri/src/loaders.rs#L703-L765)

### Java 版本不足

**可能原因**

- 系统安装了过旧的 JDK。
- `instance.java_path` 指向了低版本 Java。
- 环境变量 `PATH` 中的 Java 与预期不一致。
- 安装器所需的 Forge 风格运行库需要特定 Java 版本支持。

**表现**

- 安装器启动阶段就抛出 Java 兼容性错误。
- 退出码非零，进入三次重试。
- 日志中出现 JVM、工具链或类加载相关错误。

**处理方式**

1. 在实例中明确指定合适的 Java 路径。
2. 使用 Aurora 的 Java 检测能力验证可用运行环境。
3. 保留足够磁盘空间供安装器和版本 JSON 写入。
4. 通过合并日志查看真实 Java 版本与错误信息。
5. 若失败日志包含缺失库，启动器会自动触发失败库预下载并再次尝试。

**Section sources**
- [loaders.rs:598-610](file://src-tauri/src/loaders.rs#L598-L610)
- [loaders.rs:661-765](file://src-tauri/src/loaders.rs#L661-L765)

### 安装器退出但找不到新增版本 JSON

**可能原因**

- `<game>/versions` 中没有含 `cleanroom` 的目录。
- 安装器只修改了旧版本目录而未生成新条目。
- 安装目录不是实例期望的 `<instance.directory>/game`。
- 权限不足导致 JSON 未完整写入。

**处理方式**

1. 检查实例目录下的 `game/versions` 目录。
2. 寻找名称中包含 `cleanroom` 的子目录及其同名 JSON。
3. 确认实例路径拼接到的是 `game` 子目录而非根目录。
4. 若安装过程报错但未结束，重点阅读返回日志最后 3000 字符。
5. 修复权限或目录结构后重新尝试安装。

**Section sources**
- [loaders.rs:476-507](file://src-tauri/src/loaders.rs#L476-L507)
- [loaders.rs:731-765](file://src-tauri/src/loaders.rs#L731-L765)

## 结论

Cleanroom 自动安装是 Aurora 通用加载器安装流程的一个特化分支。其核心贡献在于：

1. 在 `loader == "cleanroom"` 分支中将目标目录、静默确认和无 GUI 三个参数一并传递，满足 Cleanroom 安装器的交互模型。
2. 与 Forge/NeoForge 保持一致的前置安装库预下载策略，降低第三方 CDN 不稳定带来的安装失败。
3. 安装完成后扫描 `<game>/versions`，以目录名含 `cleanroom` 且修改时间最新的方式确定 launch version，并同步更新实例元数据。
4. 通过 HTTPS 白名单、预下载失败库、三次重试与日志聚合，把原本可能因图形界面或网络抖动而中断的体验封装成可观测、可重试的安装管线。

若 Cleanroom 安装仍未成功，应按“URL 白名单 → Java 版本 → 安装器参数 → 版本 JSON → 失败库”的顺序逐步排查。绝大多数情况下，正确的 1.12.2 实例、可用的 GitHub Release、匹配的 Java 以及未被拦截的网络是成功的关键。

**Section sources**
- [loaders.rs:540-765](file://src-tauri/src/loaders.rs#L540-L765)
- [lib.rs:840-895](file://src-tauri/src/lib.rs#L840-L895)
- [README.md:1-105](file://README.md#L1-L105)