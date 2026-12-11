# 并行下载、SHA-1 校验与断流重试

<cite>
**本文档引用的文件**
- [launch.rs](file://src-tauri/src/launch.rs)
- [lib.rs](file://src-tauri/src/lib.rs)
- [packs.rs](file://src-tauri/src/packs.rs)
- [Cargo.toml](file://src-tauri/Cargo.toml)
</cite>

## 目录

1. [引言](#引言)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [关键组件详解](#关键组件详解)
6. [依赖关系分析](#依赖关系分析)
7. [性能考量](#性能考量)
8. [故障排查指南](#故障排查指南)
9. [结论](#结论)
10. [附录](#附录)

---

## 引言

Aurora Minecraft Launcher（`aurora-launcher`）在启动流程中需要下载大量文件，包括版本清单、Maven 库、客户端 JAR、资源对象以及日志配置文件等。这些文件数量多、体积各异，且来源可能来自官方 Mojang 镜像、社区加速镜像或 Modrinth / CurseForge。为兼顾速度与安全， launcher 实现了一套「并行下载 + SHA-1 实时增量校验 + 断流自动重试」的下载管线。

本技术设计文档聚焦以下目标：

- 说明 `DownloadItem` 数据结构（url、path、sha1、size）及其在并发流水线中的角色；
- 说明基于 `futures::stream::StreamExt` 实现的并发度控制；
- 梳理五类条目（Library/artifact、AssetIndex、Assets Object、Logging File、client.jar）各自收集清单的时序；
- 解析 `reqwest::stream` 分块读取时对临时 `.aurora.part` 文件的写入策略，并说明断点续传的缺失原因及替代方案；
- 逐块使用 `sha1::Digest` 进行实时增量校验并在失败时删除残片重试；
- 说明重试次数由 `DOWNLOAD_ATTEMPTS` 控制、异常经 `hide_console` 隐藏控制台输出的机制；
- 说明整合包场景（`packs.rs` 的 `download_pack_file`）的多地址回退白名单与 SHA-512 / SHA-1 校验；
- 给出完整调用流程图、下载目录布局示意，以及常见失败场景的定位方法。

## 项目结构

与下载管线直接相关的 Rust 源码集中在 `src-tauri/src/` 下：

| 文件 | 职责 |
| --- | --- |
| [launch.rs](file://src-tauri/src/launch.rs) | 启动准备、`prepare` 流水线、`DownloadItem`、`download_all`、`download_one`、`download_streaming`、`try_download_stream`、候选 URL 生成 |
| [lib.rs](file://src-tauri/src/lib.rs) | `download_bytes_retry`、`verified_bytes_streaming`、`write_atomic`、`hide_console`、`DOWNLOAD_ATTEMPTS`、Modrinth / CurseForge 下载封装 |
| [packs.rs](file://src-tauri/src/packs.rs) | `.mrpack` / CurseForge 打包导入、`download_pack_file`、多地址白名单、`safe_relative` 安全检查 |
| [Cargo.toml](file://src-tauri/Cargo.toml) | 声明 `reqwest` 的 `stream` 特性、`sha1`/`sha2`、`hex`、`futures`、`zip` 等依赖 |

```mermaid
graph TB
    subgraph "启动准备层"
        PREP["prepare<br/>组装 DownloadItem 列表"]
        CLIENT["reqwest Client<br/>user_agent + timeout / proxy"]
    end

    subgraph "下载调度层"
        CANDIDATES["candidates<br/>URL 生成与镜像映射"]
        BATCH["download_all<br/>buffer_unordered(concurrency)"]
        ONE["download_one<br/>候选轮询"]
        STREAM["download_streaming<br/>线性退避重试"]
        TRY["try_download_stream<br/>chunk 循环 + SHA-1"]
    end

    subgraph "集成与辅助"
        RETRY["download_bytes_retry"]
        VERIFY["verified_bytes_streaming"]
        ATOMIC["write_atomic"]
        CONSOLE["hide_console"]
        PACKS["download_pack_file<br/>白名单 + SHA-512/SHA-1"]
    end

    PREP --> BATCH
    CLIENT --> BATCH
    BATCH --> ONE
    ONE --> CANDIDATES
    ONE --> STREAM
    STREAM --> TRY
    TRY --> ATOMIC
    BATCH --> RETRY
    RETRY --> VERIFY
    VERIFY --> ATOMIC
    PACKS --> ATOMIC
    PREP --> CONSOLE
```

**图表来源**
- [launch.rs:200-206](file://src-tauri/src/launch.rs#L200-L206)
- [launch.rs:657-730](file://src-tauri/src/launch.rs#L657-L730)
- [launch.rs:799-882](file://src-tauri/src/launch.rs#L799-L882)
- [lib.rs:1563-1682](file://src-tauri/src/lib.rs#L1563-L1682)
- [packs.rs:82-160](file://src-tauri/src/packs.rs#L82-L160)

**本节来源**
- [launch.rs:1-650](file://src-tauri/src/launch.rs#L1-L650)
- [lib.rs:1555-1750](file://src-tauri/src/lib.rs#L1555-L1750)
- [packs.rs:1-160](file://src-tauri/src/packs.rs#L1-L160)
- [Cargo.toml:1-37](file://src-tauri/Cargo.toml#L1-L37)

## 核心组件

### DownloadItem 结构体

`DownloadItem` 是整条下载管线的最小可调度单元，定义在 [launch.rs](file://src-tauri/src/launch.rs)：

| 字段 | 类型 | 含义 |
| --- | --- | --- |
| url | String | 下载地址（可能来自 Manifest、索引 JSON、版本 JSON） |
| path | PathBuf | 落盘目标路径（最终会被 `.aurora.part` 重命名） |
| sha1 | Option<String> | 期望的 SHA-1 十六进制串，`None` 表示跳过校验 |
| size | u64 | 期望字节数，`0` 表示未知大小 |

该结构在 `build_asset_items`、`prepare`、`cf_file_info` 等处被构造，随后被统一交给 `download_all` → `download_one` → `download_streaming` → `try_download_stream` 处理。

**本节来源**
- [launch.rs:200-206](file://src-tauri/src/launch.rs#L200-L206)
- [launch.rs:1237-1258](file://src-tauri/src/launch.rs#L1237-L1258)
- [launch.rs:1322-1448](file://src-tauri/src/launch.rs#L1322-L1448)

### 并发度与 StreamExt 驱动

`download_all` 内部将 `Vec<DownloadItem>` 转为 `futures::stream::iter(...)`，再以 `.buffer_unordered(concurrency)` 限制并发任务数：

- **原生管线（Pipeline::Native）**：常规源并发度为 **16**，BMCLAPI 源因节点限流降至 **6**；
- **兼容管线（Pipeline::Compat）**：常规源为 **8**，BMCLAPI 源为 **2**。

每个异步任务是 `download_one(&item, ...)`，完成后通过 `Arc<AtomicUsize>` 递增已完成计数，每 25 个或最后一个触发一次进度回调。

```mermaid
flowchart TD
    START(["download_all 入口"]) --> CHECK{"items 是否为空"}
    CHECK -->|是| EMPTY(["返回成功"])
    CHECK -->|否| SET["计算 concurrency<br/>Native=16/6, Compat=8/2"]
    SET --> MAP["futures::stream::iter<br/>map each DownloadItem"]
    MAP --> BUF["buffer_unordered(concurrency)"]
    BUF --> TASK["下载一个 item"]
    TASK --> DONE["done.fetch_add(1)<br/>count % 25 == 0 则 report"]
    DONE --> FINISH{"是否所有 task 完成"}
    FINISH -->|否| TASK
    FINISH -->|是| COLLECT["collect Vec<Result>"]
    COLLECT --> FOR_EACH["对结果逐一 ? 传播错误"]
    FOR_EACH --> END(["返回 Result<(), String>"])
```

**图表来源**
- [launch.rs:799-882](file://src-tauri/src/launch.rs#L799-L882)

**本节来源**
- [launch.rs:799-882](file://src-tauri/src/launch.rs#L799-L882)

### 重试上限 DOWNLOAD_ATTEMPTS

[lib.rs](file://src-tauri/src/lib.rs) 中以常量形式暴露重试上限：

| 常量 | 值 | 作用范围 |
| --- | --- | --- |
| `DOWNLOAD_ATTEMPTS` | `3` | `download_bytes_retry`、`verified_bytes_streaming`、加载器下载、Modrinth/CF 下载等通用路径 |

此外，`try_download_stream` 内部硬编码了 **3 次**线性退避重试，退避间隔为 `600ms × attempt`。

**本节来源**
- [lib.rs:1563](file://src-tauri/src/lib.rs#L1563)
- [launch.rs:668-680](file://src-tauri/src/launch.rs#L668-L680)

### write_atomic 原子写入约定

`write_atomic` 的实现约定是：**先写同名的 `.aurora.part` 文件，再 `rename` 覆盖目标**。`rename` 前文件不可见，避免读半截数据。

在 `try_download_stream` 中，临时文件命名为 `item.path.with_extension("aurora.part")`，即 `<target>.aurora.part`；校验通过后执行 `fs::rename(&part_path, &item.path)` 使其可见。这是「无半成品落盘」的关键保证。

**本节来源**
- [lib.rs:1704-1711](file://src-tauri/src/lib.rs#L1704-L1711)
- [launch.rs:684-689](file://src-tauri/src/launch.rs#L684-L689)

## 架构总览

下图展示从「解析清单」到「归档写入」的完整调用链。`prepare` 负责构建 `DownloadItem` 列表，`download_all` 负责并发调度，`download_one` 负责候选 URL 轮询，`download_streaming`/`try_download_stream` 负责流式分块与校验。

```mermaid
sequenceDiagram
    participant Caller as "调用方"
    participant Prepare as "prepare"
    participant All as "download_all"
    participant One as "download_one"
    participant Cands as "candidates"
    participant Stream as "download_streaming"
    participant Try as "try_download_stream"
    participant Fs as "文件系统"
    participant Hash as "sha1::Digest"

    Caller->>Prepare: "组装 DownloadItem 列表"
    Prepare-->>Caller: "downloads 向量"
    Caller->>All: "download_all(items)"
    All->>One: "并发派发各 DownloadItem"
    One->>Cands: "candidates(url, source, version_id)"
    Cands-->>One: "候选 URL 数组"
    loop "逐个候选 URL"
        One->>Stream: "download_streaming(client, url, item)"
        Stream->>Try: "try_download_stream"
        Try->>Fs: "File::create(part_path)"
        loop "response.chunk()"
            Try->>Hash: "hasher.update(chunk)"
            Try->>Fs: "file.write_all(chunk)"
        end
        Try->>Hash: "hasher.finalize()"
        Try->>Fs: "rename(part_path -> item.path)"
    end
    One-->>All: "Ok(true)"
    All-->>Caller: "Result<(), String>"
```

**图表来源**
- [launch.rs:1237-1448](file://src-tauri/src/launch.rs#L1237-L1448)
- [launch.rs:799-882](file://src-tauri/src/launch.rs#L799-L882)
- [launch.rs:657-730](file://src-tauri/src/launch.rs#L657-L730)

## 关键组件详解

### 组件 A：下载流式分块与 SHA-1 增量校验

`try_download_stream` 是核心下载原语，其处理逻辑如下：

1. 发起 `GET` 请求；
2. 状态码非 2xx 时区分：`4xx` 标记为 **Terminal**（终止重试），其他为 **Retryable**；
3. 以 `item.path.with_extension("aurora.part")` 打开临时文件；
4. 创建 `Sha1::new()`，逐块调用 `hasher.update(&chunk)` 并同时写入文件；
5. 流结束后检查 `size` 与 `sha1`，任一不符则 `fs::remove_file(&part_path)` 删除残片并返回 `Retryable`；
6. 全部通过后 `fs::rename` 原子落盘。

`download_streaming` 在外部包裹三层尝试，每次之间执行 `600ms × attempt` 的线性退避；`DownloadFail::Retryable` 会收集错误信息并在穷尽后向上返回。

```mermaid
flowchart TD
    ENTRY(["try_download_stream 入口"]) --> GET["GET url"]
    GET --> STATUS{"status.is_success()?"}
    STATUS -->|否| DECIDE{"4xx 属于 (400..500)?"}
    DECIDE -->|是| TERM["DownloadFail::Terminal"]
    DECIDE -->|否| RET["DownloadFail::Retryable"]
    STATUS -->|是| OPEN["File::create(part_path)"]
    OPEN --> LOOP["loop response.chunk()"]
    LOOP --> UPDATE["hasher.update(chunk)<br/>downloaded += len<br/>file.write_all"]
    UPDATE --> MORE{"chunk 为空?"}
    MORE -->|否| LOOP
    MORE -->|是| SIZECHK{"size > 0 && downloaded != size?"}
    SIZECHK -->|是| DEL1["删除 part_path<br/>返回 Retryable"]
    SIZECHK -->|否| HASHCHK{"有期望 sha1?"}
    HASHCHK -->|是| CMP{"实际 == 期望?"}
    CMP -->|否| DEL2["删除 part_path<br/>返回 Retryable"]
    CMP -->|是| RENAME["fs::rename(part_path -> path)"]
    HASHCHK -->|否| RENAME
    RENAME --> OK(["Ok(()))"])
    DEL1 --> RET
    DEL2 --> RET
    TERM --> FAIL(["上层继续换候选"])
```

**图表来源**
- [launch.rs:657-730](file://src-tauri/src/launch.rs#L657-L730)

**本节来源**
- [launch.rs:657-730](file://src-tauri/src/launch.rs#L657-L730)
- [launch.rs:731-798](file://src-tauri/src/launch.rs#L731-L798)

### 组件 B：五类条目的清单收集与时序

`prepare` 函数按顺序构建 `DownloadItem` 列表，五类条目分别对应不同分支。

#### 第一阶段：基础清单

```mermaid
flowchart TD
    PSTART(["prepare 入口"]) --> LOADVER["load_version<br/>加载继承链 VersionJson"]
    LOADVER --> FINDJAVA["find_java"]
    FINDJAVA --> BUILD_CLIENT["构造 reqwest Client<br/>timeout=120s"]
    BUILD_CLIENT --> CLIENTJAR{"本地存在 client jar?"}
    CLIENTJAR -->|已存在| SKIP1["跳过下载"]
    CLIENTJAR -->|不存在| ADD1["push DownloadItem:<br/>url / path / sha1 / size"]
    ADD1 --> LIBS["遍历 libraries"]
    LIBS --> HASARTIFACT{"library_artifact 有效?"}
    HASARTIFACT -->|是| ADD2["push DownloadItem"]
    HASARTIFACT -->|否| NEXTLIB["下一个 library"]
    ADD2 --> NATIVES{"native_classifier 命中?"}
    NATIVES -->|是| ADDNAT["push natives DownloadItem"]
    NATIVES -->|否| NEXTLIB
    NEXTLIB --> ASSETIDX["asset_index"]
    ASSETIDX --> ASSETITEM{"索引文件不存在?"}
    ASSETITEM -->|是| ADD3["push AssetIndex DownloadItem"]
    ASSETITEM -->|否| LOGCFG["logging.client.file"]
    LOGCFG --> LOGADD{"日志配置不存在?"}
    LOGADD -->|是| ADD4["push Logging File DownloadItem"]
    LOGADD -->|否| RUNPIPELINE["进入 download_all"]
    RUNPIPELINE --> E1END(["第一阶段结束"])
```

**图表来源**
- [launch.rs:1237-1448](file://src-tauri/src/launch.rs#L1237-L1448)

| 条目类别 | 数据来源 | 关键字段来源 | 收集时机 |
| --- | --- | --- | --- |
| client.jar | `VersionJson.downloads.client` | `url / sha1 / size` | 若本地不存在则入队 |
| Library / artifact | `VersionJson.libraries` 经 `library_artifact` 过滤 | `artifact.url / sha1 / size` | 遍历时 |
| native | `native_classifier` 匹配 classifier | 同上 | 遍历时，同时记录到 `natives_jobs` |
| AssetIndex | `VersionJson.asset_index` 或 `assets` | `index.url / sha1 / size` | 索引文件不存在时 |
| Logging File | `VersionJson.logging.client.file` | `file.url / sha1 / size` | 目标 XML 不存在时 |

#### 第二阶段：资源对象（Assets Object）

在原生管线中，AssetIndex 会**先行单独下载**（通常很小，约 1 MB），随后解析索引并补全 `build_asset_items`——仅加入那些本地 `objects/<hash[0..2]>/<hash>` 不存在的条目。

在兼容管线中，AssetIndex 随主批次一起下载，下载完毕后再解析并追加资源对象条目，因此多一次串行往返。

#### 第三阶段：natives 解压与归档

下载完成后，代码会对每个 natives 任务执行解压（`extract_natives`），并使用基于 client.jar SHA-1 的 marker 文件（`.aurora-natives`）判断是否需要重新解压。

**本节来源**
- [launch.rs:1237-1448](file://src-tauri/src/launch.rs#L1237-L1448)
- [launch.rs:883-909](file://src-tauri/src/launch.rs#L883-L909)

### 组件 C：候选 URL 与镜像回退

`candidates(url, source, version_id)` 依据 `source` 参数决定候选数组的顺序：

| source 取值 | 行为 |
| --- | --- |
| `custom:<base>` | 优先 `mirror_url_at(base, url, version_id)`，回退原始 URL |
| `bmclapi` | 优先镜像，回退官方原始 URL |
| `auto` | 优先官方原始 URL，回退镜像（通过 `resolve_download_source` 探测延迟选择） |
| 其他 | 仅原始 URL |

`resolve_download_source` 会以 `OnceLock` 缓存探测结果 10 分钟，并发 `probe_source` 官方与镜像两端，取延迟较小者。

**本节来源**
- [launch.rs:550-650](file://src-tauri/src/launch.rs#L550-L650)

### 组件 D：通用流式下载 `download_bytes_retry`

[lib.rs](file://src-tauri/src/lib.rs) 中的通用实现接受一个 `build_request` 闭包，按 `attempts` 参数轮询：

- 第 N 次尝试前等待 `600ms × N`；
- 首次发送请求，`4xx` 立即报错返回；
- 非 4xx 网络错误或 `stream_response_body` 抛错时记录 `last` 并继续下一次；
- `stream_response_body` 内部持续 `response.chunk()`，按 256 KiB 切分上报进度；
- 成功后直接返回 `Vec<u8>`；
- 穷尽 attempts 后汇总最后一次错误。

`friendly_download_error` 会特别识别 decode 错误（典型为代理断流）和超时，把错误信息转成友好提示。

**本节来源**
- [lib.rs:1563-1682](file://src-tauri/src/lib.rs#L1563-L1682)
- [lib.rs:1618-1682](file://src-tauri/src/lib.rs#L1618-L1682)

### 组件 E：Modrinth / CurseForge 受保护下载与哈希优先级

- `is_allowed_modrinth_download_url` 只允许 `https://modrinth.com` 及 `*.modrinth.com`；
- `modrinth_download_candidates` 会把官方直链改写为自建 `/modrinth-cdn/` 反代地址；
- `verified_modrinth_bytes` 依次尝试候选，先校验 SHA-512，再降级校验 SHA-1；
- `is_allowed_curseforge_download_url`、`verified_bytes_streaming`、`verified_curseforge_bytes` 组合实现对 CF 的流式验证与 SHA-1 判定。

**本节来源**
- [lib.rs:1745-1788](file://src-tauri/src/lib.rs#L1745-L1788)
- [lib.rs:1661-1703](file://src-tauri/src/lib.rs#L1661-L1703)

### 组件 F：整合包文件下载 `download_pack_file`

[pkcs.rs](file://src-tauri/src/packs.rs) 的 `download_pack_file` 针对整合包内文件做了特殊处理：

1. 若目标已存在且 `size > 0`，先比较文件大小，相等则直接跳过；
2. 遍历 `urls` 数组，逐个尝试；
3. 每个 URL 先解析校验协议，再经 `allowed_pack_host` 白名单检查；
4. 使用 `crate::download_bytes_retry`（`DOWNLOAD_ATTEMPTS = 3`）下载，失败则记 `last_error` 并继续下一地址；
5. 校验 `size`，再通过 `Sha512`（存在时）或 `Sha1` 校验哈希；
6. 成功后 `fs::create_dir_all` 确保父目录存在并以 `write_atomic` 原子写入。

白名单 `allowed_pack_host` 允许的 host 包括：`cdn.modrinth.com`、`*.modrinth.com`、`github.com`、`objects.githubusercontent.com`、`raw.githubusercontent.com`、`*.forgecdn.net`、`mediafilez.forgecdn.net`，且必须为 HTTPS。

```mermaid
flowchart TD
    PFSTART(["download_pack_file 入口"]) --> EXIST{"target.exists() 且 size>0<br/>且长度一致?"}
    EXIST -->|是| PASS(["直接返回 Ok"])
    EXIST -->|否| ITER["遍历 urls 数组"]
    ITER --> PARSE{"Url::parse 成功?"}
    PARSE -->|否| NEXT1["last_error='下载地址无效' 继续"]
    PARSE -->|是| WHITELIST{"allowed_pack_host?"}
    WHITELIST -->|否| NEXT2["last_error='来源不在白名单' 继续"]
    WHITELIST -->|是| DL["crate::download_bytes_retry<br/>DOWNLOAD_ATTEMPTS"]
    DL --> SIZCHK{"length == size?"}
    SIZCHK -->|否| NEXT3["last_error='文件大小校验失败' 继续"]
    SIZCHK -->|是| H512{"有 sha512?"}
    H512 -->|是| H5CHECK{"SHA-512 一致?"}
    H5CHECK -->|否| NEXT4["last_error='SHA-512 校验失败' 继续"]
    H5CHECK -->|是| WRITE["create_dir_all + write_atomic"]
    H512 -->|否| H1CHK{"有 sha1?"}
    H1CHK -->|是| H1CHECK{"SHA-1 一致?"}
    H1CHECK -->|否| NEXT4
    H1CHECK -->|是| WRITE
    H1CHK -->|否| WRITE
    WRITE --> SUCCESS(["返回 Ok"])
    NEXT1 --> ITER
    NEXT2 --> ITER
    NEXT3 --> ITER
    NEXT4 --> ITER
    ITER --> DONE{"是否还有候选"}
    DONE -->|是| ITER
    DONE -->|否| FAIL(["Err 含 target 显示名与 last_error"])
```

**图表来源**
- [packs.rs:82-160](file://src-tauri/src/packs.rs#L82-L160)

**本节来源**
- [packs.rs:82-160](file://src-tauri/src/packs.rs#L82-L160)
- [packs.rs:104-106](file://src-tauri/src/packs.rs#L104-L106)

### 组件 G：hide_console 隐藏控制台输出

`hide_console` 在 [lib.rs](file://src-tauri/src/lib.rs) 中提供，用于把外部命令的 stdout/stderr 重定向，从而不向终端打印子进程日志。它被多个启动相关的位置使用（如 `launch.rs` 中的 JVM 启动、`multiplayer.rs` 等），以保证后台运行时的控制台整洁。

**本节来源**
- [lib.rs:892-900](file://src-tauri/src/lib.rs#L892-L900)

### 组件 H：断点续传的现状说明

需要明确：**当前 `try_download_stream` 每次均从头重新发起请求**，并使用 `File::create(&part_path)` 每次从零开始写入临时文件，并未实现基于 `seek` 的已传部分复用。也就是说：

- `File::create` 会每次清空 `.aurora.part`，不保留上次进度；
- 没有使用 `std::io::Seek` / `seek(SeekFrom::Start(...))` 做断点续传；
- 真正的断线恢复依靠「重试 + 下一个候选 URL」完成，而非文件位置续写；
- 若需要在未来支持断点续传，应在 `try_download_stream` 中改为 `OpenOptions::new().write(true).create(false).open()` 获取句柄并 `seek`，或在下载失败后记录偏移量，下次 `Content-Range` 续传。

**本节来源**
- [launch.rs:657-730](file://src-tauri/src/launch.rs#L657-L730)

## 依赖关系分析

```mermaid
classDiagram
    class DownloadItem {
        +String url
        +PathBuf path
        +Option~String~ sha1
        +u64 size
    }

    class VersionJson {
        +String id
        +Option~Downloads~ downloads
        +Vec~Library~ libraries
        +Option~AssetIndex~ asset_index
        +Option~Logging~ logging
    }

    class AssetObjects {
        +HashMap~String, AssetObject~ objects
        +bool virtual_
        +bool map_to_resources
    }

    class MrpackFile {
        +String path
        +HashMap~String, String~ hashes
        +Vec~String~ downloads
        +u64 file_size
    }

    class CfManifest {
        +Option~Value~ name
        +Option~Value~ minecraft
        +Vec~Value~ mod_loaders
        +Vec~Value~ files
        +Option~String~ overrides
    }

    VersionJson --> DownloadItem : "produce"
    AssetObjects --> DownloadItem : "produce"
    MrpackFile --> DownloadItem : "consume via download_pack_file"
    CfManifest --> DownloadItem : "consumed by import_curseforge"
    DownloadItem --> Sha1 : "incremental digest"
```

**图表来源**
- [launch.rs:200-206](file://src-tauri/src/launch.rs#L200-L206)
- [launch.rs:187-206](file://src-tauri/src/launch.rs#L187-L206)
- [packs.rs:38-62](file://src-tauri/src/packs.rs#L38-L62)

### 模块间依赖要点

| 上游模块 | 下游模块 | 传递内容 |
| --- | --- | --- |
| [launch.rs](file://src-tauri/src/launch.rs) | [lib.rs](file://src-tauri/src/lib.rs) | `write_atomic`、`DOWNLOAD_ATTEMPTS`、`hide_console` |
| [packs.rs](file://src-tauri/src/packs.rs) | [lib.rs](file://src-tauri/src/lib.rs) | `http_client`、`read_instances`、`safe_filename`、`write_atomic`、`DOWNLOAD_ATTEMPTS` |
| [lib.rs](file://src-tauri/src/lib.rs) | [launch.rs](file://src-tauri/src/launch.rs) | `DownloadFail`、`stream_response_body`、`download_bytes_retry` |
| [launch.rs](file://src-tauri/src/launch.rs) | [lib.rs](file://src-tauri/src/lib.rs) | `hide_console`（JVM 启动） |

**本节来源**
- [launch.rs:1-650](file://src-tauri/src/launch.rs#L1-L650)
- [packs.rs:1-6](file://src-tauri/src/packs.rs#L1-L6)
- [lib.rs:1555-1750](file://src-tauri/src/lib.rs#L1555-L1750)

## 性能考量

1. **并发瓶颈定位**：原生管线中注释明确指出「官方源文件小、数量多，瓶颈在请求数」，因此把并发度设为 **16**，并通过 `buffer_unordered` 让 I/O 重叠。
2. **BMCLAPI 限流适配**：BMCLAPI 节点存在限流，故降为 **6**，以避免被拒导致整体耗时上升。
3. **AssetIndex 前置**：原生管线先把 AssetIndex 单独下载（通常 < 1 MB），再批量拉取资源对象，减少阻塞。
4. **已有文件短路**：`download_one` 在开始前先检查本地文件是否存在且大小相符（`size > 0`）则直接返回；无 sha1 时只要文件存在也短路。
5. **进度上报节流**：每 25 个任务报告一次进度，避免高频 UI 刷新开销。
6. **临时文件写入**：边写边算 SHA-1 避免了两次全量扫描；`write_atomic` 的 `rename` 原子性减少了竞争窗口。
7. **重试退避**：`600ms × attempt` 线性退避可缓解瞬时抖动造成的连锁重试风暴。

[本节无需源码引用，为通用指导]

## 故障排查指南

### 网络中断 / 代理断流

**症状**：下载过程中出现错误解码响应体（`error decoding response body`），日志中出现“网络连接在传输中中断”。

**根因**：proxy 或 CDN 在传输中途掐断连接。

**处理方式**：

- `friendly_download_error` 会识别 decode 错误，返回友好消息；
- `download_bytes_retry` 会按 `DOWNLOAD_ATTEMPTS = 3` 重试；
- `try_download_stream` 会将 `network/decode` 错误归类为 `Retryable`，从而触发线性退避后的再次请求。

**定位方法**：

1. 查看报错信息是否包含 “下载超时” 或 “网络连接在传输中中断”；
2. 确认是否使用了自定义代理，必要时切换为直连或改用官方下载源；
3. 观察 `download_all` 的 `{current}/{total}` 进度是否卡在某个特定文件名上，该文件所在 URL 即为问题入口。

**本节来源**
- [lib.rs:1570-1600](file://src-tauri/src/lib.rs#L1570-L1600)
- [launch.rs:799-882](file://src-tauri/src/launch.rs#L799-L882)

### 校验不符（SHA-1 / SHA-512）

**症状**：日志中出现 “SHA-1 校验失败” 或 “SHA-512 校验失败”。

**根因**：远端返回的数据与清单哈希不一致。

**处理方式**：

- 在 `try_download_stream` 中：发现不符则 `fs::remove_file(&part_path)` 删除残片，返回 `Retryable`，外层会继续换候选 URL；
- 在 `download_pack_file` 中：先判 SHA-512（存在时），再判 SHA-1，不符则 `last_error` 并继续下一个地址；
- 在 `verified_modrinth_bytes` 中：同理优先 SHA-512，再 SHA-1，失败则 `continue` 切换到下一个候选。

**定位方法**：

1. 确定失败的条目类别（client.jar / library / asset / logging / pack file）；
2. 如果是整合包文件，检查 URL 是否在 `allowed_pack_host` 白名单之外，这会导致“来源不在白名单”而非校验失败；
3. 如果是 Modrinth，可切换到自建 `/modrinth-cdn/` 反代（由 `modrinth_download_candidates` 自动完成）。

**本节来源**
- [launch.rs:710-728](file://src-tauri/src/launch.rs#L710-L728)
- [packs.rs:130-156](file://src-tauri/src/packs.rs#L130-L156)
- [lib.rs:1788-1805](file://src-tauri/src/lib.rs#L1788-L1805)

### URL 不可用

**症状**：日志中出现 “HTTP 404”“下载地址无效”“下载失败：…（…）” 或 “整合包文件下载失败：…”。

**根因**：原始 URL 失效或被墙/限速，且候选镜像也未成功。

**处理方式**：

- `candidates` 会自动把 BMCLAPI 或官方镜像纳入候选，依次尝试；
- `try_download_stream` 遇到 `4xx` 作为 **Terminal** 直接返回，不再重试，但外层仍会继续尝试下一个候选；
- `download_pack_file` 会依次尝试所有地址，直到全部失败才汇总 `last_error` 返回错误；
- `download_bytes_retry` 在穷尽 attempts 后汇总最后一次错误。

**定位方法**：

1. 看错误字符串里括号内的最后一项，即最后失败的 URL 描述；
2. 若是 `download_one` 的最终报错，说明所有候选均已失败；
3. 对于 Modrinth / CF，确认 URL scheme 是否为 `https`，且 host 是否通过对应校验函数；
4. 对于整合包文件，核对 `allowed_pack_host` 白名单。

**本节来源**
- [launch.rs:680-700](file://src-tauri/src/launch.rs#L680-L700)
- [launch.rs:760-798](file://src-tauri/src/launch.rs#L760-L798)
- [packs.rs:100-160](file://src-tauri/src/packs.rs#L100-L160)

### 下载目录布局示意

```mermaid
graph LR
    GAME["game root<br/>instance.directory"] --> VERSIONS["versions/<id>/"]
    GAME --> LIBRARIES["libraries/"]
    GAME --> RESOURCES["resources/"]
    GAME --> VIRTUAL["virtual/legacy/"]
    GAME --> LOGCFG["log_configs/*.xml"]
    GAME --> SAVES["saves/<world>/"]
    VERSIONS --> CLIENTJ["client.jar"]
    VERSIONS --> VERJSON["version.json"]
    LIBRARIES --> MAVEN["maven 目录树"]
    RESOURCES --> OBJDIR["objects/<h0><h1>/"]
    LIBRARIES --> NDIR["natives/version/"]
    NDIR --> MARKER[".aurora-natives"]
```

**本节来源**
- [launch.rs:1237-1448](file://src-tauri/src/launch.rs#L1237-L1448)

### 下载管线完整调用流程图

```mermaid
flowchart TD
    A(["解析清单"]) --> B["组装 DownloadItem 列表"]
    B --> C["下载阶段"]
    C --> D{"pipeline 分支"}
    D -->|Native| E["先单取 AssetIndex"]
    D -->|Compat| F["主批次一并下载"]
    E --> G["解析索引 build_asset_items"]
    F --> H["后续根据索引补齐 Assets Object"]
    G --> I["download_all 并发派发"]
    H --> I
    I --> J["每个 item 走 download_one"]
    J --> K["candidates 生成候选 URL"]
    K --> L["download_streaming 三次退避"]
    L --> M["try_download_stream 逐 chunk"]
    M --> N["sha1::Digest 增量校验"]
    N --> O{"通过?"}
    O -->|否| P["删除 .aurora.part 并重试"]
    P --> K
    O -->|是| Q["rename 原子落盘"]
    Q --> R(["归档写入"])
```

**图表来源**
- [launch.rs:1237-1448](file://src-tauri/src/launch.rs#L1237-L1448)
- [launch.rs:799-882](file://src-tauri/src/launch.rs#L799-L882)
- [launch.rs:657-730](file://src-tauri/src/launch.rs#L657-L730)

## 结论

Aurora Launcher 的下载子系统围绕 `DownloadItem` 这一个最小单元构建了清晰的管道：

- **结构化**：五大条目通过 `prepare` 顺序收集，形成统一的 `Vec<DownloadItem>`；
- **高并发**：`futures::stream::iter` + `buffer_unordered(concurrency=16)` 让网络 I/O 充分重叠；
- **强校验**：`try_download_stream` 边写边算 `sha1::Digest`，失败即删残片重试；
- **可回退**：`candidates` 与 `modrinth_download_candidates` 提供镜像/自建反代多地址回退，并在校验链上支持 SHA-512 优先、SHA-1 兜底；
- **安全底线**：`download_pack_file` 使用白名单严格限定合法 host，`write_atomic` 保证无半成品落盘；
- **体验细节**：`DOWNLOAD_ATTEMPTS` 控制重试上限，`hide_console` 屏蔽子进程控制台输出，友好错误文案帮助快速定位。

同时需要注意，当前实现尚未利用 `File::create` 配合 `seek` 做真正的断点续传，而是以「重试 + 候选切换」方式恢复。若未来需要提升大文件在网络中断下的恢复效率，可在 `try_download_stream` 中引入断点偏移与 `seek` 续写能力。

[本节为总结性内容，无需源码引用]

## 附录

### 常量与工具一览

| 名称 | 位置 | 值/行为 |
| --- | --- | --- |
| `DOWNLOAD_ATTEMPTS` | [lib.rs:1563](file://src-tauri/src/lib.rs#L1563) | `3` |
| `DownloadFail::Terminal` / `Retryable` | [launch.rs:640-645](file://src-tauri/src/launch.rs#L640-L645) | 区分确定性失败与可重试错误 |
| `concurrency = 16`（Native） | [launch.rs:815-830](file://src-tauri/src/launch.rs#L815-L830) | 原生管线默认并发度 |
| `MODRINTH_MIRROR_URL_CDN` | [lib.rs:1766](file://src-tauri/src/lib.rs#L1766) | 自建反代 base |
| `write_atomic(tmp -> rename)` | [lib.rs:1704-1711](file://src-tauri/src/lib.rs#L1704-L1711) | 原子落盘约定 |
| `allowed_pack_host` | [packs.rs:104-113](file://src-tauri/src/packs.rs#L104-L113) | 白名单 host 检查 |

### 依赖声明摘要

`Cargo.toml` 中与下载与校验相关的依赖：

- `reqwest = { ..., features = ["json", "rustls-tls", "stream"] }` —— 启用 `chunk()` 流式读取；
- `sha1 = "0.10"` —— SHA-1 增量计算；
- `sha2 = "0.10"` —— SHA-512 计算；
- `hex = "0.4"` —— 十六进制编解码；
- `futures = "0.3"` —— `stream::iter` 与 `buffer_unordered`；
- `zip = "4"` / `flate2 = { ..., features = ["rust_backend"] }` —— 整合包解析与解压。

**本节来源**
- [Cargo.toml:22-36](file://src-tauri/Cargo.toml#L22-L36)