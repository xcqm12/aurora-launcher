# Tauri 命令中枢（lib.rs）

<cite>
**本文档引用的文件**
- [lib.rs](file://src-tauri/src/lib.rs)
- [main.rs](file://src-tauri/src/main.rs)
- [loaders.rs](file://src-tauri/src/loaders.rs)
- [ai.rs](file://src-tauri/src/ai.rs)
- [auth.rs](file://src-tauri/src/auth.rs)
- [changelog.rs](file://src-tauri/src/changelog.rs)
- [content.rs](file://src-tauri/src/content.rs)
- [launch.rs](file://src-tauri/src/launch.rs)
- [lyrics.rs](file://src-tauri/src/lyrics.rs)
- [moddb.rs](file://src-tauri/src/moddb.rs)
- [music.rs](file://src-tauri/src/music.rs)
- [multiplayer.rs](file://src-tauri/src/multiplayer.rs)
- [packs.rs](file://src-tauri/src/packs.rs)
- [playlists.rs](file://src-tauri/src/playlists.rs)
- [update.rs](file://src-tauri/src/update.rs)
- [yggdrasil.rs](file://src-tauri/src/yggdrasil.rs)
- [api.ts](file://src/api.ts)
- [App.tsx](file://src/App.tsx)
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

`src-tauri/src/lib.rs` 是 Aurora Launcher 后端（Rust 侧）的**单一职责中心**：它既是**全局数据模型的定义层**，又是**Tauri 命令的分发枢纽**。前端 TypeScript 代码无法直接访问本地文件系统与网络能力（受浏览器安全沙箱限制），因此所有涉及磁盘 IO、HTTP 请求、进程管理的操作都必须以「调用 Tauri Command」的形式进入 Rust 侧，再由 `lib.rs` 分派到对应的业务模块（如 `launch.rs`、`auth.rs`、`loaders.rs`、`content.rs`）。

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
    LoadersMod --> Reqwest
    LoadersMod --> Tokio
    Lib --> Tokio
    Lib --> Serde
    Lib --> Rfd
```

各模块的职责边界如下表所示：

| 模块 | 职责边界 | 在 lib.rs 中的典型引用形式 |
| --- | --- | --- |
| `ai` | AI 伴侣服务（DeepSeek 对话）的状态管理、JVM 参数注入、配置视图 | `ai::AiSettingsView`、`ai::get_settings_view`、`ai::save_settings`、`ai::test_chat`、`ai::install_companion`、`ai::ensure_server` |
| `auth` | 账户生命周期（离线账户、活跃账户切换、删除）、Minecraft Online 设备码登录 | `auth::AccountView`、`auth::DeviceCode`、`auth::PollResult`、`auth::ClientIdCheck`、`auth::launch_account` |
| `cache` | 带过期时间的内存缓存（`cache_lookup` / `cache_store`） | 内部复用，供下载与版本查询使用 |
| `changelog` | 应用更新日志内容返回 | `changelog::app_changelog` |
| `content` | 实例内容管理：模组/光影/资源包/存档/截图/服务器列表/NBT 读写 | `content::ContentSummary`、`content::ContentItem`、`content::ServerView` |
| `launch` | 游戏启动流程准备与进程拉起、日志推送 | `launch::LaunchContext`、`launch::prepare`、`launch::spawn` |
| `loaders` | 加载器（Fabric/NeoForge/Forg e/Liteloader/OptiFine 等）元数据拉取、安装器下载与安装 | `loaders::LoaderInstallResult`、`loaders::LoaderProgress`、`loaders::fetch_first`、`loaders::optifine_versions_for_page`、`loaders::install` |
| `lyrics` | 歌词获取（本地缓存与远程拉取） | `lyrics::music_lyrics`、`lyrics::music_lyrics_remote` |
| `moddb` | 模组数据库检索 | （由外层模块复用） |
| `music` | 音乐库导入/播放/删除 | `music::pick_music_files`、`music::music_import`、`music::music_list`、`music::music_read`、`music::music_delete`、`music::music_clear` |
| `multiplayer` | 局域网联机主机/加入状态机 | `multiplayer::MultiplayerState`、`multiplayer::MpStatus` |
| `packs` | 整合包导入/导出、世界导入/导出 | `packs::ImportResult`、`packs::import_pack`、`packs::export_pack` |
| `playlists` | 播放列表读取、保存、流式 chunk 读取 | `playlists::music_playlist_fetch`、`playlists::music_playlist_save` |
| `update` | 版本检查、下载、应用 | `update::check_for_update`、`update::download_update`、`update::apply_update` |
| `yggdrasil` | Yggdrasil/LittleSkin OAuth 协议实现 | `yggdrasil::LoginOutcome`、`yggdrasil::OauthDevice`、`yggdrasil::OauthPoll` |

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

#### SearchResult / LoaderInfo / LoaderCatalog

- `SearchResult`：搜索结果统一格式，含 `source`（Modrinth/CurseForge）、`precise`（精确匹配标记）、`id`、`name`、`description`、`icon_url`、`downloads`、`url`，其中 `precise` 带 `#[serde(default)]`。
- `LoaderInfo`：**加载器枚举项**，标记 `Serialize`，字段为 `id`、`name`、`kind`、`support`。`id` 取值包括 `vanilla`、`fabric`、`legacyfabric`、`forge`、`neoforge`、`optifine`、`cleanroom`、`labymod`、`liteloader`；`kind` 区分为 `official`、`loader`、`special`、`client`、`legacy`；`support` 用简短英文标注该加载器的支持方式（如 `"installer adapter"`、`"manual import"`）。
- `LoaderCatalog`：**加载器版本清单**，仅在 `loader_versions` 命令内部使用，字段为 `id`、`name`、`game_version`、`versions: Vec<String>`、`installer_url`（Fabric/LegacyFabric 的稳定安装器 Jar 地址）、`installer_template`（Forge/NeoForge 的安装器 URL 模板）、`page`（加载器官网页）、`note`（前端提示文案）。

#### LoaderInstallResult

`LoaderInstallResult` 定义于 `loaders.rs`，是所有安装类命令（`install_loader`、`download_loader_installer`）的统一返回值契约，字段为：
- `version_id: String` —— 安装完成后实例上体现的版本编号。对 Fabric/Forge/NeoForge/LegacyFabric 形如 `fabric-loader-0.16.14-1.21.1`，对 OptiFine 为自定义 id；对 **Vanilla** 则直接是原版的 Minecraft 主版本号（如 `1.20.4`），因为原版不存在「加载器版本」的概念。
- `installer: String` —— 可打开的版本清单路径（如 `<instance>/game/versions/<id>/<id>.json`）。Vanilla 分支填写的是 `{game}/versions/{minecraft}/{minecraft}.json` 而非安装器 jar 路径。
- `log: String` —— 本次安装的文本日志尾部（经 `tail_log` 截断）。

由于 `version_id` 对 Vanilla 语义不同，前端比较升级/降级时使用 `compareLoaderVersions` 做逐数字段对比：当实例原本没有 `loader_version`（Vanilla 实例通常为 `""`）时，Diff 恒为 0，UI 显示 `加载器安装完成：<version_id>`；当目标版本与已有 `loader_version` 不同才显示 `已更新` / `已降级`。这一差异直接影响用户在「加载器」页看到的提示文案。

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

### 模组升级与回退相关数据结构

自 v0.7.29 起，`lib.rs` 新增了一整套「模组版本检查 — 备份替换 — 回退恢复」的数据契约，它们集中定义在模组升级段（`// ===================== 模组升级（按实例检查更新、备份后替换） =====================` 区块之后）：

| 结构体 | 可见性 | 字段 | 语义 |
| --- | --- | --- | --- |
| `ModUpgradeDep` | 私有 | `project_id`, `title` | 升级时缺失的必需前置（目前用于 Modrinth 源），仅记录目标项目 id 与标题占位 |
| `ModUpdateEntry` | 私有 | `names`, `enabled`, `source`, `project_id`, `title`, `current_version`, `latest_version`, `latest_version_id`, `filename`, `size`, `downloadable`, `dependencies` | 一条可升级模组：同一模组的重复副本合并进 `names`；`source` 取值 `"modrinth"` / `"curseforge"`；`downloadable` 经 `is_allowed_curseforge_download_url` 判定 |
| `ModUpdateReport` | 私有 | `updates`, `up_to_date`, `not_found`, `errors` | 一次 `instance_mod_update_check` 的完整报告：`updates` 为可升级项，`up_to_date` 为已保持最新的数量，`not_found` 为未在上游命中的文件名，`errors` 为逐源的失败原因 |
| `ModUpgradeResult` | 私有 | `installed`, `backup_dir`, `warnings` | 升级结果：`installed` 为最终落盘的文件名，`backup_dir` 为生成的 `mod-upgrade-*` 备份目录，`warnings` 为删除旧文件或写清单等辅助操作的失败项 |
| `ModUpgradeManifest` | 私有 | `version`, `created_at`, `source`, `project_id`, `old_files`, `new_files`, `added_dependencies`, `rolled_back` | 存放在 `mods/backup/<id>/mod-upgrade-manifest.json` 的升级清单，描述本次升级前保留了哪些旧文件、替换/新增了哪些文件、补充了哪些前置、是否已被回退 |
| `ModBackupInfo` | 私有（借 `Serialize` 暴露给前端） | `id`, `created_at`, `legacy`, `rolled_back`, `old_files`, `new_files`, `added_dependencies`, `total_bytes` | 一条可回退的模组升级备份；无清单的旧备份由 modId / 文件名自动识别对应新文件，此时 `legacy = true` |
| `ModRollbackResult` | 私有（借 `Serialize` 暴露给前端） | `restored`, `removed`, `warnings` | 单次回退结果：`restored` 成功复原的旧文件列表，`removed` 移除的新版本文件列表，`warnings` 失败或跳过项说明 |

`ModBackupInfo.id` 遵循 `mod-upgrade-<unix-stamp>` 命名规范，由 `chrono_like_stamp()` 生成的 Unix 秒时间戳组成；当同一秒出现多次时递增后缀形成 `mod-upgrade-<stamp>-1`、`mod-upgrade-<stamp>-2`（见 `backup_upgrade_files` 的 `while backup_dir.exists() { seq += 1; ... }` 循环）。`parse_backup_stamp(id)` 负责逆向解析出时间戳，回退时据此做升序排序（先回退最新的一次升级）。

`ModUpgradeManifest` 的 `version` 字段预留为方案版本号（当前 `#[serde(default)]` 默认为 0），`created_at` 来自 `now_unix_seconds()`，`rolled_back` 在回退时被置为 `true`，前端据此在备份列表中隐藏或标注不可用项。`old_files` 与 `new_files` 都经过 `is_mod_file_name` 过滤，仅保留 `.jar` / `.jar.disabled` 这类顶层模组文件，`added_dependencies` 则记录本次升级额外引入的前置依赖。

`describe_mod_backup(mods_dir, backup_dir, id)` 是「有清单」与「无清单」两种历史形态的统一入口：有清单时直接从 `mod-upgrade-manifest.json` 还原字段并回落到备份目录实际存在的 `actual` 文件集合；无清单时把整个备份目录视为 `old_files`，再通过 `infer_counterpart_files` 根据文件名启发式推断当前 `mods/` 中的新版本对应文件，从而让老备份仍可回退。`list_mod_backups` 只会列出符合 `mod-upgrade-` 前缀、规范化后仍在 `backup/` 下、且至少包含一项 `old_files` 或 `new_files` 的备份，最后按 `created_at` 降序排列。

上述所有结构体均在 `tauri::generate_handler!` 之外、靠近 `instance_mod_backups` / `instance_mod_rollback` 的位置集中定义，随命令一起通过 `#[tauri::command]` 属性暴露给前端 `invoke('instance-mod-backups', {...})` 与 `invoke('instance-mod-rollback', {...})` 调用。

### 加载器相关命令契约与 vanilla 路由

下表列出 `lib.rs` 中注册的四个加载器命令的输入输出契约。它们都位于 `loaders` 模块之上，`install_loader` 进一步委托给 `loaders::install(app, instance_id, loader, version).await` 完成真正的下载与安装。

| 命令 | 参数 | 返回值 | 用途 |
| --- | --- | --- | --- |
| `list_loaders` | 无 | `Vec<LoaderInfo>` | 返回支持的加载器枚举（Fabric/LegacyFabric/Forge/NeoForge/OptiFine/Cleanroom/LabyMod/LiteLoader/Vanilla），`kind` 区分 `official`/`loader`/`special`/`client`/`legacy` |
| `loader_versions` | `id`, `game_version` | `Result<LoaderCatalog, String>` | 按加载器与 Minecraft 版本拉取可用版本；Fabric/LegacyFabric 走 meta.fabricmc.net，Forge 走 maven.minecraftforge.net 并补全 promotions_slim.json，NeoForge 走 maven.neoforged.net，OptiFine 抓取 optifine.net/downloads，LabyMod/LiteLoader 给出安装说明 |
| `download_loader_installer` | `instance_id`, `url` | `Result<String, String>` | 校验 HTTPS 白名单（`allowed_installer_host`），下载到 `<instance>/downloads/`，上限 512 MiB，返回安装器绝对路径 |
| `install_loader` | `instance_id`, `loader`, `version` | `Result<LoaderInstallResult, String>` | 转发到 `loaders::install`，由其执行运行态检查与 `install_inner` 分发 |

`loader_versions` 还会通过 `loader_label(id)` 取得显示名称与官网链接（Fabric/Forg e/NeoForge/OptiFine/Cleanroom/LabyMod/LiteLoader 均有映射），并为不同加载器填写不同的 `note` 文案。`loader_label` 对于未覆盖的 `id` 会返回默认值 `"未知加载器"` 与 `https://minecraft.net/`。

#### install_loader 到 install_inner 的 dispatch 变化点

`lib.rs` 中的 `install_loader` 函数当前是一行纯转发：

- 签名：`async fn install_loader(app: tauri::AppHandle, instance_id: String, loader: String, version: String) -> Result<loaders::LoaderInstallResult, String>`
- 实现：`loaders::install(app, instance_id, loader, version).await`

真正的分派逻辑位于 `loaders::install_inner`，其最前端即处理 vanilla 分支：

```rust
async fn install_inner(app, instance_id, loader, version) -> Result<LoaderInstallResult, String> {
    if loader == "vanilla" {
        return install_vanilla(app, instance_id, version).await;
    }
    // …… optifine 分支、其余分支 ……
}
```

也就是说，`install_loader` 这个命令本身**并不包含 vanilla 的特殊判断**，而是由下游的 `install_inner` 负责分流。这一归属变化意味着：

1. **运行态保护现在发生在 `loaders::install` 中**，位于 `install_inner` 之前。它会通过 `LaunchState.status` 查看该实例的状态是否为 `running` / `preparing`，若是则返回错误 `"实例正在运行，请先退出游戏再更新或降级加载器"`；随后再用 `INSTALL_IN_FLIGHT` 做一次按 `instance_id` 的互斥锁，防止同一实例被两个安装任务同时写盘。
2. **vanilla 分支不走任何现有加载器子流程**。它调用的 `install_vanilla` 完全独立：只校验目标版本与 `instance.minecraft_version` 相等（否则返回 `"实例「X」是原版 X.y.z，不能往里下 A.B.C；请先切到匹配的实例"`），随后 `ensure_vanilla(...)` 确保本体 jar 与版本清单已就绪，再把原版库清单交给 `launch::vanilla_library_items`，逐个以 `emit_loader_progress("下载原版库", ...)` 推到前端进度条，最后返回 `LoaderInstallResult { version_id: minecraft, installer: <版本清单路径>, log }`。
3. **返回结果对 App.tsx 的提示文案影响**：由于 `version_id` 是原版的 Minecraft 主版本号，而 Vanilla 实例通常没有 `loader_version`（为空串），所以 `diff` 恒为 0，前端显示 `加载器安装完成：<版本 id>`；若用户给非空且非法的目标版本传入，则直接在前端被拦截或由 `install_vanilla` 返回错误字符串。

关于「运行时拒绝修改加载器」的保护逻辑：当前 `loaders::install` **已经**在调用 `install_inner` 之前检查实例是否在运行，因此在命令中枢层无需再做二次检查。这是过去文档中所述「需要后续在命令层补充」的点在当前实现中已补齐，但要注意**只有 `running` / `preparing` 会被拦截**，其他中间状态不会触发此保护。

关于安装器地址白名单集中在 `allowed_installer_host(host)`，仅放行以下域名及其通配后缀：

| 允许的主机 | 说明 |
| --- | --- |
| `maven.fabricmc.net` | Fabric/LegacyFabric 安装器 Maven 仓库 |
| `maven.legacyfabric.net` | Legacy Fabric Maven 仓库 |
| `maven.minecraftforge.net` | Forge 安装器与 maven-metadata.xml |
| `maven.neoforged.net` | NeoForge 安装器与元数据 |
| `files.minecraftforge.net` | Forge 官方发布文件 |
| `meta.fabricmc.net` | Fabric 元数据 API |
| `meta.legacyfabric.net` | Legacy Fabric 元数据 API |
| `*.fabricmc.net` | 通配后缀 |
| `*.neoforged.net` | 通配后缀 |
| `*.minecraftforge.net` | 通配后缀 |

`download_loader_installer` 在安装前会先调用 `ensure_download_allowed()?` 做下载策略与区域锁校验，随后对传入 URL 做 scheme、host、文件名三段校验，最后以 `download_bytes_retry(..., DOWNLOAD_ATTEMPTS, ...)` 断点重试落盘。

### 模组升级检查与回退命令契约

自 v0.7.29 起，`lib.rs` 新增了三个与模组版本管理相关的命令，全部注册在 `run()` 的 `tauri::generate_handler![...]` 块末尾附近（`instance_mod_update_check` 与 `instance_mod_upgrade` 相邻，其后紧跟 `instance_mod_backups`、`instance_mod_rollback`）：

| 命令 | 参数 | 返回值 | 用途 |
| --- | --- | --- | --- |
| `instance_mod_update_check` | `instance_id` | `Result<ModUpdateReport, String>` | **只读**扫描 `mods/`，按 Modrinth（SHA-512 反查）与 CurseForge（指纹反查）双源比对最新版本，返回 `updates` / `up_to_date` / `not_found` / `errors` |
| `instance_mod_backups` | `instance_id` | `Result<Vec<ModBackupInfo>, String>` | 列出 `mods/backup/mod-upgrade-*` 下的升级备份（只读，运行中也可查看） |
| `instance_mod_rollback` | `instance_id`, `backup_ids` | `Result<ModRollbackResult, String>` | 恢复到选中的升级备份：恢复旧文件并移除对应新版本文件；若实例正在运行则返回错误 |

其中 `instance_mod_update_check` 内部调用不依赖 `AppHandle` 的 `mod_update_check_core(&client, cf_key, mods_dir, mc_version, loader_id)`，这使得同一个核心逻辑可以在命令行或单元测试中被复用——测试用例中便使用临时目录直调它以断言 `fetch_curseforge_files` 的行为。

`mod_update_check_core` 的双源工作流程如下：

1. **收集本地文件**：`list_installed_mod_files(mods_dir)` 列举 `mods/` 顶层的 `.jar` 与 `.jar.disabled`，子目录跳过。
2. **Modrinth 分支**：对所有 jar 计算 SHA-512 摘要，一次性调 `modrinth_lookup_by_hashes` 拿到 `{project_id, id, version_number, version_type, date_published}` 映射，再按 `project_id` 分组并调 `fetch_modrinth_projects` 取标题、`fetch_modrinth_versions` 取候选版本，通过 `pick_modrinth_target(...)` 挑出目标版本；缺失的 required 前置被记录进 `dependencies`。
3. **前置补齐**：把所有待升级项的 `project_id` 去重后再次 `fetch_modrinth_projects`，填入 `title`；同时用文件名启发式 `mod_name_matches_project(slug, title)` 剔除**已经在本地 `mods/` 里存在**的前置，避免重复提示用户安装。
4. **CurseForge 分支**：对 jar 调用 `curseforge_fingerprint_file` 生成 32bit 指纹，调 `curseforge_fingerprint_lookup` 拿到 `mod_id` 映射；若某文件同时被 Modrinth 命中则**优先保留 Modrinth 结论**（同一文件双源命中去重）。随后 `fetch_curseforge_mod_names` 取展示名，`fetch_curseforge_files` 取候选，`pick_curseforge_target(...)` 选出目标，并通过 `is_allowed_curseforge_download_url` 判定 `downloadable`。
5. **汇总**：统计已命中的 `matched_names`，`up_to_date` 为命中但未在 `updated_names` 中的数量；只要有一个源成功就把它归入 `not_found`。

值得注意的是，这两个命令都不会修改 `mods/`：检查只算哈希、查源站；真正替换文件的升级命令要求先关闭游戏。

### 命令注册约定

`lib.rs` 通过两种方式暴露命令：

1. **显式注册**：在 `run()` 的 `tauri::generate_handler![...]` 宏列表中逐一列出函数名。这是项目中绝大多数命令的做法，例如 `list_instances`、`create_instance`、`launch_instance`、`get_launch_status` 等。加载器四命令（`list_loaders`、`loader_versions`、`download_loader_installer`、`install_loader`）同样集中注册在此处，模组升级三命令（`instance_mod_update_check`、`instance_mod_upgrade`、`instance_mod_backups`、`instance_mod_rollback`）也注册在该区域。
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

### 运行时环境

`tokio` 在 `Cargo.toml` 中以**特性裁剪**的方式启用：

- 启用的 feature：`time`、`process`、`io-util`、`macros`、`rt`。
- 关闭了 `default-features`，避免引入不必要的线程池与 I/O 后端。

后端选择基于 Tokio 而非 `std::thread` 的原因在于：
- 大量 IO 密集操作（HTTP 下载、NBT 解析、JSON 编解码）本身是阻塞式的，需要非阻塞调度以避免主线程卡顿。
- `tauri::Builder` 的异步命令要求运行期可用（`tauri::async_runtime::block_on` 在 `smoke_launch` 中被显式调用）。
- 配合 `futures` crate 可以统一管理异步任务的生命周期。
- `loaders.rs` 中使用 `tokio::process::Command` 运行安装器子进程，并用 `tokio::time::timeout(900s, child.wait())` 兜底防止官方安装器因网络卡死而永不停止。

跨模块共享状态的使用约定如下：
- `Arc<Mutex<T>>`：可变共享状态，例如 `LaunchState.logs/status/pids` 三个 HashMap 都用此模式保护，确保多命令并发访问安全。
- `Arc<AtomicBool>`：用于轻量广播信号，例如 `ai.rs` 中的 `stop` 标志位，配合 `SeqCst` ordering 保证可见性。
- `OnceLock<Mutex<Option<...>>>`：进程级单例容器，例如 `ai.rs` 中的 `RUNTIME`，保证 AI 伴侣服务在整个进程生命周期内只存在一个实例。
- `OnceLock<Mutex<HashSet<String>>>`：`loaders::INSTALL_IN_FLIGHT` 用于同一实例的加载器安装互斥。

### 错误与日志

#### Rust 端错误返回前端的常见模式

命令层的错误统一以 `String` 形式通过 `Result` 的 `Err` 分支传出：
- **IOError**：`fs::read_to_string` 或 `fs::write` 失败时，使用 `map_err(|e| e.to_string())` 转换为字符串。
- **网络错误**：`reqwest` 请求失败时，使用 `friendly_download_error` 等函数生成可读提示，或在请求后立即把 status 拼成 `{name} 返回 HTTP {code}` 形式的错误串。
- **JSON 反序列化失败**：`serde_json::from_str` 失败时用 `map_err(|e| e.to_string())` 透传，或在关键路径上降级为默认值（如 `read_settings` 的 `unwrap_or_default()`）。
- **业务校验失败**：如 `normalized_proxy` 中非法代理地址返回 `"代理地址必须是完整 URL"`；加载器命令中的错误则更具体，例如 `download_loader_installer` 返回 `"安装器地址无效"`、`"安装器只允许 HTTPS"`、`"安装器来源不在官方白名单内"`、`"无法确定安装器文件名"`、`"安装器超过 512 MiB 安全上限"`；`loader_versions` 返回 `{name} 版本请求失败`、`{name} 返回 HTTP {}`；`install_loader` 在实例运行中返回 `"实例正在运行，请先退出游戏再更新或降级加载器"`，在并发安装时返回 `"该实例已有安装任务正在进行，请等待完成后再试"`；`install_vanilla` 针对版本不匹配返回 `"实例「X」是原版 X.y.z，不能往里下 A.B.C；请先切到匹配的实例"`。
- **超时**：安装器子进程 900 秒未完成时返回 `"安装器超时（{} 秒未完成，已终止)，日志：..."`。
- **模组升级相关错误**：`instance_mod_rollback` 在实例运行中返回 `"实例正在运行，请先关闭游戏再回退模组"`；空备份列表返回 `"未选择要回退的备份"`；黑名单形参（`/`、`\`、`.`、`..`）返回 `"备份名称无效：<id>"`；`backup_upgrade_files` 若无任何可备份文件返回 `"没有可备份的旧文件"`；`remove_old_mod_files` 把删除失败项累积进 `warnings` 而非抛错。

需要注意的是，**错误信息不会落入日志文件**，因为它们只是 `String` 字面量，仅在 Promise reject 时被前端展示。这一点在排查问题时容易造成困惑。

#### log / debug! / println! 的输出可见性差异

| 宏 | 输出目标 | 可见性 |
| --- | --- | --- |
| `println!` | 标准输出 | Windows 控制台窗口可见；生产桌面模式下通常被重定向或不可见 |
| `log::info!` / `debug!` | Tauri 日志框架 | 需在前端侧订阅 Tauri 日志通道才能看到，且依赖打包配置开启日志级别 |
| `error!` | Tauri 日志框架 | 同上，且默认仅记录到系统日志 |

本项目主要使用 `println!` 做临时调试，以及通过 `emit("game-log")` 事件把启动日志实时推送到前端调试面板；`emit("loader-progress", LoaderProgress)` 用于把加载器安装阶段（`"预置安装库"`、`"下载安装器"` 等）和字节数推送到前端进度条。**vanilla 分支也会通过 `emit_loader_progress("下载原版库", ...)` 推送同名事件**，因此无论走哪个分支，前端都能收到一致的 `stage` 字段。生产环境下建议改用 `log` 宏并统一在 `main.rs` 中安装日志适配器。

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
| `list_loaders` | 本地 | `listLoaders()` |
| `loader_versions` | 本地（`loader_label` / `xml_versions` / `neoforge_prefix` 辅助） | `loaderVersions(...)` |
| `download_loader_installer` | 本地（白名单校验 + `download_bytes_retry`） | `downloadLoaderInstaller(...)` |
| `install_loader` | `loaders::install` → `install_inner` → `install_vanilla` / `install_optifine` / `install_*` | `installLoader(...)` |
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
| `instance_mod_update_check` | 本地（`mod_update_check_core`） | `instance_mod_update_check(...)` |
| `instance_mod_upgrade` | 本地（`mod_upgrade_core`） | `instance_mod_upgrade(...)` |
| `instance_mod_backups` | 本地（`list_mod_backups`） | `instance_mod_backups(...)` |
| `instance_mod_rollback` | 本地（`mod_rollback_core`） | `instance_mod_rollback(...)` |
| `get_launch_status` / `get_instance_log` | 本地 | `getLaunchStatus(...)`, `getInstanceLog(...)` |
| `launch_instance` | launch | `launchInstance(...)` |
| `kill_instance` | 本地 | `killInstance(...)` |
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

## 架构总览

下图展示了前端 → Tauri Command → 业务模块 → 外部资源（文件系统/HTTP/子进程）的完整调用链路：

```mermaid
sequenceDiagram
    participant FE as "前端 (api.ts)"
    participant CMD as "lib.rs install_loader"
    participant MOD as "loaders::install / install_inner"
    participant VAN as "loaders::install_vanilla"
    participant FS as "本地文件系统"
    participant NET as "HTTP(Reqwest)"

    FE->>CMD: invoke("install_loader", {instance_id, loader, version})
    CMD->>MOD: loaders::install(app, instance_id, loader, version)
    MOD->>MOD: 检查 running/preparing 与 INSTALL_IN_FLIGHT 互斥
    alt loader == "vanilla"
        MOD->>VAN: install_vanilla(...)
        VAN->>NET: ensure_vanilla + 下载原版库
        VAN->>FS: 写入 <game>/versions/{mc}/{mc}.json 与 libraries
        VAN-->>MOD: LoaderInstallResult {version_id=mc, installer=json_path}
    else loader == "optifine" / 其他
        MOD->>FS: 下载/运行官方安装器
        MOD-->>MOD: LoaderInstallResult {version_id=loader-id, installer=log}
    end
    MOD-->>FE: Ok(result)
    MOD->>FE: emit("loader-progress", {stage:"下载原版库"|其它, filename, downloaded, total})
```

下图是模组升级检查（只读）与回退（写盘）两条链路的交互：

```mermaid
sequenceDiagram
    participant FE as "前端 (api.ts)"
    participant CMD as "instance_mod_* 命令"
    participant CORE as "mod_update_check_core / mod_rollback_core"
    participant FS as "mods/ 与 mods/backup/"
    participant MR as "Modrinth API"
    participant CF as "CurseForge API"

    FE->>CMD: invoke("instance_mod_update_check", {instance_id})
    CMD->>CORE: mod_update_check_core(client, cf_key, mods_dir, mc_version, loader_id)
    CORE->>FS: list_installed_mod_files → .jar/.jar.disabled
    CORE->>FS: hex_digest_file → SHA-512 摘要
    CORE->>MR: lookup_by_hashes(hashes)
    MR-->>CORE: project_id/version_map
    CORE->>MR: fetch_modrinth_versions(project_id, mc_version, loader)
    MR-->>CORE: versions
    CORE->>CF: fingerprint_lookup(fingerprints)
    CF-->>CORE: mod_id_map
    CORE->>CF: fetch_curseforge_files(mod_id, mc_version, loader_type)
    CF-->>CORE: files
    CORE-->>CMD: ModUpdateReport {updates, up_to_date, not_found, errors}
    CMD-->>FE: Ok(report)

    Note over FE,CMd: 回退分支
    FE->>CMD: invoke("instance_mod_rollback", {instance_id, backup_ids})
    CMD->>CMD: 若 launch_status_is_running 则 Err(...)
    CMD->>CORE: mod_rollback_core(mods_dir, backup_ids)
    CORE->>FS: describe_mod_backup → old_files/new_files
    CORE->>FS: copy backup→mods, remove new *.jar
    CORE->>FS: write mod-upgrade-manifest.json (rolled_back=true)
    CORE-->>CMD: ModRollbackResult {restored, removed, warnings}
    CMD-->>FE: Ok(result)
```

## 组件详细分析

### 为什么前端不能直接读文件而必须走 Tauri Command

Tauri 的前端运行在浏览器等价环境（WebView/CEF）中，受 Web 安全沙箱约束：
- **无文件系统 API**：`document.createElement('input', {type:'file'})` 只能选择用户明确指名的单个文件，无法枚举目录、递归遍历、修改任意路径的文件。
- **无进程管理能力**：无法 fork/exec 子进程来启动 Java 程序，也无法执行加载器安装器（Forge/Fabric 等 .jar）。
- **受限的网络权限**：虽然可以用 `fetch` 发 HTTP，但无法控制代理、User-Agent、超时等底层细节，也无法做大文件流式下载。
- **无原生能力**：无法调用系统 Dialog、无法访问环境变量、无法执行命令。

因此，任何需要读写 `instances.json`、`settings.json`、下载模组、启动 Java 进程、下载安装器、拉取上游元数据的请求都必须经由 `lib.rs` 中的 Tauri Command 进入 Rust 层，由 Rust 层行使特权后再把结果以结构化数据返回前端。这也正是 `lib.rs` 成为「命令分发中心」的根本原因。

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
- **`pub(crate)` 可见性遗漏**：若新命令需要把某个中间结构抛给上层模块（如 `LoaderInstallResult` 那样放在模块根部 `pub`），忘记标注 `pub` 会造成 `unresolved import`。
- **跨分支语义一致性**：新增像 `install_vanilla` 这样的新分支时，必须确认返回的 `LoaderInstallResult.version_id` 语义与前端 `compareLoaderVersions` 的期望兼容，否则升级/降级提示会出现异常文案。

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
| `zip` / `flate2` (rust_backend) | 4 / 1 | 压缩包解压与 deflate 处理（解析 Forge `install_profile.json` 以预置安装库） |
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
    Reqwest --> Net["HTTP 拉取<br/>Modrinth/CurseForge/GitHub/Fabric/Meta"]
    Tokio --> RunLoop["异步命令驱动"]
    Tokio --> Installer["安装器子进程 + 900s 超时"]
    Rfd --> UI["文件选择对话框"]
```

**章节来源**
- [Cargo.toml:1-37](file://src-tauri/Cargo.toml#L1-L37)
- [lib.rs:6956-6968](file://src-tauri/src/lib.rs#L6956-L6968)

## 性能考量

- **下载专用客户端**：`http_client_long` 与 `http_client` 分别提供短超时（45s）与可调长超时的 reqwest 客户端，用于区分常规请求与大文件下载，避免因慢速链路（GitHub 资产约 50-90KB/s）导致整体超时卡死。
- **超时分层**：`timeout` 控制整体请求时长，`connect_timeout` 固定 15s，两者分离使连接失败能快速反馈。
- **代理归一化**：`normalized_proxy` 在构建客户端前校验并放行 `http://` / `https://`，拒绝非法 scheme。
- **GIF/图片类型白名单**：`allowed_image_type` 限定允许渲染的图片 MIME，防止恶意资源注入。
- **主机白名单**：`is_allowed_curseforge_download_url` / `is_allowed_modrinth_download_url` / `allowed_installer_host` 三重白名单，拦截第三方域名下载；`download_loader_installer` 还会限制单个文件不超过 512 MiB。
- **下载候选优先 CDN**：`modrinth_download_candidates` / `launch::candidates` 会把镜像端点排在官方 CDN 之前，缩短下载延迟。
- **搜索查询分流**：中文查询通过 MCIM 镜像反代走免 Key 路径，英文查询则尝试自建代理 → 官方兜底，减少认证失败率。
- **缓存与 TTL**：`cache_lookup` / `cache_store` 提供带过期时间的内存缓存，避免重复网络请求。
- **日志上限**：`LaunchState.push_log` 每个实例最多保留 2000 行日志，防止内存无限增长。
- **安装器并行保护**：`INSTALL_IN_FLIGHT` 同一 `instance_id` 互斥，避免两个安装器同时写同一实例目录。
- **安装库预置**：`predownload_instainer_libraries` 会把 `install_profile.json` 声明的全部库经镜像候选预先下好，让官方安装器跳过已知文件，从而规避其内置下载器无重试的缺陷。
- **模组更新检查的批量查询**：`mod_update_check_core` 先把全部 jar 的 SHA-512 汇总为一次 `lookup_by_hashes` 调用，并把所有前置 `project_id` 去重后一次 `fetch_modrinth_projects` 补齐标题，显著减少往返次数；同时通过 `hashes_by_name` 字典把哈希反查从 O(n²) 降到 O(1)。
- **备份扫描开销可控**：`list_mod_backups` 在 `backup/` 下做一次 `read_dir`，对每个备份目录做一次 `read_dir`，且跳过 `mod-upgrade-manifest.json` 与非模组文件；空备份（无任何旧/新文件）直接被丢弃，避免无意义的 RPC 开销。
- **Vanilla 分支库下载**：`install_vanilla` 通过 `launch::vanilla_library_items` 从版本清单中提取库项后逐个流式下载，`emit_loader_progress` 每下载一项就推送一次进度，既不会长时间阻塞协程，也能让前端展示细粒度进度。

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
| 安装器被拒绝 | URL 不是 HTTPS 或 host 不在白名单 | 检查 `download_loader_installer` 返回的错误串 |
| 安装卡在 900 秒 | 官方安装器内部网络卡死 | 查看 `loader-progress` 最后阶段与返回日志尾部 |
| 加载器版本为空 | 上游元数据格式变化或网络不可达 | 检查 `loader_versions` 返回的 note 与 status 错误串 |
| 模组更新检查报告 full of `not_found` | jar 的 SHA-512 或 CurseForge 指纹与上游不一致 | 检查 jar 是否被其他工具改过（后缀、时间戳、ZIP 头 CRC） |
| 模组更新检查报 `Modrinth：...` | hash 反查 API 失败 | 检查 `errors` 数组中的错误详情，或改用 `modrinth_dependency_summaries` 单独测试 |
| 模组更新检查报 `CurseForge：...` | 指纹反查缺 API Key | 检查 `CURSEFORGE_API_KEY` 环境与 `set_curseforge_key` 是否正确 |
| 升级备份为空列表 | `backup/` 下没有 `mod-upgrade-*` 目录，或清单/文件都被清理 | 确认 `backup_upgrade_files` 是否成功创建了备份目录 |
| 回退报「备份名称无效」 | 传入的 `backup_ids` 含 `/`、`\`、`.`、`..` 或不以 `mod-upgrade-` 开头 | 检查前端是否自行拼接了路径片段 |
| 回退报「未选择要回退的备份」 | 前端传了空 `backup_ids` | 勾选至少一条备份再发起 |
| 回退成功后部分旧文件仍残留 | `remove_old_mod_files` 遇到权限问题被记录进 `warnings` | 检查 `warnings` 字段中的失败文件名 |
| Vanilla 安装报「不能往里下」 | 传入的 `version` 与 `instance.minecraft_version` 不一致 | 对原版实例应传空字符串以使用实例自身的版本 |
| Vanilla 安装提示文案异常 | `version_id` 是 MC 主版本号，但前端预期为 loader id | 确认 `currentLoaderVersion` 为空时走「安装完成」分支 |
| 安装被拒「实例正在运行」 | `LaunchState.status` 中该实例处于 `running` / `preparing` | 先结束游戏进程或等待准备完成 |

值得注意的是，`read_settings` 与 `write_settings` 采用「先写 tmp 文件再原子 rename」的策略，这样即使写入中途崩溃也不会损坏配置文件。`write_instance_meta` 也采用了相同模式。模组升级清单同样通过 `write_upgrade_manifest` 写入 `mod-upgrade-manifest.json`，失败时返回带有 `写入升级清单失败：...` 前缀的字符串。

## 结论

`src-tauri/src/lib.rs` 承担了 Aurora Launcher 后端的两项核心职责：

1. **数据契约层**：集中定义了 `AppInfo`、`Instance`、`AppSettings`、`JavaRuntime`、`SearchResult`、`LoaderInfo`、`LoaderCatalog`、`ContentSummary`、`ContentItem` 以及 `Account`/`AccountView`/`LaunchAccount`/`DeviceCode` 等跨 IPC 传输的结构体，并通过 `#[serde(default = ...)]` 与 `Default` trait 的双保险保证向后兼容。**自 v0.7.29 起又新增了模组升级与回退的一组契约**——`ModUpgradeManifest`（升级清单，含 `version`、`created_at`、`source`、`project_id`、`old_files`、`new_files`、`added_dependencies`、`rolled_back`）、`ModBackupInfo`（可回退备份，含 `legacy` 标志与 `total_bytes` 体积）、`ModRollbackResult`（回退结果 `restored` / `removed` / `warnings`），以及 `ModUpdateEntry`、`ModUpdateReport`、`ModUpgradeResult`、`ModUpgradeDep` 等检查与升级过程数据，全部以 `#[derive(Serialize, Clone)]` 暴露给前端，`ModUpgradeManifest` 额外实现 `Deserialize` 以便从 `mod-upgrade-manifest.json` 回填。此外 `LoaderInstallResult` 作为安装结果的统一契约，其 `version_id` 字段对不同加载器语义有别：普通加载器为加载器 id，**Vanilla 则为 Minecraft 主版本号**，这一差异直接作用于前端升级/降级提示的分支判断。

2. **命令分发中心**：以 `tauri::generate_handler![...]` 为唯一注册点，把所有命令统一收敛，再把参数下沉到各 `.rs` 业务模块执行。`list_loaders`、`loader_versions`、`download_loader_installer`、`install_loader` 这四个加载器命令构成了「枚举加载器 → 拉取版本清单 → 校验并下载安装器 → 调度安装器子进程」的完整链路，其中安装环节由 `loaders.rs` 负责，并借助 `emit("loader-progress")` 向前端推送细粒度进度。`install_loader` 在当前实现中是一个薄转发层，真正的所有业务路径（含 vanilla 分支的 `install_vanilla`）都集中在 `loaders::install_inner` 的最前端 `if loader == "vanilla"` 分支中分流，运行态检查与并发互斥则位于 `loaders::install` 内，位于分支之前。**模组升级相关命令**（`instance_mod_update_check`、`instance_mod_upgrade`、`instance_mod_backups`、`instance_mod_rollback`）则构成另一条「只读检查 → 备份后替换 → 回退恢复」的独立链路，核心逻辑被抽到不依赖 `AppHandle` 的 `mod_update_check_core` / `mod_rollback_core` 中，从而可以被命令行与单元测试复用。这种「薄外壳 + 厚内核」的划分让 `lib.rs` 保持稳定，新功能只需扩展独立模块。

对于初学者而言，理解「浏览器沙箱 → Tauri Command → Rust 特权 → 返回结构化数据」这一单向通道是正确使用启动器的前提；对于高级开发者而言，牢记 `cargo` 编译期校验（`Serialize` 必须、命令必须注册）与 `Default`/`serde(default)` 双默认值的一致性、加载器命令的 `id`/`kind` 契约一致性、`LoaderInstallResult.version_id` 跨分支语义差异、`mod-upgrade-*` 备份命名与 `ModUpgradeManifest` 字段含义的稳定性，可以避免大量隐蔽的运行时错误。