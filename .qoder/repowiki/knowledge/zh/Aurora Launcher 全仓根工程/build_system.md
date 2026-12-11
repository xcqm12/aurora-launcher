## 1. 使用的构建体系

本仓库为 **Aurora Launcher** 的单体根工程，统一编排三条并行构建链路：

- **桌面启动器（主应用）**：Rust (Tauri 2) + React (Vite + TypeScript)。
  - 顶层 `Cargo.toml` 是 Rust workspace，只包含 `src-tauri` 一个成员；`src-tauri/Cargo.toml` 中 crate-type 同时产出 `staticlib / cdylib / rlib`。
  - 前端产物经 `vite.config.ts` + `tsconfig.json` 编译后输出到 `dist/`，由 Tauri 在编译期通过 `generate_context!` 内嵌进二进制（见 `scripts/build-variant.mjs` 注释说明）。
  - Windows 安装包使用 NSIS 与 MSI 双目标（见 `src-tauri/tauri.conf.json` 的 `bundle.targets`）。
  - release profile 启用 `strip = "symbols"`、`lto = "fat"`、`codegen-units = 1`、`panic = "abort"`、`opt-level = "s"`，对二进制做反逆向加固（顶层 `Cargo.toml` 中已写明意图）。

- **伙伴模组（AI Companion）**：Gradle + Fabric Loom（`mod/companion`）+ Forge（`mod/companion-forge`）+ 扩展（`mod/companion-exp`），均使用各自目录下的 `build.gradle` / `gradlew.bat` / `settings.gradle` 独立维护，与根工程解耦，不共享 root build script。

- **运维与分发脚本**：位于 `scripts/`，由 Node.js 调用（`node scripts/build-variant.mjs`），并配合 PowerShell 完成证书签名、版本校验、哈希生成。

- **CI/CD**：`.github/workflows/build-windows.yml` 是唯一流水线，仅触发于 tag `v*` 推送和 `workflow_dispatch`。

## 2. 关键文件

| 文件 | 作用 |
|---|---|
| `package.json` | 定义 `dev` / `build` / `preview` / `tauri` / `icons` / `bundle:windows` / `bundle:standard` / `bundle:cn` 脚本，统一入口 | `Cargo.toml` | workspace 声明 + release profile 加固策略 |
| `src-tauri/Cargo.toml` | Tauri 二次包名、crate-type、依赖、`custom-protocol` feature |
| `src-tauri/tauri.conf.json` | 应用元信息、`beforeBuildCommand`、NSIS/MSI 打包配置 |
| `src-tauri/tauri.cn.conf.json` | CN 地区变体的差异化构建配置 |
| `scripts/build-variant.mjs` | 选择 `standard` / `cn` 两种 variant，注入 `AURORA_REGION_LOCK` 与 `CARGO_TARGET_DIR`，串行执行 tsc → vite → tauri build |
| `.github/workflows/build-windows.yml` | 矩阵构建两个 variant、收集 artifact、可选签名、GH Release 发布 |
| `mod/*/build.gradle` | Fabric/Forge 各自的 Loom 任务与 Java 21 目标 | 
| `scripts/sign-windows.ps1` | Windows PFX 代码签名 |
| `scripts/check-curseforge-key.ps1` / `save-curseforge-key.ps1` | CurseForge API Key 管理（供 CI 使用） |

## 3. 架构与约定

### 3.1 前后端构建顺序约束
`scripts/build-variant.mjs` 严格按 `tsc --noEmit` → `vite build` → `@tauri-apps/cli tauri build` 的顺序串行执行，并在每个阶段检查退出码。这是因为 Tauri 的 `generate_context!` 会把前端的 `../dist` 编译期内联进二进制——**前端必须先构建成功**。CI 中同样以相同命令序列显式调用 `npm run build`，再跑 `cargo test` 和 `scripts/build-variant.mjs`。

### 3.2 双_variant_ 构建模型
- `variant: standard`（默认）→ `target/release`
- `variant: cn` → 设置 `AURORA_REGION_LOCK=CN`、`CARGO_TARGET_DIR=target/cn`，并使用 `src-tauri/tauri.cn.conf.json` 覆盖默认配置
- 通过 `matrix` 在 CI 上同时构建，产出 `*.exe` 与 `bundle/nsis/*.exe` 两类工件。

