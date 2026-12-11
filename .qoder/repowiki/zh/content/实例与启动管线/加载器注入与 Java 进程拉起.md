# 加载器注入与 Java 进程拉起

<cite>
**本文引用的文件**
- [lib.rs](file://src-tauri/src/lib.rs)
- [launch.rs](file://src-tauri/src/launch.rs)
- [loaders.rs](file://src-tauri/src/loaders.rs)
- [Cargo.toml](file://src-tauri/Cargo.toml)
</cite>

## 目录

1. [引言](#引言)
2. [项目结构与职责划分](#项目结构与职责划分)
3. [启动上下文与管线分叉入口](#启动上下文与管线分叉入口)
4. [加载器安装与注入流程](#加载器安装与注入流程)
5. [版本清单合并与 `json_provides_client` 判断](#版本清单合并与-json_provides_client-判断)
6. [JVM 参数、游戏参数与 `Prepared` 构造](#jvm-参数游戏参数与-prepared-构造)
7. [Java 进程拉起、日志回传与退出码返回](#java-进程拉起日志回传与退出码返回)
8. [端到端调用顺序示例](#端到端调用顺序示例)
9. [依赖关系分析](#依赖关系分析)
10. [性能考虑](#性能考虑)
11. [常见启动失败排查指引](#常见启动失败排查指引)
12. [结论](#结论)

## 引言

Aurora 启动器的核心目标是把「实例配置 → 下载资源 → 解析加载器 → 拉起 JVM」串成一条可观测的流水线。本次技术设计聚焦两个部分：

1. **加载器注入**：Fabric、Forge、NeoFabric、Cleanroom、LiteLoader、OptiFine 等加载器如何自动安装、扫描 manifest，并把 launchable version JSON 写回 `<实例>/game/versions/...`。
2. **Java 进程拉起**：`launch.rs` 如何通过 `prepare` 生成 `Prepared { java, args, cwd }`，再通过 `std::process::Command` 拼接 JVM 参数（Xms/Xmx、GC 预设、JVM optimize 开关）、Minecraft 运行参数、窗口参数，最终 spawn 子进程并把日志、退出码推给前端。

本文不直接粘贴源码，而是通过路径引用定位实现位置，以便读者在仓库中逐行核对。

[无来源标注，因为本节为概念性介绍]

## 项目结构与职责划分

Rust Tauri crate 的模块组织遵循功能分层：

| 模块 | 职责 |
|---|---|
| `lib.rs` | 暴露 Tauri 命令；装配 `LaunchContext`；处理账号、设置、实例状态、PID 表、日志队列；定义 `install_loader` / `launch_instance` / `smoke_launch` 等命令。 |
| `launch.rs` | 启动管线：`pipeline_of`、`prepare`、`spawn`、`load_version`、`find_java`、`mirror_url`、`candidates`、`gc_preset_args`、`heap_args`、`json_provides_client` 等。 |
| `loaders.rs` | 各加载器安装器安装逻辑、安装过程进度上报、失败库预下载、安装后版本扫描与实例元数据更新。 |
| `Cargo.toml` | crate 声明为 staticlib/cdylib/rlib，依赖 reqwest、tokio、zip、serde_json 等。 |

```mermaid
graph TB
    Tauri["Tauri 命令层<br/>lib.rs"] --> Launcher["Launcher 状态与日志桥<br/>lib.rs"]
    Launcher --> Prepare["prepare<br/>launch.rs"]
    Launcher --> Spawn["spawn<br/>launch.rs"]
    Tauri --> Install["install / install_optifine / install_liteloader<br/>loaders.rs"]
    Prepare --> LoadVersion["load_version / merge_child<br/>launch.rs"]
    Prepare --> Download["mirror_url / candidates / download_all<br/>launch.rs"]
    Prepare --> GC["gc_preset_args / heap_args<br/>launch.rs"]
    Spawn --> Process["std::process::Command<br/>launch.rs"]
    LoadVersion --> LoaderCheck["json_provides_client<br/>launch.rs"]
```

**图表来源**
- [lib.rs:3654-3810](file://src-tauri/src/lib.rs#L3654-L3810)
- [launch.rs:1266-1810](file://src-tauri/src/launch.rs#L1266-L1810)
- [loaders.rs:600-1050](file://src-tauri/src/loaders.rs#L600-L1050)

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
- **Compat pipeline**：沿用旧版“先装 index，再串行全部下载、最后拉 assets”的两阶段顺序；不使用并发批次优化，也不注入 JVM GC 预设和 `-Xms`；最终仍以相同方式拼出 main class 并 spawn。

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

## 版本清单合并与 `json_provides_client` 判断

### `merge_child` 的关键语义

`merge_child(parent, child)` 负责把继承链末端 JSON 合并进祖先：扩展 `libraries`、合并 `arguments.game/jvm`、保留或覆盖 `minecraftArguments`、`mainClass`、`asset_index`、`assets`、`downloads`、`java_version`、`logging`、`version_type`，并**始终把 `inherits_from` 记录下来**。这里有一句重要注释：`merge_child` 的结果代表「继承型」版本，加载器启动时据此不放原版 client jar，这一判定发生在 `json_provides_client`。

### `json_provides_client(version)` 的判断逻辑

该函数回答的核心问题是：**这条版本的 classpath 里是否需要放上原版 `<id>.jar`？**

1. **非继承型（原版 JSON）**：默认需要放原版 jar；但若其 `libraries` 已经显式引用 `net.minecraft:client`，就不重复放入。
2. **继承型**：看 `mainClass`（转小写）是否命中自装配标记集合：
   - `net.minecraftforge`
   - `net.neoforged`
   - `cpw.mods.modlauncher`
   - `bootstraplauncher`
   - `cleanroom`

如果命中，则 `false`——即 Forge/NeoForge/Cleanroom/modlauncher/BootstrapLauncher 系加载器自己组装客户端（SRG 化的 `client` 由 installer patch 体系产出），原版 jar 在 classpath 上会被提升为自动模块，与生成的 `minecraft` 模块导出同样包，导致 `ResolutionException`。

反之返回 `true`，表示需要原版 jar，用于：

- Fabric/LegacyFabric（Knot）：Knot 没有自装配逻辑，靠扫描 classpath 找原版 jar，缺失会报 “couldn't locate the game”。
- Launchwrapper 系（老 Forge ≤1.12、LiteLoader）：`mainClass = net.minecraft.launchwrapper.Launch`，需原版 jar。
- OptiFine：主类仍是原版主类，配合 `--tweakClass` 工作。

测试用例覆盖了上述情形以及 `merge_child` 后必须仍保留 `inherits_from` 的场景，避免误判把原版 jar 放进 Forge 的 classpath。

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
- [launch.rs:201-256](file://src-tauri/src/launch.rs#L201-L256)

### `load_version`：递归继承与深度保护

`load_version(ctx, id, depth)` 先查 `<game>/versions/{id}/{id}.json`，不存在再查共享 root 对应路径，否则报错；解析后若 `id` 为空则回填入参；初始化 `client_jar_id`；若存在 `inheritsFrom` 则以 `depth + 1` 递归加载父版本，再交给 `merge_child(parent, version)`。深度超过 8 直接抛错，防止坏清单造成无限递归。

**Section sources**
- [launch.rs:201-290](file://src-tauri/src/launch.rs#L201-L290)
- [launch.rs:1121-1145](file://src-tauri/src/launch.rs#L1121-L1145)

## JVM 参数、游戏参数与 `Prepared` 构造

`prepare` 的输入是 `&LaunchContext` 和一个 `report: &Fn(&str)` 回调；输出是 `Prepared { java: PathBuf, args: Vec<String>, cwd: PathBuf }`。

### 关键步骤时序

1. 根据是否配代理创建 bootstrap HTTP Client，解析 effective download source（`resolve_download_source` 对 `auto` 有 10 分钟进程内缓存）。
2. 通过 `pipeline_of` 选择管线；compat 模式下报告“兼容模式”。
3. `load_version` 拿到完整清单，从中读 `javaVersion.majorVersion`（缺省 17）。
4. `find_java(preferred, required)` 选出满足最小版本的 Java：优先同名/同路径的 preferred，其次精确等于 required，其次更高的首个 JDK，最后汇总所有候选路径和版本号报错。Java 探测结果通过 `probe_java_map` 缓存 5 分钟，并发 spawn 减少多 JDK 机器上的启动耗时。
5. 扫描 `version.libraries`：按 `rules.allow/disallow` 过滤，解析 `library_artifact`（classifier 优先），补齐 maven 相对路径，已有则跳过，否则加入下载清单；同时解析 `natives-windows` 模板里的 `${arch} → 64` 模板，收集 natives 解压任务。
6. 解析 assetIndex；按管线决定是“index 先行 + 剩余批量并行”，还是“全部打包一次并行 + 后续 resources 再并行”。
7. 若 index 标记 `virtual`/`map_to_resources`，把虚拟资源映射为 `resources` 或 `virtual/legacy` 下的副本。
8. `natives` 目录按 `.aurora-natives` marker 中的 client jar SHA-1 做失效判断；不同 jar 自动删掉旧 natives 重解压。
9. 按 `json_provides_client` 决定 classpath 是否包含 client jar。
10. 填充 placeholders：`auth_player_name`、`version_name`、`game_directory`、`assets_root`、`assets_index_name`、`auth_uuid`、`auth_access_token`、`clientid`、`auth_xuid`、`user_type`、`version_type`、`natives_directory`、`launcher_name`/`launcher_version`、`classpath`、`classpath_separator`、`library_directory`、`user_properties`、`resolution_width`、`resolution_height`。
11. 组装 JVM 参数：先收集 `arguments.jvm`，如未出现 `-cp/-classpath` 则注入；补充 authlib agent 参数、AI 参数；确保 `-Djava.library.path=<natives>`、`-Dminecraft.launcher.brand=Aurora`、`-Dminecraft.launcher.version=<crate_version>`。
12. **JVM 优化注入（仅 native + jvm_optimize）**：
    - 调用 `gc_preset_args(jvm_gc, required_java)`；
    - 若返回非空，先 `retain(|arg| !COLLECTORS.contains(...))` 移除版本清单自带的 GC 标志，再注入预设，随后追加 `ctx.extra_jvm_args` 拆分后的每项；
    - 随后注入 `heap_args(memory_mb)`，即 `-Xmx<memory>M` 和 `-Xms<Xmx/2 夹在 512..2048>M`；
    - 关闭管线或非优化模式只追加 `-Xmx`，不注入 `-Xms`。
13. 强制追加 `mainClass`，作为最后一个 JVM 选项之前的必要参数；接着追加 `arguments.game`（或使用旧的 `minecraftArguments` 按空白切分）。
14. **Native pipeline 特化**：追加 `ctx.extra_game_args` 拆开的每一项，若 `fullscreen` 为真则追加 `--fullscreen`。
15. 返回 `Prepared { java: java_path, args, cwd: ctx.instance_dir }`。

### 重要细节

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

下面给出一个“命令 → `LaunchContext` → `load_version` → `mirror_url_at` / `mirror_url` → download → loaders → Command”的完整序列。图中每一步都能在仓库对应文件中找到调用点。

```mermaid
sequenceDiagram
    participant FE as "前端命令"
    participant API as "lib.rs Tauri 命令"
    participant CTX as "launch::LaunchContext"
    participant V as "launch::load_version"
    participant M as "mirror_url/candidates"
    participant DL as "download/download_all"
    participant LD as "loaders::install"
    participant LA as "launch::prepare"
    participant C as "std::process::Command"

    FE->>API: install_loader / launch_instance
    API->>CTX: 从实例+设置拼装 LaunchContext
    API->>LA: prepare(&ctx, report)
    LA->>V: load_version(ctx, version_id, 0)
    V-->>LA: merged VersionJson
    LA->>M: mirror_url(url, id) / candidates(source, id)
    M-->>LA: [镜像URL..., 官方URL...]
    LA->>DL: download / download_all(items)
    DL-->>LA: 文件已就位
    API->>LD: loaders::install(app, id, loader, ver)
    LD->>LD: ensure_vanilla + installer_url + download_to_progressing
    LD->>C: tokio::process::Command (安装器)
    C-->>LD: 输出 + 退出码
    LD-->>API: LoaderInstallResult
    API->>LA: prepare 再次被 launch_instance 调用
    LA->>C: std::process::Command.java(args, cwd)
    C-->>FE: game-log / game-exit(code)
```

**图表来源**
- [lib.rs:3654-3810](file://src-tauri/src/lib.rs#L3654-L3810)
- [launch.rs:360-440](file://src-tauri/src/launch.rs#L360-L440)
- [launch.rs:1266-1645](file://src-tauri/src/launch.rs#L1266-L1645)
- [loaders.rs:420-1050](file://src-tauri/src/loaders.rs#L420-L1050)

**Section sources**
- [lib.rs:3654-3810](file://src-tauri/src/lib.rs#L3654-L3810)
- [launch.rs:360-440](file://src-tauri/src/launch.rs#L360-L440)

## 依赖关系分析

`launch.rs` 和 `loaders.rs` 之间是单向依赖：加载器安装结束后把 `launch_version_id` 写入实例，`launch_instance` 再据此构造 `LaunchContext` 进入 `prepare`。`loaders.rs` 反向调用 `launch::find_java`、`launch::candidates`、`launch::resolve_download_source`，而 `launch.rs` 不直接知道任何加载器名字。

```mermaid
graph LR
    Lib["lib.rs<br/>Tauri 命令"] --> Launch["launch.rs<br/>prepare/spawn/find_java"]
    Lib --> Loaders["loaders.rs<br/>install/install_*"]
    Loaders --> Launch
    Launch --> Files["文件系统: versions/*.json<br/>libraries/* / assets/*"]
    Loaders --> Files
    Launch --> Cmd["std::process::Command"]
    Loaders --> TokioCmd["tokio::process::Command"]
```

**图表来源**
- [lib.rs:1-80](file://src-tauri/src/lib.rs#L1-L80)
- [launch.rs:1-110](file://src-tauri/src/launch.rs#L1-L110)
- [loaders.rs:1-70](file://src-tauri/src/loaders.rs#L1-L70)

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

[无来源标注，因为本节为基于已引用实现的概括]

## 常见启动失败排查指引

### 1. Java 版本不匹配

**现象**：`prepare` 阶段直接返回错误，或启动后立即被 JVM 拒绝。

**根因与定位**：
- `load_version` 解析出的 `javaVersion.majorVersion` 小于所选 JDK；若版本清单未声明则回退 17。
- `find_java` 的决策顺序是：preferred 且 ≥ required → exact required → higher first → 列举所有候选并报错。
- 多 JDK 场景下，建议通过实例 `java.exe` 明确指向期望 JDK，并确认其在候选列表中能被正确探测。

**排查建议**：检查实例设置的 Java 路径、版本清单 `javaVersion`、`find_java` 错误信息中的候选列表。

**Section sources**
- [launch.rs:970-1120](file://src-tauri/src/launch.rs#L970-L1120)
- [launch.rs:1280-1305](file://src-tauri/src/launch.rs#L1280-L1305)

### 2. 主类不存在或 classpath 异常

**现象**：JVM 无法启动 main class，或抛出 `NoClassDefFoundError` / `ResolutionException`。

**根因与定位**：
- `mainClass` 来自 `VersionJson.mainClass`，若缺失则 `prepare` 直接报错。
- 原版 jar 位置由 `json_provides_client` 决定：Forge/NeoForge/Cleanroom 等自装配加载器不应带上原版 jar，否则会生成自动模块并与生成的 `minecraft` 模块冲突；Fabric/Knot、Launchwrapper、LiteLoader、OptiFine 需要原版 jar。
- 若安装了 LiteLoader，需确认对应的 `*-LiteLoader` 版本 JSON 确实包含 `--tweakClass com.mumfrey.liteloader.launch.LiteLoaderTweaker`。

**排查建议**：核对 `launch_version_id` 指向的 JSON 中的 `mainClass` 与 `arguments.game`；对比 `json_provides_client` 的判定分支。

**Section sources**
- [launch.rs:1121-1145](file://src-tauri/src/launch.rs#L1121-L1145)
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

**排查建议**：把实例内存调高到 6144/8192，开启 native + JVM 优化；观察启动日志中是否有 Full GC 或 metaspace 扩容。

**Section sources**
- [launch.rs:1645-1706](file://src-tauri/src/launch.rs#L1645-L1706)
- [lib.rs:60-160](file://src-tauri/src/lib.rs#L60-L160)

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

## 结论

这套设计把“实例元数据”和“运行时启动”解耦：`loaders.rs` 负责把各加载器需要的资源、依赖和 launchable version JSON 准备好，`launch.rs` 则承担稳定的启动编排。`pipeline_of` 在 `prepare` 入口处分叉 native 与 compat 两条实现，`json_provides_client` 依据主类特征和 `inheritsFrom` 决定原版 jar 是否上 classpath，两者共同保证了 Fabric/Knot 与 Forge/NeoForge/Cleanroom 的不同加载模型都能正确启动。最终通过 `Prepared { java, args, cwd }` + `std::process::Command` 拉起 JVM，并以行级别日志和无输出时的失败提示把可观测性传递给前端。

[无来源标注，因为本节为全文总结]