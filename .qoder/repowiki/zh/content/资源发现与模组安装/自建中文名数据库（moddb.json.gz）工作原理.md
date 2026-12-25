# 自建中文名数据库（moddb.json.gz）工作原理

<cite>
**本文档引用的文件**
- [scripts/sync-mcmod-db.py](file://scripts/sync-mcmod-db.py)
- [scripts/refresh-moddb-from-mirror.py](file://scripts/refresh-moddb-from-mirror.py)
- [scripts/build-mcmod-db.py](file://scripts/build-mcmod-db.py)
- [src-tauri/src/moddb.rs](file://src-tauri/src/moddb.rs)
- [moddb/README.md](file://moddb/README.md)
- [server/systemd/aurora-moddb-sync.service](file://server/systemd/aurora-moddb-sync.service)
- [server/systemd/aurora-moddb-sync.timer](file://server/systemd/aurora-moddb-sync.timer)
- [scripts/mcmod-name-seed.json](file://scripts/mcmod-name-seed.json)
</cite>

## 目录
1. [简介](#简介)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [关键组件详细分析](#关键组件详细分析)
6. [依赖关系分析](#依赖关系分析)
7. [性能考量](#性能考量)
8. [故障排查指南](#故障排查指南)
9. [结论](#结论)
10. [附录：数据流与字段说明](#附录数据流与字段说明)

## 简介

Aurora 启动器的「中文精准匹配」能力依赖一份自建的中文名映射数据库 `moddb.json.gz`。这份数据的来源是 MC百科公开页面，由服务端每日定时同步抓取、清洗并压缩后，以 gzip JSON 格式发布到一组回退地址；启动器按优先级顺序下载，解析后加载进内存和本地缓存，用于把「旅行者背包」「精妙背包」之类的中文关键词反向定位到 Modrinth 上的精确模组。

整个流水线分为三段：

- **构建侧**：Python 脚本 `sync-mcmod-db.py` 从 MC百科的模组全库 `modlist.html` 与整合包列表 `modpack.html` 逐页抓取标题，提取 wiki 编号、中文名、英文名及类型，输出 v2 结构的 payload，最后原子替换为 `moddb.json.gz`。抓取跑在 **154.222.28.228**（`aurora-moddb-crawl.timer`，每日 03:30），因为 45.205.23.64 的出口 IP 自 2026-12-08 起被 MC百科防火墙封禁；产物落在 `https://mcdles.us.ci/download/moddb.json.gz`，且刻意**不带签名**（154 上没有私钥）。
- **签名与发布侧**：45 的 `aurora-moddb-sync.timer`（每日 04:20）跑 `refresh-moddb-from-mirror.py`，从上面的公开镜像 HTTPS 拉回产物，先做内容校验（schema v2、条目数下限、逐条目类型/长度、`updated` 必须比线上更新），通过后用 `/root/moddb-sign.key` 生成 `.sig`（ECDSA P-256 / SHA-256）并安装到 `mc.qlm.org.cn` 与分发站 `aurora.qlm.org.cn/download`；校验不过或镜像不比线上新就原样不动。私钥只在 45，仓库里没有。静态快照兜底另见仓库 `moddb/`（jsDelivr 按 tag 固定，保证 `.gz` 与 `.sig` 配对一致）与 GitHub Release。
- **消费侧**：Rust 模块 `moddb.rs` 维护五路 HTTPS 下载 URL、内置验签公钥、14 天过期刷新策略、本地版本滚动缓存键，并在库未命中时通过 MC百科搜索或自有 `/resolve` 服务做运行时兜底。下载时优先返回**验签通过**的那一路；某一路签名校验失败就直接跳过（视为被篡改），只有所有源都没有可用签名时，才退回第一个无签名产物兜底，避免整条精准匹配链路断掉。

这套设计的目标是让中文关键词不再只命中模糊翻译摘要，而是能通过「中文名 → 英文名 → Modrinth」的反查链路置顶真正匹配的模组，同时在网络抖动、源失效、版本变更等异常下保持主搜索流程可用。

## 项目结构

与中文名数据库直接相关的代码分散在 Python 构建脚本、Rust 消费模块、系统服务定义和辅助种子文件中：

| 路径 | 职责 |
| --- | --- |
| `scripts/sync-mcmod-db.py` | 主力抓取脚本（跑在 154），抓取模组全库与整合包，生成 v2 payload 并原子替换 |
| `scripts/refresh-moddb-from-mirror.py` | 45 侧消费脚本：拉取 154 镜像 → 内容校验 → 签名 → 安装到两个站点（含旧库备份） |
| `scripts/build-mcmod-db.py` | 旧版构建脚本，仅覆盖分类 24 子类，已弃用仅供历史参考 |
| `scripts/mcmod-name-seed.json` | 种子库，补充分类目录未收录的知名模组中英文对照 |
| `src-tauri/src/moddb.rs` | 启动器消费端：URL 回退、验签、解码、缓存、精准匹配、运行时兜底 |
| `server/systemd/aurora-moddb-crawl.timer` | 154 上的定时器，每日 03:30 触发抓取（必须早于 45 的拉取） |
| `server/systemd/aurora-moddb-crawl.service` | 154 上的抓取服务，`--no-sign` 输出无签名产物到 `mcdles.us.ci/download` |
| `server/systemd/aurora-moddb-sync.timer` | 45 上的定时器，每日 04:20 触发拉取与签名发布 |
| `server/systemd/aurora-moddb-sync.service` | 45 上的服务单元，执行 `refresh-moddb-from-mirror.py` |
| `moddb/README.md` | 产出物说明、重建命令与服务端部署约定 |

```mermaid
graph TB
    subgraph "154 · 抓取"
        CTIMER["aurora-moddb-crawl.timer<br/>03:30 触发"]
        CSERVICE["aurora-moddb-crawl.service<br/>systemd oneshot"]
        SYNC["sync-mcmod-db.py<br/>模组+整合包抓取"]
        MIRROR["mcdles.us.ci/download<br/>moddb.json.gz（无签名）"]
    end

    subgraph "45 · 校验与签名"
        TIMER["aurora-moddb-sync.timer<br/>04:20 触发"]
        SERVICE["aurora-moddb-sync.service<br/>systemd oneshot"]
        REFRESH["refresh-moddb-from-mirror.py<br/>结构/条目数/时间戳校验"]
        KEY["/root/moddb-sign.key<br/>ECDSA P-256"]
        OUT["mc.qlm.org.cn + 分发站<br/>moddb.json.gz + .sig"]
    end

    SEED["mcmod-name-seed.json<br/>种子库"]

    subgraph "消费端"
        MODDB_RS["moddb.rs<br/>URL 回退 / 解码 / 缓存 / 查找"]
        SEARCH["MC百科搜索 / /resolve<br/>运行时兜底"]
        MODRINTH["Modrinth API"]
    end

    CTIMER --> CSERVICE
    CSERVICE --> SYNC
    SYNC -->|"os.replace 原子写"| MIRROR
    TIMER --> SERVICE
    SERVICE --> REFRESH
    REFRESH -->|"HTTPS 拉取"| MIRROR
    REFRESH -->|"校验通过后签名"| KEY
    KEY --> OUT
    OUT -->|"MODDB_URLS 五路回退"| MODDB_RS
    SEED -.->|"服务端 /resolve 合并"| SEARCH
    MODDB_RS --> SEARCH
    MODDB_RS --> MODRINTH
```

**图表来源**
- [scripts/sync-mcmod-db.py:28-31](file://scripts/sync-mcmod-db.py#L28-L31)
- [scripts/sync-mcmod-db.py:157-201](file://scripts/sync-mcmod-db.py#L157-L201)
- [server/systemd/aurora-moddb-sync.timer:1-10](file://server/systemd/aurora-moddb-sync.timer#L1-L10)
- [server/systemd/aurora-moddb-crawl.service:1-16](file://server/systemd/aurora-moddb-crawl.service#L1-L16)
- [server/systemd/aurora-moddb-crawl.timer:1-11](file://server/systemd/aurora-moddb-crawl.timer#L1-L11)
- [scripts/refresh-moddb-from-mirror.py:1-174](file://scripts/refresh-moddb-from-mirror.py#L1-L174)
- [server/systemd/aurora-moddb-sync.service:1-16](file://server/systemd/aurora-moddb-sync.service#L1-L16)
- [src-tauri/src/moddb.rs:24-53](file://src-tauri/src/moddb.rs#L24-L53)

## 核心组件

### 主力同步脚本 `sync-mcmod-db.py`

该脚本负责把 MC百科的模组与整合包列表聚合成 v2 数据库。它的主要行为包括：

- 通过 `SOURCES = [("mod", BASE + "/modlist.html"), ("modpack", BASE + "/modpack.html")]` 分别声明两个数据源；模组全库约 1033 页 / 33051 条，整合包约 49 页 / 1541 条。
- 使用 `ENTRY_RE` 正则从 `<p class="name">` 与 `<p class="ename">` 中捕获 `(wiki_id, 中文名, 英文名)`。
- `clean()` 先去除所有 HTML 标签，再做 HTML 实体反转、`\xa0` 转空格与连续空白归一化。
- `TAG_PREFIX_RE` 去掉 `[IC2]`、`[SBP]` 这类缩写前缀，避免「工业时代2」只能命中含分号的词条而不能完全相等命中。
- `CJK_RE` 筛掉无 CJK 字符的无效条目，减少噪声。
- `crawl()` 先拉取第 1 页获取总页数，再并发抓取后续页面；失败页在首轮完成后做一次串行重试，以降低并发触发的 WAF 限流影响。
- 失败页超过 `max(3, int(pages * 0.02))` 时直接 `sys.exit`，不写入半成品，从而保留已有的有效库。
- 最终把 `{ "v": 2, "updated", "source", "count", "entries": [[id, cn, en, kind]] }` 序列化后 gzip 压缩到 `.tmp`，再 `os.replace` 原子替换目标文件。

```mermaid
flowchart TD
    Start(["进入 main()"]) --> ParseArgs["解析 --out / --cache / --refresh 等参数"]
    ParseArgs --> MkdirCache["创建 --cache 目录"]
    MkdirCache --> LoopSources["遍历 SOURCES：mod 与 modpack"]
    LoopSources --> FirstPage["fetch 第 1 页并解析总页数"]
    FirstPage --> CountPages["计算 pages（受 max-pages 限制）"]
    CountPages --> ConcurrentCrawl["并发抓取第 2..pages 页"]
    ConcurrentCrawl --> CheckFailed{"失败页是否超过阈值"}
    CheckFailed -->|否| RetrySerial["串行重试失败页"]
    CheckFailed -->|是| AbortWrite["放弃写入并退出"]
    RetrySerial --> MoreFailed{"再次检查失败比例"}
    MoreFailed -->|超过阈值| AbortWrite
    MoreFailed -->|未超过| MergeEntries["合并去重结果"]
    MergeEntries --> Sort["按 kind 与 id 排序"]
    Sort --> BuildPayload["组装 v2 payload"]
    BuildPayload --> GzipTmp["gzip 压缩到 .tmp 文件"]
    GzipTmp --> Replace["os.replace 原子替换输出"]
    Replace --> Done(["完成"])
```

**图表来源**
- [scripts/sync-mcmod-db.py:32-71](file://scripts/sync-mcmod-db.py#L32-L71)
- [scripts/sync-mcmod-db.py:73-155](file://scripts/sync-mcmod-db.py#L73-L155)
- [scripts/sync-mcmod-db.py:157-201](file://scripts/sync-mcmod-db.py#L157-L201)

**本节源文件**
- [scripts/sync-mcmod-db.py:1-7](file://scripts/sync-mcmod-db.py#L1-L7)
- [scripts/sync-mcmod-db.py:8-31](file://scripts/sync-mcmod-db.py#L8-L31)
- [scripts/sync-mcmod-db.py:32-71](file://scripts/sync-mcmod-db.py#L32-L71)
- [scripts/sync-mcmod-db.py:73-155](file://scripts/sync-mcmod-db.py#L73-L155)
- [scripts/sync-mcmod-db.py:157-201](file://scripts/sync-mcmod-db.py#L157-L201)

### 旧版构建脚本 `build-mcmod-db.py`（已弃用）

该脚本仍保存在仓库中，但仅覆盖 MC百科「分类 24」这一模组子类，每次生产约三元组 `(id, cn, en)`，且不再更新。其要点是：

- 固定请求 `https://www.mcmod.cn/class/category/24-{page}.html`，每页约 115 条。
- 解析时用 `TITLE_RE` 抽取类别链接中的 `id` 和标题文本。
- `split_title()` 先用正则取出末尾括号内的英文，再去掉 `[缩写]` 前缀。
- 没有 `kind` 字段，也没有新版脚本的整站列表覆盖范围。
- 产物同样为 gzip JSON，但 schema 不含 `v` 字段时的默认解析逻辑由消费端处理。

由于新版脚本可以抓取完整模组库并包含整合包，旧脚本不再承担生产职责，仅作为历史实现参考。

**本节源文件**
- [scripts/build-mcmod-db.py:1-16](file://scripts/build-mcmod-db.py#L1-L16)
- [scripts/build-mcmod-db.py:17-43](file://scripts/build-mcmod-db.py#L17-L43)
- [scripts/build-mcmod-db.py:44-78](file://scripts/build-mcmod-db.py#L44-L78)
- [scripts/build-mcmod-db.py:79-127](file://scripts/build-mcmod-db.py#L79-L127)

### 种子库 `mcmod-name-seed.json`

这是一份运行时种子表，记录 MC百科分类目录未收录但仍具代表性的模组中文名与英文名对照。服务端的 `/resolve` 接口会将其与实时搜索结果合并，使像「背包」这类泛词也能反查到 `Traveler's Backpack`、`Sophisticated Backpacks` 等热门模组。该文件还附带部分材质包的种子条目，供非模组类型的搜索兜底使用。

**本节源文件**
- [scripts/mcmod-name-seed.json:1-6](file://scripts/mcmod-name-seed.json#L1-L6)
- [scripts/mcmod-name-seed.json:6-85](file://scripts/mcmod-name-seed.json#L6-L85)
- [scripts/mcmod-name-seed.json:170-200](file://scripts/mcmod-name-seed.json#L170-L200)

### 启动器消费模块 `moddb.rs`

消费端负责保证数据库「能读到、读得快、读旧也可靠」。关键机制如下：

- `MODDB_URLS` 是一个长度为 6 的回退数组，顺序为自建同步服务镜像 `mc.qlm.org.cn`、`aurora.qlm.org.cn`、`mcdles.us.ci`、jsDelivr GitHub 分支快照、GitHub Release `v0.7.2`、以及备用 HTTP 地址。只要有一个返回成功响应且字节数大于 16，就停止尝试。
- `REFRESH_SECS = 14 * 24 * 3600` 表示本地缓存超过 14 天后需要重新下载。
- `LIVE_CACHE_NS = "v3:"` 作为运行时名称缓存的命名空间前缀；当解析或排序逻辑升级时，通过递增版本号让旧缓存自动失效，避免因旧顺序导致「背包」漏掉旅行者背包与精妙背包。
- `MODDB_SCHEMA = 2` 表示 v2 结构带有 `kind` 列；若本地存在 schema 1 的旧库，也会在有效期届满时强制重新下载。
- `decode_db()` 先检测魔数判断是否为 gzip，再解析 JSON；如果 `entries` 为空则报错，否则按列顺序填充 `wiki_id`、`chinese`、`english`、`kind`，并把缺省类型恢复为 `mod`。
- `download_db()` 逐个尝试 `MODDB_URLS`，记录最后一次错误信息以便失败时向上抛出。
- `moddb_entries()` 的实现优先走内存缓存，再落到本地文件，最后才发起网络刷新；任何一层失败都退回本地旧文件，确保普通搜索不受影响。
- `moddb_lookup()` 对查询做「完全相等 > 前缀 > 包含 > 相似度」打分，并使用最长公共子序列计算余弦比值，评分 ≥ 0.7 得 60 分，超过阈值的结果最多取 12 条并按分数、中文字符数、英文名排序。
- `precise_modrinth_hits()` 收集最多 8 个英文名的反查任务，并发调用自有 Modrinth 反代与官方接口，每个请求 6 秒超时；命中结果先做归一化过滤、再按 `project_id` 去重，达到全局上限或单名上限即提前返回。
- `mcmod_live_english_names()` 是库未命中时的运行时兜底：先到本地带 `LIVE_CACHE_NS` 前缀的 `moddb-live-cache.json` 查找；未命中则优先请求 `https://mc.qlm.org.cn/resolve`，再退回到 MC百科搜索页的多页 HTML 解析，按「以查询词结尾 > 以查询词开头 > 其他」排序去重，最多保留 8 个英文名。

```mermaid
sequenceDiagram
    participant User as "用户"
    participant Launcher as "Aurora 启动器"
    participant ModDb as "moddb.rs"
    participant Mirror as "mc.qlm.org.cn"
    participant CDN as "jsDelivr / GitHub Release"
    participant Resolve as "/resolve 服务"
    participant Search as "MC百科搜索"
    participant Modrinth as "Modrinth API"

    User->>Launcher: 输入中文关键词
    Launcher->>ModDb: moddb_lookup(db, query, kind)
    ModDb->>Mirror: 首次下载 moddb.json.gz
    Mirror-->>ModDb: gzip payload
    ModDb->>ModDb: decode_db() 与 schema/v 校验
    ModDb->>ModDb: 命中后按精确度评分排序
    alt 命中并含有英文名
        ModDb->>Modrinth: precise_modrinth_hits(names, facets)
        Modrinth-->>ModDb: 匹配 hit JSON 列表
    else 库未命中
        ModDb->>Resolve: 请求 mc.qlm.org.cn/resolve?q=xxx
        alt resolve 未返回
            ModDb->>Search: 抓取第 1~6 页 HTML
            Search-->>ModDb: 搜索结果标题
            ModDb->>ModDb: parse_mcmod_search_html() 提取 (id, 中文, 英文)
        end
        ModDb->>ModDb: 写入带 LIVE_CACHE_NS 前缀的本地缓存
        ModDb->>Modrinth: 用得到的英文名继续反查
    end
    ModDb-->>Launcher: 精准命中与得分
    Launcher-->>User: 置顶显示真实匹配模组
```

**图表来源**
- [src-tauri/src/moddb.rs:24-53](file://src-tauri/src/moddb.rs#L24-L53)
- [src-tauri/src/moddb.rs:76-147](file://src-tauri/src/moddb.rs#L76-L147)
- [src-tauri/src/moddb.rs:193-277](file://src-tauri/src/moddb.rs#L193-L277)
- [src-tauri/src/moddb.rs:278-375](file://src-tauri/src/moddb.rs#L278-L375)
- [src-tauri/src/moddb.rs:540-648](file://src-tauri/src/moddb.rs#L540-L648)
- [src-tauri/src/moddb.rs:649-720](file://src-tauri/src/moddb.rs#L649-L720)

**本节源文件**
- [src-tauri/src/moddb.rs:1-23](file://src-tauri/src/moddb.rs#L1-L23)
- [src-tauri/src/moddb.rs:24-53](file://src-tauri/src/moddb.rs#L24-L53)
- [src-tauri/src/moddb.rs:54-75](file://src-tauri/src/moddb.rs#L54-L75)
- [src-tauri/src/moddb.rs:76-147](file://src-tauri/src/moddb.rs#L76-L147)
- [src-tauri/src/moddb.rs:148-192](file://src-tauri/src/moddb.rs#L148-L192)
- [src-tauri/src/moddb.rs:193-277](file://src-tauri/src/moddb.rs#L193-L277)
- [src-tauri/src/moddb.rs:278-375](file://src-tauri/src/moddb.rs#L278-L375)
- [src-tauri/src/moddb.rs:376-539](file://src-tauri/src/moddb.rs#L376-L539)
- [src-tauri/src/moddb.rs:540-720](file://src-tauri/src/moddb.rs#L540-L720)

### 服务端定时任务（154 抓取 + 45 签名）

同步拆成两台机器上的两条 systemd 链，重启后都能按计划补跑：

| 主机 | 配置项 | 值 | 作用 |
| --- | --- | --- | --- |
| 154 | `OnCalendar` | `*-*-* 03:30:00` | 每天凌晨抓取（必须早于 45 的拉取） |
| 154 | `RandomizedDelaySec` | `10m` | 随机延迟，避免抓取节奏被固化 |
| 154 | `Persistent` | `true` | 开机后补跑上次未执行的周期任务 |
| 154 | `ExecStart` | `python3 ... sync-mcmod-db.py --out /www/wwwroot/mcdles.us.ci/download/moddb.json.gz --cache /var/cache/aurora-moddb --no-sign` | 抓取并发布无签名产物 |
| 45 | `OnCalendar` | `*-*-* 04:20:00` | 每天凌晨拉取镜像并签名发布 |
| 45 | `ExecStart` | `python3 ... refresh-moddb-from-mirror.py --src https://mcdles.us.ci/download/moddb.json.gz` | 校验 → 签名 → 安装 |
| 45 | `Environment` | `PYTHONIOENCODING=utf-8` | 主机默认 POSIX locale，不设则日志里的中文被写成转义 |
| 两者 | `Type` / `Nice` / `IOSchedulingClass` | `oneshot` / `10` / `idle` | 短任务、低优先级，不抢生产负载 |

抓取端配合脚本内部的 `--cache /var/cache/aurora-moddb` 实现「20 小时 TTL 页面缓存 + 2% 失败页保护 + 串行重试」，使真正的重度翻页只在超期或明确 `--refresh` 时才发生；签名端只关心「拉到的是不是一份合规且更新过的库」，因此一次拉取只有几百 KB。旧的 `ExecStartPost` chown 已删除——权限由发布脚本自己处理，缺文件时也不会把服务标成失败。

**本节源文件**
- [server/systemd/aurora-moddb-sync.timer:1-10](file://server/systemd/aurora-moddb-sync.timer#L1-L10)
- [server/systemd/aurora-moddb-crawl.service:1-16](file://server/systemd/aurora-moddb-crawl.service#L1-L16)
- [server/systemd/aurora-moddb-crawl.timer:1-11](file://server/systemd/aurora-moddb-crawl.timer#L1-L11)
- [scripts/refresh-moddb-from-mirror.py:1-174](file://scripts/refresh-moddb-from-mirror.py#L1-L174)
- [server/systemd/aurora-moddb-sync.service:1-16](file://server/systemd/aurora-moddb-sync.service#L1-L16)

## 架构总览

整体工作流可以拆成三条线：

1. **数据构建线**：154 的定时任务激活服务单元，执行 `sync-mcmod-db.py`；脚本读取 `--cache` 中的前一版页面，必要时向 MC百科翻页抓取，解析后生成 v2 payload，再通过 `.tmp` + `os.replace` 原子落地到 `mcdles.us.ci/download/`。
2. **数据发布线**：45 的定时任务用 `refresh-moddb-from-mirror.py` 通过 HTTPS 拉回该产物，校验通过后用本机私钥签名，把 `moddb.json.gz` + `.sig` 一起装到 `mc.qlm.org.cn` 站点根目录和分发站 `download/`；`moddb/README.md` 同时说明仓库快照（jsDelivr 按 tag 固定）与 GitHub Release 作为静态备份。
3. **客户端消费线**：启动器按 `MODDB_URLS` 优先级依次请求，满足长度要求后先验签；验签通过立即返回，签名缺失则暂存为兜底，签名不符直接跳过该源。内存中存在且 schema 达标时复用 `Arc<ModDb>`，否则按 14 天 `REFRESH_SECS` 刷新的规则降级到本地文件或再次外网请求。

```mermaid
graph LR
    CTimer["aurora-moddb-crawl.timer<br/>154 · 03:30"] --> CService["aurora-moddb-crawl.service"]
    CService --> Script["sync-mcmod-db.py"]
    Script --> CacheDir["--cache 页面级缓存<br/>/var/cache/aurora-moddb"]
    Script --> Mirror["mcdles.us.ci/download<br/>moddb.json.gz（无签名）"]
    Timer["aurora-moddb-sync.timer<br/>45 · 04:20"] --> Service["aurora-moddb-sync.service"]
    Service --> Refresh["refresh-moddb-from-mirror.py"]
    Mirror -->|"HTTPS 拉取"| Refresh
    Refresh --> Key["/root/moddb-sign.key"]
    Key --> Output["mc.qlm.org.cn + 分发站<br/>moddb.json.gz + .sig"]
    Output --> Cdn["jsDelivr tag 快照"]
    Output --> Release["GitHub Release"]
    Client["Aurora 启动器"] --> Urls["MODDB_URLS 五路回退 + 验签"]
    Urls --> Decoded["decode_db() / 版本 & schema 校验"]
    Decoded --> Lookup["moddb_lookup()"]
    Lookup --> Fallback["/resolve 与 MC百科搜索"]
    Fallback --> Modrinth["Modrinth 精确反查"]
```

**图表来源**
- [server/systemd/aurora-moddb-sync.timer:1-10](file://server/systemd/aurora-moddb-sync.timer#L1-L10)
- [server/systemd/aurora-moddb-crawl.service:1-16](file://server/systemd/aurora-moddb-crawl.service#L1-L16)
- [server/systemd/aurora-moddb-crawl.timer:1-11](file://server/systemd/aurora-moddb-crawl.timer#L1-L11)
- [scripts/refresh-moddb-from-mirror.py:1-174](file://scripts/refresh-moddb-from-mirror.py#L1-L174)
- [server/systemd/aurora-moddb-sync.service:1-16](file://server/systemd/aurora-moddb-sync.service#L1-L16)
- [scripts/sync-mcmod-db.py:157-201](file://scripts/sync-mcmod-db.py#L157-L201)
- [src-tauri/src/moddb.rs:24-53](file://src-tauri/src/moddb.rs#L24-L53)
- [src-tauri/src/moddb.rs:148-192](file://src-tauri/src/moddb.rs#L148-L192)
- [src-tauri/src/moddb.rs:540-720](file://src-tauri/src/moddb.rs#L540-L720)
- [moddb/README.md:1-17](file://moddb/README.md#L1-L17)

## 关键组件详细分析

### 爬虫抓取与页级缓存

抓取函数首先判断 `--cache` 目录下是否已有对应页面且修改时间在 `CACHE_TTL = 20 * 3600` 内，并且文件大小超过 1000 字节；若是就直接返回，从而避免同一日内重复爬取。没有命中缓存时才建立带自定义 UA 的请求，成功后写回缓存、休眠 `DELAY = 0.25` 秒再返回，异常时按 `attempt` 指数回退重试三次，最后打印失败日志并返回空值。

`crawl()` 中并发窗口为 `WORKERS = 2`，对每一批完成的页进行进度汇报，遇到失败就把页号加入 `failed` 列表。第一轮结束后如果仍有失败页，会切换到串行模式重试；这样做的考虑是并发触发的限流通常在降速后恢复，串行反而更稳妥。

失败阈值的计算公式是 `max(3, int(pages * 0.02))`：小页面集合至少容忍 3 页失败，大页面集合容忍约 2% 的错误率。超过阈值就直接退出而不写入输出，这是保障数据库不会被大量空洞条目污染的关键保护。

```mermaid
flowchart TD
    Fetch(["fetch(url)"]) --> HasCache{"缓存文件存在<br/>且时间 < CACHE_TTL?"}
    HasCache -->|是| SizeOk{"大小 > 1000 字节?"}
    SizeOk -->|是| ReturnCached["直接返回缓存文本"]
    SizeOk -->|否| NetworkLoop["进入请求循环"]
    HasCache -->|否| NetworkLoop
    NetworkLoop --> TryFetch["urlopen 抓网页"]
    TryFetch --> Success{"状态良好且大小 > 1000?"}
    Success -->|是| WriteCache["写缓存并休眠 DELAY"]
    WriteCache --> ReturnText["返回 HTML"]
    Success -->|否| Retry["保存 last 异常并等待退避"]
    Retry --> MoreAttempt{"还有重试次数?"}
    MoreAttempt -->|是| TryFetch
    MoreAttempt -->|否| PrintFail["stderr 打印 fetch failed"]
    PrintFail --> ReturnNone["返回 None"]
```

**图表来源**
- [scripts/sync-mcmod-db.py:73-110](file://scripts/sync-mcmod-db.py#L73-L110)
- [scripts/sync-mcmod-db.py:112-155](file://scripts/sync-mcmod-db.py#L112-L155)

**本节源文件**
- [scripts/sync-mcmod-db.py:32-71](file://scripts/sync-mcmod-db.py#L32-L71)
- [scripts/sync-mcmod-db.py:73-110](file://scripts/sync-mcmod-db.py#L73-L110)
- [scripts/sync-mcmod-db.py:112-155](file://scripts/sync-mcmod-db.py#L112-L155)

### 标题解析与清理规则

解析入口是 `ENTRY_RE`，它会跨过换行一次性匹配 `<p class="name">` 中的 wiki id 和名称、以及紧随的 `<p class="ename">` 英文名称。随后 `parse_entries()` 对每个匹配项执行：

1. `clean(cn)` 删除标签、反转 HTML 实体、规范化空白。
2. 用 `TAG_PREFIX_RE` 移除开头的 `[缩写]` 前缀，提升精确匹配命中率。
3. 跳过空字符串或不含 CJK 字符的条目。
4. 对英文名也执行 `clean()`，把空值统一转换为 `Option<String>`。
5. 返回以 `(wiki_id, chinese, english, kind)` 构成的元组；最终由外层 `parse_entries(first, kind)` 的结果加上后续页面的结果一起以 `(kind, id)` 为键去重。

这种“保留原文、在匹配层裁剪”的做法使得搜索既能在相同前缀上拿到准确结果，也能容忍 `[SBP] 精妙背包 (Sophisticated Backpacks)` 这类带组织标记的真实页面标题。

**本节源文件**
- [scripts/sync-mcmod-db.py:32-71](file://scripts/sync-mcmod-db.py#L32-L71)
- [scripts/sync-mcmod-db.py:112-134](file://scripts/sync-mcmod-db.py#L112-L134)

### payload 结构与版本兼容

新版 payload 形如：

| 字段 | 含义 |
| --- | --- |
| `v` | 数据库 schema 版本，v2 起 `entries[i]` 有第四列 `kind` |
| `updated` | 构建时间的 Unix 秒，用于判断是否需要刷新 |
| `source` | 数据源描述，当前为 `mcmod.cn modlist + modpack list` |
| `count` | 条目总数 |
| `entries` | 二维数组，每项为 `[wiki_id, 中文名, 英文名|null, kind]` |

其中 `kind` 可能是 `mod`、`modpack`，旧版脚本导出的数据只有三列，消费端 `decode_db()` 会把第三列为空或不存在的情况转为 `None`，把第四列不存在或为空的情况转为 `"mod"`。测试用例也覆盖了旧格式的向后兼容：空的 `english` 不视为非法，只缺 `kind` 时默认模组类型。

**本节源文件**
- [scripts/sync-mcmod-db.py:8-14](file://scripts/sync-mcmod-db.py#L8-L14)
- [scripts/sync-mcmod-db.py:184-201](file://scripts/sync-mcmod-db.py#L184-L201)
- [src-tauri/src/moddb.rs:54-75](file://src-tauri/src/moddb.rs#L54-L75)

### 原子替换与写入保护

写入路径的设计重点是避免出现半写完的 `moddb.json.gz`：

1. 序列化 payload 并编码 UTF-8。
2. 用 `out + ".tmp"` 写出 gzip 压缩体。
3. 设置 `0o644` 权限。
4. 用 `os.replace(tmp, out)` 在同一文件系统上做原子替换。

即使进程在写 `.tmp` 时被中断，旧的完整文件依然有效；只有全部写完并通过原子替换后才暴露给下载方。结合失败页阈值保护，可以保证线上始终有一份合理的数据库副本。

**本节源文件**
- [scripts/sync-mcmod-db.py:184-201](file://scripts/sync-mcmod-db.py#L184-L201)

### 启动器 URL 回退与刷新策略

消费端的 `MODDB_URLS` 按以下顺序尝试：

1. `https://mc.qlm.org.cn/moddb.json.gz` —— 首选自建同步服务。
2. `https://aurora.qlm.org.cn/download/moddb.json.gz` —— 镜像分发站。
3. `https://mcdles.us.ci/download/moddb.json.gz` —— 第三方镜像。
4. `https://cdn.jsdelivr.net/gh/xcqm12/aurora-launcher@main/moddb/moddb.json.gz` —— jsDelivr 仓库快照。
5. `https://github.com/xcqm12/aurora-launcher/releases/download/v0.7.2/moddb.json.gz` —— Release 离线快照。
6. `http://mc.qlm.org.cn/moddb.json.gz` —— 备用 HTTP。

`download_db()` 对每个地址发送 GET 请求并携带启动器 UA；只有状态码成功且字节数大于 16 才视为有效响应，否则继续下一个。全部失败时把最后一个错误串返回。

刷新策略有三层：

- `file_age_secs()` 根据本地文件修改时间计算距今多少秒，缺失时返回最大值。
- 当年龄小于 `REFRESH_SECS = 14 * 24 * 3600`（14 天）且内存缓存中存在 schema ≥ `MODDB_SCHEMA` 的条目时直接复用。
- 本地文件存在但 schema 过旧也会解析确认，schema 达标才升级为内存缓存；否则仍需下载新库。

```mermaid
flowchart TD
    Entry(["moddb_entries()"]) --> Age["计算 file_age_secs()"]
    Age --> RefreshNeeded{"超过 REFRESH_SECS?"}
    RefreshNeeded -->|否| MemCheck{"内存中有 schema≥2 的条目?"}
    MemCheck -->|是| ReturnMem["直接返回 Arc<ModDb>"]
    MemCheck -->|否| LocalCheck["读取本地文件并 decode_db()"]
    LocalCheck --> SchemaOk{"schema≥2?"}
    SchemaOk -->|是| CacheMem["放入内存缓存并返回"]
    SchemaOk -->|否| Download
    RefreshNeeded -->|是| Download["按 MODDB_URLS 依次请求"]
    Download --> GotGood{"收到 > 16 字节的成功响应?"}
    GotGood -->|是| Decode["decode_db() 校验"]
    Decode --> SaveLocal["写本地文件并更新内存缓存"]
    Decode -->|失败| UseLocal["退回本地旧文件"]
    SaveLocal --> ReturnNew["返回新库"]
    UseLocal --> ReturnOld["返回旧库"]
```

**图表来源**
- [src-tauri/src/moddb.rs:24-53](file://src-tauri/src/moddb.rs#L24-L53)
- [src-tauri/src/moddb.rs:76-147](file://src-tauri/src/moddb.rs#L76-L147)

**本节源文件**
- [src-tauri/src/moddb.rs:24-53](file://src-tauri/src/moddb.rs#L24-L53)
- [src-tauri/src/moddb.rs:76-147](file://src-tauri/src/moddb.rs#L76-L147)
- [src-tauri/src/moddb.rs:193-277](file://src-tauri/src/moddb.rs#L193-L277)

### 本地缓存键与版本滚动失效

`LIVE_CACHE_NS = "v3:"` 用于区分不同解析版本的运行时缓存。每次加载缓存时会保留所有以该前缀开头的键，旧命名空间的残留条目会被丢弃，防止旧解析逻辑误用。

缓存文件 `moddb-live-cache.json` 采用 key → `(时间戳, 英文名列表)` 的结构，容量超过 300 条时会按时间戳排序并剔除最旧的一半，避免无限增长。TTL 设为 30 天，因此短期内相同查询不会反复请求远端接口。

当 `LIVE_CACHE_NS` 被升级到 `v4:` 时，客户端无需人工清理即可自动回归真实请求，这是用命名空间代替清理命令的版本滚动方案。

**本节源文件**
- [src-tauri/src/moddb.rs:39-47](file://src-tauri/src/moddb.rs#L39-L47)
- [src-tauri/src/moddb.rs:376-475](file://src-tauri/src/moddb.rs#L376-L475)

### 评分与排序

`match_score()` 把匹配结果量化为 0 到 100：

| 条件 | 分值 |
| --- | --- |
| 查询与中文名完全相等 | 100 |
| 中文名以查询为前缀 | 80 |
| 中文名包含查询 | 70 |
| LCS 相似比 ≥ 0.7 | 60 |
| 其它 | 0（不纳入结果） |

排序主键是分数，次键是中文字符数，再次键是英文名的字典序比较。这保证了「旅人标题」这样的前缀命中排在「旅人之路」之前，同分时较短标题优先。

**本节源文件**
- [src-tauri/src/moddb.rs:203-252](file://src-tauri/src/moddb.rs#L203-L252)
- [src-tauri/src/moddb.rs:253-277](file://src-tauri/src/moddb.rs#L253-L277)

### 英文反查与名称归一化

`normalize_name()` 先把名称转小写，再只保留 ASCII 字母数字，因此 `! ' - .` 等符号都被忽略，便于把 `Better Combat`、`Epic Fight` 等拼写差异归一后进行 `contains` 判断。

`precise_modrinth_hits()` 先取前 `MAX_LOOKUPS = 8` 个英文名，然后为每个名字 `tokio::spawn` 一个任务，并发探测 `MODRINTH_MIRROR_URL` 与 `https://api.modrinth.com/v2`，每个请求 6 秒超时。收到结果后要求 `hits[].title` 的归一化形式必须包含查询名的归一化形式，再进行 `project_id` 去重，直到达到 `MAX_PRECISE = 8` 的全局上限或 `MAX_PER_NAME = 2` 的单名上限。

**本节源文件**
- [src-tauri/src/moddb.rs:278-375](file://src-tauri/src/moddb.rs#L278-L375)
- [src-tauri/src/moddb.rs:376-399](file://src-tauri/src/moddb.rs#L376-L399)

## 依赖关系分析

构建侧对外依赖只有 MC百科公开列表页面与网络连通性；消费侧则依赖自建镜像、静态分发源、可选的 `/resolve` 服务以及 Modrinth。二者之间唯一的契约就是 `moddb.json.gz` 的 gzip + JSON + v2 结构。

```mermaid
graph TB
    SyncScript["sync-mcmod-db.py"] --> McMod["mc.qlm.org.cn<br/>modlist.html / modpack.html"]
    SyncScript --> LocalCache[".syncdb 或 /var/cache/aurora-moddb"]
    ServerService["aurora-moddb-sync.service"] --> SyncScript
    ServerTimer["aurora-moddb-sync.timer"] --> ServerService
    ModDbRs["moddb.rs"] --> UrlArray["MODDB_URLS"]
    ModDbRs --> LocalFile["data_dir/moddb-v2.json"]
    ModDbRs --> LiveCache["data_dir/moddb-live-cache.json"]
    ModDbRs --> Resolve["mc.qlm.org.cn/resolve"]
    ModDbRs --> McModSearch["search.mcmod.cn / mc.qlm.org.cn/search2/"]
    ModDbRs --> Modrinth["Modrinth API"]
```

**图表来源**
- [scripts/sync-mcmod-db.py:8-31](file://scripts/sync-mcmod-db.py#L8-L31)
- [src-tauri/src/moddb.rs:24-53](file://src-tauri/src/moddb.rs#L24-L53)
- [src-tauri/src/moddb.rs:278-375](file://src-tauri/src/moddb.rs#L278-L375)
- [server/systemd/aurora-moddb-sync.timer:1-10](file://server/systemd/aurora-moddb-sync.timer#L1-L10)
- [server/systemd/aurora-moddb-crawl.service:1-16](file://server/systemd/aurora-moddb-crawl.service#L1-L16)
- [server/systemd/aurora-moddb-crawl.timer:1-11](file://server/systemd/aurora-moddb-crawl.timer#L1-L11)
- [scripts/refresh-moddb-from-mirror.py:1-174](file://scripts/refresh-moddb-from-mirror.py#L1-L174)
- [server/systemd/aurora-moddb-sync.service:1-16](file://server/systemd/aurora-moddb-sync.service#L1-L16)

主要耦合点与边界如下：

| 依赖 | 类型 | 容错方式 |
| --- | --- | --- |
| MC百科列表页面 | 数据源 | 失败页比例保护 + 第一轮并发 + 第二轮串行重试 |
| 页面级缓存 | 磁盘 | TTL 过期后重新抓取 |
| 自建站输出文件 | 发布产物 | `.tmp` + `os.replace` 原子替换 |
| 五路下载 URL | 分发通道 | 逐地址尝试并返回第一个合格响应 |
| `/resolve` 与搜索页 | 运行时兜底 | 失败时静默返回空，不阻塞主搜索 |
| Modrinth API | 精确反查 | 各自独立 6 秒超时，失败直接跳过 |

**本节源文件**
- [scripts/sync-mcmod-db.py:73-155](file://scripts/sync-mcmod-db.py#L73-L155)
- [scripts/sync-mcmod-db.py:157-201](file://scripts/sync-mcmod-db.py#L157-L201)
- [src-tauri/src/moddb.rs:76-147](file://src-tauri/src/moddb.rs#L76-L147)
- [src-tauri/src/moddb.rs:278-375](file://src-tauri/src/moddb.rs#L278-L375)
- [src-tauri/src/moddb.rs:540-720](file://src-tauri/src/moddb.rs#L540-L720)

## 性能考量

构建阶段的性能瓶颈主要来自 MC百科的网络响应与 HTML 解析。相关调优点在现有实现中已经体现：

- 并发抓取使用 `WORKERS = 2`，避免对单域名施加过高并发，从而降低被限流概率。
- 单次抓取成功后再 `time.sleep(0.25)`，控制出站频率。
- 页面级缓存默认 20 小时有效，意味着日常调度不必每次都全量抓取。
- 失败阈值采用 `max(3, int(pages * 0.02))`，既能容忍小规模抖动，又能在大规模页面失败时快速止损。
- 输出前做一次排序与压缩，gzip 等级设为 9 以换取更高压缩率，适合网络传输。

消费端的性能优化集中在查询热点路径：

- 解析后的 `ModDb` 放在 `OnceLock<Mutex<Option<(u64, Arc<ModDb>)>>>` 中，单次应用生命周期内共享引用。
- 14 天内直接复用内存缓存，不再读写磁盘。
- 本地文件名包含 `moddb-v2.json`，新版本可直接与旧文件隔离，升级必选重新下载。
- 英文反查改为并发任务，文档指出多请求原本串行需 2–4 秒，并发后约 1 秒，并设置了每请求 6 秒超时。
- 最多对 8 个英文名做反查，每个名称最多贡献 2 条命中，避免衍生变体挤满结果。
- 运行时名称缓存使用 LRU 截断，超过 300 条后删除最旧一半。

这些措施共同使精准匹配尽量低延迟，同时保证主搜索不会因为辅助功能失败而变慢。

## 故障排查指南

| 现象 | 可能原因 | 排查建议 |
| --- | --- | --- |
| 构建过程中直接退出而不生成文件 | 失败页超过 `max(3, int(pages*0.02))` 或无法访问第 1 页 | 查看 stderr 中的 `fetch failed` 与 `失败页过多` 提示，检查 `--cache` 是否有旧缓存，必要时改用调试参数限制页数 |
| 本地总是读到旧数据 | 文件修改时间仍在 14 天内，或内存中已有 schema ≥ 2 的条目 | 删除 `moddb-v2.json`，或在服务侧使用 `--refresh` |
| 中文精准匹配结果缺少某些热门模组 | v2 库缺少该模组，或条目无英文名 | 确认 `mcmod-name-seed.json` 中的种子条目是否齐全，并检查服务端 `/resolve` 是否返回正确 `kind` |
| 反查 Modrinth 耗时偏长 | 名称过多或未走并行反查 | 确认实际参与反查的英文名数量不超过 `MAX_LOOKUPS`，并检查代理与官方接口的 6 秒超时 |
| 搜索结果排序不符合预期 | 本地名称缓存是旧 `LIVE_CACHE_NS` 版本 | 升级命名空间至新值会自动丢弃旧缓存；也可清理 `moddb-live-cache.json` |
| 首次启动下载很慢 | 全部 6 个 URL 依次探测 | 网络正常时首个自建镜像应直接命中；可通过日志确认哪个地址返回有效响应 |

需要注意，脚本中网络异常的处理是“记录最后一次异常并继续重试”，这意味着最终失败的 URL 不会中断同一批次中其它页面的抓取，但失败页过多仍会阻止写入；消费者侧则明确保证「失败返回 None 即可跳过精准匹配」，不影响基础搜索。

**本节源文件**
- [scripts/sync-mcmod-db.py:73-155](file://scripts/sync-mcmod-db.py#L73-L155)
- [scripts/sync-mcmod-db.py:157-201](file://scripts/sync-mcmod-db.py#L157-L201)
- [src-tauri/src/moddb.rs:76-192](file://src-tauri/src/moddb.rs#L76-L192)
- [src-tauri/src/moddb.rs:376-475](file://src-tauri/src/moddb.rs#L376-L475)

## 结论

`moddb.json.gz` 的核心价值是把 MC百科公开的模组与整合包名称整理为结构化映射，并以稳定版本向前演进。新版 `scripts/sync-mcmod-db.py` 取代了只覆盖单一分类的旧脚本，实现了全库抓取、类型标注、页面级 TTL 缓存、失败页保护、串行重试与原子替换；服务端 systemd 定时器把它纳入每天 04:20 的运行节奏。

客户端侧通过五路 URL 回退、内置公钥验签、14 天过期刷新、schema 版本感知、本地文件与内存双层缓存、以及 `LIVE_CACHE_NS` 驱动的滚动失效，把外部资源波动的影响控制在最小范围内。库未命中时还能降级到自有 `/resolve` 服务和 MC百科搜索页，最终由 Modrinth 完成精确反查。

这套设计没有把中文名数据库变成强依赖：解析失败、下载失败或超期只会影响精准匹配，不会破坏正常的模组搜索体验；但它也为「旅行者背包」「精妙背包」「互补光影」这类中文关键词提供了高度接近人类直觉的命中顺序。

## 附录：数据流与字段说明

### 构建管线阶段对照

| 阶段 | 负责文件 | 输出 |
| --- | --- | --- |
| 页面缓存 | `sync-mcmod-db.py` 的 `--cache` | `mod-*.html`、`modpack-*.html` |
| 条目抽取 | `ENTRY_RE`、`clean()`、`TAG_PREFIX_RE`、`CJK_RE` | `(wiki_id, cn, en, kind)` |
| 聚合保护 | `crawl()` 失败阈值、串行重试 | 完整 entries 列表 |
| 输出 | `main()` | `moddb.json.gz`（gzip + JSON v2） |

### payload 字段

| 名称 | 类型 | 示例 | 说明 |
| --- | --- | --- | --- |
| `v` | 数值 | `2` | schema 版本；v2 起 `entries` 项为四元组 |
| `updated` | 数值 | Unix 秒 | 构建时间，用于客户端决定是否需要刷新 |
| `source` | 字符串 | `mcmod.cn modlist + modpack list` | 数据源说明 |
| `count` | 数值 | `34592` | 条目总数 |
| `entries` | 数组 | `[[1732, "旅行者背包", "Traveler's Backpack", "mod"]]` | 每列为 `wiki_id`、`中文名`、`英文名或 null`、`kind` |

### 主要常量速查

| 常量 | 位置 | 用途 |
| --- | --- | --- |
| `SOURCES` | `sync-mcmod-db.py` | 模组与整合包列表 URL |
| `ENTRY_RE` | `sync-mcmod-db.py` | 从 name/ename 节点捕获 id、中文、英文 |
| `CLEAN_RE` / `TAG_PREFIX_RE` / `CJK_RE` | `sync-mcmod-db.py` | 标题清理与中文过滤 |
| `CACHE_TTL` | `sync-mcmod-db.py` | 页面缓存 20 小时有效 |
| `DELAY` / `WORKERS` | `sync-mcmod-db.py` | 抓取节流与工作线程数 |
| `MODDB_URLS` | `moddb.rs` | 五路 HTTPS 下载地址 |
| `REFRESH_SECS` | `moddb.rs` | 14 天刷新阈值 |
| `LIVE_CACHE_NS` | `moddb.rs` | 运行时缓存命名空间，用于滚动失效 |
| `MODDB_SCHEMA` | `moddb.rs` | v2 起支持 `kind` |
| `MAX_LOOKUPS` / `MAX_PRECISE` / `MAX_PER_NAME` | `moddb.rs` | 反查规模限制 |

**本节源文件**
- [scripts/sync-mcmod-db.py:8-31](file://scripts/sync-mcmod-db.py#L8-L31)
- [scripts/sync-mcmod-db.py:32-71](file://scripts/sync-mcmod-db.py#L32-L71)
- [scripts/sync-mcmod-db.py:73-155](file://scripts/sync-mcmod-db.py#L73-L155)
- [scripts/sync-mcmod-db.py:157-201](file://scripts/sync-mcmod-db.py#L157-L201)
- [src-tauri/src/moddb.rs:24-53](file://src-tauri/src/moddb.rs#L24-L53)
- [moddb/README.md:1-17](file://moddb/README.md#L1-L17)