## 1. 采用的系统与工具

- **运行时**：React 19（`react` / `react-dom`）+ TypeScript，由 Vite 6 (`@vitejs/plugin-react`) 编译打包。
- **图标**：`lucide-react` (^0.468.0) 作为唯一图标来源。无 CSS-in-JS、无组件库 UI Kit。
- **样式载体**：单一全局 CSS 文件 `src/styles.css`（约 3000 行），被 `index.html` → `src/main.tsx` → `App.tsx` 链式引入。
- **构建链**：`package.json` 的 `build` 脚本为 `node node_modules/typescript/bin/tsc --noEmit && node node_modules/vite/bin/vite.js build`，`vite.config.ts` 中仅启用 `@vitejs/plugin-react`，无 SCSS/Sass、PostCSS、Tailwind 插件配置（见 `devDependencies` 中未出现 `sass`、`postcss`、`tailwindcss`）。

## 2. 关键文件

| 文件 | 作用 |
| --- | --- |
| `package.json` | 依赖与构建脚本，声明 `react`、`lucide-react` 以及 `@vitejs/plugin-react` |
| `src/styles.css` | 主题 token、重置、全局布局、侧边栏、品牌区、滚动条、抽屉、动画与响应式规则的全部集合 |
| `index.html` | 应用入口，挂载 `#root` |
| `src/main.tsx` / `App.tsx` | React 渲染入口（样式由 CSS 承担，JSX 仅注入类名） |
| `vite.config.ts` | Vite 基础配置（开发端口 `1420`、忽略 `src-tauri/**` 热重载） |
| `tauri.conf.json` / `src-tauri/tauri.cn.conf.json` | Tauri 窗口尺寸参数（最小宽度、高度等约束来自 Rust 侧） |
| `scripts/generate-icons.mjs` | 生成图标资源，与 `lucide-react` 对应 |

## 3. 架构与约定

### 3.1 主题体系：纯 CSS 变量（Custom Properties）

`styles.css` 顶部以 `:root` 定义暗色主题的全部 token，再以 `:root[data-theme="light"]` 覆写同一组变量实现亮色主题。设计意图在注释中明确写出：「极光签名渐变：薄荷 → 天蓝 → 紫。暗亮两主题共用同一套品牌装饰色，差异只体现在底色/文字/描边 token 上」。Token 分类覆盖：

- 背景层级：`--bg`、`--panel`、`--panel-2`、`--panel-3`
- 分割线：`--line`、`--line-strong`
- 文本：`--text-2`、`--text`、`--muted`、`--muted-2`
- 强调色：`--accent`、`--accent-2`、`--accent-3`、`--danger`
- 品牌渐变色块：`--aurora = linear-gradient(120deg, #8ff0c8, #7ea7ff 55%, #8f7cff)`
- 音乐频谱可视化配色：`--viz-grid` / `--viz-bar-top/mid/low/cap/base`
- 字体族：`--sans`（Segoe UI Variable Display）、`--mono`（Cascadia Mono）

所有组件通过 `var(--xxx)` 引用上述 token，不出现硬编码颜色值。主题切换时，宿主代码只需给根节点设置 `[data-theme="light"]` 即可。该变量引用累计约 162 处（grep 统计确认同一变量被重复引用，未见散乱的色字面值。）

### 3.2 布局骨架

`styles.css` 内定义了应用的宏观布局语义类：

- `.app-shell`：flex 100vh 全屏容器
- `.sidebar`：固定宽 252px 的可滚动左侧导航栏，带毛玻璃 `backdrop-filter: blur(12px)`
- `.brand` / `.brand-mark` / `.brand-copy`：品牌区 Logo + Aurora 渐变文字
- sakura 背景层 `.sakura-layer`、遮罩 `.sakura-shade`，配合父级 `.with-sakura` 对 `.filter-panel`、`.resource-row`、`.detail-drawer`、`.settings-card`、`.hero-card`、`.instance-card` 统一施加 `rgba(13,19,33,0.86)` + `backdrop-filter: blur(9px)` 的磨砂卡片效果

### 3.3 全局 Reset 与浏览器细节

