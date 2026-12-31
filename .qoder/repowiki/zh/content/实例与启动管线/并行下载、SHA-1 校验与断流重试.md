# 并行下载、SHA-1 校验与断流重试

<cite>
**本文档引用的文件**
- [lib.rs](file://src-tauri/src/lib.rs)
- [launch.rs](file://src-tauri/src/launch.rs)
- [packs.rs](file://src-tauri/src/packs.rs)
- [runtime.rs](file://src-tauri/src/runtime.rs)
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

Aurora Minecraft Launcher（`aurora-launcher`）在启动流程中需要下载大量文件，包括版本清单、Maven 库、客户端 JAR、资源对象以及日志配置文件等。这些文件数量多、体积各异，且来源可能来自官方 Mojang 镜像、社区加速镜像或 Modrinth / CurseForge。为兼顾速度与安全，launcher 实现了“并行下载 + SHA-1 实时增量校验 + 断流自动重试”的下载管线，并在资源模组场景下引入了基于 `Range` 的断点续传。

本技术设计文档聚焦以下目标：

- 说明 `DownloadItem` 数据结构（`url`、`path`、`sha1`、`size`）及其在并发流水线中的角色；
- 说明基于 `futures::stream::StreamExt` 实现的并发度控制（原生管线默认 **16**）；
- 梳理五类条目（Library/artifact、AssetIndex、Assets Object、Logging File、client.jar）各自收集清单的时序；
- 解析专用 `resource_client` / `download_resource_with` / `try_download_resource` 管线中 `.aurora.part` 的分片写入与 `Range: bytes=start-` 断点续传实现；
- 每块到达时用 `sha1::Digest` / `sha2::Sha512` 进行实时增量校验并与清单比对，失败则删除残片并重试；
- 说明重试次数由 `DOWNLOAD_ATTEMPTS` 控制、异常信息经 `friendly_download_error` 转成友好提示、外部命令输出经 `hide_console` 隐藏控制台输出的机制；
- 说明整合包场景（`packs.rs` 的 `download_pack_file`）使用多地址回退白名单与 SHA-512 / SHA-1 校验；
- 给出完整调用流程图、下载目录布局示意，以及常见失败场景的定位方法。

## 项目结构

与下载管线直接相关的 Rust 源码集中在 `src-tauri/src/` 下：

| 文件 | 职责 |
| --- | --- |
| [lib.rs](file://src-tauri/src/lib.rs) | `DOWNLOAD_ATTEMPTS`、`friendly_download_error`、`stream_response_body`、`download_bytes_retry`、`resource_client`、`download_resource_with`、`try_download_resource`、`download_curseforge_resource`、`write_atomic`、`hide_console` |
| [launch.rs](file://src-tauri/src/launch.rs) | 启动准备、`prepare` 流水线、`DownloadItem`、`download_all`、`download_one`、`download_streaming`、`try_download_stream`、候选 URL 生成、`part_path` 临时文件命名 |
| [packs.rs](file://src-tauri/src/packs.rs) | `.mrpack` / CurseForge 打包导入、`download_pack_file`、`allowed_pack_host` 白名单、`safe_relative` 安全检查 |
| [runtime.rs](file://src-tauri/src/runtime.rs) | 内置 Java 运行时清单解析与 `plan` 产出 `DownloadItem`，并调用 `launch::download_all` |
| [Cargo.toml](file://src-tauri/Cargo.toml) | 声明 `reqwest` 的 `stream` 特性、`sha1`/`sha2`、`hex`、`futures`、`zip` 等依赖 |

```mermaid
graph TB
    subgraph "启动准备层"
        PREP["prepare<br/>组装 DownloadItem 列表"]
        CLIENT["reqwest Client<br/>user_agent + timeout / proxy"]
    end

    subgraph "启动下载管线（Native / Compat）"
        CANDIDATES["candidates<br/>URL 生成与镜像映射"]
        BATCH["download_all<br/>buffer_unordered(concurrency)"]
        ONE["download_one<br/>候选轮询"]
        STREAM["download_streaming<br/>线性退避重试"]
        TRY["try_download_stream<br/>chunk 循环 + SHA-1"]
    end

    subgraph "资源下载管线（模组 / 光影 / 资源包）"
        RCLIENT["resource_client<br/>连接超时 15s / 读空闲 30s"]
        DLW["download_resource_with<br/>上限 2 GiB + 已存在复用"]
        TRYR["try_download_resource<br/>Range 续传 + 双哈希"]
        CFCF["download_curseforge_resource<br/>白名单 + Sha1 期望"]
    end

    subgraph "通用辅助"
        RETRY["download_bytes_retry"]
        VERIFY["verified_modrinth_bytes / verified_curseforge_bytes"]
        ATOMIC["write_atomic"]
        PACKS["download_pack_file<br/>白名单 + SHA-512/SHA-1"]
    end

    PREP --> BATCH
    CLIENT --> BATCH
    BATCH --> ONE
    ONE --> CANDIDATES
    ONE --> STREAM
    STREAM --> TRY
    TRY --> ATOMIC
    RCLIENT --> DLW
    DLW --> TRYR
    TRYR --> CFCF
    CFCF --> ATOMIC
    BATCH --> RETRY
    RETRY --> VERIFY
    PACKS --> ATOMIC
```

**图表来源**
- [launch.rs:685-915](file://src-tauri/src/launch.rs#L685-L915)
- [lib.rs:1560-2000](file://src-tauri/src/lib.rs#L1560-L2000)
- [packs.rs:82-160](file://src-tauri/src/packs.rs#L82-L160)

**本节来源**
- [lib.rs:1530-2000](file://src-tauri/src/lib.rs#L1530-L2000)
- [launch.rs:640-915](file://src-tauri/src/launch.rs#L640-L915)
- [packs.rs:70-200](file://src-tauri/src/packs.rs#L70-L200)
- [runtime.rs:238-435](file://src-tauri/src/runtime.rs#L238-L435)
- [Cargo.toml:22-36](file://src-tauri/Cargo.toml#L22-L36)

## 核心组件

### DownloadItem 结构体

`DownloadItem` 是整条启动下载管线的最小可调度单元，定义在 [launch.rs](file://src-tauri/src/launch.rs)。它的可见性已从内部私有改为 `pub(crate)`，以便 [runtime.rs](file://src-tauri/src/runtime.rs) 直接构造并使用，这是两者共享下载原语的公开契约——`runtime::plan` 同样产出 `DownloadItem` 交给 `launch::download_all` 执行。

| 字段 | 类型 | 含义 |
| --- | --- | --- |
| url | String | 下载地址（可能来自 Manifest、索引 JSON、版本 JSON） |
| path | PathBuf | 落盘目标路径（最终会被 `part_path(&path)` 重命名后的同名 `.aurora.part` 原子覆盖） |
| sha1 | Option<String> | 期望的 SHA-1 十六进制串，`None` 表示跳过校验 |
| size | u64 | 期望字节数，`0` 表示未知大小 |

该结构在 `build_asset_items`、`prepare`、`runtime::plan` 等处被构造，随后被统一交给 `download_all` → `download_one` → `download_streaming` → `try_download_stream` 处理。注意其 `size` 字段为 `u64`（而非 `Option<u64>`），下游 `try_download_stream` 以 `item.size > 0` 判断是否做长度校验。

**本节来源**
- [launch.rs:206-211](file://src-tauri/src/launch.rs#L206-L211)
- [launch.rs:1237-1448](file://src-tauri/src/launch.rs#L1237-L1448)
- [runtime.rs:240-260](file://src-tauri/src/runtime.rs#L240-L260)

### 临时文件命名约定 part_path

旧版描述写作 `item.path.with_extension("aurora.part")`，本轮已由辅助函数 `part_path(target: &Path) -> PathBuf` 取代。其语义要点：

- 保留原后缀：对 `bin/java.exe` 得到 `bin/java.exe.aurora.part`，对 `bin/java.dll` 得到 `bin/java.dll.aurora.part`；
- 若直接使用 `with_extension`，同主名的 `java.exe` 与 `java.dll` 都会被映射为 `bin/java.aurora.part`，导致并行下载时先完成的一方 rename 走临时文件后，另一方报 `os error 2`（内置运行时清单里正好有这 5 对同名文件）。

因此所有临时路径都通过 `part_path(&item.path)` 计算，并在成功时 `fs::rename(&part, &item.path)` 完成原子落盘。

**本节来源**
- [launch.rs:689-695](file://src-tauri/src/launch.rs#L689-L695)
- [launch.rs:697-732](file://src-tauri/src/launch.rs#L697-L732)

### 原子写入约定

`write_atomic(tmp -> rename)` 的实现约定是：**先写同名的 `.aurora.part` 文件，再 `rename` 覆盖目标**。`rename` 前文件不可见，避免读半截数据。

在 `try_download_stream` 中，临时路径统一通过 `part_path(&item.path)` 获取；校验通过后执行 `fs::rename(&part, &item.path)` 使其可见。在 `download_pack_file` 中也通过 `crate::write_atomic` 保证落盘原子性。这是「无半成品落盘」的关键保证。

**本节来源**
- [lib.rs:1996-2000](file://src-tauri/src/lib.rs#L1996-L2000)
- [launch.rs:689-732](file://src-tauri/src/launch.rs#L689-L732)
- [packs.rs:140-152](file://src-tauri/src/packs.rs#L140-L152)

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
    BUF --> TASK[\"下载一个 item\"]
    TASK --> DONE["done.fetch_add(1)<br/>count % 25 == 0 则 report"]
    DONE --> FINISH{"是否所有 task 完成"}
    FINISH -->|否| TASK
    FINISH -->|是| COLLECT["collect Vec<Result>"]
    COLLECT --> FOR_EACH["对结果逐一 ? 传播错误"]
    FOR_EACH --> END(["返回 Result<(), String>"])
```

**图表来源**
- [launch.rs:833-882](file://src-tauri/src/launch.rs#L833-L882)

**本节来源**
- [launch.rs:833-882](file://src-tauri/src/launch.rs#L833-L882)

### 重试上限 DOWNLOAD_ATTEMPTS

[lib.rs](file://src-tauri/src/lib.rs) 中以常量形式暴露重试上限：

| 常量 | 值 | 作用范围 |
| --- | --- | --- |
| `DOWNLOAD_ATTEMPTS` | `3` | `download_bytes_retry`、`download_resource_with`（逐 URL）、加载器下载、Modrinth/CF 下载等通用路径 |

此外，`download_streaming` 内部对单个 URL 硬编码了 **3 次**线性退避重试，退避间隔为 `600ms × attempt`。

**本节来源**
- [lib.rs:1597](file://src-tauri/src/lib.rs#L1597)
- [launch.rs:661-680](file://src-tauri/src/launch.rs#L661-L680)

## 架构总览

下图展示从“解析清单”到“归档写入”的完整调用链。`prepare` 负责构建 `DownloadItem` 列表，`download_all` 负责并发调度，`download_one` 负责候选 URL 轮询，`download_streaming` / `try_download_stream` 负责流式分块与校验。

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
        Try->>Fs: "part_path(&item.path) 创建 .aurora.part"
        loop "response.chunk()"
            Try->>Hash: "hasher.update(chunk)"
            Try->>Fs: "file.write_all(chunk)"
        end
        Try->>Hash: "hasher.finalize()"
        Try->>Fs: "fs::rename(part_path -> item.path)"
    end
    One-->>All: "Ok(true)"
    All-->>Caller: "Result<(), String>"
```

**图表来源**
- [launch.rs:685-915](file://src-tauri/src/launch.rs#L685-L915)

## 关键组件详解

### 组件 A：启动管线下载流式分块与 SHA-1 增量校验

`try_download_stream` 是原生管线单 URL 下载原语，其处理逻辑如下：

1. 发起 `GET` 请求；
2. 状态码非 2xx 时区分：`4xx` 标记为 **Terminal**（终止重试），其他为 **Retryable**；
3. 以 `part_path(&item.path)` 打开临时文件；
4. 创建 `Sha1::new()`，逐块调用 `hasher.update(&chunk)` 并同时写入文件；
5. 流结束后检查 `size` 与 `sha1`，任一不符则 `fs::remove_file(&part)` 删除残片并返回 `Retryable`；
6. 全部通过后 `fs::rename` 原子落盘。

`download_streaming` 在外层包裹三层尝试，每次之间执行 `600ms × attempt` 的线性退避；`DownloadFail::Retryable` 会收集错误信息并在穷尽后向上返回。

```mermaid
flowchart TD
    ENTRY(["try_download_stream 入口"]) --> GET["GET url"]
    GET --> STATUS{"status.is_success()?"}
    STATUS -->|否| DECIDE{"4xx 属于 (400..500)?"}
    DECIDE -->|是| TERM["DownloadFail::Terminal"]
    DECIDE -->|否| RET["DownloadFail::Retryable"]
    STATUS -->|是| PART["part = part_path(&item.path)<br/>create_dir_all(parent)"]
    PART --> OPEN["File::create(part)"]
    OPEN --> LOOP["loop response.chunk()"]
    LOOP --> UPDATE["hasher.update(chunk)<br/>downloaded += len<br/>file.write_all"]
    UPDATE --> MORE{"chunk 为空?"}
    MORE -->|否| LOOP
    MORE -->|是| SIZECHK{"size > 0 && downloaded != size?"}
    SIZECHK -->|是| DEL1["删除 part<br/>返回 Retryable"]
    SIZECHK -->|否| HASHCHK{"有期望 sha1?"}
    HASHCHK -->|是| CMP{"实际 == 期望?"}
    CMP -->|否| DEL2["删除 part<br/>返回 Retryable"]
    CMP -->|是| RENAME["fs::rename(part -> item.path)"]
    HASHCHK -->|否| RENAME
    RENAME --> OK(["Ok(())"])
    DEL1 --> RET
    DEL2 --> RET
    TERM --> FAIL(["上层继续换候选"])
```

**图表来源**
- [launch.rs:697-732](file://src-tauri/src/launch.rs#L697-L732)

**本节来源**
- [launch.rs:697-732](file://src-tauri/src/launch.rs#L697-L732)
- [launch.rs:667-732](file://src-tauri/src/launch.rs#L667-L732)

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
- [launch.rs:556-650](file://src-tauri/src/launch.rs#L556-L650)

### 组件 D：资源下载专用管线（resource_client / download_resource_with / try_download_resource）

旧版通用下载路径已被专用的 `resource_client` + `download_resource_with` + `try_download_resource` 管线取代，主要面向模组、光影、资源包等文件的受保护下载。

#### resource_client：专用客户端与连接超时

`resource_client` 仅设置：

- 连接超时 `connect_timeout` = **15 s**；
- 读取空闲超时 `read_timeout` = **30 s**；
- 不设置整请求总时长，避免慢速国际链路中途被掐断大文件；
- 代理仍走 `normalized_proxy(&read_settings(app).proxy)`。

#### 安全上限与已存在短路

`download_resource_with` 首先做两项快速判断：

1. `expected_size > 2 * 1024 * 1024 * 1024`（即 2 GiB）时直接报错“文件超过 2 GiB 安全上限”，整体安全上限由原来的 512 MiB 提升；
2. 若目标文件已存在，且 `expected_size > 0` 且文件大小命中预期，再通过 `resource_hash_matches(target, hash)` 比较 SHA-1 或 SHA-512，命中则直接复用，避免多实例重复下载。

#### Range 断点续传与部分回退

`try_download_resource` 的核心续传流程：

1. 从 `fs::metadata(part)` 获取 `.aurora.part` 已有长度作为 `resume_from`；若该长度已超过 `expected_size`，则删除 part 并从 0 重新开始；
2. 若 `resume_from > 0`，附加请求头 `Range: bytes={resume_from}-`；
3. 收到 `RANGE_NOT_SATISFIABLE` 时删除 part 并以 `ResourceFail::Retryable("断点续传位置失效，重新下载")` 回退；
4. 若非 2xx 状态，`4xx` 标记为 **Terminal**，否则为 **Retryable**；
5. 服务器可能忽略 Range 返回 200，或返回与请求不一致的 206 区间。此时根据 `Content-Range: bytes start-end/total` 首字节校验是否等于期望偏移，不等则关闭 `append`，改为全量写入；
6. 续传路径下先把已有 part 的字节累计进两个哈希构造器（`sha1::Sha1::new()` / `sha2::Sha512::new()`），再 `OpenOptions::new().append(true).open(part)` 追加写入；
7. 每次写入后累加 `written`，超出预期大小时立即删除 part 并报“文件大小超出预期”；每 262 KiB 发射一次 `resource-progress`；
8. 流结束后要求 `written == expected_size`，再用 `sha1::Digest` 或 `sha2::Sha512`（取决于 `ResourceHash`）做最终哈希比对，失败则删除 part。

#### URL 候选与重试粒度

`download_resource_with` 外层遍历 `&[String]` 候选 URL 列表（Modrinth 会传入官方 CDN + 自建镜像两源），内层对每个 URL 最多 `DOWNLOAD_ATTEMPTS`（值=3）次，间隔 $600\text{ms} \times \text{attempt}$。错误分为 `ResourceFail::Terminal` 与 `ResourceFail::Retryable` 两类：前者跳出该 URL 的候选循环继续下一个 URL，后者保留 `last_error` 继续同一个 URL 的下一次重试。

```mermaid
flowchart TD
    DLW(["download_resource_with 入口"]) --> LIMIT{"expected_size > 2 GiB?"}
    LIMIT -->|是| ERR1(["Err 文件超过 2 GiB 安全上限"])
    LIMIT -->|否| EXISTS{"target.is_file()<br/>且 size 命中?"}
    EXISTS -->|是| HASHMATCH{"resource_hash_matches?<br/>SHA-1 或 SHA-512"}
    HASHMATCH -->|是| PROGRESS["on_progress(total,total)<br/>直接返回 Ok"]
    HASHMATCH -->|否| MKDIR["create_dir_all(parent)"]
    EXISTS -->|否| MKDIR
    MKDIR --> PART["part = target.with_extension('aurora.part')<br/>resume_from = metadata.len()"]
    PART --> ITER_URL["遍历 urls"]
    ITER_URL --> ITER_ATT["for attempt in 1..=DOWNLOAD_ATTEMPTS"]
    ITER_ATT --> CALL["try_download_resource(...)"]
    CALL --> RES{"返回值?"}
    RES -->|Ok| RENAME["fs::rename(part, target)<br/>on_progress(total,total)"]
    RES -->|Terminal| NEXTURL["last_error = message<br/>break 退出 attempt 循环"]
    RES -->|Retryable| NEXTATT["last_error = message<br/>继续下一次 attempt"]
    RENAME --> OK(["返回 Ok"])
    NEXTURL --> ITER_ATT
    NEXTATT --> ITER_ATT
    ITER_ATT --> NEXTURL
    NEXTURL --> NEXTURL2{"是否还有 URL"}
    NEXTURL2 -->|是| ITER_URL
    NEXTURL2 -->|否| FINALERR(["Err label 失败（已尝试全部下载源）：last_error"])
```

**图表来源**
- [lib.rs:1640-1920](file://src-tauri/src/lib.rs#L1640-L1920)

**本节来源**
- [lib.rs:1599-1615](file://src-tauri/src/lib.rs#L1599-L1615)
- [lib.rs:1640-1920](file://src-tauri/src/lib.rs#L1640-L1920)

### 组件 E：CurseForge 受保护下载

`download_curseforge_resource` 的流程：

1. 从 `file.download_url` 取出直链，解析失败报“下载地址无效”；
2. 经 `is_allowed_curseforge_download_url` 校验 host 必须是 `https://forgecdn.net` 或其子域；
3. 若 `file.sha1` 非空则构造 `ResourceHash::Sha1`，否则为 `ResourceHash::None`；
4. 委托 `download_resource` → `download_resource_with` → `try_download_resource` 完成带 Range 续传的下载与校验。

**本节来源**
- [lib.rs:1922-1995](file://src-tauri/src/lib.rs#L1922-L1995)

### 组件 F：整合包文件下载 download_pack_file

[pkcs.rs](file://src-tauri/src/packs.rs) 的 `download_pack_file` 针对整合包内文件做了特殊处理：

1. 若目标已存在且 `size > 0`，先比较文件大小，相等则直接跳过；
2. 遍历 `urls` 数组，逐个尝试；
3. 每个 URL 先解析，再经 `allowed_pack_host` 白名单检查；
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

### 组件 G：隐藏控制台输出

`hide_console` 在 [lib.rs](file://src-tauri/src/lib.rs) 中提供，用于把外部命令的 stdout/stderr 重定向，从而不向终端打印子进程日志。它被多个启动相关的位置使用（如 `launch.rs` 中的 JVM 启动、`multiplayer.rs` 等），以保证后台运行时的控制台整洁。

**本节来源**
- [lib.rs:926-940](file://src-tauri/src/lib.rs#L926-L940)

### 旧实现与新实现的差异对比

下表对比旧的通用下载路径 `verified_bytes_streaming` + `download_bytes_retry` 与新的专用资源下载路径 `download_resource_with` + `try_download_resource` 的行为差异：

| 关注点 | 旧实现（`verified_bytes_streaming` / `download_bytes_retry`） | 新实现（`download_resource_with` / `try_download_resource`） |
| --- | --- | --- |
| 客户端 | 由调用方传递 `reqwest::Client`，常见为公共客户端 | `resource_client` 专用客户端，连接超时 15 s + 读空闲 30 s，不设整请求总时长 |
| 安全上限 | 512 MiB | 2 GiB |
| 已存在文件 | 无快速跳过（除非调用方显式判断） | 大小命中 + `resource_hash_matches`（SHA-1 或 SHA-512）命中则复用，避免多实例重复下载 |
| 续传能力 | 每次从头重新请求，不记录 `resume_from` | 使用 `.aurora.part` + `Range: bytes=start-`，收到 206 时按 `Content-Range` 首字节校验是否等于期望偏移 |
| 服务端不支持 Range | 未声明降级策略，等同于重新下载 | 返回 200 且不满足 `Content-Range` 起始偏移时，关闭 `append`，改回全量写入 |
| 哈希算法 | 仅 `sha1::Digest` | 同时维护 `sha1::Sha1` 与 `sha2::Sha512`，按 `ResourceHash` 选择校验 |
| 续传前的哈希补齐 | 不适用 | 续传路径先将已有 part 的字节 `update` 进两个哈希构造器 |
| 分片写入粒度 | `stream_response_body` 每 262 KiB 上报一次 | `try_download_resource` 同样按 262 KiB 发射 `resource-progress` |
| 候选 URL 重试范围 | 调用方组织候选，`download_bytes_retry` 对同一 URL 重试 | 外层遍历 `&[String]` 候选列表，每个 URL 内层最多 `DOWNLOAD_ATTEMPTS = 3` |
| 错误分类 | 仅 `DownloadFail` / 字符串错误 | `ResourceFail::Terminal`（直接跳出 URL 循环）与 `ResourceFail::Retryable`（换下一个 URL） |
| 文件名与进度 | 由调用方控制 | 通过 `emit_resource_progress` 携带 `filename` |

**本节来源**
- [lib.rs:1599-1615](file://src-tauri/src/lib.rs#L1599-L1615)
- [lib.rs:1640-1920](file://src-tauri/src/lib.rs#L1640-L1920)

### 组件 H：断点续传的现状说明

当前 `try_download_stream`（启动管线）仍然每次均从头重新发起请求，并用 `File::create` 每次从零开始写入临时文件，尚未利用 `seek` 做真正的断点续传。也就是说：

- `File::create` 会每次清空 `.aurora.part`，不保留上次进度；
- 没有使用 `std::io::Seek` / `seek(SeekFrom::Start(...))` 做断点续传；
- 真正的断线恢复依靠「重试 + 下一个候选 URL」完成，而非文件位置续写；
- 需要说明的是，专用的 `try_download_resource`（资源管线）已经实现了基于 `.aurora.part` 的 `Range` 续传，缺失的是“服务端不声明 Range 时的降级策略”这一场景——当服务器忽略 Range 返回 200 或 `Content-Range` 首字节与期望偏移不一致时，代码会回退到全量写入，而不是再次发送 Range 请求。若未来需要在启动管线也引入断点续传，应在 `try_download_stream` 中改为 `OpenOptions::new().write(true).create(false).open()` 获取句柄并 `seek`，或在下载失败后记录偏移量配合 `Content-Range` 续传。

**本节来源**
- [launch.rs:697-732](file://src-tauri/src/launch.rs#L697-L732)
- [lib.rs:1800-1920](file://src-tauri/src/lib.rs#L1800-L1920)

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

    class ResourceHash {
        <<enum>>
        +None
        +Sha1(String)
        +Sha512(String)
    }

    VersionJson --> DownloadItem : "produce"
    AssetObjects --> DownloadItem : "produce"
    MrpackFile --> DownloadItem : "consume via download_pack_file"
    CfManifest --> DownloadItem : "consumed by import_curseforge"
    DownloadItem --> Sha1 : "incremental digest"
    ResourceHash --> Sha1 : "select algorithm"
    ResourceHash --> Sha512 : "select algorithm"
```

**图表来源**
- [launch.rs:206-211](file://src-tauri/src/launch.rs#L206-L211)
- [launch.rs:187-206](file://src-tauri/src/launch.rs#L187-L206)
- [packs.rs:38-62](file://src-tauri/src/packs.rs#L38-L62)
- [lib.rs:1600-1615](file://src-tauri/src/lib.rs#L1600-L1615)

### 模块间依赖要点

| 上游模块 | 下游模块 | 传递内容 |
| --- | --- | --- |
| [launch.rs](file://src-tauri/src/launch.rs) | [lib.rs](file://src-tauri/src/lib.rs) | `write_atomic`、`DOWNLOAD_ATTEMPTS`、`hide_console` |
| [packs.rs](file://src-tauri/src/packs.rs) | [lib.rs](file://src-tauri/src/lib.rs) | `http_client`、`read_instances`、`safe_filename`、`write_atomic`、`DOWNLOAD_ATTEMPTS` |
| [lib.rs](file://src-tauri/src/lib.rs) | [launch.rs](file://src-tauri/src/launch.rs) | `DownloadFail`、`stream_response_body`、`download_bytes_retry` |
| [launch.rs](file://src-tauri/src/launch.rs) | [lib.rs](file://src-tauri/src/lib.rs) | `hide_console`（JVM 启动） |
| [runtime.rs](file://src-tauri/src/runtime.rs) | [launch.rs](file://src-tauri/src/launch.rs) | `DownloadItem`、`Pipeline`、`download_all`（启用并行下载计划） |

**本节来源**
- [launch.rs:1-915](file://src-tauri/src/launch.rs#L1-L915)
- [packs.rs:1-6](file://src-tauri/src/packs.rs#L1-L6)
- [runtime.rs:1-80](file://src-tauri/src/runtime.rs#L1-L80)
- [lib.rs:1530-2000](file://src-tauri/src/lib.rs#L1530-L2000)

## 性能考量

1. **并发瓶颈定位**：原生管线中注释明确指出「官方源文件小、数量多，瓶颈在请求数」，因此把并发度设为 **16**，并通过 `buffer_unordered` 让 I/O 重叠。
2. **BMCLAPI 限流适配**：BMCLAPI 节点存在限流，故降为 **6**，以避免被拒导致整体耗时上升。
3. **AssetIndex 前置**：原生管线先把 AssetIndex 单独下载（通常 < 1 MB），再批量拉取资源对象，减少阻塞。
4. **已有文件短路**：`download_one` 在开始前先检查本地文件是否存在且大小相符（`size > 0`）则直接返回；无 sha1 时只要文件存在也短路。
5. **进度上报节流**：每 25 个任务报告一次进度，避免高频 UI 刷新开销。
6. **临时文件写入**：边写边算 SHA-1 避免了两次全量扫描；`write_atomic` 的 `rename` 原子性减少了竞争窗口。
7. **重试退避**：`600ms × attempt` 线性退避可缓解瞬时抖动造成的连锁重试风暴。
8. **资源管线额外优化**：
   - `resource_client` 用 15 s 连接超时 + 30 s 读空闲超时替代固定整请求超时，降低慢速国际链路断流概率；
   - 目标文件大小命中 + 哈希命中时直接跳过，避免多实例重复下载；
   - Range 续传避免对同一文件的全量重传；
   - 安全上限提升至 2 GiB，支持更大的模组文件而不至于提前拒绝。

## 故障排查指南

### 网络中断 / 代理断流

**症状**：下载过程中出现错误解码响应体（`error decoding response body`），日志中出现“网络连接在传输中中断”。

**根因**：proxy 或 CDN 在传输中途掐断连接。

**处理方式**：

- `friendly_download_error` 会识别 decode 错误，返回友好消息；
- `download_bytes_retry` 会按 `DOWNLOAD_ATTEMPTS = 3` 重试；
- `try_download_stream` 会将 `network/decode` 错误归类为 `Retryable`，从而触发线性退避后的再次请求；
- 资源管线下 `try_download_resource` 会把 `Range` 续传位置失效（`RANGE_NOT_SATISFIABLE` 或不匹配的 `Content-Range`）视为 `Retryable`，从而删除 part 从头下载。

**定位方法**：

1. 查看报错信息是否包含 “下载超时” 或 “网络连接在传输中中断”；
2. 确认是否使用了自定义代理，必要时切换为直连或改用官方下载源；
3. 观察 `download_all` 的 `{current}/{total}` 进度是否卡在某个特定文件名上，该文件所在 URL 即为问题入口。

**本节来源**
- [lib.rs:1599-1605](file://src-tauri/src/lib.rs#L1599-L1605)
- [lib.rs:1725-1780](file://src-tauri/src/lib.rs#L1725-L1780)
- [launch.rs:833-882](file://src-tauri/src/launch.rs#L833-L882)

### 校验不符（SHA-1 / SHA-512）

**症状**：日志中出现 “SHA-1 校验失败” 或 “SHA-512 校验失败”。

**根因**：远端返回的数据与清单哈希不一致。

**处理方式**：

- 在 `try_download_stream` 中：发现不符则 `fs::remove_file(&part)` 删除残片，返回 `Retryable`，外层会继续换候选 URL；
- 在 `download_pack_file` 中：先判 SHA-512（存在时），再判 SHA-1，不符则 `last_error` 并继续下一个地址；
- 在资源管线 `try_download_resource` 中：`hash_ok` 判定失败会删除 part 并返回 `ResourceFail::Retryable("文件哈希校验失败")`；
- 在 `download_resource_with` 的已存在剪短路径中，`resource_hash_matches` 通过 `hex_digest_file(path, sha512)` 区分 SHA-1 / SHA-512，任意一种匹配即认为可用。

**定位方法**：

1. 确定失败的条目类别（client.jar / library / asset / logging / pack file）；
2. 如果是整合包文件，检查 URL 是否在 `allowed_pack_host` 白名单之外，这会导致“来源不在白名单”而非校验失败；
3. 对于资源模组，确认 `ResourceHash` 是按 `sha1` 还是 `sha512` 解析的。

**本节来源**
- [launch.rs:710-728](file://src-tauri/src/launch.rs#L710-L728)
- [lib.rs:1740-1900](file://src-tauri/src/lib.rs#L1740-L1900)
- [packs.rs:130-156](file://src-tauri/src/packs.rs#L130-L156)

### URL 不可用

**症状**：日志中出现 “HTTP 404”“下载地址无效”“下载失败：…（…）” 或 “整合包文件下载失败：…”。

**根因**：原始 URL 失效或被墙/限速，且候选镜像也未成功。

**处理方式**：

- `candidates` 会自动把 BMCLAPI 或官方镜像纳入候选，依次尝试；
- `try_download_stream` 遇到 `4xx` 作为 **Terminal** 直接返回，不再重试，但外层仍会继续尝试下一个候选；
- `download_pack_file` 会依次尝试所有地址，直到全部失败才汇总 `last_error` 返回错误；
- `download_bytes_retry` 在穷尽 attempts 后汇总最后一次错误；
- 资源管线 `download_resource_with` 会在穷尽所有 URL 与所有 `DOWNLOAD_ATTEMPTS` 后返回“已尝试全部下载源”的汇总错误。

**定位方法**：

1. 看错误字符串里括号内的最后一项，即最后失败的 URL 描述；
2. 若是 `download_one` 的最终报错，说明所有候选均已失败；
3. 对于 Modrinth / CF，确认 URL scheme 是否为 `https`，且 host 是否通过对应校验函数；
4. 对于整合包文件，核对 `allowed_pack_host` 白名单。

**本节来源**
- [launch.rs:697-700](file://src-tauri/src/launch.rs#L697-L700)
- [launch.rs:760-798](file://src-tauri/src/launch.rs#L760-L798)
- [lib.rs:1725-1900](file://src-tauri/src/lib.rs#L1725-L1900)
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
- [launch.rs:685-915](file://src-tauri/src/launch.rs#L685-L915)

## 结论

Aurora Launcher 的下载子系统围绕 `DownloadItem` 这一个最小单元构建了清晰的管道：

- **结构化**：五大条目通过 `prepare` 顺序收集，形成统一的 `Vec<DownloadItem>`；
- **高并发**：`futures::stream::iter` + `buffer_unordered(concurrency=16)` 让网络 I/O 充分重叠；
- **强校验**：`try_download_stream` 边写边算 `sha1::Digest`，失败即删残片重试；
- **可回退**：`candidates` 与资源管线的候选 URL 列表提供镜像/自建反代多地址回退，并在校验链上支持 SHA-512 优先、SHA-1 兜底；
- **安全底线**：`download_pack_file` 使用白名单严格限定合法 host，`write_atomic` 保证无半成品落盘，新资源管线将安全上限提升到 2 GiB；
- **体验细节**：`DOWNLOAD_ATTEMPTS` 控制重试上限，`friendly_download_error` 产出可读错误信息，`hide_console` 屏蔽子进程控制台输出。

本次更新特别修正了两处与实现不一致的描述：

1. **临时文件命名**：旧描述写的 `item.path.with_extension("aurora.part")` 已被 `part_path(&item.path)` 取代，其语义是“保留原后缀后拼接 `.aurora.part`”，即 `bin/java.exe` → `bin/java.exe.aurora.part`、`bin/java.dll` → `bin/java.dll.aurora.part`，避免同主名的 exe/dll 抢同一个临时文件并在 rename 时报 `os error 2`；
2. **访问权限约定**：`DownloadItem` 已由 launch.rs 内部私有改为 `pub(crate) struct DownloadItem { ... }`，供 runtime.rs 直接使用，这是两者共享下载原语的契约变化；同时 `download_all` 也已提升为 `pub(crate)`，enable parallel download plan from runtime.rs。

需要特别指出的是：下载实现已从通用的 `verified_bytes_streaming` + `download_bytes_retry` 演进为专用的 `resource_client` / `download_resource_with` / `try_download_resource` 管线，带来了更合理的连接/读空闲超时、已存在文件的大小+哈希快速跳过、以及基于 `.aurora.part` 与 `Range` 的断点续传。而传统的 `try_download_stream`（启动管线）目前仍未启用 Range 续传，续传能力主要由“重试 + 候选 URL 切换”承担；若未来需要同步该能力，可按 `try_download_resource` 的模式在 `try_download_stream` 中引入断点偏移与 `seek` 续写。

## 附录

### 常量与工具一览

| 名称 | 位置 | 值/行为 |
| --- | --- | --- |
| `DOWNLOAD_ATTEMPTS` | [lib.rs:1597](file://src-tauri/src/lib.rs#L1597) | `3` |
| `DownloadFail::Terminal` / `Retryable` | [launch.rs:640-645](file://src-tauri/src/launch.rs#L640-L645) | 区分确定性失败与可重试错误 |
| `ResourceHash::None` / `Sha1` / `Sha512` | [lib.rs:1600-1615](file://src-tauri/src/lib.rs#L1600-L1615) | 资源管线哈希模式 |
| `ResourceFail::Terminal` / `Retryable` | [lib.rs:1617-1629](file://src-tauri/src/lib.rs#L1617-L1629) | 资源管线失败分类 |
| `concurrency = 16`（Native） | [launch.rs:833-845](file://src-tauri/src/launch.rs#L833-L845) | 原生管线默认并发度 |
| `MODRINTH_MIRROR_URL_CDN` | [lib.rs:1766](file://src-tauri/src/lib.rs#L1766) | 自建反代 base |
| `resource_client` | [lib.rs:1565-1585](file://src-tauri/src/lib.rs#L1565-L1585) | 连接超时 15 s + 读空闲 30 s |
| `download_resource_with` | [lib.rs:1640-1724](file://src-tauri/src/lib.rs#L1640-L1724) | 上限 2 GiB + 已存在复用 + 候选轮询 |
| `try_download_resource` | [lib.rs:1726-1920](file://src-tauri/src/lib.rs#L1726-L1920) | Range 续传 + 双哈希 + 262 KiB 进度上报 |
| `write_atomic(tmp -> rename)` | [lib.rs:1996-2000](file://src-tauri/src/lib.rs#L1996-L2000) | 原子落盘约定 |
| `allowed_pack_host` | [packs.rs:82-94](file://src-tauri/src/packs.rs#L82-L94) | 白名单 host 检查 |
| `part_path(target)` | [launch.rs:689-695](file://src-tauri/src/launch.rs#L689-L695) | 保留原后缀的临时文件名 |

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