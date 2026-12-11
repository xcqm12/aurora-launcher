# 组件组织与样式体系（styles.css）

<cite>
**本文档引用的文件**   
- [styles.css](file://src/styles.css)
- [App.tsx](file://src/App.tsx)
- [main.tsx](file://src/main.tsx)
- [api.ts](file://src/api.ts)
- [index.html](file://index.html)
- [tauri.conf.json](file://src-tauri/tauri.conf.json)
</cite>

## 目录
1. [文档目的](#文档目的)
2. [项目结构与入口](#项目结构与入口)
3. [主题 Token 体系](#主题-token-体系)
4. [双主题切换机制](#双主题切换机制)
5. [极光品牌渐变](#极光品牌渐变)
6. [全局布局与滚动条](#全局布局与滚动条)
7. [通用交互约定](#通用交互约定)
8. [内嵌通用组件的组织形式与 Props 契约](#内嵌通用组件的组织形式与-props-契约)
9. [依赖关系分析](#依赖关系分析)
10. [扩展新主题的实操步骤](#扩展新主题的实操步骤)
11. [常见问题排查](#常见问题排查)
12. [结论](#结论)

## 文档目的
本文说明 Aurora Launcher 前端界面如何通过 `src/styles.css` 建立可主题化的设计语言，以及 `src/App.tsx` 中「内嵌通用组件」的组织方式。它面向希望理解主题 Token、品牌色、布局约束和通用组件 Props 的开发者与维护者，也适合不熟悉源码的阅读者按层级理解。

核心要点包括：
- CSS 自定义属性作为主题 Token 的来源。
- `:root` 默认暗色 Token、`:root[data-theme="light"]` 覆写亮色 Token。
- 极光渐变 `--aurora` 在两种主题下保持品牌三段色。
- 应用 Shell、侧边栏、主内容区的最小宽度、窗口尺寸与 `tauri.conf.json` 的双重约束。
- 按钮禁用态、滚动条、Flex 布局断言等通用交互约定。
- `App.tsx` 内部函数式组件的分类、命名约定与典型 Props。
- 新增主题时需要修改的文件顺序与注意事项。

## 项目结构与入口
Aurora Launcher 的前端由三个基础文件构成启动链路：

- `index.html` 提供 HTML 骨架与 `#root` 挂载点。
- `src/main.tsx` 用 React DOM 创建根节点并渲染 `App`。
- `src/styles.css` 由 `main.tsx` 直接导入，作为全局样式与主题定义来源。
- `src/App.tsx` 承载主要界面逻辑以及被导出使用的函数式组件。
- `src/api.ts` 定义后端数据结构，供 App 中的业务组件引用类型。

```mermaid
flowchart LR
    Index["index.html<br/>挂载 #root"] --> Main["main.tsx<br/>React 根节点"]
    Main --> Styles["styles.css<br/>Token、布局、主题"]
    Main --> App["App.tsx<br/>路由与内嵌组件"]
    App --> Api["api.ts<br/>数据类型"]
```

**图示来源**
- [index.html:1-13](file://index.html#L1-L13)
- [main.tsx:1-10](file://src/main.tsx#L1-L10)

**小节来源**
- [index.html:1-13](file://index.html#L1-L13)
- [main.tsx:1-10](file://src/main.tsx#L1-L10)
- [app_tsx_top:1-130](file://src/App.tsx#L1-L130)

## 主题 Token 体系
`styles.css` 以 CSS 自定义属性形式集中声明主题变量。默认 Token 定义在 `:root`，代表暗色主题；亮色 Token 通过 `:root[data-theme="light"]` 覆写。组件不直接写死颜色值，而是读取 `var(--token)`。

### Token 分类与设计意图
| Token 前缀 | 示例 | 设计意图 |
|---|---|---|
| 背景层 | `--bg`、`--panel`、`--panel-2`、`--panel-3` | 分别表示页面底色、面板底、次级面板和更高层级面板，形成从低到高的视觉深度。 |
| 描边与分割 | `--line`、`--line-strong` | 控制卡片边框、分隔线和强调线，避免硬编码灰度。 |
| 文字层级 | `--text`、`--text-2`、`--muted`、`--muted-2` | 区分正文、次要文字、弱化文字和第二弱层次。 |
| 品牌强调 | `--accent`、`--accent-2`、`--accent-3` | 主强调、次强调、第三强调；暗色中分别为薄荷、天蓝、紫系。 |
| 危险色 | `--danger` | 删除、报错、警告操作统一使用，保证危险语义一致。 |
| 数据可视化 | `--viz-grid`、`--viz-bar-top`、`--viz-bar-mid`、`--viz-bar-low`、`--viz-cap`、`--viz-base` | 供音乐频谱画笔逐帧读取，使图表在不同主题下仍保持可读性。 |
| 字体 | `--sans`、`--mono` | 正文与等宽字体栈，便于标签、哈希、配置值统一呈现。 |

Token 的语义分组清晰：颜色不再散落在各组件中，而是集中在 `:root`。因此修改一个 Token 可以同时影响按钮、面板、文字、分割线、图表等多个位置。

### 关键 Token 含义
- `--bg`：应用主体背景。
- `--panel`、`--panel-2`、`--panel-3`：三层面板，用于设置面板、侧边栏、抽屉、卡片等不同容器。
- `--line`、`--line-strong`：常规描边和强调描边。
- `--text`：主要文字颜色。
- `--muted`：次要信息，如时间、辅助文案、侧边标题。
- `--accent` 到 `--accent-3`：品牌强调链，对应极光渐变的三段落。
- `--viz-*`：可视化基色链，被 JavaScript 每帧采样后生成音频频谱。

**小节来源**
- [styles_css_root_dark:1-65](file://src/styles.css#L1-L65)

## 双主题切换机制
主题切换的关键不在运行时动态修改单个元素样式，而在于为 `<html>` 添加 `data-theme` 属性，再由 CSS 选择器整体切换 Token。

暗色为默认值，即没有 `data-theme` 时使用 `:root` 的 Token。  
亮色通过 `:root[data-theme="light"]` 覆写同一组 Token，包括背景、面板、文字、描边、强调、危险以及 `--viz-*` 可视化 Token。

主题解析流程如下：

```mermaid
flowchart TD
    Start["应用启动"] --> LoadSettings["读取用户设置 ui_theme"]
    LoadSettings --> Resolve{"ui_theme 是否为 system"}
    Resolve -->|"是"| UseSystem["跟随系统 dark/light"]
    Resolve -->|"否"| UseValue["使用存储的值：dark 或 light"]
    UseValue --> ApplyDataTheme["向 <html> 写入 data-theme"]
    ApplyDataTheme --> CssSelector["CSS 选择 :root 或 :root[data-theme='light']"]
    UseSystem --> CssSelector
    CssSelector --> Tokens["Token 生效：颜色、描边、文字、可视化变量"]
```

**图示来源**
- [styles_css_theme_switch:1-65](file://src/styles.css#L1-L65)
- [app_theme_logic:304-331](file://src/App.tsx#L304-L331)

在 `App.tsx` 中：
- 初始化时根据 `settings.ui_theme` 或默认 `dark` 调用 `resolveTheme`，并把结果应用到 `html` 的 `data-theme`。
- `toggleTheme` 会计算下一个主题，把新的 `ui_theme` 保存回设置，从而让浏览器后续重新渲染时保持一致。
- 主题切换按钮通过当前 `ui_theme` 显示 Sun 或 Moon 图标，并调整提示信息。

需要注意的是，`css "color-scheme"` 也被随主题更新，这样浏览器原生输入控件可以配合系统明暗。

**小节来源**
- [styles_css_light_token:66-120](file://src/styles.css#L66-L120)
- [app_theme_logic:304-331](file://src/App.tsx#L304-L331)

## 极光品牌渐变
`--aurora` 是 Aurora 的品牌装饰色，定义为三段线性渐变：

| 段 | 色彩倾向 | 作用 |
|---|---|---|
| 第一段 | 薄荷绿 | Logo 图标、Logo 区块、主按钮、活跃导航指示条。 |
| 第二段 | 天蓝 | 渐变中轴，起到从薄荷过渡到紫的桥梁作用。 |
| 第三段 | 紫 | 渐变末端，突出科技感与辨识度。 |

设计意图是：明暗两个主题共享同一段品牌渐变的核心色阶，而把对比度差异交给 Token。也就是说，底色、文字、描边随主题变化，但品牌标志色保持稳定。

具体覆盖范围包括：
- 品牌 Logo 背景。
- 品牌拷贝文字的文字填充渐变。
- 主按钮背景。
- 导航活跃项左侧渐变指示条。
- 页眉装饰圆点等品牌装饰标记。

在亮色主题中，注释明确说明“文字/描边用深薄荷保证对比度；装饰渐变保持极光色不变”。因此新增 UI 元素应尽量复用 `var(--aurora)` 或 `var(--accent)`，而不是再次写死 `#8ff0c8` 这类具体色值。

```mermaid
graph LR
    Mint["薄荷 8ff0c8"] --> Sky["天蓝 7ea7ff"]
    Sky --> Purple["紫 8f7cff"]
    Mint --> AuroralGradient["--aurora 渐变"]
    Sky --> AuroralGradient
    Purple --> AuroralGradient
    AuroralGradient --> BrandLogo["品牌 Logo"]
    AuroralGradient --> PrimaryButton["主按钮"]
    AuroralGradient --> ActiveIndicator["活跃导航指示条"]
    AuroralGradient --> EyebrowDot["页眉装饰圆点"]
```

**图示来源**
- [styles_css_aurora_var:20-20](file://src/styles.css#L20-L20)
- [app_active_indicator:220-250](file://src/styles.css#L220-L250)
- [app_hero_dot:300-320](file://src/styles.css#L300-L320)

**小节来源**
- [styles_css_aurora_var:20-20](file://src/styles.css#L20-L20)

## 全局布局与滚动条
#### 根元素高度
`html`、`body`、`#root` 都被设置为 `height: 100%`，这使整个根容器能够撑满 WebView 高度。

#### body 布局约束
`body` 具有三项重要约束：
1. `min-width: 1080px`：这是最小可用宽度。
2. `overflow: hidden`：防止 body 自身出现滚动条，滚动交由 `.app-shell` 或其内部子容器处理。
3. 背景使用径向渐变叠加 `--bg`，在暗色下提供更丰富的氛围底色。

#### 窗口尺寸双重约束
桌面窗口的尺寸同时受 Web 层和 Tauri 层约束：
- Web 层：`body` 的 `min-width: 1080px`。
- Tauri 层：`src-tauri/tauri.conf.json` 中配置 `width: 1280`、`minWidth: 1080`、`minHeight: 680`。

这意味着界面最小宽度在两个层面都为 1080px；初始窗口宽度为 1280px，允许用户放大；最小高度为 680px。二者必须保持一致，否则可能出现“Tauri 允许缩小但 body 横向溢出”或反之的情况。

#### Shell 结构
`.app-shell` 是应用主外壳：
- `display: flex`，使侧边栏与主内容水平排列。
- `height: 100vh`，占满视口高度。
- `overflow: hidden`，把滚动限制到内容区域。

侧边栏 `.sidebar` 固定宽度 252px，右侧主内容 `.main-content` 使用 `flex: 1` 自动扩满剩余空间，垂直方向独立滚动，最大宽度 1500px 且水平居中。

```mermaid
flowchart TB
    HtmlRoot["html / body / #root<br/>height 100%"] --> AppShell[".app-shell<br/>flex 横向布局"]
    AppShell --> Sidebar[".sidebar<br/>252px"]
    AppShell --> MainContent[".main-content<br/>flex: 1, overflow-y auto"]
    MainContent --> Topbar[".topbar"]
    MainContent --> PageStack[".page-stack"]
    PageStack --> Cards["卡片、列表、表格等页面块"]
```

**图示来源**
- [styles_css_global_layout:66-140](file://src/styles.css#L66-L140)
- [styles_css_shell:140-180](file://src/styles.css#L140-L180)
- [tauri_window_config:12-22](file://src-tauri/tauri.conf.json#L12-L22)

**小节来源**
- [styles_css_body:66-95](file://src/styles.css#L66-L95)
- [styles_css_app_shell:140-180](file://src/styles.css#L140-L180)
- [tauri_conf_json_window:12-22](file://src-tauri/tauri.conf.json#L12-L22)

## 通用交互约定
#### 按钮禁用态
全局 `button` 规则设置了通用行为：
- `cursor: pointer`
- `border: 0`
- `color: inherit`

`button:disabled` 的规则统一为：
- `cursor: not-allowed`
- `opacity: 0.45`

因此不需要在每个按钮类上重复实现禁用外观。

#### 滚动条定制
WebKit 滚动条被全局定制：
- 轨道透明。
- 滑块宽和高为 10px。
- 滑块默认色与 hover 色不同，hover 时会变亮。
- 圆角和 `background-clip: padding-box` 使滑块边缘更柔和。

#### Flex 布局断言
多处组件采用固定 Flex 行为作为“断言”：
- `.account-card` 使用 `display: flex; align-items: center; gap: 10px`。
- `.side-button` 使用 `align-items: center; gap: 11px`。
- `.pill` 使用 `inline-flex; align-items: center; gap: 5px`。
- `.instance-select`、`.icon-button`、`.ghost-button`、`.primary-button` 等均以 Flex 对齐内容与图标。

这些约定确保图标、文字、标签的对齐风格一致，减少组件内部自行处理对齐逻辑的成本。

#### 其他通用交互细节
- 侧边按钮 hover 时背景变为 `var(--panel-2)`，活跃时变为高亮。
- `.pill.accent`、`.pill.mini` 等胶囊类提供轻量标签。
- `.hero-card`、`.notice`、`.region-banner` 使用带圆角的容器加边框，提高信息层级感。

**小节来源**
- [styles_css_button_disabled:88-95](file://src/styles.css#L88-L95)
- [styles_css_scrollbar:97-119](file://src/styles.css#L97-L119)
- [styles_css_side_button:210-250](file://src/styles.css#L210-L250)
- [styles_css_pill_and_account:320-420](file://src/styles.css#L320-L420)
- [styles_css_hero_notice:450-520](file://src/styles.css#L450-L520)

## 内嵌通用组件的组织形式与 Props 契约
`App.tsx` 并未按单文件组件目录组织，而是把多个函数式组件定义在该文件中，并以“类型 + 纯函数组件 + 小工具函数”的方式管理。这属于“内嵌通用组件”模式：组件与视图数据定义共存于单一大型文件，便于快速维护，但也要求明确的命名与 Props 约定。

#### 类型先行的组织方式
文件顶部集中导出 TypeScript 类型，例如：
- `Instance`
- `LoaderInfo`
- `DiscoverItem`
- `ResourceVersion`
- `ResourceFile`
- `UpdateProgress`
- `AppSettings`
- `AccountView`
- `DeviceCode`
- `PollResult`

组件通过这些类型表达 Props 与状态，而不把后端字段名写成任意 string。这样即使 `App.tsx` 很大，组件的职责边界仍可以通过类型看出。

#### 常见内嵌组件类别
- **卡片类**：`hero-card`、`instance-card`、`account-card`、`settings-card`、`resource-row`、`detail-drawer`。这些类名多集中在 `styles.css` 中，组件则负责渲染数据和交互。
- **按钮类**：`primary-button`、`ghost-button`、`text-button`、`icon-button`、`danger-button`、`load-more`。
- **表单类**：`instance-select`、账号与设置相关的输入框、密码显隐按钮、搜索输入、地区 banner。
- **导航类**：侧边栏 `.sidebar`、导航按钮 `.side-button`、账户卡片、底部工具区。
- **数据展示类**：资源列表、实例列表、加载器目录、下载进度、版本信息。

#### 典型 Props 契约建议
由于组件大多以 JSX 片段形式出现在 `App.tsx` 内部，推荐按以下思路定义 Props：

| 组件类别 | Props 应包含的字段 | 职责 |
|---|---|---|
| 卡片 | `key`、`title`、`description`、`extra`、`actions`、`onClick` | 展示结构化数据并提供统一点击扩展点。 |
| 列表项 | `key`、`item`、`onAction`、`highlight` | 接收标准化 item 对象，暴露动作回调，而非直接修改 state。 |
| 按钮 | `variant`、`label`、`icon`、`loading`、`disabled`、`onClick` | 统一尺寸、禁用态和事件。 |
| 输入框 | `value`、`placeholder`、`onChange`、`disabled` | 单向数据流，外部持有 value。 |
| 面板 | `title`、`children`、`visible`、`close` | 控制面板显示与关闭。 |
| 资源行 | `name`、`version`、`downloadCount`、`url` | 描述一个可下载资源。 |
| 仪表盘/概览 | `stats`、`charts` | 只负责展示，图表数据来自外部 state。 |

#### 图标与品牌资源
`App.tsx` 引入大量 lucide-react 图标，并用 `type Icon = typeof Boxes` 做统一类型。按钮与标签通常按 `{ icon: Icon }[]` 形式传递图标元数据，而不是直接写 `<Svg />`。这与 `styles.css` 中的品牌 Token 共同构成“图标 + 品牌色”的组件契约。

#### 视图与常量
文件还集中定义了 View 类型枚举、`resourceKinds`、`loaderEntries`、`loaderOptions`、`sortOptions`、`kindLabels` 等映射表。这些数据被下拉选项、筛选器和标签组件共用，避免重复硬编码。

```mermaid
classDiagram
    class Instance {
        +string id
        +string name
        +string minecraft_version
        +string loader
        +number memory_mb
        +string state
        +number created_at
    }

    class ResourceVersion {
        +string id
        +string name
        +string version_number
        +string[] game_versions
        +string[] loaders
        +ResourceFile[] files
    }

    class ResourceFile {
        +string filename
        +string url
        +boolean primary
        +number size
        +object hashes
    }

    class DiscoverItem {
        +string source
        +string slug
        +string name
        +number downloads
        +string updated
        +string[] categories
        +string[] loaders
        +string kind
    }

    class AppSettings {
        +string proxy
        +boolean sakura_enabled
        +string download_source
        +string ui_theme
        +number window_width
        +number window_height
    }

    class AppComponents {
        +cardRenderer(item)
        +listRenderer(items)
        +buttonRenderer(props)
        +inputRenderer(value)
        +panelRenderer(visible)
    }

    AppComponents --> Instance : "使用"
    AppComponents --> ResourceVersion : "使用"
    AppComponents --> ResourceFile : "使用"
    AppComponents --> DiscoverItem : "使用"
    AppComponents --> AppSettings : "读取 theme 与窗口设置"
```

**图示来源**
- [api_ts_types:1-200](file://src/api.ts#L1-L200)
- [app_tsx_imports:1-130](file://src/App.tsx#L1-L130)

**小节来源**
- [app_tsx_types_and_constants:1-130](file://src/App.tsx#L1-L130)
- [api_ts_model:1-200](file://src/api.ts#L1-L200)

## 依赖关系分析
从模块层面看，前端依赖顺序如下：

- `index.html` 引入 `/src/main.tsx`。
- `main.tsx` 引入 `App` 和 `styles.css`。
- `App.tsx` 引入 Tauri 事件 API、Webview API 和 `./api`。
- `App.tsx` 通过 `saveSettings({ ...settings, ui_theme })` 持久化主题选择，从而让 `data-theme` 跨会话生效。
- `styles.css` 被全局注入，作用于所有组件。

```mermaid
flowchart LR
    IndexHtml["index.html"] --> MainTs["main.tsx"]
    MainTs --> StylesCss["styles.css"]
    MainTs --> AppTs["App.tsx"]
    AppTs --> ApiTs["api.ts"]
    AppTs --> TauriEvents["@tauri-apps/event"]
    AppTs --> TauriWebview["@tauri-apps/webview"]
    AppTs --> SettingsApi["保存 settings.ui_theme"]
    SettingsApi --> ThemeToken[":root / [data-theme]"]
```

**图示来源**
- [main_tsx:1-10](file://src/main.tsx#L1-L10)
- [app_tsx_theme_flow:304-331](file://src/App.tsx#L304-L331)
- [styles_css_tokens:1-65](file://src/styles.css#L1-L65)

**小节来源**
- [index_html:1-13](file://index.html#L1-L13)
- [main_tsx:1-10](file://src/main.tsx#L1-L10)
- [app_tsx_theme_flow:304-331](file://src/App.tsx#L304-L331)

## 扩展新主题的实操步骤
若要增加新的主题，或者调整现有明暗主题，请按以下顺序操作：

1. **确认主题触发方式**  
   当前主题通过 `html` 的 `data-theme` 属性切换。`App.tsx` 中的 `resolveTheme` 与 `toggleTheme` 负责解析和保存 `ui_theme`。

2. **在 `styles.css` 中补充或覆写 Token**  
   - 若在暗色基础上扩展，可在 `:root` 中新增 `--new-theme-*` Token。
   - 若新建亮色主题，可新增 `:root[data-theme="your-theme"]` 覆写需要变化的 Token。
   - 涉及可视化时，必须同步更新对应的 `--viz-*` 变量。
   - 涉及文字可读性时，优先调整 `--text`、`--muted`、`--panel`、`--line`，而不是逐个组件覆盖颜色。

3. **在 `App.tsx` 中接入主题名称**  
   - 在设置项中注册新主题字符串，例如 `"dark"`、`"light"` 或自定义主题键。
   - 在 `resolveTheme` 返回分支中加入新主题。
   - 保存时把新主题写入 `settings.ui_theme`。

4. **更新主题切换 UI**  
   主题切换按钮的 `onClick` 与提示文案都基于 `ui_theme` 判定，新增主题后需确认切换逻辑不会抛错，并保留 `data-theme` 写法。

5. **验证布局与对比度**  
   由于 `body min-width: 1080px` 和 `tauri.conf.json` 的 `minWidth`、`minHeight` 存在双重约束，新增主题后应在 1080px、1280px、全屏等尺寸下检查：
   - 是否有横向滚动。
   - 文字与背景是否满足可读性。
   - `--aurora` 和品牌装饰是否仍然符合预期。
   - `::-webkit-scrollbar` 与新背景色是否对比足够。

```mermaid
sequenceDiagram
    participant User as "用户"
    participant App as "App.tsx"
    participant Settings as "settings.ui_theme"
    participant Html as "html data-theme"
    participant Css as "styles.css :root / [data-theme]"
    participant Component as "UI 组件"

    User->>App: "点击主题切换"
    App->>App: "计算 next 主题"
    App->>Settings: "保存 new ui_theme"
    App->>Html: "写入 data-theme"
    Html->>Css: "激活对应 token 选择器"
    Css-->>Component: "var(--token) 新取值"
    Component-->>User: "界面按新主题重绘"
```

**图示来源**
- [app_tsx_toggle:329-331](file://src/App.tsx#L329-L331)
- [styles_css_theme_selectors:1-65](file://src/styles.css#L1-L65)

**小节来源**
- [app_tsx_theme_logic:304-331](file://src/App.tsx#L304-L331)
- [styles_css_theme_selectors:1-120](file://src/styles.css#L1-L120)
- [tauri_conf_json_window:12-22](file://src-tauri/tauri.conf.json#L12-L22)

## 常见问题排查
#### 问题一：切换主题后某些组件未变
可能原因：
- 组件直接使用硬编码颜色，而没有使用 `var(--token)`。
- 新增 Token 但没有在 `:root[data-theme="light"]` 中覆写。
- 可视化相关组件读取的是 `--viz-*`，漏改了对应光柱、网格、底座变量。

处理方式：
优先在 Token 层面修复；再检查组件中是否存在例外颜色。

#### 问题二：窗口宽度小于 1080px 出现横向滚动
原因通常是：
- `styles.css` 中 `body` 有 `min-width: 1080px`。
- `tauri.conf.json` 中 `minWidth` 与 `width` 不一致。
- 某个卡片或列表使用了固定像素宽度而未参与 flex 自适应。

处理方式：
把 `minWidth` 与 `min-height` 与前端最小宽高约定对齐，并检查局部容器的绝对宽度。

#### 问题三：滚动条在新背景下不可见
滚动条 Thumb 颜色是固定浅色/深色，如果面板背景与其对比不足，会导致滚动条难以察觉。

处理方式：
调整 `::-webkit-scrollbar-thumb` 与 `::-webkit-scrollbar-thumb:hover` 的颜色，使其既与 `--panel`、`--bg` 区分开，又不过于突兀。

#### 问题四：音乐频谱色与主题不一致
频谱画笔每帧从 `getComputedStyle` 读取 `--viz-*`，如果新增主题但未覆盖所有 `--viz-*`，可能出现频谱某一列颜色异常。

处理方式：
完整复制 `:root` 中的全部 `--viz-*` 到亮色主题，并确保透明度与原主题可读性等级一致。

#### 问题五：按钮禁用态表现不一致
因为 `button:disabled` 有全局 `opacity: 0.45`，如果某个自定义按钮未使用 `button` 元素，而是使用 `div`，则该规则无效。

处理方式：
对非 `button` 的可交互元素复用 `opacity: 0.45` 并添加 `pointer-events: none` 的禁用态语义。

**小节来源**
- [styles_css_button_disabled:88-95](file://src/styles.css#L88-L95)
- [styles_css_scrollbar:97-119](file://src/styles.css#L97-L119)
- [styles_css_body_min_width:66-95](file://src/styles.css#L66-L95)

## 结论
Aurora Launcher 的前端样式体系以 `styles.css` 中的 CSS 自定义属性为核心：  
- 暗色主题为默认值；  
- `:root[data-theme="light"]` 仅覆写 Token，不改变 Token 名称；  
- `--aurora` 三段极光渐变贯穿品牌标识；  
- `body min-width: 1080px` 与 `tauri.conf.json` 的 `minWidth`、`minHeight` 共同约束最小窗口；  
- 按钮禁用态、滚动条、Flex 对齐与 Token 使用构成统一的交互约定；  
- `App.tsx` 的“内嵌通用组件”通过类型先行、Props 契约和统一 Button/Card/List/Panel 类名，在大文件中维持可扩展的结构。

遵循本文件的 Token 分类、主题覆盖流程、布局约束和内嵌组件 Props 约定，可以在不破坏既有视觉语义的前提下，扩展新功能、优化兼容性，并为将来拆分为更细粒度组件文件预留接口。