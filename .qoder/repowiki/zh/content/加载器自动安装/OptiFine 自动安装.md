# OptiFine 自动安装

<cite>
**本文档引用的文件**
- [loaders.rs](file://src-tauri/src/loaders.rs)
- [AuroraOptiFineDriver.java](file://src-tauri/resources/AuroraOptiFineDriver.java)
- [lib.rs](file://src-tauri/src/lib.rs)
- [launch.rs](file://src-tauri/src/launch.rs)
</cite>

## 目录
1. [简介](#简介)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [详细组件分析](#详细组件分析)
6. [依赖分析](#依赖分析)
7. [性能考虑](#性能考虑)
8. [故障排查指南](#故障排查指南)
9. [结论](#结论)

## 简介
OptiFine 自动安装是 Aurora 启动器的加载器安装能力之一：当用户未指定版本时，优先通过 BMCLAPI 获取稳定版候选列表；若失败则回退到官网 HTML 反查；拿到目标名称后用“广告页一次性令牌”流程下载 OptiFine 安装器 JAR，并用内置驱动把该安装器改造成能被标准启动管线识别的版本 JSON，最后写入实例状态。整个过程包含 UA/Referer 要求、体积上限、JAR 合法性校验、下载源镜像回退与超时兜底等保障机制。

## 项目结构
与 OptiFine 安装直接相关的代码集中在 Rust 侧的 `loaders.rs`，配合嵌入的 Java 驱动类资源完成对官方安装器的包装。

```mermaid
graph TB
    A["用户触发安装"] --> B["loaders::install_optifine"]
    B --> C["optifine_versions_bmclapi / optifine_versions_for_page"]
    B --> D["normalize_optifine_name 校验前缀"]
    B --> E["optifine_download_token 取 token"]
    E --> F["downloadx 下载安装器"]
    F --> G["verify_jar_contains 校验"]
    G --> H["写入 .class 驱动"]
    H --> I["启动 AuroraOptiFineDriver"]
    I --> J["finish_install 写实例状态"]
```

**图表来源**
- [loaders.rs:757-865](file://src-tauri/src/loaders.rs#L757-L865)
- [AuroraOptiFineDriver.java:1-22](file://src-tauri/resources/AuroraOptiFineDriver.java#L1-L22)

**本节来源**
- [loaders.rs:750-865](file://src-tauri/src/loaders.rs#L750-L865)
- [lib.rs:866-868](file://src-tauri/src/lib.rs#L866-L868)

## 核心组件
- `install_optifine`：OptiFine 单入口安装流程，负责版本推导、下载、驱动包装与实例状态落盘。
- `optifine_versions_bmclapi`：从 BMCLAPI 的 `/optifine/versionList` 获取 JSON 候选，过滤预览版。
- `optifine_names_from_page` / `optifine_versions_for_page`：从官网下载的 `<downloads>` HTML 中按 `adloadx?f=<name>.jar` 链接反推候选并按版本过滤。
- `normalize_optifine_name`：归一化名称（去掉 `.jar`、`preview_` 前缀）。
- `optifine_download_token`：请求 `adloadx?f=...` 广告页解析一次性令牌。
- `verify_jar_contains`：用 zip 归档检查 JAR 是否包含 `optifine/Installer.class`。
- `finish_install` + `update_instance_loader`：查找已安装版本并写回实例元数据。
- `AuroraOptiFineDriver`：反射调用 OptiFine 安装器 `doInstall(game_dir)`，使其以本实例目录作为安装目标。

**本节来源**
- [loaders.rs:1148-1160](file://src-tauri/src/loaders.rs#L1148-L1160)
- [loaders.rs:1155-1266](file://src-tauri/src/loaders.rs#L1155-L1266)
- [loaders.rs:1426-1450](file://src-tauri/src/loaders.rs#L1426-L1450)

## 架构总览
下面的序列图刻画了一次完整的“无版本传入 → 自动选版 → 令牌下载 → 驱动改造 → 写状态”的交互链。

```mermaid
sequenceDiagram
    participant U as "用户"
    participant L as "install_optifine"
    participant V as "BMCLAPI/官网"
    participant T as "optifine_download_token"
    participant X as "downloadx 接口"
    participant D as "AuroraOptiFineDriver"

    U->>L: 选择实例并安装 OptiFine(版本为空)
    L->>V: 请求 optifine/versionList(BMCLAPI)
    V-->>L: 返回候选数组(过滤 preview)
    alt BMCLAPI 失败
        L->>V: 抓取 https://optifine.net/downloads
        V-->>L: HTML 页面
        L->>L: optifine_versions_for_page 按 MC 版本过滤
    end
    L->>L: normalize_optifine_name 并校验 OptiFine_<mc>_ 前缀
    L->>T: 请求 adloadx?f={name}.jar
    T-->>L: 解析 x={token}
    L->>X: GET downloadx?f={name}.jar&x={token} (带 UA/Referer)
    X-->>L: 返回 JAR 字节
    L->>L: verify_jar_contains(optifine/Installer.class)
    L->>D: -cp {installer}:{driver} AuroraOptiFineDriver <game_dir>
    D->>D: 反射调用 optifine.Installer.doInstall(dir)
    D-->>L: 退出码 0
    L->>L: finish_install -> update_instance_loader
    L-->>U: LoaderInstallResult(version_id, installer, log)
```

**图表来源**
- [loaders.rs:757-865](file://src-tauri/src/loaders.rs#L757-L865)
- [loaders.rs:1188-1266](file://src-tauri/src/loaders.rs#L1188-L1266)
- [AuroraOptiFineDriver.java:1-22](file://src-tauri/resources/AuroraOptiFineDriver.java#L1-L22)

## 详细组件分析

### install_optifine（主流程）
该函数是整个 OptiFine 安装的编排者：
- 通过实例 id 定位实例与 game 目录。
- 先确保原版 Minecraft jar/json 可用（`ensure_vanilla`），否则安装器无法正确运行。
- 若传入 version 为空，则先走 BMCLAPI，失败再回退到官网 HTML；非空则直接 `normalize_optifine_name`。
- 用 `OptiFine_<mc>_` 前缀做强校验，防止跨版本误装。
- 通过 `optifine_download_token` 拿一次性令牌，再用 `downloadx` 下载。
- 校验体积不超过 `OPTIFINE_MAX_BYTES`(40MB)，并用 `verify_jar_contains("optifine/Installer.class")` 确认内容合法。
- 将安装器 jar 与嵌入的 `AuroraOptiFineDriver.class` 写出到实例 downloads 目录。
- 以 `-cp <installer>:<driver> AuroraOptiFineDriver <game_dir>` 拉起 Java 子进程，并由 `run_installer_with_timeout` 提供 900 秒限时保护。
- 成功后由 `finish_install` 查找安装后的版本目录并写实例状态。

```mermaid
flowchart TD
    S(["进入 install_optifine"]) --> R["读取实例并确定 game_dir/minecraft"]
    R --> EV["ensure_vanilla 准备原版版本"]
    EV --> VER{"version 为空?"}
    VER -->|是| BM["BMCLAPI /optifine/versionList"]
    BM --> BMOK{"成功?"}
    BMOK -->|否| HT["抓取 optifine.net/downloads"]
    BMOK -->|是| SEL["取首个候选版本"]
    HT --> NVP["optifine_versions_for_page 按 mc 过滤"]
    NVP --> SEL
    VER -->|否| NORM["normalize_optifine_name"]
    NORM --> PREF["校验 OptiFine_{mc}_ 前缀"]
    SEL --> PREF
    PREF --> TOK["optifine_download_token 获取 x"]
    TOK --> DL["GET downloadx?f={name}.jar&x={token}"]
    DL --> SIZE{"<= 40MB?"}
    SIZE -->|否| ERR1["返回: OptiFine 安装器体积异常"]
    SIZE -->|是| CHK["verify_jar_contains('optifine/Installer.class')"]
    CHK --> OK{"通过?"}
    OK -->|否| ERR2["返回: JAR 不合法"]
    OK -->|是| CP["写出 installer.jar 与 AuroraOptiFineDriver.class"]
    CP --> JAVA["java -cp ... AuroraOptiFineDriver <game_dir>"]
    JAVA --> RUNTIME{"退出码=0?"}
    RUNTIME -->|否| ERR3["返回: 安装器退出码+日志"]
    RUNTIME -->|是| FINISH["finish_install -> update_instance_loader"]
    FINISH --> END(["返回 LoaderInstallResult"])
```

**图表来源**
- [loaders.rs:757-865](file://src-tauri/src/loaders.rs#L757-L865)
- [loaders.rs:1148-1160](file://src-tauri/src/loaders.rs#L1148-L1160)

**本节来源**
- [loaders.rs:757-865](file://src-tauri/src/loaders.rs#L757-L865)

### 版本号发现与归一化
- `optifine_versions_bmclapi` 请求 `https://bmclapi2.bangbang93.com/optifine/versionList`，解析为对象数组，按 `mcversion` 筛选，过滤 `patch` 中包含 `pre` 的预览版，再组合成 `OptiFine_{mc}_{kind}_{patch}` 后 reverse 降序返回；返回 `None` 表示整体失败。
- `optifine_names_from_page` 扫描 HTML 中所有 `adloadx?f=` 片段，提取 `name.jar` 经归一化后收集并去重。
- `optifine_versions_for_page(html, minecraft)` 在前者基础上再按 `OptiFine_<mc>_` 前缀过滤并 reverse。
- `normalize_optifine_name` 依次去除首尾空白、`.jar`、`preview_`、`/`。

```mermaid
flowchart LR
    IN["原始输入"] --> TRIM["trim()"]
    TRIM --> RJAR["移除后缀 '.jar'"]
    RJAR --> RPRE["移除前缀 'preview_'"]
    RPRE --> RSLASH["移除前导 '/'"]
    RSLASH --> OUT["归一化名"]
```

**图表来源**
- [loaders.rs:1155-1187](file://src-tauri/src/loaders.rs#L1155-L1187)
- [loaders.rs:1228-1237](file://src-tauri/src/loaders.rs#L1228-L1237)

**本节来源**
- [loaders.rs:1188-1237](file://src-tauri/src/loaders.rs#L1188-L1237)

### 令牌流程与下载
- 第一步：访问 `https://optifine.net/adloadx?f={name}.jar`，设置 `Referer=https://optifine.net/downloads`，从响应文本中查找字符串字面量 `downloadx?f={name}.jar&x=` 的位置，随后按 ASCII 十六进制字符连续读取得到 token。
- 第二步：发起 `https://optifine.net/downloadx?f={name}.jar&x={token}`，同时携带 `User-Agent=OPTIFINE_UA` 与 `Referer=https://optifine.net/adloadx?f={name}.jar`。
- 限制体积 `OPTIFINE_MAX_BYTES = 40 * 1024 * 1024`，超出即报错。
- JAR 合法性使用 `verify_jar_contains("optifine/Installer.class")`，内部先判 `PK` 魔数，再解压 zip 逐项比对条目。
- UA 常量与最大体积常量定义于同一模块顶部，便于统一维护。

**本节来源**
- [loaders.rs:1238-1266](file://src-tauri/src/loaders.rs#L1238-L1266)
- [loaders.rs:1267-1286](file://src-tauri/src/loaders.rs#L1267-L1286)
- [loaders.rs:1148-1151](file://src-tauri/src/loaders.rs#L1148-L1151)

### 自研驱动：AuroraOptiFineDriver
官方 OptiFine 安装器的 `main()` 默认指向 `.minecraft`，因此驱动通过反射在 classpath 上找到 `optifine.Installer`，构造实例并调用 `doInstall(File)`，从而把改动作用到用户实例目录。启动命令形如：

```
java -cp {installer.jar}:{AuroraOptiFineDriver.class} AuroraOptiFineDriver {game_dir}
```

该类由 `include_bytes!` 在编译期嵌入二进制资源，避免额外分发成本。

**本节来源**
- [AuroraOptiFineDriver.java:1-22](file://src-tauri/resources/AuroraOptiFineDriver.java#L1-L22)
- [loaders.rs:823-841](file://src-tauri/src/loaders.rs#L823-L841)

### 收尾与实例状态写入
- `finish_install` 调用 `find_installed_version` 在 `{game_dir}/versions` 下查找新生成的 OptiFine 版本目录，找不到则报“安装完成但未找到版本目录”，并附带尾部日志。
- 找到后由 `update_instance_loader` 更新 `loader_version`、`launch_version_id`，并把 `state` 置为 `ready`，然后序列化写回 instances 文件。

**本节来源**
- [loaders.rs:1426-1450](file://src-tauri/src/loaders.rs#L1426-L1450)
- [loaders.rs:1287-1300](file://src-tauri/src/loaders.rs#L1287-L1300)

### UA 与 Referer 要求
- 抓取 `optifine.net/downloads` 与 `optifine.net/adloadx` 时，通过 `optifine_get_text` 统一附加 `User-Agent: OPTIFINE_UA`，并在请求下载地址时附加 `Referer` 指向对应广告页。
- 常量 `OPTIFINE_UA` 位于模块顶层，便于集中维护。
- 这些头部是绕过官网反爬的关键，缺失会导致请求被拒绝。

**本节来源**
- [loaders.rs:248-270](file://src-tauri/src/loaders.rs#L248-L270)
- [loaders.rs:1148](file://src-tauri/src/loaders.rs#L1148)
- [loaders.rs:800-810](file://src-tauri/src/loaders.rs#L800-L810)

## 依赖分析
OptiFin e 安装依赖的外部实体如下：

| 组件 | 角色 | 位置 |
| --- | --- | --- |
| BMCLAPI `/optifine/versionList` | 首选版本列表(JSON)，过滤 preview | loaders.rs |
| `optifine.net/downloads` | 备选 HTML 源，反查链接 | loaders.rs |
| `optifine.net/adloadx?f={name}.jar` | 生成一次性 token | loaders.rs |
| `optifine.net/downloadx?f={name}.jar&x={token}` | 下载安装器 JAR | loaders.rs |
| `optifine.Installer.doInstall(File)` | 实际执行安装 | AuroraOptiFineDriver.java |
| 系统 JDK ≥ 8 | 执行上述类 | loaders.rs(java 路径发现) |
| zip 解析库 | 读取 JAR 内容 | loaders.rs |

```mermaid
graph TB
    subgraph "网络源"
        BM["BMCLAPI versionList"]
        DOWN["optifine.net/downloads HTML"]
        ADL["adloadx 令牌页"]
        DLX["downloadx 下载"]
    end
    subgraph "本地"
        DRV["AuroraOptiFineDriver.class"]
        INST["OptiFine installer.jar"]
    end

    BM --> 版本列表
    DOWN --> 版本列表
    版本列表 --> ADL
    ADL --> DLX
    DLX --> INST
    INST --> DRV
    DRV -->|"doInstall"| GAME["实例 versions/...json"]
```

**图表来源**
- [loaders.rs:757-865](file://src-tauri/src/loaders.rs#L757-L865)
- [loaders.rs:1188-1266](file://src-tauri/src/loaders.rs#L1188-L1266)
- [AuroraOptiFineDriver.java:1-22](file://src-tauri/resources/AuroraOptiFineDriver.java#L1-L22)

**本节来源**
- [loaders.rs:1188-1266](file://src-tauri/src/loaders.rs#L1188-L1266)

## 性能考虑
- 单次安装器子进程有 900 秒超时限制(`INSTALLER_ATTEMPER_TIMEOUT`)，防止官方安装器内部阻塞导致父进程永久挂起；超时会主动 kill 子进程并回传已有输出。
- 网络层统一走 `download_bytes_retry`，支持可重试下载，减轻瞬时抖动影响。
- JAR 内验证只做必要的 `optifine/Installer.class` 条目存在性检查，避免完整解压开销。
- 驱动类通过 `include_bytes!` 在编译期嵌入，免去运行时磁盘 I/O。
- 版本列表 BMCLAPI 优先，HTML 反查仅在失败时启用，降低不稳定源的调用频率。

**本节来源**
- [loaders.rs:87-104](file://src-tauri/src/loaders.rs#L87-L104)
- [loaders.rs:1148-1151](file://src-tauri/src/loaders.rs#L1148-L1151)

## 故障排查指南

| 问题现象 | 根因分析 | 解决方案 |
| --- | --- | --- |
| 官网反爬拦截 | 缺少 UA/Referer，或请求被判定为非浏览器行为 | 确保使用 `OPTIFINE_UA` 并带上 `Referer`，重试由 `download_bytes_retry` 自动处理 |
| token 过期或无效 | `adloadx` 生成的 `x={token}` 仅一次性有效，重复使用会被拒绝 | 每次下载都重新请求 `adloadx` 并解析最新 token，不要缓存 |
| 下载体积异常 | 收到错误响应体或重定向页面，大于 40MB | 检查响应头与 `Content-Length`；`verify_jar_contains` 会进一步判断是否为合法 ZIP |
| 驱动修改失败 | 安装器退出码非 0（缺原版 jar、Java 版本不符、权限不足） | 检查 `ensure_vanilla` 是否成功、JDK ≥ 8、`game_dir` 可写；查看返回的尾部日志定位 |
| OptiFine 与 ShadersMod 冲突 | 两者同时增强客户端渲染路径，可能导致着色器失效或崩溃 | 卸载其一（推荐保留 OptiFine）；或在创建/编辑实例时避免同时启用 ShadersMod |
| 未适配 Minecraft 版本 | 名称前缀不含 `OptiFine_<mc>_` | 使用 `optimize_optifine_version_by_game_version` 或通过 UI 选择的版本，不要手工拼接 |

**本节来源**
- [loaders.rs:757-865](file://src-tauri/src/loaders.rs#L757-L865)
- [loaders.rs:1155-1160](file://src-tauri/src/loaders.rs#L1155-L1160)
- [loaders.rs:1188-1237](file://src-tauri/src/loaders.rs#L1188-L1237)
- [lib.rs:3307](file://src-tauri/src/lib.rs#L3307)

## 结论
OptiFine 自动安装通过“BMCLAPI 优先 + 官网 HTML 回退”的版本发现策略、严格的令牌一次性流程、JAR 内容合法性校验与内置驱动的无缝改写，实现了对官方安装器的可靠封装。通过 UA/Referer 适配与重试机制，能在官网反爬环境下稳健工作；并通过超时保护、体积限制与详细的错误日志，使异常具备可操作性。对于常见的 OptiFine 与 ShadersMod 冲突问题，文档给出了清晰的解决方向。