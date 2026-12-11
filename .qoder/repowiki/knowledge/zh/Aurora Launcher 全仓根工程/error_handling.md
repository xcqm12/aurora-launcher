## 1. 采用的系统/方式
Aurora Launcher 的 Rust 后端（`src-tauri/src/*.rs`）**未引入 anyeh、thiserror、eyre 等错误库**，`src-tauri/Cargo.toml` 的依赖列表不含这些 crate；所有对外命令返回值统一为 `tauri::Result<String>` 或自定义结构体（如 `Instance`、`AppSettings`），内部函数返回 `std::io::Result<...>` 与 `Result<..., String>`。错误值本身是**人类可读的中文字符串字面量**（如 `Err("实例目录不存在".into())`、`Err("该资源类型暂不支持自动安装，请先下载再手动导入".into())`），通过 Tauri RPC 层透传到前端 `api.ts` 暴露的 `invoke()` Promise rejection message。
- 异步网络 I/O（reqwest）、文件 I/O（fs）、序列化（serde_json）均用 `?` 运算符配合 `.map_err(|e| e.to_string())` / `.map_err(|_| "...".to_string())` 将底层 Error 适配为 `String`，并在关键节点追加业务上下文（例如 `format!("微软登录请求失败：{e}")?`、`format!("Xbox Live 认证失败：{e}")?`、`format!("Minecraft 登录失败：{e}")?`）。注意：`Cargo.toml` 中并不声明 `anyhow` 依赖，实际代码中也不存在 `anyhow::Result` 用法；baseline 中对该点的描述不准确，当前以仓库实际实现为准。
- 前端 `src/App.tsx` 使用 try/catch 接收 `error.message` 并通过 `setNotice(String(error))` 在 UI 上展示；部分非关键调用显式写 `.catch(() => {})` 忽略错误（如版本列表、Java 查询、包列表获取等），以及 `.catch((error) => setNotice(...))` 把异常信息转成 notice。

## 2. 关键文件
- `src-tauri/src/lib.rs` — 核心 Tauri 命令定义与通用辅助：集中出现大量 `return Err("...".into())` 和 `Err(format!("..."))`，包括代理协议校验、地区检查、CurseForge API Key 校验、实例创建/删除等入口。同时包含网络下载重试与友好错误包装的核心函数：
  - `DOWNLOAD_ATTEMPTS = 3` 常量，表示默认重试次数。
  - `friendly_download_error(error: &reqwest::Error, label: &str) -> String`（第 1565 行附近），区分 decode、timeout、普通错误三类 reqwest 错误并拼接 `{label}` 前缀，用于网络抖动/代理断流场景。
  - `download_bytes_retry<F, P>(...) -> Result<Vec<u8>, String>`（第 1604 行附近），对每个地址最多重试指定次数（间隔 600ms·attempt），4xx 视为确定性失败直接返回，其他错误累加到 `last` 最终汇总为 `{label}失败（已尝试 {attempts} 次）：{last}`。
  - `stream_response_body(...)` 在响应分块读取出错时回传 `friendly_download_error`。
- `src-tauri/src/auth.rs` — 登录链路每一跳都追加中文上下文的 `map_err`，并在 `LoginFailure::new(...)` 处构造特定错误分支（用于微软客户端 ID 校验失败等场景）。文件中存在 1 处 `map_err` / 1 处 `Err(` 调用。
- `src-tauri/src/ai.rs`、`src-tauri/src/launch.rs`、`src-tauri/src/packs.rs`、`src-tauri/src/yggdrasil.rs` — 同样遵循 `map_err(...)?` + `?` 传播的错误模式。
- `src-tauri/src/main.rs` — 进程级 smoke self-test 分支把 `Err(error)` 通过 `eprintln!` 输出并 `std::process::exit(1)`；常规流程调用 `aurora_launcher_lib::run()` 由 Tauri runtime 接管异常。
- `src-tauri/Cargo.toml` — 依赖不含 `thiserror`、`anyhow`、`eyre`，说明本仓没有计划性的错误枚举体系。
- `src/App.tsx` — 前端统一 catch 后设置全局 notice，作为最终用户可见的错误展示出口。

## 3. 架构与约定
- **分层边界**：Rust 后端 → Tauri 命令 → `@tauri-apps/api/core` 的 `invoke()` → React 组件。错误在每层按 `Result<String>` 逐层向上传播，最终由 UI 展示消息字符串。
- **无统一错误枚举**：未发现 `errors.rs` 等模块，也未发现任何 `enum XxxError { ... }` 或 `#[derive(Error)]`。不同命令之间的错误类型完全不可区分（均为 `String`），错误分类靠消息文本语义完成。
- **中间层“友好化”**：`lib.rs` 中 `friendly_download_error(&error, label)` 被用于把底层 network/io error 包装成可显示的标签化错误（见 `Err(error) => return Err(friendly_download_error(&error, label))`）。类似地，多源搜索聚合时以 `last_error` 变量累加并最后 `Err(format!("{label}失败：{last}"))` 汇总。
- **重试/降级**：`lib.rs` 中存在基于 `{attempts}` 次数的重试循环逻辑（`Err(format!("...失败（已尝试 {attempts} 次）：{last}"))`），表明错误会携带重试计数信息。
- **panic 的用法范围**：全仓除测试代码外极少使用 `panic!`。目前发现的 `panic!` 全部位于 `#[test]` 块内（`content.rs` 的单元测试），或 `ai.rs` 的 `-D arg` 参数解析中用 `unwrap_or_else(|| panic!("-D 参数必须带 = 值：{arg}"))` 表示不可恢复的参数契约违规——属于对非法输入的快速失败，而非普通错误路径。

## 4. 观察到的约定与约束
- 所有对外（`#[tauri::command]`）暴露的函数若需要错误信息，均以 `Result<T, String>` 返回，错误值是**直接可显示给用户的中文消息字符串**（`.into()` / `"...".into()`）。
- 对第三方库返回的 `Err(E)` 一律使用 `.map_err(|e| e.to_string())` 转成 `String` 后再 `?` 上抛；仅在业务语义需要时用 `format!("...：{e}")` 追加一层上下文前缀。
- 文件/目录存在性检查失败时统一返回简短中文短语（如 `"实例目录不存在"`、`"目录不存在"`、`"目标不存在"`），便于前端直接提示。
- `main.rs` 中 smoke/self-test 命令行分支约定：`Ok(log) => println!("{log}")`；`Err(error) => eprintln!("... failed: {error}"); std::process::exit(1)` —— 这是该仓库对 CLI 退出码的统一处理方式。
- 前端约定：`try { await api.xxx() } catch (error) { setNotice(String(error)); ... }`，并把非关键调用写成 `.catch(() => {})` 静默吞错。
- 未观察到 `recover`、`anyhow`、`thiserror` 相关的错误枚举或中间件；也不存在全局 `unwrap` 风暴（除测试之外，运行期 `unwrap()` 几乎只出现在配置参数解包、`MutexGuard` 持有和测试代码中）。
- `reqwest` 错误在 `lib.rs` 中的处理被收敛到 `friendly_download_error`，decode/timeout 两类错误会被改写为更具可读性的中文提示，其余错误则原样带上 `{label}` 前缀透出。