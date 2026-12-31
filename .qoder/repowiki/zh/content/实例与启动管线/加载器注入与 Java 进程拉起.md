# 加载器注入与 Java 进程拉起

<cite>

**本文引用的文件**

- [lib.rs](file://src-tauri/src/lib.rs)
- [launch.rs](file://src-tauri/src/launch.rs)
- [loaders.rs](file://src-tauri/src/loaders.rs)
- [android_runtime.rs](file://src-tauri/src/android_runtime.rs)
- [android_boot.rs](file://src-tauri/src/android_boot.rs)
- [handoff.rs](file://src-tauri/src/handoff.rs)
- [AndroidManifest.xml](file://src-tauri/gen/android/app/src/main/AndroidManifest.xml)
- [compat.rs](file://src-tauri/src/compat.rs)
- [device.rs](file://src-tauri/src/device.rs)
- [Cargo.toml](file://src-tauri/Cargo.toml)

</cite>

## 目录

1. [引言](#引言)
2. [项目结构与职责划分](#项目结构与职责划分)
3. [启动上下文与管线分叉入口](#启动上下文与管线分叉入口)
4. [桌面端：版本解析、下载与 `prepare` 构造 `Prepared`](#桌面端版本解析下载与-prepare-构造-prepared)
5. [安卓端：计划先行、平台身份注入与模组配置降级](#安卓端计划先行平台身份注入与模组配置降级)
6. [`json_provides_client` 判断逻辑](#json_provides_client-判断逻辑)
7. [加载器安装与注入流程](#加载器安装与注入流程)
8. [Java 进程拉起、日志回传与退出码返回](#java-进程拉起日志回传与退出码返回)
9. [端到端调用顺序示例](#端到端调用顺序示例)
10. [依赖关系分析](#依赖关系分析)
11. [性能考虑](#性能考虑)
12. [常见启动失败排查指引](#常见启动失败排查指引)
13. [结论](#结论)

## 引言

Aurora 启动器的核心目标是把「实例配置 → 下载资源 → 解析加载器 → 拉起 JVM」串成一条可观测的流水线。当前实现已经由桌面端子进程管线和安卓端进程内管线共同组成，因此本节在保留原有文档目标的同时，补全安卓侧的行为边界：`launch::prepare` **只负责桌面端实际拉起**，而安卓端的「是否缺库、缺少哪份原生包、主类是什么」先通过 `plan_android` 算出 `AndroidPlan`，再由 `android_boot.rs` 按阶段记账、最终在 Surface EGL 已 current 的线程上用 `URLClassLoader` 反射调用 `main`；此外还有一套独立的 `.mrpack` 交接管线（`handoff.rs`），把实例打包后交给外部运行层，同时保持 Aurora 自身的 MIT 许可证不被 copyleft 传染。

本文不直接粘贴源码，而是通过路径引用定位实现位置，以便读者在仓库中逐行核对。

[无来源标注，因为本节为概念性介绍]

## 项目结构与职责划分

Rust Tauri crate 的模块组织遵循功能分层：

| 模块 | 职责 |
|---|---|
| `lib.rs` | 暴露 Tauri 命令；装配 `LaunchContext`；处理账号、设置、实例状态、PID 表、日志队列；定义 `install_loader` / `launch_instance` / `smoke_launch` / `handoff_instance_pack` / `handoff_share_file` 等命令。 |
| `launch.rs` | 启动管线：`pipeline_of`、`prepare`、`spawn`、`load_version`、`find_java`、`mirror_url`、`candidates`、`gc_preset_args`、`heap_args`、`json_provides_client`、`plan_android`、`unpack_android_natives`。 |
| `loaders.rs` | 各加载器安装器安装逻辑、安装过程进度上报、失败库预下载、安装后版本扫描与实例元数据更新。 |
| `android_runtime.rs` | 安卓侧 `build_jvm` 按 FCL 顺序预加载 `libc++_shared`、`libandroid-spawn`、`libjli`（`RTLD_GLOBAL`），并通过 `-Dos.name=Linux`、`-Dos.version=Android-API`、`-Dcpu.name`、`-XX:ActiveProcessorCount` 下发平台身份，同时回读校验。 |
| `android_boot.rs` | 安卓端 `attempt()` 协调 `plan_android`、classpath 检查、JVM 选择与 `boot_body` 六段反射调用的阶段记账；非安卓平台不 exec 外部 JVM，只返回计划。 |
| `handoff.rs` | 实例打包为 `.mrpack` 并交给外部运行层；分块写 MediaStore 输出流；三种探测分支（Empty / Found / Broken）；`HandoffResult` 承载结果。 |
| `compat.rs` | 模组兼容性转换：第五层对 `config/` 中已存在的模组配置按渲染档位钉到安全值并改前备份。 |
| `device.rs` | 安卓 `api_level()` / `soc_name()` 读取系统属性，为空时退回旧属性名，供 identity_opts 按需下发。 |
| `Cargo.toml` | crate 声明为 staticlib/cdylib/rlib，依赖 reqwest、tokio、zip、serde_json 等。 |

```mermaid
graph TB
    Tauri["Tauri 命令层<br/>lib.rs"] --> Launcher["Launcher 状态与日志桥<br/>lib.rs"]
    Launcher --> Prepare["prepare / spawn（桌面）<br/>launch.rs"]
    Launcher --> Plan["plan_android（只读计划）<br/>launch.rs"]
    Plan --> Boot["attempt + boot_body<br/>android_boot.rs"]
    Boot --> Runtime["build_jvm + default_opts<br/>android_runtime.rs"]
    Boot --> Compat["downgrade_configs<br/>compat.rs"]
    Tauri --> Install["install_loader（桌面+安卓皆可）<br/>loaders.rs"]
    Tauri --> Handoff["handoff_instance_pack / share_file<br/>handoff.rs"]
    Prepare --> LoadVersion["load_version / merge_child<br/>launch.rs"]
    Prepare --> Download["mirror_url / candidates / download_all<br/>launch.rs"]
    Prepare --> GC["gc_preset_args / heap_args<br/>launch.rs"]
    Spawn["spawn"] --> Process["std::process::Command<br/>launch.rs"]
    LoadVersion --> ClientCheck["json_provides_client<br/>launch.rs"]
```

**图表来源**
- [lib.rs:3654-3810](file://src-tauri/src/lib.rs#L3654-L3810)
- [launch.rs:1266-1810](file://src-tauri/src/launch.rs#L1266-L1810)
- [launch.rs:1410-1589](file://src-tauri/src/launch.rs#L1410-L1589)
- [loaders.rs:570-1050](file://src-tauri/src/loaders.rs#L570-L1050)
- [android_runtime.rs:712-770](file://src-tauri/src/android_runtime.rs#L712-L770)
- [android_boot.rs:70-170](file://src-tauri/src/android_boot.rs#L70-L170)
- [handoff.rs:380-650](file://src-tauri/src/handoff.rs#L380-L650)
- [compat.rs:1113-1130](file://src-tauri/src/compat.rs#L1113-L1130)

**Section sources**
- [lib.rs:1-80](file://src-tauri/src/lib.rs#L1-L80)
- [launch.rs:1-110](file://src-tauri/src/launch.rs#L1-L110)
- [loaders.rs:1-70](file://src-tauri/src/loaders.rs#L1-L70)
- [Cargo.toml:1-37](file://src-tauri/Cargo.toml#L1-L37)

## 启动上下文与管线分叉入口

### `LaunchContext`

`LaunchContext` 是整条启动链的数据载体，由 `lib.rs` 中的 `launch_instance` 根据实例和全局设置拼装；`launch.rs` 的 `prepare` 消费它。关键字段包括实例目录、游戏目录、资源目录、libraries 目录、可选 shared_root、版本 ID、首选 java 路径、内存、登录信息、下载源、代理、管线模式、JVM 优化开关、GC 预设、额外 JVM/Game 参数、默认窗口宽高与全屏。

| 字段组 | 说明 | 拼装位置 |
|---|---|---|
| 目录 | `instance_dir`、`game_dir`、`assets_root`、`libraries_root`、`shared_root` | `lib.rs` 根据实例 path 和设置计算 |
| 身份 | `username`、`uuid`、`access_token`、`user_type`、`client_id`、`xuid`、`authlib` | `auth::launch_account` 返回 |
| 版本 | `version_id`，默认取 `launch_version_id` | `lib.rs` |
| 网络 | `download_source`（支持 `official`、`bmclapi`、`auto`、`custom:<base>`）、`proxy` | 全局设置 |
| 管线 | `pipeline`，值 `"compat"` 触发兼容模式，其余进入 native | 经 `normalize_pipeline` + `pipeline_of` |
| JVM | `jvm_optimize`、`jvm_gc`（`g1`/`zgc`/`off`）、`extra_jvm_args`、`memory_mb` | 全局设置 + 实例内存 |
| 窗口 | `window_width`（100..=7680）、`window_height`（100..=4320）、`fullscreen` | 全局设置 |

**Section sources**
- [lib.rs:3686-3742](file://src-tauri/src/lib.rs#L3686-L3742)
- [launch.rs:20-68](file://src-tauri/src/launch.rs#L20-L68)

### `pipeline_of`：native vs compat

`pipeline_of` 是两套行为的分叉点：值为 `"compat"` 时返回 `Pipeline::Compat`，其他值（含空字符串）均回落到 `Pipeline::Native`。这意味着：

- **Native pipeline（默认）**：先行下载 asset index，再并行拉取 client jar、libraries 与资源对象；开启 JVM GC 预设、Xms/Xmx 固定初始堆、额外的 game arg 追加与 `--fullscreen`；按 `json_provides_client` 决定是否放原版 jar。
- **Compat pipeline**：沿用旧版「先装 index，再串行全部下载、最后拉 assets」的两阶段顺序；不使用并发批次优化，也不注入 JVM GC 预设和 `-Xms`；最终仍以相同方式拼出 main class 并 spawn。

两种模式在 `loaders.rs` 的安装期并不共享同一份代码，加载器安装本身独立于启动管线；管线差异主要体现在 `launch::prepare` 内。

```mermaid
flowchart TD
    Input["LaunchContext.pipeline"] --> Check{"值等于 compat ?"}
    Check -->|是| Compat["Pipeline::Compat<br/>两阶段顺序下载<br/>不注入 GC 预设/-Xms"]
    Check -->|否| Native["Pipeline::Native<br/>asset index 先行<br/>大批次并行下载<br/>注入 GC 预设与固定初始堆"]
    Compat --> Output["prepare 继续构建参数"]
    Native --> Output
```

**图表来源**
- [launch.rs:54-68](file://src-tauri/src/launch.rs#L54-L68)
- [launch.rs:1530-1640](file://src-tauri/src/launch.rs#L1530-L1640)

**Section sources**
- [launch.rs:54-68](file://src-tauri/src/launch.rs#L54-L68)
- [launch.rs:1530-1645](file://src-tauri/src/launch.rs#L1530-L1645)

## 桌面端：版本解析、下载与 `prepare` 构造 `Prepared`

`prepare(ctx, report)` 是桌面端唯一「补齐文件 + 拉起 JVM」的路径，输出 `Prepared { java, args, cwd }`：

1. 按 proxy 情况建立 bootstrap HTTP Client，解析 effective download source（`resolve_download_source` 对 `auto` 有 10 分钟进程内缓存）。
2. 通过 `pipeline_of` 选择管线；compat 模式下报告「兼容模式」。
3. `load_version` 拿到完整清单，从中读 `javaVersion.majorVersion`（缺省 17）。
4. `find_java(preferred, required_java)` 选出满足最小版本的 Java：优先同名/同路径的 preferred，其次精确等于 required，其次更高的首个 JDK，最后汇总所有候选路径和版本号报错。Java 探测结果通过 `probe_java_map` 缓存 5 分钟，并发 spawn 减少多 JDK 机器上的启动耗时。
5. 若用户未指定 `java` 且 `runtime_mode == managed`，则通过 `crate::runtime::ensure_java` 按 `javaVersion.component` 选取内置运行时；缺失组件按主版本猜。内置运行时不可用时退回到「提示安装 Java」的错误分支，而不是自行替换 Java。
6. 扫描 `version.libraries`：按 `rules.allow/disallow` 过滤，解析 `library_artifact`（classifier 优先），补齐 maven 相对路径，已有则跳过，否则加入下载清单；同时解析 `natives-windows` 模板里的 `${arch} → 64` 模板，收集 natives 解压任务。
7. 解析 assetIndex；按管线决定是「index 先行 + 剩余批量并行」，还是「全部打包一次并行 + 后续 resources 再并行」。
8. 若 index 标记 `virtual`/`map_to_resources`，把虚拟资源映射为 `resources` 或 `virtual/legacy` 下的副本。
9. `natives` 目录按 `.aurora-natives` marker 中的 client jar SHA-1 做失效判断；不同 jar 自动删掉旧 natives 重解压。
10. 按 `json_provides_client` 决定 classpath 是否包含 client jar。
11. 填充 placeholders：`auth_player_name`、`version_name`、`game_directory`、`assets_root`、`assets_index_name`、`auth_uuid`、`auth_access_token`、`clientid`、`auth_xuid`、`user_type`、`version_type`、`natives_directory`、`launcher_name`/`launcher_version`、`classpath`、`classpath_separator`、`library_directory`、`user_properties`、`resolution_width`、`resolution_height`。
12. 组装 JVM 参数：先收集 `arguments.jvm`，如未出现 `-cp/-classpath` 则注入；补充 authlib agent 参数、AI 参数；确保 `-Djava.library.path=<natives>`、`-Dminecraft.launcher.brand=Aurora`、`-Dminecraft.launcher.version=<crate_version>`。
13. **JVM 优化注入（仅 native + jvm_optimize）**：
    - 调用 `gc_preset_args(jvm_gc, required_java)`；
    - 若返回非空，先 `retain(|arg| !COLLECTORS.contains(...))` 移除版本清单自带的 GC 标志，再注入预设，随后追加 `ctx.extra_jvm_args` 拆分后的每项；
    - 随后注入 `heap_args(memory_mb)`，即 `-Xmx<memory>M` 和 `-Xms<Xmx/2 夹在 512..2048>M`；
    - 关闭管线或非优化模式只追加 `-Xmx`，不注入 `-Xms`。
14. 强制追加 `mainClass`，作为最后一个 JVM 选项之前的必要参数；接着追加 `arguments.game`（或使用旧的 `minecraftArguments` 按空白切分）。
15. **Native pipeline 特化**：追加 `ctx.extra_game_args` 拆开的每一项，若 `fullscreen` 为真则追加 `--fullscreen`。
16. 返回 `Prepared { java: java_path, args, cwd: ctx.instance_dir }`。

**重要细节**

- `--tweakClass` 不是由 launcher 硬编码，而是由 LiteLoader 安装器在生成的 `minecraft-LiteLoader` 版本 JSON 的 `minecraftArguments` 中注入，启动时被 `collect_args` 原样带入。
- `--username`、`--uuid`、`--accessToken`、`--authserver`、`--sessionserver` 属于 Minecraft 客户端协议参数，实际注入来源是版本清单 `arguments.game` 或历史 `minecraftArguments` 中的占位符替换结果；launcher 负责准备 `auth_player_name`、`auth_uuid`、`auth_access_token` 等占位符，具体 key 名取决于对应加载器清单写法。
- 窗口尺寸来自 `resolution_width` / `resolution_height` 占位符，全屏由 `-fullscreen` 控制。
- 最终 `cwd` 指向实例目录而非 game 目录，因此 Minecraft 会正常读写 `<instance>/saves` 等用户数据。

```mermaid
flowchart LR
    Context["LaunchContext"] --> Pipeline["pipeline_of"]
    Pipeline --> Prepare["prepare"]
    Prepare --> Version["load_version"]
    Version --> Java["find_java + probe_java_map"]
    Java --> Libraries["扫描 libraries/rules/natives"]
    Libraries --> Assets["下载 assetIndex/resources"]
    Assets --> Classpath["json_provides_client → build_classpath"]
    Classpath --> Placeholders["填充 ${...} 占位符"]
    Placeholders --> JVM["collect args.jvm + gc_preset + heap"]
    JVM --> GameArgs["collect game arguments"]
    GameArgs --> NativeFix["native: extra_game_args / --fullscreen"]
    NativeFix --> Prepared["Prepared{java,args,cwd}"]
```

**图表来源**
- [launch.rs:1266-1645](file://src-tauri/src/launch.rs#L1266-L1645)
- [launch.rs:970-1120](file://src-tauri/src/launch.rs#L970-L1120)

**Section sources**
- [launch.rs:1266-1645](file://src-tauri/src/launch.rs#L1266-L1645)
- [launch.rs:970-1145](file://src-tauri/src/launch.rs#L970-L1145)
- [loaders.rs:1051-1140](file://src-tauri/src/loaders.rs#L1051-L1140)

## 安卓端：计划先行、平台身份注入与模组配置降级

安卓端与桌面端的最大区别在于：**`launch.rs` 不再负责拉起真正的 Java 子进程**。它的职责被拆成三段——

### `plan_android`：只读版本清单，返回 AndroidPlan

`plan_android(&LaunchContext) -> Result<AndroidPlan, String>` 只做三件事：

1. 调用 `load_version` 拿合并后的 `VersionJson`；没有 `mainClass` 立即报错。
2. 按 rules 遍历 `libraries`，用 `library_artifact` + `maven_path` 解析 artifact，把磁盘上存在的放进 `classpath`，不存在的放进 `missing`；对 natives 按 `android_natives_key`（优先看 JSON 里有没有给 `android` 留条目，没有才退回 `linux`，都没有则为 `none`）找出 `NativeJob` 或 `missing_natives`。
3. 把 `arguments.game` / `minecraftArguments` 通过 `replace_placeholders` 转换成 `game_args`，并组装 `classpath` 冒号拼接串（桌面端是分号、安卓是冒号，因为这里没有 shell 参与，且 `os.name=Linux` 的运行层也只认冒号）。

它还会补充若干诊断 notes：

- 若 `natives_key != "android"`，提示该版本 JSON 没给 android 原生包，目前只能拿到 glibc 版的 linux `.so`；
- `missing` 非空时提示先去安装包页面重装；
- 索引缺失时提示进游戏会报缺资源。

函数不下载任何文件、不写 natives、不 exec 外部 JVM，只返回可供前端展示的「到底缺什么」。

**Section sources**
- [launch.rs:1410-1589](file://src-tauri/src/launch.rs#L1410-L1589)

### `attempt` + `boot_body`：四段记账的通用进程内启动机器

`android_boot.rs::attempt(app, &LaunchContext)` 是当前层的总调度：

- 先在 `stage = "计划"` 跑 `plan_android`；
- 拼装真实 classpath（`client_jar` + `plan.classpath`），空则记录 stage 为 `classpath` 并返回错误；
- **非安卓目标**（桌面端编译产物）：不执行任何 exec，直接返回 plan，消息形如「桌面端走子进程管线，进程内启动链只在安卓上有效」，从而把控制权交还给桌面 `prepare`；
- 安卓目标：走 `boot_android`，依次完成「运行层 → JVM → 反射 main」的四段记账，再把真正的主类调用排进 `android_gl::boot_on_surface`，让 Surface EGL 上下文已经 current 的线程执行。

这一衔接保证了同一个 `plan_android` 的输出既能在桌面展示「还差哪些库」，也能在安卓用来真实拉起运行层。

`boot_android` 内部的四个阶段依次为：

1. **`阶段 = 运行层`**：通过 `installed_java_home(app, plan.required_java)` 按最低要求（26.4.1 要 Java 25，老版本要 21）挑出一份自带运行层；随后通过 `android_renderer::WindowBackend::from_jars(...)` 和 `select(...)` 挑选渲染档，并把命中的 `.env` 与 `.so` 所在目录追加到 `java.library.path`。
2. **`阶段 = JVM`**：调用 `ensure_jvm(&java_home, &[])` 保证 JVM 存在；之后 `unpack_android_natives` 解压 natives，并从**真正在跑的 JVM** 读 `java.version` 做比较。
3. **`阶段 = 已排队`**：把 `classpath`、`args`、`mainClass` 与系统属性一并交给 `boot_on_surface`，`ok` 只代表「已排上队」，真实结论在渲染线程落盘。
4. **Surface 线程上的 `boot_body`**：严格按 ①→②→③→④→⑤→⑥ 的顺序推进，任何一步失败都带上之前走过的路。

#### `boot_body` 的六个可观测步骤

| 步号 | 语义 | 典型失败原因 |
|---|---|---|
| ① | 附加当前线程 | Surface 线程未能 attach（EGL 不在预期线程） |
| ② | 逐条 `System.setProperty` | `org.lwjgl.librarypath`、`java.library.path`、`jna.tmpdir` 等属性设不上 |
| ③ | 构造 `URLClassLoader(new URL[]{file:///…})` | jar 路径 `%` 转义问题已由 `File.toURI().toURL()` 规避 |
| ④ | `Class.forName(mainClass, false, loader)` + 判定 `getClassLoader` | 类不在 classpath 上，或父加载器里残留同名类 |
| ⑤ | `getMethod("main", String[].class)` | `String.class` 与 `[Ljava/lang/String;` 描述符不一致，误报「主类不存在」 |
| ⑥ | `method.invoke(null, Object[]{ String[] })` | varargs 必须用外层 `Object[]` 包装，否则会报 wrong number of arguments |

需要注意的关键行为：

- **首次真实报错才暴露根因**：`UnsupportedClassVersionError`（Java 版本不匹配）与「classpath 根本不全」是两条完全不同的路径，分别落在 `@4` 与 `@3` / `@4`；如果混成一句「启动失败」就失去了分诊价值。
- **阶段串以 ` → ` 拼接**：例如 `①附加线程 ✓ → ②属性 …✓ → ③类加载器 ✗ …`，前端可直接按箭头数量判断走到哪里。
- **结论持久化**：`set_result(&text, result_path.as_deref())` 会把结果写入 `static RESULT` 内存缓存，并且同步落盘到 `runtime_root(app)/boot-result.txt`。因为游戏 `System.exit` 会顺带杀掉整个启动器进程，重启后 `last_result(app)` 优先读内存、再回落到文件，从而显示上一次结论。
- **异常清理**：第 ④ 步和第 ⑥ 步之间以及第 ⑥ 步末尾都会调用 `handoff::take_exception(&mut env)`，因为 Java 侧挂着的异常会让后续每个 JNI 调用都连坐失败，必须先读走再清掉。
- **线程模型约束**：LWJGL 的 EGL 后端要求上下文与调用线程同生共死，而 Surface 到手时 `android_gl` 已经在那条线程上 `eglMakeCurrent` 成功过，所以任务不自己起线程，而是排进 `android_gl::boot_on_surface`；代价是 `main` 同步跑在渲染线程上，游戏真跑起来时这一页会一直占着，退出只能杀进程。

```mermaid
sequenceDiagram
    participant FE as "前端"
    participant Attempt as "android_boot::attempt"
    participant Plan as "launch::plan_android"
    participant VM as "ensure_jvm"
    participant Sur as "android_gl::boot_on_surface"
    participant Body as "boot_body"
    participant Disk as "boot-result.txt / static RESULT"

    FE->>Attempt: attempt(LaunchContext)
    Attempt->>Plan: load_version + 扫描 libraries
    Plan-->>Attempt: AndroidPlan
    alt classpath 为空
        Attempt-->>FE: stage=classpath，缺库数量
    else 桌面端编译产物
        Attempt-->>FE: 提示走子进程管线
    else 安卓端
        Attempt->>VM: installed_java_home → ensure_jvm
        VM-->>Attempt: running_java + property(java.version)
        Attempt->>Sur: boot_on_surface(boot_body)
        loop ①→②→③→④→⑤→⑥
            Sur->>Body: 各阶段
            Body-->>Sur: steps.join(" → ")
        end
        Sur->>Disk: set_result(text, result_file)
        Disk-->>FE: last_result()（内存优先、回落文件）
    end
```

**图表来源**
- [android_boot.rs:70-200](file://src-tauri/src/android_boot.rs#L70-L200)
- [android_boot.rs:200-360](file://src-tauri/src/android_boot.rs#L200-L360)
- [android_boot.rs:450-626](file://src-tauri/src/android_boot.rs#L450-L626)

**Section sources**
- [android_boot.rs:1-80](file://src-tauri/src/android_boot.rs#L1-L80)
- [android_boot.rs:70-200](file://src-tauri/src/android_boot.rs#L70-L200)
- [android_boot.rs:200-360](file://src-tauri/src/android_boot.rs#L200-L360)

### `build_jvm` 与 `identity_opts`：预加载 libc++_shared 并下发平台身份

`android_runtime.rs::build_jvm` 按照 Fabric Companion Launcher 的顺序，先把 C++ 运行库、`libandroid-spawn`、`libjli` 以全局符号表方式打开，再 dlopen `lib/server/libjvm.so`。这样 libjvm 的 `DT_NEEDED` 可以复用已加载实例，避免两份 `libc++_shared` 抢占符号——这是安卓上最难排查的一类 dlopen 故障。失败时会把「预加载失败」的具体 so 名也带上，方便区分「缺运行库」和「找不到 JNI_CreateJavaVM」。

`default_opts` 先给出 `-Xmx`、`-Xss1m`、`-Djava.home`、`-Dfile.encoding=UTF-8`、`-Dsun.java.command=aurora.runtime.boot`、`-Djava.library.path={java_home}/libs`，然后接上 `identity_opts(api_level, soc_name, available_parallelism)`，最后追加调用方传入的 extra opts。

`identity_opts` 的语义是：**宁缺毋滥**——只有真正读到值的属性才会被下发：

- API level > 0 时下发 `-Dos.name=Linux` 与 `-Dos.version=Android-{api_level}`；
- SoC 名非空时才加 `-Dcpu.name={soc}`；
- 可用处理器数 > 1 时才加 `-XX:ActiveProcessorCount={processors}`。

`device.rs::system_property` 通过 bionic `__system_property_get` 取 `ro.build.version.sdk` 与 `ro.soc.model`；若新 ROM 未导出 `ro.soc.model`，`soc_name` 退回 `ro.hardware`。这些值之后通过 `crate::android_runtime::property(vm, ...)` 回读并在 UI 中展示，形成闭环校验。

| 属性 | 下发时机 | 用途 |
|---|---|---|
| `-Dos.name=Linux` | 读到 API level > 0 | LWJGL 与模组按 Linux 路径分隔符解析 |
| `-Dos.version=Android-API` | 同上 | 模组据此选择 Android 变体原生包 |
| `-Dcpu.name` | 从 `ro.soc.model` 或 `ro.hardware` 取出 | 按 SoC 选择原生库 |
| `-XX:ActiveProcessorCount` | 多线程计数 > 1 | 避免某些构建下 `availableProcessors()` 恒为 1 |

**Section sources**
- [android_runtime.rs:712-770](file://src-tauri/src/android_runtime.rs#L712-L770)
- [android_runtime.rs:810-863](file://src-tauri/src/android_runtime.rs#L810-L863)
- [device.rs:213-240](file://src-tauri/src/device.rs#L213-L240)

### `compat::downgrade_configs`：第五层按渲染档位钉配置，改前备份

当桌面端模组切换到安卓运行层时，部分模组自身的 `config/` 文件仍然按桌面 JVM 假设写入过键值，若不调整就会在 GL 翻译层崩溃。`compat.rs` 提供的 `downgrade_configs(run_dir, overlay)` 正是这个兜底机制：

1. 以 `run_dir/.aurora-compat-backup/config` 为备份根，**只对真正存在**的文件动手，不创建也不覆盖其它内容；
2. 对每个文件逐行匹配 `overlay`（GL 翻译 / 桌面）对应的规则集；
3. 命中键值时，把旧值落盘到备份根同级目录的原始文件名下，再写入安全值；
4. 幂等：重复调用不会反复改写，测试结果保证 `backup/` 内内容不变。

它与「字节码转换」「AWT/Swing 引用检测」「Mixin 目标判定」「推荐补装模组」并列，但只改配置文件、风险更低；FCL 走的是同一条思路，本模块只参考机制并自实现。

**Section sources**
- [compat.rs:1-20](file://src-tauri/src/compat.rs#L1-L20)
- [compat.rs:1113-1130](file://src-tauri/src/compat.rs#L1113-L1130)

## `json_provides_client` 判断逻辑

该函数的核心问题是：**这条版本的 classpath 里是否需要放上原版 `<id>.jar`？**

1. **非继承型（原版 JSON）**：默认需要放原版 jar；但若其 `libraries` 已经显式引用 `net.minecraft:client`，就不重复放入。
2. **继承型**：看 `mainClass`（转小写）是否命中自装配标记集合：
   - `net.minecraftforge`
   - `net.neoforged`
   - `cpw.mods.modlauncher`
   - `bootstraplauncher`
   - `cleanroom`

如果命中，则 `false`——即 Forge/NeoForge/Cleanroom/modlauncher/BootstrapLauncher 系加载器自己组装客户端（SRG 化的 `client` 由 installer patch 体系产出），原版 jar 在 classpath 上会被提升为自动模块，与生成的 `minecraft` 模块导出同样包，导致 `ResolutionException`。

反之返回 `true`，表示需要原版 jar，用于：

- Fabric/LegacyFabric（Knot）：Knot 没有自装配逻辑，靠扫描 classpath 找原版 jar，缺失会报「couldn't locate the game」。
- Launchwrapper 系（老 Forge ≤1.12、LiteLoader）：`mainClass = net.minecraft.launchwrapper.Launch`，需原版 jar。
- OptiFine：主类仍是原版主类，配合 `--tweakClass` 工作。

```mermaid
flowchart TD
    Start(["json_provides_client"]) --> HasInherits{"has inherits_from ?"}
    HasInherits -->|否| HasClientLib{"libraries 包含 net.minecraft:client ?"}
    HasClientLib -->|是| False["false — 已由 library 提供"]
    HasClientLib -->|否| TrueVanilla["true — 原版需要 client jar"]
    HasInherits -->|是| LowerMain{"mainClass 转小写"}
    LowerMain --> CheckMarker{"命中 forge/neoforged/modlauncher/bootstraplauncher/cleanroom ?"}
    CheckMarker -->|是| False
    CheckMarker -->|否| TrueInherited["true — Fabric/Knot/Launchwrapper/OptiFine 需要 client jar"]
```

**图表来源**
- [launch.rs:1121-1145](file://src-tauri/src/launch.rs#L1121-L1145)

**Section sources**
- [launch.rs:201-290](file://src-tauri/src/launch.rs#L201-L290)
- [launch.rs:1121-1145](file://src-tauri/src/launch.rs#L1121-L1145)

## 加载器安装与注入流程

### 统一入口与互斥

`lib.rs` 暴露 `#[tauri::command] fn install_loader(app, instance_id, loader, version)`，内部直接转发到 `loaders::install`。`install` 使用 `OnceLock<Mutex<HashSet<String>>> INSTALL_IN_FLIGHT` 对 `instance_id` 做互斥，防止同一实例同时跑多个安装器写入冲突。若已有任务在飞，直接返回错误。

随后按 `loader` 分发：

| loader | 分发目标 | 主要差异 |
|---|---|---|
| `optifine` | `install_optifine` | BMCLAPI 优先选版，失败回退官网 HTML；带反爬 UA/Referer；校验 JAR 中包含 `optifine/Installer.class`；附带内置驱动类。 |
| `liteloader` | `install_liteloader` | 读取官方元数据找到 `com.mumfrey:liteloader:{version_str}`；解析 maven-metadata.xml 得到 snapshot 文件名；构造继承自原版的版本 JSON，`mainClass = net.minecraft.launchwrapper.Launch`，`minecraftArguments` 注入 `--tweakClass com.mumfrey.liteloader.launch.LiteLoaderTweaker`。 |
| `fabric`、`legacyfabric` | 通用分支 | 从 meta.fabricmc.net / meta.legacyfabric.net 取 stable installer URL；运行时追加 `-dir`、`-mcversion`、`-loader`、版本名等参数。 |
| `forge`、`neoforge` | 通用分支 | 使用 `--installClient <game_dir>`；安装前先预置 `install_profile.json` 中声明的全部库。 |
| `cleanroom` | 通用分支 | 从 GitHub 最新 release 中挑选 `installer.jar`；以 `--directory`、`--yes`、`--no-gui` 执行。 |
| 其他 | 错误 | 提示需要去官方网站手动导入。 |

所有分支最终都走 `find_installed_version` 扫描 `<game>/versions/*/.json` 匹配安装产物名称，再用 `update_instance_loader` 写回 `loader_version`、`launch_version_id`，并把实例 `state` 置为 `ready`。

### 安装器下载与重试

通用分支先 `ensure_vanilla` 保证原版 client jar 存在，再通过 `installer_url` 构造下载链接，然后经过 `allowed_installer_url` 白名单校验，只允许已知 Maven/GitHub/ForgeCDN/FabricMC/NeoForged 域名。安装器落盘到 `<实例>/downloads/<safe_filename>.jar`，并使用 `download_to_progressing` 向 `loader-progress` 通道推送进度。

对于 Forge/NeoForge/Cleanroom，还会用 `predownload_installer_libraries` 读取安装器 ZIP 中的 `install_profile.json`，把 `libraries[].downloads.artifact[*]` 先预置进本地；官方安装器发现 SHA-1 匹配就会跳过自带下载器，从而绕过其无重试、无超时的下载实现。

### 超时与二次失败恢复

`run_installer_with_timeout` 使用 tokio 版 Command：stdin 丢弃，stdout/stderr 双管道异步收集，设置 `kill_on_drop(true)`，并在 900 秒（`INSTALLER_ATTEMPER_TIMEOUT`）超时后 kill 并拼接 stderr。安装器最大尝试 3 次；若某次非零退出，则通过 `failed_libraries_from_log` 解析 `These libraries failed to download` 段落，再从 BMCLAPI/maven 镜像优先的路径把缺失库补上，再次尝试。

```mermaid
sequenceDiagram
    participant UI as "前端"
    participant Tauri as "install_loader (lib.rs)"
    participant L as "loaders::install"
    participant G as "官方源/白名单"
    participant D as "下载与校验"
    participant R as "安装器子进程"

    UI->>Tauri: install_loader(instance_id, loader, version)
    Tauri->>L: install(app, instance_id, loader, version)
    L->>L: 取得实例互斥锁
    alt loader == optifine
        L->>G: 查 OptiFine 版本
    else loader == liteloader
        L->>G: 查 LiteLoader 元数据
    else fabric/forge/neoforge/cleanroom
        L->>G: installer_url 构造 URL
        G-->>L: 安装器地址
    end
    L->>D: download_to_progressing(安装器)
    L->>L: predownload_installer_libraries (Forge/Neo/Cleanroom)
    loop 最多 3 次
        L->>R: run_installer_with_timeout(command)
        R-->>L: stdout + stderr
        alt 失败且仍有次数
            L->>D: predownload_failed_libraries(提取坐标)
        end
    end
    L->>L: find_installed_version 扫描 versions
    L->>L: update_instance_loader 写回 launch_version_id/state
    L-->>UI: LoaderInstallResult{version_id, installer, log}
```

**图表来源**
- [lib.rs:3790-3802](file://src-tauri/src/lib.rs#L3790-L3802)
- [loaders.rs:570-1050](file://src-tauri/src/loaders.rs#L570-L1050)

**Section sources**
- [lib.rs:3790-3802](file://src-tauri/src/lib.rs#L3790-L3802)
- [loaders.rs:200-420](file://src-tauri/src/loaders.rs#L200-L420)
- [loaders.rs:570-1050](file://src-tauri/src/loaders.rs#L570-L1050)
- [loaders.rs:1300-1460](file://src-tauri/src/loaders.rs#L1300-L1460)

## Java 进程拉起、日志回传与退出码返回

### `spawn` 的行为

`prepare` 完成后，`lib.rs` 的 `launch_instance` 调用 `launch::spawn(&prepared, on_line, on_exit)`：

1. 以 `Command::new(prepared.java)` 拉起；
2. 注入 `args`、`current_dir(cwd)`、`stdout(stderr) = piped`；
3. 隐藏控制台；
4. 分别 spawn 两个 reader goroutine，把 stdout 和 stderr 每行喂给统一的 `on_line`；
5. 第三个线程 wait，最终调用 `on_exit(Option<i32>)`。

`on_line` 会把行写入实例级日志缓冲区，并通过 `game-log` 事件推向前端；`on_exit` 把实例状态置为 `exited`、清理 PID、发送 `GameExitPayload { instance_id, code }`。

### 无输出的失败诊断

当进程非零退出但整个生命周期内一个字符都没产生时，`spawn` 会插入一行提示：常见原因包括 JVM 参数格式错误（例如 `-D` 缺少 `=` 值）、Java 与实例不兼容，或崩溃发生在日志系统初始化之前。这解决了「只看到非零退出码，完全没有线索」的问题。

### 冒烟检测辅助

`launch::smoke(ctx, seconds)` 先 `prepare`，再 `spawn`，睡眠指定秒数后用 `taskkill /PID <pid> /T /F` 结束进程，并把前 400 行输出返回；对外暴露 `lib.rs::smoke_launch` 供单测/快速验证使用。

```mermaid
sequenceDiagram
    participant Tauri as "launch_instance (lib.rs)"
    participant Prep as "launch::prepare"
    participant Spawn as "launch::spawn"
    participant JVM as "Java 进程"
    participant Front as "前端"

    Tauri->>Prep: prepare(LaunchContext, report)
    Prep-->>Tauri: Prepared{java,args,cwd}
    Tauri->>Spawn: spawn(prepared, on_line, on_exit)
    Spawn->>JVM: Command.new(java).args(args).current_dir(cwd)
    JVM-->>Spawn: stdout / stderr
    Spawn->>Front: "game-log" 事件（每行）
    JVM-->>Spawn: process.exit(code)
    Spawn->>Front: "game-exit"(code)
    Note over Spawn,Front: 无输出且 code≠0 时追加排查提示
```

**图表来源**
- [launch.rs:1653-1810](file://src-tauri/src/launch.rs#L1653-L1810)
- [lib.rs:3740-3810](file://src-tauri/src/lib.rs#L3740-L3810)

**Section sources**
- [launch.rs:1653-1810](file://src-tauri/src/launch.rs#L1653-L1810)
- [lib.rs:3740-3810](file://src-tauri/src/lib.rs#L3740-L3810)

## 端到端调用顺序示例

下面给出三条端到端序列：桌面端「命令 → `LaunchContext` → `load_version` → `mirror_url_at` → download → loaders → `Command`」，安卓端「命令 → `plan_android` → 平台身份 → `boot_body` 反射 `main`」，以及 `.mrpack` 交接「命令 → `export_and_share` → 分块写 MediaStore → 三种探测分支 → FileProvider `content://`」。图中每一步都能在仓库对应文件中找到调用点。

```mermaid
sequenceDiagram
    participant FE as "前端"
    participant API as "lib.rs Tauri 命令"
    participant CTX as "launch::LaunchContext"
    participant LA as "launch::prepare（桌面）"
    participant PLAN as "plan_android（安卓）"
    participant BOOT as "boot_body（安卓）"
    participant CMD as "std::process::Command"
    participant LD as "loaders::install"
    participant HF as "handoff/export_and_share"

    FE->>API: install_loader / launch_instance / handoff_*
    API->>CTX: 从实例+设置拼装 LaunchContext
    alt 桌面端
        API->>LA: prepare(&ctx, report)
        LA->>LA: load_version + mirror_url + download_all
        API->>LD: loaders::install 安装加载器
        LA->>CMD: new(java).args(args).current_dir(cwd)
        CMD-->>FE: game-log / game-exit(code)
    else 安卓端
        API->>PLAN: plan_android(ctx)
        PLAN-->>BOOT: AndroidPlan.classpath + game_args + mainClass
        BOOT->>BOOT: build_jvm + identity_opts + 反射调用 main
        BOOT-->>FE: 阶段串与异常链
    else 交接
        API->>HF: export_and_share(instance_id)
        HF->>HF: export_pack_to → .mrpack
        HF->>HF: save_to_downloads 分块写 MediaStore
        HF->>HF: 探测 Empty / Found / Broken
        HF-->>FE: HandoffResult{path,name,size,files,launched,message}
    end
```

**图表来源**
- [lib.rs:3654-3810](file://src-tauri/src/lib.rs#L3654-L3810)
- [launch.rs:1266-1645](file://src-tauri/src/launch.rs#L1266-L1645)
- [launch.rs:1410-1589](file://src-tauri/src/launch.rs#L1410-L1589)
- [android_boot.rs:70-200](file://src-tauri/src/android_boot.rs#L70-L200)
- [handoff.rs:300-650](file://src-tauri/src/handoff.rs#L300-L650)
- [loaders.rs:420-1050](file://src-tauri/src/loaders.rs#L420-L1050)

**Section sources**
- [lib.rs:3654-3810](file://src-tauri/src/lib.rs#L3654-L3810)
- [launch.rs:360-440](file://src-tauri/src/launch.rs#L360-L440)

## 依赖关系分析

`launch.rs` 与 `loaders.rs` 之间是单向依赖：加载器安装结束后把 `launch_version_id` 写入实例，`launch_instance` 再据此构造 `LaunchContext` 进入 `prepare` 或 `plan_android`。`loaders.rs` 反向调用 `launch::find_java`、`launch::candidates`、`launch::resolve_download_source`，而 `launch.rs` 不直接知道任何加载器名字。

安卓侧新增了一条独立的启动依赖：`android_boot.rs::attempt` 依赖 `launch::plan_android`，`build_jvm` / `default_opts` / `identity_opts` 依赖 `device.rs` 的 api_level/soc_name，`boot_body` 又通过 JNI 倒序访问 `System.setProperty` 与 `URLClassLoader.newInstance`。`compat.rs` 与这两个启动路径都解耦，只提供纯字节的 `downgrade_configs`。

`.mrpack` 交接管线与上述路径完全独立，依赖 `packs.rs` 的导出能力以及 Android 的 PackageManager/MediaStore/FileProvider/JNI：`export_and_share` → `share_file` → `resolver_count`（三种 mimeType 轮询）→ `save_to_downloads`（`openOutputStream` 分块写）→ `describe(Handoff)` 产出一行人类可读文案。

```mermaid
graph LR
    Lib["lib.rs<br/>Tauri 命令"] --> Launch["launch.rs<br/>prepare/spawn/find_java"]
    Lib --> Loaders["loaders.rs<br/>install/install_*"]
    Lib --> Handoff["handoff.rs<br/>export_and_share/share_file"]
    Launch --> Files["文件系统: versions/*.json<br/>libraries/* / assets/*"]
    Loaders --> Files
    Launch --> Cmd["std::process::Command"]
    Loaders --> TokioCmd["tokio::process::Command"]
    Launch --> Plan["plan_android"]
    Plan --> Boot["android_boot.rs<br/>attempt/boot_body"]
    Boot --> Runtime["android_runtime.rs<br/>build_jvm/identity_opts"]
    Boot --> Device["device.rs<br/>api_level/soc_name"]
    Launch --> Compat["compat.rs<br/>downgrade_configs"]
    Handoff --> Packs["packs.rs<br/>export_pack_to"]
    Handoff --> Provider["Android FileProvider<br/>content:// URI"]
```

**图表来源**
- [lib.rs:1-80](file://src-tauri/src/lib.rs#L1-L80)
- [launch.rs:1-110](file://src-tauri/src/launch.rs#L1-L110)
- [loaders.rs:1-70](file://src-tauri/src/loaders.rs#L1-L70)
- [handoff.rs:380-650](file://src-tauri/src/handoff.rs#L380-L650)
- [android_runtime.rs:712-770](file://src-tauri/src/android_runtime.rs#L712-L770)
- [android_boot.rs:70-140](file://src-tauri/src/android_boot.rs#L70-L140)
- [AndroidManifest.xml:50-72](file://src-tauri/gen/android/app/src/main/AndroidManifest.xml#L50-L72)

**Section sources**
- [lib.rs:1-80](file://src-tauri/src/lib.rs#L1-L80)
- [launch.rs:1-110](file://src-tauri/src/launch.rs#L1-L110)
- [loaders.rs:1-70](file://src-tauri/src/loaders.rs#L1-L70)

## 性能考虑

1. **Java 探测缓存**：`probe_java_map` 缓存 5 分钟，避免每次实例启动都串行执行 `java -version`；多 JDK 机器的候选路径会通过 scoped thread 并发探测。
2. **下载源探测缓存**：`resolve_download_source` 的进程内 cache 有效期 600 秒，一次会话中 `auto` 只探测一次官方/BMCLAPI 可达性。
3. **native 管线批量下载**：asset index 先行后再把所有 item（client jar + libraries + 资源对象）放进同一大批量 `download_all`，消除旧 compat 管线的两次串行等待。
4. **natives 增量重建**：`.aurora-natives` marker 记录 client jar SHA-1，只有 jar 变化才删除并重解压，避免同版本重复解压。
5. **安装器下载预置**：Forge/Neo/Cleanroom 在安装前先预置 `install_profile.json` 的库，让官方安装器跳过自身下载器，避开其无超时/无重试缺陷。
6. **安装器 900 秒超时 + `kill_on_drop`**：避免网络僵死时挂住安装进程。
7. **Java 进程流式回传**：stdout/stderr 各自 BufReader 在线程内逐行读取，不做全量缓存，内存增长受 `get_instance_log` 侧管理。
8. **安卓端 JVM 单例**：`ensure_jvm` 在全局 `Mutex<Option<JniHandle>>` 中只建一份 JVM；进程内第二次 `attach_current_thread` 直接复用，不需要重复 `dlopen libjvm.so`。
9. **平台属性按需下发**：`identity_opts` 的空值省略避免把桌面默认值泄漏到安卓 JVM，同时也减少不必要的系统属性读写。
10. **`downgrade_configs` 幂等**：只写确实变化的键，测试覆盖重复调用仍保持备份目录一致。
11. **`.mrpack` 交接分块写**：`WRITE_CHUNK = 512 * 1024`，每块调用 `env.delete_local_ref(chunk)` 主动释放局部引用，避免上百 MB 整合包触发 ART local reference table overflow 直接 abort。
12. **`resolver_count` 三次短路**：三种 mimeType 按 `application/x-modrinth-modpack` → `application/x-mrpack` → `application/zip` 顺序探测，命中 `Found` 立刻 break，不把三次包可见性查询全做一遍。
13. **`HandoffResult` 轻量**：`size`、`files`、`path`、`name`、`launched`、`message` 都是即时计算的标量值，不在 Rust 侧缓存大对象。
14. **`result_file` 只写一次**：`set_result` 每次调用覆写 `boot-result.txt`，启动路径只读一次，无锁竞争。

[无来源标注，因为本节为基于已引用实现的概括]

## 常见启动失败排查指引

### 1. Java 版本不匹配

**现象**：`prepare` 阶段直接返回错误，或启动后立即被 JVM 拒绝；安卓端报 `UnsupportedClassVersionError`。

**根因与定位**：
- `load_version` 解析出的 `javaVersion.majorVersion` 小于所选 JDK；若版本清单未声明则回退 17。
- `find_java` 的决策顺序是：preferred 且 ≥ required → exact required → higher first → 列举所有候选并报错。
- 安卓端会在 `attempt` 的 JVM 阶段比较 `running_java` 与 `required_java`，低版时报错并建议从最近任务划掉重启以避免「一个进程一个 JVM」的固有限制；此时 `detail` 会明确指出「运行时 Java X 低于版本要求的 Y，主类大概率报 UnsupportedClassVersionError」。

**排查建议**：检查实例设置的 Java 路径、版本清单 `javaVersion`、`find_java` 错误信息中的候选列表；安卓端查看 `last_result()` 或 `boot-result.txt` 中的 Java 版本对比行。

**Section sources**
- [launch.rs:970-1120](file://src-tauri/src/launch.rs#L970-L1120)
- [launch.rs:1280-1305](file://src-tauri/src/launch.rs#L1280-L1305)
- [android_boot.rs:120-210](file://src-tauri/src/android_boot.rs#L120-L210)

### 2. 主类不存在或 classpath 异常

**现象**：JVM 无法启动 main class，或抛出 `NoClassDefFoundError` / `ResolutionException`。

**根因与定位**：
- `mainClass` 来自 `VersionJson.mainClass`，若缺失则 `prepare` 直接报错。
- 原版 jar 位置由 `json_provides_client` 决定：Forge/NeoForge/Cleanroom 等自装配加载器不应带上原版 jar，否则会生成自动模块并与生成的 `minecraft` 模块冲突；Fabric/Knot、Launchwrapper、LiteLoader、OptiFine 需要原版 jar。
- 安卓端若 classpath 为空，`attempt` 会在 stage 停留在 `classpath`，并提示先去安装包页面装游戏或加载器。
- 反射调用第 ④ 步会用 `getClassLoader` 判断类是否真的来自我们自己的 `URLClassLoader`；若是「另有其人」，通常是父加载器残留同名类。
- 若安装了 LiteLoader，需确认对应的 `*-LiteLoader` 版本 JSON 确实包含 `--tweakClass com.mumfrey.liteloader.launch.LiteLoaderTweaker`。

**排查建议**：核对 `launch_version_id` 指向的 JSON 中的 `mainClass` 与 `arguments.game`；对比 `json_provides_client` 的判定分支；安卓端看第 ④ 步的「命中 / 另有其人」那行。

**Section sources**
- [launch.rs:1121-1145](file://src-tauri/src/launch.rs#L1121-L1145)
- [launch.rs:1410-1589](file://src-tauri/src/launch.rs#L1410-L1589)
- [android_boot.rs:240-300](file://src-tauri/src/android_boot.rs#L240-L300)
- [loaders.rs:1051-1140](file://src-tauri/src/loaders.rs#L1051-L1140)

### 3. 端口占用或服务启动失败

**现象**：冒烟检测提前失败，或局域网联机服务端口不可用。

**根因与定位**：
- `smoke` 通过 `sleep(seconds)` 后强制 `taskkill /PID <pid> /T /F`；如果后台端口已被占用，相关服务启动后会立即退出。
- `launch_instance` 在成功 spawn 后把 PID 写入 `state.pids`，`kill_instance` 通过它杀掉进程树。
- AI 伙伴服务启动失败不会阻断游戏启动，而是发送 `[AI] 伙伴服务启动失败：...` 日志行。

**排查建议**：查看 game-log 中是否出现 AI 服务启动失败消息；先用 `get_instance_log` 拉取完整历史确认哪一步最早失败。

**Section sources**
- [launch.rs:1811-1830](file://src-tauri/src/launch.rs#L1811-L1830)
- [lib.rs:3740-3810](file://src-tauri/src/lib.rs#L3740-L3810)

### 4. 内存不足 / OOM

**现象**：启动期 Full GC 频繁，模组加载缓慢，或启动失败。

**根因与定位**：
- 仅在 native 管线 + `jvm_optimize == true` 时才会注入固定初始堆：`heap_args` 生成 `-Xmx<memory>M` 与 `-Xms<Xmx/2 夹在 512..2048>M`；compat 管线只加 `-Xmx`。
- 默认内存为 4096 MB，可通过实例设置调整；min 512 被钳制。
- GC 预设（g1/zgc）在 `gc_preset_args` 中按 JDK 版本选择；ZGC 低于 15 回退 G1，21+ 追加 ZGenerational。
- 安卓端 JVM 由 `default_opts` 以 `-Xmx` + `-Xss1m` + `-Dsun.java.command=aurora.runtime.boot` 拉起，内存不足时 `describe_jint(-4)` 会输出 `JNI_ENOMEM（内存不够，堆给大了）`。

**排查建议**：把实例内存调高到 6144/8192，开启 native + JVM 优化；观察启动日志中是否有 Full GC 或 metaspace 扩容；安卓端关注 JNI 返回码含义。

**Section sources**
- [launch.rs:1645-1706](file://src-tauri/src/launch.rs#L1645-L1706)
- [android_runtime.rs:810-845](file://src-tauri/src/android_runtime.rs#L810-L845)

### 5. 下载或镜像问题

**现象**：启动卡在网络请求，或安装器反复失败。

**根因与定位**：
- `mirror_url` / `mirror_url_at` 覆盖 piston-meta、piston-data/assets、maven.forge/neoforge、libraries 等主机；未知主机返回 None 走官方。
- `candidates` 对 `bmclapi` 优先镜像、`auto` 优先官方、`custom:<base>` 优先自定义 BMCLAPI 布局。
- 安装器日志中的 `These libraries failed to download` 会被 `failed_libraries_from_log` 解析并预下载到 BMCLAPI/maven/sponge/maven central，最多 3 次重试，超时 900 秒。

**排查建议**：把下载源改为 `bmclapi` 或 `auto`，检查日志中的预下载失败条目；对 Cleanroom/Forge 关注预置库是否已全部完成。

**Section sources**
- [launch.rs:360-440](file://src-tauri/src/launch.rs#L360-L440)
- [loaders.rs:200-420](file://src-tauri/src/loaders.rs#L200-L420)
- [loaders.rs:1300-1460](file://src-tauri/src/loaders.rs#L1300-L1460)

### 6. 安卓 `dlopen` 失败或符号抢占

**现象**：安卓端 JVM 拉起失败，错误中出现「dlopen libjvm.so 失败」或预加载某 so 失败。

**根因与定位**：
- `build_jvm` 严格按 `libc++_shared.so → libandroid-spawn.so → libjli.so` 的顺序尝试 `open_lib`，任一失败都会记录 to 具体文件名与详情，再继续加载 libjvm；
- libjvm 加载成功后，`create` 查找的是 `JNI_CreateJavaVM`，不存在时明确报「libjvm.so 里没有 JNI_CreateJavaVM」；
- 若应用私有目录被 linker 禁止 `dlopen`，`device.rs::dlopen_probe` 会把探针结果（「linker 没堵」或「dlopen 被拒：…」）放在设备就绪报告中。

**排查建议**：优先看报错里「预加载 … 失败：…」，确认对应 so 是否存在、ROM 是否从 `/apex` 释放；若链路全部通过但仍报错，再看 `describe_jint` 给出的 JNI 返回码。

**Section sources**
- [android_runtime.rs:712-770](file://src-tauri/src/android_runtime.rs#L712-L770)
- [android_runtime.rs:863-900](file://src-tauri/src/android_runtime.rs#L863-L900)
- [device.rs:260-320](file://src-tauri/src/device.rs#L260-L320)

### 7. 模组 `config/` 导致在 GL 翻译层崩溃

**现象**：加载器安装成功、类能加载，但进入渲染阶段后立刻崩溃。

**根因与定位**：
- 这类模组通常留有关闭入口，动配置比改字节码安全；`downgrade_configs` 会扫描 `config/` 下可调文件，命中则改前备份到 `.aurora-compat-backup/config`。
- 只改**真实存在**的文件，幂等执行不会叠加改动。
- 该行为是 `compat.rs` 的第五层机制，不参与字节码变换与 AWT/Swing 引用识别。

**排查建议**：切换渲染档位后重新执行一次 downgrade，对比 backup 目录确认改了哪些键；必要时恢复后单独逐项放开。

**Section sources**
- [compat.rs:1-20](file://src-tauri/src/compat.rs#L1-L20)
- [compat.rs:1113-1130](file://src-tauri/src/compat.rs#L1113-L1130)

### 8. `.mrpack` 交接：没人接收、选择器空白、或共享目录没写进去

**现象**：点击「交给手机运行层」后要么弹出一个空选择面板，要么返回「没有运行层」却提示下载目录已写好，又或者提示 `ActivityNotFoundException`。

**根因与定位**：`handoff.rs` 把结果分成三类——

| 分支 | 触发条件 | 前端行为 |
|---|---|---|
| `Probe::Found` | 至少一个 App 对 `application/x-modrinth-modpack`、`application/x-mrpack` 或 `application/zip` 任意一项的 `queryIntentActivities` 返回 > 0 | 用 `Intent.createChooser` 弹出选择器；`launched=true`，消息里附 MIME 名 |
| `Probe::Empty` | 三种 mimeType 都确定返回 0 | 不走系统选择器，直接说清楚缺运行层；`launched=false` |
| `Probe::Broken` | 探测调用本身失败（MIUI 的 PackageManager 在工作线程抛异常） | 改成直接把 VIEW 意图交给系统：有人接则系统弹自己的「用哪个应用打开」，没人接则 `startActivity` 抛 `ActivityNotFoundException`，归入 `Handoff::NoRuntime` |

三个关键实现细节：

- **`queries` 清单必须登记 mimeType**：`AndroidManifest.xml` 的 `<queries>` 只声明了 VIEW + 三种 mimeType，不登记的话 `queryIntentActivities` 永远返回 0，「有没有装运行层」就无从判断，只能盲弹一个可能空白的选择器。
- **分块写 MediaStore 输出流**：`save_to_downloads` 用 `openOutputStream` 返回 `java.io.OutputStream`，512 KiB slab 循环读取，每块构造完后立即 `delete_local_ref(chunk)`。ART 的局部引用表上限是几百项，数百 MB 整合包的上千次迭代若不主动释放就是 local reference table overflow 直接 abort；此前按 `ParcelFileDescriptor` 写的分支会出现「insert 成功、内容没写进去」的空行。
- **`ContentValues.put` 签名是 `(Ljava/lang/String;Ljava/lang/String;)V`**，写成 `Z` 返回布尔时 ART 报 NoSuchMethodError，共享目录那份就永远写不成；另外不写 `_mime_type`，否则 MediaProvider 会把「我的新世界.mrpack」变成「我的新世界.mrpack.zip」，运行层导入页按 `.mrpack` 后缀过滤就找不到。
- **`fileprovider_authority` 动态拼接**：authority 是 `${applicationId}.fileprovider`，只能运行时从包名推导，不能写死。
- **apk 保持 MIT**：只导出 `.mrpack` 并通过 `content://` URI 交给外部运行层，APK 自身不包含任何 GPL/LGPL/AGPL 运行层代码。

**排查建议**：先看 message 是否带「探测：…」——那说明是探测环节出问题而非真没人接；若带 `ActivityNotFoundException`，说明系统也没找到目标，需要先从「下载/Aurora/{name}.mrpack」手动点开；注意 Android 10 以下写不进共享下载目录，会返回那条错误。

**Section sources**
- [handoff.rs:1-120](file://src-tauri/src/handoff.rs#L1-L120)
- [handoff.rs:250-380](file://src-tauri/src/handoff.rs#L250-L380)
- [handoff.rs:380-650](file://src-tauri/src/handoff.rs#L380-L650)
- [AndroidManifest.xml:1-25](file://src-tauri/gen/android/app/src/main/AndroidManifest.xml#L1-L25)
- [AndroidManifest.xml:50-72](file://src-tauri/gen/android/app/src/main/AndroidManifest.xml#L50-L72)

### 9. 表面线程（Surface）阶段失败

**现象**：`attempt` 返回 `ok=false`，`stage = "Surface"`，消息形如「起不来 Surface 页：…」。

**根因与定位**：这是指真正把 `boot_body` 排进 `android_gl::boot_on_surface` 之前就失败了，不是 `boot_body` 内部 ①~⑥ 的阶段；多半是 Surface 线程不可用或 EGL 上下文尚未 current。

**排查建议**：确认是从渲染线程发起的自检（`MinecraftActivity` 的 singleTask 页面），不要在普通 Activity 里直接调 `attempt`。

**Section sources**
- [android_boot.rs:200-360](file://src-tauri/src/android_boot.rs#L200-L360)
- [AndroidManifest.xml:44-50](file://src-tauri/gen/android/app/src/main/AndroidManifest.xml#L44-L50)

## 结论

这套设计把「实例元数据」和「运行时启动」彻底解耦：`loaders.rs` 负责把各加载器需要的资源、依赖和 launchable version JSON 准备好，`launch.rs` 承担稳定的启动编排。`pipeline_of` 在 `prepare` 入口处分叉 native 与 compat 两条实现，`json_provides_client` 依据主类特征和 `inheritsFrom` 决定原版 jar 是否上 classpath，两者共同保证了 Fabric/Knot 与 Forge/NeoForge/Cleanroom 的不同加载模型都能正确启动。

桌面端通过 `Prepared { java, args, cwd }` + `std::process::Command` 拉起 JVM，并以行级别日志和无输出时的失败提示把可观测性传递给前端；安卓端则由 `plan_android` 回答「缺什么」、`build_jvm` 预加载共享库并以 RTLD_GLOBAL 避免符号抢占、`identity_opts` 按需下发 `os.name/os.version/cpu.name/ActiveProcessorCount`、`compat::downgrade_configs` 按渲染档位把已存在的 `config/` 钉回安全值，最终在 Surface 已 current 的线程上用 `URLClassLoader` 反射调用 `main`。

安卓侧还带来了两项新的可观测设计：`BootAttempt` 的 stage 字段在「计划 → classpath → 运行层 → JVM → 已排队 → Surface」逐级推进，使得 `UnsupportedClassVersionError` 和「classpath 根本不全」成为两条不同的排查路径；`set_result` 同时在 `static RESULT` 内存缓存与 `boot-result.txt` 落盘，因为游戏 `System.exit` 会顺带杀掉整个启动器进程，下次启动优先读内存、再回落到文件，从而显示上一次结论。

与之并列的 `.mrpack` 交接管线（`handoff.rs`）完全不依赖任何 copyleft 运行层：Aurora 本身保持 MIT 许可证，只通过 FileProvider 的 `content://` URI 把包交给用户在系统中已有的 FCL / Zalith / Amethyst。`HandoffResult` 的三个字段组合（`path/name/size/files/launched/message`）配合 `Probe::Empty | Found | Broken` 三态探测，既避免了 MIUI 上包可见性导致的空选择器，也让「真没人接」和「问不出来」两类问题在前端呈现为可区分的文案。

两条启动路径共享同一份 `LaunchContext` 与 `VersionJson` 解析结果，但在是否执行外部 JVM、如何拼装 classpath、以及如何报告错误这几个关键点上清晰分开，避免了「手机上也想 spawn 子进程」或「桌面端拿到安卓独有属性」两类混淆。

[无来源标注，因为本节为全文总结]