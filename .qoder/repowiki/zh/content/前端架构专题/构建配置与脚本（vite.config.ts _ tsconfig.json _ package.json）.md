# 构建配置与脚本（vite.config.ts / tsconfig.json / package.json）

<cite>
**本文档引用的文件**   
- [vite.config.ts](file://vite.config.ts)
- [tsconfig.json](file://tsconfig.json)
- [package.json](file://package.json)
- [scripts/build-variant.mjs](file://scripts/build-variant.mjs)
- [.github/workflows/build-windows.yml](file:.github/workflows/build-windows.yml)
- [src/main.tsx](file://src/main.tsx)
- [src/App.tsx](file://src/App.tsx)
- [index.html](file://index.html)
- [src-tauri/tauri.conf.json](file://src-tauri/tauri.conf.json)
- [src-tauri/tauri.cn.conf.json](file://src-tauri/tauri.cn.conf.json)
</cite>

## 目录

1. [引言](#引言)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [详细组件分析](#详细组件分析)
6. [依赖关系分析](#依赖关系分析)
7. [性能考虑](#性能考虑)
8. [故障排查指南](#故障排查指南)
9. [结论](#结论)
10. [附录](#附录)

## 引言

本文件聚焦 Aurora Launcher 前端工程的构建与工程化配置，围绕三个核心配置文件展开：

- `vite.config.ts`：定义 Vite 插件、开发服务器端口与源码监听策略。
- `tsconfig.json`：定义 TypeScript 编译目标、模块解析方式与只读类型检查语义。
- `package.json`：串联 `dev`、`build`、`preview`、`tauri`、`icons`、`bundle:windows`、`bundle:standard`、`bundle:cn` 等脚本链路。

同时说明 Tauri CLI 如何把 `dist` 作为前端产物打包为 `nsis` 与 `msi`，以及 CI 中向 `v*` 标签推送时的构建矩阵、签名、签名与发布流程。最后给出启动顺序、产物结构、常见问题和排错方法。

## 项目结构

前端源码位于根目录下：

- HTML 入口为 `index.html`，其中声明 `root` 挂载点和 `/src/main.tsx` 模块脚本。
- React 应用入口在 `src/main.tsx`，通过 `createRoot` 渲染 `App`。
- 主界面逻辑位于 `src/App.tsx`。
- Tauri 前端配置位于 `src-tauri/tauri.conf.json`，中国版变体覆盖配置位于 `src-tauri/tauri.cn.conf.json`。
- 构建变体调度逻辑位于 `scripts/build-variant.mjs`。
- Windows 发布流水线位于 `.github/workflows/build-windows.yml`。

```mermaid
graph TB
    IndexHtml["HTML 入口<br/>index.html"]
    MainTsx["React 应用入口<br/>src/main.tsx"]
    AppTsx["主界面逻辑<br/>src/App.tsx"]
    ViteConfig["Vite 构建配置<br/>vite.config.ts"]
    TsConfig["TypeScript 类型配置<br/>tsconfig.json"]
    PackageJson["包脚本与依赖<br/>package.json"]
    BuildVariant["变体构建调度脚本<br/>scripts/build-variant.mjs"]
    TauriConf["Tauri 前端资源配置<br/>src-tauri/tauri.conf.json"]
    TauriCnConf["Tauri 中国版覆盖配置<br/>src-tauri/tauri.cn.conf.json"]
    Dist["Vite 构建产物<br/>dist"]
    Installer["Windows 安装程序<br/>nsis/msi"]
    Workflow["Windows CI 工作流<br/>.github/workflows/build-windows.yml"]

    IndexHtml --> MainTsx
    MainTsx --> AppTsx
    PackageJson --> ViteConfig
    PackageJson --> TsConfig
    PackageJson --> BuildVariant
    BuildVariant --> Dist
    BuildVariant --> TauriConf
    BuildVariant --> TauriCnConf
    TauriConf --> Dist
    TauriConf --> Installer
    TauriCnConf --> Installer
    Workflow --> BuildVariant
    Workflow --> Installer
```

**图表来源**

- [vite.config.ts:1-12](file://vite.config.ts#L1-L12)
- [tsconfig.json:1-20](file://tsconfig.json#L1-L20)
- [package.json:1-30](file://package.json#L1-L30)
- [scripts/build-variant.mjs:1-39](file://scripts/build-variant.mjs#L1-L39)
- [src-tauri/tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)
- [src-tauri/tauri.cn.conf.json:1-7](file://src-tauri/tauri.cn.conf.json#L1-L7)
- [.github/workflows/build-windows.yml:1-133](file:.github/workflows/build-windows.yml#L1-L133)

**本节来源**

- [vite.config.ts:1-12](file://vite.config.ts#L1-L12)
- [tsconfig.json:1-20](file://tsconfig.json#L1-L20)
- [package.json:1-30](file://package.json#L1-L30)
- [scripts/build-variant.mjs:1-39](file://scripts/build-variant.mjs#L1-L39)
- [src/main.tsx:1-10](file://src/main.tsx#L1-L10)
- [index.html:1-13](file://index.html#L1-L13)
- [src-tauri/tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)
- [src-tauri/tauri.cn.conf.json:1-7](file://src-tauri/tauri.cn.conf.json#L1-L7)
- [.github/workflows/build-windows.yml:1-133](file:.github/workflows/build-windows.yml#L1-L133)

## 核心组件

### Vite 配置语义

`vite.config.ts` 是前端构建行为的核心控制点：

| 配置项 | 值或含义 | 对构建的影响 |
|---|---|---|
| `plugins` | `@vitejs/plugin-react` | 启用 React JSX 转换、HMR 与 React Fast Refresh。 |
| `clearScreen` | `false` | 禁用终端清空；避免开发或预览过程中频繁刷新屏幕导致日志被截断。 |
| `server.port` | `1420` | 开发服务器默认监听 `http://localhost:1420`。 |
| `server.strictPort` | `true` | 若端口被占用则直接失败，不自动降级到下一个空闲端口。 |
| `server.watch.ignored` | `["**/src-tauri/**"]` | Vite 热更新时忽略 Rust 后端目录，避免无效重建。 |

端口固定与强制端口共同保证 Tauri 的 `devUrl` 稳定指向 `http://localhost:1420`。如果该端口被其他进程占用，`dev` 命令不会悄悄切换到 1421 或其他端口，而是明确退出并报错。这种“快速失败”语义更适合桌面端，因为 Tauri 调试窗口的地址必须可预测。

`server.watch.ignored` 的作用是告诉 Vite 的 file watcher 不要监听 `src-tauri` 下的 Rust 源码。Rust 构建本身由 `cargo build`、`tauri build` 或 `cargo test` 驱动；Vite 的职责仅限于前端。如果未排除该目录，每次修改后端代码都会触发一次前端增量重新构建，从而产生大量无意义的 vite rebuild 日志，拖慢开发体验。

**本节来源**

- [vite.config.ts:1-12](file://vite.config.ts#L1-L12)

### TypeScript 配置语义

`tsconfig.json` 定义了类型系统与模块解析规则，其关键选项如下：

| 配置项 | 值 | 语义 |
|---|---|---|
| `target` | `ES2022` | 指定语言特性目标，确保生成的 JS 使用 ES2022 兼容语法。 |
| `lib` | `["ES22", "DOM", "DOM.Iterable"]` | 引入运行时 API 类型，包含 JavaScript 标准库、浏览器 DOM 及 iterable 类型。 |
| `module` | `ESNext` | TypeScript 模块语法按 ES 最新模块形式处理。 |
| `moduleResolution` | `Bundler` | 采用 bundler 风格路径解析，适配 Vite、esbuild 等现代构建工具。 |
| `jsx` | `react-jsx` | 启用新的 React JSX 转换方案，让 JSX 由编译器转换为 `jsx-runtime` 调用。 |
| `isolatedModules` | `true` | 要求每个文件能被独立转译，便于 Vite、esbuild、SWC 做单文件增量处理。 |
| `noEmit` | `true` | 不进行类型输出；仅做类型检查，实际 JS 由 Vite 产出。 |
| `skipLibCheck` | `true` | 跳过 node_modules 中类型文件的完整性检查，加快类型检查速度。 |
| `include` | `["src"]` | 仅纳入前端源码目录参与类型检查。 |

这一组配置的协同方式是：

- `tsconfig.json` 负责类型系统、语言目标与模块解析约束。
- `tsc --noEmit` 负责只验类型、不产出 JS。
- `vite build` 负责根据 `vite.config.ts` 与运行时依赖图最终生成 `dist`。
- `isolatedModules` 与 `jsx: react-jsx` 共同确保单文件转换模型符合 Vite 生态。

**本节来源**

- [tsconfig.json:1-20](file://tsconfig.json#L1-L20)

### 包脚本与完整链路

`package.json` 提供开发与发布所需的全部脚本：

| 脚本 | 命令语义 |
|---|---|
| `dev` | 启动 Vite 开发服务器，监听 `localhost:1420`。 |
| `build` | 先执行 `tsc --noEmit` 类型检查，再执行 `vite build`，将产物写入 `dist`。 |
| `preview` | 以静态服务形式预览 `dist` 构建产物。 |
| `tauri` | 直接调用 Tauri CLI，用于开发和构建。 |
| `icons` | 执行图标生成脚本 `scripts/generate-icons.mjs`。 |
| `bundle:windows` | 调用 `scripts/build-variant.mjs standard`，构建标准版安装包。 |
| `bundle:standard` | 与 `bundle:windows` 等价，显式传入 `standard` 变体。 |
| `bundle:cn` | 调用 `scripts/build-variant.mjs cn`，构建中国大陆受限版安装包。 |

`build` 脚本的语义是“先类型检查、后构建”。这是防止错误类型混入发布产物的重要闸门：如果 tsc 返回非零状态，后续 `vite build` 不会继续执行。

**本节来源**

- [package.json:1-30](file://package.json#L1-L30)

## 架构总览

从配置角度，前端、Tauri 与 CI 形成一条清晰管线。Vite 构建前端；Tauri 读取 `frontendDist` 并把 `../dist` 嵌入安装器；CI 推送 `v*` 标签时执行构建矩阵。

```mermaid
flowchart TD
    Source["前端源码<br/>src/* 与 index.html"]
    TypeCheck["TypeScript 类型检查<br/>tsc --noEmit"]
    ViteBuild["Vite 构建<br/>vite config"]
    DistDir["静态前端产物<br/>dist"]
    TauriCli["Tauri CLI<br/>tauri.js"]
    FrontendConf["前端配置<br/>frontendDist: ../dist"]
    BundleTarget["安装包目标<br/>nsis 与 msi"]
    Installer["Windows 安装程序"]
    TagPush["向 v* 标签推送"]

    Source --> TypeCheck
    Source --> ViteBuild
    TypeCheck --> DistDir
    ViteBuild --> DistDir
    DistDir --> FrontendConf
    FrontendConf --> TauriCli
    TauriCli --> BundleTarget
    BundleTarget --> Installer
    TagPush --> TauriCli
```

**图表来源**

- [vite.config.ts:1-12](file://vite.config.ts#L1-L12)
- [package.json:1-30](file://package.json#L1-L30)
- [scripts/build-variant.mjs:1-39](file://scripts/build-variant.mjs#L1-L39)
- [src-tauri/tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)
- [.github/workflows/build-windows.yml:1-133](file:.github/workflows/build-windows.yml#L1-L133)

## 详细组件分析

### Vite 插件与严格端口语义

Vite 使用 `@vitejs/plugin-react` 作为唯一业务插件。它负责：

- 识别 `.tsx` 中的 React JSX。
- 启用 React Fast Refresh。
- 配合 `jsx: react-jsx` 进行现代 JSX 转换。

`strictPort: true` 是关键的部署友好设定。开发环境中，开发者很可能已经启用了旧窗口、代理或其他服务占用 1420 端口。若允许自动换端口，可能出现“Vite 启动成功”，但 Tauri 仍然连接 `localhost:1420`，造成界面空白或加载失败。强制端口能把这类问题前置为明确的命令行错误。

**本节来源**

- [vite.config.ts:1-12](file://vite.config.ts#L1-L12)

### src-tauri 监听排除语义

`watch.ignored` 中的 `**/src-tauri/**` 表示递归匹配任意层级的 `src-tauri` 子目录。Vite 的文件监听基于该列表过滤事件，未被忽略的后端 Rust 变更不会进入前端 HMR 流程。

排除范围并非指 Rust 代码无法被重新构建，而是指 Vite 不应把它当作前端依赖图的一部分。Rust 后端由以下路径驱动：

1. `npm run build` 或 `tauri` 内部调用的 Vite 构建。
2. `scripts/build-variant.mjs` 中的 `tsc --noEmit`、`vite build`。
3. `tauri build` 触发的 Cargo 构建链。

因此，`watch.ignored` 只做“Vite 不再因为后端修改而重建前端”的约束，不影响 `cargo` 或 Tauri 构建后端。

**本节来源**

- [vite.config.ts:1-12](file://vite.config.ts#L1-L12)
- [scripts/build-variant.mjs:1-39](file://scripts/build-variant.mjs#L1-L39)

### TypeScript 与 Vite 的构建协同

TypeScript 配置强调两件事：

1. 类型检查与构建解耦：`noEmit: true` 保证 tsc 不产生 JS，JS 由 Vite 产出。
2. 单文件转换模型：`isolatedModules: true` 配合 `moduleResolution: Bundler`，满足 Vite 底层 esbuild 的单文件转换假设。

`build` 脚本的顺序非常重要：`tsc --noEmit` 在前可以尽早发现类型错误，避免把有问题的源码提交进产物。不过需注意，`scripts/build-variant.mjs` 会再次运行 `tsc --noEmit`，因此 `bundle:*` 实际上会在 Node 子进程中重复做一次类型检查。这是安全冗余，不是冲突。

```mermaid
flowchart LR
    TSConfig["tsconfig.json<br/>类型与模块约束"] --> TSC["tsc --noEmit<br/>只校验类型"]
    ViteConfig["vite.config.ts<br/>插件、端口、watch"] --> Vite["vite build<br/>产出 dist"]
    TSC --> Gate{"类型校验通过?"}
    Gate -->|否| Block["阻断构建流程"]
    Gate -->|是| Vite
    Vite --> Dist["dist 静态资源"]
```

**图表来源**

- [tsconfig.json:1-20](file://tsconfig.json#L1-L20)
- [vite.config.ts:1-12](file://vite.config.ts#L1-L12)
- [package.json:1-30](file://package.json#L1-L30)
- [scripts/build-variant.mjs:1-39](file://scripts/build-variant.mjs#L1-L39)

**本节来源**

- [tsconfig.json:1-20](file://tsconfig.json#L1-L20)
- [vite.config.ts:1-12](file://vite.config.ts#L1-L12)
- [package.json:1-30](file://package.json#L1-L30)
- [scripts/build-variant.mjs:1-39](file://scripts/build-variant.mjs#L1-L39)

### scripts/build-variant.mjs：变体调度

该脚本承担两个职责：

- 根据参数选择 `standard` 或 `cn` 变体。
- 按固定顺序执行 `tsc --noEmit`、`vite build`、`tauri build`。

变体差异包括：

| 维度 | standard | cn |
|---|---|---|
| 参数 | `standard` | `cn` |
| 环境变量 `AURORA_REGION_LOCK` | 未设置 | 设置为 `CN` |
| Cargo 目标目录 | 默认 `target` | 切换为 `target/cn` |
| Tauri 配置 | `src-tauri/tauri.conf.json` | 追加 `--config src-tauri/tauri.cn.conf.json` |
| 输出产物 | `target/release` | `target/cn/release` |
| 包名标识 | 标准产品名 | 产品名改为中国版名称 |

脚本注释指出：`generate_context!` 会在编译期嵌入 `../dist`，因此前端必须先构建完成。同时脚本绕过 `.cmd` 壳包装，直接调用 `node` 执行 `typescript/bin/tsc` 与 `vite/bin/vite.js`，以避免 Windows 下 `spawnSync` 抛出 `EINVAL`。

```mermaid
sequenceDiagram
    participant User as "开发者或 CI"
    participant Variant as "build-variant.mjs"
    participant TSC as "TypeScript 类型检查"
    participant Vite as "Vite 构建"
    participant Tauri as "Tauri CLI"
    participant Dist as "dist 静态资源"
    participant Target as "Cargo 与安装器输出"

    User->>Variant: 传入 standard 或 cn
    Variant->>TSC: 执行 tsc --noEmit
    TSC-->>Variant: 返回状态
    Variant->>Variant: 判定类型检查是否失败
    Variant->>Vite: 执行 vite build
    Vite->>Dist: 写入 dist
    Variant->>Tauri: 执行 tauri build
    Tauri->>Target: 生成 nsis 或 msi 安装包
    Tauri-->>User: 返回最终产物路径
```

**图表来源**

- [scripts/build-variant.mjs:1-39](file://scripts/build-variant.mjs#L1-L39)
- [src-tauri/tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)
- [src-tauri/tauri.cn.conf.json:1-7](file://src-tauri/tauri.cn.conf.json#L1-L7)

**本节来源**

- [scripts/build-variant.mjs:1-39](file://scripts/build-variant.mjs#L1-L39)

### Tauri CLI 与 dist 绑定方式

Tauri 前端配置中的关键字段如下：

| 字段 | 值 | 作用 |
|---|---|---|
| `productName` | `Aurora Launcher` | Windows 产品名称。 |
| `version` | `0.7.3` | 产品版本。 |
| `identifier` | `com.aurora.launcher` | 平台应用标识。 |
| `build.frontendDist` | `../dist` | 告知 Tauri 将项目根目录下 `dist` 中的静态资源作为前端资源。 |
| `build.devUrl` | `http://localhost:1420` | 开发模式下加载 Vite 开发服务器。 |
| `build.beforeDevCommand` | `npm run dev` | `tauri dev` 前自动启动 Vite。 |
| `build.beforeBuildCommand` | `npm run build` | `tauri build` 前自动构建前端。 |
| `bundle.targets` | `["nsis", "msi"]` | 默认同时生成 Windows nsis 安装器与 msi。 |
| `plugins.opener` | `{}` | 启用链接打开能力。 |

标准版使用默认配置；中国版使用 `src-tauri/tauri.cn.conf.json` 覆盖：

- `productName` 改为中国版名称。
- `identifier` 改为 `com.aurora.launcher.cn`。
- `bundle.targets` 限定为 `["nsis"]`，不生成 msi。

这意味着同一份前端源码，可通过不同 Tauri 配置文件生成不同的安装包标识、名称和目标格式。

**本节来源**

- [src-tauri/tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)
- [src-tauri/tauri.cn.conf.json:1-7](file://src-tauri/tauri.cn.conf.json#L1-L7)
- [package.json:1-30](file://package.json#L1-L30)

### CI：tag push 到 v\* 的触发分支与工作矩阵

`.github/workflows/build-windows.yml` 的触发条件为：

- `workflow_dispatch`：手动触发。
- `push.tags`：匹配 `v*` 的 Git tag。

构建阶段包含双矩阵：

| matrix.variant | output_dir | 说明 |
|---|---|---|
| `standard` | `target/release` | 标准 Windows 构建。 |
| `cn` | `target/cn/release` | 中国大陆版构建。 |

流程要点：

1. 检出仓库。
2. 安装 Node 22 并缓存 npm。
3. 安装 Rust toolchain 并启用 rust-cache。
4. `npm ci` 安装前端依赖。
5. 执行 `tsc --noEmit && vite build`，确保 `dist` 在 Cargo 编译前存在。
6. 运行 `cargo test --manifest-path src-tauri/Cargo.toml`。
7. 通过 `scripts/build-variant.mjs <variant>` 生成对应安装包。
8. 收集 `*.exe` 可执行程序与 `bundle/nsis/*.exe` 安装程序。
9. 可选执行 Windows 代码签名。
10. 上传 artifact。
11. `release` job 仅在 `refs/tags/v` 前缀下执行，验证 tag 与 `package.json` 版本一致，并创建 GitHub Release。

tag 版本校验允许两种形式：

- 大版本：tag 完全等于 `package.json` 的 `version`。
- 小版本：tag 以 `package.json` 版本加额外第四段起始，例如 `vX.Y.Z.W`。

**本节来源**

- [.github/workflows/build-windows.yml:1-133](file:.github/workflows/build-windows.yml#L1-L133)

## 依赖关系分析

前端构建相关依赖可分为运行时依赖与开发依赖：

| 类别 | 包 | 角色 |
|---|---|---|
| 运行时依赖 | `react`、`react-dom` | React 应用运行时。 |
| 运行时依赖 | `@tauri-apps/api` | 前端访问 Tauri IPC、webview、event 等能力。 |
| 运行时依赖 | `lucide-react` | React 图标组件库。 |
| 开发依赖 | `vite` | 开发与构建引擎。 |
| 开发依赖 | `@vitejs/plugin-react` | React JSX 插件。 |
| 开发依赖 | `typescript` | 类型检查与类型引用。 |
| 开发依赖 | `@tauri-apps/cli` | Tauri 开发与打包 CLI。 |
| 开发依赖 | `@types/react`、`@types/react-dom` | React 类型声明。 |

构建链路可归纳为：

```mermaid
graph TB
    NpmScript["package.json scripts"]
    TS["typescript"]
    Vite["vite"]
    Tauri["@tauri-apps/cli"]
    Config["tsconfig.json<br/>vite.config.ts<br/>tauri.conf.json"]
    Source["src 前端源码"]
    Dist["dist"]
    Binaries["Windows 二进制与安装器"]

    NpmScript --> TS
    NpmScript --> Vite
    NpmScript --> Tauri
    Config --> Source
    TS --> Dist
    Vite --> Dist
    Dist --> Tauri
    Tauri --> Binaries
```

**图表来源**

- [package.json:1-30](file://package.json#L1-L30)
- [tsconfig.json:1-20](file://tsconfig.json#L1-L20)
- [vite.config.ts:1-12](file://vite.config.ts#L1-L12)
- [scripts/build-variant.mjs:1-39](file://scripts/build-variant.mjs#L1-L39)

**本节来源**

- [package.json:1-30](file://package.json#L1-L30)
- [scripts/build-variant.mjs:1-39](file://scripts/build-variant.mjs#L1-L39)

## 性能考虑

针对本次文档目标的前端构建场景，建议关注以下方面：

1. **避免无关重建。**  
   `server.watch.ignored` 已排除 `src-tauri`。若未来新增 Rust 相关目录，应一并加入 Vite watch 的忽略列表，防止无效 frontend rebuild。

2. **区分类型检查与构建成本。**  
   `tsc` 做纯类型检查，不输出文件；`vite build` 才产出产物。两者目的不同，不应互相替代。CI 中两次执行 tsc 是冗余而非错误，有利于保证构建输入一致性。

3. **限制打包目标以提升迭代速度。**  
   `tauri.conf.json` 默认同时产出 `nsis` 与 `msi`。本地开发若仅需测试 nsis，可在临时配置中缩小 `targets`；但正式发布需保留两个目标以满足分发需求。

4. **保持端口稳定降低调试时间。**  
   `strictPort: true` 牺牲了自动换端口的便利性，换取确定性调试地址，适合桌面应用集成场景。

5. **避免 .cmd shim 导致的 spawn 异常。**  
   `scripts/build-variant.mjs` 直接调用 `node_modules/typescript/bin/tsc` 与 `vite/bin/vite.js`，避免 Windows 下 `spawnSync` 通过 `.cmd` 引发的 `EINVAL`。

[本节属于通用指导内容]

## 故障排查指南

### 端口被占用

**症状：** 运行 `dev` 或 `tauri dev` 时提示端口不可用。

**原因：** `server.port: 1420` 且 `strictPort: true`。

**处理步骤：**

1. 确认是否有旧窗口仍在监听 1420。
2. 关闭占用进程或使用任务管理器终止残留 Node、Tauri 或 VS Code Tauri 扩展进程。
3. 重新启动开发流程。
4. 若确需修改开发端口，需同步更新 `tauri.conf.json` 中的 `devUrl`。

**风险提醒：** 若把 `strictPort` 改为 `false`，Vite 会自动换端口，但 Tauri 仍可能连接 1420，导致界面加载失败。

**本节来源**

- [vite.config.ts:1-12](file://vite.config.ts#L1-L12)
- [src-tauri/tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)

### tsc 类型报错阻断构建

**症状：** `npm run build` 或 `bundle:standard`、`bundle:cn` 中途失败，但未看到 `dist`。

**原因：** `build` 脚本使用 `&&` 连接 `tsc --noEmit` 与 `vite build`；`scripts/build-variant.mjs` 也显式判断 `tsc.status`。

**处理步骤：**

1. 优先查看 tsc 输出的类型错误文件与行号。
2. 修复类型后再执行对应脚本。
3. 若只想临时跳过类型检查以定位构建问题，不建议直接改脚本，应先解决类型问题；类型检查失败时应阻断后续构建。

**注意：** 类型错误不会产出干净 `dist`，发布流程也不会接受不完整产物。

**本节来源**

- [package.json:1-30](file://package.json#L1-L30)
- [scripts/build-variant.mjs:1-39](file://scripts/build-variant.mjs#L1-L39)

### 忽略 src-tauri 未生效导致反复重建

**症状：** 修改 Rust 后端代码后，终端出现大量前端 rebuild 日志。

**原因：** 可能的情况包括：

- `server.watch.ignored` 被改动或删除。
- Vite 通过其他插件或自定义 watcher 重新注册了对 `src-tauri` 的监听。
- 当前运行的 Vite 实例未重新读取配置。

**处理步骤：**

1. 检查 `vite.config.ts` 中 `watch.ignored` 是否存在且包含 `src-tauri`。
2. 完全重启 Vite 开发服务器。
3. 确认没有第三方插件重写 `server.watch`。
4. 确认没有直接以其他方式监听 `src-tauri`。

**本节来源**

- [vite.config.ts:1-12](file://vite.config.ts#L1-L12)

### 变体产物路径不一致

**症状：** 构建 cn 版后找不到预期安装包。

**原因：** cn 变体会改变 `CARGO_TARGET_DIR` 为 `target/cn`，并附加 `--config src-tauri/tauri.cn.conf.json`。

**处理步骤：**

1. 区分 `bundle:standard` 与 `bundle:cn` 的输出目录。
2. 标准版产物通常位于 `target/release`。
3. 中国版产物通常位于 `target/cn/release`。
4. CI 通过 `matrix.output_dir` 明确映射两类目录，避免路径混淆。

**本节来源**

- [scripts/build-variant.mjs:1-39](file://scripts/build-variant.mjs#L1-L39)
- [src-tauri/tauri.cn.conf.json:1-7](file://src-tauri/tauri.cn.conf.json#L1-L7)
- [.github/workflows/build-windows.yml:1-133](file:.github/workflows/build-windows.yml#L1-L133)

### 发布 tag 与 package.json 版本不匹配

**症状：** `release` job 失败，提示 tag 与 package.json 不一致。

**原因：** CI 会校验 tag 和 `package.json.version`。

**处理步骤：**

1. 大版本发布时，同时提交 `package.json` 和 `vX.Y.Z` 标签。
2. 小版本发布时，tag 可为 `vX.Y.Z.W`，前三段需与 `package.json` 一致。
3. 调整版本号后再打 tag。

**本节来源**

- [.github/workflows/build-windows.yml:1-133](file:.github/workflows/build-windows.yml#L1-L133)
- [package.json:1-30](file://package.json#L1-L30)

## 结论

Aurora Launcher 前端构建的核心并不复杂，关键在于职责边界清晰：

- `tsconfig.json` 管理类型系统与语言目标。
- `vite.config.ts` 管理 React 插件、开发服务器端口、严格端口语义与源码监听范围。
- `package.json` 提供标准化脚本入口。
- `scripts/build-variant.mjs` 统一调度变体、类型检查、前端构建与 Tauri 打包。
- `src-tauri/tauri.conf.json` 与 `tauri.cn.conf.json` 分别驱动标准版与中国版发行配置。
- CI 通过 tag push 到 `v*` 触发标准版与 CN 版双矩阵构建，并进行 release 命名、SHA256 校验文件生成与制品上传。

遵循本文件描述的启动顺序、产物目录与故障排查流程，可以有效减少端口污染、类型泄漏、无效重建、变体路径混乱等常见问题。

[本节属于总结性内容]

## 附录

### 开发环境启动顺序

推荐的标准顺序是：

1. 安装依赖。
2. 通过 `dev` 启动 Vite，监听 `localhost:1420`。
3. 使用 Tauri CLI 启动桌面窗口，此时 Tauri 会加载 `http://localhost:1420`。
4. 修改前端源码时，由 Vite 热更新 UI。
5. 修改 Rust 后端源码时，由 Tauri 与 Cargo 重新构建后端。
6. 构建前先用 `build` 或 `bundle:*` 执行类型检查与静态构建。
7. 正式安装包通过 `bundle:standard` 或 `bundle:cn` 生成。

### 产物目录结构总览

| 目录或文件 | 说明 |
|---|---|
| `src` | 前端 TypeScript 与 React 源码。 |
| `index.html` | HTML 页面入口。 |
| `dist` | Vite 构建产出的静态资源，由 Tauri 的 `frontendDist` 使用。 |
| `target` | 标准版 Cargo 产物，含 `release`。 |
| `target/cn` | 中国版 Cargo 产物，含 `cn/release`。 |
| `src-tauri` | Tauri 后端与打包配置。 |

**本节来源**

- [vite.config.ts:1-12](file://vite.config.ts#L1-L12)
- [src-tauri/tauri.conf.json:1-49](file://src-tauri/tauri.conf.json#L1-L49)
- [scripts/build-variant.mjs:1-39](file://scripts/build-variant.mjs#L1-L39)