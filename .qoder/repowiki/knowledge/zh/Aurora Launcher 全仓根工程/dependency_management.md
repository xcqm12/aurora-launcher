## 1. 使用的包管理器

仓库根是一个 **混合工程**，同时包含三类（加上构建脚本）依赖管理系统：

| 子工程 | 依赖管理工具 | 声明文件 | 锁定文件 |
|---|---|---|---|
| Aurora Launcher (Tauri + React) | Rust + npm | `src-tauri/Cargo.toml`、`package.json` | `Cargo.lock`、`package-lock.json` |
| Aurora Companion 伙伴模组 | Gradle / Fabric Loom | `mod/{companion,companion-exp,companion-forge}/build.gradle`、`gradle.properties` | 无锁文件（见下文） |
| 构建脚本 (`scripts/`) | Python / Node.js / PowerShell | 未声明统一清单（Python 未提供 `requirements.txt`） | — |
| 分发站 & Worker (`server/region-gate`) | Cloudflare Workers (Wrangler) | `server/region-gate/wrangler.toml` | — |

## 2. Rust / Tauri 层（cargo 工作区）

- `Cargo.toml` 是 **工作区根**，仅通过 `members = ["src-tauri"]` 聚合一个包；发布产物通过 `[profile.release]` 的 `strip = "symbols"`、`lto = "fat"`、`codegen-units = 1`、`panic = "abort"`、`opt-level = "s"` 进行反逆向加固。
- `src-tauri/Cargo.toml` 集中声明 `tauri`、`serde`、`reqwest`、`tokio`、`lofty`、`rfd` 等运行时依赖，并使用 `default-features = false` + `features = [...]` 的精确裁剪方式（如 `reqwest { default-features = false, features = ["json", "rustls-tls", "stream"] }`、`flate2 { default-features = false, features = ["rust_backend"] }`）来缩小二进制体积。
- 版本约束使用 **语义化范围符号**（`"^1"`、`"^2"`、`"0.25.5"`），全部依赖解析自公有的 `registry+https://github.com/rust-lang/crates.io-index`——仓库内未发现自定义 registry 或 git 源配置（`.cargo/config.toml` 被忽略规则排除）。
- 完整可复现的锁定依赖树由仓库提交的 `Cargo.lock` 固化。

## 3. JavaScript / Tauri 前端层（npm）

- `package.json` 将依赖分为 `dependencies`（`@tauri-apps/api`、`lucide-react`、`react`、`react-dom`）和 `devDependencies`（`@tauri-apps/cli`、`@types/react*`、`typescript`、`vite`、`@vitejs/plugin-react`）。所有版本均使用 `^` 前缀，表示遵循语义版本的次级增量更新。
- `package-lock.json` 作为 **强制锁定文件** 提交，确保 CI 和开发者安装结果一致。
- 构建脚本直接调用 `node node_modules/<binary>`（而非通过 `npx` 或全局 CLI），例如 `"build": "node node_modules/typescript/bin/tsc --noEmit && node node_modules/vite/bin/vite.js build"`。这意味着 `node_modules` 必须存在，因此 **CI 必须先执行 `npm ci` 或 `npm install`**；若缺少锁文件则构建会失败。
- CI 流水线 (`.github/workflows/build-windows.yml`) 显式执行 `npm ci`（`cache: npm`），随后再编译前端资源。

## 4. Gradle / Fabric Loom 模组层

三个模组工程结构相似但版本隔离：

