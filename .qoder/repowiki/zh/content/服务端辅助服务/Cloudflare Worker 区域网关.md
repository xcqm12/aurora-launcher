# Cloudflare Worker 区域网关

<cite>
**本文引用的文件**
- [src/index.js](file://server/region-gate/src/index.js)
- [wrangler.toml](file://server/region-gate/wrangler.toml)
- [README.md](file://server/region-gate/README.md)
</cite>

## 目录

1. [引言](#引言)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [详细组件分析](#详细组件分析)
6. [依赖关系分析](#依赖关系分析)
7. [性能注意事项](#性能注意事项)
8. [故障排查指南](#故障排查指南)
9. [部署与变更步骤](#部署与变更步骤)
10. [结论](#结论)

## 引言

Aurora Launcher 的构建产物由 GitHub Releases 提供，而 GitHub Releases 本身无法按国家或地区阻断下载。本仓库中的 `server/region-gate` 是一个 Cloudflare Worker，它作为资产分发的唯一受控出口，在边缘节点上读取请求来源国家，拦截黑名单地区，并将合法请求代理到真实资源地址。配置完成后，对外只应暴露该 Worker URL，而不是直接暴露原始 GitHub Release 链接。

该文档面向使用者和运维人员：既能快速理解完整处理流程，也能对照源码定位问题、修改黑名单、更换源地址以及安全地发布版本。

**本节不引用具体源码文件。**

## 项目结构

区域网关目录包含三个文件：Worker 主逻辑、Wrangler 部署配置，以及本地说明文档。Worker 通过 `fetch` 钩子统一处理所有 HTTP 请求；部署脚本从 `main` 指向 `src/index.js`；生产相关的环境变量则写在 `[vars]` 下。

```mermaid
graph TB
    Client["浏览器<br/>或包管理器"]
    CFEdge["Cloudflare 边缘<br/>cf.country 判断"]
    Worker["aurora-region-gate<br/>fetch 处理器"]
    Health["/health 健康检查"]
    OriginBase["ORIGIN_BASE<br/>GitHub Releases 或 R2 存储桶"]
    Asset["实际构建资产"]

    Client --> CFEdge
    CFEdge --> Worker
    Worker --> Health
    Worker -->|放行后转发包| OriginBase
    OriginBase --> Asset
```

**图示来源**
- [src/index.js:11-50](file://server/region-gate/src/index.js#L11-L50)
- [wrangler.toml:1-12](file://server/region-gate/wrangler.toml#L1-L12)

| 路径 | 职责 |
|---|---|
| `server/region-gate/src/index.js` | 导出默认 Worker 对象，实现 `fetch(request, env)` 入口 |
| `server/region-gate/wrangler.toml` | 声明 Worker 名称、入口、兼容性日期、环境变量和可选路由 |
| `server/region-gate/README.md` | 部署说明、本地验证命令和已知限制 |

**章节来源**
- [src/index.js:1-52](file://server/region-gate/src/index.js#L1-L52)
- [wrangler.toml:1-12](file://server/region-gate/wrangler.toml#L1-L12)
- [README.md:1-35](file://server/region-gate/README.md#L1-L35)

## 核心组件

Worker 是单文件模块，采用 JavaScript ES Module 方式导出默认对象。其核心只有一个异步 `fetch` 方法，依次完成健康检查、地区判定、前置变量校验、URL 拼接、上游转发和响应增强。

| 组件 | 位置 | 主要职责 |
|---|---|---|
| 默认导出对象 | [src/index.js:12-51](file://server/region-gate/src/index.js#L12-L51) | 包装 `fetch` 生命周期钩子 |
| 健康检查分支 | [src/index.js:13-17](file://server/region-gate/src/index.js#L13-L17) | 对 `/health` 返回 `text/plain: ok` |
| 黑名单解析 | [src/index.js:19-21](file://server/region-gate/src/index.js#L19-L21) | 拆分、去空白、大写并过滤空值 |
| 地区拦截 | [src/index.js:22-27](file://server/region-gate/src/index.js#L22-L27) | 命中返回 `403` |
| 源地址校验 | [src/index.js:29-32](file://server/region-gate/src/index.js#L29-L32) | `ORIGIN_BASE` 缺失时返回 `500` |
| URL 构造 | [src/index.js:33-41](file://server/region-gate/src/index.js#L33-L41) | 剥离前缀、规范化基础路径、合并查询串 |
| 上游代理 | [src/index.js:42-46](file://server/region-gate/src/index.js#L42-L46) | 删除 `Host` 头并跟随重定向 |
| 响应头注入 | [src/index.js:47-50](file://server/region-gate/src/index.js#L47-L50) | 追加 `x-aurora-region` |

**章节来源**
- [src/index.js:12-51](file://server/region-gate/src/index.js#L12-L51)

## 架构总览

该 Worker 属于轻量级网关模式：它不缓存资源，也不做鉴权签名，只做三件事——识别来源国家、按需拦截、把剩余流量透明代理给上游。这样的好处是把“谁能从哪个区域下载”这一决策点收敛到 Cloudflare 边缘；坏处是无法阻止绕过 Worker 的直接访问，因此不能把它当作唯一的安全边界。

```mermaid
flowchart TD
    Start(["收到请求"])
    CheckHealth["请求路径是否等于 /health"]
    ReturnHealth["返回 text/plain ok"]
    ReadCountry["读取 request.cf.country"]
    ParseBlocked["按逗号拆分 BLOCKED_COUNTRIES<br/>并去空白、转大写"]
    Blocked{"当前国家是否在黑名单"}
    Response403["返回 403 及不可用提示"]
    CheckOrigin["ORIGIN_BASE 是否已配置"]
    Return500["返回 500 并提示未配置"]
    StripPrefix["根据 PATH_PREFIX 剥离路径前缀"]
    BuildTarget["拼接 ORIGIN_BASE 和目标相对路径"]
    Forward["向上游发起请求<br/>跟随重定向<br/>非 GET/HEAD 透传请求体"]
    InjectHeader["写入 x-aurora-region 头"]
    Response200["返回上游响应状态和响应体"]

    Start --> CheckHealth
    CheckHealth -->|是| ReturnHealth
    CheckHealth -->|否| ReadCountry
    ReadCountry --> ParseBlocked
    ParseBlocked --> Blocked
    Blocked -->|命中| Response403
    Blocked -->|未命中| CheckOrigin
    CheckOrigin -->|缺失| Return500
    CheckOrigin -->|已配置| StripPrefix
    StripPrefix --> BuildTarget
    BuildTarget --> Forward
    Forward --> InjectHeader
    InjectHeader --> Response200
```

**图示来源**
- [src/index.js:13-50](file://server/region-gate/src/index.js#L13-L50)

## 详细组件分析

### `/health` 健康检查

Worker 在解析请求 URL 后立即判断路径。只有严格等于 `/health` 的请求才会走健康检查分支；其余请求继续进入地区校验流程。

健康检查返回的正文为纯文本 `ok`，并使用 `text/plain` 作为内容类型。这个端点适合接入云平台、负载均衡器或服务网格的健康探测。

| 项目 | 行为 |
|---|---|
| 匹配条件 | URL 路径严格等于 `/health` |
| 响应状态码 | `200` |
| 响应体 | `ok` |
| 内容类型 | `text/plain` |
| 影响范围 | 仅 `/health`，不会触发后续地区判断 |

**章节来源**
- [src/index.js:13-17](file://server/region-gate/src/index.js#L13-L17)

### 黑名单解析与地区拦截

地区数据来自 `request.cf.country`。如果底层信息不可用，该值为空字符串；随后会被用作国家标识参与黑名单比较。

黑名单来源于环境变量 `BLOCKED_COUNTRIES`，默认值为 `"CN"`。解析过程按以下顺序执行：

1. 使用逗号将字符串拆分成多个片段。
2. 对每个片段去除首尾空白。
3. 转换为大写，保证配置不区分大小写。
4. 过滤掉处理后仍为空值的片段。

最终结果是一个数组，用于判断请求国家是否被阻止。若命中黑名单，Worker 立即返回 `403`，响应体为英文提示信息（`This build is not available in your region.`），且不再访问上游资源。

| 输入 | 输出 |
|---|---|
| 空环境变量或不存在 | `["CN"]` |
| `cn,cn, JP , ` | `["CN","JP"]` |
| 空格 | 被过滤 |
| 重复项 | 保留重复项，但语义等价于单值 |
| 请求国家不在列表 | 继续下游流程 |

需要特别注意：`filter(Boolean)` 会移除空字符串、`null`、`undefined`、数字 `0`、`false` 等假值，因此配置中出现连续逗号、多余空格或空段都不会导致运行错误，只会得到更短的黑名单。

**章节来源**
- [src/index.js:19-27](file://server/region-gate/src/index.js#L19-L27)
- [wrangler.toml:5-6](file://server/region-gate/wrangler.toml#L5-L6)

### 源地址校验

当请求未被地区拦截时，Worker 要求必须配置 `ORIGIN_BASE`。如果环境变量未设置，则返回状态码 `500` 和一个短提示信息（`ORIGIN_BASE is not configured.`）。这条校验放在黑名单之后，有助于运维区分两类错误：

- `403`：请求已到达逻辑层，但由于地区原因被拒绝。
- `500`：Worker 尚未获得合法的远程地址，属于配置缺陷。

| 配置状态 | 返回状态码 | 建议处理方式 |
|---|---:|---|
| 已配置正确 | `2xx` | 正常获取资产 |
| 值为空字符串或完全缺失 | `500` | 检查 `wrangler.toml` 的 `[vars]` 部分 |
| 域名无法解析 | 由 `fetch` 抛出的错误决定 | 检查网络、DNS 和目标服务状态 |

**章节来源**
- [src/index.js:29-32](file://server/region-gate/src/index.js#L29-L32)
- [wrangler.toml:8-9](file://server/region-gate/wrangler.toml#L8-L9)

### 路径前缀剥离与目标 URL 拼接

目标路径的计算分为四步：

1. 读取 `PATH_PREFIX`，默认值为 `/aurora`。
2. 如果前缀存在且 URL 路径以该前缀开头，则截掉这段前缀；结果仍为空时归一为 `/`。
3. 解析 `ORIGIN_BASE`，并在末尾确保恰好有一个斜杠作为基础路径分隔符。
4. 去掉待拼相对路径开头的斜杠，再与基础路径、相对路径和原始查询串拼接，形成最终目标 URL。

这种写法能缓解常见拼接问题：

| 场景 | 处理结果 |
|---|---|
| 请求 `/aurora/a.zip` | 相对路径变为 `/a.zip` |
| 请求 `/aurora/` | 相对路径归一为 `/` |
| 请求不含前缀的 `/a.zip` | 保持 `/a.zip` |
| 上游路径带尾部斜杠 | 只保留一个连接斜杠 |
| 上游路径不带尾部斜杠 | 补齐一个斜杠 |
| 原始查询串 | 附加到最终 URL 末尾 |

需要注意，`PATH_PREFIX` 只做左匹配剥离，不会重新校验后缀；而 `ORIGIN_BASE` 通常应当指向版本化目录或发布根路径，例如某个版本号目录或资源基址。

**章节来源**
- [src/index.js:33-41](file://server/region-gate/src/index.js#L33-L41)
- [wrangler.toml:6-9](file://server/region-gate/wrangler.toml#L6-L9)

### 请求转发规则

Worker 以新 URL 向目标地址发起 `fetch`，并显式指定以下关键选项：

| 请求特征 | 转发行为 |
|---|---|
| 请求方法 | 原样透传给上游 |
| 请求头 | 复制原请求头，再删除 `host` |
| 请求体 | GET 或 HEAD 不携带，其他方法透传 |
| 重定向 | 跟随重定向 |
| 响应体 | 直接使用上游响应流返回 |

删除 `host` 头的目的是避免把外层 Host 强行传入上游地址。由于最终目标 URL 已经通过 `new URL` 生成，包含确定的 origin，上游通常可以从新 URL 中推导自身 host；强制保留旧 host 可能引发虚拟主机选择不一致的问题。

跟随重定向意味着上游的临时跳转会被自动处理，Worker 最终只把终点响应的状态码和响应体返回客户端。

**章节来源**
- [src/index.js:42-46](file://server/region-gate/src/index.js#L42-L46)

### 响应头追加 `x-aurora-region`

转发成功后，Worker 复制上游响应头，再把 `x-aurora-region` 设置为：

- 可用的请求国家代码；
- 国家信息为空时设为 `unknown`。

该头便于运维在浏览器开发者工具、日志采集链或链路追踪中看到本次请求的实际来源国家。生产环境中可用它做灰度观察，但不建议把它当作权威风控字段。

| 取值情况 | 写入值 |
|---|---|
| 检测到国家 | ISO 两位代码，例如 `CN` |
| 未检测国家 | `unknown` |
| 拦截后响应 | 不写入，因为拦截发生在代理之前 |

**章节来源**
- [src/index.js:47-50](file://server/region-gate/src/index.js#L47-L50)

### wrangler.toml 字段含义

| 字段 | 值示例 | 作用 |
|---|---|---|
| `name` | `aurora-region-gate` | 指定 Cloudflare Workers 的名称 |
| `main` | `src/index.js` | 指定入口模块 |
| `compatibility_date` | `2026-10-27` | 启用与所选日期匹配的运行时特性 |
| `[vars].BLOCKED_COUNTRIES` | `CN` | 逗号分隔的国家黑名单，默认 CN |
| `[vars].PATH_PREFIX` | `/aurora` | 对外路径前缀，默认 aurora |
| `[vars].ORIGIN_BASE` | `https://github.com/.../releases/download/v0.7.1.8/` | 资源上游基址 |
| `routes` | 注释状态 | Zone 路由绑定，需确认 zone 已在同一 Cloudflare 账号后才能启用 |

其中 `routes` 当前被注释。文档说明它在 zone 已被确认、且属于同一 Cloudflare 账户时可以取消注释。启用后，指定的 pattern 会成为该 worker 的路由匹配条件。

**章节来源**
- [wrangler.toml:1-12](file://server/region-gate/wrangler.toml#L1-L12)

### 请求处理序列图

下面的时序图展示一次正常下载请求在各阶段的调用关系。

```mermaid
sequenceDiagram
    participant Client as "客户端"
    participant CF as "Cloudflare 边缘"
    participant Worker as "aurora-region-gate"
    participant Upstream as "ORIGIN_BASE 上游"

    Client->>CF: 请求 /aurora/Aurora-Launcher.exe
    CF->>Worker: 调用 fetch
    Worker->>Worker: 判断 /health
    Worker->>Worker: 读取 cf.country
    Worker->>Worker: 拆分 BLOCKED_COUNTRIES
    alt 命中黑名单
        Worker-->>Client: 403 不可用提示
    else 未命中
        Worker->>Worker: 校验 ORIGIN_BASE
        Worker->>Worker: 剥离 PATH_PREFIX
        Worker->>Upstream: fetch target，跟随重定向
        Upstream-->>Worker: 响应状态与响应体
        Worker->>Worker: 写入 x-aurora-region
        Worker-->>Client: 转发响应
    end
```

**图示来源**
- [src/index.js:13-50](file://server/region-gate/src/index.js#L13-L50)

## 依赖关系分析

Worker 内部依赖如下。

```mermaid
graph LR
    Fetch["Request.fetch"]
    URL["URL 构造与路径拼接"]
    Headers["Headers 操作"]
    Config["环境变量 config"]
    Logic["健康检查、黑名单、代理"]

    Config --> Logic
    Fetch --> Logic
    URL --> Logic
    Headers --> Logic
    Logic --> Fetch
    Logic --> Config
```

| 依赖 | 用途 |
|---|---|
| `request.url` | 解析路径和健康检查入口 |
| `request.cf.country` | 来源国家 |
| `env.BLOCKED_COUNTRIES` | 黑名单 |
| `env.PATH_PREFIX` | 对外前缀 |
| `env.ORIGIN_BASE` | 上游基址 |
| `request.method` | 决定是否透传请求体 |
| `response.headers` | 保留上游响应头并追加区域头 |
| `response.body` | 流式回传 |

Worker 没有使用第三方库，也没有外部 SDK。它的依赖主要是 Web API、Node-like 环境变量和 Cloudflare 扩展字段。

**图示来源**
- [src/index.js:13-50](file://server/region-gate/src/index.js#L13-L50)

**章节来源**
- [src/index.js:13-50](file://server/region-gate/src/index.js#L13-L50)

## 性能注意事项

该 Worker 处于 I/O 密集路径，不应引入额外循环计算或大型内存对象。

| 关注点 | 建议 |
|---|---|
| 黑名单比较 | 由小数组完成，开销可忽略 |
| URL 构造 | 仅在每次请求做一次 |
| 字符串拼接 | 已有固定步骤，不宜新增复杂替换 |
| 响应体 | 使用流式转发，避免全量加载到内存 |
| 缓存策略 | Worker 未缓存资源，如需缓存可在 Cloudflare Cache Rules 层控制 |
| 超时 | 大体积构建下载应考虑 Cloudflare 超时上限和业务重试策略 |

由于转发使用 `redirect: "follow"`，上游的一次跳转不会明显增加延迟，但频繁多级跳转会增加网络往返。若上游稳定，建议在发布流水线把产物放到确定路径，减少重定向。

## 故障排查指南

### 常见问题一：Worker 返回 500

500 表示 `ORIGIN_BASE` 缺失。请检查：

- `wrangler.toml` 的 `[vars]` 节是否存在 `ORIGIN_BASE`。
- 该键的值是否为空字符串或只含空白。
- 环境变量是否已通过命令行覆盖。
- 部署后是否使用了更新后的配置文件。

如果配置存在但仍返回 500，应优先检查 wrangler 的版本和部署命令是否覆盖了预期 Worker。

### 常见问题二：路径出现双斜杠

双斜杠出现在 `PATH_PREFIX` 与 `ORIGIN_BASE.pathname` 拼接阶段。源码通过以下方式缓解该问题：

- 若上游路径以斜杠结尾，直接使用；
- 否则追加一个斜杠；
- 拼接相对路径前先删除开头的所有斜杠；
- 最后再加上查询串。

因此，大多数情况下不会出现双斜杠。若仍然出现问题，请检查：

- `ORIGIN_BASE` 末尾是否有多个斜杠；
- `PATH_PREFIX` 是否与 URL 前缀不一致；
- 是否存在外部层再次重写路径。

推荐的 `ORIGIN_BASE` 形式是一个以单个斜杠结尾的稳定版本路径。

### 常见问题三：地区判断不生效

可能的原因包括：

- `request.cf.country` 为空，此时会被当成空字符串比较；
- `BLOCKED_COUNTRIES` 未配置，实际使用默认值 `CN`；
- 国家代码格式与黑名单不一致；
- 请求经 VPN、代理或反向网关，导致 `cf.country` 被覆盖或消失；
- 实际绕过 Worker 直连 GitHub Release。

`README` 明确指出：只有经过 Worker 的流量才受限制；VPN 和用户代理可以绕过国家检测；Worker 负责分发控制，不是安全边界；Launcher 内置的地区检查仅是用户体验提示。

| 现象 | 最可能原因 | 处理方式 |
|---|---|---|
| 所有国家都放行 | 国家信息为空或未命中 | 检查上游是否经过 Cloudflare 且支持 `cf.country` |
| 本机测试总是放行 | 使用公网代理或非中国 IP | 使用本地脚本模拟不同 `cf.country` |
| 某些地区仍可直接下载 | 未通过 Worker URL | 统一发放 Worker 下载链接 |

**章节来源**
- [src/index.js:19-32](file://server/region-gate/src/index.js#L19-L32)
- [src/index.js:33-41](file://server/region-gate/src/index.js#L33-L41)
- [README.md:25-35](file://server/region-gate/README.md#L25-L35)

## 部署与变更步骤

### 首次部署

推荐流程如下：

1. 在 `wrangler.toml` 的 `[vars]` 中填写 `BLOCKED_COUNTRIES`、`PATH_PREFIX` 和 `ORIGIN_BASE`。
2. 准备 scoped API token；文档指出全局 API Key 还需提供邮箱并授予账户全部权限，因此不推荐。
3. 使用 `npx wrangler deploy` 发布 Worker。
4. 将下载链接统一改为 Worker 暴露的地址，而不是原始 GitHub Release 链接。
5. 通过 `/health` 验证 Worker 是否正常启动。

### 修改 `BLOCKED_COUNTRIES`

`BLOCKED_COUNTRIES` 会在部署时作为环境变量注入。变更时需要重新部署才能生效。

维护建议：

- 多个值之间用英文逗号分隔。
- 不要依赖自动去重；相同代码重复写入不会出错，但会增加冗余。
- 使用国家二字代码的大写形式更稳妥。
- 如果需要暂时关闭拦截，可将值置为空，但部署后黑名单会变为空数组，即不拦截任何国家。
- 如果希望保留默认逻辑，应确保 `BLOCKED_COUNTRIES` 与业务当前要求一致。

### 修改 `ORIGIN_BASE`

`ORIGIN_BASE` 是指向新版本资产或自有存储桶的基础路径。更改时必须确保：

- 值是完整的 HTTP 或 HTTPS URL；
- 路径末尾为单个斜杠；
- 目标目录结构与 `PATH_PREFIX` 剥离后的相对路径一致；
- 新版本资产确实可公开访问，或被下游鉴权机制保护；
- 若使用版本目录，变更后需同步更新发布文案和客户端下载地址。

由于该值参与路径拼接，修改时应进行本地模拟请求验证。`README` 提供了无需登录 Cloudflare 的 Node 测试方式，可以分别构造 `CN` 和 `SG` 两个国家，并打印期望的状态码与目标 URL。

### 启用 `routes`

`routes` 当前处于注释状态。只有在以下条件同时满足时才应取消注释：

- zone 已在同一 Cloudflare 账户中确认；
- API token 具备该 zone 的 route 编辑权限；
- pattern 与实际对外访问路径一致。

启用前应先在开发环境验证 pattern 是否精确匹配预期请求，避免误伤其他页面。

**章节来源**
- [wrangler.toml:1-12](file://server/region-gate/wrangler.toml#L1-L12)
- [README.md:6-20](file://server/region-gate/README.md#L6-L20)

## 结论

该区域网关把“按国家阻断下载”的决策点从 GitHub Releases 迁移到 Cloudflare Worker。它对健康检查、黑名单、上游代理和响应头做了最小化实现，便于理解、维护和审计。使用时必须明确两点：

1. 只有经过该 Worker 的请求才会受地区限制；
2. 它提供的是分发控制能力，不能代替安全边界或反代理加密。

生产环境应以稳定的 Worker URL 作为官方分发入口，并把 `BLOCKED_COUNTRIES` 与 `ORIGIN_BASE` 纳入配置变更流程，在更新资产版本、切换存储桶或调整黑名单时进行回归验证。

**本节不引用具体源码文件。**