# Modrinth 集成（搜索与下载）

<cite>
**本文档引用的文件**
- [lib.rs](file://src-tauri/src/lib.rs)
- [moddb.rs](file://src-tauri/src/moddb.rs)
- [packs.rs](file://src-tauri/src/packs.rs)
</cite>

## 目录
1. [引言](#引言)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [详细组件分析](#详细组件分析)
6. [依赖关系分析](#依赖关系分析)
7. [性能考虑](#性能考虑)
8. [故障排除指南](#故障排除指南)
9. [结论](#结论)

## 引言

本文档梳理本启动器中 **Modrinth 资源库的搜索与下载集成实现**。该集成服务于“搜索模组”功能，需要同时满足以下目标：

- 对中文关键词提供**精准命中置顶**（通过自建中文名 → 英文名映射数据库反查 Modrinth）；
- 对英文关键词直接调用 Modrinth 官方/代理端点，走 `relevance` 相关性排序；
- 在镜像不可用、JSON 解析失败等异常场景下**自动回退到官方端点**，并把并发任务的失败收敛为空列表，交给上游兜底；
- 把搜索结果标准化为统一的 `SearchResult` 结构，并支持按 `project_id` 精确拉取版本列表与安装具体文件。

文档覆盖 `modrinth_search_candidates()` 候选地址生成、`search_modrinth()` 主搜索流程、`modrinth_hit_to_search_result()` 字段抽取、`precise_modrinth_hits()` 并发反查机制、`collect_english_names()` 去重与限量、类型误报降级处理（`modrinth_hit_matches_kind`），以及 `install_modrinth_file()` 的安装入口语义。

[本节不引用具体源文件]

## 项目结构

Modrinth 集成代码主要集中在 Tauri 后端的两个 Rust 源码文件中：

- `src-tauri/src/lib.rs`：负责搜索 URL 候选构建、Modrinth API 请求、结果映射、Modrinth 文件下载候选与安装入口。
- `src-tauri/src/moddb.rs`：维护“中文名 → 英文名 + 类型”的自建数据库，并提供精准反查（`precise_modrinth_hits`）与英文名收集（`collect_english_names`）。
- `src-tauri/src/packs.rs`：辅助整包安装（`.mrpack` / CurseForge Manifest）相关逻辑，包含 `allowed_pack_host` 白名单校验。

```mermaid
graph TB
    subgraph "搜索侧"
        LC["lib.rs<br/>search_modrinth"]
        MC["lib.rs<br/>modrinth_search_candidates"]
        PB["lib.rs<br/>modrinth_hit_to_search_result"]
    end
    subgraph "精准反查侧"
        MD["moddb.rs<br/>precise_modrinth_hits"]
        CE["moddb.rs<br/>collect_english_names"]
        NN["moddb.rs<br/>normalize_name"]
        MHK["lib.rs<br/>modrinth_hit_matches_kind"]
    end
    subgraph "下载侧"
        IDM["lib.rs<br/>install_modrinth_file"]
        VMB["lib.rs<br/>verified_modrinth_bytes"]
        MDC["lib.rs<br/>modrinth_download_candidates"]
        APL["packs.rs<br/>allowed_pack_host"]
    end
    LC --> MC
    LC --> MHK
    LC --> PB
    LC --> MD
    MD --> CE
    MD --> NN
    IDM --> VMB
    VMB --> MDC
    MDC --> APL
```

**图示来源**
- [lib.rs:1019-1031](file://src-tauri/src/lib.rs#L1019-L1031)
- [lib.rs:1117-1145](file://src-tauri/src/lib.rs#L1117-L1145)
- [lib.rs:1152-1220](file://src-tauri/src/lib.rs#L1152-L1220)
- [moddb.rs:296-420](file://src-tauri/src/moddb.rs#L296-L420)
- [packs.rs:100-120](file://src-tauri/src/packs.rs#L100-L120)

**小节来源**
- [lib.rs:1010-1150](file://src-tauri/src/lib.rs#L1010-L1150)
- [moddb.rs:1-40](file://src-tauri/src/moddb.rs#L1-L40)
- [packs.rs:1-30](file://src-tauri/src/packs.rs#L1-L30)

## 核心组件

| 组件 | 所在文件 | 职责 |
|---|---|---|
| `modrinth_search_candidates()` | lib.rs | 根据查询是否含中日韩文，生成 Modrinth 搜索 URL 候选列表 |
| `search_modrinth()` | lib.rs | 主搜索入口：并行执行精准反查与主搜索，合并去重 |
| `modrinth_hit_to_search_result()` | lib.rs | 将 Modrinth 单次命中对象映射为统一 `SearchResult` |
| `modrinth_hit_matches_kind()` | lib.rs | 判定一次命中是否与当前项目类型匹配（用于数据包误报放行） |
| `precise_modrinth_hits()` | moddb.rs | 并发反查英文名称，最多 8 个请求，每个 8s 超时，顺序归并去重 |
| `collect_english_names()` | moddb.rs | 从精准匹配条目中提取并去重英文名，限制数量 |
| `install_modrinth_file()` | lib.rs | 校验 Modrinth 下载地址、下载并写入本地实例目录 |

**小节来源**
- [lib.rs:1019-1031](file://src-tauri/src/lib.rs#L1019-L1031)
- [lib.rs:1117-1145](file://src-tauri/src/lib.rs#L1117-L1145)
- [lib.rs:1152-1220](file://src-tauri/src/lib.rs#L1152-L1220)
- [moddb.rs:296-420](file://src-tauri/src/moddb.rs#L296-L420)

## 架构总览

下图展示了“搜索一个中文名（例如「背包」）」的完整数据流：候选地址生成、MC百科翻译索引、Modrinth 官方接口、自建 CN 反代、精准反查缓存，以及最终用户选择的具体版本文件安装。

```mermaid
sequenceDiagram
    participant UI as "前端搜索入口"
    participant SM as "search_modrinth<br/>lib.rs"
    participant Cands as "modrinth_search_candidates<br/>lib.rs"
    participant PCH as "precise_hits_cached<br/>lib.rs"
    participant MOD as "moddb::precise_modrinth_hits<br/>moddb.rs"
    participant API as "api.modrinth.com<br/>或自建反代"
    participant MAP as "modrinth_hit_to_search_result<br/>lib.rs"
    participant INST as "install_modrinth_file<br/>lib.rs"

    UI->>SM: search_modrinth("背包", project_type, version)
    SM->>Cands: modrinth_search_candidates("背包")
    Cands-->>SM: [MCIM 翻译索引, 自建反代, 官方端点]
    SM->>PCH: precise_hits_cached("背包")
    PCH->>MOD: 并发反查英文名（MAX_LOOKUPS=8，8s 超时）
    MOD->>API: GET /v2/search?query=name&limit=6&index=relevance
    API-->>MOD: hits[]（按标题归一化过滤）
    MOD-->>PCH: 去重后的精准命中
    PCH-->>SM: 精准命中列表（置顶候选）
    SM->>API: 依次遍历候选地址做主搜索
    API-->>SM: hits[] 或 HTTP 错误
    SM->>MAP: 逐个映射为 SearchResult
    MAP-->>SM: SearchResult 列表
    SM-->>UI: 精准命中置顶 + 主搜索结果（去重）
    UI->>INST: 选定 project_id + 版本号后触发安装
```

**图示来源**
- [lib.rs:1019-1031](file://src-tauri/src/lib.rs#L1019-L1031)
- [lib.rs:1152-1220](file://src-tauri/src/lib.rs#L1152-L1220)
- [moddb.rs:296-420](file://src-tauri/src/moddb.rs#L296-L420)

## 详细组件分析

### modrinth_search_candidates() — 候选地址生成

该函数负责为一次搜索请求挑选可用的 Modrinth 服务端点。其行为由查询词是否为中日韩文决定：

- 当查询**包含中日韩文字符**（`contains_cjk(query)`）时，候选序列依次为：
  1. MCIM 代理翻译索引 `https://mod.mcimirror.top/modrinth/v2/search` —— 因为 MCIM 对简介做了翻译索引，中文名命中率最高；
  2. 自建 Modrinth 反代 `https://mc.qlm.org.cn/modrinth/v2/search`（常量 `MODRINTH_MIRROR_URL`）—— 国内直连稳定且带 10 分钟 nginx 缓存；
  3. 官方端点 `https://api.modrinth.com/v2/search` —— 最后的兜底。
- 当查询为纯英文时，候选序列简化为：自建反代优先，官方端点兜底。

常量定义见对应常量段（`MCIM_SEARCH_BASE`、`MODRINTH_SEARCH_URL`、`MODRINTH_MIRROR_URL`）。

**小节来源**
- [lib.rs:1012-1031](file://src-tauri/src/lib.rs#L1012-L1031)
- [lib.rs:1843](file://src-tauri/src/lib.rs#L1843)

### search_modrinth() — 主搜索流程

`search_modrinth(app, query, project_type, game_version)` 是 Tauri 暴露的主命令函数，其关键流程如下：

1. 构造 HTTP 客户端（`http_client(&app)`）。
2. 并行执行两路任务（`tokio::join!`）：**精准反查**与**主搜索**，总耗时取两者较大值而非相加。
   - 精准反查：仅当查询包含中日韩文字符时才执行；内部调用 `precise_hits_cached`（`lib.rs`），再由 `moddb::precise_modrinth_hits` 并发反查。
   - 主搜索：依次尝试 `modrinth_search_candidates` 返回的全部 URL。对每个候选：
     - 构造查询参数 `query` 与 `limit=24`；
     - 当传入 `project_type` 时拼接 `facets=[[\"project_type:{kind}\"]]`；
     - 当传入 `game_version` 时拼接 `facets=[[\"versions:{version}\"]]`；
     - 设置 `User-Agent` 为启动器标识后发送；
     - 首个成功响应即停止遍历。
3. 若所有候选都失败则返回错误 `Modrinth 搜索失败：{last_error}`。
4. 先把精准命中加入结果集，并用 `modrinth_hit_matches_kind` 按项目类型过滤。
5. 再遍历 `response.hits` 中的每一项，映射为 `SearchResult`，并以 `id` 去重避免重复出现。

注意：`precise_hits_cached` 对结果带内存级 TTL 缓存（TTL 常量见 `lib.rs`），键为 `查询|项目类型`，容量上限 128。

```mermaid
flowchart TD
    Start(["search_modrinth 入口"]) --> BuildClient["构造 http_client"]
    BuildClient --> Fork{"查询含中日韩文?"}
    Fork -->|是| PreciseFut["精准反查任务<br/>precise_hits_cached"]
    Fork -->|否| SkipPrecise["跳过精准反查"]
    PreciseFut --> MainFut
    SkipPrecise --> MainFut["主搜索任务：遍历候选地址"]
    MainFut --> TryCandidate{"某个候选成功?"}
    TryCandidate -->|否| ErrResp["返回错误 Modrinth 搜索失败"]
    TryCandidate -->|是| Merge["合并精准命中 + 主搜索结果"]
    Merge --> FilterType["按 project_type 过滤<br/>modrinth_hit_matches_kind"]
    FilterType --> Dedup["按 id 去重"]
    Dedup --> OkResp(["返回 SearchResult 列表"])
```

**图示来源**
- [lib.rs:1152-1220](file://src-tauri/src/lib.rs#L1152-L1220)
- [lib.rs:1886-1932](file://src-tauri/src/lib.rs#L1886-L1932)

**小节来源**
- [lib.rs:1152-1220](file://src-tauri/src/lib.rs#L1152-L1220)
- [lib.rs:1886-1932](file://src-tauri/src/lib.rs#L1886-L1932)

### 搜索结果映射 — modrinth_hit_to_search_result()

每次 Modrinth 的单个 `hit` 对象都会经过 `modrinth_hit_to_search_result(hit, precise)` 转换为统一的结构体 `SearchResult`。字段抽取策略为“存在则取，缺失则使用默认值”，避免空指针和无效显示：

| `SearchResult` 字段 | 源字段 | 说明 |
|---|---|---|
| `source` | 常量 `"Modrinth"` | 固定标记数据来源 |
| `precise` | 入参 `precise` | 是否来自精准反查（中文同名库） |
| `id` | `hit.project_id` | 取字符串，缺省为空字符串 |
| `name` | `hit.title` | 模组名称，缺省为空字符串 |
| `description` | `hit.description` | 摘要描述，缺省为空字符串 |
| `icon_url` | `hit.icon_url` | 可选图标地址，无则为 `None` |
| `downloads` | `hit.downloads` | 下载量，数值型，缺省为 0 |
| `url` | `hit.slug` 拼接 | 形如 `https://modrinth.com/project/{slug}` |

注意：`author`、`download_count`、`screenshots`、`version_info` 等字段在 Modrinth 的 `hits[]` 项中并不直接作为顶层字段提供（Modrinth 返回 `project_id` / `title` / `description` / `downloads` / `slug` / `icon_url`），因此这些字段的默认值为空或 0，不会导致运行时错误。实际的用户可见信息由 `SearchResult` 提供的 `id` 与 `name` 驱动后续版本获取与安装流程。

**小节来源**
- [lib.rs:1117-1145](file://src-tauri/src/lib.rs#L1117-L1145)

### 类型推断与降级 — modrinth_hit_matches_kind()

Modrinth 的数据包（Modrinth Pack）在 API 中 `project_type` 可能被误标为 `mod`。为避免这类条目被错误拒绝，`modrinth_hit_matches_kind(hit, kind)` 专门放行了这一情况：

- 若 `kind` 为“mod”类类型，则对数据包类型的命中也予以放行（返回真），使数据包可继续参与展示；
- 若 `kind` 明确要求非 mod 类型（例如打包类型约束），则严格比较 `project_type`。

该判定在 `search_modrinth()` 中用于精准命中置顶前的类型过滤：只有 `modrinth_hit_matches_kind(&hit, kind)` 为真的条目才会被插入结果集。

```mermaid
flowchart TD
    In(["modrinth_hit_matches_kind(hit, kind)"]) --> IsKind{"kind 属于 mod 类?"}
    IsKind -->|是| Pass(["放行（即使数据包被误报为 mod）"])
    IsKind -->|否| Compare["比较 hit.project_type == kind"]
    Compare --> Eq{"是否相等?"}
    Eq -->|是| Pass
    Eq -->|否| Reject(["拒绝：类型不匹配"])
```

**图示来源**
- [lib.rs:2471-2480](file://src-tauri/src/lib.rs#L2471-L2480)
- [lib.rs:1205-1216](file://src-tauri/src/lib.rs#L1205-L1216)

**小节来源**
- [lib.rs:2471-2480](file://src-tauri/src/lib.rs#L2471-L2480)
- [lib.rs:1205-1216](file://src-tauri/src/lib.rs#L1205-L1216)

### precise_modrinth_hits() — 英文名反查并发机制

`moddb::precise_modrinth_hits(client, english_names, facets)` 是“中文精准命中 → Modrinth 反查”的核心实现，行为要点如下：

1. **去重与清空过滤**：先对 `english_names` 逐个调用 `normalize_name(name)`，剔除归一化结果为空的名称。
2. **并发构建**：为每个英文名称启动一个 `tokio::spawn` 任务，最多 `MAX_LOOKUPS = 8` 个并发请求。
3. **重试链**：每个任务内依次尝试 `MODRINTH_MIRROR_URL`（自建反代）与 `https://api.modrinth.com/v2`（官方），前者失败才回退后者。
4. **请求参数**：`query = name`、`limit = 6`、`index = relevance`；`facets` 仅当传入时携带（仅带 `project_type`，不带 `versions`，因为目标模组可能不支持当前实例版本）。
5. **超时控制**：每个请求 `timeout(8s)`，超时视为失败并尝试下一个候选端点。
6. **归一化标题匹配**：对返回的 `hits` 逐项提取 `title`，经 `normalize_name(title).contains(&normalized)` 过滤，确保命中标题确实来自该英文名。
7. **去重与限条数**：
   - 全局 `seen_ids` 去重，保证同一 `project_id` 只保留一次；
   - `per_name` 计数限制每个英文名最多贡献 `MAX_PER_NAME = 2` 条；
   - 整体达到 `MAX_PRECISE = 8` 条立即返回。

```mermaid
flowchart TD
    Start(["precise_modrinth_hits"]) --> NormFilter["归一化过滤空名"]
    NormFilter --> Empty{"names 为空?"}
    Empty -->|是| ReturnEmpty(["返回空列表"])
    Empty -->|否| SpawnTasks["spawn 各 name 的并发任务<br/>最多 MAX_LOOKUPS=8"]
    SpawnTasks --> EachTask["单任务：自建反代 → 官方 重试"]
    EachTask --> Params["query=name, limit=6, index=relevance"]
    Params --> Timeout["timeout(8s)"]
    Timeout --> HitCheck{"有 hits 数组?"}
    HitCheck -->|否| NextName["下一个名称"]
    HitCheck -->|是| TitleNorm["title 归一化后 contain(name 归一化)"]
    TitleNorm --> DupCheck{"已见过 project_id?"}
    DupCheck -->|是| Skip["跳过"]
    DupCheck -->|否| Append["追加至 hits 列表"]
    Append --> PerName{"per_name >= 2 ?"}
    PerName -->|是| BreakPerName["该名称已达上限"]
    PerName -->|否| NextHit["下一条命中"]
    Append --> GlobalMax{"hits.len() >= 8?"}
    GlobalMax -->|是| ReturnHits(["返回去重命中"])
    GlobalMax -->|否| NextHit
    BreakPerName --> End(["结束该名称"])
    ReturnEmpty --> End
    ReturnHits --> End
```

**图示来源**
- [moddb.rs:296-420](file://src-tauri/src/moddb.rs#L296-L420)
- [moddb.rs:39-42](file://src-tauri/src/moddb.rs#L39-L42)

**小节来源**
- [moddb.rs:296-420](file://src-tauri/src/moddb.rs#L296-L420)

### collect_english_names() — 去重与限量

`moddb::collect_english_names(matches)` 从 `PreciseMatch` 列表中收集需要反查的英文名：

- 忽略 `english` 为空的条目；
- 以 `eq_ignore_ascii_case` 做大小写不敏感的去重（同一个英文名的多次出现只留一条）；
- 一旦累积达到 `MAX_LOOKUPS = 8` 立即截断，防止请求数超限。

该函数在 `compute_precise_hits` 中被调用：若自建数据库最高分 < 100，则会先运行 MC百科检索得到更多英文名（并置队首），再一并交由 `precise_modrinth_hits` 并发反查。

```mermaid
flowchart TD
    Start(["collect_english_names(matches)"]) --> Loop["遍历 PreciseMatch"]
    Loop --> HasName{"entry.english 存在?"}
    HasName -->|否| Next["下一个条目"]
    HasName -->|是| DupCheck{"已存在（忽略大小写）?"}
    DupCheck -->|是| Next
    DupCheck -->|否| Push["push(name)"]
    Push --> Limit{"len >= MAX_LOOKUPS ?"}
    Limit -->|是| Cut(["截断返回"])
    Limit -->|否| Next
    Next --> Done(["返回去重英文名列表"])
```

**图示来源**
- [moddb.rs:394-420](file://src-tauri/src/moddb.rs#L394-L420)
- [moddb.rs:355-393](file://src-tauri/src/moddb.rs#L355-L393)

**小节来源**
- [moddb.rs:355-420](file://src-tauri/src/moddb.rs#L355-L420)
- [moddb.rs:355](file://src-tauri/src/moddb.rs#L355)

### 模组文件安装入口 — install_modrinth_file()

`install_modrinth_file()` 是 Modrinth 文件的统一安装入口，语义如下：

- **参数语义**：接收应用上下文、待安装的 `file` 描述对象（来自版本列表）以及底层 HTTP 客户端；文件对象内含 `url`（Modrinth CDN 直链）与哈希信息。
- **前置校验**：内部调用 `is_allowed_modrinth_download_url(parsed)`，仅允许 `modrinth.com` 及其子域；否则返回错误 `下载地址不是受支持的 Modrinth HTTPS 来源`。
- **候选端点**：通过 `modrinth_download_candidates(file.url)` 构造候选链 —— 优先使用 `cdn.modrinth.com` 直链；当原地址属于 `modrinth.com/...` 路径时重写为自建反代 `https://mc.qlm.org.cn/modrinth-cdn/...`。
- **字节校验**：`verified_modrinth_bytes` 在下载过程中校验文件大小与 SHA-512 / SHA-1 哈希，任一校验失败即丢弃该次候选并切换到下一个地址。
- **返回值语义**：成功返回已落盘的字节/文件引用；失败返回 `Err(String)` 描述具体错误（来源白名单、校验失败、全部候选均失败等），由上层 `download_modrinth_file` / 安装管线承接。

```mermaid
flowchart TD
    Start(["install_modrinth_file"]) --> Parse["解析 file.url"]
    Parse --> Allowed{"URL 在白名单?"}
    Allowed -->|否| ErrUrl["返回错误：非受支持的 Modrinth HTTPS 来源"]
    Allowed -->|是| Cands["modrinth_download_candidates 构造候选链"]
    Cands --> Download["verified_modrinth_bytes 逐候选下载"]
    Download --> SizeOK{"文件大小正确?"}
    SizeOK -->|否| Fallback["切换到下一候选地址"]
    SizeOK -->|是| HashOK{"SHA-512/SHA-1 校验通过?"}
    HashOK -->|否| Fallback
    HashOK -->|是| Write["write_atomic 写入目标路径"]
    Fallback --> MoreCands{"还有候选?"}
    MoreCands -->|是| Download
    MoreCands -->|否| ErrAll["返回错误：整合包文件下载失败"]
    Write --> Done(["成功：返回安装结果"])
```

**图示来源**
- [lib.rs:1745-1777](file://src-tauri/src/lib.rs#L1745-L1777)
- [lib.rs:1807-1826](file://src-tauri/src/lib.rs#L1807-L1826)
- [packs.rs:100-120](file://src-tauri/src/packs.rs#L100-L120)

**小节来源**
- [lib.rs:1745-1826](file://src-tauri/src/lib.rs#L1745-L1826)

## 依赖关系分析

- **模块耦合**：`lib.rs` 的搜索流程强依赖 `moddb.rs` 的反查能力（`moddb::precise_modrinth_hits`、`moddb::collect_english_names`）；`moddb.rs` 又反向引用 `lib.rs` 中的 `http_client`、`launcher_user_agent`、`unix_now` 等公共设施，属于双向但无循环导入的紧耦合。
- **外部依赖**：
  - Modrinth 官方 API（`api.modrinth.com/v2`）；
  - 自建 MCIM 代理（`mod.mcimirror.top`）用于中文关键词的翻译索引；
  - 自建 Modrinth 反代 `mc.qlm.org.cn/modrinth/v2`（nginx 10 分钟缓存）；
  - 自建 Modrinth CDN 反代 `mc.qlm.org.cn/modrinth-cdn`（nginx 24 小时缓存）；
  - 模组中英文对照库 `moddb.json.gz`（自托管 + jsdelivr + github release 多源）。
- **潜在环路与健壮性**：通过“自建 → 官方”的双端点回退与全局 `last_error` 累记录错，任何单一端点失败都不会中断整个搜索链路。

```mermaid
graph LR
    LibRS["lib.rs"] --> ModDb["moddb.rs"]
    LibRS --> ModApi["api.modrinth.com"]
    LibRS --> Mirror["mc.qlm.org.cn (反代)"]
    LibRS --> Mcim["mod.mcimirror.top (MCIM)"]
    ModDb --> ModApi
    ModDb --> Mirror
    ModDb --> ModsDB["moddb.json.gz 多源"]
```

**图示来源**
- [lib.rs:1012-1031](file://src-tauri/src/lib.rs#L1012-L1031)
- [lib.rs:1843](file://src-tauri/src/lib.rs#L1843)
- [moddb.rs:20-42](file://src-tauri/src/moddb.rs#L20-L42)

**小节来源**
- [lib.rs:1012-1031](file://src-tauri/src/lib.rs#L1012-L1031)
- [moddb.rs:20-42](file://src-tauri/src/moddb.rs#L20-L42)

## 性能考虑

- **并发反查上限**：`MAX_LOOKUPS = 8` 限制了同时发起的 Modrinth 请求数量，避免瞬时拥塞；每个请求带 `8s` 超时，长尾请求不会拖垮调用方。
- **总量封顶**：`MAX_PRECISE = 8` 与 `MAX_PER_NAME = 2` 共同保证精准命中列表规模可控。
- **缓存层**：
  - `precise_hits_cached` 使用内存级 `HashMap` 缓存（TTL 常量，容量 128），相同 `查询|项目类型` 键避免重复反查；
  - 自建 Modrinth 反代自带 10 分钟 nginx 缓存，CDN 反代自带 24 小时缓存。
- **主搜索批量拉取**：主搜索 `limit=24`，减少往返次数；同时精准反查与主搜索 `tokio::join!` 并行执行，总耗时取最大值。
- **建议优化**：对频繁搜索的热门词条可增加短 TTL 的 LRU 缓存以降低反查压力；对 `verify_modrinth_bytes` 可引入分片断点续传以应对大文件丢包。

[本节为通用性能讨论，不绑定具体行号]

## 故障排除指南

| 症状 | 原因定位 | 处理策略 |
|---|---|---|
| 搜索返回空列表 | 所有候选地址全部失败 | 检查 `MODRINTH_MIRROR_URL`（`mc.qlm.org.cn`）是否可达；失败时会打印 `last_error`，可用于诊断网络连通性或 DNS 问题 |
| JSON 解析失败 | 某次响应体非合法 JSON | 该次请求的结果被丢弃，继续尝试下一个候选地址；若全部失败则上报 `Modrinth 搜索失败：{last_error}` |
| 精准命中未置顶 | 数据库中无 `english` 字段或 `normalize_name` 为空 | `collect_english_names` 会跳过空英文名；`precise_modrinth_hits` 也会过滤，最终回到主搜索结果 |
| 数据包被误拒 | `project_type` 与实际不符 | `modrinth_hit_matches_kind` 对 `mod` 类类型放行数据包，重新确认传入的 `kind` 取值 |
| 安装包体积不一致或哈希校验失败 | CDN 内容损坏或被替换 | 触发 `modrinth_download_candidates` 的下一次候选重试；最终仍失败则抛出明确错误信息 |
| 中文查询得到大量无关结果 | Modrinth 对中文检索本身质量不稳定 | 启用 `cf_search_response_relevant` 式的返回内容相关性校验（对 CurseForge 已实现），或对结果再做二次标题过滤 |

**小节来源**
- [lib.rs:1152-1220](file://src-tauri/src/lib.rs#L1152-L1220)
- [lib.rs:1745-1777](file://src-tauri/src/lib.rs#L1745-L1777)
- [moddb.rs:296-420](file://src-tauri/src/moddb.rs#L296-L420)

## 结论

Modrinth 集成通过“**候选地址回退链 + 精准反查置顶 + 并发反查 + 统一结果映射**”四段式设计，在中文关键词搜索场景下实现了高召回率与低延迟体验：

- `modrinth_search_candidates()` 让中文查询优先走 MCIM 翻译索引，英文查询走自建反代，始终保留官方兜底；
- `search_modrinth()` 把精准反查与主搜索并行化，并在结果层面按 `id` 去重，保证精准命中置顶；
- `modrinth_hit_to_search_result()` 安全抽取 Modrinth 返回的 `project_id`、`title`、`description`、`downloads`、`slug`、`icon_url` 等可用字段，对缺失值使用默认值而不崩溃；
- `modrinth_hit_matches_kind()` 针对 Modrinth 的数据包被误报为 `mod` 的场景放行，避免真实模组被误杀；
- `precise_modrinth_hits()` 以 `MAX_LOOKUPS = 8` 并发、每请求 8s 超时的方式反查英文名，并通过 `normalize_name()` 归一化标题后去重限条；
- `collect_english_names()` 完成英文名的大小写不敏感去重与总量限制；
- `install_modrinth_file()` 提供白名单校验、双端点下载候选、SHA 校验与原子写入的安全安装流程。

整体而言，该集成把网络不确定性（镜像不可用、JSON 非法、并发任务失败）收敛为明确的错误消息或空列表，交给上层调用方兜底处理，保证了启动器搜索功能的鲁棒性。

[本节为总结性内容，不引用具体源文件]