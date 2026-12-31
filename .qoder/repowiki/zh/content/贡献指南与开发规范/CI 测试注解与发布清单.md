# CI 测试注解与发布清单

<cite>
**本文档引用的文件**
- [scripts/ci-cargo-test.sh](file://scripts/ci-cargo-test.sh)
- [.github/workflows/build-windows.yml](file://.github/workflows/build-windows.yml)
- [RELEASE_NOTES.md](file://RELEASE_NOTES.md)
- [server/distribution-site/index.html](file://server/distribution-site/index.html)
- [scripts/generate-icons.mjs](file://scripts/generate-icons.mjs)
- [scripts/export-wiki.py](file://scripts/export-wiki.py)
- [server/distribution-site/download/runtimes/android/aurora-android-jre-index.json](file://server/distribution-site/download/runtimes/android/aurora-android-jre-index.json)
</cite>

## 目录
1. [简介](#简介)
2. [仓库结构中的相关位置](#仓库结构中的相关位置)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [详细组件分析](#详细组件分析)
6. [安卓线发布约定](#安卓线发布约定)
7. [Wiki 发布管线的前置条件](#wiki-发布管线的前置条件)
8. [依赖分析](#依赖分析)
9. [性能考量](#性能考量)
10. [故障排查指南](#故障排查指南)
11. [结论](#结论)

## 简介

Aurora Launcher 的发布流程由四类工件协同构成：**CI 测试注解**负责把 Rust 测试的失败用例名以 GitHub Actions check-run 注解的形式暴露给只读权限的查看者；**发布说明**（`RELEASE_NOTES.md`）记录每个版本的行为变化，尤其是安卓图标重建这一类会影响用户可见产物的变更；**分发站点首页**（`server/distribution-site/index.html`）则以结构化数据（`application/ld+json`）声明当前推荐的版本号；此外 **`server/distribution-site/download/runtimes/android/aurora-android-jre-index.json`** 提供 Android 运行层索引，是「桌面 / 安卓两条发布产物」共享的版本元数据来源。这四组信息需要彼此一致，而构建流水线、图标生成脚本与 Wiki 导出脚本则是保证版本与链接一致性的技术节点。

本页聚焦六个具体环节：

- `scripts/ci-cargo-test.sh` 如何解析 `cargo test --no-fail-fast` 的输出并写入 `::error::` 注解；
- 流水线 `build-windows.yml` 中哪些环境变量承载了版本字符串，以及它与 `package.json`、tag 的关系；
- `generate-icons.mjs` 在 Android 资源层维护的版本化产物；
- `index.html` 内嵌版本卡片与结构化数据字段；
- `export-wiki.py` 如何用 `AURORA_WIKI_BRANCH` 控制站内的源码 blob 链接分支，以及安卓线发布时的前置设置要求；
- `aurora-android-jre-index.json` 的版本追加策略与下载兜底顺序的约束。

**Section sources**
- [scripts/ci-cargo-test.sh:1-34](file://scripts/ci-cargo-test.sh#L1-L34)
- [RELEASE_NOTES.md:1-12](file://RELEASE_NOTES.md#L1-L12)
- [server/distribution-site/index.html:20-32](file://server/distribution-site/index.html#L20-L32)
- [scripts/export-wiki.py:12-29](file://scripts/export-wiki.py#L12-L29)
- [server/distribution-site/download/runtimes/android/aurora-android-jre-index.json:1-48](file://server/distribution-site/download/runtimes/android/aurora-android-jre-index.json#L1-L48)

## 仓库结构中的相关位置

与本页主题直接相关的文件分布在两个层面：

| 层次 | 路径 | 角色 |
| --- | --- | --- |
| CI 编排 | `.github/workflows/build-windows.yml` | 触发条件、矩阵任务、测试与构建步骤、发布校验 |
| CI 辅助脚本 | `scripts/ci-cargo-test.sh` | 将 cargo 测试输出转换为 check-run 注解 |
| 版本说明 | `RELEASE_NOTES.md` | 逐版本变更日志，按倒序排列 |
| 分发站点 | `server/distribution-site/index.html` | 面向用户的下载页，含结构化版本数据 |
| Android 运行层索引 | `server/distribution-site/download/runtimes/android/aurora-android-jre-index.json` | 运行时 Java 主版本与 ABI 对应表，仅供追加 |
| 资源生成 | `scripts/generate-icons.mjs` | 同时产出桌面图标与 Android 自适应图标 |
| Wiki 导出 | `scripts/export-wiki.py` | 从 RepoWiki 源同步 Markdown 副本并生成静态站点页 |

```mermaid
graph TB
    subgraph "持续集成"
        WF[".github/workflows/build-windows.yml"]
        TEST["scripts/ci-cargo-test.sh"]
    end
    subgraph "版本与发布信息"
        REL["RELEASE_NOTES.md"]
        SITE["server/distribution-site/index.html"]
        RUNTIMES["aurora-android-jre-index.json"]
        ICONS["scripts/generate-icons.mjs"]
    end
    subgraph "文档与 Wiki"
        EXP["scripts/export-wiki.py"]
        DOCS["docs/wiki/ README.md"]
    end
    WF --> TEST
    WF -->|"构建产物"| SITE
    TEST -->|"写 ::error:: 注解"| Checks["Checks 页面"]
    ICONS -->|"mipmap-anydpi-v26 等资源"| APK["Android 构建产物"]
    REL -.->|"描述同一版本的行为变化"| SITE
    RUNTIMES -.->|"java 主版本 & ABI 候选"| APK
    EXP --> DOCS
    EXP -->|"读取 AURORA_WIKI_BRANCH"| GH_LINK["GitHub blob 链接分支"]
    GH_LINK -->|"注入到站点页脚"| SITE
```

**图表来源**
- [.github/workflows/build-windows.yml:1-56](file://.github/workflows/build-windows.yml#L1-L56)
- [scripts/ci-cargo-test.sh:1-34](file://scripts/ci-cargo-test.sh#L1-L34)
- [scripts/generate-icons.mjs:167-258](file://scripts/generate-icons.mjs#L167-L258)
- [scripts/export-wiki.py:12-29](file://scripts/export-wiki.py#L12-L29)
- [server/distribution-site/download/runtimes/android/aurora-android-jre-index.json:1-48](file://server/distribution-site/download/runtimes/android/aurora-android-jre-index.json#L1-L48)

**Section sources**
- [.github/workflows/build-windows.yml:1-56](file://.github/workflows/build-windows.yml#L1-L56)
- [server/distribution-site/index.html:20-32](file://server/distribution-site/index.html#L20-L32)

## 核心组件

### 测试注解脚本

`scripts/ci-cargo-test.sh` 是一个极简的 Bash 包装器，它把原本只在构建日志里可见的测试失败信息提升为检查注解。其设计动机写在文件头注释中：GitHub Actions 的 `/logs` 接口需要仓库管理员权限，而发布 token 没有该权限，因此只能用只读的 annotations 接口。

脚本行为要点：

1. 使用 `mktemp` 创建临时日志文件，执行 `cargo test --manifest-path src-tauri/Cargo.toml --no-fail-fast` 并将标准输出与错误一并重定向入该文件；
2. 退出码为 0 时不产生任何 `::error::` 行——脚本明确说明这些行一旦写出就会挂在 Checks 页上，所以成功路径只打印汇总结果；
3. 失败时按四类信息分别转换：编译期错误、断言失败的用例名、测试结果行、每条失败用例的 panic 首行。

### 版本注入点

流水线通过环境变量而非直接改文件的方式传递完整版本号：

- 构建步骤注入 `AURORA_BUILD_VERSION: ${{ github.ref_name }}`，用于启动器在线更新时的版本比较；
- 发布阶段读取 `package.json` 的 `version` 字段做 tag 一致性校验；
- 注释中明确约定：大版本 `vX.Y.Z` 必须与 `package.json` 完全一致；第四段递增的小版本 `vX.Y.Z.W` 期间 `package.json` 保持不变，只需前三段匹配。

### 分发站版本卡

`server/distribution-site/index.html` 在 `<head>` 中嵌入 `application/ld+json`，其中 `softwareVersion` 与 `downloadUrl` 共同构成机器可读的版本声明；正文的下载卡片区域同样以文案形式标注 Android 实验版本的专版号。这是用户可见的「版本真源」之一。

**Section sources**
- [scripts/ci-cargo-test.sh:1-34](file://scripts/ci-cargo-test.sh#L1-L34)
- [.github/workflows/build-windows.yml:44-58](file://.github/workflows/build-windows.yml#L44-L58)
- [.github/workflows/build-windows.yml:155-185](file://.github/workflows/build-windows.yml#L155-L185)
- [server/distribution-site/index.html:20-32](file://server/distribution-site/index.html#L20-L32)
- [server/distribution-site/index.html:631-645](file://server/distribution-site/index.html#L631-L645)

## 架构总览

从一次 tag 推送到用户看到新版本，涉及如下调用链：

```mermaid
sequenceDiagram
    participant Dev as "开发者"
    participant GH as "GitHub Actions"
    participant Test as "ci-cargo-test.sh"
    participant Build as "build-variant.mjs"
    participant Site as "index.html"
    participant Notes as "RELEASE_NOTES.md"
    participant Exp as "export-wiki.py"
    participant RunIdx as "aurora-android-jre-index.json"

    Dev->>GH: push tag v*（桌面端 + android-<版本>）
    GH->>Test: bash scripts/ci-cargo-test.sh
    Test-->>GH: 输出 ::error:: 注解（仅失败时）
    GH->>Build: node scripts/build-variant.mjs <variant>
    Build->>Build: 读取 AURORA_BUILD_VERSION
    Build-->>GH: 安装包 / APK 产物
    GH->>GH: Verify tag matches package version
    GH->>Notes: 由维护者编写版本说明
    Notes-->>Site: 人工同步到下载卡片与 LD+JSON
    RunIdx->>RunIdx: append 新 Java 主版本条目
    Exp->>Exp: 读取 AURORA_WIKI_BRANCH
    Exp-->>GH: 生成带正确源码链接的站点页
```

**图表来源**
- [.github/workflows/build-windows.yml:1-58](file://.github/workflows/build-windows.yml#L1-L58)
- [.github/workflows/build-windows.yml:155-185](file://.github/workflows/build-windows.yml#L155-L185)
- [scripts/export-wiki.py:12-29](file://scripts/export-wiki.py#L12-L29)
- [server/distribution-site/download/runtimes/android/aurora-android-jre-index.json:1-48](file://server/distribution-site/download/runtimes/android/aurora-android-jre-index.json#L1-L48)

## 详细组件分析

### 组件一：测试失败注解解析

#### 控制流

```mermaid
flowchart TD
    Start([脚本开始]) --> Run["执行 cargo test --no-fail-fast"]
    Run --> CheckRC{"退出码是否为 0"}
    CheckRC -->|是| Tail["tail 最后 3 条 test result 行"]
    Tail --> ExitOK["exit 0，不写注解"]
    CheckRC -->|否| CompileErr["过滤编译期 error 行<br/>最多前 8 条"]
    CompileErr --> FailedNames["awk 解析 failures 段下的缩进用例名<br/>最多 20 条"]
    FailedNames --> ResultLines["过滤 test result 行"]
    ResultLines --> PanicInfo["提取 panic / assertion / left / right"]
    PanicInfo --> EmptyCheck{"退出码非 0 且日志为空?"}
    EmptyCheck -->|是| NoOutput["写出进程被杀提示"]
    EmptyCheck -->|否| Done([结束])
    NoOutput --> Done
```

**图表来源**
- [scripts/ci-cargo-test.sh:9-34](file://scripts/ci-cargo-test.sh#L9-L34)

#### 关键实现特征

- **`--no-fail-fast` 与注解的关系**：脚本依赖该标志让 cargo 跑完全部测试再退出，从而一次执行就能收集所有失败用例名，而不是只报第一个。
- **失败用例名识别规则**：`awk` 进入 `failures:` 段落之后，只匹配「缩进的、形如模块名或 `模块::方法` 的路径」，每命中一条就输出一行 `::error::FAILED <名字>`，累计到 20 条即停止解析。这种白名单式匹配避免了把普通日志行误判为用例名。
- **编译错误与断言错误的分流**：先用正则挑出 Cargo 自身的 `error[E...]` 或 `error:` 开头行，再显式排除包含 `test failed, to rerun` 与 `target failed` 的行，防止把测试框架的收尾行当成编译错误重复上报。
- **panic 定位信息**：对每条 `---- ... stdout ----` 块取后续 3 行，筛出含 `panicked at`、`assertion`、`left:`、`right:` 的内容，最多保留 12 行，便于快速判断断言差异方向。
- **空日志兜底**：若退出码非 0 但日志为空（典型场景是进程被信号杀死），显式输出一条说明，避免「失败却看不到原因」。

**Section sources**
- [scripts/ci-cargo-test.sh:1-34](file://scripts/ci-cargo-test.sh#L1-L34)

### 组件二：流水线中的版本同步点

#### 变量流向

```mermaid
flowchart LR
    Tag["github.ref_name<br/>（tag 全量版本）"] --> Env["env.AURORA_BUILD_VERSION"]
    Pkg["package.json version"] --> Check["Verify tag matches package version"]
    Tag --> Check
    Env --> Variant["scripts/build-variant.mjs"]
    Variant --> Artifacts["桌面包 / Linux 包 / APK"]
    Check --> Release["softprops/action-gh-release"]
```

**图表来源**
- [.github/workflows/build-windows.yml:44-58](file://.github/workflows/build-windows.yml#L44-L58)
- [.github/workflows/build-windows.yml:155-185](file://.github/workflows/build-windows.yml#L155-L185)

#### 三条版本规则

| 规则 | 实现位置 | 含义 |
| --- | --- | --- |
| tag 与 `package.json` 大版本对齐 | `Verify tag matches package version` 步骤 | 精确相等或前缀匹配均视为合法 |
| 小版本第四段不要求回写 | 同上，配合内联注释 | `vX.Y.Z.W` 允许 `package.json` 停在 `X.Y.Z` |
| 资产命名使用完整版本 | `Prepare release assets` 步骤 | 文件名取自 tag 去掉前缀后的字符串 |

此外，发布步骤在生成 `SHA256SUMS.txt` 时使用 LF 换行（`WriteAllText` + `` "`n" ``），注释解释了这样做的必要性：Windows 默认的 CRLF 会让跨平台用户在 `sha256sum -c` 校验时报「No such file or directory」。

**Section sources**
- [.github/workflows/build-windows.yml:44-58](file://.github/workflows/build-windows.yml#L44-L58)
- [.github/workflows/build-windows.yml:155-185](file://.github/workflows/build-windows.yml#L155-L185)

### 组件三：图标生成脚本与 Android 资源版本化

`scripts/generate-icons.mjs` 用 Node.js 内置模块（`fs`、`path`、`zlib`）自行实现了 CRC32、PNG 分块编码、ICO 封装与像素绘制，不依赖任何第三方图像库。它的输出分为两大目的地：

- **桌面图标**：写入 `src-tauri/icons/`，包括 1024px 主图、多尺寸 PNG 与一个聚合多帧的 `icon.ico`；
- **Android 资源**：写入 `src-tauri/gen/android/app/src/main/res/`，覆盖五种密度（mdpi/hdpi/xhdpi/xxhdpi/xxxhdpi）的方形图标、圆形图标与透明前景层，另外生成 `drawable/ic_launcher_background.xml` 矢量底板与 `mipmap-anydpi-v26/ic_launcher.xml`、`ic_launcher_round.xml` 自适应图标定义。

其中与版本发布最相关的细节是：**渲染函数被拆成 `plate` 与透明前景两条路径**。桌面走 `plate = true` 的合成路径，脚本注释说明这条路径的算术保持逐位一致，以保证既有桌面产物字节级不变；Android 走 `plate = false` 的前景路径，配合 `shrink` 参数把图案缩进 66/108 安全区。这解释了为何 Android 侧能替换掉模板遗留的绿色机器人图标而不破坏桌面端产物。

此外脚本会主动删除无人引用的旧模板资源（`drawable-v24/ic_launcher_foreground.xml`），确保清理动作随图标生成一并落地。

**Section sources**
- [scripts/generate-icons.mjs:1-200](file://scripts/generate-icons.mjs#L1-L200)
- [scripts/generate-icons.mjs:200-258](file://scripts/generate-icons.mjs#L200-L258)

### 组件四：发布说明与分发站版本卡

`RELEASE_NOTES.md` 采用「最新版本在最上方」的倒序结构，每条版本标题后跟一组加粗条目描述。与本页主题相关的两个事实值得单列：

- **`generate-icons.mjs` 的渲染分层**：发布说明记录了 renderer 拆分带来的约束——默认路径逐位一致，桌面图标哈希前后不变，属于「无行为变更的重构」。
- **Android 侧版本元数据的局限**：APK 内部 `versionName` 仍停留在三段 semver（Tauri 的限制），因此系统「应用信息」无法区分新增的第四段小版本，只能靠 SHA256 或图标识别。这一点直接影响用户对「页面写的版本号」与「装机看到的版本号」之间差异的理解。

分发站点方面，`index.html` 的 `SoftwareApplication` 结构化数据同时携带 `softwareVersion` 与指向具体安装包的 `downloadUrl`；正文下载卡片则用标签文案标注各变体（推荐标准版、地区限制版、Linux 预览版、Android 实验版）。这意味着同一个版本字符串出现在**结构化数据**与**人类可读文案**两处，任何一处漏改都会造成页面内部不一致。

**Section sources**
- [RELEASE_NOTES.md:1-12](file://RELEASE_NOTES.md#L1-L12)
- [server/distribution-site/index.html:20-32](file://server/distribution-site/index.html#L20-L32)
- [server/distribution-site/index.html:631-645](file://server/distribution-site/index.html#L631-L645)

## 安卓线发布约定

本节给出 Android 专属发版的额外约定，用于补齐桌面端已有流程中对安卓线的描述缺口。

### tag 命名与归并规则

桌面端始终走 `releases/latest`：每次推送 `v*` tag 后，CI 会把标准版与锁区版打包并推送到 `releases/latest`，该 tag 代表「当前桌面端推荐版本」。安卓线在此基础上增加一条 `android-<版本>` 专用 tag 作为兜底引用，而原有的 `v*` tag 继续保留，使同一份源码在不同平台上的归属关系保持可检索。

| tag 前缀 | 目标 | 用途 |
| --- | --- | --- |
| `vX.Y.Z.W` | 桌面端 `releases/latest` + 保留于尾部 | 通用版本标记，同时作为 `package.json` 前三段校验依据 |
| `android-<版本>` | 安卓兜底引用 | 独立标记安卓发行集合，供下载页与索引层按平台筛选 |
| `releases/latest` | 桌面端最新 | 仅桌面端产物落盘 |

测试同步端的版本选择需遵循以下优先顺序：**`releases` → `android-*` → `v*`**。也就是说，先尝试匹配桌面专用的 `releases` 资源，找不到时才退回 `android-*` 安卓兜底 tag，最终才落到通用的 `v*` 后缀匹配。这一优先级是「下载兜底」语义在代码层的体现，不得颠倒——否则会导致安卓环境拿到桌面产物或缺失平台限定资源。

### 运行层索引：只能 append，不得覆盖

Android 运行层索引 `server/distribution-site/download/runtimes/android/aurora-android-jre-index.json` 记录每个 Java 主版本及其 ABI 对应的压缩包信息，App 侧根据实例版本 JSON 要求的 Java 大版本在该表内挑选运行层包。本文件的语义是**增量索引**，不是全量快照：

- `entries` 数组中的每一项都是历史产物的一次追加，`schema` 与 `generated` 仅反映最近一次生成时间戳，**不应为了「恢复整洁」删除旧条目**；
- 新增 Java 主版本时，应直接 `append` 新的条目对象，不能覆盖整个文件，以免把已存在的主版本（例如 java 21）丢失导致老版本实例拿不到所需运行层；
- 同一主版本若增加 ABI（例如新增 `arm`），应追加一行同 `java` 不同 `abi` 的记录，而不是改写既有记录的 `zip` 路径或校验值；
- 新增条目必须补齐 `abi`、`java`、`javaVersion`、`zip`、`bytes`、`sha256`、`sha512`、`files` 八字段，缺字段的条目会被跳过。

本次新增的是 **java 25** 的 aarch64 与 arm 两条条目（`javaVersion` 为 `25.0.5.1`），二者与既有的 java 21 aarch64/arm 条目并列存放，形成两套主版本并存。索引顶部注释也明确说明了其用途：Termux openjdk 重打包，`RUNPATH` 已改成 `$ORIGIN` 相对路径，App 侧只需 dlopen `libjvm.so`/`libjli.so`，按实例要求的 Java 主版本挑条目。

**Append 约束的直接后果**：由于新旧条目共存，运行时选择必须由 App 侧按主版本精确匹配，不能简单取数组末项。这也是为什么同一主版本下可能同时存在多个 ABI 候选——它们必须通过 `abi` 字段进一步区分。

**Section sources**
- [server/distribution-site/download/runtimes/android/aurora-android-jre-index.json:1-48](file://server/distribution-site/download/runtimes/android/aurora-android-jre-index.json#L1-L48)

### 发行包下载兜底顺序

Android 下载链路对 `index.html` 中的下载卡片与后端镜像返回顺序有明确要求：兜底顺序必须与版本卡片文案中 Android 实验版本的专版号保持一致，即「桌面端首选 `releases/latest`，其次回退到 `android-<版本>` 兜底 tag，最后回退到 `v*` 全局 tag」。这个顺序在代码层必须严格实现为：

1. 匹配 `releases` 下的桌面专属资源；
2. 未命中时回落至 `android-*` tag；
3. 再未命中时回落至通用 `v*` 后缀。

该顺序既是 `index.html` 下载卡片的语义，也是下载逻辑的实际回溯顺序，任何一处改动都需要双向核对——单独修改链接文字而不调整后端回退，会出现「页面显示某个版本、实际落到另一个 tag」的现象。

此外需注意：Android 的下载卡片使用的是**中文专版号**（例如 `v0.7.5.6 安卓专版`）而非英文 release name，这与桌面端统一用 release name 的做法不同；桌面端的 `downloadUrl` 字段与结构化数据中的 `softwareVersion` 则由版本号驱动，无需手工拼 tag 名称。二者来源不同，各自更新时需分别处理。

### 与现有流程的交叉影响

安卓线约定改变时会波及三个位置：

| 变更内容 | 影响范围 | 校验方式 |
| --- | --- | --- |
| 新增 `android-<版本>` tag | 下载兜底优先级、Wiki 内下载卡片 | 对照 `index.html` 与后端排序 |
| 向 `aurora-android-jre-index.json` 追加条目 | App 运行层挑选、存量实例可用性 | 不得覆盖原文件，字段必须齐全 |
| 版本卡片文案变动 | 结构化数据 `softwareVersion`、下载卡片文案、`RELEASE_NOTES.md` | 三者必须同步，目前无自动校验 |

这三处与「`AURORA_WIKI_BRANCH` 静默回退」一样，都属于发布过程中最容易遗漏的一环：**能跑通但容易出错**——因为脚本本身不会因为文案与后端排序不一致而报错。

**Section sources**
- [server/distribution-site/index.html:20-32](file://server/distribution-site/index.html#L20-L32)
- [server/distribution-site/index.html:631-645](file://server/distribution-site/index.html#L631-L645)
- [server/distribution-site/download/runtimes/android/aurora-android-jre-index.json:1-48](file://server/distribution-site/download/runtimes/android/aurora-android-jre-index.json#L1-L48)

## Wiki 发布管线的前置条件

`scripts/export-wiki.py` 不仅负责把 `.qoder/repowiki/zh/content` 下的 Markdown 复制到 `docs/wiki` 和 `server/distribution-site/wiki`，还会在生成的 HTML 页脚中注入指向仓库源码的 GitHub blob 链接。这个链接所使用的分支由 `BRANCH` 常量提供，其取值来自环境变量 `AURORA_WIKI_BRANCH`：

- 当未设置 `AURORA_WIKI_BRANCH` 时，退回到 `main`；
- 当设置了该变量时，页脚的所有 `github.com/{REPO}/blob/<分支>/...` 链接都会指向该分支。

脚本在顶部注释中明确说明了使用这条环境变量的原因：**站内源码 blob 链接指向的分支需要与实际代码所在的分支一致。** 安卓相关的源码文件（例如 `android_renderer.rs` 等）只存在于 `aurora-launcher-android` 分支上，因此从该分支发布 Wiki 时，必须把 `AURORA_WIKI_BRANCH` 设置为 `aurora-launcher-android`，否则页脚的源码链接会返回 404。

这一前置条件与 CI 测试注解和发布清单的直接关联在于：**安卓线的发布如果遗漏该环境变量，Wiki 站点会整体成功导出，但页脚源码链接全部失效**。由于导出脚本本身不会因链接目标不存在而报错，这类问题不会被 `scripts/ci-cargo-test.sh` 暴露出来，只能在站点访问时被发现。因此安卓线发布流程中应当把 `AURORA_WIKI_BRANCH=aurora-launcher-android` 作为 `python scripts/export-wiki.py` 的前置步骤。

| 环境变量 | 默认值 | 生效阶段 | 影响范围 |
| --- | --- | --- | --- |
| `AURORA_WIKI_BRANCH` | `main` | 运行导出脚本时 | 页脚中所有 `github.com/{REPO}/blob/...` 源码链接 |
| `AURORA_BUILD_VERSION` | 无（由流水线索引） | `build-variant.mjs` 打包期 | 桌面与 Linux 包、在线更新比较、Release 资产命名 |

两者同属「发布时注入的分支/版本标识」类别，但语义不同：前者决定 wiki 页脚链接的可达性，后者决定安装包的版本标识与下载链接。

**本节来源**
- [scripts/export-wiki.py:12-29](file://scripts/export-wiki.py#L12-L29)
- [scripts/export-wiki.py:304-341](file://scripts/export-wiki.py#L304-L341)

## 依赖分析

```mermaid
graph TB
    WF["build-windows.yml"] --> CT["ci-cargo-test.sh"]
    CT --> Cargo["src-tauri/Cargo.toml"]
    WF --> BV["build-variant.mjs"]
    BV --> Conf["tauri.conf.json / tauri.cn.conf.json"]
    Icons["generate-icons.mjs"] --> DesktopIcons["src-tauri/icons"]
    Icons --> AndroidRes["gen/android/res"]
    RelNotes["RELEASE_NOTES.md"] -.-> SiteIndex["distribution-site/index.html"]
    SiteIndex -.-> Users["最终用户"]
    RunIdx["aurora-android-jre-index.json"] -.-> APK["Android 运行层装配"]
    Export["export-wiki.py"] --> BranchEnv["AURORA_WIKI_BRANCH"]
    Export --> MdOut["docs/wiki"]
    Export --> SiteWiki["distribution-site/wiki"]
    SiteWiki --> PageFoot["GitHub blob 源码链接"]
```

**图表来源**
- [.github/workflows/build-windows.yml:30-58](file://.github/workflows/build-windows.yml#L30-58)
- [scripts/generate-icons.mjs:167-200](file://scripts/generate-icons.mjs#L167-L200)
- [scripts/export-wiki.py:12-29](file://scripts/export-wiki.py#L12-L29)
- [server/distribution-site/download/runtimes/android/aurora-android-jre-index.json:1-48](file://server/distribution-site/download/runtimes/android/aurora-android-jre-index.json#L1-L48)

### 耦合与契约

| 依赖方向 | 类型 | 说明 |
| --- | --- | --- |
| `build-windows.yml` → `ci-cargo-test.sh` | 强 | 脚本缺失会导致测试步骤直接失败 |
| `build-windows.yml` → `scripts/build-variant.mjs` | 强 | 打包与版本注入均由该脚本承担 |
| `ci-cargo-test.sh` → `src-tauri/Cargo.toml` | 强 | 通过 `--manifest-path` 显式指定 crate |
| `generate-icons.mjs` → 项目根目录 | 强 | 使用 `process.cwd()` 解析相对路径，必须在仓库根执行 |
| `RELEASE_NOTES.md` ↔ `index.html` | 弱 | 纯人工同步，无自动校验 |
| `export-wiki.py` → `AURORA_WIKI_BRANCH` | 弱 | 未设置时静默退回 `main`，不会产生构建失败 |
| `index.html` ↔ `aurora-android-jre-index.json` | 弱 | 兜底顺序与索引表需双向一致，无校验拦截 |

值得特别注意的是最后一行：`AURORA_WIKI_BRANCH` 是典型的**软失效依赖**——缺少它不会导致导出脚本退出非零，也不会被现有的 CI 校验拦截。这与「发布说明与分发站之间无联动」「安卓下载兜底与前端文案无校验」的问题性质相同，都属于发布过程中最容易遗漏的一环，区别在于 Wiki 链接失效是线上可观察现象，而版本漂移可能直到用户收到错误包才暴露。

**Section sources**
- [scripts/ci-cargo-test.sh:9-11](file://scripts/ci-cargo-test.sh#L9-L11)
- [scripts/generate-icons.mjs:167-170](file://scripts/generate-icons.mjs#L167-L170)
- [.github/workflows/build-windows.yml:155-185](file://.github/workflows/build-windows.yml#L155-L185)
- [scripts/export-wiki.py:12-29](file://scripts/export-wiki.py#L12-L29)

## 性能考量

- **注解生成成本极低**：脚本只做文本扫描，不重新编译；代价在于失败时会额外读取整个日志文件若干次（正则、awk、grep 各一次），对于测试输出量大的运行可忽略不计。
- **`--no-fail-fast` 的取舍**：牺牲「第一时间中断」来换取完整的失败清单，适合 CI 场景下希望一次暴露全部问题的需求。
- **图标生成的计算密集部分**：`render` 函数对每个像素执行多次插值与三角运算，1024px 主图的开销明显大于小尺寸；由于仅在图标变更时手动执行，不影响常规构建时间。
- **前端先于 cargo 构建**：流水线注释指出 Tauri 的 `generate_context!` 会在编译期内嵌前端产物，因此顺序固定为 TypeScript 类型检查 → Vite 构建 → Rust 测试 → 打包，不可调换。
- **Wiki 导出的全量策略**：每次执行都递归扫描 `*.md`、清空 `docs/wiki`、逐个 `convert(source)` 并写出 HTML，因此导出时间与页面数量成正比。脚本已经做了两层优化：Python-Markdown 的 `converter.reset()` 复用转换器实例、`rewrite_md` 在循环外完成正则替换，但整体仍是 O(n) 全量重建，适合中小型 Wiki 规模。
- **索引 append 的成本**：向 `aurora-android-jre-index.json` 追加条目时不应整体重写整个 JSON 文件，否则会覆盖其它条目并带来不必要的全文序列化；应保持现有条目有序写入新行，由生成器负责格式整理。

**Section sources**
- [scripts/ci-cargo-test.sh:9-13](file://scripts/ci-cargo-test.sh#L9-L13)
- [.github/workflows/build-windows.yml:38-52](file://.github/workflows/build-windows.yml#L38-L52)
- [scripts/export-wiki.py:286-346](file://scripts/export-wiki.py#L286-L346)

## 故障排查指南

### 常见现象与定位方法

| 现象 | 可能原因 | 排查方式 |
| --- | --- | --- |
| Checks 页出现大量红色注解 | 存在断言失败的用例 | 先看 `::error::FAILED <名字>` 行，再看对应 `::error::why:` 行的 `left:`/`right:` |
| 只有 `::error::cargo: error[E...]` | Rust 编译期失败 | 关注是否带 `[EXXXX]` 错误码，定位到具体 crate |
| 注解显示「进程被杀」 | 日志为空但退出码非 0 | 通常为 OOM 或超时终止，检查 runner 资源 |
| 测试全绿但 Checks 无信息 | 预期行为 | 脚本成功路径刻意不写注解，避免污染检查页 |
| tag 推送后发布失败 | tag 与 `package.json` 大版本不符 | 查看 release job 的校验步骤抛出的异常信息 |
| 页面版本号与 APK 内版本号不一致 | 已知限制 | APK 仅接受三段 semver，第四段只能靠 SHA256 或图标区分 |
| 已导出 Wiki，但页脚源码链接 404 | 使用了安卓分支源码但未设置 `AURORA_WIKI_BRANCH` | 确认导出时是否传入了正确的分支名，或本地 `git branch` 与期望分支一致 |
| 导出脚本退出码非 0 但没有 Markdown 文件 | RepoWiki 源尚未初始化 | 检查 `.qoder/repowiki/zh/content/*.md` 是否存在 |
| 安卓端拉到桌面端包 | 下载兜底顺序未按 `releases → android-* → v*` 优先 | 检查后端回退实现是否与 `index.html` 文案一致 |
| 老版本实例找不到运行层包 | 覆盖写入 `aurora-android-jre-index.json` 清掉了旧条目 | 恢复为 append 模式，不要整体覆写 JSON 文件 |
| 新版本条目不生效 | 缺少 `abi`、`java`、`zip`、`sha256` 等必需字段 | 补全八字段后再同步索引文件 |

### 建议的排障顺序

1. 先确认失败属于编译期还是断言期——两者在注解前缀上不同（`cargo:` 与 `FAILED`）；
2. 断言失败时优先读 panic 首行，通常足以判断是数值偏差还是逻辑分支错误；
3. 若怀疑是环境问题（缺依赖、路径分隔符、CRLF），对照流水线的平台专用步骤处理；
4. 版本类问题统一回到「tag、`package.json`、`index.html`、`RELEASE_NOTES.md`」四处做一次交叉核对；
5. 安卓线专项：核对 tag 归属（`releases` / `android-*` / `v*`）、`aurora-android-jre-index.json` 是否仅 append、下载兜底顺序与页面文案是否一致；
6. Wiki 链接类问题回到「`AURORA_WIKI_BRANCH` 是否与源码所在分支一致」这一处核查，因为导出过程不会对此做任何断言。

**Section sources**
- [scripts/ci-cargo-test.sh:14-34](file://scripts/ci-cargo-test.sh#L14-L34)
- [.github/workflows/build-windows.yml:155-185](file://.github/workflows/build-windows.yml#L155-L185)
- [RELEASE_NOTES.md:1-12](file://RELEASE_NOTES.md#L1-L12)
- [scripts/export-wiki.py:12-29](file://scripts/export-wiki.py#L12-L29)
- [server/distribution-site/download/runtimes/android/aurora-android-jre-index.json:1-48](file://server/distribution-site/download/runtimes/android/aurora-android-jre-index.json#L1-L48)

## 结论

围绕「CI 测试注解与发布清单」这一主题，仓库形成了一个闭环：`ci-cargo-test.sh` 解决了只读权限下无法定位失败用例的问题；`build-windows.yml` 用环境变量与校验步骤守住 tag 与版本的一致性；`generate-icons.mjs` 保证桌面与 Android 两端资源可在同一次变更中演进且不破坏既有产物；`RELEASE_NOTES.md` 与 `index.html` 则共同承担向用户传达版本信息的职责；`aurora-android-jre-index.json` 为安卓运行层提供按 Java 主版本挑选 ABI 的原数据；`scripts/export-wiki.py` 补充了另一环——它把 RepoWiki 源稳定地同步为文档副本与静态站点，并通过 `AURORA_WIKI_BRANCH` 环境变量控制页脚源码链接指向的正确分支。

当前流程的主要改进空间有三处：一是**版本字符串的同步仍是人工动作**，发布说明、分发站结构化数据、下载卡片文案与安卓兜底 tag 之间没有任何自动化校验；二是**`AURORA_WIKI_BRANCH` 属于软失效依赖**，未设置时静默回退 `main`，导出成功但线上链接失效，容易被忽略；三是**Wiki 链接失效与安卓下载回退顺序不一致都不会反哺任何 CI 校验**。三者都是「能跑通但容易出错」的发布环节，最适合的加固方式是引入一次性的发布前置检查：比对 tag/`package.json`、确认安卓线导出携带正确的 Wiki 分支、确认运行层索引为 append 模式且字段齐全，并把检查结果纳入构建状态。