# 根组件与全局状态路由（App.tsx）

<cite>
**本文引用的文件**   
- [src/App.tsx](file://src/App.tsx)
- [src/api.ts](file://src/api.ts)
- [src/main.tsx](file://src/main.tsx)
- [src/styles.css](file://src/styles.css)
- [package.json](file://package.json)
- [README.md](file://README.md)
</cite>

## 目录

1. [文档目的与定位](#文档目的与定位)
2. [项目结构](#项目结构)
3. [核心类型与常量入口](#核心类型与常量入口)
4. [根组件 `App` 的整体职责](#根组件-app-的整体职责)
5. [导航结构与视图布局：横屏页眉、七项顶级入口与桌面最小宽度条件](#导航结构与视图布局横屏页眉七项顶级入口与桌面最小宽度条件)
6. [路由：`View` 条件渲染与函数式切换](#路由view-条件渲染与函数式切换)
7. [全局 UI State 组织方式](#全局-ui-state-组织方式)
8. [`useEffect` 初始化流程与 Tauri 事件监听](#useeffect-初始化流程与-tauri-事件监听)
9. [图标库 `lucide-react` 的使用约定](#图标库-lucide-react-的使用约定)
10. [与 `./api` 的契约关系](#与-api-的契约关系)
11. [后端调用、事件回调与 `setState` 刷新模式](#后端调用事件回调与setstate-刷新模式)
12. [按功能划分的子组件边界建议](#按功能划分的子组件边界建议)
13. [重构定位清单](#重构定位清单)
14. [常见问题与排查建议](#常见问题与排查建议)
15. [结论](#结论)

---

## 文档目的与定位

Aurora Launcher 的前端采用 Tauri 2 + React 19 架构，[main.tsx](file://src/main.tsx) 直接挂载一个单根组件 `App`；[App.tsx](file://src/App.tsx) 同时承担应用外壳、侧边栏导航、视图路由、全局设置、账户管理、实例管理、资源下载进度、联机状态、更新检查等多个业务域的职责。

当前该组件已膨胀到约 7764 行，远超“单一页面”合理规模，因此本文不仅记录现有结构，还给出可操作的拆分建议。

**章节来源**

- [src/main.tsx:1-10](file://src/main.tsx#L1-L10)
- [src/App.tsx:1-40](file://src/App.tsx#L1-L40)
- [src/styles.css:62-76](file://src/styles.css#L62-L76)
- [src/styles.css:3240-3469](file://src/styles.css#L3240-L3469)

---

## 项目结构

从前端打包视角看，真正进入构建链的文件只有少量几个：

```mermaid
graph TB
    A["index.html"] --> B["vite.config.ts"]
    B --> C["package.json"]
    C --> D["src/main.tsx"]
    D --> E["src/App.tsx"]
    E --> F["src/api.ts"]
    E --> G["@tauri-apps/api"]
    E --> H["lucide-react"]
    I["src/styles.css"] --> D
    J["dist 产物"] --> K["Tauri 窗口"]
    D --> K
```

这张图展示的是启动链，不是源码实现细节：Vite 将 `main.tsx` 作为入口，`main.tsx` 挂载 `<App />`，而 `App.tsx` 内部又通过 `./api.ts` 访问 Rust/Tauri 后端能力。

| 层次 | 角色 | 对应文件 |
| --- | --- | --- |
| HTML 容器 | 提供根 DOM 节点 | [index.html](file://index.html) |
| 运行时入口 | 创建 React 根并加载主组件 | [src/main.tsx](file://src/main.tsx) |
| 样式 | 主题、布局、动画、响应式断点 | [src/styles.css](file://src/styles.css) |
| 应用壳与业务根 | 路由、全局状态、后端通信 | [src/App.tsx](file://src/App.tsx) |
| TypeScript 类型与 API 包装 | 向后端导出类型、集中 `invoke()` 调用 | [src/api.ts](file://src/api.ts) |
| 依赖声明 | React、Tauri、Lucide、Vite、TypeScript | [package.json](file://package.json) |

其中 `package.json` 中明确声明了运行依赖 `react`、`react-dom`、`@tauri-apps/api` 和 `lucide-react`。`App.tsx` 是这些依赖的主要消费方。

**图表来源**

- [src/main.tsx:1-10](file://src/main.tsx#L1-L10)
- [src/App.tsx:1-40](file://src/App.tsx#L1-L40)
- [package.json:1-30](file://package.json#L1-L30)

**章节来源**

- [src/main.tsx:1-10](file://src/main.tsx#L1-L10)
- [package.json:1-30](file://package.json#L1-L30)

---

## 核心类型与常量入口

### `View` 类型

文件顶部定义了 7 个有效视图值：

- `home`
- `browse`
- `instances`
- `loaders`
- `settings`
- `changelog`
- `music`

它被用于三个位置：`useState<View>` 初始值、视图标题映射表键名、条件渲染判断式。这是整个前端“路由”的核心枚举。

### 其他模块级类型

与路由配合的类型还包括：

| 类型 | 用途 |
| --- | --- |
| `ResourceKind` | 浏览页资源分类：模组、整合包、数据包、资源包、光影包、世界 |
| `LoaderId` | 加载器唯一标识：原版、OptiFine、Forge、NeoForge、Fabric、Legacy Fabric、Cleanroom、LabyMod、LiteLoader |
| `Icon` | `typeof Boxes` 的形式，约束所有图标必须来自 `lucide-react` 同名导出 |
| `ManagerTab` | 实例管理器内部分页标签：设置、模组、光影包、资源包、存档、截图、原理图、服务器、配置 |

需要强调的是：当前路由只通过字符串值切换，没有使用 React Router 之类的第三方路由器。这种实现的优点是依赖少，缺点是新增视图时必须同步修改多处判断式。

**章节来源**

- [src/App.tsx:35-60](file://src/App.tsx#L35-L60)
- [src/App.tsx:240-260](file://src/App.tsx#L240-L260)

---

## 根组件 `App` 的整体职责

`App` 是当前应用的“总指挥”。即使未来拆分为多个文件，也应有一个更高层的状态协调层保留类似职责。它目前承担：

1. 持有全部全局可见的 UI 状态。
2. 在首次渲染时并行读取应用信息、实例列表、版本清单、设置、Java 检测。
3. 根据 `view` 值决定渲染哪一个页面组件。
4. 向子组件下传统一的数据与回调，例如 `onNotice`、`onOpenExternal`、`onRefresh`、`onCreate`。
5. 通过 `aside` 渲染侧边栏导航。
6. 渲染模态弹窗如“新建实例”。
7. 把后台事件转换为界面状态。

```mermaid
flowchart TD
    Start(["App 组件渲染"]) --> Sidebar["渲染侧边栏导航"]
    Sidebar --> Content{"根据 view 值选择内容"}
    Content -->|home| Home["Home 概览页"]
    Content -->|browse| Browse["资源发现与安装"]
    Content -->|instances| Instances["实例管理"]
    Content -->|loaders| Loaders["加载器安装向导"]
    Content -->|settings| Settings["设置面板"]
    Content -->|changelog| Changelog["更新内容"]
    Content -->|music| Music["音乐舱"]
    Content --> Create["showCreate 决定是否渲染新建实例弹窗"]
```

**图表来源**

- [src/App.tsx:580-700](file://src/App.tsx#L580-L700)
- [src/App.tsx:4679-5100](file://src/App.tsx#L4679-L5100)

**章节来源**

- [src/App.tsx:580-700](file://src/App.tsx#L580-L700)

---

## 导航结构与视图布局：横屏页眉、七项顶级入口与桌面最小宽度条件

### 为什么需要三套布局逻辑

Aurora Launcher 会在两种完全不同的环境下运行：

- **桌面版**：浏览器或 Tauri 窗口足够宽，左侧固定侧栏 + 右侧滚动的双栏布局最清晰。
- **Android APK（窄窗口）**：默认竖屏高度有限，横向可用像素也常被系统导航条占用；转为横屏后整屏只有三百多 CSS 像素高，如果仍让内容排在整个视口下方，要滚动两屏才能摸到“设置”。

因此 `styles.css` 中不存在“用一套 media query 解决所有问题”的方案，而是分层处理。

### 桌面版的最小宽度条件

根样式中 `html/body/#root` 统一 `height: 100%`，随后 `body` 设定 `min-width: 1080px` 与 `overflow: hidden`。这构成一个硬性的设计基准：桌面布局以 1080 CSS px 为准，低于这个宽度会出现水平滚动，说明这不是预期的桌面窗口大小。

### 窄屏（竖屏）纵向流式布局

`@media (max-width: 1079px)` 是“手机端/窄窗口”的入口：

| 规则 | 行为 |
| --- | --- |
| `body` | `min-width: 0`、`overflow: auto` |
| `.app-shell` | `flex-direction: column`、`height: auto` |
| `.sidebar` | `width: 100%`、`border-right: none`、`border-bottom` 分隔 |
| `.nav-mobile` | `display: grid` |
| `.nav-sub` | `display: none` |
| `.kind-tabs` | `display: flex` |
| `.main-content` | `height: auto`、`padding: 16px 14px 90px` |
| 所有网格类 | 恢复 `grid-template-columns: 1fr` |
| `.modal.wide.manager-modal` | `width: 100vw`，遮罩不右推 |

也就是说，窄屏下侧栏整条铺满、正文堆在它下面，资源分类和加载器分组被隐藏，改为由页面内的 chip 行承接。

### 横屏布局决策

在同一个 1079px 断点上叠加 `(orientation: landscape)`，得到 `@media (max-width: 1079px) and (orientation: landscape)`：

| 规则 | 行为 |
| --- | --- |
| `body` | `overflow: hidden`（禁止整个页面横向滚出屏幕） |
| `.app-shell` | 恢复 `flex-direction: row`、`height: 100vh/100dvh` |
| `.sidebar` | `flex: none; width: 196px`，四边按 `env(safe-area-inset-*)` 留安全区 |
| `.brand-copy small` | 字号回落到 9px |
| `.main-content` | 固定到 `100vh/100dvh` 并 `overflow-y: auto` |
| `.topbar h1` | 缩小字体，留出更多行数给正文 |
| `.side-section`、`.side-button` | 减小间距与按钮高度至 34px |
| 所有网格类 | 恢复 `repeat(2, minmax(0, 1fr))` |
| `.modal`、`.modal.wide` | 改为 `min(92vw, 720px)` 居中对齐，不再撑满全高 |

注意此处使用的是 `width: 196px` 而非媒体查询内定义的新变量——横屏侧栏宽度是写死的 196px。

### 七项顶级入口

在 JSX 中，侧栏顶部有一段注释明确指出：手机侧栏只保留七个顶级入口，参考 FCL 的 `left_menu`；桌面端的 6 个资源类目 + 9 个加载器在 360 CSS px 的横屏里要滚两屏才摸到“设置”，因此这些细分类交由页面内 chip 行承接，`nav-sub` 在桌面端显示，而在 `@media (max-width: 1079px)` 中被隐藏。

| 顶级入口 | `view` 值 | 图标 |
| --- | --- | --- |
| 总览 | `home` | `Sparkles` |
| 资源 | `browse` | `FolderOpen` |
| 安装包 | `loaders` | `Download` |

其余四个入口仍然位于 `.nav-sub` 下，分别是“游戏实例”（`instances`）、“音乐舱”（`music`）、“更新内容”（`changelog`）、“设置”（`settings`）。

侧栏底部还有一个 `.account-card`，点击会进入实例页，显示当前实例名称、Minecraft 版本与加载器缩写。

### 与 `main.tsx` 的组合关系

```mermaid
flowchart LR
    Root["index.html"] --> AppShell["div.app-shell<br/>Flex 容器"]
    AppShell --> SideBar["aside.sidebar"]
    AppShell --> Main["main.main-content"]
    Main --> Header["header.topbar<br/>eyebrow + titles[view]"]
    Main --> ViewRoute{"条件渲染"}
    ViewRoute -->|"home"| PageHome["Home"]
    ViewRoute -->|"browse"| PageBrowse["Browse"]
    ViewRoute -->|"instances"| PageInstances["Instances"]
    ViewRoute -->|"loaders"| PageLoaders["Loaders"]
    ViewRoute -->|"settings"| PageSettings["SettingsPage"]
    ViewRoute -->|"changelog"| PageChangelog["ChangelogPage"]
    ViewRoute -->|"music"| PageMusic["MusicDeck"]
```

**图表来源**

- [src/App.tsx:580-700](file://src/App.tsx#L580-L700)
- [src/App.tsx:4679-5100](file://src/App.tsx#L4679-L5100)

### 本段对旧文档的影响

旧文档提到 `nav-mobile`、`nav-sub` 等概念，但没有说明它们是“七项顶级入口 + 页面内 chip”的实现手段；也没有说明横屏是把侧栏收回左栏、正文走右侧独立滚动。本次更新补充了这两个机制与 1079px / landscape 断点的关系，并把 `1080px` 的作用范围限定为桌面版设计基准，而不是全局生效。

**章节来源**

- [src/App.tsx:480-580](file://src/App.tsx#L480-L580)
- [src/styles.css:62-76](file://src/styles.css#L62-L76)
- [src/styles.css:3240-3469](file://src/styles.css#L3240-L3469)

---

## 路由：`View` 条件渲染与函数式切换

### 现有实现

路由切换不依赖 URL，而是由 `view` 状态驱动。切换入口包括：

| 触发点 | 影响的状态 |
| --- | --- |
| 点击资源分类按钮 | `kind`、`view` |
| 点击加载器入口 | `loaderFocus`、`view` |
| 点击顶栏实例下拉中的实例 | `activeId` |
| 顶栏搜索或详情跳转 | `kind`、`view` |
| 新建成功 | `activeId`、`view` |

### 视图标题映射

`titles` 是一个以 `View` 为键的对象，返回当前页标题。它让顶部栏标题可以随 `view` 动态变化，而不必在每个页面单独渲染。

### 函数式切换的优点

路由本身简单，但切换逻辑集中在少数回调中：

- 通过 `setView("browse")` 进入资源页。
- 通过 `setView("instances")` 进入实例页。
- 通过 `setView("settings")` 进入设置页。

这些 setter 会被大量重复。如果未来要加入进入前校验，改动点会很分散。

```mermaid
flowchart LR
    A["用户点击某个导航按钮"] --> B{"是否需要额外上下文?"}
    B -->|仅切换页面| C["setView(目标)"]
    B -->|需要额外上下文| D["setKind(...)<br/>setLoaderFocus(...)<br/>setView(...)"]
    C --> E["React 重新渲染"]
    D --> E
    E --> F{"view === 目标?"}
    F -->|是| G["渲染对应 JSX 分支"]
    F -->|否| H["渲染空或不渲染"]
```

**图表来源**

- [src/App.tsx:530-620](file://src/App.tsx#L530-L620)
- [src/App.tsx:580-700](file://src/App.tsx#L580-L700)

**章节来源**

- [src/App.tsx:530-620](file://src/App.tsx#L530-L620)
- [src/App.tsx:580-700](file://src/App.tsx#L580-L700)

---

## 全局 UI State 组织方式

### 根层级状态

根组件中最核心的状态包括：

| 状态 | 类型 | 作用域 |
| --- | --- | --- |
| `view` | `View` | 主路由 |
| `kind` | `ResourceKind` | 浏览页分类 |
| `loaderFocus` | `LoaderId` | 加载器安装焦点 |
| `instances` | `Instance[]` | 实例数据 |
| `activeId` | `string` | 当前选中实例 ID |
| `manifest` | `VersionManifest \| null` | Mojang 版本清单 |
| `settings` | `AppSettings` | 全局设置 |
| `info` | `AppInfo \| null` | 后端应用信息与区域限制 |
| `sakura` | `string` | 随机背景图数据地址 |
| `javaCount` | `number` | Java 检测结果数量 |
| `notice` | `string` | 通用提示条文本 |
| `showCreate` | `boolean` | 新建实例弹窗是否显示 |

`activeInstance` 通过 `instances.find` 即时计算得出，不纳入 `useState`，属于派生值。

### `useRef` 的取舍

从已分析的代码看，这个文件中主要使用 `useState`、`useEffect`、`useMemo` 与 `useCallback`，而不是广泛使用 `useRef`。这带来两个特点：

1. **UI 状态可追踪**：任何影响界面的变量都会触发重新渲染。
2. **不适合存大量临时引用**：若后续引入大对象缓存、定时器句柄、未渲染 DOM 引用，应优先放入 `useRef`，避免无意触发重渲染。

### `useCallback` 的现状

当前文件中的回调大多是匿名函数或在 `return` 附近定义。由于它们位于组件顶层，默认会在每次渲染时重建，传给子组件后可能导致不必要的子组件重渲染。这是一个可优化点，但不是当前行为错误的原因。

### `useMemo` 的典型场景

模块级别的排序选项、类别标签、图标表等纯常量不需要放进 `useMemo`；只有在组件内对大型集合进行筛选、排序、拼接时才需要考虑。

```mermaid
stateDiagram-v2
    [*] --> 初次渲染
    初次渲染 --> 并行读取 : "Promise.all 拉取 info / instances / versions / settings / java"
    并行读取 --> 设置基本信息 : "setInfo / setInstances / setManifest / setSettings / setJavaCount"
    设置基本信息 --> 设置当前实例 : "根据 instances[0] 确定 activeId"
    设置基本信息 --> 可选加载背景 : "settings.sakura_enabled 为真"
    设置基本信息 --> 结束
    可选加载背景 --> 结束
```

**图表来源**

- [src/App.tsx:220-300](file://src/App.tsx#L220-L300)

**章节来源**

- [src/App.tsx:201-240](file://src/App.tsx#L201-L240)
- [src/App.tsx:220-300](file://src/App.tsx#L220-L300)

---

## `useEffect` 初始化流程与 Tauri 事件监听

### 首次初始化

`App` 组件内的第一个 `useEffect` 在挂载后执行一次，使用 `Promise.all` 并发获取以下后端能力：

1. 应用信息：`api.info()`。
2. 实例列表：`api.instances()`。
3. 版本清单：`api.versions()`，失败时回退为 `null`。
4. 本地设置：`api.settings()`。
5. Java 环境：`api.java()`，失败时回退为空数组。

之后分别 `setInfo`、`setInstances`、`setActiveId`、`setManifest`、`setSettings`、`setJavaCount`。若设置了樱花背景开关，还会再请求一次 `api.sakura()`。

初始化逻辑中使用了 `cancelled` 标记，使取消订阅与忽略过时结果成为可能，减少组件卸载后的无效 `setState`。

### 主题同步 `useEffect`

另一个 `useEffect` 会根据 `settings.ui_theme`：

- 计算实际主题；
- 写入 `document.documentElement.dataset.theme`；
- 同步 `<meta name="theme-color">` 的颜色值；
- 当主题为“跟随系统”时，监听 `matchMedia` 的深浅色变化；
- 在卸载时移除事件监听。

### Tauri 事件监听

前端通过 `@tauri-apps/api/event` 提供的 `listen` 订阅 Rust 侧事件。目前已识别的事件包括：

| 事件名 | 负载类型 | 触发阶段 |
| --- | --- | --- |
| `loader-progress` | `LoaderProgressPayload` | 加载器安装或自动安装进行中 |
| `mp-log` | `{ line: string }` | EasyTier 联机日志输出 |
| `update-progress` | `UpdateProgress` | 启动器自身更新下载进度 |
| `resource-progress` | `ResourceProgressPayload` | 模组/资源包批量更新进度 |

每个 `listen` 都返回异步解引用函数，在清理函数中被调用。

```mermaid
sequenceDiagram
    participant App as "App 组件"
    participant Backend as "Rust/Tauri 后端"
    participant View as "具体页面"
    participant EventBus as "Tauri 事件通道"

    App->>Backend: "首次并行调用 api.info / api.instances / api.settings"
    Backend-->>App: "JSON 数据结构"
    App->>App: "setState 更新 instances / settings / manifest"
    App->>View: "下传实例与 settings"
    View->>EventBus: "listen('loader-progress')"
    EventBus-->>View: "事件 payload"
    View->>View: "setState(progress)"
    View-->>View: "渲染下载进度条"
```

**图表来源**

- [src/App.tsx:220-300](file://src/App.tsx#L220-L300)
- [src/App.tsx:1500-1600](file://src/App.tsx#L1500-L1600)

**章节来源**

- [src/App.tsx:220-300](file://src/App.tsx#L220-L300)
- [src/App.tsx:1500-1600](file://src/App.tsx#L1500-L1600)

---

## 图标库 `lucide-react` 的使用约定

### 导入方式

`App.tsx` 一次性导入了数十个 Lucide 图标，包括 `ArrowUpCircle`、`Boxes`、`Download`、`Settings2`、`Moon`、`Sun`、`Trash2`、`EyeOff`、`Wrench`、`Music2`、`ScrollText`、`Gamepad2`、`Flame`、`FolderOpen`、`Database`、`Layers3`、`PackageOpen`、`Globe2`、`Sparkles`、`Search`、`Brush`、`Check`、`ChevronRight`、`Clock`、`ExternalLink`、`Eye`、`Feather`、`FileText`、`Heart`、`History`、`Image`、`LoaderCircle`、`MapIcon`、`Monitor`、`Play`、`Plus`、`RefreshCw`、`RotateCcw`、`ServerIcon`、`Share2`、`ShieldCheck`、`X` 等。这意味着所有图标都来自 `lucide-react` 的同名命名导出。

### `Icon` 类型约束

文件定义了一个类型别名：

```text
type Icon = typeof Boxes;
```

然后将其作为泛型/联合类型的组成部分，例如 `resourceKinds`、`loaderEntries`、`managerTabs` 中都要求元素具备 `icon: Icon`。这样做的目的是确保：

- 图标数据表不会混入字符串或其他类型；
- 渲染时可以直接写成 `<item.icon size={...} />`；
- 后续更换图标只需替换数组元素。

### 三种数据表

| 常量名 | 类型 | 含义 |
| --- | --- | --- |
| `resourceKinds` | `{ id, label, icon }[]` | 资源浏览分类 |
| `loaderEntries` | `{ id, label, icon, short }[]` | 左侧面板加载器入口 |
| `loaderOptions` | `{ id, label }[]` | 筛选下拉选项 |

`loaderEntries` 是加载器安装入口的数据源，`id` 同时决定 `loaderFocus` 状态与右侧加载器详情页。

### 辅助转换函数

文件内还包含若干与 `lucide-react` 无直接关系但同属常量表的辅助函数：

- `loaderLabel(loader)`：根据加载器 ID 查找中文名称。
- `modrinthLoaderFor(loader)`：把前端加载器映射到 Modrinth 识别值。
- `cfLoaderFor(loader)`：把前端加载器映射到 CurseForge 编号。
- `formatNumber`、`formatDate`、`formatBytes`、`formatSize`、`formatUnix`：统一数字/日期/体积格式化。

这些函数虽不在外部导出，却支撑了浏览、实例、设置、管理器等多处展示逻辑。

**章节来源**

- [src/App.tsx:1-140](file://src/App.tsx#L1-L140)
- [src/App.tsx:240-320](file://src/App.tsx#L240-L320)

---

## 与 `./api` 的契约关系

### 类型集中导出

`api.ts` 导出大量 TypeScript 类型，`App.tsx` 通过批量 `import` 获得，包括：

| 类别 | 代表类型 | 语义 |
| --- | --- | --- |
| 实例模型 | `Instance` | 实例 ID、名称、Minecraft 版本、加载器、目录、内存、创建时间等 |
| 版本信息 | `VersionManifest`、`LoaderCatalog` | Mojang 版本清单与加载器目录 |
| 资源发现 | `DiscoverItem`、`ContentItem`、`SearchResult` | 资源搜索结果及实例内内容条目 |
| 设置模型 | `AppSettings` | 代理、镜像站、数据目录、窗口尺寸、JVM 参数、UI 主题等 |
| 登录模型 | `AccountView`、`DeviceCode`、`PollResult`、`YggdrasilProfile`、`YggdrasilLogin`、`LittleSkinOauthDevice` | 微软与 LittleSkin 认证流 |
| 更新模型 | `UpdateCheck`、`UpdateAsset`、`UpdateProgress`、`UpdateDownload` | 启动器更新检查与下载 |
| 联机模型 | `MpStatus` | EasyTier 房间、虚拟 IP、连接数 |
| 元数据 | `CurseForgeFile`、`ResourceVersion`、`ResourceFile`、`DependencyInfo` | CurseForge 与 Modrinth 文件信息 |
| 媒体模型 | `MusicTrack`、`LyricsResult`、`PlaylistTrack`、`RemotePlaylist`、`SavedPlaylist` | 音乐舱所需模型 |
| Android | `AndroidRuntimeStatus`、`AndroidBootReport`、`AndroidBootError`、`AndroidRuntimeSelftest` | Android 运行时自检 |
| 兼容性报告 | `CompatOutcome`、`CompatReport`、`CompatMod`、`ConfigAdjust`、`ModUpdateEntry`、`ModUpdateReport` | 兼容性与模组更新摘要 |
| 运行时 | `RuntimeOverview`、`RuntimeProgressEvent`、`WorldSnapshot` | 运行环境与存档快照 |

类型与实现分离的做法降低了 `App.tsx` 直接依赖 `invoke()` 的细节暴露面。

### API 层的统一入口

`api.ts` 最底层使用 `@tauri-apps/api/core` 提供的 `invoke`，把所有命令调用集中在类型化封装中。`App.tsx` 并不直接写 `invoke('cmd_name', params)` 字符串，而是调用 `api.xxx(...)`。这是一种隐式的 RPC 接口契约：方法名和参数结构必须与 Rust 侧 `src-tauri` 注册的命令一致。

```mermaid
graph LR
    A["App.tsx<br/>业务逻辑"] --> B["./api.ts<br/>类型 + invoke 封装"]
    B --> C["@tauri-apps/api/core.invoke"]
    C --> D["src-tauri<br/>Rust 命令处理器"]
    B --> E["@tauri-apps/api/event.listen"]
    E --> D
```

**图表来源**

- [src/App.tsx:41-98](file://src/App.tsx#L41-L98)
- [src/api.ts:1-10](file://src/api.ts#L1-L10)

**章节来源**

- [src/App.tsx:41-98](file://src/App.tsx#L41-L98)
- [src/api.ts:1-200](file://src/api.ts#L1-L200)

---

## 后端调用、事件回调与 `setState` 刷新模式

下面列出业务中典型的“发起请求 → 接收返回值/事件 → 刷新状态”的模式，并指出代码位置。

### 模式一：创建实例后刷新实例列表

`showCreate` 控制“新建实例”弹窗。弹窗关闭回调会：

1. 等待 `refreshInstances()`；
2. 把新实例设为活跃；
3. 关闭弹窗；
4. 切换到实例页；
5. 显示成功提示。

`refreshInstances()` 调用 `api.instances()`，并用 `setInstances(list)` 覆盖旧列表，然后通过回调形式更新 `setActiveId`，保证在新列表中仍能找到当前选中的实例；找不到就回到第一个实例。

**推荐重构写法思路**

- 将“刷新并恢复 activeId”的逻辑固定在一个 `refreshInstances` 中，不要散落在弹窗关闭、侧边栏菜单和其他手动刷新入口里。
- 如需增加“删除后刷新”，也应统一调用同一刷新函数，而不是各自拉一遍 API。

**章节来源**

- [src/App.tsx:220-260](file://src/App.tsx#L220-L260)

### 模式二：保存设置并同步局部表单

`saveSettings(next)` 会：

1. 调用 `api.saveSettings(next)`；
2. 用传入的完整对象替换全局 `settings`；
3. 若启用了随机背景，再次请求 `api.sakura()`；
4. 异常情况下写入 `notice`。

`SettingsPage` 则把表单字段复制到内部临时 state，最终通过 `onSave` 向上提交。`onSave` 由 `App` 的 `saveSettings` 提供，形成“编辑态 → 根状态”的双向一致性。

需要注意 `SettingsPage` 中还用一个独立的 `useEffect`，把 `settings` 拷贝到各编辑字段 state。这意味着“根设置对象改变时，表单重新同步”是有保障的，但也可能造成重复渲染。

**章节来源**

- [src/App.tsx:260-320](file://src/App.tsx#L260-L320)
- [src/App.tsx:3601-3680](file://src/App.tsx#L3601-L3680)

### 模式三：加载器进度事件

`useLoaderProgress(active)` 是一个自定义 Hook。当 `active` 为真时，它会：

1. 订阅 `loader-progress` 事件；
2. 把事件负载存入本地 `progress`；
3. 卸载时解引用监听器并把进度重置为 `null`。

该 Hook 被 `InstanceManager` 中“自动安装加载器”以及“启动过程”的忙状态共同消费。

**章节来源**

- [src/App.tsx:1500-1600](file://src/App.tsx#L1500-L1600)
- [src/App.tsx:1700-1780](file://src/App.tsx#L1700-L1780)

### 模式四：EasyTier 联机日志

`MultiplayerCard` 在 `useEffect` 中：

1. 调用 `api.mpStatus()` 获取当前联网状态；
2. 订阅 `mp-log` 事件，追加最近最多 80 行；
3. 卸载时解引用。

业务动作 `host`、`join`、`stop` 统一通过 `act` 函数执行：先置忙状态，等待 API，再把结果写入 `status`，成功后可附加提示消息，最后在 `finally` 中清空忙状态。

**章节来源**

- [src/App.tsx:1600-1700](file://src/App.tsx#L1600-L1700)

### 模式五：启动器在线更新检查与下载

更新流程有三个关键阶段：

| 阶段 | 前端行为 | 后端交互 |
| --- | --- | --- |
| 检查 | `checkForUpdate` 调用 `api.checkForUpdate()` | 比较 `current` 与 `latest` |
| 下载 | `downloadUpdateAsset(asset)` 调用 `api.downloadUpdate(asset)` | 生成 `UpdateProgress` |
| 应用 | 若是安装程序，调用 `applyUpdate(path)`；否则打开更新文件夹 | 启动器就地更新 |

期间订阅 `update-progress` 事件，把下载的 `filename`、`downloaded`、`total` 填入进度状态。

**章节来源**

- [src/App.tsx:3601-3680](file://src/App.tsx#L3601-L3680)

### 模式六：微软设备码登录轮询

微软登录不是“一次请求完成”，而是：

1. `startMsLogin()` 调用 `api.msStartLogin()`；
2. 打开浏览器到 `verification_uri`；
3. 复制 `user_code`；
4. 启动基于 `deviceCode.interval` 的定时轮询；
5. 收到 `success` 后清除设备码并调用 `loadAccounts()`；
6. 收到 `slow_down` 时继续延长间隔；
7. 超过 `expires_in` 时提示过期。

`deviceCode` 作为 `useEffect` 的依赖，每当设备码产生时重置计时器。这是事件+定时轮询组合使用的典型范例。

**章节来源**

- [src/App.tsx:4200-4441](file://src/App.tsx#L4200-L4441)

### 模式七：实例启动、停止与日志

`Instances.launch(instance)` 的流程是：

1. 先把 `busy` 设为实例 ID；
2. 调用 `api.launchStatus(instance.id)`；
3. 如果已经在运行或准备中，调用 `api.killInstance(instance.id)` 并提示“已发送停止指令”；
4. 否则打开日志面板并调用 `api.launchInstance(instance.id)`；
5. 捕获异常写入 `onNotice`；
6. `finally` 清空忙状态。

删除实例时使用 `window.confirm` 二次确认，成功后调用 `api.deleteInstance` 再刷新列表。

**章节来源**

- [src/App.tsx:1821-2050](file://src/App.tsx#L1821-L2050)

### 模式八：实例管理器中上传/启用/禁用文件

`ContentPanel` 负责模组、光影、资源包、原理图的统一管理：

| 操作 | 关键调用 | 刷新方式 |
| --- | --- | --- |
| 加载内容 | `api.contentList(instanceId, kind)` | `reload()` |
| 解析模组元数据 | `api.modMetadata(instanceId)` | 独立 Promise 失败不影响列表 |
| 删除 | `api.contentDelete(instanceId, kind, item.name)` | `reload()` |
| 启用/禁用 | `api.modToggle(instanceId, item.name, enabled)` | `reload()` |
| 上传单个文件 | `api.contentUpload(instanceId, kind, source)` | `reload()` |
| 拖拽批量上传 | 逐个调用 `contentUpload` | 汇总提示 |

其中 `withBusy(setBusy, key, ...)` 是一种复用封装：在操作前后设置忙键，避免同一时间内同一资源出现竞争 UI。

**章节来源**

- [src/App.tsx:2200-2400](file://src/App.tsx#L2200-L2400)
- [src/App.tsx:2400-2600](file://src/App.tsx#L2400-L2600)

### 模式九：账户切换

设置页账户列表中的“切换”按钮：

1. 调用 `api.setActiveAccount(account.id)`；
2. 完成后调用 `loadAccounts()`；
3. 异常时显示 `onNotice`。

这体现了一条通用规则：**凡是后端持久化的用户状态变更，都要主动刷新本地账户列表**。

**章节来源**

- [src/App.tsx:4100-4250](file://src/App.tsx#L4100-4250)

### 模式十：原版“下载到实例”流程

原版（vanilla）路径不参与 `api.loaderVersions(focus, effectiveVersion)` 的版本号列表拉取，因为 `useEffect` 里存在 `if (focus === "vanilla") return;` 短路分支。它走的是另一套交互：

1. “Minecraft 版本”下拉取自 `effectiveVersion`（优先级 `gameVersion > active?.minecraft_version > manifest.latest_release > "1.21.1"`）；
2. “下载到实例”下拉显示所有实例，并通过 `targetId` 指向目标 `Instance`；
3. 点击“下载原版到实例”调用 `installVersion(effectiveVersion)`，其内部再调用 `api.installLoader(target.id, focus, version)`；
4. 成功时通过 `onRefresh()` 刷新实例列表，并提示 `原版 {version_id} 已装到实例（版本 JSON + 本体 + 库）`；
5. 若此时 `installing !== null`，通过 `useLoaderProgress(installing !== null)` 取得 `LoaderProgressPayload` 并交给 `LoaderProgressLine` 渲染进度条。

这与非原版分支的差异在于：非原版有“官方页面”按钮、“下载安装器”与“安装到实例”两条独立操作，而原版只有一个“下载原版到实例”主操作；两者共用 `loader-version-row` + `loader-version-actions` 这一行结构。

**章节来源**

- [src/App.tsx:4679-5100](file://src/App.tsx#L4679-L5100)
- [src/App.tsx:1500-1600](file://src/App.tsx#L1500-L1600)

---

## 按功能划分的子组件边界建议

虽然 `App.tsx` 现在只有一个巨大文件，但从代码内部其实已经形成很多天然边界。以下是建议拆分的组件及其依据。

| 建议组件 | 现文件中的归属 | 拆出理由 | 关键方法与状态 |
| --- | --- | --- | --- |
| `Sidebar` | `App` 的 `aside` 区域 | 导航数据集中，不应随页面一起重渲染 | `resourceKinds`、`loaderEntries`、`SideSection`、`SideButton` |
| `Topbar` | `App` 的 `header` | 实例选择、主题切换、创建按钮 | `activeId`、`toggleTheme`、`openExternal` |
| `HomePage` | `Home` 函数 | 已是独立组件，可进一步拆分统计卡片 | `manifest`、`instances`、`onBrowse` |
| `BrowsePage` | `Browse` 函数 | 资源发现与安装流程较长 | `discoverItems`、`install`、依赖勾选 |
| `InstancesPage` | `Instances` 函数 | 实例网格 + 多机 | `launch`、`remove`、`open` |
| `InstanceManagerModal` | `InstanceManager` | 占篇幅极大的对话框 | `tab`、`summary`、`java`、`memory`、`loaderVersion` |
| `ContentPanel` | `ContentPanel` | 四类文件统一增删改 | `items`、`metas`、`selected`、`handleDrop` |
| `SavesPanel` | `SavesPanel` | 存档专用管理 | 当前在 `App.tsx` 内定义 |
| `ScreenshotsPanel` | `ScreenshotsPanel` | 截图墙 | 当前在 `App.tsx` 内定义 |
| `ServersPanel` | `ServersPanel` | 服务器列表与 `servers.dat` | 当前在 `App.tsx` 内定义 |
| `ConfigPanel` | `ConfigPanel` | 配置文件编辑 | 当前在 `App.tsx` 内定义 |
| `LoadersPage` | `Loaders` 函数 | 加载器安装引导 | `installerLog`、`fetcherProgress` |
| `SettingsPage` | `SettingsPage` | 已有大量内部编辑 state | `proxy`、`downloadSource`、`windowWidth`、`msClientId`、`lsUsername` 等 |
| `ChangeLogFile` | `ChangelogPage` | 更新内容分页 | `pages`、`currentPage` |
| `MusicDeck` | `MusicDeck` | 播放器、频谱、歌词、歌单 | `tracks`、`playing`、`lyrics` |
| `CreateInstanceModal` | `CreateInstance` | 创建表单 | `name`、`versionId`、`loaderId` |
| `LogPanel` | `LogPanel` | 实例启动日志 | 滚动区与终端输出 |
| `MultiplayerCard` | `MultiplayerCard` | 当前已经是独立函数 | `status`、`code`、`log` |
| `LoaderProgressLine` | `LoaderProgressLine` | 当前已经是独立函数 | `progress` |
| `useLoaderProgress` | `useLoaderProgress` | 当前是独立 Hook | 应保留为自定义 Hook |
| `RuntimeGuide` | `RuntimeGuide` | 当前在 `App.tsx` 内定义 | GL 探测、进程内 JVM 自检 |

### 分层拆分顺序建议

建议不要一次性迁移 7713 行代码，而是按“先稳定、后解耦”的顺序：

1. 第一批：`Sidebar`、`Topbar`、`MultiplayerCard`、`LoaderProgressLine`、`useLoaderProgress`。它们相对自洽且当前已接近独立组件形态。
2. 第二批：`Home`、`Instances`、`CreateInstance`、`LogPanel`。这些组件已接收较多 props，适合抽取。
3. 第三批：`SettingsPage`。它是当前文件中局部 state 最密集的部分，应拆分出 `NetworkSection`、`DownloadSection`、`LaunchSection`、`AccountSection`、`AppearanceSection` 等区块组件。
4. 第四批：`InstanceManager` 与其下的 `ContentPanel`、`SavesPanel`、`ScreenshotsPanel`、`ServersPanel`、`ConfigPanel`。这部分存在大量文件增删、拖拽与元数据解析逻辑。
5. 第五批：`Browse`、`Loaders`、`ChangelogPage`、`MusicDeck`。这些页面既有长列表，又有复杂交互，应在其它部分拆分后再处理。

**章节来源**

- [src/App.tsx:700-1400](file://src/App.tsx#L700-L1400)
- [src/App.tsx:1821-2050](file://src/App.tsx#L1821-L2050)
- [src/App.tsx:2050-2600](file://src/App.tsx#L2050-L2600)
- [src/App.tsx:3601-4441](file://src/App.tsx#L3601-L4441)
- [src/App.tsx:4679-5100](file://src/App.tsx#L4679-L5100)

---

## 重构定位清单

如果你准备动手拆分，可以把这个清单作为查找索引。

| 关注点 | 关键名称 | 所在范围 | 重构注意事项 |
| --- | --- | --- | --- |
| 路由枚举 | `View` | 文件顶部 | 新增视图需同步 `title`、渲染分支、导航按钮 |
| 资源分类 | `resourceKinds` | 文件顶部 | 与 `kindLabels` 保持 `id` 一致 |
| 加载器入口 | `loaderEntries` | 文件顶部 | `id` 应与 Rust 侧加载器规范对齐 |
| 加载器筛选 | `loaderOptions` | 文件顶部 | 与 `cfLoaderFor`、`modrinthLoaderFor` 映射对照 |
| 图标类型 | `Icon` | 文件顶部 | 新增图标必须来自 `lucide-react` |
| 根路由状态 | `view`、`kind`、`loaderFocus` | `App` | 建议拆出 `useAppRouting` |
| 全局实例 | `instances`、`activeId`、`activeInstance` | `App` | 建议由 `useInstances` 管理 |
| 全局设置 | `settings`、`saveSettings` | `App`、`SettingsPage` | 编辑态与持久态应分离 |
| 初始化 | 第一个 `useEffect` | `App` | 合并失败重试或降级分支会更清晰 |
| 主题 | `resolveTheme`、主题 `useEffect`、`toggleTheme` | `App` | 建议单独 `useTheme` Hook |
| 通知 | `notice`、`onNotice` | 全文件 | 建议升级为通知队列 |
| 刷新方法 | `refreshInstances`、`refreshInfo` | `App` | 应对外暴露并复用 |
| 侧边栏导航 | `SideSection`、`SideButton` | `App` | 可导出为 UI 组件 |
| 首页 | `Home` | `App` | 已完成初步组件化 |
| 浏览安装 | `Browse`、`InstallDrawer` | `App` | 依赖勾选与文件列表较复杂 |
| 加载器进度 | `useLoaderProgress`、`LoaderProgressLine` | `App` | 适合提升到 `src/hooks` |
| 多机 | `MultiplayerCard` | `App` | 事件监听 + 日志面板 |
| 实例管理 | `Instances` | `App` | 启动/停止/删除逻辑应保护 |
| 实例弹窗 | `InstanceManager` | `App` | Tab + 内容面板 |
| 内容面板 | `ContentPanel` | `App` | 拖拽上传、选中集、启用开关 |
| 设置页 | `SettingsPage` | `App` | 当前最大拆分目标 |
| 账号登录 | `loginLittleskin`、`finishLittleskin`、`startMsLogin`、`pollMsLogin` | `App` | 应抽出认证工作流 |
| 更新检查 | `runUpdateCheck`、`downloadUpdateAsset` | `App` | 事件与下载状态耦合 |
| 实用工具 | `formatBytes`、`formatDate`、`sortOptions`、`formatNumber` | `App` | 建议移到 `src/utils` |
| 布局断点 | `min-width: 1080px`、`@media (max-width: 1079px)`、`landscape` | `src/styles.css` | 不要在此组件内新增窗口尺寸判断 |
| 原版加载器入口 | `loaders` 分支中的 `effectiveVersion` / `targetId` / `installVersion` | `Loaders` 函数 | 与 Forge/Fabric 等分支共用 `loader-panel` 结构 |

**章节来源**

- [src/App.tsx:1-100](file://src/App.tsx#L1-L100)
- [src/App.tsx:201-701](file://src/App.tsx#L201-L701)
- [src/App.tsx:1500-1780](file://src/App.tsx#L1500-L1780)
- [src/App.tsx:3601-4441](file://src/App.tsx#L3601-L4441)
- [src/App.tsx:4679-5100](file://src/App.tsx#L4679-L5100)
- [src/styles.css:62-76](file://src/styles.css#L62-L76)

---

## 常见问题与排查建议

### 为什么切换视图后侧边栏高亮不正确

侧边栏通过 `view` 与各按钮的 `active` 判断比较。如果新增了视图但没有更新所有判断处，会出现“点了没反应”或“高亮停留在旧页”的问题。排查时请同时检查：

- 点击按钮调用的 `setView`；
- 页面内部的返回导航；
- `titles` 映射是否包含新键；
- 条件渲染分支是否新增。

### 为什么手机上“设置”很难找到

因为 `@media (max-width: 1079px)` 下 `nav-sub` 被设置为 `display: none`，原侧栏的全部分类只在桌面端显示。如果希望某项始终出现在七项顶级入口中，需要同时修改 JSX 中的 `nav-mobile` 片段与视觉层级，而不能只加一个新的 `SideButton`。反之，如果把常用入口移进 `nav-sub`，就会在手机横屏消失。

### 为什么横屏后侧栏变窄、标题变小

这是 `@media (max-width: 1079px) and (orientation: landscape)` 的行为：侧栏固定 196px，`.topbar h1` 字号降至 21px，`.brand-copy small` 降至 9px，`.side-button` 高度降至 34px。这些值是为了在只有三百多 CSS 像素高的横屏中挤出更多内容。若某次横屏适配调整破坏了 `safe-area-inset-*` 安全区，品牌文字或按钮可能被刘海与底部导航条遮挡。

### 为什么登录后实例或账户没有更新

大多数后端用户态变更都应显式刷新。若某个操作只改了本地 `notice` 而没有调用 `loadAccounts()` 或 `refreshInstances()`，就会看到陈旧数据。建议以“是否改变持久化用户状态”为标准，决定是否调用刷新。

### 为什么下载进度偶发不更新

`loader-progress`、`update-progress`、`mp-log`、`resource-progress` 都由 `listen` 分发。如果监听是在组件内创建而未在卸载时解引用，可能出现卸载后仍然 setState 的风险。当前实现多数已在清理函数中调用返回的监听器，调试时应确认该 `unlisten()` 路径被执行。

### 为什么设置更改没有立即反映

`SettingsPage` 使用双向同步：`useEffect` 把 `settings` 同步到表单临时 state，`onSave` 再推送到 `App` 的全局 `settings`。如果某处只改了局部 state 而没有走 `onSave`，就不会写到 `api.saveSettings`。修复方向是把所有可提交字段统一到对应 `saveXxx` 中。

### 为什么主题切换后颜色不符合预期

主题是先在 `resolveTheme` 内计算，再写入 `data-theme`，最后同步 `meta theme-color`。如果 CSS 变量未正确挂在 `:root` 或 `[data-theme="light"]`，主题切换看起来无效果。建议先确认 HTML 根节点属性，再排查样式。

### 为什么某些请求失败只显示一条提示

`App` 使用 `notice` 作为通用错误提示。当多个异步调用并发失败时，可能互相覆盖。未来建议改为消息队列，并按来源区分提示。

### 为什么窄屏下 modal 被右边缘截掉

`@media (max-width: 1079px)` 中针对 `.modal.wide.manager-modal` 专门写了 `width: 100vw`。旧版文档曾误以为 selector 特异性导致 100vw 不生效；当前代码已通过 `.modal.wide.manager-modal` 三重 class 选择器修正，并把 `body.overflow-x` 设为 hidden，使遮罩不再横向推动面板。

### 为什么原版“下载”按钮没有下载版本号列表

原版分支不会调用 `api.loaderVersions(focus, effectiveVersion)`，因为 `Loaders` 中对应的 `useEffect` 在 `focus === "vanilla"` 时提前返回。原版用的是从 `manifest.versions` 筛选出的 release 列表（最新 120 个）来填充“Minecraft 版本”下拉框；真正执行的是 `api.installLoader(target.id, "vanilla", effectiveVersion)`。

### 安装原版时的提示文案是否与目标一致

`installVersion` 中的提示通过三元判断 `focus === "vanilla"` 分流：原版返回 `原版 {version_id} 已装到实例（版本 JSON + 本体 + 库）`，其他加载器返回 `加载器安装完成：{version_id}`。这两条文案都经过 `onNotice` 上报，因此排查时应同时检查 `loaders` 分支与 `notice` 显示。

**章节来源**

- [src/App.tsx:220-320](file://src/App.tsx#L220-L320)
- [src/App.tsx:1500-1600](file://src/App.tsx#L1500-L1600)
- [src/App.tsx:3601-3700](file://src/App.tsx#L3601-L3700)
- [src/App.tsx:4679-5100](file://src/App.tsx#L4679-L5100)
- [src/styles.css:3240-3469](file://src/styles.css#L3240-L3469)

---

## 结论

`src/App.tsx` 是 Aurora Launcher 当前唯一的 React 入口组件，但它已经承载了远大于“页面组件”的业务责任。它可以被理解为五个协作层：

1. **入口层**：`main.tsx` → `App`。
2. **路由层**：`view` 条件渲染、`title` 映射与侧边栏导航。
3. **全局状态层**：`instances`、`settings`、`info`、`manifest`、`notice`、`showCreate`。
4. **后端通信层**：`api.ts` 的 `invoke()` 调用、`listen()` 订阅、`setState` 刷新。
5. **页面与弹窗层**：`Home`、`Browse`、`Instances`、`Loaders`、`SettingsPage`、`ChangelogPage`、`MusicDeck`、`InstanceManager`、`CreateInstance` 等。

响应式布局不在 App 中实现，而是在 `styles.css` 中以三层组合：

- 桌面基准：`body { min-width: 1080px }`。
- 竖屏/窄窗口：`@media (max-width: 1079px)`，侧栏全宽纵向排列，隐藏 `nav-sub`，由页面内 chip 承接资源分类。
- 横屏：`@media (max-width: 1079px) and (orientation: landscape)`，侧栏收回 196px 左栏，正文右侧独立滚动，modal 回归居中对话框。

推荐的后续演进顺序是：

- 先把图标常量、工具函数、`useLoaderProgress`、`MultiplayerCard`、`LoaderProgressLine` 等相对独立的单元移出。
- 再把设置页、实例管理、文件内容面板、浏览页、音乐舱依次拆成文件或目录。
- 最后考虑把根级 `view`、`instances`、`settings` 抽离为 Context、Zustand store 或轻量状态模块，使 `App` 回归为“应用装配器”，而不是“应用大脑”。

在完成上述步骤之前，最稳妥的维护策略是：

- 修改导航时，同时检查 `View` 类型、`title` 映射、条件渲染分支与 `.nav-mobile` / `.nav-sub` 两组 class 是否都需要调整；
- 修改布局时，不要在组件内新增窗口尺寸判断，统一放到 `src/styles.css` 的媒体查询里；
- 所有持久化变更后，确认有对应的 `refreshInstances` / `loadAccounts` 等刷新调用；
- 新增加载器分支时，确认 `loaderEntries`、`titles`、`view ===` 分支与 `Loaders` 内原版/非原版两处 JSX 均已被覆盖；
- 涉及 Android 原生能力的分支（`isAndroid && <RuntimeGuide>`、`handoff`、`androidGlProbe`、`androidRuntimeInstall`）要在真机上复测，不能只看桌面日志。

**章节来源**

- [src/main.tsx:1-10](file://src/main.tsx#L1-L10)
- [src/App.tsx:201-701](file://src/App.tsx#L201-L701)
- [src/App.tsx:1776-1969](file://src/App.tsx#L1776-L1969)
- [src/App.tsx:3601-4441](file://src/App.tsx#L3601-L4441)
- [src/App.tsx:4679-5100](file://src/App.tsx#L4679-L5100)
- [src/styles.css:62-76](file://src/styles.css#L62-L76)
- [src/styles.css:3240-3469](file://src/styles.css#L3240-L3469)
- [package.json:1-30](file://package.json#L1-L30)
- [README.md:1-60](file://README.md#L1-L60)