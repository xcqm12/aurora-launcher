# 内置 Java 运行时

<cite>
**本文引用的文件**
- [src-tauri/src/runtime.rs](file://src-tauri/src/runtime.rs)
- [src-tauri/src/launch.rs](file://src-tauri/src/launch.rs)
- [src-tauri/src/lib.rs](file://src-tauri/src/lib.rs)
- [src-tauri/src/cache.rs](file://src-tauri/src/cache.rs)
- [src/api.ts](file://src/api.ts)
- [src/App.tsx](file://src/App.tsx)
</cite>

## 目录
1. [引言](#引言)
2. [设计目标与边界](#设计目标与边界)
3. [数据来源：Mojang 的 javaRuntime 清单](#数据来源mojang-的-javaruntime-清单)
4. [磁盘布局与缓存归属](#磁盘布局与缓存归属)
5. [三档策略与判定顺序](#三档策略与判定顺序)
6. [下载计划与安全边界](#下载计划与安全边界)
7. [落盘后自检](#落盘后自检)
8. [并发、命令与前端契约](#并发命令与前端契约)
9. [与镜像层的复用关系](#与镜像层的复用关系)
10. [实测数据](#实测数据)
11. [已知取舍](#已知取舍)
12. [测试覆盖](#测试覆盖)
13. [结论](#结论)

## 引言

`runtime.rs` 让启动器在**本机没有 Java、或装的版本不对**时也能拉起游戏：它按 Mojang 官方 `javaRuntime` 清单下载原版启动器使用的同一份精简 JRE，缓存到数据目录，并把 `bin/java` 交给启动管线。

这不是「用 Rust 跑 Minecraft」。Java 字节码仍由 JVM 执行，改变的是 **JVM 由谁提供**——从「依赖用户机器上碰巧装了什么」变成「由启动器按 MC 版本要求准备一份」。

## 设计目标与边界

- **不引入第三方 JDK**。数据源与原版启动器完全一致，拿到的就是 Mojang 调优并随版本发布的那份运行时，不重新分发 Adoptium / Temurin，也避免授权与供应链上的额外面。
- **失败不得阻断启动**。清单换址、镜像抽风、磁盘不足、安全软件拦截——任何一种都必须退回「继续用系统 Java / 提示装 Java」这条原有路径。
- **长期复用**。缓存要能躲过「清除游戏缓存」，下载一次之后长期有效。
- **零新依赖**。清单里每个文件都有 `raw` 与 `lzma` 两个变体，这里只取 `raw`：省下的带宽不到 25%，代价是引入 lzma 解码器（仓库现有压缩能力只有 `zip` 与 `flate2`/gzip）。

## 数据来源：Mojang 的 javaRuntime 清单

版本 JSON 里只有需求，没有文件：

```json
"javaVersion": { "component": "java-runtime-delta", "majorVersion": 21 }
```

文件清单在**产品索引**里，一个按平台组织的表（常量 `RUNTIME_INDEX`，见 [runtime.rs:21](file://src-tauri/src/runtime.rs#L21)）：

```
launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json

all.json[os][component] -> [ { availability:{group,progress},
                              manifest:{sha1,size,url},
                              version:{name,released} }, ... ]
```

- 平台键（`os_key`，[runtime.rs:73](file://src-tauri/src/runtime.rs#L73)）：`windows-x64` / `windows-x86` / `windows-arm64` / `linux` / `linux-i386` / `mac-os` / `mac-os-arm64`；表里还有 `gamecore` 这个伪平台，其条目列表全为空。某些组件在部分平台是空数组（如 `windows-arm64` 的 `jre-legacy`），必须当成「该平台没有这份运行时」而不是错误。
- 同一组件可能有多个灰度条目，`manifest_ref`（[runtime.rs:159](file://src-tauri/src/runtime.rs#L159)）优先取 `availability.progress >= 100` 的那条，否则退而取 progress 最大的。
- `manifest.url` 指向 `piston-meta` 上的 `manifest.json`，其结构只有一个以**正斜杠相对路径**为键的 `files` 映射：`{type: "file"|"directory", executable?: true, downloads: {raw: {sha1,size,url}, lzma: {...}}}`。`manifest_files`（[runtime.rs:200](file://src-tauri/src/runtime.rs#L200)）只收 `type == "file"`、`raw.url` 是 `https://`、且带 `raw.sha1` 的条目，并按路径排序（排序让日志与测试稳定）。
- 文件本体重定向在 `piston-data.mojang.com/v1/objects/<sha1>/<name>`，内容寻址。
- 组件名到 Java 主版本的兜底映射在 `component_for_major`（[runtime.rs:35](file://src-tauri/src/runtime.rs#L35)）：`0..=8 → jre-legacy`、`9..=16 → alpha`、`17..=20 → gamma`、`21..=24 → delta`、`25+ → epsilon`。设置页只暴露常用的三个（`COMPONENTS`，[runtime.rs:28](file://src-tauri/src/runtime.rs#L28)）。
- 版本名到主版本的解析在 `major_from_name`（[runtime.rs:91](file://src-tauri/src/runtime.rs#L91)），要能吃下 `21.0.13.1-1`、`17.0.21.1-1`、`16.0.1.9.1`、`8u51-cacert462b08`、`1.8.0_51`（`1.` 前缀那代要往后取第二段）。

## 磁盘布局与缓存归属

```
<数据目录>/runtime/
└── windows-x64/
    └── java-runtime-delta-21.0.13.1-1/     # component_dir(root, os, component, sanitized(version))
        ├── bin/java.exe                     # 交给启动管线的入口
        ├── bin/server/jvm.dll
        ├── lib/modules                      # 约 62 MiB，占体积大头
        └── .aurora-runtime.json             # Marker：组件、版本、主版本、文件数、字节、来源、时间
```

`component_dir` 与 `sanitize_version`（[runtime.rs:133](file://src-tauri/src/runtime.rs#L133)）保证远端字符串不会污染路径：目录名只留 `[A-Za-z0-9._-]`、截断到 48 字符，且始终带 `<component>-` 前缀。

同一组件的历史版本目录会并存，`installed_dir`（[runtime.rs:303](file://src-tauri/src/runtime.rs#L303)）取 `installed_at` 最新、且 `bin/java` 真实存在的那份，因此 Mojang 轮换运行时后不会误用旧目录。

**不会被「清除游戏缓存」删掉**：`cache.rs::cache_targets` 只清 `shared/assets` 与 `inst/game/assets`，`runtime/` 不在目标列表里。这是当初把缓存放在 `runtime/` 而不是 `libraries/` 旁边的原因——下载一次可以长期复用。

## 三档策略与判定顺序

`RuntimeMode`（[runtime.rs:47](file://src-tauri/src/runtime.rs#L47)）来自设置里的 `runtime_mode`（`normalize_runtime_mode` 把无法识别的值一律折成 `auto`）：

| 取值 | 行为 |
|---|---|
| `auto`（默认） | 系统 Java 满足要求就用系统的；`find_java` 失败时才尝试下载内置运行时 |
| `managed` | 先解析内置运行时并作为首选路径，忽略系统 Java |
| `off` | 只用系统 Java，绝不下载 |

判定顺序写在 `launch.rs::prepare` 里（[launch.rs:1302-1380](file://src-tauri/src/launch.rs#L1302-L1380)）：

```
实例手动指定的 java  >  managed 的内置运行时  >  系统 Java  >  auto 兜底下载  >  原有报错
```

三个细节：

1. **用户钉住的 Java 永远优先**。`java_preferred.is_some()` 时既不抢占（不进 managed 分支），也不在失败时回退到内置下载——用户显式指定的东西不该被悄悄换掉。
2. **兜底下载失败退回原错误**。`ensure_java` 报错时把原因写进日志，然后返回 `find_java` 的原始错误（「请安装 Java 17/21 或在实例中指定 java.exe」）。旧行为的提示是可操作的，新链路不能让启动变得更难懂。
3. **下载完还要再验一次**。拿到 `bin/java` 后再走一遍 `find_java(Some(&java), required_java)`，防止「文件在下、跑不起来」的半残状态被当成成功。

## 下载计划与安全边界

`plan()`（[runtime.rs:240](file://src-tauri/src/runtime.rs#L240)）把清单条目转成启动管线现成的 `DownloadItem`，顺带做三件事：

- `safe_rel`（[runtime.rs:106](file://src-tauri/src/runtime.rs#L106)）拒绝以 `/` 开头、含 `:` 或 `\` 的键，以及任何 `..` 段——清单来自远端，按不可信输入处理。实测清单里确实存在 `../escape` 这类形状的路径必须被丢掉。
- `SKIP_PREFIXES` 跳过 `lib/ct.sym`（javac 的类型符号表）与 `lib/src.zip`，跑游戏用不到。
- 统计保留下来的字节数，用于「正在下载内置运行时 …（约 N MiB）」这类进度文案。

目录项（`type == "directory"`）不需要显式创建：`try_download_stream` 在写文件前会 `create_dir_all(parent)`。

`apply_executable_bits`（[runtime.rs:468](file://src-tauri/src/runtime.rs#L468)）只在 unix 生效，按清单的 `executable: true` 补 `0o755`。Windows 上没有这个概念，直接跳过。

## 落盘后自检

下载完成不等于能跑。`ensure_java` 在写完文件后立刻用 `launch::java_major(&java)` 真实 spawn 一次 `java -version`：

- 解析不出主版本 → 报「下载完成但无法运行 <path>，请改用系统 Java」，**不写 marker**，下次会重来；
- 主版本低于要求 → 单独报错，不允许低版本冒充；
- 通过才 `write_marker`（先写 `.tmp` 再 rename，避免中断留下半份 JSON）。

入口取的是 `bin/java(.exe)` 而**不是 `javaw`**（`java_bin_name`，[runtime.rs:284](file://src-tauri/src/runtime.rs#L284)）：启动器的日志面板与崩档标记 detection 依赖读取子进程 stdout，`javaw` 没有输出。

命中缓存时也要探一次：`marker.major >= required` 且 `java -version` 仍返回 `>= required` 才算可用，否则视作损坏并重新下载（`runtime_status` 里的 `working` 字段就是这个自检结果，界面上显示成「可用 / 自检失败」）。

## 并发、命令与前端契约

安装与删除共用一把串行锁 `install_mutex`（[runtime.rs:373](file://src-tauri/src/runtime.rs#L373)），防止设置页按钮和启动流程同时写同一个目录。**必须是 `tokio::sync::Mutex`**：安装流程跨 `.await` 持锁，`std::sync::MutexGuard` 会让 `#[tauri::command]` 的 async fn future 不满足 `Send`，编译期就在 `ResultFutureTag::future` 处炸掉。

| 命令 | 说明 |
|---|---|
| `runtime_status` | 返回 `RuntimeOverview`：平台键、是否支持、当前策略、根目录、总占用、已装列表、三个候选组件 |
| `runtime_install(component)` | 主动下载，进度走 `runtime-progress` 事件（`{component, line}`）；只接受 `COMPONENTS` 白名单里的名字 |
| `runtime_remove(component)` | 删除该组件全部版本目录，返回释放字节数 |

`runtime_status` 是 async 命令——它的自检要 spawn 几次 `java -version`，放主线程会卡住设置页。

前端契约在 [api.ts](file://src-tauri/src/api.ts) 的 `RuntimeInfo` / `RuntimeOverview` / `RuntimeProgressEvent` 与三个方法。设置页（[App.tsx](file://src/App.tsx) 的「内置 Java 运行时」区块）负责：进入页面拉一次概览、监听 `runtime-progress` 显示当前行、按 `supported` / `runtimeBusy` / `option.installed && option.working` / `runtimeMode === "off"` 四条件禁用按钮、下载与删除后重新拉概览、`runtime_mode` 随「保存启动设置」一起提交；`useEffect(..., [settings])` 里同步服务端值，避免保存后被旧值覆盖。

## 与镜像层的复用关系

国内加速不需要新代码：`launch::mirror_url` / `mirror_url_at` 已经覆盖 `launchermeta.mojang.com`、`piston-meta.mojang.com` 与 `piston-data.mojang.com/v1/objects/*`（按路径直传镜像），`fetch_json`（[runtime.rs:354](file://src-tauri/src/runtime.rs#L354)）与文件下载都走 `launch::candidates(url, source, "")` 的候选顺序，镜像 4xx 立即换下一个。`source` 由 `launch::resolve_download_source` 解析（带 10 分钟缓存），所以内置运行时的源选择与游戏资源下载保持同一套判定。

## 实测数据

2026-12-25 在本机（windows-x64）跑通完整链路：

| 项目 | 数值 |
|---|---|
| 清单条目 | 402 个文件 + 82 个目录 |
| 原始体积 | 95.8 MiB（`raw`）；`lzma` 变体合计 72.3 MiB |
| 跳过 | `lib/ct.sym` 10.2 MiB |
| 实际下载 | 401 个文件 / marker 记录 89,773,706 字节 |
| 版本 | `21.0.13.1-1` → `openjdk version "21.0.13.1" 2026-11-17 LTS` |
| 端到端耗时 | 125 s（含逐文件 SHA-1 与 `java -version` 自检） |
| 二次调用 | 命中缓存，日志出现「使用内置运行时 java-runtime-delta（Java 21，已缓存）」，不联网 |

体积大头：`lib/modules` 62,149,462、`bin/server/jvm.dll` 14,056,800、`lib/ct.sym` 10,715,138（已跳过）、`bin/awt.dll` 1,498,936。

顺带踩出的通用 bug 见「并行下载、SHA-1 校验与断流重试」的原子写入约定一节：`.aurora.part` 若用 `with_extension` 生成，`bin/java.exe` 与 `bin/java.dll` 会抢同一个临时文件——`javaRuntime` 清单里正好有 5 对这样的同主名文件（`java`、`jimage`、`jpackage`、`conf/security/java.policy|java.security`、`lib/jvm.dll|jvm.cfg`）。

## 已知取舍

- `RUNTIME_INDEX` 的哈希是硬编码的。Mojang 轮换指针后 `all.json` 会 404，此时 `auto` 模式只是退回系统 Java 的原有提示，不影响启动；更新常量即可恢复。
- 不做增量升级：新版运行时需要重新下载全部文件，只保留最新目录（旧目录由「删除」按钮清理）。
- 不裁剪 `lib/modules`。理论上 jlink 能再切掉一大块，但那是 Mojang 自己组装的运行时，动了就要为兼容性负责。
- `smoke_launch` 的上下文 `runtime_root: None`，冒烟检查仍只看系统 Java，避免冒烟过程触发大文件下载。
- Linux / macOS 分支按清单实现了 `executable` 位与平台键映射，但未在真机跑过完整下载。

## 测试覆盖

`runtime.rs` 的离线用例（不需要网络）：

| 用例 | 断言 |
|---|---|
| `os_key_covers_shipped_targets` | 平台键映射，含 `linux/aarch64 → None` |
| `major_parses_mojang_version_names` | 五种官方版本名格式 |
| `manifest_ref_prefers_fully_available_entry` | 优先 `progress == 100` 的灰度条目 |
| `safe_rel_blocks_traversal_and_absolute_paths` | `..`、`/etc/passwd`、`C:\...` 全部拒绝 |
| `plan_skips_compiler_data_and_bad_paths` | 5 条 fixture 里保留 `bin/java.exe` + `lib/modules`，字节合计 62,634,496 |
| `sanitize_version_keeps_dir_names_plain` | `../x` → `.._x`，且 `component_dir` 结果仍在 root 内 |
| `marker_roundtrip_and_listing` | marker 读写、列表、损坏目录的删除与二次删除报错 |
| `runtime_mode_and_components` | 策略解析与组件兜底映射 |
| `ensure_java_rejects_bad_component_names_offline` | 非法组件名在联网之前就被拒绝 |
| `live_runtime_install_smoke`（`#[ignore]`） | 真实下载 + SHA-1 + `java -version` + `find_java(Some(内置), 21)` 命中 + 缓存快路径 |

复跑联网用例（约 86 MiB，缓存保留在 `%TEMP%/aurora-runtime-live`）：

```
cargo test --offline --manifest-path src-tauri/Cargo.toml -- --ignored live_runtime_install_smoke --nocapture
```

## 结论

内置运行时解决的是「用户机器上没有对版本 Java」这个最常见的启动失败原因。数据源与原版启动器一致，所以不需要重新分发 JDK；策略默认保守（`auto` 只在系统 Java 不满足时才下载），失败路径一律退回原有行为；缓存放在清理范围之外，因此是一次性成本。真正需要长期注意的是那条硬编码的索引 URL 与「下载完必须 spawn 一次 `java -version`」这条自检——后者在本轮验证里恰好拦住了被并发写坏的 `java.dll`。
