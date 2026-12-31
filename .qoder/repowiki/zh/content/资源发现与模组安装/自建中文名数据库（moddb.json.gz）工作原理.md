# 自建中文名数据库（moddb.json.gz）工作原理

<cite>
**本文档引用的文件**
- [scripts/sync-mcmod-db.py](file://scripts/sync-mcmod-db.py)
- [scripts/build-mcmod-db.py](file://scripts/build-mcmod-db.py)
- [scripts/refresh-moddb-from-mirror.py](file://scripts/refresh-moddb-from-mirror.py)
- [src-tauri/src/moddb.rs](file://src-tauri/src/moddb.rs)
- [src-tauri/Cargo.toml](file://src-tauri/Cargo.toml)
- [moddb/README.md](file://moddb/README.md)
- [server/systemd/aurora-moddb-crawl.timer](file://server/systemd/aurora-moddb-crawl.timer)
- [server/systemd/aurora-moddb-crawl.service](file://server/systemd/aurora-moddb-crawl.service)
- [server/systemd/aurora-moddb-sync.timer](file://server/systemd/aurora-moddb-sync.timer)
- [server/systemd/aurora-moddb-sync.service](file://server/systemd/aurora-moddb-sync.service)
</cite>

## 目录
1. [简介](#简介)
2. [两段式流水线架构总览](#两段式流水线架构总览)
3. [第一阶段：抓取与构建](#第一阶段抓取与构建)
4. [第二阶段：镜像拉回、校验与签名发布](#第二阶段镜像拉回校验与签名发布)
5. [启动器消费端：URL 回退、签名校验与刷新策略](#启动器消费端url-回退签名校验与刷新策略)
6. [旧版构建脚本（已弃用）](#旧版构建脚本已弃用)
7. [依赖关系与边界](#依赖关系与边界)
8. [性能考量](#性能考量)
9. [故障排查指南](#故障排查指南)
10. [结论](#结论)
11. [附录：字段、常量与时间线速查](#附录字段常量与时间线速查)

## 简介

Aurora 启动器的「中文精准匹配」能力依赖一份自建的中文名映射数据库 `moddb.json.gz`。这份数据来源于 MC百科公开的模组全库 `modlist.html` 与整合包列表 `modpack.html`，由服务端每日定时抓取、清洗、压缩并签发密码学签名后，发布到一组回退地址；启动器按优先级下载、验签，解析后加载进内存和本地缓存，用于把「旅行者背包」「精妙背包」之类的中文关键词反向定位到 Modrinth 上的精确模组。

从本组变更起，整个流水线被拆成两段，分别跑在两台不同的服务器上，形成「抓取机器不持有签名私钥、签名机器只消费可信产物」的信任边界：

| 阶段 | 宿主机 | 职责 |
| --- | --- | --- |
| 第一阶段 · 抓取 | `154.222.28.228`（无签名私钥） | 从 MC百科翻页抓取模组 + 整合包，生成 v2 payload，gzip 压缩后写到 `mcdles.us.ci/download/moddb.json.gz`（不带 `.sig`） |
| 第二阶段 · 签名发布 | `45.205.23.64`（持有 `/root/moddb-sign.key`） | 拉取镜像产物，做 schema / 条目数 / updated / 逐条结构校验，签发 ECDSA P‑256 / SHA‑256 的 `.sig` 并安装到 `mc.qlm.org.cn` 与分发站 `aurora.qlm.org.cn/download` |
| 消费端 | 用户本机 Tauri 进程 | 从五路全部 HTTPS 的地址依次获取 gz 与 `.sig`，内置公钥 `MODDB_SIGN_PUBKEY_B64` 验签失败即跳过该源，全部无签名才兜底使用 |

这套设计的核心动机是：MC百科防火墙自 2026-12-08 起封禁了 `45` 的出口 IP，而签名私钥只允许留在发布机；因此「能上网抓页面」和「能签名发布」必须分离，且后者在签名前必须对前者产物的内容做足够严格的前置校验，否则等于信任任意远端内容。

```mermaid
flowchart LR
    subgraph "154：抓取节点（无签名私钥）"
        CRAWL_T["aurora-moddb-crawl.timer<br/>每天 03:30"] --> CRAWL_S["aurora-moddb-crawl.service<br/>sync-mcmod-db.py --no-sign"]
        CRAWL_S --> MIRROR["mcdles.us.ci/download/moddb.json.gz<br/>无 .sig"]
    end

    subgraph "45：签名发布节点"
        SYNC_T["aurora-moddb-sync.timer<br/>每天 04:20"] --> SYNC_S["aurora-moddb-sync.service<br/>refresh-moddb-from-mirror.py"]
        SYNC_S --> VLD["schema / 条目数 / updated / 逐条结构校验"]
        VLD --> SIGN["openssl pkey/dgst<br/>ECDSA P-256 / SHA-256"]
        SIGN --> INSTALL["mc.qlm.org.cn<br/>+ aurora.qlm.org.cn/download"]
    end

    subgraph "消费端：Aurora 启动器"
        URLS["MODDB_URLS：五路全部 https"] --> FETCH["GET moddb.json.gz + GET {url}.sig"]
        FETCH --> VERIFY{"ECDSA P-256<br/>SHA-256 验签"}
        VERIFY -->|通过| USE["decode_db() 并进入内存缓存"]
        VERIFY -->|失败| SKIP["跳过该源，尝试下一个"]
        SKIP --> ALL_FAIL{"所有源都无签名？"}
        ALL_FAIL -->|否| FAIL_CHAIN["返回最后一个错误"]
        ALL_FAIL -->|是| DEGRADE["退回无签名兜底"]
        USE --> LOCAL["data_dir/moddb-v2.json<br/>REFRESH_SECS=14 天"]
    end
```

**图表来源**
- [server/systemd/aurora-moddb-crawl.timer:1-11](file://server/systemd/aurora-moddb-crawl.timer#L1-L11)
- [server/systemd/aurora-moddb-crawl.service:1-16](file://server/systemd/aurora-moddb-crawl.service#L1-L16)
- [server/systemd/aurora-moddb-sync.service:1-16](file://server/systemd/aurora-moddb-sync.service#L1-L16)
- [scripts/refresh-moddb-from-mirror.py:1-30](file://scripts/refresh-moddb-from-mirror.py#L1-L30)
- [src-tauri/src/moddb.rs:24-53](file://src-tauri/src/moddb.rs#L24-L53)

## 两段式流水线架构总览

### 为什么拆分

MC百科防火墙在 2026-12-08 起封禁了 `45`（`45.205.23.64`）的出口 IP，因此抓取动作只能改到没有被封禁的 `154`（`154.222.28.228`）。但签名私钥只在 `45` 的 `/root/moddb-sign.key`（权限 `0600`），所以 `154` 上即使成功生成 payload 也无法附签。于是产出物分为两层：

- `154` → 输出无签名的 `moddb.json.gz` 到静态站点根 `mcdles.us.ci/download/`。
- `45` → 把这个公开镜像当作唯一数据来源，拉回后先验证再用自己的私钥签名、安装到启动器首选源 `mc.qlm.org.cn` 与分发站 `aurora.qlm.org.cn/download`。

这样，**签名这道信任锚始终只绑定 `45`**；即便 `154` 所在机器被入侵或镜像被人替换，只要 `45` 侧的校验逻辑严密，就不可能把恶意内容伪装成可信签名结果。代价是 `45` 需要完全信任 `154` 提供的明文内容，因此 `validate()` 对 schema、条目数、updated、每条的 wiki_id/kind/cn/en 做了强约束。

### 时间顺序

1. 每天凌晨 **03:30**（`RandomizedDelaySec=10m`，`Persistent=true`），`154` 上的 `aurora-moddb-crawl.timer` 触发服务单元，执行 `sync-mcmod-db.py --out /www/wwwroot/mcdles.us.ci/download/moddb.json.gz --cache /var/cache/aurora-moddb --no-sign`。
2. 同一天的 **04:20**（`RandomizedDelaySec=20m`），`45` 上的 `aurora-moddb-sync.timer` 触发 `refresh-moddb-from-mirror.py --src https://mcdles.us.ci/download/moddb.json.gz`，拉回产物、校验、签名并安装；若镜像 `updated` 不比线上旧则直接跳过，不动文件。
3. 启动器生命周期内按 `MODDB_URLS` 顺序下载，`14 × 24 × 3600` 秒后刷新，本地文件名带 `v2` 标识以强制版本升级时重新下载。

```mermaid
sequenceDiagram
    participant Timer154 as "154 aurora-moddb-crawl.timer"
    participant Crawl as "sync-mcmod-db.py"
    participant Mirror as "mcdles.us.ci"
    participant Timer45 as "45 aurora-moddb-sync.timer"
    participant Sync as "refresh-moddb-from-mirror.py"
    participant Web as "mc.qlm.org.cn / aurora.qlm.org.cn"
    participant Launcher as "Aurora 启动器"

    Timer154->>Crawl: 03:30 触发（--no-sign）
    Crawl->>Mirror: 写入 moddb.json.gz（无 .sig）
    Timer45->>Sync: 04:20 触发
    Sync->>Mirror: GET https://mcdles.us.ci/download/moddb.json.gz
    Mirror-->>Sync: raw gz bytes
    Sync->>Sync: validate(schema/count/updated/逐条)
    Sync->>Web: 写临时文件 .new + .new.sig + .pub
    Sync->>Sync: openssl 验签复核通过
    Sync->>Web: 覆盖安装到两个站点
    Launcher->>Web: 从五路 HTTPS URL 并行探测
    Web-->>Launcher: gz + .sig
    Launcher->>Launcher: verify_moddb_signature(MODDB_SIGN_PUBKEY_B64)
    Launcher->>Launcher: decode_db() 存入 data_dir/moddb-v2.json
```

**图表来源**
- [server/systemd/aurora-moddb-crawl.timer:1-11](file://server/systemd/aurora-moddb-crawl.timer#L1-L11)
- [server/systemd/aurora-moddb-crawl.service:1-16](file://server/systemd/aurora-moddb-crawl.service#L1-L16)
- [server/systemd/aurora-moddb-sync.timer:1-12](file://server/systemd/aurora-moddb-sync.timer#L1-L12)
- [server/systemd/aurora-moddb-sync.service:1-16](file://server/systemd/aurora-moddb-sync.service#L1-L16)
- [scripts/refresh-moddb-from-mirror.py:120-174](file://scripts/refresh-moddb-from-mirror.py#L120-L174)

## 第一阶段：抓取与构建

### 入口与数据源

主力同步脚本 `scripts/sync-mcmod-db.py` 通过 `SOURCES` 声明两个数据源：

| kind | URL | 规模 |
| --- | --- | --- |
| `mod` | `https://www.mcmod.cn/modlist.html` | 约 1033 页 / 33051 条 |
| `modpack` | `https://www.mcmod.cn/modpack.html` | 约 49 页 / 1541 条 |

每个源都会先请求第 1 页解析出总页数（正则 `PAGES_RE` 匹配「当前 X / Y 页」），随后按 `WORKERS = 1` 并发窗口顺序抓取第 2..pages 页。当前采用单线程是因为原先「2 线程 × 0.25s 间隔 ≈ 4 req/s」的频率正是触发封禁的原因；改为 `DELAY = 0.6`（≈ 1 req/s）后整体耗时约半小时，换取不被墙。

UA 刻意不带任何自报家门的后缀（如 `... AuroraLauncher-moddb-sync`），因为站方防火墙会把「UA异常」也列为封禁原因——这正是 45 在 2026-12-08 被封的原因之一。

### 条目抽取与清理

`ENTRY_RE` 一次性跨换行匹配 `<p class="name">` 中的 wiki id 与名称、以及紧随的 `<p class="ename">` 英文名称。`parse_entries(kind, text)` 对每个匹配项执行：

1. `clean(cn)` 删除所有 HTML 标签、反转 HTML 实体、`\xa0` 转空格、连续空白归一化。
2. 用 `TAG_PREFIX_RE` 去掉开头的 `[缩写]` 前缀（如 `[IC2]`、`[SBP]`），使「工业时代2」这类精确查询能命中完整词条而非分号断开的变体。
3. 若去除前缀后为空，或不含 CJK 字符（`CJK_RE`），整条丢弃。
4. 对英文名同样执行 `clean()`，空值统一为 `Option<String>`。
5. 返回 `(wiki_id, chinese, english: Option<String>, kind)` 元组；后续以 `(kind, id)` 为键去重，同一 wiki id 的重复记录保留首次解析的结果。

### 页级缓存与失败保护

`fetch(url, cache_path, refresh, attempts=3)` 实现两级保护：

- **TTL 缓存**：未传 `--refresh` 且缓存文件存在且修改时间在 `CACHE_TTL = 20 * 3600`（20 小时）之内、且长度大于 1000 字节且不包含 `BAN_MARK`（`已被系统封禁`）时直接复用。
- **封禁检测**：响应正文包含「已被系统封禁」时立即 `sys.exit(3)`，避免剩下的上千页不断重试、日志里只剩一堆 `short response`。
- **指数退避重试**：网络异常最多重试三次，间隔 `1.5 × (attempt+1)` 秒。
- **大小校验**：小于 1000 字节的响应视为短回复（疑似错误页），记录 last 异常后继续下一次尝试。

`crawl(kind, list_url, cache_dir, refresh, max_pages, workers)` 的第一轮完成后对失败页做一次**串行重试**——因为并发触发的 WAF 限流通常在降低并发后恢复，串行更稳妥。重试后如果失败数仍超过 `max(3, int(pages * 0.02))`，直接退出而不写入输出，从而保留有效的旧库。

### payload 结构与原子替换

成功聚合后，payload 格式为：

| 字段 | 类型 | 含义 |
| --- | --- | --- |
| `v` | 数值 | schema 版本，v2 起 `entries[i]` 含第四列 `kind` |
| `updated` | Unix 秒 | 构建时间戳 |
| `source` | 字符串 | 数据源描述 |
| `count` | 数值 | 条目总数 |
| `entries` | 二维数组 | `[wiki_id, 中文名, 英文名\|null, kind]`，`kind ∈ {mod, modpack}` |

写入路径为「序列化 → gzip 压缩到 `path + ".tmp"` → `os.replace(tmp, path)` 原子替换」。即使进程中途崩溃，旧的完整文件仍然可用；只有全部写完并通过原子替换后才暴露给外部读取。结合 `--no-sign` 开关，`154` 上的运行不会试图调用不存在私钥的 `openssl`。

```mermaid
flowchart TD
    Start(["main()"]) --> ParseArgs["解析 --out / --cache / --refresh / --mod-max-pages"]
    ParseArgs --> LoopSources["遍历 SOURCES：mod、modpack"]
    LoopSources --> FirstPage["fetch(list_url?page=1)"]
    FirstPage --> CheckFirst{"第 1 页可达?"}
    CheckFirst -->|否| Abort["sys.exit(\"无法访问 ...\")"]
    CheckFirst -->|是| Pages["PAGES_RE 解析总页数"]
    Pages --> Limit["受 max_pages 限制"]
    Limit --> Crawl["crawl(): 并发抓取 2..pages"]
    Crawl --> FailCheck{"失败页 > max(3, int(pages*0.02)) ?"}
    FailCheck -->|是| AbortWrite["放弃写入并退出"]
    FailCheck -->|否| RetrySerial["串行重试失败页"]
    RetrySerial --> MoreFailed{"仍超过阈值?"}
    MoreFailed -->|是| AbortWrite
    MoreFailed -->|否| Build["组装 v2 payload"]
    Build --> GzipTmp["gzip 压缩到 .tmp"]
    GzipTmp --> Replace["os.replace(.tmp → output)"]
    Replace --> Done(["完成"])
```

**图表来源**
- [scripts/sync-mcmod-db.py:32-71](file://scripts/sync-mcmod-db.py#L32-L71)
- [scripts/sync-mcmod-db.py:73-110](file://scripts/sync-mcmod-db.py#L73-L110)
- [scripts/sync-mcmod-db.py:112-155](file://scripts/sync-mcmod-db.py#L112-L155)
- [scripts/sync-mcmod-db.py:157-201](file://scripts/sync-mcmod-db.py#L157-L201)

**本节源文件**
- [scripts/sync-mcmod-db.py:8-31](file://scripts/sync-mcmod-db.py#L8-L31)
- [scripts/sync-mcmod-db.py:32-71](file://scripts/sync-mcmod-db.py#L32-L71)
- [scripts/sync-mcmod-db.py:73-110](file://scripts/sync-mcmod-db.py#L73-L110)
- [scripts/sync-mcmod-db.py:112-155](file://scripts/sync-mcmod-db.py#L112-L155)
- [scripts/sync-mcmod-db.py:157-201](file://scripts/sync-mcmod-db.py#L157-L201)

## 第二阶段：镜像拉回、校验与签名发布

### 任务编排

`45` 侧的两个 systemd 单元组成第二阶段的调度：

| 配置项 | aurora-moddb-sync.timer | aurora-moddb-sync.service |
| --- | --- | --- |
| `OnCalendar` | `*-*-* 04:20:00` | — |
| `RandomizedDelaySec` | `20m` | — |
| `Persistent` | `true` | — |
| `Type` | — | `oneshot` |
| `TimeoutStartSec` | — | `900` |
| `ExecStart` | — | `/usr/bin/python3 .../refresh-moddb-from-mirror.py --src https://mcdles.us.ci/download/moddb.json.gz` |
| `Environment` | — | `PYTHONIOENCODING=utf-8`（防止日志中文被写成 `\u` 转义） |

timer 比爬虫晚 `~50m`，保证 154 上的构建已经落地，镜像可被安全拉取。

### 拉取与内容校验

`refresh-moddb-from-mirror.py` 默认从 `--src=https://mcdles.us.ci/download/moddb.json.gz` 取得原始字节，先要求响应长度 ≥ 20000 字节，再用 `gzip.decompress` + `json.loads` 解包。`validate(db)` 执行以下检查：

| 检查 | 规则 |
| --- | --- |
| schema 版本 | `db["v"] == 2` |
| `entries` | 必须是列表 |
| `count` | 必须是整数、≥ 5000、且等于 `len(entries)` |
| 条目数上限 | ≤ `MAX_ENTRIES = 300000` |
| `updated` | 必须是整数，落在 `1500000000`（2017-07-14）到「当前时间 + 24 小时」之间 |
| 条目结构 | 每项必须是长度为 4 的列表 |
| `wid` | 必须是正整数 |
| `kind` | 必须属于 `{mod, modpack}` |
| `cn` | 非空 str、≤ 300 字符、不含控制字符 |
| `en` | 可为 `null`；若为 str 则非空、≤ 300 字符、不含控制字符 |
| 重复率 | `(wid, kind)` 去重后不得少于条目数的 90% |

任一不通过就 `raise SystemExit` 并中止发布，原有在线文件保持原样。**这比「签名失败就不发布」要严格得多**——校验失败发生在签名之前，保证了签名这一信任锚后面永远是合法数据。

此外，`live_updated(path)` 会解压线上已有文件取出 `updated`，新的 `updated` 不大于旧的则直接返回 0（跳过发布），除非显式传入 `--force`。

### 签名与安装

校验通过后，脚本用「临时文件 + 三重检查」流程完成签名发布：

1. 把镜像原始字节写出到 `<site>/moddb.json.gz.new`（权限 `0o644`）。
2. `openssl pkey -in key -pubout -out <new>.pub` 导出公钥。
3. `openssl dgst -sha256 -sign key -out <new>.sig <new>` 生成签名。
4. **关键一环**：`openssl dgst -sha256 -verify pub -signature <new>.sig <new>` 在本机复核签名是否配对。失败则 `cleanup()` 删除三个临时文件并抛出错误，绝不落盘。
5. 对目标目录 `<site>`（默认 `/www/wwwroot/mc.qlm.org.cn`）和 `<dist>`（默认 `/www/wwwroot/aurora.qlm.org.cn/download`），先把现有 `moddb.json.gz` 及 `.sig` 备份到 `/root/moddb-backup/<目标名>_<YYYYMMDD-HHMM>`，再以普通 `open` 写入新文件并 `chmod 0o644`、`chown www:www`。
6. 最后调用 `cleanup()` 删除三个临时文件。

这个设计保证：**即使安装中途崩溃，也不会留下半份已被签名但内容不一致的文件**，因为签名与内容是在同一个 `.new` 对上生成的，只有复核通过才同时安装两份目标。

```mermaid
flowchart TD
    Entry(["refresh-moddb-from-mirror.py main()"]) --> Fetch["GET https://mcdles.us.ci/download/moddb.json.gz"]
    Fetch --> SizeOk{"长度 ≥ 20000 ?"}
    SizeOk -->|否| ExitSize["SystemExit('响应过小')"]
    SizeOk -->|是| Decompress["gzip.decompress + json.loads"]
    Decompress --> Validate["validate(): schema/count/updated/逐条"]
    Validate --> Pass{"全部通过?"}
    Pass -->|否| ExitVal["SystemExit + 保持在线文件不动"]
    Pass -->|是| Updated["对比 live_updated(线上)"]
    Updated --> Newer{"new > old ? 或 --force ?"}
    Newer -->|否| Skip["log '跳过发布' 并返回 0"]
    Newer -->|是| KeyCheck{"私钥存在?"}
    KeyCheck -->|否| ExitKey["SystemExit('找不到签名私钥')"]
    KeyCheck -->|是| Sign["openssl pkey/pubout + dgst/sign"]
    Sign --> Verify["openssl dgst -verify 复核签名"]
    Verify --> VerifyPass{"复核通过?"}
    VerifyPass -->|否| Cleanup["cleanup() + SystemExit"]
    VerifyPass -->|是| Backup["cp -a 旧文件到 /root/moddb-backup"]
    Backup --> Install["写入两个站点 + chmod/chown"]
    Install --> Cleanup["cleanup()"]
    Cleanup --> Ok["log REFRESH-OK + return 0"]
```

**图表来源**
- [scripts/refresh-moddb-from-mirror.py:120-174](file://scripts/refresh-moddb-from-mirror.py#L120-L174)
- [scripts/refresh-moddb-from-mirror.py:1-30](file://scripts/refresh-moddb-from-mirror.py#L1-L30)

**本节源文件**
- [scripts/refresh-moddb-from-mirror.py:1-30](file://scripts/refresh-moddb-from-mirror.py#L1-L30)
- [scripts/refresh-moddb-from-mirror.py:31-120](file://scripts/refresh-moddb-from-mirror.py#L31-L120)
- [scripts/refresh-moddb-from-mirror.py:120-174](file://scripts/refresh-moddb-from-mirror.py#L120-L174)
- [server/systemd/aurora-moddb-sync.timer:1-12](file://server/systemd/aurora-moddb-sync.timer#L1-L12)
- [server/systemd/aurora-moddb-sync.service:1-16](file://server/systemd/aurora-moddb-sync.service#L1-L16)

## 启动器消费端：URL 回退、签名校验与刷新策略

### MODDB_URLS：五路全部 HTTPS

`src-tauri/src/moddb.rs` 中 `MODDB_URLS` 是一个长度固定为 5 的数组（不再是六路），全部使用 `https://`：

| 序号 | 地址 | 说明 |
| --- | --- | --- |
| 1 | `https://mc.qlm.org.cn/moddb.json.gz` | 自建同步服务（首选项，服务端 04:20 更新） |
| 2 | `https://aurora.qlm.org.cn/download/moddb.json.gz` | 分发站镜像 |
| 3 | `https://mcdles.us.ci/download/moddb.json.gz` | 154 上无签名镜像源 |
| 4 | `https://cdn.jsdelivr.net/gh/xcqm12/aurora-launcher@v0.7.5/moddb/moddb.json.gz` | jsDelivr 仓库快照（固定 tag） |
| 5 | `https://github.com/xcqm12/aurora-launcher/releases/download/v0.7.2/moddb.json.gz` | GitHub Release 离线快照 |

第一至第三个地址对应自建同步服务及其镜像，第四个是 jsDelivr 以 `@v0.7.5` tag 锁定的提交快照（不是分支引用），第五个是历史残留的 GitHub Releases 归档。

把地址改成全部 HTTPS 是有意的安全决策：这段注释明确指出，这份库决定「中文名 → 哪个模组」，中间人改内容就能把用户导向同名恶意模组，明文 HTTP 源会让后面的验签机制白做。

把 jsDelivr 的引用从 `@main` 改为固定 `@v0.7.5` 同样是为了避免风险：jsDelivr 对分支引用会缓存数天，数据库更新后容易出现「旧 .gz + 新 .sig」组合，导致验签失败。固定 tag 指向的是打包好的提交，`.gz` 与源码版本一起升级，永远保持一致。注意，第四、五项都是静态快照本身不提供 `.sig`，属于「取不到签名就作为兜底候选」的处理面。

### 签名公钥与体积上限

| 常量 | 值 | 作用 |
| --- | --- | --- |
| `MODDB_SIGN_PUBKEY_B64` | base64 编码的 SPKI DER | 对应 ECDSA P‑256 / SHA‑256 公钥，私钥只在 45 的 `/root/moddb-sign.key` |
| `MODDB_MAX_SIG` | 4096 字节 | 挡住灌入的异常 `.sig` 包（DER 编码的 P‑256 签名约 72 字节，留足余量） |
| `MODDB_MAX_DECOMPRESSED` | 64 MB | 挡住 gzip 炸弹 |
| `MODDB_MAX_DOWNLOAD` | 32 MB | 限制压缩态下载体积 |
| `MODDB_MAX_ENTRIES` | 200 000 | 条目数超限则拒绝入库 |
| `MODDB_MAX_NAME_CHARS` | 200 | 单条名称过长则丢弃 |

`ec_point_from_spki()` 从 SPKI DER 中提取末尾 65 字节的 EC 点（`0x04 || X || Y`），然后交给 `ring::signature::UnparsedPublicKey::new(ECDSA_P256_SHA256_ASN1, point).verify(payload, sig_der)`。SPKI 解码失败或长度不对都静默返回 `false`，不做额外日志。

### fetch_signature() 与 verify_moddb_signature()

`fetch_signature(client, url)` 向 `<url>.sig` 发起一次 GET，状态码失败即返回 `Ok(None)`；返回的成功响应会被强制做体积检查，空串或超过 `MODDB_MAX_SIG` 直接报错（`Err("签名体积异常")`），其余走 `Ok(Some(bytes))`。

`verify_moddb_signature(payload, sig_der)` 内部调用 `verify_with_key(MODDB_SIGN_PUBKEY_B64, payload, sig_der)`，是真正的密码学校验入口。

### download_db()：有签优先、无签兜底

`download_db()` 遍历 `MODDB_URLS`，对每个地址：

1. 发 GET 请求，仅当状态码成功且响应长度在 `16 ..= MODDB_MAX_DOWNLOAD` 范围内才视为有效。
2. 随同拉取 `.sig`：
   - 拿到且 `verify_moddb_signature` 通过 → 立即 `return Ok((bytes, true))`。
   - 拿到但校验失败 → 记 `last_error`，**直接跳过该源**（内容可能被篡改，宁可不用）。
   - 未发布签名 → 作为候选存入 `unsigned`，记录 `last_error`。
   - 取签名报错 → 同样作为 `unsigned` 候选处理（攻击者可以让 `.sig` 请求失败返回 404，此时断掉反而会把可用数据丢掉）。
3. 循环结束后，如果收集到至少一个 `unsigned` 条目就返回 `Ok((bytes, false))`，否则返回 `Err(last_error)`。

行为语义可归纳为：**有签过 → 使用；有签没过 → 跳过；取不到签名/取签名失败 → 作为兜底候选**。只有在所有候选都无法取得有效签名时才回落到 `unsigned`；任何一路通过校验都不会走兜底。

```mermaid
flowchart TD
    Entry(["download_db()"]) --> UrlLoop{"还有候选 URL?"}
    UrlLoop -->|否| ReturnAll{"收集到 unsigned?"}
    ReturnAll -->|是| UnsignedOk["Ok((bytes, false))"]
    ReturnAll -->|否| ErrOut["Err(last_error)"]
    UrlLoop -->|是| GetGz["GET {url}"]
    GetGz --> GoodResp{"HTTP 成功 且 16≤len≤MODDB_MAX_DOWNLOAD ?"}
    GoodResp -->|否| SaveErr["last_error += url 信息"]
    SaveErr --> UrlLoop
    GoodResp -->|是| GetSig["GET {url}.sig"]
    GetSig --> SigPresent{"拿到 .sig?"}
    SigPresent -->|是| Verify{"verify_moddb_signature 通过?"}
    Verify -->|是| RetVerified["return Ok((bytes, true))"]
    Verify -->|否| SaveErr
    SigPresent -->|否| SaveUnsigned["unsigned += bytes"]
    SigPresent --> ErrFetchSig{"取签名报错?"}
    ErrFetchSig -->|是| SaveUnsigned
    ErrFetchSig -->|否| UrlLoop
```

**图表来源**
- [src-tauri/src/moddb.rs:24-53](file://src-tauri/src/moddb.rs#L24-L53)
- [src-tauri/src/moddb.rs:76-147](file://src-tauri/src/moddb.rs#L76-L147)

### 解码、schema 校验与本地缓存

`decode_db(bytes)`：

- 以魔数 `0x1f 0x8b` 判断是否 gzip，若是则用 `GzDecoder` 解到 `MODDB_MAX_DECOMPRESSED` 上限，超限报 `"moddb 解压后超出体积上限"`。
- JSON 反序列化为 `serde_json::Value`；`updated` 取不到时降级为 `0`。
- `schema = value.get("v").and_then(|v| v.as_u64()).unwrap_or(1)`——**缺省是 1**，即没有 `v` 字段的旧格式视为 schema 1。
- 逐个解析 `entries`：`fields.len() < 4` 或元素不是数组则跳过该项；`wiki_id` 取不到或非法则跳过；`cn` 必须是非空 str 且长度 ≤ 200；`english` 取到但为空串则丢弃；`kind` 为空串或不存在时填 `"mod"`。
- 若最终 `entries` 为空则报错 `"moddb 内容为空"`。

`moddb_entries(app)` 的实现层级为：

1. 算 `file_age_secs(data_dir/app)/moddb-v2.json`，文件缺失时返回 `u64::MAX`。
2. 若年龄 `< REFRESH_SECS = 14 * 24 * 3600`（14 天），先看内存 `OnceLock<Mutex<Option<(u64, Arc<ModDb>)>>>` 是否已有 schema ≥ `MODDB_SCHEMA`(=2) 的条目，有则直接返回。
3. 否则读本地文件 `decode_db`，确认 schema ≥ 2 后放入内存缓存并返回；否则仍需下载。
4. 超期或缺失时调 `download_db()`，成功则解码、写本地文件、入内存缓存并返回。
5. 全部失败时回退到本地文件读一份（可能已超期，但好过没有），写入内存缓存后返回。

注意返回值语义是 `Option<Arc<ModDb>>`：上层调用方拿不到时就跳过精准匹配，不影响基础搜索。

### 运行时名称缓存与 `LIVE_CACHE_NS` 滚动失效

`LIVE_CACHE_NS = "v3:"` 用作运行时名称缓存键前缀（形如 `v3:<kind>:<query>`）。`load_live_cache()` 每次读取时 `retain` 过滤掉不以该前缀开头的条目，从而在解析逻辑升级后自动丢弃旧缓存，让客户端无需人工清理。缓存容量上限 300 条，超出时按时间戳升序删除最旧的一半。TTL 设为 `30 * 24 * 3600`（30 天）。

### 评分、排序与英文反查

`match_score()` 给中文名打分：

| 条件 | 分值 |
| --- | --- |
| 与中文名完全相等 | 100 |
| 中文名以查询为前缀 | 80 |
| 中文名包含查询 | 70 |
| LCS 相似比 ≥ 0.7 | 60 |
| 其它 | 0（不纳入结果） |

`contains_subslice()` 用滑动窗口做子串匹配。`moddb_lookup()` 对 `kind` 做可选过滤，最多保留 12 条，排序主键是分数，次键是中文字符数，再次键是英文名的字典序比较。

`precise_modrinth_hits()` 最多取 `MAX_LOOKUPS = 8` 个英文名（去重、空归一化名跳过），每个名字 `tokio::spawn` 一个任务并发探测自有反代 `MODRINTH_MIRROR_URL` 与官方接口，每个请求 `timeout(Duration::from_secs(6))`。收到结果后要求 `hits[].title` 的归一化形式必须包含查询名的归一化形式，再按 `project_id` 去重，直到达到 `MAX_PRECISE = 8` 的全局上限或 `MAX_PER_NAME = 2` 的单名上限。

`normalize_name()` 把所有字符转为小写并仅保留 ASCII 字母数字，因此常见的大小写、`! ' - .` 等符号差异都能归一并命中。

```mermaid
flowchart TD
    Lookup(["moddb_lookup(db, query, kind)"]) --> Collect["遍历 db.entries 并按 kind 过滤"]
    Collect --> Score["match_score(query, chinese)"]
    Score --> Truncate["truncate(12) 后按 score / cn 长度 / en 排序"]
    Truncate --> Names["collect_english_names() 取前 MAX_LOOKUPS"]
    Names --> Empty{"有英文名?"}
    Empty -->|否| NoMore["跳过 Modrinth 反查"]
    Empty -->|是| Spawn["tokio::spawn 每个名一个任务"]
    Spawn --> TryMirror["先试 MODRINTH_MIRROR_URL"]
    TryMirror --> TryOfficial["再试 api.modrinth.com/v2"]
    TryOfficial --> Normalize["normalize_name(title) contains normalize_name(name)"]
    Normalize --> Dedup{"project_id 未见过?"}
    Dedup -->|否| NextName["下一个结果"]
    Dedup -->|是| Hit["计入 hits"]
    Hit --> Full{">= MAX_PRECISE 或 per_name >= MAX_PER_NAME ?"}
    Full -->|是| Done["返回 hits"]
    Full -->|否| NextResult["下一条"]
```

**图表来源**
- [src-tauri/src/moddb.rs:203-252](file://src-tauri/src/moddb.rs#L203-252)
- [src-tauri/src/moddb.rs:253-277](file://src-tauri/src/moddb.rs#L253-277)
- [src-tauri/src/moddb.rs:278-375](file://src-tauri/src/moddb.rs#L278-375)

**本节源文件**
- [src-tauri/src/moddb.rs:1-53](file://src-tauri/src/moddb.rs#L1-L53)
- [src-tauri/src/moddb.rs:54-75](file://src-tauri/src/moddb.rs#L54-L75)
- [src-tauri/src/moddb.rs:76-147](file://src-tauri/src/moddb.rs#L76-L147)
- [src-tauri/src/moddb.rs:148-192](file://src-tauri/src/moddb.rs#L148-L192)
- [src-tauri/src/moddb.rs:193-277](file://src-tauri/src/moddb.rs#L193-L277)
- [src-tauri/src/moddb.rs:278-375](file://src-tauri/src/moddb.rs#L278-L375)
- [src-tauri/src/moddb.rs:376-539](file://src-tauri/src/moddb.rs#L376-L375)
- [src-tauri/src/moddb.rs:540-800](file://src-tauri/src/moddb.rs#L540-L800)

## 旧版构建脚本（已弃用）

`scripts/build-mcmod-db.py` 仍保留在仓库中，但明确标注【已弃用】，不再更新。它只做一件事：固定抓取 `https://www.mcmod.cn/class/category/24-{page}.html`（模组分类 24 的子类），每页约 115 条，共约几十页，生成三元组 payload 形如 `{ "updated", "count", "entries": [[id, cn, en], ...] }`——**没有 `kind` 列，也没有整合包覆盖**。

其要点与新版对照如下：

| 项目 | `build-mcmod-db.py` | `sync-mcmod-db.py` |
| --- | --- | --- |
| 数据范围 | 仅分类 24 子类 | 模组全库 (`modlist.html`) + 整合包 (`modpack.html`) |
| 条目结构 | 三元组 `[id, cn, en]` | 四元组 `[id, cn, en\|null, kind]` |
| kind 字段 | 无 | 支持 `mod` / `modpack` |
| 并发 | `ThreadPoolExecutor(max_workers=3)` | `WORKERS = 1` |
| 超时/限速 | `DELAY = 0.18` | `DELAY = 0.6` |
| UA | 含 `AuroraLauncher-moddb-builder` 后缀 | 不带后门后缀，防封禁 |
| 产物位置 | `build/moddb.json.gz` | `--out` 指定 |
| 当前状态 | 已弃用，仅供历史参考 | 主力脚本 |

由于新版脚本能够覆盖完整模组库并包含整合包，旧脚本不再承担生产职责。消费端对缺少 `kind` 的旧格式提供了向后兼容：`fields.get(3).unwrap_or("mod")` 在第四列为空或缺失时默认回填 `"mod"`，使旧的三列库仍能正常解析并参与精准匹配。

**本节源文件**
- [scripts/build-mcmod-db.py:1-16](file://scripts/build-mcmod-db.py#L1-L16)
- [scripts/build-mcmod-db.py:17-43](file://scripts/build-mcmod-db.py#L17-L43)
- [scripts/build-mcmod-db.py:44-78](file://scripts/build-mcmod-db.py#L44-L78)
- [scripts/build-mcmod-db.py:79-127](file://scripts/build-mcmod-db.py#L79-L127)

## 依赖关系与边界

### 外部依赖

| 依赖 | 位置 | 容错方式 |
| --- | --- | --- |
| MC百科 `modlist.html` / `modpack.html` | `sync-mcmod-db.py` 的 `BASE` + `SOURCES` | TTL 页面缓存 + 失败页比例保护 + 第一轮并发 + 第二轮串行重试 |
| `https://mcdles.us.ci/download/moddb.json.gz` | `refresh-moddb-from-mirror.py` 的 `--src` | `--src` 硬编码且强制 `https://`；校验失败或 `updated` 不更新即不动在线文件 |
| 私钥 `/root/moddb-sign.key` | 仅在 45 | 不存在则 `SystemExit`，不上线 |
| `openssl dgst/pkey` | 45 侧签名链路 | 任一阶段失败则 `cleanup()` 并抛出错误 |
| 五路下载地址 | `src-tauri/src/moddb.rs::MODDB_URLS` | 逐一尝试，体积与状态码双重校验；签名校验失败即跳过该源 |
| `/resolve` 与搜索页 | 库未命中时的运行时兜底 | 失败静默返回空，不阻塞主搜索 |
| Modrinth API | 精确反查 | 各自独立 6 秒超时，失败直接跳过 |
| Cargo 生态环 | `Cargo.toml` | `ring`、`base64`、`flate2`、`futures` 四者 |

### Cargo 新增依赖

`src-tauri/Cargo.toml` 中与本次变更直接相关的依赖为：

| crate | 版本 | 用途 |
| --- | --- | --- |
| `ring` | `0.17` | `ECDSA_P256_SHA256_ASN1` 非对称签名校验 |
| `base64` | `0.22` | 解码 `MODDB_SIGN_PUBKEY_B64` 内的 SPKI DER |
| `flate2` | `1`（`rust_backend`） | `GzDecoder` 解压 `.gz` |
| `futures` | `0.3` | `join_all` 合并并行请求的搜索结果 |
| `reqwest` | `0.12`（`json`, `rustls-tls`, `stream`） | TLS 客户端（默认启用 rustls） |
| `tokio` | `1`（`time`, `process`, `io-util`, `macros`, `rt`） | `tokio::spawn` 与 `sleep` |
| `serde_json` | `1` | payload 与缓存 JSON 编解码 |
| `tauri` | `2` | 应用句柄与 `data_dir` |

其中 `ring` 是唯一引入的外部系统密码学库，所有签名验证都在进程内完成，不需要联网调 `openssl`。

```mermaid
graph TB
    Crawl["154 sync-mcmod-db.py"] --> McMod["mc.qlm.org.cn<br/>modlist.html / modpack.html"]
    Crawl --> Cache[".syncdb 或 /var/cache/aurora-moddb"]
    Crawl --> Mirror["mcdles.us.ci/download/moddb.json.gz"]
    Sync["45 refresh-moddb-from-mirror.py"] --> Mirror
    Sync --> PrivKey["/root/moddb-sign.key (0600)"]
    Sync --> OpenSSL["openssl dgst/pkey"]
    OpenSSL --> Install1["mc.qlm.org.cn"]
    OpenSSL --> Install2["aurora.qlm.org.cn/download"]
    ModDbRs["moddb.rs"] --> UrlArray["MODDB_URLS 五路 https"]
    ModDbRs --> Ring["ring::signature::ECDSA_P256_SHA256_ASN1"]
    ModDbRs --> LocalFile["data_dir/moddb-v2.json"]
    ModDbRs --> LiveCache["data_dir/moddb-live-cache.json"]
    ModDbRs --> Resolve["mc.qlm.org.cn/resolve"]
    ModDbRs --> Search["search.mcmod.cn / mc.qlm.org.cn/search2/"]
    ModDbRs --> Modrinth["api.modrinth.com/v2"]
```

**图表来源**
- [scripts/sync-mcmod-db.py:8-31](file://scripts/sync-mcmod-db.py#L8-L31)
- [scripts/refresh-moddb-from-mirror.py:31-120](file://scripts/refresh-moddb-from-mirror.py#L31-L120)
- [src-tauri/src/moddb.rs:24-53](file://src-tauri/src/moddb.rs#L24-L53)
- [src-tauri/Cargo.toml:20-33](file://src-tauri/Cargo.toml#L20-L33)

## 性能考量

### 构建侧

- 并发窗口降为 `WORKERS = 1`，间隔拉长到 `DELAY = 0.6`，整体约 1 req/s，规避 MC百科的 WAF 限流与封禁。
- 页面级 TTL 缓存 `CACHE_TTL = 20 * 3600`（20 小时），日常调度不必每次都全量抓取。
- 失败阈值 `max(3, int(pages * 0.02))`，既能容忍小规模抖动，又能在大规模页面失败时快速止损。
- 失败页串行重试放在第一轮之后，避免与第一轮并发叠加放大压力。
- payload 先排序后 gzip 压缩，`-9` 等级换取更高压缩率，适合网络传输。

### 镜像拉回与签名

- 拉回过程设置 `TimeoutStartSec=900`（15 分钟），远长于一般 cron 但足够应对 24MB 以上产物在网络上的下载。
- `validate()` 是一次 O(n) 扫描，逐条检查 wiki_id / kind / cn / en / 控制字符 / 长度，额外用一个 set 统计 `(wid, kind)` 去重比例，总体线性开销。
- 签名链路只会在 `new.updated > old.updated` 或 `--force` 时真正执行，并且全程走临时文件，复核失败不污染线上数据。
- 备份使用 `cp -a` 保留权限，便于审计回溯。

### 消费侧

- 解析后的 `ModDb` 放进 `OnceLock<Mutex<Option<(u64, Arc<ModDb>)>>>`，单次应用生命周期内共享引用。
- `REFRESH_SECS = 14 * 24 * 3600`（14 天）内直接复用内存缓存，不再读写磁盘。
- 本地文件名固定为 `moddb-v2.json`，新版本天然与旧缓存隔离，升级必选重新下载。
- 英文反查已改为 `tokio::spawn` 并发任务，单个请求 6 秒超时，多个请求不再串行等待。
- 最多对 8 个英文名做反查，每个名称最多贡献 2 条命中，避免衍生变体挤满结果。
- 运行时名称缓存 LRU 截断，超过 300 条后删除最旧一半，TTL 30 天。

这些措施共同使精准匹配尽量低延迟，同时保证主搜索不会因为辅助功能失败而变慢。

## 故障排查指南

| 现象 | 可能原因 | 排查建议 |
| --- | --- | --- |
| `154` 上进程以退出码 3 结束 | 某页返回 HTTP 200 且正文含「已被系统封禁」 | 查看 stderr 中的「本机 IP 已被 mcmod.cn 防火墙封禁」提示；这是 2026-12-08 开始的常态，应改用未被封禁的出口 IP |
| 构建过程中直接退出而不生成文件 | 失败页超过 `max(3, int(pages*0.02))` 或无法访问第 1 页 | 查看 stderr 中的 `fetch failed` 与 `失败页过多` 提示；先用 `--mod-max-pages`/`--pack-max-pages` 缩小范围调试 |
| `45` 上同步任务不更新线上文件 | 镜像 `updated` 不比线上旧，或 `validate()` 某项不通过 | 检查 stderr 的 `镜像库：count=... updated=...（X.X 天前）；线上 updated=...` 一行，以及 `Schema 版本不合规` / `条目数异常` / `updated 时间戳不合理` / `第 N 条结构不合规` 等具体信息 |
| 签名后被线上覆盖的是坏数据 | 理论上不可能——`openssl -verify` 复核失败会 `cleanup()` 并抛错 | 查看 stderr 中的 `本机复核签名失败，已放弃发布`；检查 `/root/moddb-backup/` 下是否有上次备份 |
| 私钥不存在导致发布中断 | `45` 上 `/root/moddb-sign.key` 丢失或权限不是 `0600` | `ls -l /root/moddb-sign.key`；不存在则需从安全渠道还原 |
| 本地总是读到旧数据 | 文件修改时间仍在 14 天内，或内存中已有 schema ≥ 2 的条目 | 删除 `data_dir/moddb-v2.json` 并在服务器侧使用 `--refresh` |
| 中文精准匹配结果缺少某些热门模组 | v2 库缺少该模组，或条目无英文名 | 确认 `154` 的 `modlist.html`/`modpack.html` 确实收录该词条；检查服务端 `/resolve` 是否返回正确 `kind` |
| 反查 Modrinth 耗时偏长 | 名称过多或未走并行反查 | 确认参与反查的英文名数量不超过 `MAX_LOOKUPS`，并检查代理与官方接口的 6 秒超时 |
| 搜索结果排序不符合预期 | 本地名称缓存是旧 `LIVE_CACHE_NS` 版本 | 升级命名空间至新值会自动丢弃旧缓存；也可清理 `data_dir/moddb-live-cache.json` |
| 首次启动下载很慢 | 全部 5 个 URL 依次探测 | 网络正常时首个自建镜像应直接命中；可通过日志确认哪个地址返回有效响应 |
| jsDelivr 源因「旧 .gz + 新 .sig」校验失败 | 用了 `@main` 分支而不是固定 tag | 确认 URL 中使用 `@v0.7.5`；改该行须与版本发布同步进行 |
| 所有源都返回无签名但能用 | 只走到了 `unsigned` 兜底 | 这是预期行为（静态快照源本来就没有 .sig），不应报警告；若自定义上游镜像也缺签名，应补充同步 `.sig` |

需要注意两条底线：脚本中网络异常是「记录最后一次异常并继续重试」，这意味着失败的 URL 不会中断同一批次中其它页面的抓取，但失败页过多仍会阻止写入；消费者侧明确保证「失败返回 None 即可跳过精准匹配」，不影响基础搜索。

**本节源文件**
- [scripts/sync-mcmod-db.py:73-155](file://scripts/sync-mcmod-db.py#L73-L155)
- [scripts/sync-mcmod-db.py:157-201](file://scripts/sync-mcmod-db.py#L157-L201)
- [scripts/refresh-moddb-from-mirror.py:31-120](file://scripts/refresh-moddb-from-mirror.py#L31-L120)
- [src-tauri/src/moddb.rs:76-192](file://src-tauri/src/moddb.rs#L76-L192)
- [src-tauri/src/moddb.rs:376-475](file://src-tauri/src/moddb.rs#L376-L475)

## 结论

`moddb.json.gz` 的核心价值是把 MC百科公开的模组与整合包名称整理为结构化映射，并以稳定版本向前演进。新版 `scripts/sync-mcmod-db.py` 取代了只覆盖单一分类的旧脚本，实现了全库抓取、类型标注、页面级 TTL 缓存、失败页保护、串行重试与原子替换；服务端 systemd 定时器把它纳入每天 03:30 的运行节奏。

从 2026-12-25 起，流水线被拆成两段：`154` 负责抓取（无签名私钥），产出 `https://mcdles.us.ci/download/moddb.json.gz`；`45` 负责拉回、校验与签名发布，并把产物安装到 `mc.qlm.org.cn` 与分发站 `aurora.qlm.org.cn/download`。`validate()` 在签名之前严格检查 schema v2、条目数门槛、`updated` 合理性、每条的 wiki_id/kind/cn/en 与控制字符，失败即原地中止，保证签名这一信任锚后面永远是合法数据。

客户端侧通过五路全部 HTTPS 的 `MODDB_URLS` 回退、签名优先策略（有签过即用、有签不过即跳过、全无签名才兜底）、内置公钥 `MODDB_SIGN_PUBKEY_B64`、14 天过期刷新、schema 版本感知、本地文件与内存双层缓存，以及 `LIVE_CACHE_NS` 驱动的滚动失效，把外部资源波动的影响控制在最小范围内。jsDelivr 兜底从 `@main` 改为固定 tag `v0.7.5`，彻底消除了「旧 .gz + 新 .sig」对不上的问题。库未命中时还能降级到自有 `/resolve` 服务和 MC百科搜索页，最终由 Modrinth 完成精确反查。

这套设计没有把中文名数据库变成强依赖：解析失败、下载失败或超期只会影响精准匹配，不会破坏正常的模组搜索体验；但它也为「旅行者背包」「精妙背包」「互补光影」这类中文关键词提供了高度接近人类直觉的命中顺序，并且在中间人、服务端入侵、CA 误签与镜像篡改的多重威胁模型下提供了一层不在 TLS 信任栈之内的验证。

## 附录：字段、常量与时间线速查

### 构建管线阶段对照

| 阶段 | 负责文件 | 输出 |
| --- | --- | --- |
| 页面缓存 | `sync-mcmod-db.py` 的 `--cache` | `mod-*.html`、`modpack-*.html` |
| 条目抽取 | `ENTRY_RE`、`clean()`、`TAG_PREFIX_RE`、`CJK_RE` | `(wiki_id, cn, en, kind)` |
| 聚合保护 | `crawl()` 失败阈值、串行重试 | 完整 entries 列表 |
| 输出（第一阶段） | `main()` | `mcdles.us.ci/download/moddb.json.gz`（无 `.sig`） |
| 拉回与校验 | `refresh-moddb-from-mirror.py::validate()` | 通过校验的 schema v2 payload |
| 签名与安装（第二阶段） | `refresh-moddb-from-mirror.py` + `openssl` | `mc.qlm.org.cn` / `aurora.qlm.org.cn/download` 上的 `.gz` + `.sig` |

### payload 字段

| 名称 | 类型 | 示例 | 说明 |
| --- | --- | --- | --- |
| `v` | 数值 | `2` | schema 版本；v2 起 `entries` 项为四元组 |
| `updated` | 数值 | Unix 秒 | 构建时间，客户端决定是否需要刷新 |
| `source` | 字符串 | `mcmod.cn modlist + modpack list` | 数据源说明 |
| `count` | 数值 | `34592` | 条目总数 |
| `entries` | 数组 | `[[1732, "旅行者背包", "Traveler's Backpack", "mod"]]` | 每列为 `wiki_id`、`中文名`、`英文名或 null`、`kind` |

### 主要常量速查

| 常量 | 位置 | 用途 |
| --- | --- | --- |
| `SOURCES` | `sync-mcmod-db.py` | 模组与整合包列表 URL |
| `ENTRY_RE` / `PAGES_RE` / `CLEAN_RE` / `TAG_PREFIX_RE` / `CJK_RE` | `sync-mcmod-db.py` | 标题抽取、总页数、清理与中文过滤 |
| `CACHE_TTL` | `sync-mcmod-db.py` | 页面缓存 20 小时有效 |
| `DELAY` / `WORKERS` | `sync-mcmod-db.py` | 抓取节流与工作线程数（均为 0.6 / 1） |
| `KINDS` | `refresh-moddb-from-mirror.py` | 允许的 `kind` 集合：`{mod, modpack}` |
| `MAX_ENTRIES` / `MODDB_MAX_*` | `refresh-moddb-from-mirror.py` / `moddb.rs` | 条目数、签名/解压/下载/名称上限 |
| `MODDB_URLS` | `moddb.rs` | 五路下载地址（全部 HTTPS） |
| `MODDB_SIGN_PUBKEY_B64` | `moddb.rs` | 内置 ECDSA P‑256 / SHA‑256 公钥 |
| `REFRESH_SECS` | `moddb.rs` | 14 天刷新阈值 |
| `LIVE_CACHE_NS` | `moddb.rs` | 运行时缓存命名空间，用于滚动失效 |
| `MODDB_SCHEMA` | `moddb.rs` | v2 起支持 `kind` |
| `MAX_LOOKUPS` / `MAX_PRECISE` / `MAX_PER_NAME` | `moddb.rs` | 反查规模限制 |
| `MCMOD_SEARCH_URLS` / `MCMOD_RESOLVE_URL` | `moddb.rs` | 运行时兜底源 |

### 时间线与版本变更记录

| 日期 | 事件 |
| --- | --- |
| 2026-12-08 | `45`（`45.205.23.64`）出口 IP 被 MC百科防火墙封禁；UA 携带 `AuroraLauncher-moddb-builder` 的后缀也成为封禁触发因素之一 |
| 2026-12-25 | `moddb/README.md` 正式记录「两段式」发布流程：154 抓取、45 拉回签名 |
| 本次变更 | `MODDB_URLS` 改为五路全部 HTTPS；新增 `fetch_signature()` / `verify_moddb_signature()`；新增 `MODDB_SIGN_PUBKEY_B64`；`Cargo.toml` 新增 `ring`、`base64`、`flate2`、`futures`；jsDelivr 从 `@main` 改为 `@v0.7.5` |

### 复核命令

`moddb/README.md` 给出的复核命令：

```text
cargo test --offline --lib -- --ignored published
```

需要把 `MODDB_SIG_FIXTURE` / `MODDB_SIG_FILE` 指向线上下载的 `.gz` 与 `.sig`，用于在不联网的情况下验证 `verify_moddb_signature()` 的公钥与算法是否正确。

**本节源文件**
- [scripts/sync-mcmod-db.py:8-31](file://scripts/sync-mcmod-db.py#L8-L31)
- [scripts/sync-mcmod-db.py:32-71](file://scripts/sync-mcmod-db.py#L32-L71)
- [scripts/sync-mcmod-db.py:73-155](file://scripts/sync-mcmod-db.py#L73-L155)
- [scripts/sync-mcmod-db.py:157-201](file://scripts/sync-mcmod-db.py#L157-L201)
- [scripts/refresh-moddb-from-mirror.py:31-120](file://scripts/refresh-moddb-from-mirror.py#L31-L120)
- [scripts/refresh-moddb-from-mirror.py:120-174](file://scripts/refresh-moddb-from-mirror.py#L120-L174)
- [src-tauri/src/moddb.rs:24-53](file://src-tauri/src/moddb.rs#L24-L53)
- [src-tauri/src/moddb.rs:76-147](file://src-tauri/src/moddb.rs#L76-L147)
- [src-tauri/Cargo.toml:20-33](file://src-tauri/Cargo.toml#L20-L33)
- [moddb/README.md:1-36](file://moddb/README.md#L1-L36)
- [server/systemd/aurora-moddb-crawl.timer:1-11](file://server/systemd/aurora-moddb-crawl.timer#L1-L11)
- [server/systemd/aurora-moddb-crawl.service:1-16](file://server/systemd/aurora-moddb-crawl.service#L1-L16)
- [server/systemd/aurora-moddb-sync.timer:1-12](file://server/systemd/aurora-moddb-sync.timer#L1-L12)
- [server/systemd/aurora-moddb-sync.service:1-16](file://server/systemd/aurora-moddb-sync.service#L1-L16)