# Tauri 配置文件与双变体构建

<cite>
**本文引用的文件**
- [tauri.conf.json](file://src-tauri/tauri.conf.json)
- [tauri.cn.conf.json](file://src-tauri/tauri.cn.conf.json)
- [build-variant.mjs](file://scripts/build-variant.mjs)
- [package.json](file://package.json)
- [vite.config.ts](file://vite.config.ts)
- [Cargo.toml](file://Cargo.toml)
- [src-tauri/Cargo.toml](file://src-tauri/Cargo.toml)
- [build.rs](file://src-tauri/build.rs)
- [lib.rs](file://src-tauri/src/lib.rs)
- [update.rs](file://src-tauri/src/update.rs)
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

本项目使用 Tauri 2.x 将 React + TypeScript + Vite 前端与 Rust 后端打包成 Windows 安装包。仓库通过两套独立的 Tauri 配置文件，为“标准版”和“中国大陆版本”提供差异化的产品标识、窗口外观、打包目标以及运行时区域限制能力。

根级 `src-tauri/tauri.conf.json` 是默认产品配置；`src-tauri/tauri.cn.conf.json` 则作为覆盖配置，仅修改产品名称、应用标识符与包目标集合。`scripts/build-variant.mjs` 是双变体构建的统一入口：它根据传入的 `cn` 或 `standard` 参数，设置环境变量、分别编译前端资源、调用 Tauri CLI，并在 CN 变体下启用附加的 `.cn` 配置与 `AURORA_REGION_LOCK=CN`。

该文档面向需要理解打包产物来源、配置覆盖语义、前置编译顺序，以及如何新增新构建目标的维护者与发布工程师。

## 项目结构

与本主题直接相关的主要文件集中在三个位置：

| 路径 | 职责 |
|---|---|
| `src-tauri/tauri.conf.json` | 标准产品的完整 Tauri 配置 |
| `src-tauri/tauri.cn.conf.json` | CN 变体的轻量覆盖配置 |
| `scripts/build-variant.mjs` | 前端类型检查、前端构建与 Rust 打包的串行执行脚本 |
| `package.json` | 暴露 `bundle:standard`、`bundle:cn` 等 npm 入口 |
| `vite.config.ts` | 前端开发服务器端口与文件监听排除 |
| `Cargo.toml` | Workspace 顶层发布优化选项 |
| `src-tauri/Cargo.toml` | Tauri 后端 Cargo crate 定义与插件依赖 |
| `src-tauri/build.rs` | 在环境改变时强制重新编译 Rust 产物 |

```mermaid
graph TB
    PackageJson["package.json<br/>脚本入口"] --> VariantScript["scripts/build-variant.mjs"]
    VariantScript --> FrontendTypescript["TypeScript 类型检查"]
    VariantScript --> FrontendBuild["Vite 前端构建"]
    FrontendBuild --> Dist["dist 静态资源"]
    VariantScript --> TauriCli["@tauri-apps/cli"]
    TauriCli --> DefaultConf["src-tauri/tauri.conf.json"]
    TauriCli --> CnConf["src-tauri/tauri.cn.conf.json"]
    TauriCli --> CargoWorkspace["Cargo workspace"]
    CargoWorkspace --> BackendCrate["src-tauri/Cargo.toml"]
    BackendCrate --> RfConfig["build.rs 环境变量观察"]
    Dist --> GenerateContext["Rust 编译期嵌入 dist"]
```

**图示来源**
- [package.json:1-30](file://package.json#L1-L30)
- [build-variant.mjs:1-39](file://scripts/build-variant.mjs#L1-L39)
- [tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)
- [tauri.cn.conf.json:1-7](file://src-tauri/tauri.cn.conf.json#L1-L7)
- [Cargo.toml:1-14](file://Cargo.toml#L1-L14)
- [src-tauri/Cargo.toml:1-37](file://src-tauri/Cargo.toml#L1-L37)
- [build.rs:1-7](file://src-tauri/build.rs#L1-L7)

**章节来源**
- [package.json:1-30](file://package.json#L1-L30)
- [vite.config.ts:1-12](file://vite.config.ts#L1-L12)
- [Cargo.toml:1-14](file://Cargo.toml#L1-L14)

## 核心配置对象

### tauri.conf.json 完整字段说明

`src-tauri/tauri.conf.json` 声明了标准产品的元数据、构建行为、窗口安全和打包选项。

| 顶层键 | 字段 | 默认值或实际值 | 作用说明 |
|---|---|---|---|
| `$schema` | — | Tauri 2 配置 JSON Schema | 编辑器提示与校验 |
| `productName` | `"Aurora Launcher"` | 安装程序、任务栏与可执行文件显示名称 |
| `version` | `"0.7.3"` | 产品版本号 |
| `identifier` | `"com.aurora.launcher"` | Windows 安装器与应用唯一标识 |
| `build.frontendDist` | `"../dist"` | 打包前生成的静态资源目录 |
| `build.devUrl` | `"http://localhost:1420"` | 调试模式加载的前端地址 |
| `build.beforeDevCommand` | `"npm run dev"` | `tauri dev` 启动前端开发服务器 |
| `build.beforeBuildCommand` | `"npm run build"` | `tauri build` 触发的默认前端构建命令（本脚本已改为显式运行） |
| `app.windows[0].title` | `"Aurora Launcher"` | 窗口标题 |
| `app.windows[0].width` | `1280` | 初始窗口宽度 |
| `app.windows[0].height` | `820` | 初始窗口高度 |
| `app.windows[0].minWidth` | `1080` | 最小可调整宽度 |
| `app.windows[0].minHeight` | `680` | 最小可调整高度 |
| `app.windows[0].resizable` | `true` | 允许用户调整窗口大小 |
| `app.windows[0].fullscreen` | `false` | 不进入全屏启动 |
| `app.security.csp` | 内容安全策略 | 控制前端页面加载的资源来源 |
| `bundle.active` | `true` | 启用了打包 |
| `bundle.targets` | `nsis, msi` | 同时生成 NSIS 安装程序和 MSI 安装包 |
| `bundle.icon` | 多分辨率图标数组 | `32x32.png`、`128x128.png`、`128x128@2x.png`、`icon.ico` |
| `bundle.windows.webviewInstallMode.type` | `downloadBootstrapper` | WebView2 以下载引导器方式安装 |
| `plugins.opener` | `{}` | 启用链接打开插件 |

#### 构建阶段配置

`build.frontendDist` 指明 Rust 侧读取 `../dist` 中的构建结果。这个相对路径以 `src-tauri` 为当前目录解析，因此最终对应工作区根目录下的 `dist`。由于该路径在 `generate_context!` 中被解析并用于上下文信息，构建产物的存在性直接影响 Rust 编译。

`devUrl` 与 `beforeDevCommand` 负责 `tauri dev` 体验；`beforeBuildCommand` 则提供 `tauri build` 默认的 `npm run build` 钩子。由于 `build-variant.mjs` 已经按精确顺序调用 `tsc --noEmit` 与 `vite build`，其优先级高于 `beforeBuildCommand`，因此即使保留该字段也不会产生重复构建问题。

#### 窗口与交互范围

窗口配置限定尺寸以避免小于 1080×680 的最小可用区域，适合主界面网格布局；默认不可自动进入全屏状态，但允许用户手动缩放。

#### 内容安全策略

Content Security Policy 定义了四种主要来源指令：

| CSP 指令 | 实际白名单 | 含义 |
|---|---|---|
| `default-src` | `'self'` | 未匹配的默认行为只允许同源加载 |
| `img-src` | `'self' data: https:` | 允许本地资源、Data URI 和 HTTPS 图片 |
| `media-src` | `'self' blob: data:` | 允许本地资源、MediaSource/Blob 及 Data URI 媒体 |
| `style-src` | `'self' 'unsafe-inline'` | 允许内联样式，避免 Tailwind/Vite 注入样式被阻止 |
| `script-src` | `'self'` | 仅允许同源自行管理的脚本，不启用远程 JS 执行 |

该策略在不引入不必要信任面的前提下，满足本机资源、内联 CSS 以及部分外部图片资源的加载需求。

#### 打包与图标

`targets` 同时输出 NSIS 与 MSI 两种 Windows 安装包格式，便于不同分发渠道使用。`icon` 字段不是单个图标，而是图标分辨率集合，Tauri 会按平台选择合适图标：

- PNG 图标供操作系统显示和 NSIS 资源使用。
- `icon.ico` 供 Windows 可执行文件与应用清单使用。
- 普通与 `@2x` 后缀共同构成高分辨率桌面图标集合。

#### WebView2 安装行为

`webviewInstallMode.type` 设置为 `downloadBootstrapper`，使 Windows 系统在 WebView2 缺失时先下载系统提供的 Bootstrap 再完成安装，从而降低安装包的体积和网络请求失败的影响范围。

#### Openers 插件

`plugins.opener` 空对象启用 `tauri-plugin-opener`。后端 `src-tauri/Cargo.toml` 已声明 `tauri-plugin-opener = "2"`，因此在 `build.rs` 中再次出现构建引用时不会出现找不到插件的问题。插件主要用于从应用内部打开外部 URL，而不是管理应用自身卸载或升级流程。

**章节来源**
- [tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)
- [src-tauri/Cargo.toml:1-37](file://src-tauri/Cargo.toml#L1-L37)
- [vite.config.ts:1-12](file://vite.config.ts#L1-L12)

### tauri.cn.conf.json 的差异与影响

`src-tauri/tauri.cn.conf.json` 是一个极轻量的覆盖文件，只包含三条有效变更：

| 配置项 | 标准版 | CN 版覆盖值 | 影响 |
|---|---|---|---|
| `productName` | `Aurora Launcher` | `Aurora Launcher CN` | 安装程序、任务栏与产品标签名中出现 CN 标识 |
| `identifier` | `com.aurora.launcher` | `com.aurora.launcher.cn` | 应用与安装程序的唯一标识发生偏移，避免两版本在同一台机器的应用注册表层面冲突 |
| `bundle.targets` | `nsis, msi` | `nsis` | CN 版只生成 NSIS 安装程序，不再构建 MSI |

需要注意两点重要语义：

1. 覆盖配置不会自动扩展 `bundle.icon` 和 `bundle.windows`；这两组仍沿用 `tauri.conf.json` 中的图标集合与 WebView2 行为。
2. `version` 没有在此文件中被覆盖，因此两个变体的 Tauri 版本号相同；真正的发行版本由 CI 的 tag 和 `package.json` 共同约束，并通过 `AURORA_BUILD_VERSION` 作为运行时比较依据。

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

`scripts/build-variant.mjs` 以命令行第二个参数决定变体：

- `cn` 被识别为中国大陆变体。
- 任何其他参数或缺省参数都被当作 `standard` 标准变体。

这意味着以下调用都会落入标准构建分支：

```text
node scripts/build-variant.mjs
node scripts/build-variant.mjs standard
node scripts/build-variant.mjs release
```

而只有精确传入 `cn` 才会启用区域锁环境变量、隔离 Cargo 输出目录并追加 CN 配置文件。

### 环境隔离

当检测到 `cn` 变体时，脚本执行两项关键隔离：

| 环境变量 | 标准版 | CN 版 | 原因 |
|---|---|---|---|
| `AURORA_REGION_LOCK` | 保持父进程原值 | `CN` | 在 Rust 编译期标记中国大陆模式 |
| `CARGO_TARGET_DIR` | 继承默认 `target` | `target/cn` | 使两次并行构建互不覆盖中间产物 |
| 其他变量 | 继承 `process.env` | 同上 | 保持签名密钥、CI 令牌等信息传递 |

`tauri.cn.conf.json` 通过 `--config src-tauri/tauri.cn.conf.json` 显式传入 Tauri CLI。该参数必须在 `build` 之后、`--bundles nsis` 之前传入，以保证构建阶段解析到正确的覆盖配置。

### 前端编译与嵌入原理

脚本在真正触发 Rust 编译前，必须依次完成：

1. `node .../typescript/bin/tsc --noEmit`
2. `node .../vite/bin/vite.js build`

这并非简单的前置步骤，而是由 Rust 侧对 `../dist` 的编译期引用决定：

- `tauri.conf.json` 的 `build.frontendDist` 指定 `../dist`。
- `generate_context!` 在 `compile time` 把前端上下文嵌入 Rust 二进制。
- 若前端尚未产出，Rust 构建无法正确获得预期资源描述。
- CI 中也以同样理由单独运行一次前端构建，确保缓存命中场景下 Rust 侧仍然能看到已有 `dist`。

此外，脚本直接调用 Node 可执行文件和 TypeScript、Vite 的真实模块路径，而不是 shell 脚本名。这是因为在 Windows 上，`spawnSync` 遇到 `*.cmd` shim 会返回 `EINVAL`。使用 `path.join("node_modules", "typescript", "bin", "tsc")` 等绝对模块路径能够绕过 Windows 命令扩展处理异常。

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
    CheckViteStatus -->|"是"| BuildArgs["组装 tauri build 参数"]
    BuildArgs --> AppendConfig{"是否处于 cn 变体？"}
    AppendConfig -->|"否"| CallTauri["执行 tauri build --bundles nsis"]
    AppendConfig -->|"是"| CallTauriWithConfig["追加 --config tauri.cn.conf.json"]
    CallTauri --> TauriExit["退出并返回 Tauri 状态"]
    CallTauriWithConfig --> TauriExit
```

**图示来源**
- [build-variant.mjs:1-39](file://scripts/build-variant.mjs#L1-L39)
- [tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)
- [tauri.cn.conf.json:1-7](file://src-tauri/tauri.cn.conf.json#L1-L7)

### 标准版与 CN 版构建命令对比

| 项目 | 标准版 | CN 版 |
|---|---|---|
| npm 入口 | `npm run bundle:standard` | `npm run bundle:cn` |
| 底层命令 | `node scripts/build-variant.mjs standard` | `node scripts/build-variant.mjs cn` |
| `AURORA_REGION_LOCK` | 未设置 | `CN` |
| `CARGO_TARGET_DIR` | 默认 `target` | `target/cn` |
| `bundle.targets` | `nsis, msi` | `nsis` |
| `--config` 参数 | 无 | `src-tauri/tauri.cn.conf.json` |
| 产品名称 | `Aurora Launcher` | `Aurora Launcher CN` |
| 应用标识 | `com.aurora.launcher` | `com.aurora.launcher.cn` |
| Windows 安装程序额外格式 | MSI | 无 |
| 可执行程序命名 | 由 Cargo package name 决定 | 同一 Cargo name，但处于独立 target 目录 |
| 发布产物重命名 | `...-standard-portable.exe`、`...-standard-x64-setup.exe` | `...-cn-restricted-portable.exe`、`...-cn-restricted-x64-setup.exe` |

### CI 中的并发构建支持

`.github/workflows/build-windows.yml` 使用矩阵实现标准版与 CN 版同时构建，并为每个变体设置独立的 `output_dir`：

- 标准版：`target/release`
- CN 版：`target/cn/release`

这与 `CARGO_TARGET_DIR=target/cn` 相互呼应，防止 Rust 中间产物与最终二进制互相覆盖。CI 在前端构建后先运行 `cargo test`，再统一调用 `scripts/build-variant.mjs ${{ matrix.variant }}`。

**章节来源**
- [build-variant.mjs:1-39](file://scripts/build-variant.mjs#L1-L39)
- [package.json:1-30](file://package.json#L1-L30)
- [build-windows.yml:1-133](file://.github/workflows/build-windows.yml#L1-L133)

## 详细组件分析

### 构建脚本的数据流

`build-variant.mjs` 承担了全部构建编排逻辑，包括输入解析、环境变量隔离、前端构建、Rust 编译与退出码传播。

```mermaid
sequenceDiagram
    participant Caller as "开发者或 npm"
    participant Variant as "build-variant.mjs"
    participant Tsc as "TypeScript 编译器"
    participant Vite as "Vite 构建"
    participant Cli as "@tauri-apps/cli"
    participant Cargo as "Rust 工具链"
    participant Dist as "dist 静态资源"

    Caller->>Variant: 传入标准或 cn 参数
    Variant->>Variant: 判断变体并设置环境变量
    Variant->>Tsc: 执行 tsc --noEmit
    Tsc-->>Variant: 类型检查结果
    Variant->>Vite: 执行 vite build
    Vite->>Dist: 输出 ../dist 静态资源
    Dist-->>Vite: 构建完成
    Vite-->>Variant: 构建结果
    Variant->>Cli: 执行 tauri build --bundles nsis
    Cli->>Cargo: 编译 Rust 后端
    Cargo->>Cli: generate_context 读取 dist 上下文
    Cli-->>Variant: 返回安装程序
    Variant->>Caller: 传递退出码
```

**图示来源**
- [build-variant.mjs:1-39](file://scripts/build-variant.mjs#L1-L39)
- [tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)

#### 退出码处理

脚本在每个阻塞式进程后都显式检查 `status`，并将非零结果直接传给进程管理器。这样 `bundle:cn`、`bundle:standard` 在类型检查失败或 Vite 构建失败时，能立即终止整个流水线，避免后续 `tauri build` 基于不完整前端资源继续编译。

### Rust 侧的区域锁联动

区域锁不仅存在于构建入口，还贯穿 Rust 构建与业务判断：

| 文件 | 位置要点 | 作用 |
|---|---|---|
| `build.rs` | `println!("cargo:rerun-if-env-changed=AURORA_REGION_LOCK");` | 环境变量变化时强制重新编译 Rust 代码 |
| `lib.rs` | `option_env!("AURORA_REGION_LOCK") == Some("CN")` | 编译期确定 region lock 是否开启 |
| `lib.rs` | `region_lock_enabled()` | 对外暴露区域锁判断函数 |
| `update.rs` | 根据 region lock 选择更新分支 | 让在线更新行为区分标准版与 CN 版 |

这里的关键点是：`build.rs` 仅记录环境变量变更事件，并不自行读取环境变量；真正使用 `AURORA_REGION_LOCK` 的是 `lib.rs` 中的 `option_env!`。由于 `build.rs` 已声明 rerun，如果旧 `Cargo` 缓存命中但未重建 Rust crate，更改 `AURORA_REGION_LOCK` 后仍可触发重新编译。

```mermaid
stateDiagram-v2
    [*] --> 未配置
    未配置 --> 标准模式 : "环境变量为空或不等于 CN"
    标准模式 --> 区域锁定关闭 : "编译期 option_env 不相等"
    未配置 --> CN 模式 : "AURORA_REGION_LOCK=CN"
    CN 模式 --> 区域锁定开启 : "编译期 option_env 等于 CN"
    区域锁定开启 --> 更新路径区分 : "update.rs 依据区域模式决策"
    区域锁定关闭 --> 更新路径区分 : "标准版正常更新逻辑"
```

**图示来源**
- [build.rs:1-7](file://src-tauri/build.rs#L1-L7)
- [lib.rs:404-428](file://src-tauri/src/lib.rs#L404-L428)
- [update.rs:145](file://src-tauri/src/update.rs#L145)

### 配置对象的类结构映射

虽然 Tauri 配置本身只是 JSON，但从数据结构角度，可以将其建模为一组具有覆盖关系的配置对象。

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
        +Array bundle_targets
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

若要新增一个构建变体，例如“演示版”或“测试版”，建议按以下流程修改：

| 步骤 | 操作 | 影响 |
|---|---|---|
| 1 | 新建 `src-tauri/tauri.xxx.conf.json`，只覆盖需要改动的字段 | 遵循最小覆盖原则，避免重复维护完整配置 |
| 2 | 扩展 `build-variant.mjs`，为传入参数增加分支 | 决定是否设置 `AURORA_REGION_LOCK`、`CARGO_TARGET_DIR`、自定义 `--config` |
| 3 | 如有必要，调整 `CARGO_TARGET_DIR`，避免与 `standard`、`cn` 中间产物交叉 | 提升并行构建稳定性 |
| 4 | 在 `package.json` 补充对应的 npm 脚本 | 使 IDE 与命令行都可以使用 `npm run bundle:xxx` |
| 5 | 在 CI 矩阵中添加 `variant`、`output_dir` | 让自动构建与制品收集生效 |
| 6 | 在制品重命名阶段为新变体添加产物文件名映射 | 保证 Release 文件名具有可读性与区分度 |
| 7 | 如新功能需要编译期环境变量，更新 `src-tauri/build.rs` 的 rerun 规则 | 防止缓存导致旧语义长期生效 |

注意事项：

- 不要复制整个 `tauri.conf.json`；应只覆盖差异字段。
- 新增标识符时使用独立域，例如 `com.aurora.launcher.xxx`。
- 如果新变体需要不同的图标、WebView2 策略或打包目标，应在覆盖文件中显式声明。
- 所有变体都应保留 `ts → vite → tauri build` 的顺序，不要省略前端编译阶段。

**章节来源**
- [build-variant.mjs:1-39](file://scripts/build-variant.mjs#L1-L39)
- [tauri.cn.conf.json:1-7](file://src-tauri/tauri.cn.conf.json#L1-L7)
- [package.json:1-30](file://package.json#L1-L30)
- [build.rs:1-7](file://src-tauri/build.rs#L1-L7)
- [build-windows.yml:1-133](file://.github/workflows/build-windows.yml#L1-L133)

## 依赖关系分析

```mermaid
graph LR
    Npm["package.json 脚本"] --> Variant["scripts/build-variant.mjs"]
    Variant --> TS["typescript/bin/tsc"]
    Variant --> Vite["vite/bin/vite.js"]
    Vite --> Output["../dist"]
    Variant --> TauriCli["@tauri-apps/cli"]
    TauriCli --> TauriConf["tauri.conf.json"]
    TauriCli --> CnConf["tauri.cn.conf.json"]
    TauriCli --> CargoRoot["Cargo.toml"]
    CargoRoot --> Backend["src-tauri/Cargo.toml"]
    Backend --> BuildRust["build.rs"]
    BuildRust --> LibRs["src/lib.rs"]
    LibRs --> RegionLock["AURORA_REGION_LOCK"]
    RegionLock --> Update["src/update.rs"]
```

**图示来源**
- [package.json:1-30](file://package.json#L1-L30)
- [build-variant.mjs:1-39](file://scripts/build-variant.mjs#L1-L39)
- [Cargo.toml:1-14](file://Cargo.toml#L1-L14)
- [src-tauri/Cargo.toml:1-37](file://src-tauri/Cargo.toml#L1-L37)
- [build.rs:1-7](file://src-tauri/build.rs#L1-L7)
- [lib.rs:404-428](file://src-tauri/src/lib.rs#L404-L428)

关键依赖特征如下：

| 依赖层 | 依赖方 | 被依赖方 | 耦合性质 |
|---|---|---|---|
| npm 层 | `package.json` | `scripts/build-variant.mjs` | 弱耦合，可通过 npm 脚本解耦直接调用 |
| 构建脚本层 | `build-variant.mjs` | `tsc`、`vite`、`tauri` CLI | 固定路径调用，改动需同步 `node_modules` 结构 |
| Tauri 层 | `@tauri-apps/cli` | `tauri.conf.json` / `tauri.cn.conf.json` | 由 `--config` 参数决定覆盖组合 |
| Rust 层 | `Cargo.toml`、`tauri` crate | `build.rs`、`lib.rs`、`update.rs` | `build.rs` 与 `lib.rs` 通过环境变量形成双向协作 |
| CI 层 | `build-windows.yml` | `build-variant.mjs` | CI 使用矩阵驱动两个变体，产物路径与命名强关联 |

## 性能与输出产物

### 构建时间影响因素

- **TypeScript 类型检查采用 `--noEmit`**，只进行类型推断而不生成 JavaScript，避免增量类型检查与 Vite 输出重复工作。
- **Vite 前端构建只输出 `../dist`**，不包含任何 Rust 源码或 Cargo crate。
- **Rust 发布优化位于 `Cargo.toml` 顶层 `[profile.release]`**，包括 strip、fat LTO、单 codegen-units、`panic=abort` 和目标平台优化等级。这些选项主要提升发布二进制体积和安全性，但会增加单次构建时间。
- **并行变体构建依靠独立 `CARGO_TARGET_DIR` 与 CI 矩阵**，标准版与 CN 版互不影响 Rust 中间产物。

### 输出位置约定

| 产物 | 标准版 | CN 版 |
|---|---|---|
| Cargo 输出基目录 | `target` | `target/cn` |
| Release 二进制 | `target/release/aurora-launcher.exe` | `target/cn/release/aurora-launcher.exe` |
| NSIS 安装包 | `target/release/bundle/nsis/*` | `target/cn/release/bundle/nsis/*` |
| MSI 安装包 | `target/release/bundle/msi/*` | 不生成 |

注意：Cargo crate 名称为 `aurora-launcher`，因此原始输出文件名不含 `standard` 或 `cn`；发布命名发生在 CI 的 `Collect artifacts` 和 `Prepare release assets` 阶段。

**章节来源**
- [build-variant.mjs:1-39](file://scripts/build-variant.mjs#L1-L39)
- [Cargo.toml:1-14](file://Cargo.toml#L1-L14)
- [build-windows.yml:1-133](file://.github/workflows/build-windows.yml#L1-L133)

## 故障排查指南

### 构建时报错找不到 dist

**现象**：Rust 构建阶段无法读取期望的前端上下文路径。

**原因**：`generate_context!` 在编译期读取 `../dist`；若 TypeScript 或 Vite 未成功产出，Rust 可能因上下文缺失而失败。

**处理方式**：

- 先运行 `npm run build`，确认 `dist` 目录存在且非空。
- 使用 `bundle:standard` 或 `bundle:cn` 而不是直接调用 `tauri build`，以获得完整的前端构建顺序。
- 若手动调用 Tauri CLI，请确保 `frontendDist` 所指向目录已由 Vite 生成。

### Windows 下 spawnSync 返回 EINVAL

**现象**：在 Windows 终端执行前端或 Tauri 构建时出现 `EINVAL`。

**原因**：`spawnSync` 在某些路径下调用 `.cmd` shim 会被 Windows Shell 拒绝。

**处理方式**：脚本已通过 `path.join("node_modules", "typescript", "bin", "tsc")` 和 `path.join("node_modules", "vite", "bin", "vite.js")` 直接定位模块可执行文件，避免依赖 PATH 中的命令扩展。修改脚本时应保持这一模式，不要退回 `npm run xxx` 或全局 npm 脚本包装层。

### CN 构建使用了旧的区域限制语义

**现象**：修改了环境变量后，CN 构建仍像标准版一样运行，或标准构建表现出区域限制。

**原因**：Rust crate 可能命中缓存，没有感知 `AURORA_REGION_LOCK` 的变化。

**处理方式**：

- `build.rs` 已经使用 `cargo:rerun-if-env-changed=AURORA_REGION_LOCK`，正常情况下环境变量变化应触发重新编译。
- 若仍处于缓存命中态，清除 `Cargo` 缓存后重新构建。
- 确认调用命令确实传入了 `cn`，并设置了 `CARGO_TARGET_DIR=target/cn`。

### CI 中两个变体互相覆盖

**现象**：标准版与 CN 版并行构建时最终产物错位。

**原因**：共享 `target` 目录或混淆 `output_dir`。

**处理方式**：

- 维持 `CARGO_TARGET_DIR=target/cn`。
- 保持 CI 中 `output_dir` 矩阵与 `matrix.variant` 一致。
- 制品收集路径应与 `matrix.output_dir` 匹配。

### CN 版缺少 MSI 或图标异常

**现象**：CN 版安装包格式与预期不一致，或图标未能覆盖。

**原因**：`tauri.cn.conf.json` 将 `bundle.targets` 覆盖为 `nsis`，会移除 `msi`。图标与 `webviewInstallMode` 未被覆盖，会继承标准配置。

**处理方式**：若 CN 版确实也需要 MSI，应在覆盖文件中把 `bundle.targets` 写回 `[nsis, msi]`，而不是删除该字段。

**章节来源**
- [build-variant.mjs:1-39](file://scripts/build-variant.mjs#L1-L39)
- [build.rs:1-7](file://src-tauri/build.rs#L1-L7)
- [tauri.cn.conf.json:1-7](file://src-tauri/tauri.cn.conf.json#L1-L7)
- [build-windows.yml:1-133](file://.github/workflows/build-windows.yml#L1-L133)

## 结论

本项目的双变体构建机制由三层配合而成：

1. **配置层**：`tauri.conf.json` 维护完整默认配置，`tauri.cn.conf.json` 仅覆盖产品名称、应用标识和包目标。
2. **构建脚本层**：`build-variant.mjs` 以 `cn` 或 `standard` 参数驱动环境变量隔离、前端编译顺序和 CN 配置追加。
3. **Rust 编译层**：`build.rs` 跟踪环境变量变化，`lib.rs` 通过编译期环境变量决定区域锁状态，`update.rs` 进一步差异化更新路径。

对扩展者而言，最佳实践是：

- 保持最小化覆盖配置。
- 保持 TypeScript 检查 → Vite 构建 → Tauri 构建的顺序不变。
- 使用独立 `CARGO_TARGET_DIR` 支持并行构建。
- 用独立 `identifier` 区分不同分发变体。
- 在 CI 中同步更新变体矩阵、输出目录和产物命名。

只要这三层保持对齐，就可以在不过度复制配置的前提下稳定新增任意新的产品变体。