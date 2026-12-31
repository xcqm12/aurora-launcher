# 启动管线与 JVM 运行时选择

<cite>
**本文引用的文件**
- [lib.rs](file://src-tauri/src/lib.rs)
- [launch.rs](file://src-tauri/src/launch.rs)
- [loaders.rs](file://src-tauri/src/loaders.rs)
- [runtime.rs](file://src-tauri/src/runtime.rs)
- [jre-pack.py](file://scripts/jre-pack.py)
- [aurora-android-jre-index.json](file://server/distribution-site/download/runtimes/android/aurora-android-jre-index.json)
</cite>

## 目录

1. [引言](#引言)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [关键流程详解](#关键流程详解)
6. [依赖关系分析](#依赖关系分析)
7. [性能考量](#性能考量)
8. [故障排查指南](#故障排查指南)
9. [结论](#结论)

## 引言

Aurora Launcher 的启动过程并不是简单地“找到 Java 并执行主类”，而是一套由配置驱动的参数组装流程：实例声明了游戏版本、加载器、Java、堆内存等元数据，应用级设置提供默认行为，最终由启动管线把全部来源合并成一条可以直接交给操作系统的 `java` 命令。

本主题聚焦以下两部分相互衔接的行为：

- **参数拼装**：根据启动管线、JVM 优化开关、GC 预设、内存设置和额外参数生成完整的命令行。
- **运行时选择**：在实例指定 Java、系统 Java、Mojang 官方内置 JRE 与 Android Termux 打包 JDK 之间做决策；当两者都不满足最低版本要求时再触发相应安装或下载流程。

需要特别说明的是，`find_java(preferred, required)` 并不承担“找不到就自动下载”的职责——它只负责在当前候选里选出符合要求的路径。真正的“自动兜底下载”发生在 `prepare` 中捕获该函数返回的错误之后。这种分层使“路径匹配策略”和“网络安装策略”可以各自独立演进。

本文关注的边界包括：

- 两种启动管线模式的区别与适用场景。
- `AppSettings` 中 JVM 相关字段的含义与取值规则。
- `LaunchContext` 新增长度内字段 `runtime_root` 与 `runtime_mode` 的作用范围。
- `JavaRuntime` 结构与对外探测 API。
- native 模式下 JVM 参数判定顺序，以及 compat 模式的遗留行为差异。
- `javaVersion.component` 如何决定内置运行时的组件名。
- `auto / managed / off` 三种运行时策略的触发条件。
- Android Termux OpenJDK 重打包脚本 `jre-pack.py` 的行为，以及 `aurora-android-jre-index.json` 在分发站中的位置与作用。
- 最终进程命令如何由 `java_path`、`memory_mb`、`minecraft_version` 共同决定。
- 各层校验失败时的回退策略。

## 项目结构

Aurora Launcher 使用 Tauri + Rust 作为桌面层后端，前端通过 `tauri::command` 暴露能力；启动逻辑集中在 Rust 侧，避免前端直接构造命令行。Android 平台则依赖独立的 Python 打包脚本，从 Termux OpenJDK deb 中抽取二进制、重写 `.so` 的 `DT_RUNPATH`，并按 ABI 产出可下载的 JRE zip。

```mermaid
graph TB
    App["应用设置<br/>AppSettings"]
    Instance["实例定义<br/>Instance"]
    Settings["设置保存与归一化"]
    LaunchCtx["启动上下文<br/>LaunchContext"]
    Pipeline["启动管线<br/>Pipeline"]
    Prepare["准备阶段<br/>prepare"]
    Spawn["进程启动<br/>spawn"]
    FindJava["系统 JVM 查找<br/>find_java"]
    Runtime["内置运行时<br/>ensure_java"]
    Loader["加载器安装<br/>loaders"]
    JrePack["Android JDK 重打包<br/>jre-pack.py"]
    Index["android 运行时代码索引<br/>aurora-android-jre-index.json"]

    App --> Settings
    Instance --> LaunchCtx
    Settings --> LaunchCtx
    LaunchCtx --> Pipeline
    Pipeline --> Prepare
    FindJava --> Prepare
    Runtime --> Prepare
    Prepare --> Spawn
    Loader --> FindJava
    JrePack --> Index
    Index --> Runtime
```

图中新增了对内置运行时模块 `runtime.rs` 与 Android 重打包流程的引用。应用级设置仍包含 `launch_pipeline`、`jvm_optimize`、`jvm_gc`、`extra_jvm_args`、`extra_game_args` 与新的 `runtime_mode`；每个实例声明自己的 `java_path`、`memory_mb`、`minecraft_version`、`loader`。

本节不直接分析具体函数体，仅展示模块协作关系。

## 核心组件

### 应用级设置：`AppSettings`

`AppSettings` 是用户可见的全局配置模型。它同时承担三个职责：

1. 持久化当前应用偏好。
2. 为新的 `LaunchContext` 提供默认行为。
3. 在保存时完成字段归一化与合法性约束。

需要重点关注的 JVM 与内置运行时字段如下。

| 字段 | 类型 | 默认值 | 作用 |
|---|---:|---|---|
| `launch_pipeline` | `String` | `native` | 选择原生快速管线或兼容旧版逻辑。 |
| `jvm_optimize` | `bool` | `true` | 是否在 native 管线中注入预置 JVM 调优参数和固定初始堆。 |
| `jvm_gc` | `String` | `g1` | GC 预设，取值为 `g1`、`zgc`、`off`。 |
| `extra_jvm_args` | `String` | 空 | 以空白分隔追加到 JVM 参数末尾。 |
| `extra_game_args` | `String` | 空 | 以空白分隔追加到游戏参数末尾。 |
| `runtime_mode` | `String` | `auto` | 控制是否优先使用内置 Mojang 官方运行时。 |

`launch_pipeline` 的注释明确指出：`native` 是 Rust 原生快速管线，`compat` 用于沿用旧逻辑并在出现问题时做对比回退。`jvm_optimize` 有明确语义约束——仅 native 管线生效。`jvm_gc` 通过默认函数返回 `"g1"`，并通过保存时的归一化逻辑过滤非法输入。`extra_jvm_args` 与 `extra_game_args` 保存在调用栈前端的 `trim()`，保留空白分隔语义，但不接受单个含空格的多词块。

`runtime_mode` 的合法值由 `normalize_runtime_mode` 归一化为枚举：`managed` 表示只要目标版本的 JSON 提供了运行时组件就优先使用内置 JRE；`off` 表示完全使用系统 Java；其他所有值（包括空字符串）都会落为 `auto`。默认值是 `auto`，即只在系统 Java 不满足要求时才尝试下载内置运行时。`save_settings` 中不再直接使用原始字符串，而是用 `runtime_mode_value(normalize_runtime_mode(&settings.runtime_mode))` 写入磁盘，保证读回后仍是合法键。

**小节引用**
- [lib.rs:70-165](file://src-tauri/src/lib.rs#L70-L165)
- [lib.rs:137-145](file://src-tauri/src/lib.rs#L137-L145)
- [lib.rs:204](file://src-tauri/src/lib.rs#L204)
- [lib.rs:4555-4565](file://src-tauri/src/lib.rs#L4555-L4565)

### 运行时策略表：`auto / managed / off`

`Managed` 与 `Off` 都显式匹配，其余输入统一落到 `Auto`。这一“宽入窄出”的设计让前端误填的字符串不会阻止启动，也不会静默改变策略；未识别的值被视为“按最低要求先使用系统 Java”。

| `runtime_mode` | 归一结果 | 对启动期的影响 |
|---|---|---|
| `auto` | `Auto` | 先按策略与用户首选查找 Java；只有 `find_java` 返回错误时才进入兜底下载流程。 |
| `managed` | `Managed` | 若实例没有手动指定 `java_path`，则在首次准备时尝试确保对应组件的内置 JRE 可被 `find_java` 识别。 |
| `off` | `Off` | 不走内置运行时，即使兜底分支命中也立即返回原有错误。 |
| 其它任意值 | `Auto` | 安全降级，等价于默认策略。 |

需要强调一个容易误解的点：**`managed` 不是“无条件安装内置运行时”**。它在 `prepare` 中对 `ctx.java` 做了前置判断：如果实例已经显式指定 `java_path`，就不会抢占用户的选择，更不会因此强制下载或替换。这条保护避免了老玩家为特定模组锁定的 JDK 被 Aurora 覆盖。

此外，`runtime_mode` 与 `runtime_root` 必须同时工作：前者是策略描述，后者是下载的落盘根目录（`<data>/runtime`）。如果 `runtime_root` 为 `None`，`managed` 分支会跳过内置运行时尝试，`off` 分支也没有实质变化。这保证了仅靠外部代码（例如测试或特殊入口）无法绕过策略语义。

**小节引用**
- [runtime.rs:56-70](file://src-tauri/src/runtime.rs#L56-L70)
- [launch.rs:1320-1330](file://src-tauri/src/launch.rs#L1320-L1330)

### 启动上下文中的运行时字段

`LaunchContext` 把 UI 设置与实例信息组合起来，其中与本机运行时相关的两个新字段改变了早期“只查系统 Java”的行为。

| 字段 | 位置 | 含义 |
|---|---|---|
| `pipeline` | 已有 | 原生管线或兼容模式。 |
| `jvm_optimize` | 已有 | 原生管线内的 JVM 调优开关。 |
| `jvm_gc` | 已有 | 收集器预设。 |
| `extra_jvm_args` | 已有 | native 管线附加的 JVM 参数。 |
| `extra_game_args` | 已有 | native 管线附加的游戏参数。 |
| `runtime_root` | 新增 | `<data>/runtime` 目录；`None` 表示不使用内置运行时缓存。 |
| `runtime_mode` | 新增 | `auto / managed / off` 策略键。 |

这两个新增字段是向后兼容的可选字段。`LoadContext` 在构建时从 `AppSettings` 读取，但外部入口也可以传 `None`；`prepare` 会在访问前用 `as_deref()` 解包，从而既支持完整应用调用，也支持冒烟测试。

`smoke_launch` 是一个面向外部工具的稳定入口，它刻意把 `runtime_root` 设为 `None` 且把 `runtime_mode` 硬编码为 `"auto"`。这样 smoke 测试不会因为后台首次下载内置 JRE 而挂起，也不会在共享数据目录下写缓存。这是一个有意的设计取舍：冒烟验证的目标是“参数拼装能否跑通”，而不是“能否成功拉取几十 MB 的文件”。

`smoke` 异步包装会复用同一个 `prepare`，因此上述限制会真实作用于 smoke 链路；调用方无需关心这些细节。

**小节引用**
- [launch.rs:28-69](file://src-tauri/src/launch.rs#L28-L69)
- [lib.rs:7062-7120](file://src-tauri/src/lib.rs#L7062-L7120)

### JVM 发现与版本要求

JVM 发现分为两部分：

1. `detect_java`：对外展示的探测命令，只检查系统 PATH 中的 `java`。
2. `find_java(preferred, required)`：实际启动期查找逻辑。

`find_java` 的处理流程如下：

1. 收集候选路径。
2. 对这些候选逐个探测主要版本号。
3. 若一个可执行的 Java 都没有，直接返回错误，提示需要 Java 17/21，或者在实例中指定 `java.exe`。
4. 如果用户显式指定首选路径：
   - 比较路径字符串是否一致；
   - 优先返回满足 `required` 的版本；
   - 若不满足，不会自动切换到更高版本的首选项，因为首选项语义是“用户使用指定运行时”。
5. 否则按精确匹配要求的主版本优先。
6. 再按大于要求主版本的候选，选取最小较高版本。
7. 以上都不满足时，列出所有已检测到的 Java 并给出报错信息。

这说明：

- 实例指定的 `java_path` 不是“绝对必须”，但如果可用且版本足够就会被优先采用。
- `required` 来自版本 JSON 的 `javaVersion.majorVersion`，缺省为 `17`。
- 版本发现错误不会静默降级到不符合要求的 JVM，因此错误信息中会附带所有检测到的 JDK 路径。

`collect_java_candidates`、`probe_java_map` 是辅助实现：前者汇总候选路径，后者统一探测主版本并把结果缓存进哈希表。两者都被 `find_java` 复用，避免重复调用系统命令。

**小节引用**
- [launch.rs:1040-1082](file://src-tauri/src/launch.rs#L1040-L1082)
- [launch.rs:938-975](file://src-tauri/src/launch.rs#L938-L975)

### 运行时发现与版本要求的更新流程

随着内置运行时的引入，“找到 Java”已经不只是扫描 PATH，而是一个多分支决策。下图展示了从版本 JSON 解析到最终选定 `java` 的完整路径。

```mermaid
flowchart TD
    Start(["开始 prepare"]) --> ReadJson["读取版本 JSON<br/>mainClass / arguments / javaVersion"]
    ReadJson --> Required["确定 required_major<br/>缺省 17"]
    Required --> Component{"javaVersion.component 是否为空"}
    Component -->|否| UseComponent["使用该组件名"]
    Component -->|是| Guess["按 major 猜<br/>component_for_major"]
    UseComponent --> Mode["归一化 runtime_mode"]
    Guess --> Mode
    Mode --> HasUserPath{"是否指定 java_path？"}
    HasUserPath -->|是| KeepUser["保持用户指定为首选"]
    HasUserPath -->|否| ManagedCheck{"策略为 managed？"}
    ManagedCheck -->|是| TryEnsure["ensure_java(root)<br/>命中则作为首选"]
    ManagedCheck -->|否| SkipEnsure["跳过内置运行时"]
    KeepUser --> FindJava
    TryEnsure --> FindJava["find_java(preferred, required)"]
    SkipEnsure --> FindJava
    FindJava --> Found{"是否找到满足要求的 Java"}
    Found -->|是| ReportOk["记录已使用的 Java"]
    Found -->|否| CanFallback{"有 runtime_root<br/>且非 off 且未指定用户路径？"}
    CanFallback -->|是| AutoDownload["ensure_java(root)<br/>按相同组件下载"]
    CanFallback -->|否| ReturnErr["返回原错误"]
    AutoDownload --> RetryFind["再次 find_java(Some(内置), required)"]
    RetryFind --> Valid{"能通过 java_major 校验？"}
    Valid -->|是| ReportOk
    Valid -->|否| FallbackErr["报错改用系统 Java"]
```

关键点有三条：

第一，**`javaVersion.component` 是组件选择的权威来源**。新版版本清单中的 Mojang 运行时条目带有 `java-runtime-delta`、`java-runtime-gamma`、`jre-legacy` 这类内部名称，因此应优先使用。老版本 JSON 缺失该字段时，`component_for_major` 按主版本落在不同区间：

| 主版本范围 | 猜测组件 | 目标 JDK |
|---|---|---|
| 0..=8 | `jre-legacy` | Java 8 |
| 9..=16 | `java-runtime-alpha` | Java 9–16 |
| 17..=20 | `java-runtime-gamma` | Java 17–20 |
| 21..=24 | `java-runtime-delta` | Java 21–24 |
| 其他 | `java-runtime-epsilon` | 未知，仅占位 |

第二，**`managed` 是在 `find_java` 之前介入的首选增强，而不是“替代方案”**。它会先调用 `ensure_java` 拿到本地路径，把它赋给 `preferred`，随后仍然交给 `find_java` 做权限校验和 `java_major` 验证。这样下载好的目录一旦能被 `bin/java` 探测出来，就不会再走兜底分支。

第三，**兜底下载发生在 `find_java` 失败处，且受三条条件限制**：`runtime_root` 不为 `None`；`runtime_mode` 不是 `off`；实例没有指定 `java_path`。三者任一为假，错误直接向上传播。这意味着 `managed` 与“找不到系统 Java”是两个正交路径：前者只是主动争取优先路径，后者才是真正被迫下载。

`runtime.rs` 中的 `ensure_java` 本身也有较严格的防护：

- 组件名必须是非空的 ASCII 字母数字加 `-`、`_`，防止把远端不可信字段当作目录名。
- 平台必须能在 `os_key` 中映射，不支持的平台直接报错而非静默降级。
- 若已存在相同组件目录且 `installed_at` 对应的 `bin/java` 能解析出 `major >= required_major`，就直接复用，不联网。
- 校验不通过时报告“内置运行时校验失败，重新下载…”，而不是误用残留文件。
- 下载完成后还要执行 `launcher::java_major` 二次自检，失败才报错，避免产生一份“清单下载成功但 bin/java 损坏”的目录。
- 写入标记时使用 `.aurora-runtime.json.tmp` 临时文件 + rename 原子替换，降低跨进程并发写入的风险。

**图引用**
- [launch.rs:1280-1400](file://src-tauri/src/launch.rs#L1280-L1400)
- [runtime.rs:56-70](file://src-tauri/src/runtime.rs#L56-L70)
- [runtime.rs:12-31](file://src-tauri/src/runtime.rs#L12-L31)
- [runtime.rs:485-620](file://src-tauri/src/runtime.rs#L485-L620)

### Android Termux OpenJDK 重打包与运行时索引

除 Windows 与 Linux 的 Mojang 官方运行时外，Android 平台的 Aurora 还需要一套能在移动设备上运行的 OpenJDK。这部分不在 `runtime.rs` 的 `all.json` 流程中，而是由构建阶段的 `scripts/jre-pack.py` 从 Termux apt 仓库抓取 deb，再重打包成可直接分发的 JRE zip。

`jre-pack.py` 的核心设计如下：

| 环节 | 实现方式 | 意义 |
|---|---|---|
| 输入 JDK | `AURORA_JDK` 环境变量，默认 `openjdk-21`，也可写 `openjdk-25`。 | Termux 仓库同时持有多个大版本，换大版本只需修改这个变量。 |
| 版本编号 | 从 Termux 包的 `Version` 字段剥离 debian revision，例如 `21.0.13.1-c1` → `21.0.13.1`。 | 产物名里的 `javaVersion` 随 JDK 大版本与发布号一起变化，方便缓存键唯一。 |
| 工作目录 | `AURORA_JRE_WORK`，默认 `C:\aurora-android\jre`。 | 避免 CI 与工作机互相覆盖缓存。 |
| 包来源 | `https://mirrors.tuna.tsinghua.edu.cn/termux/apt/termux-main/`。 | 固定镜像源便于复现。 |
| 依赖库 | `libiconv`、`libjpeg-turbo`、`zlib`、`littlecms`、`libandroid-shmem`、`libandroid-spawn`、`libandroid-sysv-semaphore`、`alsa-lib`、`libc++`。 | 只拉运行期需要的动态库，减少 zip 体积。 |
| 输出布局 | zip 根下 `java/<原版 jvm 目录>` + `libs/<so>`。 | 保留 JDK 相对目录形状，JLI 可推导 `java.home`。 |
| 依赖库存放 | `libs/` 单独放根，而不是继续嵌套 JDK 目录。 | App 侧只需额外增加一条 dlopen 搜索路径。 |
| `DT_RUNPATH` 改写 | 遍历 ELF 段表，找到 `DT_STRTAB` + `DT_RUNPATH`/`DT_RPATH`，在原缓冲区内写入 `$ORIGIN` 起始的新字符串。 | Termux 原生编译的二进制带绝对 `/usr/lib/...`，不能简单改 `LD_LIBRARY_PATH`，必须在二进制内留正确的相对路径。 |
| 文件名 | 形如 `aurora-android-jre-{JAVA_MAJOR}-{arch}.zip`。 | 由命令行第一个参数 `out_name` 拼接，`main` 中自动取 `aarch64` 与 `arm` 两组 ABI。 |
| 元数据 | 每个归档写 `abi`、`java`、`javaVersion`、`zip`、`bytes`、`sha256`、`files`。 | 由上层聚合到分发站索引文件，供 App 端按 ABI + 大版本挑选。 |
| 中间索引 | 每次运行产出 `index-part.json`。 | 构建流水线负责把这些片段合并进 `aurora-android-jre-index.json`。 |

RUNPATH 改写是该脚本的关键。`.so` 原本指向 Termux 的绝对路径，而 Aurora 会把解压后的内容放进自定义目录，因此需要在 `.dynstr` 中原位覆写。脚本使用 `runpath_pos(blob)` 定位字符串偏移与预算长度，然后从 `RUNPATH_VALUES` 表取出改写值；表中没有的目录会用通用回退规则补全。由于只能往原缓冲区写，新值超长时会打印告警并保留原始字符串，而不是越界修改 ELF。未被识别的目录会进入 `unexpected`，没有 RUNPATH 的纯 ELF 会进入 `bare`，最终都以日志形式报告，不中断打包。

`main` 对传入的 ABI 列表求 SHA256，并把每条记录追加到 `index-part.json`。构建流程最终生成的 `server/distribution-site/download/runtimes/android/aurora-android-jre-index.json` 由若干次 `python scripts/jre-pack.py <abis>` 的结果组成，其典型字段为：

| 字段 | 含义 |
|---|---|
| `abi` | `aarch64` 或 `arm`，决定 Android CPU 架构匹配。 |
| `java` | JDK 主版本号，如 `21`、`25`。 |
| `javaVersion` | 从 deb 版本号去 revision 后的运行时报头，如 `21.0.13.1`。 |
| `zip` | 文件名，形如 `aurora-android-jre-21-aarch64.zip`。 |
| `bytes` | 压缩包字节数，用于客户端进度显示与完整性判断。 |
| `sha256` | zip 摘要，供 App 解压前校验。 |
| `files` | zip 内成员数量，可用于比对构建一致性。 |

`aurora-android-jre-index.json` 位于分发站 `download/runtimes/android/` 路径下，该目录同时承担两类职责：

1. **元数据路由**：App 端依据 `abi`、`java` 与当前设备 ABI 挑选对应条目。
2. **物理分发**：每个条目引用的 `aurora-android-jre-{java}-*.zip` 同样挂在同一目录下，由静态服务器按路径直出。

需要注意，`jre-pack.py` 产出的 `index-part.json` 只是增量片段，不是最终索引；发布脚本应将其合并进 `aurora-android-jre-index.json`，并同步上传同名 zip。部署环境不应直接运行该脚本，因为它会通过网络抓取 TERMUX 二进制、改写 ELF 段表，属于构建产物生产步骤。

**小节引用**
- [jre-pack.py:1-60](file://scripts/jre-pack.py#L1-L60)
- [jre-pack.py:61-120](file://scripts/jre-pack.py#L61-L120)
- [jre-pack.py:121-200](file://scripts/jre-pack.py#L121-L200)
- [jre-pack.py:201-260](file://scripts/jre-pack.py#L201-L260)
- [jre-pack.py:261-342](file://scripts/jre-pack.py#L261-L342)
- [aurora-android-jre-index.json](file://server/distribution-site/download/runtimes/android/aurora-android-jre-index.json)

### 对外 JVM 探测快照：`JavaRuntime`

`JavaRuntime` 是面向前端展示的轻量描述对象，字段为：

| 字段 | 类型 | 含义 |
|---|---|---|
| `path` | `String` | 当前被发现的 Java 可执行入口。 |
| `version` | `String` | `-version` 输出中与版本相关的原始行。 |
| `vendor` | `String` | 供应商标签，系统扫描结果标注为 `system`。 |

`detect_java` 是一个 tauri command：它尝试调用外部 `java -version`，从标准错误流中筛选包含 `version` 的行，并将结果封装为单一 `JavaRuntime`。如果 `java` 不可用，则返回空数组。该 API 更偏前端自检用途；实际的启动期 JVM 选择走的是内部的 `find_java`。

需要注意的是：`JavaRuntime` 并不参与真正的路径匹配与版本提升选择，它只是对外展示的探测快照。

**小节引用**
- [lib.rs:210-221](file://src-tauri/src/lib.rs#L210-L221)
- [lib.rs:986-1005](file://src-tauri/src/lib.rs#L986-L1005)

### 启动上下文与管线枚举

`LaunchContext` 是把 UI 设置与实例信息组合起来的中转结构，其中与本文主题有关的字段包括：

- `pipeline`
- `jvm_optimize`
- `jvm_gc`
- `extra_jvm_args`
- `extra_game_args`
- `runtime_root`
- `runtime_mode`
- `java`
- `memory_mb`
- `version_id`
- `username`、`uuid`、`access_token`、`client_id`、`xuid`
- `mainClass`、`arguments`、`logging` 等由版本 JSON 提供的数据。

`Pipeline` 是一个内部二元枚举，只有 `Native` 与 `Compat`。`pipeline_of` 的判定点很严格：只有完全等于字符串 `compat` 时才进入兼容模式；其余值都视为原生模式。这是一个防御性默认：即使前端写入脏值，也不会静默掉到未知分支，而是回到性能更好的原生管线。

本节关注配置如何进入准备阶段，以及两个管线分支在参数构建阶段的分流点。

**小节引用**
- [launch.rs:28-69](file://src-tauri/src/launch.rs#L28-L69)
- [launch.rs:1263-1290](file://src-tauri/src/launch.rs#L1263-L1290)

### 准备结果：`Prepared`

`Prepared` 表示一次成功准备的启动任务，只包含三项可直接传给进程的元数据：

| 字段 | 类型 | 含义 |
|---|---|---|
| `java` | `PathBuf` | 最终选定的 JVM 可执行路径。 |
| `args` | `Vec<String>` | 已拼接完毕的全部命令行参数。 |
| `cwd` | `PathBuf` | 游戏进程的工作目录，通常是实例目录。 |

这种设计让“参数拼装”和“进程启动”解耦：`prepare` 只做诊断友好的装配，`spawn` 只负责操作系统层面的创建。

**小节引用**
- [launch.rs:69-73](file://src-tauri/src/launch.rs#L69-L73)

## 架构总览

下面的总览图展示了从应用设置到最终命令的关键跳转。

```mermaid
sequenceDiagram
    participant UI as "界面层"
    participant Lib as "应用设置与指令集"
    participant Ctx as "启动上下文"
    participant Launch as "启动管线"
    participant Jvm as "JVM 发现"
    participant Runtime as "内置运行时"
    participant Pack as "Android 打包与索引"
    participant OS as "操作系统"

    UI->>Lib: "读写应用设置"
    Lib-->>UI: "归一化后的 AppSettings"
    UI->>Lib: "触发启动或测试启动"
    Lib->>Ctx: "合并实例与应用设置"
    Lib->>Launch: "传入 LaunchContext"
    Launch->>Jvm: "按 java_path 与 required 查找"
    alt 查找失败且允许兜底
        Launch->>Runtime: "ensure_java(runtime_root, component)"
        Runtime-->>Jvm: "下载并校验 bin/java"
        note over Runtime,Pack: Android 产物来自 download/runtimes/android/<br/>aurora-android-jre-index.json
    end
    Jvm-->>Launch: "选定 java 路径"
    Launch->>Launch: "按管线、GC、内存与参数拼装 args"
    Launch-->>Lib: "返回 Prepared"
    Lib->>OS: "以 java + args 创建进程"
    OS-->>Lib: "输出与退出码"
```

本图为概念性工作流；它映射的实际入口位于 `prepare`、`find_java`、`ensure_java`、`spawn`，以及应用层对 `AppSettings` 与 `Instance` 的合并。Android 侧的重打包流程则位于构建阶段，与运行时启动期的 `find_java` 彼此解耦。

## 关键流程详解

### JVM 参数拼装主流程

`prepare` 是本次讨论的核心。它的执行顺序可以概括为八个阶段：

1. 建立带超时和代理的 HTTP client。
2. 解析 `download_source`，并在 `"auto"` 下记录实际来源。
3. 将 `ctx.pipeline` 解析为 `Pipeline` 枚举。
4. 加载版本 JSON，得到 `mainClass`、`javaVersion`、`arguments`、`logging`。
5. 计算 `required_java`，并以 `javaVersion.component` 为准，缺省则 `component_for_major(required_java)`。
6. 根据 `runtime_mode` 与 `ctx.java` 决定是否提前调用 `ensure_java`。
7. 调用 `find_java(preferred, required_java)`。
8. 若失败且允许兜底，则尝试下载内置运行时并重试一次 `find_java`。

最后一段才是真正的参数拼接：基础 JVM 属性 → 认证 agent → 优化区段 → 堆参数 → 主类 → 游戏参数 → 额外参数。

**小节引用**
- [launch.rs:1280-1400](file://src-tauri/src/launch.rs#L1280-L1400)

### native 管线的参数判定顺序

原生管线是默认管线，也是参数拼装的主要目标。它在 `prepare` 尾部先建立基础参数，再根据以下顺序处理优化、GC、堆、额外 JVM 参数、主类和游戏参数。

#### 第一步：基线参数与认证代理

在最终拼接开始前，管线会从版本 JSON 中读取主类、`arguments.game`、`arguments.jvm`、`logging.client` 等。认证部分通过 agent 形式附加；未启用时不注入。这些步骤发生在管线分支之前，因此兼容模式和原生模式都会看到相同的基础参数。

#### 第二步：收集器冲突清理与 GC 预设注入

这是 `jvm_optimize` 的核心判断点。只有当 `pipeline == Native` 且 `jvm_optimize == true` 时，才会执行：

1. 调用 `gc_preset_args(jvm_gc, required_java)`。
2. 移除已有参数中的已知收集器开关，避免与预设冲突。
3. 按去重判断追加预设参数。
4. 追加 `extra_jvm_args`。
5. 追加固定初始堆参数。

#### 第三步：`extra_jvm_args` 的追加位置

`extra_jvm_args` 只在 native 模式且启用 JVM 优化时追加到预设之后、堆参数之前。这一点很重要：它的位置决定了它能覆盖或补充哪些 JVM 选项，但不会影响 `-Xmx`、`-Xms` 的顺序。

#### 第四步：堆参数

堆参数有两个出口：

- native 模式且启用优化：调用 `heap_args(memory_mb)`，同时生成 `-Xmx` 与 `-Xms`。
- 其他情况：仅追加 `-Xmx memory_mb.max(512)`，即不使用固定的初始堆策略。

`heap_args` 的规则如下：

| 输入内存 | `-Xmx` | `-Xms` 计算方式 | 说明 |
|---|---:|---|---|
| 小于 512 | 至少 512M | 不小于 512M | 防止设置过小导致 JVM 拒绝。 |
| 4096 | 4096M | 4096/2=2048M | 符合 512..2048 区间。 |
| 32768 | 32768M | 仍上限到 2048M | 大内存场景避免启动期频繁扩容。 |
| 1024 | 1024M | 512M | 小内存场景下减少首次扩容压力。 |

#### 第五步：主类与游戏参数

随后依次追加：

- 版本 JSON 中的主类；缺失时报错“版本 JSON 缺少 mainClass”。
- `arguments.game` 中的结构化参数，或旧格式 `minecraftArguments`。
- `extra_game_args`，但该追加只发生在 native 模式。
- 全屏模式下追加 `--fullscreen`。

#### 第六步：返回值

最终返回 `Prepared { java, args, cwd }`，不包含实例 ID、用户名或下载状态。这样上层只需要关心“可立即执行的对象”。

```mermaid
flowchart TD
    Base["读取版本 JSON<br/>主类、游戏参数、日志配置"] --> Branch{"管线是 native 且开启 JVM 优化？"}
    Branch -->|否| LegacyHeap["仅设置 -Xmx"]
    Branch -->|是| Preset["查询 GC 预设"]
    Preset --> CleanCollectors["移除已有收集器标志"]
    CleanCollectors --> AddPreset["追加 GC 预设"]
    AddPreset --> ExtraJvm["追加 extra_jvm_args"]
    ExtraJvm --> HeapFixed["追加 -Xmx 与 -Xms"]
    LegacyHeap --> MainClass["追加主类"]
    HeapFixed --> MainClass
    MainClass --> GameArgs["追加 game 参数或 legacy 参数"]
    GameArgs --> ExtraGame{"管线是 native"}
    ExtraGame -->|是| AppendExtraGame["追加 extra_game_args"]
    ExtraGame -->|否| End
    AppendExtraGame --> Fullscreen{"是否全屏"}
    Fullscreen -->|是| AddFullscreen["追加 --fullscreen"]
    Fullscreen -->|否| End
    AddFullscreen --> End(["返回 Prepared"])
```

**小节引用**
- [launch.rs:1171-1176](file://src-tauri/src/launch.rs#L1171-L1176)
- [launch.rs:1188-1192](file://src-tauri/src/launch.rs#L1188-L1192)
- [launch.rs:1730-1800](file://src-tauri/src/launch.rs#L1730-L1800)

### GC 预设判定规则

`gc_preset_args` 是 JVM GC 选择的核心决策函数。它不解析任意 GC 名，只接受有限集合。

| `jvm_gc` | 行为 | 是否需要更高 JDK |
|---|---|---|
| `g1` | 追加 G1 完整预设集合。 | 不需要超出正常 Minecraft 范围。 |
| `zgc` | 追加 `-XX:+UseZGC`；JDK 21+ 追加 `-XX:+ZGenerational`。 | JDK 15+。低于 15 时**回退到 g1**，而不是返回空。 |
| `off` | 返回 `None`，不调入任何预设。 | 不要求 JDK。 |
| 其他值 | 返回 `None`。 | 不要求 JDK。 |

这里有一个容易被忽略的实现差异：**ZGC 在 Java < 15 时调用的是 `gc_preset_args("g1", java_major)`**，因此会自动变成 G1 的完整参数集合。这不是“什么都不做”，而是主动选择 G1。调用方看到的依然是 `Some(flags)`，不会走到 “no preset” 分支。

G1 预设包含：

- 解锁实验选项及必要的解锁开关前置。
- `-XX:+UseG1GC`。
- `-XX:-UseAdaptiveSizePolicy`。
- 启动停顿相关阈值。
- G1 区域大小。
- 引用并行处理。
- 字符串去重。
- 元空间预分配。
- 禁用显式 `System.gc()`。
- 通用 FML 证书容忍参数。

ZGC 预设为更保守的裁剪：

- 不注入 G1 专属属性。
- 保持 MetaspaceSize。
- 保持 FML 通用参数。

调用方还会主动移除版本 JSON 中的五个收集器标记：

| 收集器参数 | 目的 |
|---|---|
| `-XX:+UseG1GC` | 避免与预设产生重复或冲突。 |
| `-XX:+UseZGC` | 同上。 |
| `-XX:+UseSerialGC` | 避免低质量默认值覆盖。 |
| `-XX:+UseParallelGC` | 同上。 |
| `-XX:+UseConcMarkSweepGC` | 同上。 |

这构成一层额外的兼容保护：即便某个版本的官方参数已经指定了垃圾回收器，新启动管线也会统一接管。

**小节引用**
- [launch.rs:1193-1236](file://src-tauri/src/launch.rs#L1193-L1236)
- [launch.rs:1733-1756](file://src-tauri/src/launch.rs#L1733-L1756)

### 应用设置归一化

用户在设置界面输入的原始字符串会被安全地限制：

- `launch_pipeline`：除明确的 `compat` 外均被视为 `native`。
- `jvm_gc`：仅接受 `zgc` 与 `off`，其它值统一回退为 `g1`。
- `extra_jvm_args`、`extra_game_args`：执行 `trim()`，保留多词空白分隔语义。
- `window_width`、`window_height`：分别限制到 `100..7680` 与 `100..4320`。
- `ui_theme`：仅限 `dark`、`light`、`system`。
- `runtime_mode`：经 `runtime::normalize_runtime_mode` 与 `runtime_mode_value` 双重处理后落盘。

这个层面保证了底层启动代码看到的都是“已经合法化的输入”。但注意：`extra_jvm_args` 不做语法校验，非法 JVM 参数会在运行期由 JVM 拒绝；`runtime_mode` 则会放宽为空值语义，而不是报错。

**小节引用**
- [lib.rs:2205-2249](file://src-tauri/src/lib.rs#L2205-L2249)
- [lib.rs:4555-4565](file://src-tauri/src/lib.rs#L4555-L4565)
- [runtime.rs:56-70](file://src-tauri/src/runtime.rs#L56-L70)

### 兼容模式的遗留行为差异

兼容模式通过 `pipeline == Compat` 关闭多个现代优化。其行为特征可以概括为：

1. **不注入 GC 预设。**
   `gc_preset_args` 仅在 native 管线且启用 `jvm_optimize` 时调用。

2. **不注入固定初始堆。**
   非 native 分支只设置 `-Xmx`，不再追加 `-Xms` 计算结果。

3. **不追加 `extra_game_args`。**
   该字段只出现在 native 分支末尾的游戏参数处。

4. **不追加 `extra_jvm_args`。**
   虽然 `LaunchContext` 中仍持有该值，但命令行拼接分支并未使用它。

5. **功能上用于旧版行为对照。**
   源码注释表明，兼容模式完全沿用 0.6.9 及之前的下载和参数行为，主要供出现稳定性问题时回退对比。

因此，兼容模式适合的场景是“怀疑新版参数装配引入了行为差异”。它不是一个推荐的生产默认值，尤其不适合追求稳定延迟曲线的模组环境。

值得注意的是，**兼容性不扩展到“内置运行时策略”**。`managed` 分支的判断与 `pipeline` 彼此独立，也就是说：即使在 compat 管线下，只要 `runtime_mode` 为 `managed` 且实例未指定 `java_path`，`prepare` 同样可能先下载并使用内置 JRE。`pipeline` 影响的是命令行参数拼装，`runtime_mode` 影响的是 Java 二进制本身的取得渠道。

**小节引用**
- [launch.rs:1263-1290](file://src-tauri/src/launch.rs#L1263-L1290)
- [launch.rs:1730-1800](file://src-tauri/src/launch.rs#L1730-L1800)

### 进程命令的最终构建

`Prepared` 只携带结果，真正的进程构建发生在 `spawn`：

1. 使用 `prepared.java` 创建命令。
2. 展开 `prepared.args` 作为命令参数。
3. 设置工作目录为实例目录。
4. 连接标准输出和标准错误。
5. 隐藏控制台窗口。
6. 异步读取两路输出并回调调用方。
7. 等待进程结束并回调退出码。
8. 若进程非零退出，且全程没有任何输出，则提示“JVM 参数格式错误、Java 与实例不兼容、或崩溃发生在日志初始化之前”。

这里有一个重要的调试约定：**没有输出的非零退出**会被特别标注，因为这类问题通常发生在 Java 自身解析参数阶段，而不是 Minecraft 启动之后。

**小节引用**
- [launch.rs:1819-1895](file://src-tauri/src/launch.rs#L1819-L1895)

### JVM 参数校验失败的回退策略

Aurora Launcher 的 JVM 参数回退不是“随机试另一个参数”，而是分层降级：

| 层级 | 失败条件 | 回退策略 |
|---|---|---|
| GC 预设选择 | `jvm_gc` 不是 `g1`/`zgc`/`off` | 设置层归一化为 `g1`。 |
| ZGC 可用性 | Java 主版本小于 15 | 直接改为调用 `gc_preset_args("g1", ...)`，返回 G1 预设。 |
| JVM 不存在 | PATH 中没有可用 Java | 明确报错，列出检测到的所有 Java。 |
| 首选 Java 版本不足 | 指定路径不可用或版本不足 | 回退到精确版本或更高版本路径。 |
| 收集器参数重复 | 版本 JSON 中包含已知收集器开关 | 调用方先移除这些参数，再追加预设。 |
| 缺少主类 | 版本 JSON 无 `mainClass` | 直接终止准备，返回错误。 |
| 无输出非零退出 | Java 启动失败且无日志输出 | 向用户输出常见原因指引。 |
| 内置运行时下载失败 | 无网、镜像 404、组件被安全软件拦截 | 记录具体原因，然后退回原始的 `find_java` 错误。 |
| 内置运行时版本过低 | 已下载但 `major < required` | 抛出“低于该版本要求的 Java X”的具体错误。 |
| 内置运行时 `bin/java` 不可解析 | 清单下载成功但文件损坏 | 报告“请改用系统 Java”。 |
| Android 打包索引缺失 | 分发站点没有 abi + java 组合条目 | 走 `auto` 兜底；系统 Java 不足时由 Mojang 清单处理，不受 Android 脚本影响。 |
| Android ZIP 校验失败 | sha256 与 `aurora-android-jre-index.json` 不一致 | 中止解压并记录异常；不要静默降级。 |

最需要注意的两点是 ZGC 与内置运行时的行为：

- ZGC 在 JDK < 15 时**不会**静默忽略，而是隐式换回 G1；这是有意识的兼容设计，但也意味着日志里可能同时出现 `UseZGC` 以外的 G1 项。
- 内置运行时的下载失败**不会**伪装成功，它会先把失败原因通过 `report` 上报，再丢弃错误详情、恢复原 `find_java` 的提示信息。这是一种“对用户的友好降级”：用户看到的仍然是可操作的“安装 Java 17/21”建议。

另外，`smoke_launch` 的 `runtime_root: None` 与 `runtime_mode: "auto"` 会让整条链上的 `managed` 分支和兜底分支都短路，这是冒烟测试的必要隔离，不应被视为普通启动行为。

**小节引用**
- [lib.rs:2205-2213](file://src-tauri/src/lib.rs#L2205-L2213)
- [lib.rs:7062-7120](file://src-tauri/src/lib.rs#L7062-L7120)
- [launch.rs:1040-1082](file://src-tauri/src/launch.rs#L1040-L1082)
- [launch.rs:1193-1236](file://src-tauri/src/launch.rs#L1193-L1236)
- [launch.rs:1730-1800](file://src-tauri/src/launch.rs#L1730-L1800)
- [runtime.rs:485-620](file://src-tauri/src/runtime.rs#L485-L620)
- [jre-pack.py:261-342](file://scripts/jre-pack.py#L261-L342)

### 典型配置示例

以下示例以配置意图为主，不复制具体源码。你可以将这些值理解为应用设置界面中输入的内容。

#### 场景一：默认 G1GC

适用于大多数 Fabric 和 Forge 实例，尤其是需要较短停顿但希望兼容性最强的环境。

| 设置项 | 建议值 |
|---|---|
| `launch_pipeline` | `native` |
| `jvm_optimize` | `true` |
| `jvm_gc` | `g1` |
| `memory_mb` | 实例需要的堆大小 |
| `runtime_mode` | `auto`（默认） |

预期效果：

- 选择原生管线。
- 移除版本 JSON 中的其它收集器标记。
- 注入 G1 系列参数。
- 注入 `-Xmx` 与固定 `-Xms`。
- 最后追加 `extra_jvm_args` 与主类、游戏参数。
- 不强制下载内置运行时。

#### 场景二：ZGC

适用于较新的 JDK 和希望尝试分段并发收集的场景。

| 设置项 | 建议值 |
|---|---|
| `launch_pipeline` | `native` |
| `jvm_optimize` | `true` |
| `jvm_gc` | `zgc` |
| 实例 Java | 至少 JDK 15，推荐 JDK 21 以上 |
| `runtime_mode` | `auto` |

注意：

- JDK 15+ 才会真正启用 ZGC。
- JDK 21+ 会启用 `-XX:+ZGenerational`。
- 如果使用 JDK 14 及以下，参数会**自动变为 G1**，而不是报错或直接忽略。
- 不要期望 Aurora 提示“ZGC 不可用”，这是按版本主动降级。

#### 场景三：关闭 JVM 优化

适用于只想控制基础 `-Xmx`，不希望注入任何 GC、Metaspace 或 FML 标志的环境。

| 设置项 | 建议值 |
|---|---|
| `launch_pipeline` | `native` |
| `jvm_optimize` | `false` |
| `jvm_gc` | 任意值 |
| `runtime_mode` | `auto` |

此时只会设置 `-Xmx`，不会注入 `-Xms`，也不会附加任何 GC 预设或额外 JVM 参数。

#### 场景四：追加额外 `-XX` 参数

适用于需要在既有参数基础上增加特定 JVM 开关。

| 设置项 | 建议内容 |
|---|---|
| `extra_jvm_args` | 空白分隔的多项 `-XX` 参数 |
| `extra_game_args` | 游戏命令行参数 |

重要约束：

- 两项都以空白分隔。
- 每项作为一个独立 JVM 参数进入 `args`。
- `extra_jvm_args` 只影响 native 管线。
- `extra_game_args` 只影响 native 管线。
- 不要在单个参数中放置空格，否则会拆成多个参数。
- `extra_jvm_args` 插入在 GC 预设之后、`-Xmx`/`-Xms` 之前。

#### 场景五：强制使用内置运行时

当你希望在首次启动就获得 Mojang 官方 JRE，又不想维护系统 Java 列表时：

| 设置项 | 建议值 |
|---|---|
| `runtime_mode` | `managed` |
| `launch_pipeline` | `native` |
| `jvm_optimize` | `true` |
| `jvm_gc` | `g1` 或 `zgc` |
| 实例 `java_path` | **留空** |

注意事项：

- `managed` 遇到实例已显式的 `java_path` 时会放弃抢占。
- 若 `runtime_root` 为 `None`，`managed` 会被静默短路。
- 即使选择了 `managed`，只要实例没有指定 Java，`prepare` 仍会用 `find_java` 做一次兜底；只有下载失败才会返回错误。
- 已安装的组件目录会按 `installed_at` 保留最新的一个，多余文件只能通过设置页删除。

#### 场景六：禁用内置运行时

适用于企业机或不想让桌面程序触网的部署：

| 设置项 | 建议值 |
|---|---|
| `runtime_mode` | `off` |

这会阻止兜底分支进入 `ensure_java`；若系统 Java 无法满足最低要求，启动会直接失败并返回原来的查找错误。

#### 场景七：回退到兼容模式

当你遇到以下现象时考虑使用：

- 新版本 JVM 参数注入后某些老版本模组不稳定。
- 需要验证问题是否由 native 参数拼装引起。
- 需要复现早期 Launcher 的问题。

| 设置项 | 建议值 |
|---|---|
| `launch_pipeline` | `compat` |
| `jvm_optimize` | 不生效 |
| `jvm_gc` | 不生效 |
| `extra_jvm_args` | 不生效 |
| `extra_game_args` | 不生效 |
| `runtime_mode` | 仍可按其语义工作 |

#### 场景八：重建 Android 运行时代码索引

适用于需要切换 Termux 的 JDK 大版本、核对分包一致性或离线复核分发站产物。

| 步骤 | 命令要点 | 说明 |
|---|---|---|
| 指定 JDK | `set AURORA_JDK=openjdk-25` | 从 `openjdk-21` 切到 `openjdk-25`。 |
| 指定工作目录 | `set AURORA_JRE_WORK=C:\aurora-android\jre` | 建议与上游构建保持一致。 |
| 产出 zip | `python scripts/jre-pack.py aarch64 arm` | 输出 `aurora-android-jre-25-{abi}.zip`。 |
| 查看中间结果 | 打开 `{WORK}\index-part.json` | 由 CI 合并进分发站索引。 |
| 验证索引 | 检查 `aurora-android-jre-index.json` | 确认 `abi`、`java`、`javaVersion`、`sha256` 与 zip 一致。 |
| 部署 | 同步 `aurora-android-jre-index.json` 及同名 zip | 放在 `server/distribution-site/download/runtimes/android/`。 |

需要注意 `javaVersion` 是从 Termux deb 的 `Version` 字段剥离 Debian revision 后的值，例如 `25.0.2-1` → `25.0.2`。如果上层把整个原始版本号塞进 zip 名或索引，会导致同一 JDK 大版本被拆成多个缓存键，增大重复下载风险。脚本中的正则仅做局部替换，不截断位数；若未来 Termux 改动版本号格式，应以 `AURORA_JDK` 的大版本解析结果为基准，而不是假定版本号形态稳定。

**小节引用**
- [jre-pack.py:15-35](file://scripts/jre-pack.py#L15-L35)
- [jre-pack.py:261-342](file://scripts/jre-pack.py#L261-L342)

## 依赖关系分析

```mermaid
graph LR
    AppSettings["AppSettings"]
    Instance["Instance"]
    LaunchContext["LaunchContext"]
    Pipeline["Pipeline"]
    FindJava["find_java"]
    Ensure["ensure_java"]
    Prepare["prepare"]
    Gc["gc_preset_args"]
    Heap["heap_args"]
    Spawn["spawn"]
    Loaders["loaders"]
    RuntimeApi["runtime_status / install / remove"]
    JrePack["jre-pack.py"]
    Index["aurora-android-jre-index.json"]

    AppSettings --> LaunchContext
    Instance --> LaunchContext
    LaunchContext --> Pipeline
    LaunchContext --> Prepare
    FindJava --> Prepare
    Ensure --> Prepare
    Prepare --> Gc
    Prepare --> Heap
    Prepare --> Spawn
    Loaders --> FindJava
    RuntimeApi --> Ensure
    RuntimeApi --> FindJava
    JrePack --> Index
    Index --> Ensure
```

这张依赖图说明几个关键点：

- `AppSettings` 和 `Instance` 共同汇聚到 `LaunchContext`。
- `pipeline_of` 决定 `prepare` 的参数分支。
- `find_java` 是 JVM 选择的唯一入口，被启动管线和加载器安装复用。
- `ensure_java` 只在 `managed` 分支或兜底分支中被调用，不参与 `find_java` 的常规路径。
- `gc_preset_args` 与 `heap_args` 只服务于原生优化分支。
- `loaders` 安装加载器时也会调用 `find_java(instance.java_path, 8)`，说明模组开发场景可能只要求 Java 8。
- `runtime.rs` 的公开命令（`runtime_status`、`runtime_install`、`runtime_remove`）同时依赖 `ensure_java` 和 `find_java`，但它们面向设置页而非启动入口。
- `jre-pack.py` 不依赖 Rust 运行时，它只生产 zip 与索引；App 端按 `ab i`、`java`、`javaVersion` 匹配条目后再由内置下载流程解压。

**图引用**
- [launch.rs:1263-1290](file://src-tauri/src/launch.rs#L1263-L1290)
- [launch.rs:1040-1082](file://src-tauri/src/launch.rs#L1040-L1082)
- [loaders.rs:600-620](file://src-tauri/src/loaders.rs#L600-L620)
- [loaders.rs:820-835](file://src-tauri/src/loaders.rs#L820-L835)
- [runtime.rs:485-620](file://src-tauri/src/runtime.rs#L485-L620)
- [jre-pack.py:261-342](file://scripts/jre-pack.py#L261-L342)

**小节引用**
- [launch.rs:1263-1290](file://src-tauri/src/launch.rs#L1263-L1290)
- [loaders.rs:600-620](file://src-tauri/src/loaders.rs#L600-L620)
- [loaders.rs:820-835](file://src-tauri/src/loaders.rs#L820-L835)

## 性能考量

从 JVM 启动角度，这套管线的设计有几个值得注意的特性。

第一，**固定初始堆可以减轻启动期扩容压力**。native 模式下 `heap_args` 同时设置 `-Xmx` 与 `-Xms`，使 JVM 在启动时申请大致稳定的堆尺寸。这对包含大量类加载的 Forge 场景尤其有价值。

第二，**G1 区域大小和字符串去重针对模组生态做了适配**。16MB 分区可降低 Forge 大对象跨区概率，引用并行缩短 Full GC 触发成本，字符串去重降低重复常量占用的堆空间。

第三，**移除冲突收集器能避免 JVM 拒绝参数**。版本 JSON 可能自带 `-XX:+UseG1GC` 等标志，调用方在追加预设前先剔除这些标记，从而让统一预设成为权威来源。

第四，**`managed` 的“首选增强”是一次性的网络 I/O**。只有在实例没有 `java_path` 且策略不是 `off` 时才执行；已安装且校验通过时直接命中缓存并跳过 `all.json` 和 `manifest.json` 拉取。

第五，**`auto` 是最轻量的默认策略**。它让 `find_java` 独占一次 PATH 探测，只在真的找不到时才进入 `ensure_java`。对于已经装了系统 Java 的用户，这条额外分支几乎不带来开销。

第六，**`smoke_launch` 主动隔离内置运行时**，避免冒烟测试因为首次下载 JRE 而阻塞测试线程。这也意味着 smoke 返回的成功不代表“内置运行时可用”，只代表“参数拼装能够执行到底”。

第七，**ZGC 在低版本 JDK 下会变成 G1**。这是为避免“ZGC 静默失效”而做出的妥协，代价是日志中出现意料之外的 G1 参数。

第八，**`keep-alive` 的 `-OmitStackTraceInFastThrow`** 会抑制 JVM 快速抛出的堆栈收集，在高频异常路径上减少一定内存开销，但也可能影响崩溃现场定位。

第九，**Android 打包只写入必要运行时依赖**。脚本显式跳过 `jmods`、`demo`、`man`、`include`、`static`、`src.zip`、`ct.sym` 等，并通过 `DROP_PARTS` 正则批量丢弃无关文件；ZIP 使用 `compresslevel=9`，最终产物只保留启动所需的 `bin/java`、`java/*` 与 `libs/*.so`。

第十，**`aurora-android-jre-index.json` 应该作为只读的构建产物**，而不是在应用启动期实时解析远端 Termux apt。把 `ABI`、`java`、`sha256` 等选择键固化到索引，可以让客户端避免重复抓取包元数据，也降低了构建与发布之间的时间窗风险。

总体而言，推荐的生产默认值是 native 管线 + `jvm_optimize=true` + `jvm_gc=g1` + `runtime_mode=auto`。只有明确知道目标 JVM 版本支持时，才应改用 `zgc`；只有确实需要离线环境或不信任系统 Java 时，才应将 `runtime_mode` 提升到 `managed`。Android 侧应始终锁定 `AURORA_JDK` 所代表的大版本，并用索引文件的 `sha256` 作为线上一致性锚点。

## 故障排查指南

| 现象 | 可能原因 | 建议处理 |
|---|---|---|
| 启动失败，提示找不到可用 Java | PATH 中没有可执行 Java，或实例路径指向无效文件 | 安装 Java 17/21，或在实例设置中填写正确 `java.exe` 路径。 |
| 提示需要 Java 某个主版本但只找到更低版本 | 实例指定了较低版本 JDK，或未检测到足够高的 JDK | 升级到版本 JSON 要求的 JDK，或在实例中更换更高版本。 |
| 设置了 ZGC 但行为与未设置相同 | 所使用的 JDK 低于 15，参数被自动改成 G1 | 升级至 JDK 15+ 并确认 `bin/java` 已被 `find_java` 命中；或显式改回 `g1`。 |
| 启动后立刻退出且没有日志 | JVM 参数格式错误、Java 与实例不兼容、崩溃早于日志初始化 | 检查额外 JVM 参数是否正确，确认 Java 主版本与实例要求匹配。 |
| 某些老模组在原生管线表现异常 | 新 JVM 参数注入改变了启动行为 | 临时把 `launch_pipeline` 改为 `compat`，对比问题来源。 |
| 自定义 `-XX` 参数未生效 | 使用了 `extra_game_args` 而非 `extra_jvm_args`，或者管线处于 compat 模式 | 把 JVM 开关放入 `extra_jvm_args`，并确保使用 native 模式。 |
| 启动卡顿明显 | 未启用固定初始堆，或使用了不匹配的 GC | 在 native 模式下重新启用 `jvm_optimize`，并根据 JDK 选择 `g1` 或 `zgc`。 |
| 无法解析 client jar 下载信息 | 版本 JSON 缺少客户端条目 | 检查版本 ID 与版本清单是否有效，并尝试更新实例配置。 |
| 资源索引解析失败 | 本地资源索引损坏或不完整 | 清理对应资源缓存并按需重试下载。 |
| 设置页显示 `mode: auto` 但从未下载过 JRE | 这是正确的默认行为，`auto` 仅在系统 Java 不足时才触发下载 | 如需始终用内置 JRE，改为 `managed` 并确保实例未指定 `java_path`。 |
| `managed` 模式下仍使用了系统 Java | 实例指定了 `java_path`，或 `runtime_root` 为 `None` | 清空实例的 `java_path` 并确认数据目录下的 `runtime` 子目录存在。 |
| 内置运行时下载成功但启动失败 | `bin/java` 被安全软件拦截、文件损坏、或 `major < required` | 查看运行时界面的 working 列；必要时在设置页删除组件后再重试。 |
| smoke 测试卡住或失败 | 共享目录不存在、时间戳太旧，或外部脚本强行占用端口 | 检查 `shared_root` 是否可达，并确认 127.0.0.1:端口未被占用。 |
| 日志中出现 “已下载但仍无法启动 Java” 类提示 | `ensure_java` 完成了文件校验，但 `launcher::java_major` 未能解析出版本 | 改用 `runtime_mode=off` 并安装系统 Java，同时检查安全软件放行。 |
| Android 解压后报找不到依赖 so | Termux 依赖的 RUNPATH 未被重写，或 zip 未包含 `libs/` | 确认使用与 `aurora-android-jre-index.json` 一致的 `aurora-android-jre-{java}-{abi}.zip`。 |
| 重打包日志提示 RUNPATH 余量不足 | 目标 so 的 `.dynstr` 段内没有足够连续空间 | 说明二进制布局不允许原位覆盖；应保持原 RUNPATH 并由上层预先装载，或改用重新链接的版本。 |
| 重打包日志提示 ELF 没有 RUNPATH | 该二进制使用绝对路径预加载 | 检查 `bare` 列表；可能需要额外预加载或调整构建链。 |
| `index-part.json` 有多个 ABI 但线上只有一个 | 构建多次但未合并 | 由发布脚本聚合所有 `index-part.json` 并写入 `aurora-android-jre-index.json`。 |
| Android 机器按索引下载到错误 JDK | `javaVersion` 与 `java` 主版本不一致，或 zip 名与实际内容错位 | 核对 `aurora-android-jre-index.json` 中 `java`、`javaVersion`、`sha256` 与 zip 头部是否一致。 |

其中，没有输出的非零退出是 JVM 参数相关问题的强信号，因为它说明进程甚至没有进入正常的 Minecraft 日志阶段。若该提示与“内置运行时校验失败”同时出现，优先确认当前可用的 `bin/java` 是否满足 `required_major`。对 Android 平台而言，还应把二进制依赖问题与 JVM 参数问题分开排障：前者看 `logs/*.so` 或 `dlopen` 相关异常，后者仍遵循“无输出非零退出”的既有约定。

**小节引用**
- [launch.rs:1040-1082](file://src-tauri/src/launch.rs#L1040-L1082)
- [launch.rs:1730-1800](file://src-tauri/src/launch.rs#L1730-L1800)
- [launch.rs:1860-1895](file://src-tauri/src/launch.rs#L1860-L1895)
- [runtime.rs:485-620](file://src-tauri/src/runtime.rs#L485-L620)
- [jre-pack.py:201-260](file://scripts/jre-pack.py#L201-L260)

## 结论

Aurora Launcher 的启动管线把“应用级默认值”“实例级配置”“版本 JSON 声明”“本机运行时环境”四层分开了：

- 应用设置决定整体风格、优化策略与运行时策略。
- 实例提供可移植的路径、内存和游戏标识。
- 版本 JSON 提供 Minecraft 官方约定的运行时契约与主类。
- 本机运行时环境决定最终二进制是哪个 PATH 条目，还是本地缓存的 Mojang 官方 JRE；Android 平台则由独立的重打包脚本产出按 ABI 和 JDK 大版本划分的运行时代码索引。

native 管线负责把这些输入组织成一个尽量确定、尽量少冲突的命令。它的优势在于统一的 GC 管理、可预测的初始堆、稳定的参数排序，以及在失败时尽可能给出有意义的回溯信息。兼容模式的价值不在新功能，而在于为问题定位提供稳定的基线。

新增的 `runtime_root` 与 `runtime_mode` 字段没有破坏已有的启动顺序：它们只影响“Java 二进制从哪里来”，不影响后续参数拼装规则。`managed` 通过“先增首选、再交还 `find_java`”的交接方式，避免了安装流程越权改写用户显式配置的 Java 路径；兜底下载则保持在 `find_java` 失败处，保证两条路径职责清晰。

Android 侧的流程与 desktop 运行时相互解耦：`scripts/jre-pack.py` 负责从 Termux 获取 OpenJDK、重写 `.so` 的 `DT_RUNPATH`、分离 `libs/`、按 ABI 写出 zip，并把 `abi`、`java`、`javaVersion`、`sha256` 写入 `index-part.json`；发布流程再把它聚合为 `server/distribution-site/download/runtimes/android/aurora-android-jre-index.json`。启动期 App 只需按设备 ABI 和大版本号挑选条目，再由已有的运行时下载逻辑校验并解压。

对于用户而言，最简单的正确配置顺序是：

1. 选择 native 管线。
2. 保持 `jvm_optimize=true`。
3. 根据 JDK 版本选择 `g1` 或 `zgc`。
4. 按需配置 `runtime_mode`，一般保持 `auto` 即可。
5. 只在必要时追加 `extra_jvm_args` 与 `extra_game_args`。
6. 如出现行为回归，再用 compat 模式做对比排查。
7. Android 构建时固定 `AURORA_JDK`，并把 `aurora-android-jre-index.json` 与对应 zip 一同发布。

这套机制既照顾了最新 JVM 的调优能力，也保留了老环境的兼容入口，并在无法自动获取运行时时给出可操作的失败提示。