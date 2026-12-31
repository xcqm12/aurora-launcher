# Aurora Launcher

Windows 优先的 Minecraft 启动器：Rust + Tauri 2 + React 19。真正的游戏启动与加载器自动安装、微软正版 / LittleSkin / 离线登录、模组资源中文搜索与安装、本地音乐舱、EasyTier 联机、游戏内 AI 伙伴。仓库保持 MIT 开源。**安卓线自 0.7.5 起单独走 `aurora-launcher-android` 分支**（桌面包仍出自 `main`），两边共用同一份 Rust 后端，只在启动链上分叉。

安卓这条线想说的是那半句站得住的话：**MIT 许可、纯自研、Rust 进程内 JVM 架构的 26.4+ 启动器**——不是「首个跑 26.4 的启动器」（26.4+ 在安卓上生态里已有 GPL/AGPL 系的实现，见[来源与许可](#来源与许可)）。真正独有的是分阶段记账的启动链、渲染档位数据表与 SoC 白名单闭环，以及 MC 升级之后的追赶速度：LWJGL 的属性名与 SDL 的符号表都是照 jar 字节码枚举出来的，不靠人手对齐上游 C 层。

- 仓库：<https://github.com/xcqm12/aurora-launcher>（Gitee 镜像 <https://gitee.com/xcqmtd/aurora-launcher>）
- 最新 Release：<https://github.com/xcqm12/aurora-launcher/releases/latest>
- 分发下载页：<https://aurora.qlm.org.cn/>（原 mcdles.us.ci）
- 在线 Wiki：<https://aurora.qlm.org.cn/wiki/>（GitHub 镜像 <https://github.com/xcqm12/aurora-launcher/wiki>）
- 历史版本更新记录：[RELEASE_NOTES.md](RELEASE_NOTES.md)
- 安卓线分支：<https://github.com/xcqm12/aurora-launcher/tree/aurora-launcher-android>（APK 与安卓 Java 运行层索引都发布在这条线上，只发 `android-*` tag）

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
- **安卓（实验）**：同一个 APK 里直接 `dlopen libjvm.so` 起**进程内 JVM**，不 exec、不依赖手机上有 Java——运行层按 Termux 口径的 `aarch64` / `arm` 索引下载官方 OpenJDK（sha512 校验后解到 `<数据目录>/android-runtime/jre<主版本>-<abi>/`），并按实例版本 JSON 要求的 Java 大版本挑选：MC 26.4.1 要 25、老版本要 21，两份可以并存（一个进程只能有一个 JVM，换版本要把启动器从最近任务里划掉重开）。实例卡片上「进程内启动」按 ①附加线程 → ②系统属性 → ③`URLClassLoader` → ④`Class.forName` → ⑤取 `main` → ⑥反射调用逐段记账，失败也保留已经走过的路，同时写进该实例日志面板与 logcat（前缀 `[aurora-boot]`）；「渲染自测」由 Rust 自己握 EGL 上下文把颜色真正上屏几帧，用来把「这台机器有没有可用的 GL」和「游戏起不起得来」分成两件事量。渲染档位（Mesa Zink / Turnip / llvmpipe / ANGLE / GL4ES）只改 `-Dorg.lwjgl.*.libname` 与环境变量、不改游戏本体，缺哪个文件就报哪个。完整来路写在 Wiki 的 [安卓启动链与进程内 JVM](<docs/wiki/实例与启动管线/安卓启动链与进程内 JVM.md>) 一页里。要真玩整合包，当前路线仍是「`.mrpack` → 手机上的 FCL / Zalith / Amethyst」。
- **清理与维护**：设置 → 「清除游戏缓存」一键删除共享目录与所有实例下的 `assets`（可重新下载的官方资源）；`libraries` 一律保留（含原版库与 Forge / OptiFine 等安装器生成的文件）。完成后显示清理目录数与释放空间，存档、模组、资源包、配置不受影响，目录重叠时自动去重，被占用的文件单独列出；启动 Forge 实例前会自检安装文件，缺失时提示重新安装加载器。
- **实例内容管理**：模组启停（保留文件名）、光影 / 资源包 / 原理图 / 存档管理、截图墙、`servers.dat` 服务器列表与配置文件编辑，改动自动备份。
- **模组自动检查更新与选择性更新**：打开实例管理或「模组」页时自动向 Modrinth / CurseForge 双源检查已安装模组的更新（10 分钟缓存，只读检查运行中也可用），页签与面板显示可更新数量；更新列表可逐项勾选（默认全选可下载项，支持全选 / 全不选 / 行内单独升级），点「更新所选」只升级勾选的模组；升级前自动备份旧文件到 `mods/backup/`，下载校验后替换并保留禁用状态。
- **模组升级回退**：每次升级在备份目录写入清单（记录旧文件与被替换/新增文件），「模组」页展示「升级备份（可回退）」面板；支持单条回退、勾选回退或「全部回退」，恢复旧版本文件并移除对应新版本文件（保留禁用状态），升级时自动补齐的前置会保留并提示；兼容此前无清单的旧备份（按 jar 内 modId / 文件名自动配对当前文件）。实例运行中会拦截回退。
- **启动崩溃自动回退并重启**：记录每个实例最近一次成功启动时间（日志出现主菜单 / 音效引擎 / 进入世界标记，或进程存活超过观察期）；若游戏在启动阶段异常退出，或日志出现 Mixin / ModLoading / 注册失败等致命错误并停在 Forge 错误界面（非用户手动停止），启动器自动结束异常进程、回退该时间之后尚未回退的模组升级备份，在控制台与通知中显示回退结果，并自动重新启动游戏一次；若重启后仍崩溃则停止自动重试并提示手动处理。
- **存档自动备份**：每次启动 Java 进程前，先修复读不出来的 `level.dat`，再为 `saves/` 下每个世界补一份 zip 快照，落在实例根的 `world-backups/<世界>/`（独立于 `saves/`，游戏与世界列表都看不见）。按「文件数 + 总大小 + 最新修改时间」算指纹，世界没变化就不重复压缩；区块文件（`.mca`）内部已是 zlib 流，直接原样存而不二次压缩。默认每个世界保留 8 份、快照总量超过 4 GB 从最旧的清理、单个世界超过阈值（默认 1024 MB）跳过自动快照，这些都在 设置 → 启动与性能 里可调，也可以随时在「存档」页手动建点。
- **崩档自动回退**：游戏退出后按硬证据判断损坏——`level.dat` 与 `level.dat_old` 都解析不出来，且修改时间晚于本次启动。能读到 `level.dat_old` 就原地回填（进度一点不丢）；读不出来才回退到本次启动之前最近一份「解压后 `level.dat` 确实能打开」的快照，被替换下来的目录改名移进 `world-backups/_corrupt/` 保留而不是删除。日志里出现读档失败标记但存档仍打得开时只在日志与通知里提醒、不自动覆盖，避免误把刚打进去的进度回滚掉；同一世界 3 小时内只自动回退一次，防止反复回滚。

## 下载安装

Windows 与 Linux 发行变体随版本发布（见 Release 或分发站 `download/`）：

| 平台 | 变体 | 适合 | 形态 |
| --- | --- | --- | --- |
| Windows | `standard` | 海外/标准环境 | 便携版 exe（免安装）/ NSIS 安装版 exe |
| Windows | `cn-restricted` | 中国大陆锁区版（资源下载受限提示） | 便携版 / 安装版 |
| Linux（x64，预览） | `standard` / `cn-restricted` | 同上 | AppImage 便携包 / deb / rpm 安装包 |
| Android 7.0+（API 24，arm64-v8a / armeabi-v7a） | `standard` | 尝鲜与验证；26.4.1 已在真机上屏到主菜单（实验） | 已签名 APK（与桌面包同一批 Release 资产） |

- Windows 产物均带自签名代码签名（`CN=SevenZeroMeowTeam`，未受公共信任，首次运行可能有 SmartScreen 提示），并附 `SHA256SUMS.txt` 供校验。
- Linux 版为早期预览：界面与在线更新已可用（AppImage 自替换、deb/rpm 经 pkexec 授权安装并自动重启），游戏启动链路仍以 Windows 为主，建议仅尝鲜。
- Android 产物命名为 `Aurora-Launcher-<版本>-<arm64|armv7|universal>-release.apk`，附在 `SHA256SUMS.txt` 里；APK 不在线更新范围内（在线更新只挑桌面资产），升级要重新下载安装。包内 `versionName` 仍是三段 semver（Tauri 的限制），分辨具体版本请以 SHA256 为准。
- 分线之后安卓只发 **`android-*` tag**，不再蹭桌面的 `v*`：`v*` 一推就触发桌面 CI，会把同一条 Release 里的 10 个桌面包重刷一遍并覆盖 `SHA256SUMS.txt`。运行层包（`aurora-android-jre-<主版本>-<abi>.zip`）仍以分发站为准，索引 `aurora-android-jre-index.json` 里 append 新条目、不重排旧条目，GitHub / Gitee 的 `aurora-launcher-android` 分支副本与 `android-*` tag 只是兜底。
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

原生层组件（自编的 `liblwjgl.so` / `libSDL3.so` / `liblwjgl_vma.so` / flite 桩 / Vulkan 垫片）由 `scripts/` 下各自的打包脚本现编，脚本名见[来源与许可](#来源与许可)表；产出放进 `src-tauri/gen/android/app/src/main/jniLibs/<abi>/`，**这个目录整体是 gitignore 的**（本仓库不提交任何二进制产物，新克隆必须先跑一遍这些脚本再 gradle）。每一颗产出后都过自检（导出符号集、`DT_NEEDED` 里不许出现 glibc soname、依赖闭合、入口符号齐备）。

之后 `zipalign` + `apksigner` 出正式包（keystore 放在仓库外，不入库）。出包前有**三道只在真机上才暴露的保险**，都过一遍再装机：`cargo check --target armv7-linux-androideabi`（Windows 的 `cargo check` 默认根本不编译 `cfg(target_os = "android")`，32 位那遍才是门）；按 NDK 头核对 EGL / GL 常量数值（填错不报错，只在真机上回 `EGL_BAD_ATTRIBUTE`，和「这台硬件不支持」长得一模一样）；把包内 `.so` 的未解析符号对着**真机的导出表**核一遍（手写 `#[link]` 引一个目标上不存在的库，后果是 `System.loadLibrary` 直接失败——启动器打不开，且没有任何 Java 层报错）。

发布：小版本不改版本文件，递增四段 tag（`v0.7.1.8` → `v0.7.1.9`，第四段到 9 后第三段顺延）；推送 `v*` tag 触发 CI（Windows + Linux 双平台、standard / cn-restricted 双变体构建 + 自动签名 + SHA256SUMS + Release）。CI 构建时注入 `AURORA_BUILD_VERSION`（tag 全量版本）供在线更新比较。更新正文写进 `RELEASE_NOTES.md`，会同时作为 Release 正文与启动器内置「更新内容」页。

## 来源与许可

界线按**产物来源**判，不按「许可证名字」判。一句话：**别人改过或重打包的东西一律不进本仓库**；上游原始源码可以为 bionic 自己重编，官方发布物可以原样按校验取用，GPL / LGPL / AGPL 系启动器只吸收事实。纯自研线（`main` / `v*` / `android-*`）**不携带任何第三方二进制**——第三方产物要么在构建期由脚本按钉死的版本与哈希重编出来，要么在运行期作为可替换的组件包按官方发布物校验下载。

| 类别 | 内容 | 来源与版本 | 许可 | 取用方式 |
| --- | --- | --- | --- | --- |
| **① 自己写的** | 启动器后端、前端、安卓启动链、原生层桩与垫片、构建脚本、配套模组、Wiki | 本仓库 | MIT | 无上游，逐条见[自研内容](#自研内容) |
| **② 上游源码重编** | `liblwjgl.so`（LWJGL core） | [LWJGL](https://github.com/lwjgl/lwjgl3) tag `3.4.3` 的 `modules/lwjgl/core/src/` | BSD-3-Clause | `scripts/lwjgl-core-pack.sh`：NDK clang 为 bionic 交叉编译，剔除 `liburing` 与 `UIO.c`，libffi 静态链入 |
| | libffi | 官方 tarball `3.8.3`（SHA-256 `ec4eced4…`） | MIT | `scripts/libffi-pack.sh`：编 8 个目标后静态接进 `liblwjgl.so`，不单独出 `.so`；`fficonfig.h` 按上游模板的 `*-linux-android*` 分支展开，头文件复用 LWJGL vendored 那份以免布局分叉 |
| | `libSDL3.so` | [SDL3](https://github.com/libsdl-org/SDL) 上游 tag `4efb4a0` | zlib | 官方 CMake 直接交叉配置，**构建脚本里没有任何补丁步骤**；arm64 2,259,712 B / armv7 1,685,328 B，两档各 1,269 个 `SDL_*@@SDL3` + 67 个 `Java_org_libsdl_app_*` |
| | `liblwjgl_vma.so` | LWJGL 3.4.3 自己 vendored 的 `vk_mem_alloc.h`（[VMA](https://github.com/GPUOpen-LibrariesAndSDKs/VulkanMemoryAllocator)） | MIT | `scripts/vma-pack.sh`：宏一个都不覆盖（`VMA_STATIC/DYNAMIC_VULKAN_FUNCTIONS = 0`），所以这颗不依赖 `libvulkan.so`；arm64 379,440 B |
| | `libflite.so` / `libflite_cmu_us_kal16.so` | **不是真 flite**，本仓库自写的桩（[CMU Flite](https://www.speech.cs.cmu.edu/flite/) 仅作背景说明） | MIT | `scripts/flite-stub-pack.sh`：只按 `javap -p` 读到的符号名对齐；flite 放音走 OSS/ALSA，bionic 上两条都不存在，朗读能力交给系统无障碍服务 |
| | `libaurora_vk_surface.so` | 本仓库自写的 Vulkan Surface 垫片（见[安卓线现状](#安卓线现状)） | MIT | `scripts/vk-surface-pack.sh`：内嵌 C 交叉编译两档，只 `dlopen` 真 loader 后转发，链接期不依赖 `libvulkan` |
| **③ 官方发布物** | `libjnidispatch.so`（JNA） | [JNA](https://github.com/java-native-access/jna) `net.java.dev:jna:5.19.1` 的 **aar**（525,093 B，SHA-256 `b57125cb…`） | Apache-2.0（双许可里取 Apache） | 运行期从 Maven Central / 镜像取 aar，只抽这一颗 `.so`（176,520 B / 126,496 B）并用 `-Djna.boot.library.path` 指过去；**不是我们编的**，也不改 Mojang 的 jar |
| | 14 颗 bionic 组件库 | [Termux](https://github.com/termux/termux-packages) main 分支：OpenAL-soft 1.25.2-3（LGPL-2.1）、FreeType 2.15.0（FTL）、shaderc 2026.5-1、SPIRV-Cross 1.4.370.0、glslang 16.7.0、SPIRV-Tools 1.4.370.0（均 Apache-2.0）、libc++ 30、libpng / zlib / bzip2 / brotli | 各自许可 | `scripts/android-natives-pack.sh` 按**文件名 + SHA-256** 逐个钉死，只做「解包 + 改名 + 校验」，不改一个字节；打成 `aurora-natives-<abi>.zip` 作为**运行时组件包**按需下载，不进仓库、不进 APK |
| | Java 运行层 | Mojang 官方 `javaRuntime` 清单（`all.json` → `manifest.json` → 逐文件 SHA-1） | Mojang 条款 | `scripts/jre-pack.py` 生成索引，启动器按清单校验下载，缓存在数据目录，可随时删 |
| **④ 整包 vendored** | `org.libsdl.app` Java 胶水 | SDL 官方 `android-project` 的**原始**版本，12 个 `.java` / 6,152 行 | zlib | 原样放在 `src-tauri/gen/android/app/src/main/java/org/libsdl/app/`，署名见同目录 `NOTICE.txt`；只在外面加自己的 `SdlMinecraftActivity`，一个上游字节都没改 |
| **⑤ 只吸收事实** | FoldCraftLauncher、ZalithLauncher2 | [FCL](https://github.com/FCL-Team/FoldCraftLauncher) / [Zalith2](https://github.com/ZalithLauncher/ZalithLauncher2) | GPL-3.0 | 档位表的做法参考（换渲染后端 = 换一组 `-Dorg.lwjgl.*.libname` + 环境变量 + 一颗能被 dlopen 的 `.so`，本体不改），**不含任何源码** |
| | Amethyst-Android、PojavLauncher | [Amethyst](https://github.com/AngelAuraMC/Amethyst-Android) / [Pojav](https://github.com/PojavLauncherTeam/PojavLauncher) | LGPL-3.0 | 运行层目录布局、glvnd / Mesa / ANGLE 的组合方式与「哪一步会失败」的事实来源，**不含任何源码** |
| | FlameLauncher-SDL3 | [FlameLauncher-SDL3](https://github.com/FlameLaunchers/FlameLauncher-SDL3) | AGPL-3.0 | 只作为「26.4+ 确实能在安卓真机上跑」的外部证据记录；**连它的补丁内容都没有读**，产物、脚本、补丁、Java 桩一件都没用（AGPL 比 GPL 更严，clean-room 优先） |
| | MojoLauncher | [MojoLauncher](https://github.com/MojoLauncher/MojoLauncher) | — | 同上，仅事实 |
| **⑥ 公共服务** | BMCLAPI / MCIM / Modrinth / CurseForge / LittleSkin / LRCLIB / MC百科 / EasyTier | 见[致谢](#致谢) | 各自服务条款 | 只调公开接口，数据版权归原站；不抓取、不镜像超出条款的内容 |

一个必须看清的坑：判断许可不能只看文件头。Amethyst 树里 `org/libsdl/app/SDLSurface.java` 头部写着 zlib，内容却 `import static org.lwjgl.glfw.CallbackBridge.windowWidth`——已经被改成耦合自己的 GPL 窗口层了。所以本仓库那份 SDL 胶水取自 SDL 上游原始 tag，而不是任何启动器的副本。同理，`gl4es` 是 GPL，档位表里那一格在自研线上永远只能显示「需要外部提供」。

唯一需要按 LGPL 额外口径处理的是 OpenAL-soft（`libopenal.so`）：它属于「可动态替换的库」，落地要保持独立 `.so` 可替换并随包给出上游来源与许可证声明——这也是它现在作为运行时组件包、而不是直接内置进 APK 的原因之一。

## 自研内容

下面这些**没有可抄的上游**，是本项目一行行写出来的（全部 MIT）。数字来自当前工作树的实测：

- **Rust 后端**：`src-tauri/src/` 29 个文件 / **36,527 行**，**236 个测试**（桌面 `cargo test` 231 passed / 0 failed / 5 ignored，全绿才出包），桌面与安卓两条启动管线都在覆盖内。
  - 实例与继承版本 JSON 合并、Rust 原生下载管线（并行 + 流式 SHA-1 + Range 续传）、Forge / NeoForge / Fabric / OptiFine / LiteLoader / Cleanroom 的自动安装与升降级、微软设备码与 LittleSkin OAuth 登录、DPAPI 令牌存储、模组双源搜索与中文名路由、存档快照与崩档回退、EasyTier 联机、音乐舱与歌词、AI 伙伴服务、在线更新——全部自写。
- **安卓启动链**：**6,019 行**，桌面端不存在对应物。
  | 文件 | 行数 | 自研点 |
  | --- | --- | --- |
  | `src-tauri/src/android_runtime.rs` | 1,477 | 设备能力探针（SELinux / W^X / ABI / API level / dlopen 真实行为）、JRE 组件包下载与校验、dlopen 预检的不动点迭代 |
  | `src-tauri/src/android_boot.rs` | 1,365 | `dlopen libjvm.so` + `JNI_CreateJavaVM`（含 `sys_props` 全量下发、LWJGL 属性层、Vulkan 垫片的装载与回退） |
  | `src-tauri/src/handoff.rs` | 786 | `.mrpack` 导出、`content://` 转发、`ACTION_VIEW` 交接给外部运行层 |
  | `src-tauri/src/android_renderer.rs` | 726 | 六个渲染档位的数据表与回退顺序（Mesa Zink / Turnip / llvmpipe / ANGLE / GL4ES） |
  | `src-tauri/src/android_gl.rs` | 693 | 「渲染自测」：Rust 自己握 EGL 上下文把颜色真正上屏几帧 |
  | `src-tauri/src/android_crash_witness.rs` | 814 | 原生侧崩溃目击者：`sigaltstack` + `sigaction`，解析 `/proc/self/maps` 把崩溃点还原成「哪颗 `.so` + 文件偏移」，并原样串接上一个 handler |
  | `src-tauri/src/android_sdl.rs` | 158 | `SDL_main` 的落点，游戏 boot 跑在 SDL 的 SDLThread 上 |
- **Vulkan Surface 垫片**（自写 C，`scripts/vk-surface-pack.sh` 内嵌并交叉编译两档）：9 颗导出符号，只在 LWJGL 与 `SDL_Vulkan_LoadLibrary` 的取址入口上拦 `vkGetPhysicalDeviceSurfaceCapabilities{,2}KHR`，把 surface transform 归一成 `IDENTITY` 后转发真 loader；链接期不依赖 `libvulkan.so`（运行时才 `dlopen`），arm64 产物 10,944 B。这是安卓横屏问题唯一可行的落点——不改游戏本体，也不往它的字节码里注东西（详见[安卓线现状](#安卓线现状)）。
- **前端**：`src/App.tsx` 7,765 行 + `src/api.ts` 793 行 + `src/styles.css` 3,481 行（React 19，无 UI 框架，样式与组件全自写）。
- **配套模组**：`mod/` 28 个 `.java` / **9,984 行** —— `companion-forge/`（Forge 1.20.1）、`companion/`（Fabric 1.21.1）、`companion-exp/`（Fabric 1.21.4），小七实体的行为状态机、寻路、GeckoLib 模型与启动器本地 HTTP 协议全在此列。
- **构建与运维脚本**：`scripts/` **4,090 行**（Shell / Python / Node）——五套原生层打包脚本、`jre-pack.py`、Wiki 导出与发布、MC百科中文名库同步、CurseForge 代理、Windows 签名、促销视频生成。
- **安卓工程里自己的部分**：3 个 Activity 共 134 行 Kotlin（`MainActivity` / `MinecraftActivity` / `SdlMinecraftActivity`）+ `AndroidManifest.xml`；其余 `com/aurora/launcher/generated/` 是 Tauri 移动工具链生成的胶水。
- **分发站与基础设施**：`server/` —— aurora.qlm.org.cn 的静态站与运行层索引、CurseForge 免 Key 代理、Cloudflare 锁区 Worker 模板、nginx 限流与安全头配置。
- **文档**：`docs/wiki/` **100 篇**实现文档 + 索引页（见[文档与 Wiki](#文档与-wiki)）。

## 文档与 Wiki

`docs/wiki/` 是随版本走的实现文档，共 **100 篇**（16 个分组），在线版 <https://aurora.qlm.org.cn/wiki/>，GitHub Wiki 镜像 <https://github.com/xcqm12/aurora-launcher/wiki>。

| 分组 | 篇数 | 分组 | 篇数 |
| --- | --- | --- | --- |
| 前端架构专题 | 15 | 账户认证体系 | 5 |
| 实例与启动管线 | 10 | 数据库与数据存储设计 | 5 |
| 资源发现与模组安装 | 7 | 配置系统与技术选型 | 5 |
| 服务端辅助服务 | 7 | 音乐舱 | 5 |
| 加载器自动安装 | 7 | 安全综合 | 6 |
| 架构总览 / 在线更新机制 / 后端架构专题 / 贡献指南 | 4 / 4 / 4 / 2 | AI 伙伴「小七」 | 6 |

- 想看安卓那条链：**[实例与启动管线 / 安卓启动链与进程内 JVM](<docs/wiki/实例与启动管线/安卓启动链与进程内 JVM.md>)** 是主文档——`dlopen libjvm.so` 的六阶段记账、六个渲染档位的依据与来源、SDL 窗口层（S1/S2/S3）的取舍与 389 个符号的实测口径、LWJGL 属性层四堵墙（默认分配器 / `user.dir` / OpenGL 上下文 API / libffi）的根因与修法，以及从 selftest 到 test21 每一轮真机包跑到的位置和对应的 logcat 原文。本 README「安卓线现状」的每一句都出自那页。
- 生成链：文档源在 `.qoder/repowiki/`（RepoWiki 生成 + 人工修订），`scripts/export-wiki.py` 导出成 `docs/wiki/`（注意它会先清空 `docs/wiki`），`scripts/publish-github-wiki.py` 发布到 GitHub Wiki，`server/distribution-site/wiki/` 是分发站那份产物（gitignore，不进仓库）。
- 其他：[RELEASE_NOTES.md](RELEASE_NOTES.md)（全部版本更新记录，启动器内置同款）、[docs/](docs/)（Mojang 应用审核申请材料等专题）、[server/distribution-site/](server/distribution-site/)（分发站源码）、[server/region-gate/](server/region-gate/)（Cloudflare 锁区网关 Worker 模板，未部署）。

## 安卓线现状

实验阶段。已经**在真机上量出来**的：

- **进程内 JVM 跑通**：`dlopen libjvm.so` → `JNI_CreateJavaVM` → 反射调用 `net.minecraft.client.main.Main`，不 exec、不依赖手机装 Java。
- **十颗致命原生库点齐**：core / opengl / stb / vma / openal / freetype / shaderc / spirv-cross / jnidispatch / SDL3。清单是照 MC 自己的 `NativeLibrariesBootstrap` 用 `javap -c` 数出来的——`liblwjgl_vma.so` 就是这样多出来的第十颗，任何一颗缺失都当场致命（七个 loader 里只有 `tryLoadingVulkan()` 自带 catch），所以预检放在创建 JVM 之前。
- **窗口层（S1）成立**：自编 bionic 版 `libSDL3.so` + vendor SDL 官方 Java 胶水，真机日志 `Created window using SDL video driver: android`。
- **第一帧真的上屏了**：26.4.1 在 Adreno 840（Android 17，arm64）上走完整条链路到主菜单——系统 Vulkan 可用、swapchain 建成、全景在转、触摸有响应，`SDLThread` 持续高 CPU。这一步的代价是启动器必须**自己补做 26.x 的 asset 预取**：26.x 用 LinkFS 把 `assets/objects` 挂成只读、游戏自己不下东西，所以由启动器按版本清单先下齐。
- **崩溃可见性**：这条路上一切可见性通道都被 ROM 掐着（crash buffer 空、无 dropbox、`run-as` 不可用、hs_err 默认落在 CWD `/`），所以自己在原生侧接住信号，把现场还原成 `.so` + 文件偏移。目前仍有一个 JIT 生成的代码里的 SIGSEGV 未定位，所以进程内启动强制带 `-Xint`（解释模式下那发崩溃整发消失）。

横屏这条已经**在真机上改对了**（2026-12-31 一轮，截图 + SurfaceFlinger 几何 + 205 行垫片日志三头对上）：

- **原因不在方向设置上**。MC 26.4 的 Vulkan 后端按桌面口径原样消费 `currentExtent` / `currentTransform`，而竖屏自然方向的面板在横屏下会报出「`currentExtent=2608x1200` + `currentTransform=ROTATE_90`」这一对自洽但需要应用**预旋转**的值；游戏不预旋转，合成器就按那颗 transform 把整层转 90° 再非等比拉伸铺满，菜单变成一排竖着写的字。钉死方向（清单 + `setOrientationBis` 都固定 landscape）只是第一层，保证建面时显示已经是横的。
- **第二层是本仓库自写的 Vulkan Surface 垫片**：只拦 LWJGL 与 `SDL_Vulkan_LoadLibrary` 的取址入口，把 `currentTransform` 归一成 `IDENTITY`、`supportedTransforms` 收窄到只剩 `IDENTITY`，让游戏没有「需要预旋转」这个选项；改写前后的原始值都打进 logcat（前缀 `aurora-vksurf`），所以每一轮都能直接看到驱动到底报了什么，而不是靠猜。

还没做的：armv7 那条线仍按**实验**对待，不当可用版本发布；重打包的安卓 JRE 里没有 `cacerts`（Termux 把信任库放在 `ca-certificates` 包里），HTTPS 会在握手前抛 `trustAnchors` 异常，修法与 JNA aar 同一路子；一个进程只能有一个 JVM，换 Java 大版本要把启动器从最近任务里划掉重开；手机灭屏后系统随时回收后台进程，进程内 JVM 被判死只能划掉重开。

要真玩整合包，当前推荐路线仍是「`.mrpack` → 手机上的 FCL / Zalith / Amethyst」，启动器负责导出与交接。

## 已知限制

- CurseForge 搜索与文件列表默认走自建免 Key 代理，有自定义 Key/代理时优先使用；镜像或官方接口返回与查询无关的结果时会被整体拒收（CurseForge 对中文检索支持较差，中文搜索推荐用 Modrinth 来源）；Modrinth 中文搜索由 MCIM 简介索引 + 自建 MC百科中文名库（精准匹配，不受当前实例版本过滤限制）双路支撑；中文名库覆盖模组与整合包（服务端每天自动同步 MC百科；材质包/数据包/光影包走中文名种子），多源分发（自建同步服务 / 分发站 / jsDelivr / GitHub Release），启动器自动择可用源下载并缓存 14 天。
- 1.21.1 本地 asset index 与版本 JSON 声明不一致时会按严格校验重新下载，属预期行为。
- Linux 版为早期预览：在线更新已适配（AppImage 自替换、deb/rpm 系统安装），游戏启动与加载器安装链路仍以 Windows 为主，联机（EasyTier）仅支持 Windows。
- 安卓线整体是实验状态，见上一节；arm64 与 armv7 能力不同，32 位那条线的产物尚未按同一套闸门重跑一遍。
- LabyMod 4 是独立启动器，只提供官方下载页跳转；LiteLoader 仅支持 ≤1.12.2。
- 真正的服务端锁区需要部署 region-gate 并只发布网关链接；`cn-restricted` 客户端检查只是提示，可被绕过。
- 樱花随机图接口返回内容不受本项目控制，功能默认关闭、可自建接口。

## 致谢

Aurora 依赖并受益于以下开源项目与公共服务（排名不分先后）：

- [Tauri](https://tauri.app/) / [Rust](https://www.rust-lang.org/) / [React](https://react.dev/) 及整个开源工具链。
- [BMCLAPI](https://bmclapi2.bangbang93.com/) — Minecraft 下载镜像（版本清单、client jar、assets、libraries），国内下载加速的主力源。
- [MCIM](https://mcimirror.top/) — 模组中文化索引与 Modrinth / CurseForge 镜像，中文搜索与「中文名（英文名）」翻译数据来源。
- [Modrinth](https://modrinth.com/) / [CurseForge](https://www.curseforge.com/) — 模组、整合包、资源包、光影的公开元数据与文件来源。
- [EasyTier](https://github.com/EasyTier/EasyTier) — 去中心化虚拟组网，联机功能的核心。
- [authlib-injector](https://github.com/yushijinhun/authlib-injector) 与 [LittleSkin](https://littleskin.cn/) — Yggdrasil 外置登录体系。
- [LRCLIB](https://lrclib.net/) — 开源歌词库，音乐舱歌词的主要来源。
- [MC百科](https://www.mcmod.cn/) — 模组与整合包中文名数据来源（自建中文名搜索库的事实性名称映射，数据版权归 MC百科）。
- [HMCL](https://github.com/HMCL-dev/HMCL)、[PCL2](https://github.com/Hex-Dragon/PCL2) / [PCL-CE](https://github.com/PCL-Community/PCL-CE) — 启动流程、微软设备码登录对齐与联机原理的参考对象。
- [LWJGL](https://github.com/lwjgl/lwjgl3)（BSD-3-Clause）— 属性层与绑定面的形状是照着它读的；`liblwjgl.so` 由 `scripts/lwjgl-core-pack.sh` 从 tag `3.4.3` 交叉编译，两档 Java 导出都是 1,980 个（`Java_org_lwjgl_system_JNI_*` 1,775 + `…_libffi_*` 54）。
- [libffi](https://github.com/libffi/libffi)（MIT）— 上游 LWJGL 只 vendored libffi 的**头**、没有实现，而 `org.lwjgl.system.libffi.LibFFI` 的 `<clinit>` 无条件调 native 的 `FFI_TYPE_DOUBLE()`，所以这一颗必须自己编进来（`scripts/libffi-pack.sh`，静态链进 `liblwjgl.so`）。
- [SDL3](https://github.com/libsdl-org/SDL)（zlib）与 `org.libsdl.app` 官方 Java 胶水 — MC 26.4 起窗口后端从 `lwjgl-glfw` 换成 `lwjgl-sdl`，窗口层的地基就是这一份。
- [Java Native Access (JNA)](https://github.com/java-native-access/jna)（Apache-2.0 / LGPL-2.1 双许可，取 Apache-2.0）— 安卓上用的是 JNA **自己发布**的 aar 产物，不是我们编的。
- [Termux](https://github.com/termux/termux-packages) — 14 颗 bionic 组件库的来源；「安卓 Java 运行层怎么组织目录」这一整套口径也出自它。
- [VulkanMemoryAllocator](https://github.com/GPUOpen-LibrariesAndSDKs/VulkanMemoryAllocator)（MIT，AMD）、[FreeType](https://git.savannah.gnu.org/cgit/freetype.git)（FTL）、[shaderc](https://github.com/google/shaderc) / [glslang](https://github.com/KhronosGroup/glslang) / [SPIRV-Cross](https://github.com/KhronosGroup/SPIRV-Cross)（Apache-2.0）、[SPIRV-Tools](https://github.com/KhronosGroup/SPIRV-Tools)、[OpenAL-soft](https://kcat.strangesoft.net/openal.html)（LGPL-2.1）、[zlib](https://zlib.net/) / [bzip2](https://sourceware.org/bzip2/) / [brotli](https://github.com/google/brotli) / [libpng](https://libpng.sourceforge.io/)。
- [CMU Flite](https://www.speech.cs.cmu.edu/flite/) — 仅作背景说明（安卓上我们编的是桩，产物未使用）。
- [Maven Central](https://repo1.maven.org/maven2/) 及国内镜像 [Aliyun Central](https://maven.aliyun.com/repository/central/)、[Huawei Cloud](https://repo.huaweicloud.com/repository/maven/) — 原生层组件的下载源，按可达性依次尝试。
- **安卓路线上的同行**：[FoldCraftLauncher](https://github.com/FCL-Team/FoldCraftLauncher)、[ZalithLauncher2](https://github.com/ZalithLauncher/ZalithLauncher2)、[Amethyst-Android](https://github.com/AngelAuraMC/Amethyst-Android)、[PojavLauncher](https://github.com/PojavLauncherTeam/PojavLauncher)、[MojoLauncher](https://github.com/MojoLauncher/MojoLauncher)、[FlameLauncher-SDL3](https://github.com/FlameLaunchers/FlameLauncher-SDL3) — 这几家踩过的坑是本项目最有价值的事实来源；按[来源与许可](#来源与许可)那条界线，我们只吸收事实、不搬代码。例如「JNA 有官方 aar、而 jar 里没有 android 条目」这条事实，是读 FCL 的 `JnaNatives.kt` 注释时发现的。
- [Mojang Studios](https://www.minecraft.net/) — 官方版本清单、`javaRuntime` 清单与 asset 索引让这一切有可校验的地基。

## 免责声明

1. Aurora Launcher 是独立的第三方 Minecraft 启动器，与 Mojang Studios / Microsoft 无关，不受其认可或支持；*Minecraft* 及相关名称是 Mojang Synergies AB 的商标。
2. 本启动器**不提供、不分发、不修改 Minecraft 游戏本体**：所有游戏文件均从 Mojang 官方源或公开镜像按官方版本清单校验下载；游玩 Minecraft 需自行持有合法访问权限（正版或符合规则的访问方式）。
3. 微软登录使用 Aurora 自有、已通过 Mojang appID 审核的 Client ID，不内置、不冒用任何第三方启动器的应用身份；客户端密钥（Secret）绝不入库。
4. 第三方服务（BMCLAPI、MCIM、Modrinth、CurseForge、LittleSkin、LRCLIB、EasyTier 公共节点等）的可用性与内容由其运营方负责；樱花随机图接口返回的图片不受本项目控制，该功能默认关闭且可换成自建接口。
5. 联机（EasyTier）为实验功能：在第三方服务器联机存在被反作弊判定或封号的风险，请遵守目标服务器的规则；AI 伙伴「小七」在单人世界由集成服务端驱动自身实体完成收集 / 拾取 / 打怪 / 合成 / 探索，不模拟玩家输入；多人服务器未安装本模组时仅退化为本地跟随幽灵，请遵守目标服务器规则并自行承担使用风险。
6. 隐私边界：账户令牌、API Key 等敏感数据仅在本机 DPAPI 加密保存，本项目不收集、不上传任何用户数据；联网行为仅限启动器声明的公开接口与用户自行配置的服务。
7. 本软件按 [MIT License](LICENSE) 提供，不附带任何明示或默示的担保；因使用本软件产生的任何后果（包括但不限于实例损坏、账户异常、联机封号）由使用者自行承担。

## 许可

本仓库自己写的代码与文档按 [MIT License](LICENSE) 提供（Copyright (c) 2026 Aurora Launcher contributors）。随包或随构建出现的第三方部分按其各自许可分发，来源、版本与取用方式逐条见[来源与许可](#来源与许可)；vendored 的 `org.libsdl.app` 保留上游文件头与 `NOTICE.txt` 署名。
