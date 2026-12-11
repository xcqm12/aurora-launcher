# Tauri IPC 数据流与安全边界

<cite>
**本文引用的文件**   
- [src/App.tsx](file://src/App.tsx)
- [src/api.ts](file://src/api.ts)
- [src-tauri/src/lib.rs](file://src-tauri/src/lib.rs)
- [src-tauri/capabilities/default.json](file://src-tauri/capabilities/default.json)
- [src-tauri/tauri.conf.json](file://src-tauri/tauri.conf.json)
- [src-tauri/src/auth.rs](file://src-tauri/src/auth.rs)
- [src-tauri/src/ai.rs](file://src-tauri/src/ai.rs)
- [src-tauri/src/multiplayer.rs](file://src-tauri/src/multiplayer.rs)
- [src-tauri/src/yggdrasil.rs](file://src-tauri/src/yggdrasil.rs)
- [src-tauri/src/update.rs](file://src-tauri/src/update.rs)
- [src-tauri/src/music.rs](file://src-tauri/src/music.rs)
</cite>

## 目录

1. [端到端 IPC 数据流](#端到端-ipc-数据流)
2. [命令族与载荷字段来源](#命令族与载荷字段来源)
3. [典型事件语义](#典型事件语义)
4. [安全边界设计](#安全边界设计)
5. [窗口与界面配置的数据通道](#窗口与界面配置的数据通道)
6. [常见问题排查](#常见问题排查)
7. [结论](#结论)

## 端到端 IPC 数据流

Aurora Launcher 的前端与后端通过 Tauri 的 `@tauri-apps/api` 完成调用，整个链路可分为前端 UI、JS 层封装、Tauri 命令分发、领域模块和持久化三个阶段。UI State 变化发生在 React 组件中；状态变更触发 API 方法调用；JS 层将参数序列化后交给 Tauri 核心；Rust 侧命令函数解析参数、校验输入并委托给具体功能模块；最终结果通过返回值或事件返回前端。

```mermaid
flowchart TD
    A["React 组件<br/>src/App.tsx"] --> B["api.ts<br/>invoke 调用"]
    B --> C["@tauri-apps/core invoke"]
    C --> D["src-tauri/src/lib.rs<br/>命令分发"]
    D --> E["领域模块<br/>auth / ai / launch / music<br/>multiplayer / update / content"]
    E --> F["文件系统与外部服务<br/>settings.json / accounts.json / 网络接口"]
    E --> G["Event 通道<br/>resource-progress / launch_progress"]
    G --> C
    D --> H["响应或错误"]
    H --> B
    B --> A
```

**图来源**   
- [src/App.tsx:1-90](file://src/App.tsx#L1-L90)
- [src/api.ts:1-15](file://src/api.ts#L1-L15)
- [src-tauri/src/lib.rs:620-860](file://src-tauri/src/lib.rs#L620-L860)

前端使用 `@tauri-apps/api/event` 订阅后端事件，并使用通用 `invoke<T>(name, payload)` 发起 RPC。[src/App.tsx](file://src/App.tsx) 从 [src/api.ts](file://src/api.ts) 导入完整类型和统一 `api` 对象，因此 UI 中的实例列表、账户管理、启动流程、资源发现、AI 设置和音乐播放都通过同一个 JS 入口进入 Rust 进程。

Rust 端的命令集中在 [src-tauri/src/lib.rs](file://src-tauri/src/lib.rs)。每个 `#[tauri::command]` 函数对应一个 IPC 名称，例如 `list_instances`、`create_instance`、`launch_instance`、`get_settings`、`save_settings`、`search_modrinth`、`search_curseforge`、`music_read`、`mp_host`、`ai_get_settings` 等。命令参数采用解构结构或命名参数形式接收，返回值使用 `Result<T, String>`：成功时向前端返回 `T`，失败时将错误字符串序列化为 `error`。

领域逻辑按职责拆分到同名子模块：认证在 `auth.rs`，AI 在 `ai.rs`，多玩联机在 `multiplayer.rs`，更新在 `update.rs`，版本清单与下载逻辑贯穿 `lib.rs`，内容扫描与配置读写在 `content.rs`，资源包与打包逻辑在 `packs.rs`，加载器元数据在 `loaders.rs`，Yggdrasil 协议在 `yggdrasil.rs`，音乐在 `music.rs`。这种组织方式使命令函数本身只负责入参校验和调度，而真正的业务逻辑由对应模块承担。

跨进程调用存在明确的类型边界。前端使用 TypeScript 类型描述请求与响应，Rust 使用 `Serialize` / `Deserialize` 结构体描述持久化与 IPC 结构。两者不是共享库，而是通过 JSON 序列化进行约束。任何新增字段应同时出现在 JS `type` 和 Rust `struct` 上，否则可能发生字段丢失或反序列化失败。

**章节来源**   
- [src/App.tsx:1-90](file://src/App.tsx#L1-L90)
- [src/api.ts:1-25](file://src/api.ts#L1-L25)
- [src-tauri/src/lib.rs:620-860](file://src-tauri/src/lib.rs#L620-L860)

## 命令族与载荷字段来源

### 认证类命令

| 命令 | 前端调用 | Rust 定义 | 主要输入字段 | 主要输出字段 |
|---|---|---|---|---|
| 微软设备码登录 | `msStartLogin` | `ms_start_login` | 无 | `device_code`、`user_code`、`verification_uri`、`expires_in`、`interval` |
| 轮询登录结果 | `msPollLogin` | `ms_poll_login` | `device_code` | `status`、`account`、`message`、`terminal`、`hint` |
| Yggdrasil 登录 | `yggdrasilLogin` | `yggdrasil_login` | `server`、`username`、`password` | `account`、`pending_id`、`profiles` |
| Yggdrasil 选择档案 | `yggdrasilSelect` | `yggdrasil_select` | `pending_id`、`profile_id` | `AccountView` |
| LittleSkin 设备码 | `littleskinOauthStart` | `littleskin_oauth_start` | 无 | `DeviceCode` 结构 |
| LittleSkin 轮询 | `littleskinOauthPoll` | `littleskin_oauth_poll` | `device_code` | `LittleSkinOauthPoll` |
| 保存账户 | `save_account` | 属于账户生命周期命令家族，由 `add_offline_account`、`set_active_account`、`remove_account` 等共同管理账户索引 | 账户 ID 或账户名 | `AccountView` |
| Client ID 校验 | `msCheckClientId` | `ms_check_client_id` | `clientId` | `ok`、`message` |

微软设备码流程是一个异步双阶段协议。第一次调用获取设备码和用户验证链接；前端展示 `user_code` 后不断轮询 `ms_poll_login`。服务端在每次轮询中判断是否已完成授权。`terminal=true` 表示不可恢复状态，例如令牌过期、用户取消授权或客户端配置无效。错误信息包含常见 Azure ADSTS 错误码的中文提示，便于定位应用审核、公共客户端流或缺少权限等问题。

Yggdrasil 登录用于兼容第三方身份服务器，输入包含服务器地址、用户名和密码。成功后返回可选择的 Minecraft 档案集合，再调用选择命令写入当前账户。

Microsoft 客户端 ID 并非严格意义上的密钥，但会参与 Microsoft OAuth 请求，因此仍作为应用配置项管理。读取顺序为：已保存设置的 `ms_client_id` → 环境变量 `AURORA_MS_CLIENT_ID` → 编译期注入值 → 内置默认值。

敏感凭证不落明文是认证层的底线。刷新令牌、访问令牌和凭据相关状态保存在账户文件中；Windows 上使用 DPAPI 保护落盘字节。解密操作只在需要实际账号身份的内部流程中执行，不暴露给浏览器上下文。

```mermaid
sequenceDiagram
    participant UI as "React 组件"
    participant Api as "api.ts"
    participant Command as "lib.rs 命令"
    participant Auth as "auth.rs"
    participant MS as "Microsoft 服务端"

    UI->>Api: "msStartLogin()"
    Api->>Command: 'invoke("ms_start_login")'
    Command->>Auth: "start_login()"
    Auth->>MS: "请求设备码"
    MS-->>Auth: "device_code 与 user_code"
    Auth-->>Command: "DeviceCode"
    Command-->>Api: "DeviceCode"
    Api-->>UI: "显示 user_code 和验证链接"
    loop "轮询直到 terminal"
        UI->>Api: "msPollLogin(deviceCode)"
        Api->>Command: 'invoke("ms_poll_login")'
        Command->>Auth: "poll_login(deviceCode)"
        Auth->>MS: "查询授权状态"
        MS-->>Auth: "pending / success / error"
        Auth-->>Command: "PollResult"
        Command-->>Api: "PollResult"
        Api-->>UI: "显示 status 和 message"
    end
```

**图来源**   
- [src/api.ts:450-521](file://src/api.ts#L450-L521)
- [src-tauri/src/lib.rs:3911-3929](file://src-tauri/src/lib.rs#L3911-L3929)
- [src-tauri/src/auth.rs:360-420](file://src-tauri/src/auth.rs#L360-L420)
- [src-tauri/src/auth.rs:780-920](file://src-tauri/src/auth.rs#L780-L920)

**章节来源**   
- [src/api.ts:440-521](file://src/api.ts#L440-L521)
- [src-tauri/src/lib.rs:3891-4021](file://src-tauri/src/lib.rs#L3891-L4021)
- [src-tauri/src/auth.rs:1-120](file://src-tauri/src/auth.rs#L1-L120)
- [src-tauri/src/auth.rs:360-420](file://src-tauri/src/auth.rs#L360-L420)
- [src-tauri/src/auth.rs:780-920](file://src-tauri/src/auth.rs#L780-L920)

### 实例与启动类命令

| 命令 | 前端调用 | Rust 定义 | 作用 |
|---|---|---|---|
| 列出实例 | `instances` | `list_instances` | 返回本地实例索引 |
| 创建实例 | `createInstance` | `create_instance` | 校验名称、Minecraft 版本与加载器类型，生成实例目录与索引 |
| 更新实例 | `updateInstance` | `update_instance` | 修改名称、Java 路径、内存等实例元数据 |
| 删除实例 | `deleteInstance` | `delete_instance` | 从索引移除并清理磁盘目录 |
| 安装加载器 | `installLoader` | `install_loader` | 调用 `loaders::install` |
| 启动实例 | `launchInstance` | `launch_instance` | 组装启动上下文并派生进程 |
| 停止实例 | `killInstance` | `kill_instance` | 终止运行中的实例进程 |
| 查看启动状态 | `launchStatus` | `get_launch_status` | 返回实例运行状态 |
| 查看实例日志 | `instanceLog` | `get_instance_log` | 返回日志行数组 |

`create_instance` 对 `loader` 做了白名单校验，仅允许 `vanilla`、`fabric`、`legacyfabric`、`forge`、`neoforge`、`optifine`、`cleanroom`、`labymod`、`liteloader`。如果传入不受支持的类型，直接返回错误而不是继续落盘。

实例存储位置由 `instances_dir` 决定。为空时使用数据目录下的 `instances` 子目录；非空时使用用户指定目录。目录创建失败会返回带实际路径的错误消息，便于区分「没有权限」和「路径无效」。

`update_instance` 将内存上限钳制在 512 MiB 到 32768 MiB 之间，避免极小值导致 Java 立即崩溃，也防止超大值影响系统稳定性。

`launch_instance` 是长链路命令。它先根据实例 ID 找到实例，获取活跃账户，准备资产根、库根和资源根，然后委托给 `launch` 模块做参数准备，最后派生子进程并返回 PID。进度信息通过 `launch_progress` 等事件推送，而不应完全依赖命令返回值。

**章节来源**   
- [src/api.ts:380-440](file://src/api.ts#L380-L440)
- [src-tauri/src/lib.rs:754-832](file://src-tauri/src/lib.rs#L754-L832)
- [src-tauri/src/lib.rs:3653-3775](file://src-tauri/src/lib.rs#L3653-L3775)
- [src-tauri/src/lib.rs:3806-3817](file://src-tauri/src/lib.rs#L3806-L3817)

### 资源发现类命令

| 命令 | 前端调用 | Rust 定义 | 主要输入 | 主要输出 |
|---|---|---|---|---|
| Modrinth 搜索 | `modrinth` | `search_modrinth` | `query`、`projectType`、`gameVersion` | `SearchResult[]` |
| CurseForge 搜索 | `curseforge` | `search_curseforge` | `query`、`gameVersion`、`classId` | `SearchResult[]` |
| 解析模组名 | `resolve_mod_name` | 对应精准反查与 Modrinth 项目摘要能力 | `id` 或项目名称 | `DiscoverItem` 相关字段 |
| 发现资源总入口 | `discover` | `discover_resources` | `kind`、`source`、`query`、`gameVersion`、`loader`、`sort`、`offset`、`limit` | `DiscoverPage` |
| CurseForge 文件列表 | `curseforgeFiles` | `curseforge_files` | `modId`、`gameVersion`、`modLoaderType` | `CurseForgeFile[]` |
| Modrinth 版本列表 | `modrinthVersions` | `modrinth_versions` | `projectId`、`gameVersion`、`loader` | `ResourceVersion[]` |
| Modrinth 依赖摘要 | `modrinthDependencySummaries` | `modrinth_dependency_summaries` | `ids` | `DependencyInfo[]` |
| 导入内容 | `importPack` / `importWorld` | `import_instance_pack` / `import_instance_world` | `instanceId`、`path` | `ImportResult` / 目标路径 |

Modrinth 搜索优先走自建镜像，英文查询走 `mc.qlm.org.cn/modrinth/v2`，中文查询还加入 MCIM 翻译索引。官方 API 作为兜底。这样做的目的是缓解国内直连不稳定以及社区中文检索质量差的问题。

CurseForge 搜索有三个候选终点：用户自定义代理、免 Key 的自建代理、官方 API。只有官方 API 才需要发送 `x-api-key` 头。若所有候选失败，则合并最后一次错误返回。

发现结果是分层的普通聚合。`discover_resources` 把 Modrinth、CurseForge、Modrinth 精准命中和 MC百科英文名反查结果合并为一个 `DiscoverPage`。该结果有两级缓存：同一搜索条件的页面结果保留 60 秒；同名项目的精准命中保留 10 分钟。缓存容量满时丢弃最旧的半表。

搜索响应还存在垃圾结果防护机制。CurseForge 返回全量热门列表时，如果没有条目名称或摘要包含查询词，会被判定为无效结果并继续尝试其他候选。这一点对于避免 JEI、GeckoLib 等全站高热度条目淹没真实搜索结果至关重要。

```mermaid
flowchart TD
    Start["前端 discover/query"] --> Validate{"输入有效？"}
    Validate -->|否| Error["返回参数错误"]
    Validate -->|是| CacheHit{"缓存命中？"}
    CacheHit -->|是| ReturnCache["返回缓存 DiscoverPage"]
    CacheHit -->|否| SearchSource{"资源来源"}
    SearchSource --> Modrinth["search_modrinth"]
    SearchSource --> CurseForge["search_curseforge"]
    SearchSource --> Resolve["resolve/modrinth 精准反查"]
    Modrinth --> Merge["合并 DiscoverItem"]
    CurseForge --> Merge
    Resolve --> Merge
    Merge --> Page["构造 DiscoverPage"]
    Page --> Store["写入 60 秒缓存"]
    Store --> Return["返回前端"]
```

**图来源**   
- [src/api.ts:300-410](file://src/api.ts#L300-L410)
- [src-tauri/src/lib.rs:1700-2107](file://src-tauri/src/lib.rs#L1700-L2107)
- [src-tauri/src/lib.rs:2431-2551](file://src-tauri/src/lib.rs#L2431-L2551)

**章节来源**   
- [src/api.ts:290-440](file://src/api.ts#L290-L440)
- [src-tauri/src/lib.rs:1700-2107](file://src-tauri/src/lib.rs#L1700-L2107)
- [src-tauri/src/lib.rs:2300-2551](file://src-tauri/src/lib.rs#L2300-L2551)

### 音乐类命令

| 命令 | 前端调用 | Rust 定义 | 载荷特点 |
|---|---|---|---|
| 选择音乐文件 | `pickMusicFiles` | `pick_music_files` | 返回多选路径 |
| 导入音乐 | `musicImport` | `music_import` | 路径数组 → `MusicTrack[]` |
| 获取音乐列表 | `musicList` | `music_list` | `MusicTrack[]` |
| 读取音频片段 | `musicRead` | `music_read` | `file`、`offset` |
| 删除曲目 | `musicDelete` | `music_delete` | `file` |
| 清空音乐库 | `musicClear` | `music_clear` | 返回清理数量 |
| 歌词解析 | `musicLyrics` | `music_lyrics` | `file`、`duration` |
| 歌词远程解析 | `musicLyricsRemote` | `music_lyrics_remote` | 平台、标题、作者、时长 |
| 在线流打开 | `musicStreamOpen` | `music_stream_open` | 返回 `stream_id`、`mime`、`total` |
| 在线流取块 | `musicStreamChunk` | `music_stream_chunk` | 按 `stream_id` 和 `offset` 取块 |

音乐读取采用分块模式。前端不一次性读入大音频文件，而是通过 `music_read` 指定 `offset` 拉取小块，拼成 Blob 播放。远端平台的试听流则经过 Rust 内存缓存后再以 `music_stream_chunk` 分段取回。

歌词支持嵌入标签、LRCLib、网易云等多种来源，并附带 `synced` 字段表示是否含时间轴。`lyrics.rs` 负责解析，`music.rs` 负责数据模型与持久化。

**章节来源**   
- [src/api.ts:200-310](file://src/api.ts#L200-L310)
- [src-tauri/src/lib.rs:4579-4593](file://src-tauri/src/lib.rs#L4579-L4593)

### 联机类命令

| 命令 | 前端调用 | Rust 定义 | 说明 |
|---|---|---|---|
| 建立房间 | `mpHost` | `mp_host` | 在数据目录中启动 EasyTier host 会话 |
| 加入房间 | `mpJoin` | `mp_join` | 输入 room code 并加入 |
| 停止联机 | `mpStop` | `mp_stop` | 停止当前会话 |
| 查询状态 | `mpStatus` | `mp_status` | 返回 `MpStatus` |

多玩功能依赖 `MultiplayerState` 进程级状态，并通过 `tauri::State` 注册。这意味着同一进程内的多次 `mp_host` / `mp_join` / `mp_stop` 会操作同一份会话状态，而不是每次都创建新进程。`running`、`role`、`network_name`、`room_code`、`virtual_ip`、`peers_connected` 组成统一的 `MpStatus`。

主机地址固定为 `10.144.144.1`，参与者从 `.2` 开始分配，避免 IP 冲突。下载 EasyTier 程序时会限制来源主机，仅允许 GitHub 及其对象域名。

**章节来源**   
- [src/api.ts:430-460](file://src/api.ts#L430-L460)
- [src-tauri/src/lib.rs:3961-3990](file://src-tauri/src/lib.rs#L3961-L3990)
- [src-tauri/src/multiplayer.rs:33-116](file://src-tauri/src/multiplayer.rs#L33-L116)
- [src-tauri/src/multiplayer.rs:502-588](file://src-tauri/src/multiplayer.rs#L502-L588)

### AI 类命令

| 命令 | 前端调用 | Rust 定义 | 说明 |
|---|---|---|---|
| 获取 AI 设置 | `aiSettings` | `ai_get_settings` | 返回可见设置视图 |
| 保存 AI 设置 | `aiSaveSettings` | `ai_save_settings` | 保存基础 URL、模型和 AI Key |
| 测试聊天 | `aiTestChat` | `ai_test_chat` | 向配置的 AI 服务发送单条消息 |
| 安装伴生模块 | `aiInstallCompanion` | `ai_install_companion` | 将 AI companion 安装到实例 |

`AiSettingsView` 返回 `enabled`、`base_url`、`model`、`key_set`、`name`，但不返回原始 AI Key。敏感字段只能写回，不能读回。Key 的设置入口是 `AiSettingsInput.key`，持久化过程使用 DPAPI 加密存储。

`ai_get_settings` 的职责只是暴露「当前 AI 是否可用」的视图信息；真正需要访问 Key 的操作集中在 `save_settings` 与 `test_chat`。这种分离降低了误泄漏的风险。

**章节来源**   
- [src/api.ts:210-250](file://src/api.ts#L210-L250)
- [src-tauri/src/lib.rs:3932-3958](file://src-tauri/src/lib.rs#L3932-L3958)

### 更新类命令

| 命令 | 前端调用 | Rust 定义 | 说明 |
|---|---|---|---|
| 检查更新 | `checkForUpdate` | `check_for_update` | 返回 `UpdateCheck` |
| 下载安装 | `downloadUpdate` | `download_update` | 返回带 SHA-256 的目标路径 |
| 应用更新 | `applyUpdate` | `apply_update` | 由外壳或更新器替换二进制 |
| 打开更新目录 | `openUpdateFolder` | `open_update_folder` | 调用 `opener` 插件 |

更新检查使用发行版元数据获取最新版本号、更新说明和资源列表。下载时使用独立 HTTP 客户端，因为普通客户端的整体超时较短，而国际链路上较大的发布资产可能需要几十到上百秒。下载完成后要求 `sha256` 一致才认为有效。

更新进度通常由 `update_download` 和 `update_check` 事件驱动，而不是仅由 `Invoke` 返回值表达。大型文件的体积、百分比和 SHA-256 需要通过事件持续推送。

**章节来源**   
- [src/api.ts:70-160](file://src/api.ts#L70-L160)
- [src-tauri/src/lib.rs:4520-4523](file://src-tauri/src/lib.rs#L4520-L4523)

### 配置类命令

| 命令 | 前端调用 | Rust 定义 | 关键行为 |
|---|---|---|---|
| 读取应用设置 | `settings` | `get_settings` | 返回列表、窗口尺寸、主题、代理、下载源等 |
| 保存应用设置 | `saveSettings` | `save_settings` | 校验、归一化、写临时文件并重命名 |

`get_settings` 会主动清空 `ai_key` 字段。这是一个刻意的安全决策：`AppSettings` 类型虽然可以携带 AI Key，但公开接口不得回传它。前端必须改用 `ai_get_settings` 的 `key_set` 布尔位判断 Key 是否存在。

`save_settings` 对多项配置做了归一化和范围限制：

| 配置字段 | 校验规则 |
|---|---|
| `proxy` | 必须是空值、`http://` 或 `https://` 的完整 URL |
| `download_source` | 仅接受 `official`、`bmclapi`、`auto` 或 `custom:<base>` |
| `launch_pipeline` | 仅接受 `native`、`compat` |
| `jvm_gc` | 仅接受 `g1`、`zgc`、`off` |
| `window_width` | 钳制到 100 ~ 7680 |
| `window_height` | 钳制到 100 ~ 4320 |
| `ui_theme` | 仅接受 `dark`、`light`、`system`，其余回落到 `dark` |

`save_settings` 还支持数据目录迁移。当 `data_dir` 发生变化时，会把现有账户索引、实例索引、樱花主题图和元数据复制到新目录，同时保留旧文件作备份，并重新写入 `settings.json` 指针。

**章节来源**   
- [src/api.ts:160-210](file://src/api.ts#L160-L210)
- [src-tauri/src/lib.rs:2137-2221](file://src-tauri/src/lib.rs#L2137-L2221)
- [src-tauri/src/lib.rs:2221-2277](file://src-tauri/src/lib.rs#L2221-L2277)

## 典型事件语义

IPC 有两种返回路径：同步 RPC 返回值适用于短耗时查询，事件适用于长任务、后台下载和状态广播。

| 事件 | 触发者 | 主要字段 | 使用场景 |
|---|---|---|---|
| `resource-progress` | 资源下载逻辑 | `filename`、`downloaded`、`total` | 模组文件、整合包、加载器下载进度 |
| `launch_progress` | 启动管线 | 包含阶段、文件名、已下载字节与总字节 | 启动准备阶段的进度播报 |
| `update_check` | 更新检查 | 当前版本、最新版本、是否可用、说明和资源 | 检查更新弹窗 |
| `update_download` | 更新下载 | 目标路径、SHA-256、文件大小 | 更新下载完成与可用性检查 |
| `discover_results` | 发现页聚合 | `items`、`total`、`offset`、`limit`、`source` | 浏览页分页刷新 |
| `music_stream_chunk` | 音乐流 | `data`、`offset`、`total` | 远端试听流的连续读取 |

下载事件每累计 256 KiB 推一次，并在结束时再推一次完成状态。这样做避免了频繁回调造成的 JS 主线程压力，同时也保证下载完成能被可靠通知。

事件通过 `app.emit(name, payload)` 发出。由于事件只携带数据模型，不承载方法语义，前端必须用稳定的事件名称订阅。重复订阅不会自动去重，组件卸载时应解除监听，否则可能出现残留监听器重复处理进度。

```mermaid
sequenceDiagram
    participant Frontend as "前端 subscribe"
    participant Tauri as "Tauri Event"
    participant Backend as "lib.rs / 领域模块"
    participant Download as "verified_bytes_streaming"

    Frontend->>Tauri: "subscribe(resource-progress)"
    Backend->>Download: "开始下载"
    Download->>Tauri: "emit resource-progress(0, total)"
    loop "每个 256 KiB"
        Download->>Tauri: "emit resource-progress(downloaded, total)"
        Tauri-->>Frontend: "进度更新"
    end
    Download->>Tauri: "emit resource-progress(complete)"
    Tauri-->>Frontend: "收尾 UI"
```

**图来源**   
- [src-tauri/src/lib.rs:1440-1700](file://src-tauri/src/lib.rs#L1440-L1700)

**章节来源**   
- [src-tauri/src/lib.rs:1430-1700](file://src-tauri/src/lib.rs#L1430-L1700)

## 安全边界设计

### 能力白名单

Tauri 的能力层是 IPC 的第一道门禁。[src-tauri/capabilities/default.json](file://src-tauri/capabilities/default.json) 只对主窗口启用：

| 权限 | 作用 | 安全意义 |
|---|---|---|
| `core:default` | 应用基本能力，如窗口和生命周期控制 | 最小必要能力 |
| `core:event:default` | 发布与监听事件 | 仅用于前端与 Rust 的状态广播 |
| `opener:default` | 打开外部 URL 和本地路径 | 配合 URL 白名单使用 |

敏感能力默认关闭。文件系统原生写入不在能力白名单内；HTTP 也不作为前端可调能力暴露。浏览器上下文无法绕过命令层直接读取任意文件、执行 shell 或随意发起任意域请求。所有外部访问都要经过 `lib.rs` 中的命令处理器。

这一设计的后果是：即使前端脚本被注入，它也只能调用已登记的命令名称，并受命令入参校验限制。攻击面从「操作系统 API」收敛到「命令函数 + 字段校验」。

**章节来源**   
- [src-tauri/capabilities/default.json:1-7](file://src-tauri/capabilities/default.json#L1-L7)

### CSP 策略

[src-tauri/tauri.conf.json](file://src-tauri/tauri.conf.json) 的 `security.csp` 限制资源来源：默认只允许自身资源，图片允许自身、`data:` 和部分 `https:`，媒体允许自身、`blob:` 和 `data:`，样式允许自身和内联样式，脚本仅允许 `self`。

CSP 不能替代权限校验，但它阻止了从非受信域注入脚本。浏览器上下文仍能通过 Tauri SDK 调用能力范围内命令，但不能随意加载远程脚本。

注意 `script-src 'self'` 会使大多数 `<script src="...">` 拒绝执行，包括 CDN 动态资源。这有利于降低 XSS 面，但在开发时需要与 `build.devUrl` 保持一致并确保构建产物位于受信域。

**章节来源**   
- [src-tauri/tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)

### 敏感数据加密与不落明文

应用数据目录位于 `data_dir(&app)` 解析出来的目录中。默认引导位置是 `bootstrap_dir` 所在的应用数据目录，其中的 `settings.json` 携带 `data_dir` 指针，从而实现数据目录迁移。

敏感数据遵循以下原则：

| 数据类型 | 存储方式 | 使用方式 |
|---|---|---|
| Microsoft 刷新令牌 | 账户文件内加密字段 | 启动时按账户取出并解密 |
| Microsoft 访问令牌 | 账户文件内加密字段 | 启动前按需刷新 |
| CurseForge API Key | `curseforge.key` | Windows 用 DPAPI 加密 |
| AI Key | AI 设置文件 | Windows 用 DPAPI 加密 |
| 访问令牌（非离线账户） | 账户文件加密段 | `launch_account` 内部 `unprotect` |

密码和凭据不从浏览器上下文长期驻留。登录流程结束后，只保留令牌；令牌再次使用时才在 Rust 进程中解密。浏览器上下文看到的始终是不敏感的 View 类型，如 `AccountView` 只包含 `id`、`kind`、`name`、`uuid`、`active`、`server`。

`dpapi_encrypt` 和 `dpapi_decrypt` 调用 Windows 的 `CryptProtectData` 与 `CryptUnprotectData`。它们绑定到当前用户，因此不同系统用户间无法互相解密。这比裸 Base64 安全，但仍是本机级别保护。文档应避免把 DPAPI 描述为面向网络的强加密。

CruseForge Key 的读取优先级为环境变量 `CURSEFORGE_API_KEY` > 本地加密文件。未配置时明确提示“请在设置中添加你有权使用的 Key”，而不是静默失败或降级为匿名访问。

```mermaid
flowchart TD
    Save["save_settings 保存 Key"] --> Encrypt{"Windows？"}
    Encrypt -->|是| DPAPI["dpapi_encrypt"]
    Encrypt -->|否| PlaintextFallback["非 Windows 明文落盘"]
    DPAPI --> Store["curseforge.key 或 AI 配置文件"]
    Use["启动或调用需凭据的接口"] --> Read["读取加密字节"]
    Read --> Decrypt{"Windows？"}
    Decrypt -->|是| Unprotect["dpapi_decrypt"]
    Decrypt -->|否| DirectUse["直接拼接凭据"]
    Unprotect --> UseToken["放入请求头或启动参数"]
```

**图来源**   
- [src-tauri/src/lib.rs:590-720](file://src-tauri/src/lib.rs#L590-L720)
- [src-tauri/src/auth.rs:60-100](file://src-tauri/src/auth.rs#L60-L100)

**章节来源**   
- [src-tauri/src/lib.rs:380-720](file://src-tauri/src/lib.rs#L380-L720)
- [src-tauri/src/auth.rs:1-120](file://src-tauri/src/auth.rs#L1-L120)

### 外部资源与下载白名单

下载链路包含四层校验：

1. 大小上限。资源文件超过 512 MiB 直接拒绝。
2. 主机白名单。CurseForge 只允许 `*.forgecdn.net`；Modrinth 只允许 `modrinth.com` 和 `*.modrinth.com`。
3. 协议白名单。强制 HTTPS。
4. 哈希校验。Modrinth 优先 SHA-512，回退 SHA-1；CurseForge 使用返回的 sha1。

URL 不允许遍历路径。`safe_filename` 拒绝 `.`、`..` 和路径分隔符，并把非法字符转换为下划线。

代理只接受 `http://` 和 `https://`，且通过 `reqwest::Url::parse` 确保格式正确。未知 scheme 直接报错。

下载是流式重试。`download_bytes_retry` 遇到 4xx 不重试，遇到网络抖动、解码错误或 5xx 最多重试三次。错误信息按 `is_decode()`、`is_timeout()` 和普通错误分类，避免把代理断流误判为永久失败。

**章节来源**   
- [src-tauri/src/lib.rs:1430-1700](file://src-tauri/src/lib.rs#L1430-L1700)
- [src-tauri/src/lib.rs:1700-1910](file://src-tauri/src/lib.rs#L1700-L1910)

## 窗口与界面配置的数据通道

窗口行为和主题由 `AppSettings` 中的配置项控制。它们不属于能力权限，而是通过 `save_settings` / `get_settings` 进出的业务配置。

| 配置项 | 默认值 | 语义 |
|---|---:|---|
| `window_width` | 854 | 游戏窗口宽度，钳制 100 ~ 7680 |
| `window_height` | 480 | 游戏窗口高度，钳制 100 ~ 4320 |
| `window_fullscreen` | false | 是否全屏 |
| `ui_theme` | 空值即 `dark` | `dark`、`light`、`system` |

`tauri.conf.json` 中还有窗口的初始宽高、最小宽高、可调整性和默认全屏标志。这两处配置作用域不同：`tauri.conf.json` 是构建与初始化配置；`AppSettings.window_*` 和 `ui_theme` 是运行时用户偏好。

默认值的设计考虑了兼容性。旧配置文件可能缺少 `window_width`、`window_height`、`window_fullscreen`、`ui_theme` 字段，因此反序列化失败不会导致应用崩溃。`normalize_ui_theme` 对空值和未知值统一回落到 `dark`。

启动时的 `LaunchContext` 也会带上 `window_width`、`window_height`、`fullscreen` 等启动参数。也就是说，播放器窗口尺寸和主题既有 UI 层偏好，也可能由启动上下文决定。排查“全屏没生效”或“尺寸被重置”问题时，应先检查这两个数据来源的最终取值。

此外，代理开关、JVM 优化、GC 预设、`extra_jvm_args`、`extra_game_args` 都属于同一条配置通道。它们不改变 IPC 安全边界，但会影响 Java 进程行为；`native` 与 `compat` 管线差异尤其值得在问题复现时确认。

**章节来源**   
- [src-tauri/src/lib.rs:90-210](file://src-tauri/src/lib.rs#L90-L210)
- [src-tauri/src/lib.rs:2137-2277](file://src-tauri/src/lib.rs#L2137-L2277)
- [src-tauri/tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)

## 常见问题排查

### IPC 权限被拒绝

症状是前端调用返回 `error` 或 `unknown`，但命令在 Rust 侧从未打印日志。

排查顺序如下：

1. 检查命令名称是否与 `#[tauri::command]` 注册的函数名一致。`invoke("xxx", ...)` 的参数是字面串，空格或驼峰大小写不一致都不会匹配。
2. 检查 `capabilities/default.json` 是否启用了对应窗口。当前配置只对 `windows: ["main"]` 生效。
3. 检查是否需要额外能力。当前只开启 `core:default`、`core:event:default` 和 `opener:default`。如果需要弹出浏览器或打开资源管理器，应使用 `opener:default` 并确认 `tauri.conf.json.plugins.opener` 已启用。
4. 不要在浏览器控制台直接猜测底层 OS 接口。IPC 不是文件读写直连，也不是任意 shell 命令调用。

如果错误来自 CSP，表现为资源加载被阻断而非 IPC 异常。这类问题应在 DevTools 的网络与 Console 面板查看拒绝原因，而不是怀疑命令注册。

### 跨进程类型序列化失败

TS 类型与 Rust 结构体字段不一致是最常见的跨进程失败原因。典型表现包括：

- 前端传入了 Rust 结构中不存在的字段，被静默忽略。
- Rust 返回了前端 `type` 中没有声明的可空字段，导致渲染异常。
- 布尔值在前端写成字符串 `"true"`，Rust 反序列化失败。
- 数字类型前后端约定不同，例如 `u32` 与 `number`。
- 枚举值使用了未在映射表中出现的字符串。

`discover`、`search_modrinth`、`search_curseforge` 等命令使用复杂嵌套结构，更容易出现字段漂移。排查时应优先对照 Rust 侧 `struct` 和 TS 侧 `type`，确认 `option`、`array`、`string` 语义一致。

另外，命令返回值类型是 `Result<T, String>`，前端 SDK 会把 Err 包装为 rejection。不要只看 `result.data`，还要捕获 rejection 中的错误字符串。

### 事件未触发

长时间任务不使用事件时，前端只会等到命令超时或被阻塞。排查顺序：

1. 确认命令确实调用了 `app.emit("事件名", payload)`。事件名是字符串字面量，必须与前端 `listen` 完全一致。
2. 确认事件订阅的生命周期。组件卸载后若未解绑，可能产生重复处理；反之若在异步任务开始时才订阅，可能错过早期事件。
3. 确认事件是否在异步任务的正确协程上下文中发出。长时间 CPU 计算中阻塞异步上下文，会导致后续进度事件延迟。
4. 确认返回值不是期望的主要数据。`launch_instance` 返回的是进程标识或错误，进度应由 `launch_progress` 推送。
5. 对资源类事件，确认 `filename` 与 `total` 是否为预期值。某些下载失败路径只记录错误而不触发完成事件，此时前端不应把未完成事件当成 100% 完成。

### 登录后仍无法启动

若设备码认证成功但仍无法启动，重点检查三处：账户是否写入成功、激活账户是否是新建账户、刷新令牌是否失效。

`set_active_account` 会检查账户是否存在，不存在时报错；随后在 `settings.json` 中写入 `active_account`。如果新增账户但未设置激活账户，启动逻辑会回退到第一个可用账户或离线账户。

刷新令牌失败时会返回“微软登录凭据已过期，请重新进行微软登录”。这是正常的安全行为，不应被静默忽略。

### 下载或资源搜索失败

下载失败先看错误分类：

- “网络连接在传输中断开”通常是代理或 CDN 中途断开，重试可能恢复。
- “下载超时”通常是链路慢或代理配置错误。
- “文件大小校验失败”说明长度与预期不一致。
- “SHA-1/SHA-512 校验失败”说明内容损坏或被篡改。
- “地址不是受支持的……来源”说明触发了主机白名单。

搜索失败时先看候选链顺序。中文查询会尝试 MCIM 镜像和自带代理；英文查询优先自建镜像，最后才是官方 API。建议从 `testProxy` 验证代理是否能访问 GitHub，再从浏览器或命令行分别访问 Modrinth 和 CurseForge 端点定位网络问题。

### 设置保存后立即失效

`download_source` 只接受有限白名单。把未识别的值传给保存接口会被还原为 `official`，这是预期行为，不是故障。同理，`ui_theme`、`launch_pipeline`、`jvm_gc` 都有归一化规则。排查时应先看 `get_settings` 的实际返回，再看 `save_settings` 内部的校验和映射。

**章节来源**   
- [src-tauri/capabilities/default.json:1-7](file://src-tauri/capabilities/default.json#L1-L7)
- [src-tauri/src/lib.rs:2137-2277](file://src-tauri/src/lib.rs#L2137-L2277)
- [src-tauri/src/lib.rs:1430-1700](file://src-tauri/src/lib.rs#L1430-L1700)
- [src-tauri/src/auth.rs:360-420](file://src-tauri/src/auth.rs#L360-L420)

## 结论

Aurora Launcher 的 IPC 体系把浏览器上下文与操作系统能力隔离在三层之后：

1. **能力层** 只开放 `core:default`、`core:event:default`、`opener:default`，隐式关闭 `fs`、`shell`、`http` 等高风险能力。
2. **命令层** 将所有能力转化为命名的 `invoke` 接口，并对加载器类型、下载源、窗口尺寸、主题、GC 模式和代理 URL 做白名单或范围限制。
3. **数据层** 用 TypeScript 类型和 Rust 结构体共同约束前后端契约，用 DPAPI 保护令牌、CurseForge Key 和 AI Key，用 View 类型屏蔽密钥回传。

数据流向的关键特征是：短任务用 `invoke` 同步返回，长任务用 `Event` 逐步推进。`launch_progress`、`update_check`、`update_download`、`resource-progress` 和发现结果类事件构成了用户可感知的交互主线。

排查方向也应按这三层展开：先确认命令注册和事件名称是否匹配，再确认能力白名单是否覆盖实际目标，最后检查输入校验和外部白名单。大多数表面异常的根源都在字段类型不一致、事件名写错或受控外部来源未被放行，而不是 IPC 子系统本身崩溃。