# 启动管线与 JVM 运行时选择

<cite>
**本文引用的文件**
- [lib.rs](file://src-tauri/src/lib.rs)
- [launch.rs](file://src-tauri/src/launch.rs)
- [loaders.rs](file://src-tauri/src/loaders.rs)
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

Aurora Launcher 的启动过程并不是简单地“找到 Java 并执行主类”，而是一套由配置驱动的参数组装流程：实例声明了游戏版本、加载器、Java、堆内存等元数据，应用级设置提供默认行为，最终由启动管线把全部来源合并成一条可以直接交给操作系统的 `java.exe` 命令。

本文聚焦以下主题：

- 两种启动管线模式的区别与适用场景。
- `AppSettings` 中 JVM 相关字段的含义与取值规则。
- `JavaRuntime` 结构以及 JVM 发现流程。
- native 模式下 JVM 参数判定顺序、G1/ZGC/off 的行为差异，以及额外参数的追加位置。
- compat 模式的遗留行为。
- 最终进程命令如何由 `java_path`、`memory_mb`、`minecraft_version` 共同决定。
- JVM 参数校验失败时的回退策略。

## 项目结构

Aurora Launcher 使用 Tauri + Rust 作为桌面层后端，前端通过 `tauri::command` 暴露能力；启动逻辑集中在 Rust 侧，避免前端直接构造命令行。

```mermaid
graph TB
    App["应用设置<br/>AppSettings"]
    Instance["实例定义<br/>Instance"]
    Settings["设置保存与归一化"]
    LaunchCtx["启动上下文<br/>LaunchContext"]
    Pipeline["启动管线<br/>Pipeline"]
    Prepare["准备阶段<br/>prepare"]
    Spawn["进程启动<br/>spawn"]
    Java["JVM 发现<br/>find_java / detect_java"]
    Loader["加载器安装<br/>loaders"]

    App --> Settings
    Instance --> LaunchCtx
    Settings --> LaunchCtx
    LaunchCtx --> Pipeline
    Pipeline --> Prepare
    Java --> Prepare
    Prepare --> Spawn
    Loader --> Java
```

图中：

- 应用级设置包含 `launch_pipeline`、`jvm_optimize`、`jvm_gc`、`extra_jvm_args`、`extra_game_args`。
- 每个实例声明自己的 `java_path`、`memory_mb`、`minecraft_version`、`loader`。
- 启动前的准备阶段会读取版本 JSON、解析库、确定主类、生成完整参数列表。
- 准备完成后，`spawn` 负责真正创建子进程并采集输出。
- 加载器安装流程也需要 JVM，因此与启动管线共享 JVM 查找逻辑。

本节不直接分析具体函数体，仅展示模块协作关系。

## 核心组件

### 应用级设置：`AppSettings`

`AppSettings` 是用户可见的全局配置模型。它同时承担三个职责：

1. 持久化当前应用偏好。
2. 为新的 `LaunchContext` 提供默认行为。
3. 在保存时完成字段归一化与合法性约束。

需要重点关注的 JVM 相关字段如下。

| 字段 | 类型 | 默认值 | 作用 |
|---|---:|---|---|
| `launch_pipeline` | `String` | `native` | 选择原生快速管线或兼容旧版逻辑。 |
| `jvm_optimize` | `bool` | `true` | 是否在 native 管线中注入预置 JVM 调优参数和固定初始堆。 |
| `jvm_gc` | `String` | `g1` | GC 预设，取值为 `g1`、`zgc`、`off`。 |
| `extra_jvm_args` | `String` | 空 | 以空白分隔追加到 JVM 参数末尾。 |
| `extra_game_args` | `String` | 空 | 以空白分隔追加到游戏参数末尾。 |

`launch_pipeline` 的注释明确指出：`native` 是 Rust 原生快速管线，`compat` 用于沿用旧逻辑并在出现问题时做对比回退。`jvm_optimize` 有明确语义约束——仅 native 管线生效。`jvm_gc` 通过默认函数返回 `"g1"`，并通过保存时的归一化逻辑过滤非法输入。`extra_jvm_args` 与 `extra_game_args` 保存在调用栈前端的 `trim()`，保留空白分隔语义，但不接受单个含空格的多词块。

本节引用以下实现位置：

- 字段定义与默认值生成。
- 保存接口中的归一化逻辑。

**小节引用**
- [lib.rs:70-165](file://src-tauri/src/lib.rs#L70-L165)
- [lib.rs:2220-2249](file://src-tauri/src/lib.rs#L2220-L2249)

### JVM 运行时代码模型：`JavaRuntime`

`JavaRuntime` 是面向前端展示的轻量描述对象，字段为：

| 字段 | 类型 | 含义 |
|---|---|---|
| `path` | `String` | 当前被发现的 Java 可执行入口。 |
| `version` | `String` | `-version` 输出中与版本相关的原始行。 |
| `vendor` | `String` | 供应商标签，系统扫描结果标注为 `system`。 |

`detect_java` 是一个 tauri command：它尝试调用外部 `java -version`，从标准错误流中筛选包含 `version` 的行，并将结果封装为单一 `JavaRuntime`。如果 `java` 不可用，则返回空数组。该 API 更偏前端自检用途；实际的启动期 JVM 选择走的是内部的 `find_java`。

需要注意的是：`JavaRuntime` 并不参与真正的路径匹配与版本提升选择，它只是对外展示的探测快照。

**小节引用**
- [lib.rs:171-176](file://src-tauri/src/lib.rs#L171-L176)
- [lib.rs:905-930](file://src-tauri/src/lib.rs#L905-L930)

### 启动上下文与管线枚举

`LaunchContext` 是把 UI 设置与实例信息组合起来的中转结构，其中与本文主题有关的字段包括：

- `pipeline`
- `jvm_optimize`
- `jvm_gc`
- `extra_jvm_args`
- `extra_game_args`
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
|---|---:|---|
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
    participant OS as "操作系统"

    UI->>Lib: "读写应用设置"
    Lib-->>UI: "归一化后的 AppSettings"
    UI->>Lib: "触发启动或测试启动"
    Lib->>Ctx: "合并实例与应用设置"
    Lib->>Launch: "传入 LaunchContext"
    Launch->>Jvm: "根据实例 java_path 与所需最低版本查找"
    Jvm-->>Launch: "选定 java 路径"
    Launch->>Launch: "按管线、GC、内存与参数拼装 args"
    Launch-->>Lib: "返回 Prepared"
    Lib->>OS: "以 java + args 创建进程"
    OS-->>Lib: "输出与退出码"
```

本图为概念性工作流；它映射的实际入口位于 `prepare`、`find_java`、`spawn`，以及应用层对 `AppSettings` 与 `Instance` 的合并。

## 关键流程详解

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

```mermaid
flowchart TD
    Start(["开始 JVM 发现"]) --> Collect["收集候选 Java 路径"]
    Collect --> Probe["按候选探测主版本"]
    Probe --> Found{"是否存在可用 Java"}
    Found -->|否| ErrorNoJava["返回找不到可用 Java 的错误"]
    Found -->|是| HasPreferred{"是否指定首选路径"}
    HasPreferred -->|是| CheckPreferred{"首选路径存在且版本满足要求"}
    CheckPreferred -->|是| ReturnPreferred["返回首选路径"]
    CheckPreferred -->|否| ExactRequired["按要求主版本精确匹配"]
    ExactRequired --> FoundExact{"是否找到精确版本"}
    FoundExact -->|是| ReturnExact["返回精确版本"]
    FoundExact -->|否| PickHigher["选择最小较高版本"]
    PickHigher --> FoundHigher{"是否存在更高版本"}
    FoundHigher -->|是| ReturnHigher["返回更高版本"]
    FoundHigher -->|否| ListDetected["列出所有检测到的 Java 并报错"]
    HasPreferred -->|否| ExactRequired
```

**图引用**
- [launch.rs:1040-1082](file://src-tauri/src/launch.rs#L1040-L1082)
- [launch.rs:938-975](file://src-tauri/src/launch.rs#L938-L975)

**小节引用**
- [launch.rs:1040-1082](file://src-tauri/src/launch.rs#L1040-L1082)

### native 管线的参数判定顺序

原生管线是默认管线，也是参数拼装的主要目标。它在 `prepare` 中先建立基础参数，再根据以下顺序处理优化、GC、堆、额外 JVM 参数、主类和游戏参数。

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
|---|---|---|---|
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

**图引用**
- [launch.rs:1630-1706](file://src-tauri/src/launch.rs#L1630-L1706)

**小节引用**
- [launch.rs:1171-1176](file://src-tauri/src/launch.rs#L1171-L1176)
- [launch.rs:1176-1236](file://src-tauri/src/launch.rs#L1176-L1236)
- [launch.rs:1630-1706](file://src-tauri/src/launch.rs#L1630-L1706)

### GC 预设判定规则

`gc_preset_args` 是 JVM GC 选择的核心决策函数。它不解析任意 GC 名，只接受有限集合。

| `jvm_gc` | 行为 | 是否需要更高 JDK |
|---|---|---|
| `g1` | 追加 G1 完整调优集合。 | 不需要超出正常 Minecraft 范围。 |
| `zgc` | 追加 `-XX:+UseZGC`；JDK 21+ 追加 `-XX:+ZGenerational`。 | JDK 15+。低于 15 时返回空。 |
| `off` | 返回 `None`，不调入任何预设。 | 不要求 JDK。 |
| 其他值 | 返回 `None`。 | 不要求 JDK。 |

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

当 ZGC 所依赖的新特性不可用时，函数选择返回 `None`，而不是抛出错误或强制回退 G1。这意味着后续“GC 预设为空”会被视为普通分支。

此外，调用方还会主动移除版本 JSON 中的五个收集器标记：

| 收集器参数 | 目的 |
|---|---|
| `-XX:+UseG1GC` | 避免与预设产生重复或冲突。 |
| `-XX:+UseZGC` | 同上。 |
| `-XX:+UseSerialGC` | 避免低质量默认值覆盖。 |
| `-XX:+UseParallelGC` | 同上。 |
| `-XX:+UseConcMarkSweepGC` | 同上。 |

这构成一层额外的兼容保护：即便某个版本的官方参数已经指定了垃圾回收器，新启动管线也会统一接管。

```mermaid
flowchart TD
    Input["接收 jvm_gc 与 Java 主版本"] --> Match{"匹配 GC 名称"}
    Match -->|g1| G1Presets["生成 G1 完整预设"]
    Match -->|zgc| ZGCBranch{"Java 主版本是否小于 15"}
    ZGCBranch -->|是| NoPreset["返回 None<br/>不注入任何预设"]
    ZGCBranch -->|否| ZGCFlags["追加 UseZGC"]
    ZGCFlags --> ZGC21{"Java 主版本是否达到 21"}
    ZGC21 -->|是| GenZGC["追加 ZGenerational"]
    ZGC21 -->|否| MetaSpace["追加元空间预分配"]
    GenZGC --> MetaSpace
    MetaSpace --> Common["添加通用 FML 与日志优化参数"]
    G1Presets --> Common
    Match -->|off| NoPreset
    Match -->|其他值| NoPreset
    Common --> Output(["返回可选预设参数列表"])
    NoPreset --> Output
```

**图引用**
- [launch.rs:1176-1236](file://src-tauri/src/launch.rs#L1176-L1236)

**小节引用**
- [launch.rs:1176-1236](file://src-tauri/src/launch.rs#L1176-L1236)
- [launch.rs:1640-1676](file://src-tauri/src/launch.rs#L1640-L1676)

### 应用设置归一化

用户在设置界面输入的原始字符串会被安全地限制：

- `launch_pipeline`：除明确的 `compat` 外均被视为 `native`。
- `jvm_gc`：仅接受 `zgc` 与 `off`，其它值统一回退为 `g1`。
- `extra_jvm_args`、`extra_game_args`：执行 `trim()`，保留多词空白分隔语义。
- `window_width`、`window_height`：分别限制到 `100..7680` 与 `100..4320`。
- `ui_theme`：仅限 `dark`、`light`、`system`。

这个层面保证了底层启动代码看到的都是“已经合法化的输入”。但注意：`extra_jvm_args` 不做语法校验，非法 JVM 参数会在运行期由 JVM 拒绝。

**小节引用**
- [lib.rs:2205-2249](file://src-tauri/src/lib.rs#L2205-L2249)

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

**小节引用**
- [launch.rs:1263-1290](file://src-tauri/src/launch.rs#L1263-L1290)
- [launch.rs:1630-1706](file://src-tauri/src/launch.rs#L1630-L1706)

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

```mermaid
sequenceDiagram
    participant Caller as "调用方"
    participant Prepare as "prepare"
    participant Spawn as "spawn"
    participant Java as "Java 进程"
    participant Line as "输出回调"

    Caller->>Prepare: "传入 LaunchContext"
    Prepare->>Java: "发现 JVM"
    Java-->>Prepare: "返回 java 路径"
    Prepare->>Prepare: "拼装参数"
    Prepare-->>Caller: "返回 Prepared"
    Caller->>Spawn: "传入 Prepared 与回调"
    Spawn->>Java: "创建子进程"
    Java-->>Line: "打印标准输出"
    Java-->>Line: "打印标准错误"
    Java-->>Spawn: "进程退出"
    Spawn-->>Caller: "传递退出码"
```

**图引用**
- [launch.rs:1714-1775](file://src-tauri/src/launch.rs#L1714-L1775)

**小节引用**
- [launch.rs:1714-1775](file://src-tauri/src/launch.rs#L1714-L1775)

### JVM 参数校验失败的回退策略

Aurora Launcher 的 JVM 参数回退不是“随机试另一个参数”，而是分层降级：

| 层级 | 失败条件 | 回退策略 |
|---|---|---|
| GC 预设选择 | `jvm_gc` 不是 `g1`/`zgc`/`off` | 设置层归一化为 `g1`。 |
| ZGC 可用性 | Java 主版本低于 15 | 返回 `None`，不注入 ZGC 预设，也不自动切换 G1。 |
| JVM 不存在 | PATH 中没有可用 Java | 明确报错，列出检测到的所有 Java。 |
| 首选 Java 版本不足 | 指定路径不可用或版本不足 | 回退到精确版本或更高版本路径。 |
| 收集器参数重复 | 版本 JSON 中包含已知收集器开关 | 调用方先移除这些参数，再追加预设。 |
| 缺少主类 | 版本 JSON 无 `mainClass` | 直接终止准备，返回错误。 |
| 无输出非零退出 | Java 启动失败且无日志输出 | 向用户输出常见原因指引。 |

最需要注意的是 ZGC 回退：**它不会自动降级到 G1**。如果你配置 `zgc` 但使用的 JDK 低于 15，那么既不会收到错误，也看不到 ZGC；正确的做法是使用 JDK 15 或更高版本，或者将 `jvm_gc` 改为 `g1` 或 `off`。

**小节引用**
- [lib.rs:2205-2213](file://src-tauri/src/lib.rs#L2205-L2213)
- [launch.rs:1176-1236](file://src-tauri/src/launch.rs#L1176-L1236)
- [launch.rs:1040-1082](file://src-tauri/src/launch.rs#L1040-L1082)
- [launch.rs:1640-1676](file://src-tauri/src/launch.rs#L1640-L1676)
- [launch.rs:1754-1770](file://src-tauri/src/launch.rs#L1754-L1770)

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

预期效果：

- 选择原生管线。
- 移除版本 JSON 中的其它收集器标记。
- 注入 G1 系列参数。
- 注入 `-Xmx` 与固定 `-Xms`。
- 最后追加 `extra_jvm_args` 与主类、游戏参数。

#### 场景二：ZGC

适用于较新的 JDK 和希望尝试分段并发收集的场景。

| 设置项 | 建议值 |
|---|---|
| `launch_pipeline` | `native` |
| `jvm_optimize` | `true` |
| `jvm_gc` | `zgc` |
| 实例 Java | 至少 JDK 15，推荐 JDK 21 以上 |

注意：

- JDK 15+ 才真正启用 ZGC。
- JDK 21+ 会启用 `-XX:+ZGenerational`。
- 如果使用低于 15 的 JDK，ZGC 预设不会被注入。
- 不要期望 Aurora 自动回退到 G1；请按需修改 `jvm_gc`。

#### 场景三：关闭 JVM 优化

适用于只想控制基础 `-Xmx`，不希望注入任何 GC、Metaspace 或 FML 标志的环境。

| 设置项 | 建议值 |
|---|---|
| `launch_pipeline` | `native` |
| `jvm_optimize` | `false` |
| `jvm_gc` | 任意值 |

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

#### 场景五：回退到兼容模式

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

## 依赖关系分析

```mermaid
graph LR
    AppSettings["AppSettings"]
    Instance["Instance"]
    LaunchContext["LaunchContext"]
    Pipeline["Pipeline"]
    FindJava["find_java"]
    Prepare["prepare"]
    Gc["gc_preset_args"]
    Heap["heap_args"]
    Spawn["spawn"]
    Loaders["loaders"]

    AppSettings --> LaunchContext
    Instance --> LaunchContext
    LaunchContext --> Pipeline
    LaunchContext --> Prepare
    FindJava --> Prepare
    Prepare --> Gc
    Prepare --> Heap
    Prepare --> Spawn
    Loaders --> FindJava
```

这张依赖图说明几个关键点：

- `AppSettings` 和 `Instance` 共同汇聚到 `LaunchContext`。
- `pipeline_of` 决定 `prepare` 的参数分支。
- `find_java` 是 JVM 选择的唯一入口，被启动管线和加载器安装复用。
- `gc_preset_args` 与 `heap_args` 只服务于原生优化分支。
- `loaders` 安装加载器时也会调用 `find_java(instance.java_path, 8)`，说明模组开发场景可能只要求 Java 8。

**图引用**
- [launch.rs:1263-1290](file://src-tauri/src/launch.rs#L1263-L1290)
- [launch.rs:1040-1082](file://src-tauri/src/launch.rs#L1040-L1082)
- [loaders.rs:600-620](file://src-tauri/src/loaders.rs#L600-L620)
- [loaders.rs:820-835](file://src-tauri/src/loaders.rs#L820-L835)

**小节引用**
- [launch.rs:1263-1290](file://src-tauri/src/launch.rs#L1263-L1290)
- [loaders.rs:600-620](file://src-tauri/src/loaders.rs#L600-L620)
- [loaders.rs:820-835](file://src-tauri/src/loaders.rs#L820-L835)

## 性能考量

从 JVM 启动角度，这套管线的设计有几个值得注意的特性。

第一，**固定初始堆可以减轻启动期扩容压力**。native 模式下 `heap_args` 同时设置 `-Xmx` 与 `-Xms`，使 JVM 在启动时申请大致稳定的堆尺寸。这对包含大量类加载的 Forge 场景尤其有价值。

第二，**G1 区域大小和字符串去重针对模组生态做了适配**。16MB 分区可降低 Forge 大对象跨区概率，引用并行缩短 Full GC 触发成本，字符串去重降低重复常量占用的堆空间。

第三，**移除冲突收集器能避免 JVM 拒绝参数**。版本 JSON 可能自带 `-XX:+UseG1GC` 等标志，调用方在追加预设前先剔除这些标记，从而让统一预设成为权威来源。

第四，**兼容模式牺牲确定性换取旧行为回归**。它去掉固定初始堆、GC 预设和额外参数追加，更适合诊断而非长期生产使用。

第五，**ZGC 需要更新的 JDK**。它在不满足依赖时静默返回空结果，这是一种设计取舍：不把简单配置错误转为硬故障，但也意味着用户必须自行确认 JDK 版本。

总体而言，推荐的生产默认值是 native 管线 + `jvm_optimize=true` + `jvm_gc=g1`。只有在明确知道目标 JVM 版本支持时，才应改用 `zgc`。

## 故障排查指南

| 现象 | 可能原因 | 建议处理 |
|---|---|---|
| 启动失败，提示找不到可用 Java | PATH 中没有可执行 Java，或实例路径指向无效文件 | 安装 Java 17/21，或在实例设置中填写正确 `java.exe` 路径。 |
| 提示需要 Java 某个主版本但只找到更低版本 | 实例指定了较低版本 JDK，或未检测到足够高的 JDK | 升级到版本 JSON 要求的 JDK，或在实例中更换更高版本。 |
| 设置了 ZGC 但行为与未设置相同 | 所使用的 JDK 低于 15，ZGC 预设被忽略 | 使用 JDK 15 或更高版本，或改回 `g1`、`off`。 |
| 启动后立刻退出且没有日志 | JVM 参数格式错误、Java 与实例不兼容、崩溃早于日志初始化 | 检查额外 JVM 参数是否正确，确认 Java 主版本与实例要求匹配。 |
| 某些老模组在原生管线表现异常 | 新 JVM 参数注入改变了启动行为 | 临时把 `launch_pipeline` 改为 `compat`，对比问题来源。 |
| 自定义 `-XX` 参数未生效 | 使用了 `extra_game_args` 而非 `extra_jvm_args`，或者管线处于 compat 模式 | 把 JVM 开关放入 `extra_jvm_args`，并确保使用 native 模式。 |
| 启动卡顿明显 | 未启用固定初始堆，或使用了不匹配的 GC | 在 native 模式下重新启用 `jvm_optimize`，并根据 JDK 选择 `g1` 或 `zgc`。 |
| 无法解析 client jar 下载信息 | 版本 JSON 缺少客户端条目 | 检查版本 ID 与版本清单是否有效，并尝试更新实例配置。 |
| 资源索引解析失败 | 本地资源索引损坏或不完整 | 清理对应资源缓存并按需重试下载。 |

其中，没有输出的非零退出是 JVM 参数相关问题的强信号，因为它说明进程甚至没有进入正常的 Minecraft 日志阶段。

**小节引用**
- [launch.rs:1040-1082](file://src-tauri/src/launch.rs#L1040-L1082)
- [launch.rs:1640-1676](file://src-tauri/src/launch.rs#L1640-L1676)
- [launch.rs:1754-1770](file://src-tauri/src/launch.rs#L1754-L1770)
- [lib.rs:2205-2213](file://src-tauri/src/lib.rs#L2205-L2213)

## 结论

Aurora Launcher 的启动管线把“应用级默认值”“实例级配置”“版本 JSON 声明”三者分开了：

- 应用设置决定整体风格与优化策略。
- 实例提供可移植的路径、内存和游戏标识。
- 版本 JSON 提供 Minecraft 官方约定的运行时契约。

native 管线负责把这些输入组织成一个尽量确定、尽量少冲突的命令。它的优势在于统一的 GC 管理、可预测的初始堆、稳定的参数排序，以及在失败时尽可能给出有意义的回溯信息。兼容模式的价值不在新功能，而在于为问题定位提供稳定的基线。

对于用户而言，最简单的正确配置顺序是：

1. 选择 native 管线。
2. 保持 `jvm_optimize=true`。
3. 根据 JDK 版本选择 `g1` 或 `zgc`。
4. 只在必要时追加 `extra_jvm_args` 与 `extra_game_args`。
5. 如出现行为回归，再用 compat 模式做对比排查。

这套机制既照顾了最新 JVM 的调优能力，也没有放弃对旧环境和老版本的兼容性。