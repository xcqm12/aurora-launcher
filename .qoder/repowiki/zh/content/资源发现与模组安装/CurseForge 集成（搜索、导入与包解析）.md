# CurseForge 集成（搜索、导入与包解析）

<cite>
**本文引用的文件**
- [lib.rs](file://src-tauri/src/lib.rs)
- [api.ts](file://src/api.ts)
- [packs.rs](file://src-tauri/src/packs.rs)
- [main.tsx](file://src/main.tsx)
- [App.tsx](file://src/App.tsx)
- [cf-proxy.py](file://server/cf-proxy.py)
- [save-curseforge-key.ps1](file://scripts/save-curseforge-key.ps1)
- [check-curseforge-key.ps1](file://scripts/check-curseforge-key.ps1)
</cite>

## 目录

1. [文档目标与适用范围](#文档目标与适用范围)
2. [模块位置与入口关系](#模块位置与入口关系)
3. [CurseForge 地址推导与代理优先策略](#curseforge-地址推导与代理优先策略)
4. [搜索结果相关性与校验逻辑](#搜索结果相关性与校验逻辑)
5. [底层封装 `cf_search_json()`](#底层封装_cf_search_json)
6. [精确命中定位 `curseforge_precise_hits()`](#精确命中定位_curseforge_precise_hits)
7. [错误码、API Key 注入位置与 UI 提示建议](#错误码-api-key-注入位置与-ui-提示建议)
8. [CurseForge 整合包导入流程](#curseforge-整合包导入流程)
9. [与 Modrinth 中文搜索路径的差异对比](#与-modrinth-中文搜索路径的差异对比)
10. [调用时序与依赖关系图示](#调用时序与依赖关系图示)
11. [故障排查清单](#故障排查清单)
12. [结论与后续优化建议](#结论与后续优化建议)

## 文档目标与适用范围

本文面向 Aurora Launcher 中与 CurseForge 集成的 Rust 后端、前端类型定义及辅助脚本，目标是把以下实现细节整理为可直接维护的技术设计文档：

- 搜索 URL 候选的推导顺序。
- 中文关键词下 `searchFilter` 失效时的相关性校验机制。
- 精确 slug 反查流程。
- API Key 的存储、解密、注入点以及常见 HTTP 错误的处理。
- CurseForge 整合包的 ZIP、`manifest.json`、模组下载与实例落盘过程。
- 与 Modrinth 在中文搜索结果质量上的实际差异。

该功能由 Tauri Rust 侧主库暴露命令，前端通过 `@tauri-apps/api/core` 的 `invoke` 调用；TypeScript 层仅声明跨进程数据结构，不参与实际网络请求。

**本节不直接分析具体函数源码，因此不提供节内来源。**

## 模块位置与入口关系

```mermaid
graph TB
    TS_Entry["src/main.tsx<br/>React 根挂载"]
    TS_App["src/App.tsx<br/>界面状态与组件"]
    TS_API["src/api.ts<br/>Tauri 返回值类型"]
    RS_Lib["src-tauri/src/lib.rs<br/>Tauri 命令与网络调度"]
    RS_Packs["src-tauri/src/packs.rs<br/>整合包导入/导出"]
    CF_Proxy["server/cf-proxy.py<br/>服务端自建代理"]
    CF_API["https://api.curseforge.com<br/>官方接口"]
    MCIM["https://mod.mcimirror.top<br/>MCIM 社区索引"]
    ModsDir["实例目录下的 mods 文件夹"]

    TS_Entry --> TS_App
    TS_App --> TS_API
    TS_App --> RS_Lib
    RS_Lib --> CF_Proxy
    RS_Lib --> CF_API
    RS_Lib --> MCIM
    RS_Lib --> RS_Packs
    RS_Packs --> ModsDir
```

**图表来源**
- [main.tsx:1-10](file://src/main.tsx#L1-L10)
- [App.tsx:1-200](file://src/App.tsx#L1-L200)
- [api.ts:1-200](file://src/api.ts#L1-L200)
- [lib.rs:1030-1160](file://src-tauri/src/lib.rs#L1030-L1160)
- [packs.rs:1-200](file://src-tauri/src/packs.rs#L1-L200)
- [cf-proxy.py:1-98](file://server/cf-proxy.py#L1-L98)

TS 层中的 `SearchResult`、`CurseForgeFile`、`DiscoverItem`、`LoaderInfo`、`Instance` 等类型用于约束后端返回结构；Rust 侧的 `[tauri::command]` 函数才是真正执行业务调度的入口。

**节内来源**
- [api.ts:13-105](file://src/api.ts#L13-L105)
- [main.tsx:1-10](file://src/main.tsx#L1-L10)
- [App.tsx:23-98](file://src/App.tsx#L23-L98)

## CurseForge 地址推导与代理优先策略

### 候选生成规则

搜索端点的候选列表由 `curseforge_search_candidates()` 生成。其决策顺序如下：

| 条件 | 生成的候选顺序 | 是否需要用户 API Key |
|---|---|---:|
| 调用方显式传入 `proxy_base` | 仅 `[proxy_base]/search` | 由客户端决定 |
| 查询包含 CJK 表意文字 | `[MCIM_SEARCH_BASE]/curseforge/v1/mods/search`、`[CF_PROXY_BASE]/v1/mods/search`、官方 `/v1/mods/search` | 官方端点需要 |
| 普通英文或非空检索词 | `[CF_PROXY_BASE]/v1/mods/search`、官方 `/v1/mods/search` | 官方端点需要 |
| 中文模糊浏览或全量热门场景 | 仍以候选链重试，但不再只依赖 searchFilter | 同上 |

关键点在于“自定义代理优先级最高”。当上游配置了一个自定义代理时，所有候选都会被替换为该代理加上 `/search`；否则才按中文 / 非中文分支展开固定候选集合。这一设计让运维可以在用户机器外维护稳定的转发端点，同时保留自行代理调试能力。

自建代理 `CF_PROXY_BASE` 是 Rust 编译期常量，而 `MCIM_SEARCH_BASE` 则是同一常量区的另一处地址；二者分别指向社区翻译镜像和海外中转站点。

**节内来源**
- [lib.rs:1012-1060](file://src-tauri/src/lib.rs#L1012-L1060)
- [lib.rs:1230-1275](file://src-tauri/src/lib.rs#L1230-L1275)

### 自建代理的作用边界

`server/cf-proxy.py` 监听本地地址，接收请求后追加服务端持有的 AES 解密后的 API Key，再转发给官方接口。它明确过滤了若干不应原样回流的头部，包括 `Host`、`Connection`、`Accept-Encoding`，并强制添加 `Accept: application/json`。网络异常时返回 502，响应成功时透传原始状态码和 JSON 体。

这意味着“自建代理免 Key”是指应用侧不需要读取用户磁盘密钥，而真实密钥在服务端内存中注入。

**节内来源**
- [cf-proxy.py:1-45](file://server/cf-proxy.py#L1-L45)
- [cf-proxy.py:46-98](file://server/cf-proxy.py#L46-L98)

### 应用级 Key 获取与开关

应用启动时会读取运行数据目录中的 `curseforge.key`。该文件通常由 Windows 脚本通过 DPAPI 加密封装；启动失败不会使整个应用不可用，只会使需要 `x-api-key` 的直接请求被跳过，最终回退到自建代理或 MCIM 镜像。

设置 / 清除 API Key 的命令同样在 Rust 侧注册，供前端打开“安装/配置”界面调用；检查脚本则用 PowerShell 从同一位置解密并调用一次 `searchFilter=jei`，根据 HTTP 状态输出诊断结果。

**节内来源**
- [lib.rs:490-675](file://src-tauri/src/lib.rs#L490-L675)
- [save-curseforge-key.ps1:1-64](file://scripts/save-curseforge-key.ps1#L1-L64)
- [check-curseforge-key.ps1:1-73](file://scripts/check-curseforge-key.ps1#L1-L73)

## 搜索结果相关性与校验逻辑

### `search_curseforge()` 的处理顺序

`search_curseforge()` 的核心行为可归纳为四步：

1. 先取得候选 URL 列表。
2. 对每个候选拼接 `gameId=432`、`searchFilter=<查询>`、`pageSize=24`；可选补充 `gameVersion` 和 `classId`。
3. 只有候选等于官方地址时才尝试附加 `x-api-key`；Key 无效时记录最后错误并跳到下一个候选。
4. 若响应成功、可解析 JSON，则调用 `cf_search_response_relevant()` 做相关性验证；不通过则视为该候选失败，继续尝试。

成功后把 `data` 数组映射为统一搜索结果，其中 `name`、`description`、`icon_url`、`downloads` 均可能因字段缺失而回填为空值。若查询命中中文，还会再批量调用 MCIM 翻译接口，把中文名前置、英文名保留在括号中。

**节内来源**
- [lib.rs:1225-1345](file://src-tauri/src/lib.rs#L1225-L1345)

### `cf_search_response_relevant()` 的设计意图

该函数的判断规则是：

- 空白查询被视为浏览模式，直接判为相关。
- 若 JSON 不包含 `data` 数组，则判为不相关。
- 只要任一条目的 `name` 或 `summary` 包含小写化的查询词，即判为有效。
- 没有条目满足条件时，当前候选被丢弃，继续下一候选。

注释中明确指出了两个已知问题：一是 MCIM 镜像会忽略 `searchFilter`，二是官方接口对中文查询也会返回大量无关热门项目。因此“任意命中名称或摘要”被作为最低门槛，而不是只做计数校验。

**节内来源**
- [lib.rs:1055-1085](file://src-tauri/src/lib.rs#L1055-L1085)

### 关联的单元测试断言

代码中包含针对该函数的测试用例，覆盖了垃圾结果、热门全站列表、中文关键词、空查询等分支。这些用例也间接证明：即使返回的是大规模热门列表，只要不存在匹配项，就会被判定为失败。

**节内来源**
- [lib.rs:4255-4295](file://src-tauri/src/lib.rs#L4255-L4295)

## 底层封装 `cf_search_json()`

`cf_search_json()` 是对 CurseForge 搜索接口的最小通用封装。它只负责：

- 遍历 `[CF_PROXY_BASE, CURSEFORGE_SEARCH_URL]`。
- 使用传入的查询参数调用 `/v1/mods/search`。
- 仅对官方端点附加 `x-api-key`。
- 设置 8 秒超时。
- 返回首个成功解析的 JSON 对象，全部失败返回 `None`。

与 `search_curroseforge()` 不同，该封装不返回统一结果模型、也不执行相关性校验。它主要被 slug 精准反查复用，从而让精确查找可以共用“自建代理 + 官方兜底”的请求模板。

需要注意，这个封装并不接受用户自定义代理；精确反查由上层 `curseforge_precise_hits()` 控制完整的候选链路。

**节内来源**
- [lib.rs:2888-2920](file://src-tauri/src/lib.rs#L2888-L2920)

## 精确命中定位 `curseforge_precise_hits()`

### 前置条件

该函数首先检查三个短路条件：

1. 查询不是 CJK → 不执行精确反查。
2. 资源类型是 `world` → 不执行。
3. 无法得到英文名称 → 不执行。

这意味着英文直接搜索不会额外触发这套复杂反查，避免产生不必要的并发请求。

**节内来源**
- [lib.rs:2922-2935](file://src-tauri/src/lib.rs#L2922-L2935)

### Slug 优先、缩写次之、名称兜底的三级流程

| 阶段 | 参数 | pageSize | 目的 |
|---|---|---:|---|
| 第一阶段 | `slug=<名称式slug>` | 5 | 使用最可靠的等值匹配快速定位 |
| 第二阶段 | `slug=<首字母缩写>` | 5 | 例如 Just Enough Items → jei |
| 第三阶段 | `searchFilter=<英文名>`、sortField=2 | 20 | slug 别名或大小写不一致时的宽松匹配 |

第一阶段和第二阶段都要求 `entry.slug` 与候选完全相等，从而防止镜像忽略参数而混入模糊结果。第三阶段则通过名称归一化后的字符串比较进行容错。

```mermaid
flowchart TD
    Start(["开始：中文查询且非世界类"]) --> GetNames["通过 mcmod_live_english_names()<br/>获取目标英文名"]
    GetNames --> NamesOK{"是否得到名称？"}
    NamesOK -->|否| Empty["返回空结果"]
    NamesOK -->|是| SlugFirst["尝试名称式 slug"]
    SlugFirst --> SlugHit{"slug 完全匹配？"}
    SlugHit -->|是| Result["返回精确结果"]
    SlugHit -->|否| Acronym["尝试首字母缩写 slug"]
    Acronym --> AcroHit{"slug 完全匹配？"}
    AcroHit -->|是| Result
    AcroHit -->|否| Fuzzy["使用 searchFilter 名称检索"]
    Fuzzy --> NameMatch["归一化后名称匹配"]
    NameMatch --> Result
    NameMatch --> NoMatch["无匹配"]
    NoMatch --> Empty
```

**图表来源**
- [lib.rs:2922-3010](file://src-tauri/src/lib.rs#L2922-L3010)
- [lib.rs:2888-2920](file://src-tauri/src/lib.rs#L2888-L2920)

### 与发现页面的协同

`curseforge_discover()` 会把搜索任务与精确命中任务并行执行。常规 `searchFilter` 返回正常时，结果以精确命中置顶；若常规搜索失败但精确命中有结果，则把精确命中作为全部可见结果，避免中文搜索出现“搜索失败”假象。

此外，发现结果还支持 Modrinth 与 CurseForge 组合、去重、分页缓存、下载量/更新时间排序，并在中文查询后再叠加一次 MCIM 翻译名。

**节内来源**
- [lib.rs:3030-3210](file://src-tauri/src/lib.rs#L3030-L3210)
- [lib.rs:3215-3270](file://src-tauri/src/lib.rs#L3215-L3270)

## 错误码、API Key 注入位置与 UI 提示建议

### 实际实现中的错误形态

| 场景 | 当前位置 | 处理方式 | 当前文案 |
|---|---|---|---|
| 缺少 `x-api-key` 或 Key 无效，官方端点返回未授权 | `search_curroseforge()`、`curseforge_files()`、`cf_file_info()` | 跳过官方候选，继续使用自建代理或 MCIM | 搜索结果提示中说明官方端点需配置 Key |
| 自建代理离线 / 域名不可达 | `lib.rs` 中的各个候选循环 | 记录 last_error，继续下个候选 | “请求失败”、“无法解析响应”、“源不在白名单” |
| CurseForge 返回限流状态 | 各候选循环的统一分支 | 写入 HTTP 状态信息 | 搜索框附近错误行显示 `HTTP <状态码>` 及操作建议 |
| 项目不存在或 `data` 为空 | `curseforge_files()`、`cf_file_info()` | 报错并向上传播 | 文件列表为空、响应缺少 data 或未找到文件直链 |
| 相关性校验失败 | `cf_search_response_relevant()` | 放弃候选，继续尝试 | “搜索结果与查询无关……建议改用 Modrinth 来源或英文关键词” |
| 自定义代理请求 401 | 调用方外层 | 应转成用户可读提示 | 建议补充“请在控制台配置 CurseForge API Key” |
| CurseForge 返回 404 | `cf_file_info()`、`curseforge_files()` 调用链 | 向上传播为业务错误 | 建议提示“项目或文件不存在，可在 CurserForge 页面确认 modId 或 fileId” |

### 关键注入点

| 注入点 | 请求目标 | 头字段 | 备注 |
|---|---|---|---|
| `search_curroseforge()` | `/v1/mods/search` | `x-api-key` | 仅官方端点附加 |
| `curseforge_files()` | `/v1/mods/{id}/files` | `x-api-key` | 仅官方端点附加 |
| `cf_file_info()` | `/v1/mods/{projectId}/files/{fileId}` | `x-api-key` | 整包导入时按 `projectID + fileID` 拉取直链 |
| `cf-search-json()` | `/v1/mods/search` | `x-api-key` | 仅限官方端点 |
| `cf-proxy.py` | `https://api.curseforge.com` | `x-api-key` | 服务进程内存中注入，磁盘不保存明文 |

### 已存在的用户提示

目前代码中已有的中文提示包括：

- “搜索结果与查询无关，已拒绝展示（CurseForge 对中文检索支持较差，建议改用 Modrinth 来源或英文关键词）”。
- “CurseForge 返回 HTTP {}。官方端点需在 console.curseforge.com 配置 API Key。”
- “CurseForge 文件接口返回 HTTP {}。请检查 API Key 是否有效。”
- “CurseForge 响应缺少 data”“该文件没有可用直链”等。

**节内来源**
- [lib.rs:1235-1285](file://src-tauri/src/lib.rs#L1235-L1285)
- [lib.rs:1349-1405](file://src-tauri/src/lib.rs#L1349-L1405)
- [lib.rs:2925-2945](file://src-tauri/src/lib.rs#L2925-L2945)
- [lib.rs:3092-3110](file://src-tauri/src/lib.rs#L3092-L3110)
- [packs.rs:225-290](file://src-tauri/src/packs.rs#L225-L290)

### 建议扩展的 UI 提示语义

建议在现有错误传播基础上，增加四类用户可见提示：

1. **401 或无 API Key**  
   提示内容应以“未配置可用 API Key”为中心，引导用户进入设置页填写 key，并说明可通过后台自建代理绕过。

2. **429 限流**  
   提示应说明“近期查询过于频繁，请稍后重试”，并减少前端重复点击频率；不要在每次失败时弹出完整错误栈。

3. **404 项目不存在**  
   提示应说明“CurseForge 上未发现对应项目或文件”，并提供跳转链接，让用户能直接核对 modId、slug 和版本。

4. **中文搜索结果为空**  
   保持现有“建议改用 Modrinth 来源或英文关键词”的语义，同时在界面上把 Modrinth 作为默认推荐来源之一，避免用户停留在空结果页。

**节内来源**
- [lib.rs:1255-1285](file://src-tauri/src/lib.rs#L1255-L1285)
- [lib.rs:3092-3110](file://src-tauri/src/lib.rs#L3092-L3110)

## CurseForge 整合包导入流程

### 入口与格式判定

导入入口位于 `import_pack()`。它通过 ZIP 内是否包含 `modrinth.index.json` 判定格式：

- `.mrpack` → `import_mrpack()`
- 其他 ZIP → 期望 CurseForge 格式，走 `import_curseforge()`

若 ZIP 损坏或不包含预期索引文件，会直接返回错误，不会创建部分实例。

**节内来源**
- [packs.rs:605-650](file://src-tauri/src/packs.rs#L605-L650)

### CurseForge 导入的主要步骤

| 步骤 | 数据源 | 说明 |
|---|---|---|
| 解压并读取 `manifest.json` | ZIP 归档 | 找不到该文件即报错 |
| 解析 Minecraft 版本 | `minecraft.version` | 与实例版本不符则中断导入 |
| 解析加载器 | `modLoaders[].id` | 形如 `fabric-xxx`、`forge-xxx`、`neoforge-xxx`、`quilt-xxx` |
| 提取模组文件清单 | `files[]` | 每项含 `projectID`、`fileID`、文件名、长度 |
| 拉取文件直链 | `/v1/mods/{projectID}/files/{fileId}` | 需要 `x-api-key` |
| 校验哈希 | SHA-1 / SHA-512 | 提供预期大小时必验 |
| 写入 `mods/` 目录 | 实例根目录 | 文件名校验通过后写入 |
| 复制覆盖目录 | `overrides` 或自定义前缀 | 相对路径经过安全归一化 |
| 更新实例元数据 | 运行时 | 如有加载器则同步 loader 和 loader_version |

需要注意的是，当前实现并未从 `instance.cfg` 解析游戏配置；整合包核心信息来自 `manifest.json`。如果未来要引入配置文件合并策略，应在 `manifest.json` 校验之后、模组下载之前加入 `instance.cfg` 解析逻辑，避免因版本不匹配提前失败。

**节内来源**
- [packs.rs:293-604](file://src-tauri/src/packs.rs#L293-L604)
- [packs.rs:1-23](file://src-tauri/src/packs.rs#L1-L23)

### `CfManifest` 与实际字段的关系

当前定义的结构体包含 `name`、`minecraft`、`modLoaders`、`files`、`overrides`。模组下载使用 `projectID` 与 `fileID` 两个数字字段，而不是纯 slug。这符合 CurseForge 旧版 MANIFEST 规范。

对于 `dependencies` 字段，当前代码在 CurseForge 导入路径中没有独立解析为 `fileId → 名称` 映射表；依赖信息主要用于 `.mrpack` 导入时的加载器选择。因此“依赖模组表”在当前实现中更适用于 Modrinth 路径，而非 CurseForge 路径。

**节内来源**
- [packs.rs:36-58](file://src-tauri/src/packs.rs#L36-L58)
- [packs.rs:410-520](file://src-tauri/src/packs.rs#L410-L520)

### 安全与校验要点

实现中对压缩包路径做了以下防御：

- 不允许绝对路径。
- 不允许带盘符的前缀。
- 不允许 `..` 穿越父目录。
- 空路径会被拒绝。
- 下载来源需匹配 `allowed_pack_host()` 白名单。
- 支持 SHA-512 与 SHA-1 校验。
- 文件体积不一致时会丢弃并尝试下一个下载地址。

这些约束对 CurseForge 与 Modrinth 两种格式都适用。

**节内来源**
- [packs.rs:60-120](file://src-tauri/src/packs.rs#L60-L120)
- [packs.rs:120-200](file://src-tauri/src/packs.rs#L120-L200)

## 与 Modrinth 中文搜索路径的差异对比

| 维度 | CurseForge | Modrinth |
|---|---|---|
| 中文 `searchFilter` 效果 | 很差，常返回全站热门列表 | 更好，但中文仍不如英文稳定 |
| 精确命中来源 | `mcmod_live_english_names()` → slug 等值查询 | `mcmod_live_english_names()` → Modrinth 项目检索 |
| 名称归一化依据 | CurseForge slug / 名称归一化 | 项目 slug 与标题 |
| 中文显示增强 | MCIM 批量翻译，中文名前置 | MCIM 翻译名增强 |
| 首选镜像 | MCIM 社区索引 | MCIM 社区索引 |
| 兜底 | 自建代理 → 官方接口 | 自建镜像 → 官方接口 |
| 精确反查优先级 | slug 严格相等 > 缩写 slug > 名称模糊 | slug 等值或项目名称匹配 |

核心差异在于：CurseForge 的 `searchFilter` 在中文语境下几乎不可信。因此精确命中必须依赖英文名路径，而英文名来源于 `moddb::mcmod_live_english_names()`。Modrinth 虽然也能命中中文，但在项目命名规范和 slug 稳定性方面，仍然建议优先走英文名精确匹配。

**节内来源**
- [lib.rs:1000-1085](file://src-tauri/src/lib.rs#L1000-L1085)
- [lib.rs:2922-3010](file://src-tauri/src/lib.rs#L2922-L3010)
- [lib.rs:1120-1160](file://src-tauri/src/lib.rs#L1120-L1160)
- [lib.rs:1085-1110](file://src-tauri/src/lib.rs#L1085-L1110)

## 调用时序与依赖关系图示

### 搜索结果与精确命中并发时序

```mermaid
sequenceDiagram
    participant UI as "前端界面"
    participant Command as "search_modrinth / discover_resources"
    participant CF as "search_curseforge()"
    participant Candidate as "curseforge_search_candidates()"
    participant Search as "cf_search_json()"
    participant Proxy as "自建 CurseForge 代理"
    participant Official as "CurseForge 官方"
    participant Match as "cf_search_response_relevant()"

    UI->>Command: "提交搜索词"
    Command->>Candidate: "生成候选地址"
    Command->>CF: "执行搜索候选链"
    CF->>Candidate: "取得候选列表"
    CF->>Search: "发起 /v1/mods/search"
    Search->>Proxy: "自建代理"
    alt 代理成功
        Proxy-->>Search: "JSON 响应"
    else 代理失败
        Search->>Official: "官方端点"
        Official-->>Search: "JSON 响应或鉴权错误"
    end
    Search-->>CF: "首个成功 JSON"
    CF->>Match: "名称/摘要命中校验"
    Match-->>CF: "相关或不相关"
    CF-->>UI: "搜索结果或错误"
```

**图表来源**
- [lib.rs:1225-1345](file://src-tauri/src/lib.rs#L1225-L1345)
- [lib.rs:1035-1085](file://src-tauri/src/lib.rs#L1035-L1085)
- [lib.rs:2888-2920](file://src-tauri/src/lib.rs#L2888-L2920)
- [cf-proxy.py:40-98](file://server/cf-proxy.py#L40-L98)

### 精确命中与发现结果合并时序

```mermaid
sequenceDiagram
    participant Discover as "curseforge_discover()"
    participant Precise as "curseforge_precise_hits()"
    participant Search as "cf_search_json()"
    participant Translate as "mcim_cf_translation_names()"
    participant Merge as "结果合并"

    Discover->>Precise: "并行执行精确反查"
    Precise->>Search: "slug 精确查询"
    Search-->>Precise: "命中结果"
    Precise->>Search: "fallback 名称搜索"
    Search-->>Precise: "宽松结果"
    Precise-->>Discover: "精确项列表"
    Discover->>Discover: "执行常规搜索"
    Discover->>Translate: "中文结果补中文名"
    Translate-->>Discover: "翻译名表"
    Discover->>Merge: "精确结果置顶去重"
    Merge-->>Discover: "最终可见列表"
```

**图表来源**
- [lib.rs:3030-3210](file://src-tauri/src/lib.rs#L3030-L3210)
- [lib.rs:2922-3010](file://src-tauri/src/lib.rs#L2922-L3010)
- [lib.rs:1085-1110](file://src-tauri/src/lib.rs#L1085-L1110)

## 故障排查清单

| 现象 | 可能原因 | 优先检查位置 |
|---|---|---|
| 中文搜索全部返回热门模组 | 镜像忽略 `searchFilter` 或官方返回全量 | `cf_search_response_relevant()` |
| 搜索显示“与查询无关” | `name`、`summary` 都不包含查询词 | `search_curseforge()` 的相关性分支 |
| 官方端点 401 | 未配置或损坏的 `curseforge.key` | `curseforge_key()`、DPAPI 解密 |
| 自建代理 502 | `cf_api_key` 无法解密或服务崩溃 | `cf-proxy.py` 日志 |
| 搜索结果为空但精确命中存在 | 常规搜索失败，已由合并逻辑恢复 | `curseforge_discover()` |
| 导入 CurseForge 整合包报“缺少 manifest.json” | ZIP 不符合 CurseForge 格式 | `import_curseforge()` |
| 导入时报 Minecraft 版本不匹配 | `manifest.json` 的 `minecraft.version` 与实例不同 | 实例创建页 |
| 模组文件缺失或哈希错误 | 直链不可用、SHA-1/SHA-512 不匹配 | `download_pack_file()` |
| 覆盖文件未生效 | `overrides` 前缀为空或非预期 | `manifest.overrides` |
| 包内路径攻击被拦截 | 路径包含 `..`、盘符、绝对路径 | `safe_relative()` |

**节内来源**
- [lib.rs:1255-1285](file://src-tauri/src/lib.rs#L1255-L1285)
- [lib.rs:2888-2920](file://src-tauri/src/lib.rs#L2888-L2920)
- [packs.rs:60-120](file://src-tauri/src/packs.rs#L60-L120)
- [packs.rs:293-604](file://src-tauri/src/packs.rs#L293-L604)
- [cf-proxy.py:20-60](file://server/cf-proxy.py#L20-L60)

## 结论与后续优化建议

CurseForge 集成的当前架构采用“候选链 + 相关性校验 + 精确反查”三层防护：

1. 候选链保证在用户环境不同时仍能回退到自建代理或官方接口。
2. 相关性校验确保中文关键词不被全站热门淹没。
3. 精确命中绕过 CurseForge 对中文排序和搜索的不稳定表现，成为高质量结果的主要来源。
4. 整合包导入基于 `manifest.json`，完成版本校验、加载器识别、直链拉取、哈希校验与覆盖目录写入。

建议后续优先补充的方向包括：

- 显式区分 `401`、`429`、`404`，并为每种状态提供独立的 UI 提示，而不是统一以 HTTP 状态串呈现。
- 在 CurseForge 导入路径中补充 `dependencies` 到 `fileId → 名称` 的映射，使其与 Modrinth 的依赖展示体验一致。
- 如未来引入 `instance.cfg`，应先于模组下载执行配置校验，并将冲突项汇总为用户可读列表。
- 为搜索失败增加重试上限和降级策略提示，避免前端连续刷新导致被限流。
- 对 `cf_search_response_relevant()` 增加更严格的 `total` 阈值保护，避免极少量相关条目掩盖整体低相关性结果。

**本节为总结性内容，未直接引用新文件，因此不提供节内来源。**