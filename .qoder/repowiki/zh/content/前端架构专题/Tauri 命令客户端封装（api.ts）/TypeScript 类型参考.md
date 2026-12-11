# TypeScript 类型参考

<cite>
**本文引用的文件**   
- [src/api.ts](file://src/api.ts)
</cite>

## 目录

1. [简介](#简介)
2. [项目结构说明](#项目结构说明)
3. [类型分组概览](#类型分组概览)
4. [实例与加载器类型](#实例与加载器类型)
5. [版本与资源文件类型](#版本与资源文件类型)
6. [应用配置、账户与认证类型](#应用配置账户与认证类型)
7. [更新类型](#更新类型)
8. [联机类型](#联机类型)
9. [AI 类型](#ai-类型)
10. [模组内容类型](#模组内容类型)
11. [服务器管理类型](#服务器管理类型)
12. [音乐与歌词类型](#音乐与歌词类型)
13. [更新日志类型](#更新日志类型)
14. [类型与 Tauri Command 对应表](#类型与-tauri-command-对应表)
15. [使用方式与调用示例](#使用方式与调用示例)
16. [常见兼容性与可选字段处理建议](#常见兼容性与可选字段处理建议)
17. [结论](#结论)

## 简介

本参考文档围绕 `src/api.ts` 中声明的全部 TypeScript 类型展开，目标是帮助前端开发者准确理解 Aurora Minecraft Launcher 前端与 Rust 后端之间的数据契约。这些类型统一通过 `@tauri-apps/api/core` 的 `invoke` 函数消费，分别对应后端 Tauri Command。

本文档按领域对类型进行分组，记录每个类型的字段名、TypeScript 类型、是否可选、默认值约定，以及在 Tauri Command 请求或响应中的用途。末尾提供完整的“类型 ↔ Tauri Command”映射表以及典型调用方式。

所有分析均直接来自当前仓库的前端 API 声明文件，不引用未在本仓库中出现的后端实现细节。

## 项目结构说明

`src/api.ts` 是该前端工程的核心网络契约文件，承担以下职责：

- 声明前端使用的全部业务类型，例如实例、版本清单、资源文件、设置项、账号、登录流程结果、更新信息、模组元信息等。
- 导出一个名为 `api` 的对象，作为前端调用的统一入口。
- 每个 `api` 方法内部通过 `invoke<TauriCommandName>` 完成类型安全的远程调用。
- 请求参数被封装为命令参数对象；响应结果用泛型返回类型约束。

从架构角度看，`api.ts` 位于浏览器渲染进程（Vite + React），通过 Tauri 的 IPC 机制将调用转发到 Rust 侧执行。因此，所有类型的可选字段、命名下划线风格、空值语义，都直接影响前端如何拼装请求、如何展示用户界面，以及如何做空值防御。

```mermaid
flowchart LR
    UI["React 前端页面"] --> Api["api 对象"]
    Api --> Invoke["@tauri-apps invoke"]
    Invoke --> TauriCommand["Tauri Command"]
    TauriCommand --> RustSide["Rust 服务端逻辑"]
    RustSide --> FileSystem["本地文件系统"]
    RustSide --> Game["Minecraft 进程"]
    RustSide --> Network["外部资源地址"]
    TauriCommand -- "Promise 结果" --> Invoke
    Invoke -- "TypeScript 类型结果" --> Api
    Api -- "Promise 结果" --> UI
```

[此图为概念性数据流图，用于解释前端类型在整体链路中的作用]

**本节来源**
- [src/api.ts:1-30](file://src/api.ts#L1-L30)
- [src/api.ts:300-521](file://src/api.ts#L300-L521)

## 类型分组概览

以下表格按用途对上述类型进行初步归类，方便快速导航：

| 领域 | 主要类型 | 对应 Tauri Command 场景 |
|---|---|---|
| 实例与加载器 | `Instance`、`LoaderInfo` | 创建、更新、列出实例；列举可用加载器 |
| 版本与资源 | `VersionManifest`、`ResourceFile`、`ResourceVersion`、`DependencyInfo`、`CurseForgeFile`、`DiscoverItem`、`LoaderCatalog` | 获取 Minecraft 版本清单、Modrinth/ CurseForge 资源、加载器安装列表 |
| 应用配置与账户 | `AppSettings`、`AccountView`、`DeviceCode`、`PollResult`、`ClientIdCheck`、`YggdrasilLogin`、`YggdrasilProfile`、`LittleSkinOauthDevice`、`ProxyTest`、`SakuraBackground`、`AppInfo`、`ConfigEntry`、`ConfigFile` | 读取保存设置、代理测试、主题背景、账号管理、Yggdrasil 和 Little Skin 登录 |
| 更新 | `UpdateAsset`、`UpdateCheck`、`UpdateDownload`、`UpdateProgress` | 检查版本、下载更新、申请应用更新 |
| 联机 | `MpStatus` | 在线房间托管、加入、停止、状态查询 |
| AI | `AiSettingsView`、`AiSettingsInput`、`AiReply` | 查看与保存 AI 设置，测试聊天 |
| 模组内容 | `ContentKind`、`ContentItem`、`ContentSummary`、`ModMeta`、`ImportResult` | 列举并操作实例内内容，导入导出包和存档 |
| 服务器管理 | `ServerEntry`、`ServerInput` | 列举或写入实例服务器列表 |
| 音乐与歌词 | `MusicTrack`、`MusicChunk`、`LyricsResult`、`PlaylistTrack`、`RemotePlaylist`、`SavedPlaylist`、`StreamMeta` | 导入本地音乐、分块读取、远端歌词、歌单解析与缓存 |
| 更新日志 | `ChangelogEntry`、`Changelog` | 拉取应用程序更新日志 |

## 实例与加载器类型

### Instance

`Instance` 表示一个已创建的 Minecraft 游戏实例。它是实例管理相关命令的核心数据模型，同时会被创建、更新和列举接口复用。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `id` | `string` | 否 | 实例唯一标识，供 `update_instance`、`delete_instance`、`launch_instance` 等命令使用 |
| `name` | `string` | 否 | 实例显示名称 |
| `minecraft_version` | `string` | 否 | 目标 Minecraft 版本号 |
| `loader` | `string` | 否 | 加载器类型，例如 Fabric 或 Forge |
| `loader_version` | `string \| null` | 是 | 加载器具体版本；可为 `null`，表示尚未确定或未指定 |
| `directory` | `string` | 否 | 实例目录路径，常用于打开实例文件夹 |
| `state` | `string` | 否 | 实例运行状态字符串 |
| `java_path` | `string \| null` | 是 | Java 路径，可能为空 |
| `memory_mb` | `number` | 否 | 分配给 JVM 的内存兆字节数 |
| `created_at` | `number` | 否 | 创建时间戳 |
| `launch_version_id` | `string \| null` | 是 | 启动资源版本 ID，可能为空 |

### LoaderInfo

`LoaderInfo` 描述一个可用加载器的基本信息，用于列举和选择加载器。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `id` | `string` | 否 | 加载器唯一标识 |
| `name` | `string` | 否 | 加载器显示名称 |
| `kind` | `string` | 否 | 加载器类别 |
| `support` | `string` | 否 | 支持情况描述 |

**本节来源**
- [src/api.ts:3-22](file://src/api.ts#L3-L22)
- [src/api.ts:322-340](file://src/api.ts#L322-L340)

## 版本与资源文件类型

这一组类型用于描述 Minecraft 版本清单、Modrinth 与 CurseForge 资源，以及加载器安装列表。

### VersionManifest

`VersionManifest` 对应 `minecraft_manifest` 命令返回的 Minecraft 版本索引。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `latest_release` | `string` | 否 | 最新稳定版版本号 |
| `latest_snapshot` | `string` | 否 | 最新版快照版本号 |
| `versions` | `{ id: string; kind: string; url: string; release_time: string }[]` | 否 | 版本列表，每项包含版本 ID、发行种类、清单 URL 和发布时间 |

### ResourceFile

`ResourceFile` 表示一个可下载的远程资源文件，通常由 Modrinth 或 CurseForge 返回列表生成。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `filename` | `string` | 否 | 文件名 |
| `url` | `string` | 否 | 下载地址 |
| `primary` | `boolean` | 否 | 是否为主要文件 |
| `size` | `number` | 否 | 文件大小 |
| `hashes` | `Record<string, string>` | 否 | 摘要哈希映射，键名由上游数据决定 |

### VersionDependency

`VersionDependency` 是 `ResourceVersion.dependencies` 的元素类型。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `project_id` | `string` | 否 | 依赖项目 ID |
| `dependency_type` | `string` | 否 | 依赖类型 |

### ResourceVersion

`ResourceVersion` 表示某个 Modrinth 资源的可用版本。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `id` | `string` | 否 | 版本 ID |
| `name` | `string` | 否 | 版本显示名称 |
| `version_number` | `string` | 否 | 版本号 |
| `game_versions` | `string[]` | 否 | 支持的 Minecraft 版本数组 |
| `loaders` | `string[]` | 否 | 支持的加载器数组 |
| `files` | `ResourceFile[]` | 否 | 该版本包含的资源文件 |
| `dependencies` | `VersionDependency[]` | 是 | 依赖列表，可能不存在 |

### DependencyInfo

`DependencyInfo` 描述单个依赖的简要信息，常见于 `modrinth_dependency_summaries` 返回值。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `project_id` | `string` | 否 | 项目 ID |
| `slug` | `string` | 否 | 项目简写 slug |
| `title` | `string` | 否 | 标题 |
| `description` | `string` | 否 | 描述 |
| `icon_url` | `string \| undefined` | 是 | 图标链接，可能为空 |

### CurseForgeFile

`CurseForgeFile` 表示 CurseForge 上的单个发布文件。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `id` | `number` | 否 | 文件 ID |
| `mod_id` | `number` | 否 | 所属模组 ID |
| `display_name` | `string` | 否 | 显示名称 |
| `file_name` | `string` | 否 | 文件名 |
| `file_length` | `number` | 否 | 文件大小 |
| `download_url` | `string \| undefined` | 是 | 下载链接，可能为空 |
| `release_type` | `string` | 否 | 发布类型 |
| `game_versions` | `string[]` | 否 | 支持的 Minecraft 版本 |
| `mod_loader` | `string \| undefined` | 是 | 所需加载器，可能为空 |
| `sha1` | `string \| undefined` | 是 | SHA1 校验值，可能为空 |

### DiscoverItem

`DiscoverItem` 表示内容发现列表中的单个条目，由 `discover_resources` 分页结果承载。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `source` | `string` | 否 | 数据来源 |
| `id` | `string` | 否 | 项目 ID |
| `slug` | `string` | 否 | 项目 slug |
| `name` | `string` | 否 | 项目名称 |
| `description` | `string` | 否 | 项目描述 |
| `icon_url` | `string \| null` | 是 | 图标地址，可为 `null` |
| `downloads` | `number` | 否 | 下载次数 |
| `follows` | `number` | 否 | 关注数量 |
| `updated` | `string` | 否 | 最近更新时间 |
| `categories` | `string[]` | 否 | 分类数组 |
| `game_versions` | `string[]` | 否 | 支持的游戏版本 |
| `loaders` | `string[]` | 否 | 支持的加载器 |
| `url` | `string` | 否 | 详情页地址 |
| `kind` | `string` | 否 | 内容类型 |
| `precise` | `boolean \| undefined` | 是 | 精确搜索结果标记，可能不存在 |

### LoaderCatalog

`LoaderCatalog` 是 `loader_versions` 命令的响应，表示某个加载器针对特定游戏版本的可用版本集。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `id` | `string` | 否 | 加载器 ID |
| `name` | `string` | 否 | 加载器名称 |
| `game_version` | `string` | 否 | 目标游戏版本 |
| `versions` | `string[]` | 否 | 可用版本列表 |
| `installer_url` | `string \| null` | 是 | 官方安装器地址，可能为空 |
| `installer_template` | `string \| null` | 是 | 安装器模板地址，可能为空 |
| `page` | `string` | 否 | 项目主页或说明页地址 |
| `note` | `string` | 否 | 说明文本 |

**本节来源**
- [src/api.ts:11-34](file://src/api.ts#L11-L34)
- [src/api.ts:36-80](file://src/api.ts#L36-L80)
- [src/api.ts:88-120](file://src/api.ts#L88-L120)

## 应用配置、账户与认证类型

这一组类型覆盖应用全局设置、网络代理、主题背景、账号视图以及多种身份验证流程。

### AppSettings

`AppSettings` 是 `get_settings` 的完整设置模型，同时也是 `save_settings` 的请求体。大量字段使用下划线命名风格以匹配后端存储结构。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `proxy` | `string` | 否 | 代理地址 |
| `sakura_enabled` | `boolean` | 否 | 是否启用樱花主题 |
| `shared_game_dir` | `string` | 否 | 共享游戏目录 |
| `download_source` | `string` | 否 | 资源下载源 |
| `ms_client_id` | `string` | 否 | Microsoft 登录客户端 ID |
| `active_account` | `string` | 否 | 当前活跃账号 ID |
| `mp_peers` | `string \| undefined` | 是 | 联机友军数量配置 |
| `instances_dir` | `string \| undefined` | 是 | 实例目录 |
| `data_dir` | `string \| undefined` | 是 | 数据目录 |
| `sakura_source` | `string \| undefined` | 是 | 樱花图片源 |
| `launch_pipeline` | `string \| undefined` | 是 | 启动管线配置 |
| `jvm_optimize` | `boolean \| undefined` | 是 | JVM 优化开关 |
| `jvm_gc` | `string \| undefined` | 是 | JVM GC 参数 |
| `extra_jvm_args` | `string \| undefined` | 是 | 附加 JVM 参数 |
| `extra_game_args` | `string \| undefined` | 是 | 附加游戏参数 |
| `window_width` | `number \| undefined` | 是 | 窗口宽度 |
| `window_height` | `number \| undefined` | 是 | 窗口高度 |
| `window_fullscreen` | `boolean \| undefined` | 是 | 是否全屏 |
| `ui_theme` | `string \| undefined` | 是 | 界面主题 |

### ProxyTest

`ProxyTest` 是 `test_proxy` 的响应，用于判断代理是否可用。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `ok` | `boolean` | 否 | 代理连通结果 |
| `status` | `number` | 否 | HTTP 状态码 |
| `latency_ms` | `number` | 否 | 延迟毫秒数 |
| `message` | `string` | 否 | 提示消息 |

### SakuraBackground

`SakuraBackground` 由 `fetch_sakura_background` 返回，代表一张主题背景。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `data_url` | `string` | 否 | 背景数据的 Data URL |
| `cached` | `boolean` | 否 | 是否命中本地缓存 |

### AccountView

`AccountView` 表示一个账号条目，既可作为 `list_accounts` 列表元素，也可作为离线账号添加结果。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `id` | `string` | 否 | 账号 ID |
| `kind` | `string` | 否 | 账号来源类型 |
| `name` | `string` | 否 | 显示名称 |
| `uuid` | `string` | 否 | 玩家 UUID |
| `active` | `boolean` | 否 | 是否当前激活账号 |
| `server` | `string \| undefined` | 是 | 登录服务器信息，可能不存在 |

### DeviceCode

`DeviceCode` 是 Microsoft OAuth 设备登录的第一步响应。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `device_code` | `string` | 否 | 设备授权码 |
| `user_code` | `string` | 否 | 用户输入码 |
| `verification_uri` | `string` | 否 | 跳转验证地址 |
| `verification_uri_complete` | `string \| null` | 是 | 完整验证地址，可为 `null` |
| `expires_in` | `number` | 否 | 过期时间秒数 |
| `interval` | `number` | 否 | 轮询间隔秒数 |
| `message` | `string` | 否 | 给用户显示的提示信息 |

### PollResult

`PollResult` 是微软设备登录轮询响应。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `status` | `string` | 否 | 登录轮询状态 |
| `account` | `AccountView \| null \| undefined` | 是 | 已绑定的账号，可为空 |
| `message` | `string` | 否 | 提示信息 |
| `terminal` | `boolean` | 否 | 是否最终结果 |
| `hint` | `string \| null \| undefined` | 是 | 额外提示，可能为空 |

### ClientIdCheck

`ClientIdCheck` 是 `ms_check_client_id` 的响应。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `ok` | `boolean` | 否 | 客户端 ID 是否有效 |
| `message` | `string` | 否 | 检测结果提示 |

### YggdrasilProfile

`YggdrasilProfile` 是 Yggdrasil 账户返回的单个角色。

| 字段 | Type | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `id` | `string` | 否 | 角色 UUID |
| `name` | `string` | 否 | 角色名 |

### YggdrasilLogin

`YggdrasilLogin` 是 `yggdrasil_login` 的响应。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `account` | `AccountView \| null \| undefined` | 是 | 已关联账号 |
| `pending_id` | `string \| null \| undefined` | 是 | 待确认账号 ID |
| `profiles` | `YggdrasilProfile[]` | 否 | 可选择的角色列表 |

### LittleSkinOauthDevice

`LittleSkinOauthDevice` 是 `littleskin_oauth_start` 的响应。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `device_code` | `string` | 否 | 设备授权码 |
| `user_code` | `string` | 否 | 用户输入码 |
| `verification_uri` | `string` | 否 | 验证地址 |
| `verification_uri_complete` | `string \| null` | 是 | 完整验证地址，可能为空 |
| `expires_in` | `number` | 否 | 过期时间秒数 |
| `interval` | `number` | 否 | 轮询间隔秒数 |

### AppInfo

`AppInfo` 是当前应用基础信息，对应 `app_info`。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `name` | `string` | 否 | 应用名称 |
| `version` | `string` | 否 | 应用版本号 |
| `data_dir` | `string` | 否 | 数据目录 |
| `curseforge_configured` | `boolean` | 否 | 是否已配置 CurseForge |
| `curseforge_mode` | `string` | 否 | CurseForge 工作模式 |
| `region_locked` | `boolean` | 否 | 是否受地区限制 |

### ConfigEntry 与 ConfigFile

这两个类型用于实例级配置文件操作。

| 类型 | 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---|---:|---|
| `ConfigEntry` | `path` | `string` | 否 | 配置文件相对路径 |
| `ConfigEntry` | `size` | `number` | 否 | 文件大小 |
| `ConfigEntry` | `modified` | `number` | 否 | 修改时间戳 |
| `ConfigFile` | `path` | `string` | 否 | 配置文件路径 |
| `ConfigFile` | `content` | `string` | 否 | 文件内容 |

**本节来源**
- [src/api.ts:86-136](file://src/api.ts#L86-L136)
- [src/api.ts:138-200](file://src/api.ts#L138-L200)
- [src/api.ts:301-360](file://src/api.ts#L301-L360)
- [src/api.ts:410-470](file://src/api.ts#L410-L470)

## 更新类型

这一组类型控制应用自身的版本检查、资源下载和应用更新。

### UpdateAsset

`UpdateAsset` 表示一个更新包，由 `check_for_update` 返回，并传入 `download_update`。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `name` | `string` | 否 | 更新包名称 |
| `url` | `string` | 否 | 下载 URL |
| `size` | `number` | 否 | 文件大小 |
| `sha256` | `string \| null \| undefined` | 是 | 校验值，可能为空 |

### UpdateCheck

`UpdateCheck` 是 `check_for_update` 的完整响应。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `current` | `string` | 否 | 当前应用版本 |
| `latest` | `string` | 否 | 最新版本 |
| `update_available` | `boolean` | 否 | 是否有可用更新 |
| `release_url` | `string` | 否 | 发布页地址 |
| `notes` | `string` | 否 | 更新说明 |
| `assets` | `UpdateAsset[]` | 否 | 需要下载的更新资源列表 |

### UpdateDownload

`UpdateDownload` 是 `download_update` 的响应，告知可执行的更新安装包路径。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `path` | `string` | 否 | 安装包路径 |
| `sha256` | `string` | 否 | 安装包校验值 |
| `size` | `number` | 否 | 安装包大小 |

### UpdateProgress

`UpdateProgress` 用于进度上报或进度事件消费。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `filename` | `string` | 否 | 正在下载的文件名 |
| `downloaded` | `number` | 否 | 已下载字节数 |
| `total` | `number` | 否 | 总字节数 |

**本节来源**
- [src/api.ts:82-100](file://src/api.ts#L82-L100)
- [src/api.ts:301-315](file://src/api.ts#L301-L315)

## 联机类型

### MpStatus

`MpStatus` 表示多人联机状态。它同时作为 `mp_host`、`mp_join`、`mp_stop`、`mp_status` 的响应类型，是联机功能的统一状态载体。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `running` | `boolean` | 否 | 联机服务是否运行 |
| `role` | `string` | 否 | 当前角色，例如主机或加入者 |
| `network_name` | `string` | 否 | 网络名称 |
| `room_code` | `string` | 否 | 房间代码 |
| `virtual_ip` | `string` | 否 | 虚拟 IP |
| `peers_connected` | `number` | 否 | 已连接对端数量 |
| `log_tail` | `string[]` | 否 | 最近日志行数组 |

**本节来源**
- [src/api.ts:201-220](file://src/api.ts#L201-L220)
- [src/api.ts:380-390](file://src/api.ts#L380-L390)

## AI 类型

AI 类型负责读取、保存 AI 能力配置以及发送一次轻量聊天测试。

### AiSettingsView

`AiSettingsView` 是 `ai_get_settings` 的只读视图。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `enabled` | `boolean` | 否 | 是否启用 AI |
| `base_url` | `string` | 否 | AI 服务基地址 |
| `model` | `string` | 否 | 模型名称 |
| `key_set` | `boolean` | 否 | 是否已配置密钥 |
| `name` | `string` | 否 | 配置名称 |

### AiSettingsInput

`AiSettingsInput` 是 `ai_save_settings` 的请求体，新增字段允许携带新密钥。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `enabled` | `boolean` | 否 | 启用开关 |
| `base_url` | `string` | 否 | 服务基地址 |
| `model` | `string` | 否 | 模型 |
| `key` | `string \| undefined` | 是 | 可选的新密钥 |
| `name` | `string` | 否 | 配置名称 |

### AiReply

`AiReply` 是 `ai_test_chat` 的最小响应。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `reply` | `string` | 否 | AI 返回的回复文本 |

**本节来源**
- [src/api.ts:202-215](file://src/api.ts#L202-L215)
- [src/api.ts:370-376](file://src/api.ts#L370-L376)

## 模组内容类型

这一组类型用于枚举和管理实例内内容，包括模组、材质包、数据包、存档、截图、存档结构和服务器包。

### ContentKind

`ContentKind` 是一个字符串字面量联合类型，限定实例内容分类。

| 取值 | 含义 |
|---|---|
| `"mod"` | 模组 |
| `"shader"` | 着色器 |
| `"resourcepack"` | 资源包 |
| `"datapack"` | 数据包 |
| `"save"` | 存档 |
| `"screenshot"` | 截图 |
| `"schematic"` | 存档结构 |
| `"server"` | 服务器包 |

### ContentItem

`ContentItem` 是 `instance_content_list` 的元素类型。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `name` | `string` | 否 | 文件或目录名 |
| `is_dir` | `boolean` | 否 | 是否为目录 |
| `size` | `number` | 否 | 文件大小 |
| `modified` | `number` | 否 | 修改时间戳 |
| `enabled` | `boolean \| null \| undefined` | 是 | 是否启用，部分内容为空或布尔 |
| `level_name` | `string \| null \| undefined` | 是 | 关卡名称，适用于存档类内容 |
| `last_played` | `number \| null \| undefined` | 是 | 最后游玩时间，适用于存档 |

### ContentSummary

`ContentSummary` 是 `instance_content_summary` 的总数统计。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `mod_count` | `number` | 否 | 模组数量 |
| `shader_count` | `number` | 否 | 着色器数量 |
| `resourcepack_count` | `number` | 否 | 资源包数量 |
| `save_count` | `number` | 否 | 存档数量 |
| `screenshot_count` | `number` | 否 | 截图数量 |
| `schematic_count` | `number` | 否 | 存档结构数量 |
| `server_count` | `number` | 否 | 服务器包数量 |

### ModMeta

`ModMeta` 是 `instance_mod_metadata` 的值类型，每个键通常是模组名称。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `title` | `string \| null \| undefined` | 是 | 模组标题 |
| `version` | `string \| null \| undefined` | 是 | 模组版本 |
| `mod_id` | `string \| null \| undefined` | 是 | 模组 ID |
| `loader` | `string \| null \| undefined` | 是 | 加载器 |
| `description` | `string \| null \| undefined` | 是 | 描述 |

### ImportResult

`ImportResult` 是导入包后的汇总。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `kind` | `string` | 否 | 导入内容类别 |
| `name` | `string` | 否 | 导入名称 |
| `files` | `number` | 否 | 导入文件数量 |
| `overrides` | `number` | 否 | 覆盖文件数量 |
| `loader` | `string \| null \| undefined` | 是 | 导入包含的加载器 |
| `loader_version` | `string \| null \| undefined` | 是 | 导入包含的加载器版本 |
| `minecraft` | `string \| null \| undefined` | 是 | 导入的目标 Minecraft 版本 |

**本节来源**
- [src/api.ts:216-237](file://src/api.ts#L216-L237)
- [src/api.ts:392-430](file://src/api.ts#L392-L430)
- [src/api.ts:472-485](file://src/api.ts#L472-L485)

## 服务器管理类型

### ServerEntry

`ServerEntry` 是 `instance_server_list` 中的只读条目。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `name` | `string` | 否 | 服务器名称 |
| `ip` | `string` | 否 | 服务器地址 |
| `hidden` | `boolean` | 否 | 是否隐藏 |
| `icon_data_url` | `string \| null \| undefined` | 是 | 图标 Data URL，可能为空 |

### ServerInput

`ServerInput` 是 `instance_server_set` 的请求体，注意其与 `ServerEntry` 的差异主要用于写入操作。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `name` | `string` | 否 | 服务器名称 |
| `ip` | `string` | 否 | 服务器地址 |
| `hidden` | `boolean` | 否 | 是否隐藏 |
| `icon_base64` | `string \| null \| undefined` | 是 | 提交时使用的 Base64 图标，读取时使用 `icon_data_url` |

**本节来源**
- [src/api.ts:239-253](file://src/api.ts#L239-L253)
- [src/api.ts:446-452](file://src/api.ts#L446-L452)

## 音乐与歌词类型

### MusicTrack

`MusicTrack` 表示音乐库中的一条曲目。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `file` | `string` | 否 | 文件路径或唯一标识 |
| `name` | `string` | 否 | 曲目名称 |
| `size` | `number` | 否 | 文件大小 |

### MusicChunk

`MusicChunk` 表示音频分块数据，用于按需读取音乐文件。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `data` | `string` | 否 | 音频二进制数据 |
| `offset` | `number` | 否 | 当前偏移量 |
| `total` | `number` | 否 | 总大小 |

### LyricsResult

`LyricsResult` 是歌词查询结果。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `lrc` | `string` | 否 | LRC 文本 |
| `source` | `string` | 否 | 歌词来源，可能为 `embedded`、`lrclib`、`netease` 或 `none` |
| `synced` | `boolean` | 否 | 是否带有时间戳，可用于滚动播放 |

### PlaylistTrack

`PlaylistTrack` 是歌单中的单曲。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `name` | `string` | 否 | 歌曲名 |
| `artist` | `string` | 否 | 歌手 |
| `duration_sec` | `number` | 否 | 时长秒数 |
| `id` | `string` | 否 | 平台歌曲 ID；旧收藏歌单可能为空串 |

### RemotePlaylist

`RemotePlaylist` 是从远端平台解析得到的歌单。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `platform` | `string` | 否 | 平台标识，如 `netease`、`qq` |
| `name` | `string` | 否 | 歌单名称 |
| `cover` | `string` | 否 | 封面地址 |
| `tracks` | `PlaylistTrack[]` | 否 | 曲目列表 |

### SavedPlaylist

`SavedPlaylist` 是本地持久化的收藏歌单。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `id` | `string` | 否 | 本地歌单 ID |
| `platform` | `string` | 否 | 来源平台 |
| `name` | `string` | 否 | 歌单名称 |
| `cover` | `string` | 否 | 封面地址 |
| `source_url` | `string` | 否 | 原始歌单地址 |
| `created_at` | `number` | 否 | 创建时间戳 |
| `tracks` | `PlaylistTrack[]` | 否 | 曲目列表 |

### StreamMeta

`StreamMeta` 表示在线试听流的句柄，配合 `music_stream_chunk` 分块取回数据拼接 Blob 播放。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `stream_id` | `string` | 否 | 流 ID |
| `mime` | `string` | 否 | 媒体类型 |
| `total` | `number` | 否 | 总大小 |

**本节来源**
- [src/api.ts:255-300](file://src/api.ts#L255-L300)
- [src/api.ts:454-470](file://src/api.ts#L454-L470)

## 更新日志类型

### ChangelogEntry

`ChangelogEntry` 表示一条版本日志记录。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `version` | `string` | 否 | 版本名 |
| `current` | `boolean` | 否 | 是否为当前版本 |
| `history` | `boolean` | 否 | 是否为历史版本 |
| `items` | `string[]` | 否 | 变更事项列表 |

### Changelog

`Changelog` 是 `app_changelog` 的响应，包含版本号及其变更记录。

| 字段 | 类型 | 是否可选 | 默认值约定与用途说明 |
|---|---|---:|---|
| `version` | `string` | 否 | 应用版本号 |
| `entries` | `ChangelogEntry[]` | 否 | 变更条目列表 |

**本节来源**
- [src/api.ts:301-306](file://src/api.ts#L301-L306)
- [src/api.ts:453](file://src/api.ts#L453)

## 类型与 Tauri Command 对应表

下表给出前端类型与其对应的 Tauri Command 的双向关系，便于定位数据来源和业务归属。

| 类型 | 方向 | 对应 Tauri Command | 说明 |
|---|---|---|---|
| `Instance` | 请求 / 响应 | `create_instance`、`update_instance`、`list_instances` | 创建、更新和列举实例 |
| `LoaderInfo` | 响应 | `list_loaders` | 列举加载器 |
| `AppSettings` | 请求 / 响应 | `get_settings`、`save_settings` | 读取和保存全局设置 |
| `ProxyTest` | 响应 | `test_proxy` | 代理可用性检测 |
| `SakuraBackground` | 响应 | `fetch_sakura_background` | 主题背景 |
| `AppInfo` | 响应 | `app_info` | 应用基础信息 |
| `UpdateCheck` | 响应 | `check_for_update` | 检查更新 |
| `UpdateAsset` | 请求 | `download_update` | 下载指定更新资源 |
| `UpdateDownload` | 响应 | `download_update` | 返回可应用的安装包路径 |
| `UpdateProgress` | 事件 | 更新下载进程 | 下载进度数据 |
| `DiscoverPage` | 响应 | `discover_resources` | 资源发现分页结果 |
| `DiscoverItem` | 响应 | `discover_resources` | 单个资源条目 |
| `SearchResult` | 响应 | `search_modrinth`、`search_curseforge` | 搜索结果的通用形式 |
| `CurseForgeFile` | 请求 / 响应 | `curseforge_files`、`install_curseforge_file`、`download_curseforge_file` | CurseForge 文件列表与安装、下载 |
| `ResourceFile` | 请求 | `install_modrinth_file`、`download_modrinth_file` | Modrinth 资源文件 |
| `DependencyInfo` | 响应 | `modrinth_dependency_summaries` | 依赖摘要 |
| `ResourceVersion` | 响应 | `modrinth_versions` | Modrinth 版本列表 |
| `LoaderCatalog` | 响应 | `loader_versions` | 加载器版本目录 |
| `AccountView` | 请求 / 响应 | `list_accounts`、`add_offline_account`、`set_active_account`、`remove_account`、`yggdrasil_select` | 账号管理 |
| `DeviceCode` | 响应 | `ms_start_login` | 微软设备码登录第一步 |
| `PollResult` | 响应 | `ms_poll_login` | 微软登录轮询结果 |
| `ClientIdCheck` | 响应 | `ms_check_client_id` | 客户端 ID 有效性检测 |
| `YggdrasilLogin` | 响应 | `yggdrasil_login` | Yggdrasil 登录结果 |
| `YggdrasilProfile` | 响应 | `yggdrasil_login` | Yggdrasil 可选角色 |
| `LittleSkinOauthDevice` | 响应 | `littleskin_oauth_start` | Little Skin 设备码第一步 |
| `MpStatus` | 响应 | `mp_host`、`mp_join`、`mp_stop`、`mp_status` | 多人联机状态 |
| `AiSettingsView` | 响应 | `ai_get_settings` | AI 设置视图 |
| `AiSettingsInput` | 请求 | `ai_save_settings` | 保存 AI 设置 |
| `AiReply` | 响应 | `ai_test_chat` | AI 聊天测试返回 |
| `ContentKind` | 请求参数 | `instance_content_list`、`instance_content_delete`、`instance_content_open_folder`、`instance_content_upload`、`pick_content_file`、`instance_image_preview` | 内容分类 |
| `ContentItem` | 响应 | `instance_content_list` | 内容项 |
| `ContentSummary` | 响应 | `instance_content_summary` | 内容统计 |
| `ModMeta` | 响应 | `instance_mod_metadata` | 模组元信息映射 |
| `ImportResult` | 响应 | `import_instance_pack` | 导入结果 |
| `ServerEntry` | 响应 | `instance_server_list` | 服务器列表 |
| `ServerInput` | 请求 | `instance_server_set` | 写入服务器列表 |
| `ConfigEntry` | 响应 | `instance_config_list` | 配置文件列表 |
| `ConfigFile` | 响应 | `instance_config_read` | 配置文件内容 |
| `MusicTrack` | 响应 | `music_import`、`music_list` | 本地曲库 |
| `MusicChunk` | 响应 | `music_read`、`music_stream_chunk` | 音频分块 |
| `LyricsResult` | 响应 | `music_lyrics`、`music_lyrics_remote` | 歌词结果 |
| `PlaylistTrack` | 请求 / 响应 | 歌单相关命令 | 歌单项 |
| `RemotePlaylist` | 请求 / 响应 | `music_playlist_fetch`、`music_playlist_save` | 远端歌单及保存到本地 |
| `SavedPlaylist` | 响应 | `music_playlists_list` | 本地歌单 |
| `StreamMeta` | 响应 | `music_stream_open` | 流式播放句柄 |
| `Changelog` | 响应 | `app_changelog` | 更新日志 |

**本节来源**
- [src/api.ts:301-521](file://src/api.ts#L301-L521)

## 使用方式与调用示例

本节只说明调用方式和典型数据结构流向，不提供具体可运行源码内容，以便读者自行根据 `api` 对象编写调用逻辑。

### 通过 api 对象调用后端命令

前端应直接使用导出的 `api` 对象，而不是手写 Tauri Command 名字。例如：

- 获取应用信息：`api.info()`
- 列出实例：`api.instances()`
- 创建实例：`api.createInstance({ name, minecraftVersion, loader, loaderVersion })`
- 更新实例：`api.updateInstance({ id, name, loaderVersion, javaPath, memoryMb })`
- 检查更新：`api.checkForUpdate()`
- 检查代理：`api.testProxy(proxy)`
- 列出账号：`api.accounts()`
- 开始微软登录：`api.msStartLogin()`
- 获取内容摘要：`api.contentSummary(instanceId)`
- 导入本地音乐：`api.musicImport(paths)`
- 获取远端歌单：`api.playlistFetch(url)`

### 消费更新检查与下载的典型流程

```mermaid
sequenceDiagram
    participant UI as "UI 组件"
    participant API as "api 对象"
    participant Tauri as "Tauri Command"
    participant Backend as "Rust 后端"

    UI->>API: "checkForUpdate()"
    API->>Tauri: "check_for_update"
    Tauri->>Backend: "查询最新版本"
    Backend-->>Tauri: "UpdateCheck"
    Tauri-->>API: "UpdateCheck Promise"
    UI->>UI: "判断 update_available"
    UI->>API: "downloadUpdate(UpdateAsset)"
    API->>Tauri: "download_update"
    Tauri->>Backend: "下载更新包"
    Backend-->>Tauri: "UpdateDownload"
    Tauri-->>API: "UpdateDownload Promise"
    UI->>API: "applyUpdate(path)"
    API->>Tauri: "apply_update"
```

**图示来源**
- [src/api.ts:301-315](file://src/api.ts#L301-L315)

### 创建实例的典型流程

```mermaid
sequenceDiagram
    participant UI as "UI 组件"
    participant API as "api 对象"
    participant Tauri as "Tauri Command"
    participant Backend as "Rust 后端"

    UI->>API: "createInstance(payload)"
    API->>Tauri: "create_instance"
    Tauri->>Backend: "创建实例目录与元数据"
    Backend-->>Tauri: "Instance"
    Tauri-->>API: "Instance Promise"
    UI->>UI: "将 new Instance 加入实例列表"
    UI->>API: "updateInstance({ id, ... })"
    API->>Tauri: "update_instance"
    Tauri-->>API: "Instance Promise"
```

**图示来源**
- [src/api.ts:322-340](file://src/api.ts#L322-L340)

### 多人联机的状态流转

```mermaid
stateDiagram-v2
    [*] --> 空闲
    空闲 --> 托管 : "mpHost"
    空闲 --> 加入 : "mpJoin"
    托管 --> 运行中 : "mpStatus"
    加入 --> 运行中 : "mpStatus"
    运行中 --> 空闲 : "mpStop"
    运行中 --> 失败 : "错误"
    失败 --> 空闲 : "重试或重新托管"
```

[该图为概念性的多人联机状态说明，不直接绑定单一源码文件]

### 音乐与歌词的典型流程

```mermaid
flowchart TD
    Start(["开始播放"]) --> Open["调用 musicStreamOpen"]
    Open --> Meta{"是否得到 StreamMeta"}
    Meta -->|否| Error["提示无法打开流"]
    Meta -->|是| Loop["循环调用 musicStreamChunk"]
    Loop --> ChunkGot{"是否还有剩余数据"}
    ChunkGot -->|是| Append["拼接数据到 AudioBlob"]
    Append --> Loop
    ChunkGot -->|否| Play["释放流并开始播放"]
    Error --> End(["结束"])
    Play --> End
```

**图示来源**
- [src/api.ts:255-300](file://src/api.ts#L255-L300)
- [src/api.ts:454-470](file://src/api.ts#L454-L470)

## 常见兼容性与可选字段处理建议

由于这些类型横跨多个上游平台和后端模块，前端在使用时应特别注意可选字段与空值语义。

### 推荐处理的四类边界值

1. **可选字段不存在**  
   当类型为 `X | undefined` 时，应首先判断属性是否存在，避免访问 `undefined`。

2. **字段显式为 `null`**  
   如 `Instance.loader_version`、`AppSettings.data_dir`、`YggdrasilLogin.account` 等，不应只做 `undefined` 判断，而应同时兼容 `null`。

3. **布尔可空组合**  
   `ContentItem.enabled`、`ContentItem.level_name` 等存在 `boolean | null | undefined` 的可能，显示前应统一归一化。

4. **字符串可能为空但类型仍为 `string`**  
   某些字段虽然不能为 `null`，但在实际上游数据中可能是空字符串，例如歌单的 `PlaylistTrack.id`。

### 典型防护写法原则

- 对于 `UpdateAsset.sha256 ?? null`，向下层传递时应显式处理空值。
- 对于 `AccountView.server`、`AiSettingsInput.key` 这类可选字段，表单保存时应区分“未填写”和“空字符串”。
- 对于 `MpStatus.log_tail` 这样的数组，应在渲染前确认长度，避免因空数组导致界面空白。
- 对于 `ContentSummary` 这类纯数字统计，可在数量为 `0` 时降级显示为“暂无内容”。

### 类型与命令一致性检查清单

| 检查点 | 原因 |
|---|---|
| 是否使用了 `api` 对象而非手写命令名 | 防止命令名与后端不一致 |
| 是否对可选字段做了 `??` 或 `if` 判断 | 避免运行时崩溃 |
| 是否区分 `undefined` 和 `null` | 两类空值在后端序列化中含义不同 |
| 是否把响应直接传给 UI，而没有做格式化 | 可能导致时间戳、空 URL、空图标渲染异常 |
| 是否在下载前先判断 `update_available` | 避免无必要地下载更新 |

[本节为通用实践建议，不直接分析具体源码片段]

## 结论

`src/api.ts` 中的 TypeScript 类型集中定义了 Aurora Minecraft Launcher 前端与 Rust 后端的数据契约。它们覆盖了实例管理、版本与资源、应用设置与账号认证、更新、联机、AI、模组内容、服务器管理、音乐歌词以及更新日志等主要功能域。

对于前端开发者，建议优先掌握以下要点：

- 所有命令都通过 `api` 对象调用，返回类型为明确的 TypeScript 类型。
- 很多字段使用下划线命名风格，且大量字段为可选或可空。
- 同一类型可能被多个命令复用，例如 `Instance` 既用于创建、更新，也用于列表。
- 处理空值时应同时考虑 `undefined`、`null` 和空字符串。
- 更新、音乐流、多人联机等复杂流程建议结合对应流程图分步调试。

理解这些类型后，可以更安全地编写实例管理、资源安装、账号登录、更新检查和本地媒体播放等功能，同时也能更容易排查因字段缺失、类型误判或与 Tauri Command 参数不匹配导致的问题。