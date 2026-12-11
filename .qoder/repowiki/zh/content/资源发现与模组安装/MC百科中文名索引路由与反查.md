# MC百科中文名索引路由与反查

<cite>
**本文档引用的文件**
- [moddb.rs](file://src-tauri/src/moddb.rs)
- [lib.rs](file://src-tauri/src/lib.rs)
- [mcmod-search-proxy.py](file://scripts/mcmod-search-proxy.py)
- [mcmod-name-seed.json](file://scripts/mcmod-name-seed.json)
- [sync-mcmod-db.py](file://scripts/sync-mcmod-db.py)
- [build-mcmod-db.py](file://scripts/build-mcmod-db.py)
- [mcmod-search.service](file://scripts/mcmod-search.service)
- [README.md (moddb)](file://moddb/README.md)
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

## 简介

本技术设计文档围绕「MC百科（MCIM）中文名索引路由与反查」机制展开，目标是把中文搜索词精准地落到 Modrinth 上的模组/整合包/材质包/数据包/光影条目上。由于 MCIM 的普通搜索只索引翻译后的简介文本，像「旅人 / 旅行标题」这类中文名无法命中 `Traveler's Titles`，因此需要一套「中文名 → 英文名」的反查管线：先用离线数据库做精准匹配打分排序，再用运行时兜底层补齐结果，最后通过自建代理 `/resolve` 服务合并种子库与 MC百科搜索结果，并统一输出 JSON 供客户端反查 Modrinth。

该机制的关键特性包括：三层数据源的优先级设计、LCS 模糊相似度打分、运行时 HTML 兜底解析、Redis 双持久化与磁盘回退、LRU 容量控制（300 条上限截断最旧一半）、以及命名空间滚动使升级后旧缓存失效。

## 项目结构

与中文名索引路由相关的主要代码集中在以下三个层面：

| 层级 | 位置 | 职责 |
| --- | --- | --- |
| 应用侧（Rust） | `src-tauri/src/moddb.rs` | 离线数据库解码、精确匹配打分、Modrinth 反查、运行时兜底抓取与 HTML 解析、本地 LRU 缓存 |
| 服务端侧（Python） | `scripts/mcmod-search-proxy.py` | 提供 `/resolve` 与 `/search` 接口，合并种子库与 MC百科搜索，管理 Redis 与磁盘缓存 |
| 离线数据库构建 | `scripts/build-mcmod-db.py`、`scripts/sync-mcmod-db.py`、`moddb/README.md` | 生成 `moddb.json.gz`，字段为 `[wiki_id, 中文名, 英文名, kind]` |
| 种子库 | `scripts/mcmod-name-seed.json` | 存放知名模组的中文名/英文名三元组，支持按 `kind` 过滤 |

```mermaid
graph TB
    subgraph "应用侧 Rust"
        LIB["lib.rs<br/>模块声明与外部调用"]
        MODDB["moddb.rs<br/>moddb_entries / moddb_lookup<br/>precise_modrinth_hits<br/>collect_english_names<br/>mcmod_live_english_names"]
    end

    subgraph "服务端侧 Python"
        PROXY["mcmod-search-proxy.py<br/>/resolve 与 /search 处理器"]
        SEED["mcmod-name-seed.json<br/>种子库"]
        REDIS["Redis 127.0.0.1:6379<br/>AOF + RDB 双持久化"]
        DISK["/var/cache/mcmod-search<br/>JSON 磁盘缓存"]
    end

    subgraph "上游数据源"
        MCMOD_SEARCH["MC百科搜索页<br/>https://search.mcmod.cn/s"]
        MCMOD_RESOLVE["mc.qlm.org.cn/resolve<br/>自有解析服务"]
        MODRINTH["Modrinth API<br/>api.modrinth.com/v2"]
        MIRROR["mc.qlm.org.cn/modrinth/v2<br/>自建反代"]
        OFFLINE_DB["moddb.json.gz<br/>schema v2"]
    end

    LIB --> MODDB
    MODDB --> MCMOD_RESOLVE
    MODDB --> MCMOD_SEARCH
    MODDB --> MIRROR
    MODDB --> MODRINTH
    PROXY --> SEED
    PROXY --> REDIS
    PROXY --> DISK
    PROXY --> MCMMOD_SEARCH
    REDIS -.-> DISK
```

[此图为概念性架构图，展示各模块之间的调用方向，不直接对应单一源码结构，故不提供图示来源]

**Section sources**
- [moddb.rs:1-40](file://src-tauri/src/moddb.rs#L1-L40)
- [mcmod-search-proxy.py:1-40](file://scripts/mcmod-search-proxy.py#L1-L40)

## 核心组件

### 离线数据库层（`moddb.json.gz`，schema v2）

离线数据库以 gzip 压缩的 JSON 形式发布，根对象包含 `v`（schema 版本）、`updated`（时间戳）、`count` 与 `entries` 数组。每个条目是一个数组，形如 `[wiki_id, 中文名, 英文名, kind]`，其中 `kind` 可选，缺省为 `mod`；空字符串或缺失的英文名会被丢弃。解码器同时兼容无第 4 列的旧 schema 格式，将其视为 schema 1 并按 `mod` 处理。

下载采用多 URL 轮询策略，内置 6 个候选地址（含自建同步服务、分发站镜像、静态快照），任一个 HTTP 成功且响应体大于 16 字节即视为有效。内存中的 `ModDb` 结构保存 `updated`、`schema` 与 `entries`，并通过 `OnceLock` 全局缓存一次进程内解析结果，避免重复 IO。

加载优先级为：**内存缓存 → 本地文件（未超期则复用）→ 网络刷新**。若下载失败或解码失败，则退回本地已有文件（即使可能超期），保证离线可用。本地文件名带 `v2` 后缀，使 schema 升级后必定重新下载。缓存键前缀 `LIVE_CACHE_NS = "v3:"` 在解析逻辑升级后会强制过期旧缓存，避免新旧顺序混用。

**Section sources**
- [moddb.rs:41-160](file://src-tauri/src/moddb.rs#L41-L160)
- [moddb.rs:161-215](file://src-tauri/src/moddb.rs#L161-L215)

### 匹配打分与 `moddb_lookup()`

评分函数 `match_score(query, chinese)` 按固定优先级返回分数：完全相等得 100；`chinese` 以 `query` 开头（前缀）得 80；`query` 出现在 `chinese` 中（子串）得 70；否则计算最长公共子序列（LCS）相似度，比值 ≥ 0.7 计 60，否则 0。同分之后按中文词条长度升序、再按英文名降序排列，截取前 12 条。

`moddb_lookup(db, query, kind)` 对全部条目按 `kind` 过滤（`None` 时不过滤），逐条求分并收集 `PreciseMatch { entry, score }`，随后排序裁剪返回。该过程是 O(N·M) 量级（N 为条目数、M 为查询字符数），单次调用开销可控，因为仅在 `query` 非空时触发。

**Section sources**
- [moddb.rs:216-290](file://src-tauri/src/moddb.rs#L216-L290)
- [moddb.rs:291-340](file://src-tauri/src/moddb.rs#L291-L340)

### 英文名收集与 Modrinth 反查

`collect_english_names(matches)` 从精确匹配结果中提取去重后的英文名（大小写不敏感比较），最多取 `MAX_LOOKUPS = 8` 个。随后 `precise_modrinth_hits(client, english_names, facets)` 并发地对每个英文名发起 Modrinth 搜索，每请求超时 6 秒，先打自建反代 `MODRINTH_MIRROR_URL`（`https://mc.qlm.org.cn/modrinth/v2`），失败再回退官方 `https://api.modrinth.com/v2`。返回的 hits 经过三项校验才入库：`title` 归一化后需包含英文名、`project_id` 未重复、单条 `project_type` 与传入 `facets` 一致（datapack 特殊放行）。每条英文名最多贡献 2 条命中，整体不超过 `MAX_PRECISE = 8` 条。

**Section sources**
- [moddb.rs:341-460](file://src-tauri/src/moddb.rs#L341-L460)

### 运行时兜底层 `mcmod_live_english_names()`

当离线库未命中或不足以覆盖时，`mcmod_live_english_names(app, query, kind)` 作为运行时代兜：

1. **本地缓存优先**：读取 `moddb-live-cache.json`，仅保留以 `LIVE_CACHE_NS` 开头的键，TTL 为 30 天，命中即返回。
2. **自有解析服务**：HTTP GET `MCMOD_RESOLVE_URL = https://mc.qlm.org.cn/resolve?q=...&kind=...`，期望 JSON 的 `names` 数组，取前 8 个英文名称。
3. **HTML 兜底**：仅当 `kind` 为 `mod` 时进入（其他类型靠种子库）。对两套后端 `MCMOD_SEARCH_URLS`（`https://mc.qlm.org.cn/search2/` 与 `https://search.mcmod.cn/s`）依次尝试；每套并发抓取第 1~6 页，任一页成功即解析。解析 `parse_mcmod_search_html(html, max=30)` 提取 `<a href="/class/{id}.html">` 节点内的标题文本，经 `parse_mcmod_title()` 剥离 `[标签]` 前缀、括号内英文，并用 CJK 字符正则过滤掉无中文名条目。
4. **排序与去重**：以「以查询词结尾优先」为启发式排序，再按词条长度排序，最终按英文名去重后限量 8 条，写回本地 LRU 缓存。

缓存写入时执行简单 LRU 策略：超过 300 条则按时间戳排序、丢弃最旧的一半，再将剩余条目持久化到磁盘。

**Section sources**
- [moddb.rs:461-590](file://src-tauri/src/moddb.rs#L461-L590)
- [moddb.rs:591-730](file://src-tauri/src/moddb.rs#L591-L730)

### 服务端侧 `/resolve` 与 `/search`（`scripts/mcmod-search-proxy.py`）

该脚本以 Python 2 编写（兼容 Python 3），监听 `127.0.0.1:8899`，由 nginx 反代为 `/resolve` 与 `/search`。

- **`/resolve`**：参数 `q` 与可选 `kind`，返回 `{query, source, names, pairs}`。`source` 为 `seed`、`search`、`both` 或 `none`。内部先查 Redis（键 `r:key`），未命中则回读磁盘缓存，再合并种子库 `seed_matches()` 与 `search_names()`（按 `kind == "mod"` 且不足 8 条时抓取 MC百科搜索，仅模组），按「以查询词结尾优先」排序，最终保留至 `MAX_NAMES = 8`。结果同时写回 Redis（`SET ... EX TTL`）与磁盘 JSON。
- **`/search?key=...&page=1`**：返回 MC百科搜索页 HTML，用于兼容旧客户端（使用 `MCMOD_SEED` Cookie 会话）。

**Redis 双层持久化**：`MiniRedis` 是基于 RESP 协议的零依赖客户端，仅连接本机 `127.0.0.1:6379`，连接失败一律返回 `None`，服务静默降级到磁盘缓存，Redis 不构成可用性依赖。所有写操作加 `try/except` 忽略异常。

**LRU 与容量**：脚本侧缓存路径经 `cache_path()` 对首 96 字符做安全编码；`save_cookie()`/`load_cookie()` 实现 Cookie 的 Redis 优先、磁盘回退。虽然本进程的 LRU 主要体现在 Rust 侧（300 条上限截断最旧一半），但 Redis 的 `EX` 过期语义配合 `TTL = 24 * 3600`（24 小时）共同完成滚动清理。

```mermaid
flowchart TD
    Start(["HTTP 请求"]) --> Route{"路由"}
    Route -->|/resolve| Resolve["resolve()"]
    Route -->|/search| Search["fetch_search()"]

    Resolve --> RedisGet["redis_get(r:key)"]
    RedisGet --> Hit{"命中?"}
    Hit -->|是| ReturnCached["返回已缓存 pairs"]
    Hit -->|否| DiskCheck["检查磁盘缓存 < TTL"]
    DiskCheck --> DiskHit{"命中?"}
    DiskHit -->|是| ReturnDisk["返回磁盘 pairs"]
    DiskHit -->|否| SeedMatches["seed_matches(query, kind)"]
    SeedMatches --> CheckKind{"kind == mod 且不足 8?"}
    CheckKind -->|是| SearchNames["search_names(query)<br/>抓取 MC百科 1..MAX_PAGES 页"]
    CheckKind -->|否| MergeAll["合并种子 + 搜索"]
    SearchNames --> MergeAll
    MergeAll --> WriteBoth["写入 Redis + 磁盘"]
    WriteBoth --> ReturnMerged["返回合并结果"]

    Search --> FetchPage["抓取指定 page HTML"]
    FetchPage --> ParseHTML["parse_names()"]
    ParseHTML --> SaveCookie["save_cookie(seed)"]
    SaveCookie --> ReturnHTML["返回 HTML"]
```

**图示来源**
- [mcmod-search-proxy.py:201-260](file://scripts/mcmod-search-proxy.py#L201-L260)
- [mcmod-search-proxy.py:261-419](file://scripts/mcmod-search-proxy.py#L261-L419)

**Section sources**
- [mcmod-search-proxy.py:1-120](file://scripts/mcmod-search-proxy.py#L1-L120)
- [mcmod-search-proxy.py:121-200](file://scripts/mcmod-search-proxy.py#L121-L200)

## 架构总览

下图展示从应用入口到最终结果的数据流向：`lib.rs` 作为 Tauri 应用主模块调用 `moddb_entries()`，依次进入 `moddb_lookup()` 进行离线精确匹配，再通过 `collect_english_names()` 抽取英文名，最终由 `precise_modrinth_hits()` 批量并发反查 Modrinth。当精确匹配不足时，回落到 `mcmod_live_english_names()` 走运行时兜底层。

```mermaid
sequenceDiagram
    participant App as "lib.rs 应用入口"
    participant ModDb as "moddb_entries()"
    participant Lookup as "moddb_lookup()"
    participant Names as "collect_english_names()"
    participant Hits as "precise_modrinth_hits()"
    participant Live as "mcmod_live_english_names()"
    participant Proxy as "mc.qlm.org.cn/resolve"
    participant Search as "MC百科搜索页"
    participant MR as "Modrinth API"

    App->>ModDb: 加载/刷新离线数据库
    ModDb-->>App: Arc&lt;ModDb&gt;
    App->>Lookup: 中文关键词 + kind
    Lookup-->>App: PreciseMatch 列表（打分排序）
    App->>Names: 抽取英文名（去重 ≤ 8）
    alt 有英文名
        Names->>Hits: 并发反查 Modrinth
        Hits->>MR: GET /search?query=name
        MR-->>Hits: hits 数组
        Hits-->>App: 原始 hit JSON
    else 无英文名
        App->>Live: 运行时兜底
        Live->>Proxy: GET ?q=&kind=
        alt 自身解析服务可用
            Proxy-->>Live: {names:[...]}
        else
            Live->>Search: 并发抓第 1~6 页
            Search-->>Live: HTML 列表
            Live->>Live: parse_mcmod_search_html / parse_mcmod_title
            Live-->>App: 英文名列表
        end
        Live->>Hits: 同上反查流程
    end
    Hits-->>App: 最终结果
```

**图示来源**
- [moddb.rs:161-215](file://src-tauri/src/moddb.rs#L161-L215)
- [moddb.rs:291-340](file://src-tauri/src/moddb.rs#L291-L340)
- [moddb.rs:461-590](file://src-tauri/src/moddb.rs#L461-L590)
- [mcmod-search-proxy.py:261-419](file://scripts/mcmod-search-proxy.py#L261-L419)

## 详细组件分析

### 数据源优先级与三层次设计意图

| 层次 | 数据源 | 触发条件 | 用途 |
| --- | --- | --- | --- |
| 第一层 | `moddb.json.gz`（schema v2） | 启动或 14 天超期自动刷新 | 中文关键词的**精准匹配**与打分排序（`match_score`） |
| 第二层 | `mcmod_live_english_names()` 运行时兜底 | 离线库未命中或无英文名 | 补充长尾查询的英文名，写入本地 LRU 缓存 |
| 第三层 | `scripts/mcmod-search-proxy.py` 提供的 `/resolve` 与 `/search` | 应用侧或上层系统调用 | 种子库 + MC百科搜索合并，JSON 直出；HTML 兼容接口 |

**设计意图说明**：离线库强调「准」——对热门模组中文名能精确命中并高分置顶，从而让 Modrinth 反查命中率最高；运行时兜底强调「全」——对冷门查询也能凑够足够多的英文名，哪怕只能命中少量也要尽力补充；服务端 `/resolve` 强调「稳」——以种子库为主、搜索补长尾，并用 Redis + 磁盘双持久化保证高可用，同时 24h 缓存减少上游压力。

**Section sources**
- [moddb.rs:1-40](file://src-tauri/src/moddb.rs#L1-L40)
- [mcmod-search-proxy.py:1-40](file://scripts/mcmod-search-proxy.py#L1-L40)

### `MCMOD_SEARCH_URLS` 两套后端解析

`MCMOD_SEARCH_URLS` 定义了两个后端地址：`https://mc.qlm.org.cn/search2/`（自有反向代理，国内直连稳定）与 `https://search.mcmod.cn/s`（官方直连备用）。两者都接受 `key`、`site=all`、`filter=0`、`page` 四个查询参数，返回搜索页 HTML。Rust 侧 `precise_modrinth_hits` 对应的搜索页抓取会并发请求第 1~6 页并合并去重，而 Python 侧默认 `MAX_PAGES = 3`。两者对标题文本的处理高度一致：剥离 `[标签]` 前缀、提取末位 `(` 与 `)` 之间的 ASCII 纯英文作为英文名、必须含 CJK 字符。

**Section sources**
- [moddb.rs:461-520](file://src-tauri/src/moddb.rs#L461-L520)
- [mcmod-search-proxy.py:201-260](file://scripts/mcmod-search-proxy.py#L201-L260)

### Redis 双持久化与磁盘回退

`MiniRedis` 类实现了 RESP 协议的最小客户端，`cmd()` 方法在连接失败时重试两次，始终返回 `None` 而非抛错，调用方据此判定不可用。`redis_setex` / `redis_set` 将写操作静默吞掉异常；`redis_get` 同样捕获异常并返回 `None`。磁盘缓存位于 `/var/cache/mcmod-search`，文件名为查询的安全编码；`TTL = 24 * 3600` 保证一天后自动过期。`save_cookie`/`get_cookie` 也遵循「Redis 优先、磁盘回退」的原则，保证 Cookie 会话跨重启存活。

**Section sources**
- [mcmod-search-proxy.py:40-120](file://scripts/mcmod-search-proxy.py#L40-L120)
- [mcmod-search-proxy.py:201-260](file://scripts/mcmod-search-proxy.py#L201-L260)

### LRU 容量控制（300 条上限截断最旧一半）

Rust 侧 `save_live_cache()` 在持久化前检查 `cache.len() > 300`，若是则将 `(timestamp, key)` 元组排序，计算 `drop = len(keys) / 2`，删除最早的 `drop` 条后再写出。这保证了缓存文件体积受控，同时保留较新的查询结果，符合 LRU 的直观语义（以时间戳近似代表最近使用时间）。此外 `load_live_cache()` 在每次读取时主动 `retain(|key, _| key.starts_with(LIVE_CACHE_NS))`，确保旧命名空间的残存条目不会污染新逻辑。

**Section sources**
- [moddb.rs:555-610](file://src-tauri/src/moddb.rs#L555-L610)

### `LIVE_CACHE_NS="v3:"` 命名空间滚动

常量 `LIVE_CACHE_NS = "v3:"` 被拼接进缓存键前缀，同时用于过滤旧条目。当解析逻辑（排序启发式、来源合并规则等）发生变化时，只需递增版本号即可自动失效存量缓存，无需人工清理磁盘文件，也避免了「升级后 30 天内仍会用旧顺序」的问题（例如「背包」漏掉旅行者/精妙背包的历史问题）。

**Section sources**
- [moddb.rs:65-75](file://src-tauri/src/moddb.rs#L65-L75)
- [moddb.rs:591-610](file://src-tauri/src/moddb.rs#L591-L610)

### HTML 解析流水线

`parse_mcmod_search_html(html, max)` 的解析思路如下：扫描 HTML 字节寻找 `/class/` 出现位置，从其后起始位置解析整数直到 `.html`；再向后找 `</a>`，取出锚点内的文本段，通过 `parse_mcmod_title()` 清洗。`parse_mcmod_title()` 先剥除 `<...>` 标签，检查是否含 CJK 字符（范围 `0x4E00..=0x9FFF` 与 `0x3400..=0x4DBF`），不含则直接丢弃；再从右侧最后一个 `(` 起提取 `ASCII` 纯英文块作为英文名，剩余部分作为中文名；最后剔除 `[标签]` 前缀。解析结果按 wiki_id 去重，最多保留 `max` 条。

```mermaid
flowchart TD
    Html["HTML 片段"] --> FindClass["查找 /class/ 链接"]
    FindClass --> HasId{"提取到 id ?"}
    HasId -->|否| NextHref["继续扫描"]
    HasId -->|是| FindClose["定位 </a> 结束"]
    FindClose --> ExtractText["取出锚点内文本"]
    ExtractText --> StripTags["re_strip_tags() 剥标签"]
    StripTags --> HasCJK{"含 CJK 字符?"}
    HasCJK -->|否| Discard["丢弃该条目"]
    HasCJK -->|是| ExtractEn["提取末位 '(' 间的 ASCII 块"]
    ExtractEn --> TrimPrefix["剥离 '[' 前缀"]
    TrimPrefix --> Keep{"中文名非空?"}
    Keep -->|否| Discard
    Keep -->|是| Dedup["按 id 去重"]
    Dedup --> Out["加入结果列表"]
    NextHref --> FindClass
    Out --> Limit{"达到 max ?"}
    Limit -->|是| Stop["停止"]
    Limit -->|否| FindClass
```

**图示来源**
- [moddb.rs:501-590](file://src-tauri/src/moddb.rs#L501-L590)

**Section sources**
- [moddb.rs:501-590](file://src-tauri/src/moddb.rs#L501-L590)

### 离线数据库构建管线

离线数据库由 `scripts/build-mcmod-db.py` 生成 `moddb.json.gz`，`scripts/sync-mcmod-db.py` 负责从 MC百科公开分类目录同步更新。`moddb/README.md` 记录了数据来源与发布方式。数据库通过 `MODDB_URLS` 的 6 个候选地址分发，覆盖自建同步服务、分发站镜像、CDN 与静态快照，确保任何环境下都能拉取。

**Section sources**
- [moddb.rs:41-60](file://src-tauri/src/moddb.rs#L41-L60)
- [README.md (moddb)](file://moddb/README.md)

## 依赖关系分析

```mermaid
graph LR
    MODDB_RS["moddb.rs"] --> FLATE2["flate2<br/>GzDecoder/GzEncoder"]
    MODDB_RS --> SERDE_JSON["serde_json<br/>Value"]
    MODDB_RS --> REQWEST["reqwest<br/>HTTP 客户端"]
    MODDB_RS --> TOKIO["tokio::spawn<br/>并发任务"]
    MODDB_RS --> FUTURES["futures::future::join_all<br/>聚合"]
    MODDB_RS --> TAURI["tauri::AppHandle<br/>data_dir / http_client"]
    PROXY_PY["mcmod-search-proxy.py"] --> REDIS["python-redis RESP 协议<br/>MiniRedis"]
    PROXY_PY --> URTLIB["urllib2 / http.server<br/>Python 标准库"]
    PROXY_PY --> RE["re 正则<br/>ANCHOR_RE / CJK_RE"]
```

**图示来源**
- [moddb.rs:1-40](file://src-tauri/src/moddb.rs#L1-L40)
- [mcmod-search-proxy.py:1-40](file://scripts/mcmod-search-proxy.py#L1-L40)

**Section sources**
- [moddb.rs:1-40](file://src-tauri/src/moddb.rs#L1-L40)
- [mcmod-search-proxy.py:1-40](file://scripts/mcmod-search-proxy.py#L1-L40)

## 性能考量

| 环节 | 优化手段 | 效果 |
| --- | --- | --- |
| 数据库加载 | 内存 `OnceLock` + 本地文件 `REFRESH_SECS = 14 天` | 进程内重复调用零 IO |
| 在线搜索并发 | `tokio::spawn` + `join_all` 对英文名与页面并行 | 4 个串行请求降至约 1 秒 |
| 搜索页数 | 并发抓取 1~6 页合并 | 提高覆盖率与结果稳定性 |
| Modrinth 反查 | 每请求 6 秒超时，自建反代优先 | 降低延迟与失败率 |
| 缓存大小 | LRU 300 条截断最旧一半 | 控制磁盘占用 |
| 服务降级 | Redis 失败静默切磁盘 | 不影响可用性 |
| LCS 复杂度 | 仅对短查询逐条扫描，未命中小于阈值时提前短路 | 总开销可忽略 |

**Section sources**
- [moddb.rs:216-290](file://src-tauri/src/moddb.rs#L216-L290)
- [moddb.rs:341-460](file://src-tauri/src/moddb.rs#L341-L460)
- [moddb.rs:591-730](file://src-tauri/src/moddb.rs#L591-L730)

## 故障排查指南

| 现象 | 可能原因 | 排查方向 |
| --- | --- | --- |
| 中文名搜不到任何结果 | 离线库未下载或已过期；`query` 为空导致直接返回 | 检查 `moddb-v2.json` 是否存在与更新时间；确认 `query.trim().chars()` 非空 |
| 只有精确命中，无模糊结果 | `match_score` 的 LCS 相似度低于 0.7 | 调整查询词或扩展种子库 |
| `/resolve` 返回空 | Redis 与磁盘缓存均未命中，种子库也不含该查询 | 查看日志中的 `skip: resolve service unreachable`；确认 `mcmod-name-seed.json` 是否生效 |
| HTML 兜底返回空 | MC百科搜索页结构变更，`class/` 未被识别 | 检查 `parse_mcmod_search_html` 与 `parse_mcmod_title` 的边界分支 |
| 同名条目重复 | 去重逻辑依赖 `project_id` 与英文名大小写不敏感比较 | 确认 `normalize_name` 与 `seen_ids` 行为 |
| 升级后缓存顺序陈旧 | 未滚动命名空间 | 递增 `LIVE_CACHE_NS` 常量即可 |

**Section sources**
- [moddb.rs:161-215](file://src-tauri/src/moddb.rs#L161-L215)
- [moddb.rs:461-590](file://src-tauri/src/moddb.rs#L461-L590)
- [mcmod-search-proxy.py:40-120](file://scripts/mcmod-search-proxy.py#L40-L120)

## 结论

本方案通过三层数据源构建了健壮的 MC百科中文名索引路由与反查体系：离线 `moddb.json.gz` 保障热点匹配的精准度与高分置顶；运行时 `mcmod_live_english_names()` 以自有 `/resolve` 解析服务为主、MC百科 HTML 搜索为辅，补齐长尾查询；服务端代理在种子库之上叠加搜索引擎结果，并以 Redis 双持久化与磁盘回退提供高可用。配合 `match_score` 四级打分、LCS 相似度阈值、`MCMOD_SEARCH_URLS` 双后端、`LIVE_CACHE_NS` 命名空间滚动与 300 条 LRU 截断，整个链路在保证准确性的同时兼顾了覆盖率与性能，并做到任何一层失败都不会影响主搜索流程。