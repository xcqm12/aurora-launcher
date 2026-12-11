# AppSettings 配置 Schema 与持久化

<cite>
**本文档引用的文件**
- [lib.rs](file://src-tauri/src/lib.rs)
- [ai.rs](file://src-tauri/src/ai.rs)
- [auth.rs](file://src-tauri/src/auth.rs)
- [multiplayer.rs](file://src-tauri/src/multiplayer.rs)
- [loaders.rs](file://src-tauri/src/loaders.rs)
- [launch.rs](file://src-tauri/src/launch.rs)
- [update.rs](file://src-tauri/src/update.rs)
</cite>

## 目录

1. [简介](#简介)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [详细组件分析](#详细组件分析)
6. [依赖关系分析](#依赖关系分析)
7. [性能考量](#性能考量)
8. [故障排查指南](#故障排查指南)
9. [结论](#结论)
10. [附录](#附录)

## 简介

Aurora Launcher（Aurora 启动器）基于 Tauri（Rust 后端 + Web 前端）构建，其用户级运行参数通过 Rust 侧的 `AppSettings` 结构体统一管理，并持久化到 JSON 文件。本文件系统梳理了该结构体的全部字段、默认值语义、JSON schema 设计约定，以及 `read_settings` / `write_settings` / `settings_file` / `data_dir` / `bootstrap_dir` / `effective_data_dir` 等函数所构成的持久化机制，同时说明代理地址校验、URL 注入与容错回退策略。

## 项目结构

配置相关的逻辑高度集中在后端库模块中：

- **Schema 定义层**：`AppSettings` struct 及其默认值工厂函数（`default_true`、`default_pipeline`、`default_jvm_gc`、`default_window_width`、`default_window_height`）位于 lib 库模块。
- **持久化层**：`settings_file`、`read_settings`、`write_settings`、`data_dir`、`bootstrap_dir`、`effective_data_dir` 同处一模块，承担路径解析、读盘与写盘。
- **消费者层**：`ai.rs`、`auth.rs`、`multiplayer.rs`、`loaders.rs`、`launch.rs`、`update.rs` 等模块仅通过公开接口读写配置，不直接操作 IO。

```mermaid
graph TB
    subgraph "Web 前端"
        UI["React 界面"]
    end

    subgraph "Tauri 命令层 (lib.rs)"
        SettingsAPI["读取/写入设置 API"]
        Paths["data_dir / settings_file"]
    end

    subgraph "业务模块"
        AI["ai.rs"]
        Auth["auth.rs"]
        Multi["multiplayer.rs"]
        Loaders["loaders.rs"]
        Launch["launch.rs"]
        Update["update.rs"]
    end

    subgraph "文件系统"
        BootstrapDir["Bootstrap 目录<br/>AppData 根"]
        SettingsJson["settings.json"]
        InstancesJson["instances.json"]
    end

    UI --> SettingsAPI
    SettingsAPI --> Paths
    AI --> SettingsAPI
    Auth --> SettingsAPI
    Multi --> SettingsAPI
    Loaders --> SettingsAPI
    Launch --> SettingsAPI
    Update --> SettingsAPI
    Paths --> BootstrapDir
    Paths --> SettingsJson
    Paths --> InstancesJson
```

**图示来源**
- [lib.rs:250-380](file://src-tauri/src/lib.rs#L250-L380)

**小节来源**
- [lib.rs:250-380](file://src-tauri/src/lib.rs#L250-L380)

## 核心组件

### AppSettings 结构体

`AppSettings` 是全部用户级配置的集合体，所有字段均带 `serde` 注解以支持 JSON 序列化与反序列化。关键字段分为三类：

| 类别 | 字段 | 类型 | 默认值 | 业务含义 |
| --- | --- | --- | --- | --- |
| 网络 | `proxy` | `String` | 空字符串 | HTTP 代理地址，需为完整 URL，仅接受 `http://` 或 `https://` |
| 网络 | `download_source` | `String` | `"official"` | 资源下载源选择（如官方镜像等） |
| 认证 | `ms_client_id` | `String` | 空字符串 | 微软账户 OAuth 客户端 ID |
| 认证 | `active_account` | `String` | 空字符串 | 当前活跃账号标识 |
| 游戏 | `shared_game_dir` | `String` | 空字符串 | 共享游戏安装目录指针（由 `data_dir` 解析链决定实际位置） |
| 实例 | `mp_peers` | `String` | 空字符串 | 多人联机 peer 列表（逗号分隔等自定义格式） |
| 实例 | `instances_dir` | `String` | 空字符串 | 实例索引所在目录指针 |
| 数据 | `data_dir` | `String` | 空字符串 | data_dir 指针 JSON 文本（详见 `effective_data_dir`） |
| 樱花模组 | `sakura_enabled` | `bool` | `false` | 是否启用 Sakura 相关功能 |
| 樱花模组 | `sakura_source` | `String` | 空字符串 | Sakura 资源来源配置 |
| AI | `ai_enabled` | `bool` | `true` | 是否启用 AI 能力（由 `default_true` 提供） |
| AI | `ai_base_url` | `String` | 空字符串 | AI 服务基础地址 |
| AI | `ai_model` | `String` | 空字符串 | 使用的 AI 模型名称 |
| AI | `ai_key` | `String` | 空字符串 | AI 服务访问密钥 |
| AI | `ai_name` | `String` | 空字符串 | AI 服务显示名称 |
| 启动 | `launch_pipeline` | `String` | `"native"` | 启动管线：`native`（Rust 原生快速管线，默认）或 `compat`（兼容模式） |
| JVM | `jvm_optimize` | `bool` | `true` | JVM 优化预设开关（仅 native 管线生效） |
| JVM | `jvm_gc` | `String` | `"g1"` | GC 预设：`g1`（默认）、`zgc`、`off` |
| JVM | `extra_jvm_args` | `String` | 空字符串 | 追加的 JVM 参数（空白分隔） |
| 游戏 | `extra_game_args` | `String` | 空字符串 | 追加的游戏参数 |
| 窗口 | `window_width` | `u32` | `854` | 默认游戏窗口宽度 |
| 窗口 | `window_height` | `u32` | `480` | 默认游戏窗口高度 |
| 窗口 | `window_fullscreen` | `bool` | `false` | 默认是否全屏 |
| 界面 | `ui_theme` | `String` | 空字符串 | 界面主题：`dark`（默认）、`light`、`system` |

上述字段的 serde 注释（例如 `#[serde(default = "default_true")]`）会在反序列化缺失字段时调用对应默认工厂；`Default` impl 中的构造式则用于**程序内未落盘时的全新对象初始化**。二者语义不同，详见下文。

**小节来源**
- [lib.rs:60-185](file://src-tauri/src/lib.rs#L60-L185)

### Default 实现与默认值工厂

`impl Default for AppSettings` 提供了完整的构造式，逐字段赋予初始值。与之并列的是若干独立默认值工厂函数：

| 默认值工厂 | 返回值 | 被引用的字段 |
| --- | --- | --- |
| `default_true` | `true` | `ai_enabled` |
| `default_pipeline` | `"native"` | `launch_pipeline` |
| `default_jvm_gc` | `"g1"` | `jvm_gc` |
| `default_window_width` | `854` | `window_width` |
| `default_window_height` | `480` | `window_height` |

需要注意：**新增一个字段时，必须同步在两个地方添加默认值**——结构体上的 `#[serde(default)]` 或 `#[serde(default = "...")]` 注解，以及 `Default` impl 的字段构造式。若遗漏 `Default` impl，会导致反序列化时无法获得合法缺省值，从而出现静默覆盖（旧字段被写空值而新字段无默认）。

**小节来源**
- [lib.rs:152-185](file://src-tauri/src/lib.rs#L152-L185)

### 路径解析链：bootstrap_dir → data_dir → effective_data_dir

路径解析是持久化的基础，采用三层解耦设计：

1. **`bootstrap_dir(app)`**：固定使用 Tauri 提供的 AppData 目录（Windows 下典型为 `%APPDATA%` 下的应用目录），这是不可变的“引导目录”。其中的 `settings.json` 存放 `data_dir` 指针。
2. **`data_dir(app)`**：先取得 bootstrap 目录，再读取该目录下 `settings.json` 的全文，把其中 `data_dir` 字段作为指针传递给 `effective_data_dir`。
3. **`effective_data_dir(base, pointer_text)`**：解析 `settings.json` 中名为 `data_dir` 的字符串值，若不存在、非字符串、为空串或 JSON 解析失败，一律**回退为 bootstrap 目录自身**，并在返回前对目标目录执行 `fs::create_dir_all` 以确保存在。

此外还有一组便利函数：`instances_file(app)` 返回 `instances.json`，`settings_file(app)` 返回 `settings.json`，两者均以 `data_dir` 为基准拼接。

```mermaid
flowchart TD
    Start(["调用 data_dir"]) --> Bootstrap["bootstrap_dir<br/>app.path().app_data_dir()"]
    Bootstrap --> JoinPath["拼接 settings.json 全路径"]
    JoinPath --> ReadFile{"能读到文件?"}
    ReadFile -->|否| ReturnBase["直接返回 base"]
    ReadFile -->|是| ParseText["有效 text = Some(json 全文)"]
    ParseText --> Effective["effective_data_dir(base, text)"]
    Effective --> CheckPointer{"pointer_text 非空?"}
    CheckPointer -->|否| ReturnBase2["返回 base"]
    CheckPointer -->|是| FromStr["从字符串反序列化为 Value"]
    FromStr --> ValidJson{"JSON 合法?"}
    ValidJson -->|否| ReturnBase3["返回 base"]
    ValidJson -->|是| GetKey["取 value['data_dir'] 且为字符串"]
    GetKey --> Exists{"key 存在且非空?"}
    Exists -->|否| ReturnBase4["返回 base"]
    Exists -->|是| MakePath["PathBuf::from(trimmed)"]
    MakePath --> MkDir["fs::create_dir_all"]
    MkDir --> Custom["返回 custom 路径"]
    ReturnBase --> End(["完成"])
    ReturnBase2 --> End
    ReturnBase3 --> End
    ReturnBase4 --> End
    Custom --> End
```

**图示来源**
- [lib.rs:259-310](file://src-tauri/src/lib.rs#L259-L310)

**小节来源**
- [lib.rs:259-310](file://src-tauri/src/lib.rs#L259-L310)

### settings.json 原子写入策略

`write_settings` 采用 **"临时文件 + rename"** 原子写入策略，避免写入中途崩溃导致配置文件损坏：

1. 通过 `data_dir(app)` 计算目标目录，并用 `fs::create_dir_all` 保证目录存在。
2. 通过 `settings_file(app)` 获取真实路径，再经 `path.with_extension("json.tmp")` 生成临时文件名（如 `settings.json.tmp`）。
3. 先用 `serde_json::to_vec_pretty` 做美化序列化写入临时文件。
4. 最后用 `fs::rename` 将临时文件重命名为最终路径。

由于同一磁盘分区上 `rename` 是原子操作，即便第 3 步崩溃，旧 `settings.json` 也保持完整；若临时文件已存在，`write` 会覆写它。整个流程在任一步失败时都会通过 `map_err` 转为错误字符串向上抛出。

```mermaid
sequenceDiagram
    participant Caller as "调用方"
    participant WS as "write_settings"
    participant FS as "文件系统"
    participant JSON as "serde_json"

    Caller->>WS: write_settings(app, &settings)
    WS->>FS: create_dir_all(data_dir)
    FS-->>WS: Ok
    WS->>WS: path = settings_file(app)
    WS->>WS: tmp = path.with_extension("json.tmp")
    WS->>JSON: to_vec_pretty(settings)
    JSON-->>WS: Vec<u8>
    WS->>FS: fs::write(tmp, bytes)
    FS-->>WS: Ok
    WS->>FS: fs::rename(tmp, path)
    FS-->>WS: Ok
    WS-->>Caller: Result<(), String>
```

**图示来源**
- [lib.rs:308-322](file://src-tauri/src/lib.rs#L308-L322)

**小节来源**
- [lib.rs:308-322](file://src-tauri/src/lib.rs#L308-L322)

### read_settings 的容错回退

`read_settings` 是典型的“失败即安全”实现：

1. 先尝试 `settings_file(app)` 解析路径，若失败则**直接返回 `AppSettings::default()`**。
2. 再用 `fs::read_to_string` 读盘，`ok()` 把 IO 错误转为 `Option`。
3. 通过 `and_then` 做 JSON 反序列化，`ok()` 把解析错误转为 `Option`。
4. 最后 `unwrap_or_default()` 在无内容或解析失败时回退为默认实例。

因此当配置文件缺失、权限不足或 JSON 语法非法时，程序不会崩溃，而是使用内部默认值继续运行。

```mermaid
flowchart TD
    Enter(["read_settings"]) --> ResolvePath{"settings_file 成功?"}
    ResolvePath -->|否| ReturnDefault["return AppSettings::default()"]
    ResolvePath -->|是| ReadTxt["fs::read_to_string(path)"]
    ReadTxt --> OkRead{"IO 成功?"}
    OkRead -->|否| UseNone["text = None"]
    OkRead -->|是| UseSome["text = Some(...)"]
    UseNone --> Deser["serde_json::from_str(&text)"]
    UseSome --> Deser
    Deser --> OkDeser{"解析成功?"}
    OkDeser -->|是| ReturnParsed["返回已解析的配置"]
    OkDeser -->|否| ReturnDefault2["return default()"]
    ReturnDefault --> Exit(["完成"])
    ReturnDefault2 --> Exit
    ReturnParsed --> Exit
```

**图示来源**
- [lib.rs:298-306](file://src-tauri/src/lib.rs#L298-L306)

**小节来源**
- [lib.rs:298-306](file://src-tauri/src/lib.rs#L298-L306)

## 架构总览

下图展示配置流在系统各层之间的传播方式：前端通过 Tauri 命令调用 Rust 函数，Rust 侧统一经由 `lib.rs` 提供的公共接口完成读写，业务模块按需读取字段。

```mermaid
graph LR
    Frontend["Web 前端"] --> Tauri["Tauri Command Layer"]
    Tauri --> Lib["lib.rs 配置接口"]
    Lib --> AI["ai.rs"]
    Lib --> Auth["auth.rs"]
    Lib --> Multi["multiplayer.rs"]
    Lib --> Loaders["loaders.rs"]
    Lib --> Launch["launch.rs"]
    Lib --> Update["update.rs"]
    Lib --> FS[("settings.json")]
    Lib --> DDir["data_dir / bootstrap_dir"]
```

**图示来源**
- [lib.rs:250-380](file://src-tauri/src/lib.rs#L250-L380)
- [ai.rs:339-692](file://src-tauri/src/ai.rs#L339-L692)
- [auth.rs:238-410](file://src-tauri/src/auth.rs#L238-L410)

## 详细组件分析

### proxy 校验与 HTTP 客户端注入

代理配置的生命周期包含三步：解析、校验、注入。

1. **读取**：`http_client` 与 `http_client_long` 都通过 `read_settings(app).proxy` 取出原始字符串。
2. **校验**：`normalized_proxy(value)` 先 `trim()`，若为空则直接返回空串（表示不使用代理）；否则用 `reqwest::Url::parse` 校验是否为合法 URL，校验失败报错 `"代理地址必须是完整 URL"`；随后检查 scheme，仅放行 `http` 与 `https`，其余返回 `"代理目前支持 http:// 或 https://"`。
3. **注入**：`build_client(proxy)` 构建 `reqwest::Client::builder()`，设置固定 User-Agent、整体超时 45s、连接超时 15s；若 `proxy` 非空，则调用 `builder.proxy(reqwest::Proxy::all(&proxy))` 注入。

`http_client` 是通用短生命周期客户端（45s 超时），适用于常规 API 请求；`http_client_long` 是专为大文件下载的扩展版本，额外接收 `total_secs` 参数来放宽整体超时时间，同时保留 15s 连接超时与相同的代理注入逻辑——因为 GitHub 等国际链路慢速场景下 45s 会被卡死，代码注释中明确说明了实测速率与耗时。

```mermaid
flowchart TD
    Start(["build_client / http_client_long"]) --> Build["reqwest::Client::builder()"]
    Build --> UA["设置 User-Agent"]
    UA --> Timeout["设置 timeout / connect_timeout"]
    Timeout --> Norm["normalized_proxy(read_settings().proxy)"]
    Norm --> Empty{"proxy 为空?"}
    Empty -->|是| BuildEnd["直接 build()"]
    Empty -->|否| ProxyAll["builder.proxy(Proxy::all(proxy))"]
    ProxyAll --> BuildEnd
    BuildEnd --> Ok{"client.build() 成功?"}
    Ok -->|是| ReturnOk["返回 reqwest::Client"]
    Ok -->|否| ErrOut["map_err 转 String 错误"]
    ReturnOk --> End(["完成"])
    ErrOut --> End
```

**图示来源**
- [lib.rs:321-368](file://src-tauri/src/lib.rs#L321-L368)

**小节来源**
- [lib.rs:321-368](file://src-tauri/src/lib.rs#L321-L368)

### AI、认证与多开的配置消费方式

各业务模块的消费模式一致，可归纳为三种用法：

- **只读**：`let settings = read_settings(app);` 然后读取字段，例如 `ai.rs` 中读取 `ai_enabled`、`ai_base_url` 等；`auth.rs` 中读取 `active_account`、`ms_client_id`。
- **写回**：`let mut settings = read_settings(app); settings.xxx = val; write_settings(app, &settings)?;`，例如 `ai.rs` 与 `auth.rs` 中更新后写回。
- **路径派生**：通过 `data_dir(app)?` 派生各类子目录，如 `ai` 记忆目录、`music` 目录、`easytier` 目录、`updates` 目录、`moddb` 缓存等。

这些用法共同体现了**读—改—写**的最小改动范式，确保配置变更始终经过 `write_settings` 的原子写入通道。

**小节来源**
- [ai.rs:339-692](file://src-tauri/src/ai.rs#L339-L692)
- [auth.rs:238-410](file://src-tauri/src/auth.rs#L238-L410)
- [multiplayer.rs:509-550](file://src-tauri/src/multiplayer.rs#L509-L550)
- [loaders.rs:568-929](file://src-tauri/src/loaders.rs#L568-L929)
- [update.rs:101-233](file://src-tauri/src/update.rs#L101-L233)

### 配置迁移：data_dir 指针的演进

代码中包含一段关于配置迁移的实现：当 `data_dir` 指针变更时，系统会先把带新 `data_dir` 指针的引导配置写回 bootstrap 目录，再通过 `data_dir(app)?` 立即拿到新的目标目录；随后将旧数据迁移到新目录，并把引导配置一并复制到新目录，使 `read_settings` 在新目录下也能读到完整配置。这条链路解释了 `settings.json` 既是配置文件又是“引导指针”的双重角色。

**小节来源**
- [lib.rs:2224-2271](file://src-tauri/src/lib.rs#L2224-L2271)

## 依赖关系分析

```mermaid
graph TB
    AppSettings["AppSettings 结构体"] --> Defaults["默认值工厂函数"]
    Defaults --> DF1["default_true"]
    Defaults --> DF2["default_pipeline"]
    Defaults --> DF3["default_jvm_gc"]
    Defaults --> DF4["default_window_width"]
    Defaults --> DF5["default_window_height"]

    Persist["持久化函数"] --> SFile["settings_file"]
    Persist --> RSet["read_settings"]
    Persist --> WSet["write_settings"]
    Persist --> DDir["data_dir"]
    Persist --> BDir["bootstrap_dir"]
    Persist --> EDDir["effective_data_dir"]

    HTTP["HTTP 客户端"] --> BC["build_client"]
    HTTP --> HC["http_client"]
    HTTP --> HCL["http_client_long"]
    HC --> NP["normalized_proxy"]
    HCL --> NP
    BC --> NP

    Consumers["消费者模块"] --> RSet
    Consumers --> WSet
    Consumers --> DDir
    Consumers --> HC
    Consumers --> HCL

    SFile --> DDir
    WSet --> DDir
    DDir --> BDir
    DDir --> EDDir
```

**图示来源**
- [lib.rs:60-185](file://src-tauri/src/lib.rs#L60-L185)
- [lib.rs:259-380](file://src-tauri/src/lib.rs#L259-L380)

**小节来源**
- [lib.rs:259-380](file://src-tauri/src/lib.rs#L259-L380)

## 性能考量

- **原子写入的权衡**：`write_settings` 使用 `to_vec_pretty` 做美化序列化，会产生额外内存与 CPU 开销；但考虑到配置写盘频率低（仅用户在界面中显式修改时触发），这一代价可接受，换来的是强一致性保障。
- **超时分层**：`http_client` 的 45s 整体超时适合普通 API；`http_client_long` 针对下载场景放宽总超时、保留连接超时，避免因外部链路缓慢而阻塞线程池。建议在类似大 IO 的场景复用 `http_client_long` 并以合适的 `total_secs` 调用。
- **代理校验的短路**：`normalized_proxy` 对空串直接返回，避免走 URL 解析分支，减少一次正则匹配开销。
- **路径解析的幂等性**：`effective_data_dir` 每次返回前都会 `create_dir_all`，虽然有多余的系统调用，但保证了语义正确性；若追求极致性能可在调用侧加一次 `exists` 判断，但会引入竞态风险。

[本节为通用性能指导，不引用具体源码]

## 故障排查指南

| 现象 | 可能原因 | 处理建议 |
| --- | --- | --- |
| 启动后配置全部恢复默认 | 配置文件缺失、被删除或 JSON 语法错误 | `read_settings` 会静默回退到 `AppSettings::default()`，属预期行为。可检查 `bootstrap_dir` 对应目录下的 `settings.json` 是否存在且为合法 JSON |
| 代理设置不生效 | `proxy` 不是合法 URL，或 scheme 不是 `http` / `https` | `normalized_proxy` 会抛错；确认填写完整 URL 且前缀正确 |
| 写入配置时报错 | 目标目录不可写或磁盘已满 | `write_settings` 在 `create_dir_all` / `write` / `rename` 任一阶段失败都会返回错误，检查日志中的 `map_err` 输出 |
| 登录后 active_account 为空 | 未调 `write_settings` 写回 | 参照 `auth.rs` 的“读—改—写”范式 |
| AI 功能未启用 | `ai_enabled` 被置为 `false` | 由 `ai.rs` 消费该字段，检查界面配置项 |
| 下载大文件超时 | 使用了 `http_client`（45s）而非 `http_client_long` | 改用 `http_client_long(&app, total_secs)` 并传入合理秒数 |

**小节来源**
- [lib.rs:298-368](file://src-tauri/src/lib.rs#L298-L368)
- [auth.rs:384-410](file://src-tauri/src/auth.rs#L384-L410)

## 结论

Aurora Launcher 的配置体系以 `AppSettings` 为单一真相源，配合 `bootstrap_dir` / `effective_data_dir` 的双层路径解析，实现了“引导目录固定 + 数据目录可迁”的设计。`read_settings` 的三次失败降级（路径解析失败 → IO 失败 → JSON 解析失败）与 `write_settings` 的临时文件 + rename 原子写入，共同构成了高鲁棒的持久化契约。代理校验严格限定为 `http` / `https`，并通过 `build_client` 与 `http_client_long` 两条路径注入 reqwest 客户端。维护者在新增字段时必须同时更新 `serde(default ...)` 注解与 `Default` impl，以避免静默覆盖；在新增配置消费点时，务必遵循“读—改—写”的统一范式，确保所有变更都能落到原子写入通道。

[本节为总结性陈述，不引用具体源码]

## 附录

### settings.json JSON schema 片段

以下为配置文件的 JSON 结构示意（字段名与上文表格一致，`default` 列表示落盘或缺失时的语义值）：

```json
{
  "proxy": "",
  "sakura_enabled": false,
  "shared_game_dir": "",
  "download_source": "official",
  "ms_client_id": "",
  "active_account": "",
  "mp_peers": "",
  "instances_dir": "",
  "data_dir": "",
  "sakura_source": "",
  "ai_enabled": true,
  "ai_base_url": "",
  "ai_model": "",
  "ai_key": "",
  "ai_name": "",
  "launch_pipeline": "native",
  "jvm_optimize": true,
  "jvm_gc": "g1",
  "extra_jvm_args": "",
  "extra_game_args": "",
  "window_width": 854,
  "window_height": 480,
  "window_fullscreen": false,
  "ui_theme": ""
}
```

> 说明：当 `data_dir` 为非空字符串时，它应是一个合法的 JSON 文本，其内部需包含 `data_dir` 键，才能被 `effective_data_dir` 识别为目标目录指针。否则视为空指针，回退到 bootstrap 目录。

### 新增字段的 Checklist

1. 在 `AppSettings` 结构体中添加字段，并按需要标注 `#[serde(default)]` 或 `#[serde(default = "xxx")]`。
2. 若需要非 `false` / 非空串的默认值，新增一个默认值工厂函数（参考 `default_true`、`default_pipeline`、`default_jvm_gc`、`default_window_width`、`default_window_height`）。
3. 在 `impl Default for AppSettings` 的构造式中为该字段赋予与字段注解一致的初始值。
4. 在各业务模块中补充对该字段的读取 / 写入逻辑。
5. 若字段涉及 HTTP 注入或路径解析，补充相应的解析/校验逻辑与测试用例。

[本节为操作指引，不引用具体源码]