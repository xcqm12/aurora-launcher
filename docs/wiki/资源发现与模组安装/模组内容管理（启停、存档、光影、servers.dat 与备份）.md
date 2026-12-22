# 模组内容管理（启停、存档、光影、servers.dat 与备份）


**本文档引用的文件**

- [content.rs](../../src-tauri/src/content.rs)
- [lib.rs](../../src-tauri/src/lib.rs)
- [Cargo.toml](../../src-tauri/Cargo.toml)



## 目录

1. [引言](#引言)
2. [项目结构与模块边界](#项目结构与模块边界)
3. [对外命令总览](#对外命令总览)
4. [架构与数据路径模型](#架构与数据路径模型)
5. [核心命令详解](#核心命令详解)
6. [NBT、servers.dat 与 level.dat 解析](#nbtserversdat-与-leveldat-解析)
7. [模组元数据缓存](#模组元数据缓存)
8. [端到端调用示例：启用模组](#端到端调用示例启用模组)
9. [依赖关系分析](#依赖关系分析)
10. [性能与边界条件](#性能与边界条件)
11. [故障排查指南](#故障排查指南)
12. [结论](#结论)

## 引言

该文档说明 Aurora 启动器 `src-tauri/src/content.rs` 中实现的实例“内容层”管理能力。它不负责下载、认证或进程启动，而是以“实例 ID → 实例根目录 → 标准子目录”的方式，统一管理以下内容：

- 模组（`.jar` / `.jar.disabled`）。
- 光影包（`shaderpacks`）、资源包（`resourcepacks`）。
- 数据包（`datapacks`）、投影原理图（`schematics`）。
- 世界存档（`saves/xxx/level.dat`）的导出与打开。
- 游戏截图（`screenshots`）的预览过滤。
- `servers.dat` 与实例内配置文件（`options.txt`、`config/*`）。
- 基于 Tauri Command 的参数验证、返回值语义与典型异常。

为帮助非技术读者理解，可将此模块视为“编辑器+文件系统管理器”：前端请求时，它先确认实例存在、路径安全，再把变更落到磁盘。

[本节不直接分析具体代码行，因此不提供章节来源]

## 项目结构与模块边界

| 层级 | 文件 | 职责 |
| --- | --- | --- |
| Tauri 运行时入口 | [lib.rs](../../src-tauri/src/lib.rs) | 定义实例元数据结构、实例创建流程、共享设置与辅助函数。 |
| 内容管理实现 | [content.rs](../../src-tauri/src/content.rs) | 暴露模组、存档、截图、服务器列表、配置文件的读写命令。 |
| NBT 二进制编解码 | [content.rs](../../src-tauri/src/content.rs) | 读取 gzip + NBT 结构的 `servers.dat`、`level.dat`。 |
| 构建与依赖 | [Cargo.toml](../../src-tauri/Cargo.toml) | 声明 `zip`、`flate2`、`serde_json`、`tauri` 等运行库。 |

```mermaid
graph TB
    UI["前端界面"] --> CMD["Tauri Command 层<br/>content.rs"]
    CMD --> LIB["实例访问层<br/>lib.rs"]
    LIB --> FS["文件系统"]
    CMD --> ZIP["ZIP 压缩"]
    CMD --> GZIP["Gzip 解压"]
    CMD --> JSON["JSON/TOML 解析"]
    LIB --> META["实例清单文件"]
    CMD --> SERVERS["servers.dat"]
    CMD --> CONFIG["options.txt 与 config/*"]
    CMD --> MODS["mods/*.jar"]
    CMD --> PACKS["shaderpacks/resourcepacks/datapacks/schematics"]
    CMD --> SAVES["saves/*/level.dat"]
    CMD --> SCREEN["screenshots"]
```

**图表来源**

- [content.rs:1-60](../../src-tauri/src/content.rs#L1-L60)
- [lib.rs:700-800](../../src-tauri/src/lib.rs#L700-L800)
- [lib.rs:1482-1515](../../src-tauri/src/lib.rs#L1482-L1515)

**章节来源**

- [lib.rs:700-800](../../src-tauri/src/lib.rs#L700-L800)
- [lib.rs:1482-1515](../../src-tauri/src/lib.rs#L1482-L1515)

## 对外命令总览

所有命令都遵循统一模式：输入来自 UI 的 JSON 参数，错误通过字符串形式的 `Result::Err(...)` 返回；成功值由 Rust 类型经 `serde` 序列化为 JSON 字段。

| 命令 | 主要参数 | 成功返回值 | 失败返回形式 |
| --- | --- | --- | --- |
| `instance_content_summary` | `instance_id` | `ContentSummary` | `Err("实例不存在")`、`Err("实例目录不存在")` |
| `instance_content_list` | `instance_id`、`kind` | `ContentItem[]` | 未知类型、`Err("目标不存在")` |
| `instance_content_delete` | `instance_id`、`kind`、`name` | `()` | 重命名/删除失败 |
| `instance_mod_toggle` | `instance_id`、`name`、`enable` | `()` | 目录、状态矛盾或重命名失败 |
| `instance_mod_toggle_many` | `instance_id`、`names`、`enable` | `已变更数量` | 超出上限或单个文件失败 |
| `instance_save_export` | `instance_id`、`name`、`path` | `"X 个文件"` | 目录不存在、创建/写入失败 |
| `instance_save_open` | `instance_id`、`name` | `()` | 无法打开外部目录 |
| `instance_mod_metadata` | `instance_id` | `<文件名, ModMeta>` | 目录不可读时仍可能返回空映射 |
| `instance_server_list` | `instance_id` | `ServerView[]` | 实例相关错误 |
| `instance_server_set` | `instance_id`、`servers` | `()` | 字段为空、超长、数量过多或写入失败 |
| `instance_config_list` | `instance_id` | `ConfigEntry[]` | 实例相关错误 |
| `instance_config_read` | `instance_id`、`path` | `{ path, content }` | 不存在、过大或 I/O 失败 |
| `instance_config_write` | `instance_id`、`path`、`content` | `()` | 越界、超限、写入失败 |
| `instance_content_upload` | `instance_id`、`kind`、`source` | 目标文件名 | 文件不存在、同名、复制失败 |
| `instance_image_preview` | `instance_id`、`kind`、`name` | `data URL` | 不支持的扩展名、图片过大或 I/O 失败 |
| `instance_content_open_folder` | `instance_id`、`kind` | `()` | 创建目录或打开失败 |

[本节仅汇总命令契约，不展示实现细节；如需逐命令源码定位，请进入后续章节]

## 架构与数据路径模型

### 实例根目录

实例根目录不是硬编码路径，而是从已注册的实例列表中查找。若实例不在当前管理范围，或 `directory` 所指路径不存在，任何内容命令都会以实例相关错误拒绝。

```mermaid
flowchart TD
    Start["收到 instance_id"] --> Find["在实例清单中查找实例"]
    Find --> Found{"找到？"}
    Found -->|否| ErrorId["返回 实例不存在"]
    Found -->|是| Resolve["读取 directory 字段"]
    Resolve --> Exists{"目录存在？"}
    Exists -->|否| ErrorDir["返回 实例目录不存在"]
    Exists -->|是| PathOk["返回实例根 PathBuf"]
```

**图表来源**

- [lib.rs:1482-1495](../../src-tauri/src/lib.rs#L1482-L1495)

### 标准子目录分类

不同 `kind` 会映射到实例根下的固定目录：

| `kind` | 磁盘目录 | 说明 |
| --- | --- | --- |
| `mod` | `mods` | 模组 jar 及其禁用标记。 |
| `shader` | `shaderpacks` | 光影包目录与压缩归档。 |
| `resourcepack` | `resourcepacks` | 资源包目录与压缩归档。 |
| `datapack` | `datapacks` | 数据包目录。 |
| `screenshot` | `screenshots` | PNG/JPG/JPEG 截图。 |
| `schematic` | `schematics` | 原理图及 `.mcstructure`、`.nbt` 等资源。 |
| `save` | `saves/<名称>` | 世界存档目录；`server` 类型为特殊服务器列表。 |

```mermaid
flowchart TD
    Kind["kind 参数"] --> Mods{"模组件？"}
    Mods -->|是| ModsDir["mods"]
    Mods -->|否| Shader{"光影？"}
    Shader -->|是| ShaderDir["shaderpacks"]
    Shader -->|否| Resource{"资源包？"}
    Resource -->|是| ResDir["resourcepacks"]
    Resource -->|否| Data{"数据包？"}
    Data -->|是| DataDir["datapacks"]
    Data -->|否| Screenshot{"截图？"}
    Screenshot -->|是| ScreenDir["screenshots"]
    Screenshot -->|否| Save{"存档或原理图？"}
    Save -->|是| SchemDir["schematics"]
    Save -->|否| Server["服务器列表"]
```

**图表来源**

- [content.rs:745-770](../../src-tauri/src/content.rs#L745-L770)
- [lib.rs:1496-1510](../../src-tauri/src/lib.rs#L1496-L1510)

### 配置文件的安全编辑范围

`options.txt` 和 `config/` 目录是唯一支持在线查看与写入的配置范围。写操作允许新建 `config/...` 中的父目录，但禁止使用 `../`、绝对路径、`config` 以外的顶层位置，且写入时根目录仅限 `options.txt`。

```mermaid
flowchart TD
    PathIn["相对路径"] --> Clean["规范化反斜杠并去点段"]
    Clean --> Empty{"为空或以 / 开头？"}
    Empty -->|是| Reject["配置路径无效"]
    Empty -->|否| Segments["拆分为路径段"]
    Segments --> Allowed{"段数为 1 且首段为 config？"}
    Allowed -->|否| RejectScope["只允许根目录文件或 config 内文件"]
    Allowed --> Ext["检查扩展名是否可编辑"]
    Ext --> WriteCheck{"是否为写操作且位于根目录？"}
    WriteCheck -->|是| OnlyOptions{"必须是 options.txt？"}
    OnlyOptions -->|否| RejectRoot["根目录只允许修改 options.txt"]
    OnlyOptions -->|是| Canonical["规范化根与目标路径"]
    Canonical --> Bounds{"目标是否在根目录下？"}
    Bounds -->|否| RejectBounds["路径越界"]
    Bounds -->|是| Target["返回安全目标路径"]
```

**图表来源**

- [content.rs:660-690](../../src-tauri/src/content.rs#L660-L690)

**章节来源**

- [content.rs:620-690](../../src-tauri/src/content.rs#L620-L690)
- [content.rs:745-770](../../src-tauri/src/content.rs#L745-L770)
- [lib.rs:1482-1515](../../src-tauri/src/lib.rs#L1482-L1515)

## 核心命令详解

### 模组启用/禁用：`.jar` 与 `.jar.disabled` 重命名

模组启用并不是写入独立 JSON，而是采用约定式文件名标记：

- 启用：`.jar.disabled` → 去掉后缀的 `*.jar`。
- 禁用：`*.jar` → 追加 `.disabled` 后缀。

这种设计使 Forge、Fabric、Quilt 加载器都能在不修改自身解析逻辑的情况下识别禁用状态；`instance_content_list` 也会按此规则标注 `enabled` 字段。

#### 单文件开关

`instance_mod_toggle` 的调用顺序如下：

```mermaid
sequenceDiagram
    participant UI as "前端"
    participant Command as "instance_mod_toggle"
    participant Root as "实例根目录"
    participant Dir as "mods 目录"
    participant FS as "操作系统文件系统"

    UI->>Command: "instance_id、name、enable"
    Command->>Root: "验证实例是否存在"
    Root-->>Command: "实例根路径"
    Command->>Dir: "计算 mods 目标目录"
    Command->>FS: "确认原始文件为文件而非目录"
    Command->>Command: "根据 enable 生成目标文件名"
    alt 目标文件已存在且不等于原文件
        Command-->>UI: "返回 目标已存在"
    else 源文件名不符合 .jar 约定
        Command-->>UI: "返回 只有 .jar 文件可以禁用<br/>或 文件未处于禁用状态"
    else 重命名成功
        Command-->>UI: "空结果"
    end
```

**图表来源**

- [content.rs:835-880](../../src-tauri/src/content.rs#L835-L880)

#### 批量开关

`instance_mod_toggle_many` 对超过 2000 条的目标直接拒绝。处理时：

1. 逐个执行与单文件相同的校验逻辑。
2. 将“本来就是目标状态”的错误归入跳过计数。
3. 其他错误放入失败列表。
4. 只要存在真实失败，就把最多 5 条错误拼接后整体返回 `Err`。

由于批量接口是“全成功则成功”，如果某次选择里混入了不可启停的文件，全部调用将被视为失败。

**章节来源**

- [content.rs:820-920](../../src-tauri/src/content.rs#L820-L920)
- [content.rs:745-770](../../src-tauri/src/content.rs#L745-L770)

### 内容列表与摘要

`instance_content_list` 负责把底层文件系统转换为统一的 `ContentItem` 数组；不同 `kind` 有不同筛选策略：

| `kind` | 过滤行为 | 排序行为 |
| --- | --- | --- |
| `mod` | 仅保留带 `enabled` 的 jar 及目录 | 按名称小写比较 |
| `shader` | 仅保留目录、`.zip`、`.jar` | 保持目录遍历顺序 |
| `resourcepack` | 仅保留目录、`.zip`、`.jar` | 保持目录遍历顺序 |
| `datapack` | 返回 `datapacks` 全部内容 | 保持目录遍历顺序 |
| `screenshot` | 仅保留 `.png/.jpg/.jpeg` 非目录项 | 按修改时间倒序 |
| `schematic` | 保留目录及常用原理图扩展名 | 保持目录遍历顺序 |
| `save` | 仅保留目录，并附加 `level_name` 与 `last_played` | 按最后游玩时间倒序 |
| `server` | 返回 `servers.dat` 中的服务器条目 | — |

`instance_content_summary` 在此基础上提供统计面板所需计数，包括模组（含禁用）、光影、资源包、存档、截图、原理图与服务器数量。

**章节来源**

- [content.rs:690-780](../../src-tauri/src/content.rs#L690-L780)

### 世界存档导出与打开

`instance_save_export` 接收世界名与目标 zip 路径，先把 `saves/<name>` 下的内容按相同目录前缀写入压缩包，再返回已打包的文件数文本。

```mermaid
sequenceDiagram
    participant UI as "前端"
    participant Export as "instance_save_export"
    participant Dir as "saves/<name>"
    participant Zip as "zip 输出流"
    participant Dest as "用户指定目标文件"

    UI->>Export: "instance_id、world name、output path"
    Export->>Export: "校验实例与 world 目录存在"
    Export->>Dest: "创建 zip 目标文件"
    Export->>Zip: "打开 ZIPWriter"
    Export->>Dir: "递归加入目录"
    Dir-->>Export: "文件数量"
    Export->>Zip: "完成写入"
    Export-->>UI: "报告打包数量"
```

**图表来源**

- [content.rs:1041-1065](../../src-tauri/src/content.rs#L1041-L1065)

`instance_save_open` 仅把 `saves/<name>` 交给系统默认程序打开，不做内容解析。

**章节来源**

- [content.rs:1041-1075](../../src-tauri/src/content.rs#L1041-L1075)

### 光影与资源包扫描

模组、光影、资源包共用同一套 `list_folder` 与 `kind_dir` 工具，但过滤条件并不相同：

- 模组只看 `.jar` 与 `.jar.disabled`。
- 光影与资源包接受目录、`.zip`、`.jar`。
- 截图只接受常见图片扩展名。
- 原理图接受 `litematic`、`schem`、`schematic`、`nbt`、`mcstructure`。

这意味着“激活标记”目前表现为：

- 模组：文件名后缀。
- 光影/资源包：只需存在于对应目录或作为压缩归档存在；是否需要额外注册取决于实际加载器，本层只做枚举、大小写与扩展名过滤。
- 原理图：以扩展名白名单判断可见性。

**章节来源**

- [content.rs:745-820](../../src-tauri/src/content.rs#L745-L820)

### 截图采集与预览

`instance_content_list` 已将 `screenshots` 下符合扩展名的非目录项按修改时间倒序返回；`instance_image_preview` 进一步做二次保护：

1. 只接受 `.png` 或 `.jpg/.jpeg`。
2. 检查文件元数据长度不超过约 30 MB。
3. 读取后序列化为 base64 `data URI`。

这是“缩略图/预览”的后端能力：完整缩略图绘制在前端完成，后端只提供被限流后的原始图像数据。

```mermaid
flowchart TD
    Preview["instance_image_preview(name)"] --> IsDir{"目标是否为目录？"}
    IsDir -->|是| FailDir["返回 不支持预览文件夹"]
    IsDir -->|否| Ext["确定 MIME 类型"]
    Ext --> Supported{"PNG 或 JPG？"}
    Supported -->|否| FailExt["返回 只支持预览 PNG/JPG 图片"]
    Supported -->|是| Meta["读取文件元信息"]
    Meta --> Size{"是否超过 30 MB？"}
    Size -->|是| FailSize["返回 图片过大，无法预览"]
    Size -->|否| Read["读取字节"]
    Read --> Base64["base64 编码为 data URI"]
    Base64 --> Success["返回预览链接"]
```

**图表来源**

- [content.rs:1000-1040](../../src-tauri/src/content.rs#L1000-L1040)

**章节来源**

- [content.rs:1000-1040](../../src-tauri/src/content.rs#L1000-L1040)

### servers.dat 同步

`servers.dat` 是 gzip 压缩的 NBT，包含名为 `servers` 的复合项列表。每个服务器条目至少包含：

- `name`
- `ip`
- `hidden`
- `icon`（可选）

前端读取 `instance_server_list` 得到 `ServerView`；编辑后一次性提交 `servers` 数组，后端重新序列化整个文件。

| 输入字段 | 类型 | 约束 |
| --- | --- | --- |
| `name` | 字符串 | 非空白，长度不超过 64。 |
| `ip` | 字符串 | 非空白，长度不超过 255。 |
| `hidden` | 布尔 | 可为空，默认为假。 |
| `icon_base64` | 可选字符串 | 可用于图标显示。 |

写入前还限制最大 200 个服务器条目，避免大规模写入拖慢应用。

**注意**：该模块对“服务器 IP 与端口”的处理方式是解析 `servers.dat` 中的 `ip` 字段，而不是读取 `options.txt` 的 `server-ip` / `server-port` 配置。若需保存全局默认服务器，请在 `instance_config_write` 中编辑 `options.txt`；若需保存玩家最近连接的服务器列表，请使用 `instance_server_set`。

**章节来源**

- [content.rs:1045-1130](../../src-tauri/src/content.rs#L1045-L1130)

### 配置文件读取与写入

#### 可编辑配置清单

| 位置 | 可列出 | 可读 | 可写 | 说明 |
| --- | --- | --- | --- | --- |
| `options.txt` | 是 | 是 | 是 | 唯一允许在实例根目录直接覆盖的配置文件。 |
| `config/` 子树 | 是 | 是 | 是 | 路径以 `config/` 开头，内部扩展名必须在允许列表中。 |
| 其他根目录文件 | 否 | — | — | 除 `options.txt` 外不允许直接编辑。 |
| `mods/`、`saves/`、`screenshots/` | 否 | — | — | 只能通过专用命令操作。 |

#### 读取

`instance_config_read` 先执行路径安全检查，再判断文件大小是否小于约 1 MB；超出阈值时不会返回大文件内容，而是提示用户在更合适的编辑器中打开。

#### 写入

`instance_config_write` 的行为包括：

1. 校验目标相对路径。
2. 校验写入内容不超过约 1 MB。
3. 若目标文件已存在，先复制到 `文件名.aurora-bak-时间戳`。
4. 若目录不存在则递归创建。
5. 执行最终写入。

这使其能够充当“手动安全备份式写入器”，而不是无条件覆盖。

```mermaid
flowchart TD
    ConfigWrite["instance_config_write(path, content)"] --> Resolve["解析并校验路径"]
    Resolve --> Size{"内容是否小于 1 MB？"}
    Size -->|否| FailSize["返回 内容超过 1 MB"]
    Size -->|是| FileExists{"目标文件是否存在？"}
    FileExists -->|是| Backup["拷贝为 aurora-bak-时间戳"]
    FileExists -->|否| Parent{"父目录是否存在？"}
    Parent -->|否| CreateParent["尝试创建父目录"]
    Parent -->|是| Write["写入目标文件"]
    CreateParent --> Write
    Write --> Result{"是否成功？"}
    Result -->|否| FailIO["返回写入失败详情"]
    Result -->|是| Success["空结果"]
```

**图表来源**

- [content.rs:1025-1045](../../src-tauri/src/content.rs#L1025-L1045)

**章节来源**

- [content.rs:970-1045](../../src-tauri/src/content.rs#L970-L1045)

## NBT、servers.dat 与 level.dat 解析

`servers.dat` 与 `level.dat` 均为 `gzip + NBT` 结构。该模块并未引入重型 NBT 库，而是实现了一个最小解析器，用于：

- `NBT_COMPOUND`：名称加值的键值对。
- `NBT_STRING`、`NBT_BYTE`、`NBT_SHORT`、`NBT_INT`、`NBT_LONG`、`NBT_FLOAT`、`NBT_DOUBLE`。
- `NBT_LIST`：元素标签与值列表。
- `NBT_BYTE_ARRAY`、`NBT_INT_ARRAY`、`NBT_LONG_ARRAY`。
- `NBT_END`：复合或列表结束标志。

对于 `servers.dat`，服务端将其作为 `NBT_COMPOUND` 写入，并以字符串名 `servers` 包裹一个复合项列表；每个服务器再包含 `name`、`ip`、`hidden`、`icon`。

`level.dat` 解析用于读取世界名与 `lastLevelTime`，作为 `save` 类型的 `level_name` 与 `last_played` 字段返回给前端。

| 异常场景 | 错误消息特征 |
| --- | --- |
| 读取偏移超出缓冲区 | `NBT 数据不完整` |
| 长度转换失败 | `NBT 字节数组长度无效`、`NBT 列表长度无效` |
| 字节数组范围非法 | `NBT 字节数组超出范围` |
| NBT 结构完全不是 gzip/NBT | 上游解包或解析阶段返回错误 |

```mermaid
flowchart TD
    Raw["servers.dat 原始字节"] --> Inflate["gzip 解压"]
    Inflate --> Parse["NBTReader 解析"]
    Parse --> Tag{"根标签是什么？"}
    Tag -->|Compound| Name["读取根字符串名"]
    Name --> Servers["读取名称为 servers 的 List"]
    Servers --> Entries["逐项解析 Compound"]
    Entries --> Fields["提取 name / ip / hidden / icon"]
    Fields --> View["生成 ServerView"]
    Parse --> Error["数据不完整或类型不匹配"]
```

**图表来源**

- [content.rs:100-180](../../src-tauri/src/content.rs#L100-L180)
- [content.rs:1045-1130](../../src-tauri/src/content.rs#L1045-L1130)

**章节来源**

- [content.rs:100-180](../../src-tauri/src/content.rs#L100-L180)
- [content.rs:1045-1130](../../src-tauri/src/content.rs#L1045-L1130)

## 模组元数据缓存

`instance_mod_metadata` 会从 `mods` 目录读取 jar 内部元数据，优先解析以下候选：

| 文件格式 | 适用加载器 |
| --- | --- |
| `fabric.mod.json` | Fabric |
| `quilt.mod.json` | Quilt |
| `META-INF/neoforge.mods.toml` | NeoForge |
| `META-INF/mods.toml` | Forge |
| `mcmod.info` | 旧版 Forge |

为避免每次打开模组面板都重复解压数百个 jar，模块实现了基于“文件大小 + 修改时间”的进程内缓存。当 jar 未被更新时，可直接复用已有 `ModMeta`，其中包含标题、版本、模组 ID、加载器与描述信息。

解析过程中还做了多项健壮性保护：

- 单个元数据文件不超过 256 KB。
- 单次扫描不超过 800 个 jar。
- `${version}` 这类未替换占位符被忽略。
- TOML 多行字符串与注释行会被正确跳过。
- 只返回标题或模组 ID 非空的元数据。

**章节来源**

- [content.rs:1075-1280](../../src-tauri/src/content.rs#L1075-L1280)

## 模组在线升级（instance_mod_update_check / instance_mod_upgrade）

实例管理的模组自动检查与升级由两条 Rust 命令支撑（实现位于 `lib.rs` 的模组升级区块）：

- `instance_mod_update_check(instance_id) -> ModUpdateReport`：只读检查（读 jar 算哈希、查源站），实例运行中也可以调用；枚举 `mods/` 顶层 `.jar` 与 `.jar.disabled`，双源识别已安装版本：
  - **Modrinth**：逐文件算 SHA-512 → `POST /v2/version_files`（自建镜像优先、官方兜底）拿到项目与当前版本；再按实例的 MC 版本与加载器拉项目版本列表，取适配的最新版本（当前装的是正式版时只在正式版里挑；目标发布日期必须晚于当前才提示可升级）。
  - **CurseForge**：对每个 jar 计算 CurseForge 文件指纹（剔除 0x09/0x0A/0x0D/0x20 空白字节后的 MurmurHash2，seed=1）→ `POST /v1/fingerprints/432`（自建代理免 Key 优先，官方需 Key 兜底）→ 对匹配到的项目查询 `GET /v1/mods/{id}/files?gameVersion=…&modLoaderType=…` 选目标文件；无官方直链（非 forgecdn）的标为 `downloadable=false`。
  - 同一文件两源都命中时以 Modrinth 为准；重复副本按项目合并为一条 `ModUpdateEntry`（`names` 为本地文件名列表）；Modrinth 的必需前置若不在已识别项目集合、且文件名启发式也未命中本地文件，则列入 `dependencies`。某源整体失败写 `errors`，不影响另一源；单个项目请求失败会重试一次。
- `instance_mod_upgrade(instance_id, names, source, project_id, version_id, dependency_ids) -> ModUpgradeResult`：
  1. 服务端重新按 `version_id` 取版本/文件记录（不信任前端传入的 URL 与文件名）；
  2. 校验 `names` 均为 `mods/` 顶层文件（`safe_mod_path` 拒绝 `../` 与目录外链接）；
  3. 把待替换旧文件（及同名目标文件）复制到 `mods/backup/mod-upgrade-<unix秒>/`；
  4. 复用 `download_modrinth_resource_with` / `download_curseforge_resource_with`（大小 + SHA 校验、`.aurora.part` 断点续传、原子改名）下载到 `mods/<新文件名>`；旧文件全部为 `.disabled` 时新文件同样加 `.disabled` 后缀；成功后删除旧文件，失败则旧文件保持原样；
  5. Modrinth 来源按 `dependency_ids` 自动补装缺失前置（优先正式版，本地已有同文件则跳过）。

前端自动检查与选择性更新：

- **自动检查**：打开「实例管理」即自动调用 `loadModUpdates(instanceId)`（10 分钟缓存 + 并发去重，只读检查运行中也可用）；「模组」页签上挂「更新 N」徽标，进入「模组」页复用缓存/自动重查并在工具栏显示「正在自动检查更新… / 发现 N 个可更新 / 已是最新」；工具栏「检查更新」按钮强制刷新。自动检查失败不弹全局通知，仅在面板内显示错误与重试提示。
- **选择性更新**：更新列表上方为汇总条（发现 N 个模组有新版本、自动检查时间、全选 / 全不选 / 更新所选 (k)），每条更新带复选框（默认全选可下载项，`需手动下载` 项禁用勾选）、Modrinth / CurseForge 来源徽标、`当前版本 → 最新版本`、文件名与自动补齐前置说明；「更新所选」只升级勾选的条目，行内「升级」按钮可单独升级；行内进度条复用 `resource-progress` 事件。升级完成后该条从列表与页签徽标中移除。
- `ContentPanel` 行内继续显示「可升级 → 版本」徽标，排序保留「有更新优先」。

模组升级回退：

- **备份清单**：`mod_upgrade_core` 在创建 `mods/backup/mod-upgrade-<unix秒>/` 后写入 `mod-upgrade-manifest.json`，记录 `created_at`、`source`、`project_id`、`old_files`（旧文件）、`new_files`（替换后的新文件）、`added_dependencies`（升级时自动补齐的前置）与 `rolled_back`。
- `instance_mod_backups(instance_id) -> Vec<ModBackupInfo>`：只读列出 `mods/backup/mod-upgrade-*` 备份（运行中也可用）；无清单的旧备份自动按 jar 元数据 modId 配对当前文件，元数据缺失时退化为文件名家族前缀匹配。
- `instance_mod_rollback(instance_id, backup_ids) -> ModRollbackResult`：实例运行中拒绝；按备份时间从新到旧处理，移除对应的新版本文件并把备份中的旧文件复制回 `mods/`，保留 `.disabled` 状态与升级时补齐的前置（给出提示）；成功后把备份标记为 `rolled_back` 并补写清单。前端在「模组」页的「升级备份（可回退）」面板支持单条回退、勾选回退与「全部回退」，回退后刷新列表并重新检查更新。
- **启动崩溃自动回退**：启动记录 `LaunchRun`（`healthy` / `stop_requested` / `allow_auto_recover`）；日志出现 `Sound engine started`、`OpenAL initialized`、`Started server thread`、`Saving and pausing game` 之一，或进程存活超过 240 秒，即视为启动成功并把实例启动时间写入 `data_dir/launch_health.json` 的 `last_good`。启动阶段异常退出（非用户 `kill_instance` 主动停止、未标记健康，且退出码非零或日志出现 Mixin / ModLoading / 注册失败 / crash report 等特征）时，`recover_from_startup_crash` 自动选出创建时间晚于 `last_good` 且未回退的备份，调用 `mod_rollback_core` 回退，发出 `mod-auto-rollback` 事件，然后自动重新启动一次（`allow_auto_recover=false`，再次崩溃不再循环重试）。若日志实时出现 `Error during pre-loading phase`、`Crash report saved to`、`Cowardly refusing to send event`、`Mixin apply failed` 等致命行（例如 Forge 停在“Error loading mods”错误界面而进程未退出），`handle_fatal_startup_line` 也会结束该进程并走同一恢复流程。

**章节来源**

- [lib.rs](../../src-tauri/src/lib.rs)（`mod_update_check_core`、`mod_upgrade_core`、`mod_rollback_core`、`curseforge_fingerprint_file`、`pick_modrinth_target`、`pick_curseforge_target`）
- [App.tsx](../../src/App.tsx)（`ContentPanel`）
- [api.ts](../../src/api.ts)（`modUpdateCheck`、`modUpgrade`、`modBackups`、`modRollback`）

## 端到端调用示例：启用模组

下面以一个典型的启用流程说明前端、命令、文件系统之间的协作关系。

```mermaid
sequenceDiagram
    participant UI as "模组开关控件"
    participant API as "前端内容 API"
    participant Cmd as "instance_mod_toggle"
    participant Instance as "实例查找层"
    participant Mods as "mods 目录"
    participant OS as "文件系统"

    UI->>API: "触发 启用 JEI.jar"
    API->>Cmd: "传实例ID、文件名、true"
    Cmd->>Instance: "通过 instance_root 查找实例"
    Instance-->>Cmd: "实例根路径"
    Cmd->>Mods: "计算目标目录"
    Cmd->>OS: "确认 JEI.jar 存在且不是目录"
    Cmd->>Cmd: "将 .jar 改为 .jar.disabled"
    alt 改名成功
        Cmd-->>API: "空结果"
        API->>API: "刷新模组列表"
        API-->>UI: "勾选状态更新"
    else 目标文件已存在或权限不足
        Cmd-->>API: "返回 Err(目标已存在／重命名失败)"
        API-->>UI: "显示具体失败原因"
    end
```

**图表来源**

- [content.rs:835-880](../../src-tauri/src/content.rs#L835-L880)
- [lib.rs:1482-1495](../../src-tauri/src/lib.rs#L1482-L1495)

推荐的前端刷新策略不是重新请求模组列表后立即依赖 `enabled` 字段，而是：

1. 发送启用请求。
2. 等待命令返回成功。
3. 调用 `instance_content_list` 或 `instance_content_summary` 重新读取。
4. 如有必要，再触发 `instance_mod_metadata` 刷新详细元数据。

这样可避免因操作系统延迟、杀毒软件扫描或网络挂载盘延迟导致的“UI 已显示启用，底层仍处于禁用状态”。

[本节为操作流程概念说明，不再重复列出细粒度源码引用]

## 依赖关系分析

```mermaid
graph LR
    Content["content.rs"] --> InstanceRoot["lib.rs instance_root"]
    Content --> ZipWriter["crate::packs::add_dir_to_zip"]
    Content --> Base64["base64 引擎"]
    Content --> Serde["serde_json 与 serde"]
    Content --> ZipLib["zip crate"]
    Content --> Gzip["flate2 gzip"]
    InstanceRoot --> Instances["实例清单"]
    InstanceRoot --> Settings["应用设置"]
    Cargo["Cargo.toml"] --> Tauri["tauri"]
    Cargo --> Zip["zip"]
    Cargo --> Gz["flate2"]
    Cargo --> SerdeDep["serde_json"]
```

**图表来源**

- [content.rs:1-25](../../src-tauri/src/content.rs#L1-L25)
- [lib.rs:1482-1510](../../src-tauri/src/lib.rs#L1482-L1510)
- [Cargo.toml:1-37](../../src-tauri/Cargo.toml#L1-L37)

**章节来源**

- [Cargo.toml:1-37](../../src-tauri/Cargo.toml#L1-L37)
- [lib.rs:1482-1510](../../src-tauri/src/lib.rs#L1482-L1510)

## 性能与边界条件

| 类别 | 实现保护 | 影响 |
| --- | --- | --- |
| 配置大小 | 约 1 MB 阈值 | 防止前端把超大日志或存档载入内存。 |
| 图片预览 | 约 30 MB 阈值 | 避免 base64 放大占用大量渲染内存。 |
| 配置文件数量 | 扫描不超过 4000 项 | 防止巨型 `config/` 目录拖慢列表。 |
| 模组元数据 | 每 jar 不超过 256 KB，最多扫描 800 个 jar | 防止恶意或异常 mod 耗尽堆栈。 |
| 模组切换 | 批处理不超过 2000 个 | 降低一次操作引发的 I/O 风暴。 |
| 服务器列表 | 最多 200 项 | 控制 `servers.dat` 体积。 |
| 快照导出 | 使用 ZIPWriter 流式写入 | 避免一次性将整个世界拉入内存。 |
| 模组元数据缓存 | 文件大小 + 修改时间 | 减少重复解压成本。 |

值得注意的是，`instance_image_preview` 会把整张图片读到内存再进行 base64 编码；虽然受限于 30 MB，但在低端设备上仍可能明显占用堆空间。前端应避免频繁请求大图，并尽量对缩略图尺寸进行裁剪。

[本节聚焦通用实现特性，不单独列出新的代码片段]

## 故障排查指南

### 配置被其他进程占用

**现象**：`instance_config_write` 返回“写入失败”，错误中带有 I/O 异常原文。

**原因**：Windows 上常见的情况是记事本、VS Code、防病毒软件或备份工具正在独占打开 `options.txt` 或 `config/server.properties`。

**建议**：

1. 关闭相关编辑器或后台监视进程。
2. 观察错误对象中的 I/O 详情后再重试。
3. 如果需要长期协作编辑，先在外部编辑器修改，然后通过 `instance_content_upload` 上传或通过文件管理器粘贴。

### 备份空间不足

**现象**：导出世界存档时报错“无法创建文件”“无法创建目录”或“写入 zip 失败”。

**原因**：目标目录不存在或目标磁盘已满。

**建议**：

1. 先用 `instance_content_open_folder` 或 `instance_save_open` 确认目标目录是否真实存在。
2. 确保可用空间大于目标世界大小与压缩开销。
3. 避免在同一份服务器上同时运行多个大型世界导出任务。
4. 不要将压缩输出放回待导出的源目录附近。

### 不同加载器间配置目录不一致导致“开关无效”

**现象**：启用模组后模组列表显示已启用，但游戏启动后仍然没有生效。

**可能原因与诊断顺序**：

1. **模组实际被放置到其他目录。** 命令只操作实例根下的 `mods` 目录；模组被手动放入第三方目录不会被识别。
2. **使用了 `mods/*.disabled` 但文件扩展名不规范。** `toggle_name` 严格以 `.jar` 结尾才允许禁用，大小写敏感的是其余部分，只有后缀比较时忽略大小写。
3. **禁用的目标文件名已经存在。** 此时会返回“目标已存在”，但若上层只检查成功标志而未检查错误，UI 可能误认为操作成功。
4. **模组本身需要 Fabric/Forge 元数据。** 缺少有效的模组 ID 或标题会使元数据解析失败，但这通常不影响启用；真正“无效”的原因应回到模组与加载器是否匹配。
5. **模组开关只改文件名，不修改任何 `.json`。** 如果某个模组自带 Fabric/Forge 配置目录来启用功能，需要另行编辑该配置目录内的文件；本命令不会触碰模组自带的配置。

### 常见错误速查表

| 错误信息关键词 | 最常见原因 | 下一步 |
| --- | --- | --- |
| “实例不存在” / “实例目录不存在” | `instance_id` 不在当前实例清单，或 `directory` 路径已被删除。 | 重新导入或修复实例。 |
| “配置路径无效” / “路径越界” | 传入 `..`、以 `/` 开头、指向实例根之外。 | 使用 `instance_config_list` 提供的路径。 |
| “只允许编辑实例根目录下的顶层文件或 config/ 内的文件” | 试图直接修改 `mods/` 或 `saves/` 中的文件。 | 使用专用内容命令。 |
| “根目录下只允许修改 options.txt” | 写入实例根的其他非选项文件。 | 放入 `config/` 目录。 |
| “文件未处于禁用状态” | 启用的 `.jar` 再次请求启用。 | 视为无需变更。 |
| “只有 .jar 文件可以禁用” | 目标不是 `.jar` 后缀。 | 不要对该文件执行禁用。 |
| “目标已存在” | 目标重命名路径冲突。 | 清理冲突文件或更换名称。 |
| “内容超过 1 MB” / “文件超过 1 MB，请在编辑器中打开” | 配置或读取内容过大。 | 使用外部编辑器。 |
| “只支持预览 PNG/JPG 图片” | 截图为 BMP、WebP 或其他格式。 | 转换为受支持的图片格式。 |
| “图片过大，无法预览” | 超过 30 MB 阈值。 | 使用外部查看器。 |
| “NBT 数据不完整” / “NBT 字节数组超出范围” | `servers.dat` 或 `level.dat` 损坏或被部分写入。 | 用离线工具恢复或使用游戏内置修复。 |

**章节来源**

- [content.rs:660-690](../../src-tauri/src/content.rs#L660-L690)
- [content.rs:820-920](../../src-tauri/src/content.rs#L820-L920)
- [content.rs:1025-1045](../../src-tauri/src/content.rs#L1025-L1045)
- [content.rs:1000-1040](../../src-tauri/src/content.rs#L1000-L1040)
- [content.rs:1045-1130](../../src-tauri/src/content.rs#L1045-L1130)

## 结论

`content.rs` 的核心设计是“轻量约定 + 显式路径校验”：

- 模组启停用 `*.jar` 与 `*.jar.disabled` 文件名约定，而不侵入 Fabric/Forge 的元数据。
- 光影、资源包、数据包与原理图主要通过目录组织与扩展名过滤进行管理。
- `servers.dat` 使用最小 NBT 编解码读写，适合玩家维护服务器收藏夹。
- 配置文件编辑以 `options.txt` 与 `config/` 为安全边界，并提供写入前自动备份。
- 世界导出使用流式 ZIP 写入，避免把大型存档整体读入内存。
- 失败语义统一使用字符串化的 `Result::Err`，便于前端集中弹窗提示。

关于自动化备份，该模块目前没有独立的增量/全量备份与恢复命令。现有可复用能力包括：

- 通过 `instance_save_export` 把世界打包为 zip。
- 通过 `instance_config_write` 写入时自动生成 `aurora-bak-*` 历史副本。
- 通过 `instance_content_open_folder` 与 `instance_save_open` 把真实目录交给操作系统或用户选择的目标。

若业务需要定时全量备份与增量恢复，建议在调用上述命令之上增加调度层，记录上次导出时间戳，并对 `saves/`、`config/` 与 `servers.dat` 分别生成带时间戳的副本。

[本节为总结性内容，不新增源码引用]