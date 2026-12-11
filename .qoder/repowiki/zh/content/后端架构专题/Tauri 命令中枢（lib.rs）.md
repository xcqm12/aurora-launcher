# Tauri 命令中枢（lib.rs）

<cite>
**本文档引用的文件**
- [lib.rs](file://src-tauri/src/lib.rs)
- [Cargo.toml](file://src-tauri/Cargo.toml)
- [main.rs](file://src-tauri/src/main.rs)
- [ai.rs](file://src-tauri/src/ai.rs)
- [auth.rs](file://src-tauri/src/auth.rs)
- [changelog.rs](file://src-tauri/src/changelog.rs)
- [content.rs](file://src-tauri/src/content.rs)
- [launch.rs](file://src-tauri/src/launch.rs)
- [loaders.rs](file://src-tauri/src/loaders.rs)
- [lyrics.rs](file://src-tauri/src/lyrics.rs)
- [moddb.rs](file://src-tauri/src/moddb.rs)
- [music.rs](file://src-tauri/src/music.rs)
- [multiplayer.rs](file://src-tauri/src/multiplayer.rs)
- [packs.rs](file://src-tauri/src/packs.rs)
- [playlists.rs](file://src-tauri/src/playlists.rs)
- [update.rs](file://src-tauri/src/update.rs)
- [yggdrasil.rs](file://src-tauri/src/yggdrasil.rs)
- [api.ts](file://src/api.ts)
</cite>

## 目录
1. [引言](#引言)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [组件详细分析](#组件详细分析)
6. [依赖关系分析](#依赖关系分析)
7. [性能考量](#性能考量)
8. [故障排查指南](#故障排查指南)
9. [结论](#结论)

## 引言

`src-tauri/src/lib.rs` 是 Aurora Launcher 后端（Rust 侧）的**单一职责中心**：它既是**全局数据模型的定义层**，又是**Tauri 命令的分发枢纽**。前端 TypeScript 代码无法直接访问本地文件系统与网络能力（受浏览器安全沙箱限制），因此所有涉及磁盘 IO、HTTP 请求、进程管理的操作都必须以「调用 Tauri Command」的形式进入 Rust 侧，再由 `lib.rs` 分派到对应的业务模块（如 `launch.rs`、`auth.rs`、`content.rs`）。

本章节面向两类读者：
- **初学者**：解释「为什么前端不能直接读文件而必须走 Tauri Command」。
- **高级开发者**：说明扩展一个新 API 的最小改动集以及编译期可能遇到的校验风险。

## 项目结构

`src-tauri/src/` 下的模块化组织方式非常清晰：每个 `.rs` 文件对应一个功能域，`lib.rs` 只做三件事——声明模块、定义跨 IPC 传输的数据结构、注册命令。

```mermaid
graph TB
    subgraph "Tauri 应用入口"
        Lib["lib.rs<br/>命令分发 + 全局数据结构"]
        Main["main.rs<br/>开发期引导"]
    end

    subgraph "业务模块"
        AiMod["ai.rs"]
        AuthMod["auth.rs"]
        ChangelogMod["changelog.rs"]
        ContentMod["content.rs"]
        LaunchMod["launch.rs"]
        LoadersMod["loaders.rs"]
        LyricsMod["lyrics.rs"]
        ModdbMod["moddb.rs"]
        MusicMod["music.rs"]
        MultiplayerMod["multiplayer.rs"]
        PacksMod["packs.rs"]
        PlaylistsMod["playlists.rs"]
        UpdateMod["update.rs"]
        YggMod["yggdrasil.rs"]
    end

    subgraph "外部依赖"
        Reqwest["reqwest<br/>HTTP 客户端"]
        Tokio["tokio<br/>异步运行时"]
        Serde["serde / serde_json<br/>序列化"]
        Rfd["rfd<br/>系统文件对话框"]
    end

    Lib --> AiMod
    Lib --> AuthMod
    Lib --> ChangelogMod
    Lib --> ContentMod
    Lib --> LaunchMod
    Lib --> LoadersMod
    Lib --> LyricsMod
    Lib --> ModdbMod
    Lib --> MusicMod
    Lib --> MultiplayerMod
    Lib --> PacksMod
    Lib --> PlaylistsMod
    Lib --> UpdateMod
    Lib --> YggMod

    AiMod --> Reqwest
    AuthMod --> Reqwest
    YggMod --> Reqwest
    UpdateMod --> Reqwest
    Lib --> Tokio
    Lib --> Serde
    Lib --> Rfd
```

**图表来源**
- [lib.rs:1-20](file://src-tauri/src/lib.rs#L1-L20)
- [lib.rs:4417-4597](file://src-tauri/src/lib.rs#L4417-L4597)

各模块的职责边界如下表所示：

| 模块 | 职责边界 | 在 lib.rs 中的典型引用形式 |
| --- | --- | --- |
| `ai` | AI 伴侣服务（DeepSeek 对话）的状态管理、JVM 参数注入、配置视图 | `ai::AiSettingsView`、`ai::get_settings_view`、`ai::save_settings`、`ai::test_chat`、`ai::install_companion`、`ai::ensure_server` |
| `auth` | 账户生命周期（离线账户、活跃账户切换、删除）、Minecraft Online 设备码登录 | `auth::AccountView`、`auth::DeviceCode`、`auth::PollResult`、`auth::ClientIdCheck`、`auth::launch_account` |
| `changelog` | 应用更新日志内容返回 | `changelog::app_changelog` |
| `content` | 实例内容管理：模组/光影/资源包/存档/截图/服务器列表/NBT 读写 | `content::ContentSummary`、`content::ContentItem`、`content::ServerView` |
| `launch` | 游戏启动流程准备与进程拉起、日志推送 | `launch::LaunchContext`、`launch::prepare`、`launch::spawn` |
| `loaders` | Forge/Fabric/NeoForge 安装器下载与安装 | `loaders::LoaderInstallResult` |
| `lyrics` | 歌词获取（本地缓存与远程拉取） | `lyrics::music_lyrics`、`lyrics::music_lyrics_remote` |
| `moddb` | 模组数据库检索 | （由外层模块复用） |
| `music` | 音乐库导入/播放/删除 | `music::pick_music_files`、`music::music_import`、`music::music_list`、`music::music_read`、`music::music_delete`、`music::music_clear` |
| `multiplayer` | 局域网联机主机/加入状态机 | `multiplayer::MultiplayerState`、`multiplayer::MpStatus` |
| `packs` | 整合包导入/导出、世界导入/导出 | `packs::ImportResult`、`packs::import_pack`、`packs::export_pack` |
| `playlists` | 播放列表读取、保存、流式 chunk 读取 | `playlists::music_playlist_fetch`、`playlists::music_playlist_save` |
| `update` | 版本检查、下载、应用 | `update::check_for_update`、`update::download_update`、`update::apply_update` |
| `yggdrasil` | Yggdrasil/LittleSkin OAuth 协议实现 | `yggdrasil::LoginOutcome`、`yggdrasil::OauthDevice`、`yggdrasil::OauthPoll` |

**章节来源**
- [lib.rs:1-20](file://src-tauri/src/lib.rs#L1-L20)

## 核心组件

### 数据结构定义

`lib.rs` 中通过 `#[derive(Serialize, Deserialize)]` 声明了全部跨 IPC 传输的数据契约。这些结构体大多标记为 `pub(crate)`，即对同 crate 内部可见，仅少数需要被前端或外部模块使用的字段才对外暴露。

#### AppInfo

`AppInfo` 是一个**纯序列化**结构（仅 `Serialize`），用于向 `app_info` 命令返回启动器自身元信息：`name`、`version`、`data_dir`、`curseforge_configured`、`curseforge_mode`、`region_locked`。它不反序列化，也不含默认值。

#### Instance

`Instance` 表示单个 Minecraft 实例，是 `instances.json` 的主索引项：
- 标识类：`id`、`name`
- 环境类：`minecraft_version`、`loader`、`loader_version`（可选）
- 路径类：`directory`（实例根目录）
- 运行类：`state`、`java_path`（可选，`#[serde(default)]`）
- 内存类：`memory_mb`，默认值为 `default_memory()` → `4096`（MB）
- 时间类：`created_at`（Unix 秒，`#[serde(default)]`）
- 版本类：`launch_version_id`（可选，`#[serde(default)]`）

`default_memory()` 函数提供 4096 MB 的默认内存大小。

#### AppSettings

`AppSettings` 是最重要的持久化配置结构，字段全部标记为 `pub(crate)`，并由 `impl Default` 提供完整默认值。其关键字段及默认值来源如下：

| 字段 | 类型 | 默认值来源 | 含义 |
| --- | --- | --- | --- |
| `proxy` | `String` | `default()` | HTTP 代理地址 |
| `sakura_enabled` | `bool` | `default()` | 樱花背景开关 |
| `shared_game_dir` | `String` | `default()` | 共享游戏目录指针 |
| `download_source` | `String` | `"official"` | 下载源（官方/MCIM 镜像/BMCLAPI） |
| `ms_client_id` | `String` | `default()` | Microsoft OAuth Client Id |
| `active_account` | `String` | `default()` | 当前活跃账户名 |
| `mp_peers` | `String` | `default()` | 局域网连接点列表 |
| `instances_dir` / `data_dir` / `sakura_source` | `String` | `default()` | 各类目录/源地址 |
| `ai_enabled` | `bool` | `default_true()` → `true` | AI 功能开关 |
| `ai_base_url` / `ai_model` / `ai_key` / `ai_name` | `String` | `default()` | AI 服务端点与凭证 |
| `launch_pipeline` | `String` | `default_pipeline()` → `"native"` | 启动管线（native/compat） |
| `jvm_optimize` | `bool` | `default_jvm_optimize()` → `true` | JVM 优化预设 |
| `jvm_gc` | `String` | `default_jvm_gc()` → `"g1"` | GC 算法（g1/zgc/off） |
| `extra_jvm_args` / `extra_game_args` | `String` | `default()` | 追加的 JVM/游戏参数 |
| `window_width` / `window_height` | `u32` | `default_window_width()` → `854`、`default_window_height()` → `480` | 默认窗口尺寸 |
| `window_fullscreen` | `bool` | `default()` | 全屏开关 |
| `ui_theme` | `String` | `default()` | UI 主题（dark/light/system） |

注意：`AppSettings` 同时实现了 `Default` trait，但 `write_settings` 使用 `serde_json::to_vec_pretty(settings)` 进行写入，因此**默认值的实际生效点是 JSON 反序列化失败时的回退逻辑**（见 `read_settings` 的 `unwrap_or_default()`）。这是一个容易踩坑的设计：`Default` 与 `#[serde(default = ...)]` 共同工作，前者保证结构可构造，后者保证旧版 `settings.json` 缺少字段时不会报错。

#### JavaRuntime

`JavaRuntime` 是**只读展示结构**（仅 `Serialize`），包含 `path`、`version`、`vendor`，由 `detect_java` 命令返回，供前端渲染 Java 选择下拉框。

#### SearchResult / LoaderInfo

- `SearchResult`：搜索结果统一格式，含 `source`（Modrinth/CurseForge）、`precise`（精确匹配标记）、`id`、`name`、`description`、`icon_url`、`downloads`、`url`，其中 `precise` 带 `#[serde(default)]`。
- `LoaderInfo`：加载器枚举项，含 `id`、`name`、`kind`、`support`。

#### ChangelogEntry

`ChangelogEntry` 在 `changelog.rs` 中定义，用于把 Markdown 分段解析成结构化条目后返回给前端。它不在 `lib.rs` 内，但其 JSON 形态通过 `#[derive(Serialize)]` 暴露给上层命令。

#### AiSettingsView / AiSettingsInput

二者位于 `ai.rs`：
- `AiSettingsView { enabled, base_url, model, key_set, name }` —— 从 `AppSettings` 提取出的只读视图。
- `AiSettingsInput` —— 前端提交的新设置，由 `ai_save_settings` 命令消费。
两者均标注 `Clone, Serialize`，其中 `AiSettingsView` 还暴露 `pub` 以便 `lib.rs` 直接持有并返回。

`ai.rs` 中还定义了 `AiReply { reply }`（AI 对话响应）和 `AiLogPayload`（内部日志推送），以及进程级单例 `RUNTIME: OnceLock<Mutex<Option<Arc<AiRuntime>>>>`。

#### ContentSummary / ContentItem / ServerView

三者位于 `content.rs`：
- `ContentItem`：目录下单个条目，字段包括 `name`、`is_dir`、`size`、`modified`，以及按需序列化的 `enabled`、`level_name`、`last_played`（均使用 `skip_serializing_if`）。
- `ContentSummary`：按类型汇总计数（mod/shader/resourcepack/save/screenshot/schematic/server）。
- `ServerView`：服务器列表项，含 `name`、`ip`、`hidden`、`icon_data_url`（可选）。

此外 `content.rs` 定义了 `NbtReader` 枚举 `NbtValue` 及其解析器，用于 gzip 压缩的 NBT 格式（`servers.dat` / `level.dat`）。

#### Account / AccountView / LaunchAccount / DeviceCode

这组结构分散在 `auth.rs` 与 `yggdrasil.rs`：
- `AccountView`（`auth.rs`）：账户展示视图（含 `name`、`uuid` 等）。
- `LaunchAccount`：启动时需要携带的完整凭据集合（含 `access_token`、`user_type`、`client_id`、`xuid`、`authlib`）。
- `DeviceCode` / `PollResult` / `ClientIdCheck`：Microsoft OAuth 设备码流程的三步响应。
- `LoginOutcome` / `OauthDevice` / `OauthPoll`：Yggdrasil / LittleSkin OAuth 协议相关结构，位于 `yggdrasil.rs`。

这些结构均以 `pub(crate)` 或 `pub` 暴露，作为跨 IPC 传输的**公共契约**。

#### 其他辅助结构

- `VersionEntry` / `VersionManifest`：Minecraft 版本清单。
- `ResourceFile` / `ResourceVersion` / `CurseForgeFile`：资源文件元数据（含 `hashes` 为 `serde_json::Value` 以容忍上游字段变动）。
- `VersionDependency`：版本依赖声明（仅保留 `project_id`、`dependency_type`），`precise` 与 `dependency_type` 均用 `#[serde(default)]` 兼容缺失字段。
- `ResourceProgress`：下载进度推送。
- `DiscoverItem` / `DiscoverPage` / `DependencyInfo`：资源发现与依赖摘要。
- `SakuraBackground`：樱花背景图片项。
- `ProxyTest`：代理连通性测试结果。
- `LaunchState`：**启动期共享状态**，含 `logs`、`status`、`pids` 三个 `Arc<Mutex<HashMap<...>>>`。
- `GameLogPayload` / `GameExitPayload`：日志与退出事件的推送载荷。

**章节来源**
- [lib.rs:29-250](file://src-tauri/src/lib.rs#L29-L250)
- [lib.rs:3598-3635](file://src-tauri/src/lib.rs#L3598-L3635)
- [ai.rs:34-64](file://src-tauri/src/ai.rs#L34-L64)
- [content.rs:44-100](file://src-tauri/src/content.rs#L44-L100)

## 架构总览

下图展示了前端 → Tauri Command → 业务模块 → 外部资源（文件系统/HTTP/子进程）的完整调用链路：

```mermaid
sequenceDiagram
    participant FE as "前端 (api.ts)"
    participant CMD as "lib.rs tauri::command"
    participant MOD as "业务模块 (*.rs)"
    participant FS as "本地文件系统"
    participant NET as "HTTP(Reqwest)"
    participant PROC as "Java 子进程"

    FE->>CMD: invoke("launch_instance", payload)
    CMD->>MOD: read_instances() / auth::launch_account()
    MOD-->>CMD: Vec<Instance> / LaunchAccount
    CMD->>FS: write_instances()/write_instance_meta()
    CMD->>MOD: launch::prepare(&ctx, &report)
    MOD->>NET: 下载缺失资源
    NET-->>MOD: 字节流
    MOD->>PROC: spawn(java, args)
    PROC-->>CMD: on_line(line)
    CMD->>FE: emit("game-log", GameLogPayload)
    PROC-->>CMD: on_exit(code)
    CMD->>FE: emit("game-exit", GameExitPayload)
```

**图表来源**
- [lib.rs:3660-3795](file://src-tauri/src/lib.rs#L3660-L3795)
- [lib.rs:3620-3650](file://src-tauri/src/lib.rs#L3620-L3650)

## 组件详细分析

### 命令注册约定

`lib.rs` 通过两种方式暴露命令：

1. **显式注册**：在 `run()` 的 `tauri::generate_handler![...]` 宏列表中逐一列出函数名。这是项目中绝大多数命令的做法，例如 `list_instances`、`create_instance`、`launch_instance`、`get_launch_status` 等。
2. **自动发现机制**：若使用 Tauri 2 的命令路由替代 `invoke_handler`，`#[tauri::command]` 属性标注的函数会被自动发现并注册；但在当前仓库中，所有命令都集中在 `generate_handler!` 中。

命名规范方面，Tauri 会将 snake_case 的 Rust 函数名转换为 kebab-case 的命令名，例如 Rust 侧的 `add_offline_account` 会映射为前端的 `add-offline-account`。`lib.rs` 中命令函数的签名高度一致：

- **参数**：第一个参数通常是 `app: tauri::AppHandle`，其后依次是业务参数（`String`、`Vec<T>`、自定义结构体）。
- **返回值**：统一为 `Result<T, String>`，成功时返回 `Ok(value)`，失败时返回 `Err("错误原因".into())`。
- **异步**：耗时操作（网络、IO）使用 `async fn`，由 tokio 驱动。
- **共享状态**：通过 `state: tauri::State<'_, LaunchState>` 传递进程管理状态。

错误传播到前端的统一格式就是字符串：当命令返回 `Err(String)` 时，Tauri 会把该字符串包装后传给 Promise reject，前端据此弹出提示。

以下是一个最小新增命令的示例（**仅示意签名与位置，不含具体代码**）：

- 步骤一：在目标业务模块（如 `content.rs`）中定义处理函数，返回 `Result<ContentSummary, String>` 风格的结果。
- 步骤二：在 `lib.rs` 顶部添加 `mod content;`（若尚未存在）。
- 步骤三：在 `lib.rs` 末尾的 `tauri::generate_handler![...]` 块中加入一行 `content::instance_content_summary`。
- 步骤四：在 `api.ts` 中封装调用 `invoke('instance-content-summary', {...})`。

由于 `content` 模块已在 `generate_handler!` 中批量注册了十余个命令（如 `instance_content_summary`、`instance_content_list`、`instance_mod_toggle` 等），新增命令时只需遵循同一命名范式即可通过编译期校验。

**章节来源**
- [lib.rs:3640-3795](file://src-tauri/src/lib.rs#L3640-L3795)
- [lib.rs:4460-4597](file://src-tauri/src/lib.rs#L4460-L4597)

### 运行时环境

`tokio` 在 `Cargo.toml` 中以**特性裁剪**的方式启用：

- 启用的 feature：`time`、`process`、`io-util`、`macros`、`rt`。
- 关闭了 `default-features`，避免引入不必要的线程池与 I/O 后端。

后端选择基于 Tokio 而非 `std::thread` 的原因在于：
- 大量 IO 密集操作（HTTP 下载、NBT 解析、JSON 编解码）本身是阻塞式的，需要非阻塞调度以避免主线程卡顿。
- `tauri::Builder` 的异步命令要求运行期可用（`tauri::async_runtime::block_on` 在 `smoke_launch` 中被显式调用）。
- 配合 `futures` crate 可以统一管理异步任务的生命周期。

跨模块共享状态的使用约定如下：
- `Arc<Mutex<T>>`：可变共享状态，例如 `LaunchState.logs/status/pids` 三个 HashMap 都用此模式保护，确保多命令并发访问安全。
- `Arc<AtomicBool>`：用于轻量广播信号，例如 `ai.rs` 中的 `stop` 标志位，配合 `SeqCst` ordering 保证可见性。
- `OnceLock<Mutex<Option<...>>>`：进程级单例容器，例如 `ai.rs` 中的 `RUNTIME`，保证 AI 伴侣服务在整个进程生命周期内只存在一个实例。

### 错误与日志

#### Rust 端错误返回前端的常见模式

命令层的错误统一以 `String` 形式通过 `Result` 的 `Err` 分支传出：
- **IOError**：`fs::read_to_string` 或 `fs::write` 失败时，使用 `map_err(|e| e.to_string())` 转换为字符串。
- **网络错误**：`reqwest` 请求失败时，使用 `friendly_download_error` 等函数生成可读提示。
- **JSON 反序列化失败**：`serde_json::from_str` 失败时用 `map_err(|e| e.to_string())` 透传，或在关键路径上降级为默认值（如 `read_settings` 的 `unwrap_or_default()`）。
- **业务校验失败**：如 `normalized_proxy` 中非法代理地址返回 `"代理地址必须是完整 URL"`、`normalize_pipeline` 等归一化函数返回兜底值而非错误，把“无效输入 → 安全默认”作为第一策略。

需要注意的是，**错误信息不会落入日志文件**，因为它们只是 `String` 字面量，仅在 Promise reject 时被前端展示。这一点在排查问题时容易造成困惑。

#### log / debug! / println! 的输出可见性差异

| 宏 | 输出目标 | 可见性 |
| --- | --- | --- |
| `println!` | 标准输出 | Windows 控制台窗口可见；生产桌面模式下通常被重定向或不可见 |
| `log::info!` / `debug!` | Tauri 日志框架 | 需在前端侧订阅 Tauri 日志通道才能看到，且依赖打包配置开启日志级别 |
| `error!` | Tauri 日志框架 | 同上，且默认仅记录到系统日志 |

本项目主要使用 `println!` 做临时调试，以及通过 `emit("game-log")` 事件把启动日志实时推送到前端调试面板。生产环境下建议改用 `log` 宏并统一在 `main.rs` 中安装日志适配器。

### 前后端映射表

下表列出 `lib.rs` 中命令与其业务模块及前端 `api.ts` 调用之间的对照关系，便于快速定位。

| Tauri 命令（Rust 侧函数名） | 业务模块 | 前端 `api.ts` 封装调用 |
| --- | --- | --- |
| `app_info` | 本地 | `appInfo()` |
| `set_curseforge_key` | moddb | `setCurseforgeKey(...)` |
| `clear_curseforge_key` | moddb | `clearCurseforgeKey()` |
| `get_settings` / `save_settings` | 本地 | `getSettings()` / `saveSettings(...)` |
| `test_proxy` | 本地 | `testProxy(...)` |
| `fetch_sakura_background` | 本地 | `fetchSakuraBackground()` |
| `list_instances` / `create_instance` / `update_instance` / `delete_instance` / `open_instance_folder` | 本地 | `listInstances()` / `createInstance(...)` |
| `open_external` | 本地 | `openExternal(...)` |
| `list_loaders` / `loader_versions` | loaders | `listLoaders()` / `loaderVersions(...)` |
| `download_loader_installer` | loaders | `downloadLoaderInstaller(...)` |
| `detect_java` | 本地 | `detectJava()` |
| `minecraft_manifest` | 本地 | `minecraftManifest(...)` |
| `discover_resources` | 本地 | `discoverResources(...)` |
| `search_modrinth` / `modrinth_dependency_summaries` | 本地 | `searchModrinth(...)` / `modrinthDependencySummaries(...)` |
| `search_curseforge` / `curseforge_files` | 本地 | `searchCurseforge(...)` / `curseforgeFiles(...)` |
| `update::check_for_update` | update | `checkForUpdate()` |
| `update::download_update` | update | `downloadUpdate(...)` |
| `update::apply_update` | update | `applyUpdate(...)` |
| `update::open_update_folder` | update | `openUpdateFolder()` |
| `install_curseforge_file` / `download_curseforge_file` | 本地 | `installCurseforgeFile(...)`, `downloadCurseforgeFile(...)` |
| `install_modrinth_file` / `download_modrinth_file` | 本地 | `installModrinthFile(...)`, `downloadModrinthFile(...)` |
| `modrinth_versions` | 本地 | `modrinthVersions(...)` |
| `get_launch_status` / `get_instance_log` | 本地 | `getLaunchStatus(...)`, `getInstanceLog(...)` |
| `launch_instance` | launch | `launchInstance(...)` |
| `kill_instance` | 本地 | `killInstance(...)` |
| `install_loader` | loaders | `installLoader(...)` |
| `import_instance_pack` / `export_instance_pack` / `import_instance_world` | packs | `importInstancePack(...)`, `exportInstancePack(...)`, `importInstanceWorld(...)` |
| `pick_pack_file` / `pick_world_file` / `pick_export_file` / `pick_folder` / `pick_java_file` / `pick_save_export` / `pick_content_file` | packs / rfd | `pickPackFile()`, `pickWorldFile()`, ... |
| `list_accounts` / `add_offline_account` / `set_active_account` / `remove_account` | auth | `listAccounts()`, `addOfflineAccount(...)` |
| `ms_start_login` / `ms_poll_login` / `ms_check_client_id` | auth | `msStartLogin()`, `msPollLogin(...)`, `msCheckClientId(...)` |
| `mp_host` / `mp_join` / `mp_stop` / `mp_status` | multiplayer | `mpHost()`, `mpJoin(...)`, `mpStop()`, `mpStatus()` |
| `ai_get_settings` / `ai_save_settings` / `ai_test_chat` / `ai_install_companion` | ai | `aiGetSettings()`, `aiSaveSettings(...)`, `aiTestChat(...)`, `aiInstallCompanion(...)` |
| `yggdrasil_login` / `yggdrasil_select` | yggdrasil | `yggdrasilLogin(...)`, `yggdrasilSelect(...)` |
| `littleskin_oauth_start` / `littleskin_oauth_poll` | yggdrasil | `littleskinOAuthStart()`, `littleskinOAuthPoll(...)` |
| `content::instance_content_summary` / `instance_content_list` / `instance_content_delete` / `instance_content_open_folder` / `instance_content_upload` / `instance_mod_toggle` / `instance_mod_toggle_many` / `instance_mod_metadata` / `instance_save_export` / `instance_image_preview` / `instance_save_open` / `instance_server_list` / `instance_server_set` / `instance_config_list` / `instance_config_read` / `instance_config_write` | content | `content` 命名空间下的方法 |
| `music::pick_music_files` / `music_import` / `music_list` / `music_read` / `music_delete` / `music_clear` | music | `music` 命名空间下的方法 |
| `lyrics::music_lyrics` / `lyrics::music_lyrics_remote` | lyrics | `lyrics` 命名空间下的方法 |
| `playlists::music_playlist_fetch` / `music_playlist_save` / `music_playlists_list` / `music_playlist_delete` / `music_stream_open` / `music_stream_chunk` | playlists | `playlists` 命名空间下的方法 |
| `changelog::app_changelog` | changelog | `changelog` 命名空间下的方法 |

**章节来源**
- [lib.rs:4460-4597](file://src-tauri/src/lib.rs#L4460-L4597)

### 为什么前端不能直接读文件而必须走 Tauri Command

Tauri 的前端运行在浏览器等价环境（WebView/CEF）中，受 Web 安全沙箱约束：
- **无文件系统 API**：`document.createElement('input', {type:'file'})` 只能选择用户明确指名的单个文件，无法枚举目录、递归遍历、修改任意路径的文件。
- **无进程管理能力**：无法 fork/exec 子进程来启动 Java 程序。
- **受限的网络权限**：虽然可以用 `fetch` 发 HTTP，但无法控制代理、User-Agent、超时等底层细节，也无法做大文件流式下载。
- **无原生能力**：无法调用系统 Dialog、无法访问环境变量、无法执行命令。

因此，任何需要读写 `instances.json`、`settings.json`、下载模组、启动 Java 进程的请求都必须经由 `lib.rs` 中的 Tauri Command 进入 Rust 层，由 Rust 层行使特权后再把结果以结构化数据返回前端。这也正是 `lib.rs` 成为「命令分发中心」的根本原因。

### 扩展新 API 的最小改动集与编译期校验风险

扩展现有 API 的最小改动集为：
1. 在 `src-tauri/src/<module>.rs` 中实现业务函数。
2. 若数据结构需要暴露给前端，在相应模块中 `pub` 或 `pub(crate)` 出结构体并标注 `#[derive(Serialize)]`。
3. 若需共享状态，在 `lib.rs` 顶层定义 `LaunchState` 风格的 `#[derive(Clone)]` 结构并在 `run()` 中用 `.manage(...)` 注入。
4. 在 `lib.rs` 的 `tauri::generate_handler![...]` 块中登记函数名。

编译期校验风险主要包括：
- **参数数量不匹配**：Tauri 会根据 `#[tauri::command]` 函数的签名生成绑定代码，若前端传入的对象字段名与结构体字段名不一致（snake_case vs kebab-case），会在运行时抛出 `Invalid arguments passed`，编译期无法检测。
- **结构体未序列化**：若忘记标注 `#[derive(Serialize)]`，编译阶段就会报错。
- **命令未注册**：忘记在 `generate_handler!` 中登记会导致 `invoke` 调用报 `Unknown command`。
- **`mut` 与借用冲突**：`Arc<Mutex<T>>` 与 `&mut` 混用时可能出现 `'borrow may live too long` 这类借用检查错误，常见于异步闭包捕获可变引用。
- **`default()` 与 `serde(default)` 行为不一致**：`AppSettings` 等结构的默认值若同时依赖两处实现，维护时容易产生语义漂移，新增字段时必须同步补齐两处（`Default` 实现与 `#[serde(default = ...)]`）。

**章节来源**
- [lib.rs:62-175](file://src-tauri/src/lib.rs#L62-L175)
- [lib.rs:3598-3635](file://src-tauri/src/lib.rs#L3598-L3635)
- [lib.rs:4460-4597](file://src-tauri/src/lib.rs#L4460-L4597)

## 依赖关系分析

`Cargo.toml` 中的依赖决定了后端的能力边界：

| 依赖 | 版本 | 用途 |
| --- | --- | --- |
| `tauri` | 2 | 应用框架与命令分发 |
| `tauri-plugin-opener` | 2 | 打开外部链接/文件夹 |
| `serde` + `serde_json` | 1 | 数据序列化/反序列化 |
| `reqwest` | 0.12 | HTTP 客户端（禁用默认特性，仅启用 `json` / `rustls-tls` / `stream`） |
| `sha2` / `sha1` / `hex` / `md-5` | 0.10+ / 0.4 | 哈希计算（校验和、密码哈希） |
| `base64` | 0.22 | 编码/解码（NBT、图片预览） |
| `urlencoding` | 2 | URL 编码 |
| `zip` / `flate2` (rust_backend) | 4 / 1 | 压缩包解压与 deflate 处理 |
| `tokio` | 1 | 异步运行时（`rt` + `time` + `process` + `io-util` + `macros`） |
| `futures` | 0.3 | 异步任务组合 |
| `rfd` | 0.15 | 系统文件选择对话框 |
| `lofty` | 0.25.5 | 音频元数据读取 |

```mermaid
graph LR
    Cargo["Cargo.toml 声明"] --> Tauri["tauri v2"]
    Cargo --> Serde["serde + serde_json"]
    Cargo --> Reqwest["reqwest v0.12"]
    Cargo --> Tokio["tokio v1"]
    Cargo --> Rfd["rfd v0.15"]
    Cargo --> Zip["zip + flate2"]
    Cargo --> Crypto["sha2/sha1/md5/hex"]
    Cargo --> Util["base64/urlencoding"]

    Tauri --> Commands["lib.rs generate_handler!"]
    Reqwest --> Net["HTTP 拉取<br/>Modrinth/CurseForge/GitHub"]
    Tokio --> RunLoop["异步命令驱动"]
    Rfd --> UI["文件选择对话框"]
```

**图表来源**
- [Cargo.toml:1-37](file://src-tauri/Cargo.toml#L1-L37)

**章节来源**
- [Cargo.toml:1-37](file://src-tauri/Cargo.toml#L1-L37)

## 性能考量

- **下载专用客户端**：`http_client_long` 与 `http_client` 分别提供短超时（45s）与可调长超时的 reqwest 客户端，用于区分常规请求与大文件下载，避免因慢速链路（GitHub 资产约 50-90KB/s）导致整体超时卡死。
- **超时分层**：`timeout` 控制整体请求时长，`connect_timeout` 固定 15s，两者分离使连接失败能快速反馈。
- **代理归一化**：`normalized_proxy` 在构建客户端前校验并放行 `http://` / `https://`，拒绝非法 scheme。
- **GIF/图片类型白名单**：`allowed_image_type` 限定允许渲染的图片 MIME，防止恶意资源注入。
- **主机白名单**：`is_allowed_curseforge_download_url` / `is_allowed_modrinth_download_url` / `allowed_installer_host` 三重白名单，拦截第三方域名下载。
- **下载候选优先 CDN**：`modrinth_download_candidates` 会把镜像端点排在官方 CDN 之前，缩短下载延迟。
- **搜索查询分流**：中文查询通过 MCIM 镜像反代走免 Key 路径，英文查询则尝试自建代理 → 官方兜底，减少认证失败率。
- **缓存与 TTL**：`cache_lookup` / `cache_store` 提供带过期时间的内存缓存，避免重复网络请求。
- **日志上限**：`LaunchState.push_log` 每个实例最多保留 2000 行日志，防止内存无限增长。

[本节提供通用指导，不直接分析特定源码文件，故无章节来源]

## 故障排查指南

常见问题与排查思路：

| 现象 | 可能原因 | 排查方向 |
| --- | --- | --- |
| 启动时报「实例不存在」 | `instances.json` 损坏或缺少对应 `id` | 检查 `data_dir` 指向的 `instances.json` 是否有效 |
| 代理无法使用 | `normalized_proxy` 过滤了非 http/https | 确认 proxy 形如 `http://host:port` |
| 下载触发地区锁定 | `AURORA_REGION_LOCK=CN` 且 `current_region()` 返回 `CN` | 检查编译期环境变量与系统区域设置 |
| GitHub API 限流 | 未设置 `AURORA_GITHUB_TOKEN` | 通过环境变量或编译期注入 Token |
| AI 对话无响应 | `AiRuntime` 已停止或被占用端口 | 查看 `runtime_slot` 中的 `stop` 标志与端口绑定日志 |
| 启动日志不显示 | 使用 `println!` 但生产窗口未重定向日志 | 改用 `emit("game-log")` 或安装日志适配器 |
| 设置保存后立即失效 | `download_source` 归一化把未知值落盘为 `official` | 使用受信任的取值（`official` / `auto` / `bmclapi` / `custom:...`） |

值得注意的是，`read_settings` 与 `write_settings` 采用「先写 tmp 文件再原子 rename」的策略，这样即使写入中途崩溃也不会损坏配置文件。`write_instance_meta` 也采用了相同模式。

**章节来源**
- [lib.rs:300-370](file://src-tauri/src/lib.rs#L300-L370)
- [lib.rs:420-470](file://src-tauri/src/lib.rs#L420-L470)

## 结论

`src-tauri/src/lib.rs` 承担了 Aurora Launcher 后端的两项核心职责：

1. **数据契约层**：集中定义了 `AppInfo`、`Instance`、`AppSettings`、`JavaRuntime`、`SearchResult`、`LoaderInfo`、`ContentSummary`、`ContentItem` 以及 `Account`/`AccountView`/`LaunchAccount`/`DeviceCode` 等跨 IPC 传输的结构体，并通过 `#[serde(default = ...)]` 与 `Default` trait 的双保险保证向后兼容。
2. **命令分发中心**：以 `tauri::generate_handler![...]` 为唯一注册点，把所有命令统一收敛，再把参数下沉到各 `.rs` 业务模块执行。这种「薄外壳 + 厚内核」的划分让 `lib.rs` 保持稳定，新功能只需扩展独立模块。

对于初学者而言，理解「浏览器沙箱 → Tauri Command → Rust 特权 → 返回结构化数据」这一单向通道是正确使用启动器的前提；对于高级开发者而言，牢记 `cargo` 编译期校验（`Serialize` 必须、命令必须注册）与 `Default`/`serde(default)` 双默认值的一致性，可以避免大量隐蔽的运行时错误。

[本节为总结性内容，不直接分析特定源码文件，故无章节来源]