## 1. 配置加载的总体方案

Aurora Launcher 的运行时配置由四层组合而成：

- **应用持久化配置**：以 `settings.json`（JSON）格式存储在 AppData 数据目录下，通过 Rust 结构体 `AppSettings` 序列化/反序列化。
- **编译期/运行期注入的配置开关**：环境变量与 `option_env!` 宏在构建时注入，用于控制区域锁定、GitHub Token 等不写入磁盘的安全敏感信息。
- **前端构建配置**：Vite（端口、开发服务器）、package.json 脚本，以及 Tauri 双配置文件 (`tauri.conf.json` / `tauri.cn.conf.json`) 决定打包产物标识。
- **引导型指针配置**：`settings.json` 顶层额外解析一个 `{ "data_dir": "..." }` 字段作为实际数据落盘位置，支持首次部署即把配置落到自定义目录。n
## 2. 核心文件与职责

| 文件 | 作用 |
|---|---|
| `src-tauri/src/lib.rs` | `AppSettings` 结构体定义（含所有字段、默认值、归一化逻辑）、`read_settings` / `write_settings` / `save_settings` / `get_settings`、`data_dir` / `bootstrap_dir` / `effective_data_dir` 解析、`normalized_proxy` 校验、`http_client` 构造入口、`test_proxy` 连通性诊断 |
| `src-tauri/build.rs` | `tauri_build::build()` + `cargo:rerun-if-env-changed=AURORA_BUILD_VERSION` / `AURORA_REGION_LOCK` 声明，保证 env 变化后强制重编译 |
| `src-tauri/tauri.conf.json` | 主发行版 Tauri 配置（productName= Aurora Launcher, identifier=com.aurora.launcher, 窗口、CSP、NSIS+MSI targets） |
| `src-tauri/tauri.cn.conf.json` | CN 变体重写 productName、identifier、bundle.targets=[nsis]，仅覆盖差异字段，继承主配置 |
| `scripts/build-variant.mjs` | Node 侧编排器：按 `standard/cn` 传入 `AURORA_REGION_LOCK`、独立 `CARGO_TARGET_DIR=target\cn`，选择对应 tauri conf；先执行 tsc + vite build，再 `spawnSync` 调用 `@tauri-apps/cli` 带 `--config` 参数 |
| `package.json` / `vite.config.ts` | `dev`（`vite`，port 1420）/ `build`（tsc --noEmit + vite build）/ `bundle:*` 脚本；devUrl http://localhost:1420，strictPort=true，忽略 src-tauri 监听 |
| `Cargo.toml` | cargo 版本与依赖清单（版本由构建 env 覆盖） |

## 3. 架构与约定

### 3.1 持久化 settings.json 模型

- 数据结构：`pub(crate) struct AppSettings` 集中声明所有用户可编辑项（proxy、sakura_enabled、shared_game_dir、download_source、ms_client_id、active_account、mp_peers、instances_dir、data_dir、sakura_source、ai_*、launch_pipeline、jvm_optimize/jvm_gc/extra_jvm_args/extra_game_args、window_*、ui_theme），全部带 `#[serde(default)]`。
- 默认值：通过 `Default` trait 实现（如 download_source="official"、ai_enabled=true、jvm_gc="g1"、launch_pipeline="native"、window_width=854 / window_height=480），空 settings.json 或读失败时回退到 `AppSettings::default()`，保证安全。
- 路径解析：`bootstrap_dir = app.path().app_data_dir()` → `data_dir()` 从该目录下的 `settings.json` 中解析顶层 JSON 的 `data_dir` 字段，作为实际数据落盘根目录，未指定则留在默认 AppData 下；`instances_file` / `settings_file` 在其下追加 `instances.json` / `settings.json`。
- 写入策略：写到 `<path>.json.tmp` 再 `rename` 原子替换，避免进程中途崩溃留下残缺文件。
- 引导式迁移：`save_settings` 先把带新 `data_dir` 指针的配置写回默认位置使 `data_dir()` 立即生效，再把旧目录下的 `accounts.json`、`instances.json`、`sakura.img`、`sakura.meta` 及 `authlib`/`easytier` 子目录复制到新目录（保留原件作备份）。

### 3.2 环境变量 / 编译期常量 分层注入

优先级统一为：运行时环境变量 > 编译期 `option_env!` > 配置文件 > 代码默认值。

- `github_api_token()`（lib.rs）：`std::env::var("AURORA_GITHUB_TOKEN")` 优先于 `option_env!("AURORA_GITHUB_TOKEN")`，为空则匿名请求，明确“不落盘、不进日志”。
- `region_lock_enabled()`：比较 `option_env!("AURORA_REGION_LOCK") == Some("CN")`。
- `AURORA_BUILD_VERSION` / `AURORA_REGION_LOCK`：仅在 `build.rs` 中用 `println!("cargo:rerun-if-env-changed=...")` 声明重编译触发条件（注释说明是为解决 rust-cache 命中旧产物导致在线更新比对落后）。
- `CARGO_PKG_VERSION`：`launcher_user_agent()` 通过 `env!("CARGO_PKG_VERSION")` 生成 UA `AuroraLauncher/{version}`。
- `AURORA_MS_CLIENT_ID`：`auth.rs` 中优先读 `std::env::var`，非空直接使用，否则回退配置项（`ms_client_id`）。n
### 3.3 双变体构建（standard / cn）

