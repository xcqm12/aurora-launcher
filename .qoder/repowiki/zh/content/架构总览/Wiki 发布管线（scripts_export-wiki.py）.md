# Wiki 发布管线（scripts/export-wiki.py）

<cite>
**本文引用的文件**
- [scripts/export-wiki.py](file://scripts/export-wiki.py)
- [docs/wiki/README.md](file://docs/wiki/README.md)
</cite>

## 目录

1. [引言](#引言)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [详细组件分析](#详细组件分析)
6. [输入源与输出产物](#输入源与输出产物)
7. [链接与锚点修正规则](#链接与锚点修正规则)
8. [依赖关系分析](#依赖关系分析)
9. [性能考虑](#性能考虑)
10. [故障排查指南](#故障排查指南)
11. [结论](#结论)

## 引言

`scripts/export-wiki.py` 是 Aurora Launcher 仓库中的 **Wiki 发布管线**。它的职责很集中：把由 RepoWiki 生成的中文 Markdown 文档从受管来源同步到两个目标，并生成可直接部署的静态 Wiki 站点。

它并不直接改写源码 Wiki 内容；真正的源始终位于 `.qoder/repowiki/zh/content`。脚本只负责读取、标准化、转换为 HTML、写入文档副本与分发站资源。这样设计的好处是：**写作者只需要维护一份 RepoWiki 源**，不需要手工调整 `docs/wiki` 和 `server/distribution-site/wiki` 下的冗余文件。

脚本面向的使用者有三类：

| 角色 | 典型操作 |
|---|---|
| 文档作者 | 在 `.qoder/repowiki/zh/content` 下新增或修改 Markdown |
| 发布维护者 | 运行 `python scripts/export-wiki.py`，检查 `docs/wiki/README.md` 与 `server/distribution-site/wiki/assets/` 是否完整 |
| 站点运维 | 将 `server/distribution-site/wiki/` 部署到 `aurora.qlm.org.cn/wiki/` |

需要特别强调的是，该脚本是**增量可重建**的——每次执行都会以“先清空再重写”的策略产出完整目录树，因此可以安全地重新执行而不产生残留垃圾。

## 项目结构

管线涉及的代码与资源分布在仓库的多个位置。下图展示入口脚本与其读写的目录之间的关系。

```mermaid
graph TB
    A["scripts/export-wiki.py"] --> B[".qoder/repowiki/zh/content/*.md"]
    A --> C["docs/wiki/ 仅 Markdown 副本"]
    A --> D["server/distribution-site/wiki/ 静态页面"]
    A --> E["server/distribution-site/wiki/assets/"]
    E --> F["wiki.css"]
    E --> G["mermaid.min.js"]
    D --> H["index.html<br/>取自「项目总览」"]
```

**图表来源**
- [scripts/export-wiki.py:12-29](file://scripts/export-wiki.py#L12-L29)
- [scripts/export-wiki.py:316-341](file://scripts/export-wiki.py#L316-L341)

根路径常量全部来自 `__file__` 的父级，而不是当前工作目录，所以即使从其他目录调用脚本也不会破坏相对路径计算。这一点对持续集成环境尤其重要。

**本节来源**
- [scripts/export-wiki.py:12-29](file://scripts/export-wiki.py#L12-L29)

## 核心组件

脚本整体采用“导入常量 → 定义纯函数 → 组装 main 流程”的结构。主要逻辑可分为六个功能块。

| 功能块 | 关键名称 | 职责 |
|---|---|---|
| 路径与站点配置 | `ROOT`、`SRC`、`MD_OUT`、`SITE_OUT`、`ASSETS`、`REPO`、`BRANCH`、`SITE`、`ROOT_ORDER` | 定义输入源、两个输出目录以及导航排序 |
| Markdown 预处理 | `rewrite_md()`、`normalize_blocks()` | 修复 RepoWiki 中特殊标记，补齐列表/表格前空行 |
| 导航构建 | `nav_tree()`、`url_for()`、`github_for()`、`render_nav()` | 按一级目录分组并按 `ROOT_ORDER` 排序，生成侧栏 HTML |
| 标题与索引 | `page_title()`、`md_index()`、`md_link()` | 从文件名提取页面标题并生成 `docs/wiki/README.md` 目录索引 |
| HTML 模板 | `CSS`、`MERMAID_SCRIPT`、`page_html()` | 深色背景样式、Mermaid 渲染脚本与页面骨架 |
| 链接与锚点处理 | `fix_anchors()` | 根据去连字符后的 ID 集合回填内部 `#` 链接 |

其中 `rewrite_md()`、`normalize_blocks()`、`fix_anchors()` 是纯函数，不访问文件系统，便于测试与替换实现。

**本节来源**
- [scripts/export-wiki.py:12-29](file://scripts/export-wiki.py#L12-L29)
- [scripts/export-wiki.py:31-48](file://scripts/export-wiki.py#L31-L48)
- [scripts/export-wiki.py:50-111](file://scripts/export-wiki.py#L50-L111)
- [scripts/export-wiki.py:218-235](file://scripts/export-wiki.py#L218-L235)
- [scripts/export-wiki.py:113-200](file://scripts/export-wiki.py#L113-L200)
- [scripts/export-wiki.py:202-216](file://scripts/export-wiki.py#L202-L216)

## 架构总览

下面给出从脚本入口到最终产物的完整顺序视图。可以看到，每个 Markdown 文件都被独立转换一次，并在同一个循环里先后写出 Markdown 副本、HTML 页面和全局索引。

```mermaid
sequenceDiagram
    participant Caller as "调用方"
    participant Main as "main()"
    participant Src as "RepoWiki 源"
    participant MdOut as "docs/wiki"
    participant SiteOut as "server/distribution-site/wiki"
    participant Converter as "markdown.Markdown"

    Caller->>Main: "python scripts/export-wiki.py"
    Main->>Src: "递归扫描 *.md"
    Src-->>Main: "pages"
    loop "每页 Markdown"
        Main->>Converter: "convert(source)"
        Converter-->>Main: "body HTML"
        Main->>MdOut: "写入 .md 副本"
        Main->>SiteOut: "写入 .html 页面"
    end
    Main->>MdOut: "写入 README.md 索引"
    Main->>SiteOut: "写入 wiki.css / mermaid.min.js"
    Main->>SiteOut: "复制 index.html（项目总览）"
    SiteOut-->>Caller: "可部署静态站点"
```

**图表来源**
- [scripts/export-wiki.py:236-346](file://scripts/export-wiki.py#L236-L346)

### 页面生命周期

```mermaid
stateDiagram-v2
    [*] --> 校验源目录
    校验源目录 --> 读取Markdown : "存在 *.md"
    校验源目录 --> 异常退出 : "无源目录或无 Markdown"
    读取Markdown --> 清理旧输出
    清理旧输出 --> 转换文本
    转换文本 --> 写入Markdown副本
    写入Markdown副本 --> 生成HTML
    生成HTML --> 修正锚点
    修正锚点 --> 写出站点页面
    写出站点页面 --> 写入索引与样式
    写入索引与样式 --> 写入站点首页
    写入站点首页 --> 完成
```

这个状态图反映的是单页处理的核心阶段，而 `main()` 之外的顶层分支负责目录初始化、复制 Mermaid 资产以及生成 `index.html`。

## 详细组件分析

### 输入验证与输出清理

脚本首先判断 `SRC` 是否为目录；若不是则向标准错误输出提示信息并返回状态码 `1`。随后用 `rglob("*.md")` 收集所有 Markdown 文件，若结果为空同样返回 `1`。这种“早失败”策略可以让 CI 尽快暴露配置错误或源目录尚未被创建的问题。

输出清理有两种不同策略：

| 目标 | 清理方式 | 原因 |
|---|---|---|
| `docs/wiki` | 整个目录删除重建 | Markdown 副本必须与源完全一致 |
| `server/distribution-site/wiki` | 逐子项删除或递归子目录 | Windows 下终端句柄占用会导致整体 `rmtree` 失败，逐个处理更稳健 |

同时会为 `assets` 创建目录，确保后续写入 CSS 与 Mermaid JS 不会抛出路径错误。

**本节来源**
- [scripts/export-wiki.py:236-252](file://scripts/export-wiki.py#L236-L252)

### Markdown 预处理流水线

`rewrite_md()` 承担两处 RepoWiki 适配：

1. 把 `.git ignore` 修正为 `.gitignore`。这是一个历史遗留命名，不做修正会造成 Markdown 内代码示例无法直接复制。
2. 用正则把 `file://绝对路径(可选 #锚点)` 重写为 `../../绝对路径(可选 #锚点)`。

第 2 条规则的关键细节是：**保留原有锚点**。这意味着 `file://a/b/c.md#段名` 会变成 `../../a/b/c.md#段名`，而不是只保留前半截路径。这一点通过捕获锚点组并拼接回来实现。

紧接着，脚本去掉 `<cite>` 标签本身，但保留其内容，让 RepoWiki 的“引用文件清单”变成普通段落与列表。注释明确指出这与 GitHub 的行为一致——HTML 区块内的 Markdown 不会被再次解析，直接剥掉外层标签能得到更接近预期的显示效果。

`normalize_blocks()` 解决的是 Python-Markdown 的严格语法要求。RepoWiki 常写出如下形式：

```text
加粗小标题
- 列表项
```

而 Python-Markdown 期望列表前存在空行。该函数逐行扫描，进入围栏代码块时跳过处理，其余情况下检测“上一行是普通文本 + 本行是列表或表格”的组合，并在两者之间插入一个空行。缩进续行和表格单元格开头的 `|` 也会被识别，避免误判。

```mermaid
flowchart TD
    Start(["逐行扫描"]) --> FenceCheck{"本行是围栏?"}
    FenceCheck -->|"是"| ToggleFence["切换围栏状态"]
    FenceCheck -->|"否"| ItemCheck{"本行是列表或表格?"}
    ItemCheck -->|"否"| AppendLine["追加原行"]
    ItemCheck -->|"是"| PrevPlain{"上一行是普通文本?"}
    PrevPlain -->|"是"| InsertBlank["追加空行"]
    InsertBlank --> AppendLine
    PrevPlain -->|"否"| AppendLine
    AppendLine --> DoneEnd{"是否结束"}
    FenceToggle --> DoneEnd
    DoneEnd -->|"否"| FenceCheck
    DoneEnd -->|"是"| ReturnResult["返回合并结果"]
```

**图表来源**
- [scripts/export-wiki.py:39-48](file://scripts/export-wiki.py#L39-L48)

### 导航树与分组

`nav_tree()` 把扁平的路径集合分为两组：

- **roots**：直接位于 `SRC` 下的 Markdown，例如 `项目总览.md`。
- **groups**：处于二级及以上目录的页面，按键即一级目录名分组。

排序策略有两层：

1. 根页面优先按 `ROOT_ORDER` 列表中的出现次序排列，未出现在列表中的页面排在末尾，使用目录数量作为辅助键。
2. 分组内页面的排序条件是 `(p.stem != key, p.stem)`，也就是**同名或同名的汇总页排在分组最前面**，其余按文件名升序。这保证了某个专题的第一个 Markdown 通常就是该专题的概览页。

`url_for()` 把页面路径转成 `/wiki/...` 形式的 URL，并对非 ASCII 文件名做百分号编码，使其在浏览器地址栏和 CDN 缓存中稳定可读。`github_for()` 与站点常量一起用于生成指向源码仓库的浏览链接。

**本节来源**
- [scripts/export-wiki.py:50-111](file://scripts/export-wiki.py#L50-L111)

### HTML 模板与 Mermaid 支持

页面模板由三部分组成：

| 部分 | 变量 | 说明 |
|---|---|---|
| 文档正文 | `body` | Markdown 转换后的 HTML |
| 侧栏导航 | `nav` | 由 `render_nav()` 生成 |
| 元信息 | `title`、`uses_mermaid`、`canonical` | 标题、是否包含 Mermaid、规范链接 |

模板内嵌了完整的 CSS 变量体系，包括深底背景、半透明面板边框、强调色以及移动端自适应网格布局。当屏幕宽度小于 980px 时，侧栏会从固定定位退化为顶部块级区域。

Mermaid 的处理方式是**运行时扫描**而非编译期检测。模板引入 `/wiki/assets/mermaid.min.js`，然后在 `window.mermaid` 存在时初始化暗色主题，并通过 `querySelector('.mermaid')` 查找由脚本提前包裹过的代码容器。只有当转换结果中出现 `language-mermaid` 代码块时才注入这段脚本，减少无关 JavaScript 体积。

需要注意：Mermaid 脚本请求的是 `/wiki/assets/mermaid.min.js`，因此**分发服务器必须把 `server/distribution-site/wiki/assets` 映射为 `/wiki/assets`**。该映射属于 Web 服务器配置职责，不在脚本范围内。

**本节来源**
- [scripts/export-wiki.py:113-200](file://scripts/export-wiki.py#L113-L200)
- [scripts/export-wiki.py:253-315](file://scripts/export-wiki.py#L253-L315)

### 链接与锚点修正

这部分最容易引发线上死链，值得单独列出。

`fix_anchors()` 的实现分为三步：

1. 扫描正文中所有 `<hN id="...">`，收集已存在的标题 ID。
2. 用正则匹配 `href="#xxx"`，取出候选锚点。
3. 若锚点已经存在于 ID 集合中，或形如 `L` 开头的跳转偏移量，就直接放过。否则把候选锚点的连字符全部移除，寻找同等价的目标 ID。

RepoWiki 的 TOC 有时会输出带连字符的版本，而实际标题 ID 是由 `slugify_unicode` 生成的不带连字符的等价字符串。这条修正正是为了对齐二者。

在 `main()` 中还存在另一处链接重写：凡是站内相对链接 `href="../../` 与 `src="../../` 都会被替换为 `{blob}` 地址，原因是分发站无法提供本地源码树。这里使用的是字符串整体替换，范围覆盖整个转换后正文。

| 场景 | 输入特征 | 输出行为 |
|---|---|---|
| `file://` 引用 | `\]\(file://path\)` | 改为 `](../../path)` |
| 站内相对链接 | `href="../../`、`src="../../` | 改为 `https://github.com/{REPO}/blob/{BRANCH}/` |
| 内部 `#` 锚点 | `href="#xxx"` 且 `xxx` 不存在 | 回退为去连字符后的可用 ID |
| `#L` 跳转 | `href="#L123"` | 保持原样，不尝试修正 |

**本节来源**
- [scripts/export-wiki.py:31-38](file://scripts/export-wiki.py#L31-L38)
- [scripts/export-wiki.py:202-216](file://scripts/export-wiki.py#L202-L216)
- [scripts/export-wiki.py:278-287](file://scripts/export-wiki.py#L278-L287)

### 导出主流程

`main()` 的流程可按数据流拆成几个阶段。

#### 阶段一：准备阶段

```mermaid
flowchart TD
    Entry(["main 开始"]) --> CheckSrc{"SRC 是目录?"}
    CheckSrc -->|"否"| Fail["输出错误并返回 1"]
    CheckSrc -->|"是"| Scan["rglob 收集 *.md"]
    Scan --> HasPages{"存在页面?"}
    HasPages -->|"否"| Fail
    HasPages -->|"是"| NavTree["nav_tree 分组"]
    NavTree --> Clean["清空 MD_OUT 与 SITE_OUT"]
    Clean --> Assets["创建 SITE_OUT/assets"]
```

**图表来源**
- [scripts/export-wiki.py:236-252](file://scripts/export-wiki.py#L236-L252)

#### 阶段二：页面遍历

对每个 Markdown 文件依次执行以下动作：

1. 调用 `rewrite_md()` 得到标准文本。
2. 写入 `MD_OUT / path.relative_to(SRC)`，保持与源一致的目录层级。
3. 调用 `converter.convert(source)` 得到 HTML 正文。
4. 执行相对链接到 GitHub blob 的替换。
5. 调用 `fix_anchors()` 修正内部锚点。
6. 以 `with_suffix(".html")` 写入站点输出。
7. 把 `url_for(path)` 作为规范链接注入 `<link rel="canonical">`。

Markdown 转换器开启五个扩展：`tables`、`fenced_code`、`toc`、`sane_lists`、`attr_list`，并将 TOC slugify 设置为 `slugify_unicode`。关闭 `permalink` 意味着不会自动生成 `¶` 链接，避免与管线自行处理的锚点冲突。

值得注意的是，`converter.reset()` 在每个文件迭代开始时显式调用，因为 Python-Markdown 的实例会累计状态，跨文件复用可能导致表格或列表状态污染。

#### 阶段三：全局资源

遍历完成后，脚本写出：

| 资源 | 写入路径 | 说明 |
|---|---|---|
| `docs/wiki/README.md` | `MD_OUT / "README.md"` | 由 `md_index()` 生成 |
| `wiki.css` | `SITE_OUT / "assets" / "wiki.css"` | 内嵌 CSS 常量 |
| `mermaid.min.js` | `SITE_OUT / "assets" / "mermaid.min.js"` | 从 `ASSETS` 目录复制 |

若源 `mermaid.min.js` 缺失，脚本不会退出，而是向标准错误打印警告。这是一种容错选择：Wiki 仍然可以发布，只是图表不生效。

#### 阶段四：站点入口与「项目总览」升级适配

如果 `server/distribution-site/wiki/项目总览.html` 存在，就把它复制到 `index.html`，并把其中的规范链接从 `/wiki/项目总览.html` 替换为 `/wiki/`。这是为了让分发表根级 `/wiki/` 成为自然入口，而不是跳转到具体文件。

由于 RepoWiki 会把**「项目总览」升级为同名目录**，总览页随之变成子级 `项目总览.md`。脚本为此做了兼容：先尝试读取 `SRC / "项目总览" / "项目总览.md"`，找不到才回退到 `SRC / "项目总览.md"`。对应的站点 HTML 也按同一份 source 计算，因此 `index.html` 的 `rel="canonical"` 始终指向在线站点的 `/wiki/`，无论源结构处于升级前还是升级后。

这一兼容性带来的副作用是：站点 `index.html` 的输出文件名取决于源中「项目总览」的实际形态。当它是目录时，`overview_source.relative_to(SRC)` 会得到 `项目总览/index.html`；当它仍是平面文件时，则得到 `项目总览.html`。两条分支共用同一套替换逻辑，因此不会引入新的路径差异。

**本节来源**
- [scripts/export-wiki.py:302-341](file://scripts/export-wiki.py#L302-L341)

## 输入源与输出产物

### 输入

| 输入项 | 路径 | 是否必填 |
|---|---|---|
| RepoWiki 中文源 | `.qoder/repowiki/zh/content` | 是，否则退出码为 1 |
| Markdown 文件 | 源目录下任意层级 | 至少一个，否则退出码为 1 |
| Mermaid 库 | `server/distribution-site/wiki-assets/mermaid.min.js` | 否，缺失时仅告警 |
| Python 依赖 | `markdown` | 是，需启用白名单内的扩展 |

### 输出

| 输出项 | 路径 | 用途 |
|---|---|---|
| Markdown 副本 | `docs/wiki` | 提交到 Git，与在线站点同源 |
| 静态页面 | `server/distribution-site/wiki` | 部署到 `aurora.qlm.org.cn/wiki/` |
| 站点样式 | `server/distribution-site/wiki/assets/wiki.css` | 页面视觉 |
| 图表引擎 | `server/distribution-site/wiki/assets/mermaid.min.js` | 按需加载 |
| 站点首页 | `server/distribution-site/wiki/index.html` | 源自“项目总览” |
| 仓库目录索引 | `docs/wiki/README.md` | 手动编辑时的快速入口 |

### 与 `docs/wiki/README.md` 的关系

`docs/wiki/README.md` 不是手写维护的权威目录，而是由 `md_index()` 自动生成的副本。它在每次导出时被覆盖，并以“快速入口”和“专题”两段列出所有顶层页面与分组内页面，同时在尾部附加一行提示：**本文档为只读副本，改动应回到 `.qoder/repowiki/zh/content` 后运行导出脚本**。

仓库中的实际 `docs/wiki/README.md` 展示了当前的分组结构与链接形态，包括 `%E5%...` 之类的 UTF-8 编码片段。这些编码由 `md_link()` 的 `quote(..., safe="/")` 在运行时生成，人工编写相同结构时可以参考该文件。

| 方面 | 责任归属 |
|---|---|
| 页面内容与层级 | `.qoder/repowiki/zh/content` |
| 分组与排序 | 脚本按一级目录与 `ROOT_ORDER` 推断 |
| 链接格式 | 导出脚本统一规范化 |
| 人类可读导航 | `docs/wiki/README.md` |

**本节来源**
- [scripts/export-wiki.py:50-111](file://scripts/export-wiki.py#L50-L111)
- [scripts/export-wiki.py:218-235](file://scripts/export-wiki.py#L218-L235)
- [docs/wiki/README.md](file://docs/wiki/README.md)

## 链接与锚点修正规则

本节把所有链接改写规则汇总为一张决策表，便于在排查线上死链时快速对照。

| 规则编号 | 输入片段 | 触发条件 | 输出 |
|---|---|---|---|
| R1 | `](file:///a/b.md#t)` | `FILE_LINK` 匹配 | `](../../a/b.md#t)` |
| R2 | `](file://a/b.md)` | `FILE_LINK` 匹配 | `](../../a/b.md)` |
| R3 | `href="../../x"` | 正文替换阶段 | `href="{blob}/x"` |
| R4 | `src="../../x"` | 正文替换阶段 | `src="{blob}/x"` |
| R5 | `href="#项目-结构"` | 锚点修正，ID 集合中存在无连字符版本 | `href="#项目结构"` |
| R6 | `href="#L1234"` | 锚点修正 | 保持不变 |
| R7 | `href="#未知"` | 锚点修正，找不到等价 ID | 保持原样，可能形成死链 |

R3 和 R4 会无条件替换正文中所有匹配项。因此如果某篇文档确实希望引用仓库外的同级静态资源，应该改用 `/wiki/...` 这类站点路径，以避免被替换为 GitHub 地址。

### 内部锚点回填算法

`fix_anchors()` 的判定顺序决定了最终的稳定性：

```mermaid
flowchart TD
    A["收集所有 hN 元素 id"] --> B["扫描 href=#xxx"]
    B --> C{"候选已在 ID 集合?"}
    C -->|"是"| Keep["保持原样"]
    C -->|"否"| D{"以 L 开头?"}
    D -->|"是"| Keep
    D -->|"否"| E["去除连字符"]
    E --> F{"找到等价 ID?"}
    F -->|"是"| Replace["回填候选 ID"]
    F -->|"否"| Keep
```

**图表来源**
- [scripts/export-wiki.py:202-216](file://scripts/export-wiki.py#L202-L216)

该算法的时间复杂度为 **O(n × m)**，其中 n 是内部 `#` 链接数量，m 是唯一标题 ID 数量。对于 Wiki 规模而言这两个值都很小，不会造成明显开销。

**本节来源**
- [scripts/export-wiki.py:31-48](file://scripts/export-wiki.py#L31-L48)
- [scripts/export-wiki.py:202-216](file://scripts/export-wiki.py#L202-L216)
- [scripts/export-wiki.py:278-287](file://scripts/export-wiki.py#L278-L287)

## 依赖关系分析

### 模块级依赖

```mermaid
graph LR
    Script["export-wiki.py"] --> Pathlib["pathlib.Path"]
    Script --> Regex["re"]
    Script --> Shutil["shutil"]
    Script --> Stdio["sys"]
    Script --> Html["html"]
    Script --> Url["urllib.parse.quote"]
    Script --> Markdown["markdown.Markdown"]
    Markdown --> Toc["markdown.extensions.toc"]
```

| 依赖 | 用途 |
|---|---|
| `markdown` | 将 Markdown 转为 HTML5 |
| `markdown.extensions.toc` | 生成 slug ID |
| `pathlib` | 路径拼接与相对关系计算 |
| `shutil` | 批量删除与文件复制 |
| `re` | 三类正则模式 |
| `html` | 页面标题与导航文本转义 |

唯一的外部运行时依赖是 `markdown`。脚本头注释明确要求安装 `pip install markdown`，且只能使用 `extensions` 白名单中的官方扩展。目前白名单为 `tables`、`fenced_code`、`toc`、`sane_lists`、`attr_list`。

### 包间耦合

脚本与仓库其他部分的耦合面集中在三个路径常量上：

- `.qoder/repowiki/zh/content` —— 只读输入
- `docs/wiki` —— 写入，供 Git 跟踪
- `server/distribution-site/wiki*` —— 写入，供部署

除此之外没有运行时反向依赖。脚本不会调用 Tauri、Python 服务端脚本或 Node 工具，这使得它可以安全地在任何安装了 Python 和 `markdown` 的环境中执行。

```mermaid
graph TB
    Export["scripts/export-wiki.py"] --> RepoWiki[[".qoder/repowiki/zh/content"]]
    Export --> DocsWiki["docs/wiki"]
    Export --> WikiSite["server/distribution-site/wiki"]
    WikiSite --> Assets["wiki.css + mermaid.min.js"]
    WikiSite --> Index["index.html"]
    RepoWiki -. "不应由本脚本改写" .-> ManualDocs["人工维护的内容"]
```

**图表来源**
- [scripts/export-wiki.py:12-29](file://scripts/export-wiki.py#L12-L29)
- [scripts/export-wiki.py:236-346](file://scripts/export-wiki.py#L236-L346)

**本节来源**
- [scripts/export-wiki.py:1-33](file://scripts/export-wiki.py#L1-L33)
- [scripts/export-wiki.py:236-346](file://scripts/export-wiki.py#L236-L346)

## 性能考虑

脚本的计算密集型部分集中在 Markdown 转换环节。由于每个文件只转换一次，整体时间主要由磁盘读写和 `markdown` 包的 C 加速能力决定，Python 循环本身的开销可以忽略。

| 关注点 | 现状 | 影响 |
|---|---|---|
| 转换器复用 | 每个文件调用 `reset()` | 正确隔离上下文，避免累积状态 |
| 文件写入 | 单个页面无缓冲 | 页面数量有限，内存压力低 |
| CSS/JS 拷贝 | `copyfile` | 一次性拷贝，不压缩也不缓存比较 |
| 锚点匹配 | O(n × m) 搜索 | Wiki 规模下可忽略 |
| 网络 IO | 无外部请求 | 导出过程可离线执行 |

优化建议：

1. **增加 Mermaid JS 版本哈希检查**：目前每次导出都无条件复制 `mermaid.min.js`。可在写入前比较文件大小与哈希，仅在变化时写入，减少部署带宽。
2. **并行转换**：若未来 Wiki 页面超过数百页，可考虑 `concurrent.futures` 并行执行 `convert()`。需注意 `markdown` 实例不能跨线程共享，必须在进程或线程内局部创建。
3. **增量导出**：当前策略总是全量重建，适合小型仓库；大规模场景可根据源文件修改时间跳过未变更页面。
4. **输出差异确认**：可在成功后额外统计 `docs/wiki` 与 `server/distribution-site/wiki` 的文件数，便于 CI 检测导出是否丢失页面。

**本节来源**
- [scripts/export-wiki.py:236-346](file://scripts/export-wiki.py#L236-L346)

## 故障排查指南

### 常见错误与原因

| 现象 | 可能原因 | 处理方案 |
|---|---|---|
| 输出“找不到 RepoWiki 源目录” | `.qoder/repowiki/zh/content` 不存在或未初始化 | 先运行 RepoWiki 生成流程，再执行导出脚本 |
| 输出“源目录没有 Markdown 文件” | 源目录为空或文件后缀不是 `.md` | 检查源内容是否正确落地 |
| 缺少 `markdown` 模块 | 未执行 `pip install markdown` | 安装依赖后再运行 |
| 在线图表不渲染 | `server/distribution-site/wiki-assets/mermaid.min.js` 缺失 | 放置对应版本的 Min 文件到该路径 |
| 图表报错但未报错退出 | 脚本对 Mermaid 初始化错误做了静默捕获 | 检查控制台与 `/wiki/assets/mermaid.min.js` 加载状态 |
| 点击内部 `#` 链接跳到页面顶部 | 目标标题 ID 不存在，也未找到等价连字符匹配 | 补全标题或在 Markdown 中使用 `id=` 属性声明固定 ID |
| 站内链接跳到 GitHub 而不是本站 | 相对链接以 `../../` 开头，已被替换 | 改用站点 URL 或使用其它相对前缀 |
| 桌面端侧栏重叠或溢出 | 视口小于自适应断点 | 滚动查看，或在宽屏设备打开 |
| 某些列表与上文粘连 | `normalize_blocks()` 未识别复杂前导符号 | 补充 `LIST_LINE` 正则，或手动在前加空行 |
| 站点 `index.html` 内容为空 | 「项目总览」既不是目录也不是平面文件，或源未被导出为站点页面 | 确认 `.qoder/repowiki/zh/content` 下存在 `项目总览/项目总览.md` 或 `项目总览.md` |

### 调试步骤

1. 在脚本入口处打印 `SRC` 真实路径，确认它指向预期仓库。
2. 检查 `SRC.rglob("*.md")` 返回的数量是否与 `.qoder/repowiki/zh/content` 下 Markdown 总数一致。
3. 对比 `docs/wiki` 与 `server/distribution-site/wiki` 的页面路径，确认两者层级完全对应。
4. 观察标准错误输出中的 `警告：缺少 ...` 提示，确认 Mermaid 资源就位。
5. 在浏览器中检查 `rel="canonical"` 是否指向 `/wiki/` 入口或对应页面。
6. 打开开发者工具的 Network 面板，确认 `/wiki/assets/wiki.css` 和 `/wiki/assets/mermaid.min.js` 均返回 200。
7. 检查站点根 `index.html` 是否存在，并注意其在源为目录时的落盘路径仍为 `server/distribution-site/wiki/index.html`。

### 输出日志约定

| 输出通道 | 内容 |
|---|---|
| 标准输出 | 成功导出计数，形如“已导出 N 页 -> ...” |
| 标准错误 | 源目录不可用、无 Markdown、Mermaid 缺失 |
| 页面控制台 | Mermaid 初始化失败的 catch 分支默认不输出 |

遵循该约定可以快速区分“导出失败”与“渲染降级”两类问题。

**本节来源**
- [scripts/export-wiki.py:236-346](file://scripts/export-wiki.py#L236-L346)

## 结论

`scripts/export-wiki.py` 是一个边界清晰、职责单一的文档发布管道。它把“写一份、生两份”的需求收敛到单个可重复执行的脚本中：

- 唯一的真相源是 `.qoder/repowiki/zh/content`。
- `docs/wiki` 产出与仓库一同提交的 Markdown 副本，其中 `file://` 引用被改写为 `../../` 相对链接。
- `server/distribution-site/wiki` 产出可直接部署的静态站点，具备深色主题侧栏导航与按语言类型激活的 Mermaid 图表支持。
- 所有站点内相对链接被重写为仓库浏览地址，内部 `#` 锚点在必要时回退到去连字符后的等价 ID。
- 站点入口 `index.html` 来自「项目总览」，脚本同时支持传统平面文件与 RepoWiki 升级后的同名目录两种形态。

从工程角度看，最值得肯定的三条设计决策是：**路径基于脚本自身位置推导**、**输出采取确定性的清空重写**、**外部依赖尽可能只做最小假设**。如果未来要扩展该管线，建议在现有函数基础上继续添加纯函数式转换器，并尽量保持 `main()` 中的副作用集中在一处，以便于在 CI 中进行快照对比与失败恢复。