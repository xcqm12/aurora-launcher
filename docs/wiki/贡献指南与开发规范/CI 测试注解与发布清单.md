# CI 测试注解与发布清单


**本文档引用的文件**

- [scripts/ci-cargo-test.sh](../../scripts/ci-cargo-test.sh)
- [.github/workflows/build-windows.yml](../../.github/workflows/build-windows.yml)
- [RELEASE_NOTES.md](../../RELEASE_NOTES.md)
- [server/distribution-site/index.html](../../server/distribution-site/index.html)
- [scripts/generate-icons.mjs](../../scripts/generate-icons.mjs)



## 目录
1. [简介](#简介)
2. [仓库结构中的相关位置](#仓库结构中的相关位置)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [详细组件分析](#详细组件分析)
6. [依赖分析](#依赖分析)
7. [性能考量](#性能考量)
8. [故障排查指南](#故障排查指南)
9. [结论](#结论)

## 简介

Aurora Launcher 的发布流程由三类工件协同构成：**CI 测试注解**负责把 Rust 测试的失败用例名以 GitHub Actions check-run 注解的形式暴露给只读权限的查看者；**发布说明**（`RELEASE_NOTES.md`）记录每个版本的行为变化，尤其是安卓图标重建这一类会影响用户可见产物的变更；**分发站点首页**（`server/distribution-site/index.html`）则以结构化数据（`application/ld+json`）声明当前推荐的版本号。三处信息需要彼此一致，而构建流水线与图标生成脚本则是保证版本一致的技术节点。

本页聚焦四个具体环节：

- `scripts/ci-cargo-test.sh` 如何解析 `cargo test --no-fail-fast` 的输出并写入 `::error::` 注解；
- 流水线 `build-windows.yml` 中哪些环境变量承载了版本字符串，以及它与 `package.json`、tag 的关系；
- `generate-icons.mjs` 在 Android 资源层维护的版本化产物；
- `index.html` 内嵌版本卡片与结构化数据字段。

**Section sources**

- [scripts/ci-cargo-test.sh:1-34](../../scripts/ci-cargo-test.sh#L1-L34)
- [RELEASE_NOTES.md:1-12](../../RELEASE_NOTES.md#L1-L12)
- [server/distribution-site/index.html:20-32](../../server/distribution-site/index.html#L20-L32)

## 仓库结构中的相关位置

与本页主题直接相关的文件分布在两个层面：

| 层次 | 路径 | 角色 |
| --- | --- | --- |
| CI 编排 | `.github/workflows/build-windows.yml` | 触发条件、矩阵任务、测试与构建步骤、发布校验 |
| CI 辅助脚本 | `scripts/ci-cargo-test.sh` | 将 cargo 测试输出转换为 check-run 注解 |
| 版本说明 | `RELEASE_NOTES.md` | 逐版本变更日志，按倒序排列 |
| 分发站点 | `server/distribution-site/index.html` | 面向用户的下载页，含结构化版本数据 |
| 资源生成 | `scripts/generate-icons.mjs` | 同时产出桌面图标与 Android 自适应图标 |

```mermaid
graph TB
    subgraph "持续集成"
        WF[".github/workflows/build-windows.yml"]
        TEST["scripts/ci-cargo-test.sh"]
    end
    subgraph "版本与发布信息"
        REL["RELEASE_NOTES.md"]
        SITE["server/distribution-site/index.html"]
        ICONS["scripts/generate-icons.mjs"]
    end
    WF --> TEST
    TEST -->|"写 ::error:: 注解"| Checks["Checks 页面"]
    WF -->|"注入 AURORA_BUILD_VERSION"| Build["build-variant.mjs"]
    ICONS -->|"mipmap-anydpi-v26 等资源"| APK["Android 构建产物"]
    REL -.->|"描述同一版本的行为变化"| SITE
    BUILD -.->|"打包 APK 与桌面包"| SITE
```

**图表来源**

- [.github/workflows/build-windows.yml:1-56](../../.github/workflows/build-windows.yml#L1-L56)
- [scripts/ci-cargo-test.sh:1-34](../../scripts/ci-cargo-test.sh#L1-L34)
- [scripts/generate-icons.mjs:167-258](../../scripts/generate-icons.mjs#L167-L258)

**Section sources**

- [.github/workflows/build-windows.yml:1-56](../../.github/workflows/build-windows.yml#L1-L56)
- [server/distribution-site/index.html:20-32](../../server/distribution-site/index.html#L20-L32)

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

- [scripts/ci-cargo-test.sh:1-34](../../scripts/ci-cargo-test.sh#L1-L34)
- [.github/workflows/build-windows.yml:44-58](../../.github/workflows/build-windows.yml#L44-L58)
- [.github/workflows/build-windows.yml:155-185](../../.github/workflows/build-windows.yml#L155-L185)
- [server/distribution-site/index.html:20-32](../../server/distribution-site/index.html#L20-L32)
- [server/distribution-site/index.html:631-645](../../server/distribution-site/index.html#L631-L645)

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

    Dev->>GH: push tag v*
    GH->>Test: bash scripts/ci-cargo-test.sh
    Test-->>GH: 输出 ::error:: 注解（仅失败时）
    GH->>Build: node scripts/build-variant.mjs <variant>
    Build->>Build: 读取 AURORA_BUILD_VERSION
    Build-->>GH: 安装包与 APK 产物
    GH->>GH: Verify tag matches package version
    GH->>Notes: 由维护者编写版本说明
    Notes-->>Site: 人工同步到下载卡片与 LD+JSON
```

**图表来源**

- [.github/workflows/build-windows.yml:1-58](../../.github/workflows/build-windows.yml#L1-L58)
- [.github/workflows/build-windows.yml:155-185](../../.github/workflows/build-windows.yml#L155-L185)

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

- [scripts/ci-cargo-test.sh:9-34](../../scripts/ci-cargo-test.sh#L9-L34)

#### 关键实现特征

- **`--no-fail-fast` 与注解的关系**：脚本依赖该标志让 cargo 跑完全部测试再退出，从而一次执行就能收集所有失败用例名，而不是只报第一个。
- **失败用例名识别规则**：`awk` 进入 `failures:` 段落之后，只匹配「缩进的、形如模块名或 `模块::方法` 的路径」，每命中一条就输出一行 `::error::FAILED <名字>`，累计到 20 条即停止解析。这种白名单式匹配避免了把普通日志行误判为用例名。
- **编译错误与断言错误的分流**：先用正则挑出 Cargo 自身的 `error[E...]` 或 `error:` 开头行，再显式排除包含 `test failed, to rerun` 与 `target failed` 的行，防止把测试框架的收尾行当成编译错误重复上报。
- **panic 定位信息**：对每条 `---- ... stdout ----` 块取后续 3 行，筛出含 `panicked at`、`assertion`、`left:`、`right:` 的内容，最多保留 12 行，便于快速判断断言差异方向。
- **空日志兜底**：若退出码非 0 但日志为空（典型场景是进程被信号杀死），显式输出一条说明，避免「失败却看不到原因」。

**Section sources**

- [scripts/ci-cargo-test.sh:1-34](../../scripts/ci-cargo-test.sh#L1-L34)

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

- [.github/workflows/build-windows.yml:44-58](../../.github/workflows/build-windows.yml#L44-L58)
- [.github/workflows/build-windows.yml:155-185](../../.github/workflows/build-windows.yml#L155-L185)

#### 三条版本规则

| 规则 | 实现位置 | 含义 |
| --- | --- | --- |
| tag 与 `package.json` 大版本对齐 | `Verify tag matches package version` 步骤 | 精确相等或前缀匹配均视为合法 |
| 小版本第四段不要求回写 | 同上，配合内联注释 | `vX.Y.Z.W` 允许 `package.json` 停在 `X.Y.Z` |
| 资产命名使用完整版本 | `Prepare release assets` 步骤 | 文件名取自 tag 去掉前缀后的字符串 |

此外，发布步骤在生成 `SHA256SUMS.txt` 时使用 LF 换行（`WriteAllText` + `` "`n" ``），注释解释了这样做的必要性：Windows 默认的 CRLF 会让跨平台用户在 `sha256sum -c` 校验时报「No such file or directory」。

**Section sources**

- [.github/workflows/build-windows.yml:44-58](../../.github/workflows/build-windows.yml#L44-L58)
- [.github/workflows/build-windows.yml:155-185](../../.github/workflows/build-windows.yml#L155-L185)

### 组件三：图标生成脚本与 Android 资源版本化

`scripts/generate-icons.mjs` 用 Node.js 内置模块（`fs`、`path`、`zlib`）自行实现了 CRC32、PNG 分块编码、ICO 封装与像素绘制，不依赖任何第三方图像库。它的输出分为两大目的地：

- **桌面图标**：写入 `src-tauri/icons/`，包括 1024px 主图、多尺寸 PNG 与一个聚合多帧的 `icon.ico`；
- **Android 资源**：写入 `src-tauri/gen/android/app/src/main/res/`，覆盖五种密度（mdpi/hdpi/xhdpi/xxhdpi/xxxhdpi）的方形图标、圆形图标与透明前景层，另外生成 `drawable/ic_launcher_background.xml` 矢量底板与 `mipmap-anydpi-v26/ic_launcher.xml`、`ic_launcher_round.xml` 自适应图标定义。

其中与版本发布最相关的细节是：**渲染函数被拆成 `plate` 与透明前景两条路径**。桌面走 `plate = true` 的合成路径，脚本注释说明这条路径的算术保持逐位一致，以保证既有桌面产物字节级不变；Android 走 `plate = false` 的前景路径，配合 `shrink` 参数把图案缩进 66/108 安全区。这解释了为何 Android 侧能替换掉模板遗留的绿色机器人图标而不破坏桌面端产物。

此外脚本会主动删除无人引用的旧模板资源（`drawable-v24/ic_launcher_foreground.xml`），确保清理动作随图标生成一并落地。

**Section sources**

- [scripts/generate-icons.mjs:1-200](../../scripts/generate-icons.mjs#L1-L200)
- [scripts/generate-icons.mjs:200-258](../../scripts/generate-icons.mjs#L200-L258)

### 组件四：发布说明与分发站版本卡

`RELEASE_NOTES.md` 采用「最新版本在最上方」的倒序结构，每条版本标题后跟一组加粗条目描述。与本页主题相关的两个事实值得单列：

- **`generate-icons.mjs` 的渲染分层**：发布说明记录了 renderer 拆分带来的约束——默认路径逐位一致，桌面图标哈希前后不变，属于「无行为变更的重构」。
- **Android 侧版本元数据的局限**：APK 内部 `versionName` 仍停留在三段 semver（Tauri 的限制），因此系统「应用信息」无法区分新增的第四段小版本，只能靠 SHA256 或图标识别。这一点直接影响用户对「页面写的版本号」与「装机看到的版本号」之间差异的理解。

分发站点方面，`index.html` 的 `SoftwareApplication` 结构化数据同时携带 `softwareVersion` 与指向具体安装包的 `downloadUrl`；正文下载卡片则用标签文案标注各变体（推荐标准版、地区限制版、Linux 预览版、Android 实验版）。这意味着同一个版本字符串出现在**结构化数据**与**人类可读文案**两处，任何一处漏改都会造成页面内部不一致。

**Section sources**

- [RELEASE_NOTES.md:1-12](../../RELEASE_NOTES.md#L1-L12)
- [server/distribution-site/index.html:20-32](../../server/distribution-site/index.html#L20-L32)
- [server/distribution-site/index.html:631-645](../../server/distribution-site/index.html#L631-L645)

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
```

**图表来源**

- [.github/workflows/build-windows.yml:30-58](../../.github/workflows/build-windows.yml#L30-L58)
- [scripts/generate-icons.mjs:167-200](../../scripts/generate-icons.mjs#L167-L200)

### 耦合与契约

| 依赖方向 | 类型 | 说明 |
| --- | --- | --- |
| `build-windows.yml` → `ci-cargo-test.sh` | 强 | 脚本缺失会导致测试步骤直接失败 |
| `build-windows.yml` → `scripts/build-variant.mjs` | 强 | 打包与版本注入均由该脚本承担 |
| `ci-cargo-test.sh` → `src-tauri/Cargo.toml` | 强 | 通过 `--manifest-path` 显式指定 crate |
| `generate-icons.mjs` → 项目根目录 | 强 | 使用 `process.cwd()` 解析相对路径，必须在仓库根执行 |
| `RELEASE_NOTES.md` ↔ `index.html` | 弱 | 纯人工同步，无自动校验 |

值得注意的是最后一行：发布说明与分发站之间没有代码级的联动机制，版本一致性完全依赖发布者的手工操作。这是当前流程中最容易遗漏的环节。

**Section sources**

- [scripts/ci-cargo-test.sh:9-11](../../scripts/ci-cargo-test.sh#L9-L11)
- [scripts/generate-icons.mjs:167-170](../../scripts/generate-icons.mjs#L167-L170)
- [.github/workflows/build-windows.yml:155-185](../../.github/workflows/build-windows.yml#L155-L185)

## 性能考量

- **注解生成成本极低**：脚本只做文本扫描，不重新编译；代价在于失败时会额外读取整个日志文件若干次（正则、awk、grep 各一次），对于测试输出量大的运行可忽略不计。
- **`--no-fail-fast` 的取舍**：牺牲「第一时间中断」来换取完整的失败清单，适合 CI 场景下希望一次暴露全部问题的需求。
- **图标生成的计算密集部分**：`render` 函数对每个像素执行多次插值与三角运算，1024px 主图的开销明显大于小尺寸；由于仅在图标变更时手动执行，不影响常规构建时间。
- **前端先于 cargo 构建**：流水线注释指出 Tauri 的 `generate_context!` 会在编译期内嵌前端产物，因此顺序固定为 TypeScript 类型检查 → Vite 构建 → Rust 测试 → 打包，不可调换。

**Section sources**

- [scripts/ci-cargo-test.sh:9-13](../../scripts/ci-cargo-test.sh#L9-L13)
- [.github/workflows/build-windows.yml:38-52](../../.github/workflows/build-windows.yml#L38-L52)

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

### 安卓线的发布约定

桌面 CI 只在 `push.tags: v*` 上触发，因此安卓线刻意不使用 `v*`：

- 安卓代码走 `aurora-launcher-android` 分支，与 `main` 共用同一份 Rust 后端，只在启动链上分叉；
- 安卓发版用 `android-<版本>` tag，这样不会触发 `build-windows.yml` 重刷同一条 Release 里的 10 个桌面包、也不会覆盖 `SHA256SUMS.txt`；
- APK 命名为 `Aurora-Launcher-<版本>-<arm64|armv7|universal>-release.apk`，包内 `versionName` 受 Tauri 限制仍是三段 semver，分辨具体包以 SHA256 为准；
- Java 运行层以 `server/distribution-site/download/runtimes/android/aurora-android-jre-index.json` 为准：新条目 **append** 到 `entries` 末尾、不重排旧条目（`pick_entry_for` 按 `abi` + 需要的 Java 主版本挑选，与顺序无关，但重排会让线上索引与提交历史难以对照）；
- 下载兜底顺序是「分发站 → GitHub/Gitee 分支上的仓库副本 → `android-*` tag → `v*` tag → `releases/latest`」，其中 `releases/latest` 在分线之后归桌面线，只作最后兜底。

**Section sources**

- [.github/workflows/build-windows.yml:1-10](../../.github/workflows/build-windows.yml#L1-L10)
- [src-tauri/src/android_runtime.rs:200-231](../../src-tauri/src/android_runtime.rs#L200-L231)
- [server/distribution-site/download/runtimes/android/aurora-android-jre-index.json:1-40](../../server/distribution-site/download/runtimes/android/aurora-android-jre-index.json#L1-L40)

### 建议的排障顺序

1. 先确认失败属于编译期还是断言期——两者在注解前缀上不同（`cargo:` 与 `FAILED`）；
2. 断言失败时优先读 panic 首行，通常足以判断是数值偏差还是逻辑分支错误；
3. 若怀疑是环境问题（缺依赖、路径分隔符、CRLF），对照流水线的平台专用步骤处理；
4. 版本类问题统一回到「tag、`package.json`、`index.html`、`RELEASE_NOTES.md`」四处做一次交叉核对。

**Section sources**

- [scripts/ci-cargo-test.sh:14-34](../../scripts/ci-cargo-test.sh#L14-L34)
- [.github/workflows/build-windows.yml:155-185](../../.github/workflows/build-windows.yml#L155-L185)
- [RELEASE_NOTES.md:1-12](../../RELEASE_NOTES.md#L1-L12)

## 结论

围绕「CI 测试注解与发布清单」这一主题，仓库形成了一个闭环：`ci-cargo-test.sh` 解决了只读权限下无法定位失败用例的问题；`build-windows.yml` 用环境变量与校验步骤守住 tag 与版本的一致性；`generate-icons.mjs` 保证桌面与 Android 两端资源可在同一次变更中演进且不破坏既有产物；`RELEASE_NOTES.md` 与 `index.html` 则共同承担向用户传达版本信息的职责。

当前流程的主要改进空间在于**版本字符串的同步仍是人工动作**：发布说明、分发站结构化数据与下载卡片文案三者之间没有任何自动化校验。若能在发布阶段增加一步比对，即可消除这类漂移风险。