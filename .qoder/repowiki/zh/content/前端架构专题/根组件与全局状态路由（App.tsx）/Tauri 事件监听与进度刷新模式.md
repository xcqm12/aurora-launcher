# Tauri 事件监听与进度刷新模式

<cite>
**本文引用的文件 **
- [App.tsx](file://src/App.tsx)
- [api.ts](file://src/api.ts)
- [main.tsx](file://src/main.tsx)
</cite>

## 目录

1. [简介](#简介)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [详细组件分析](#详细组件分析)
6. [依赖分析](#依赖分析)
7. [性能考虑](#性能考虑)
8. [故障排查](#故障排查)
9. [结论](#结论)

## 简介

本专题文档聚焦前端入口 `App.tsx` 中与 Tauri 后端交互的两条通道：

- **请求-响应模式**：通过 `@tauri-apps/api/core` 的 `invoke()` 发起一次性调用，并返回 Promise。`api.ts` 将 Rust 侧所有命名函数封装成 `api.xxx(...)` 方法。
- **事件推送模式**：通过 `@tauri-apps/api/event` 的 `listen(event_name, handler)` 订阅后端异步推送，典型场景包括资源下载、加载器安装、游戏进程日志、播放状态以及应用程序更新检查与下载进度。

文档重点说明 `listen` 的统一用法、六个关键事件的 payload 语义、防抖与多实例隔离策略、事件驱动的刷新总模型，以及从用户点击“安装”到 UI 进度条更新的完整时序和常见排错方式。

## 项目结构

Tauri 应用的前端部分以 React 为视图层，核心集中在以下三个文件：

| 文件 | 职责 |
|---|---|
| `src/main.tsx` | 创建 React DOM 根节点并挂载 `<App />`；同时引入全局样式 |
| `src/App.tsx` | 主界面与所有业务页面：资源浏览、实例管理、加载器管理、音乐、更新检查等；集中实现所有 Tauri 事件监听 |
| `src/api.ts` | 集中声明后端能力的方法类型返回值类型，并提供统一的 `api` 对象，其中只使用 `invoke()` |

```mermaid
graph TB
    Main["main.tsx<br/>启动 React 根节点"] --> App["App.tsx<br/>页面组合与 Tauri 监听"]
    App --> Api["api.ts<br/>仅封装 invoke 请求-响应 API"]
    Api --> Core["Tauri core invoke()"]
    App --> Event["Tauri event listen()"]
    Event --> Backend["Rust 后端 Emitter::emit_event"]
    Core --> Backend
    App --> UI["FilePanel / Loaders / GameLog / MusicDeck / ChangelogPage"]
```

**图表来源**
- [main.tsx:1-10](file://src/main.tsx#L1-L10)
- [App.tsx:1-140](file://src/App.tsx#L1-L140)
- [api.ts:1-60](file://src/api.ts#L1-L60)
- [api.ts:300-360](file://src/api.ts#L300-L360)

`main.tsx` 本身不直接调用 Tauri 接口，它只负责构建 React 应用树；`App.tsx` 才是 Tauri 事件体系的实际宿主。`api.ts` 与 `App.tsx` 通过共享类型（如 `UpdateProgress`、`ResourceProgressPayload`、`LoaderProgressPayload`）建立前后端契约。

**本节来源**
- [main.tsx:1-10](file://src/main.tsx#L1-L10)
- [App.tsx:1-140](file://src/App.tsx#L1-L140)
- [api.ts:1-60](file://src/api.ts#L1-L60)

## 核心组件

`App.tsx` 内部把长任务分成若干组件与 Hook，每个消费者自行订阅对应的事件：

| 消费方 | 订阅事件 | 状态字段 | 主要行为 |
|---|---|---|---|
| `FilePanel` | `resource-progress` | `progress: Record<string, ResourceProgressPayload>` | 按文件名落盘进度对象，计算百分比并渲染行内进度条 |
| `Loaders` | `loader-progress` | 由 `useLoaderProgress(active)` 返回的 `LoaderProgressPayload \| null` | 仅在启用时订阅，卸载时清理并复位 |
| 多人联网面板 | `mp-log` | `log: string[]` | 追加控制台行并保持最近 80 条 |
| `LogPanel` | `game-log`、`game-exit` | `lines: string[]`、`status` | 过滤当前实例、最多保留 1000 行、退出后附加退出码 |
| 更新检查页 | `update-progress` | `updateProgress: UpdateProgress \| null` | 合并 `filename`、`downloaded`、`total` 并更新进度条 |
| `MusicDeck`、其他消费处 | `app_info` 等 | 窗口标题或功能开关 | 在启动阶段获取应用信息与系统集成参数 |

这些消费方统一遵循一个范式：**在 `useEffect` 中注册监听，并把 `unlisten` 放在 return 中执行**。由于 `listen<T>(...)` 返回的是 Promise，代码通常用 `void unlisten.then((fn) => fn())` 等待并调用取消函数。

**本节来源**
- [App.tsx:1170-1195](file://src/App.tsx#L1170-L1195)
- [App.tsx:1540-1575](file://src/App.tsx#L1540-L1575)
- [App.tsx:1570-1600](file://src/App.tsx#L1570-L1600)
- [App.tsx:3095-3125](file://src/App.tsx#L3095-L3125)
- [App.tsx:3640-3660](file://src/App.tsx#L3640-L3660)

## 架构总览

前端采用“事件驱动刷新”作为长任务的主要反馈机制，其核心动机是：后端在下载、安装、启动、播放、流式读取等操作中可能产生大量中间状态，而每一次 `invoke()` 都只能携带单次响应。若改为轮询，会造成多余的网络往返、线程占用、UI 更新风暴以及重复校验。

```mermaid
sequenceDiagram
    participant 用户 as "用户界面"
    participant FilePanel as "FilePanel"
    participant Api as "api.ts"
    participant 核心 as "Tauri invoke()"
    participant 后端 as "Rust 后端"
    participant 事件 as "Tauri 事件总线"
    participant 监听 as "App.tsx listen()"
    participant UI as "React 状态"

    用户->>FilePanel: 点击“安装”
    FilePanel->>Api: installModrinthFile(实例, 分类, ResourceFile)
    Api->>核心: invoke("install_modrinth_file")
    核心->>后端: 分发任务
    后端->>后端: 分块下载到本地
    loop 每次写入完成
        后端->>事件: emit_event("resource-progress")
    end
    事件-->>监听: 推送 ResourceProgressPayload
    监听->>UI: setProgress([filename] = payload)
    UI-->>FilePanel: 重新渲染进度条
    后端-->>核心: download 完成后返回路径
    核心-->>Api: 返回字符串结果
    Api-->>FilePanel: 下载结束提示
```

**图表来源**
- [App.tsx:1175-1195](file://src/App.tsx#L1175-L1195)
- [App.tsx:1150-1230](file://src/App.tsx#L1150-L1230)
- [api.ts:440-470](file://src/api.ts#L440-L470)
- [api.ts:16-28](file://src/api.ts#L16-L28)

该序列展示了 `install_modrinth_file` 这一真实调用链：请求-响应用于获得最终文件路径，而 `resource-progress` 事件用于在长时间下载期间持续刷新进度。两者并非互相替代，而是分工协作。

`App.tsx` 中的事件订阅点可以概括为如下结构：

```mermaid
graph LR
    App["App.tsx"] --> Fp["FilePanel<br/>resource-progress"]
    App --> Ld["LoaderProgressLine<br/>loader-progress"]
    App --> Mp["多人网络<br/>mp-log"]
    App --> Gl["LogPanel<br/>game-log"]
    App --> Ge["LogPanel<br/>game-exit"]
    App --> Up["更新检查<br/>update-progress"]
```

**图表来源**
- [App.tsx:1170-1195](file://src/App.tsx#L1170-L1195)
- [App.tsx:1540-1560](file://src/App.tsx#L1540-L1560)
- [App.tsx:1575-1600](file://src/App.tsx#L1575-L1600)
- [App.tsx:3100-3115](file://src/App.tsx#L3100-L3115)
- [App.tsx:3647-3655](file://src/App.tsx#L3647-L3655)

## 详细组件分析

### Tauri 事件监听通用范式

`App.tsx` 多处使用相同的监听模板，可抽象为三个阶段：

1. 在 `useEffect` 中调用 `listen<T>("event_name", (event) => {...})`；
2. 在事件回调中把 `event.payload` 合并进局部状态；
3. 在 `useEffect` 的清理函数中执行 `unlisten.then((fn) => fn())`。

需要注意的细节有三点：

- `listen<T>` 是异步返回取消函数，因此需要 `.then(fn => fn())`。如果直接同步解构返回值而不 `.then`，实际并未成功注销监听。
- 对于动态可见性较强的组件，如 `useLoaderProgress`，应在 `active === false` 时直接跳过监听，并在卸载时将进度复位为 `null`，避免残留上一次安装器的进度。
- 对 `getCurrentWebview().onDragDropEvent` 这类同样返回 Promise 的监听，也应使用同一份“保存引用 + 清理函数”的模式，避免组件卸载后仍响应底层事件。

| 组件或位置 | 事件名 | Payload 类型 | 注销时机 |
|---|---|---|---|
| `FilePanel` | `resource-progress` | `ResourceProgressPayload` | `useEffect` 清理 |
| `useLoaderProgress` | `loader-progress` | `LoaderProgressPayload` | 组件卸载或不再活跃 |
| 多人网络面板 | `mp-log` | `{ line: string }` | `useEffect` 清理 |
| `LogPanel` | `game-log` | `{ instance_id: string; line: string }` | `useEffect` 清理 |
| `LogPanel` | `game-exit` | `{ instance_id: string; code?: number \| null }` | `useEffect` 清理 |
| 更新检查页 | `update-progress` | `UpdateProgress` | `useEffect` 清理 |

**本节来源**
- [App.tsx:1170-1195](file://src/App.tsx#L1170-L1195)
- [App.tsx:1540-1575](file://src/App.tsx#L1540-L1575)
- [App.tsx:2210-2255](file://src/App.tsx#L2210-L2255)
- [App.tsx:2535-2560](file://src/App.tsx#L2535-L2560)
- [App.tsx:3647-3660](file://src/App.tsx#L3647-L3660)

### 资源进度事件 `resource-progress`

#### 类型来源

`ResourceProgressPayload` 在 `api.ts` 中导出，包含：

| 字段 | 含义 |
|---|---|
| `filename` | 正在下载的本地文件名，用于在 `FilePanel` 的 `progress` 对象中标记对应行 |
| `downloaded` | 已下载的字节数 |
| `total` | 文件的总字节数；当后端尚未确认大小时可能为 `0` |

#### `FilePanel` 的状态组织

`FilePanel` 使用 `progress: Record<string, ResourceProgressPayload>`，键为文件名。这意味着同一个文件名的多次下载会相互覆盖，而不是形成多条历史记录；这正是“行级进度条”所期望的行为。

进度百分比的计算位于列表渲染逻辑中，大致为：

- 先取得当前文件对应的 `active = progress[fileName]`；
- 若 `active.total > 0`，则以 `Math.min(100, Math.round((active.downloaded / active.total) * 100))` 计算百分比；
- 否则显示空百分比，避免除以零或显示异常数值。

渲染时用 `busyKey === entry.key` 判断当前是否正在操作该行，再配合 `percent !== null` 决定是否绘制进度轨道。进度宽度通过行内样式 `width: ${percent}%` 控制。

#### 完整时序：从 `api.installModrinthFile` 到进度条

```mermaid
flowchart TD
    Start["用户点击文件行的“安装”"] --> CallInvoke["调用 api.installModrinthFile(...)"]
    CallInvoke --> InvokeCore["invoke install_modrinth_file"]
    InvokeCore --> BackendTask["后端执行 Modrinth 文件安装"]
    BackendTask --> DownloadChunk["按块下载文件"]
    DownloadChunk --> Emit{"是否收到新的下载数据？"}
    Emit -->|是| EmitEvent["发射 resource-progress 事件"]
    EmitEvent --> ListenCb["FilePanel 的 listen 回调"]
    ListenCb --> MergeState["设置 progress[filename] = payload"]
    MergeState --> CalcPercent["计算 downloaded / total"]
    CalcPercent --> RenderRow["重新渲染该行进度条"]
    RenderRow --> DownloadChunk
    Emit -->|否| BackendDone["后端完成安装并返回路径"]
    BackendDone --> ShowMessage["弹出安装完成提示"]
    ShowMessage --> End["结束"]
```

**图表来源**
- [App.tsx:1175-1195](file://src/App.tsx#L1175-L1195)
- [App.tsx:1490-1545](file://src/App.tsx#L1490-L1545)
- [api.ts:450-470](file://src/api.ts#L450-L470)
- [api.ts:222-226](file://src/api.ts#L222-L226)

**本节来源**
- [App.tsx:1150-1230](file://src/App.tsx#L1150-L1230)
- [App.tsx:1470-1545](file://src/App.tsx#L1470-L1545)
- [api.ts:214-226](file://src/api.ts#L214-L226)

### 加载器进度事件 `loader-progress`

#### 类型来源

`LoaderProgressPayload` 在 `api.ts` 中定义，比资源进度多出一个表示阶段的 `stage`：

| 字段 | 含义 |
|---|---|
| `stage` | 安装阶段描述，例如“下载安装器”“解压”“安装运行环境” |
| `filename` | 当前处理的文件名 |
| `downloaded` | 当前阶段的已下载大小 |
| `total` | 当前阶段的总大小 |

#### 活跃条件与自动清理

`useLoaderProgress(active)` 是一个轻量 Hook。当 `active === false` 时，不会创建监听；当组件卸载或不再活跃时，return 中既调用 `unlisten`，又把 `progress` 置回 `null`。这样可以避免上一款加载器的残余进度停留在新版界面中。

`LoaderProgressLine` 负责把 `stage`、百分比、已下载与总计一起渲染。其百分比计算同样限制在 `0%~100%`，并在 `total > 0` 时追加字节单位换算。

**本节来源**
- [App.tsx:1540-1575](file://src/App.tsx#L1540-L1575)
- [api.ts:208-213](file://src/api.ts#L208-L213)

### 多人控制台日志事件 `mp-log`

`mp-log` 的 payload 为 `{ line: string }`，没有 `instance_id` 字段，因此当前多人联网面板只维护单段日志缓冲区：

- 初始值通过 `api.mpStatus()` 拉取；
- 新日志行追加到数组末尾；
- 使用 `previous.slice(-80)` 截断前部，保证最多保留 80 行；
- 删除监听时释放 Tauri 侧回调。

这一组件适合作为短生命周期任务的日志示例：它的 state 结构简单，且截断策略与 `GameLog` 保持一致思路，只是阈值更保守。

**本节来源**
- [App.tsx:1570-1600](file://src/App.tsx#L1570-L1600)

### 游戏日志事件 `game-log` 与进程退出事件 `game-exit`

#### 事件契约

| 事件名 | 载荷类型来源 | 关键字段 |
|---|---|---|
| `game-log` | 事件回调类型注释 | `instance_id`、`line` |
| `game-exit` | 事件回调类型注释 | `instance_id`、`code?` |

`code` 可为 `number` 或 `null`，因此在输出退出码时必须提供后备值，示例写法使用“`code ?? "-"`”。

#### 多实例隔离

`LogPanel` 接收 `instanceId` 参数，两个事件回调开头都有短路判断：

- 若 `payload.instance_id !== instanceId`，立即 `return`；
- 只有匹配当前实例的行才进入 `lines` 或更新状态。

这一设计保证了：即使多个游戏实例同时向同一个 Tauri 进程广播日志，也不会串到其他实例的控制台中。它是 Tauri 事件“一对多广播 + 前端过滤”的典型用法。

#### 防抖与截断

`game-log` 使用：

```text
setLines(current => [...current, event.payload.line].slice(-1000))
```

其保护目标不是“节流”，而是“防止 DOM 节点数量无限增长”：

- React 会对长数组进行 diff 渲染，数千行会明显拖慢界面；
- 保留最新 1000 行能在长期运行与可阅读性之间取得平衡；
- 用户仍可手动刷新历史日志，或通过底部按钮重启/终止实例。

#### 退出态与滚动到底

`game-exit` 会把状态改为 `"exited"`，并追加 `[Aurora] 进程退出，代码 X` 一行。同时存在一个独立的 `useEffect`：每当 `lines` 变化就通过 `endRef.current?.scrollIntoView({ behavior: "smooth" })` 自动滚动到末尾。

```mermaid
flowchart TD
    Receive["收到 game-log 或 game-exit 事件"] --> Filter{"payload.instance_id 等于当前实例？"}
    Filter -->|否| Drop["丢弃，不修改 UI"]
    Filter -->|是| LogCheck{"是否为 game-exit？"}
    LogCheck -->|是| Exit["设为 exited 状态"]
    Exit --> AppendExit["追加退出码行"]
    AppendExit --> Slice["追加后截断至 1000 行"]
    LogCheck -->|否| Slice
    Slice --> Scroll["下一帧滚动到底部"]
    Scroll --> WaitNext["等待下一个事件"]
```

**图表来源**
- [App.tsx:3100-3130](file://src/App.tsx#L3100-L3130)

**本节来源**
- [App.tsx:3095-3130](file://src/App.tsx#L3095-L3130)

### 更新进度事件 `update-progress`

#### 类型来源

`UpdateProgress` 在 `api.ts` 中定义：

| 字段 | 含义 |
|---|---|
| `filename` | 当前正在下载的应用更新文件 |
| `downloaded` | 已下载字节数 |
| `total` | 文件总字节数 |

#### 进度条渲染与合并策略

更新检查页维护以下相关状态：

- `updateCheck`：`checkForUpdate` 返回的结构化检查结果；
- `updateBusy`：检查/下载过程中的禁用态；
- `updateResult`：文本提示信息；
- `updateDone`：下载完成后的下一步提示；
- `updateProgress`：当前正在显示的 `UpdateProgress`。

`downloadUpdateAsset(asset)` 的逻辑分为三步：

1. 先设置 `updateProgress = { filename: asset.name, downloaded: 0, total: asset.size }`，让界面立刻出现进度轨道；
2. 调用 `api.downloadUpdate(asset)` 发起实际下载；
3. 根据 `asset.name` 是否包含 “setup” 判断走安装流程或打开文件夹流程，并在 `finally` 中清除 `updateBusy` 与 `updateProgress`。

`update-progress` 监听把后端推送的 `payload` 整体赋值给 `updateProgress`。这里的关键点是：后端每次推送都会带上完整的 `filename`、`downloaded`、`total`，因此前端无需做复杂合并，只需替换当前值即可。`api.downloadUpdate` 的入参则来自 `UpdateAsset`，包含 `name`、`url`、`size` 与可选 `sha256`。

```mermaid
sequenceDiagram
    participant 用户 as "用户"
    participant 更新页 as "更新检查页"
    participant Api as "api.ts"
    participant 后端 as "Rust 后端"
    participant 事件 as "Tauri 事件"

    用户->>更新页: 触发检查
    更新页->>Api: checkForUpdate()
    Api->>后端: invoke check_for_update
    后端-->>Api: UpdateCheck
    Api-->>更新页: update_available、assets
    用户->>更新页: 点击某资产
    更新页->>更新页: 初始化 updateProgress 为 0%
    更新页->>Api: downloadUpdate(asset)
    Api->>后端: invoke download_update
    loop 每次写入完成
        后端->>事件: emit update-progress
    end
    事件-->>更新页: 更新进度条
    后端-->>Api: 返回 path 与 sha256
    Api-->>更新页: 展示完成提示或安装流程
```

**图表来源**
- [App.tsx:3580-3660](file://src/App.tsx#L3580-L3660)
- [api.ts:72-86](file://src/api.ts#L72-L86)
- [api.ts:432-442](file://src/api.ts#L432-L442)

**本节来源**
- [App.tsx:3580-3660](file://src/App.tsx#L3580-L3660)
- [api.ts:60-86](file://src/api.ts#L60-L86)

### `app_info` 与 `main.tsx` 的衔接关系

`api.ts` 暴露 `api.info()`，其后端命令为 `app_info`，返回类型为 `AppInfo`，包含名称、版本号、数据目录、CurseForge 配置标志、区域锁定信息等。这些信息常用于：

- 设置窗口标题或欢迎信息；
- 根据 `region_locked`、`curseforge_configured` 决定显示哪些操作入口或安全提示；
- 向后端请求本地路径或集成能力时的上下文输入。

`main.tsx` 的职责非常精简：创建根节点、导入全局样式、挂载 `App`。它不直接持有 `AppInfo`，但 `App.tsx` 可在启动时调用 `api.info()` 并据此初始化 UI 标题、区域提示或功能开关。可以把 `main.tsx` 理解为应用的物理入口，把 `App.tsx` 理解为 Tauri 事件与业务状态的综合中枢。

```mermaid
graph LR
    MainTs["main.tsx"] --> AppTs["App.tsx"]
    AppTs --> ApiInfo["api.info()"]
    ApiInfo --> Invoke["invoke app_info"]
    Invoke --> AppInfoType["AppInfo"]
    AppInfoType --> AppUi["窗口标题<br/>区域提示<br/>功能入口"]
```

**图表来源**
- [main.tsx:1-10](file://src/main.tsx#L1-L10)
- [api.ts:290-305](file://src/api.ts#L290-L305)
- [api.ts:335-342](file://src/api.ts#L335-L342)

**本节来源**
- [main.tsx:1-10](file://src/main.tsx#L1-L10)
- [api.ts:290-305](file://src/api.ts#L290-L305)

## 依赖分析

### 模块间关系

```mermaid
graph TB
    Tsx["App.tsx"] --> EventApi["@tauri-apps/api/event.listen"]
    Tsx --> WebviewApi["@tauri-apps/api/webview"]
    Tsx --> ApiModule["./api"]
    ApiModule --> CoreApi["@tauri-apps/api/core.invoke"]
    UiPages["多个子页面"] --> Tsx
```

**图表来源**
- [App.tsx:1-40](file://src/App.tsx#L1-L40)
- [api.ts:1-3](file://src/api.ts#L1-L3)

### `listen` 与 `invoke` 的职责边界

| 维度 | `invoke()` | `listen()` |
|---|---|---|
| 通信方向 | 前端主动调用，后端返回 Promise | 后端主动向已订阅前端推送 |
| 适合的任务 | 查询、创建、删除、一次性读写 | 长时间下载、安装、进程日志、流式播放、后台进度 |
| 返回值 | 具体业务类型 | Promise&lt;unlisten&gt; |
| 清理要求 | 无 | 必须调用未听函数 |
| 批量事件 | 不适合 | 天然适合高频逐条通知 |
| 与本次文档的关系 | `api.ts` 中全部方法基于此 | `App.tsx` 中全部进度与控制台基于此 |

若下载、安装、播放等场景改用轮询，会出现以下问题：

- 每次轮询都要发起 `invoke`，导致请求量随时间线性增长；
- 无法表达“还没开始”“正在写入第 N 块”“已完成最后校验”这种细粒度过程；
- 进程崩溃或关闭时，轮询只会一直失败，难以优雅收尾；
- 多实例并发运行时，难以区分哪个实例产生的中间数据。

事件推送恰好弥补了这些缺陷：后端可以在任意线程、任意时间点投递增量状态，而前端只需维护自己的局部状态。

**本节来源**
- [api.ts:1-3](file://src/api.ts#L1-L3)
- [api.ts:335-520](file://src/api.ts#L335-L520)
- [App.tsx:1170-1600](file://src/App.tsx#L1170-L1600)

## 性能考虑

关于事件驱动刷新，有五个可执行的实践要点：

1. **始终在卸载时注销监听。** `resource-progress`、`loader-progress`、`mp-log`、`game-log`、`game-exit`、`update-progress` 均在 `useEffect` 清理函数中处理，这是内存与 CPU 稳定的前提。
2. **按业务长度截取日志。** `game-log` 使用 `-1000`，`mp-log` 使用 `-80`。不要保留全部历史日志于 React state。
3. **用 `Record<string, T>` 做文件名映射，而非数组查找。** 资源下载进度按 `filename` 直接覆盖，查询复杂度接近常数时间。
4. **避免在长事件序列中做重计算。** 进度百分比和 `formatBytes` 属于简单计算，但若未来接入歌词时间戳或多音频流，应进一步拆分到 memo 或 Worker 中。
5. **按需订阅。** `useLoaderProgress` 在 `active` 为假时不调用 `listen`，减少无效回调和状态更新压力。

**本节来源**
- [App.tsx:1170-1195](file://src/App.tsx#L1170-L1195)
- [App.tsx:1540-1575](file://src/App.tsx#L1540-L1575)
- [App.tsx:1575-1600](file://src/App.tsx#L1575-L1600)
- [App.tsx:3100-3120](file://src/App.tsx#L3100-L3120)

## 故障排查

下表按现象归因，并给出推荐处理方式：

| 现象 | 可能原因 | 建议处理方式 |
|---|---|---|
| 同一个文件进度反复增加或越界 | 忘记在 `useEffect` 的 return 中执行 `unlisten`，组件复用或父组件重新渲染后新增监听 | 检查每处 `listen` 的清理分支；确认使用 `void unlisten.then((fn) => fn())` 而非忽略返回值 |
| 事件完全不生效 | 事件名拼写不一致，如 `resource-progress` 被写成 `resource_progress` 或 `resourceProgress` | 对照 `api.ts` 与后端 `Emitter::emit_event` 的原始字符串常量逐字符核对 |
| TypeScript 报错但运行正常 | 前端 `listen` 的泛型与 `api.ts` 导出的类型不完全一致 | 优先从 `api.ts` 直接 `import` 已有类型，不要在两处各自手写 `interface` |
| `game-log` 或 `game-exit` 看到别实例的日志 | 缺少 `payload.instance_id !== instanceId` 过滤 | 在两条事件回调的最前面加入短路判断 |
| 游戏控制台行数过多导致卡顿 | 没有截断或误用了 `push` 后不清理 | 使用追加后再 `slice(-N)` 的模式，并根据场景选择合适的 N |
| `downloaded/total` 显示 `NaN` 或超过 100% | `total` 为 `0`，或未使用 `Math.min(100, ...)` | 渲染前先判断 `total > 0`，并用 `Math.min` 封顶 |
| 下载完成后界面仍显示进度条 | 没有在 `finally` 中清理 `updateProgress` 或 `busyKey` | 把 `updateBusy`、`updateProgress`、`updateResult` 的清理放入 `finally` |
| 安装进度停留在上一个加载器 | 卸载时没有把 `LoaderProgressPayload` 重置为 `null` | 在 `useLoaderProgress` 的清理分支中显式复位 |
| 窗口标题或区域提示不更新 | 未在启动流程中调用 `api.info()`，或错误假设 `main.tsx` 已持有该信息 | 在 `App.tsx` 初始化阶段调用 `api.info()` 并写入标题或提示 |

此外，调试时可优先关注三点：

1. 事件名是否完全一致；
2. 是否在清理函数中真正调用了取消函数；
3. payload 各字段是否与 `api.ts` 导出类型保持相同含义。

**本节来源**
- [App.tsx:1175-1195](file://src/App.tsx#L1175-L1195)
- [App.tsx:1540-1575](file://src/App.tsx#L1540-L1575)
- [App.tsx:3100-3130](file://src/App.tsx#L3100-L3130)
- [App.tsx:3647-3660](file://src/App.tsx#L3647-L3660)
- [api.ts:208-226](file://src/api.ts#L208-L226)

## 结论

`App.tsx` 的 Tauri 事件订阅体现了一套清晰且可扩展的长任务刷新模型：

- `invoke()` 负责明确的请求-响应契约；
- `listen()` 负责高频、长尾、不可预测时间的状态推送；
- 事件名、payload 类型和消费组件三者通过 `api.ts` 与回调类型注释紧密耦合；
- `resource-progress`、`loader-progress`、`mp-log`、`game-log`、`game-exit`、`update-progress` 分别承担文件下载、加载器安装、多人控制台、进程日志、进程退出和应用更新进度；
- 正确做法是在 `useEffect` 中订阅、在 return 中注销、在回调中谨慎合并状态；
- 日志类事件必须结合实例 ID 过滤与行截断；
- 进度百分比必须以 `total > 0` 为前提，并以 `Math.min(100, ...)` 封顶。

只要坚持这一约定，前端可以稳定地对接任意长度的后端异步任务，而不会退化为低效或不稳定的轮询。