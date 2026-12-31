# 内置 Java 运行时

<cite>
**本文引用的文件**
- [src-tauri/src/runtime.rs](file://src-tauri/src/runtime.rs)
- [src-tauri/src/launch.rs](file://src-tauri/src/launch.rs)
- [src-tauri/src/lib.rs](file://src-tauri/src/lib.rs)
- [src/api.ts](file://src/api.ts)
- [src/App.tsx](file://src/App.tsx)
</cite>

## 目录

1. [引言](#引言)
2. [设计目标与边界](#设计目标与边界)
3. [数据来源：Mojang 的 javaRuntime 清单](#数据来源mojang-的-javaruntime-清单)
4. [磁盘布局与缓存归属](#磁盘布局与缓存归属)
5. [三档策略与判定顺序](#三档策略与判定顺序)
6. [下载计划与安全边界](#下载计划与安全边界)
7. [落盘后自检](#落盘后自检)
8. [并发、命令与前端契约](#并发命令与前端契约)
9. [与镜像层的复用关系](#与镜像层的复用关系)
10. [实测数据](#实测数据)
11. [已知取舍](#已知取舍)
12. [测试覆盖](#测试覆盖)
13. [结论](#结论)

## 引言

`runtime.rs` 负责让启动器在**本机没有 Java、或已安装的 Java 版本不符合游戏要求**时也能把 Minecraft 拉起来。它的做法是按 Mojang 官方 `javaRuntime` 产品清单，下载原版启动器使用的同一份精简 JRE，缓存到数据目录下的 `runtime/`，再把其中的 `bin/java`（Windows 下为 `bin/java.exe`）交给启动管线使用。

需要澄清的是，这套机制并不是「用 Rust 运行 Minecraft」。Java 字节码始终由 JVM 执行，改变的只是 **JVM 由谁提供**——从「依赖用户机器上碰巧装了什么」变成「由启动器按 MC 版本的要求准备一份匹配的执行环境」。

## 设计目标与边界

- **不引入第三方 JDK**。数据源与原版启动器完全一致，拿到的是 Mojang 随各版本发布并调优过的运行时，而不是重新分发的 Adoptium / Temurin，从而避免额外的授权与供应链负担。
- **失败不得阻断启动**。清单换址、镜像抖动、磁盘不足、安全软件拦截等任一情况，都必须退回「继续使用系统 Java 或提示安装 Java」这条原有路径，而不是让启动彻底卡死。
- **长期复用**。缓存要能躲过「清除游戏缓存」操作，下载一次之后长期有效。
- **零新依赖**。清单中每个文件都有 `raw` 与 `lzma` 两个变体，本实现只取 `raw`：省下的带宽不到 25%，代价却是必须引入 lzma 解码器，而仓库现有的压缩能力只有 `zip` 与 `flate2`/gzip。

**Section sources**
- [src-tauri/src/runtime.rs:1-24](file://src-tauri/src/runtime.rs#L1-L24)
- [src-tauri/src/runtime.rs:24-46](file://src-tauri/src/runtime.rs#L24-L46)

## 数据来源：Mojang 的 javaRuntime 清单

版本 JSON 里只声明需求，不含文件列表，形如 `javaVersion` 中的 `component` 与 `majorVersion` 字段。真正的文件清单放在一个按平台组织的产品索引里，常量 `RUNTIME_INDEX` 固定指向该 `all.json`。整体链路是：

```mermaid
flowchart TD
    Start["读取版本 JSON"] --> Need["得到 component 与 majorVersion"]
    Need --> Index["GET RUNTIME_INDEX<br/>all.json[os][component]"]
    Index --> Ref["manifest_ref 选取条目"]
    Ref --> Pick{"progress >= 100 ?"}
    Pick -->|是| UseEntry["选该条目"]
    Pick -->|否| Best["退而选 progress 最大者"]
    UseEntry --> Manifest["GET manifest.url"]
    Best --> Manifest
    Manifest --> Files["manifest_files 解析 files 映射"]
    Files --> Plan["plan 生成下载计划"]
    Plan --> Download["并行下载 + SHA-1 校验"]
    Download --> SelfCheck["spawn java -version 自检"]
    SelfCheck --> Marker["写入 .aurora-runtime.json"]
```

**Diagram sources**
- [src-tauri/src/runtime.rs:21-21](file://src-tauri/src/runtime.rs#L21-L21)
- [src-tauri/src/runtime.rs:159-234](file://src-tauri/src/runtime.rs#L159-L234)
- [src-tauri/src/runtime.rs:354-465](file://src-tauri/src/runtime.rs#L354-L465)

要点如下：

- **平台键**（`os_key`）把 `(os, arch)` 映射成 Mojang 清单里的键：`windows-x64`、`windows-x86`、`windows-arm64`、`linux`、`linux-i386`、`mac-os`、`mac-os-arm64`。表里还存在 `gamecore` 这个伪平台，其条目列表为空；某些组件在部分平台是空数组（例如 `windows-arm64` 的 `jre-legacy`），必须视为「该平台没有这份运行时」而非错误。`current_os_key` 直接读编译期常量推导当前平台。
- **灰度优先级**（`manifest_ref`）：同一组件可能有多个灰度条目，优先取 `availability.progress >= 100` 的那条，否则退而取 `progress` 最大的那条。此外要求 `manifest.url` 以 `https://` 开头，版本名缺失时用 `unknown` 兜底。
- **文件映射**（`manifest_files`）：`manifest.json` 只有一个以正斜杠相对路径为键的 `files` 对象。函数只收 `type == "file"`、存在 `downloads.raw`、且 `raw.url` 为 `https://`、带 `raw.sha1` 的条目，并按相对路径排序以保证日志与测试稳定。文件本体走内容寻址重定向（`piston-data.mojang.com/v1/objects/<sha1>/<name>`）。
- **组件名到主版本的兜底映射**（`component_for_major`）：`0..=8 → jre-legacy`、`9..=16 → java-runtime-alpha`、`17..=20 → java-runtime-gamma`、`21..=24 → java-runtime-delta`、`25+ → java-runtime-epsilon`。设置页只暴露常用的三个（`COMPONENTS`）：Java 21、Java 17、Java 8。
- **版本名到主版本解析**（`major_from_name`）：需要能吃下 `21.0.13.1-1`、`17.0.21.1-1`、`16.0.1.9.1`、`8u51-cacert462b08`、`1.8.0_51`。其中 `1.` 前缀那一代要往后取第二段数字。

**Section sources**
- [src-tauri/src/runtime.rs:21-71](file://src-tauri/src/runtime.rs#L21-L71)
- [src-tauri/src/runtime.rs:91-104](file://src-tauri/src/runtime.rs#L91-L104)
- [src-tauri/src/runtime.rs:159-234](file://src-tauri/src/runtime.rs#L159-L234)

## 磁盘布局与缓存归属

```mermaid
graph TB
    DataDir["<数据目录>/runtime/"]
    OsDir["<os key>/<br/>例 windows-x64/ 或 linux/"]
    CompDir["<component>-<sanitized version>/<br/>例 java-runtime-delta-21.0.13.1-1/"]
    Bin["bin/java(.exe)<br/>交给启动管线的入口"]
    Modules["lib/modules<br/>约 62 MiB，体积大头"]
    MarkerFile[".aurora-runtime.json<br/>Marker：组件/版本/主版本/文件数/字节/来源/时间"]
    DataDir --> OsDir
    OsDir --> CompDir
    CompDir --> Bin
    CompDir --> Modules
    CompDir --> MarkerFile
```

**Diagram sources**
- [src-tauri/src/runtime.rs:284-322](file://src-tauri/src/runtime.rs#L284-L322)
- [src-tauri/src/runtime.rs:324-362](file://src-tauri/src/runtime.rs#L324-L362)

目录结构为 `<数据目录>/runtime/<os>/<component>-<version>/`。其中：

- `component_dir` 拼出组件目录，`sanitize_version` 保证远端字符串不会污染路径：只保留 `[A-Za-z0-9._-]`、截断到 48 字符，且目录名始终带 `<component>-` 前缀，因此即使版本名含特殊字符也拼不出跨层的路径段。
- 同一组件的历史版本目录会并存，`installed_dir` 选取 `installed_at` 最新、且 `bin/java`（Windows 为 `java.exe`）真实存在的那一份，因此 Mojang 轮换运行时后不会误用旧目录。
- `.aurora-runtime.json` 是 Marker，记录组件、版本、主版本、文件数、字节数、来源与安装时间。写入采用「先写 `.tmp` 再 rename」的原子模式，避免中断留下半份 JSON。
- 该缓存不会被「清除游戏缓存」删除：`cache.rs` 的清理目标只包含 `shared/assets` 与 `inst/game/assets`，`runtime/` 不在其中。这正是把缓存放在 `runtime/` 而不是紧挨 `libraries/` 的原因——下载一次即可长期复用。

**Section sources**
- [src-tauri/src/runtime.rs:284-362](file://src-tauri/src/runtime.rs#L284-L362)

## 三档策略与判定顺序

`RuntimeMode` 来自设置里的 `runtime_mode`，`normalize_runtime_mode` 会把无法识别的值一律折成 `auto`：

| 取值 | 行为 |
|---|---|
| `auto`（默认） | 系统 Java 满足要求就用系统的；`find_java` 失败时才尝试下载内置运行时 |
| `managed` | 先解析内置运行时并作为首选路径，忽略系统 Java |
| `off` | 只用系统 Java，绝不下载 |

判定顺序写在 `launch.rs::prepare` 中，整体优先级如下：

```mermaid
flowchart TD
    Start["进入 prepare"] --> Preferred{"实例手动指定了 java ?"}
    Preferred -->|是| UsePreferred["直接使用指定的 java"]
    Preferred -->|否| ModeCheck{"mode == managed ?"}
    ModeCheck -->|是| TryManaged["ensure_java 下载内置运行时<br/>成功则作为首选路径"]
    ModeCheck -->|否| FindSys["find_java 查系统 Java"]
    TryManaged --> FindSys
    FindSys --> SysOk{"找到且版本满足 ?"}
    SysOk -->|是| Done["使用该 Java"]
    SysOk -->|否| AutoAllowed{"未指定 java 且 mode != off ?"}
    AutoAllowed -->|是| FallbackDownload["ensure_java 兜底下载"]
    AutoAllowed -->|否| ReturnError["返回原报错"]
    FallbackDownload --> Recheck["对下载结果再跑 find_java 校验"]
    Recheck --> OkDone["使用内置 Java"]
    FallbackDownload -.下载失败.-> ReturnError
```

**Diagram sources**
- [src-tauri/src/launch.rs:1302-1380](file://src-tauri/src/launch.rs#L1302-L1380)

即：**实例手动指定的 java > managed 的内置运行时 > 系统 Java > auto 兜底下载 > 原有报错**。三个关键细节：

1. **用户钉住的 Java 永远优先**。当 `java_preferred.is_some()` 时，既不抢占（不进 managed 分支），也不在失败时回退到内置下载——用户显式指定的东西不应被悄悄替换掉。
2. **兜底下载失败退回原错误**。`ensure_java` 报错时把原因写进日志，然后返回 `find_java` 的原始错误（形如「请安装 Java 17/21 或在实例中指定 java.exe」），保证旧行为的提示是可操作的，新链路不能让启动变得更难懂。
3. **下载完还要再验一次**。拿到 `bin/java` 后再走一遍 `find_java(Some(&java), required_java)`，防止「文件在下、跑不起来」的半残状态被当成成功。

**Section sources**
- [src-tauri/src/runtime.rs:47-70](file://src-tauri/src/runtime.rs#L47-L70)
- [src-tauri/src/launch.rs:1302-1380](file://src-tauri/src/launch.rs#L1302-L1380)

## 下载计划与安全边界

`plan()` 把清单条目转换成启动管线现成的 `DownloadItem`，并顺带做三件事：

- **路径安全（`safe_rel`）**：拒绝以 `/` 开头、含 `:` 或 `\` 的键，以及任何 `..` 段，同时过滤空段与 `.`；其余原样保留。清单来自远端，等同于不可信输入，实测清单里确实存在 `../escape` 这类形状的路径，必须被丢弃。
- **跳过无关条目（`SKIP_PREFIXES`）**：`lib/ct.sym`（javac 的类型符号表）与 `lib/src.zip`（JDK 源码）跑游戏用不到，直接跳过。
- **统计保留字节数**：用于「正在下载内置运行时 …（约 N MiB）」这类进度文案。

目录项（`type == "directory"`）不需要显式创建，`try_download_stream` 在写文件前会自动 `create_dir_all(parent)`。此外，组件名会进入目录名，因此 `ensure_java` 在进入联网流程前先校验组件名只含 ASCII 字母数字、`-`、`_`，非法名在联网之前就被拒绝。`apply_executable_bits` 只在 unix 生效，按清单的 `executable: true` 补 `0o755`；Windows 上没有可执行位概念，直接跳过。

**Section sources**
- [src-tauri/src/runtime.rs:106-131](file://src-tauri/src/runtime.rs#L106-L131)
- [src-tauri/src/runtime.rs:236-276](file://src-tauri/src/runtime.rs#L236-L276)
- [src-tauri/src/runtime.rs:394-465](file://src-tauri/src/runtime.rs#L394-L465)
- [src-tauri/src/runtime.rs:467-487](file://src-tauri/src/runtime.rs#L467-L487)

## 落盘后自检

下载完成不等于能跑。`ensure_java` 在写完全部文件后立刻用 `launch::java_major(&java)` 真实 spawn 一次 `java -version`：

- 解析不出主版本 → 报「下载完成但无法运行 <path>，请改用系统 Java」，**不写 Marker**，下次会重来；
- 主版本低于要求 → 单独报错，不允许低版本冒充；
- 通过后才写 Marker。

入口取的是 `bin/java(.exe)` 而**不是 `javaw`**（`java_bin_name`）：启动器的日志面板与崩档检测依赖读取子进程 stdout，`javaw` 没有输出。

命中缓存时也要探一次：仅当 `marker.major >= required` 且 `java -version` 仍返回 `>= required` 才算可用，否则视作损坏并重新下载。`runtime_status` 里的 `working` 字段就是这个自检结果，界面上显示成「可用 / 自检失败」。

**Section sources**
- [src-tauri/src/runtime.rs:284-322](file://src-tauri/src/runtime.rs#L284-L322)
- [src-tauri/src/runtime.rs:394-465](file://src-tauri/src/runtime.rs#L394-L465)

## 并发、命令与前端契约

安装与删除共用一把串行锁 `install_mutex`，防止设置页按钮和启动流程同时写同一个目录。**必须是 `tokio::sync::Mutex`**：安装流程跨 `.await` 持锁，若用 `std::sync::MutexGuard` 会让 `#[tauri::command]` 的 async fn future 不满足 `Send`，编译期就会在 `ResultFutureTag::future` 处报错。

| 命令 | 说明 |
|---|---|
| `runtime_status` | 返回 `RuntimeOverview`：平台键、是否支持、当前策略、根目录、总占用、已装列表、三个候选组件 |
| `runtime_install(component)` | 主动下载，进度走 `runtime-progress` 事件（`{component, line}`）；只接受 `COMPONENTS` 白名单里的名字 |
| `runtime_remove(component)` | 删除该组件全部版本目录，返回释放字节数 |

`runtime_status` 是 async 命令——它的自检要 spawn 几次 `java -version`，放主线程会卡住设置页。`remove_component` 同样先获取串行锁，删除后返回累计释放的字节数；若没有任何匹配的缓存目录则返回错误。

前端契约位于 `api.ts` 的 `RuntimeInfo` / `RuntimeOverview` / `RuntimeProgressEvent` 类型与对应方法。设置页（`App.tsx` 的「内置 Java 运行时」区块）负责：进入页面拉一次概览、监听 `runtime-progress` 显示当前行、按 `supported`、`runtimeBusy`、`option.installed && option.working`、`runtimeMode === "off"` 四条件禁用按钮、下载与删除后重新拉概览、`runtime_mode` 随「保存启动设置」一起提交；并在 `useEffect(..., [settings])` 里同步服务端值，避免保存后被旧值覆盖。

**Section sources**
- [src-tauri/src/runtime.rs:552-586](file://src-tauri/src/runtime.rs#L552-L586)
- [src-tauri/src/runtime.rs:588-671](file://src-tauri/src/runtime.rs#L588-L671)
- [src/api.ts](file://src/api.ts)
- [src/App.tsx](file://src/App.tsx)

## 与镜像层的复用关系

国内加速不需要新代码：`launch::mirror_url` / `mirror_url_at` 已经覆盖 `launchermeta.mojang.com`、`piston-meta.mojang.com` 与 `piston-data.mojang.com/v1/objects/*`（按路径直传镜像）。`fetch_json` 与文件下载都走 `launch::candidates(url, source, "")` 的候选顺序，镜像 4xx 立即换下一个地址重试。`source` 由 `launch::resolve_download_source` 解析（带 10 分钟缓存），因此内置运行时的源选择与游戏资源下载保持同一套判定。

```mermaid
sequenceDiagram
    participant UI as "设置页 App.tsx"
    participant Cmd as "runtime_install"
    participant Mirror as "resolve_download_source"
    participant RT as "ensure_java"
    participant Launch as "launch::download_all"
    participant FS as "数据目录"

    UI->>Cmd: runtime_install(component)
    Cmd->>Mirror: 解析下载源（10 分钟缓存）
    Mirror-->>Cmd: source
    Cmd->>RT: ensure_java(root, proxy, source, ...)
    RT->>RT: fetch_json(all.json → manifest.json)
    RT->>Launch: download_all(items, source)
    Launch->>FS: 并行下载 + SHA-1 校验
    RT->>RT: spawn java -version 自检
    RT->>FS: 写入 .aurora-runtime.json
    RT-->>Cmd: bin/java 路径
    Cmd-->>UI: RuntimeInfo
```

**Diagram sources**
- [src-tauri/src/runtime.rs:354-465](file://src-tauri/src/runtime.rs#L354-L465)
- [src-tauri/src/runtime.rs:588-671](file://src-tauri/src/runtime.rs#L588-L671)

**Section sources**
- [src-tauri/src/runtime.rs:354-392](file://src-tauri/src/runtime.rs#L354-L392)
- [src-tauri/src/runtime.rs:588-671](file://src-tauri/src/runtime.rs#L588-L671)

## 实测数据

以下为 2026-12-25 在本机（windows-x64）跑通完整链路的记录：

| 项目 | 数值 |
|---|---|
| 清单条目 | 402 个文件 + 82 个目录 |
| 原始体积 | 95.8 MiB（`raw`）；`lzma` 变体合计 72.3 MiB |
| 跳过 | `lib/ct.sym` 10.2 MiB |
| 实际下载 | 401 个文件 / marker 记录 89,773,706 字节 |
| 版本 | `21.0.13.1-1` → `openjdk version "21.0.13.1" 2026-11-17 LTS` |
| 端到端耗时 | 125 s（含逐文件 SHA-1 与 `java -version` 自检） |
| 二次调用 | 命中缓存，日志出现「使用内置运行时 java-runtime-delta（Java 21，已缓存）」，不联网 |

体积大头：`lib/modules` 62,149,462、`bin/server/jvm.dll` 14,056,800、`lib/ct.sym` 10,715,138（已跳过）、`bin/awt.dll` 1,498,936。

顺带踩出的通用问题见「并行下载、SHA-1 校验与断流重试」的原子写入约定一节：`.aurora.part` 若用 `with_extension` 生成，`bin/java.exe` 与 `bin/java.dll` 会抢同一个临时文件——`javaRuntime` 清单里正好有 5 对这样的同主名文件（`java`、`jimage`、`jpackage`、`conf/security/java.policy|java.security`、`lib/jvm.dll|jvm.cfg`）。

**Section sources**
- [src-tauri/src/runtime.rs:394-465](file://src-tauri/src/runtime.rs#L394-L465)

## 已知取舍

- `RUNTIME_INDEX` 的哈希是硬编码的。Mojang 轮换指针后 `all.json` 会 404，此时 `auto` 模式只是退回系统 Java 的原有提示，不影响启动；更新常量即可恢复。
- 不做增量升级：新版运行时需要重新下载全部文件，只保留最新目录（旧目录由「删除」按钮清理）。
- 不裁剪 `lib/modules`。理论上 jlink 能再切掉一大块，但那是 Mojang 自己组装的运行时，动了就要为兼容性负责。
- `smoke_launch` 的上下文 `runtime_root: None`，冒烟检查仍只看系统 Java，避免冒烟过程触发大文件下载。
- Linux / macOS 分支按清单实现了 `executable` 位与平台键映射，但未在真机跑过完整下载。

**Section sources**
- [src-tauri/src/runtime.rs:21-21](file://src-tauri/src/runtime.rs#L21-L21)
- [src-tauri/src/runtime.rs:467-487](file://src-tauri/src/runtime.rs#L467-L487)

## 测试覆盖

`runtime.rs` 的离线用例（不需要网络）：

| 用例 | 断言 |
|---|---|
| `os_key_covers_shipped_targets` | 平台键映射，含 `linux/aarch64 → None` |
| `major_parses_mojang_version_names` | 五种官方版本名格式 |
| `manifest_ref_prefers_fully_available_entry` | 优先 `progress == 100` 的灰度条目 |
| `safe_rel_blocks_traversal_and_absolute_paths` | `..`、`/etc/passwd`、`C:\...` 全部拒绝 |
| `plan_skips_compiler_data_and_bad_paths` | 5 条 fixture 里保留 `bin/java.exe` + `lib/modules`，字节合计 62,634,496 |
| `sanitize_version_keeps_dir_names_plain` | `../x` → `.._x`，且 `component_dir` 结果仍在 root 内 |
| `marker_roundtrip_and_listing` | marker 读写、列表、损坏目录的删除与二次删除报错 |
| `runtime_mode_and_components` | 策略解析与组件兜底映射 |
| `ensure_java_rejects_bad_component_names_offline` | 非法组件名在联网之前就被拒绝 |
| `live_runtime_install_smoke`（`#[ignore]`） | 真实下载 + SHA-1 + `java -version` + `find_java(Some(内置), 21)` 命中 + 缓存快路径 |

**复跑联网用例的命令与宿主平台 os 键选择规则**

所有涉及安装路径与清理路径的用例，目录键统一取自 `current_os_key()`，与生产代码走的 `<data>/runtime/<os>/<component>-<version>` 保持一致（生产侧在 `list_installed`、`disk_bytes`、`remove_component` 等处均如此）。这解决了 Linux runner 上「fixture 写到 `<root>/linux`，而删除步骤又回到宿主平台 `os` 键找不到目录」的问题——二者现在同源推导，不再硬编码 `windows-x64`。

| 命令 | 适用场景 |
|---|---|
| `cargo test --offline --manifest-path src-tauri/Cargo.toml` | 只跑无需网络的离线用例集合 |
| `cargo test --offline --manifest-path src-tauri/Cargo.toml --ignored live_runtime_install_smoke --nocapture` | 复跑真实下载闭环用例（首次约 85 MiB）；它通过 `current_os_key()` 决定落在哪个平台目录，Linux runner 自动落到 `linux` 分支，Windows runner 落到 `windows-x64` 分支，无需手工改 os 参数 |

注意区分两类验证：

- 只断言离线逻辑（`sanitize_version`、`safe_rel`、`manifest_ref`、`installed_dir`、`remove_component` 等）完全不需要联网，可直接用上面的 `cargo test --offline` 全量运行。
- 真正验证「下载到 `<data>/runtime/<os>/…` 并能够被 `remove_component` 正确定位删除」的闭环，需要跑 `--ignored live_runtime_install_smoke`。该用例的 `root` 固定在 `temp_dir()/aurora-runtime-live`，缓存保留供复跑命中；它内部调用 `list_installed`、`disk_bytes`、`remove_component` 这些均基于 `current_os_key()` 的定位函数，因此对任意平台都能找到正确的目录键。

**Section sources**
- [src-tauri/src/runtime.rs:672-960](file://src-tauri/src/runtime.rs#L672-L960)

## 结论

内置 Java 运行时把「JVM 由用户提供」升级为「JVM 由启动器按 MC 版本要求准备」，其核心是把 Mojang 官方清单（`all.json` → `manifest.json` → 逐文件 sha1）翻译成一套受严格安全约束的下载计划，并在落盘后通过真实的 `java -version` 自检确认产物可用。设计上坚持三条底线：不引入第三方 JDK、失败退回原有可操作路径、缓存长期复用而不随清缓存丢失。配合 `managed` / `auto` / `off` 三档策略与串行锁保护的安装/删除命令，既满足了「没装 Java 也能玩」的目标，又保留了用户手动指定 Java 的绝对控制权。