### 3.3 版本号管理约定
- `package.json.version`、`src-tauri/Cargo.toml[package].version`、`src-tauri/tauri.conf.json.version` 三处需保持一致（均为 `0.7.3`）。
- CI 在 release job 中校验 tag `refs/tags/vX.Y.Z` 与 `package.json` 的大版本匹配规则：**大版本必须完全相等**，**小版本（第四段递增）只需前三段一致**（即允许 `vX.Y.Z.W`）。
- 发布命名使用 tag 全版本（含第四段），如 `Aurora-Launcher-X.Y.Z-standard-portable.exe`；CI 生成 `SHA256SUMS.txt`，且强制 LF 换行以兼容 Linux/macOS `sha256sum`。

### 3.4 构建产物与发布流程
1. CI 收集 `aurora-launcher-{variant}.exe` 与 `aurora-launcher-{variant}-setup.exe`。
2. 可选步骤：若 `secrets.WINDOWS_CERT_PFX_BASE64` 存在，则用 `scripts/sign-windows.ps1` 对全部 `*.exe` 签名；否则跳过并发布未签名工件。
3. release job 拉取 artifact → 重命名为 `Aurora-Launcher-{tag}-{variant}-x64-setup.exe` / `-portable.exe` → 写入 SHA256 清单 → `softprops/action-gh-release@v2` 上传。

### 3.5 模组侧构建
各模组目录自带 gradle wrapper（Fabric 9.x / Forge 8.x），与根工程互不依赖，单独可构建、单独可 publish Maven publication（`maven-publish` plugin + `MavenPublication` 已配好但 repo 为空）。

## 4. 观察到的约定与受约束的规则

- **约束：release tag 必须与 package.json 版本首段对齐** —— 由 `.github/workflows/build-windows.yml` 的 `Verify tag matches package version` step 强制抛出异常阻断流水线。
- **约束：前端必须在 cargo 编译之前构建完成** —— 由 `scripts/build-variant.mjs` 与 CI 中显式的 Build frontend step 保证，注释指出 Tauri 会在编译期嵌入 `../dist`。
- **约束：CI 仅在 `push` 非空 tag `v*` 或 `workflow_dispatch` 时运行** —— workflow 的 `on:` 字段限定范围。
- **约束：Windows 签名可选但失败不阻断** —— `sign-windows.ps1` 在未提供 PFX secret 时直接 `exit 0` 继续流水线。
- **约束：release asset 的 sha256 列表强制 LF 换行** —— CI 中用 `[IO.File]::WriteAllText(..., $lines -join "`n")` 而非默认的 CRLF，以避免 Linux/macOS 用户 `sha256sum -c` 报错。
- **约束：release profile 固定使用 `strip/symbols`、`fat` LTO、单 codegen-unit、`panic=abort`、`opt-level=s`** —— 顶层 `Cargo.toml` 硬编码，注释说明这是为了「最大化逆向成本」的反逆向加固手段。
- **约束：CN 变体必须走 `tauri.cn.conf.json`** —— `scripts/build-variant.mjs` 中 `variant === "cn"` 分支强制传入该配置文件，并将 `AURORA_REGION_LOCK` 设为 `CN`。
- **约束：Java 编译目标为 21** —— `mod/companion/build.gradle` 中 `options.release = 21` 与 source/target compatibility 均指向 Java 21。
- **约束：Tauri crate-type 必须同时输出 staticlib/cdylib/rlib** —— `src-tauri/Cargo.toml` 中 `[lib] crate-type` 三元组。

### 当前缺失项（仅描述现状）
- 无 Makefile、无 Dockerfile、无跨平台 CI（仅 `windows-latest` matrix）。
- 不存在统一的 root Gradle 聚合脚本，模组间彼此隔离。
- 无上游版本依赖锁定之外的 lock 文件管理（仅有 `package-lock.json` 与 `Cargo.lock`）。