# Aurora Launcher

Windows 优先的 Minecraft 启动器：Rust + Tauri 2 + React 19。真正的游戏启动与加载器自动安装、微软正版 / LittleSkin / 离线登录、模组资源中文搜索与安装、本地音乐舱、EasyTier 联机、游戏内 AI 伙伴。仓库保持 MIT 开源。**安卓线自 0.7.5 起单独走 `aurora-launcher-android` 分支**（桌面包仍出自 `main`），两边共用同一份 Rust 后端，只在启动链上分叉。

- 仓库：<https://github.com/xcqm12/aurora-launcher>
- 最新 Release：<https://github.com/xcqm12/aurora-launcher/releases/latest>
- 分发下载页：<https://aurora.qlm.org.cn/>（原 mcdles.us.ci）
- 历史版本更新记录：[RELEASE_NOTES.md](RELEASE_NOTES.md)
- 安卓线分支：<https://github.com/xcqm12/aurora-launcher/tree/aurora-launcher-android>（APK 与安卓 Java 运行层索引都发布在这条线上）

## 预览

| 总览 | 资源发现（中文搜索「背包」，Modrinth 来源） |
| --- | --- |
| ![总览](docs/images/screenshot-home.jpg) | ![中文搜索](docs/images/screenshot-discover-zh.jpg) |

| 音乐舱 | 在线更新（设置 → 关于） |
| --- | --- |
| ![音乐舱](docs/images/screenshot-music.jpg) | ![在线更新](docs/images/screenshot-settings-update.jpg) |

