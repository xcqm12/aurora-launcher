# 版本比较与 Release 发现

<cite>
**本文档引用的文件**
- [update.rs](file://src-tauri/src/update.rs)
- [lib.rs](file://src-tauri/src/lib.rs)
- [build.rs](file://src-tauri/build.rs)
- [Cargo.toml](file://src-tauri/Cargo.toml)
- [tauri.conf.json](file://src-tauri/tauri.conf.json)
- [build-variant.mjs](file://scripts/build-variant.mjs)
- [api.ts](file://src/api.ts)
- [App.tsx](file://src/App.tsx)
</cite>

## 目录

1. [引言](#引言)
2. [项目结构与入口链路](#项目结构与入口链路)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [详细组件分析](#详细组件分析)
6. [依赖关系分析](#依赖关系分析)
7. [性能与安全考量](#性能与安全考量)
8. [故障排查指南](#故障排查指南)
9. [结论](#结论)

## 引言

本章节聚焦 Aurora 启动器的在线更新能力：用户在「设置→关于」界面点击「检查更新」后，前端通过 Tauri 命令调用 `update.rs`；后端请求 GitHub 最新版本 Release、解析 JSON、按「平台 + 架构 + 发行变体」三要素筛选匹配资产、执行四段版本号全量比较，并返回当前版本、最新版本、是否可升级、Release 说明和可用安装包列表。下载过程支持断点续传与 SHA256 校验；安装版由安装器完成替换，Linux 经 pkexec 授权后由 apt/dpkg 或 dnf/rpm 完成安装，macOS 仅返回手动安装提示。

需要特别指出：仓库中并未实现问题陈述中提到的 `AURORA_VERSION` / `AURORA_BUILD_TIMESTAMP` 注入逻辑；实际使用的构建期环境变量是 `AURORA_BUILD_VERSION`（由 `option_env!` 在运行时读取）以及编译期常量 `CARGO_PKG_VERSION`。同时，`pre-release` 字段不会被用于控制发布可见性，真正的筛选依据是 `AURORA_REGION_LOCK` 所决定的变体关键词，以及 `classify_asset()` 推断出的平台、架构与形态。

## 项目结构与入口链路

更新功能由前端调用层、Tauri 命令层、HTTP 封装层和构建环境注入共同组成。前端 `api.ts` 中的 `checkForUpdate` 方法将命令名绑定为 `check_for_update`，UI 通过它发起检查；Rust 侧 `update.rs` 将该方法注册为 Tauri 命令并对外暴露数据模型。`lib.rs` 负责把五个更新相关命令挂载到 Tauri 上下文中，并提供 `http_client`、`http_client_long`、`github_api_request`、`github_public_request`、`send_github_request`、`region_lock_enabled` 等共享能力。

```mermaid
flowchart TD
    UI["设置 → 关于<br/>「检查更新」按钮"] --> API["api.ts: checkForUpdate()"]
    API --> Tauri["Tauri invoke(\"check_for_update\")"]
    Tauri --> Cmd["update.rs: check_for_update()"]
    Cmd --> Version["build_version()"]
    Cmd --> Send["send_github_request()"]
    Send --> Public["github_public_request()"]
    Public --> GHAPI["GitHub Releases API"]
    GHAPI --> JSON["tag_name / body / assets"]
    JSON --> Classify["classify_asset()"]
    Classify --> Filter["platform==host_platform()<br/>arch==host_arch()<br/>kind!=unknown"]
    Filter --> Compare["version_newer()"]
    Compare --> Result["UpdateCheck"]
    Cmd --> Mirror["update_source_order()"]
    Mirror -->|探测成功| Source1["分发站镜像"]
    Mirror -->|失败| Source2["GitHub 原始源"]
    Source1 --> Download["download_update()"]
    Source2 --> Download
    Download --> Apply["apply_update() / apply_portable_update()"]
    Apply --> Dir["data_dir/app_data/updates/"]
    Dir --> Reboot["重启启动器"]
```

**图表来源**
- [api.ts:350-360](file://src/api.ts#L350-L360)
- [App.tsx:3600-3615](file://src/App.tsx#L3600-L3615)
- [update.rs:1-15](file://src-tauri/src/update.rs#L1-L15)
- [update.rs:100-205](file://src-tauri/src/update.rs#L100-L205)
- [update.rs:450-520](file://src-tauri/src/update.rs#L450-L520)
- [lib.rs:346-430](file://src-tauri/src/lib.rs#L346-L430)

**本节来源**
- [api.ts:350-360](file://src/api.ts#L350-L360)
- [App.tsx:3600-3615](file://src/App.tsx#L3600-L3615)
- [update.rs:1-15](file://src-tauri/src/update.rs#L1-L15)
- [lib.rs:348-430](file://src-tauri/src/lib.rs#L348-L430)

## 核心组件

更新模块以五个导出结构和多个辅助判断函数为中心：

| 类型 | 位置 | 用途 |
|---|---|---|
| `UpdateAsset` | `update.rs` | 单个安装包的名称、下载地址、大小、可选 SHA256 与 `kind` |
| `UpdateCheck` | `update.rs` | 一次更新检查的完整响应 |
| `UpdateDownload` | `update.rs` | 下载完成后的本地路径、哈希与字节数 |
| `UpdateProgress` | `update.rs` | 流式推送至前端的进度事件 |
| `AssetInfo` | `update.rs` | 内部结构，保存资产推断出的平台、架构与 `kind` |
| `build_version()` | `update.rs` | 取 `AURORA_BUILD_VERSION`，回退 `CARGO_PKG_VERSION` |
| `parse_version()` | `update.rs` | 按 `.` 分段解析为非负整数 |
| `version_newer()` | `update.rs` | 四段版本号逐段比较 |
| `sha256_for_asset()` | `update.rs` | 从 `SHA256SUMS.txt` 匹配文件名 |
| `classify_asset()` | `update.rs` | 由资产文件名推断 `platform` / `arch` / `kind` |
| `infer_platform()` | `update.rs` | 按扩展名与关键字映射目标平台 |
| `infer_arch()` | `update.rs` | 按关键字映射 CPU 架构，未标注时默认 `x64` |
| `host_platform()` | `update.rs` | 当前系统平台（`windows` / `linux` / `macos`） |
| `host_arch()` | `update.rs` | 当前 CPU 架构（`x64` / `arm64` / `x86` / `arm`） |
| `installer_kind_supported()` | `update.rs` | 判断安装包形态是否在对应平台上受支持 |
| `portable_kind_supported()` | `update.rs` | 判断便携包形态是否在对应平台上受支持 |
| `installer_kind_hint()` | `update.rs` | 根据平台生成缺失安装包时的中文提示 |
| `portable_kind_hint()` | `update.rs` | 根据平台生成缺失便携包时的中文提示 |
| `validate_update_package()` | `update.rs` | 校验路径位于更新目录且文件格式可识别 |
| `validate_update_installer()` | `update.rs` | 校验为当前系统的安装版（setup / deb / rpm） |
| `validate_update_portable()` | `update.rs` | 校验为当前系统的便携版（portable / AppImage） |
| `check_for_update()` | `update.rs` | 请求最新 Release、过滤变体、按平台架构筛选、组装结果 |
| `download_update()` | `update.rs` | 校验域名与文件名、多源回退下载、校验哈希 |
| `apply_update()` | `update.rs` | 运行安装包并退出主进程 |
| `apply_portable_update()` | `update.rs` | 用 `.new` 临时文件配合替换助手完成自替换 |

`build_version()` 优先使用构建时注入的 `AURORA_BUILD_VERSION`，去除首字符 `v`，为空时再使用编译期常量 `CARGO_PKG_VERSION`。这种设计保证了 CI 打 tag 时用 tag 版本参与比较，避免大版本号不变、小版本持续递增时被错误地判定为“已是最新”。

`parse_version()` 对非数字片段容错为 `0`，从而兼容 `v0.7.3`、`0.7.3`、`0.7` 等多种写法。`version_newer()` 比较时按左对齐补零，因此 `0.7.2 > 0.7.1.9`、`0.7.1.9 > 0.7.1.8` 均能正确得出新更结论，相等时返回假。

**本节来源**
- [update.rs:20-75](file://src-tauri/src/update.rs#L20-L75)
- [update.rs:206-260](file://src-tauri/src/update.rs#L206-L260)
- [update.rs:520-660](file://src-tauri/src/update.rs#L520-L660)
- [update.rs:720-760](file://src-tauri/src/update.rs#L720-L760)

## 架构总览

更新流程跨越前端、Tauri IPC、外部 HTTP 和网络资源四类参与者。其中资产筛选新增了对平台、架构与安装包形态三键位的同时匹配，并对 Linux 增加了自动安装与 macOS 的手动安装分支。

```mermaid
graph TB
    subgraph Frontend["前端"]
        About["关于页面"]
        Button["检查更新按钮"]
        Store["状态 store"]
    end

    subgraph Tauri["Tauri Rust 后端"]
        CheckCmd["check_for_update()"]
        DownloadCmd["download_update()"]
        ApplyCmd["apply_update()"]
        PortableCmd["apply_portable_update()"]
        BuildVer["build_version()"]
        Compare["version_newer()"]
        SumMatcher["sha256_for_asset()"]
        Classify["classify_asset()"]
        InferPlat["infer_platform()"]
        InferArch["infer_arch()"]
        HostInfo["host_platform() / host_arch()"]
        SourceOrder["update_source_order()"]
    end

    subgraph Network["外部服务"]
        Releases["GitHub Releases API"]
        Assets["assets.download_url"]
        Sums["SHA256SUMS.txt"]
        Mirror["分发站镜像"]
    end

    subgraph Disk["本地磁盘"]
        Updates["data_dir/updates/"]
        Installer[".exe / .deb / .rpm"]
        Portable[".exe / .AppImage"]
        Old["*.old 备份"]
        Part[".part"]
    end

    About --> Button
    Button --> Store
    Store --> CheckCmd
    CheckCmd --> BuildVer
    CheckCmd --> Releases
    Releases --> Sums
    Releases --> Assets
    Assets --> Classify
    Classify --> InferPlat
    Classify --> InferArch
    CheckCmd --> HostInfo
    InferPlat --> Filter{"platform == host_platform() ?"}
    InferArch --> Filter
    HostInfo --> Filter
    Filter -->|"三者都匹配"| Assets
    Sums --> SumMatcher
    Assets --> DownloadCmd
    DownloadCmd --> SourceOrder
    SourceOrder --> Mirror
    SourceOrder --> Releases
    Mirror --> Downloads["下载"]
    Releases --> Downloads
    Downloads --> Updates
    Updates --> Installer
    Updates --> Portable
    Portable --> Old
    ApplyCmd --> Installer
    PortableCmd --> Portable
    CheckCmd --> Compare
    ApplyCmd --> Store
```

**图表来源**
- [update.rs:100-205](file://src-tauri/src/update.rs#L100-L205)
- [update.rs:450-520](file://src-tauri/src/update.rs#L450-L520)
- [lib.rs:346-430](file://src-tauri/src/lib.rs#L346-L430)
- [App.tsx:3600-3655](file://src/App.tsx#L3600-L3655)

## 详细组件分析

### 更新检查触发链

用户从设置页面的关于页触发检查，最终进入 `check_for_update()`。该命令依次执行以下步骤：

1. 用 `crate::http_client(&app)` 取得共享网络客户端；
2. 通过 `send_github_request(&client, LATEST_RELEASE_API)` 请求 `https://api.github.com/repos/xcqm12/aurora-launcher/releases/latest`；
3. 如果 HTTP 非成功码则直接返回 "GitHub 返回 HTTP <状态>"；
4. 将响应体解析为 JSON；
5. 取出 `tag_name`，去空白并去掉首字符 `v` 后仍为空时报错；
6. 通过 `build_version()` 得到当前版本；
7. 取出 `html_url` 作为发布页地址；
8. 截取 `body` 的前 1500 个字符作为更新说明；
9. 根据 `crate::region_lock_enabled()` 决定筛选标准：国内受限版筛选含 `cn-restricted` 的资产，否则筛选 `standard`；
10. 遍历 `assets`，先收集 `SHA256SUMS.txt` 的下载地址并用独立请求加载全文；
11. 保留同时满足三项条件的资产：文件名包含变体关键词、且 `info.platform == host_platform()`、且 `info.arch == host_arch()`、且 `info.kind != KIND_UNKNOWN`；
12. 为每个资产从 `SHA256SUMS.txt` 查找对应行并提取 64 位十六进制哈希；
13. 调用 `version_newer(&latest, &current)` 判断是否有新版本；
14. 返回 `UpdateCheck`。

前端收到结果后显示差异提示文案：有新版本时提示具体目标版本和当前版本，否则提示已是最新版本。下载阶段通过事件 `update-progress` 推送 `filename`、已下载字节和总字节。

**本节来源**
- [update.rs:100-196](file://src-tauri/src/update.rs#L100-L196)
- [update.rs:300-360](file://src-tauri/src/update.rs#L300-L360)
- [api.ts:357](file://src/api.ts#L357)
- [App.tsx:3606-3612](file://src/App.tsx#L3606-L3612)
- [App.tsx:3647-3655](file://src/App.tsx#L3647-L3655)

### 跨平台资产筛选（平台 + 架构 + 发行变体）

资产的「平台 + 架构 + 发行形态」全部由文件名推断，不再依赖任何外部元数据。核心入口是 `classify_asset(name)`，它会先把文件名转成小写，然后依次判断扩展名与关键字，确定 `kind`；最后把平台交给 `infer_platform()`、架构交给 `infer_arch()` 填充。

资产分类由四个判断维度驱动：

| 判断维度 | 判定依据 | 取值 | 数据来源 |
|---|---|---|---|
| 发行变体 | 文件名是否包含 `standard` 或 `cn-restricted` | 由 `region_lock_enabled()` 决定本次筛选关键词 | `update.rs` |
| 平台 | 扩展名或文件名关键字 | `windows` / `linux` / `macos` / `""` | `infer_platform()` |
| 架构 | 文件名关键字 | `arm64` / `x64` / `x86` / `x64(默认)` | `infer_arch()` |
| 形态 | 扩展名与内置关键字 | `setup` / `portable` / `appimage` / `deb` / `rpm` / `dmg` / `archive` / `unknown` | `classify_asset()` |

`infer_platform()` 的判定优先级如下：

| 判定顺序 | 条件 | 返回 |
|---|---|---|
| 1 | 以 `.exe` 或 `.msi` 结尾 | `windows` |
| 2 | 以 `.appimage`、`.deb` 或 `.rpm` 结尾 | `linux` |
| 3 | 以 `.dmg` 或 `.pkg` 结尾 | `macos` |
| 4 | 文件名包含 `windows` | `windows` |
| 5 | 文件名包含 `linux` | `linux` |
| 6 | 文件名包含 `macos`、`osx` 或 `darwin` | `macos` |
| 7 | 以上都不匹配 | 空字符串（不参与后续筛选） |

`infer_arch()` 只识别三类标记，其余一律回退到 `x64`：

| 判定顺序 | 条件 | 返回 |
|---|---|---|
| 1 | 包含 `arm64` 或 `aarch64` | `arm64` |
| 2 | 包含 `x64`、`x86_64` 或 `amd64` | `x64` |
| 3 | 包含 `x86`、`i686` 或 `i386` | `x86` |
| 4 | 以上都不匹配 | `x64` |

`classify_asset()` 把上述两项组合为 `AssetInfo { platform, arch, kind }`。所有已知归档形式（`.tar.gz` / `.tgz` / `.tar.xz` / `.zip`）统一归为 `archive`，其他未知扩展统一归为 `unknown`——这是被过滤掉的关键标志。

`check_for_update()` 在遍历资产前先通过 `host_platform()` 与 `host_arch()` 采集本机信息：

- `host_platform()` 直接取自 `std::env::consts::OS`，结果为 `windows` / `linux` / `macos` 之一；
- `host_arch()` 将 `x86_64` 归一化为 `x64`、`aarch64` 归一化为 `arm64`、`x86` 与 `arm` 原样返回，其它值透传。

随后在循环内对每个资产调用 `classify_asset(&name)`，仅当以下四条全部成立时才加入候选列表：

1. `name.contains(variant)` —— 文件名含 `standard` 或 `cn-restricted`，与区域锁变体一致；
2. `info.platform == platform` —— 平台必须与本机完全相同；
3. `info.arch == arch` —— 架构必须与本机完全相同；
4. `info.kind != KIND_UNKNOWN` —— 未知安装包形态一律拒绝。

这意味着无头元数据的归档制品不会被误当作可直接运行的安装包，而 Linux 下会同时输出 `.deb`、`.rpm`、`.AppImage`（同变体同架构），为后续选择留出空间。

安装与替换路径也复用这套推断：`validate_update_installer()` 只放行 `(setup, windows)`、`(deb, linux)`、`(rpm, linux)`；便携更新分支通过 `portable_kind_supported()` 放行 `(portable, windows)` 与 `(appimage, linux)`。两者均以主机平台和推断结果双重约束，macOS 既不走安装器也不走便携自替换。

```mermaid
flowchart TD
    Name["资产文件名"] --> Lower["转小写"]
    Lower --> Ext{"扩展名？"}
    Ext -->|.exe| EXE{"含 setup ?"}
    EXE -->|是| KS["KIND_SETUP"]
    EXE -->|否| KP["KIND_PORTABLE"]
    Ext -->|.msi| KM["KIND_SETUP"]
    Ext -->|.appimage| KA["KIND_APPIMAGE"]
    Ext -->|.deb| KD["KIND_DEB"]
    Ext -->|.rpm| KR["KIND_RPM"]
    Ext -->|.dmg / .pkg| KDM["KIND_DMG"]
    Ext -->|tar.gz / tgz / tar.xz / zip| KAR["KIND_ARCHIVE"]
    Ext -->|其他| KU["KIND_UNKNOWN"]

    Lower --> Plat["infer_platform()"]
    Lower --> Arch["infer_arch()"]
    Plat --> Info["AssetInfo { platform, arch, kind }"]
    Arch --> Info
    KS --> Info
    KP --> Info
    KM --> Info
    KA --> Info
    KD --> Info
    KR --> Info
    KDM --> Info
    KAR --> Info
    KU --> Info

    Info --> Check{"platform == host_platform()<br/>&& arch == host_arch()<br/>&& kind != unknown"}
    Check -->|是| Keep["加入 UpdateAsset.assets"]
    Check -->|否| Drop["丢弃"]
```

**图表来源**
- [update.rs:101-205](file://src-tauri/src/update.rs#L101-L205)
- [update.rs:311-360](file://src-tauri/src/update.rs#L311-L360)

**本节来源**
- [update.rs:101-205](file://src-tauri/src/update.rs#L101-L205)
- [update.rs:311-360](file://src-tauri/src/update.rs#L311-L360)

### GitHub Release 拉取与 JSON 解析

模块固定访问 `/releases/latest`，并由 `send_github_request()` 统一处理认证与限流降级：无令牌时直接匿名请求；有令牌时附带 `Authorization` 头；若服务器返回 401 则自动改用匿名请求重试，避免因本地配置了失效令牌而导致整个检查失败。

JSON 字段采用安全取值策略：任意字段缺失都不会抛异常，只落到空字符串、空数组或 `0`。

| JSON 字段 | 解析方式 | 缺失行为 |
|---|---|---|
| `tag_name` | 取字符串、去空白、去掉首字符 `v` | 为空时返回错误 "Release 响应缺少 tag_name" |
| `html_url` | 取字符串 | 落空字符串 |
| `body` | 取字符串并截 1500 字符 | 落空字符串 |
| `assets` | 取数组 | 资产列为空 |
| `name` | 字符串字段 | 落空字符串 |
| `browser_download_url` | 字符串字段 | 空 URL 不参与筛选 |
| `size` | 数字字段，缺失回退 `0` | — |
| `prerelease` | 布尔字段 | 不用于跳过比较，仅作为描述参考 |

`SHA256SUMS.txt` 被当作普通二进制资产处理：当某个资产名为 `SHA256SUMS.txt` 时记录其 `browser_download_url`，随后用独立请求加载全文；每行用首个空格切分，要求哈希长度为 64 且全部为十六进制字符，匹配成功后才写入资产。这种宽松解析方式能够容忍 Windows 上常见的 `\r\n` 与多个连续空格。

### 四段版本号全量比较算法

`version_newer()` 的实现遵循"逐段、左对齐、缺位补零"规则，不区分主/次/修订/预发布语义字段，因此把 `v0.7.1.9` 视作长度为 4 的数字序列，而 `v0.7.2` 视为长度 3 且末位补零。比较优先级依次为：

| 比较顺序 | 含义 | 示例 |
|---|---|---|
| 第 1 段 | 最高位 | `0.8.0` 大于所有 `0.7.x` |
| 第 2 段 | 次高位 | `0.7.2` 大于 `0.7.1.9` |
| 第 3 段 | 第三位 | `0.7.1.10` 大于 `0.7.1.9` |
| 第 4 段及以下 | 更低有效段 | 逐段继续比较 |
| 长度不一致 | 右侧补 `0` | `0.7.2` 等价于 `0.7.2.0` |
| 全部相同 | 返回 false | 当前等于最新版本 |

该算法天然忽略标签前的 `v`，并把字母或符号等非数字片段按 `0` 处理，便于兼容历史产物命名。由于未实现真正的语义化预发布比较（如 `rc1 < stable`），预发布标记仍以纯文本参与数字比较；例如 `1.0.0-alpha` 的非数字部分会被归零，排序结果取决于各段数值大小。

```mermaid
flowchart TD
    Start(["传入 candidate、current"]) --> A["分别调用 parse_version()"]
    A --> B["取两段长度的最大值作为循环次数"]
    B --> C["索引 i 逐段比较"]
    C --> D{"候选段 ≠ 当前段？"}
    D -->|"是"| E["返回 candidate[i] > current[i]"]
    D -->|"否"| F{"是否已到末尾？"}
    F -->|"否"| G["i ← i + 1"]
    G --> C
    F -->|"是"| H["返回 false"]
```

**图表来源**
- [update.rs:56-72](file://src-tauri/src/update.rs#L56-L72)

**本节来源**
- [update.rs:50-75](file://src-tauri/src/update.rs#L50-L75)
- [update.rs:120-196](file://src-tauri/src/update.rs#L120-L196)

### 当前运行版本来源与注入耦合

运行版本并非来自 `AURORA_VERSION` 或 `AURORA_BUILD_TIMESTAMP`，而是由以下两个来源提供：

| 来源 | 读取方式 | 作用位置 |
|---|---|---|
| `AURORA_BUILD_VERSION` | 构建期的 `option_env!`，运行时去空白、去掉首字符 `v` | `build_version()` |
| `CARGO_PKG_VERSION` | 编译期常量，来源于 `src-tauri/Cargo.toml` 中的 `version = "0.7.3"` | `build_version()` 回退、`launcher_user_agent()` |
| `AURORA_REGION_LOCK` | 构建期 `option_env!` | `region_lock_enabled()`、`build-variant.mjs` |
| `AURORA_GITHUB_TOKEN` | 优先运行时 `std::env::var`，其次 `option_env!` | `github_api_token()` |
| `productVersion` | `tauri.conf.json` 中的 `version` | 应用元信息 |

构建脚本 `build-variant.mjs` 通过 Node 子进程调用 TypeScript、Vite 与 Tauri CLI：当变体为 `cn` 时设置 `AURORA_REGION_LOCK=CN`、切换输出目录为 `target/cn`，并追加 `--config src-tauri/tauri.cn.conf.json`。`Cargo.toml` 中的 `build-dependencies` 引用 `tauri-build = { version = "2" }`，允许 `build.rs` 通过 `println!("cargo:rerun-if-env-changed=...")` 让构建系统感知环境变量变化并强制重新编译。这一点至关重要：CI 在打 tag 时设置 `AURORA_BUILD_VERSION`，如果 Rust 缓存命中旧对象，就必须重新编译才能拿到新版号；否则在线更新会比较过期常量，始终报告无更新。

需要注意，当前 `build.rs` 仅声明了 `AURORA_BUILD_VERSION` 与 `AURORA_REGION_LOCK` 的重建钩子；若引入 `AURORA_VERSION` 或 `AURORA_BUILD_TIMESTAMP`，应一并加入，否则同样会出现缓存命中导致比对落后。

```mermaid
sequenceDiagram
    participant Dev as "CI / 开发终端"
    participant Variant as "build-variant.mjs"
    participant Cargo as "Cargo / tauri-build"
    participant Rust as "build.rs"
    participant Lib as "update.rs"

    Dev->>Variant: 传入 cn 或 standard
    Variant->>Variant: 设置 AURORA_REGION_LOCK
    Variant->>Cargo: tauri build
    Cargo->>Rust: 调用 build.rs
    Rust->>Rust: rerun-if-env-changed
    Rust->>Cargo: tauri_build::build()
    Cargo->>Lib: 编译带 option_env! 的代码
    Lib->>Lib: AURORA_BUILD_VERSION 或 CARGO_PKG_VERSION
    Note over Lib: 运行期调用 build_version()
```

**图表来源**
- [build-variant.mjs:1-39](file://scripts/build-variant.mjs#L1-L39)
- [build.rs:1-7](file://src-tauri/build.rs#L1-L7)
- [update.rs:46-52](file://src-tauri/src/update.rs#L46-L52)
- [Cargo.toml:10-12](file://src-tauri/Cargo.toml#L10-L12)

**本节来源**
- [build-variant.mjs:1-39](file://scripts/build-variant.mjs#L1-L39)
- [build.rs:1-7](file://src-tauri/build.rs#L1-L7)
- [update.rs:46-52](file://src-tauri/src/update.rs#L46-L52)
- [lib.rs:363-390](file://src-tauri/src/lib.rs#L363-L390)
- [lib.rs:404-410](file://src-tauri/src/lib.rs#L404-L410)
- [Cargo.toml:1-12](file://src-tauri/Cargo.toml#L1-L12)
- [tauri.conf.json:1-8](file://src-tauri/tauri.conf.json#L1-L8)

### 更新请求与响应示例

#### 请求

更新检查固定请求最新版本，并带上 User-Agent 与 JSON Accept 头。配置 GitHub 令牌后还会附加认证头，以避开匿名限流。

| 项目 | 内容 |
|---|---|
| 方法 | `GET` |
| URL | `https://api.github.com/repos/xcqm12/aurora-launcher/releases/latest` |
| `User-Agent` | `AuroraLauncher/<CARGO_PKG_VERSION>` |
| `Accept` | `application/vnd.github+json` |
| `Authorization` | 仅当存在 `AURORA_GITHUB_TOKEN` 时添加 |

对于安装程序实际下载地址，会额外拉取 `SHA256SUMS.txt`。资产链接通常形如 `https://github.com/xcqm12/aurora-launcher/releases/download/<tag>/<文件名>`。

#### 响应结构

| 字段 | 类型 | 必需性 | 说明 |
|---|---|---|---|
| `tag_name` | `string` | 必选 | 最新发行标签，例如 `v0.7.3` |
| `html_url` | `string` | 可选 | 发布说明页面地址 |
| `body` | `string` | 可选 | Markdown 正文，截取 1500 字符展示 |
| `created_at` | `string` | 可选 | ISO 时间戳，用于发布顺序参考 |
| `prerelease` | `boolean` | 可选 | 是否为预发布版本 |
| `assets` | `array` | 可选 | 下载资产列表 |

`assets` 中每个元素至少包含：

| 字段 | 类型 | 说明 |
|---|---|---|
| `name` | `string` | 文件名，例如 `Aurora-Launcher-0.7.3-standard-setup.exe` |
| `browser_download_url` | `string` | 浏览器直接下载地址 |
| `size` | `integer` | 字节数 |

服务端返回的 `prerelease` 标志未被用于跳过比较，真正影响筛选的是资产文件名是否包含所选变体标记，以及 `classify_asset()` 推断出的平台、架构与形态是否与本机一致。此外，后端在返回给前端之前会把 `sha256` 补充到对应的 `UpdateAsset` 中，因此响应的 `assets[n]` 可能携带额外的 `sha256` 字段。

```mermaid
classDiagram
    class UpdateAsset {
        +String name
        +String url
        +u64 size
        +Option~String~ sha256
        +String kind
    }

    class AssetInfo {
        +&str platform
        +&str arch
        +&str kind
    }

    class UpdateCheck {
        +String current
        +String latest
        +bool update_available
        +String release_url
        +String notes
        +Vec~UpdateAsset~ assets
    }

    class UpdateDownload {
        +String path
        +String sha256
        +u64 size
    }

    class UpdateProgress {
        +String filename
        +u64 downloaded
        +u64 total
    }

    UpdateCheck "1" o--> "*" UpdateAsset : "包含"
    UpdateAsset "1" --> "1" AssetInfo : "由 classify_asset() 推导"
```

**图表来源**
- [update.rs:20-45](file://src-tauri/src/update.rs#L20-L45)
- [update.rs:116-205](file://src-tauri/src/update.rs#L116-L205)

### 下载、校验与安装

`download_update()` 首先验证资产 URL 必须属于官方 GitHub Release 域名或 GitHub 对象存储，防止本地配置文件中的恶意地址落盘。随后对资产名做白名单清洗，只保留 ASCII 字母、数字、连字符、点和下划线，并要求不以点开头。

下载目标位于 `data_dir/app_data/updates/`，首次会创建该目录。下载前先清理该目录下除自身以外的所有遗留文件，以避免上一轮残留的中间态产物干扰。

多源下载策略由 `update_source_order()` 决定：先向 `https://aurora.qlm.org.cn/download/<asset_name>` 发起一个 `Range: bytes=0-0` 的轻量探测请求，超时上限为 5 秒；探测成功说明镜像可用，则返回 `[镜像源, GitHub]`，否则返回 `[GitHub, 镜像源]`。这意味着镜像端可靠时优先走内网直连，镜像不可达时回退到 GitHub，另一端始终作为兜底。镜像下载的上限尝试次数为 2 次（`UPDATE_MIRROR_ATTEMPTS`），最后一个源（GitHub）仍是默认的 5 次（`UPDATE_ATTEMPTS`）。

下载流程细节：

1. 删除上一轮的 `.part` 和相关临时产物；
2. 使用专用长超时客户端，默认整体超时 600 秒；
3. 单文件大小上限 512 MiB；
4. 镜像源最多重试 2 次、GitHub 最多重试 5 次；
5. 发送 `Range` 支持断点续传；
6. 服务器返回 416 表示起点越界，丢弃 `.part` 从头重下；
7. 服务器返回 200 但已有接收进度时表示不支持 Range，丢弃 `.part` 全量下载；
8. 流式计算 SHA256；
9. 完成后与 `SHA256SUMS.txt` 中的期望值比较；
10. 校验通过后把 `.part` 重命名为最终安装包。

`apply_update()` 再次校验目标路径必须在更新目录内，并根据 `installer_kind_supported(kind, host_platform())` 判断是否走安装器路径：Windows 静默 NSIS（参数 `/S /R`）、Linux 经 pkexec 授权后用 dpkg/apt-get 或 rpm/dnf 安装；macOS 分支返回错误 "当前系统暂不支持自动安装更新，请手动安装下载的更新包"。同时检测便携版：Windows exe / Linux AppImage 由启动器自身带参数拉起替换助手，先复制为 `<程序>.new`、再把原程序改为 `<程序>.old` 备份，新版顶替原位后自动拉起，旧文件在下次启动时清理。无法自动更新的便携版会提示退出后手动替换。

```mermaid
sequenceDiagram
    participant UI as "前端"
    participant Cmd as "download_update()"
    participant Guard as "域名与文件名校验"
    participant Src as "update_source_order()"
    participant Down as "下载核心"
    participant Hash as "SHA256"
    participant FS as "updates 目录"
    participant Inst as "apply_update()"

    UI->>Cmd: 传入资产 name/url/size/sha256
    Cmd->>Guard: 检查 URL 白名单
    Guard-->>Cmd: 通过或报错
    Cmd->>Src: 探测分发站镜像
    Src-->>Cmd: [镜像, GitHub] 或 [GitHub, 镜像]
    Cmd->>FS: 清理旧临时文件
    Cmd->>Down: 开始分段下载
    Down->>Hash: 边写边哈希
    Hash-->>Down: 实时摘要
    Down-->>Cmd: (字节数, 摘要)
    Cmd->>Hash: 比对期望 SHA256
    alt 不匹配
        Cmd->>FS: 删除 part 与目标文件
        Cmd-->>UI: 返回错误
    else 匹配
        Cmd->>FS: 重命名为最终安装包
        Cmd-->>UI: 成功
        UI->>Inst: 传入安装路径
        Inst->>Inst: 校验 installer/portable kind
        Inst-->>UI: 静默执行并按平台安装或替换
    end
```

**图表来源**
- [update.rs:200-260](file://src-tauri/src/update.rs#L200-L260)
- [update.rs:450-520](file://src-tauri/src/update.rs#L450-L520)
- [update.rs:520-600](file://src-tauri/src/update.rs#L520-L600)
- [update.rs:720-760](file://src-tauri/src/update.rs#L720-L760)

**本节来源**
- [update.rs:200-430](file://src-tauri/src/update.rs#L200-L430)
- [update.rs:450-520](file://src-tauri/src/update.rs#L450-L520)
- [update.rs:520-660](file://src-tauri/src/update.rs#L520-L660)

### 错误处理策略与前端提示

| 场景 | 后端处理方式 | 返回给前端的文案 |
|---|---|---|
| 无网络连接 | `send_github_request()` 包装底层错误 | "无法访问 GitHub：<原始错误>" |
| GitHub 限流 | HTTP 非成功码 | "GitHub 返回 HTTP <状态码>" |
| JSON 非法 | 解析失败 | "Release 响应解析失败：<原始错误>" |
| 缺少 `tag_name` | 显式失败 | "Release 响应缺少 tag_name" |
| 资产为空列表 | 不进行哈希匹配 | `assets` 为空数组，`update_available` 仅由版本号决定 |
| `SHA256SUMS.txt` 下载失败 | 忽略该行，继续处理其他资产 | 仍返回可用资产 |
| 资产 URL 不在白名单 | 立即失败 | "更新下载地址不在官方 Release 域名内" |
| 资产名非法 | 立即失败 | "非法的更新文件名" |
| 下载超过 512 MiB | 中断并结束 chunk 循环 | "更新文件超过 512 MiB 安全上限" |
| 连续多次都失败 | 累积最后一次错误 | "更新下载失败（已尝试 N 次）：<最后错误>" |
| SHA256 不匹配 | 删除 `.part` 与目标文件 | "更新文件 SHA256 校验失败（期望…，实际…）" |
| 目标文件不是受支持的 kind | 拒绝 | 见下方各分支文案 |
| 无法启动安装包 | 返回错误 | "无法启动更新安装包：<原始错误>" |
| Linux 没有 pkexec | 提前返回 | "未找到 pkexec（polkit），无法弹出系统授权；请手动安装下载的更新包" |
| macOS 走安装器路径 | 返回错误 | "当前系统暂不支持自动安装更新，请手动安装下载的更新包" |
| 便携版不是 AppImage | 返回错误 | "当前程序不是 AppImage 便携版，请改用 deb / rpm 安装包更新" |

资产推断层面的差异体现在平台/架构不匹配与未知 `kind` 上：当资产的平台、架构或形态与本机不符时，该资产直接跳过，不会出现在 `UpdateCheck.assets` 中，也不会向用户上报错误；只有所有条件全部满足才会列入。这解释了为什么某些 Release 在其他机器上能看到更多安装包。

当前代码未针对"全球网络不可达"单独给出离线提示，用户看到的是统一的 "无法访问 GitHub Release" 错误。建议在前端统一捕获 `checkForUpdate()` 的错误，并显示中文提示：网络连接、GitHub 不可达、接口限流、最新发布信息缺失等分支。

前端已有的提示集中在成功分支：有新版本时提示 `发现新版本 v{latest}（当前 v{current}）`，否则提示 `已是最新版本 v{current}`。下载过程中通过监听 `update-progress` 显示 `filename`、已下载和总计字节，用于渲染下载进度条。

**本节来源**
- [update.rs:107-196](file://src-tauri/src/update.rs#L107-L196)
- [update.rs:200-260](file://src-tauri/src/update.rs#L200-L260)
- [update.rs:316-430](file://src-tauri/src/update.rs#L316-L430)
- [update.rs:520-600](file://src-tauri/src/update.rs#L520-L600)
- [update.rs:720-760](file://src-tauri/src/update.rs#L720-L760)
- [App.tsx:3606-3612](file://src/App.tsx#L3606-L3612)
- [App.tsx:3647-3655](file://src/App.tsx#L3647-L3655)

## 依赖关系分析

更新模块依赖于 Tauri 上下文、HTTP 库、序列化、密码杂凑库和文件系统能力；这些依赖体现在包定义中。

```mermaid
graph LR
    Update["update.rs"] --> Tauri["tauri AppHandle / Emitter"]
    Update --> Serde["serde / serde_json"]
    Update --> Sha2["sha2 :: Sha256"]
    Update --> Http["reqwest"]
    Update --> Fs["std::fs / std::path"]
    Update --> Data["lib.rs : data_dir"]
    Update --> Client["lib.rs : http_client / http_client_long / github_api_request / github_public_request / send_github_request"]
    Update --> Region["lib.rs : region_lock_enabled"]
    Update --> Consts["std::env::consts<br/>OS / ARCH"]
    Cargo["Cargo.toml"] --> Update
    Build["build.rs"] --> Update
    Variant["build-variant.mjs"] --> Build
```

**图表来源**
- [update.rs:1-15](file://src-tauri/src/update.rs#L1-L15)
- [update.rs:101-115](file://src-tauri/src/update.rs#L101-L115)
- [Cargo.toml:13-27](file://src-tauri/Cargo.toml#L13-L27)
- [build.rs:1-7](file://src-tauri/build.rs#L1-L7)
- [build-variant.mjs:1-39](file://scripts/build-variant.mjs#L1-L39)

内部耦合要点如下：

1. **版本来源与构建配置耦合**：`build_version()` 读 `AURORA_BUILD_VERSION`，但 `CARGO_PKG_VERSION` 才是 Cargo crate 的主版本。二者不同步时，可能出现在 CI 中使用 tag 版本、用户查看到的产品版本号仍来自 `tauri.conf.json`。
2. **区域锁与资产过滤耦合**：`region_lock_enabled()` 只看 `AURORA_REGION_LOCK == "CN"`，因此无论运行时还是构建期设置的环境变量都会参与发布产物选择。
3. **限流与 Token 注入耦合**：`github_api_request()` 只在 `AURORA_GITHUB_TOKEN` 存在时添加授权头，不修改日志和持久化配置。
4. **包元信息与发布配置重复**：`src-tauri/Cargo.toml` 和 `tauri.conf.json` 各自声明版本号，需要同步维护。
5. **缓存失效耦合**：`build.rs` 的 `rerun-if-env-changed` 目前仅有两处；新增构建环境变量需手动补充。
6. **主机信息推断耦合**：`host_platform()` / `host_arch()` 依赖 `std::env::consts::OS` / `ARCH`，而非跨平台运行时探测；因此资产名的平台与架构后缀必须与编译器目标严格一致，否则 `classify_asset()` 推出来的平台/架构无法匹配 `host_*()` 的结果。
7. **未知 `kind` 即拒绝**：`classify_asset()` 对未知扩展名统一返回 `KIND_UNKNOWN`，并在检查环节被 `kind != KIND_UNKNOWN` 过滤掉，形成一道额外的输入保护。
8. **镜像分发站与令牌隔离**：`is_mirror_url()` 结合 `update_request()` 使镜像端复用 `github_public_request()`（不带 Authorization），避免把 `AURORA_GITHUB_TOKEN` 泄露给第三方分发站。

**本节来源**
- [update.rs:46-52](file://src-tauri/src/update.rs#L46-L52)
- [update.rs:101-205](file://src-tauri/src/update.rs#L101-L205)
- [update.rs:311-360](file://src-tauri/src/update.rs#L311-L360)
- [update.rs:450-520](file://src-tauri/src/update.rs#L450-L520)
- [update.rs:720-760](file://src-tauri/src/update.rs#L720-L760)
- [Cargo.toml:1-37](file://src-tauri/Cargo.toml#L1-L37)
- [tauri.conf.json:1-8](file://src-tauri/tauri.conf.json#L1-L8)

## 性能与安全考量

### 性能特征

| 环节 | 实现特点 | 性能影响 |
|---|---|---|
| 版本比较 | 线性扫描两版本号的分段数组 | 时间复杂度与版本号段数线性相关，通常是常数级 |
| Release JSON | 单次解析，`assets` 遍历时拉取 `SHA256SUMS.txt` | 多一次异步下载，但只拉一次 |
| 哈希匹配 | 逐行扫描 `SHA256SUMS.txt` | 文件规模极小，开销可忽略 |
| 下载超时 | 通用请求 45 秒，下载专用 600 秒 | 避免慢速国际链路被早期超时中断 |
| 连接超时 | 下载客户端保留 15 秒 | 避免长时间挂起 |
| 重试 | 指数倍延时，GitHub 源最多 5 次 | 对抗瞬时抖动 |
| 镜像重试 | 最多 2 次，之后回退 GitHub | 降低镜像端失败导致的等待成本 |
| 镜像探测 | `Range: bytes=0-0`，5 秒超时 | 最小开销判断镜像可达性 |
| 流式哈希 | 256 KiB 缓冲区滚动累加 | 内存恒定，适合几百 MB 的安装包 |
| 资产分类 | 每次 O(文件名长度)，只做大小写转换与模式匹配 | 极快，不构成瓶颈 |
| 端口自替换 | 先复制到 `.new` 再重命名 | 原子替换，失败可回滚 |

### 安全边界

更新功能设置了多层输入校验，这是其安全关键所在：

1. 资产 URL 必须来自 `github.com/xcqm12/aurora-launcher/releases/download/` 或 `objects.githubusercontent.com`；
2. 文件名只保留字母、数字、连字符、下划线和点；
3. 文件名不能为空或以点开头；
4. 临时文件写入到固定的 `data_dir/updates` 子目录；
5. 安装前校验目标必须以更新目录为根；
6. 扩展名必须为 `exe`（安装器路径）或符合便携包约定；
7. 文件名必须包含 `setup`（安装器路径）；
8. 大小限制 512 MiB；
9. 校验 SHA256 后才重命名产出；
10. 便携版因不含 `setup` 而拒绝自动覆盖；
11. 资产必须由 `classify_asset()` 推断出合法的 `platform`、`arch` 与 `kind != unknown` 才会出现在结果集；
12. 便携版替换助手只允许替换自己所在的程序；
13. 镜像源请求不带 Authorization 头。

这些约束共同防止攻击者通过修改配置文件诱导启动器下载和运行任意路径上的程序。尤其第 11 条新增的三重匹配，使得即使上游 Release 混入异构平台的资产，也不会泄露给不匹配的本机用户。

**本节来源**
- [update.rs:200-260](file://src-tauri/src/update.rs#L200-L260)
- [update.rs:260-430](file://src-tauri/src/update.rs#L260-L430)
- [update.rs:520-560](file://src-tauri/src/update.rs#L520-L560)
- [update.rs:116-205](file://src-tauri/src/update.rs#L116-L205)
- [lib.rs:346-380](file://src-tauri/src/lib.rs#L346-L380)

## 故障排查指南

| 现象 | 首要核查点 | 处理方法 |
|---|---|---|
| 点击检查更新立即失败 | 看错误是否包含 "无法访问 GitHub" | 检查本机代理、DNS、防火墙和 GitHub 连通性 |
| 提示 GitHub 返回 403 或 429 | 检查是否触达限流 | 设置 `AURORA_GITHUB_TOKEN`，优先在 CI 或运行环境中注入 |
| 始终提示已是最新 | 对比 `CARGO_PKG_VERSION`、`AURORA_BUILD_VERSION` 与 GitHub `tag_name` | 确认 CI 确实更新了 `AURORA_BUILD_VERSION`，并确保重新构建了 Rust 代码 |
| CI 复用 rust-cache 后版本号不更新 | 查看 `build.rs` 中的 `rerun-if-env-changed` | 为新增环境变量补齐重建指令 |
| 检测到新版本但没有资产 | 检查 `AURORA_REGION_LOCK` 是否与资产名中的 `standard` 或 `cn-restricted` 一致 | 调整环境变量或发布产物命名 |
| 检测到新版本但资产列表中缺少某平台产物 | 核对 `classify_asset()` 推断的平台/架构/`kind` 是否与本机匹配 | 确认资产名后缀（如 `windows-x64`、`linux-aarch64.rpm`）准确无误 |
| 下载卡在等待 | 观察是否处于 600 秒专用超时或重试 | 检查慢速链路、代理吞吐和断点续传兼容性 |
| 下载到一半自动切换源头 | 查看 `update_source_order()` 的镜像探测 | 镜像探测 5 秒超时后自动回退 GitHub |
| SHA256 校验失败 | 核对 `SHA256SUMS.txt` 与实际文件 | 删除 `updates/` 残留后重新下载 |
| 自动更新被拒绝 | 文件名是否含 `setup`，路径是否在更新目录 | 便携版改手动替换 |
| 安装后未重启 | 检查安装包参数是否包含 `/R` | 确认 `apply_update()` 正常派生子进程并退出主进程 |
| Linux 上资产数量多于预期 | 同变体同架构可能同时命中 `.deb`、`.rpm` 与 `.AppImage` | 属预期行为，由 `installer_kind_supported` / `portable_kind_supported` 分流 |
| Linux 上无法弹出授权 | 检查 `pkexec` 是否可用 | 手动运行包管理器安装命令 |
| macOS 提示不支持自动安装 | 当前路径只支持 Windows 与 Linux | 手动打开 `data_dir/app_data/updates` 双击 `.dmg` |

**本节来源**
- [update.rs:107-196](file://src-tauri/src/update.rs#L107-L196)
- [update.rs:200-430](file://src-tauri/src/update.rs#L200-L430)
- [update.rs:450-520](file://src-tauri/src/update.rs#L450-L520)
- [update.rs:520-660](file://src-tauri/src/update.rs#L520-L660)
- [update.rs:720-760](file://src-tauri/src/update.rs#L720-L760)
- [build.rs:1-7](file://src-tauri/build.rs#L1-L7)

## 结论

该版本比较与 Release 发现模块实现了从前端入口到 GitHub Release 拉取、JSON 解析、变体资产筛选、平台与架构判定、四段版本号比较、多源下载、SHA256 校验及按平台自动安装/替换的完整闭环。比较算法简单稳健，对不完整和带 `v` 前缀的版本字符串具有良好容错；安全防护围绕 URL、文件名、路径根目录、扩展名、哈希以及资产推断结果展开，降低了指令注入和任意文件覆写风险。

当前版本的改进集中在四个方面：其一，资产筛选明确以「平台 + 架构 + 发行变体」三要素为准，`classify_asset()` 统一由文件名推断 `platform`、`arch` 与 `kind`；`infer_platform()` 通过扩展名（`.exe`/`.msi`→`windows`、`.appimage`/`.deb`/`.rpm`→`linux`、`.dmg`/`.pkg`→`macos`）与关键字完成归属；`infer_arch()` 识别 `arm64`/`aarch64`、`x64`/`x86_64`/`amd64`、`x86`/`i686`/`i386`，未标注时默认 `x64`。匹配条件收紧为 `platform==host_platform()` 且 `arch==host_arch()` 且 `kind!=unknown`，从而保证返回给用户的安装包一定是本机可运行的，同时将 `unknown` 形态彻底隔离。其二，分发站镜像探测引入 `update_source_order()`，对 `https://aurora.qlm.org.cn/download/<asset_name>` 发一次 `Range: bytes=0-0`、超时 5 秒的探针，成功则镜像优先、失败则 GitHub 优先，镜像端重试上限降为 2 次。其三，Linux 自动更新经过 `pkexec` 提权后由 `dpkg -i` 或 `rpm -Uvh` 安装，失败时再交给 `apt-get install -f` / `dnf install` 补齐依赖；macOS 分支直接返回错误，提示用户手动安装下载的更新包。其四，`sha256_for_asset()` 明确要求哈希长度为 64 且全为十六进制字符，校验失败时在 `download_update()` 中删除 `.part` 与目标文件，让用户可以重新下载。

现有实现的关键约束是：当前运行版本来自 `AURORA_BUILD_VERSION` 与 `CARGO_PKG_VERSION`，而不是问题陈述中提到的 `AURORA_VERSION` 或 `AURORA_BUILD_TIMESTAMP`。同时，`pre-release` 字段不会被用于控制发布可见性，真正的筛选依据是 `AURORA_REGION_LOCK` 所决定的变体关键词，以及 `classify_asset()` 推断出的平台、架构与形态。若将来扩展为完整语义化版本号比较、增加预发布优先级、或改用新的环境变量，应优先保持 `version_newer()` 的逐段比较语义、完善 `build.rs` 的重建钩子，并在前端把网络、限流和空结果等错误分类为用户可读的中文提示。便携版更新完成后，旧版本以 `<程序>.old` 形式保留在当前程序目录，新进程会在启动时清理该文件；若新进程启动失败，则 `.old` 保留供用户回滚。