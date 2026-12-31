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
- **安卓（实验）**：同一个 APK 里直接 `dlopen libjvm.so` 起**进程内 JVM**，不 exec、不依赖手机上有 Java——运行层按 Termux 口径的 `aarch64` / `arm` 索引下载官方 OpenJDK（sha512 校验后解到 `<数据目录>/android-runtime/jre<主版本>-<abi>/`），并按实例版本 JSON 要求的 Java 大版本挑选：MC 26.4.1 要 25、老版本要 21，两份可以并存（一个进程只能有一个 JVM，换版本要把启动器从最近任务里划掉重开）。实例卡片上「进程内启动」按 ①附加线程 → ②系统属性 → ③`URLClassLoader` → ④`Class.forName` → ⑤取 `main` → ⑥反射调用逐段记账，失败也保留已经走过的路，同时写进该实例日志面板与 logcat（前缀 `[aurora-boot]`）；「渲染自测」由 Rust 自己握 EGL 上下文把颜色真正上屏几帧，用来把「这台机器有没有可用的 GL」和「游戏起不起得来」分成两件事量。渲染档位（Mesa Zink / Turnip / llvmpipe / ANGLE / GL4ES）只改 `-Dorg.lwjgl.*.libname` 与环境变量、不改游戏本体，缺哪个文件就报哪个。安卓这条线的完整来路——六个档位各自的依据、`dlopen` 起 JVM 的六阶段记账、SDL 窗口层怎么 vendor、libffi 为什么要静态接进 `liblwjgl.so`、每一堵墙是在真机哪一行日志上量出来的——写在 Wiki 的 [安卓启动链与进程内 JVM](<docs/wiki/实例与启动管线/安卓启动链与进程内 JVM.md>) 一页里。要真玩整合包，当前路线仍是「`.mrpack` → 手机上的 FCL / Zalith / Amethyst」。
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
- [docs/wiki/实例与启动管线/安卓启动链与进程内 JVM.md](<docs/wiki/实例与启动管线/安卓启动链与进程内 JVM.md>) — **安卓线的主文档**：`dlopen libjvm.so` 的六阶段记账、六个渲染档位的依据与来源、SDL 窗口层（S1/S2/S3）的取舍与 389 个符号的实测口径、LWJGL 属性层四堵墙（默认分配器 / `user.dir` / OpenGL 上下文 API / libffi）的根因与修法，以及每一轮真机包（selftest → test10/test11/test12/test13/test14）跑到的位置和对应的 logcat 原文。上面「已知限制」里安卓那几条的每一句都出自这页，包括 `EGL_BAD_ATTRIBUTE` 那五条 `SDL_GL_SetAttribute` 的字节码依据。
- [docs/](docs/) — Mojang 应用审核申请材料等专题文档。
- [server/distribution-site/](server/distribution-site/) — 分发下载站源码（aurora.qlm.org.cn）。
- [server/region-gate/](server/region-gate/) — Cloudflare 锁区网关 Worker 模板（未部署；GitHub Release 无法按地区阻止下载）。
- [mod/](mod/) — AI 伙伴模组源码：`companion-forge/`（Forge 1.20.1）、`companion/`（Fabric 1.21.1）、`companion-exp/`（Fabric 1.21.4），三者均含银铃（GLM 狐娘）GeckoLib 模型与自动执行逻辑。

## 已知限制

