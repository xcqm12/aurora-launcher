# CurseForge API 代理（cf-proxy）

<cite>
**本文引用的文件**   
- [cf-proxy.py](file://server/cf-proxy.py)
- [mcdles-proxy-locations.conf](file://server/mcdles-proxy-locations.conf)
- [aurora-sec-headers-api.conf](file://server/nginx-snippets/aurora-sec-headers-api.conf)
- [cf-proxy.service](file://server/systemd/cf-proxy.service)
- [check-curseforge-key.ps1](file://scripts/check-curseforge-key.ps1)
- [save-curseforge-key.ps1](file://scripts/save-curseforge-key.ps1)
</cite>

## 目录

1. [简介](#简介)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [关键组件详解](#关键组件详解)
6. [依赖关系分析](#依赖关系分析)
7. [性能与健壮性](#性能与健壮性)
8. [故障排查指南](#故障排查指南)
9. [部署步骤](#部署步骤)
10. [结论](#结论)
11. [附录：调用示例与脚本配合](#附录调用示例与脚本配合)

## 简介

CurseForge API 代理服务是一个本地 Python HTTP 服务，用于解决启动器访问 CurseForge API 时的密钥注入问题。启动器需要 `x-api-key` 才能读取私有 Mod 与整合包，但该 Key 不能放入 nginx 配置文件或前端代码中；同时，Nginx 配置无法正确转义 `x-api-key` 值中的特殊字符（例如 `$`）。

因此，方案是让一个只监听本机回环地址的轻量代理负责持有、注入并透传 API Key。服务端运行在 `127.0.0.1:8898`，外部流量由 Nginx 通过 `/curseforge/` 路径反代到此端口。API Key 以 AES-256-CBC 形式加密保存，解密后的明文只在进程内存中存在，不会落到磁盘的任何文件中。

本服务的职责非常集中：加载加密密钥、转发请求到 CurseForge、注入请求头、清理响应头、处理上游错误，并在缺少有效密钥时拒绝启动。

## 项目结构

CurseForge API 代理服务相关代码分布在 `server/` 与 `scripts/` 两个区域：

- `server/cf-proxy.py`：Python 代理服务主程序，包含密钥加载、HTTP 处理器、请求转发与错误处理。注释中标注它属于 mcdles.us.ci 后端。
- `server/mcdles-proxy-locations.conf`：Nginx 反向代理路由片段，将 `/curseforge/` 指向 `http://127.0.0.1:8898/`，并统一签发通配 CORS 与安全响应头。
- `server/systemd/cf-proxy.service`：Linux systemd 单元文件，负责守护进程生命周期。
- `scripts/check-curseforge-key.ps1`：Windows 开发侧校验脚本，读取系统 DPAPI 保护后的 CurseForge Key，并尝试调用 CurseForge API 验证其可用性。
- `scripts/save-curseforge-key.ps1`：Windows 开发侧生成脚本，将用户输入的 Key 用 DPAPI 加密成二进制文件保存到 `%APPDATA%\com.aurora.launcher\curseforge.key`。

```mermaid
graph TB
    subgraph "客户端层"
        Browser["浏览器"]
        Launcher["Aurora 启动器"]
    end

    subgraph "Web 入口层"
        Nginx["Nginx<br/>mcdles.us.ci.conf<br/>/curseforge/"]
    end

    subgraph "代理服务层"
        CFProxy["cf-proxy.py<br/>127.0.0.1:8898"]
        KeyLoader["load_key()"]
    end

    subgraph "密钥存储层"
        EncKey["cf_api_key.enc"]
        PassFile["cf_key.pass"]
    end

    subgraph "上游服务层"
        CF["CurseForge API<br/>https://api.curseforge.com"]
    end

    Browser --> Nginx
    Launcher --> Nginx
    Nginx --> CFProxy
    CFProxy --> KeyLoader
    KeyLoader --> EncKey
    KeyLoader --> PassFile
    CFProxy --> CF
```

**图表来源**  
- [cf-proxy.py:1-98](file://server/cf-proxy.py#L1-L98)
- [mcdles-proxy-locations.conf:36-46](file://server/mcdles-proxy-locations.conf#L36-L46)
- [cf-proxy.service:1-14](file://server/systemd/cf-proxy.service#L1-L14)

**小节来源**  
- [cf-proxy.py:1-98](file://server/cf-proxy.py#L1-L98)
- [mcdles-proxy-locations.conf:1-60](file://server/mcdles-proxy-locations.conf#L1-L60)
- [cf-proxy.service:1-14](file://server/systemd/cf-proxy.service#L1-L14)
- [check-curseforge-key.ps1:1-73](file://scripts/check-curseforge-key.ps1#L1-L73)
- [save-curseforge-key.ps1:1-64](file://scripts/save-curseforge-key.ps1#L1-L64)

## 核心组件

### 配置常量

脚本顶部定义四个模块级常量：

| 名称 | 值 | 含义 |
|---|---|---|
| `ENC_FILE` | `/root/secrets/cf_api_key.enc` | CurseForge API Key 的 AES-256-CBC 密文文件路径 |
| `PASS_FILE` | `/root/secrets/cf_key.pass` | OpenSSL 解密所需的密码文件路径 |
| `UPSTREAM` | `https://api.curseforge.com` | 上游 CurseForge API 基础地址 |
| `LISTEN` | `("127.0.0.1", 8898)` | 本地回环监听地址与端口 |

这些常量使密钥位置、上游地址和监听方式集中在一个可维护点，便于迁移或环境适配。

**小节来源**  
- [cf-proxy.py:11-15](file://server/cf-proxy.py#L11-L15)

### 密钥加载器

`load_key()` 是安全边界的核心：

1. 以二进制模式读取 `ENC_FILE`。
2. 调用 `openssl enc -aes-256-cbc -pbkdf2 -iter 100000 -d -in <enc> -pass file:<pass>` 执行解密。
3. 将解密结果解码为 UTF-8 字符串并去除两端空白，作为 `CF_API_KEY`。

使用 PBKDF2 与 `iter 100000`，使暴力破解成本显著高于纯文本密码文件。更重要的是，`subprocess.run(...).stdout` 只保留在内存变量中；没有任何 `open(<key_file>, 'w')` 形式的明文落盘写入。

顶层 `try/except Exception` 会捕获任意异常，打印 `cf-proxy: failed to load key:`，随后 `sys.exit(1)` 退出。这保证只要服务在运行，就表示内存中已存在可用 API Key。

**小节来源**  
- [cf-proxy.py:17-30](file://server/cf-proxy.py#L17-L30)

### HTTP 处理器

`Handler` 继承自 `BaseHTTPRequestHandler`，实现三个入口方法：

- `protocol_version = "HTTP/1.1"`
- `do_GET`、`do_POST`、`do_HEAD` 均绑定到 `_forward()`
- `log_message()` 将日志统一输出到标准错误并加上前缀

请求进入 `_forward()` 后，流程如下：

```mermaid
flowchart TD
    Start(["_forward()"]) --> ReadLength["解析 Content-Length 默认 0"]
    ReadLength --> HasBody{"长度大于 0？"}
    HasBody -->|是| ReadBody["从 rfile 读取 body"]
    HasBody -->|否| BuildRequest["构建 urllib Request"]
    ReadBody --> BuildRequest
    BuildRequest --> IterHeaders["遍历原始请求头"]
    IterHeaders --> Filter{"过滤 host / connection / x-api-key / accept-encoding？"}
    Filter -->|是| NextHeader["跳过该头部"]
    Filter -->|否| AddHeader["加入上游请求头"]
    NextHeader --> NextHeader
    AddHeader --> InjectKeys["追加 x-api-key 与 Accept"]
    InjectKeys --> UpstreamCall["urlopen 调用上游 超时 30s"]
    UpstreamCall --> ErrorCheck{"是否 HTTPError？"}
    ErrorCheck -->|是| ForwardErr["向上返回原状态码"]
    ErrorCheck -->|否| NormalResp["读取上游响应体"]
    ForwardErr --> Done(["结束"])
    NormalResp --> CleanHeaders["清理响应头"]
    CleanHeaders --> EnsureType["缺失 content-type 时补充 application/json"]
    EnsureType --> CloseConn["发送 Connection close 与 Access-Control-Allow-Origin"]
    CloseConn --> WritePayload["写出 Content-Length 与 body"]
    WritePayload --> Done
```

**图表来源**  
- [cf-proxy.py:31-90](file://server/cf-proxy.py#L31-L90)

**小节来源**  
- [cf-proxy.py:31-98](file://server/cf-proxy.py#L31-L98)

## 架构总览

该服务属于典型的上游反向代理模型：Nginx 做域名、TLS、缓存、限流、静态资源和跨域应答，Python 服务只承担一次性的 HTTP 转发与请求头注入。由于监听的是回环地址，任何非本地进程都无法直接访问端口 8898，这本身构成了一层网络隔离。

部署上，`mcdles-proxy-locations.conf` 内容内联在 `mcdles.us.ci.conf` 的 `listen 8080/8443` 块中（不是默认的 443），`/curseforge/` location 把请求转发给 `http://127.0.0.1:8898/`，并使用 `qlm_req zone=qlm_req burst=20 nodelay` 与 `limit_conn qlm_api_conn 8` 限制并发与速率，避免无保护的裸探测打满 CurseForge 的 API Key 配额。同时该 location 明确 `proxy_hide_header Access-Control-Allow-Origin; proxy_hide_header X-Content-Type-Options;`，再由自己重新签发一份通配的 CORS 与安全头。

```mermaid
sequenceDiagram
    participant Client as "浏览器或启动器"
    participant Nginx as "Nginx /curseforge/"
    participant Proxy as "cf-proxy 处理器"
    participant OpenSSL as "openssl"
    participant CF as "CurseForge API"

    Client->>Nginx: GET /curseforge/api/mods/...
    Nginx->>Nginx: limit_req qlm_req burst=20<br/>limit_conn qlm_api_conn 8
    Nginx->>Proxy: 转发到 127.0.0.1:8898
    Proxy->>OpenSSL: 解密 cf_api_key.enc
    OpenSSL-->>Proxy: CF_API_KEY 内存明文
    Proxy->>Proxy: 保留请求头并追加 x-api-key
    Proxy->>CF: 带 x-api-key 的请求
    CF-->>Proxy: HTTP 200 或 4xx/5xx
    Proxy->>Proxy: 清理响应头并写出 JSON
    Proxy-->>Nginx: 返回响应
    Nginx->>Nginx: 隐藏上游 Access-Control-Allow-Origin<br/>重发自己的通配 CORS
    Nginx-->>Client: 浏览器可见的跨域响应
```

**图表来源**  
- [cf-proxy.py:1-98](file://server/cf-proxy.py#L1-L98)
- [mcdles-proxy-locations.conf:36-46](file://server/mcdles-proxy-locations.conf#L36-L46)
- [cf-proxy.service:1-14](file://server/systemd/cf-proxy.service#L1-L14)

## 关键组件详解

### 密钥与安全机制

#### Linux 服务器侧

Linux 部署采用双文件分离策略：

| 文件 | 内容类型 | 风险说明 |
|---|---|---|
| `cf_api_key.enc` | AES-256-CBC 密文 | 即使被读取，也需要密码才能还原密钥 |
| `cf_key.pass` | 解密口令 | 体积很小，但单独泄露也无法直接使用密文 |

启动阶段存在显式失败短路：

- 若 `ENC_FILE` 不存在、密码文件不存在，或 `openssl` 解密抛异常，则打印错误到标准错误并以 `sys.exit(1)` 退出。
- 这保证了：只要服务在运行，就表示内存中已存在可用 API Key。

需要注意一个实际限制：`ENC_FILE` 与 `PASS_FILE` 当前都是硬编码的绝对路径 `/root/...`，因此该脚本主要面向 root 用户的 Linux 服务端环境，而非普通开发者机器。

**小节来源**  
- [cf-proxy.py:11-30](file://server/cf-proxy.py#L11-L30)

#### Windows 开发侧

Windows 侧未使用 OpenSSL，而是改用操作系统 DPAPI：

- `save-curseforge-key.ps1` 接收强制参数 `$Key`，用 C++/CLI 内联代码调用 `CryptProtectData`，把 UTF-8 编码的明文转换为字节数组，再写入 `%APPDATA%\com.aurora.launcher\curseforge.key`。
- `check-curseforge-key.ps1` 先用同样机制调用 `CryptUnprotectData` 还原明文，随后以真实 Key 向 CurseForge 发起搜索请求。

这种设计把“开发者的登录会话”当作信任根：只有当前能解密 DPAPI 的用户账户才可以获取 Key。

```mermaid
flowchart LR
    UserInput["用户输入 CurseForge Key"] --> Protect["CryptProtectData"]
    Protect --> SaveEnc["写入 curseforge.key 密文"]
    CheckRun["check-curseforge-key.ps1"] --> Unprotect["CryptUnprotectData"]
    Unprotect --> CallAPI["调用 CurseForge 搜索接口"]
    CallAPI --> Report["输出 status=ok 或 status=error"]
```

**图表来源**  
- [save-curseforge-key.ps1:1-64](file://scripts/save-curseforge-key.ps1#L1-L64)
- [check-curseforge-key.ps1:1-73](file://scripts/check-curseforge-key.ps1#L1-L73)

**小节来源**  
- [save-curseforge-key.ps1:1-64](file://scripts/save-curseforge-key.ps1#L1-L64)
- [check-curseforge-key.ps1:1-73](file://scripts/check-curseforge-key.ps1#L1-L73)

### 请求转发逻辑

`_forward()` 的关键行为如下：

| 环节 | 行为 |
|---|---|
| 读取请求体 | 使用 `Content-Length`，缺失时按 0 处理 |
| 构造上游 URL | `UPSTREAM + self.path`，因此 `/api/mods/search` 会被转发到 `https://api.curseforge.com/api/mods/search` |
| 过滤请求头 | 丢弃 `host`、`connection`、`x-api-key`、`accept-encoding` |
| 注入请求头 | 始终追加 `x-api-key: <CF_API_KEY>` 与 `Accept: application/json` |
| 上游超时 | `timeout=30` |
| 错误分流 | `urllib.error.HTTPError` 保持原对象，其他异常转为 502 JSON |

这里有一个重要细节：`x-api-key` 虽然会先被忽略，但之后又无条件追加 `req.add_header("x-api-key", CF_API_KEY)`，从而确保上游收到的一定是本机注入的真实 Key。

**小节来源**  
- [cf-proxy.py:32-70](file://server/cf-proxy.py#L32-L70)

### 错误处理与跨域

错误处理分为两条路径：

1. **上游 HTTP 错误**：捕获 `urllib.request.HTTPError`，但不改写状态码，继续以该对象的 status 返回给调用方。
2. **网络或其他异常**：抛出任意异常时，返回 `502 Bad Gateway`，body 为 `{"error": "<异常信息>"}`，并设置 `Content-Type: application/json` 与 `Access-Control-Allow-Origin: *`。

这使得浏览器可以直接调试代理：当 Nginx 配置、DNS、防火墙或服务未运行时，浏览器仍能收到明确的 502 JSON 而不是空白页面。

**小节来源**  
- [cf-proxy.py:54-90](file://server/cf-proxy.py#L54-L90)

### 响应头清理

响应头处理规则如下：

- 丢弃 `transfer-encoding`、`connection`、`server`、`date`、`content-length`、`content-type`、`keep-alive`。
- 若上游没有提供 `content-type`，则补充 `application/json`。
- 始终补充 `Content-Length`。
- 始终发送 `Connection: close`。
- 始终发送 `Access-Control-Allow-Origin: *`。

删除 `content-length` 后再重新计算，可以避免上游返回的分块传输、压缩响应或缓冲内容与代理自身长度不一致导致的截断。删除 `Connection`、`Keep-Alive` 与 `Transfer-Encoding`，能够避免底层 `urllib` 与 HTTP/1.1 连接语义冲突。

**小节来源**  
- [cf-proxy.py:64-90](file://server/cf-proxy.py#L64-L90)

### Nginx 与代理的 CORS 协作关系

`cf-proxy.py` 并不感知 `mcdles-proxy-locations.conf` 里的转发行为，二者通过 HTTP 报文约定耦合：

- `cf-proxy.py` 在成功响应与异常响应分支中都发送 `Access-Control-Allow-Origin: *`。
- `mcdles-proxy-locations.conf` 的 `/curseforge/` location 先用 `proxy_hide_header Access-Control-Allow-Origin;` 把 upstream 发来的那份 CORS 吃掉，再用 `add_header Access-Control-Allow-Origin *;` 重新发出。
- 同一 location 还隐藏了上游的 `X-Content-Type-Options`，并补发 `Strict-Transport-Security` 与 `X-Content-Type-Options` 等安全头。

这样做的意图是：CurseForge API Key 由 Python 进程持有，Nginx 不接触明文；而浏览器最终看到的跨域允许头来自 Nginx，因为 Nginx 是出站响应的真实签发者。

需要注意的是，由于 `nginx add_header` 的行为特性，每个 location 必须自己写一遍 `add_header`，server 级的 `HSTS` 不会自动继承。此外，如果 `always` 标志丢失或被写在 include 片段之外，CORS 与 HSTS 在某些响应分支下可能静默消失。

**小节来源**  
- [cf-proxy.py:64-90](file://server/cf-proxy.py#L64-L90)
- [mcdles-proxy-locations.conf:36-46](file://server/mcdles-proxy-locations.conf#L36-L46)
- [aurora-sec-headers-api.conf:1-7](file://server/nginx-snippets/aurora-sec-headers-api.conf#L1-L7)

### 多语言与并发兼容性

`from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer` 使用 `http.server` 包。在主进程入口处使用 `ThreadingHTTPServer(LISTEN, Handler).serve_forever()`，每个请求由独立线程处理，适合高并发扫描 Mod、查询 Pack、同步数据库等场景。

脚本注释声明 Python2/3 双兼容目标，但在当前写法中使用：

- 三目表达式与隐式 Unicode 处理
- `print(...)` 函数语法
- `bytes.decode()` 调用
- `with open(...) as f` 上下文管理器

这些都是 Python 3 风格。若要在 Python 2 上运行，仍需额外处理字节解码差异，不建议在生产环境中依赖这一兼容性。

**小节来源**  
- [cf-proxy.py:8-15](file://server/cf-proxy.py#L8-L15)
- [cf-proxy.py:96-98](file://server/cf-proxy.py#L96-L98)

## 依赖关系分析

### 运行时依赖

| 依赖 | 用途 |
|---|---|
| Python 标准库 `http.server` | 提供 `BaseHTTPRequestHandler` 与 `ThreadingHTTPServer` |
| Python 标准库 `urllib.request` | 发起上游 HTTP 请求 |
| Python 标准库 `subprocess` | 调用系统 `openssl` 执行解密 |
| Python 标准库 `os`、`sys`、`json` | 路径、进程退出与 JSON 序列化 |
| `openssl` 命令 | AES-256-CBC + PBKDF2 解密 |
| systemd | Linux 下重启、限权与开机自启 |

```mermaid
graph LR
    Main["cf-proxy.py"] --> HttpServer["BaseHTTPRequestHandler"]
    Main --> ThreadingServer["ThreadingHTTPServer"]
    Main --> Urllib["urllib.request"]
    Main --> Subprocess["subprocess"]
    Subprocess --> OpenSSL["openssl"]
    Service["systemd cf-proxy.service"] --> Main
    NginxConf["mcdles-proxy-locations.conf"] --> Location["location /curseforge/"]
    Location --> ProxyPort["127.0.0.1:8898"]
```

**图表来源**  
- [cf-proxy.py:1-15](file://server/cf-proxy.py#L1-L15)
- [cf-proxy.py:31-98](file://server/cf-proxy.py#L31-L98)
- [mcdles-proxy-locations.conf:36-46](file://server/mcdles-proxy-locations.conf#L36-L46)
- [cf-proxy.service:1-14](file://server/systemd/cf-proxy.service#L1-L14)

### 组件耦合

| 组件 | 耦合方向 | 风险 |
|---|---|---|
| `cf-proxy.py` | 依赖 `ENC_FILE` 与 `PASS_FILE` 路径 | 路径变更会导致启动失败 |
| `cf-proxy.py` | 依赖系统 `openssl` | 无 openssl 的环境中无法解密 |
| `cf-proxy.py` | 直接拼装 `UPSTREAM + self.path` | 上游 URI 应保持稳定，不应随意更改 |
| `cf-proxy.py` | 向响应中添加 `Access-Control-Allow-Origin: *` | 若被 Nginx 隐藏，浏览器仍会跨域失败 |
| `mcdles-proxy-locations.conf` | 固定转发到 `127.0.0.1:8898` | 监听端口或协议变更需要同步修改 |
| `check-curseforge-key.ps1` | 依赖 DPAPI 与网络可达 | 离线或受限账户无法校验 |
| `save-curseforge-key.ps1` | 依赖 DPAPI | 仅能在创建 Key 的 Windows 用户上下文恢复 |

**小节来源**  
- [cf-proxy.py:11-30](file://server/cf-proxy.py#L11-L30)
- [cf-proxy.py:64-90](file://server/cf-proxy.py#L64-L90)
- [mcdles-proxy-locations.conf:36-46](file://server/mcdles-proxy-locations.conf#L36-L46)
- [check-curseforge-key.ps1:50-73](file://scripts/check-curseforge-key.ps1#L50-L73)
- [save-curseforge-key.ps1:48-64](file://scripts/save-curseforge-key.ps1#L48-L64)

## 性能与健壮性

### 性能特征

- 每次请求创建独立 `urllib.request.Request`，开销较低。
- `ThreadingHTTPServer` 使用线程池，可同时处理多个 Mod 搜索或打包请求。
- 上游请求超时固定为 30 秒，防止单个卡死请求占满线程。
- 代理不做缓存、不做 Gzip 解压，仅完成最小转发，因此 CPU 占用通常很低。
- Nginx 侧的 `qlm_req zone=qlm_req burst=20 nodelay` 与 `limit_conn qlm_api_conn 8` 会把突发流量削峰，避免所有请求都打到 Python 进程与 CurseForge。

### 健壮性风险与建议

| 现象 | 原因 | 建议 |
|---|---|---|
| 上游 401/403 被当作正常响应 | HTTPError 未改写状态，实际仍是 4xx | 业务层应根据状态码拦截，不要误认为成功 |
| `Content-Length` 缺失 | 客户端未按 HTTP/1.1 发送 | 代理默认 0，导致 body 为空，后续解析可能失败 |
| 上游返回大量数据 | 响应体先完整读取到 `resp.read()` | 大文件下载应改用分块流式写入，减少内存峰值 |
| 所有请求 `Connection: close` | 关闭长连接，降低连接复用能力 | 若吞吐压力大，可结合 upstream keepalive 评估优化 |
| `Timeout=30` 对上游慢接口偏短 | 某些打包或索引接口耗时较长 | 可按端点拆分超时或用网关层调整 |
| `Access-Control-Allow-Origin` 被上游 Nginx 隐藏 | `/curseforge/` 使用了 `proxy_hide_header Access-Control-Allow-Origin` | 以公网 URL 抓包确认最终报文来自 Nginx 还是 cf-proxy |
| HTTPS 安全头缺失 | `add_header always` 标志丢失或被 include 切分 | 把 `always` 放在 `location` 块内，且不被 `if` 阻断 |
| 配额耗尽 429 | 未命中 Nginx 限流或上游阈值 | 检查 `qlm_req`/`qlm_api_conn` 是否生效，核对上游日志 |

## 故障排查指南

### 常见故障清单

#### 1. 服务启动后立即退出

症状：systemd 频繁重启，日志出现密钥加载失败。

原因通常是：

- `cf_api_key.enc` 不存在
- `cf_key.pass` 不存在
- 当前用户没有读取 `/root/secrets/` 的权限
- `openssl` 不在 PATH 中
- 密码或密文不匹配，PBKDF2 解密失败

排查步骤：

1. 确认两个文件确实存在于 `/root/secrets/`。
2. 确认运行用户有权读取它们；systemd 中使用了 `User=root`，因此一般应以 root 身份管理。
3. 手动模拟解密命令，观察 stderr 是否报错。
4. 检查 `cf_key.pass` 末尾是否含多余换行或空格。

**小节来源**  
- [cf-proxy.py:17-30](file://server/cf-proxy.py#L17-L30)
- [cf-proxy.service:8-12](file://server/systemd/cf-proxy.service#L8-L12)

#### 2. 上游返回 4xx 被误判

CurseForge 返回 401、403、404、429 时，代理并不会返回 502，而是原样转发状态码。因此：

- 如果浏览器看到 401，说明上游收到了请求，但 Key 无效、IP 受限或额度用尽。
- 如果看到的是 502，则是 DNS、网络、防火墙、代理崩溃或 `urllib` 遇到非 HTTPError 异常。

**小节来源**  
- [cf-proxy.py:54-63](file://server/cf-proxy.py#L54-L63)

#### 3. Content-Length 缺失导致 body 读空

当客户端未发送 `Content-Length` 时，代理按 0 读取 body。这对纯 GET 请求无害，但对需要携带表单或 JSON 的 POST 请求，会导致上游收到空体。

修复思路：

- 前端或 CLI 明确传入 `Content-Length`。
- 上游接口优先使用查询参数。
- 如需更健壮的代理，可在请求体为空且预期有请求体时返回明确 400 或 411，而不是静默转发空体。

**小节来源**  
- [cf-proxy.py:33-36](file://server/cf-proxy.py#L33-L36)

#### 4. 跨域失败：Access-Control-Allow-Origin 被删

浏览器控制台出现 `Access-Control-Allow-Origin` 相关错误时，优先检查：

- `/curseforge/` 的 Nginx location 是否仍在执行 `proxy_hide_header Access-Control-Allow-Origin;`，随后才 `add_header Access-Control-Allow-Origin *;`。
- `proxy_hide_header` 与 `add_header` 是否都被写在同一个 `location /curseforge/ { ... }` 块内；跨块的 include 片段可能导致 `add_header` 被 if 条件阻断。
- 最终的 `always` 标志是否在 include 片段之外丢失——Nginx 在 `include` 处展开文本后，外层花括号的控制范围决定其行为。
- 上游是否返回了 `Content-Type`，导致 `seen_ctype` 路径分支未被触发。
- 直接 curl `127.0.0.1:8898` 时能否拿到 `Access-Control-Allow-Origin`，以区分 Nginx 还是 cf-proxy。

**小节来源**  
- [cf-proxy.py:64-90](file://server/cf-proxy.py#L64-L90)
- [mcdles-proxy-locations.conf:36-46](file://server/mcdles-proxy-locations.conf#L36-L46)

#### 5. Nginx 转发路径不对

如果 `/curseforge/` 未被反代到 8898，浏览器可能收到 Nginx 默认 404 或上游 HTML 错误页。排查重点：

- `mcdles-proxy-locations.conf` 中是否存在 `location /curseforge/ { proxy_pass http://127.0.0.1:8898/; }`。
- 该文件内容是否已内联进当前使用的 `mcdles.us.ci.conf`。
- 注意本文件注释指出其监听的是 8080/8443，而不是标准的 443。
- 外部流量由 Nginx 转发，但由于 cf-proxy 只监听回环地址，任何人都无法绕过 Nginx 直接持 Key 访问 8898。

**小节来源**  
- [mcdles-proxy-locations.conf:1-60](file://server/mcdles-proxy-locations.conf#L1-L60)
- [cf-proxy.py:11-15](file://server/cf-proxy.py#L11-L15)

#### 6. 限流或配额被打满

`/curseforge/` 使用 `qlm_req zone=qlm_req burst=20 nodelay` 与 `limit_conn qlm_api_conn 8`。若发现批量请求全部 429：

- 检查 `qlm_req`、`qlm_conn`、`qlm_api_conn` 是否在 http 级声明；本文件注释说明了它们在 `0.qlm-anticc.conf` 中声明。
- 核对下游是否有独立的 rate-limit 配置覆盖了本处。
- 检查是否有人绕过 `/curseforge/` 直连 CurseForge，消耗了同一份 Key 配额。

**小节来源**  
- [mcdles-proxy-locations.conf:1-60](file://server/mcdles-proxy-locations.conf#L1-L60)

#### 7. 浏览器报 CORS 但 cf-proxy 正常返回 JSON

这是最典型的“Nginx 吞掉了上游 CORS”的场景。判断顺序：

1. `curl --head http://127.0.0.1:8898/api/mods/search?...` 能看到 `Access-Control-Allow-Origin: *`，说明代理本身正常。
2. `curl -i https://mcdles.us.ci/curseforge/api/mods/search?...` 看不到该头，说明 Nginx 的 `proxy_hide_header Access-Control-Allow-Origin` 已生效，且后续 `add_header` 没有被 if 阻断或遗漏 `always`。
3. 修复方式是确认 `/curseforge/` location 块内同时保留 `proxy_hide_header Access-Control-Allow-Origin;` 与 `add_header Access-Control-Allow-Origin *;`，并把 `always` 紧贴在 `add_header` 后面。

**小节来源**  
- [cf-proxy.py:64-90](file://server/cf-proxy.py#L64-L90)
- [mcdles-proxy-locations.conf:36-46](file://server/mcdles-proxy-locations.conf#L36-L46)

## 部署步骤

### Linux 服务端部署

1. 将 `cf-proxy.py` 安装到可执行位置，例如 `/usr/local/bin/cf-proxy.py`。
2. 准备 `/root/secrets/cf_api_key.enc` 与 `/root/secrets/cf_key.pass`。
3. 部署 `cf-proxy.service`。
4. 使用 `systemctl enable --now cf-proxy.service` 开机自启并启动。
5. 把 `mcdles-proxy-locations.conf` 的内容内联到 `mcdles.us.ci.conf` 的对应 server 块。
6. 确认该 block 监听 8080/8443，并用 reload 重新载入 Nginx。

`cf-proxy.service` 的关键配置包括：

| 字段 | 值 | 作用 |
|---|---|---|
| `ExecStart` | `/usr/bin/python3 /usr/local/bin/cf-proxy.py` | Python3 解释器与脚本路径 |
| `Restart` | `always` | 崩溃后自动重启 |
| `RestartSec` | `3` | 重启间隔 |
| `User` | `root` | 需要读取 `/root/secrets/` |
| `NoNewPrivileges` | `yes` | 禁止进程提权 |

**小节来源**  
- [cf-proxy.service:1-14](file://server/systemd/cf-proxy.service#L1-L14)
- [mcdles-proxy-locations.conf:1-60](file://server/mcdles-proxy-locations.conf#L1-L60)

### Windows 开发侧准备

开发者无需运行 Python 代理服务，但仍需准备可调用 CurseForge API 的密钥。推荐流程：

1. 打开管理员 PowerShell。
2. 执行 `save-curseforge-key.ps1 -Key '<你的 CurseForge API Key>'`。
3. 脚本将 DPAPI 密文写入 `%APPDATA%\com.aurora.launcher\curseforge.key`。
4. 执行 `check-curseforge-key.ps1` 校验 Key 是否可用。

校验脚本输出格式为：

| 输出 | 含义 |
|---|---|
| `status=missing_key_file` | `%APPDATA%\com.aurora.launcher\curseforge.key` 不存在 |
| `status=ok results=<数量>` | Key 可用，搜索结果条数 ≥ 0 |
| `status=error http=<状态码>` | 请求失败，附带上游 HTTP 状态码 |

注意：校验脚本固定调用 `/v1/mods/search?gameId=432&searchFilter=jei&pageSize=1`，这是一个轻度请求，适合快速验证 Key 有效性。

**小节来源**  
- [save-curseforge-key.ps1:1-64](file://scripts/save-curseforge-key.ps1#L1-L64)
- [check-curseforge-key.ps1:1-73](file://scripts/check-curseforge-key.ps1#L1-L73)

## 结论

CurseForge API 代理服务以极小的职责边界完成了三件事：保密地持有 Key、把 Key 注入上游请求、把干净稳定的响应返回给浏览器或启动器。它把密钥放在进程内存里，避免落入 nginx conf 与前端；通过 OpenSSL PBKDF2 增加离线破解成本；通过严格的请求头与响应头清洗，让跨站调用更可预测。

生产部署中，Nginx 扮演了第二个安全面：`mcdles-proxy-locations.conf` 不仅承担转发，还统一签发 CORS、HSTS 与 `X-Content-Type-Options`，并通过 `proxy_hide_header Access-Control-Allow-Origin` 吃掉上游的那份，避免上游 Key 所在的服务对外暴露自身的跨域策略；同时通过 `qlm_req burst=20 nodelay` 与 `qlm_api_conn 8` 限制流量，防止裸探测打满 CurseForge 配额。

它的缺点也值得记录：`Content-Length` 缺失时被静默降级、上游 4xx 原样透出但容易和业务期望不符、默认关闭 HTTP 长连接、以及 Python 注释中的 Python2 兼容在当前实现上并不成立。此外，CORS 的最终归属依赖于 Nginx location 块内的 `proxy_hide_header`/`add_header` 配对，任何 include 切分或 `always` 丢失都可能让跨域失效。生产使用中建议配合 Nginx 监控日志、systemd 健康检查、上游状态码告警，以及针对大响应体的分块读写改造。

## 附录：调用示例与脚本配合

### curl 通过代理调用 CurseForge

代理监听 `127.0.0.1:8898`，因此可通过本地循环回环地址访问：

```bash
curl --location --request GET \
  "http://127.0.0.1:8898/api/mods/search?gameId=432&searchFilter=jei&pageSize=1" \
  --header "Accept: application/json" \
  --header "x-api-key: test-token-does-not-matter-here"
```

由于代理会自动补发 `Accept: application/json` 并注入真实的 `x-api-key`，上述 `x-api-key` 会在 `_forward()` 中被跳过，不会污染上游；最终到达 `https://api.curseforge.com/api/mods/search?...` 的请求一定携带本机持有的 Key。

若要从 Nginx 公网路径观察最终响应头（包含 Nginx 签发的 CORS），可以：

```bash
curl -i "https://mcdles.us.ci/curseforge/api/mods/search?gameId=432&searchFilter=jei&pageSize=1"
```

对比两者可以发现：`127.0.0.1:8898` 直接返回的 `Access-Control-Allow-Origin: *` 来自 cf-proxy；公网 URL 返回的同名头来自 Nginx 的 `/curseforge/` location，而上游的那份已被 `proxy_hide_header` 吃掉。

### 对比：不带代理直接调用 CurseForge

直接调用需要在请求中携带 Key，否则 CurseForge 返回 401 或未授权响应。这种方式要求客户端或中间件持有明文 API Key，因此不适合把 Key 交给 nginx 或前端。

### 对比：带上代理的效果

| 调用方式 | Key 所在 | 浏览器是否可直接调用 | 安全性 |
|---|---|---|---|
| 前端直连 CurseForge | 前端源码 | 是 | 差，Key 会被公开 |
| nginx 注入 Key | nginx conf | 取决于配置 | 中等，nginx 难以处理含 `$` 等特殊值的 Key |
| cf-proxy | Python 进程内存 | 是 | 较好，Key 不落盘，仅本机可达 |
| 本地 shell 调 Python 代理 | 系统服务持有 | 测试场景 | 便于排查而不暴露公网 |

### 与 check-curseforge-key.ps1 的配合用法

PowerShell 校验顺序应为：

1. 先运行 `save-curseforge-key.ps1` 写入 DPAPI 保护后的 Key。
2. 再运行 `check-curseforge-key.ps1` 验证能否从当前 Windows 用户上下文解密。
3. 校验脚本成功时，可作为启动器上线前的预检步骤。
4. 若失败，根据输出中的 `missing_key_file` 或 `error http` 决定是重新生成 Key，还是检查网络和账号配额。

```mermaid
sequenceDiagram
    participant Dev as "开发者"
    participant Save as "save-curseforge-key.ps1"
    participant Check as "check-curseforge-key.ps1"
    participant DPAPI as "Windows DPAPI"
    participant CF as "CurseForge API"

    Dev->>Save: 传入 CursecForge Key
    Save->>DPAPI: CryptProtectData
    DPAPI-->>Save: 加密字节
    Save-->>Dev: 密文写入 curseforge.key
    Dev->>Check: 开始校验
    Check->>DPAPI: CryptUnprotectData
    DPAPI-->>Check: 明文 Key
    Check->>CF: 搜索接口
    CF-->>Check: 结果或状态码
    Check-->>Dev: status=ok 或 status=error
```

**图表来源**  
- [save-curseforge-key.ps1:1-64](file://scripts/save-curseforge-key.ps1#L1-L64)
- [check-curseforge-key.ps1:1-73](file://scripts/check-curseforge-key.ps1#L1-L73)

### 故障排查的 curl 组合技

| 目的 | 命令要点 |
|---|---|
| 查看代理是否正常 | GET 一个简单 search 接口，观察是否得到 JSON |
| 区分 4xx 与 502 | 401/403 表示上游拒绝；502 表示代理或其下游不可达 |
| 查看响应头 | 使用 `-i` 或 `--head` 确认 `Access-Control-Allow-Origin` 是否存在 |
| 定位 Nginx 还是代理 | 分别请求 nginx 公网路径和 `127.0.0.1:8898` 本地路径，比较返回值差异 |
| 确认配额是否被保护 | 观察 Nginx 是否因超限返回 429，而不是让请求继续打到上游 |

**小节来源**  
- [cf-proxy.py:32-90](file://server/cf-proxy.py#L32-L90)
- [mcdles-proxy-locations.conf:36-46](file://server/mcdles-proxy-locations.conf#L36-L46)
- [check-curseforge-key.ps1:50-73](file://scripts/check-curseforge-key.ps1#L50-L73)