- `* { box-sizing: border-box; }`
- `html,body,#root { height: 100%; }`，`body` 设置 `min-width: 1080px` 并裁剪溢出
- 统一 `button`/`input`/`select { font: inherit; }`，`button` 默认无边框继承 `color`，`disabled` 时 opacity 0.45
- 定制 `-webkit-scrollbar`：轨道透明、圆角 thumb、hover 加深 `#3b4a6a`
- 根元素 `color-scheme: dark`，亮色主题下切换为 `color-scheme: light`

### 3.4 动画与响应式

与上一版相比，当前 `styles.css` 实际包含以下曾被遗漏的细节：

- **`@keyframes` 存在**：除 hover 过渡外，还定义了 `pulse`（第 601 行）、`spin`（第 1641 行）、`mpLed`（第 2324 行）、`mpSpin`（第 2333 行）、`clearPulse`（第 2989 行）、`ctxIn`（第 2996 行）等关键帧；动态视觉效果主要依赖这些关键帧而非 JS 驱动。
- **媒体查询存在**：定义了 `@media (max-width: 1250px) { ... }` 与 `@media (max-width:1080px){.music-grid{grid-template-columns:1fr}}`，用于音乐网格列数调整与较大断点的布局收缩——这与早期“未发现媒体查询”的判断不一致，应以当前源码为准。
- **设计决策**：动画集中在同一个 CSS 文件中，未做分层；响应式只针对桌面启动器窗口的两种断点（~1250px、~1080px）做微调，不做移动端适配。

### 3.5 与设计语言的协作方式

- **颜色**：完全走 CSS 变量，JS 侧仅读取 `getComputedStyle`（用于音乐频谱画笔），不修改样式。
- **图标**：统一使用 `lucide-react` 导入，组件中以函数调用形式 `<Icon />` 插入，无 SVG sprite 或自绘路径。
- **断点/响应式**：以 `min-width: 1080px` + fixed `.sidebar` 宽度过渡为主，辅以两个 `@media` 做局部回退。

## 4. 已验证的约定与约束

- **样式组织**：当前仓库所有样式集中在 `src/styles.css` 一个文件中（已扫描根目录下的所有 `.css` 文件，无其他 CSS/SCSS 源文件）。不存在按组件拆分样式的模式。
- **命名**：使用原生 CSS 类（BEM 风格缩写，如 `.filter-panel`、`.detail-drawer`），不是 CSS Modules / JSX className 对象，也不是 Tailwind 原子类。
- **主题开关**：通过给文档根节点添加 `data-theme="light"` 这一特性来选择亮色主题（样式表依据 `:root[data-theme="light"]` 生效）。
- **颜色约束**：所有视觉颜色应取自 `--bg` / `--panel` / `--panel-2` / `--panel-3` / `--line` / `--line-strong` / `--muted` / `--muted-2` / `--text-2` / `--text` / `--accent` / `--accent-2` / `--accent-3` / `--danger` 这一组 token，避免在组件内写死色值。
- **品牌色**：品牌装饰色集中放在 `--aurora` 渐变色块中，亮/暗主题共用其 RGB 值，保证 Aurora 品牌标识一致。
- **图标来源**：统一从 `lucide-react` 按需导入，不使用第三方图标包或内联 SVG。
- **构建**：样式经由 Vite 默认 CSS 处理管线原样编译输出，`package.json` 的 dev/prod 脚本中均无 PostCSS/TS 样式转换步骤。
- **Tauri 窗口限制**：`tauri.conf.json` 与 `src-tauri/tauri.cn.conf.json` 各自定义 `width`/`height`/`minWidth` 等参数，作为前端可见区域的最小物理边界（非 CSS 层面）。
- **动画**：所有关键帧定义集中在 `src/styles.css` 内部，无外部 animation 依赖；视觉动态同时使用 `transition`（hover 状态）与 `@keyframes` 完成。

总体评估：这是一个**小型、轻量的单文件 CSS 方案**——用 CSS 自定义属性驱动双主题、Lucide 图标作为唯一图标源、Vite+React 提供运行环境，没有引入 Tailwind、Styled Components、CSS Modules 等中等规模样式工程化能力；适用于桌面端启动器这类固定尺寸、主题切换为主的 React 前缀场景。当前样式文件比上次评估更“厚实”：内置若干 `@keyframes` 与两处 `@media`，但仍保持单文件集中管理、零 CSS 预处理器的轻量形态。