[![宣传视频](docs/images/promo-cover.jpg)](https://aurora.qlm.org.cn/media/aurora-promo.mp4)　*▶ 点击封面观看宣传视频（aurora.qlm.org.cn）*

## 功能一览

- **实例与启动**：多实例管理（独立 libraries/assets/natives/mods 等），自动解析合并继承版本 JSON；Rust 原生下载管线（批次合一并行、并发 16、流式 SHA-1 校验、断流重试）。
- **加载器自动安装与升降级**：Forge / NeoForge / Fabric / OptiFine / LiteLoader / Cleanroom 一键安装（官方安装器限时代跑 + 失败库镜像预下载重试），进度全程可见；实例管理里可随时切换版本——官方版本下拉、当前/最新标注、自动识别「更新 / 降级 / 重装」，装完自动切换启动版本且旧版本文件保留，实例运行中会拦截安装。
- **登录**：微软设备码登录（内置自有已过 Mojang 审核的 Client ID，开箱可用）、LittleSkin（Yggdrasil 密码 + OAuth 设备码流）、离线模式；令牌 DPAPI 加密本机保存，密码不落盘。
- **资源发现**：Modrinth / CurseForge 搜索与校验安装；中文关键词自动路由 MCIM 翻译索引，结果带「中文名（英文名）」，CurseForge 中文搜索免 API Key。模组/光影下载流式写盘、断流 Range 续传，Modrinth 双源（官方 CDN / 自建镜像）自动测速择优，已存在的同文件直接跳过。
- **镜像加速**：下载源 official / BMCLAPI / auto（自动探测更快者）/ 自定义镜像（BMCLAPI 兼容布局）。
- **音乐舱**：本地音乐导入（mp3 / flac / ogg / wav / m4a）、频谱可视化、自动歌词（内嵌标签 → LRCLIB → 网易云兜底）、网易云 / QQ 音乐歌单导入与在线试听。
- **联机（实验）**：EasyTier 虚拟局域网，房间码即开即玩，日志面板与虚拟 IP 展示。
- **AI 伙伴「小七」（实验）**：游戏内独立实体（银铃 · GLM 狐娘 GeckoLib 模型，已内置 GeckoLib 无需另装），观察玩家行为，`#ai` 对话；
  支持 DeepSeek / 智谱 GLM（`https://open.bigmodel.cn/api/paas/v4`，默认模型 `glm-5.4`）等 OpenAI 兼容接口；
  还能按指令自行寻路探索、收集材料、拾取掉落物交给玩家、打怪、合成，或传送到玩家身边；小七是服务端独立实体，不会接管玩家操作（多人无模组时退化为本地跟随幽灵）；模组提供 Forge 1.20.1 / Fabric 1.21.1 / Fabric 1.21.4 三个版本；API Key 仅在 Rust 侧 DPAPI 加密。
- **内置 Java 运行时**：按 Mojang 官方 `javaRuntime` 清单（与原版启动器同一条 `all.json` → `manifest.json` → 逐文件 SHA-1）下载并缓存官方精简 runtime，本机没装 Java、或装的版本不对也能直接启动；缓存在 `<数据目录>/runtime/<平台>/<组件>-<版本>/`，1.21.1 用 `java-runtime-delta`（Java 21，401 个文件约 86 MiB，跳过 javac 才需要的 `lib/ct.sym`）。设置 → 启动与性能 三档策略：自动（系统 Java 不满足要求时才下载，默认）/ 内置优先（始终用自带 runtime）/ 关闭（只用系统 Java）；实例里手动指定过 Java 时不抢方向盘，下载或自检失败则退回原来的提示，不会把启动卡死。缓存不在「清除游戏缓存」的清理目标里，下载一次长期复用，设置页显示版本、文件数、占用与 `java -version` 自检结果，可单个删除。
- **安卓（实验）**：同一个 APK 里直接 `dlopen libjvm.so` 起**进程内 JVM**，不 exec、不依赖手机上有 Java——运行层按 Termux 口径的 `aarch64` / `arm` 索引下载官方 OpenJDK（sha512 校验后解到 `<数据目录>/android-runtime/jre<主版本>-<abi>/`），并按实例版本 JSON 要求的 Java 大版本挑选：MC 26.4.1 要 25、老版本要 21，两份可以并存（一个进程只能有一个 JVM，换版本要把启动器从最近任务里划掉重开）。实例卡片上「进程内启动」按 ①附加线程 → ②系统属性 → ③`URLClassLoader` → ④`Class.forName` → ⑤取 `main` → ⑥反射调用逐段记账，失败也保留已经走过的路，同时写进该实例日志面板与 logcat（前缀 `[aurora-boot]`）；「渲染自测」由 Rust 自己握 EGL 上下文把颜色真正上屏几帧，用来把「这台机器有没有可用的 GL」和「游戏起不起得来」分成两件事量。渲染档位（Mesa Zink / Turnip / llvmpipe / ANGLE / GL4ES）只改 `-Dorg.lwjgl.*.libname` 与环境变量、不改游戏本体，缺哪个文件就报哪个。要真玩整合包，当前路线仍是「`.mrpack` → 手机上的 FCL / Zalith / Amethyst」。
- **清理与维护**：设置 → 「清除游戏缓存」一键删除共享目录与所有实例下的 `assets`（可重新下载的官方资源）；`libraries` 一律保留（含原版库与 Forge / OptiFine 等安装器生成的文件）。完成后显示清理目录数与释放空间，存档、模组、资源包、配置不受影响，目录重叠时自动去重，被占用的文件单独列出；启动 Forge 实例前会自检安装文件，缺失时提示重新安装加载器。
- **实例内容管理**：模组启停（保留文件名）、光影 / 资源包 / 原理图 / 存档管理、截图墙、`servers.dat` 服务器列表与配置文件编辑，改动自动备份。
- **模组自动检查更新与选择性更新**：打开实例管理或「模组」页时自动向 Modrinth / CurseForge 双源检查已安装模组的更新（10 分钟缓存，只读检查运行中也可用），页签与面板显示可更新数量；更新列表可逐项勾选（默认全选可下载项，支持全选 / 全不选 / 行内单独升级），点「更新所选」只升级勾选的模组；升级前自动备份旧文件到 `mods/backup/`，下载校验后替换并保留禁用状态。
- **模组升级回退**：每次升级在备份目录写入清单（记录旧文件与被替换/新增文件），「模组」页展示「升级备份（可回退）」面板；支持单条回退、勾选回退或「全部回退」，恢复旧版本文件并移除对应新版本文件（保留禁用状态），升级时自动补齐的前置会保留并提示；兼容此前无清单的旧备份（按 jar 内 modId / 文件名自动配对当前文件）。实例运行中会拦截回退。
- **启动崩溃自动回退并重启**：记录每个实例最近一次成功启动时间（日志出现主菜单 / 音效引擎 / 进入世界标记，或进程存活超过观察期）；若游戏在启动阶段异常退出，或日志出现 Mixin / ModLoading / 注册失败等致命错误并停在 Forge 错误界面（非用户手动停止），启动器自动结束异常进程、回退该时间之后尚未回退的模组升级备份，在控制台与通知中显示回退结果，并自动重新启动游戏一次；若重启后仍崩溃则停止自动重试并提示手动处理。
- **存档自动备份**：每次启动 Java 进程前，先修复读不出来的 `level.dat`，再为 `saves/` 下每个世界补一份 zip 快照，落在实例根的 `world-backups/<世界>/`（独立于 `saves/`，游戏与世界列表都看不见）。按「文件数 + 总大小 + 最新修改时间」算指纹，世界没变化就不重复压缩；区块文件（`.mca`）内部已是 zlib 流，直接原样存而不二次压缩。默认每个世界保留 8 份、快照总量超过 4 GB 从最旧的清理、单个世界超过阈值（默认 1024 MB）跳过自动快照，这些都在 设置 → 启动与性能 里可调，也可以随时在「存档」页手动建点。
- **崩档自动回退**：游戏退出后按硬证据判断损坏——`level.dat` 与 `level.dat_old` 都解析不出来，且修改时间晚于本次启动。能读到 `level.dat_old` 就原地回填（进度一点不丢）；读不出来才回退到本次启动之前最近一份「解压后 `level.dat` 确实能打开」的快照，被替换下来的目录改名移进 `world-backups/_corrupt/` 保留而不是删除。日志里出现读档失败标记但存档仍打得开时只在日志与通知里提醒、不自动覆盖，避免误把刚打进去的进度回滚掉；同一世界 3 小时内只自动回退一次，防止反复回滚。实例运行中会拦截所有快照与回退操作。

## 下载安装

Windows 与 Linux 发行变体随版本发布（见 Release 或分发站 `download/`）：

| 平台 | 变体 | 适合 | 形态 |
| --- | --- | --- | --- |
| Windows | `standard` | 海外/标准环境 | 便携版 exe（免安装）/ NSIS 安装版 exe |
| Windows | `cn-restricted` | 中国大陆锁区版（资源下载受限提示） | 便携版 / 安装版 |
| Linux（x64，预览） | `standard` / `cn-restricted` | 同上 | AppImage 便携包 / deb / rpm 安装包 |
| Android 7.0+（API 24，arm64-v8a / armeabi-v7a） | `standard` | 尝鲜与验证，尚未能进入游戏本体 | 已签名 APK（与桌面包同一批 Release 资产） |

- Windows 产物均带自签名代码签名（`CN=SevenZeroMeowTeam`，未受公共信任，首次运行可能有 SmartScreen 提示），并附 `SHA256SUMS.txt` 供校验。
- Linux 版为早期预览：界面与在线更新已可用（AppImage 自替换、deb/rpm 经 pkexec 授权安装并自动重启），游戏启动链路仍以 Windows 为主，建议仅尝鲜。
- Android 产物命名为 `Aurora-Launcher-<版本>-<arm64|armv7|universal>-release.apk`，附在 `SHA256SUMS.txt` 里；APK 不在线更新范围内（在线更新只挑桌面资产），升级要重新下载安装。包内 `versionName` 仍是三段 semver（Tauri 的限制），分辨具体版本请以 SHA256 为准。
- 分线之后安卓只发 **`android-*` tag**（如 `android-0.7.5.7`），不再蹭桌面的 `v*`：`v*` 一推就触发桌面 CI，会把同一条 Release 里的 10 个桌面包重刷一遍并覆盖 `SHA256SUMS.txt`。运行层包（`aurora-android-jre-<主版本>-<abi>.zip`）仍以分发站为准，索引 `aurora-android-jre-index.json` 里 append 新条目、不重排旧条目，GitHub / Gitee 的 `aurora-launcher-android` 分支副本与 `android-*` tag 只是兜底。
- **在线更新**（0.7.1.8 起）：设置 → 关于 → 「检查更新」，自动比对 GitHub Release 四段全量版本，按当前平台、架构与发行变体筛选资产（Windows setup / portable exe，Linux AppImage / deb / rpm，macOS dmg 仅下载手动安装），下载并做 SHA256 校验；安装版（0.7.3.5 起）校验通过后静默就地升级并自动重启，便携版（0.7.4.1 起）自动替换当前程序并重启，旧版本文件自动清除，实例、账户与设置完整保留。下载优先走自建分发站镜像（0.7.4.3 起，5 秒探测不可达自动回退 GitHub，双向兜底）；弱网支持 Range 断点续传，失效的 GitHub 令牌会自动回退匿名请求。

## 快速上手

1. **登录**：设置 → 账户。微软登录直接点「微软登录」按提示输入设备码即可（无需配置）；LittleSkin 填邮箱/密码或使用授权登录；离线模式输入用户名。
2. **创建实例**：选 Minecraft 版本（可选加载器），首次启动自动下载游戏文件（支持镜像加速）。
3. **装模组**：发现页搜索（支持中文），选中版本一键装入实例；也可在实例管理里拖拽导入。
4. **联机**：实例页联机卡片，房主「创建房间」把房间码发给朋友；需要管理员权限创建虚拟网卡，跨网联机需在设置里配置共享节点（官方公共节点已下线）。
5. **AI 伙伴**：设置里选服务商预设（DeepSeek 或 智谱 GLM · 狐娘）并填 Key，实例页一键安装 Companion 模组（支持 Forge 1.20.1 与 Fabric 1.21.1 / 1.21.4，模型与 GeckoLib 已打包在内）。

## 从源码构建

```powershell
npm install
node node_modules/typescript/bin/tsc --noEmit
node node_modules/vite/bin/vite.js build     # dist 必须先于 cargo（generate_context! 编译期读取）
cargo test --manifest-path src-tauri/Cargo.toml
node scripts/build-variant.mjs standard      # target/release（Windows: NSIS；Linux: AppImage/deb/rpm）
node scripts/build-variant.mjs cn            # target/cn（锁区变体）
```

安卓线（在 `aurora-launcher-android` 分支上）需要 NDK 与 JDK，ABI flavor 由 `src-tauri/gen/android/buildSrc` 里的 rust 插件按 `-P abiList / archList / targetList` 现建：

```powershell
$env:NDK_HOME = "$env:LOCALAPPDATA\Android\Sdk\ndk\30.0.14904198"
$env:CARGO_TARGET_DIR = "C:\aurora-android\target"   # 与桌面的 F:\963\target 分开，交叉产物互不干扰
$env:RUSTFLAGS = "-landroid -llog -lOpenSLES"
npm run build                                        # 必须先于 cargo：build.rs 的 generate_context! 编译期读 dist/
cargo build --release --target aarch64-linux-android # armv7 用 armv7-linux-androideabi
cd src-tauri\gen\android
./gradlew.bat -P abiList=arm64-v8a -P archList=arm64 -P targetList=aarch64 assembleArm64Release
```

之后 `zipalign` + `apksigner` 出正式包（keystore 放在仓库外，不入库）。出包前有**三道只在真机上才暴露的保险**，都过一遍再装机：`cargo check --target armv7-linux-androideabi`（Windows 的 `cargo check` 默认根本不编译 `cfg(target_os = "android")`，32 位那遍才是门）；按 NDK 头核对 EGL / GL 常量数值（填错不报错，只在真机上回 `EGL_BAD_ATTRIBUTE`，和「这台硬件不支持」长得一模一样）；把包内 `.so` 的未解析符号对着**真机的导出表**核一遍（手写 `#[link]` 引一个目标上不存在的库，后果是 `System.loadLibrary` 直接失败——启动器打不开，且没有任何 Java 层报错）。

发布：小版本不改版本文件，递增四段 tag（`v0.7.1.8` → `v0.7.1.9`，第四段到 9 后第三段顺延）；推送 `v*` tag 触发 CI（Windows + Linux 双平台、standard / cn-restricted 双变体构建 + 自动签名 + SHA256SUMS + Release）。CI 构建时注入 `AURORA_BUILD_VERSION`（tag 全量版本）供在线更新比较。更新正文写进 `RELEASE_NOTES.md`，会同时作为 Release 正文与启动器内置「更新内容」页。

## 文档索引

- [RELEASE_NOTES.md](RELEASE_NOTES.md) — 全部版本更新记录（启动器内置同款）。
- [docs/wiki/](docs/wiki/) — 源码 Wiki（94 页实现文档，在线版 https://aurora.qlm.org.cn/wiki/ ；由 `.qoder/repowiki` 经 `scripts/export-wiki.py` 生成；GitHub Wiki 镜像 https://github.com/xcqm12/aurora-launcher/wiki ，经 `scripts/publish-github-wiki.py` 发布）。
- [docs/](docs/) — Mojang 应用审核申请材料等专题文档。
- [server/distribution-site/](server/distribution-site/) — 分发下载站源码（aurora.qlm.org.cn）。
- [server/region-gate/](server/region-gate/) — Cloudflare 锁区网关 Worker 模板（未部署；GitHub Release 无法按地区阻止下载）。
- [mod/](mod/) — AI 伙伴模组源码：`companion-forge/`（Forge 1.20.1）、`companion/`（Fabric 1.21.1）、`companion-exp/`（Fabric 1.21.4），三者均含银铃（GLM 狐娘）GeckoLib 模型与自动执行逻辑。

## 已知限制

- CurseForge 搜索与文件列表默认走自建免 Key 代理，有自定义 Key/代理时优先使用；镜像或官方接口返回与查询无关的结果时会被整体拒收（CurseForge 对中文检索支持较差，中文搜索推荐用 Modrinth 来源）；Modrinth 中文搜索由 MCIM 简介索引 + 自建 MC百科中文名库（精准匹配，不受当前实例版本过滤限制）双路支撑；中文名库覆盖模组与整合包（服务端每天自动同步 MC百科；材质包/数据包/光影包走中文名种子），多源分发（自建同步服务 / 分发站 / jsDelivr / GitHub Release），启动器自动择可用源下载并缓存 14 天。
- 1.21.1 本地 asset index 与版本 JSON 声明不一致时会按严格校验重新下载，属预期行为。
- Linux 版为早期预览：在线更新已适配（AppImage 自替换、deb/rpm 系统安装），游戏启动与加载器安装链路仍以 Windows 为主，联机（EasyTier）仅支持 Windows。
- **安卓目前进不了游戏本体，原因是量出来的不是猜的**（Redmi 9A / armeabi-v7a / 自带 Java 21，2026-12-30）：Mojang 只发 glibc 的 `natives-linux` `.so`——那只 `liblwjgl.so` 的 ELF 头是 ELF64 / x86-64，32 位真机 `dlopen` 原样报 `is 64-bit instead of 32-bit`，链接器在 ELF 类别这一步就拒了；它的 `DT_NEEDED` 是 `libc.so.6`、`libdl.so.2`、`libpthread.so.0`，这三个 soname 在 bionic 上一个都不存在。版本元数据也没有别的路：MC 26.4.1 的 natives classifier 只有 `linux / macos / windows`，android 条目为 0；`java-runtime-epsilon` 要求 Java 25；测试机驱动只有 PowerVR Rogue GE8320 / OpenGL ES 3.2，没有桌面 GL。进程内启动链 ①—⑤ 已在真机跑绿、⑥ 反射调用进了 Fabric Loader（`No game providers present on the class path!` 来自那个实例本身没装全），但**没有一条路径真正进到世界**。
- 安卓渲染档位的天花板在窗口层：MC 26.4 起版本 JSON 把 `org.lwjgl:lwjgl-glfw` 换成了 `org.lwjgl:lwjgl-sdl`，而 Termux main 里既没有 `glfw` 也没有 `sdl` 包。上游各家是自己重写了 `org.lwjgl.glfw` 的 Java 实现（GPL，我们不能搬）才顶到 26.3-snapshot-3；我们拿不到 bionic 版 SDL 时，这一档直接报「不可用 + 缺哪几项」，不提供按下去没反应的开关。
- 安卓 arm64（arm64-v8a）包已完成构建与包内校验，**尚无真机验证**（手上的测试机是 32 位）；`.so` 依赖是按真机导出表核过的，但装机与游玩行为未经确认，不要当成可用版本分发。
- 手机灭屏与后台：安卓会随时回收后台进程，进程内 JVM 一旦被判死就只能划掉重开；`screen_off_timeout` 这类系统设置由用户自己掌控，启动器不改。
- LabyMod 4 是独立启动器，只提供官方下载页跳转；LiteLoader 仅支持 ≤1.12.2。
- 真正的服务端锁区需要部署 region-gate 并只发布网关链接；`cn-restricted` 客户端检查只是提示，可被绕过。
- 樱花随机图接口返回内容不受本项目控制，功能默认关闭、可自建接口。

## 致谢

Aurora 依赖并受益于以下开源项目与公共服务（排名不分先后）：

- [BMCLAPI](https://bmclapi2.bangbang93.com/) — Minecraft 下载镜像（版本清单、client jar、assets、libraries），国内下载加速的主力源。
- [MCIM](https://mcimirror.top/) — 模组中文化索引与 Modrinth / CurseForge 镜像，中文搜索与「中文名（英文名）」翻译数据来源。
- [Modrinth](https://modrinth.com/) / [CurseForge](https://www.curseforge.com/) — 模组、整合包、资源包、光影的公开元数据与文件来源。
- [EasyTier](https://github.com/EasyTier/EasyTier) — 去中心化虚拟组网，联机功能的核心。
- [authlib-injector](https://github.com/yushijinhun/authlib-injector) 与 [LittleSkin](https://littleskin.cn/) — Yggdrasil 外置登录体系。
- [LRCLIB](https://lrclib.net/) — 开源歌词库，音乐舱歌词的主要来源。
- [MC百科](https://www.mcmod.cn/) — 模组与整合包中文名数据来源（自建中文名搜索库的事实性名称映射，数据版权归 MC百科）。
- [HMCL](https://github.com/HMCL-dev/HMCL)、[PCL2](https://github.com/Hex-Dragon/PCL2) / [PCL-CE](https://github.com/PCL-Community/PCL-CE) — 启动流程、微软设备码登录对齐与联机原理的参考对象。
- **安卓渲染与运行层路线的参考对象**（本仓库不含它们的任何源码，见下方说明）：
  - [FoldCraftLauncher](https://github.com/FCL-Team/FoldCraftLauncher)（GPL-3.0）与 [ZalithLauncher2](https://github.com/ZalithLauncher/ZalithLauncher2)（GPL-3.0）——「换渲染后端 = 换一组 `-Dorg.lwjgl.*.libname` + 一组环境变量 + 一个能被 dlopen 到的 `.so`，游戏本体一个字节都不改」这套做法的来路；`src-tauri/src/android_renderer.rs` 里那张档位表就是按这个事实重写的，档位顺序与回退思路参考了它们。
  - [Amethyst-Android](https://github.com/AngelAuraMC/Amethyst-Android)（LGPL-3.0）与 [PojavLauncher](https://github.com/PojavLauncherTeam/PojavLauncher)（LGPL-3.0）——把 Minecraft 搬进安卓的两条主路，Termux 口径的运行层目录布局、glvnd / Mesa / ANGLE 的组合方式，以及「哪一步会失败」的大量事实来自它们踩过的坑。

- [Tauri](https://tauri.app/) / [Rust](https://www.rust-lang.org/) / [React](https://react.dev/) 及整个开源工具链。

以上四家的许可证（GPL-3.0 / LGPL-3.0）与本项目 MIT **不兼容**，所以本仓库只吸收**协议事实**，不搬代码：属性名、环境变量名、`.so` 的 soname 与清单路径、以及实测结论。这些事实每条都在本工程里重新核对过——LWJGL 的属性名取自 MC 26.4.1 实际携带的 `lwjgl-3.4.3-mojang.jar`（`org.lwjgl.<module>.libname` 与仍然存在的 `org.lwjgl.librarypath` / `SharedLibraryLoader`），soname 与路径取自 Termux main 上 `mesa 26.3.3`、`libglvnd 1.7.1`、`angle-android`、`mesa-vulkan-icd-*`、`vulkan-loader-android` 各包的文件清单。它们各自重写的 `org.lwjgl.glfw` 是 GPL 实现，不能搬，也不该搬。

## 免责声明

1. Aurora Launcher 是独立的第三方 Minecraft 启动器，与 Mojang Studios / Microsoft 无关，不受其认可或支持；*Minecraft* 及相关名称是 Mojang Synergies AB 的商标。
2. 本启动器**不提供、不分发、不修改 Minecraft 游戏本体**：所有游戏文件均从 Mojang 官方源或公开镜像按官方版本清单校验下载；游玩 Minecraft 需自行持有合法访问权限（正版或符合规则的访问方式）。
3. 微软登录使用 Aurora 自有、已通过 Mojang appID 审核的 Client ID，不内置、不冒用任何第三方启动器的应用身份；客户端密钥（Secret）绝不入库。
4. 第三方服务（BMCLAPI、MCIM、Modrinth、CurseForge、LittleSkin、LRCLIB、EasyTier 公共节点等）的可用性与内容由其运营方负责；樱花随机图接口返回的图片不受本项目控制，该功能默认关闭且可换成自建接口。
5. 联机（EasyTier）为实验功能：在第三方服务器联机存在被反作弊判定或封号的风险，请遵守目标服务器的规则；AI 伙伴「小七」在单人世界由集成服务端驱动自身实体完成收集 / 拾取 / 打怪 / 合成 / 探索，不模拟玩家输入；多人服务器未安装本模组时仅退化为本地跟随幽灵，请遵守目标服务器规则并自行承担使用风险。
6. 隐私边界：账户令牌、API Key 等敏感数据仅在本机 DPAPI 加密保存，本项目不收集、不上传任何用户数据；联网行为仅限启动器声明的公开接口与用户自行配置的服务。
7. 本软件按 [MIT License](LICENSE) 提供，不附带任何明示或默示的担保；因使用本软件产生的任何后果（包括但不限于实例损坏、账户异常、联机封号）由使用者自行承担。