- `scripts/build-variant.mjs` 是唯一编排点：根据 `process.argv[2]` 决定 variant；`cn` 分支设置 `AURORA_REGION_LOCK=CN` 并使用独立 `CARGO_TARGET_DIR=target\cn`，再通过 `--config src-tauri/tauri.cn.conf.json` 切换 Tauri 配置。
- `tauri.cn.conf.json` 只覆盖差异字段（productName="Aurora Launcher CN"、identifier=com.aurora.launcher.cn、targets=[nsis]），其余继承主配置；这是标准的 Tauri config override 用法。
- 前端必须先构建（Vite 嵌入 `../dist`），脚本分别直接 `execPath` 调用 tsc/vite.js，避免 Windows 下 spawnSync 对 .cmd shims 报 EINVAL。

### 3.4 前端构建配置

- `vite.config.ts`：`server.port=1420` + `strictPort=true`（严格绑定端口，避免与其他服务冲突），`watch.ignored=["**/src-tauri/**"]`；React 插件。
- `package.json`：`dev` → `vite`；`build` → `tsc --noEmit && vite build`；`tauri` 命令委托 `@tauri-apps/cli`；提供 `bundle:windows` / `bundle:standard` / `bundle:cn` 供 CI 或开发者使用。

### 3.5 配置校验与白名单归一化

`save_settings` / 辅助函数对外发输入做白名单归一化后再落盘：

- `normalized_proxy(proxy)`：必须能解析为 URL，scheme 仅限 `http`/`https`，否则返回错误。
- `normalize_download_source(value)`：允许 `bmclapi` / `auto` / `official`，或 `custom:` 前缀的后随内容非空前缀；非法值静默回退 `official`（注释说明修复了旧实现把 custom 静默重置的问题，并有单元测试回归用例）。
- `normalize_pipeline(value)`：仅 `compat` 保留，其他都变为 `native`。
- `normalize_jvm_gc(value)`：仅 `zgc`/`off` 保留，其他回退 `g1`。
- `normalize_ui_theme(value)`：仅 `light`/`system` 保留，其他回退 `dark`。
- 数值范围：`window_width`/`window_height` 在 `clamp(100, 7680)` / `(100, 4320)` 内截断。
- 特殊处理：`save_settings` 中把 `data_dir` 新值写入默认位置后立即生效（引导配置），然后递归拷贝旧目录下的 `accounts.json`、`instances.json`、`sakura.img`、`sakura.meta` 到新目录（作为备份）。n
## 4. 观察到的约定与约束

- **约定**：所有可持久化的用户选项都集中在 `AppSettings` 一个结构体中，新增字段需同步 `Default` 实现；新增可选配置项应在 `save_settings` 处增加对应归一化/校验分支后再序列化。
- **约定**：需要落盘的敏感信息（AI key 等）走 `auth::protect` / `auth::unprotect` 加密；`get_settings` 中会清空 `ai_key` 再给前端，仅 AI 相关 API 透传明文。
- **约定**：运行时密钥（GitHub Token、Region Lock）优先通过环境变量注入，`AURORA_*` 命名空间保持一致，不使用额外 dotenv 工具，也不写入配置文件。
- **约束（build.rs 显式声明）**：修改 `AURORA_BUILD_VERSION` 或 `AURORA_REGION_LOCK` 必须重新编译；否则 rust-cache 命中旧产物会导致 `option_env!` 读到旧 tag、在线更新比对永远落后。
- **约束（tauri.conf.json schema）**：产品名和 identifier 两个变体不同（`.cn` 后缀），不能互相复用同一 identifier，安装/升级包互斥。
- **约束（Vite）**：开发服务器端口固定 1420 且 strictPort，构建产物的 devUrl 硬编码与之匹配，修改任一需要同步另一处。
- **约束（Proxy 协议）**：proxy 配置必须为完整 URL 且 scheme 仅为 http/https，不接受 socks/hk 等其它 scheme。
- **约束（下载源）**：`download_source` 不在官方三值（official/bmclapi/auto）内且不满足 `custom:<base>` 格式（含 `custom:` 后内容全空白时视为未配置）时被静默重置为 `official`，因此上游自定义镜像地址不可随意拼错——该行为有单元测试保证。
- **约束（Windows 构建）**：`bundle:*` 脚本通过 `spawnSync` 直接调用 node_modules 下绝对路径的二进制（绕过 .cmd shim），Node 参数 `env` 携带 `AURORA_REGION_LOCK` 与 `CARGO_TARGET_DIR`，在 Windows 上必须这样调用，否则会 EINVAL。
- **约定**：`instances_dir` 为空时使用 `data_dir()/instances`，非空则原样作为实例根目录（被多个模块消费）。