- CurseForge 搜索与文件列表默认走自建免 Key 代理，有自定义 Key/代理时优先使用；镜像或官方接口返回与查询无关的结果时会被整体拒收（CurseForge 对中文检索支持较差，中文搜索推荐用 Modrinth 来源）；Modrinth 中文搜索由 MCIM 简介索引 + 自建 MC百科中文名库（精准匹配，不受当前实例版本过滤限制）双路支撑；中文名库覆盖模组与整合包（服务端每天自动同步 MC百科；材质包/数据包/光影包走中文名种子），多源分发（自建同步服务 / 分发站 / jsDelivr / GitHub Release），启动器自动择可用源下载并缓存 14 天。
- 1.21.1 本地 asset index 与版本 JSON 声明不一致时会按严格校验重新下载，属预期行为。
- Linux 版为早期预览：在线更新已适配（AppImage 自替换、deb/rpm 系统安装），游戏启动与加载器安装链路仍以 Windows 为主，联机（EasyTier）仅支持 Windows。
- **安卓仍未进到游戏本体，但拦路的位置是量出来的，不是猜的**（26.4.1 / arm64-v8a 真机，HyperOS，2026-12-31）：进程内启动链已经推到真实 Java——MC 的 `net.minecraft.client.main.Main` 被执行、`liblwjgl.so` 与各模块原生库都由 LWJGL 自己认到、JNA/OpenAL/SDL/spvc/freetype 七颗 loader 全过、`libffi` 静态接进 `liblwjgl.so` 之后 MC 自己的 SDL 日志回调也跑起来了（logcat 里那四行 `SDL [SYSTEM]: App name: Minecraft / App version: 26.4.1 / App ID: com.mojang.minecraft / SDL revision: …` 就是它输出的，见下条）。**最新的停步点已经推进到 MC 自己挑渲染后端那一步**（`Minecraft.<init>`）：先 `Failed to create backend Vulkan: Vulkan loader library is missing`（`VulkanBackend.loadLibrary(VulkanBackend.java:73)`），再 `Failed to create backend OpenGL: … Couldn't find matching EGL config (call to eglChooseConfig failed, reporting an error of EGL_BAD_ATTRIBUTE)`（`GlDevice.<init>:85`）；而窗口那一头是通的——`SDL_main` 被 SDL 调起、`Window{… u0 Minecraft}` 进了 WindowManager。再往前一版停在这条 LWJGL 属性层的错：`Description: Loading library OpenGL` + `IllegalStateException: There is no OpenGL context management API available.`（`org.lwjgl.opengl.GL.create(GL.java:116)`）。逐颗开 DebugLoader 后现场很干净：`libGLX.so.0`/`libGL.so.1`/`libGL.so` 与 `libEGL.so.1`、`libOSMesa.so.*` 全 `not found`——根因是 LWJGL 3.4.3 的 `Platform` 枚举没有 ANDROID，把安卓当 LINUX，默认名表全是桌面发行版写法，而安卓的公开库名是 `libEGL.so`（不带 `.1`）。同一层还修掉过一堵伪装成 stb 的墙：LWJGL 的默认分配器顺序 `mimalloc→rpmalloc→jemalloc` 会去 dlopen 一颗 bionic 上不存在的 `libjemalloc.so`，报出来却是「Loading library STB」，`org.lwjgl.system.allocator=system` 一条属性即回到 `liblwjgl.so` 自带的 `MemoryAccessJNI.malloc`。根因仍然成立：Mojang 只发 glibc 的 `natives-linux` `.so`（那颗 `liblwjgl.so` 的 `DT_NEEDED` 是 `libc.so.6`/`libdl.so.2`/`libpthread.so.0`，bionic 一个都没有），版本 JSON 的 android 条目为 0，`java-runtime-epsilon` 要求 Java 25。
- **MC 26.4 的 OpenGL 后端在纯 GLES 机器上是结构性打不开的，不是我们编错了 `.so`**：`javap -c` 看 `GlBackend.createWindow`，它在 `SDL_CreateWindow` 之前下了五条 `SDL_GL_SetAttribute`——`MAJOR=3` / `MINOR=3` / `PROFILE_MASK=CORE` / `FLAGS=FORWARD_COMPATIBLE` / `RELEASE_BEHAVIOR=FLUSH`，随后窗口标志带 `SDL_WINDOW_OPENGL`。也就是说它要的是**桌面 OpenGL 3.3 core**，SDL 于是带着 `EGL_OPENGL_BIT` 去 `eglChooseConfig`，而只发布 ES 位的驱动按规范直接回 `EGL_BAD_ATTRIBUTE`（不是「返回 0 个配置」）。测试机同样只有 OpenGL ES 3.2 而无桌面 GL，所以这条与本机硬件无关，能顶住桌面 GL 的从来是 ANGLE / Zink 这一层——这也正是渲染档位表存在的理由。第一帧因此走 MC 先试的那个 Vulkan 后端：`VulkanBackend.loadLibrary` 只卡「LWJGL 能不能 dlopen 到 loader」，而 `VK.java` 在安卓走 LINUX 分支、默认名写死 `libvulkan.so.1`，安卓的公开名没有 `.1`；于是启动链在 `/system/lib64/libvulkan.so`（真机 274,896 B，`Adreno` 的 `vulkan.adreno.so` ICD 也在）确实 `is_file()` 且 `open_lib()` 成功时补下发一条 `org.lwjgl.vulkan.libname`，自编的 `libSDL3.so` 里 `SDL_Vulkan_*` 七颗齐全。**test12 已把这条验证掉了**：真机日志给出 `[LWJGL] Loading library: /system/lib64/libvulkan.so` / `Module: org.lwjgl.vulkan`，`Failed to create backend Vulkan: Vulkan loader library is missing` 不再出现。
- **test12 真机的新停步点是最后一颗原生库 `liblwjgl_vma.so`**：把 `NativeLibrariesBootstrap.class` 整个 `javap -c` 数了一遍，MC 26.4.1 在 `Main.main:141` 的 `loadLibraries()` 里点名要 `core + JNA + SDL + OpenGL + OpenAL + STB + freetype + shaderc + spvc + vma`（后八个还先 `Collections.shuffle` 打乱，所以每次崩溃报告里的 `Loading order` 都不一样），其中只有 vma 我们没有——现场是 `Description: Loading library vma` + `UnsatisfiedLinkError: Failed to locate library: liblwjgl_vma.so`（`LibVma.<clinit>:17` ← `Vma.<clinit>:24` ← `loadVma(…:348)`），LWJGL 附带说明 `Platform available on classpath: linux/x64`（Mojang 只发 glibc x64）。`scripts/vma-pack.sh` 编 LWJGL 自己 vendored 的那份 VMA 头补上这颗，随 APK 装并进了「起 JVM 前逐个 dlopen」的十库预检。**补完之后 test13 真的把后端建起来了**（见下一条）。
- **test13 真机：十颗原生库点齐后 `loadLibraries()` 整段过了，窗口开出来，进程改死在 flite 的 JNA 搜索里**：23,849 行 logcat 里 `Description:` / `Loading libraries` 一条都没有，取而代之的是 `Using graphics backend Vulkan … Adreno Vulkan Driver`、`Using graphics device: Adreno (TM) 840`、设备扩展含 `VK_KHR_android_surface` + `VK_KHR_swapchain`，以及 `Created window using SDL video driver: android`——test11 的 `EGL_BAD_ATTRIBUTE` 与 test12 的 `Loading library vma` 都不再出现。但最后一行 Java 输出是 `com.sun.jna.NativeLibrary … Looking for library 'flite'`，随后 `Process com.aurora.launcher (pid 26990) has died` / `exited due to signal 11`；`javap -c` 读 26.4.1 钉的 `com.mojang:text2speech:1.19.12` 可核对：`GameNarrator.<init>` 无条件调 `Narrator.getNarrator()`，`os.name=Linux` 必走 `NarratorLinux`，而它构造里 `Native.register(FliteLibrary.class, NativeLibrary.getInstance("flite"))` 找不到库时转去跑 `ldconfig -p` 兜底搜索，Java 侧的 `catch(Throwable)` 拦不住 SIGSEGV（narrator 的两条日志在整份 log 里命中 0 行，说明构造根本没返回）。修法是 `scripts/flite-stub-pack.sh` 编两颗自研桩（arm64 共 11 KB）让第一次 dlopen 就命中，`register_cmu_us_kal16` 故意返回 NULL，MC 于是走它自己写好的 `InitializeException → NarratorDummy` 兜底；同时补 `jna.library.path=<natives 目录>`。**窗口开出来不等于画面出来**：test13 的截图仍是启动器界面（进程 12:25:53 就死了），一帧都没上屏，这句话还是没说出口。同一轮还拍到三处非致命缺口——assets `objects/…` 缺文件、`cacerts` 缺失导致 `Services are unavailable`、`logs/latest.log` 建不出来。
- **test14 真机：flite 桩按设计命中，narrator 从 SIGSEGV 变回一条 Java 异常，进程多走一步死在资源重载里**：装机包 `Aurora-Launcher-0.7.5.8-test14-arm64-release.apk`（19,950,513 B，`bad81e22…`）用 `pm path` + 设备侧 `sha256sum` 回读逐字节一致，闸门里新增的 flite 桩两项为绿。日志先是 SELinux 对两颗桩路径 `granted { execute }`，再是 JNA 逐颗命中（`Looking for library 'flite'` → `Found library 'flite' at …/libflite.so` → kal16 同理，test13 在这里断掉），紧接着就是这一轮的判据行 `[12:52:03] [Render thread/ERROR]: Error while loading the narrator` + `Narrator$InitializeException: flite_cmu_us_kal16 failed to register`，栈停在 `Minecraft.java:743` 而进程继续跑——崩溃点确实从原生挪回了 Java 兜底，`Created window using SDL video driver: android` 与 Adreno 840 全部复现。新的停点在下一句：`Reloading ResourceManager: vanilla, vanilla` 之后 6 条 `libsigchain: reverting to SIG_DFL handler for signal 11`，`Process … has died` / `exited due to signal 11`。这一轮同时把「看不见死在哪」这件事量清楚了：`logcat -b crash` 零行、dropbox 无条目、`run-as` 回 `package not debuggable`、`ls /data/user/0/…` 回 `Permission denied`，而 HotSpot 的 `hs_err` 默认落在进程 CWD `/`——前面几轮的 signal 11 都是这么糊过去的。test15 因此只做一件事：`-XX:ErrorFile=<game>/tmp/hs_err_pid%p.log` + 起 JVM 前把上一轮那份转进 logcat（`[aurora-boot] hs_err|`），一轮点两次启动即可拿到原生栈。**仍然零帧上屏**，截图是启动器界面，「这条路能用」这句话还是没说出口。
- **重打包的安卓 JRE 里没有 `cacerts`**：Termux 的 OpenJDK 包不带信任库（在 `ca-certificates` 包里），所以 HTTPS 在握手前就抛 `InvalidAlgorithmParameterException: the trustAnchors parameter must be non-empty`，现场是 MC 日志里的 `Services are unavailable` 与 `Failed to fetch user properties`。修法照 JNA aar 那套路子（运行时按镜像取 Termux 的 `ca-certificates`、校验 SHA-256、只抽这一颗，再下发 `javax.net.ssl.trustStore` + `trustStoreType=PKCS12`），本仓库不携带这个 blob。这一条与图形那堵墙是两件事，故意分轮改，免得归因分不开。
- **JNA 那一关的产物已就位**：真机原样报的是 `UnsatisfiedLinkError: /data/data/…/game/tmp/jna730900919177098917…so`——JNA 判安卓只看 `java.vm.name == "dalvik"`，而 Termux 那颗 HotSpot 报 `OpenJDK 64-Bit Server VM`，于是走 LINUX 分支从 jar 里抽出 glibc 版 `libjnidispatch.so`。本轮改用 JNA 官方 aar 里的 bionic 产物 + `jna.boot.library.path` 路由（见下方致谢），装机日志已给出「JNA 原生层 5.19.1/arm64-v8a 已下载 176520 B → …/natives/26.4.1/libjnidispatch.so」；**这条线之后到 `Main` 的完整确认仍待补**。
- **六颗实体原生库合并成一个组件包，并把预检提到 JVM 之前**：`loadLibraries()` 里七个 `loadXxx()` 只有 `tryLoadingVulkan()` 自带 `catch (Throwable)`，其余（SDL / OpenGL / OpenAL / STB / freetype / shaderc / spvc）任一加载失败都是当场致命；而 LWJGL 与其全部模块在 Maven Central 上都没有 android 分类器（只有 freebsd / linux{,-arm32,-arm64,-ppc64le,-riscv64} / macos{,-arm64} / windows{,-arm64,-x86}），所以这些只能自己为 bionic 备。`scripts/android-natives-pack.sh` 产出 `aurora-natives-<abi>.zip`（arm64-v8a 14 颗、未压缩 17.6 MB / zip 6.45 MB，随包 `manifest.json` 给每颗的 size 与 SHA-256），装载前先过三道闸门：任一 `.so` 的 `DT_NEEDED` 里出现 glibc soname 即失败、包内依赖闭合、六个入口符号齐备。启动侧按 manifest 逐颗校验后再落盘，**在创建 JVM 之前**把十颗致命库（core/opengl/stb/vma/openal/freetype/shaderc/spirv-cross/jnidispatch/SDL3）逐个 `dlopen`，缺哪颗当场报「包不完整：缺 libshaderc.so」，而不是让游戏里抛一个玩家看不懂的 `UnsatisfiedLinkError`；同时整批下发 `-Dorg.lwjgl.libname` 与各模块的 `org.lwjgl.<mod>.libname` 绝对路径外加 `DebugLoader`（`Library.loadSystem` 的绝对路径分支是不回退的，所以只对真实存在的文件下发）。
- **安卓窗口层分三档，S3（SDL ABI shim）从备选挪到主选**：S1 = 整包 vendor SDL 官方的 `org.libsdl.app` Java 胶水 + `MinecraftActivity extends SDLActivity`（**本轮已落地**，见下条；原方案里那颗「自建桩 `libaurora_sdlmain.so`」实际不需要——`SDLActivity.getMainSharedObject()` 取的是 `getLibraries()` 最后一颗，把 `aurora_launcher_lib` 排在 `["SDL3", "aurora_launcher_lib"]` 末尾，SDL 就会直接在我们那颗 cdylib 里 `dlsym("SDL_main")`）；S2 = 自己的 Activity 转发那 14 项契约（约 300 行，1–2 天）；S3 = 我们自己出一颗 `libSDL3.so` 形状的 shim，把 MC 真会调的 `SDL_*` 映射到已有的 Rust EGL/Surface/事件队列上。判据按 `org.lwjgl.sdl` 的绑定 jar 实测枚举（读 `$Functions` 类常量池里的 `CONSTANT_String`，即 `apiGetFunctionAddress` 的参数）：`lwjgl-sdl-3.4.3-mojang.jar` 共 48 个 `$Functions` 类、全量绑定面 1,045 个符号；MC 26.4.1 实际引用 41 个 `org.lwjgl.sdl.*` 类，其中带函数的 18 类合计 **389** 个（SDLVideo 114、SDLSurface 65、SDLStdinc 37、SDLKeyboard 24、SDLMouse 24、SDLProperties 21、SDLEvents 20、SDLLog 18，余下十类共 65）。自编的 bionic `libSDL3.so`（arm64 那颗 1,338 个动态导出，其中 1,269 个 `SDL_*`）**这 389 个全覆盖，缺 0**；对全量 1,045 也只缺 2 个，且都是双前缀的 Windows-only 产物（`SDL_SDL_RegisterApp` / `SDL_SDL_UnregisterApp`），bionic 上本就不该存在。绑定是「按 `$Functions` 类惰性取址、但同一类内全有或全无」，所以接管粒度天然是按类灰度：便宜的尾巴（SDLError/SDLPlatform/SDLMisc/SDLInit/SDLTimer/SDLHints/SDLMessageBox/SDLVulkan/SDLClipboard 约 55 个）可以先接，硬骨头（SDLVideo/SDLSurface/SDLStdinc + 输入 + properties + events 约 305 个）分批跟上。389 超过「≤150 就直接 S3」的门槛，因此落地顺序仍是 S1 先把管线跑通、S3 作为分阶段接管的主线。切法只有一个约束要守：**SDL3 在全进程只能有一份实例**（`System.loadLibrary("SDL3")` 与 LWJGL 的 dlopen 必须命中同一个 realpath，否则 JNI 登记与 Surface 在一份、MC 的调用在另一份），所以将来 shim 是「占住 jniLibs 里那颗 `libSDL3.so` 的名字」而不是往实例目录再放一颗——`org.lwjgl.sdl.libname` 这条路我们已经验证过会踩出第二份实例，test10 起不再下发。
- 安卓渲染档位的天花板在窗口层：MC 26.4 起版本 JSON 把 `org.lwjgl:lwjgl-glfw` 换成了 `org.lwjgl:lwjgl-sdl`，而 Termux main 里既没有 `glfw` 也没有 `sdl` 包。上游各家是自己重写了 `org.lwjgl.glfw` 的 Java 实现（GPL，我们不能搬）才顶到 26.3-snapshot-3；本轮改为自编 bionic 版 SDL3 顶开了「拿不到 SDL 原生库」这一半（上游 tag `4efb4a0` 直接 CMake 交叉配置就出 `.so`，构建脚本里没有任何补丁步骤），窗口与输入那一半走 SDL 官方的 `org.libsdl.app` Java 胶水（zlib，整包 vendor 12 个文件 6,152 行，`SdlMinecraftActivity extends SDLActivity`）——我们编出的两档 `libSDL3.so` 都带 67 个 `Java_org_libsdl_app_*` 导出，与那 67 个 `static native` 声明逐名对齐（`decl=67 exp=67 missing=0 extra=0`），这正是这套契约的面，窗口层与输入桥是同一件事的两头。所以档位表仍以实测为准逐个改，拿不到的档位直接报「不可用 + 缺哪几项」，不提供按下去没反应的开关。
- 关于差异化：26.4+ 在安卓上跑起来这件事，生态里已有 GPL/AGPL 系的实现（MojoLauncher 的 release 明写支持 26.4，ZalithLauncher2 在修 SDL 的 GLES 上下文兼容，`FlameLaunchers/FlameLauncher-SDL3` 干脆专门发 SDL3 + LWJGL 3.4.3 的移动端 natives）。本项目不自称「首个跑 26.4 的启动器」，只说能站得住的那半句：**首个 MIT 许可、纯自研、Rust 进程内 JVM 架构的 26.4+ 启动器**，真正独有的是分阶段诊断的启动链、渲染档位数据表与 SoC 白名单数据闭环，以及 MC 升级后的追赶速度——绑定层是照 jar 枚举出来的，不是靠人手对齐上游 C 层。
- 安卓 arm64（arm64-v8a）包已装机并在真机跑通到 `Main`（`.so` 依赖装机前按真机导出表核过）；armv7 那条线仍按**实验**对待，不当可用版本分发。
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
  - [MojoLauncher](https://github.com/MojoLauncher/MojoLauncher)、[ZalithLauncher2](https://github.com/ZalithLauncher/ZalithLauncher2) 与 [FlameLauncher-SDL3](https://github.com/FlameLaunchers/FlameLauncher-SDL3)（AGPL-3.0）——只作为「26.4+ 在安卓真机上确实能跑」的外部证据记录在这里：前者的 release 明写支持 26.4、Mesa 升到 26.3，后者是一个专门做 SDL3 + LWJGL 3.4.3 移动端 natives 的仓库。**这三家的产物我们一件都没用**：AGPL 比 GPL 更严，它的预编译 `.so`、构建脚本、补丁与 Java 桩全部不能进 MIT 项目；连它的补丁内容也没有读过，避免 clean-room 意义上的污染。能吸收的只有事实——比如那份构建清单当时反证了我们九颗库列表的完整性；后来把 MC 自己的 `NativeLibrariesBootstrap` 用 `javap -c` 数了一遍，才发现第十颗 `liblwjgl_vma.so`（清单里没有，真机 test12 报出来的），所以这张表最终以 MC 的字节码为准。我们的 SDL3 是自己从上游 tag `4efb4a0` 交叉编译的，构建脚本里没有任何补丁步骤（见下方地基那组）。

- **安卓原生层的地基来自这些上游**（本仓库不提交任何第三方二进制，全部按下面的方式来路重编或按官方发布物取用）：
  - [LWJGL](https://github.com/lwjgl/lwjgl3)（BSD-3-Clause）— `liblwjgl.so` 由 `scripts/lwjgl-core-pack.sh` 从 tag `3.4.3` 的 `modules/lwjgl/core/src/` 用 NDK clang 为 bionic 交叉编译，产出 `liblwjgl-arm64-v8a.so` 451,552 B、`liblwjgl-armeabi-v7a.so` 358,876 B；SHA-256 分别以 `fb382211…`、`af7c9520…` 开头。两档的 Java 导出都是 1,980 个，其中 `Java_org_lwjgl_system_JNI_*` 1,775 个（与 `lwjgl-3.4.3-mojang.jar` 的 native 方法逐类对齐）+ `Java_org_lwjgl_system_libffi_*` 54 个。`liburing` 与 `UIO.c` 仍然剔除（前者要额外的内核头，后者的 `process_vm_readv` 在 bionic 里不存在）；`libffi` 则相反，从 test11 起**必须**编进来，理由见下一条。
  - [libffi](https://github.com/libffi/libffi)（MIT）— 上游 LWJGL 只 vendored libffi 的**头**（`core/src/main/c/libffi/ffi.h` + 各架构 `ffitarget.h`），没有实现，而 `org.lwjgl.system.libffi.LibFFI` 的 `<clinit>` 无条件调 native 的 `FFI_TYPE_DOUBLE()`：test10 真机上 MC 正是死在这里（`NoClassDefFoundError` ← `UnsatisfiedLinkError`）。`scripts/libffi-pack.sh` 从官方 tarball `3.8.3`（SHA-256 `ec4eced4…`，与 release 页校验和一致）为 bionic 交叉编译 `prep_cif/types/raw_api/java_raw_api/closures/tramp` 加各架构的 `ffi.c` + `sysv.S` 共 8 个目标（arm64 76 KiB、arm 56 KiB），静态接进 `liblwjgl.so`，不单独出一颗 `.so`。`fficonfig.h` 由上游模板生成（android 的取值直接抄 `configure.ac` 的 `*-linux-android*` 分支：`FFI_MMAP_EXEC_WRIT 1`、`FFI_EXEC_TRAMPOLINE_TABLE 0`、不定义 `HAVE_MEMFD_CREATE`），并保留模板尾部那段 `FFI_HIDDEN` 推导，否则内部符号会整批泄进导出表。头文件只用 LWJGL vendored 的那一份：`FFICIF.c` / `FFIClosure.c` 会把 `offsetof`/`sizeof(ffi_cif)`、`sizeof(ffi_closure)` 算给 Java 侧去分配内存，两边共用同一份头字节就不存在布局分叉——我们把上游 3.8.3 的模板按 android 取值展开后与之逐行 diff，差异只有 TARGET 保护宏、`HAVE_LONG_DOUBLE 0`、macOS 的 trampoline 分支、版本号四处，布局一字不差。运行时那一头 `closures.c` 找可执行临时文件的顺序是 `LIBFFI_TMPDIR` → `TMPDIR` → /tmp →…，bionic 上 /tmp 不存在，所以启动链在 dlopen 预检前把 `LIBFFI_TMPDIR` 钉到 natives 目录（见 `android_boot.rs`）。
  - [SDL3](https://github.com/libsdl-org/SDL)（zlib-LICENSE）— MC 26.4 起窗口后端从 `lwjgl-glfw` 换成 `lwjgl-sdl`，所以窗口层的依赖对象是 SDL3 而不是 glfw。同样自上游源码交叉编译：`libSDL3-arm64-v8a.so` 2,259,712 B、`libSDL3-armeabi-v7a.so` 1,685,328 B，两档都是 1,269 个 `SDL_*@@SDL3` 导出、soname 统一为 `libSDL3.so`；两档**都带满 67 个 `Java_org_libsdl_app_*`**（arm64 合计 1,338 个动态导出），也就是 `org.libsdl.app` 那套 JNI 契约在 64 位与 32 位上是同一张脸。32 位这颗早期只有 1,271 个导出、67 个胶水一个都没有——不是少编了东西，是 `SDL_dynapi.sym` 末尾的 `local: *;` 把它们收进了私有作用域，在标记行前补一行 `Java_org_libsdl_app_*;` 重链即可（补完 armv7 从 1,680,176 B 变 1,685,328 B）；SHA-256 以 `ac4b3f2c…`、`0ec4143c…` 开头。
  - [Java Native Access (JNA)](https://github.com/java-native-access/jna)（Apache-2.0 / LGPL-2.1 双许可，取 Apache-2.0）— **这一颗不是我们编的，是 JNA 自己发布的安卓产物**：Maven Central 上 `net.java.dev/jna/jna/5.19.1/jna-5.19.1.aar`（525,093 B，SHA-256 `b57125cb7d16253f0d65a80f7d3a4c3664effa711b8bdbb7f87fb572ce1624ed`）内 `jni/arm64-v8a/libjnidispatch.so` 176,520 B、`jni/armeabi-v7a/libjnidispatch.so` 126,496 B。核对过三件事：`DT_NEEDED` 只有 `libc.so / libdl.so / libm.so`（二进制里 `libc.so.6` 出现 0 次）、`Java_com_sun_jna_Native_*` 导出 69 个、内嵌 API 版本串 `7.0.4` 与 MC 携带的 `jna-5.19.1-mojang.jar` 的 `VERSION_ID` 一致。启动时按 ABI 从镜像取该 aar 并只抽取这一颗 `.so`（不落库、不改 Mojang 的 jar，上游校验链保持有效），再用 `-Djna.boot.library.path` 指给 JNA。
  - **组件包里另外八颗来自 [Termux](https://github.com/termux/termux-packages) main 分支的 bionic 产物**（`scripts/android-natives-pack.sh` 按文件名 + SHA-256 逐个钉死，只做「解包 + 改名 + 校验」，不改一个字节）：[OpenAL-soft](https://kcat.strangesoft.net/openal.html) 1.25.2-3（LGPL-2.1，`libopenal.so` 1,652,224 B；这个版本起有 AAudio 后端）、[FreeType](https://git.savannah.gnu.org/cgit/freetype.git) 2.15.0（FTL，`libfreetype.so` 655,456 B）、[shaderc](https://github.com/google/shaderc) 2026.5-1（Apache-2.0，`libshaderc_shared.so` → `libshaderc.so` 124,944 B）、[SPIRV-Cross](https://github.com/KhronosGroup/SPIRV-Cross) 1.4.370.0（Apache-2.0，`libspirv-cross-c-shared.so` → `libspirv-cross.so` 3,323,392 B），再加 [glslang](https://github.com/KhronosGroup/glslang) 16.7.0 / SPIRV-Tools 1.4.370.0 的 `libglslang.so`、`libSPIRV-Tools-shared.so`、`libSPIRV.so`、`libglslang-default-resource-limits.so`，以及 `libc++_shared.so`（libc++ 30）、`libpng16.so`、`libz.so.1`、`libbz2.so.1.0`、`libbrotlidec.so`、`libbrotlicommon.so` 这几颗传递依赖。改名与 Mojang 的槽位对齐：Mojang 坐标是 `org.lwjgl:lwjgl-freetype:3.4.3-mojang-2.15.0` 与 `org.lwjgl:lwjgl-shaderc:3.4.3-mojang-2026.5-rc1`，而 Termux 侧正好是 freetype 2.15.0 与 shaderc 2026.5，版本铁律是自然满足的。要注意一颗之差：Mojang 那颗 glibc `libshaderc.so`（9,047,672 B，`DT_NEEDED` 只有 libstdc++/libm/libgcc_s/libc）把 glslang 与 SPIRV-Tools 静态链进了同一颗，所以 `ShadercLibrary` 里后四个 `load` 拿 `Shaderc::getLibrary()` 兜底就够了；Termux 的 shaderc 是拆分产物、`libshaderc.so` 只导出 `shaderc_*`，因此必须额外下发 `org.lwjgl.shaderc.spirv_tools.libname`，否则 `SPV` 那 55 个符号会去 `libshaderc.so` 里找。
  - [VulkanMemoryAllocator (VMA)](https://github.com/GPUOpen-LibrariesAndSDKs/VulkanMemoryAllocator)（MIT，AMD）— MC 26.4.1 的 `NativeLibrariesBootstrap.loadLibraries()` 在 `Main.main:141` 就点名要 `liblwjgl_vma.so`（真机崩溃报告 `Description: Loading library vma`），而 LWJGL 在 Maven Central 上没有 android 分类器、Mojang 那颗又是 glibc x64。`scripts/vma-pack.sh` 编的是 LWJGL 3.4.3 自己 vendored 的那份 `vk_mem_alloc.h`（头与 `vma_license.txt` 都在 `modules/lwjgl/vma/` 里，版本天然与绑定对齐），两个生成 TU 的宏一个都不覆盖：`VMA_STATIC_VULKAN_FUNCTIONS 0` + `VMA_DYNAMIC_VULKAN_FUNCTIONS 0` 意味着 Vulkan 入口点由 MC 传进来，所以这颗不依赖 `libvulkan.so`。产出 arm64-v8a 379,440 B / armeabi-v7a 292,952 B，`DT_NEEDED` 只有 libdl/liblog/libm/libc，导出 72 个 `Java_org_lwjgl_util_vma_*` + `…_LibVma_setupMalloc`（`nvmaGetMemoryWin32Handle{,2}` 被上游 `#ifdef LWJGL_WINDOWS` 圈掉，Linux 版同样没有）。
  - [CMU Flite](https://www.speech.cs.cmu.edu/flite/)（仅作背景，**产物未使用**）— 安卓上我们**不编真 flite**：flite 的放音走 OSS/ALSA，bionic 上两条都不存在，编一份只是把崩溃点从 dlopen 挪到放音。`scripts/flite-stub-pack.sh` 编的是本仓库自己写的两颗桩（MIT），只按 `javap -p` 读到的符号名对齐，朗读能力交给系统无障碍服务。
  - [Maven Central](https://repo1.maven.org/maven2/) 及其国内镜像 [Aliyun Central](https://maven.aliyun.com/repository/central/)、[Huawei Cloud](https://repo.huaweicloud.com/repository/maven/) — 安卓原生层组件（JNA aar 等）的下载源，按可达性依次尝试。
  - 「JNA 有官方 aar、而 jar 里没有 android 条目」这条事实是读 [FoldCraftLauncher](https://github.com/FCL-Team/FoldCraftLauncher) 的 `JnaNatives.kt` 注释时发现的；照旧只吸收事实与镜像顺序，不搬它的 GPL 代码。

- [Tauri](https://tauri.app/) / [Rust](https://www.rust-lang.org/) / [React](https://react.dev/) 及整个开源工具链。

上面「安卓渲染与运行层路线的参考对象」那四家启动器项目（FCL / Zalith / Amethyst / Pojav）的许可证（GPL-3.0 / LGPL-3.0）与本项目 MIT **不兼容**，所以本仓库只吸收**协议事实**，不搬代码：属性名、环境变量名、`.so` 的 soname 与清单路径、以及实测结论。这些事实每条都在本工程里重新核对过——LWJGL 的属性名取自 MC 26.4.1 实际携带的 `lwjgl-3.4.3-mojang.jar`（`org.lwjgl.<module>.libname` 与仍然存在的 `org.lwjgl.librarypath` / `SharedLibraryLoader`），soname 与路径取自 Termux main 上 `mesa 26.3.3`、`libglvnd 1.7.1`、`angle-android`、`mesa-vulkan-icd-*`、`vulkan-loader-android` 各包的文件清单。它们各自重写的 `org.lwjgl.glfw` 是 GPL 实现，不能搬，也不该搬。

与之相对，「安卓原生层的地基」那一组上游（LWJGL 的 BSD-3-Clause、SDL3 的 zlib、JNA 取双许可里的 Apache-2.0，以及路线上的 FreeType FTL、shaderc / glslang / SPIRV-Cross 的 Apache-2.0）与 MIT **兼容**，所以可以名正言顺地从上游源码为 bionic 重编、或直接采用官方发布物（JNA 的 aar 就是官方产物，不是我们编的）。唯一的例外是 OpenAL-soft（LGPL-2.1）：它属于「可动态替换的库」那一类，若落地要按 LGPL 的口径处理——保持独立 `.so` 可替换、随包给出上游来源与许可证声明，这也是它现在排在待办而不是直接内置的原因之一。纯自研线（本仓库 `main` / `v*` / `android-*`）不携带任何第三方二进制；第三方产物只在运行时按官方发布物校验取用，或走可替换的运行层组件包。

## 免责声明

1. Aurora Launcher 是独立的第三方 Minecraft 启动器，与 Mojang Studios / Microsoft 无关，不受其认可或支持；*Minecraft* 及相关名称是 Mojang Synergies AB 的商标。
2. 本启动器**不提供、不分发、不修改 Minecraft 游戏本体**：所有游戏文件均从 Mojang 官方源或公开镜像按官方版本清单校验下载；游玩 Minecraft 需自行持有合法访问权限（正版或符合规则的访问方式）。
3. 微软登录使用 Aurora 自有、已通过 Mojang appID 审核的 Client ID，不内置、不冒用任何第三方启动器的应用身份；客户端密钥（Secret）绝不入库。
4. 第三方服务（BMCLAPI、MCIM、Modrinth、CurseForge、LittleSkin、LRCLIB、EasyTier 公共节点等）的可用性与内容由其运营方负责；樱花随机图接口返回的图片不受本项目控制，该功能默认关闭且可换成自建接口。
5. 联机（EasyTier）为实验功能：在第三方服务器联机存在被反作弊判定或封号的风险，请遵守目标服务器的规则；AI 伙伴「小七」在单人世界由集成服务端驱动自身实体完成收集 / 拾取 / 打怪 / 合成 / 探索，不模拟玩家输入；多人服务器未安装本模组时仅退化为本地跟随幽灵，请遵守目标服务器规则并自行承担使用风险。
6. 隐私边界：账户令牌、API Key 等敏感数据仅在本机 DPAPI 加密保存，本项目不收集、不上传任何用户数据；联网行为仅限启动器声明的公开接口与用户自行配置的服务。
7. 本软件按 [MIT License](LICENSE) 提供，不附带任何明示或默示的担保；因使用本软件产生的任何后果（包括但不限于实例损坏、账户异常、联机封号）由使用者自行承担。
