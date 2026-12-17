# Tauri 配置文件与双变体构建

<cite>
**本文引用的文件**
- [tauri.conf.json](file://src-tauri/tauri.conf.json)
- [tauri.cn.conf.json](file://src-tauri/tauri.cn.conf.json)
- [build-variant.mjs](file://scripts/build-variant.mjs)
- [build-windows.yml](file://.github/workflows/build-windows.yml)
</cite>

## 目录

1. [介绍](#介绍)
2. [项目结构](#项目结构)
3. [核心配置对象](#核心配置对象)
4. [双变体构建机制](#双变体构建机制)
5. [详细组件分析](#详细组件分析)
6. [依赖关系分析](#依赖关系分析)
7. [性能与输出产物](#性能与输出产物)
8. [故障排查指南](#故障排查指南)
9. [结论](#结论)

## 介绍

本项目使用 Tauri 2.x 将 React + TypeScript + Vite 前端与 Rust 后端打包为桌面应用。仓库通过 `src-tauri/tauri.conf.json`（标准产品）与 `src-tauri/tauri.cn.conf.json`（中国大陆版本覆盖配置），提供差异化的产品标识、窗口外观与打包目标；实际打包目标还由运行平台动态决定：Windows 只生成 NSIS 安装包，Linux 生成 AppImage / deb / rpm，其他平台生成通用 app 与 dmg 包。

`scripts/build-variant.mjs` 是统一的构建编排脚本：接收 `cn` 或 `standard` 参数，在 CN 变体下设置 `AURORA_REGION_LOCK=CN`、切换到独立 Cargo 输出目录，并在传入 CN 时追加 `--config src-tauri/tauri.cn.conf.json`。该脚本负责依次执行 TypeScript 类型检查、Vite 前端构建和 `tauri build`。CI 工作流 `.github/workflows/build-windows.yml` 被重命名为 “Desktop Build”，同时包含 Windows 与 Linux 两个构建 job，并通过同一矩阵驱动标准版与 CN 版，最终由 `release` job 汇总所有产物生成 `SHA256SUMS.txt`。

本文件面向需要理解打包产物来源、配置覆盖语义、前置编译顺序以及如何新增构建目标的维护者与发布工程师。

## 项目结构

与本主题直接相关的主要文件集中在三个位置：

| 路径 | 职责 |
|---|---|
| `src-tauri/tauri.conf.json` | 标准产品的完整 Tauri 配置 |
| `src-tauri/tauri.cn.conf.json` | CN 变体的轻量覆盖配置 |
| `scripts/build-variant.mjs` | 前端类型检查、前端构建与 Rust 打包的统一入口 |
| `.github/workflows/build-windows.yml` | Desktop Build 工作流，含 Windows 与 Linux 构建及 release 发布 |

```mermaid
graph TB
    VariantScript["scripts/build-variant.mjs"] --> TypeCheck["TypeScript 类型检查"]
    VariantScript --> FrontendBuild["Vite 前端构建"]
    FrontendBuild --> Dist["../dist 静态资源"]
    VariantScript --> PlatformSwitch{"判断 process.platform"}
    PlatformSwitch -->|"win32"| NsisOnly["bundles: nsis"]
    PlatformSwitch -->|"linux"| LinuxBundles["bundles: appimage, deb, rpm"]
    PlatformSwitch -->|"其它"| GenericBundles["bundles: app, dmg"]
    VariantScript --> TauriCli["@tauri-apps/cli tauri build"]
    TauriCli --> DefaultConf["src-tauri/tauri.conf.json"]
    TauriCli -.->|"仅在 cn 变体"| CnConf["src-tauri/tauri.cn.conf.json"]
```

**图示来源**
- [build-variant.mjs:1-47](file://scripts/build-variant.mjs#L1-L47)
- [tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)
- [tauri.cn.conf.json:1-7](file://src-tauri/tauri.cn.conf.json#L1-L7)

**章节来源**
- [build-variant.mjs:1-47](file://scripts/build-variant.mjs#L1-L47)
- [build-windows.yml:1-202](file://.github/workflows/build-windows.yml#L1-L202)

## 核心配置对象

### tauri.conf.json 完整字段说明

`src-tauri/tauri.conf.json` 声明了标准产品的元数据、构建行为、窗口安全性与打包选项。当前 `version` 为 `0.7.4`。

| 顶层键 | 字段 | 实际值 | 作用说明 |
|---|---|---|---|
| `$schema` | — | Tauri 2 配置 JSON Schema | 编辑器提示与校验 |
| `productName` | `"Aurora Launcher"` | 安装程序、任务栏与可执行文件显示名称 |
| `version` | `"0.7.4"` | Tauri 侧产品信息版本号 |
| `identifier` | `"com.aurora.launcher"` | Windows 安装器与应用唯一标识 |
| `build.frontendDist` | `"../dist"` | 打包前生成的静态资源目录 |
| `build.devUrl` | `"http://localhost:1420"` | 调试模式加载的前端地址 |
| `build.beforeDevCommand` | `"npm run dev"` | `tauri dev` 启动前端开发服务器 |
| `build.beforeBuildCommand` | `"npm run build"` | `tauri build` 默认的钩子命令（本脚本已显式调用前端构建） |
| `app.windows[0].title` | `"Aurora Launcher"` | 窗口标题 |
| `app.windows[0].width` | `1280` | 初始窗口宽度 |
| `app.windows[0].height` | `820` | 初始窗口高度 |
| `app.windows[0].minWidth` | `1080` | 最小可调整宽度 |
| `app.windows[0].minHeight` | `680` | 最小可调整高度 |
| `app.windows[0].resizable` | `true` | 允许用户调整窗口大小 |
| `app.windows[0].fullscreen` | `false` | 不进入全屏启动 |
| `app.security.csp` | 内容安全策略字符串 | 控制前端页面加载的资源来源 |
| `bundle.active` | `true` | 启用打包 |
| `bundle.targets` | `nsis, msi` | 默认输出的 Windows 安装包格式集合（实际 CLI bundles 由构建脚本决定） |
| `bundle.icon` | 多分辨率图标数组 | `icons/32x32.png`、`icons/128x128.png`、`icons/128x128@2x.png`、`icons/icon.ico` |
| `bundle.windows.webviewInstallMode.type` | `downloadBootstrapper` | WebView2 以下载引导器方式安装 |
| `plugins.opener` | `{}` | 启用链接打开插件 |

#### 构建阶段配置

`build.frontendDist` 以 `src-tauri` 为当前目录解析相对路径 `../dist`，即工作区根下的 `dist`。Rust 侧在编译期引用该目录，因此其存在性直接影响构建是否成功。

`devUrl` 与 `beforeDevCommand` 负责 `tauri dev` 体验；`beforeBuildCommand` 保留 `tauri build` 的默认钩子。由于 `build-variant.mjs` 已经按精确顺序调用 `tsc --noEmit` 与 `vite build`，二者不会因重复触发而产生冲突。

#### 窗口与交互范围

窗口配置限制初始尺寸为 1280×820，最小尺寸为 1080×680，适合主界面的网格布局；默认不允许自动全屏，但允许用户手动缩放窗口。

#### 内容安全策略

CSP 是一条单行字符串，包含五组指令：

| CSP 指令 | 白名单 | 含义 |
|---|---|---|
| `default-src` | `'self'` | 未匹配到专用指令的资源只允许同源加载 |
| `img-src` | `'self' data: https:` | 允许本地资源、Data URI 与 HTTPS 图片 |
| `media-src` | `'self' blob: data:` | 允许本地资源、MediaSource/Blob 及 Data URI 媒体 |
| `style-src` | `'self' 'unsafe-inline'` | 允许内联样式，避免 Tailwind / Vite 注入样式被阻止 |
| `script-src` | `'self'` | 仅允许同源自行管理的脚本，不启用远程 JS 执行 |

该策略在不引入不必要信任面的前提下，满足本机资源、内联 CSS 以及部分外部图片资源的加载需求。

#### 打包与图标

`targets` 声明标准版同时支持 `nsis` 与 `msi` 两种 Windows 安装包格式。`icon` 不是单个图标，而是分辨率集合：PNG 供操作系统与 NSIS 资源使用，`.ico` 供 Windows 可执行文件与应用清单使用，普通与 `@2x` PNG 共同构成高分辨率桌面图标集合。

#### WebView2 安装行为

`webviewInstallMode.type = downloadBootstrapper` 使 Windows 系统在缺少 WebView2 时先下载系统提供的 Bootstrap，再完成安装，从而降低安装包体积和网络失败的风险。

#### Openers 插件

`plugins.opener` 空对象启用 `tauri-plugin-opener`，用于从应用内部打开外部 URL。

**章节来源**
- [tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)

### tauri.cn.conf.json 的差异与影响

`src-tauri/tauri.cn.conf.json` 是一个极轻量的覆盖文件，只包含三个有效变更：

| 配置项 | 标准版 | CN 版覆盖值 | 影响 |
|---|---|---|---|
| `productName` | `Aurora Launcher` | `Aurora Launcher CN` | 安装程序、任务栏与产品标签名中出现 CN 标识 |
| `identifier` | `com.aurora.launcher` | `com.aurora.launcher.cn` | 应用与安装程序的唯一标识发生偏移，避免两版本在同一台机器的注册表层面冲突 |
| `bundle.targets` | `nsis, msi` | `nsis` | CN 版不再构建 MSI |

需要注意两项重要语义：

1. 覆盖配置不会改变 `bundle.icon` 与 `bundle.windows.webviewInstallMode`，这两组仍沿用 `tauri.conf.json` 中的图标集合与 WebView2 行为。
2. `version` 未被覆盖，因此两个变体的 Tauri 版本号相同；真正的发行版本由 CI 的 tag 与 `package.json` 约束，并通过 `AURORA_BUILD_VERSION` 作为运行时比较依据。

```mermaid
flowchart TD
    Start(["加载 Tauri 配置"]) --> ReadDefault["读取 tauri.conf.json"]
    ReadDefault --> IsCn{"是否使用 cn 变体？"}
    IsCn -->|"否"| UseDefault["使用标准配置"]
    IsCn -->|"是"| MergeCn["合并 tauri.cn.conf.json"]
    MergeCn --> OverrideName["覆盖 productName"]
    MergeCn --> OverrideId["覆盖 identifier"]
    MergeCn --> OverrideTargets["覆盖 bundle.targets"]
    OverrideName --> KeepIcon["保留原有 icon 与 webviewInstallMode"]
    OverrideId --> KeepIcon
    OverrideTargets --> KeepIcon
    KeepIcon --> FinalConf["得到最终构建配置"]
    UseDefault --> FinalConf
```

**图示来源**
- [tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)
- [tauri.cn.conf.json:1-7](file://src-tauri/tauri.cn.conf.json#L1-L7)

**章节来源**
- [tauri.cn.conf.json:1-7](file://src-tauri/tauri.cn.conf.json#L1-L7)

## 双变体构建机制

### 变体参数与目标判定

`scripts/build-variant.mjs` 通过第二个命令行参数决定变体：

- 精确传入 `cn` 识别为中国大陆变体。
- 任何其它参数或缺省参数都被当作 `standard` 标准变体。

例如 `node scripts/build-variant.mjs`、`node scripts/build-variant.mjs standard` 与 `node scripts/build-variant.mjs release` 都会落入标准构建分支。

### 环境隔离

当检测到 `cn` 变体时，脚本执行两项关键隔离：

| 环境变量 | 标准版 | CN 版 | 原因 |
|---|---|---|---|
| `AURORA_REGION_LOCK` | 保持父进程原值 | `CN` | 在 Rust 编译期标记中国大陆模式 |
| `CARGO_TARGET_DIR` | 继承默认 `target` | `<cwd>/target/cn` | 使两次并行构建互不覆盖中间产物 |
| 其他变量 | 继承 `process.env` | 同上 | 保证签名密钥、GitHub Token 等向上游传递 |

CN 变体下，脚本会在 Tauri CLI 参数列表末尾追加 `--config src-tauri/tauri.cn.conf.json`，确保构建阶段解析到正确的覆盖配置。

### 平台相关的 Bundle Target

构建脚本不再固定绑定 `nsis`，而是根据 `process.platform` 选择打包目标：

| `process.platform` | `--bundles` 取值 | 典型产物目录 |
|---|---|---|
| `win32` | `nsis` | `bundle/nsis/*.exe` |
| `linux` | `appimage`, `deb`, `rpm` | `bundle/appimage/*`、`bundle/deb/*`、`bundle/rpm/*` |
| 其他平台 | `app`, `dmg` | 通用 app 与 macOS DMG |

这一切换发生在组装 `args` 的过程中，随后 `tauri build` 使用该参数完成平台对应的产物生成。

### 前端编译与嵌入原理

脚本在真正触发 Rust 编译前，必须依次完成：

1. `node .../typescript/bin/tsc --noEmit`
2. `node .../vite/bin/vite.js build`

这并非简单的前置步骤，而是由 Rust 侧对 `../dist` 的编译期引用决定：

- `tauri.conf.json` 的 `build.frontendDist` 指定 `../dist`。
- Tauri 的 `generate_context!` 在 **编译期** 把前端上下文嵌入 Rust 二进制。
- 若前端尚未产出对应目录，Rust 构建无法获得预期资源描述。
- CI 中也以同样理由单独运行一次前端构建，确保缓存命中场景下 Rust 侧仍然能看到已有 `dist`。

此外，脚本直接调用 Node 可执行文件和 TypeScript、Vite 的真实模块路径，而不是 shell 脚本名。这是因为在 Windows 上，`spawnSync` 遇到 `*.cmd` shim 会返回 `EINVAL`。使用 `path.join("node_modules", "typescript", "bin", "tsc")` 与 `path.join("node_modules", "vite", "bin", "vite.js")` 能绕过 Windows 命令扩展处理异常。

```mermaid
flowchart TD
    Entry(["build-variant.mjs 入口"]) --> ParseVariant["解析 process.argv[2]"]
    ParseVariant --> SetEnv["设置 AURORA_REGION_LOCK<br/>必要时设置 CARGO_TARGET_DIR"]
    SetEnv --> TypeCheck["执行 TypeScript 类型检查"]
    TypeCheck --> CheckTypeStatus{"返回码是否为 0？"}
    CheckTypeStatus -->|"否"| ExitType["退出并返回错误码"]
    CheckTypeStatus -->|"是"| ViteBuild["执行 vite build"]
    ViteBuild --> CheckViteStatus{"返回码是否为 0？"}
    CheckViteStatus -->|"否"| ExitVite["退出并返回错误码"]
    CheckViteStatus -->|"是"| PlatformSwitch{"判断 process.platform"}
    PlatformSwitch -->|"win32"| BundlesNsis["--bundles nsis"]
    PlatformSwitch -->|"linux"| BundlesLinux["--bundles appimage deb rpm"]
    PlatformSwitch -->|"其它"| BundlesGeneric["--bundles app dmg"]
    BundlesNsis --> BuildArgs["拼装 tauri build 参数"]
    BundlesLinux --> BuildArgs
    BundlesGeneric --> BuildArgs
    BuildArgs --> AppendConfig{"是否处于 cn 变体？"}
    AppendConfig -->|"否"| CallTauri["执行 tauri build"]
    AppendConfig -->|"是"| CallTauriWithConfig["追加 --config src-tauri/tauri.cn.conf.json"]
    CallTauri --> ExitCode["退出并返回 Tauri 状态"]
    CallTauriWithConfig --> ExitCode
```

**图示来源**
- [build-variant.mjs:1-47](file://scripts/build-variant.mjs#L1-L47)
- [tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)
- [tauri.cn.conf.json:1-7](file://src-tauri/tauri.cn.conf.json#L1-L7)

### 标准版与 CN 版构建命令对比

| 项目 | 标准版 | CN 版 |
|---|---|---|
| 底层命令 | `node scripts/build-variant.mjs standard` | `node scripts/build-variant.mjs cn` |
| `AURORA_REGION_LOCK` | 未设置 | `CN` |
| `CARGO_TARGET_DIR` | 默认 `target` | `<cwd>/target/cn` |
| `bundle.targets` | `nsis, msi` | `nsis` |
| `--config` 参数 | 无 | `src-tauri/tauri.cn.conf.json` |
| 产品名称 | `Aurora Launcher` | `Aurora Launcher CN` |
| 应用标识 | `com.aurora.launcher` | `com.aurora.launcher.cn` |
| Windows 额外打包目标 | MSI | 无 |
| Linux 打包目标 | `appimage`, `deb`, `rpm` | 同左 |
| 其他平台打包目标 | `app`, `dmg` | 同左 |
| 可执行程序命名 | 由 Cargo crate name `aurora-launcher` 决定 | 同一 crate name，处于独立 target 目录 |

### CI 中的双平台构建支持

`.github/workflows/build-windows.yml` 已被重命名为 **Desktop Build**，包含三个 job：

1. **`build`（Windows）**
   - `runs-on: windows-latest`。
   - 矩阵：`standard → target/release`、`cn → target/cn/release`。
   - 在前端构建后调用 `cargo test`，随后执行 `node scripts/build-variant.mjs ${{ matrix.variant }}`。
   - Collect artifacts 收集 `aurora-launcher.exe` 与 `bundle/nsis/*.exe`。
   - 可选 Code Sign 阶段使用 PFX 证书签验所有 `.exe`。

2. **`build-linux`（Linux）**
   - `runs-on: ubuntu-22.04`。
   - 相同的标准/CN 矩阵，`output_dir` 与 Windows 保持一致。
   - 安装 WebKitGTK 与 AppImage 构建依赖：`libwebkit2gtk-4.1-dev`、`build-essential`、`curl`、`wget`、`file`、`libxdo-dev`、`libssl-dev`、`libayatana-appindicator3-dev`、`librsvg2-dev`、`patchelf`、`rpm`、`libfuse2`。
   - 通过 `APPIMAGE_EXTRACT_AND_RUN=1` 让 linuxdeploy 在无 FUSE 环境可用解包运行。
   - 生成 `*.AppImage`、`*.deb`、`*.rpm` 三种产物，上传 artifact 名为 `aurora-linux-{standard,cn}`。

3. **`release`**
   - `if: startsWith(github.ref, 'refs/tags/v')`，依赖 `build` 与 `build-linux` 均成功。
   - 校验 git tag 与 `package.json` 的版本一致性（支持 `vX.Y.Z.W`）。
   - 下载全部 artifacts，把 Windows 与 Linux 产物统一拷贝进 `release/` 目录，命名形如 `Aurora-Launcher-$version-standard-portable.exe`、`Aurora-Launcher-$version-cn-restricted-x64-setup.exe`，以及 Linux 三件套后缀为 `-linux-x64.AppImage/.deb/.rpm`。
   - 用 `Get-FileHash -Algorithm SHA256` 生成 `SHA256SUMS.txt`。**注意：本次更新已将过滤逻辑改为排除 `SHA256SUMS.txt` 自身，而不是排除特定文件名后缀**。
   - 使用 `softprops/action-gh-release` 提交 GitHub Release。

```mermaid
flowchart LR
    Dispatch["workflow_dispatch / push tag v*"] --> BuildWin["build (windows-latest)"]
    Dispatch --> BuildLinux["build-linux (ubuntu-22.04)"]
    BuildWin --> ArtifactsWin["artifacts/aurora-standard<br/>artifacts/aurora-cn"]
    BuildLinux --> ArtifactsLinux["artifacts/aurora-linux-standard<br/>artifacts/aurora-linux-cn"]
    ArtifactsWin --> Release["release (windows-latest)"]
    ArtifactsLinux --> Release
    Release --> Publish["GH Release + SHA256SUMS.txt"]
```

**图示来源**
- [build-windows.yml:1-202](file://.github/workflows/build-windows.yml#L1-L202)

**章节来源**
- [build-variant.mjs:1-47](file://scripts/build-variant.mjs#L1-L47)
- [build-windows.yml:1-202](file://.github/workflows/build-windows.yml#L1-L202)

## 详细组件分析

### 构建脚本的数据流

`build-variant.mjs` 承担了全部构建编排逻辑：输入解析、环境变量隔离、前端构建、平台相关的 bundles 选择、Rust 编译与退出码传播。它直接使用 `process.execPath` + 绝对模块路径调用 `tsc` 与 `vite`，最后再用同一方式调用 `@tauri-apps/cli` 的 `tauri.js`。

```mermaid
sequenceDiagram
    participant Caller as "开发者或 CI"
    participant Variant as "build-variant.mjs"
    participant Tsc as "TypeScript 编译器"
    participant Vite as "Vite 构建"
    participant Cli as "@tauri-apps/cli"
    participant Dist as "dist 静态资源"

    Caller->>Variant: 传入 standard 或 cn
    Variant->>Variant: 判断变体并设置 AURORA_REGION_LOCK、CARGO_TARGET_DIR
    Variant->>Tsc: tsc --noEmit
    Tsc-->>Variant: 类型检查结果
    Variant->>Vite: vite build
    Vite->>Dist: 输出 ../dist
    Dist-->>Vite: 构建完成
    Vite-->>Variant: 构建结果
    Variant->>Variant: 按 process.platform 选择 bundles
    Variant->>Cli: tauri build --bundles ... [--config ...]
    Cli-->>Variant: 返回安装器 / 包
    Variant->>Caller: 传递退出码
```

**图示来源**
- [build-variant.mjs:1-47](file://scripts/build-variant.mjs#L1-L47)
- [tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)

#### 退出码处理

脚本在每个阻塞式进程后都显式检查 `status`，并将非零结果直接传给进程管理器。这样 `bundle:cn`、`bundle:standard` 在类型检查失败或 Vite 构建失败时，能够立即终止流水线，避免后续 `tauri build` 基于不完整前端资源继续编译。

### 配置对象的类结构映射

虽然 Tauri 配置本身只是 JSON，但从数据结构角度，可以将其建模为一组具有覆盖关系的配置对象：

```mermaid
classDiagram
    class RootConfig {
        +string schema
        +string productName
        +string version
        +string identifier
        +BuildConfig build
        +AppConfig app
        +BundleConfig bundle
        +PluginConfig plugins
    }
    class BuildConfig {
        +string frontendDist
        +string devUrl
        +string beforeDevCommand
        +string beforeBuildCommand
    }
    class WindowConfig {
        +string title
        +number width
        +number height
        +number minWidth
        +number minHeight
        +boolean resizable
        +boolean fullscreen
    }
    class BundleConfig {
        +boolean active
        +Array targets
        +Array icon
        +WindowsBundle windows
    }
    class CnOverlay {
        +string productName
        +string identifier
        +BundleConfig bundle
    }
    RootConfig *-- BuildConfig
    RootConfig *-- WindowConfig
    RootConfig *-- BundleConfig
    CnOverlay --> RootConfig : "覆盖部分字段"
```

**图示来源**
- [tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)
- [tauri.cn.conf.json:1-7](file://src-tauri/tauri.cn.conf.json#L1-L7)

### 如何扩展新的构建目标

若要新增一个构建变体（例如“演示版”“测试版”或“带区域锁的另一个标识”），建议按以下流程修改：

| 步骤 | 操作 | 影响 |
|---|---|---|
| 1 | 新建 `src-tauri/tauri.xxx.conf.json`，只覆盖需要改动的字段 | 遵循最小覆盖原则，避免重复维护完整配置 |
| 2 | 扩展 `build-variant.mjs`，为传入参数增加分支 | 决定是否设置 `AURORA_REGION_LOCK`、`CARGO_TARGET_DIR`、自定义 `--config` |
| 3 | 如有必要，调整 `CARGO_TARGET_DIR`，避免与 `standard`、`cn` 中间产物交叉 | 提升并行构建稳定性 |
| 4 | 在 `package.json` 补充对应的 npm 脚本 | 使 IDE 与命令行都可以使用 `npm run bundle:xxx` |
| 5 | 在 `.github/workflows/build-windows.yml` 的 Windows/Matrix 中添加 `variant` 与 `output_dir` | 让自动构建与制品收集生效 |
| 6 | 在 Linux `build-linux` 矩阵中同步添加新变体 | 保证 Linux 产物也被生成 |
| 7 | 在 `release` 阶段的产物拷贝段落为新变体添加文件名映射 | 保证 Release 产物可读且具区分度 |
| 8 | 如新功能需要编译期环境变量，更新 `src-tauri/build.rs` 的 rerun 规则 | 防止缓存导致旧语义长期生效 |

注意事项：

- 不要复制整个 `tauri.conf.json`，应只覆盖差异字段。
- 新增标识符时使用独立域，例如 `com.aurora.launcher.xxx`。
- 如果新变体需要不同的图标、WebView2 策略或打包目标，应在覆盖文件中显式声明。
- 所有变体都应保留 `ts → vite → tauri build` 的顺序，不要省略前端编译阶段。

**章节来源**
- [build-variant.mjs:1-47](file://scripts/build-variant.mjs#L1-L47)
- [tauri.cn.conf.json:1-7](file://src-tauri/tauri.cn.conf.json#L1-L7)
- [build-windows.yml:1-202](file://.github/workflows/build-windows.yml#L1-L202)

## 依赖关系分析

```mermaid
graph LR
    Variant["scripts/build-variant.mjs"] --> TS["typescript/bin/tsc"]
    Variant --> Vite["vite/bin/vite.js"]
    Vite --> Output["../dist"]
    Variant --> TauriCli["@tauri-apps/cli"]
    TauriCli --> TauriConf["tauri.conf.json"]
    TauriCli --> CnConf["tauri.cn.conf.json"]
    TauriCli --> CargoRoot["Cargo.toml"]
    Variant --> Platform["process.platform"]
    Platform --> Win["win32 → nsis"]
    Platform --> Linux["linux → appimage, deb, rpm"]
    Platform --> Mac["其他 → app, dmg"]
```

**图示来源**
- [build-variant.mjs:1-47](file://scripts/build-variant.mjs#L1-L47)
- [tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)
- [tauri.cn.conf.json:1-7](file://src-tauri/tauri.cn.conf.json#L1-L7)

关键依赖特征如下：

| 依赖层 | 依赖方 | 被依赖方 | 耦合性质 |
|---|---|---|---|
| 构建脚本层 | `build-variant.mjs` | `tsc`、`vite`、`@tauri-apps/cli` | 通过 `path.join` 锁定绝对模块路径，改动需同步 `node_modules` 结构 |
| 平台层 | `build-variant.mjs` | `process.platform` | 决定 `--bundles` 取值，是新增平台产物的主要切入点 |
| Tauri 层 | `@tauri-apps/cli` | `tauri.conf.json` / `tauri.cn.conf.json` | 由 `--config` 参数决定覆盖组合 |
| CI 层 | `build-windows.yml` | `build-variant.mjs` | 同一矩阵驱动 Windows/Linux 两个 runner 与两个变体 |

## 性能与输出产物

### 构建时间影响因素

- TypeScript 类型检查采用 `--noEmit`，只进行类型推断而不生成 JavaScript，避免增量类型检查与 Vite 输出重复工作。
- Vite 前端构建只输出 `../dist`，不包含任何 Rust 源码或 Cargo crate。
- 前端构建已在 CI 的每个构建 job 中被独立执行，确保缓存命中场景下 Rust 侧仍然看到已有 `dist`。
- 并行变体构建依靠独立 `CARGO_TARGET_DIR`（`target` vs `target/cn`）与 CI 矩阵，标准版与 CN 版互不影响 Rust 中间产物。
- 在 Linux 上使用 `linuxdeploy` 打包 AppImage 时，`APPIMAGE_EXTRACT_AND_RUN=1` 可在无 FUSE 环境下可用解包运行，有助于 CI 场景快速验证。

### 输出位置约定

| 产物 | 标准版 | CN 版 |
|---|---|---|
| Cargo 输出基目录 | `target` | `target/cn` |
| Release 二进制 | `target/release/aurora-launcher.exe` | `target/cn/release/aurora-launcher.exe` |
| Windows 安装包 | `target/release/bundle/nsis/*.exe`、`bundle/msi/*` | `target/cn/release/bundle/nsis/*.exe` |
| Linux 包 | `bundle/appimage/*`、`bundle/deb/*`、`bundle/rpm/*` | 同左 |
| macOS 包 | `bundle/dmg/*`（在其他平台） | 同左 |

注意：Cargo crate name 为 `aurora-launcher`，因此原始输出文件名不含 `standard` 或 `cn`；发布命名发生在 `release` 阶段的 `Prepare release assets` 段落中，产物重命名形如 `Aurora-Launcher-$version-standard-*` 与 `Aurora-Launcher-$version-cn-restricted-*`。

**章节来源**
- [build-variant.mjs:1-47](file://scripts/build-variant.mjs#L1-L47)
- [build-windows.yml:1-202](file://.github/workflows/build-windows.yml#L1-L202)

## 故障排查指南

### 构建时报错找不到 dist

**现象**：Rust 构建阶段无法读取期望的前端上下文路径。

**原因**：`generate_context!` 在编译期读取 `../dist`；若 TypeScript 或 Vite 未成功产出，Rust 可能因上下文缺失而失败。

**处理方式**：

- 先运行一次前端构建，确认 `dist` 目录存在且非空。
- 使用 `bundle:standard` 或 `bundle:cn` 而不是直接调用 `tauri build`，以获得完整的构建顺序。
- 若手动调用 Tauri CLI，请确保 `frontendDist` 指向的目录已由 Vite 生成。

### Windows 下 spawnSync 返回 EINVAL

**现象**：在 Windows 终端执行前端或 Tauri 构建时出现 `EINVAL`。

**原因**：`spawnSync` 在某些路径下调用 `*.cmd` shim 会被 Windows Shell 拒绝。

**处理方式**：脚本已通过 `path.join("node_modules", "typescript", "bin", "tsc")` 与 `path.join("node_modules", "vite", "bin", "vite.js")` 直接定位模块可执行文件，避免依赖 PATH 中的命令扩展。修改脚本时应保持这一模式，不要退回全局 npm 脚本包装层。

### CN 构建使用了旧的区域限制语义

**现象**：修改环境变量后，CN 构建仍像标准版一样运行，或标准构建表现出区域限制。

**原因**：Rust crate 可能命中缓存，没有感知 `AURORA_REGION_LOCK` 的变化。

**处理方式**：

- `build.rs` 使用 `cargo:rerun-if-env-changed=AURORA_REGION_LOCK`，正常情况下环境变量变化应触发重新编译。
- 若仍处于缓存命中态，清除 `Cargo` 缓存后重新构建。
- 确认调用命令确实传入了 `cn`，并且使用了 `CARGO_TARGET_DIR=target/cn`。

### CI 中两个变体互相覆盖

**现象**：标准版与 CN 版并行构建时最终产物错位。

**原因**：共享 `target` 目录或混淆 `output_dir`。

**处理方式**：

- 维持 `CARGO_TARGET_DIR=target/cn`。
- 保持 `build` 与 `build-linux` 矩阵中 `output_dir` 与 `matrix.variant` 一致。
- 制品收集路径应与 `matrix.output_dir` 匹配。

### Linux 构建找不到 WebKitGTK 或 rpm

**现象**：`build-linux` job 在依赖解析阶段失败，或 AppImage 构建时报库缺失。

**原因**：缺少 WebKitGTK、rustc 工具链、openssl、appindicator、patchelf、rpm、fuse 等依赖。

**处理方式**：

- 保持 `build-linux` 的安装语句不变，包括 `libwebkit2gtk-4.1-dev`、`libxdo-dev`、`libssl-dev`、`libayatana-appindicator3-dev`、`librsvg2-dev`、`patchelf`、`rpm`、`libfuse2`。
- 如需在 CI 之外本地复现，安装对应发行版的等效包。

### CN 版缺少 MSI 或图标异常

**现象**：CN 版安装包格式与预期不一致，或图标未能覆盖。

**原因**：`tauri.cn.conf.json` 将 `bundle.targets` 覆盖为 `nsis`，会移除 `msi`；图标与 `webviewInstallMode` 未被覆盖，默认继承标准配置。

**处理方式**：若 CN 版确实也需要 MSI，应在覆盖文件中把 `bundle.targets` 写回 `[nsis, msi]`，而不是删除该字段。

### Release 阶段产物命名不正确

**现象**：GitHub Release 缺少某个产物，或 Linux 产物没有正确携带 `-linux-x64` 后缀。

**原因**：`prepare release assets` 段落中对 Windows 与 Linux 两类 artifact 的路径有明确约定。

**处理方式**：

- 新增变体时，同时在 Windows `build` 与 Linux `build-linux` 的矩阵中加入该变体。
- 在 `release` 段落的产物拷贝段落补充相应条目，不要遗漏任一架构或变体。
- 注意 `SHA256SUMS.txt` 不参与自签名，生成时已通过排除 `SHA256SUMS.txt` 自身来避免哈希循环引用；不要再对特定文件名后缀做排除判断。

**章节来源**
- [build-variant.mjs:1-47](file://scripts/build-variant.mjs#L1-L47)
- [build-windows.yml:1-202](file://.github/workflows/build-windows.yml#L1-L202)

## 结论

本项目的打包与双变体机制由三层配合而成：

1. **配置层**：`tauri.conf.json` 维护完整默认配置，`tauri.cn.conf.json` 仅覆盖产品名称、应用标识与 `bundle.targets`。
2. **构建脚本层**：`build-variant.mjs` 以 `cn` 或 `standard` 参数驱动环境变量隔离、前端编译顺序，并根据运行平台动态选择打包目标，同时在 CN 变体下追加覆盖配置文件。
3. **CI 层**：`.github/workflows/build-windows.yml` 被重命名为 **Desktop Build**，通过 `build`（Windows）、`build-linux`（Linux）与 `release` 三个 job 形成端到端流水线，实现标准版与 CN 版在多平台上的并发构建与制品归集。

对扩展者而言，最佳实践是：

- 保持最小化覆盖配置。
- 保持 TypeScript 检查 → Vite 构建 → Tauri 构建的顺序不变。
- 使用独立 `CARGO_TARGET_DIR` 支持并行构建。
- 用独立 `identifier` 区分不同分发变体。
- 在 CI 的两份矩阵（Windows/`build` 与 Linux/`build-linux`）以及 `release` 产物段落中同步更新变体。
- 新增构建目标时优先修改 `build-variant.mjs` 的平台分支，而非复制整份 Tauri 配置。

只要这三层保持对齐，就可以在不过度复制配置的前提下稳定新增任意新的产品变体，并确保 Windows 与 Linux 的产物都能被正确地收集、命名与发布。