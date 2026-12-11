# Tauri 命令客户端封装（api.ts）

<cite>
**本文档引用的文件**
- [src/api.ts](file://src/api.ts)
</cite>

## 目录

1. [简介](#简介)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [详细组件分析](#详细组件分析)
6. [依赖关系分析](#依赖关系分析)
7. [性能注意事项](#性能注意事项)
8. [故障排查指南](#故障排查指南)
9. [结论](#结论)

## 简介

`src/api.ts` 是 Aurora Launcher 前端与 Rust 后端之间唯一的类型安全命令封装层。该模块做三件事：

- 导出完整的 TypeScript 数据类型，描述实例、资源发现、更新检查、账户认证、配置、内容扫描和音乐播放等数据结构。
- 在 `api` 对象中提供函数式接口，内部统一使用 `@tauri-apps/api/core` 的 `invoke` 调用具体 Tauri Command。
- 约定所有需要访问用户数据、文件系统、网络请求或进程控制的逻辑都必须通过该层完成，前端不应绕过此层直接操作本地文件或后端服务。

由于本仓库的前端部分未包含其他调用方文件，本文以 `src/api.ts` 作为唯一实现来源进行说明。开发者阅读时可以把 `api.xxx(...)` 理解为“远程过程调用”，而 `xxx` 参数中的对象结构就是前后端契约的一部分。

## 项目结构

前端只暴露一个公共命名空间 `api`，其方法按职责可分为以下几组：应用信息、实例、资源发现与安装、账户认证、设置、更新、多玩家、内容管理、配置文件、变更日志、音乐、歌单与流媒体。这种分组与 Rust 侧的命令命名存在一一对应关系。

```mermaid
graph TB
  frontend["前端业务代码<br/>src/api.ts"]
  tauri_core["Tauri Invoke 桥接"]
  backend["Rust Tauri Command"]

  subgraph "应用信息"
    info_cmd["app_info"]
    changelog_cmd["app_changelog"]
  end

  subgraph "版本与加载器"
    manifest_cmd["minecraft_manifest"]
    loaders_cmd["list_loaders"]
    versions_cmd["loader_versions"]
  end

  subgraph "实例"
    create_cmd["create_instance"]
    list_cmd["list_instances"]
    launch_cmd["launch_instance"]
    delete_cmd["delete_instance"]
    export_cmd["export_instance_pack"]
    scan_cmd["instance_content_summary"]
  end

  subgraph "资源与模组"
    discover_cmd["discover_resources"]
    modrinth_cmd["search_modrinth"]
    curseforge_cmd["search_curseforge"]
    cf_files_cmd["curseforge_files"]
  end

  subgraph "账户与认证"
    ms_cmd["ms_start_login"]
    ms_poll_cmd["ms_poll_login"]
    yggdrasil_cmd["yggdrasil_login"]
    little_skin_cmd["littleskin_oauth_start"]
  end

  subgraph "更新"
    update_check_cmd["check_for_update"]
    update_download_cmd["download_update"]
  end

  subgraph "内容、音乐与配置"
    content_cmd["instance_content_list"]
    music_cmd["music_import"]
    playlist_cmd["music_playlist_fetch"]
    config_cmd["instance_config_read"]
  end

  frontend --> tauri_core
  tauri_core --> backend
  backend --> info_cmd
  backend --> manifest_cmd
  backend --> create_cmd
  backend --> discover_cmd
  backend --> ms_cmd
  backend --> update_check_cmd
  backend --> content_cmd
  backend --> music_cmd
  backend --> playlist_cmd
  backend --> config_cmd
```

上图展示的是调用拓扑：`src/api.ts` 不关心后端如何实现，它只负责构造参数对象并解析 Promise 返回类型。

**图表数据来源**
- [src/api.ts:1-521](file://src/api.ts#L1-L521)

**本节数据来源**
- [src/api.ts:1-521](file://src/api.ts#L1-L521)

## 核心组件

`api` 对象是整个模块对外部可见的唯一编程入口。它采用“方法即命令”的设计，每个方法形如：

```text
api.<name>(...args) → Promise<T>
```

其中 `T` 由第二个泛型参数指定，因此 TypeScript 可以在编译期推断出后端返回的数据结构。错误处理通常表现为 Promise reject；如果后端显式返回失败结果字段，则由字段语义表达异常状态，而不是抛出异常。

| 类别 | 代表性方法 | 主要返回类型 | 典型职责 |
|---|---|---|---|
| 应用信息 | `info`、`changelog` | `AppInfo`、`Changelog` | 读取应用基本信息、版本历史与发行说明 |
| 实例 | `instances`、`createInstance`、`updateInstance`、`launchInstance`、`deleteInstance`、`openInstance` | `Instance[]`、`Instance`、`string`、`void` | 实例生命周期与文件夹管理 |
| 资源发现 | `modrinth`、`curseforge`、`curseforgeFiles`、`installCurseForgeFile`、`installModrinthFile` | `SearchResult[]`、`CurseForgeFile[]`、`ResourceVersion[]` | 搜索并安装模组 |
| 中文索引 | `discover` | `DiscoverPage` | 通过 MCIM 中文索引进行反查或分发页面浏览 |
| 账户 | `accounts`、`addOfflineAccount`、`msStartLogin`、`yggdrasilLogin`、`littleskinOauthStart` | `AccountView[]`、`DeviceCode`、`YggdrasilLogin` | 离线账户、微软设备码、小皮 Yggdrasil、小皮 OAuth |
| 设置 | `settings`、`saveSettings`、`testProxy` | `AppSettings`、`ProxyTest` | 应用全局配置 |
| 更新 | `checkForUpdate`、`downloadUpdate`、`applyUpdate` | `UpdateCheck`、`UpdateDownload` | 检查并下载新版本 |
| 多玩家 | `mpHost`、`mpJoin`、`mpStop`、`mpStatus` | `MpStatus` | 局域网匹配主机、加入与状态查询 |
| 内容 | `contentSummary`、`contentList`、`contentDelete`、`modToggle`、`imagePreview` | `ContentSummary`、`ContentItem[]` | 扫描模组、地图、截图等内容元信息 |
| 配置文件 | `configList`、`configRead`、`configWrite`、`serverList`、`serverSet` | `ConfigEntry[]`、`ServerEntry[]` | 编辑运行目录中的文本配置与服务器列表 |
| 音乐 | `musicImport`、`musicList`、`musicRead`、`musicLyrics`、`musicClear` | `MusicTrack[]`、`MusicChunk`、`LyricsResult` | 扫描音乐库、分块读取音频文件及歌词 |
| 歌单 | `playlistFetch`、`playlistSave`、`playlistsList`、`playlistDelete` | `RemotePlaylist`、`SavedPlaylist[]` | 从外部平台抓取并保存在线歌单 |
| 流媒体 | `musicStreamOpen`、`musicStreamChunk`、`musicLyricsRemote` | `StreamMeta`、`MusicChunk` | 在线试听流的分块读取 |

**本节数据来源**
- [src/api.ts:410-521](file://src/api.ts#L410-L521)

## 架构总览

`src/api.ts` 的结构可以拆成三个层次：

1. **类型定义层**：位于文件顶部，集中声明 `Instance`、`ResourceVersion`、`AppSettings`、`ContentSummary`、`ServerEntry`、`UpdateProgress` 等全部对外契约类型。
2. **函数包装层**：末尾的 `const api = {...}` 将每个 Tauri Command 名称映射为可测试、可复用的异步函数。
3. **运行时绑定层**：通过 `invoke<ReturnType>(commandName, payload)` 建立前端 JavaScript / TypeScript 与后端 Rust 之间的调用通道。

```mermaid
flowchart LR
  ts_type["TypeScript 类型定义<br/>Instance、ResourceVersion、AppSettings"]
  ts_api["api 命名空间<br/>方法即 Tauri Command"]
  invoke["Tauri core invoke"]
  rust_command["Rust Tauri Command 处理器"]
  file_system["用户游戏目录<br/>与存储目录"]
  network["外部服务<br/>Modrinth、CurseForge、音乐平台"]

  ts_type --> ts_api
  ts_api --> invoke
  invoke --> rust_command
  rust_command --> file_system
  rust_command --> network
```

**图表数据来源**
- [src/api.ts:1-20](file://src/api.ts#L1-L20)
- [src/api.ts:410-521](file://src/api.ts#L410-L521)

**本节数据来源**
- [src/api.ts:1-521](file://src/api.ts#L1-L521)

## 详细组件分析

### 类型定义约定

所有导出类型的共同特点是：可选字段优先使用 TypeScript 可选语法，空集合使用数组而非空对象，字符串标识符避免隐式转换，时间相关值使用数字时间戳或 ISO 风格字符串。

以下表格记录文档目标中要求的核心类型及其字段语义。

#### 实例类型

| 类型 | 关键字段 | 语义与约定 |
|---|---|---|
| `Instance` | `id`、`name`、`minecraft_version`、`loader`、`directory`、`state`、`memory_mb`、`created_at` | 表示一个已创建的 Minecraft 运行实例，`created_at` 为数值时间戳 |
| `Instance` | `loader_version?`、`java_path?`、`launch_version_id?` | 可选加载器版本、Java 路径与启动版本标识 |
| `LoaderInfo` | `id`、`name`、`kind`、`support` | 后端可用的加载器信息，用于下拉选项 |
| `VersionManifest` | `latest_release`、`latest_snapshot`、`versions` | Mojang 版本清单入口 |
| `ResourceVersion` | `id`、`name`、`version_number`、`game_versions`、`loaders`、`files` | Modrinth 版本项目的一个版本 |
| `ResourceVersion` | `dependencies?` | 可选依赖数组，可能为空 |
| `CurseForgeFile` | `id`、`display_name`、`file_name`、`file_length`、`game_versions` | CurseForge 单个发布文件 |
| `CurseForgeFile` | `download_url?`、`sha1?`、`mod_loader?` | 可选下载地址、摘要与加载器类型 |
| `AppSettings` | `proxy`、`shared_game_dir`、`download_source`、`ms_client_id`、`active_account` | 必填代理、共享目录、下载源与活动账户 |
| `AppSettings` | `window_width?`、`window_height?`、`ui_theme?`、`jvm_optimize?`、`extra_jvm_args?` | 窗口尺寸、主题、JVM 优化等可选设置 |
| `AccountView` | `id`、`kind`、`name`、`uuid`、`active` | 账户视图；`server?` 表示账号关联的 Yggdrasil 服务器 |

**本节数据来源**
- [src/api.ts:3-10](file://src/api.ts#L3-L10)
- [src/api.ts:12-30](file://src/api.ts#L12-L30)
- [src/api.ts:31-47](file://src/api.ts#L31-L47)
- [src/api.ts:50-65](file://src/api.ts#L50-L65)
- [src/api.ts:103-126](file://src/api.ts#L103-L126)
- [src/api.ts:163-167](file://src/api.ts#L163-L167)

#### 资源发现类型

| 类型 | 关键字段 | 语义与约定 |
|---|---|---|
| `SearchResult` | `source`、`id`、`name`、`description`、`downloads`、`url` | 搜索结果条目，`precise?` 表示精确匹配提示 |
| `DiscoverItem` | `slug`、`categories`、`game_versions`、`loaders`、`kind` | MCIM 中文索引项目的基础元数据 |
| `DiscoverPage` | `items`、`total`、`offset`、`limit`、`source` | 分页响应；`note?` 携带后端备注 |
| `DependencyInfo` | `project_id`、`slug`、`title`、`description` | Modrinth 依赖项目摘要 |

**本节数据来源**
- [src/api.ts:12-19](file://src/api.ts#L12-L19)
- [src/api.ts:67-85](file://src/api.ts#L67-L85)
- [src/api.ts:90-98](file://src/api.ts#L90-L98)

#### 更新类型

| 类型 | 关键字段 | 语义与约定 |
|---|---|---|
| `UpdateCheck` | `current`、`latest`、`update_available`、`release_url`、`notes`、`assets` | 是否可用更新以及对应发布资产 |
| `UpdateAsset` | `name`、`url`、`size`、`sha256?` | 单个下载资产 |
| `UpdateDownload` | `path`、`sha256`、`size` | 下载完成后的本地路径与校验信息 |
| `UpdateProgress` | `filename`、`downloaded`、`total` | 下载进度结构，供进度条渲染 |

**本节数据来源**
- [src/api.ts:86-98](file://src/api.ts#L86-L98)

#### 认证与账户类型

| 类型 | 关键字段 | 语义与约定 |
|---|---|---|
| `DeviceCode` | `device_code`、`user_code`、`verification_uri`、`expires_in`、`interval` | 微软设备码登录初始响应 |
| `PollResult` | `status`、`message`、`terminal` | 轮询结果；`account?` 最终返回账户视图 |
| `YggdrasilProfile` | `id`、`name` | Yggdrasil 返回的可选角色 |
| `YggdrasilLogin` | `profiles`、`pending_id?`、`account?` | 登录结果可能先挂起再选择角色 |
| `LittleSkinOauthDevice` | `device_code`、`user_code`、`verification_uri`、`expires_in`、`interval` | 小皮 OAuth 设备码初始值 |

**本节数据来源**
- [src/api.ts:128-135](file://src/api.ts#L128-L135)
- [src/api.ts:136-150](file://src/api.ts#L136-L150)
- [src/api.ts:151-166](file://src/api.ts#L151-L166)

#### 内容与配置类型

| 类型 | 关键字段 | 语义与约定 |
|---|---|---|
| `ContentSummary` | `mod_count`、`shader_count`、`resourcepack_count`、`save_count` | 内容分类统计 |
| `ContentItem` | `name`、`is_dir`、`size`、`modified`、`enabled?` | 内容列表中的一项，可能是目录 |
| `ServerEntry` | `name`、`ip`、`hidden`、`icon_data_url?` | 服务器列表项，图标可为数据 URL |
| `ServerInput` | `name`、`ip`、`hidden`、`icon_base64?` | 设置服务器时使用的输入结构 |
| `ConfigEntry` | `path`、`size`、`modified` | 配置项文件列表 |
| `ConfigFile` | `path`、`content` | 文本配置文件的内容 |

**本节数据来源**
- [src/api.ts:169-180](file://src/api.ts#L169-L180)
- [src/api.ts:181-198](file://src/api.ts#L181-L198)
- [src/api.ts:200-205](file://src/api.ts#L200-L205)

#### 音乐与歌单类型

| 类型 | 关键字段 | 语义与约定 |
|---|---|---|
| `MusicTrack` | `file`、`name`、`size` | 本地音乐文件描述 |
| `MusicChunk` | `data`、`offset`、`total` | 音频分块读取结果 |
| `LyricsResult` | `lrc`、`source`、`synced` | 歌词内容、来源与是否带时间戳 |
| `PlaylistTrack` | `name`、`artist`、`duration_sec`、`id` | 歌单条目；旧收藏可能没有平台曲目 id |
| `RemotePlaylist` | `platform`、`name`、`cover`、`tracks` | 在线歌单原始数据 |
| `SavedPlaylist` | `id`、`platform`、`source_url`、`created_at`、`tracks` | 持久化后保留的在线歌单 |

**本节数据来源**
- [src/api.ts:213-232](file://src/api.ts#L213-L232)

### 认证类命令

认证链路的三种形态分别对应设备码登录、Yggdrasil 登录与离线账户。

#### 设备码登录

```mermaid
sequenceDiagram
  participant UI as "前端界面"
  participant API as "api"
  participant Backend as "Rust 后端"

  UI->>API: msStartLogin()
  API->>Backend: ms_start_login
  Backend-->>API: DeviceCode
  API-->>UI: device_code、user_code、verification_uri、expires_in

  loop 每 interval 秒轮询
    UI->>API: msPollLogin(deviceCode)
    API->>Backend: ms_poll_login
    alt 尚未完成
      Backend-->>API: PollResult.status 非终止态
    else 已完成
      Backend-->>API: PollResult.account
    end
  end
```

**图表数据来源**
- [src/api.ts:457-460](file://src/api.ts#L457-L460)
- [src/api.ts:128-144](file://src/api.ts#L128-L144)

典型调用流程是：先获取 `DeviceCode`，再把 `user_code` 显示给用户，随后按 `interval` 循环调用 `msPollLogin`，直到 `terminal` 为真；若响应包含 `account`，即可写入活动账户。

#### 小皮 Yggdrasil 登录

`yggdrasilLogin(server, username, password)` 返回 `YggdrasilLogin`，可能同时返回多个 `profiles`。前端可让用户选择一个角色后再调用 `yggdrasilSelect(pendingId, profileId)`，把 `pending_id` 与选择的 `profile.id` 提交给后端。

`ClientIdCheck` 用于判断提供的 Microsoft Client ID 是否有效。

#### 小皮 OAuth 设备码登录

`littleskinOauthStart()` 返回 `LittleSkinOauthDevice`，与 `DeviceCode` 结构相近但缺少 `message` 字段。后续通过 `littleskinOauthPoll(deviceCode)` 轮询，返回 `LittleSkinOauthPoll`。

#### 离线账户

`accounts()` 返回现有账户列表；`addOfflineAccount(name)` 添加离线账户，`setActiveAccount(id)` 设置为活动账户，`removeAccount(id)` 删除账户。

| 函数名 | 参数 | 返回值 |
|---|---|---|
| `msStartLogin` | 无 | `Promise<DeviceCode>` |
| `msPollLogin` | `deviceCode: string` | `Promise<PollResult>` |
| `msCheckClientId` | `clientId: string` | `Promise<ClientIdCheck>` |
| `yggdrasilLogin` | `server`、`username`、`password` | `Promise<YggdrasilLogin>` |
| `yggdrasilSelect` | `pendingId`、`profileId` | `Promise<AccountView>` |
| `littleskinOauthStart` | 无 | `Promise<LittleSkinOauthDevice>` |
| `littleskinOauthPoll` | `deviceCode: string` | `Promise<LittleSkinOauthPoll>` |
| `accounts` | 无 | `Promise<AccountView[]>` |
| `addOfflineAccount` | `name: string` | `Promise<AccountView>` |
| `setActiveAccount` | `id: string` | `Promise<void>` |
| `removeAccount` | `id: string` | `Promise<void>` |

**本节数据来源**
- [src/api.ts:457-475](file://src/api.ts#L457-L475)
- [src/api.ts:128-150](file://src/api.ts#L128-L150)

### 实例类命令

实例是 Aurora Launcher 的核心运行单元。其创建需要先知道 Minecraft 版本和加载器版本。

```mermaid
flowchart TD
  start["开始创建实例"]
  readVersions["读取 Minecraft 版本清单"]
  readLoaders["列出可用加载器"]
  choose["选择版本号与加载器"]
  create["createInstance 创建实例"]
  result["得到 Instance 对象"]

  start --> readVersions
  start --> readLoaders
  readVersions --> choose
  readLoaders --> choose
  choose --> create
  create --> result
```

**图表数据来源**
- [src/api.ts:425-434](file://src/api.ts#L425-L434)
- [src/api.ts:420-424](file://src/api.ts#L420-L424)

| 函数名 | 参数 | 返回值 |
|---|---|---|
| `instances` | 无 | `Promise<Instance[]>` |
| `loaders` | 无 | `Promise<LoaderInfo[]>` |
| `versions` | 无 | `Promise<VersionManifest>` |
| `createInstance` | `{ name, minecraftVersion, loader, loaderVersion? }` | `Promise<Instance>` |
| `updateInstance` | `{ id, name?, loaderVersion?, javaPath?, memoryMb? }` | `Promise<Instance>` |
| `openInstance` | `id: string` | `Promise<void>` |
| `deleteInstance` | `id: string` | `Promise<void>` |
| `launchInstance` | `instanceId: string` | `Promise<string>` |
| `killInstance` | `instanceId: string` | `Promise<void>` |
| `launchStatus` | `instanceId: string` | `Promise<string>` |
| `instanceLog` | `instanceId: string` | `Promise<string[]>` |

`importPack`、`importWorld`、`exportPack` 则围绕打包导入与导出；`pickPackFile`、`pickWorldFile`、`pickExportFile` 调用系统文件选择器返回可选路径。

**本节数据来源**
- [src/api.ts:420-472](file://src/api.ts#L420-L472)

### 资源发现类命令

这一层分为三部分：通用搜索、CurseForge、MCIM 中文索引。

#### Modrinth 搜索

`modrinth(query, projectType?, gameVersion?)` 返回搜索结果数组。若需要某项目的多个版本，再调用 `modrinthVersions(projectId, gameVersion?, loader?)`，返回 `ResourceVersion[]`。若已拿到资源文件，可通过 `installModrinthFile(payload)` 或 `downloadModrinthFile(payload)` 操作实例。

#### CurseForge 搜索

`curseforge(query, gameVersion?, classId?)` 根据搜索词、游戏版本与分类返回 `SearchResult[]`。再通过 `curseforgeFiles(modId, gameVersion?, modLoaderType?)` 拿到 `CurseForgeFile[]`，并使用 `installCurseForgeFile` 或 `downloadCurseForgeFile` 安装。

`setCurseForgeKey(key)` 与 `clearCurseForgeKey()` 控制 CurseForge 密钥，`AppInfo.curseforge_configured` 可用于前端决定是否要求用户填写密钥。

#### MCIM 中文索引反查

`discover({ kind, source?, query?, gameVersion?, loader?, sort?, offset?, limit? })` 返回 `DiscoverPage`。当 `source` 为空或未指定时，可作为通用中文检索入口；传入具体 `kind` 后可限定搜索结果类别。

| 函数名 | 参数 | 返回值 |
|---|---|---|
| `modrinth` | `query`、`projectType?`、`gameVersion?` | `Promise<SearchResult[]>` |
| `curseforge` | `query`、`gameVersion?`、`classId?` | `Promise<SearchResult[]>` |
| `curseforgeFiles` | `modId`、`gameVersion?`、`modLoaderType?` | `Promise<CurseForgeFile[]>` |
| `discover` | `{ kind?, source?, query?, gameVersion?, loader?, sort?, offset?, limit? }` | `Promise<DiscoverPage>` |
| `modrinthVersions` | `projectId`、`gameVersion?`、`loader?` | `Promise<ResourceVersion[]>` |
| `modrinthDependencySummaries` | `ids: string[]` | `Promise<DependencyInfo[]>` |

**本节数据来源**
- [src/api.ts:403-440](file://src/api.ts#L403-L440)

### 音乐类命令

音乐功能包含本地扫描、分块读取、歌词解析与歌单管理。

```mermaid
sequenceDiagram
  participant UI as "前端音乐界面"
  participant API as "api"
  participant Backend as "Rust 后端"

  UI->>API: musicList()
  API-->>UI: MusicTrack[]

  UI->>API: musicRead(file, offset)
  API-->>UI: MusicChunk{ data, offset, total }

  UI->>API: musicLyrics(file, duration)
  API-->>UI: LyricsResult{ lrc, source, synced }

  UI->>API: playlistFetch(url)
  API-->>UI: RemotePlaylist
  UI->>API: playlistSave(playlist, sourceUrl)
  API-->>UI: SavedPlaylist
```

**图表数据来源**
- [src/api.ts:487-497](file://src/api.ts#L487-L497)
- [src/api.ts:213-232](file://src/api.ts#L213-L232)

| 函数名 | 参数 | 返回值 |
|---|---|---|
| `pickMusicFiles` | 无 | `Promise<string[]>` |
| `musicImport` | `paths: string[]` | `Promise<MusicTrack[]>` |
| `musicList` | 无 | `Promise<MusicTrack[]>` |
| `musicRead` | `file: string`、`offset: number` | `Promise<MusicChunk>` |
| `musicDelete` | `file: string` | `Promise<void>` |
| `musicClear` | 无 | `Promise<number>` |
| `musicLyrics` | `file: string`、`duration: number` | `Promise<LyricsResult>` |
| `playlistFetch` | `url: string` | `Promise<RemotePlaylist>` |
| `playlistSave` | `playlist: RemotePlaylist`、`sourceUrl: string` | `Promise<SavedPlaylist>` |
| `playlistsList` | 无 | `Promise<SavedPlaylist[]>` |
| `playlistDelete` | `id: string` | `Promise<void>` |
| `musicStreamOpen` | 平台、曲目 id、名称、艺人、时长 | `Promise<StreamMeta>` |
| `musicStreamChunk` | `streamId: string`、`offset: number` | `Promise<MusicChunk>` |
| `musicLyricsRemote` | 平台、id、标题、艺人、时长 | `Promise<LyricsResult>` |

`musicRead` 与 `musicStreamChunk` 都返回 `MusicChunk`，区别在于前者读本地文件，后者读远端流。歌词来源字段 `source` 支持内嵌、`lrclib`、网易云等多种情况，`synced` 表示是否能做滚动歌词。

**本节数据来源**
- [src/api.ts:487-505](file://src/api.ts#L487-L505)
- [src/api.ts:213-232](file://src/api.ts#L213-L232)

### 设置类命令

`AppSettings` 是当前应用级别的全局配置：代理地址、是否启用樱花壁纸、共享游戏目录、下载源、Microsoft Client ID、活动账户、窗口尺寸、界面主题、JVM 参数等。

| 函数名 | 参数 | 返回值 |
|---|---|---|
| `settings` | 无 | `Promise<AppSettings>` |
| `saveSettings` | `settings: AppSettings` | `Promise<void>` |
| `testProxy` | `proxy: string` | `Promise<ProxyTest>` |

`ProxyTest.ok`、`status`、`latency_ms`、`message` 组成代理连通性诊断结果。设置保存必须使用完整 `AppSettings` 对象，不能只传递已修改字段，因为底层写回策略取决于后端契约。

**本节数据来源**
- [src/api.ts:103-126](file://src/api.ts#L103-L126)
- [src/api.ts:421-422](file://src/api.ts#L421-L422)

### 更新类命令

`checkForUpdate()` 返回 `UpdateCheck`，`update_available` 决定是否需要展示更新入口。选中某个 `UpdateAsset` 后调用 `downloadUpdate(asset)`，得到 `UpdateDownload.path`；最后通过 `applyUpdate(path)` 触发应用级更新流程。

| 函数名 | 参数 | 返回值 |
|---|---|---|
| `checkForUpdate` | 无 | `Promise<UpdateCheck>` |
| `downloadUpdate` | `asset: UpdateAsset` | `Promise<UpdateDownload>` |
| `applyUpdate` | `path: string` | `Promise<void>` |
| `openUpdateFolder` | 无 | `Promise<void>` |

`UpdateProgress` 类型虽然已导出，但是否通过该方法或事件机制向前端推送由后端行为决定；前端应按 `filename`、`downloaded`、`total` 计算百分比。

**本节数据来源**
- [src/api.ts:86-98](file://src/api.ts#L86-L98)
- [src/api.ts:411-418](file://src/api.ts#L411-L418)

### 内容扫描与配置读写命令

内容扫描主要用于对实例目录中的模组、光影、资源包、存档、截图与服务端数据进行统计和勾选。

| 函数名 | 参数 | 返回值 |
|---|---|---|
| `contentSummary` | `instanceId: string` | `Promise<ContentSummary>` |
| `contentList` | `instanceId: string`、`kind: ContentKind` | `Promise<ContentItem[]>` |
| `contentDelete` | `instanceId`、`kind`、`name` | `Promise<void>` |
| `contentOpenFolder` | `instanceId`、`kind` | `Promise<void>` |
| `contentUpload` | `instanceId`、`kind`、`source` | `Promise<string>` |
| `pickContentFile` | `kind: ContentKind` | `Promise<string \| null>` |
| `modToggle` | `instanceId`、`name`、`enable: boolean` | `Promise<void>` |
| `modToggleMany` | `instanceId`、`names: string[]`、`enable: boolean` | `Promise<number>` |
| `modMetadata` | `instanceId: string` | `Promise<Record<string, ModMeta>>` |
| `imagePreview` | `instanceId`、`kind`、`name` | `Promise<string>` |
| `exportWorld` | `instanceId`、`name`、`path` | `Promise<string>` |
| `pickSaveExport` | `defaultName: string` | `Promise<string \| null>` |
| `saveOpen` | `instanceId`、`name: string` | `Promise<void>` |

配置文件相关接口则面向实例运行目录中的普通文本配置与服务器列表：

| 函数名 | 参数 | 返回值 |
|---|---|---|
| `configList` | `instanceId: string` | `Promise<ConfigEntry[]>` |
| `configRead` | `instanceId`、`path` | `Promise<ConfigFile>` |
| `configWrite` | `instanceId`、`path`、`content: string` | `Promise<void>` |
| `serverList` | `instanceId: string` | `Promise<ServerEntry[]>` |
| `serverSet` | `instanceId: string`、`servers: ServerInput[]` | `Promise<void>` |

**本节数据来源**
- [src/api.ts:169-205](file://src/api.ts#L169-L205)
- [src/api.ts:476-506](file://src/api.ts#L476-L506)

### 多玩家与变更信息

| 函数名 | 参数 | 返回值 |
|---|---|---|
| `mpHost` | 无 | `Promise<MpStatus>` |
| `mpJoin` | `code: string` | `Promise<MpStatus>` |
| `mpStop` | 无 | `Promise<MpStatus>` |
| `mpStatus` | 无 | `Promise<MpStatus>` |
| `changelog` | 无 | `Promise<Changelog>` |
| `info` | 无 | `Promise<AppInfo>` |

`MpStatus` 描述当前多玩家房间的运行状态、角色、网络名称、房间码、虚拟 IP 与在线连接数。`ChangelogEntry` 的 `current`、`history` 标志区分当前版本与历史条目。

**本节数据来源**
- [src/api.ts:151-165](file://src/api.ts#L151-L165)
- [src/api.ts:234-242](file://src/api.ts#L234-L242)
- [src/api.ts:411-413](file://src/api.ts#L411-L413)

## 依赖关系分析

`src/api.ts` 的外部依赖极少，这降低了维护成本，但也意味着它是整个前端与后端之间的强耦合边界。

```mermaid
graph LR
  api_module["src/api.ts"]
  tauri_core["@tauri-apps/api/core::invoke"]
  consumer["前端业务模块"]

  consumer --> api_module
  api_module --> tauri_core
```

**图表数据来源**
- [src/api.ts:1-2](file://src/api.ts#L1-L2)

`api` 内部各方法之间没有互相引用，它们都直接调用 `invoke`。这意味着：

- 每个方法都是独立、可单独测试的最小接口。
- 新增后端 Command 只需要在此文件中新增一个属性。
- 类型约束集中在顶部类型定义中，业务代码不需要了解 JSON 拼装细节。

潜在风险是：如果后端 Command 名称变更，前端不会自动感知，只能靠测试或运行时错误发现问题。

**本节数据来源**
- [src/api.ts:1-2](file://src/api.ts#L1-L2)
- [src/api.ts:410-521](file://src/api.ts#L410-L521)

## 性能注意事项

以下是基于该模块设计得出的通用性能建议：

1. **合理拆分批量请求**。例如 `modrinthDependencySummaries(ids)` 接受数组，适合一次性拉取多个依赖摘要；前端应避免在循环中对同一项目反复发起相同搜索请求。
2. **分页参数要正确使用**。`discover` 的 `offset` 和 `limit` 用于分页，应在翻页时递增 `offset`，而不是每次重新从零请求。
3. **音乐分块读取要顺序消费**。`musicRead` 与 `musicStreamChunk` 返回的 `offset` 和 `total` 决定下一个分块的起点，前端缓存时应保持连续区间，避免频繁回溯导致重复请求。
4. **认证轮询要有超时保护**。设备码具有 `expires_in`，应使用比后端间隔略大的定时器，并在到期后主动中断轮询。
5. **文件选择器的返回值必须判空**。`pickPackFile`、`pickWorldFile`、`pickExportFile`、`pickFolder`、`pickJavaFile`、`pickContentFile`、`pickSaveExport` 均可能返回 `null`，调用前应做空值保护。
6. **更新下载前应先执行校验**。下载结果中的 `sha256` 应参与完整性校验，不要在路径可用时直接调用 `applyUpdate`。
7. **避免把二进制大对象放入长寿命状态**。`ConfigFile.content`、`ImagePreview` 的 base64 或图片预览结果体积较大，应尽量只在预览或编辑过程中持有。

## 故障排查指南

排查 `src/api.ts` 相关问题时，可按照“类型是否正确 → 参数是否完整 → 返回值是否为空 → 网络或后端命令是否正常”的顺序检查。

| 现象 | 可能原因 | 排查方向 |
|---|---|---|
| 返回值为 `undefined` 或解构报错 | 调用的是返回 `Promise<void>` 的方法却解构了属性 | 仅对明确返回对象的函数进行解构 |
| 文件选择器点击取消后崩溃 | 忘记判断 `null` 返回值 | 检查 `pickPackFile`、`pickWorldFile`、`pickExportFile`、`pickFolder`、`pickJavaFile`、`pickContentFile`、`pickSaveExport` 的空值分支 |
| 更新按钮无效 | `UpdateCheck.update_available` 未判断 | 读取 `current`、`latest` 后再决定是否允许下载 |
| 音乐播放卡顿 | 一次性读取过大文件 | 使用 `musicRead(file, offset)` 配合 `offset`、`total` 逐步加载 |
| 歌词无法滚动 | `LyricsResult.synced` 为假 | 即使没有 `lrc` 时间戳也应正常显示纯文本歌词 |
| 微软设备码长时间不结束 | 轮询频率高于 `interval` 或过期未重试 | 严格使用 `deviceCode`、遵循 `interval`，并在 `terminal` 为真后停止 |
| ProxyTest 为失败 | 代理格式错误或不可达 | 根据 `status`、`latency_ms`、`message` 提示用户更换代理 |
| 账号登录后没有生效 | 未调用 `setActiveAccount` | 认证完成后把 `AccountView.id` 设为活动账户 |
| 搜索结果为空 | 搜索词过长、游戏版本不匹配 | 同时传 `query`、`gameVersion`、`projectType` 或 `classId` |
| 更新无法应用 | 传入的 `path` 不是 `downloadUpdate` 的结果 | `applyUpdate` 参数必须来自 `UpdateDownload.path` |

此外，除 `Pick` 开头的方法会打开系统对话框外，其他方法基本属于无交互的同步或异步命令。任何涉及用户目录、游戏目录或外部网络调用的行为都应被限制在 `api` 层内，这样便于在 Rust 侧统一处理权限、代理、证书与错误消息。

**本节数据来源**
- [src/api.ts:86-98](file://src/api.ts#L86-L98)
- [src/api.ts:128-150](file://src/api.ts#L128-L150)
- [src/api.ts:213-232](file://src/api.ts#L213-L232)
- [src/api.ts:410-505](file://src/api.ts#L410-L505)

## 结论

`src/api.ts` 用很薄的一层 TypeScript 实现了类型安全、职责清晰的 Tauri 客户端封装。它把全部跨进程调用收敛到 `api` 对象，把全部数据结构收敛到同名类型导出，使前端开发者可以专注于界面和用户体验，而不必理解文件路径、网络协议或 Rust Command 的具体实现。

开发时建议遵循两条原则：

1. **始终通过 `api` 对象调用命令**，不要绕过该层直接读写本地文件或后端服务。
2. **始终使用对应的 TypeScript 类型构造参数对象**，让编译期检查提前暴露字段缺失或类型错误。

若未来需要增加新的后端能力，新增步骤应为：先在顶部补充类型定义，再在 `api` 对象中添加函数，最后在前端业务中调用。这样可以最大限度减少跨模块不一致造成的运行时问题。