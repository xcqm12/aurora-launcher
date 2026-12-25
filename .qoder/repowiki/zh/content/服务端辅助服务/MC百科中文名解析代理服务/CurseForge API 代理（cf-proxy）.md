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
10. [结论](#conclusion)
11. [附录：调用示例与脚本配合](#附录调用示例与脚本配合)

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
- [cf-proxy.py:11-15](file://server/cf-proxy.py#L1-L15)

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
6. 对其他异常构造 `{"error": ...}` 负载，发送 502、JSON 内容类型、通配 CORS 和该负载。
7. 写出原始响应状态码，屏蔽 `transfer-encoding`、`connection`、`server`、`date`、`content-length`、`content-type`、`keep-alive` 等连接级别或将被代理重新计算的响应头。
8. 若上游没有提供 `Content-Type`，补充 `application/json`。
9. 固定发送 `Content-Length`、`Connection: close` 与 `Access-Control-Allow-Origin: *`。

```mermaid
flowchart TD
    Start(["_forward()"]) --> ReadLength["解析 Content-Length<br/>默认为 0"]
    ReadLength --> HasBody{"body 长度大于 0？"}
    HasBody -->|是| ReadBody["从 rfile 读取 body"]
    HasBody -->|否| BuildRequest["构建 urllib Request"]
    ReadBody --> BuildRequest
    BuildRequest --> IterHeaders["遍历原始请求头"]
    IterHeaders --> Filter{"是否 host / connection /<br/>x-api-key / accept-encoding？"}
    Filter -->|是| SkipHeader["跳过该头部"]
    Filter -->|否| AddHeader["加入上游请求头"]
    SkipHeader --> InjectKeys["追加 x-api-key<br/>与 Accept: application/json"]
    AddHeader --> InjectKeys
    InjectKeys --> UpstreamCall["urlopen 调用 upstream<br/>超时 30 秒"]
    UpstreamCall --> ErrorCheck{"是否为 HTTPError？"}
    ErrorCheck -->|是| NormalBranch["进入正常响应分支"]
    ErrorCheck -->|否| ReadResp["读取上游响应体"]
    NormalBranch --> ReadResp
    ReadResp --> CleanHeaders["屏蔽连接与长度相关响应头"]
    CleanHeaders --> EnsureType{"是否已存在 content-type？"}
    EnsureType -->|否| SetJson["补充 application/json"]
    EnsureType -->|是| CloseConn
    SetJson --> CloseConn["写出 Connection close<br/>Access-Control-Allow-Origin"]
    CloseConn --> WritePayload["写出 Content-Length<br/>及 body"]
    WritePayload --> End(["结束"])
```

**图表来源**   
- [cf-proxy.py:31-90](file://server/cf-proxy.py#L31-L90)

#### 头部与错误语义要点

- 上游 HTTP 错误不会被包装成 502；只有其他异常才返回 502。这是透传 404、403、429 等语义的关键实现。
- `Content-Length` 被屏蔽后重新计算，避免中间代理累积长度导致客户端提前关闭连接。
- `Connection: close` 使每次请求都建立独立连接，减少长连接在代理层的状态耦合。
- 通配 CORS 同时出现在 Python 服务和 Nginx 层；按部署约定，nginx 会隐藏 Python 发出的 `Access-Control-Allow-Origin`，再由 nginx 签发一份。

**小节来源**   
- [cf-proxy.py:31-90](file://server/cf-proxy.py#L31-L90)

### mcdles-proxy-locations.conf：Nginx 入口

该配置文件同时包含 Modrinth、CurseForge 和 resolve 三个 location。与本题相关的是 `/curseforge/`：

- `proxy_pass http://127.0.0.1:8898/;` 把请求交给本地代理服务。
- `proxy_read_timeout 30s;` 匹配代理层对上游调用的 30 秒超时预期。
- `limit_req zone=qlm_req burst=20 nodelay;` 使用共享速率区做每秒令牌控制。
- `limit_conn qlm_api_conn 8;` 限制 CurseForge location 的最大并发。
- 隐藏上游的 `Access-Control-Allow-Origin` 与 `X-Content-Type-Options`，随后自行签发通配 CORS、HSTS 与 `X-Content-Type-Options: nosniff`。
- 文件头部注释强调：每个 location 必须自己写 `add_header`，Nginx 的 HSTS 不会跨层继承；因此安全头必须在当前块内再次声明。

**小节来源**   
- [mcdles-proxy-locations.conf:36-46](file://server/mcdles-proxy-locations.conf#L36-L46)

### cf-proxy.service：Linux 守护策略

systemd 单元明确：

- `ExecStart=/usr/bin/python3 /usr/local/bin/cf-proxy.py`
- `Restart=always`，重启间隔 3 秒
- `User=root`，以 root 身份运行，以便读取 `/root/secrets/*`
- `NoNewPrivileges=yes`，禁止进一步提权
- `After=network-online.target`，等待网络目标可用后再启动

**小节来源**   
- [cf-proxy.service:1-14](file://server/systemd/cf-proxy.service#L1-L14)

### check-curseforge-key.ps1：Windows 可用性校验

该脚本以 `$ErrorActionPreference = "Stop"` 开启严格错误模式，并通过 `Add-Type` 内联 C# 类型调用 Win32 的 `CryptUnprotectData`：

1. 定位 `%APPDATA%\com.aurora.launcher\curseforge.key`。
2. 若文件不存在，输出 `status=missing_key_file` 并以退出码 1 结束。
3. 用 DPAPI 还原密钥。
4. 通过 `Invoke-RestMethod` 调用 `https://api.curseforge.com/v1/mods/search?gameId=432&searchFilter=jei&pageSize=1`，携带 `x-api-key`。
5. 成功时输出 `status=ok results=<数量>`。
6. 失败时尝试提取 HTTP 状态码，输出 `status=error http=<状态码>` 并退出。

该行为可作为部署后端到端验证的快捷手段。

**小节来源**   
- [check-curseforge-key.ps1:1-73](file://scripts/check-curseforge-key.ps1#L1-L73)

### save-curseforge-key.ps1：Windows 密钥写入

该脚本要求必选参数 `-Key`，同样通过 C# 内联类型调用 `CryptProtectData`：

1. 创建 `%APPDATA%\com.aurora.launcher` 目录。
2. 取参数 `.Trim()` 后的密钥 UTF-8 字节。
3. 调用 DPAPI 保护后写到 `curseforge.key`。
4. 输出文件大小与目标路径。

注意：这个 DPAPI 格式产物不是 `cf_api_key.enc`，也不由 `cf-proxy.py` 的 OpenSSL AES-256-CBC 流程直接消费；两者属于 Windows 开发工作流与 Linux 服务端工作流之间的对应实现。

**小节来源**   
- [save-curseforge-key.ps1:1-64](file://scripts/save-curseforge-key.ps1#L1-L64)

## 依赖关系分析

```mermaid
graph LR
    A["browser or launcher"] --> B["Nginx /curseforge/"]
    B --> C["127.0.0.1:8898 cf-proxy"]
    C --> D["openssl<br/>AES-256-CBC + PBKDF2"]
    C --> E["https://api.curseforge.com"]
    F["cf-proxy.service"] --> C
    G["check-curseforge-key.ps1"] --> E
    H["save-curseforge-key.ps1"] --> I["Windows DPAPI<br/>%APPDATA%\\com.aurora.launcher"]
    D --> J["/root/secrets/cf_api_key.enc"]
    D --> K["/root/secrets/cf_key.pass"]
```

**图表来源**   
- [cf-proxy.py:11-30](file://server/cf-proxy.py#L11-L30)
- [mcdles-proxy-locations.conf:36-46](file://server/mcdles-proxy-locations.conf#L36-L46)
- [cf-proxy.service:1-14](file://server/systemd/cf-proxy.service#L1-L14)
- [check-curseforge-key.ps1:1-73](file://scripts/check-curseforge-key.ps1#L1-L73)
- [save-curseforge-key.ps1:1-64](file://scripts/save-curseforge-key.ps1#L1-L64)

| 依赖项 | 类型 | 说明 |
|---|---|---|
| OpenSSL `enc` 子命令 | 外部进程 | 执行 AES-256-CBC + PBKDF2 解密，迭代次数为 100000 |
| Python `urllib` | 标准库 | 发起上游请求、处理 HTTP 错误与超时 |
| Python `ThreadingHTTPServer` | 标准库 | 线程化 HTTP 服务器，支持并发请求 |
| Nginx `limit_req` 与 `limit_conn` | 运行时配置 | 防止无界探测消耗 CurseForge API 配额 |
| systemd | 运行环境 | 自动拉起、失败重启并以 root 读取 secrets 目录 |
| Windows DPAPI | 平台 API | 仅在 PowerShell 辅助脚本中使用 |

**小节来源**   
- [cf-proxy.py:1-98](file://server/cf-proxy.py#L1-L98)
- [mcdles-proxy-locations.conf:1-60](file://server/mcdles-proxy-locations.conf#L1-L60)
- [cf-proxy.service:1-14](file://server/systemd/cf-proxy.service#L1-L14)

## 性能与健壮性

### 性能特征

| 方面 | 当前实现 | 影响 |
|---|---|---|
| 并发模型 | `ThreadingHTTPServer` | 适合轻量转发，但不适合大规模 IO 绑定场景 |
| 上游超时 | `urlopen` 超时 30 秒 | Nginx 的 `proxy_read_timeout` 也设置为 30 秒，两端一致 |
| 请求体读取 | 严格按 `Content-Length` 读取 | 空请求不会读取任意大小数据，避免无界分配 |
| Nginx 限流 | `burst=20 nodelay`，最多 8 个并发 | 控制 CurseForge 配额与下游突发放大 |
| 连接策略 | 代理层固定 `Connection: close` | 简化连接复用问题，但会增加少量 TCP 开销 |
| 密钥开销 | 每次进程启动解密一次 | 生命周期内无需重复解密 |

### 健壮性

1. **启动期失败快速失败。** 解密失败会打印错误原因并退出，systemd 将在 3 秒后重试。
2. **HTTP 错误透传。** 上游返回 4xx/5xx 时不会误报 502，便于客户端按状态码判断“鉴权失败”“限流”或“上游不可用”。
3. **非 HTTP 异常降级。** 网络中断、DNS 解析失败等异常统一返回 502 和 `{"error": "<说明>"}`，避免上游错误信息泄漏协议内部细节。
4. **响应类型兜底。** 上游未设置 `Content-Type` 时会补充 `application/json`，降低前端解析失败风险。
5. **回环隔离。** 仅监听 `127.0.0.1:8898`，外部 IP 无法绕过 Nginx 直接与代理服务通信。

**小节来源**   
- [cf-proxy.py:17-90](file://server/cf-proxy.py#L17-L90)
- [mcdles-proxy-locations.conf:36-46](file://server/mcdles-proxy-locations.conf#L36-L46)
- [cf-proxy.service:7-11](file://server/systemd/cf-proxy.service#L7-L11)

## 故障排查指南

| 现象 | 可能原因 | 排查方向 |
|---|---|---|
| 服务启动后立即退出 | `ENC_FILE` 或 `PASS_FILE` 不存在、权限不足、OpenSSL 不可用 | 查看标准错误中的 `cf-proxy: failed to load key:` 消息 |
| 始终返回 502 | DNS、TLS、防火墙或非 HTTP 错误导致 `urlopen` 抛异常 | 在宿主环境单独测试 `curl https://api.curseforge.com` |
| 浏览器收到 401 或 403 | API Key 无效或配额耗尽 | 使用 `check-curseforge-key.ps1` 或直接以相同密钥调用搜索接口 |
| Nginx 未生效 | `/curseforge/` 未内联进 `mcdles.us.ci.conf` 或未重载配置 | 检查 location 是否存在且 `proxy_pass` 指向 8898 |
| 响应中缺少 CORS 或 HSTS | `add_header` 未在对应 block 内编写 | 确认 Nginx location 内已签发安全头 |
| Windows 提示 `status=missing_key_file` | `%APPDATA%\com.aurora.launcher\curseforge.key` 不存在 | 使用 `save-curseforge-key.ps1` 重新写入 |
| 工具链上 Windows 能查、Linux 代理不能查 | 两个平台的密钥格式不同 | Windows 使用 DPAPI，Linux 使用 OpenSSL AES-256-CBC |

systemd 日志通常可通过 `journalctl` 查看服务的标准错误，因为日志经过 `sys.stderr` 输出。

**小节来源**   
- [cf-proxy.py:17-30](file://server/cf-proxy.py#L17-L30)
- [cf-proxy.py:58-75](file://server/cf-proxy.py#L58-L75)
- [mcdles-proxy-locations.conf:36-46](file://server/mcdles-proxy-locations.conf#L36-L46)
- [check-curseforge-key.ps1:45-73](file://scripts/check-curseforge-key.ps1#L45-L73)
- [save-curseforge-key.ps1:50-64](file://scripts/save-curseforge-key.ps1#L50-L64)

## 部署步骤

### Linux 服务端

1. 准备 `/root/secrets/cf_api_key.enc` 与 `/root/secrets/cf_key.pass`，并确保仅服务账号可读。
2. 通过 `openssl enc -aes-256-cbc -pbkdf2 -iter 100000 -e` 生成与服务器一致的加密密文与密码文件。
3. 将 `server/cf-proxy.py` 部署至 `/usr/local/bin/cf-proxy.py`。
4. 安装或更新 `server/systemd/cf-proxy.service`，启用并启动服务。
5. 确认 `/usr/bin/python3` 可访问 `openssl`。
6. 将 `mcdles-proxy-locations.conf` 中 `/curseforge/` 段内联到实际虚拟主机配置中，并重载 Nginx。
7. 使用 `check-curseforge-key.ps1` 或通过同一 API Key 执行 CurseForge 搜索请求进行端到端验证。

### Windows 开发侧

1. 运行 `scripts/save-curseforge-key.ps1` 传入明文密钥，得到 DPAPI 保护的 `curseforge.key`。
2. 运行 `scripts/check-curseforge-key.ps1` 验证密钥是否能在 CurseForge API 查询中生效。
3. 将返回码和 `status` 字段纳入部署检查逻辑。

本节提供操作性说明，不展开具体命令行语句。

## 结论

CurseForge API 代理服务用最少的语言与依赖完成了一个职责单一的安全边界：

- 只持有 API Key 的一次性解密结果；
- 只做一次单向转发与必要头部注入；
- 只在异常时返回结构化 JSON；
- 依靠回环监听、systemd 与 Nginx 限流共同抑制滥用；
- 由 Python 标准库、OpenSSL 和 Nginx 三类成熟组件组成，运维与排障路径清晰。

对于 Aurora 启动器而言，该代理把 CurseForge 私有资源访问的安全责任从前端和 Web 配置中移出，集中在一个可审计的小文件中，并让“服务可启动”成为“已持有有效密钥”的可观察信号。

## 附录：调用示例与脚本配合

### 典型调用路径

| 调用方 | 入口 | 上游 | 备注 |
|---|---|---|---|
| 浏览器 | `https://<站点>/curseforge/<原路径>` | `http://127.0.0.1:8898/<原路径>` | 由 Nginx 签发 CORS 与安全头 |
| Aurora 启动器 | 同上 | 同上 | 启动器不应直接持有 API Key |
| 人工诊断 | 同一路径 | 同上 | 可用于比对上游真实返回码 |

### 脚本与服务的协作关系

```mermaid
stateDiagram-v2
    [*] --> 无密钥
    无密钥 --> 密钥就绪 : "service 启动并解密成功"
    密钥就绪 --> 服务运行中 : "监听 127.0.0.1:8898"
    服务运行中 --> 无密钥 : "解密失败或进程退出"
    服务运行中 --> 服务运行中 : "转发请求并返回状态"
```

该状态图展示的是 `cf-proxy.py` 的初始化—运行—退出的宏观行为，不映射单一函数调用顺序。

**章节来源**   
- [cf-proxy.py:1-98](file://server/cf-proxy.py#L1-L98)
- [mcdles-proxy-locations.conf:1-60](file://server/mcdles-proxy-locations.conf#L1-L60)
- [cf-proxy.service:1-14](file://server/systemd/cf-proxy.service#L1-L14)
- [check-curseforge-key.ps1:1-73](file://scripts/check-curseforge-key.ps1#L1-L73)
- [save-curseforge-key.ps1:1-64](file://scripts/save-curseforge-key.ps1#L1-L64)