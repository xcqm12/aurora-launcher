# 版本 JSON 解析与继承合并机制

<cite>
**本文引用的文件**
- [launch.rs](file://src-tauri/src/launch.rs)
</cite>

## 目录

1. [简介](#简介)
2. [项目结构定位](#项目结构定位)
3. [核心数据模型](#核心数据模型)
4. [架构总览](#架构总览)
5. [关键组件详细分析](#关键组件详细分析)
6. [依赖关系分析](#依赖关系分析)
7. [性能考虑](#性能考虑)
8. [故障排查指南](#故障排查指南)
9. [结论](#结论)
10. [附录：调用顺序与报错示例](#附录调用顺序与报错示例)

## 简介

本文档说明 Aurora Mod Manager 中 Minecraft 版本清单（version.json）的解析与继承合并机制。该机制位于 Rust 启动器后端 `src-tauri/src/launch.rs`，用于把 Mojang 官方 version.json 及其 `inheritsFrom` 派生版本转换为统一的内部结构，并导出可用于启动、下载和参数拼装的数据。

整个流程可以概括为三个阶段：

1. **解析阶段**：把磁盘上的 `versions/{id}/{id}.json` 或共享目录对应文件反序列化为 `VersionJson` 结构体。
2. **递归继承阶段**：若 `inheritsFrom` 非空，则先加载父版本 JSON，再用子版本覆盖父版本。
3. **合并阶段**：由 `merge_child` 完成字段级合并，最终返回一份既保留父集又应用子级增量的结果。

## 项目结构定位

版本 JSON 相关逻辑集中在单一模块文件中：

| 角色 | 路径 | 说明 |
| --- | --- | --- |
| 数据模型定义 | `src-tauri/src/launch.rs` | `VersionJson`、`Arguments`、`Library`、`Artifact`、`Extract`、`Rule`、`OsRule`、`AssetIndex`、`VersionDownloads`、`JavaVersion`、`Logging` 等结构体 |
| 递归加载 | `src-tauri/src/launch.rs` | `load_version` |
| 合并规则 | `src-tauri/src/launch.rs` | `merge_child` |
| 条件求值 | `src-tauri/src/launch.rs` | `collect_args`、`rules_allow`、`rule_matches` |
| 下载地址推导 | `src-tauri/src/launch.rs` | `library_artifact`、`maven_path` |
| 镜像映射 | `src-tauri/src/launch.rs` | `mirror_url_at`、`mirror_url`、`candidates` |
| 客户端 jar 判定 | `src-tauri/src/launch.rs` | `json_provides_client` |

```mermaid
graph TB
    Entry["版本解析入口<br/>load_version"]
    Parse["反序列化为 VersionJson"]
    Parent{"是否存在 inheritsFrom"}
    LoadParent["递归加载父版本 JSON"]
    Merge["merge_child 深度合并"]
    Model["VersionJson 数据模型"]
    Rules["规则评估<br/>rules_allow / rule_matches"]
    Args["参数收集<br/>collect_args"]
    Artifact["下载地址推导<br/>library_artifact"]
    Mirror["镜像映射<br/>mirror_url_at"]

    Entry --> Parse
    Parse --> Model
    Model --> Parent
    Parent -->|"是"| LoadParent
    LoadParent --> Merge
    Parent -->|"否"| Merge
    Model --> Rules
    Model --> Args
    Model --> Artifact
    Artifact --> Mirror
```

**图表来源**
- [launch.rs:70-97](file://src-tauri/src/launch.rs#L70-L97)
- [launch.rs:226-290](file://src-tauri/src/launch.rs#L226-L290)
- [launch.rs:291-330](file://src-tauri/src/launch.rs#L291-L330)
- [launch.rs:332-404](file://src-tauri/src/launch.rs#L332-L404)
- [launch.rs:406-453](file://src-tauri/src/launch.rs#L406-L453)
- [launch.rs:479-524](file://src-tauri/src/launch.rs#L479-L524)

**Section sources**
- [launch.rs:70-97](file://src-tauri/src/launch.rs#L70-L97)

## 核心数据模型

`VersionJson` 是与 Mojang version.json 字段直接对应的序列化结构体。它既是解析目标，也是继承合并的结果载体。

| 结构体字段 | serde 重命名 | 类型 | 含义 |
| --- | --- | --- | --- |
| `id` | — | `String` | 版本标识符；为空时回退为传入的路径 id |
| `inherits_from` | `inheritsFrom` | `Option<String>` | 父版本 id，非空时触发递归加载 |
| `main_class` | `mainClass` | `Option<String>` | Java 主类；子级存在时覆盖父级 |
| `minecraft_arguments` | `minecraftArguments` | `Option<String>` | 传统字符串型游戏参数 |
| `arguments` | — | `Option<Arguments>` | `game` 与 `jvm` 条件化参数列表 |
| `libraries` | — | `Option<Vec<Library>>` | 库集合，子级追加到父级尾部 |
| `asset_index` | `assetIndex` | `Option<AssetIndex>` | 资源索引元信息 |
| `assets` | — | `Option<String>` | 资产 id；子级存在时覆盖 |
| `downloads` | — | `Option<VersionDownloads>` | 包含 client artifact 的信息 |
| `java_version` | `javaVersion` | `Option<JavaVersion>` | 最低 Java majorVersion |
| `logging` | — | `Option<Logging>` | 日志配置 |
| `version_type` | `type` | `Option<String>` | 版本类型 |
| `client_jar_id` | 跳过序列化 | `Option<String>` | 内部字段，表示哪个版本提供 client jar |

### Arguments 结构

`Arguments` 只包含两个可选列表：

| 字段 | 含义 |
| --- | --- |
| `game` | 传给游戏的参数条目 |
| `jvm` | 传给 JVM 的参数条目 |

### Library 与依赖要素

| 字段 | 含义 |
| --- | --- |
| `name` | Maven 坐标名 |
| `downloads.artifact` | 默认 artifact |
| `downloads.classifiers` | 按 classifier 选择 artifact |
| `natives` | 原生包模板，键为平台名 |
| `rules` | 控制是否引入该库的条件 |
| `extract.exclude` | 解包排除项 |
| `url` | Maven 根地址 |

### Rule 与 OsRule

| 结构体 | 字段 | 作用 |
| --- | --- | --- |
| `Rule` | `action` | `allow` 或 `disallow` |
| `Rule` | `os` | 操作系统匹配条件 |
| `Rule` | `features` | 特性键值过滤 |
| `OsRule` | `name` | 当前只接受 Windows |
| `OsRule` | `arch` | 当前只接受 x86_64 |

**Section sources**
- [launch.rs:70-97](file://src-tauri/src/launch.rs#L70-L97)
- [launch.rs:99-112](file://src-tauri/src/launch.rs#L99-L112)
- [launch.rs:114-133](file://src-tauri/src/launch.rs#L114-L133)
- [launch.rs:135-152](file://src-tauri/src/launch.rs#L135-L152)

## 架构总览

```mermaid
classDiagram
    class LaunchContext {
        +instance_dir
        +game_dir
        +assets_root
        +libraries_root
        +shared_root
        +version_id
        +java
        +memory_mb
        +username
        +uuid
        +access_token
    }

    class VersionJson {
        +id
        +inherits_from
        +main_class
        +minecraft_arguments
        +arguments
        +libraries
        +asset_index
        +assets
        +downloads
        +java_version
        +logging
        +version_type
        -client_jar_id
    }

    class Arguments {
        +game
        +jvm
    }

    class Library {
        +name
        +downloads
        +natives
        +rules
        +extract
        +url
    }

    class LibraryDownloads {
        +artifact
        +classifiers
    }

    class Artifact {
        +path
        +sha1
        +size
        +url
    }

    class Extract {
        +exclude
    }

    class Rule {
        +action
        +os
        +features
    }

    class OsRule {
        +name
        +arch
    }

    class AssetIndex {
        +id
        +sha1
        +size
        +url
    }

    class VersionDownloads {
        +client
    }

    class JavaVersion {
        +major_version
    }

    class Logging {
        +client
    }

    Arguments --> VersionJson : "被引用"
    Library --> LibraryDownloads : "包含"
    LibraryDownloads --> Artifact : "引用"
    Library --> Extract : "可选择"
    Library --> Rule : "可选择"
    Rule --> OsRule : "可选择"
    VersionJson --> AssetIndex : "可选择"
    VersionJson --> VersionDownloads : "可选择"
    VersionJson --> JavaVersion : "可选择"
    VersionJson --> Logging : "可选择"
```

**图表来源**
- [launch.rs:70-152](file://src-tauri/src/launch.rs#L70-L152)

## 关键组件详细分析

### VersionJson 与官方字段对应关系

`VersionJson` 的设计目标是尽量贴近 Mojang 提供的 JSON，同时保留内部追踪所需的元数据。重要映射如下：

- `id` → `id`
- `inherits_from` → `inheritsFrom`
- `main_class` → `mainClass`
- `minecraft_arguments` → `minecraftArguments`
- `arguments.game` / `arguments.jvm` → `arguments.game` / `arguments.jvm`
- `libraries[]` → `libraries[]`
- `asset_index` → `assetIndex`
- `assets` → `assets`
- `downloads` → `downloads`
- `java_version.majorVersion` → `javaVersion.majorVersion`
- `logging` → `logging`
- `version_type` → `type`

内部字段 `client_jar_id` 不参与反序列化，由 `load_version` 或合并过程中维护，用于判断最终版本是否需要额外放入原版 client jar。

**Section sources**
- [launch.rs:70-97](file://src-tauri/src/launch.rs#L70-L97)

### load_version：递归加载与深度限制

`load_version` 的职责包括：

1. 根据深度上限判断是否继续。
2. 优先从实例目录 `versions/{id}/{id}.json` 读取；不存在时再尝试共享根目录中的相同路径。
3. 失败时返回具体错误信息。
4. 将文本反序列化为 `VersionJson`。
5. 若 `id` 为空，用调用时的 id 填充。
6. 若尚未设置 `client_jar_id`，设为当前版本 id。
7. 若存在 `inherits_from`，则递归加载父版本后再执行合并。

深度保护的具体阈值是大于 8 层时立即失败，不会继续向下遍历。这避免了环形或过深的继承链导致栈增长和启动卡顿。

```mermaid
flowchart TD
    Start["进入 load_version"] --> CheckDepth{"depth > 8"}
    CheckDepth -->|"是"| DepthError["返回「版本继承层级过深」"]
    CheckDepth -->|"否"| FindInstance["查找实例目录 JSON"]
    FindInstance --> Exists{"文件存在？"}
    Exists -->|"否"| FindShared["查找共享目录 JSON"]
    FindShared --> SharedExists{"共享文件存在？"}
    SharedExists -->|"否"| NotFound["返回「找不到版本 JSON」"]
    SharedExists -->|"是"| ReadFile["读取文本"]
    FindInstance -->|"是"| ReadFile
    ReadFile --> Deserialize["反序列化为 VersionJson"]
    Deserialize --> EmptyId{"id 是否为空？"}
    EmptyId -->|"是"| FillId["使用传入 id 填充"]
    EmptyId -->|"否"| ClientJarCheck{"是否已有 client_jar_id"}
    FillId --> ClientJarCheck
    ClientJarCheck -->|"否"| SetClientJar["设置为当前 id"]
    ClientJarCheck -->|"是"| InheritCheck{"是否存在 inheritsFrom"}
    SetClientJar --> InheritCheck
    InheritCheck -->|"是"| Recurse["递归加载父版本"]
    Recurse --> Merge["merge_child"]
    InheritCheck -->|"否"| Done(["返回版本"])
    Merge --> Done
```

**图表来源**
- [launch.rs:256-290](file://src-tauri/src/launch.rs#L256-L290)

**Section sources**
- [launch.rs:256-290](file://src-tauri/src/launch.rs#L256-L290)

### merge_child：完整合并规则

合并发生在“已加载父版本”和“当前子版本”之间。设计原则是：数组式增量字段追加，标量式字段覆盖，`id` 始终跟随子版本。

#### 追加类字段

| 字段 | 行为 |
| --- | --- |
| `libraries` | 子级 `libraries` 追加到父级列表尾部 |
| `arguments.game` | 子级条目追加到父级列表尾部 |
| `arguments.jvm` | 子级条目追加到父级列表尾部 |

#### 覆盖类字段

| 字段 | 行为 |
| --- | --- |
| `minecraft_arguments` | 子级存在时整体替换 |
| `main_class` | 子级存在时替换 |
| `asset_index` | 子级存在时替换 |
| `assets` | 子级存在时替换 |
| `downloads` | 子级存在时替换，并把 `client_jar_id` 设为子级 id |
| `java_version` | 子级存在时替换 |
| `logging` | 子级存在时替换 |
| `version_type` | 子级存在时替换 |
| `id` | 一律改为子级 id |

#### 继承来源保留规则

`inherits_from` 在合并后被刻意保留为继承链条来源。如果父版本已无继承来源，而子版本携带 `inheritsFrom`，则合并结果仍保持该继承标记。这样，当加载器后续检查 `json_provides_client` 时，可以判断该版本是否为继承型版本：继承型版本不应由加载器再次放入原版 client jar，避免重复安装。

```mermaid
flowchart TD
    Start(["开始合并"]) --> Libraries{"子级是否存在 libraries"}
    Libraries -->|"是"| ExtendLibs["子类追加到父类尾部"]
    Libraries -->|"否"| ArgsCheck
    ExtendLibs --> ArgsCheck{"子级是否存在 arguments"}
    ArgsCheck -->|"是"| ExtendArgs["game/jvm 分别追加"]
    ArgsCheck -->|"否"| ScalarCheck
    ExtendArgs --> ScalarCheck{"以下标量字段子级是否为空"}
    ScalarCheck -->|不为空| Override["逐项覆盖父级"]
    ScalarCheck -->|"全部为空"| IdSet
    Override --> IdSet["设置 parent.id = child.id"]
    IdSet --> Inherits{"parent.inherits_from 是否为空"}
    Inherits -->|"是"| KeepInherits["继承自 child.inherits_from"]
    Inherits -->|"否"| Result(["输出合并结果"])
    KeepInherits --> Result
```

**图表来源**
- [launch.rs:226-254](file://src-tauri/src/launch.rs#L226-L254)

**Section sources**
- [launch.rs:226-254](file://src-tauri/src/launch.rs#L226-L254)
- [launch.rs:1120-1133](file://src-tauri/src/launch.rs#L1120-L1133)

### library_artifact：下载地址推导流程

`library_artifact` 的目标是把 `Library` 转换为一个可直接下载的 `Artifact`。

推导顺序为：

1. 若 `library.downloads` 存在：
   - 若指定了 classifier，则在 `downloads.classifiers` 中按名称查找。
   - 否则取 `downloads.artifact`。
2. 若仍未获得 artifact：
   - 根据 `library.name` 和可选 classifier 通过 `maven_path` 推导相对路径。
   - Maven 分组点号会被转换为斜杠分隔路径。
   - 最后拼接 `library.url` 或默认仓库 `https://libraries.minecraft.net/`。

对 native 包的扩展流程是：

1. 从 `natives.windows` 模板取得原生包 name。
2. 把模板中的 `${arch}` 替换为 `64`。
3. 再以该 classifier 重新查询 `downloads.classifiers`。
4. 若仍无显式 artifact，则回到 `library_artifact` 的 Maven URL 推导分支。

```mermaid
flowchart TD
    Start(["library_artifact"]) --> HasDownloads{"是否存在 downloads"}
    HasDownloads -->|"否"| MavenFallback["走 maven_path 推导"]
    HasDownloads -->|"是"| HasClassifier{"是否指定 classifier"}
    HasClassifier -->|"是"| Classifiers{"classifiers 中是否存在同名分类"}
    HasClassifier -->|"否"| ArtifactOnly{"是否存在 artifact"}
    Classifiers -->|"是"| ReturnClassified["返回 classifiers 中的 artifact"]
    Classifiers -->|"否"| MavenFallback
    ArtifactOnly -->|"是"| ReturnArtifact["返回 artifact"]
    ArtifactOnly -->|"否"| MavenFallback
    MavenFallback --> BuildPath["按 group/artifact/version/name 构建路径"]
    BuildPath --> BaseUrl["使用 url 或默认库域名"]
    BaseUrl --> ReturnMaven["返回推导出的 Artifact"]
```

**图表来源**
- [launch.rs:406-453](file://src-tauri/src/launch.rs#L406-L453)
- [launch.rs:439-453](file://src-tauri/src/launch.rs#L439-L453)

### 原生包与 natives.windows 替换

native 包通过 `Library.natives` 中的平台键进行选择。当前实现仅读取 `windows` 键，并强制把 `${arch}` 模板变量替换为 `64`。因此：

- 若未定义 `natives.windows`，原生包不会被选择。
- 若模板不含 `${arch}`，仍可使用固定后缀形式。
- 若模板含 `${arch}`，会被替换为当前实现的固定架构值。

```mermaid
flowchart TD
    Start(["native_classifier"]) --> ReadTemplate{"是否存在 windows 模板"}
    ReadTemplate -->|"否"| None(["无原生包"])
    ReadTemplate -->|"是"| Replace["替换 ${arch} 为 64"]
    Replace --> Result(["返回 classifier"])
```

**图表来源**
- [launch.rs:455-460](file://src-tauri/src/launch.rs#L455-L460)

### rules 匹配与 features 过滤

规则评估分为两级：

- `rule_matches` 负责单条规则的操作系统和特性匹配。
- `rules_allow` 负责遍历规则集合并计算允许状态。

操作系统条件当前严格限定为：

| 条件 | 期望值 |
| --- | --- |
| `os.name` | `windows` |
| `os.arch` | `x86_64` |

两者都可选。只要出现 `name` 就必须等于 `windows`；只要出现 `arch` 就必须等于 `x86_64`。缺少任一项时该项视为满足。

特性条件要求 `features` 中的每个键值都与上下文一致。缺失的键按 `false` 处理。

规则集合采用“最后一次匹配的 action 决定结果”的策略。没有规则时默认放行，空规则集合也放行。

```mermaid
flowchart TD
    Start(["rules_allow"]) --> HasRules{"是否存在 rules"}
    HasRules -->|"否"| AllowTrue["默认允许"]
    HasRules -->|"是"| Empty{"rules 是否为空"}
    Empty -->|"是"| AllowTrue
    Empty -->|"否"| Loop{"遍历每条规则"}
    Loop --> MatchOS["检查 os.name 与 os.arch"]
    MatchOS --> MatchFeature["检查 features 键值"]
    MatchFeature --> Decision{"是否匹配"}
    Decision -->|"是"| SetAction["allowed = action == allow"]
    Decision -->|"否"| KeepCurrent["保持当前 allowed"]
    SetAction --> Next["继续下一条规则"]
    KeepCurrent --> Next
    Next --> Done(["返回最终 allowed"])
```

**图表来源**
- [launch.rs:291-330](file://src-tauri/src/launch.rs#L291-L330)

**Section sources**
- [launch.rs:291-330](file://src-tauri/src/launch.rs#L291-L330)

### collect_args：三类元素的条件求值

`collect_args` 接收 `arguments.{game,jvm}` 的元素列表和特性上下文，输出扁平化的参数字符串列表。它支持三类元素：

1. **纯字符串**：直接加入结果。
2. **带 rules 的对象**：先进行条件求值；通过后才继续展开。
3. **带 value 的对象**：
   - `value` 为字符串时加入列表。
   - `value` 为字符串数组时逐一展开。
   - 不存在的 `value` 不产生任何参数。

当元素带 `rules` 时：

- 若没有任何规则，默认允许。
- 每条规则可包含：
  - `action`：默认为 `allow`。
  - `os`：当前只接受 `name == "windows"`。
  - `features`：键必须全部与上下文匹配。
- 第一条匹配的规则决定 `allowed`。
- 通过后，若元素有 `value` 才会产出参数。

```mermaid
flowchart TD
    Start(["collect_args"]) --> NextItem["取下一个元素"]
    NextItem --> IsStr{"是否为纯字符串"}
    IsStr -->|"是"| PushDirect["加入结果"]
    IsStr -->|"否"| GetRules["提取 rules 数组"]
    GetRules --> HasRules{"是否存在 rules"}
    HasRules -->|"否"| AllowByDefault["默认允许"]
    HasRules -->|"是"| Evaluate["逐条评估规则"]
    Evaluate --> EvalMatch["检查 action、os、features"]
    EvalMatch --> Allowed{"是否允许"}
    Allowed -->|"否"| Skip["跳过该元素"]
    Allowed -->|"是"| GetValue{"是否存在 value"}
    GetValue -->|"否"| Skip
    GetValue -->|"是"| IsArray{"value 是数组吗"}
    IsArray -->|"否"| PushString["加入字符串参数"]
    IsArray -->|"是"| PushEach["逐元素加入字符串参数"]
    PushDirect --> More{"是否还有元素"}
    Skip --> More
    PushString --> More
    PushEach --> More
    More -->|"是"| NextItem
    More -->|"否"| End(["返回结果列表"])
    AllowByDefault --> GetValue
```

**图表来源**
- [launch.rs:332-404](file://src-tauri/src/launch.rs#L332-L404)

**Section sources**
- [launch.rs:332-404](file://src-tauri/src/launch.rs#L332-L404)

### extract.exclude：排除项处理

`Extract` 结构声明了 `exclude` 字段，类型为字符串数组。该字段的作用是告诉解压流程忽略某些文件或目录模式，而不参与 main 打包。

典型适用场景包括：

- Native 包里不需要复制的 README、LICENSE 或文档。
- 第三方库自带的不需要的测试类。
- 大型资源中明确需要跳过的路径前缀。

由于 `extract` 是可选字段，缺少 `exclude` 时表示不解包排除逻辑，所有匹配内容按正常解压流程处理。

**Section sources**
- [launch.rs:135-140](file://src-tauri/src/launch.rs#L135-L140)

### mirror_url_at：镜像路径映射表

`mirror_url_at` 负责把官方域名下的路径转为自定义镜像路径，适用于以 BMCLAPI 兼容布局部署的自托管镜像。它返回 `None` 时表示该 URL 不应尝试镜像。

| 官方主机 | 转换规则 |
| --- | --- |
| `piston-meta.mojang.com` | 直接使用原路径 |
| `launchermeta.mojang.com` | 直接使用原路径 |
| `piston-data.mojang.com` | 直接使用原路径 |
| `resources.download.minecraft.net` | `/assets/{prefix}/{hash}` → 附加 `assets/{prefix}/{hash}` |
| `libraries.minecraft.net` | 前缀 `/maven` |
| `maven.minecraftforge.net` | 直接使用原路径 |
| `maven.neoforged.net` | 去掉 `/releases` 前缀后附加 `/maven` |
| 其他 | 返回 None |

此外，模块还提供：

- `mirror_url`：用于公开镜像探测时的默认映射。
- `candidates`：生成下载候选列表。`custom:<base>` 优先尝试自定义镜像；失败时回退官方 URL。`bmclapi` 倾向镜像先行，`auto` 倾向官方先行，其它值只使用官方。

```mermaid
flowchart TD
    Start(["mirror_url_at"]) --> Parse["解析 URL"]
    Parse --> Host{"匹配主机"}
    Host --> Meta["piston-meta / launchermeta"]
    Host --> Data["piston-data"]
    Host --> Assets["resources.download"]
    Host --> Libs["libraries.minecraft"]
    Host --> Forge["maven.minecraftforge"]
    Host --> Neo["maven.neoforged"]
    Host --> Other["未知主机"]
    Meta --> MapMeta["直接映射 base + path"]
    Data --> MapData["直接映射 base + path"]
    Assets --> MapAssets["补齐 assets 前缀"]
    Libs --> MapLibs["前置 /maven"]
    Forge --> MapForge["直接映射 base + path"]
    Neo --> MapNeo["去 releases 前缀后加 /maven"]
    Other --> NoMap(["返回 None"])
```

**图表来源**
- [launch.rs:479-524](file://src-tauri/src/launch.rs#L479-L524)
- [launch.rs:526-568](file://src-tauri/src/launch.rs#L526-L568)
- [launch.rs:570-588](file://src-tauri/src/launch.rs#L570-L588)

**Section sources**
- [launch.rs:479-588](file://src-tauri/src/launch.rs#L479-L588)

## 依赖关系分析

```mermaid
graph TB
    subgraph "版本描述层"
        VJ["VersionJson"]
        ARG["Arguments"]
        LIB["Library"]
        DL["LibraryDownloads"]
        ART["Artifact"]
        EXT["Extract"]
        RUL["Rule"]
        OSM["OsRule"]
        AI["AssetIndex"]
        VD["VersionDownloads"]
        JV["JavaVersion"]
        LOG["Logging"]
    end

    subgraph "行为函数层"
        LV["load_version"]
        MC["merge_child"]
        RA["rules_allow"]
        RM["rule_matches"]
        CA["collect_args"]
        LA["library_artifact"]
        MP["maven_path"]
        NA["native_classifier"]
        MU["mirror_url_at"]
    end

    LV --> VJ
    LV --> MC
    MC --> VJ
    LIB --> DL
    DL --> ART
    LIB --> EXT
    LIB --> RUL
    RUL --> OSM
    VJ --> AI
    VJ --> VD
    VJ --> JV
    VJ --> LOG
    RA --> RM
    LA --> LIB
    LA --> MP
    MU --> VJ
```

**图表来源**
- [launch.rs:70-152](file://src-tauri/src/launch.rs#L70-L152)
- [launch.rs:226-290](file://src-tauri/src/launch.rs#L226-L290)
- [launch.rs:291-330](file://src-tauri/src/launch.rs#L291-L330)
- [launch.rs:332-404](file://src-tauri/src/launch.rs#L332-L404)
- [launch.rs:406-453](file://src-tauri/src/launch.rs#L406-L453)
- [launch.rs:455-460](file://src-tauri/src/launch.rs#L455-L460)
- [launch.rs:479-524](file://src-tauri/src/launch.rs#L479-L524)

从耦合角度看，`launch.rs` 同时承担数据建模与运行时行为。优点是版本解析链路内聚、路径清晰；缺点是反射与解析逻辑集中在一个大文件里，阅读时需要依赖上述分层图导航。

**Section sources**
- [launch.rs:70-152](file://src-tauri/src/launch.rs#L70-L152)
- [launch.rs:226-290](file://src-tauri/src/launch.rs#L226-L290)

## 性能考虑

1. **继承层数硬上限**  
   深度大于 8 即短路失败，防止异常继承树无限展开。这是最直接的防御手段。

2. **递归次数最小化**  
   每个不同 version id 只做一次读取和反序列化。实际缓存语义取决于上层调用方式，`load_version` 本身并未对 `ctx.version_id` 做全局缓存。

3. **数组追加优于整体重建**  
   `merge_child` 对 `libraries`、`arguments.game`、`arguments.jvm` 使用 `extend`，避免频繁创建全新向量。

4. **URL 推导短路**  
   `library_artifact` 先尝试 `downloads.classifiers` 和 `downloads.artifact`，只在失败后才计算 Maven 路径，减少不必要的字符串拼接。

5. **镜像候选优先级可控**  
   `candidates` 按配置决定镜像与官方的先后顺序，使快路径能尽快命中可用地址。

6. **下载源探测缓存**  
   `resolve_download_source` 对外部 `auto` 探测做了 `OnceLock` 加互斥保护的静态缓存，过期时间为 10 分钟，避免每次启动重复网络探测。

## 故障排查指南

| 现象 | 可能原因 | 排查建议 |
| --- | --- | --- |
| 抛出“版本继承层级过深” | 继承链超过 8 层，或者出现循环依赖 | 检查 `inheritsFrom` 指向的祖先数量，确认没有环 |
| 抛出“找不到版本 JSON” | 实例目录和共享目录中都缺少 `{id}.json` | 核对 `game_dir/versions/{id}` 或 `shared_root/versions/{id}` |
| 抛出“版本 JSON 解析失败” | JSON 语法错误或字段类型不符 | 查看具体解析错误消息 |
| 原生包未下载 | `natives.windows` 未定义，或架构模板不含 `${arch}` | 确认 native 条目是否正确声明 platform-key |
| 参数被静默丢弃 | `arguments` 元素带 `rules` 且规则不匹配 | 检查 `os.name`、`os.arch` 与 `features` 是否与运行环境一致 |
| 第三方库地址无法访问 | `downloads.classifiers` 或 `artifact` 缺失 | 让 `library_artifact` 回落到 Maven URL 推导路径，并确认 `url` 可访问 |
| 资源下载失败 | `resources.download.minecraft.net` 路径不是预期的两段式资源路径 | 确认 asset index 生成的是 `{prefix}/{hash}` 两段格式 |
| 镜像未生效 | 主机不在映射表中 | 检查 `mirror_url_at` 分支是否匹配目标域名 |
| client jar 重复 | 继承型版本被当作普通版本插入 client jar | 检查 `inherits_from` 是否在最终 `VersionJson` 中保留，并参考 `json_provides_client` 的判断 |

**Section sources**
- [launch.rs:256-290](file://src-tauri/src/launch.rs#L256-L290)
- [launch.rs:291-330](file://src-tauri/src/launch.rs#L291-L330)
- [launch.rs:332-404](file://src-tauri/src/launch.rs#L332-L404)
- [launch.rs:406-460](file://src-tauri/src/launch.rs#L406-L460)
- [launch.rs:479-524](file://src-tauri/src/launch.rs#L479-L524)
- [launch.rs:1120-1133](file://src-tauri/src/launch.rs#L1120-L1133)

## 结论

Aurora 的版本 JSON 解析与继承合并机制围绕三个稳定原则建立：

1. **结构化贴近官方**：`VersionJson` 直接表达 Mojang 字段，便于维护和迁移。
2. **增量合并优先**：`libraries` 与 `arguments` 采用追加策略，标量字段由子级覆盖。
3. **安全边界清晰**：继承深度上限、规则匹配严格、镜像映射只对已知受信任域名开放。

对于使用者而言，最需要关注的字段是 `inheritsFrom`、`arguments`、`libraries.downloads`、`natives.windows`、`rules`、`extract.exclude`，以及 `downloads.client` 是否由某个派生版本提供 client jar。这些字段共同决定了最终要下载哪些文件、运行哪个主类、传入哪些 JVM 和 Game 参数。

## 附录：调用顺序与报错示例

### 完整继承链解析调用顺序

假设存在一个继承链：

- `release-1.20.1`：基线版本，提供 `libraries`、`arguments`、`assetIndex`、`downloads.client`。
- `fabric-loader-release-1.20.1`：`inheritsFrom = release-1.20.1`，追加 Fabric 库和 Fabric 参数。
- `modded-1.20.1`：`inheritsFrom = fabric-loader-release-1.20.1`，再追加模组相关的 library 与 JVM 选项。

调用顺序为：

1. 外层请求 `load_version(ctx, "modded-1.20.1", 0)`。
2. `modded-1.20.1` 的 `inherits_from` 非空，调用 `load_version(ctx, "fabric-loader-release-1.20.1", 1)`。
3. `fabric-loader-release-1.20.1` 的 `inherits_from` 非空，调用 `load_version(ctx, "release-1.20.1", 2)`。
4. `release-1.20.1` 无 `inherits_from`，反序列化后立即返回。
5. `fabric-loader-release-1.20.1` 调用 `merge_child(父, 子)`，把 Fabric 库和参数追加到父版之上。
6. `modded-1.20.1` 再次调用 `merge_child(合并后的父, 自己)`，继续追加模组增量。
7. 最终返回合并完成的 `VersionJson`，其 `libraries` 为三份累加，`arguments` 为三层 game/jvm 追加，`id` 为 `modded-1.20.1`。

```mermaid
sequenceDiagram
    participant Caller as "调用方"
    participant Loader as "load_version"
    participant Parent as "父版本 load_version"
    participant Merger as "merge_child"

    Caller->>Loader: 请求 modded-1.20.1
    Loader->>Loader: 校验 depth
    Loader->>Parent: 请求 fabric-loader-release-1.20.1
    Parent->>Parent: 校验 depth
    Parent->>Merger: 无继承时直接返回
    Parent-->>Caller: 基础版本
    Loader->>Merger: merge_child(基础版本, fabric 版本)
    Merger-->>Loader: 合并后的 fabric 版本
    Loader->>Parent: 请求 release-1.20.1
    Parent-->>Loader: 最新基线
    Loader->>Merger: merge_child(fabric 版本, modded 版本)
    Merger-->>Loader: 最终版本
    Loader-->>Caller: 完整 VersionJson
```

**图表来源**
- [launch.rs:226-290](file://src-tauri/src/launch.rs#L226-L290)

### 继承层级过深时的报错信息

当继承深度大于 8 时，`load_version` 直接返回错误信息：

- 错误文案：**版本继承层级过深**
- 返回值：`Err("版本继承层级过深")`
- 影响范围：当前调用及更深层的 JSON 都不会被读取。

若版本文件缺失，则返回形如 `找不到版本 JSON：{id}` 的错误；若 JSON 非法，则返回 `版本 JSON 解析失败：{原因}`。

**Section sources**
- [launch.rs:256-270](file://src-tauri/src/launch.rs#L256-L270)