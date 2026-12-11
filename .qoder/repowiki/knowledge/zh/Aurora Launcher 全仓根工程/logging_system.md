## 1. 整体情况

本仓库的 Rust/Tauri 后端**未引入专用日志框架**。经核查：
- `src-tauri/Cargo.toml` 的 `[dependencies]` 中没有 `log`、`tracing`、`env_logger`、`simple_logger` 等 crate；`Cargo.lock` 中虽存在 `tracing` 条目，但它是 `reqwest`/`tokio`/`ureq` 等网络依赖的间接依赖，并未被应用层使用。
- 全仓无 `use tracing::` 或 `use log::` 语句——经 grep 校验结果为空文件集合。

因此，后端日志输出走的是语言原生的标准输出/错误流。Java 伙伴模组侧则使用 SLF4J。

## 2. Rust 侧日志方式

- **成功路径输出**：`println!` —— 用于冒烟测试和自检报告返回给调用方。
  - `main.rs:47` `Ok(log) => println!("{log}")` 将 `smoke_launch` 结果打印到 stdout。
  - `main.rs:57` `Ok(report) => println!("{report}")` 将 `self_test` 报告打印到 stdout。
  - `moddb.rs:819` `println!("names={:?}", names);` 作为调试输出。
  - `playlists.rs:1149` `println!("{name}: {} B, {mime}", ...)`、`playlists.rs:1152` `println!("{name}: 失败 {e}")` 为进度/失败提示。
- **失败/诊断输出**：`eprintln!` —— 面向 stderr，不干扰调用方的 stdout 返回值。
  - `main.rs:49` `eprintln!("launch smoke failed: {error}");`
  - `main.rs:59` `eprintln!("self-test failed: {error}");`
  - `moddb.rs:807/881` `eprintln!("skip: resolve service unreachable: {e}");`
- **致命错误**：`panic!` —— 用于不可恢复的数据解析失败，而非普通日志。
  - `ai.rs:131` `-D 参数必须带 = 值`、`content.rs:1420/1423` 服务器列表格式校验失败。

**无文件 sink、无日志级别、无结构化字段**，所有输出均为人类可读字符串，且全部直接写入进程标准流。

## 3. Tauri 与前端交互方式

日志事件通过 Tauri 的 `Emitter` 通道在 Rust 后端与 React 前端之间传递（`lib.rs`、`loaders.rs`、`multiplayer.rs`、`update.rs`、`ai.rs` 均 `use tauri::Emitter;`）。这是**运行时状态上报**机制，并非持久化日志——它把进展、进度百分比、错误消息以 JSON event 推送到前端 UI 显示，本身不写磁盘。

## 4. Java 伙伴模组侧（SLF4J）

三个 Gradle 工程中的客户端代码统一使用 SLF4J + `LoggerFactory.getLogger`，日志类别名固定：

| 类 | Logger 类别名 |
|---|---|
| `me.aurora.companion.AuroraCompanionMod` | `aurora-companion` |
| `me.aurora.companion.AuroraCompanionClient` | `aurora-companion` |
| `me.aurora.companion.forge.ClientCompanion` | `aurora-companion` |
| `me.aurora.companionexp.XiaoqiClient` | `xiaoqi-companion` |

该日志由 Minecraft 加载器/Fabric/Forge 控制台接管，未见仓库内自定义配置。

## 5. 运维脚本日志

- Python 脚本使用内置 `logging` 或直接 `print`/`sys.stderr` 输出（如 `scripts/network_check.py`、`scripts/sync-mcmod-db.py`、`scripts/mcmod-search-proxy.py` 的 `log_message`），未封装公共 logger 抽象。
- JS 构建脚本使用 Node.js `console.log`（`scripts/build-variant.mjs`、`scripts/generate-icons.mjs`）。

## 6. 约定与约束（基于事实归纳）

1. **后端不使用任何日志库**——`Cargo.toml` 未声明日志依赖，源码中不存在 `tracing`/`log` 的使用点（grep 验证为空集），日志仅通过 `println!`/`eprintln!` 打入 stdout/stderr。
2. **stdout vs stderr 分工约定**：可序列化的成功结果（`smoke_launch`、`self_test`）走 `println!`，运行期失败/跳过/不可用告警走 `eprintln!`。
3. **致命错误用 panic 而非 error log**：数据校验失败一律 `panic!` 中止进程，不做降级记录。
4. **Tauri Emitter 承担“日志式”状态推送**：后端 → 前端的实时信息通过 `tauri::Event` 发射，前端负责展示；这不是可持久化日志。
5. **Java 模组日志类别名硬编码常量**（`aurora-companion`、`xiaoqi-companion`），新增组件需遵循同类命名以便区分来源。

**总结**：本仓库没有一个集中管理的日志子系统——Rust/Tauri 端仅依靠原生标准输出做命令行调试输出，并通过 Tauri 事件通道向 UI 推送运行态信息；Java 模组侧统一使用 SLF4J。不存在统一的日志级别、结构化字段、sink 路由或收集策略。