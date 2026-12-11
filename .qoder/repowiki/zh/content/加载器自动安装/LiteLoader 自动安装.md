# LiteLoader 自动安装

<cite>
**本文引用的文件**
- [loaders.rs](file://src-tauri/src/loaders.rs)
- [lib.rs](file://src-tauri/src/lib.rs)
</cite>

## 目录
1. [简介](#简介)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [详细组件分析](#详细组件分析)
6. [依赖关系分析](#依赖关系分析)
7. [性能考量](#性能考量)
8. [故障排查指南](#故障排查指南)
9. [结论](#结论)
10. [附录：典型配置片段与产物](#附录典型配置片段与产物)

## 简介

本章节说明启动器中 LiteLoader 加载器的自动安装机制。该功能读取 LiteLoader 官方元数据，按版本定位快照构建信息，预下载核心 JAR 与其声明的依赖到实例目录，并生成 launchwrapper 风格的版本 JSON，使已有原版 Minecraft 实例可直接运行包含 LiteLoader 的游戏。

其目标读者既包括需要理解实现细节的工程人员，也包括希望了解“一键安装会做什么”的普通用户。

关键行为概览：

- 只支持 1.12.2 及更早的 Minecraft；更高版本直接返回错误。
- 从 `LITELOADER_META` 所指的官方地址取得版本映射。
- 通过 `/versions/{minecraft}` 取构建节点，再进入 `com.mumfrey:liteloader` 得到 `version`、`md5` 和依赖列表。
- 用 `maven-metadata.xml` 解析时间戳与 buildNumber，拼接最终快照文件名；无法解析时回退为固定名。
- 校验下载的 JAR 是否包含 `LiteLoaderTweaker.class`。
- md5 不一致则记录警告但不中断安装。
- 把核心与所有依赖下载到 `<game>/libraries` 的标准 Maven 路径。
- 写出继承原版 `{minecraft}.json` 的 `{minecraft}-LiteLoader.json`，设置 mainClass 与 tweakClass，并拼接原版 `minecraftArguments`。

**章节来源**
- [loaders.rs:918-1150](file://src-tauri/src/loaders.rs#L918-L1150)
- [lib.rs:3520-3545](file://src-tauri/src/lib.rs#L3520-L3545)

## 项目结构

LiteLoader 自动安装逻辑集中在 Rust 后端代码中：

| 文件 | 职责 |
|---|---|
| [loaders.rs](file://src-tauri/src/loaders.rs) | 实现安装主流程、仓库基址选择、Maven 相对路径计算、时间戳快照文件名解析、JAR 内容校验、依赖预下载与版本 JSON 生成。 |
| [lib.rs](file://src-tauri/src/lib.rs) | 注册 LiteLoader 加载器类别、提示文案和外部页面；转发到安装函数。 |

```mermaid
graph TB
    A["用户界面"] --> B["加载器安装入口"]
    B --> C["LiteLoader 安装流程"]
    C --> D["读取 LITELOADER_META 官方元数据"]
    C --> E["解析 /versions/minecraft 节点"]
    C --> F["取出 com.mumfrey:liteloader 构建"]
    C --> G["解析 maven-metadata.xml 快照名"]
    C --> H["下载并校验 LiteLoader 核心 JAR"]
    C --> I["收集并预下载全部依赖"]
    C --> J["写入 <game>/libraries"]
    C --> K["生成 {minecraft}-LiteLoader.json"]
    K --> L["启动时使用 Launchwrapper + Tweaker"]
```

**图表来源**
- [loaders.rs:918-1150](file://src-tauri/src/loaders.rs#L918-L1150)
- [lib.rs:3520-3545](file://src-tauri/src/lib.rs#L3520-L3545)

**章节来源**
- [loaders.rs:918-1150](file://src-tauri/src/loaders.rs#L918-L1150)
- [lib.rs:3520-3545](file://src-tauri/src/lib.rs#L3520-L3545)

## 核心组件

### install_liteloader

`install_liteloader` 是本次安装的顶层异步函数。它完成以下步骤：

1. 根据实例 ID 找到游戏目录。
2. 先确保存在对应 Minecraft 原版客户端。
3. 获取并解析 `LITELOADER_META`。
4. 通过 `/versions/{minecraft}` 验证 Minecraft 版本是否在官方元数据范围内。
5. 进入 `snapshots/com.mumfrey:liteloader`，取出 `version` 与 `md5`。
6. 解析 `maven-metadata.xml`，组合出带时间戳的快照核心 JAR 名称。
7. 下载核心 JAR，检查是否为 ZIP/JAR 且包含指定类。
8. 若官方 md5 与实际不一致，仅记录告警日志，继续放行。
9. 合并 `snapshots/libraries`、artifact 的 `libraries` 以及核心坐标。
10. 逐个预下载到 `<game>/libraries`，同时为 SNAPSHOT 坐标补齐真实快照名。
11. 将核心 JAR 存入 `-SNAPSHOT` 约定的路径。
12. 读取原版版本 JSON，拼接到新版本 JSON 的 `minecraftArguments`。
13. 写出 `{minecraft}-LiteLoader.json`，设置 Launchwrapper 主类与 Tweaker。
14. 调用安装完成收尾函数，记录日志。

关键实现位置可参考：

- 函数签名与初始参数处理。
- 官方元数据解析、版本号提取、md5 提取。
- `maven-metadata.xml` 读取与文件名分支。
- JAR 包含性与 MD5 比较。
- 双数组依赖合并。
- 预下载循环、SNAPSHOT 补全。
- 原版的 `minecraftArguments` 继承与 JSON 字段拼装。

**章节来源**
- [loaders.rs:918-1150](file://src-tauri/src/loaders.rs#L918-L1150)

### snapshot_file_name

该函数从 `maven-metadata.xml` 字符串中提取 `<timestamp>` 与 `<buildNumber>`，返回形如 `YYYYMMDDHHMMSS.NNNNNN-BUILDNUM` 的时间戳编号。

它的输入来自 Maven 快照仓库的元数据，输出用于构造真实 JAR 名。当 XML 缺少所需标签或格式不合法时返回空，表示不可用，上层应使用稳定回退名。

**章节来源**
- [loaders.rs:874-886](file://src-tauri/src/loaders.rs#L874-L886)
- [loaders.rs:1490-1499](file://src-tauri/src/loaders.rs#L490-L499)

### library_repo_base

该函数决定某个依赖应去哪个基础仓库：

| 输入特征 | 使用的仓库基址 |
|---|---|
| 声明了非空 `url` | 优先使用声明仓库（去掉末尾斜杠） |
| 以 `org.spongepowered:` 开头 | Sponge 仓库 |
| 以 `org.ow2.asm:` 开头 | Maven Central |
| 其余情况 | `https://libraries.minecraft.net` |

**章节来源**
- [loaders.rs:887-901](file://src-tauri/src/loaders.rs#L887-L901)
- [loaders.rs:1509-1521](file://src-tauri/src/loaders.rs#L1509-L1521)

### maven_relative_path

该函数把 Maven 坐标 `groupId:artifactId:version` 转换为 `<groupPath>/<artifact>/<version>/<artifact>-<version>.jar` 形式的相对路径。例如：

- `com.mumfrey:liteloader:1.12.2-SNAPSHOT` → `com/mumfrey/liteloader/1.12.2-SNAPSHOT/liteloader-1.12.2-SNAPSHOT.jar`
- `net.minecraft:launchwrapper:1.12` → `net/minecraft/launchwrapper/1.12/launchwrapper-1.12.jar`

若坐标字段不是三段式，则返回空字符串；调用方应避免使用这样的坐标进行文件系统写入。

**章节来源**
- [loaders.rs:902-914](file://src-tauri/src/loaders.rs#L902-L914)
- [loaders.rs:1505-1508](file://src-tauri/src/loaders.rs#L1505-L1508)

### verify_jar_contains

该函数先把字节数与 ZIP 魔数 `PK` 作为第一道防御，再用 ZIP 归档库遍历 JAR 条目。只要发现目标类路径相等就返回成功；遇到非 ZIP 字节或归档损坏则返回错误。

对 LiteLoader 而言，它用来确认下载的确实是可用的 LiteLoader 核心包。

**章节来源**
- [loaders.rs:1262-1275](file://src-tauri/src/loaders.rs#L1262-L1275)

## 架构总览

下图展示一次完整 LiteLoader 自动安装的端到端调用链。

```mermaid
sequenceDiagram
    participant UI as "用户界面"
    participant Loader as "加载器路由"
    participant Installer as "install_liteloader"
    participant Meta as "dl.liteloer.com 元数据"
    participant Repo as "mumfrey.com 或三方仓库"
    participant Disk as "实例 game 目录"
    participant VersionJson as "{minecraft}-LiteLoader.json"

    UI->>Loader: "创建或升级 LiteLoader 实例"
    Loader->>Installer: "传入 appHandle 与 instanceId"
    Installer->>Disk: "检查原版 Minecraft"
    Installer->>Meta: "GET versions.json"
    Meta-->>Installer: "JSON 元数据"
    Installer->>Meta: "读取 /versions/{minecraft}"
    Meta-->>Installer: "Snapshots 节点"
    Installer->>Repo: "GET maven-metadata.xml"
    Repo-->>Installer: "XML 元数据"
    Installer->>Repo: "GET 核心 liteloader-{...}.jar"
    Repo-->>Installer: "字节流"
    Installer->>VersionJson: "校验 JAR 与 md5"
    Installer->>Repo: "按需预下载依赖"
    Repo-->>Installer: "依赖文件"
    Installer->>Disk: "写入 <game>/libraries"
    Installer->>Disk: "写入 {minecraft}-LiteLoader.json"
    VersionJson-->>UI: "安装完成并可启动"
```

**图表来源**
- [loaders.rs:918-1150](file://src-tauri/src/loaders.rs#L918-L1150)
- [lib.rs:3520-3545](file://src-tauri/src/lib.rs#L3520-L3545)

## 详细组件分析

### 元数据版本约束与错误分支

官方元数据只能保证到 1.12.2。若请求的 Minecraft 版本没有 `/versions/{minecraft}` 节点，函数立即返回错误，消息指出最高支持 1.12.2 且不包含该版本。这避免了在不受支持的版本上继续构造不完整安装。

随后还要查找 `snapshots/com.mumfrey:liteloader` 对象；缺少时抛出“缺少构建信息”。只有拿到 artifact 后才会继续读取 `version` 与 `md5`；两者均提供默认回退，但真正危险的校验发生在后续。

**章节来源**
- [loaders.rs:925-950](file://src-tauri/src/loaders.rs#L925-L950)

### 快照文件名解析与核心 JAR 定位

```mermaid
flowchart TD
    Start(["开始"]) --> ReadMetadata["读取 maven-metadata.xml"]
    ReadMetadata --> ParseOk{"能解析 timestamp 与 buildNumber？"}
    ParseOk -->|是| SnapshotName["liteloader-版本-时间戳-构建号.jar"]
    ParseOk -->|否| StableName["liteloader-版本字符串.jar"]
    SnapshotName --> FetchCore["拼接核心 JAR URL 并下载"]
    StableName --> FetchCore
    FetchCore --> VerifyJar{"JAR 含 LiteLoaderTweaker？"}
    VerifyJar -->|否| Abort["中止安装并报告缺失"]
    VerifyJar -->|是| CheckMd5{"MD5 是否等于官方值？"}
    CheckMd5 -->|否| Warn["记录警告并按有效 JAR 放行"]
    CheckMd5 -->|是| Continue["继续依赖下载"]
    Warn --> Continue
    Continue --> End(["结束"])
    Abort --> End
```

**图表来源**
- [loaders.rs:953-980](file://src-tauri/src/loaders.rs#L953-L980)
- [loaders.rs:874-886](file://src-tauri/src/loaders.rs#L874-L886)
- [loaders.rs:1262-1275](file://src-tauri/src/loaders.rs#L1262-L1275)

具体规则如下：

| 步骤 | 行为 |
|---|---|
| 元数据读取失败 | 回退成 `liteloader-{version_str}.jar`。 |
| 成功解析时间戳 | 组装 `liteloader-{minecraft}-{timestamp}-{build}.jar`。 |
| 未解析时间戳 | 使用 `liteloader-{version_str}.jar`。 |
| JAR 不是 ZIP 或无目标类 | 返回错误。 |
| md5 不匹配 | 记录告警文本，但继续安装。 |

这里的设计目标是“尽可能让用户可用”，而不是因为镜像更新、缓存刷新导致的哈希差异而拒绝一切安装。

**章节来源**
- [loaders.rs:953-980](file://src-tauri/src/loaders.rs#L953-L980)
- [loaders.rs:874-886](file://src-tauri/src/loaders.rs#L874-L886)
- [loaders.rs:1262-1275](file://src-tauri/src/loaders.rs#L1262-L1275)

### 依赖收集策略

依赖来源有两个：

1. `snapshots` 节点下的 `libraries` 数组，每个元素通常有 `name` 和可选 `url`。
2. artifact 对象自身的 `libraries` 数组。

两个数组都只按 `name` 去重；已出现过的 Maven 坐标不会被重复添加。核心坐标 `com.mumfrey:liteloader:{version_str}` 也会加入集合，并在后续预下载循环中被显式跳过，因为它已经在前面单独处理。

```mermaid
flowchart TD
    Entry(["开始合并依赖"]) --> AddCore["加入核心坐标"]
    AddCore --> SnapLibs{"存在 snapshots/libraries？"}
    SnapLibs -->|是| MergeSnap["按 name 去重并入集"]
    SnapLibs -->|否| ArtifactLibs{"存在 artifact.libraries？"}
    MergeSnap --> ArtifactLibs
    ArtifactLibs -->|是| MergeArtifact["按 name 去重并入集"]
    ArtifactLibs -->|否| LoopPre["进入预下载循环"]
    MergeArtifact --> LoopPre
```

**图表来源**
- [loaders.rs:985-1024](file://src-tauri/src/loaders.rs#L985-L1024)

**章节来源**
- [loaders.rs:985-1024](file://src-tauri/src/loaders.rs#L985-L1024)

### 依赖预下载与 SNAPSHOT 补全

预下载阶段逐个处理依赖：

| 类型 | 处理方式 |
|---|---|
| LiteLoader 核心坐标 | 跳过，避免覆盖已经写好的副本。 |
| 普通坐标 | 用 `library_repo_base` 与 `maven_relative_path` 求出完整 URL，下载后原子写入 `<game>/libraries`。 |
| `-SNAPSHOT` 坐标 | 向同组目录读取 `maven-metadata.xml`，用 `snapshot_file_name` 解析真实时间戳编号，再按 `groupId/artifact/version/artifact-version-timestamp-build.jar` 构造 URL。 |

如果某 SNAPSHOT 依赖的元数据无法解析为时间戳，则返回错误，阻止安装；这意味着该依赖被判定为不可用。对普通依赖而言，仓库 404 或网络异常会在 HTTP 层传播错误并中断安装。

写入前还会跳过已存在的本地文件，从而允许重试并降低重复下载量。

**章节来源**
- [loaders.rs:1025-1090](file://src-tauri/src/loaders.rs#L1025-L1090)
- [loaders.rs:887-914](file://src-tauri/src/loaders.rs#L887-L914)
- [loaders.rs:874-886](file://src-tauri/src/loaders.rs#L874-L886)

### launchwrapper 风格版本 JSON

安装最后生成的版本 JSON 位于：

```
<game>/versions/{minecraft}-LiteLoader/{minecraft}-LiteLoader.json
```

关键字段如下：

| 字段 | 取值或来源 |
|---|---|
| `id` | `{minecraft}-LiteLoader` |
| `inheritsFrom` | 原版 `{minecraft}` |
| `mainClass` | `net.minecraft.launchwrapper.Launch` |
| `minecraftArguments` | `--tweakClass com.mumfrey.liteloader.launch.LiteLoaderTweaker` 拼接原版 `minecraftArguments` |
| `type` | `release` |
| `time` / `releaseTime` | 生成时使用的固定时间标识 |
| `libraries` | 由核心与预下载依赖推导出的列表 |

依赖条目会根据 declared URL 决定是否显式声明 `url`：

- 若依赖在声明时就带有仓库地址，则写入该地址。
- 否则查询 `library_repo_base`；只有仓库不是默认图形网地址时才写入 `url`。
- 这样可以保持 JSON 对默认 Maven Central 路径更简洁。

最终通过原子写入完成版本 JSON 持久化，减少损坏风险。

**章节来源**
- [loaders.rs:1091-1147](file://src-tauri/src/loaders.rs#L1091-L1147)

## 依赖关系分析

LiteLoader 自动安装对外部资源有四类依赖：

| 依赖 | 用途 | 失败影响 |
|---|---|---|
| `LITELOADER_META` | 获取版本、md5 与依赖列表 | 元数据解析失败直接中止 |
| mumfrey.com 快照仓库 | 下载核心与 maven-metadata.xml | 核心无法获取则安装失败 |
| 声明依赖仓库 | 预下载 launchwrapper、ASM、Mixin 等 | 任一失败都会中断安装 |
| 原版 `{minecraft}.json` | 继承 minecraftArguments | 找不到原版 JSON 时中止 |

内部辅助函数之间的依赖关系如下：

```mermaid
classDiagram
    class InstallLiteLoader {
        +读取实例
        +抓取官方元数据
        +定位 Minecraft 节点
        +解析快照核心 JAR
        +预下载依赖
        +写出版本 JSON
    }
    class SnapshotParser {
        +parse(metadata_xml)
    }
    class RepositoryResolver {
        +repo_base(name, declared)
        +relative_path(name)
    }
    class JarValidator {
        +verify(bytes, entry)
    }

    InstallLiteLoader --> SnapshotParser : "解析 maven-metadata.xml"
    InstallLiteLoader --> RepositoryResolver : "决定下载路径"
    InstallLiteLoader --> JarValidator : "校验 LiteLoader 核心"
```

**图表来源**
- [loaders.rs:918-1150](file://src-tauri/src/loaders.rs#L918-L1150)
- [loaders.rs:874-914](file://src-tauri/src/loaders.rs#L874-L914)
- [loaders.rs:1262-1275](file://src-tauri/src/loaders.rs#L1262-L1275)

**章节来源**
- [loaders.rs:918-1150](file://src-tauri/src/loaders.rs#L918-L1150)
- [loaders.rs:874-914](file://src-tauri/src/loaders.rs#L874-L914)
- [loaders.rs:1262-1275](file://src-tauri/src/loaders.rs#L1262-L1275)

## 性能考量

当前实现侧重正确性与可用性，以下特性直接影响预下载性能：

- 依赖预下载顺序取决于依赖清单顺序，不存在并发控制。大型依赖较多时可能串行占用较长安装时间。
- 每次安装都会重新尝试读取官方元数据与依赖；`{game}/libraries` 下已存在的文件会被跳过，因此重试开销较低。
- 版本 JSON 使用 pretty 序列化，便于调试，但会增加磁盘写入体积。
- SWAP 相关优化方向包括：
  - 预下载阶段对同一依赖 URL 做一次本地存在判断后再发起请求。
  - 对超大 JAR 分块校验。
  - 对可忽略的网络错误进行降级重试。
  - 对第三方仓库做连接复用和并发分组。

这些是通用改进建议，并非必须改动即可运行的最小方案。

## 故障排查指南

### 元数据下载失败

现象：安装一开始即失败，并提示无法解析 LiteLoader 元数据，或提示官方不支持当前 Minecraft 版本。

排查要点：

- 检查 `http://dl.liteloader.com/versions/versions.json` 是否可达。
- 确认请求返回的是 JSON，而非被代理重定向后的 HTML。
- 若请求成功但 JSON 中没有 `/versions/{minecraft}`，说明该 Minecraft 不在官方支持范围内，最高只到 1.12.2。
- 注意错误消息中的具体版本号，可以据此判断是网络问题还是版本不满足要求。

**章节来源**
- [loaders.rs:928-940](file://src-tauri/src/loaders.rs#L928-L940)

### 仓库 404

现象：预下载依赖时报错，指向某个 group/artifact 路径，或仓库基址为 `https://libraries.minecraft.net`。

原因通常是：

- 声明依赖的仓库地址不可用。
- 目标构件已被清理或从未发布到该仓库。
- 代理未正确透传 404 响应。

处理方法：

- 先看错误中给出的 `base` 与 `relative` 路径，手动访问原始 URL。
- 若属于 `org.spongepowered`，应查 Sponge 官方 Maven 库。
- 若属于 `org.ow2.asm`，应从 Maven Central 取得。
- 其余情况可从图形网依赖地址或镜像站补充。
- 对于 LiteLoader 核心本身的 404，需退回 `liteloader-{version_str}.jar` 并确认该工件仍存在。

**章节来源**
- [loaders.rs:887-914](file://src-tauri/src/loaders.rs#L887-L914)
- [loaders.rs:1025-1090](file://src-tauri/src/loaders.rs#L1025-L1090)

### SNAPSHOT 解析失败

现象：安装中断，提示无法解析某个 SNAPSHOT 依赖。

触发条件是该依赖以 `-SNAPSHOT` 结尾，但同目录下 `maven-metadata.xml` 缺少 `<timestamp>`、`<buildNumber>` 或无法用现有解析逻辑识别。

解决方法：

- 打开 `${base}/${groupPath}/maven-metadata.xml`，确认是否存在 `versioning.snapshot.timestamp` 与 `buildNumber`。
- 若上游仓库返回旧版或非标准 XML，则需要改用已知可用的 SNAPSHOT 版本。
- 对于可恢复的错误，可通过删除已有残缺 JAR 后重试安装。

**章节来源**
- [loaders.rs:874-886](file://src-tauri/src/loaders.rs#L874-L886)
- [loaders.rs:1034-1070](file://src-tauri/src/loaders.rs#L1034-L1070)

### 1.13+ 不可用

现象：为 1.13 及以上版本创建 LiteLoader 实例时直接报错。

这是受控行为：官方元数据不包含高于 1.12.2 的适配节点，安装程序在检测到该情况后主动终止，不会尝试向下兼容。LiteLoader 在模组生态中主要面向老版本，较新的 Minecraft 应选择 Fabric、Forge 或其他现代加载器。

**章节来源**
- [loaders.rs:934-940](file://src-tauri/src/loaders.rs#L934-L940)
- [lib.rs:3520-3545](file://src-tauri/src/lib.rs#L3520-L3545)

### md5 不一致但仍能安装

现象：安装日志中出现 md5 不一致警告。

这是预期行为。当镜像缓存、官方站点替换或部署变更导致实际字节与官方文档不同，但只要 JAR 能被正确打开且包含 `LiteLoaderTweaker.class`，安装仍会继续。该策略可以降低轻度缓存漂移造成的安装失败。

**章节来源**
- [loaders.rs:968-980](file://src-tauri/src/loaders.rs#L968-L980)

## 结论

LiteLoader 自动安装是一个“低侵入、高容错”的半静态安装流程：它以官方元数据为准，保留 `maven-metadata.xml` 的真实快照语义，并通过 JAR 内容与 launchwrapper 版本 JSON 共同保证启动期定位准确。其关键设计是：

- 版本范围受限在 1.12.2 及以下。
- 核心工件至少要有合法的 ZIP 头和 LiteLoader Tweaker 类。
- 官方 md5 不一致视为警告，而不是致命错误。
- 所有依赖按 Maven 约定布局到 `<game>/libraries`。
- 生成的版本 JSON 严格继承原版 `minecraftArguments`，并以 `--tweakClass` 注入 LiteLoader 入口。

若未来需要扩展新版 LiteLoader 或引入并行下载与重试策略，可在当前模块边界内扩展依赖解析与下载调度，而不影响其它加载器的实现。

## 附录：典型配置片段与产物

以下列举实际安装产物的典型结构，不复制源码，只提供路径与字段含义。

### 安装结果目录结构

```text
<instance>/game/
├── versions/
│   ├── {minecraft}/
│   │   └── {minecraft}.json
│   └── {minecraft}-LiteLoader/
│       └── {minecraft}-LiteLoader.json
├── libraries/
│   ├── net/
│   │   └── minecraft/
│   │       └── launchwrapper/
│   │           └── 1.12/
│   │               └── launchwrapper-1.12.jar
│   ├── com/
│   │   └── mumfrey/
│   │       └── liteloader/
│   │           └── {version_str}/
│   │               └── liteloader-{version_str}.jar
│   └── org/
│       └── ow2/asm/
│           └── ...
```

### 生成的 LiteLoader 版本 JSON 关键字段

| 字段 | 示例语义 |
|---|---|
| `id` | `{minecraft}-LiteLoader` |
| `inheritsFrom` | 原版 `minecraft` 版本号 |
| `mainClass` | `net.minecraft.launchwrapper.Launch` |
| `minecraftArguments` | `--tweakClass com.mumfrey.liteloader.launch.LiteLoaderTweaker` 加上原版参数 |
| `libraries` | 核心坐标加全部预下载依赖 |

### 常用仓库选择速查

| 依赖坐标前缀 | 仓库基址 |
|---|---|
| `org.spongepowered:` | Sponge |
| `org.ow2.asm:` | Maven Central |
| 其余默认坐标 | `https://libraries.minecraft.net` |
| 声明过 `url` | 优先使用声明 URL |

**章节来源**
- [loaders.rs:1091-1147](file://src-tauri/src/loaders.rs#L1091-L1147)
- [loaders.rs:887-914](file://src-tauri/src/loaders.rs#L887-L914)
- [loaders.rs:1025-1090](file://src-tauri/src/loaders.rs#L1025-L1090)