# 路由与视图切换（View 状态机）

<cite>
**本文引用的文件**
- [App.tsx](file://src/App.tsx)
- [api.ts](file://src/api.ts)
- [package.json](file://package.json)
- [README.md](file://README.md)
</cite>

## 目录

1. [引言：为什么用 View 实现单页应用导航](#引言为什么用-view-实现单页应用导航)
2. [项目结构与路由边界](#项目结构与路由边界)
3. [View 类型与标题映射](#view-类型与标题映射)
4. [侧边栏导航与高亮机制](#侧边栏导航与高亮机制)
5. [条件渲染式单文件路由表](#条件渲染式单文件路由表)
6. [各视图组件与其 props 契约](#各视图组件与其-props-契约)
7. [常量配置表：资源分类、加载器入口、筛选与排序](#常量配置表资源分类加载器入口筛选与排序)
8. [浏览器内跳转、区域锁横幅与全局通知](#浏览器内跳转区域锁横幅与全局通知)
9. [完整调用链路示例：点击「浏览资源」到 Discover 请求](#完整调用链路示例点击浏览资源到-discover-请求)
10. [依赖分析](#依赖分析)
11. [性能与重复渲染风险](#性能与重复渲染风险)
12. [常见问题排查](#常见问题排查)
13. [与兄弟文档的关系](#与兄弟文档的关系)
14. [结论](#结论)

## 引言：为什么用 View 实现单页应用导航

`Aurora Launcher` 是一个基于 React + Tauri 的桌面启动器。其前端采用“**一个页面、一组状态、按当前 `view` 选择显示哪个子视图**”的单文件应用模式，而不是传统网站那种多 URL + 浏览器历史记录驱动的多页面模型。

在这种模式下：

- 不存在 `/browse?id=mod` 之类的 URL 片段；
- 所有“页面”都由 `App` 组件内的 `useState<View>` 驱动；
- 侧边栏按钮只是修改这个单一字符串值，React 根据它重新计算 JSX 输出；
- 顶部 `<h1>` 标题通过同一份 `titles` 映射从 `view` 推导出来。

这样做的好处是：数据可以在所有视图之间自然共享（实例列表、设置、主题、下载进度），副作用由每个视图内部的 `useEffect` 按需发起，避免跨组件传递大量数据。代价是：路由状态不会自动出现在 URL 中，也不会因刷新页面而保留，因此需要在设计时明确哪些状态必须放在持久存储或父级状态里。

本章将围绕这一核心状态机展开说明。

## 项目结构与路由边界

从构建入口角度看，前端只有三个关键文件参与这次分析：

| 文件 | 角色 |
| --- | --- |
| [App.tsx](file://src/App.tsx) | 应用根组件：声明 `view` 状态、顶部导航、条件渲染表、全部页面组件定义与导出 |
| [api.ts](file://src/api.ts) | 封装 `@/tauri-apps/api`，对外暴露 `api.openExternal`、`api.discover`、`api.info` 等函数 |
| [package.json](file://package.json) | 声明 `react`、`react-dom`、`@tauri-apps/api`、`lucide-react` 等运行依赖及脚本命令 |

`App` 组件内部集中定义了大量页面级子组件，包括 `Home`、`Browse`、`Instances`、`Loaders`、`SettingsPage`、`ChangelogPage`、`MusicDeck`，以及辅助组件如 `InstanceManager`、`FilePanel`、`MultiplayerCard`、`LogPanel`、`LoaderProgressLine`、`UseLoaderProgress` 等。这些组件不是独立文件，而是同一个模块内的局部函数，因此它们天然共享 `App` 的闭包上下文（例如 `setNotice`、`openExternal`、`instances`）。

```mermaid
graph TB
    A["App 根组件<br/>useState view / kind / loaderFocus"] --> B["侧边栏<br/>resourceKinds + loaderEntries"]
    A --> C["顶部工具栏<br/>titles[view] + 实例下拉 + 主题"]
    A --> D["条件渲染表<br/>view === 'home' 等"]
    D --> E["Home"]
    D --> F["Browse"]
    D --> G["Instances"]
    D --> H["Loaders"]
    D --> I["SettingsPage"]
    D --> J["ChangelogPage"]
    D --> K["MusicDeck"]
    A --> L["CreateInstance 模态框"]
    F --> M["FilePanel"]
    E -. onBrowse .-> B
    B -. setKind + setView .-> A
```

**图示来源**
- [App.tsx:82](file://src/App.tsx#L82)
- [App.tsx:224](file://src/App.tsx#L224)
- [App.tsx:500](file://src/App.tsx#L500)
- [App.tsx:803](file://src/App.tsx#L803)

## View 类型与标题映射

`App.tsx` 开头定义了类型约束与一组常量，这是整个导航系统的“字典层”。

**`type View = "home" | "browse" | "instances" | "loaders" | "settings" | "changelog" | "music"`**

它把可能的页面名称收窄为 7 个取值，任何一个赋值给 `view` 的值都只能来自这个联合类型。TypeScript 会在你误写字符串时给出编译错误，这是第一道类型安全护栏。

对应的 `titles` 对象以同样的键名做反向映射，用来生成顶部标题：

| `view` 取值 | 标题表达式 | 实际表现 |
| --- | --- | --- |
| `home` | `"总览"` | 静态文案 |
| `browse` | `` `${kindLabels[kind]}下载` `` | 随所选资源种类变化 |
| `instances` | `"游戏实例"` | 静态文案 |
| `loaders` | `` `${loaderLabel(loaderFocus)} 安装` `` | 随选中的加载器变化 |
| `settings` | `"设置"` | 静态文案 |
| `changelog` | `"更新内容"` | 静态文案 |
| `music` | `"音乐舱"` | 静态文案 |

这里的两处动态拼接值得特别注意：

1. **`${kindLabels[kind]}下载`** —— `kind` 来自独立的状态 `useState<ResourceKind>("mod")`，默认是模组。因此初次进入浏览页时标题为“模组下载”，切换到整合包则为“整合包下载”。
2. **`${loaderLabel(loaderFocus)} 安装`** —— `loaderFocus` 默认为 `"fabric"`，所以默认显示“Fabric 安装”；`loaderLabel` 会回退到传入的原始 id，避免因配置缺失导致标题变成 `undefined`。

这两处表达式都不是在模板里直接拼串，而是集中在 `titles` 一处集中求值，因此新增视图类型时必须同步补全键，否则 TypeScript 会报告索引签名不匹配。

此外，`span.eyebrow` 还输出了 `{view.toUpperCase()}`，即 `HOME`、`BROWSE` 之类的英文标签，作为大标题上方的语义前缀，和中文 `<h1>` 形成两层信息层级。

**本节引用来源**
- [App.tsx:82](file://src/App.tsx#L82)
- [App.tsx:340](file://src/App.tsx#L340)
- [App.tsx:470](file://src/App.tsx#L470)

## 侧边栏导航与高亮机制

左侧固定区域由三段结构组成：**品牌区**、**可滚动按钮组**、**账户卡片**。按钮组由通用组件 `SideSection` + `SideButton` 组装，共三节：“资源”“安装包”“管理”。

### SideSection

它是一个纯粹的展示容器，只接收 `title` 与 `children`，渲染带 `side-title` 的分组标题和包裹内容的 `side-section` 元素。没有交互逻辑，职责单一。

### SideButton

`SideButton` 接收五个 prop：

| prop | 类型 | 含义 |
| --- | --- | --- |
| `active` | `boolean` | 是否处于选中态 |
| `icon` | Lucide 图标组件 | 左侧小图标 |
| `label` | `string` | 主文案 |
| `hint` | `string?` | 次级提示文本 |
| `count` | `number?` | 计数徽标（用于实例数量） |
| `onClick` | `() => void` | 点击回调 |

它的渲染逻辑是把类名拼接成 `side-button active`，从而让 CSS 完成高亮样式；文案部分通过 JSX 三元判断决定是否渲染 `em` 与计数元素。由于 `active` 由外部状态决定，侧边栏的高亮完全由父组件计算并下发，按钮本身不关心数据来源。

### 三种按钮组的联动差异

| 分组 | 数据源 | 点击行为 | 高亮条件 |
| --- | --- | --- | --- |
| 资源 | `resourceKinds[]` | `setKind(item.id)` → `setView("browse")` | `view === "browse" && kind === item.id` |
| 安装包 | `loaderEntries[]` | `setLoaderFocus(item.id)` → `setView("loaders")` | `view === "loaders" && loaderFocus === item.id` |
| 管理 | 无 | 直接 `setView(...)` | `view === "instances"/"music"/"changelog"/"settings"` |

关键点在于前两个分组采用了**“双状态”**写法：先改分类/加载器，再切视图。这样即使先改分类、后渲染 `Browse` 组件，也能拿到正确的 `kind`。如果只写 `setView("browse")`，`kind` 可能仍停留在上一次的值，导致标题和请求参数错开。

“管理”分组没有额外数据，因为实例列表、主题、设置等都已是顶层状态。其中“游戏实例”按钮通过 `count={instances.length}` 实时显示实例数，并在点击时触发 `setView("instances")`。

底部的账户卡片则读取 `activeInstance.name`，如果还没有选定实例则显示“未选择实例”，并提供副标题 `创建实例后即可安装资源`；已有实例时显示 `版本 · 加载器` 形式的信息。

```mermaid
flowchart TD
    A["用户点击侧边栏按钮"] --> B{"属于哪个分组"}
    B -->|"资源"| C["setKind(item.id)"]
    C --> D["setView('browse')"]
    B -->|"安装包"| E["setLoaderFocus(item.id)"]
    E --> F["setView('loaders')"]
    B -->|"管理项"| G["setView(目标)"]
    D --> H["titles['browse'] 使用最新 kind 重算"]
    F --> I["titles['loaders'] 使用最新 loaderFocus 重算"]
    H --> J["顶部 <h1> 更新"]
    I --> J
    D --> K["Render Browse with kind"]
    F --> L["Render Loaders with focus"]
```

**图示来源**
- [App.tsx:357](file://src/App.tsx#L357)
- [App.tsx:374](file://src/App.tsx#L374)
- [App.tsx:387](file://src/App.tsx#L387)
- [App.tsx:405](file://src/App.tsx#L405)

**本节引用来源**
- [App.tsx:355](file://src/App.tsx#L355)
- [App.tsx:540](file://src/App.tsx#L540)
- [App.tsx:558](file://src/App.tsx#L558)
- [App.tsx:580](file://src/App.tsx#L580)

## 条件渲染式单文件路由表

`App` 的主区域渲染一个 `<main className="main-content">`，内含 `header.topbar` 与若干条件渲染块。真正的“路由表”不是路径规则，而是这一串形如 `view === "xxx" && <Xxx .../>` 的判断语句。

这种写法简单直白，但也带来几个需要注意的工程约束：

1. **条件判断的顺序影响可读性，不影响实际渲染结果**。只要最终覆盖 7 种取值即可。
2. **`{view === "browse" && ...}` 会在 `view !== "browse"` 时返回 `false`，React 忽略该分支**，因此不会重复挂载，也不存在 DOM 残留。这与 `<Switch>` 这类需要显式排他的组件库有本质区别，但代价是你自己负责保证互斥。
3. **每次 `view` 变化都会触发整棵子树重建**。这对 `Home`、`Browse` 这样的重型页面意味着其中的 `useEffect` 可能再次执行，除非你在组件内部用 `useMemo`、`useRef` 或更细粒度的 state 保护。

除了 7 个视图之外，还有一个独立于 `view` 的模态层：当 `showCreate` 为真时渲染 `CreateInstance`，它会覆盖在页面之上，同时保持下层 `main` 中的布局不被替换。这说明**“视图切换”和“弹窗模态”是两个正交的控制维度**，前者决定 `main` 的内容，后者决定顶层遮罩层。

下面列出每个视图与它的直接依赖：

| `view` 取值 | 渲染的组件 | 关键 props |
| --- | --- | --- |
| `home` | `Home` | `info`、`instances`、`active`、`manifest`、`javaCount`、`onBrowse`、`onInstances`、`onCreate`、`onLoaders` |
| `browse` | `Browse` | `kind`、`instances`、`activeId`、`setActiveId`、`manifest`、`info`、`onNotice`、`onOpenExternal`、`onOpenSettings` |
| `instances` | `Instances` | `instances`、`activeId`、`setActiveId`、`manifest`、`onRefresh`、`onNotice`、`onCreate` |
| `loaders` | `Loaders` | `focus`、`setFocus`、`instances`、`activeId`、`manifest`、`onNotice`、`onOpenExternal`、`onCreate`、`onRefresh` |
| `music` | `MusicDeck` | `onNotice` |
| `changelog` | `ChangelogPage` | `currentVersion`、`onNotice` |
| `settings` | `SettingsPage` | `info`、`settings`、`sakura`、`onSave`、`onRefreshSakura`、`onRefreshInfo`、`onNotice` |

**本节引用来源**
- [App.tsx:496](file://src/App.tsx#L496)
- [App.tsx:509](file://src/App.tsx#L509)
- [App.tsx:530](file://src/App.tsx#L530)
- [App.tsx:541](file://src/App.tsx#L541)
- [App.tsx:548](file://src/App.tsx#L548)
- [App.tsx:553](file://src/App.tsx#L553)
- [App.tsx:557](file://src/App.tsx#L557)
- [App.tsx:561](file://src/App.tsx#L561)
- [App.tsx:565](file://src/App.tsx#L565)

## 各视图组件与其 props 契约

### Home：入口聚合页

`Home` 是整个应用的封面页。它接收 4 个事件回调与 4 个数据 prop。

| prop | 类型 | 用途 |
| --- | --- | --- |
| `info` | `AppInfo \| null` | 是否已配置 CurseForge、锁区信息等 |
| `instances` | `Instance[]` | 统计展示“游戏实例”数量 |
| `active` | `Instance?` | 是否有已选实例，决定 CTB 文案是“查看我的实例”还是“创建第一个实例” |
| `manifest` | `VersionManifest\|null` | 显示最新版本号 |
| `javaCount` | `number` | 检测到的 Java 数量 |
| `onBrowse` | `(kind: ResourceKind) => void` | “浏览资源”按钮触发的回调 |
| `onInstances` | `() => void` | 跳转到实例管理 |
| `onCreate` | `() => void` | 打开新建实例弹窗 |
| `onLoaders` | `(id: LoaderId) => void` | 跳转到指定加载器安装页 |

`Home` 本身不持有业务 state，只负责呈现。它向用户提供三类快捷入口：热门资源分类卡片（`resourceKinds.slice(0, 4)`）、加载器入口（`loaderEntries.slice(4, 8)`，即 NeoForge / Fabric / Legacy Fabric / Cleanroom）、最近实例预览。这三个区块都通过闭包拿到的 `onBrowse` / `onLoaders` / `onInstances` 上溯到 `App` 完成视图切换。

值得注意的是，首页上的快捷入口只传了固定的分类 id，并没有维护自己的 `kind`；真实 `kind` 始终存放在 `App` 中，由 `App` 决定传给 `Browse` 的内容。这是一条重要的“**状态所有权**”约定：凡是影响标题的筛选维度，都应归属 `App`。

### Browse：资源发现

`Browse` 是依赖关系最复杂的视图之一，因为它要承担搜索、筛选、分页、收藏、详情面板的全部本地状态。

| prop | 类型 | 用途 |
| --- | --- | --- |
| `kind` | `ResourceKind` | 当前资源种类 |
| `instances` | `Instance[]` | 可用实例列表 |
| `activeId` | `string` | 当前激活实例 ID |
| `setActiveId` | `(id: string) => void` | 切换激活实例 |
| `manifest` | `VersionManifest\|null` | 拉取可用的 Minecraft 版本 |
| `info` | `AppInfo\|null` | CurseForge 配置状态、锁区提示 |
| `onNotice` | `(message: string) => void` | 抛出查询错误到全局通知 |
| `onOpenExternal` | `(url: string) => void` | 打开项目主页链接 |
| `onOpenSettings` | `() => void` | 打开设置以配置 CurseForge Key |

`Browse` 内部维护了 `query`、`submitted`、`source`、`sort`、`gameVersion`、`loader`、`items`、`total`、`note`、`loading`、`selected`、`favorites` 等本地状态，并用 `useMemo` 从 `manifest` 预筛出前 120 个 release 版本。

它的核心 `useEffect` 监听 `[kind, source, submitted, gameVersion, loader, sort, onNotice]`，调用 `api.discover(...)`，把返回的 `{ items, total, note }` 写入状态，失败时转交给 `onNotice`。这里出现了本章节要强调的一个典型陷阱：`onNotice` 被放进了依赖数组。

### Instances：实例管理与操作

| prop | 类型 | 用途 |
| --- | --- | --- |
| `instances` | `Instance[]` | 实例列表 |
| `activeId` | `string` | 高亮行 |
| `setActiveId` | `(id: string) => void` | 变更高亮 |
| `manifest` | `VersionManifest\|null` | 空态下提示最新版本 |
| `onRefresh` | `() => Promise<void>` | 刷新实例列表 |
| `onNotice` | `(message: string) => void` | 全局通知 |
| `onCreate` | `() => void` | 打开新建实例弹窗 |

`Instances` 提供删除、打开目录、启动/停止、管理面板、日志面板等能力。注意它的 `launch` 逻辑是先查 `status`，若处于 `running` 或 `preparing` 则调用 `killInstance` 而非重新启动。删除、打开目录、启动失败时统一走 `onNotice`。

### Loaders：加载器安装

| prop | 类型 | 用途 |
| --- | --- | --- |
| `focus` | `LoaderId` | 当前选中的加载器 |
| `setFocus` | `(id: LoaderId) => void` | 切换加载器 |
| `instances` | `Instance[]` | 选择安装目标 |
| `activeId` | `string` | 默认目标 |
| `manifest` | `VersionManifest\|null` | 默认 Minecraft 版本 |
| `onNotice` | `(message: string) => void` | 全局通知 |
| `onOpenExternal` | `(url: string) => void` | 打开官方文档 |
| `onCreate` | `() => void` | 引导创建实例 |
| `onRefresh` | `() => Promise<void>` | 安装完成后刷新实例列表 |

`Loaders` 通过 `api.loaderVersions(focus, effectiveVersion)` 获取加载器版本清单，支持下载安装器与自动安装两条路径，后者只针对 `fabric`、`legacyfabric`、`forge`、`neoforge`、`cleanroom` 这五种。它还监听 Tauri 的 `resource-progress` 事件来呈现安装进度条，并维护 `downloading`、`installing`、`targetId` 等状态。

### SettingsPage：设置

| prop | 类型 | 用途 |
| --- | --- | --- |
| `info` | `AppInfo \| null` | 显示版本信息与锁区状态 |
| `settings` | `AppSettings` | 当前设置表单初始值 |
| `sakura` | `string` | 樱花背景 data URL |
| `onSave` | `(next: AppSettings) => Promise<void>` | 保存设置并持久化 |
| `onRefreshSakura` | `() => Promise<void>` | 重新拉取随机背景图 |
| `onRefreshInfo` | `() => Promise<void>` | 重新拉取应用信息 |
| `onNotice` | `(message: string) => void` | 全局通知 |

### ChangelogPage：更新内容

| prop | 类型 | 用途 |
| --- | --- | --- |
| `currentVersion` | `string` | 当前版本号 |
| `onNotice` | `(message: string) => void` | 异常提示 |

### MusicDeck：音乐舱

| prop | 类型 | 用途 |
| --- | --- | --- |
| `onNotice` | `(message: string) => void` | 播放、歌词、歌单等操作的错误提示 |

`MusicDeck` 是唯一一个只接收 `onNotice` 一个 prop 的视图，其余数据均由其自身拉取和维护，因此在视图切换时它拥有完全独立的渲染生命周期。

### CreateInstance：创建实例模态框

`CreateInstance` 并不参与 `view` 条件树，而是由 `showCreate` 单独控制，并通过以下回调向上汇报：

| 回调 | 作用 |
| --- | --- |
| `onClose` | 关闭弹窗 |
| `onNotice` | 报错提示 |
| `onCreated(instance)` | 创建成功：刷新实例列表、设高亮、关弹窗、切回 `instances` 视图并弹出通知 |

`onCreated` 的实现顺序很重要——先刷新列表、再设置 `activeId`、再关闭弹窗并切换视图。如果把 `setShowCreate(false)` 提前，可能导致后续渲染无法找到对应分支；不过在当前实现中它是按顺序执行的，问题不大。

```mermaid
classDiagram
    class App {
        -ViewState view
        -ResourceKind kind
        -LoaderId loaderFocus
        -Instance[] instances
        -string activeId
        -TitleMap titles
        +renderTopbar()
        +renderSidebar()
        +renderViewTable()
    }
    class SideSection {
        +string title
        +children
    }
    class SideButton {
        +bool active
        +Icon icon
        +string label
        +string hint
        +int count
        +onClick()
    }
    class Browse {
        +ResourceKind kind
        +string activeId
        +setActiveId()
        +onNotice()
        +onOpenExternal()
        +api.discover()
    }
    class FilePanel {
        +DiscoverItem item
        +string instanceId
        +onOpenExternal()
        +onNotice()
    }
    App --> SideSection : "组合"
    SideSection --> SideButton : "承载"
    App --> Browse : "条件渲染"
    Browse --> FilePanel : "弹出详情"
    Browse --> App : "onOpenExternal 上溯"
    App --> Instances : "条件渲染"
    App --> Loaders : "条件渲染"
    App --> SettingsPage : "条件渲染"
    App --> ChangelogPage : "条件渲染"
    App --> MusicDeck : "条件渲染"
```

**图示来源**
- [App.tsx:82](file://src/App.tsx#L82)
- [App.tsx:340](file://src/App.tsx#L340)
- [App.tsx:509](file://src/App.tsx#L509)
- [App.tsx:803](file://src/App.tsx#L803)
- [App.tsx:1300](file://src/App.tsx#L1300)

## 常量配置表：资源分类、加载器入口、筛选与排序

这部分常量位于 `App` 组件外部、模块顶层，属于“**纯数据**”，不持有状态，也不访问 API，因此它们是路由层与 UI 层之间的稳定契约。

### resourceKinds：资源分类

| id | label | 用途 |
| --- | --- | --- |
| `mod` | 模组 | 默认分类；首页卡片提示“社区热门模组” |
| `modpack` | 整合包 | 首页卡片提示“完整体验整合” |
| `datapack` | 数据包 | 首页卡片提示“扩展世界玩法” |
| `resourcepack` | 资源包 | 首页卡片提示“替换视觉风格” |
| `shader` | 光影包 | 同上 |
| `world` | 世界 | 同上 |

除了用于侧边栏按钮，`resourceKinds` 还被 `Home` 的前 4 项快捷卡片、`Browse` 的搜索占位文案 `搜索${kindLabels[kind]}，留空浏览热门内容`、以及 `titles.browse` 共同消费。也就是说，**新增一种资源种类只需要增改这个数组**。

需要注意的是 `kindLabels` 的键空间与 `ResourceKind` 同名且完全一致，二者应视为同一份语义的双表示：`ResourceKind` 是类型层，`kindLabels` 是展示层。任何一处改动都要保持一致。

### loaderEntries：加载器入口

| id | label | short |
| --- | --- | --- |
| `vanilla` | Minecraft | 原版 |
| `optifine` | OptiFine | 优化 |
| `forge` | Forge | 模组 |
| `neofabric` 修正：`neoforge` | NeoForge | 模组 |
| `fabric` | Fabric | 模组 |
| `legacyfabric` | Legacy Fabric | 旧版 |
| `cleanroom` | Cleanroom | 1.12.2 |
| `labymod` | LabyMod | 客户端 |
| `liteloader` | LiteLoader | 旧版 |

`short` 用于侧边栏次要文案，`label` 用于标题拼接与列表展示。`loaderLabel` 函数按 id 查找对应条目，找不到就原样返回 id，这是一种健壮的降级策略。

### loaderOptions：加载器筛选

| id | label |
| --- | --- |
| ``（空串） | 任意加载器 |
| `fabric` | Fabric |
| `forge` | Forge |
| `neoforge` | NeoForge |
| `quilt` | Quilt |
| `legacyfabric` | Legacy Fabric |
| `liteloader` | LiteLoader |
| `iris` | Iris |
| `optifine` | OptiFine |

空的 `id` 表示不限制加载器，它在 `Browse` 中被转换为 `loader || undefined`，从而省略请求参数。`Browse` 与 `Loaders` 各自维护一份独立的筛选维度——前者是“搜索结果过滤”，后者是“我要安装的加载器”。

### sortOptions：排序选项

| id | label |
| --- | --- |
| `downloads` | 热门下载 |
| `relevance` | 相关度 |
| `updated` | 最近更新 |
| `newest` | 最新发布 |

### 辅助转换函数

代码中还定义了两个“协议桥接”函数：

- `modrinthLoaderFor(loader)`：把前端加载器名映射到 Modrinth 服务端期望的名称，对 `fabric` 与 `legacyfabric` 统一归一为 `fabric`。
- `cfLoaderFor(loader)`：把前端加载器名映射到 CurseForge 的数字分类，如 forge → `1`、liteloader → `3`、fabric/legacyfabric → `4`、quilt → `5`、neoforge → `6`。

这两个函数的存在说明前端加载器集合与服务端分类并非一对一映射，路由层在发起请求时需要做一次领域名词翻译。

```mermaid
flowchart LR
    A["resourceKinds"] --> B["侧边栏资源分组"]
    A --> C["Home 快捷卡片"]
    A --> D["Browse 搜索提示"]
    A --> E["titles['browse']"]
    F["loaderEntries"] --> B2["侧边栏安装包分组"]
    F --> G["titles['loaders']"]
    F --> H["loaderLabel() 查找标签"]
    I["loaderOptions"] --> J["Browse 筛选下拉"]
    K["sortOptions"] --> J
    L["kindLabels"] --> D
    L --> E
```

**图示来源**
- [App.tsx:84](file://src/App.tsx#L84)
- [App.tsx:95](file://src/App.tsx#L95)
- [App.tsx:108](file://src/App.tsx#L108)
- [App.tsx:120](file://src/App.tsx#L120)
- [App.tsx:128](file://src/App.tsx#L128)
- [App.tsx:134](file://src/App.tsx#L134)

**本节引用来源**
- [App.tsx:84](file://src/App.tsx#L84)
- [App.tsx:95](file://src/App.tsx#L95)
- [App.tsx:108](file://src/App.tsx#L108)
- [App.tsx:120](file://src/App.tsx#L120)
- [App.tsx:128](file://src/App.tsx#L128)
- [App.tsx:134](file://src/App.tsx#L134)

## 浏览器内跳转、区域锁横幅与全局通知

这三者都是“跨越视图表边界”的全局 UI 通道，共同构成了视图中断用户的两种方式。

### openExternal → api.openExternal

`App` 内部定义了一个 `openExternal(url)`，其实现是异步调用 `api.openExternal(url)`，并把异常通过 `setNotice` 转为全局通知。外层没有 `.catch` 捕获之外的错误处理，因此 Tauri 侧抛出的错误最终落到 `notice` 字符串状态上。

这个函数被传递给：

- `Browse`：用于打开资源的项目主页（`onOpenExternal(item.url)`）；
- `Loaders`：用于打开加载器的官方页面（`onOpenExternal(catalog?.page ?? "https://minecraft.net/")`）。

`Browse` 中的调用链路是 `ResourceRow` → `FilePanel` → `Api.openExternal`，中间经过了两次透传。这种透传方式避免了把 `window` 或系统方法直接暴露给深层组件。

### 区域锁横幅

`topbar` 之后紧跟着一个条件渲染：

```text
{info?.region_locked && ( 区域锁横幅 )}
```

横幅内容是固定文案“此发行版在你所在地区不提供资源下载，浏览与实例管理不受影响。”，仅当 `info` 不为空且 `region_locked` 为真时才显示。

这要求 `refreshInfo()` 的成功返回值结构里包含 `region_locked` 字段。`refreshInfo` 在失败时会调用 `setNotice(String(error))`，即把错误上报而非吞掉，这是一种比静默失败更好的实践。

### 全局 notice 通知条

`notice` 是一个普通字符串状态，位置紧贴在区域锁横幅下方。渲染条件是 `{notice && (...)}`，其内部结构为一个包含文本与关闭按钮的容器。关闭按钮调用 `setNotice("")` 清空字符串，使 JSX 分支短路退出。

通知的来源广泛：

- `refreshInfo` 异常；
- `saveSettings` 保存失败；
- `refreshSakura` 失败；
- `openExternal` 异常；
- `Browse` 中 `discover` 请求失败；
- `Instances` 中删除、启动、打开目录失败；
- `Loaders` 中加载器版本列表、安装器下载、自动安装失败；
- `Browse` 的 `loadMore` 分页失败。

这意味着“通知条”是这个页面级的错误出口。缺点是它只有一个 slot，多个连续错误会互相覆盖；并且没有定时器会自动关闭，必须手动点击关闭。对于频繁出现的提示场景，这是一个已知的设计取舍。

```mermaid
stateDiagram-v2
    [*] --> 空
    空 --> 有内容 : "任一处调用 setNotice(text)"
    有内容 --> 空 : "点击关闭按钮 setNotice('')"
    有内容 --> 有内容 : "再次调用 setNotice 覆盖旧内容"
    有内容 --> 空 : "视图切换过程中某处清空"
```

**本节引用来源**
- [App.tsx:224](file://src/App.tsx#L224)
- [App.tsx:296](file://src/App.tsx#L296)
- [App.tsx:490](file://src/App.tsx#L490)
- [App.tsx:892](file://src/App.tsx#L892)

## 完整调用链路示例：点击「浏览资源」到 Discover 请求

以下是一次典型的用户操作如何穿透整层状态机。

**第一步：用户点击首页“浏览资源”按钮。**

`Home` 组件内 `HeroCard` 的子按钮触发 `onBrowse("mod")`。由于 `onBrowse` 是由 `App` 通过箭头函数注入的，实际闭包内容为：

1. `setKind(nextKind)` —— 把 `kind` 设为 `"mod"`；
2. `setView("browse")` —— 把视图切换到浏览页。

注意两个 `setState` 会被 React 批处理合并为一次 re-render，因此不会出现“`view` 已变但 `kind` 还没更新”的瞬间闪烁。

**第二步：React 重算 `App`。**

1. 新的 `titles["browse"]` 以最新的 `kind` 求值，得到“模组下载”；
2. 顶部 `<h1>` 更新；
3. 条件分支 `view === "browse" && <Browse kind={kind} ... />` 变为真；
4. `Home` 分支变为假，被卸载，DOM 清理其内部监听（包括 `useEffect` 的取消标志）。

**第三步：`Browse` 组件首次挂载。**

`Browse` 的初始化 state 会把 `source` 置为 `"all"`、`sort` 为 `"downloads"`、`gameVersion` 为空串、`loader` 为空串。此时 `submitting` 仍为空，因此搜索词为上次遗留值，但提交后的 `submitted` 才会真正驱动请求。

**第四步：`Browse` 的 `useEffect` 执行。**

监听数组为 `[kind, source, submitted, gameVersion, loader, sort, onNotice]`。由于这些都是首次赋值后的新引用，效果执行，依次调用：

- `setLoading(true)`；
- `setSelected(null)`；
- `api.discover({ kind, source, query: submitted, gameVersion: gameVersion \|\| undefined, loader: loader \|\| undefined, sort, offset: 0, limit: 20 })`。

`offset: 0, limit: 20` 表示首次只拉 20 条，配合 `total` 才能判断是否还有更多页。

**第五步：网络响应的两种收尾。**

- 成功时：把 `page.items`、`page.total`、`page.note` 写入本地状态，最后 `setLoading(false)`；
- 失败时：通过 `onNotice(String(error))` 把错误上报到 `App` 的通知状态；同样进入 `finally` 清空加载态。

两者都在闭包内检查 `cancelled`，避免组件在等待期间已被卸载而写状态。

**第六步：`Browse` 渲染过滤栏与列表。**

- 搜索框 placeholder 使用 `kindLabels[kind]` 动态拼接，因此会从“搜索模组……”自动变为“搜索整合包……”；
- 排序下拉来自 `sortOptions`；
- 版本下拉来自 `versions`，由 `useMemo` 从 `manifest` 中筛出前 120 个 release 版本；
- 加载器下拉来自 `loaderOptions`；
- `filter-footer` 显示 `activeInstance`，如果实例未选中则显示“未选择”；
- 当 `info?.curseforge_configured` 为假时，显示“CurseForge 未配置，仅 Modrinth”并出现“配置 Key”按钮，调用 `onOpenSettings` 切回设置页。

**第七步：用户点某一行或“安装”按钮，打开 `FilePanel`。**

`FilePanel` 接收 `item`、`instances`、`activeId`、`setActiveId`、`onClose`、`onNotice`、`onOpenExternal`。它内部会用 `activeId || instances[0]?.id` 作为初始安装目标，并监听 `resource-progress` 事件绘制安装进度。如果 `activeId` 为空且 `instances` 为空，则会落到空字符串，随后在 effect 里因找不到匹配的实例而清空 `entries`，表现为“无法列出可安装文件”——这正是下一节要讨论的典型问题。

```mermaid
sequenceDiagram
    participant User as "用户"
    participant Home as "Home 组件"
    participant App as "App 状态机"
    participant Titles as "titles 映射"
    participant Browse as "Browse 组件"
    participant Api as "api.discover"
    participant Notice as "notice 通知"

    User->>Home: 点击「浏览资源」
    Home->>App: onBrowse("mod")
    App->>App: setKind("mod")
    App->>App: setView("browse")
    App->>Titles: 重新求值 titles["browse"]
    Titles-->>App: "模组下载"
    App->>Browse: 以最新 kind 重新渲染
    Browse->>Browse: useEffect 首次执行
    Browse->>Api: api.discover(kind, source, sort, ...)
    Api-->>Browse: {items, total, note}
    Browse->>Browse: setItems / setTotal / setLoading(false)
    Note over Api,Browse: 若请求异常
    Api-->>Browse: reject
    Browse->>Notice: onNotice(String(error))
    Notice-->>App: setNotice(text)
```

**图示来源**
- [App.tsx:512](file://src/App.tsx#L512)
- [App.tsx:545](file://src/App.tsx#L545)
- [App.tsx:840](file://src/App.tsx#L840)
- [App.tsx:890](file://src/App.tsx#L890)

**本节引用来源**
- [App.tsx:512](file://src/App.tsx#L512)
- [App.tsx:676](file://src/App.tsx#L676)
- [App.tsx:840](file://src/App.tsx#L840)
- [App.tsx:890](file://src/App.tsx#L890)

## 依赖分析

下图展示本章节涉及的直接依赖方向：`App` 是最高的依赖汇聚点，向外派发给 7 个视图组件，向下委托给 `api.ts` 中的接口层。

```mermaid
graph TB
    A["App.tsx<br/>route state + render table"] --> B["api.ts<br/>openExternal / discover / info"]
    A --> C["Browse<br/>search + pagination"]
    A --> D["Instances<br/>launch / delete / list"]
    A --> E["Loaders<br/>loader versions + install"]
    A --> F["SettingsPage"]
    A --> G["ChangelogPage"]
    A --> H["MusicDeck"]
    A --> I["Home"]
    C --> B
    E --> B
    I --> A
    C --> J["FilePanel"]
    J --> B
```

**图示来源**
- [App.tsx:82](file://src/App.tsx#L82)
- [App.tsx:340](file://src/App.tsx#L340)
- [App.tsx:890](file://src/App.tsx#L890)
- [App.tsx:1300](file://src/App.tsx#L1300)

**本节引用来源**
- [App.tsx:82](file://src/App.tsx#L82)
- [App.tsx:340](file://src/App.tsx#L340)
- [package.json:19](file://package.json#L19)

## 性能与重复渲染风险

由于整个“路由”只是单个字符串状态的变化，切换视图会带来一次完整的 `App` 重渲染，进而重新执行：

- 所有顶部计算属性，包括 `resolveTheme`、`toggleTheme`、`saveSettings`、`refreshSakura` 等函数体虽然不执行，但**函数定义本身每次都会重建**；
- 所有通过箭头函数传入的回调，例如 `onBrowse={(nextKind) => { ... }}`；
- 每一个 `useMemo` 依赖比较都会按引用相等判断，因此一旦 `App` 重渲染，这些 `useMemo` 也会重新求值。

由此产生两类成本：

| 类别 | 现象 | 缓解思路 |
| --- | --- | --- |
| 函数重建 | `onBrowse`、`onNotice`、`openExternal` 等新引用导致子组件 `useEffect` 触发 | 用 `useCallback` 包裹事件处理器 |
| useEffect 依赖 | `Browse` 的依赖数组含 `onNotice`，回调变化即重新发请求 | 要么把 `onNotice` 稳定化，要么把它移出依赖数组并用 `ref` 持最新值 |
| useMemo 重建 | `Browse.versions`、`Loaders.versions` 每次 `App` 重绘都重建 | 保证 `manifest` 引用稳定，或改用 `useMemo` + 稳定键 |
| 状态分散 | `activeId` 与 `activeInstance` 并存 | 用 `useMemo` 推导，避免两份不一致副本 |

关于 `Browse` 的 `useEffect` 依赖数组，当前包含 `onNotice`，这意味着只要 `App` 重渲染产生新的函数引用，就会再次调用 `api.discover`。考虑到 `api.discover` 带有 `offset: 0`，这会**重置分页列表**，用户在列表中滑到第 2 页后再进行一次不相关的 re-render，就可能丢失第二页数据。这是本架构下最值得优先优化的一个点。

类似的，`Loaders` 的 `useEffect` 依赖 `onNotice`，同样存在这个问题。

另一处易被忽略的性能点是 `title` 的动态拼接。`titles` 每次渲染都新建对象，但对象不会被下游直接依赖，所以不构成性能瓶颈；真正的开销来自 `setView` 导致的整棵树重建。

**本节引用来源**
- [App.tsx:890](file://src/App.tsx#L890)
- [App.tsx:340](file://src/App.tsx#L340)
- [App.tsx:3180](file://src/App.tsx#L3180)

## 常见问题排查

### 问题一：切换视图后子组件内部 useEffect 重复触发

**现象**：从浏览页回到首页再切回来，`Browse` 的请求被调用了多次；或者在浏览页内发生了一次无关 re-render，分页已经加载到第 3 页又被重置到第 1 页。

**原因**：

1. `App` 每次渲染都会重新定义 `onBrowse`、`onNotice`、`openExternal` 等箭头函数；
2. `Browse` 的 `useEffect` 把这些函数放进依赖数组，引用一变就重新跑；
3. `refreshInstances`、`refreshInfo` 在 `App` 顶层 `useEffect` 内定义且没有 `useCallback` 包一层，但它们被 `Instances`、`Loaders` 作为 props 传入，同样会导致下游依赖变化。

**排查步骤**：

1. 在 `Browse.useEffect` 的第一行加 log，确认调用次数；
2. 临时把依赖数组收窄为 `[kind, source, submitted, gameVersion, loader, sort]`，观察是否还会重跑；
3. 如果收窄后可以工作，说明确实是回调引用不稳定造成的；
4. 使用 `useRef` 存放 `onNotice`，effect 内读 `ref.current(message)`，并把 `ref` 留在依赖数组外的稳定值中。

**注意**：不能简单地删掉 `onNotice` 而不考虑错误上报。正确做法是“稳定的 ref + 当前 effect 闭包里的 `onNotice` 调用一次”，保证既能收到错误，又不会每次都重新发请求。

**本节引用来源**
- [App.tsx:890](file://src/App.tsx#L890)
- [App.tsx:218](file://src/App.tsx#L218)

### 问题二：未在 deps 中放入 onNotice / onOpenExternal 导致闭包陈旧

**现象**：点击某些操作后弹出的通知是旧的提示信息，或者某个 `onNotice` 在设置页修改了 `notice` 后，其他页面却还在报上一个错误。

**原因**：如果 `onNotice` 没有被放入 `useEffect` 依赖数组，那么 effect 内部捕获的是**首次渲染时的那份引用**。此后 `App` 重渲染产生的新版本 `onNotice` 不会被订阅，effect 仍然调用旧版本。

与之相反，如果**过度放宽**依赖，又会带来上一节的重复请求问题。

**排查步骤**：

1. 区分“需要立即响应的新值”和“不需要引起副作用的新值”：
   - `Browse` 的请求确实要在 `onNotice` 变化时重新尝试吗？通常不需要，因此应改为 ref；
   - `Loaders` 的版本列表请求同理；
   - 但如果 effect 内读取的是 `notice` 状态值而不是函数引用，则需要把它加入依赖数组。
2. 检查是否存在“函数没在 deps 中但内部闭包读到了变化的 prop”的情况——这会造成难以定位的隐蔽 bug。

**本节引用来源**
- [App.tsx:890](file://src/App.tsx#L890)
- [App.tsx:3180](file://src/App.tsx#L3180)

### 问题三：未传 instanceId 时 Browse/FilePanel 内 activeInstance 为空

**现象**：在浏览页左下角看到“当前实例：未选择”，并且点击“安装”后没有可用的文件列表，只显示空白或提示请先选择实例。

**原因**：`Browse` 的 `activeInstance` 是通过 `instances.find((item) => item.id === activeId)` 推导出来的。如果 `activeId` 为空字符串，`find` 永远返回 `undefined`，于是 `activeInstance` 就是 `undefined`。而 `FilePanel` 的初始值是：

```text
useState(activeId || instances[0]?.id || "")
```

即 `activeId` 有值时用 `activeId`，否则取 `instances[0].id`，再取不到就是空串。因此当 `instances` 为空或 `activeId` 为空时，`instanceId` 会变成空串。

随后在 effect 内有一句“若无实例则清空 entries”，并直接 return，不再发起文件清单请求。

**排查步骤**：

1. 确认 `App` 初始化的 `useState(\"\")` 是否在 `api.instances()` 成功后才被覆写——是的，`refreshInstances` 和首屏 `Promise.all` 都会把 `setActiveId(list[0]?.id ?? "")` 执行一遍；
2. 如果列表是空的，`list[0]?.id ?? ""` 会得到空字符串，此时没有任何实例可选；
3. 在浏览页右上角下拉菜单为空时，说明 `instances` 尚未拉完；
4. 建议的健壮做法是在 `FilePanel` 中把 `instanceId` 的初始值改为明确的“未选择”标记（如空串已在用），并在渲染层区分“无实例”和“未选择具体项”两种 UI 文案。

**本节引用来源**
- [App.tsx:235](file://src/App.tsx#L235)
- [App.tsx:875](file://src/App.tsx#L875)
- [App.tsx:1300](file://src/App.tsx#L1300)

### 问题四：侧边栏高亮与实际视图不一致

**现象**：点击“数据仓库”后地址栏/标题仍是“总览”，或高亮停留在别的按钮上。

**排查思路**：

1. 确认点击回调确实调用了 `setView`；
2. 对于“资源”和“安装包”分组，确认是**先 `setKind` / `setLoaderFocus` 再 `setView`**，而不是反过来；
3. 检查 `titles` 中是否缺少新加的 `view` 键——TypeScript 不允许 `Record<View, string>` 中出现未知键，编译期就能发现；
4. 检查 `active` 条件的左右两侧变量是否与点击所更新的 state 一一对应。例如“资源”分组用的是 `kind === item.id`，但点击写的是 `setKind(item.id)`，两者一致；如果某处写成了固定字面量就会一直高亮或永不高亮。

**本节引用来源**
- [App.tsx:374](file://src/App.tsx#L374)
- [App.tsx:357](file://src/App.tsx#L357)
- [App.tsx:387](file://src/App.tsx#L387)
- [App.tsx:340](file://src/App.tsx#L340)

### 问题五：区域锁横幅不消失

**现象**：后端 `info` 已经返回且不带锁区标志，横幅依然存在。

**排查思路**：

1. 确认 `refreshInfo` 是否成功执行；异常分支会走到 `setNotice` 而不是 `setInfo`，因此控制台可能出现错误；
2. 确认返回对象的键名为 `region_locked`，拼写错误会使表达式恒为 `falsy`；
3. 确认没有在别处再次把 `region_locked` 设为真值；
4. 由于 `refreshInfo` 只在“设置页刷新应用信息”时主动调用，应用冷启动时的信息由 `App` 顶部的空依赖 `useEffect` 拉取，请确认那一处也正常落入了 `setInfo`。

**本节引用来源**
- [App.tsx:218](file://src/App.tsx#L218)
- [App.tsx:490](file://src/App.tsx#L490)
- [App.tsx:569](file://src/App.tsx#L569)

### 问题六：全局通知关闭后立即出现上一条错误

**现象**：刚关掉一条错误，紧接着又弹出一条。

**原因**：`notice` 是单例字符串，多次失败会不断覆盖。更严重的是，`App` 顶部那个空依赖的 `useEffect` 在 `appSettings.sakura_enabled` 为真时会再调一次 `api.sakura()`；如果这次调用失败，`setNotice` 又会覆盖掉用户刚刚关闭的错误。同理，`saveSettings` 与 `refreshSakura` 的 `catch` 都会写 `notice`。

**建议**：如果要支持多条历史消息，应把 `notice` 改为消息队列，或至少记录上一条消息的 key；如果只是兜底提示，可在 `setNotice` 之前先清一次旧值，或者加时间戳去重。

**本节引用来源**
- [App.tsx:218](file://src/App.tsx#L218)
- [App.tsx:256](file://src/App.tsx#L256)
- [App.tsx:296](file://src/App.tsx#L296)

## 与兄弟文档的关系

本专题聚焦“如何切换视图”这一表层控制流，它与仓库中的其他两篇专题文档存在紧密的数据与生命周期耦合。

### 与「全局状态与生命周期」的关系

`view` 并不是唯一的全局状态。`App` 内部同时管理：

- `view` / `kind` / `loaderFocus` —— 导航维；
- `instances` / `activeId` —— 实例维；
- `manifest` / `info` / `javaCount` —— 元数据维；
- `settings` / `sakura` —— 用户配置维；
- `notice` —— 中断反馈维；
- `showCreate` —— 模态维。

这些状态共同构成了一张“大对象状态网”。`view` 只是这张网中的一个轴，但它决定了哪些状态会被消费。例如 `kind` 只在 `browse` 时被消费，`loaderFocus` 只在 `loaders` 时被消费。因此，“全局状态与生命周期”文档适合讲这些数据在哪里初始化、什么时候刷新、如何在重连/恢复焦点时重新生效；而本篇文档则说明这些状态如何被 `view` 挑选出来并渲染。

两者的交叉点是 `onRefresh` / `onRefreshInfo` / `refreshInstances`：`Instances` 和 `Loaders` 都需要在后台任务（删除实例、安装加载器）完成后重新拉列表，而这些刷新函数定义在 `App` 顶层。如果不在生命周期文档中说明它们的幂等性（例如 `refreshInstances` 内部还会用 `setActiveId` 确保高亮始终指向合法实例），就容易出现切换到不存在的实例的问题。

### 与「Tauri 事件监听与刷新」的关系

`App` 内部使用了 Tauri 的能力：

- 顶层 `useEffect` 通过 `@tauri-apps/api/event` 的 `listen` 注册了 `resource-progress` 监听，由 `FilePanel` 使用；
- 通过 `getCurrentWebview` 从 `@tauri-apps/api/webview` 导入（虽然当前文件并未直接使用，说明该导入是为后续扩展预留或曾被使用）；
- `openExternal` 通过 `api.openExternal` 委托给 Rust 侧处理系统默认浏览器；
- 所有业务数据均经由 `api.*` 转发到 Rust。

“Tauri 事件监听与刷新”文档应该覆盖：

1. `resource-progress` 事件的 payload 形状与生命周期；
2. 监听句柄的释放方式（解绑函数的返回结构）；
3. Rust 端 `lib.rs` / `main.rs` 暴露的命令如何通过 `api.ts` 调用；
4. `api.discover` 背后的 Rust 服务（可能是 `content.rs`、`mcmod-search.service` 或自建镜像）。

本篇文档在描述“点击浏览资源到 Discover 请求”的链路时，只写到 `api.discover(...)` 这一层，具体底层请求、鉴权头、缓存与重试逻辑则属于那篇兄弟文档的职责范围。

```mermaid
graph LR
    A["本篇：View 路由层"] --> B["全局状态与生命周期"]
    A --> C["Tauri 事件监听与刷新"]
    B --> C
    A --> D["ui.css<br/>样式与主题"]
    C --> E["Rust lib.rs / main.rs"]
    C --> F["server 端搜索代理"]
    B --> F
```

**图示来源**
- [App.tsx:1](file://src/App.tsx#L1)
- [App.tsx:218](file://src/App.tsx#L218)
- [App.tsx:1300](file://src/App.tsx#L1300)

**本节引用来源**
- [App.tsx:1](file://src/App.tsx#L1)
- [App.tsx:218](file://src/App.tsx#L218)
- [App.tsx:890](file://src/App.tsx#L890)
- [App.tsx:1300](file://src/App.tsx#L1300)

## 结论

`App.tsx` 中的视图路由机制可以归纳为四个要点：

1. **单一字符串状态即路由**。`type View` 限定 7 个取值，配合 `useState` 与 `setView` 完成切换，零外部路由库依赖。
2. **标题与导航同源**。`titles` 使用同一份 `kindLabels` 与 `loaderLabel` 做动态拼接，保证标题与筛选维度严格同步。
3. **条件渲染即路由表**。`view === "xxx" && <Xxx />` 是唯一的页面分发逻辑，配合 `showCreate` 控制模态层，形成二维切换。
4. **`onNotice` / `onOpenExternal` 是跨视图通信的主要通道**。错误与外部动作一律上溯到 `App` 处理，避免了深层组件直接访问系统能力。

同时，本架构也暴露了几处必须在工程实践中补齐的环节：回调引用稳定性、`useEffect` 依赖的精简、`activeId` 的空值保护、以及全局通知的多消息支持。这些问题的解决方案不在本文件的范围内，但在后续的“全局状态与生命周期”和“Tauri 事件监听与刷新”两篇文档中应当给出明确约定。

最后，从整体工程角度看，这个单文件路由非常适合当前规模——组件数量不多、状态浅、数据流向清晰。但当视图数量增长、每个视图内部状态变深时，需要考虑：是否把高频重用的 `useCallback` / `useMemo` 抽出去、是否引入更细粒度的 reducer 或 context、以及是否需要真正落地 URL 路由以支持分享与刷新记忆。目前这些都不需要做，理解并写好这套简单机制的价值更高。

**本节引用来源**
- [App.tsx:82](file://src/App.tsx#L82)
- [App.tsx:340](file://src/App.tsx#L340)
- [App.tsx:496](file://src/App.tsx#L496)
- [App.tsx:890](file://src/App.tsx#L890)
- [package.json:19](file://package.json#L19)