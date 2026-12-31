# CurseForge API 代理（cf-proxy）

<cite>
**本文档引用的文件**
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
10. [附录：调用示例与脚本配合](#附录调用示例与脚本配合)
11. [结论](#结论)

## 简介

CurseForge API 代理服务是一个独立的轻量级本地 Python HTTP 服务，用于解决 Aurora 启动器访问 CurseForge API 时无法安全注入 `x-api-key` 的问题。Aurora 需要该密钥才能读取私有模组与整合包，但该密钥既不能进入前端代码，也不能直接放入 Nginx 配置；此外，Nginx 无法可靠地转义 `x-api-key` 值中的特殊字符（例如 `$`）。

因此，本服务承担三项职责：

1. 以 AES-256-CBC + PBKDF2 的形式解密密钥，仅将明文保存在进程内存中。
2. 以回环地址监听 HTTP 请求，向原始请求追加 `x-api-key`，并转发到 `https://api.curseforge.com`。
3. 清洗上游响应头、补齐缺失的 JSON 内容类型、暴露通配 CORS，并把上游错误转为结构化响应或 502。

默认监听 `127.0.0.1:8898`，外部流量由 Nginx 通过 `server/mcdles-proxy-locations.conf` 中的 `/curseforge/` 路径反代到此端口。服务使用 systemd 守护运行；开发侧 PowerShell 脚本则通过 Windows DPAPI 完成密钥写入与可用性校验。

本节不分析具体源码行，仅提供概念说明。

## 项目结构

| 文件 | 作用 |
|---|---|
| `server/cf-proxy.py` | 代理服务主程序：常量定义、密钥加载、HTTP 处理器、请求转发与错误处理 |
| `server/mcdles-proxy-locations.conf` | Nginx 反向代理路由片段，将 `/curseforge/` 转发到本地 8898 端口，并统一签发跨域与安全响应头 |
| `server/nginx-snippets/aurora-sec-headers-api.conf` | Nginx API 层通用安全头片段，作为安全配置参考 |
| `server/systemd/cf-proxy.service` | Linux 服务端守护单元，指定以 root 执行且失败重启 |
| `scripts/check-curseforge-key.ps1` | Windows 开发侧校验脚本：从 DPAPI 密文还原密钥并查询 CurseForge API |
| `scripts/save-curseforge-key.ps1` | Windows 开发侧生成脚本：用 DPAPI 加密用户输入的 Key 并保存 |

```mermaid
graph TB
    subgraph "客户端层"
        Browser["浏览器"]
        Launcher["Aurora 启动器"]
    end

    subgraph "Web 入口层"
        Nginx["Nginx<br/>/curseforge/"]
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

脚本顶部定义四个模块级常量，集中声明密钥路径、上游地址与监听方式：

| 名称 | 值 | 含义 |
|---|---|---|
| `ENC_FILE` | `/root/secrets/cf_api_key.enc` | CurseForge API Key 的 AES-256-CBC 密文文件 |
| `PASS_FILE` | `/root/secrets/cf_key.pass` | OpenSSL 解密所需的密码文件 |
| `UPSTREAM` | `https://api.curseforge.com` | 上游 CurseForge API 基础地址 |
| `LISTEN` | `("127.0.0.1", 8898)` | 本地回环监听地址与端口 |

这些常量把环境差异点收敛在脚本头部，便于迁移后只修改一处。

**小节来源**
- [cf-proxy.py:11-15](file://server/cf-proxy.py#L11-L15)

### 密钥加载器

`load_key()` 是安全边界的核心：

1. 以二进制模式读取 `ENC_FILE`。
2. 调用 `openssl enc -aes-256-cbc -pbkdf2 -iter 100000 -d -in <enc> -pass file:<pass>` 解密。
3. 将 `stdout` 解码为 UTF-8 字符串并去除两端空白，赋给模块级常量 `CF_API_KEY`。

使用 PBKDF2 与 `iter 100000` 提升暴力破解成本；明文只停留在 `subprocess.run(...).stdout` 返回的字节对象和随后赋值的字符串变量中，没有任何显式明文落盘写入。

顶层 `try/except Exception` 捕获解密异常后打印 `cf-proxy: failed to load key:` 并退出，从而保证“服务正在运行”等价于“已持有有效 API Key”。

**小节来源**
- [cf-proxy.py:17-30](file://server/cf-proxy.py#L17-L30)

### HTTP 处理器

`Handler` 继承自 `BaseHTTPRequestHandler`，并统一绑定三种方法：

- `protocol_version = "HTTP/1.1"`
- `do_GET`、`do_POST`、`do_HEAD` 全部指向 `_forward()`
- `log_message()` 将日志格式化后输出到标准错误，带前缀

`_forward()` 负责完整的读写链路：解析并读取请求体、构建上游 `Request`、过滤敏感请求头、追加 `x-api-key`、发起网络调用、清理上游响应头并写出。缺少密钥时不会进入该函数，而是更早在进程初始化阶段退出。

**小节来源**
- [cf-proxy.py:31-90](file://server/cf-proxy.py#L31-L90)

## 架构总览

该服务采用经典的单次上游反向代理模型：Nginx 负责域名、TLS、缓存、限流、静态资源和跨域应答，Python 服务只承担一次 HTTP 转发、请求头注入与错误转换。由于监听的是回环地址，任何非本地进程都无法直接访问 8898 端口，这构成了一层网络隔离。

`mcdles-proxy-locations.conf` 的注释指出其内容会被内联到 `mcdles.us.ci.conf` 的 `listen 8080/8443` 块中，而不是默认的 443。`/curseforge/` location 把请求转发给 `http://127.0.0.1:8898/`，并使用 `limit_req zone=qlm_req burst=20 nodelay` 与 `limit_conn qlm_api_conn 8` 限制并发与速率，避免未加限流的裸探测消耗 CurseForge API 配额。同时该 location 先隐藏上游的 `Access-Control-Allow-Origin` 与 `X-Content-Type-Options`，再统一签发自己的通配 CORS 和安全头。

```mermaid
sequenceDiagram
    participant Client as "浏览器或启动器"
    participant Nginx as "Nginx /curseforge/"
    participant Proxy as "cf-proxy 处理器"
    participant OpenSSL as "openssl"
    participant CF as "CurseForge API"

    Client->>Nginx: GET /curseforge/api/mods/...
    Nginx->>Nginx: limit_req 与 limit_conn 判定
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
- [cf-proxy.py:31-90](file://server/cf-proxy.py#L31-L90)
- [mcdles-proxy-locations.conf:36-46](file://server/mcdles-proxy-locations.conf#L36-L46)
- [cf-proxy.service:1-14](file://server/systemd/cf-proxy.service#L1-L14)

## 关键组件详解

### cf-proxy.py：请求转发流程

`_forward()` 的完整行为如下：

1. 从 `self.headers.get("Content-Length")` 取得长度，默认 0；当大于 0 时才读取 body。
2. 用 `urllib.request.Request(UPSTREAM + self.path, data=body, method=self.command)` 构造请求，拼接的是当前请求的完整 `path`。
3. 遍历原始请求头，跳过 `host`、`connection`、`x-api-key`、`accept-encoding`。
4. 追加服务端持有的 `x-api-key` 以及 `Accept: application/json`。
5. 用 `timeout=30` 调用 `urlopen`；捕获 `urllib.error.HTTPError` 后仍继续走正常响应分支，从而透传上游的真实状态码。
6. 对其他异常构造 `{\"error\": ...}` 负载，发送 502、JSON 内容类型、通配 CORS 和该负载。
7. 写出原始响应状态码，屏蔽 `transfer-encoding`、`connection`、`server`、`date`、`content-length`、`content-type`、`keep-alive` 等连接级别或将被代理重新计算的响应头。
8. 若上游没有提供 `Content-Type`，补充 `application/json`。
9. 固定发送 `Content-Length`、`Connection: close` 与 `Access-Control-Allow-Origin: *`。

```mermaid
flowchart TD
    Start(["请求进入 _forward"]) --> ReadLength["读取 Content-Length"]
    ReadLength --> BodyCheck{"length > 0 ?"}
    BodyCheck -->|是| ReadBody["读取请求体"]
    BodyCheck -->|否| BuildReq["构建 urllib Request"]
    ReadBody --> BuildReq
    BuildReq --> LoopHeaders["遍历请求头"]
    LoopHeaders --> SkipCheck{"是否 host/connection/x-api-key/accept-encoding"}
    SkipCheck -->|是| NextHeader["跳过该头"]
    SkipCheck -->|否| AddHeader["追加原始请求头"]
    NextHeader --> MoreHeaders{"还有头?"}
    AddHeader --> MoreHeaders
    MoreHeaders -->|是| LoopHeaders
    MoreHeaders -->|否| AddApiKey["追加 x-api-key 与 Accept"]
    AddApiKey --> SendReq["urlopen 调用上游"]
    SendReq --> HttpErr{"是否为 HTTPError?"}
    HttpErr -->|是| KeepStatus["复用 err 保持真实状态码"]
    HttpErr -->|否| OkResp["得到正常响应"]
    KeepStatus --> ReadPayload["读取 payload"]
    OkResp --> ReadPayload
    ReadPayload --> WriteResponse["写出状态码与响应头"]
    WriteResponse --> CtypeCheck{"是否已看到 content-type?"}
    CtypeCheck -->|否| AddCtype["补充 application/json"]
    CtypeCheck -->|是| FixLength["设置 Content-Length 与 Connection"]
    AddCtype --> FixLength
    FixLength --> Finalize["end_headers 并写出 payload"]
    Finalize --> End(["结束"])
```

**图表来源**
- [cf-proxy.py:31-90](file://server/cf-proxy.py#L31-L90)

**小节来源**
- [cf-proxy.py:31-90](file://server/cf-proxy.py#L31-L90)

### Nginx 路由与限流

`/curseforge/` location 的行为要点：

| 指令 | 取值 | 作用 |
|---|---|---|
| `proxy_pass` | `http://127.0.0.1:8898/` | 把所有 `/curseforge/` 请求转发给本地代理服务，去掉前缀 |
| `proxy_read_timeout` | `30s` | 与 `urlopen(timeout=30)` 保持一致的超时上限 |
| `limit_req zone=qlm_req burst=20 nodelay` | — | 基于 http 级的 `qlm_req` 区做每秒限流 |
| `limit_conn qlm_api_conn 8` | — | 单 IP 最多 8 个并发到 CurseForge 后端 |
| `proxy_hide_header Access-Control-Allow-Origin` | — | 吃掉上游自己携带的通配 CORS |
| `proxy_hide_header X-Content-Type-Options` | — | 让本站统一签发安全头 |
| `add_header Access-Control-Allow-Origin *` | — | 对外暴露通配跨域 |
| `add_header Strict-Transport-Security` | `max-age=31536000` | 强制 HTTPS |
| `add_header X-Content-Type-Options` | `nosniff` | 禁止嗅探 |

`/curseforge/` 花的是我们自己的 CurseForge API Key（`cf-proxy.py` 服务端持有，客户端拿不到），不做限流等于把配额送给扫到域名的任何人。该 location 会自行写 `add_header`，因为 Nginx 的 `add_header` 不跨层继承，所以 server 级 HSTS 在这里无效——安全头必须在块内重发一遍。

```mermaid
flowchart LR
    External["外部流量<br/>/curseforge/..."] --> NLoc["location /curseforge/"]
    NLoc --> LReq["limit_req zone=qlm_req<br/>burst=20 nodelay"]
    LReq --> LCtx["limit_conn qlm_api_conn 8"]
    LCtx --> Hide1["隐藏 Access-Control-Allow-Origin"]
    Hide1 --> Hide2["隐藏 X-Content-Type-Options"]
    Hide2 --> AddHead["添加 CORS / HSTS / nosniff"]
    AddHead --> Upstream["proxy_pass 127.0.0.1:8898"]
    Upstream --> Resp["返回下游"]
```

**图表来源**
- [mcdles-proxy-locations.conf:36-46](file://server/mcdles-proxy-locations.conf#L36-L46)

**小节来源**
- [mcdles-proxy-locations.conf:1-60](file://server/mcdles-proxy-locations.conf#L1-L60)

### systemd 守护配置

`cf-proxy.service` 以 root 身份启动 Python 解释器来执行 `/usr/local/bin/cf-proxy.py`，并在进程退出后始终自动重启，恢复时间间隔为 3 秒。`NoNewPrivileges=yes` 进一步限制进程权限升级能力。单元在 `network-online.target` 之后才启动，确保网络就绪后再尝试解密并连接上游。

| 段落键 | 值 | 含义 |
|---|---|---|
| `ExecStart` | `/usr/bin/python3 /usr/local/bin/cf-proxy.py` | 启动命令 |
| `Restart` | `always` | 任意退出码均自动重启 |
| `RestartSec` | `3` | 两次启动间隔 3 秒 |
| `User` | `root` | 以 root 运行以便读取 `/root/secrets/` |
| `NoNewPrivileges` | `yes` | 禁止新特权提升 |
| `After` / `Wants` | `network-online.target` | 等待网络就绪 |
| `WantedBy` | `multi-user.target` | 多用户目标下被启用 |

**小节来源**
- [cf-proxy.service:1-14](file://server/systemd/cf-proxy.service#L1-L14)

### Windows DPAPI 开发与校验脚本

`save-curseforge-key.ps1` 通过动态注入的类型定义调用 `Crypt32.dll` 的 `CryptProtectData`，把命令行参数 `-Key` 给出的明文字符串先用 `.Trim()` 去空白，再以 UTF-8 编码写入 `%APPDATA%\com.aurora.launcher\curseforge.key`，最后输出密文长度。

`check-curseforge-key.ps1` 同样用 P/Invoke 调用 `CryptUnprotectData`，从同一位置读取密文并还原为 UTF-8 字符串，然后把它放在 `x-api-key` 请求头里调 `https://api.curseforge.com/v1/mods/search?gameId=432&searchFilter=jei&pageSize=1`，根据返回值输出结果数量；失败时输出 `status=error http=<code>` 并以退出码 1 结束，成功输出 `status=ok results=<count>`。若密文文件不存在则输出 `status=missing_key_file` 并立即退出。

| 脚本 | 主要输入 | 主要输出 / 副作用 |
|---|---|---|
| `save-curseforge-key.ps1` | `-Key` 明文参数 | 写出 `%APPDATA%\com.aurora.launcher\curseforge.key` |
| `check-curseforge-key.ps1` | 无（自动读 DPAPI 密文） | 标准输出 `status=...` 与退出码 0/1 |

**小节来源**
- [save-curseforge-key.ps1:1-64](file://scripts/save-curseforge-key.ps1#L1-L64)
- [check-curseforge-key.ps1:1-73](file://scripts/check-curseforge-key.ps1#L1-L73)

## 依赖关系分析

```mermaid
graph TB
    A["cf-proxy.py"] --> B["openssl (系统命令行工具)"]
    A --> C["urllib.request<br/>内置库"]
    A --> D["http.server.BaseHTTPRequestHandler<br/>内置库"]
    E["mcdles-proxy-locations.conf"] --> A
    F["cf-proxy.service"] --> A
    G["save-curseforge-key.ps1"] --> H["Crypt32.dll DPAPI"]
    I["check-curseforge-key.ps1"] --> H
    I --> J["CurseForge API"]
    K["aurora-sec-headers-api.conf"] --> E
```

**图表来源**
- [cf-proxy.py:1-98](file://server/cf-proxy.py#L1-L98)
- [mcdles-proxy-locations.conf:1-60](file://server/mcdles-proxy-locations.conf#L1-L60)
- [cf-proxy.service:1-14](file://server/systemd/cf-proxy.service#L1-L14)
- [check-curseforge-key.ps1:1-73](file://scripts/check-curseforge-key.ps1#L1-L73)
- [save-curseforge-key.ps1:1-64](file://scripts/save-curseforge-key.ps1#L1-L64)
- [aurora-sec-headers-api.conf:1-7](file://server/nginx-snippets/aurora-sec-headers-api.conf#L1-L7)

**小节来源**
- [cf-proxy.py:1-98](file://server/cf-proxy.py#L1-L98)
- [mcdles-proxy-locations.conf:1-60](file://server/mcdles-proxy-locations.conf#L1-L60)
- [cf-proxy.service:1-14](file://server/systemd/cf-proxy.service#L1-L14)
- [check-curseforge-key.ps1:1-73](file://scripts/check-curseforge-key.ps1#L1-L73)
- [save-curseforge-key.ps1:1-64](file://scripts/save-curseforge-key.ps1#L1-L64)

## 性能与健壮性

- **一次性解密**：密钥在进程启动时通过 `subprocess.run` 调用 openssl 解密一次，所有请求共享模块级常量 `CF_API_KEY`，不会为每个请求重复 fork 子进程。
- **单线程无锁**：`BaseHTTPRequestHandler` 是串行处理的，请求体只在进入 `_forward` 时读取一次，不存在并发竞争。
- **连接重用受限于 `Connection: close`**：每次响应后主动关闭 TCP 连接，上游侧可能因频繁建立连接而增加开销；若未来改为长连接需在 Nginx 端同步取消 `Connection: close`。
- **上游错误透传**：`urllib.error.HTTPError` 被当成普通响应继续处理，上游的 4xx/5xx 状态码会原样回给 Nginx，这对诊断“配额耗尽”“签名错误”等场景非常有用；只有网络异常或其他不可预期错误才会退回 502。
- **超时双重保护**：Python 侧 `timeout=30` 与 Nginx `proxy_read_timeout 30s` 互相呼应，避免长持连接拖死进程。
- **防护面**：回环监听 + 根目录下受保护的密文文件 + `NoNewPrivileges=yes` + Nginx 的 `limit_req` / `limit_conn` + 缺失密钥即退出进程，共同构成纵深防御。

[本节为一般性讨论，不引用具体源文件]

## 故障排查指南

### 启动失败：找不到密钥或解密失败

**现象**：systemd 日志出现 `cf-proxy: failed to load key:`，并且进程反复崩溃重启。

**原因与处理**：`load_key()` 会在读取 `/root/secrets/cf_api_key.enc` 失败或 openssl 返回非零退出码时抛出异常。检查以下各项：

| 检查项 | 期望值 |
|---|---|
| `/root/secrets/cf_api_key.enc` 存在且可读 | 属主为 root |
| `/root/secrets/cf_key.pass` 存在 | 包含纯文本口令，不含尾随换行以外的多余空白 |
| `openssl` 可执行 | `which openssl` 能返回路径 |
| 口令对应格式 | 必须是用相同 `aes-256-cbc -pbkdf2 -iter 100000` 生成的密文 |

**小节来源**
- [cf-proxy.py:17-30](file://server/cf-proxy.py#L17-L30)

### 浏览器跨域报错

**现象**：Nginx 返回 200，但浏览器控制台报 `Access-Control-Allow-Origin` 相关错误。

**原因与处理**：`_forward()` 总会发送 `Access-Control-Allow-Origin: *`，而 Nginx `/curseforge/` location 会隐藏上游自身的该响应头并统一签发。如果出现额外来源的头冲突，应优先检查是否在自定义 location 里又添加了新的 `add_header`，避免重复叠加。

**小节来源**
- [cf-proxy.py:31-90](file://server/cf-proxy.py#L31-L90)
- [mcdles-proxy-locations.conf:36-46](file://server/mcdles-proxy-locations.conf#L36-L46)

### 返回 502 并附带 JSON

**现象**：响应体形如 `{"error": "..."}`，状态码 502。

**原因与处理**：这说明进入 Python 侧的 `except Exception` 分支，通常是 socket 层异常（DNS 解析失败、连接被拒、SSL 握手失败等）。查看 systemd 标准错误中的 `cf-proxy:` 日志行可以拿到异常原文。

**小节来源**
- [cf-proxy.py:52-61](file://server/cf-proxy.py#L52-L61)

### Content-Type 缺失或乱码

**现象**：响应体是 JSON 但浏览器按 HTML 渲染，或某些客户端提示 MIME 类型未知。

**原因与处理**：上游可能不返回 `Content-Type`，此时 `_forward()` 会补上 `application/json`；如果上游确实返回了其他类型，也会透传。注意 `content-type` 被从需要屏蔽的列表排除，因此上游提供的 `Content-Type` 会原样透出。

**小节来源**
- [cf-proxy.py:62-90](file://server/cf-proxy.py#L62-L90)

### Windows 校验脚本报 status=missing_key_file

**现象**：执行 `check-curseforge-key.ps1` 后立即输出 `status=missing_key_file` 并退出码 1。

**原因与处理**：`%APPDATA%\com.aurora.launcher\curseforge.key` 不存在。先用 `save-curseforge-key.ps1 -Key "<你的API密钥>"` 生成密文，再重新运行校验脚本。

**小节来源**
- [check-curseforge-key.ps1:52-57](file://scripts/check-curseforge-key.ps1#L52-L57)
- [save-curseforge-key.ps1:50-63](file://scripts/save-curseforge-key.ps1#L50-L63)

### Nginx 限流触发 429

**现象**：短时间内大量请求返回 429。

**原因与处理**：`qlm_req` 区的限额来自同服务器上的 `0.qlm-anticc.conf`，`/curseforge/` location 使用的是 `burst=20 nodelay`。减少上游轮询频率，或调整限流区参数。

**小节来源**
- [mcdles-proxy-locations.conf:1-60](file://server/mcdles-proxy-locations.conf#L1-L60)

## 部署步骤

1. **准备密钥文件**
   - 使用 aes-256-cbc、PBKDF2 迭代 100000 次对原始密钥加密，得到 `/root/secrets/cf_api_key.enc`。
   - 在同一目录放置口令文件 `/root/secrets/cf_key.pass`，由 root 读写。

2. **安装服务脚本**
   - 将 `server/cf-proxy.py` 拷贝至 `/usr/local/bin/cf-proxy.py`。
   - 确保主机上可用 `openssl enc` 子命令。

3. **注册 systemd 单元**
   - 将 `server/systemd/cf-proxy.service` 放到 systemd 服务目录后重新加载。
   - 确认 `ExecStart` 指向正确的 python3 与脚本路径；`User=root` 是为了读取 `/root/secrets/`。

4. **集成 Nginx 路由**
   - 将 `server/mcdles-proxy-locations.conf` 的内联部分粘贴进目标站点的 nginx 配置中（位于 `listen 8080/8443` 所在站点块）。
   - 不要遗漏同文件内的 `qlm_req` / `qlm_conn` / `qlm_api_conn` 限流区声明。

5. **验证端到端链路**
   - 先执行 `check-curseforge-key.ps1` 确认 Windows 侧 DPAPI 可解密并连通上游。
   - 再经 Nginx 路径（例如 `/curseforge/api/mods?...`）验证状态码与 `Access-Control-Allow-Origin` 均符合预期。

[本节为通用部署流程说明，不引用具体源文件]

## 附录：调用示例与脚本配合

### 脚本间的协作关系

```mermaid
flowchart LR
    Dev["开发者"] --> Save["save-curseforge-key.ps1<br/>-Key 明文"]
    Save --> StoreDP["%APPDATA%\\com.aurora.launcher\\curseforge.key<br/>DPAPI 密文"]
    StoreDP --> Check["check-curseforge-key.ps1"]
    Check --> Upstream["CurseForge API"]
    Upstream --> Result["status=ok results=N"]
    Check -->|失败| Err["status=error http=NNN"]
    Prod["生产部署"] --> Enc["openssl enc<br/>aes-256-cbc pbkdf2 iter=100000"]
    Enc --> EncFile["/root/secrets/cf_api_key.enc"]
    Enc --> PassFile["/root/secrets/cf_key.pass"]
    EncFile --> CFProxy["cf-proxy.py 启动时解密进内存"]
    PassFile --> CFProxy
```

**图表来源**
- [save-curseforge-key.ps1:1-64](file://scripts/save-curseforge-key.ps1#L1-L64)
- [check-curseforge-key.ps1:1-73](file://scripts/check-curseforge-key.ps1#L1-L73)
- [cf-proxy.py:11-30](file://server/cf-proxy.py#L11-L30)

### 开发侧常用命令语义

| 目的 | 操作 |
|---|---|
| 生成可用于本机后续验证的密文 | 以命令行参数传入原始 API Key，输出密文落盘路径与长度 |
| 验证当前密文能否解密并换取数据 | 自动从 DPAPI 读出密文，调用搜索接口，输出结果条数 |
| 定位密钥问题 | 区分 `status=missing_key_file`、`status=error http=NNN`、`status=ok` |

**小节来源**
- [save-curseforge-key.ps1:1-64](file://scripts/save-curseforge-key.ps1#L1-L64)
- [check-curseforge-key.ps1:1-73](file://scripts/check-curseforge-key.ps1#L1-L73)

## 结论

CurseForge API 代理服务把“密钥管理”和“网络代理”两个职责严格分离：密钥只在 Python 进程内存中短暂以明文形式存在，磁盘上仅有 PBKDF2 加固后的密文；网络层面则通过 Nginx 的 TLS、限流、同源控制与 Python 侧的回环监听形成双重边界。

它在实现上保持了极小的依赖面——只依赖 Python 标准库、操作系统自带的 openssl 与上游 HTTPS 端点，配合 systemd 即可稳定驻留。部署的关键在于三点：正确生成匹配格式的密文文件、把路由与限流区一并纳入站点配置、以及通过两个 PowerShell 脚本在开发侧闭环验证 DPAPI 链路的可用性。

[本节为总结性陈述，不引用具体源文件]