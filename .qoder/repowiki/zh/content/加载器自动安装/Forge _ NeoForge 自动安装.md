# Forge / NeoForge 自动安装

<cite>
**本文档引用的文件**
- [lib.rs](file://src-tauri/src/lib.rs)
- [loaders.rs](file://src-tauri/src/loaders.rs)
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

本节面向希望了解本启动器如何为 Minecraft 实例自动安装 **Forge** 与 **NeoForge** 加载器的使用者与技术读者。文档聚焦以下关键行为：

- `install_inner` 中对 `loader == "forge"` / `"neoforge"` 分支的命令拼装，即 `-jar installer.jar --installClient <game_dir>`；
- Java 版本要求：通过 `find_java(..., 8)` 强制选择 Java 8；
- `build_command` 闭包在三次尝试下的重试语义；
- `installer_url` 如何获取官方安装器地址、`allowed_installer_url` 白名单校验规则；
- 下载到 `<instance>/downloads/<loader>-installer.jar` 的缓存命名策略；
- predownload 阶段对 `install_profile.json` 中 libraries 的本地预取，避免官方安装器无重试的内置下载器暴露在网络抖动下；
- 若安装失败则用 `failed_libraries_from_log` 提取 `group:artifact:version` 坐标并走 `predownload_failed_libraries`（BMCLAPI → official → Sponge → Maven Central）。

以上逻辑主要分布在 Rust Tauri 后端源码 `src-tauri/src/loaders.rs` 以及前端接口桥接 `src-tauri/src/lib.rs`。

## 项目结构

与本节主题相关的代码集中在 `src-tauri` 子工程内：

```mermaid
graph TB
    subgraph "Tauri 后端"
        A["lib.rs<br/>命令桥接"]
        B["loaders.rs<br/>安装器调度"]
        C["launch.rs<br/>Java/镜像候选"]
    end
    subgraph "实例目录"
        D["<instance>/downloads/<loader>-installer.jar"]
        E["<instance>/game/libraries/..."]
        F["<instance>/game/versions/<id>/<id>.json"]
    end
    A --> B
    B --> C
    B --> D
    B --> E
    B --> F
```

**图表来源**
- [lib.rs:3700-3760](file://src-tauri/src/lib.rs#L3700-L3760)
- [loaders.rs:3802-3830](file://src-tauri/src/loaders.rs#L3802-L3830)

**小节来源**
- [lib.rs:1-20](file://src-tauri/src/lib.rs#L1-L20)
- [lib.rs:3780-3785](file://src-tauri/src/lib.rs#L3780-L3785)

## 核心组件

本节梳理与 Forge/NeoForge 自动安装直接相关的最重要函数与其职责。

| 组件 | 文件 | 职责 |
| --- | --- | --- |
| `install_loader` | [lib.rs](file://src-tauri/src/lib.rs) | Tauri 命令入口，把请求委托给 `loaders::install` |
| `install` / `install_inner` | [loaders.rs](file://src-tauri/src/loaders.rs) | 互斥保护、白名单校验、下载安装器、运行安装器、记录结果 |
| `installer_url` | [loaders.rs](file://src-tauri/src/loaders.rs) | 根据 loader 类型拼接官方安装器 URL |
| `allowed_installer_url` | [loaders.rs](file://src-tauri/src/loaders.rs) | 校验安装器来源是否在受信任域名白名单内 |
| `prefetch_installer_libraries` / `prefetch_failed_libraries` | [loaders.rs](file://src-tauri/src/loaders.rs) | predownload 预取阶段的关键实现 |
| `failed_libraries_from_log` | [loaders.rs](file://src-tauri/src/loaders.rs) | 从安装器失败日志中提取缺失库坐标 |
| `download_to_progressing` | [loaders.rs](file://src-tauri/src/loaders.rs) | 带进度事件与 SHA-1 校验的重试下载 |
| `run_installer_with_timeout` | [loaders.rs](file://src-tauri/src/loaders.rs) | 以 900 秒超时运行安装器子进程 |

**小节来源**
- [lib.rs:3780-3785](file://src-tauri/src/lib.rs#L3780-L3785)
- [loaders.rs:3802-4200](file://src-tauri/src/loaders.rs#L3802-L4200)

## 架构总览

下图展示一次完整的 "选择加载器版本 → 自动安装" 流程，包括白名单校验、预取、重试与失败回退链路。

```mermaid
sequenceDiagram
    participant UI as "前端界面"
    participant Lib as "lib.rs install_loader"
    participant LD as "loaders::install/install_inner"
    participant H as "launch.rs candidates"
    participant FS as "本地文件系统"

    UI->>Lib: install(instance_id, loader, version)
    Lib->>LD: loaders::install(...)
    LD->>LD: 校验 loader 是否支持自动安装
    LD->>H: ensure_vanilla + resolve_download_source
    H-->>LD: 镜像候选列表
    LD->>LD: installer_url(loader, minecraft, version)
    LD->>LD: allowed_installer_url(url)
    LD->>FS: downloads/<loader>-installer.jar
    LD->>LD: 若 forge/neoforge/cleanroom 则预取 libraries
    LD->>LD: find_java(java_path, 8)
    LD->>LD: build_command(attempt) × 3
    alt 安装失败且存在缺失库
        LD->>LD: failed_libraries_from_log(log)
        LD->>LD: predownload_failed_libraries(坐标列表)
    end
    LD-->>Lib: LoaderInstallResult
    Lib-->>UI: version_id / log
```

**图表来源**
- [lib.rs:3780-3785](file://src-tauri/src/lib.rs#L3780-L3785)
- [loaders.rs:3802-4200](file://src-tauri/src/loaders.rs#L3802-L4200)
- [loaders.rs:580-700](file://src-tauri/src/loaders.rs#L580-L700)

## 详细组件分析

### `install_inner` 主流程

`install_inner` 是自动安装的编排中枢，其执行顺序可概括为：

1. 前置分流：若 `loader == "optifine"` 或 `"liteloader"`，直接返回对应专用分支；其他不识别的值会返回错误提示。
2. 读取实例元信息，定位 `<instance>/game` 目录。
3. 调用 `ensure_vanilla` 确保原版客户端 JAR 与版本 JSON 已就绪。
4. 通过 `installer_url` 取得官方安装器地址，并通过 `allowed_installer_url` 做白名单校验。
5. 将安装器下载到 `<instance>/downloads/`，文件名由 URL 路径段经 `safe_filename` 规范化后得到，默认形如 `{loader}-installer.jar`。
6. 对于 `forge` / `neoforge` / `cleanroom`，先调用预取逻辑把安装器自身声明的 libraries 准备好。
7. 通过 `crate::launch::find_java(instance.java_path.as_deref(), 8)` 选择 Java 8。
8. 使用 `build_command` 闭包构造命令，并循环最多 3 次尝试运行。
9. 若某次退出码非 0 但本次仍允许继续回退，则解析缺失库坐标并调用失败库预取。
10. 完成后通过 `find_installed_version` 反查新生成的版本 JSON，更新实例状态为 `ready`。

**小节来源**
- [loaders.rs:3802-4200](file://src-tauri/src/loaders.rs#L3802-L4200)

### `builder_command` 闭包：参数拼装与三类 loader

`build_command` 是一个闭包，接受 `attempt: u32` 参数并在每次调用时构造一条 `tokio::process::Command`，当前目录设为游戏目录。参数拼装规则如下：

| loader | 关键参数 |
| --- | --- |
| `fabric` / `legacyfabric` | `-jar installer.jar client -dir <game_dir> -mcversion <minecraft> -loader <version>` |
| `forge` / `neoforge` | `-jar installer.jar --installClient <game_dir>` |
| `cleanroom` | `-jar installer.jar --directory <game_dir> --yes --no-gui` |

对于 `forge` 与 `neoforge`，二者共用同一条命令，差异仅体现在版本号来源上，因此必须注意避免混淆两个加载器各自对应的 Maven 坐标前缀。

```mermaid
flowchart TD
    Start(["build_command(attempt)"]) --> NewCmd["new Command with java path"]
    NewCmd --> SetDir["current_dir = game_dir"]
    SetDir --> Branch{"loader 分支?"}
    Branch -->|"fabric / legacyfabric"| Fabric["-jar ... client -dir ... -mcversion ... -loader ..."]
    Branch -->|"forge / neoforge"| Forge["-jar ... --installClient <game_dir>"]
    Branch -->|"cleanroom"| Clean["-jar ... --directory ... --yes --no-gui"]
    Fabric --> Return(["返回 command"])
    Forge --> Return
    Clean --> Return
```

**图表来源**
- [loaders.rs:618-660](file://src-tauri/src/loaders.rs#L618-L660)

**小节来源**
- [loaders.rs:618-660](file://src-tauri/src/loaders.rs#L618-L660)

### Java 版本要求：`find_java(..., 8)`

在安装器运行前，代码统一调用 `crate::launch::find_java(instance.java_path.as_deref(), 8)` 定位 Java 可执行文件。第二个位置参数 `8` 表示优先选择 Java 8 系列；若用户已在实例配置中指定了 `java_path`，则从该路径出发寻找，否则走全局发现流程。这个强制约定是因为 Forge 安装器本身是以 Java 8 为目标编写的。

此外，`find_java` 的返回类型包含 `path` / `version` / `vendor` 三字段（定义于 `lib.rs`），可用于向调用方展示所选 JDK 的版本与厂商信息。

**小节来源**
- [loaders.rs:664-666](file://src-tauri/src/loaders.rs#L664-L666)
- [lib.rs:170-180](file://src-tauri/src/lib.rs#L170-L180)

### 三次尝试重试语义

安装器执行被包裹在一个显式的 `for attempt in 1..=3` 循环中，内部借助 `run_installer_with_timeout` 完成：

- 每个尝试都会发送 `"运行安装器"` 进度事件，并把 `attempt` 作为已下载/总数的一部分上报。
- 单次尝试有 900 秒超时上限：官方安装器的网络请求没有超时控制，连接僵死时进程不会自行结束，因此此处兜底终止进程，并把已捕获的部分输出带回以便诊断。
- 若尝试成功则立即跳出循环；若失败则累积日志到 `combined_log` 并进入 `last_error`，继续下一次尝试。
- 当本次退出码非 0 但尚未耗尽尝试次数时，代码会从日志中提取失败库坐标并执行 `predownload_failed_libraries`，随后把补充日志追加进总日志再重试。
- 第 3 次失败后会把最后一次输出保存到 `output`，最终整体退出码非 0 时会返回包含最近 3000 行日志的错误信息。

这种设计把 "临时性网络问题" 和 "真正的安装失败" 区分开来：前者可以通过补充缺失库后重试恢复，后者则需要用户介入。

```mermaid
flowchart TD
    Loop(["for attempt in 1..=3"]) --> Run["run_installer_with_timeout(build_command(attempt))"]
    Run --> Ok{"执行成功?"}
    Ok -->|"是"| Success["保存 output 并 break"]
    Ok -->|"否"| Log["累计到 combined_log + last_error"]
    Log --> More{"还有尝试次数?"}
    More -->|"是"| Extract["failed_libraries_from_log(log)"]
    Extract --> Prefetch{"有缺失库?"}
    Prefetch -->|"是"| Retry["predownload_failed_libraries(...)<br/>追加日志后继续下一轮"]
    Prefetch -->|"否"| Wait["直接进入下一轮"]
    Retry --> Loop
    Wait --> Loop
    More -->|"否"| Final["保存最后一次 output"]
    Success --> Exit(["返回 output"])
    Final --> Exit
```

**图表来源**
- [loaders.rs:668-780](file://src-tauri/src/loaders.rs#L668-L780)

**小节来源**
- [loaders.rs:668-780](file://src-tauri/src/loaders.rs#L668-L780)

### `installer_url`：官方安装器地址解析

`installer_url` 按 loader 类型分派，具体行为如下：

- `fabric` / `legacyfabric`：请求 `meta.fabricmc.net/v2/versions/installer`（或 legacyfabric 对应站点）解析稳定版条目，优先取 `url` 字段；若不存在则退回 `maven.fabricmc.net/net/fabricmc/fabric-installer/{version}/fabric-installer-{version}.jar`。
- `forge`：静态拼出 `https://maven.minecraftforge.net/net/minecraftforge/forge/{minecraft}-{version}/forge-{minecraft}-{version}-installer.jar`。
- `neoforge`：静态拼出 `https://maven.neoforged.net/releases/net/neoforged/neoforge/{version}/neoforge-{version}-installer.jar`。
- `cleanroom`：请求 GitHub Releases API，匹配名字以 `installer.jar` 结尾的资源并取 `browser_download_url`。
- 其他 loader：返回错误 "该加载器不支持自动安装"。

需要特别指出的是，`forge` 分支使用的是 `{minecraft}-{version}` 的双段式命名（Minecraft 大版本前缀 + Forge 补丁号），而 `neoforge` 只用 NeoForge 发布版本本身（例如 21.1.0），两者不可混用——这正是文档目标中提到 "NeoForge 与 Forge 参数混淆" 问题的根因所在。

```mermaid
flowchart LR
    U["installer_url(loader, minecraft, version)"] --> C{"loader"}
    C -->|"fabric"| F["meta.fabricmc.net/v2/versions/installer"]
    C -->|"forge"| G["maven.minecraftforge.net/net/minecraftforge/forge/{mc}-{version}/..."]
    C -->|"neoforge"| N["maven.neoforged.net/releases/.../neoforge-{version}-installer.jar"]
    C -->|"cleanroom"| K["GitHub releases 查找 installer.jar"]
    C -->|"其它"| E["返回错误"]
```

**图表来源**
- [loaders.rs:520-610](file://src-tauri/src/loaders.rs#L520-L610)

**小节来源**
- [loaders.rs:520-610](file://src-tauri/src/loaders.rs#L520-L610)

### `allowed_installer_url` 白名单校验

所有来自 `installer_url` 的地址都必须经过 `allowed_installer_url` 校验，否则直接拒绝并提示 "安装器来源不在官方白名单内"。校验规则为：

1. URL 必须是 HTTPS 协议；
2. host 必须属于受信任域集合之一：
   - `maven.fabricmc.net`
   - `maven.legacyfabric.net`
   - `maven.minecraftforge.net`
   - `maven.neoforged.net`
   - `github.com`
   - `objects.githubusercontent.com`
   - 以 `.forgecdn.net` 结尾的任意二级域
   - 以 `.fabricmc.net` 结尾的任意二级域
   - 以 `.neoforged.net` 结尾的任意二级域
   - 以 `.minecraftforge.net` 结尾的任意二级域

该规则同时服务于两处入口：`loaders.rs` 中的 `installer_url` 路径，以及 `lib.rs` 中 `download_loader_installer` 命令所接受的 URL。后者还额外限定 URL 长度上限为 512 MiB。

```mermaid
flowchart TD
    In["allowed_installer_url(url)"] --> Parse{"URL 可解析?"}
    Parse -->|"否"| Deny["返回 false"]
    Parse -->|"是"| Scheme{"scheme == https ?"}
    Scheme -->|"否"| Deny
    Scheme -->|"是"| Host{"host 在白名单?"}
    Host -->|"是"| Allow["返回 true"]
    Host -->|"否"| Deny
```

**图表来源**
- [loaders.rs:612-640](file://src-tauri/src/loaders.rs#L612-L640)
- [lib.rs:3540-3560](file://src-tauri/src/lib.rs#L3540-L3560)

**小节来源**
- [loaders.rs:612-640](file://src-tauri/src/loaders.rs#L612-L640)
- [lib.rs:3540-3560](file://src-tauri/src/lib.rs#L3540-L3560)

### 下载缓存命名策略

安装器文件始终落入实例根目录下的 `downloads/` 子目录，完整路径为 `<instance>/downloads/<file_name>`。文件名生成顺序为：

1. 从 URL 的路径段取出最后一段（即 `path_segments().last()`）；
2. 经 `safe_filename` 清洗非法字符（只保留便携式字符）；
3. 若上述步骤失败，回退为 `{loader}-installer.jar`。

由于该文件名是硬编码缓存键，重复安装同一 loader 同一版本号会自动复用已有文件，无需重复下载。这与 `lib.rs` 中 `download_loader_installer` 的命令也完全一致，从而保证两条路径落盘位置相同。

```mermaid
flowchart TD
    Url["安装器 URL"] --> Segments["URL.path_segments().last()"]
    Segments --> Safe{"safe_filename 成功?"}
    Safe -->|"是"| Name["downloads/<name>"]
    Safe -->|"否"| Fallback["downloads/{loader}-installer.jar"]
```

**图表来源**
- [loaders.rs:560-600](file://src-tauri/src/loaders.rs#L560-L600)

**小节来源**
- [loaders.rs:560-600](file://src-tauri/src/loaders.rs#L560-L600)
- [lib.rs:3520-3560](file://src-tauri/src/lib.rs#L3520-L3560)

### predownload 阶段：绕过官方安装器的弱下载器

对于 `forge` / `neoforge` / `cleanroom`，在安装器启动之前会执行一次预取：

- 使用 zip crate 打开安装器 JAR，找到名为 `install_profile.json` 的条目；
- 若不存在则该条目说明这不是 Forge 系安装器，直接跳过预取；
- 从顶层 `libraries` 数组中提取每个条目的 `downloads.artifact.url`、`downloads.artifact.path` 及可选的 `sha1`；
- 针对每个库判断目标文件 `<game_dir>/libraries/<path>` 是否已存在且哈希有效：
  - 提供了 `sha1` 时使用 `file_sha1` 比较实际摘要；
  - 未提供则仅检查存在性；
  - 有效则跳过，无效才真正下载；
- 下载目标文件路径由 `game_dir.join("libraries").join(path)` 决定，与 Forge/NeoForge 安装器写入的位置一致；
- 下载过程走 `download_to_progressing`，会遍历 `launch::candidates` 产出的全部候选源（含镜像），对每个地址独立重试，并携带 `loader-progress` 进度事件。

这一机制的价值在于：Forge/NeoForge 官方安装器自带的下载器没有重试也没有超时，遇到网络抖动就卡住；预先把它要用的库全部拉到本地后，安装器见到哈希匹配的本地文件就会直接跳过下载，从而彻底规避这一弱点。

```mermaid
flowchart TD
    S(["prefetch_installer_libraries(installer, game_dir, source)"]) --> Open["打开安装器 JAR"]
    Open --> HasProfile{"含 install_profile.json ?"}
    HasProfile -->|"否"| Skip["直接返回"]
    HasProfile -->|"是"| Parse["读取 libraries 数组"]
    Parse --> ForEach["逐个库"]
    ForEach --> Target["target = game_dir/libraries/path"]
    Target --> Valid{"文件存在且 hash 有效?"}
    Valid -->|"是"| Next["下一个库"]
    Valid -->|"否"| Cand["launch::candidates(url, source, minecraft)"]
    Cand --> Down["download_to_progressing(逐个源重试)"]
    Down --> Next
    Next --> Done(["完成"])
```

**图表来源**
- [loaders.rs:120-200](file://src-tauri/src/loaders.rs#L120-L200)

**小节来源**
- [loaders.rs:120-200](file://src-tauri/src/loaders.rs#L120-L200)

### 失败回退：`failed_libraries_from_log` 与 `predownload_failed_libraries`

当安装器在某次尝试中以非 0 状态退出、但尚未耗尽 3 次机会时，系统会从已收集的日志中解析缺失库列表：

- `failed_libraries_from_log` 在日志中搜索 `These libraries failed to download` 标记片段，之后逐行读取剩余行，提取每一行的坐标字符串；
- 返回形式为 `group:artifact:version[:classifier]`，便于下游还原为 maven 相对路径 `group/artifact/version/artifact-version.classifier.jar`；
- 若提取出的坐标集合非空，则逐项触发 `predownload_failed_libraries`，并向 UI 推送 `"预下载缺失库"` 进度；
- 失败库的来源优先级遵循代码注释中的顺序：BMCLAPI → official → Sponge → Maven Central，即先从 BMCLAPI 聚合接口找坐标对应产物，找不到再回退到官方仓库、Sponge 仓库与 Maven Central。

这个回退链的意义在于：即使某个 CDN 或镜像站出现部分缺失，也能通过多级源补全，显著降低首次安装失败的概率。

```mermaid
flowchart TD
    Fail["安装器退出码非 0"] --> Check{"还有重试次数?"}
    Check -->|"否"| EndFail["最终失败"]
    Check -->|"是"| Extract["failed_libraries_from_log(log)"]
    Extract --> Empty{"为空?"}
    Empty -->|"是"| Retry["直接重试"]
    Empty -->|"否"| Fetch["predownload_failed_libraries(坐标列表)"]
    Fetch --> Sources{"源优先级"}
    Sources --> B["BMCLAPI"]
    Sources --> O["official"]
    Sources --> S["Sponge"]
    Sources --> M["Maven Central"]
    B --> Added["补充缺失库并追加日志"]
    O --> Added
    S --> Added
    M --> Added
    Added --> Retry
```

**图表来源**
- [loaders.rs:700-780](file://src-tauri/src/loaders.rs#L700-L780)
- [loaders.rs:1270-1307](file://src-tauri/src/loaders.rs#L1270-L1307)

**小节来源**
- [loaders.rs:700-780](file://src-tauri/src/loaders.rs#L700-L780)
- [loaders.rs:1270-1307](file://src-tauri/src/loaders.rs#L1270-L1307)

## 依赖关系分析

安装流程涉及的模块耦合关系如下：

```mermaid
graph TB
    Lib_rs["lib.rs<br/>install_loader / download_loader_installer"]
    Loaders_rs["loaders.rs<br/>install / install_inner / installer_url / failed_libraries_from_log"]
    Launch_rs["launch.rs<br/>find_java / candidates / ensure_vanilla"]
    FS["文件系统<br/>downloads / game/libraries / versions"]

    Lib_rs --> Loaders_rs
    Loaders_rs --> Launch_rs
    Loaders_rs --> FS
    Launch_rs --> FS
```

**图表来源**
- [lib.rs:3780-3785](file://src-tauri/src/lib.rs#L3780-L3785)
- [loaders.rs:520-780](file://src-tauri/src/loaders.rs#L520-L780)
- [loaders.rs:3802-4200](file://src-tauri/src/loaders.rs#L3802-L4200)

**小节来源**
- [lib.rs:3780-3785](file://src-tauri/src/lib.rs#L3780-L3785)
- [loaders.rs:520-780](file://src-tauri/src/loaders.rs#L520-L780)

## 性能考量

- 预取阶段只做存在性与 SHA-1 判定，命中即跳过，因此重复安装基本不会产生网络开销；
- `download_to_progressing` 对每个候选地址都独立重试，配合 `launch::candidates` 产生的镜像候选链，在单个地址断流时能快速切换到下一条，避免整体阻塞；
- 安装器子进程统一设置 `kill_on_drop(true)`，当用户关闭界面导致任务取消时不会被遗留在后台成为僵尸进程；
- 单次安装器执行上限为 900 秒，防止因网络拥塞导致的长期占用；
- 总日志截断为尾部 8000 字符返回，兼顾可读性与会话传输体积。

[本节为通用指导，不涉及特定文件分析]

## 故障排查指南

### 官方安装器被墙或 CDN 无法访问

表现：安装器下载长时间卡在 0 进度或始终返回同一地址的错误。

解决思路：

1. 确认下载源配置已通过 `resolve_download_source` 映射到可用镜像；所有下载都经过 `download_bytes_retry` 的多地址轮换。
2. 检查 `allowed_installer_url` 白名单是否覆盖了目标 host；若使用了自定义域名需先纳入白名单才能放行。
3. 对于 Forge/NeoForge，预取阶段已经把 `install_profile.json` 中的 libraries 提前拉到本地，因此只要镜像侧资源可达，安装器本身无需再承担大规模下载。
4. 若仍失败，查看日志中的 `--- 第 N 次尝试 ---` 分段，通常能看到是哪一层候选源返回了错误。

**小节来源**
- [loaders.rs:200-290](file://src-tauri/src/loaders.rs#L200-L290)
- [loaders.rs:612-640](file://src-tauri/src/loaders.rs#L612-L640)

### NVIDIA 显卡驱动冲突导致卡死

表现：安装器能启动、开始写文件，但最终进程停滞且不退出，直到达到 900 秒超时。

原因：官方安装器在某些显卡驱动下会出现渲染/DLL 初始化阻塞，表现为永不退出的子进程。

解决思路：

1. 900 秒超时会在达到上限后主动终止进程并返回已收集的输出，日志中会提示 `{what}超时（{} 秒未完成，已终止），日志：{tail_log(...)}`；
2. 可在启动 Java 时追加 JVM 参数禁用图形相关初始化，或在驱动异常的系统上先行更新/回滚驱动；
3. 若确认为驱动问题，可在实例配置中指定一个不含 GPU 交互的 JVM 运行时路径，让 `find_java(..., 8)` 直接使用该 Java。

**小节来源**
- [loaders.rs:60-115](file://src-tauri/src/loaders.rs#L60-L115)
- [loaders.rs:664-666](file://src-tauri/src/loaders.rs#L664-L666)

### NeoForge 与 Forge 参数混淆

表现：选择正确版本号却报版本不存在或 404。

原因：两者 URL 模板不同——Forge 使用 `{minecraft}-{version}` 双段式名称，NeoForge 只用 NeoForge 自身版本号；两者 `loader_versions` 中的前缀过滤也不同（NeoForge 会通过 `neoforge_prefix` 按 1.20.2/20.4.21 等前缀裁剪）。

解决思路：

1. 不要手动拼接 URL，一律通过 `installer_url` 与 `loader_versions` 返回的 `installer_template` 获得；
2. NeoForge 的安装器地址不含 `neoforge-<mc>-` 这类前缀，若手工替换为 Forge 风格 URL 必然 404；
3. 若仍出错，建议通过 UI 重新选择该 Minecraft 版本对应的 NeoForge 版本列表项，而不是复制 Forge 页面上的版本号。

**小节来源**
- [loaders.rs:520-610](file://src-tauri/src/loaders.rs#L520-L610)

### 版本不匹配报错

常见表现：提示 OptiFine 版本不匹配、LiteLoader 最高支持限制、或 "安装器完成，但没有找到新生成的版本 JSON"。

排查要点：

- Forge/NeoForge 安装成功后会调用 `find_installed_version` 扫描 `<game_dir>/versions`，通过名称包含条件匹配新写的 JSON，并按修改时间选最新者；若没找到则说明安装器未产生符合预期的 version JSON。
- OptiFine 会强校验名字必须以 `OptiFine_<minecraft>_` 开头，否则会直接返回 `OptiFine 版本 {name} 不匹配 Minecraft {minecraft}`。
- LiteLoader 会显式检查官方元数据中是否存在目标 Minecraft 节点，超出 1.12.2 的上限会直接报错。
- 若出现 "版本清单中找不到版本 {version}" 之类的错误，通常是 `ensure_vanilla` 获取 Mojang manifest 时失败了，检查网络连通性或镜像配置。

**小节来源**
- [loaders.rs:640-700](file://src-tauri/src/loaders.rs#L640-L700)
- [loaders.rs:780-900](file://src-tauri/src/loaders.rs#L780-L900)

## 结论

本项目的 Forge / NeoForge 自动安装方案围绕三条主线设计：**白名单约束**（`allowed_installer_url`）、**预取兜底**（`install_profile.json` 的 libraries 预拉取 + 失败时的 `predownload_failed_libraries` 多级回退）、以及**超时可观测**（900 秒超时 + 三段日志 + 最大 3 次尝试）。三者共同作用，使得原本容易受网络抖动与官方安装器弱下载器影响的安装流程变得稳健可诊断。

对于使用者而言，最需要记住的三个实践要点是：

1. 始终让系统自己解析安装器 URL，不要手工构造，以避开 Forge/NeoForge 两套截然不同的命名规则；
2. 保持 `downloads/<loader>-installer.jar` 缓存不被外力强删，以获得重复安装零开销的效果；
3. 遇到安装卡住先看是否有 900 秒超时日志，再结合 `--- 第 N 次尝试 ---` 分段定位到底是网络层还是驱动层问题。

[本节为总结性内容，不涉及特定文件分析]