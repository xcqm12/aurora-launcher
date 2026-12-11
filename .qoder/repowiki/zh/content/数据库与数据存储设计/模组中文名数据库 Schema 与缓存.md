# 模组中文名数据库 Schema 与缓存

<cite>
**本文档引用的文件**
- [src-tauri/src/moddb.rs](file://src-tauri/src/moddb.rs)
- [scripts/sync-mcmod-db.py](file://scripts/sync-mcmod-db.py)
- [scripts/build-mcmod-db.py](file://scripts/build-mcmod-db.py)
- [scripts/mcmod-name-seed.json](file://scripts/mcmod-name-seed.json)
</cite>

## 目录

1. [引言](#引言)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [详细组件分析](#详细组件分析)
6. [依赖关系分析](#依赖关系分析)
7. [性能考量](#性能考量)
8. [故障排查](#故障排查)
9. [结论](#结论)

## 引言

模组中文名数据库用于解决「中文关键词能命中，但官方搜索索引只收录英文或译文简介」的问题。Aurora 启动器维护一份由 MC百科公开分类目录构建的中文名映射数据，把中文名优先反查到 Modrinth，再把精准命中置顶，同时保证数据库下载失败或过期时普通搜索流程仍然可用。

本仓库中该能力由两部分组成：

- **生产侧**：`scripts/sync-mcmod-db.py` 负责抓取 MC百科模组列表与整合包列表，输出带 schema 版本、更新时间、条目数与 `entries` 数组的压缩 JSON。
- **客户端侧**：`src-tauri/src/moddb.rs` 负责定义本地数据结构、下载与解析、按类型过滤和打分排序、以及通过英文名向 Modrinth 发起精确搜索。

文档重点说明数据文件的 schema v1/v2 差异、`decode_db` 中的向后兼容解析、`REFRESH_SECS` 失效策略、`LIVE_CACHE_NS` 命名空间失效机制，以及 `MODDB_URLS` 发布地址、同步脚本的失败页保护与原子替换策略。

[本节为概念性说明，不直接分析具体代码片段，因此不提供来源]

## 项目结构

模组中文名数据库相关代码集中在两个位置：

- **构建与同步脚本**位于 `scripts/`，当前主流程使用 `sync-mcmod-db.py`；`build-mcmod-db.py` 仍保留但标记为已弃用。
- **客户端解析与查找逻辑**位于 `src-tauri/src/moddb.rs`，是启动器侧唯一对外暴露的模块接口。

```mermaid
graph TB
    Sync["同步脚本<br/>scripts/sync-mcmod-db.py"] --> Gz["gzip JSON 输出<br/>moddb.json.gz"]
    Build["旧版构建脚本<br/>scripts/build-mcmod-db.py"] --> Old["历史 payload<br/>不含 kind 字段"]
    Gz --> Urls["ModDb 发布地址<br/>MODDB_URLS"]
    Old --> Urls
    Urls --> Client["Tauri 客户端<br/>src-tauri/src/moddb.rs"]
    Client --> LocalFile["本地数据文件<br/>data_dir + moddb-v2.json"]
    Client --> RuntimeCache["运行期缓存<br/>moddb-live-cache.json"]
    Client --> Modrinth["Modrinth 搜索接口"]
```

**图表来源**
- [src-tauri/src/moddb.rs:40-55](file://src-tauri/src/moddb.rs#L40-L55)
- [src-tauri/src/moddb.rs:100-120](file://src-tauri/src/moddb.rs#L100-L120)
- [src-tauri/src/moddb.rs:123-126](file://src-tauri/src/moddb.rs#L123-L126)
- [scripts/sync-mcmod-db.py:1-40](file://scripts/sync-mcmod-db.py#L1-L40)
- [scripts/sync-mcmod-db.py:140-202](file://scripts/sync-mcmod-db.py#L140-L202)

**章节来源**
- [src-tauri/src/moddb.rs:1-60](file://src-tauri/src/moddb.rs#L1-L60)
- [scripts/sync-mcmod-db.py:1-40](file://scripts/sync-mcmod-db.py#L1-L40)
- [scripts/build-mcmod-db.py:1-25](file://scripts/build-mcmod-db.py#L1-L25)

## 核心组件

### 数据库发布地址与超时参数

| 常量 | 含义 | 取值或数量 |
|---|---|---|
| `MODDB_URLS` | 客户端依次尝试下载的发布源 | 共 6 个地址 |
| `MODRINTH_MIRROR_URL` | 自建 Modrinth API 反向代理，优先于官方地址 | `https://mc.qlm.org.cn/modrinth/v2` |
| `REFRESH_SECS` | 本地数据库超过该秒数后视为过期，触发重新下载 | 14 天，即 `14 × 24 × 3600` |
| `MAX_LOOKUPS` | 一次搜索最多收集多少英文名去反查 | 8 |
| `MAX_PRECISE` | 精准命中最多返回条数 | 8 |
| `MAX_PER_NAME` | 单个英文名最多贡献的命中条数 | 2 |
| `MODDB_SCHEMA` | 数据库 schema 版本 | 2 |
| `LIVE_CACHE_NS` | 运行期缓存键命名空间前缀 | `"v3:"` |

`MODDB_URLS` 包含以下发布端点：

| 顺序 | 地址 | 作用 |
|---|---|---|
| 1 | `https://mc.qlm.org.cn/moddb.json.gz` | 自建设备定时更新的主源 |
| 2 | `https://aurora.qlm.org.cn/download/moddb.json.gz` | 同服务镜像 |
| 3 | `https://mcdles.us.ci/download/moddb.json.gz` | 静态快照兜底 |
| 4 | `https://cdn.jsdelivr.net/gh/xcqm12/aurora-launcher@main/moddb/moddb.json.gz` | GitHub 分支托管快照 |
| 5 | `https://github.com/xcqm12/aurora-launcher/releases/download/v0.7.2/moddb.json.gz` | GitHub Releases 历史发布 |
| 6 | `http://mc.qlm.org.cn/moddb.json.gz` | HTTP 版本兜底地址 |

第一个响应状态成功且体积大于 16 字节的字节串会被直接作为数据库内容处理，其余地址作为降级链路。

**章节来源**
- [src-tauri/src/moddb.rs:40-55](file://src-tauri/src/moddb.rs#L40-L55)
- [src-tauri/src/moddb.rs:60-64](file://src-tauri/src/moddb.rs#L60-L64)
- [src-tauri/src/moddb.rs:128-160](file://src-tauri/src/moddb.rs#L128-L160)

### 本地数据文件与缓存命名设计

| 名称 | 路径构成 | 设计意图 |
|---|---|---|
| 本地数据文件 | `data_dir(app)` 下的 `moddb-v2.json` | 文件名嵌入版本号，使携带 `kind` 字段的 v2 数据库独立于只含模组的旧库 |
| 运行期缓存文件 | `data_dir(app)` 下的 `moddb-live-cache.json` | 存储运行时搜索结果解析结果，防止重复外呼 |
| 内存缓存键 | `(时间戳, Arc<ModDb>)` | 避免同一进程内重复解析数据库 |
| 内存有效条件 | 文件修改时间距离当前时间小于 `REFRESH_SECS`，且数据库 `schema ≥ MODDB_SCHEMA` | 超期或 schema 过旧时必须重新下载并解析 |

`LIVE_CACHE_NS` 命名为 `"v3:"`，读取运行期缓存时会丢弃不以该前缀开头的历史缓存项。该编号在解析逻辑、数据来源或排序规则发生变化时递增，从而让旧缓存自动失效。

**章节来源**
- [src-tauri/src/moddb.rs:60-68](file://src-tauri/src/moddb.rs#L60-L68)
- [src-tauri/src/moddb.rs:123-126](file://src-tauri/src/moddb.rs#L123-L126)
- [src-tauri/src/moddb.rs:161-200](file://src-tauri/src/moddb.rs#L161-L200)

### 结构化映射模型

`ModDbEntry` 表示数据库中的单个词条：

| 字段 | 类型 | 是否导出 | 含义 |
|---|---|---|---|
| `wiki_id` | `u32` | 否 | MC百科词条编号 |
| `chinese` | `String` | 否 | 中文名 |
| `english` | `Option<String>` | 否 | 可选英文名 |
| `kind` | `String` | 否 | 条目类型，例如 `mod`、`modpack`、`resourcepack` |

`ModDb` 承载完整解析结果：

| 字段 | 类型 | 含义 |
|---|---|---|
| `updated` | `u64` | 数据库更新时间，单位秒 |
| `schema` | `u64` | 数据 schema 版本 |
| `entries` | `Vec<ModDbEntry>` | 词条数组 |

`PreciseMatch` 表示一次精确匹配结果，附带原始条目及评分，便于上层按分数排序。

```mermaid
classDiagram
    class ModDb {
        +u64 updated
        +u64 schema
        +Vec~ModDbEntry~ entries
    }

    class ModDbEntry {
        +u32 wiki_id
        +String chinese
        +Option~String~ english
        +String kind
    }

    class PreciseMatch {
        +ModDbEntry entry
        +u32 score
    }

    ModDb "1" o-- "*" ModDbEntry : "包含"
    PreciseMatch "1" o-- "1" ModDbEntry : "引用"
```

**图表来源**
- [src-tauri/src/moddb.rs:69-90](file://src-tauri/src/moddb.rs#L69-L90)

**章节来源**
- [src-tauri/src/moddb.rs:69-90](file://src-tauri/src/moddb.rs#L69-L90)

## 架构总览

下图展示从发布源到精准匹配的端到端流程。

```mermaid
sequenceDiagram
    participant Caller as "调用方"
    participant Lookup as "moddb_entries"
    participant Cache as "内存缓存"
    participant Disk as "moddb-v2.json"
    participant Downloader as "download_db"
    participant Parser as "decode_db"
    participant Search as "precise_modrinth_hits"

    Caller->>Lookup: 请求模组中文名数据库
    Lookup->>Disk: 检查文件年龄
    alt 未超期且已解析
        Lookup->>Cache: 取出 Arc<ModDb>
        Cache-->>Caller: 直接返回
    else 需要重新下载
        Lookup->>Downloader: 按顺序访问 MODDB_URLS
        Downloader-->>Parser: 返回原始字节
        Parser->>Parser: 解压与 JSON 解析
        Parser->>Cache: 写入内存缓存
        Parser->>Disk: 写回本地文件
        Parser-->>Caller: 返回 ModDb
    else 全部下载失败
        Lookup->>Disk: 回退旧文件
        Disk-->>Caller: 尽可能返回已有数据
    end
    Caller->>Search: 用英文名进行精准反查
    Search-->>Caller: 返回去重后的 Modrinth 命中
```

**图表来源**
- [src-tauri/src/moddb.rs:128-210](file://src-tauri/src/moddb.rs#L128-L210)
- [src-tauri/src/moddb.rs:161-200](file://src-tauri/src/moddb.rs#L161-L200)

## 详细组件分析

### 数据文件格式

#### 顶层字段

同步脚本输出的 JSON payload 包含以下顶层字段：

| 字段 | 类型 | 是否必需 | 含义 |
|---|---|---|---|
| `v` | `u64` | 是 | 数据 schema 版本 |
| `updated` | `u64` | 是 | 生成时间戳（Unix 秒） |
| `source` | `string` | 是 | 数据来源说明 |
| `count` | `u64` | 是 | `entries` 数组长度 |
| `entries` | `array` | 是 | 词条数组，每条为定长数组 |

#### entries 数组

新版 payload 中的每个词条都是形如 `[wiki_id, chinese, english, kind]` 的四元素数组：

| 位置 | 名称 | 类型 | 缺省行为 |
|---|---|---|---|
| 0 | `wiki_id` | 数字 | 必填 |
| 1 | `chinese` | 字符串 | 必填 |
| 2 | `english` | 字符串或 null | 空字符串会转为 None |
| 3 | `kind` | 字符串 | 不存在或缺失时默认为 `mod` |

`kind` 取值包括 `mod`、`modpack`，种子库也包含 `resourcepack`。该字段支持未来扩展至 `datapack`、`shader` 等类型。

#### 发布输出流程

```mermaid
flowchart TD
    Start(["开始"]) --> FetchMods["抓取模组列表页面"]
    FetchMods --> FetchPacks["抓取整合包列表页面"]
    FetchPacks --> ParseEntries["解析每页词条"]
    ParseEntries --> ValidateChinese{"中文名是否为空或不含中文？"}
    ValidateChinese -->|是| Drop["丢弃该条目"]
    ValidateChinese -->|否| AddKind["添加 kind 字段"]
    AddKind --> Collect["合并所有条目"]
    Collect --> CheckFailed{"失败页比例是否超过阈值？"}
    CheckFailed -->|是| Abort["放弃写入，保留旧库"]
    CheckFailed -->|否| Sort["按类型与 id 排序"]
    Sort --> Compress["序列化为压缩 JSON"]
    Compress --> WriteTmp["写入临时文件"]
    WriteTmp --> Replace["原子替换原文件"]
    Replace --> Finish(["完成"])
    Abort --> Finish
```

**图表来源**
- [scripts/sync-mcmod-db.py:100-140](file://scripts/sync-mcmod-db.py#L100-L140)
- [scripts/sync-mcmod-db.py:170-202](file://scripts/sync-mcmod-db.py#L170-L202)

**章节来源**
- [scripts/sync-mcmod-db.py:20-40](file://scripts/sync-mcmod-db.py#L20-L40)
- [scripts/sync-mcmod-db.py:80-95](file://scripts/sync-mcmod-db.py#L80-L95)
- [scripts/sync-mcmod-db.py:170-202](file://scripts/sync-mcmod-db.py#L170-L202)

### Schema v1 与 Schema v2 的差异

| 维度 | v1 | v2 |
|---|---|---|
| schema 字段值 | 未显式提供，解析回退为 1 | 显式为 2 |
| `entries` 元素长度 | 通常为 `[wiki_id, chinese, english|null]` | 固定为 `[wiki_id, chinese, english|null, kind]` |
| 条目类型信息 | 没有 | 有 |
| 构建来源 | 仅模组分类目录 | 模组全库 plus 整合包列表 |
| 客户端默认类型 | 无法区分 | 缺失时回退为 `mod` |
| 本地文件名 | 旧缓存未嵌入版本 | `moddb-v2.json` |
| 过期行为 | 无显式版本比较 | schema 低于 `MODDB_SCHEMA` 时强制重新下载 |

v2 的关键演进是引入 `kind` 字段，使客户端可以按模组或整合包类型进行筛选，并且新版构建产物不再遗漏整合包。

**章节来源**
- [src-tauri/src/moddb.rs:62-68](file://src-tauri/src/moddb.rs#L62-L68)
- [src-tauri/src/moddb.rs:110-120](file://src-tauri/src/moddb.rs#L110-L120)
- [scripts/sync-mcmod-db.py:170-190](file://scripts/sync-mcmod-db.py#L170-L190)
- [scripts/build-mcmod-db.py:85-120](file://scripts/build-mcmod-db.py#L85-L120)

### 兼容解析逻辑

`decode_db` 对 `fields.get(2)` 与 `fields.get(3)` 的处理方式体现了明确的向后兼容思路：

1. `fields.first()` 对应 `wiki_id`；取不到则跳过该条目。
2. `fields.get(1)` 对应 `chinese`；取不到则跳过该条目。
3. `fields.get(2)` 对应 `english`：
   - 若存在且是非空字符串，则保留；
   - 否则为 None。
4. `fields.get(3)` 对应 `kind`：
   - 若存在且非空，使用其值；
   - 否则默认为 `mod`。

因此 v1 文件虽然不带 `kind`，也能正常解析，只是所有条目被视作 `mod`。如果整个 entries 为空或无法得到任何有效条目，解析器返回错误。

```mermaid
flowchart TD
    Item(["解析一个 entries 元素"]) --> Fields{"是数组？"}
    Fields -->|否| Skip["跳过该元素"]
    Fields -->|是| IdCheck{"字段[0] 是数字？"}
    IdCheck -->|否| Skip
    IdCheck -->|是| CnCheck{"字段[1] 是字符串？"}
    CnCheck -->|否| Skip
    CnCheck -->|是| EnglishCheck{"字段[2] 是否存在且非空？"}
    EnglishCheck -->|是| SetEn["english = 字符串"]
    EnglishCheck -->|否| SetNull["english = None"]
    SetEn --> KindCheck{"字段[3] 是否存在且非空？"}
    SetNull --> KindCheck
    KindCheck -->|是| SetKind["kind = 实际值"]
    KindCheck -->|否| SetDefault["kind = mod"]
    SetKind --> Push["构造 ModDbEntry"]
    SetDefault --> Push
    Push --> Next(["继续下一个元素"])
    Skip --> Next
```

**图表来源**
- [src-tauri/src/moddb.rs:110-160](file://src-tauri/src/moddb.rs#L110-L160)

**章节来源**
- [src-tauri/src/moddb.rs:110-160](file://src-tauri/src/moddb.rs#L110-L160)

### 刷新与失效策略

| 机制 | 判断条件 | 行为 |
|---|---|---|
| 文件年龄检测 | 当前时间减去文件修改时间 | 小于 `REFRESH_SECS` 时可复用缓存 |
| 内存缓存校验 | 本地文件未超期且已解析 | 直接返回 `Arc<ModDb>` |
| schema 校验 | 内存或文件中的 `schema` 大于等于 `MODDB_SCHEMA` | 可复用，否则重新下载 |
| 本地旧 schema 文件 | 无法在内存命中 | 读取本地文件并校验 schema |
| 下载成功 | 解压与解析通过 | 覆盖本地文件并刷新内存缓存 |
| 下载失败 | 所有 `MODDB_URLS` 不可用 | 读取本地已有文件，若存在则继续使用 |

`REFRESH_SECS` 为 14 天，意味着两周内即使网络恢复也不会频繁重新下载。若本地文件 schema 早于 v2，即使未过期也会进入下载分支，确保升级后获取带 `kind` 的新数据。

**章节来源**
- [src-tauri/src/moddb.rs:48-55](file://src-tauri/src/moddb.rs#L48-L55)
- [src-tauri/src/moddb.rs:161-210](file://src-tauri/src/moddb.rs#L161-L210)

### 发布地址与下载失败回退

`download_db` 会遍历 `MODDB_URLS`。只要某个地址返回 HTTP 成功且响应体大于 16 字节，就立即使用该结果；否则记录错误信息并继续下一个地址。全部失败时返回错误。

`moddb_entries` 的错误边界设计是：**任何下载或解码失败都不应阻断普通搜索**。它先尝试下载并写入新文件；若失败，再读取已有本地文件，成功解析后即可返回。这意味着：

- 首次安装或本地无任何文件时，会返回 None。
- 本地已有 v1 或 v2 数据库时，下载失败会回退到本地数据。
- 数据库质量只影响「中文精准命中」，不参与普通搜索结果排序。

**章节来源**
- [src-tauri/src/moddb.rs:128-160](file://src-tauri/src/moddb.rs#L128-L160)
- [src-tauri/src/moddb.rs:161-210](file://src-tauri/src/moddb.rs#L161-L210)

### 同步脚本的构建管线

`sync-mcmod-db.py` 承担以下职责：

| 阶段 | 实现要点 |
|---|---|
| 抓取 | 分别抓取模组列表与整合包列表，首页用于统计页数 |
| 分页 | 通过正则匹配当前页码范围，默认全部翻页，也可限制 |
| 并发 | 使用线程池抓取第 2 页起的数据 |
| 重试 | 第一轮失败的页面以串行方式再次尝试 |
| 解析 | 用正则提取 `wiki_id`、中文名和英文名，并清洗 HTML 标签、多余空白、`[缩写]` 前缀 |
| 过滤 | 缺少中文名或不包含汉字字符的条目被丢弃 |
| 组装 | 按 `kind` 不为 `mod` 排在前面、再按 id 排序，写入 `v=2` 的 payload |
| 压缩 | 使用 gzip，压缩级别为 9 |
| 原子替换 | 先写入 `输出名.tmp`，再执行 `os.replace` |
| 失败页保护 | 当失败页数量超过 `max(3, 页面总数 × 2%)` 时退出并放弃写入 |

脚本默认的构建输出为 `build/moddb.json.gz`，并可通过 `--out` 指定路径；页面抓取结果缓存在 `--cache` 目录，默认 TTL 为 20 小时，可通过 `--refresh` 强制刷新。

**章节来源**
- [scripts/sync-mcmod-db.py:1-40](file://scripts/sync-mcmod-db.py#L1-L40)
- [scripts/sync-mcmod-db.py:40-140](file://scripts/sync-mcmod-db.py#L40-L140)
- [scripts/sync-mcmod-db.py:140-202](file://scripts/sync-mcmod-db.py#L140-L202)

### 本地文件版本隔离

`db_file` 始终返回 `data_dir(app)` 下的 `moddb-v2.json`。这种命名约定带来三个好处：

1. v2 数据库不会与可能存在的 v1 文件互相覆盖。
2. 客户端升级后，新库一定会因为文件名变化而重新下载。
3. 即便旧库还在磁盘上，也不再被默认路径命中。

```mermaid
stateDiagram-v2
    [*] --> 检查内存缓存
    检查内存缓存 --> 命中返回 : 文件未超期且 schema 达标
    检查内存缓存 --> 检查本地文件 : 内存未命中
    检查本地文件 --> 命中返回 : schema 达标
    检查本地文件 --> 下载刷新 : schema 过旧或文件不存在
    下载刷新 --> 解析成功 : JSON 合法且 entries 非空
    下载刷新 --> 回退本地文件 : 下载或解析失败
    解析成功 --> 写入本地文件
    解析成功 --> 写入内存缓存
    回退本地文件 --> 返回本地数据
    写入本地文件 --> 返回新数据
    返回新数据 --> [*]
    返回本地数据 --> [*]
```

**图表来源**
- [src-tauri/src/moddb.rs:123-126](file://src-tauri/src/moddb.rs#L123-L126)
- [src-tauri/src/moddb.rs:161-210](file://src-tauri/src/moddb.rs#L161-L210)

**章节来源**
- [src-tauri/src/moddb.rs:123-126](file://src-tauri/src/moddb.rs#L123-L126)
- [src-tauri/src/moddb.rs:161-210](file://src-tauri/src/moddb.rs#L161-L210)

### 运行期命名空间失效机制

除数据库文件外，客户端还维护运行期结果缓存，键形式为 `query → (时间戳, 英文名列表)`。加载缓存时会调用 `retain`，仅保留键以 `LIVE_CACHE_NS` 为前缀的条目。这一机制的作用如下：

- 解析逻辑、MC百科搜索页结构或结果格式变更时，只需递增 `LIVE_CACHE_NS`。
- 新版本启动后，旧条目不会被使用，避免脏数据干扰新的搜索结果合并逻辑。
- 缓存文件本身不做强制删除，而是通过筛选实现“静默清理”。

此外，该运行期缓存采用容量截断策略：当条目超过 300 条时丢弃最旧的一半，避免持久文件无限增长。

**章节来源**
- [src-tauri/src/moddb.rs:65-68](file://src-tauri/src/moddb.rs#L65-L68)
- [src-tauri/src/moddb.rs:460-520](file://src-tauri/src/moddb.rs#L460-L520)

### 搜索与精准匹配流程

精准匹配入口首先对查询词进行去重，然后从 `ModDb.entries` 中按 `kind` 过滤、计算分值并排序：

| 分值 | 判定依据 |
|---|---|
| 100 | 查询词与中文名完全相等 |
| 80 | 中文名以查询词开头 |
| 70 | 查询词出现在中文名的连续子串中 |
| 60 | 最长公共子序列比率不低于 0.7 |
| 0 | 不纳入结果 |

命中结果按评分降序、中文名长度升序、英文名称升序排列，最多保留 12 条。随后会从中抽取英文名，最多 `MAX_LOOKUPS` 个，并对每个英文名发起 Modrinth 搜索。搜索结果按项目 id 去重，单个英文名最多贡献 `MAX_PER_NAME` 条命中，最终最多保留 `MAX_PRECISE` 条。

```mermaid
flowchart TD
    Query(["查询词"]) --> Filter["按 kind 过滤条目"]
    Filter --> Score["按相等、前缀、包含、相似度打分"]
    Score --> Sort["按分数、中文名长度、英文名排序"]
    Sort --> LimitMatches["最多保留 12 条"]
    LimitMatches --> Names["抽取英文名将重复项去重"]
    Names --> Mods["并发发起 Modrinth 搜索"]
    Mods --> Dedup["按项目 id 去重"]
    Dedup --> LimitMods["单个名称最多贡献 2 条"]
    LimitMods --> Final(["最多返回 8 条精准结果"])
```

**图表来源**
- [src-tauri/src/moddb.rs:215-300](file://src-tauri/src/moddb.rs#L215-L300)
- [src-tauri/src/moddb.rs:300-450](file://src-tauri/src/moddb.rs#L300-L450)

**章节来源**
- [src-tauri/src/moddb.rs:215-300](file://src-tauri/src/moddb.rs#L215-L300)
- [src-tauri/src/moddb.rs:300-450](file://src-tauri/src/moddb.rs#L300-L450)

### 旧版构建脚本定位

`scripts/build-mcmod-db.py` 已被标记为已弃用。它只抓取模组分类目录 24 的页面，payload 不携带 `kind` 字段，也不包含整合包数据。当前服务端每日定时任务使用 `sync-mcmod-db.py` 构建新版库。旧脚本保留的原因是与早期构建流程和产出路径相关，不应再作为新增功能入口。

**章节来源**
- [scripts/build-mcmod-db.py:1-25](file://scripts/build-mcmod-db.py#L1-L25)
- [scripts/build-mcmod-db.py:85-127](file://scripts/build-mcmod-db.py#L85-L127)

## 依赖关系分析

```mermaid
graph LR
    McMod["MC百科公开目录"] --> Sync["sync-mcmod-db.py"]
    Sync --> Payload["moddb.json.gz"]
    Payload --> Urls["MODDB_URLS"]
    Urls --> Tauri["src-tauri/src/moddb.rs"]
    Tauri --> Local["moddb-v2.json"]
    Tauri --> Live["moddb-live-cache.json"]
    Tauri --> Modrinth["Modrinth 搜索接口"]
    Seed["mcmod-name-seed.json"] --> Resolve["服务端 /resolve 合并"]
```

**图表来源**
- [scripts/sync-mcmod-db.py:20-40](file://scripts/sync-mcmod-db.py#L20-L40)
- [src-tauri/src/moddb.rs:40-55](file://src-tauri/src/moddb.rs#L40-L55)
- [scripts/mcmod-name-seed.json:1-10](file://scripts/mcmod-name-seed.json#L1-L10)

### 关键依赖与风险点

| 依赖 | 用途 | 风险点 |
|---|---|---|
| MC百科公开列表页 | 构建模组与整合包中文名清单 | WAF限流、网页结构变更 |
| 多个 `MODDB_URLS` | 提高可用性 | 部分链接为历史版本或静态快照 |
| gzip 压缩 | 降低传输体积 | 解压失败需明确报错 |
| 内存 `OnceLock` 与 `Mutex` | 单例化数据库对象 | 高并发场景下加锁开销较小但需保持有序 |
| Tokio task | 并发反查 Modrinth | 每个请求 6 秒超时，过多请求会增加外部依赖失败概率 |
| 运行期缓存 | 减少重复请求 | 命名空间必须随解析逻辑变更递增 |

**章节来源**
- [scripts/sync-mcmod-db.py:100-140](file://scripts/sync-mcmod-db.py#L100-L140)
- [src-tauri/src/moddb.rs:90-105](file://src-tauri/src/moddb.rs#L90-L105)
- [src-tauri/src/moddb.rs:300-450](file://src-tauri/src/moddb.rs#L300-L450)

## 性能考量

1. **数据库下载次数少**  
   单次运行内通过 `OnceLock` 持有 `Arc<ModDb>`，文件年龄小于 `REFRESH_SECS` 时几乎不会产生额外 I/O。

2. **磁盘扫描成本低**  
   精准匹配针对的是 `ModDb.entries`，每次搜索是一次线性扫描。由于词条规模可控，且查询词通常很短，整体开销可接受。

3. **最长公共子序列复杂度**  
   该函数时间与空间均约为 `O(rows × cols)`，但查询词极短，实际常数很小。

4. **并发反查 Modrinth**  
   将英文名请求拆分为多个任务，避免早期逐个串行导致的延迟累积。同时用 `MAX_LOOKUPS`、`MAX_PER_NAME`、`MAX_PRECISE` 三重上限控制结果数量和外部请求量。

5. **压缩级别取舍**  
   同步脚本使用 `gzip.compress(raw, 9)`，优先追求文件体积而非压缩速度，适合离线分发与低带宽环境。

6. **原子写入减少损坏风险**  
   构建脚本先把内容写入 `.tmp`，成功后再原子替换目标文件，避免多进程或异常中断导致半成品数据库落盘。

7. **失败页阈值降低脏数据概率**  
   当失败页比例超过 2%（至少 3 个）时拒绝产出，避免把残缺数据部署成最新发布版本。

**章节来源**
- [scripts/sync-mcmod-db.py:170-202](file://scripts/sync-mcmod-db.py#L170-L202)
- [src-tauri/src/moddb.rs:215-300](file://src-tauri/src/moddb.rs#L215-L300)
- [src-tauri/src/moddb.rs:300-450](file://src-tauri/src/moddb.rs#L300-L450)

## 故障排查

| 现象 | 可能原因 | 建议排查方式 |
|---|---|---|
| 中文精准命中缺失，普通搜索正常 | 本地数据库缺失、过期仍未刷新、或下载全部失败 | 检查 `data_dir` 下是否存在 `moddb-v2.json` 及其修改时间 |
| 升级后仍然出现旧顺序结果 | 内存缓存未失效 | 确认 `LIVE_CACHE_NS` 是否递增，并清除 `moddb-live-cache.json` |
| 下载全部失败 | 所有 `MODDB_URLS` 不通或返回过小响应 | 逐一测试 `mc.qlm.org.cn`、`aurora.qlm.org.cn`、`mcdles.us.ci`、jsdelivr 与 GitHub Releases |
| 数据库内容为空 | JSON 解析成功但 entries 为空 | 查看服务器日志中 `moddb 内容为空` 相关错误 |
| 解压失败 | 响应不是合法 gzip | 检查上游是否返回了 HTML 错误页 |
| 同步构建被放弃 | 失败页超过 2% | 查看控制台中的失败页数量与总页数，减少并发或等待限流解除 |
| 旧库不走新 kind 筛选 | 本地仍是 schema 1 文件 | 确认文件名为 `moddb-v2.json`，并在下次启动时重新下载 |

**章节来源**
- [src-tauri/src/moddb.rs:110-160](file://src-tauri/src/moddb.rs#L110-L160)
- [src-tauri/src/moddb.rs:161-210](file://src-tauri/src/moddb.rs#L161-L210)
- [scripts/sync-mcmod-db.py:100-140](file://scripts/sync-mcmod-db.py#L100-L140)

## 结论

模组中文名数据库是一个**增强而非强依赖**的功能：

- **Schema 演进清晰**：v2 通过新增 `kind` 字段补齐模组与整合包的类型信息；客户端对 `fields.get(2)` 和 `fields.get(3)` 的缺省处理保证了 v1 数据仍可被正确解析。
- **失效策略合理**：14 天的 `REFRESH_SECS`、schema 比较、`moddb-v2.json` 文件名隔离，以及 `LIVE_CACHE_NS="v3:"` 的命名空间失效，共同避免了陈旧数据长期滞留。
- **发布冗余充分**：六个发布地址覆盖了服务主源、镜像、静态托管与 GitHub Releases，其中任一个可用即可获得新库。
- **构建管线健壮**：并发抓取、串行重试、2% 失败页阈值保护与 gzip 级别 9 的输出配合原子替换，使发布产物在质量和一致性上有双重保障。
- **设计意图明确**：下载失败时回退本地旧文件，精准匹配受影响，但普通搜索不中断，符合“容错优先”的启动器体验目标。

维护者后续如需调整解析或缓存格式，应同时递增 `LIVE_CACHE_NS`，并保持 `decode_db` 对 `fields.get(2)` 与 `fields.get(3)` 的宽容性，以便旧库平滑退役。

[本节为总结性说明，不直接分析具体代码片段，因此不提供来源]