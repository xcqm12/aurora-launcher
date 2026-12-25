# Nginx 限流与安全响应头片段

<cite>
**本文档引用的文件**
- [00-aurora-ratelimit.conf](file://server/nginx-snippets/00-aurora-ratelimit.conf)
- [aurora-sec-headers-api.conf](file://server/nginx-snippets/aurora-sec-headers-api.conf)
- [aurora-sec-headers-asset.conf](file://server/nginx-snippets/aurora-sec-headers-asset.conf)
- [aurora-sec-headers-static.conf](file://server/nginx-snippets/aurora-sec-headers-static.conf)
- [api.bbsmc.org.cn.conf](file://server/api.bbsmc.org.cn.conf)
- [mc.qlm.org.cn.conf](file://server/mc.qlm.org.cn.conf)
- [aurora.qlm.org.cn.conf](file://server/aurora.qlm.org.cn.conf)
</cite>

## 目录

1. [简介](#简介)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [组件级分析](#组件级分析)
6. [依赖关系分析](#依赖关系分析)
7. [性能考量](#性能考量)
8. [故障排查指南](#故障排查指南)
9. [结论](#结论)

## 简介

`server/nginx-snippets/` 是一组可复用、可直接复制到宝塔面板 Nginx `snippets/` 目录下的片段配置，用来统一三个对外站点的**连接与请求限速**和**安全响应头**。它们被四个部署目标引用：

| 站点 | 配置文件 | 主要用途 |
| --- | --- | --- |
| `api.bbsmc.org.cn` | [api.bbsmc.org.cn.conf](file://server/api.bbsmc.org.cn.conf) | 酷我音乐中转解密服务（Kubernetes 后端） |
| `mc.qlm.org.cn` | [mc.qlm.org.cn.conf](file://server/mc.qlm.org.cn.conf) | moddb 数据、MC百科中文名解析、Modrinth 镜像反代 |
| `aurora.qlm.org.cn` | [aurora.qlm.org.cn.conf](file://server/aurora.qlm.org.cn.conf) | Aurora Launcher 分发站及 wiki 静态资源 |
| 三站共享 | [00-aurora-ratelimit.conf](file://server/nginx-snippets/00-aurora-ratelimit.conf) | `http{}` 上下文下的限流 zone 与返回码 |

其中 `mc.qlm.org.cn` 的注释说明了真实部署环境：**宝塔版 Nginx 1.30.8**，其 `include /www/server/panel/vhost/nginx/*.conf` 落在 `http{}` 块内，因此把 `limit_req_zone` 放在该全局片段中是符合语法规则的正确位置。本仓库保存的是版本留档形态，实际运行时通过复制进 `snippets/` 并被各 server 块的 include 指令加载。

[本节不直接分析特定代码片段]

## 项目结构

```mermaid
graph TB
    subgraph "nginx-snippets 可复用片段"
        RL["00-aurora-ratelimit.conf<br/>http 级 limit_req_zone / limit_conn_zone"]
        HA["aurora-sec-headers-api.conf<br/>纯接口站点安全头"]
        HS["aurora-sec-headers-static.conf<br/>HTML 站点安全头 + Permissions-Policy"]
        HAUT["aurora-sec-headers-asset.conf<br/>跨源资源 CORP"]
    end

    subgraph "站点配置"
        API["api.bbsmc.org.cn.conf"]
        MC["mc.qlm.org.cn.conf"]
        DL["aurora.qlm.org.cn.conf"]
    end

    subgraph "实际作用域"
        HTTP["Nginx http{} 作用域"]
        SRV["每个 server{} 块"]
        LOC["location 块"]
    end

    RL --> HTTP
    HA --> SRV
    HS --> SRV
    HAUT --> LOC

    API --> HA
    MC --> HA
    MC --> HAUT
    DL --> HS
    DL --> HAUT
    API --> RL
    MC --> RL
    DL --> RL
```

**图源**
- [00-aurora-ratelimit.conf:1-15](file://server/nginx-snippets/00-aurora-ratelimit.conf#L1-L15)
- [aurora-sec-headers-api.conf:1-7](file://server/nginx-snippets/aurora-sec-headers-api.conf#L1-L7)
- [aurora-sec-headers-static.conf:1-13](file://server/nginx-snippets/aurora-sec-headers-static.conf#L1-L13)
- [aurora-sec-headers-asset.conf:1-7](file://server/nginx-snippets/aurora-sec-headers-asset.conf#L1-L7)
- [api.bbsmc.org.cn.conf:1-44](file://server/api.bbsmc.org.cn.conf#L1-L44)
- [mc.qlm.org.cn.conf:1-157](file://server/mc.qlm.org.cn.conf#L1-L157)
- [aurora.qlm.org.cn.conf:1-55](file://server/aurora.qlm.org.cn.conf#L1-L55)

### 文件职责划分

| 文件 | 作用域 | 是否声明变量/zone | 被谁 include |
| --- | --- | --- | --- |
| [00-aurora-ratelimit.conf](file://server/nginx-snippets/00-aurora-ratelimit.conf) | `http{}` | 是 | 宝塔 `*.conf` glob 匹配（非显式 include） |
| [aurora-sec-headers-api.conf](file://server/nginx-snippets/aurora-sec-headers-api.conf) | `server{}` / `location{}` | 否 | `api.bbsmc.org.cn.conf`、`mc.qlm.org.cn.conf` |
| [aurora-sec-headers-asset.conf](file://server/nginx-snippets/aurora-sec-headers-asset.conf) | `location{}` | 否 | `mc.qlm.org.cn.conf` 的 `.gz` 与 download 路径、`aurora.qlm.org.cn.conf` 的 `.gz` 与 `/download/` |
| [aurora-sec-headers-static.conf](file://server/nginx-snippets/aurora-sec-headers-static.conf) | `server{}` | 否 | `aurora.qlm.org.cn.conf` |

**本节来源**
- [00-aurora-ratelimit.conf:1-15](file://server/nginx-snippets/00-aurora-ratelimit.conf#L1-L15)
- [aurora-sec-headers-api.conf:1-7](file://server/nginx-snippets/aurora-sec-headers-api.conf#L1-L7)
- [aurora-sec-headers-asset.conf:1-7](file://server/nginx-snippets/aurora-sec-headers-asset.conf#L1-L7)
- [aurora-sec-headers-static.conf:1-13](file://server/nginx-snippets/aurora-sec-headers-static.conf#L1-L13)

## 核心组件

### 限流区声明：`00-aurora-ratelimit.conf`

该文件位于 `server/nginx-snippets/` 并以 `00-` 前缀命名，保证在 `*.conf` glob 排序中优先被载入。它只做两件事：声明限流区，并统一超限返回码。

| Zone 名 | 判断键 | 容量 | 速率 | 用途 |
| --- | --- | --- | --- | --- |
| `aurora_page` | `$binary_remote_addr` | 10 MiB | 20 r/s | 页面请求，对应 `aurora.qlm.org.cn` 的 `burst=60 nodelay` |
| `aurora_api` | `$binary_remote_addr` | 10 MiB | 30 r/s | API 与解析/镜像流量 |
| `aurora_dl` | `$binary_remote_addr` | 10 MiB | 5 r/s | `.gz` 与下载直链，配合 burst 20 |
| `aurora_conn` | `$binary_remote_addr` | 10 MiB | 不适用 | `limit_conn` 连接数上限 |

同时该文件声明：

- `limit_req_status 429;`：请求限流过载时返回 **HTTP 429**；
- `limit_conn_status 429;`：连接数超限时返回 **HTTP 429**。

这构成“三站统一 429”的基线约束——所有 location 只要只写 `limit_req zone=...` 而不覆盖状态码，就自动获得这一行为。

**设计要点（来自原文注释）**

- 阈值刻意宽松：国内移动网络大量用户共用出口 IP，太紧会误伤真人，目标是挡无脑脚本而非精确限速；
- 收紧只需改 `rate=` 再 reload；
- 参照历史 154 版本的做法（`qlm_req 15r/s`、`lx_mirror_req 20r/s` 加 `limit_req_status 429`），当前改为更清晰的语义化 zone 名；
- zone 名在 `http` 作用域内必须唯一，重复声明会让 `nginx -t` 直接失败。

**本节来源**
- [00-aurora-ratelimit.conf:1-15](file://server/nginx-snippets/00-aurora-ratelimit.conf#L1-L15)

### 接口站点安全头：`aurora-sec-headers-api.conf`

面向“纯接口/文本站点”，即 `mc.qlm.org.cn` 的 JSON 与反代路由、以及 `api.bbsmc.org.cn`。这些路径不渲染 HTML，CSP 可以严格锁死。

该片段包含以下头部（均以 `always` 生效，确保错误页也携带）：

| 响应头 | 值 | 意图 |
| --- | --- | --- |
| `Content-Security-Policy` | `default-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'` | 禁止一切默认资源加载，不允许嵌套为 frame、不允许 base/form 重定向 |
| `Strict-Transport-Security` | `max-age=31536000` | HSTS，浏览器强制 HTTPS |
| `X-Content-Type-Options` | `nosniff` | 关闭 MIME 嗅探 |
| `X-Frame-Options` | `DENY` | 完全拒绝被其他站点 iframe |
| `Referrer-Policy` | `no-referrer` | 不泄露 referrer |

注意 CSP 中不含 `img-src`、`script-src`、`style-src` 等白名单项；由于 `default-src 'none'`，只有显式声明的项才会放行，而这里未声明任何白名单，等于“零资源”。对于纯 JSON / 文本回源场景，这是正确的最小权限模型。

**本节来源**
- [aurora-sec-headers-api.conf:1-7](file://server/nginx-snippets/aurora-sec-headers-api.conf#L1-L7)

### 跨源资产安全头：`aurora-sec-headers-asset.conf`

该片段面向 `/download/*` 安装包与 `*.gz` 数据库这类**会被其它域名以 JS 或直链获取的资源**。关键点在于：这些 location 保留了 `Access-Control-Allow-Origin *`，因此**必须同时附加 `Cross-Origin-Resource-Policy: cross-origin`**，否则浏览器会因 CORP 阻断而对跨源读取报错。

片段提供的头部：

| 响应头 | 值 | 说明 |
| --- | --- --- | --- |
| `Strict-Transport-Security` | `max-age=31536000` | 同 api/static |
| `X-Content-Type-Options` | `nosniff` | 防类型混淆 |
| `Referrer-Policy` | `no-referrer` | 防盗链 |
| `Cross-Origin-Resource-Policy` | `cross-origin` | 允许跨域访问二进制内容 |

**本节来源**
- [aurora-sec-headers-asset.conf:1-7](file://server/nginx-snippets/aurora-sec-headers-asset.conf#L1-L7)

### 静态站点安全头：`aurora-sec-headers-static.conf`

用于 `aurora.qlm.org.cn` 分发站及其 wiki 页面，是唯一一份需要兼顾 HTML 内联资源的片段。

| 响应头 | 取值 | 原因 |
| --- | --- | --- |
| `Content-Security-Policy` | `default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; media-src 'self' blob:; font-src 'self' data:; connect-src 'self'; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'self'` | index.html 与 wiki 带内联 `<script>/<style>`；wiki 还额外加载 `/wiki/assets/mermaid.min.js`，所以 `script`/`style` 只能放行 `'unsafe-inline'` |
| `Strict-Transport-Security` | `max-age=31536000` | |
| `X-Content-Type-Options` | `nosniff` | |
| `X-Frame-Options` | `SAMEORIGIN` | 仅同源可嵌入（与 API 版的 `DENY` 不同） |
| `Referrer-Policy` | `strict-origin-when-cross-origin` | 站内保留完整 referrer |
| `Permissions-Policy` | `geolocation=(), microphone=(), camera=(), payment=(), usb=()` | 禁用 geolocation / microphone / camera / payment / usb |

**重要：`add_header` 不跨层继承的设计约束**

片段顶部注释明确指出：

- 用法是在 `server{}` 里 include 一次；
- 任何**自己写了 `add_header` 的 `location` 必须再 include 一次**；
- 原因是 Nginx 的 `add_header` **不会跨层继承**：子层一旦声明任何 `add_header`，就会丢弃父层全部头。

这一点在三个站点的实际写法中都得到了严格遵循。见下文调用方分析。

**本节来源**
- [aurora-sec-headers-static.conf:1-13](file://server/nginx-snippets/aurora-sec-headers-static.conf#L1-L13)

## 架构总览

```mermaid
flowchart TD
    Client["客户端浏览器 / 启动器 / 脚本"] --> A["api.bbsmc.org.cn<br/>Kubernetes 后端"]
    Client --> B["mc.qlm.org.cn<br/>moddb + 解析 + 镜像"]
    Client --> C["aurora.qlm.org.cn<br/>分发站 + wiki"]

    subgraph "Nginx http 层级"
        Zone["限流区：<br/>aurora_page / aurora_api / aurora_dl / aurora_conn"]
    end

    subgraph "api.bbsmc.org.cn"
        A1["server include<br/>aurora-sec-headers-api.conf"]
        A2["location /<br/>proxy_pass 127.0.0.1:8080<br/>limit_req aurora_api<br/>limit_conn aurora_conn"]
    end

    subgraph "mc.qlm.org.cn"
        B1["server include<br/>aurora-sec-headers-api.conf"]
        B2["location = /index.html<br/>return 302 /"]
        B3["location ~* \\.gz$<br/>limit_req aurora_dl<br/>include aurora-sec-headers-asset.conf"]
        B4["location /resolve<br/>proxy_pass :8899<br/>include aurora-sec-headers-api.conf"]
        B5["location /modrinth/ + /modrinth-cdn/<br/>proxy_pass Modrinth<br/>include aurora-sec-headers-api.conf"]
        B6["location /search2/<br/>proxy_pass :8899/search<br/>include aurora-sec-headers-api.conf"]
    end

    subgraph "aurora.qlm.org.cn"
        C1["server include<br/>aurora-sec-headers-static.conf"]
        C2["location ~* \\.gz$<br/>limit_req aurora_dl<br/>include aurora-sec-headers-asset.conf"]
        C3["location /download/<br/>limit_req aurora_dl<br/>include aurora-sec-headers-asset.conf"]
        C4["location /<br/>limit_req aurora_page"]
    end

    Zone --> A1
    Zone --> B1
    Zone --> C1
    A1 --> A2
    B1 --> B3
    B1 --> B4
    B1 --> B5
    B1 --> B6
    C1 --> C2
    C1 --> C3
    C1 --> C4
```

**图源**
- [api.bbsmc.org.cn.conf:1-44](file://server/api.bbsmc.org.cn.conf#L1-L44)
- [mc.qlm.org.cn.conf:1-157](file://server/mc.qlm.org.cn.conf#L1-L157)
- [aurora.qlm.org.cn.conf:1-55](file://server/aurora.qlm.org.cn.conf#L1-L55)
- [00-aurora-ratelimit.conf:1-15](file://server/nginx-snippets/00-aurora-ratelimit.conf#L1-L15)

## 组件级分析

### `api.bbsmc.org.cn` —— 音频透传通道

该站点将 `/` 下全部请求经 `proxy_pass http://127.0.0.1:8080` 透传到 Kubernetes 内的 kuwo-relay 容器。

关键行为：

- `server{}` 级别 include [aurora-sec-headers-api.conf](file://server/nginx-snippets/aurora-sec-headers-api.conf)，提供 CSP/HSTS/X-Content-Type-Options/X-Frame-Options/Referrer-Policy；
- `location /` 中只设置 `proxy_pass`、`Host`/`X-Real-IP`/`X-Forwarded-For`、`proxy_read_timeout 300s` 和 `proxy_buffering off`；
- `location /` 使用 `limit_req zone=aurora_api burst=120 nodelay` 与 `limit_conn aurora_conn 40`；
- 注释明确：**本 location 不写 add_header，否则会让上面 server 级的安全头全部失效。** 这是 `add_header` 不继承特性的典型反面示例；
- 音频拖动进度会产生大量 Range 请求，因此限流阈值放宽，且不做缓冲，实现“边下边播不落盘缓冲”。

```mermaid
sequenceDiagram
    participant Browser as "浏览器"
    participant Nginx as "api.bbsmc.org.cn Nginx"
    participant Upstream as "kuwo-relay :8080"
    Browser->>Nginx: GET /decrypt.php?play&time=...
    Nginx->>Nginx: 匹配 aurora_api 限流 zone
    alt 超出 burst
        Nginx-->>Browser: 429 Too Many Requests
    else 允许
        Nginx->>Upstream: proxy_pass + Host/X-Real-IP/X-Forwarded-For
        Upstream-->>Nginx: audio stream (Range, chunked)
        Nginx-->>Browser: 透传流 (proxy_buffering off)
    end
    Note over Nginx,Upstream: 上游自带 CORS 与 Range 处理，Nginx 只做透传
```

**图源**
- [api.bbsmc.org.cn.conf:20-44](file://server/api.bbsmc.org.cn.conf#L20-L44)

**本节来源**
- [api.bbsmc.org.cn.conf:1-44](file://server/api.bbsmc.org.cn.conf#L1-L44)

### `mc.qlm.org.cn` —— moddb 与多路反代

该配置文件最复杂，承载了五类路由。

#### 路由一览

| Location | 限流 zone | 连接上限 | 安全头片段 | 行为 |
| --- | --- | --- | --- | --- |
| `location = /` | `aurora_api` burst=100 | 30 | server 级 api | 返回文案与 `moddb.json.gz` 直链 |
| `location = /index.html` | — | — | — | `return 302 /` |
| `location ~* \.gz$` | `aurora_dl` burst=20 | 10 | [aurora-sec-headers-asset.conf](file://server/nginx-snippets/aurora-sec-headers-asset.conf) | `gzip off`，`Cache-Control public, max-age=3600`，`Access-Control-Allow-Origin *` |
| `location /resolve` | `aurora_api` burst=100 | 30 | [aurora-sec-headers-api.conf](file://server/nginx-snippets/aurora-sec-headers-api.conf) | 转发到 `:8899/resolve`，带 `proxy_cache mcmod_cache` |
| `location /modrinth/` | `aurora_api` burst=100 | 30 | [aurora-sec-headers-api.conf](file://server/nginx-snippets/aurora-sec-headers-api.conf) | 反向代理 `api.modrinth.com`，`modrinth_cache`，10 min |
| `location /modrinth-cdn/` | `aurora_api` burst=120 | 40 | [aurora-sec-headers-api.conf](file://server/nginx-snippets/aurora-sec-headers-api.conf) | 反向代理 `cdn.modrinth.com`，jar 不可变，缓存 24h |
| `location /search2/` | `aurora_api` burst=100 | 30 | [aurora-sec-headers-api.conf](file://server/nginx-snippets/aurora-sec-headers-api.conf) | 转发到 `:8899/search`，`mcmod_cache` |

#### 反代场景下的“吃掉上游头”逻辑

`/resolve`、`/modrinth/`、`/modrinth-cdn/`、`/search2/` 都先列出 `proxy_hide_header` 列表，再 include [aurora-sec-headers-api.conf](file://server/nginx-snippets/aurora-sec-headers-api.conf)。被屏蔽的上游头包括：`Access-Control-Allow-Origin`、`Strict-Transport-Security`、`X-Frame-Options`、`Content-Security-Policy`、`Referrer-Policy`、`X-Content-Type-Options`、`Set-Cookie`。

这样做的原因是：上游若原样返回自己的 CORS/HSTS/XFO/CSP/cookie，会污染当前域名 `mc.qlm.org.cn`。例如 `api.modrinth.com` 的 `HSTS (includeSubDomains; preload)` 或通配 CORS 都不应在本域名生效。

另外，对 `/resolve` 还额外做了 `proxy_hide_header Access-Control-Allow-Origin`，因为上游（含历史缓存条目）可能已经带了该字段，注释写明“一律吃掉”。

#### 为何每个 location 都要重新 include

除 `location = /index.html` 外，所有带业务逻辑的路由都在各自块内再次 include 了对应片段。这正是为了规避“子层声明 `add_header` 后父层头全部丢失”的行为。

| location | 内部写的 add_header | 是否需要重新 include | 是否已 include |
| --- | --- | --- | --- |
| `~* \.gz$` | `Cache-Control`、`Access-Control-Allow-Origin` | 是 | ✅ |
| `/resolve` | `X-Cache-Status $upstream_cache_status` | 是 | ✅ |
| `/modrinth/` | `X-Cache-Status $upstream_cache_status` | 是 | ✅ |
| `/modrinth-cdn/` | `X-Cache-Status $upstream_cache_status` | 是 | ✅ |
| `/search2/` | `X-Cache-Status $upstream_cache_status` | 是 | ✅ |
| `=` `/` | 无 | 否 | 走 server 级 include |

```mermaid
flowchart TD
    Start(["进入 mc.qlm.org.cn server"]) --> HasHeader{"location 是否写了<br/>任何 add_header ?"}
    HasHeader -->|否| Inherit["继承 server 级 include 的全部安全头"]
    HasHeader -->|是| MustInclude["必须在 location 块内<br/>再次 include 对应片段"]
    MustInclude --> Merge["合并后的响应头 =<br/>location 自定义头 + 片段头"]
    Inherit --> Done(["响应返回客户端"])
    Merge --> Done
```

**图源**
- [mc.qlm.org.cn.conf:38-157](file://server/mc.qlm.org.cn.conf#L38-L157)
- [aurora-sec-headers-api.conf:1-7](file://server/nginx-snippets/aurora-sec-headers-api.conf#L1-L7)
- [aurora-sec-headers-asset.conf:1-7](file://server/nginx-snippets/aurora-sec-headers-asset.conf#L1-L7)

**本节来源**
- [mc.qlm.org.cn.conf:1-157](file://server/mc.qlm.org.cn.conf#L1-L157)

### `aurora.qlm.org.cn` —— 分发站与 wiki

该站点采用“页面用 static 头、资源用 asset 头”的分离策略。

| Location | 限流 | 安全头 | 备注 |
| --- | --- | --- | --- |
| `server{}` | — | [aurora-sec-headers-static.conf](file://server/nginx-snippets/aurora-sec-headers-static.conf) | 提供 `default-src 'self'`、`frame-ancestors 'self'`、`Permissions-Policy` |
| `location ~* \.gz$` | `aurora_dl` burst=20 / conn 10 | [aurora-sec-headers-asset.conf](file://server/nginx-snippets/aurora-sec-headers-asset.conf) | `gzip off`、`Cache-Control`、`Access-Control-Allow-Origin *` |
| `location /download/` | `aurora_dl` burst=20 / conn 10 | [aurora-sec-headers-asset.conf](file://server/nginx-snippets/aurora-sec-headers-asset.conf) | 仅 `Access-Control-Allow-Origin *` |
| `location /` | `aurora_page` burst=60 / conn 30 | server 级 static | `try_files $uri $uri/ =404` |

关于 CSP 中的 `'unsafe-inline'`，片段注释给出了充分理由：index.html 与 wiki 页面都带内联 `<script>/<style>`，wiki 还会加载 `/wiki/assets/mermaid.min.js`。若要收紧只能先把内联脚本外置成文件，属于页面重构范畴。

站点注释还指出一个安全收益：**页面本身不再需要 `Access-Control-Allow-Origin`**，因为站内脚本同源；跨源抓取一律由浏览器拦截，反而能挡住别人的页面直接消耗本站带宽。这与 `aurora-sec-headers-asset.conf` 的思路一致——仅在真正需要跨源读取的位置开放。

```mermaid
classDiagram
    class AuroraRatelimit {
        +limit_req_zone aurora_page 20r/s
        +limit_req_zone aurora_api 30r/s
        +limit_req_zone aurora_dl 5r/s
        +limit_conn_zone aurora_conn
        +limit_req_status 429
        +limit_conn_status 429
    }

    class StaticHeaders {
        +default-src self
        +script-src self unsafe-inline
        +style-src self unsafe-inline
        +X-Frame-Options SAMEORIGIN
        +Permissions-Policy(geo,mic,camera,payment,usb)
    }

    class AssetHeaders {
        +HSTS
        +X-Content-Type-Options nosniff
        +Referrer-Policy no-referrer
        +CORP cross-origin
    }

    class ApiHeaders {
        +default-src none
        +frame-ancestors none
        +base-uri none
        +form-action none
        +X-Frame-Options DENY
    }

    class ServerAurora {
        +include StaticHeaders
        +include AssetHeaders for .gz
        +include AssetHeaders for /download/
        +limit_req aurora_dl for downloads
        +limit_req aurora_page for html
    }

    class ServerMc {
        +include ApiHeaders
        +limit_req aurora_api for resolvers
        +limit_req aurora_dl for gz
        +include AssetHeaders for downloads
    }

    AuroraRatelimit --> ServerAurora : "http 级提供 zone"
    AuroraRatelimit --> ServerMc : "http 级提供 zone"
    StaticHeaders --> ServerAurora : "server 级 include"
    AssetHeaders --> ServerAurora : "location 级 include"
    AssetHeaders --> ServerMc : "location 级 include"
    ApiHeaders --> ServerMc : "server 级 include"
    ApiHeaders --> ServerMc : "location 级 include"
```

**图源**
- [00-aurora-ratelimit.conf:1-15](file://server/nginx-snippets/00-aurora-ratelimit.conf#L1-L15)
- [aurora-sec-headers-static.conf:1-13](file://server/nginx-snippets/aurora-sec-headers-static.conf#L1-L13)
- [aurora-sec-headers-asset.conf:1-7](file://server/nginx-snippets/aurora-sec-headers-asset.conf#L1-L7)
- [aurora-sec-headers-api.conf:1-7](file://server/nginx-snippets/aurora-sec-headers-api.conf#L1-L7)
- [aurora.qlm.org.cn.conf:1-55](file://server/aurora.qlm.org.cn.conf#L1-L55)
- [mc.qlm.org.cn.conf:1-157](file://server/mc.qlm.org.cn.conf#L1-L157)

**本节来源**
- [aurora.qlm.org.cn.conf:1-55](file://server/aurora.qlm.org.cn.conf#L1-L55)

## 依赖关系分析

```mermaid
graph LR
    RL["00-aurora-ratelimit.conf"]
    HA["aurora-sec-headers-api.conf"]
    HS["aurora-sec-headers-static.conf"]
    HAUT["aurora-sec-headers-asset.conf"]

    CFG_API["api.bbsmc.org.cn.conf"]
    CFG_MC["mc.qlm.org.cn.conf"]
    CFG_DL["aurora.qlm.org.cn.conf"]

    CFG_API --> HA
    CFG_API --> RL

    CFG_MC --> HA
    CFG_MC --> HAUT
    CFG_MC --> RL

    CFG_DL --> HS
    CFG_DL --> HAUT
    CFG_DL --> RL

    CFG_API -.->|"隐式"| RL
    CFG_MC -.->|"隐式"| RL
    CFG_DL -.->|"隐式"| RL
```

**图源**
- [api.bbsmc.org.cn.conf:1-44](file://server/api.bbsmc.org.cn.conf#L1-L44)
- [mc.qlm.org.cn.conf:1-157](file://server/mc.qlm.org.cn.conf#L1-L157)
- [aurora.qlm.org.cn.conf:1-55](file://server/aurora.qlm.org.cn.conf#L1-L55)
- [00-aurora-ratelimit.conf:1-15](file://server/nginx-snippets/00-aurora-ratelimit.conf#L1-L15)

### 耦合与内聚评估

| 维度 | 观察 |
| --- | --- |
| 耦合 | 四个配置文件之间互不引用，仅共同依赖 `snippets/` 下四份片段 |
| 内聚 | 每个片段职责单一：限流区、API 头、静态头、资产头 |
| 循环 | 不存在循环依赖；`00-aurora-ratelimit.conf` 不被其它片段 include |
| 外部依赖 | 仅依赖 Nginx 内置模块（`limit_req_module`、`limit_conn_module`、`add_header`、`include`、`proxy_*`、`proxy_hide_header`） |

### 潜在风险点

| 风险 | 表现 | 缓解方式 |
| --- | --- | --- |
| `add_header` 不继承 | 新增 location 若写入任意 `add_header`，会静默丢掉父层全部安全头 | 始终在 location 内重新 include 对应片段（已有规范） |
| zone 名冲突 | 多处 `zone=` 同名会导致 `nginx -t` 失败 | 保持 `00-` 前缀唯一性约定 |
| 上游头污染 | 反代站点收到上游 HSTS/XFO/CSP/Cookie | 已对所有相关 `proxy_hide_header` 做列举屏蔽 |
| 漏标 CORP | 跨源读取 `/download/*` 时被浏览器拦截 | 通过 [aurora-sec-headers-asset.conf](file://server/nginx-snippets/aurora-sec-headers-asset.conf) 集中管理 |
| 误杀共 IP 用户 | rate 过小导致移动网络用户被限 | 已在注释中说明阈值设计初衷，并提供“收紧仅需改 `rate=`”的指引 |

**本节来源**
- [00-aurora-ratelimit.conf:1-15](file://server/nginx-snippets/00-aurora-ratelimit.conf#L1-L15)
- [aurora-sec-headers-static.conf:1-13](file://server/nginx-snippets/aurora-sec-headers-static.conf#L1-L13)
- [mc.qlm.org.cn.conf:88-157](file://server/mc.qlm.org.cn.conf#L88-L157)

## 性能考量

1. **burst + nodelay 的组合意义**
   - 三个站点统一使用 `burst=N nodelay`，表示允许瞬时突发但不会排队延迟后续请求，适合“短时洪峰 + 长尾稳定”的网络模型；
   - `aurora_page` 用 burst=60（页面浏览峰值低）、`aurora_dl` 用 burst=20（大文件直链集中拉取）、`aurora_api` 用 burst=100~120（解析/镜像请求）。

2. **连接数隔离**
   - `aurora_conn` 按 `$binary_remote_addr` 分组，API 端给到 40（audio 流需长时间持连接）、download 端给到 10、根路径给到 30；
   - 避免单个 IP 拖满服务端并发，间接保护上游应用。

3. **缓存减少回源**
   - `mc.qlm.org.cn` 上 `/resolve` 与 `/search2/` 缓存 24h、`/modrinth/` 与 `/modrinth-cdn/` 缓存 10min~24h；
   - 下载区 `Cache-Control: public, max-age=3600`，让中间代理与浏览器可复用。

4. **`proxy_buffering off` 的取舍**
   - `api.bbsmc.org.cn` 的音频通道关闭缓冲，牺牲内存/磁盘换取低延迟串流；代价是 Nginx 进程需随流吞吐，需配合合理的 `worker_connections` 与单连接上限。

5. **压缩开销**
   - `.gz` 路由显式 `gzip off`，避免对预压缩包做二次压缩浪费 CPU。

[本节提供通用指导，不直接分析特定代码片段]

## 故障排查指南

| 现象 | 定位方向 | 依据 |
| --- | --- | --- |
| 返回 429 Too Many Requests | 检查对应 location 的 `limit_req zone=` 与 `burst=`，必要时临时调大 burst | [00-aurora-ratelimit.conf](file://server/nginx-snippets/00-aurora-ratelimit.conf)、[mc.qlm.org.cn.conf](file://server/mc.qlm.org.cn.conf) |
| 新加的 location 突然没有安全头 | 该 block 内是否写了 `add_header`？若是，请在同一块 re-include 片段 | [aurora-sec-headers-static.conf](file://server/nginx-snippets/aurora-sec-headers-static.conf)、[api.bbsmc.org.cn.conf](file://server/api.bbsmc.org.cn.conf) |
| 跨源 JS 拉取 `/download/*` 被拦截 | 确认是否 include [aurora-sec-headers-asset.conf](file://server/nginx-snippets/aurora-sec-headers-asset.conf)，且仍保留 `Access-Control-Allow-Origin *` | [aurora-sec-headers-asset.conf](file://server/nginx-snippets/aurora-sec-headers-asset.conf)、[aurora.qlm.org.cn.conf](file://server/aurora.qlm.org.cn.conf) |
| CSP 报 block inline script | 这是预期行为，站点必须继续使用 `'unsafe-inline'`，直到把内联脚本外置 | [aurora-sec-headers-static.conf](file://server/nginx-snippets/aurora-sec-headers-static.conf) |
| 上游 HSTS 生效到当前域名 | 检查 `proxy_hide_header Strict-Transport-Security` 是否存在 | [mc.qlm.org.cn.conf](file://server/mc.qlm.org.cn.conf) |
| `nginx -t` 报 zone 已存在 | 检查是否重复声明同名 zone | [00-aurora-ratelimit.conf](file://server/nginx-snippets/00-aurora-ratelimit.conf) |
| wiki 页面样式/字体丢失 | 核对 CSP 的 `style-src`、`font-src` 与 `img-src data: blob:` 白名单 | [aurora-sec-headers-static.conf](file://server/nginx-snippets/aurora-sec-headers-static.conf) |

### 推荐诊断顺序

```mermaid
flowchart TD
    Problem["异常现象"] --> Q1{"是否返回 429？"}
    Q1 -->|是| Tune["调大对应 zone 的 burst / rate"]
    Q1 -->|否| Q2{"是否缺少安全头？"}
    Q2 -->|是| CheckInclude{"location 是否写了 add_header？"}
    CheckInclude -->|是| ReInclude["在该 location 重新 include 片段"]
    CheckInclude -->|否| VerifyServer["检查 server 级 include 是否正确执行"]
    Q2 -->|否| Q3{"跨源资源被浏览器拦截？"}
    Q3 -->|是| CheckCorp["确认 include aurora-sec-headers-asset.conf"]
    Q3 -->|否| Q4{"CSP 阻断内联脚本？"}
    Q4 -->|是| Refactor["把内联脚本外置为独立文件"]
    Q4 -->|否| InspectProxy["检查 upstream 的 proxy_hide_header 列表"]
```

**图源**
- [00-aurora-ratelimit.conf:1-15](file://server/nginx-snippets/00-aurora-ratelimit.conf#L1-L15)
- [aurora-sec-headers-static.conf:1-13](file://server/nginx-snippets/aurora-sec-headers-static.conf#L1-L13)
- [aurora-sec-headers-asset.conf:1-7](file://server/nginx-snippets/aurora-sec-headers-asset.conf#L1-L7)
- [mc.qlm.org.cn.conf:88-157](file://server/mc.qlm.org.cn.conf#L88-L157)
- [api.bbsmc.org.cn.conf:1-44](file://server/api.bbsmc.org.cn.conf#L1-L44)

**本节来源**
- [00-aurora-ratelimit.conf:1-15](file://server/nginx-snippets/00-aurora-ratelimit.conf#L1-L15)
- [aurora-sec-headers-static.conf:1-13](file://server/nginx-snippets/aurora-sec-headers-static.conf#L1-L13)
- [aurora-sec-headers-asset.conf:1-7](file://server/nginx-snippets/aurora-sec-headers-asset.conf#L1-L7)
- [mc.qlm.org.cn.conf:1-157](file://server/mc.qlm.org.cn.conf#L1-L157)
- [api.bbsmc.org.cn.conf:1-44](file://server/api.bbsmc.org.cn.conf#L1-L44)

## 结论

`server/nginx-snippets/` 四份片段通过“`http` 级 zone 统一 + `server/location` 级安全头切片”的方式，在宝塔 Nginx 环境中为三站建立了一致、可审计的安全与限流基线。三条设计约定值得长期遵守：

1. **限流集中在 `http{}` 块**：`00-aurora-ratelimit.conf` 只提供 zone 与 `limit_req_status/limit_conn_status 429` 的统一策略，`bursts` 与连接上限在各 `location` 按需放大，便于按业务弹性调整；
2. **`add_header` 不继承**：凡是自己写了 `add_header` 的 `location` 都必须重新 include 对应片段，已有三个站点均已严格落地，`api.bbsmc.org.cn` 的注释把这当作“必须记住的反例”；
3. **分场景裁剪 CSP**：纯接口用 `default-src 'none'`，静态页因内联脚本只能用 `'unsafe-inline'`，跨源资源必须带上 `Cross-Origin-Resource-Policy: cross-origin` 才能与 `Access-Control-Allow-Origin *` 协同工作。

修改成本方面，提速、压降、切换返回码、增减安全头都可以做到“只动片段”，无需逐个编辑站点配置，这正是可复用片段设计的核心价值。

[本节总结整体发现，不直接分析特定代码片段]