- `mod/companion/build.gradle` 使用 `net.fabricmc:fabric-loom-remap` 插件 (`version: ${loom_version}`) 并声明 `minecraft`、`mappings loom.officialMojangMappings()`、`modImplementation net.fabricmc:fabric-loader:${project.loader_version}`、`modImplementation net.fabricmc.fabric-api:fabric-api:${project.fabric_api_version}`。
- `mod/companion/gradle.properties` 以属性形式集中给出：`minecraft_version=1.21.1`、`loader_version=0.20.1`、`loom_version=1.19-SNAPSHOT`、`fabric_api_version=0.116.17+1.21.1`，并通过 `org.gradle.jvmargs=-Xmx1G`、`org.gradle.parallel=true`、`org.gradle.configuration-cache=true` 调优 Gradle 自身行为。
- `mod/companion/src/main/resources/fabric.mod.json` 是 Fabric 加载器的运行时模块清单（不包含依赖版本号）。
- 关键约定：**Gradle 未提交任何 `*.lock` 类文件**，依赖版本通过 `gradle.properties` 中的 `project.*_version` 变量集中管理。**这是本仓库唯一一处没有锁定文件的子系统**，其版本稳定性依赖于显式的 `gradle.properties` 常量而非 lockfile。
- `mod/companion-exp/gradle.properties` 与 `mod/companion-forge/gradle.properties` 分别固定 `1.21.4`/Fabric 生态与 `1.20.1`/Forge 生态的版本常量（含 Forge 侧 `forge_version=47.4.28`），二者与 `mod/companion` 互不共享依赖树。

## 5. 其他辅助依赖

- `scripts/sync-mcmod-db.py`、`scripts/mcmod-search-proxy.py`、`scripts/network_check.py` 等 Python 脚本未附带 `requirements.txt` / `pyproject.toml`，属于 **未声明依赖** 的实现细节。
- `scripts/github-ip-fallback.ps1`、`scripts/sign-windows.ps1`、`scripts/trust-codesign-cert.ps1`、`scripts/check-curseforge-key.ps1`、`scripts/save-curseforge-key.ps1` 为纯 PowerShell 工具脚本，无外部库依赖。
- `server/region-gate/wrangler.toml` 用于 Cloudflare Workers，该 Worker 源码极简（仅 `src/index.js`），未见额外 JS 依赖声明。

## 6. 观察到的约定与规则

1. **Rust 锁定优先**：`Cargo.lock` 随仓库提交，发布二进制基于锁定树构建，且工作区 `resolver = "2"`。
2. **npm 锁定优先**：`package-lock.json` 随仓库提交，`build` 脚本依赖 `node_modules` 存在，实际构建链要求先安装依赖；CI 固定使用 `npm ci`。
3. **Gradle 不锁定**：各模组工程的 `build.gradle` 中无锁机制，**依赖版本完全由 `gradle.properties` 中的 `*_version` 变量驱动**，这是该子系统与其他子系统在策略上的最大差异点。
4. **Rust 精简默认功能**：对体积敏感 crate（`reqwest`、`flate2`）显式关闭 `default-features` 并用白名单开启所需 feature，属于被代码强化的体积优化惯例。
5. **Fabric 模组编译目标固定为 Java 21**：`tasks.withType(JavaCompile).configureEach { it.options.release = 21 }` 与 `sourceCompatibility/targetCompatibility = VERSION_21`。
6. **未使用私有注册表或 GOPRIVATE**：所有 cargo source 均为 `registry+https://github.com/rust-lang/crates.io-index`，未发现 `.cargo/config.toml`、`Cargo.toml [registries]`/`[source]` 字段、Go module 代理设置。
7. **Tag/版本校验**：`build-windows.yml` 的 `release` job 通过 PowerShal 读取 `package.json` 的 `version` 字段与 Git tag 比较，强制 tag 前三段与 `package.json` 版本一致（小版本第四段递增时允许 `StartsWith` 匹配）。这构成一条由 CI 保证的 **tag ↔ package.json 版本一致性规则**。

## 7. 相关文件

- `Cargo.toml`（工作区根、发布 profile）
- `Cargo.lock`（Rust 依赖锁定）
- `src-tauri/Cargo.toml`（Rust 依赖声明）
- `package.json`、`package-lock.json`（npm 依赖及锁定）
- `mod/companion/build.gradle`、`mod/companion/gradle.properties`（Fabric 模组依赖 + 版本常量）
- `mod/companion-exp/gradle.properties`、`mod/companion-forge/gradle.properties`（另两个模组的版本常量）
- `.github/workflows/build-windows.yml`（CI：`npm ci`、tag → package.json 版本校验）
- `scripts/*.py`、`scripts/*.ps1`、`scripts/*.mjs`（未声明依赖的辅助脚本）
