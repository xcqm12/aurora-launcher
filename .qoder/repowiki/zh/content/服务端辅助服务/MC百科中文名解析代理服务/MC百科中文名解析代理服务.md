# MC百科中文名解析代理服务

<cite>
**本文档引用的文件**
- [scripts/mcmod-search-proxy.py](file://scripts/mcmod-search-proxy.py)
- [scripts/build-mcmod-db.py](file://scripts/build-mcmod-db.py)
- [scripts/sync-mcmod-db.py](file://scripts/sync-mcmod-db.py)
- [scripts/mcmod-name-seed.json](file://scripts/mcmod-name-seed.json)
- [scripts/mcmod-search.service](file://scripts/mcmod-search.service)
</cite>

## 目录
1. [简介](#简介)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [详细组件分析](#详细组件分析)
6. [依赖关系分析](#依赖关系分析)
7. [性能与限流](#性能与限流)
8. [部署与运维](#部署与运维)
9. [故障排查](#故障排查)
10. [结论](#结论)
11. [附录：调用示例](#附录调用示例)

## 简介

MC百科中文名解析代理服务是 Aurora 启动器搜索模组时的运行时数据后端，负责把用户输入的中文关键词翻译成 Modrinth / Minecraft Wiki 可识别的英文名，并返回包含中文名的结果集。服务以纯 Python HTTP 服务器形式运行，默认监听 `127.0.0.1:8899`，由外部 nginx 通过 `/resolve` 与 `/search` 两个路径反代。

服务的核心价值在于两层补偿：

1. **种子库快速命中**：本地维护一份 `mcmod-name-seed.json`，收录知名模组、整合包、材质包等常见条目的中英文映射，用于稳定命中长尾中文词根。
2. **MC百科实时回填**：当种子库不足时，按页抓取 MC百科搜索结果页，提取带英文名的条目做精准反查。
   ⚠ 该回填在 45.205.23.64 上目前是失效的：这台机器的出口 IP 自 2026-12-08 起被
   MC百科防火墙封禁。封禁页仍是 HTTP 200（约 640 字节，含「已被系统封禁」），而
   `fetch_search()` 不判断正文，直接把返回体交给 `parse_names()` 解析——页面上没有
   结果锚点，于是解析出 0 条，长尾查询只剩种子命中、`source` 落为 `none`（抓取脚本
   `sync-mcmod-db.py` 才会显式识别封禁标记并退出）。中文名库的抓取已改到未被封禁的
   154.222.28.228 上跑，`/resolve` 若要恢复实时回填同样需要换出口。

在可用性与性能方面，服务同时使用 Redis 与磁盘缓存：Redis 作为主层承担加速和持久化职责，连接失败一律静默降级到本地 JSON 文件缓存，不阻断请求；同时 Cookie `MCMOD_SEED` 会双写 Redis 与本地文件，保证服务重启后登录态不丢失。为避免单个慢邻居拖垮整个进程，`MiniRedis._connect` 使用了显式的 `timeout=2`：连接建立最多等待 2 秒，一旦超时就复位套接字并走磁盘分支，下一次请求还会重新尝试。

Redis 已要求鉴权：密码优先来自环境变量 `MCMOD_REDIS_PASS`，否则读取配置文件目录中的 `/etc/mcmod-search/redis.pass`（该文件权限应为 root:mcmod，模式 0640）。没有密码时回退为无密码老行为。鉴权失败会进入熔断状态，不再反复重连刷屏，并把诊断信息写入 `sys.stderr`。

服务只以 Python 3 运行（shebang 是 `#!/usr/bin/env python3`，45 上的 systemd 也写死 `/usr/bin/python3`），但脚本保留了 `sys.version_info` 分支（`PY3` 常量及其 `else` 路径），所以整份进程逻辑在只有 2.7 的旧镜像上仍可手动用 `python2` 拉起。所有 RESP 报文都以字节长度拼接，并以 UTF-8 读写文件和表单参数。

## 项目结构

服务相关代码集中在 `scripts/` 目录，形成“运行期代理 + 构建期脚本 + 配置文件”的最小集合：

| 文件 | 角色 | 关键说明 |
|---|---|---|
| `mcmod-search-proxy.py` | HTTP 运行时服务 | 监听 `MCMOD_LISTEN:MCMOD_PORT`（默认 `127.0.0.1:8899`），实现 `/resolve` 与 `/search`，管理 Redis、磁盘、Cookie、种子库、搜索解析 |
| `mcmod-name-seed.json` | 静态别名数据源 | `entries` 数组中每项为 `[中文名, 英文名]` 或 `[中文名, 英文名, 类型]` |
| `mcmod-search.service` | systemd 单元 | 以独立 `User=mcmod` 运行 python3，`Restart=always`，限制地址族与内存上限 |
| `build-mcmod-db.py` | 历史构建脚本 | 仅处理模组分类 `24`，输出 schema v1（已弃用） |
| `sync-mcmod-db.py` | 正式同步脚本 | 拉取模组全库与整合包列表，输出 schema v2 压缩文件 |

```mermaid
graph TB
    Client["Aurora 前端<br/>或旧客户端"] --> Nginx["Nginx 反向代理<br/>127.0.0.1:80"]
    Nginx --> ResolvePath["/resolve<br/>GET q + kind"]
    Nginx --> SearchPath["/search<br/>GET key + page"]

    subgraph "Python 代理服务"
        Handler["HTTP 处理器"]
        Resolver["resolve 匹配流程"]
        Seed["种子库加载"]
        Cache["MiniRedis + 磁盘缓存"]
        Cookie["MCMOD_SEED 读写"]
        Scraper["搜索页抓取"]
    end

    ResolvePath --> Handler
    SearchPath --> Handler
    Handler --> Resolver
    Resolver --> Seed
    Resolver --> Cache
    Handler --> Scraper
    Scraper --> Cookie
    Cookie --> Cache

    Nginx -.->|"日志"| Stderr["sys.stderr 标准错误"]
```

**图表来源**
- [scripts/mcmod-search-proxy.py:1-40](file://scripts/mcmod-search-proxy.py#L1-L40)
- [scripts/mcmod-search-proxy.py:350-414](file://scripts/mcmod-search-proxy.py#L350-L414)
- [scripts/mcmod-search.service:1-27](file://scripts/mcmod-search.service#L1-L27)

## 核心组件

### 入口点与监听地址端口

`__main__` 通过 `LISTEN_ADDR` 与 `LISTEN_PORT` 创建 HTTPServer 实例，默认绑定 `127.0.0.1:8899`。这些值可由环境变量覆盖：

| 环境变量 | 默认值 | 作用 |
|---|---|---|
| `MCMOD_LISTEN` | `127.0.0.1` | HTTP 监听地址 |
| `MCMOD_PORT` | `8899` | HTTP 监听端口 |

该端口不是对外直暴露的监听面，而是由 nginx 统一转发。若操作系统无法绑定地址和端口，启动即失败并由 systemd 自动重启。进程启动时会打印当前解释器版本、绑定地址与 Redis 是否启用鉴权，便于判断实际运行环境。

**节内引用**
- [scripts/mcmod-search-proxy.py:415-419](file://scripts/mcmod-search-proxy.py#L415-L419)
- [scripts/mcmod-search-proxy.py:59-74](file://scripts/mcmod-search-proxy.py#L59-L74)

### HTTP 接口

#### GET /resolve

用于现代 Aurora 前端搜索，返回结构化 JSON。参数说明如下：

| 参数 | 是否必需 | 默认值 | 说明 |
|---|---|---|---|
| `q` | 必需 | — | 中文关键词，空值返回 `400 { error: "missing q" }` |
| `kind` | 可选 | `mod` | 查询范围，只允许 `mod`、`modpack`、`resourcepack`、`datapack`、`shader` |

响应字段定义：

| 字段 | 类型 | 含义 |
|---|---|---|
| `query` | 字符串 | 原始查询词 |
| `kind` | 字符串 | 实际生效的类型 |
| `source` | 字符串 | 数据来源，可能为 `seed`、`search`、`both` 或 `none` |
| `names` | 字符串数组 | 候选英文名列表 |
| `pairs` | 对象数组 | `{ cn, en, kind }` 键值对 |

服务端先校验 `q` 的长度是否超过 `MAX_QUERY_CHARS`（80），超出直接拒绝，防止异常输入反复落盘和触发外网搜索；随后把内部三元组投影到外部四字段对象数组，保证即使底层数据结构变更也不会破坏兼容层。

#### GET /search

用于旧客户端兼容，直接把 MC百科搜索页 HTML 透传出去。参数如下：

| 参数 | 是否必需 | 默认值 | 说明 |
|---|---|---|---|
| `key` | 必需 | — | 搜索关键词 |
| `page` | 可选 | `1` | 翻页序号 |

响应内容类型为 `text/html; charset=utf-8`。当上游返回的页面不含 `/class/` 片段时，服务会返回一个最小 HTML 占位体，而不是向客户端透串异常信息。会话 Cookie `MCMOD_SEED` 会通过响应头保持给调用方。

**节内引用**
- [scripts/mcmod-search-proxy.py:350-414](file://scripts/mcmod-search-proxy.py#L350-L414)
- [scripts/mcmod-search-proxy.py:237-340](file://scripts/mcmod-search-proxy.py#L237-L340)

### 数据存储与访问

#### MiniRedis 零依赖 RESP 客户端

`MiniRedis` 通过 Python socket 直接与本机 Redis 通信，发送 RESP 协议报文，不引入 redis-py 等第三方包。连接方式与行为要点：

- 目标由 `MCMOD_REDIS_HOST`、`MCMOD_REDIS_PORT` 决定，默认 `127.0.0.1:6379`。
- `__init__` 显式初始化 `self.sock = None`、`self.file = None` 与 `self.dead = False`，配合 `_reset()` 在断线时把三者一并清空，因此无需额外 reset 方法即可安全复用连接槽。
- `_connect` 使用 `socket.create_connection((REDIS_HOST, REDIS_PORT), timeout=2)` 建立 TCP 连接，超时固定 2 秒；建立失败会把 `sock` 和 `file` 清空并返回 `None`，下一次请求还会再尝试，避免慢邻居阻塞整个请求线程。
- `cmd` 最多尝试两次：首次建立连接后发命令；发生任何异常都关闭套接字并把状态置空，第二次尝试重新连接。
- 成功返回 Unicode 文本、整数、列表或 `None`。
- 所有 `redis_get`、`redis_setex`、`redis_set` 都被外层 try-except 包裹，遇到异常一律返回 `None` 或忽略，不会向上抛出。

鉴权分支发生在 `_connect` 阶段：若 `REDIS_PASS` 非空，则先发 `AUTH <password>`，收到 `OK` 才放行。密码错误或认证被拒时，会把连接重置、`self.dead = True`，并向 stderr 输出“改用磁盘缓存”的提示；此后所有 `cmd` 调用都会直接返回 `None`，不再反复发起网络 IO。这使 Redis 成为纯粹的“更快缓存 + 更可靠持久化”，而不再是可用性依赖。此外 `_read_reply` 对空回复会抛 `RuntimeError("empty reply")`，外层 `cmd` 捕获后会先 `_reset` 再重试，未命中时仍继续走 seed/search 流程。

```mermaid
flowchart TD
    Start(["cmd(*parts)"]) --> DeadCheck{"dead 标志？"}
    DeadCheck -->|是| ReturnNone["返回 None，不重试"]
    DeadCheck -->|否| ConnectCheck{"已有 sock？"}
    ConnectCheck -->|否| Connect["_connect<br/>create_connection timeout=2s"]
    Connect --> ConnOk{"连接成功？"}
    ConnOk -->|否| ResetSock["_reset 清空 sock/file"]
    ResetSock --> ReturnNone
    ConnOk -->|是| SendCmd["发送 RESP 命令"]
    SendCmd --> ReadReply["_read_reply 解析"]
    ReadReply --> Success["返回结果"]
    ConnectCheck -->|是| SendCmd
    SendCmd --> Err{"发送或读错？"}
    Err -->|是| Reset["_reset 关闭连接"]
    Reset --> Retry{"还有第 2 次尝试？"}
    Retry -->|是| Connect
    Retry -->|否| ReturnNone
```

**图表来源**
- [scripts/mcmod-search-proxy.py:43-117](file://scripts/mcmod-search-proxy.py#L43-L117)
- [scripts/mcmod-search-proxy.py:95-117](file://scripts/mcmod-search-proxy.py#L95-L117)

**节内引用**
- [scripts/mcmod-search-proxy.py:43-138](file://scripts/mcmod-search-proxy.py#L43-L138)

#### 磁盘缓存

磁盘目录由 `MCMOD_CACHE_DIR` 控制，默认 `/var/cache/mcmod-search`，构造时优先 `os.makedirs`，仅当非“目录已存在”的错误才重新抛出。每个 key 经 `cache_path` 编码后生成 `.json` 文件名：

- 先把名称转为 UTF-8 字节串；
- 前 96 个字符内保留数字、大小写字母和下划线，其余转换为下划线加十六进制数值的短标识；
- 最终拼接成 `CACHE_DIR/<安全名>.json`。

TTL 为 24 小时。读缓存时先用 `os.stat` 检查修改时间，再读取并解析 JSON。

**节内引用**
- [scripts/mcmod-search-proxy.py:75-78](file://scripts/mcmod-search-proxy.py#L75-L78)
- [scripts/mcmod-search-proxy.py:148-155](file://scripts/mcmod-search-proxy.py#L148-L155)

#### Cookie 持久化

Cookie 键名在 Redis 侧为 `mcmseed`，本地文件名为 `MCMOD_SEED`，文件位于 `CACHE_DIR` 下。`get_cookie()` 先读 Redis，读到非空白值直接返回；否则回退读取本地文件。`save_cookie()` 总是写入 Redis，然后尽量覆盖本地文件，文件 IO 异常被静默吞掉。

这个顺序意味着：**最近一次的在线写入会覆盖磁盘旧值，从而避免 Redis 恢复后读到陈旧会话。**

**节内引用**
- [scripts/mcmod-search-proxy.py:157-184](file://scripts/mcmod-search-proxy.py#L157-L184)

### 数据源与匹配策略

#### 种子库

`SEED` 模块级初始化时按 UTF-8 字节打开 `SEED_FILE`，默认路径为 `/usr/local/bin/mcmod-name-seed.json`。`load_seed()` 只关注 `entries` 数组：

- 每项至少要有 2 个元素；
- 第 3 项是类型，缺省时为 `mod`；
- 解析出错返回空列表，不影响服务启动。

`seed_matches()` 做子串匹配，并分成两部分：

1. 以查询词结尾且不完全等于查询词的结果放在前面；
2. 其他包含查询词的结果放在后面；
3. 每部分保持原始表顺序，因此人工排序具有实际权重。

当 `kind` 不为空时，只保留类型相同的条目。

**节内引用**
- [scripts/mcmod-search-proxy.py:120-147](file://scripts/mcmod-search-proxy.py#L120-L147)
- [scripts/mcmod-search-proxy.py:166-173](file://scripts/mcmod-search-proxy.py#L166-L173)
- [scripts/mcmod-name-seed.json:1-10](file://scripts/mcmod-name-seed.json#L1-L10)

#### MC百科搜索页回填

当查询类型是 `mod` 且种子命中不足 `MAX_NAMES` 时，才会抓取搜索页。控制参数：

| 常量 | 作用 |
|---|---|
| `MAX_PAGES = 3` | 最多抓取 3 页，限制最坏情况下的上游请求数 |
| `MAX_NAMES = 8` | 每条结果最多贡献 8 个候选 |
| `ANCHOR_RE` | 从 `<a href="/class/\d+.html"` 抽取分类 ID |
| `CJK_RE` | 过滤不包含中日韩字符的标题 |

页面解析流程：

1. 用正则找出所有锚点；
2. 向后找到对应 `</a>`；
3. 截取标签体文本并剥离 HTML 标签；
4. 去掉空标题；
5. 跳过纯外链标题；
6. 从末尾括号中拆出英文段落；
7. 去掉 `[标签]` 形式的前缀；
8. 去重后收集结果。

返回后还会按“结尾优先 → 前缀优先 → 其他”排序，并加入长度作为次排序关键字，使更接近完整名称的词条排得更靠前。

**节内引用**
- [scripts/mcmod-search-proxy.py:27-30](file://scripts/mcmod-search-proxy.py#L27-L30)
- [scripts/mcmod-search-proxy.py:186-235](file://scripts/mcmod-search-proxy.py#L186-L235)

### 主匹配流程 resolve

`resolve(query, kind)` 是 `/resolve` 的核心逻辑，按以下优先级组装结果：

```mermaid
flowchart TD
    Start(["进入 resolve"]) --> KeyGen["生成 Redis 键及磁盘缓存路径"]
    KeyGen --> TryRedis["查询 Redis r:kind:query"]
    TryRedis --> HitRedis{"命中且 pairs 非空？"}
    HitRedis -->|是| ReturnCached["直接返回 source 与 pairs"]
    HitRedis -->|否| TryDisk["读取 TTL=24h 内的磁盘缓存"]
    TryDisk --> HitDisk{"命中且 pairs 非空？"}
    HitDisk -->|是| ReturnDisk["直接返回磁盘结果"]
    HitDisk -->|否| SeedMatch["按 kind 做种子库子串匹配"]
    SeedMatch --> NeedSearch{"type=mod<br/>且命中少于 8 条？"}
    NeedSearch -->|是| FetchWiki["抓取 MC百科至多 3 页<br/>并按结尾优先排序"]
    NeedSearch -->|否| Merge["合并结果"]
    FetchWiki --> Merge
    Merge --> Dedup["按英文名称转小写下标去重"]
    Dedup --> Limit["截断到 MAX_NAMES"]
    Limit --> SourceTag["标记 seed / search / both / none"]
    SourceTag --> WriteCache["写回 Redis EXPIRE=24h<br/>并落盘"]
    WriteCache --> Result(["返回 source 与 pairs"])
    ReturnCached --> Result
    ReturnDisk --> Result
```

**图表来源**
- [scripts/mcmod-search-proxy.py:237-290](file://scripts/mcmod-search-proxy.py#L237-L290)

关键点：

- 只有 `pairs` 非空时才认为缓存有效，防止脏值造成误命中。
- 种子命中达到上限时可以省掉一次外网搜索往返，这对高频短词尤其重要。
- `pairs` 在内存中保存三元组，写到外部响应时再转换成四个字段的对象数组。
- 未产生结果时仍然返回 `source` 为 `none`，让调用端区分“无结果”和“缓存不存在”。

**节内引用**
- [scripts/mcmod-search-proxy.py:237-290](file://scripts/mcmod-search-proxy.py#L237-L290)

## 架构总览

```mermaid
graph LR
    subgraph "前端调用方"
        Modern["Aurora 前端"]
        Legacy["旧版 MC百科客户端"]
    end

    subgraph "边界"
        ProxyNginx["Nginx<br/>/resolve、/search"]
    end

    subgraph "应用层"
        Http["HTTPServer<br/>MCMOD_LISTEN:MCMOD_PORT"]
        GetResolve["GET /resolve"]
        GetSearch["GET /search"]
        ResolveFlow["resolve + seed + wiki"]
    end

    subgraph "存储层"
        RedisNode["Redis HOST:PORT"]
        DiskCache["MCMOD_CACHE_DIR"]
        SeedFile["MCMOD_SEED_FILE"]
    end

    subgraph "上游站点"
        McMod["www.mcmod.cn<br/>搜索与分类页"]
        SearchHost["search.mcmod.cn"]
    end

    Modern --> ProxyNginx
    Legacy --> ProxyNginx
    ProxyNginx --> Http
    Http --> GetResolve
    Http --> GetSearch
    GetResolve --> ResolveFlow
    GetSearch --> ResolveFlow
    ResolveFlow --> SeedFile
    ResolveFlow --> RedisNode
    ResolveFlow --> DiskCache
    ResolveFlow --> McMod
    GetSearch --> SearchHost
    ResolveFlow --> SearchHost
```

**图表来源**
- [scripts/mcmod-search-proxy.py:17-30](file://scripts/mcmod-search-proxy.py#L17-L30)
- [scripts/mcmod-search-proxy.py:237-419](file://scripts/mcmod-search-proxy.py#L237-L419)

## 详细组件分析

### 处理器与路由

`Handler.do_GET` 完成统一路由：

- `/resolve` 分支抽取 `q`、校验非空，再用 `kind` 决定筛选范围；无效 `kind` 回退为 `mod`。
- `/search` 分支抽取 `key` 与 `page`，`key` 为空或超长时返回 400 和简单错误文本。
- 成功结果由 `respond_json` 或 `respond_html` 写出，两者均设置正确的 `Content-Length`。
- `log_message` 重写为标准错误输出，便于 systemd journal 捕获。

```mermaid
sequenceDiagram
    participant Caller as "调用方"
    participant Nginx as "Nginx 反向代理"
    participant Server as "Python HTTPServer"
    participant Handler as "do_GET 处理器"
    participant Resolve as "resolve 匹配"
    participant Store as "Redis 或磁盘"
    participant Wiki as "MC百科搜索页"

    Caller->>Nginx: "GET /resolve?q=背包"
    Nginx->>Server: "转发到 MCMOD_LISTEN:MCMOD_PORT"
    Server->>Handler: "do_GET"
    Handler->>Resolve: "resolve(q, kind)"
    Resolve->>Store: "查询缓存"
    alt 缓存命中
        Store-->>Resolve: "pairs"
    else 缓存未命中
        Resolve->>Store: "读取种子库"
        alt 种子不足且为 mod
            Resolve->>Wiki: "fetch_search 至多 3 页"
            Wiki-->>Resolve: "HTML 正文与新 MCMOD_SEED"
            Resolve->>Store: "save_cookie"
            Resolve->>Store: "SET/SETEX r:key"
            Resolve->>Store: "落盘 .json"
        end
        Store-->>Resolve: "聚合后的 pairs"
    end
    Resolve-->>Handler: "source 与 pairs"
    Handler->>Handler: "投影 names/pairs"
    Handler-->>Caller: "JSON 200"
```

**图表来源**
- [scripts/mcmod-search-proxy.py:350-414](file://scripts/mcmod-search-proxy.py#L350-L414)
- [scripts/mcmod-search-proxy.py:237-290](file://scripts/mcmod-search-proxy.py#L237-L290)

**节内引用**
- [scripts/mcmod-search-proxy.py:350-414](file://scripts/mcmod-search-proxy.py#L350-L414)

### Cookie 维持流程

第一次调用时，Redis 可能没有 `mcmseed`，代码会回退读取 `MCMOD_SEED` 文件。无论最终使用哪个值，只要后续请求产生了搜索结果，`save_cookie` 都会把值同时写入 Redis 和磁盘。这样即使进程重启，下次仍能从本地拿到上次的登录态。

```mermaid
stateDiagram-v2
    [*] --> 首次请求
    首次请求 --> 读取Redis : get_cookie()
    读取Redis --> 使用Redis值 : mcmseed 非空
    读取Redis --> 读取磁盘文件 : mcmseed 为空
    读取磁盘文件 --> 使用本地值 : 文件存在
    读取磁盘文件 --> 使用空值 : 文件不存在
    使用Redis值 --> 携带Cookie : fetch_search
    使用本地值 --> 携带Cookie : fetch_search
    使用空值 --> 携带Cookie : fetch_search
    携带Cookie --> 保存新Cookie : save_cookie
    保存新Cookie --> 写入Redis
    写入Redis --> 写入本地文件 : 磁盘写入成功
    写入本地文件 --> [*]
```

**图表来源**
- [scripts/mcmod-search-proxy.py:157-184](file://scripts/mcmod-search-proxy.py#L157-L184)
- [scripts/mcmod-search-proxy.py:237-290](file://scripts/mcmod-search-proxy.py#L237-L290)

**节内引用**
- [scripts/mcmod-search-proxy.py:157-184](file://scripts/mcmod-search-proxy.py#L157-L184)

### 双层缓存失效机制

| 层级 | 键名规则 | 有效期 | 失败行为 |
|---|---|---|---|
| Redis | `r:<kind>:<query>` | 24 小时 | `cmd` 抛错返回 `None`，鉴权失败进入 `dead` 熔断 |
| 磁盘 | `/var/cache/mcmod-search/<安全文件名>.json` | 根据文件 mtime | `OSError` 或 JSON 解析失败则继续在线计算 |

写入时：

- `redis_setex` 使用过期键，不再需要独立清理任务；
- 磁盘文件仅在生成过非空 `pairs` 时才写入。

要主动清除某次查询的命中，可按查询词构造磁盘文件名删除；Redis 侧只能由管理员在 CLI 上 `DEL r:<kind>:<query>`，或者整体 flush。注意 `KEYS r:*` 在大数据库可能造成阻塞，建议按需限定。

**节内引用**
- [scripts/mcmod-search-proxy.py:120-138](file://scripts/mcmod-search-proxy.py#L120-L138)
- [scripts/mcmod-search-proxy.py:148-155](file://scripts/mcmod-search-proxy.py#L148-L155)
- [scripts/mcmod-search-proxy.py:260-273](file://scripts/mcmod-search-proxy.py#L260-L273)

### 配套数据构建脚本

`build-mcmod-db.py` 已被标注为历史参考，不再更新。它只处理 MC百科模组分类 `24`，每页约 115 条，并发抓取并缓存中间 HTML，最终产出 `moddb.json.gz`，格式包含 `updated`、`count`、`entries`，其中条目形如 `[id, 中文名, 英文名]`。

`sync-mcmod-db.py` 是当前正式同步脚本，主要变化体现在：

| 维度 | `build-mcmod-db.py` | `sync-mcmod-db.py` |
|---|---|---|
| 数据源 | 仅模组分类 `24` | 模组 `modlist.html` 与整合包 `modpack.html` |
| 输出 schema | v1：`[id, cn, en]` | v2：`[wiki_id, cn, en|null, "mod"|"modpack"]` |
| 并发模型 | `concurrent.futures.ThreadPoolExecutor`，工作线程数硬编码 | 支持 `--workers`，默认 2 |
| 失败容忍 | 单页失败打印 stderr | 失败页超过最大阈值时放弃写入，保留旧库 |
| 写入方式 | 直接写目标文件 | 写临时文件再原子替换 |
| 页面缓存 | `.dbcache` | `--cache`，默认同级 `.syncdb`，TTL 20 小时 |
| URL 分发 | 仅本仓库 `build/` | 输出 gzip JSON，供 AURORA_MODDB_URLS 下载 |

两种脚本都遵循相似原则：网络抖动重试、页面数量从第一页推断、标题中的 `[标签]` 前缀会被剔除、不包含中日韩字符的标题不参与索引。

**节内引用**
- [scripts/build-mcmod-db.py:1-127](file://scripts/build-mcmod-db.py#L1-L127)
- [scripts/sync-mcmod-db.py:1-200](file://scripts/sync-mcmod-db.py#L1-L200)

## 依赖关系分析

```mermaid
graph TB
    Proxy["mcmod-search-proxy.py"]
    Service["mcmod-search.service"]
    Seed["mcmod-name-seed.json"]
    Builder["build-mcmod-db.py"]
    Syncer["sync-mcmod-db.py"]
    Nginx["nginx"]
    Redis["Redis HOST:PORT"]
    Local["MCMOD_CACHE_DIR"]
    Wiki["search.mcmod.cn"]

    Service --> Proxy
    Proxy --> Seed
    Proxy --> Redis
    Proxy --> Local
    Proxy --> Wiki
    Nginx --> Proxy
    Builder --> Seed
    Syncer --> Seed
```

**图表来源**
- [scripts/mcmod-search.service:1-27](file://scripts/mcmod-search.service#L1-L27)
- [scripts/mcmod-search-proxy.py:1-30](file://scripts/mcmod-search-proxy.py#L1-L30)
- [scripts/build-mcmod-db.py:1-40](file://scripts/build-mcmod-db.py#L1-L40)
- [scripts/sync-mcmod-db.py:1-30](file://scripts/sync-mcmod-db.py#L1-L30)

耦合关系可以归纳为：

- `Service` 依赖 `Proxy` 与系统 PATH 上的 python3。
- `Proxy` 依赖四类资源：本地静态种子、本机 Redis、文件系统、远端 MC百科站点。
- `Builder` 与 `Syncer` 通过 JSON schema 间接与服务关联；服务侧并不在运行时解析 `build/moddb.json.gz`，而是由外部 AURORA_MODDB_URLS 配置消费，这与本代理的分层定位不同。
- `Proxy` 不引入 HTTP 框架、ORM 或爬虫框架，全部逻辑基于标准库，降低运行时依赖风险。

**节内引用**
- [scripts/mcmod-search-proxy.py:20-32](file://scripts/mcmod-search-proxy.py#L20-L32)
- [scripts/mcmod-search-proxy.py:43-117](file://scripts/mcmod-search-proxy.py#L43-L117)

## 性能与限流

当前代理没有令牌桶、滑动窗口或连接池显式限流，主要靠以下手段控制成本：

| 控制点 | 位置 | 效果 |
|---|---|---|
| 上游请求次数上限 | `MAX_PAGES = 3` | 单次查询最多发起 3 次搜索页请求 |
| 结果上限 | `MAX_NAMES = 8` | 减少下游处理与序列化的数据量 |
| 种子命中短路 | `len(seed_hits) < MAX_NAMES` | 充足时跳过整段百科搜索 |
| 查询长度保护 | `MAX_QUERY_CHARS = 80` | 超长查询直接返回 400，避免灌盘 |
| Redis 超时 | `_connect` 2 秒 | 避免慢邻居拖死整个服务器 |
| 搜索超时 | `urlopen` 15 秒 | 上游不可达时快速失败 |
| 结果去重 | `seen` 集合按英文名称转小写 | 避免同一模组重复进入候选 |
| Nginx 层限流 | 配置文件未包含在本仓库 | 应在此处限制并发与每秒请求数 |

由于服务单进程单线程，真实吞吐量主要由 nginx 并发、上游站点的响应时间和 Redis 延迟共同决定。若出现高延迟，建议优先检查三个瓶颈：MC百科的反爬限制、Redis 单机 IO、以及磁盘缓存路径的可写权限。`_connect` 中的 `timeout=2` 保证了即使 Redis 主机短暂挂起，请求也会在最多数秒内退回磁盘缓存分支，不会被单个慢邻居持续占用。

进程还受到 systemd 的 `MemoryLimit=256M` 约束，配合 `NoNewPrivileges=yes`、`PrivateTmp=yes`、`PrivateDevices=yes` 与 `RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX`，把潜在的攻击面和资源占用限制在无特权的隔离上下文内。

**节内引用**
- [scripts/mcmod-search-proxy.py:95-117](file://scripts/mcmod-search-proxy.py#L95-L117)
- [scripts/mcmod-search-proxy.py:23-30](file://scripts/mcmod-search-proxy.py#L23-L30)
- [scripts/mcmod-search.service:1-27](file://scripts/mcmod-search.service#L1-L27)

## 部署与运维

### 进程管理与运行上下文

systemd 单元现在以独立用户 `User=mcmod`、`Group=mcmod` 运行，不再以 root 启动。ExecStart 指向 `/usr/bin/python3`，并通过 `Environment=MCMOD_REDIS_PASS_FILE=/etc/mcmod-search/redis.pass` 指定凭据位置。服务要求 redis.service 处于 Wanted 与 After 列表，以便按顺序启动；同时新增 `SyslogIdentifier=mcmod-search`，便于日志检索。

| 指令 | 作用 |
|---|---|
| `User` / `Group` | 以 `mcmod` 专用账户运行，不再继承 root 权限 |
| `NoNewPrivileges=yes` | 禁止提权 |
| `PrivateTmp=yes` | 使用隔离的 tmpfs |
| `PrivateDevices=yes` | 屏蔽设备节点 |
| `RestrictAddressFamilies` | 只允许 INET、INET6、UNIX 三种地址族 |
| `LimitNOFILE=4096` | 限制最大文件描述符数 |
| `MemoryLimit=256M` | 限制进程内存上限 |
| `After=redis.service` / `Wants=redis.service` | 确保 Redis 就绪 |
| `Restart=always` | 崩溃或退出后自动拉起 |
| `RestartSec=3` | 退避 3 秒再重启 |

启用并开机自启后，可用 `systemctl status mcmod-search` 查看运行状态，用 `journalctl -u mcmod-search` 查看标准错误日志。

**节内引用**
- [scripts/mcmod-search.service:1-27](file://scripts/mcmod-search.service#L1-L27)

### 环境变量与可配置项

| 环境变量 | 默认值 | 作用 |
|---|---|---|
| `MCMOD_LISTEN` | `127.0.0.1` | HTTP 监听地址 |
| `MCMOD_PORT` | `8899` | HTTP 监听端口 |
| `MCMOD_REDIS_HOST` | `127.0.0.1` | Redis 主机 |
| `MCMOD_REDIS_PORT` | `6379` | Redis 端口 |
| `MCMOD_REDIS_PASS` | `""` | Redis AUTH 明文密码（直接传入） |
| `MCMOD_REDIS_PASS_FILE` | `/etc/mcmod-search/redis.pass` | Redis AUTH 密码文件路径 |
| `MCMOD_CACHE_DIR` | `/var/cache/mcmod-search` | 磁盘缓存与 Cookie 文件目录 |
| `MCMOD_SEED_FILE` | `/usr/local/bin/mcmod-name-seed.json` | 种子库路径 |

密码加载优先读取 `MCMOD_REDIS_PASS`，为空时再读取 `REDIS_PASS_FILE` 指定的文件；IO 异常视为空值，走无密码的老行为。这样做的好处是调试或紧急切换时可以绕过配置文件，而不改磁盘状态。

**节内引用**
- [scripts/mcmod-search-proxy.py:59-94](file://scripts/mcmod-search-proxy.py#L59-L94)

### nginx 反代

外部 nginx 只需把请求转发到 `MCMOD_LISTEN:MCMOD_PORT`，默认仍是 `127.0.0.1:8899`。推荐配置两个 location 分支：

- `/resolve/`：以精确或前缀匹配转发，适用于现代前端；
- `/search/`：转发给旧客户端。

需要注意三点：

1. 代理默认监听回环地址，不得将端口直接暴露在公网。
2. `/resolve` 和 `/search` 的路径前缀应在反向代理层去掉或按需拼接，避免调用方携带多余前缀。
3. 响应头已设置跨域开放，如果生产环境有额外网关，请在该网关层补充鉴权与限流。

**节内引用**
- [server/mcdles-proxy-locations.conf:1-60](file://server/mcdles-proxy-locations.conf#L1-L60)

### 数据准备

1. 把种子文件复制到 `MCMOD_SEED_FILE`，确保 Python 用户可读。
2. 确认 `MCMOD_CACHE_DIR` 目录存在，服务会在启动时尝试创建。
3. 如有历史模组数据库，可由 `sync-mcmod-db.py` 重新生成，再通过外部部署环节分发到多个下载 URL。
4. 若启用 Redis 鉴权，请提前创建密码文件并按 root:mcmod 0640 授权，避免其他用户读到 `MCMOD_SEED` 登录凭证。

**节内引用**
- [scripts/mcmod-search-proxy.py:140-145](file://scripts/mcmod-search-proxy.py#L140-L145)
- [scripts/sync-mcmod-db.py:180-202](file://scripts/sync-mcmod-db.py#L180-202)

## 故障排查

| 现象 | 可能原因 | 排查步骤 |
|---|---|---|
| 服务不可启动 | python3 缺失或路径不对 | 执行 `/usr/bin/python3 --version`；核对 `ExecStart` |
| 端口冲突 | 8899 或自定义端口已被占用 | 查询占用进程后调整端口或服务顺序 |
| `/resolve` 返回 `missing q` | `q` 参数为空或被提前 URL 解码 | 检查 nginx rewrite 与前端传参 |
| `/resolve` 返回 `query too long` | `q` 超过 `MAX_QUERY_CHARS` | 缩短关键词，检查注入型长串 |
| Redis 不可用但仍能返回旧结果 | 命中磁盘缓存 | 检查 `MCMOD_CACHE_DIR` 下文件 mtime |
| Redis 不可用且结果为空 | 磁盘也 miss 且上游搜索失败 | 用 cURL 逐层验证，参见附录 |
| Redis AUTH 失败 | `MCMOD_REDIS_PASS` 或密码文件不正确 | 核对权限与内容，查看 stderr “改用磁盘缓存” |
| 请求偶发延迟数十毫秒 | `_connect` 建链耗时 | 正常现象；若明显高于 2 秒则排查 Redis 主机 IO |
| Cookie 未保持 | `MCMOD_CACHE_DIR` 所在目录不可写 | 检查 `mcmod` 用户写入权限 |
| 搜索结果缺少英文 | 标题不符合 `(英文名)` 或含外链 | 观察上游 HTML 是否与预期 schema 一致 |
| 日志过多 | 每次请求都写 stderr | 如需降噪，可在 handler 层按路径过滤 |
| 进程频繁 OOM | 超 `MemoryLimit=256M` | 排查是否存在超大 `pairs` 或非 `mod` 类型的大词 |

日志本身只是格式化后的普通文本，由 `log_message` 写成 `mcmod-proxy:` 前缀后输出到标准错误。因此 `journalctl -u mcmod-search` 即可完整看到请求详情。服务启动时会打印解释器版本、监听地址、Redis 主机端口与是否已启用鉴权，种子条目数也会一并输出。若希望长期留存，建议由 systemd `StandardError=journal` 配合 logrotate，或把服务改为 stdout 输出并交由 journald 统一管理。

**节内引用**
- [scripts/mcmod-search-proxy.py:406-414](file://scripts/mcmod-search-proxy.py#L406-L414)
- [scripts/mcmod-search-proxy.py:495-513](file://scripts/mcmod-search-proxy.py#L495-L513)

## 结论

MC百科中文名解析代理服务是一个边界清晰、依赖极简的 Python 运行时桥接层。它用种子库提供确定性短链命中，用 MC百科搜索页补全长尾场景（45 出口被封禁期间这层只剩种子命中），并用 Redis 与磁盘的双层缓存平衡速度与可用性问题。设计上明确把 Redis 定位为加速与持久化工件，因此单机运行、副本重建甚至 Redis 宕机都不会导致服务整体不可用；`_connect` 中的 2 秒超时进一步避免了慢邻居拖死服务器；新增的 AUTH 鉴权还能防止被攻击者横向利用本机缓存会话。

当前运维重点有三项基础保障：nginx 层并发限流、MC百科站点的访问成功率，以及 Redis 与本地缓存目录的可靠性。配合独立的 `mcmod` 用户、受限地址族和内存上限，整套运行上下文把特权面压到了完成这一职责所需的最低水平。

## 附录：调用示例

以下示例面向 Linux/macOS shell。Windows CMD 可使用 PowerShell 等价命令，或在 Git Bash 中执行。

### 正常命中种子

短词往往能直接从种子库获得足够结果：

```bash
curl -sS 'http://127.0.0.1:8899/resolve?q=%E8%83%8C%E5%8C%85'
```

期望返回结构中的 `source` 为 `seed` 或 `both`，`names` 与 `pairs` 不为空。

### 未命中种子后走百科搜索

```bash
curl -sS 'http://127.0.0.1:8899/resolve?q=%E8%B7%AF%E5%BE%84%E7%82%B9&kind=mod'
```

若种子库命中不足，响应中的 `source` 可能变为 `search` 或 `both`，`pairs` 会带有 `kind` 字段。

### 指定材质包或其他类型

```bash
curl -sS 'http://127.0.0.1:8899/resolve?q=%E4%BF%A1%E4%BB%B0%E6%9D%90%E8%B4%A8&kind=resourcepack'
```

无效 `kind` 会被回退为 `mod`。

### 未命中 Redis 且回退磁盘

先停止 Redis 或修改 `MCMOD_REDIS_HOST`，使 `MiniRedis._connect` 在 2 秒超时后返回 None，再请求已缓存过的关键词：

```bash
curl -sS 'http://127.0.0.1:8899/resolve?q=%E8%8B%B9%E6%9E%9C%E7%9A%AE'
```

若此前已经写盘，仍可得到 `pairs`；若完全没命过，则会再次发起网络搜索，但此时写入的 Redis 键也会被静默丢弃。由于每次请求都会独立尝试建链，进程不会因为 Redis 长时间不可用而阻塞。

### Redis 鉴权失败后的熔断表现

如果密码错误，`_connect` 会在首次失败后把 `dead` 设为真，之后不再重连。首次请求会打印一行“改用磁盘缓存”，后续所有 Redis 调用立即返回 `None`，请求走磁盘缓存分支。可通过 `journalctl -u mcmod-search` 观察该行日志来判定是否进入了熔断。

### 兼容旧客户端

```bash
curl -sS 'http://127.0.0.1:8899/search?key=%E8%83%8C%E5%8C%85&page=1'
```

响应为 HTML。浏览器开发者工具中观察 `Set-Cookie: MCMOD_SEED=...` 可确认会话是否被返回。

### 缓存失效与清理

按查询词构造磁盘文件并删除：

```bash
CACHE=${MCMOD_CACHE_DIR:-/var/cache/mcmod-search}
QUERY="背包"
SAFE=$(printf '%s' "$QUERY" | sed -e 's/[^[:alnum:]]/_/g')
rm -f "${CACHE}/${SAFE}.json"
```

Redis 清理需进入本地 CLI：

```bash
redis-cli DEL "r:mod:背包"
```

若要批量刷新所有由同一段查询生成的结果，可以先用 `KEYS r:mod:*` 列出键，再由管道统一删除。注意 `*` 在大数据库中可能造成阻塞。

### 查看服务日志

```bash
journalctl -u mcmod-search --since today
```

如需跟随输出：

```bash
journalctl -u mcmod-search -f
```

服务退出码异常时会记录标准错误，包括 urllib、socket、gzip 与 AUTH 相关异常。日志格式以 `mcmod-proxy:` 开头，便于 grep 筛选；服务启动行的最后部分会写明当前使用的解释器、监听地址与 Redis 鉴权状态。

**节内引用**
- [scripts/mcmod-search-proxy.py:237-290](file://scripts/mcmod-search-proxy.py#L237-L290)
- [scripts/mcmod-search-proxy.py:350-414](file://scripts/mcmod-search-proxy.py#L350-L414)
- [scripts/mcmod-search-proxy.py:495-513](file://scripts/mcmod-search-proxy.py#L495-L513)
- [scripts/mcmod-search.service:1-27](file://scripts/mcmod-search.service#L1-L27)