# Aurora Launcher · 安卓线

Android 上直接 `dlopen libjvm.so` 起**进程内 JVM** 跑 Minecraft 26.4.1 的启动器：Rust 后端 + 自编 bionic 原生层 + SDL 官方窗口层 + 自研屏上虚拟按键层。不 exec 外部进程、不要求手机装 Java、不复制任何 GPL / LGPL / AGPL 启动器的代码，本仓库自己写的部分按 MIT 开源。

这条线想说的是那半句站得住的话：**MIT 许可、纯自研、Rust 进程内 JVM 架构的 26.4+ 启动器**——不是「首个跑 26.4 的启动器」（安卓生态里已有 GPL / AGPL 系的实现，逐条见[来源与许可](#来源与许可)）。真正独有的是分阶段记账的启动链、按 `javap` 枚举出来的原生库清单、渲染档位数据表，以及这一层：**触屏 → SDL 鼠标 / 键盘事件的注入层**——MC 的事件契约是照它自己的字节码数出来的，SDL 的事件结构布局是照上游头文件逐字段对出来的，不是猜的。

- 本分支：`aurora-launcher-android`（桌面包出自 `main`，两边共用同一份 Rust 后端，只在启动链上分叉）
- 仓库：<https://github.com/xcqm12/aurora-launcher>（Gitee 镜像 <https://gitee.com/xcqmtd/aurora-launcher>）
- 分支入口：<https://github.com/xcqm12/aurora-launcher/tree/aurora-launcher-android>
- 分发下载页（APK 与安卓 Java 运行层索引）：<https://aurora.qlm.org.cn/>
- 在线 Wiki：<https://aurora.qlm.org.cn/wiki/>（GitHub 镜像 <https://github.com/xcqm12/aurora-launcher/wiki>）
- 历史版本更新记录：[RELEASE_NOTES.md](RELEASE_NOTES.md)

## 现在能做到什么

下面这些是**已经在真机上量出来**的（测试机：Adreno 840，Android 17，arm64-v8a，Minecraft 26.4.1）：

- **进程内 JVM 跑通**：`dlopen libjvm.so` → `JNI_CreateJavaVM` → 反射调用 `net.minecraft.client.main.Main`。运行层按 Termux 口径的 `aarch64` / `arm` 索引下载官方 OpenJDK（sha512 校验后解到 `<数据目录>/android-runtime/jre<主版本>-<abi>/`），并按实例版本 JSON 挑 Java 大版本：26.4.1 要 25，老版本要 21。
- **十颗致命原生库点齐**：core / opengl / stb / vma / openal / freetype / shaderc / spirv-cross / jnidispatch / SDL3。清单是照 MC 自己的 `NativeLibrariesBootstrap` 用 `javap -c` 数出来的——`liblwjgl_vma.so` 就是这样多出来的第十颗，因为七个 loader 里只有 `tryLoadingVulkan()` 自带 catch，缺任何一颗都当场致命，所以预检放在创建 JVM 之前。
- **窗口层成立**：自编 bionic 版 `libSDL3.so` + 原样 vendor 的 SDL 官方 Java 胶水，真机日志 `Created window using SDL video driver: android`。游戏 boot 跑在 SDL 的 `SDLThread` 上，`SDL_CreateWindow` / 上下文切换 / 渲染循环同线程——这是桌面端的形状。
- **第一帧真的上屏了**：整条链路跑到主菜单——系统 Vulkan 可用、swapchain 建成、全景在转、触摸有响应、`SDLThread` 持续高 CPU。代价是启动器必须自己补做 26.x 的 asset 预取：26.x 用 LinkFS 把 `assets/objects` 挂成只读、游戏自己不下东西，所以由启动器按版本清单先下齐。
- **横屏在真机上改对了**：钉死方向（清单 + `setOrientationBis` 都固定 landscape）只是第一层；第二层是本仓库自写的 Vulkan Surface 垫片，只拦 LWJGL 与 `SDL_Vulkan_LoadLibrary` 的取址入口，把 `currentTransform` 归一成 `IDENTITY`、`supportedTransforms` 收窄到只剩 `IDENTITY`，让游戏没有「需要预旋转」这个选项。改写前后的原始值都进 logcat（前缀 `aurora-vksurf`）。
- **崩溃可见性**：这条路上一切可见性通道都被 ROM 掐着（crash buffer 空、无 dropbox、`run-as` 不可用、hs_err 默认落在 CWD `/`），所以自己在原生侧接信号（`sigaltstack` + `sigaction`），解析 `/proc/self/maps` 把现场还原成「哪颗 `.so` + 文件偏移」。

**本轮新增、尚未在真机上跑过的一层**（编译与静态验证都过了，见[这一层怎么验的](#这一层怎么验的)）：屏上虚拟按键、鼠标指针、可自定义的键盘 / 鼠标映射，以及把「当前能做哪些操作」直接列在屏幕上。按本仓库的口径，没上屏验证过的东西一律写成「已实现」，不写成「已可用」。

## 屏上操作层（虚拟按键 + 鼠标指针）

MC 26.4 的 `SDLEventHandler.pollEvents()` 只分派这几类事件：`KEY_DOWN`/`KEY_UP`（768/769）、`TEXT_EDITING`/`TEXT_INPUT`（770/771）、`KEYMAP_CHANGED`（772）、`MOTION`/`BUTTON_DOWN`/`BUTTON_UP`/`WHEEL`（1024–1027）、`DROP_*`（4096/4098/4099）。**没有触屏分支**——所以「能点、能挖、能打怪、能打字、能开作弊」只能靠合成鼠标 + 键盘事件，这一层干的就是这件事。

三个通道必须同时喂，少一个就是静默失败（这三条都是照字节码与头文件核对出来的）：

| 通道 | 谁在读 | 只喂这一种的后果 |
| --- | --- | --- |
| 事件队列 `SDL_PushEvent` | `pollEvents()` 的分派表 | `InputConstants.isKeyDown` 不看队列——走路键时好时坏 |
| 状态数组 `SDL_GetKeyboardState()` | `InputConstants.isKeyDown` 每帧轮询 | 队列喂了也没用——按住类动作（疾跑、潜行、持续挖方块）不生效 |
| 全局修饰键 `SDL_SetModState()` | 鼠标事件的按钮修饰位现问这里 | 按键事件里的 `mod` 字段不算数——Shift+点击这类别名对不上 |

同理，`MouseHandler.onMove(window, x, y, dx, dy)` 在指针抓取状态下用 `dx/dy`、没抓取时用 `x - xpos`，所以视角拖动与菜单点选**必须同时给绝对坐标和相对位移**，只给一种就会「转视角正常但点不准」。文本也不能逐键发 `KEY_DOWN`：`TEXT_INPUT` 才是输入法那条路，而且 `SDL_AddEvent` 会接管并 `SDL_free` 事件里的文本指针——所以字符串用 `SDL_malloc` 分配、交出去之后绝不自己释放。

### 屏幕上看得见、改得动的东西

- **两种模式**，右上角一颗 chip 切换，状态存 SharedPreferences：
  - **操作**：左下摇杆走路，空白处拖动转视角；右手区是「破坏 / 放置 / 跳跃 / 潜行 / 疾跑 / 飞行」，顶部一排快捷栏 1–9 与滚轮 ±，底边一排界面键（背包 / 聊天 / 指令 / 暂停 / 丢弃 / 调试 / 视角）。
  - **指针**：拖动移动红色十字光标（会按实测窗口尺寸换算 View 像素 → 窗口像素），单击 = 左键，双指上下滑 = 滚轮一格。菜单里的确认、滑块、重命名全靠它。
- **27 条动作，5 个分组**（移动 / 姿态 / 交互 / 界面 / 快捷栏）。点面板里任意一行 → 从 34 个候选（3 颗鼠标键 + 31 颗常用键盘键）里换绑定；长按一行 = 恢复该条默认；「全部恢复默认键位」一键回原表。
- **「可执行操作」直接列在屏幕上**：数据源是 Rust 里的动作目录（`nativeActionCatalog()` 出一份 JSON，含中文名、一句说明、当前绑的键、按住还是点按、全部候选项），Kotlin 侧只负责渲染。所以面板上写着什么键，按下去发出去的就是什么键——不存在第二套真相。
- **聊天 / 指令 / 开作弊**：面板里点「聊天」或「指令」会弹我们自己的输入框（指令预填 `/`），下面一排预设能一键填好——创造 / 生存 / 死亡不掉落 / 白天 / 和平 / 晴天 / 清怪 / `op`（只填不发，`/op` 要玩家名，看一眼再改比盲发安全）；发送排的是三步事件——开聊天框 → `TEXT_INPUT` 发文本 → 回车提交。开作弊的官方入口（暂停 →「对局域网开放」→ 允许作弊 → 创建局域网游戏）就写在输入框下面，从「暂停」那颗键进得去。
- **飞行**：MC 里飞行是连点两下跳跃，间隔太短会被并成一次、太长就真跳了一下，所以这一颗不放在动作目录里（没有对应的键），由 Kotlin 侧按 90 ms 节奏发。
- **手感可调**：视角灵敏度、单次拖动上限（防甩飞）、摇杆死区、按钮与字体缩放、上下视角反转。
- **诊断行**：面板里有「注入层状态」，屏幕上也常驻一行——窗口 ID、窗口尺寸、光标位置、正在按住哪些槽位、改过几个键位、当前灵敏度。真机上一眼能看出「没接上 SDL」还是「接上了但窗口还没建」。
- **兜底**：退到后台、下拉通知栏、失焦都会 `nativeReleaseAll()` 松开所有按住项并清修饰键——MC 收不到 UP 就会永远卡在下行状态，这是这类注入层最容易踩的坑。

### 这一层怎么验的

装机闸门目前被系统拦着（测试机报 `INSTALL_FAILED_USER_RESTRICTED`），所以这一轮的验证放在**能在本机跑完的三重门**上，全过才提交：

```bash
cd src-tauri
cargo test --offline --lib android_input          # 15 个测试：事件布局偏移、键码规则、摇杆算式、映射往返、目录 JSON
cargo check --offline --target aarch64-linux-android --lib
cargo check --offline --target armv7-linux-androideabi --lib   # Windows 的 cargo check 默认根本不编译 cfg(target_os = "android")，32 位那遍才是门
```

把语义放在 Rust、几何与绘制放在 Kotlin，正是为了让这套映射逻辑能被 `cargo test` 覆盖到——事件结构 128 字节、各字段偏移、可打印键码规则、`SDL_BUTTON_MASK(X) = 1u << (X - 1)` 这些断言都在桌面测试里钉着。这一轮它确实抓到过一个真错：HID 使用表里字母是**按字母序**排的（A=4…Z=29），所以 Q=20、R=21、T=23，而按键盘物理位置猜出来的 16/17/19 会静默把「聊天」键发到别的键上——编译过、不报错、真机上就是不对。

## 安装与装机闸门

- 产物命名 `Aurora-Launcher-<版本>-<arm64|armv7|universal>-release.apk`，最低 Android 7.0（API 24）。安卓只发 **`android-*` tag**，不蹭桌面的 `v*`：`v*` 一推就触发桌面 CI，会把同一条 Release 里的 10 个桌面包重刷一遍并覆盖 `SHA256SUMS.txt`。
- APK 用仓库外的 keystore 签名（keystore 与口令不入库），并 `zipalign`；校验以 `SHA256SUMS.txt` 为准。包内 `versionName` 仍是三段 semver（Tauri 移动工具链的限制），分辨具体版本请看 SHA256。
- Java 运行层不在 APK 里：由启动器按分发站的 `aurora-android-jre-index.json` 下载（append 新条目、不重排旧条目），分支副本与 `android-*` tag 只是兜底。
- **装机前三道只在真机上才暴露的保险**，一道都不能省：`cargo check --target armv7-linux-androideabi`；按 NDK 头核对 EGL / GL 常量数值（填错不报错，只在真机上回 `EGL_BAD_ATTRIBUTE`，和「这台硬件不支持」长得一模一样）；把包内 `.so` 的未解析符号对着真机的导出表核一遍（手写 `#[link]` 引一个目标上不存在的库，后果是 `System.loadLibrary` 直接失败——启动器打不开，且没有任何 Java 层报错）。

## 从源码构建

需要 NDK 与 JDK。ABI flavor 由 `src-tauri/gen/android/buildSrc` 里的 rust 插件按 `-P abiList / archList / targetList` 现建：

```powershell
$env:NDK_HOME = "$env:LOCALAPPDATA\Android\Sdk\ndk\30.0.14904198"
$env:CARGO_TARGET_DIR = "C:\aurora-android\target"   # 与桌面的 target 分开，交叉产物互不干扰
$env:RUSTFLAGS = "-landroid -llog -lOpenSLES"
npm run build                                        # 必须先于 cargo：build.rs 的 generate_context! 编译期读 dist/
cargo build --release --target aarch64-linux-android # armv7 用 armv7-linux-androideabi
cd src-tauri\gen\android
./gradlew.bat -P abiList=arm64-v8a -P archList=arm64 -P targetList=aarch64 assembleArm64Release
```

原生层组件（自编的 `liblwjgl.so` / `libSDL3.so` / `liblwjgl_opengl.so` / `liblwjgl_stb.so` / `liblwjgl_vma.so` / flite 桩 / Vulkan 垫片）由 `scripts/` 下各自的打包脚本现编，脚本名见[来源与许可](#来源与许可)表；产出放进 `src-tauri/gen/android/app/src/main/jniLibs/<abi>/`，**这个目录整体是 gitignore 的**——本仓库不提交任何第三方二进制，新克隆必须先跑一遍这些脚本再 gradle。每颗产物出来后都过自检（导出符号集、`DT_NEEDED` 里不许出现 glibc soname、依赖闭合、入口符号齐备）。

## 来源与许可

界线按**产物来源**判，不按「许可证名字」判。一句话：**别人改过或重打包的东西一律不进本仓库**；上游原始源码可以为 bionic 自己重编，官方发布物可以原样按校验取用，GPL / LGPL / AGPL 系启动器只吸收事实。

| 类别 | 内容 | 来源与版本 | 许可 | 取用方式 |
| --- | --- | --- | --- | --- |
| **① 自己写的** | 安卓启动链、触屏注入层、Vulkan 垫片、崩溃目击者、渲染档位表、构建脚本、Wiki | 本仓库 | MIT | 无上游，逐条见[自研内容](#自研内容) |
| **② 上游源码重编** | `libSDL3.so` | [SDL3](https://github.com/libsdl-org/SDL) 上游 tag `4efb4a0` | zlib | SDL 官方 CMake 直接交叉配置（构建脚本在仓库外，与 keystore 同侧），**配置里没有任何补丁步骤**；arm64 2,259,712 B / armv7 1,685,328 B，两档各 1,269 个 `SDL_*@@SDL3` + 67 个 `Java_org_libsdl_app_*` |
| | `liblwjgl.so`（LWJGL core）与 opengl / stb 绑定 | [LWJGL](https://github.com/lwjgl/lwjgl3) tag `3.4.3` 的 `modules/lwjgl/*/src/` | BSD-3-Clause | `scripts/lwjgl-core-pack.sh`：NDK clang 为 bionic 交叉编译，剔除 `liburing` 与 `UIO.c`；两档 Java 导出都是 1,980 个 |
| | libffi | 官方 tarball `3.8.3`（SHA-256 `ec4eced4…`） | MIT | `scripts/libffi-pack.sh`：编 8 个目标后静态链进 `liblwjgl.so`，不单独出 `.so`——上游 LWJGL 只 vendored libffi 的**头**，而 `org.lwjgl.system.libffi.LibFFI` 的 `<clinit>` 无条件调 native 的 `FFI_TYPE_DOUBLE()` |
| | `liblwjgl_vma.so` | LWJGL 3.4.3 自己 vendored 的 `vk_mem_alloc.h`（[VMA](https://github.com/GPUOpen-LibrariesAndSDKs/VulkanMemoryAllocator)） | MIT | `scripts/vma-pack.sh`：宏一个都不覆盖（`VMA_STATIC/DYNAMIC_VULKAN_FUNCTIONS = 0`），所以这颗不依赖 `libvulkan.so`；arm64 379,440 B |
| | `libflite.so` / `libflite_cmu_us_kal16.so` | **不是真 flite**，本仓库自写的桩（[CMU Flite](https://www.speech.cs.cmu.edu/flite/) 仅作背景说明） | MIT | `scripts/flite-stub-pack.sh`：只按 `javap -p` 读到的符号名对齐；flite 放音走 OSS/ALSA，bionic 上两条都不存在 |
| | `libaurora_vk_surface.so` | 本仓库自写的 Vulkan Surface 垫片 | MIT | `scripts/vk-surface-pack.sh`：内嵌 C 交叉编译两档，只 `dlopen` 真 loader 后转发，链接期不依赖 `libvulkan` |
| **③ 官方发布物** | `libjnidispatch.so`（JNA） | [JNA](https://github.com/java-native-access/jna) `net.java.dev:jna:5.19.1` 的 **aar**（SHA-256 `b57125cb…`） | Apache-2.0（双许可里取 Apache） | 运行期从 Maven Central / 镜像取 aar，只抽这一颗 `.so` 并用 `-Djna.boot.library.path` 指过去；**不是我们编的**，也不改 Mojang 的 jar |
| | 14 颗 bionic 组件库 | [Termux](https://github.com/termux/termux-packages) main 分支：OpenAL-soft 1.25.2-3（LGPL-2.1）、FreeType 2.15.0（FTL）、shaderc 2026.5-1、SPIRV-Cross 1.4.370.0、glslang 16.7.0、SPIRV-Tools 1.4.370.0（均 Apache-2.0）、libc++ 30、libpng / zlib / bzip2 / brotli | 各自许可 | `scripts/android-natives-pack.sh` 按**文件名 + SHA-256** 逐个钉死，只做「解包 + 改名 + 校验」，不改一个字节；打成 `aurora-natives-<abi>.zip` 作为**运行时组件包**按需下载，不进仓库、不进 APK |
| | Java 运行层 | Mojang 官方 `javaRuntime` 清单（`all.json` → `manifest.json` → 逐文件 SHA-1） | Mojang 条款 | `scripts/jre-pack.py` 生成索引，启动器按清单校验下载，缓存在数据目录，可随时删 |
| **④ 整包 vendored** | `org.libsdl.app` Java 胶水 | SDL 官方 `android-project` 的**原始**版本，12 个 `.java` / 6,152 行 | zlib | 原样放在 `src-tauri/gen/android/app/src/main/java/org/libsdl/app/`，署名见同目录 `NOTICE.txt`；只在外面加自己的 `SdlMinecraftActivity`，**一个上游字节都没改** |
| **⑤ 只吸收事实** | FoldCraftLauncher、ZalithLauncher2 | [FCL](https://github.com/FCL-Team/FoldCraftLauncher) / [Zalith2](https://github.com/ZalithLauncher/ZalithLauncher2) | GPL-3.0 | 渲染档位表的做法参考（换后端 = 换一组 `-Dorg.lwjgl.*.libname` + 环境变量 + 一颗能被 dlopen 的 `.so`，本体不改），**不含任何源码** |
| | Amethyst-Android、PojavLauncher | [Amethyst](https://github.com/AngelAuraMC/Amethyst-Android) / [Pojav](https://github.com/PojavLauncherTeam/PojavLauncher) | LGPL-3.0 | 运行层目录布局、glvnd / Mesa / ANGLE 的组合方式与「哪一步会失败」的事实来源，**不含任何源码**；核实过的上游许可见[致谢](#致谢) |
| | FlameLauncher-SDL3 | [FlameLauncher-SDL3](https://github.com/FlameLaunchers/FlameLauncher-SDL3) | AGPL-3.0 | 只作为「26.4+ 确实能在安卓真机上跑」的外部证据记录；**连它的补丁内容都没有读**，产物、脚本、补丁、Java 桩一件都没用（AGPL 比 GPL 更严，clean-room 优先） |

两个必须看清的坑：

1. **判断许可不能只看文件头。** Amethyst 树里 `org/libsdl/app/SDLSurface.java` 头部写着 zlib，内容却 `import static org.lwjgl.glfw.CallbackBridge.windowWidth`——已经被改成耦合自己的 GPL 窗口层了。所以本仓库那份 SDL 胶水取自 SDL 上游原始 tag，而不是任何启动器的副本。同理 `gl4es` 是 GPL，档位表里那一格在自研线上永远只能显示「需要外部提供」。
2. **注入层用到的两份外部资料，都只读不搬。** `android_input.rs` 里的事件结构布局照抄自 SDL3 公开头文件（zlib，来源与 tag 见上表），字段偏移与 `static assert` 一起进测试；MC 的分派表来自对 `SDLEventHandler.pollEvents()` 的 `javap -c` 只读分析。两者都不构成对 Mojang 二进制或任何启动器源码的衍生分发——本仓库不分发游戏本体，也不改它的字节码。

唯一需要按 LGPL 额外口径处理的是 OpenAL-soft（`libopenal.so`）：它属于「可动态替换的库」，落地要保持独立 `.so` 可替换并随包给出上游来源与许可证声明——这也是它作为运行时组件包、而不是直接内置进 APK 的原因之一。

## 自研内容

下面这些**没有可抄的上游**，是本项目一行行写出来的（全部 MIT）：

- **触屏 → SDL 注入层** `src-tauri/src/android_input.rs` **1,589 行 / 15 个单元测试**：`SDL_Event` 的 128 字节联合体与七类事件的字段偏移、三条状态通道的同时喂入、绝对 + 相对双写、27 条动作目录与分组、34 个候选绑定、覆盖表 JSON 往返（只存与默认不同的条目）、坏条目丢弃而不是整份失效、摇杆向量到方向的死区折算、按住集合差分、拖动步长钳制与余数累积、`SDL_malloc` 文本所有权交接，以及 16 个 JNI 入口。
- **屏上按键层** `src-tauri/gen/android/app/src/main/java/com/aurora/launcher/AuroraInputOverlay.kt` **794 行**：单个自绘 `View` 盖在 `SDLSurface` 之上（不引第三方控件库），两种模式的按钮几何与缩放、多点触控分流（摇杆 / 转视角 / 拖光标 / 双指滚轮各认一个 pointerId）、`nativeWindowSize()` 实测值换算 View → 窗口像素、操作面板与选键对话框、聊天 / 指令输入框与常用指令预设、常驻诊断行。
- **安卓启动链**（桌面端不存在对应物）：
  | 文件 | 行数 | 自研点 |
  | --- | --- | --- |
  | `src-tauri/src/android_runtime.rs` | 1,477 | 设备能力探针（SELinux / W^X / ABI / API level / dlopen 真实行为）、JRE 组件包下载与校验、dlopen 预检的不动点迭代 |
  | `src-tauri/src/android_boot.rs` | 1,365 | `dlopen libjvm.so` + `JNI_CreateJavaVM`（含 `sys_props` 全量下发、LWJGL 属性层、Vulkan 垫片的装载与回退） |
  | `src-tauri/src/android_crash_witness.rs` | 911 | 原生侧崩溃目击者：寄存器读取按架构分（aarch64 `mcontext_t` vs armv7 `sigcontext`），把崩溃点还原成「哪颗 `.so` + 文件偏移」并原样串接上一个 handler |
  | `src-tauri/src/handoff.rs` | 786 | `.mrpack` 导出、`content://` 转发、`ACTION_VIEW` 交接给外部运行层 |
  | `src-tauri/src/android_renderer.rs` | 726 | 六个渲染档位的数据表与回退顺序（Mesa Zink / Turnip / llvmpipe / ANGLE / GL4ES） |
  | `src-tauri/src/android_gl.rs` | 693 | 「渲染自测」：Rust 自己握 EGL 上下文把颜色真正上屏几帧，用来把「这台机器有没有可用的 GL」和「游戏起不起得来」分成两件事量 |
  | `src-tauri/src/android_sdl.rs` | 158 | `SDL_main` 的落点，游戏 boot 跑在 SDL 的 SDLThread 上 |
  | `SdlMinecraftActivity.kt` | 190 | 只填 SDL 的四个钩子（库顺序、入口函数名、Surface 由父类建、方向钉死）+ 16 个 JNI 声明与注入层挂载 |
- **前端与后端**：`src-tauri/src/` 30 个文件 / **38,214 行**，桌面 `cargo test` 全绿才出包（其中包含安卓线的映射与启动链测试）。界面是 React 19 自写，无 UI 框架。
- **构建脚本**：`scripts/` 下的原生层打包与运行层索引脚本（`lwjgl-core-pack.sh` / `libffi-pack.sh` / `vma-pack.sh` / `flite-stub-pack.sh` / `vk-surface-pack.sh` / `android-natives-pack.sh` / `jre-pack.py`），每颗产出后自带符号与依赖自检。
- **文档**：`docs/wiki/` 101 篇实现文档，其中安卓那条链单独一页（见[文档与 Wiki](#文档与-wiki)）。

## 文档与 Wiki

- **[实例与启动管线 / 安卓启动链与进程内 JVM](<docs/wiki/实例与启动管线/安卓启动链与进程内 JVM.md>)** 是本分支的主文档：`dlopen libjvm.so` 的六阶段记账、六个渲染档位的依据与来源、SDL 窗口层（S1/S2/S3）的取舍与符号实测口径、LWJGL 属性层四堵墙（默认分配器 / `user.dir` / OpenGL 上下文 API / libffi）的根因与修法、横屏那条链的三头对账，以及从 selftest 到最新一轮每一版真机包跑到的位置和对应的 logcat 原文。本 README 的每一句「真机上量出来」都出自那页。
- 在线版：<https://aurora.qlm.org.cn/wiki/>，GitHub Wiki 镜像 <https://github.com/xcqm12/aurora-launcher/wiki>。
- 文档源在 `.qoder/repowiki/`（RepoWiki 生成 + 人工修订），`scripts/export-wiki.py` 导出成 `docs/wiki/`（**注意它会先清空 `docs/wiki`**），`scripts/publish-github-wiki.py` 发布到 GitHub Wiki；`server/distribution-site/wiki/` 是分发站产物（gitignore，不进仓库）。
- 其他：[RELEASE_NOTES.md](RELEASE_NOTES.md)（全部版本更新记录）、[server/distribution-site/](server/distribution-site/)（分发站源码，含安卓运行层索引）。

## 已知限制

- **整条安卓线是实验状态**。arm64 已经跑到主菜单，armv7 仍按实验对待、不当可用版本发布（32 位那条线的产物尚未按同一套闸门重跑一遍）。
- 一个进程只能有一个 JVM：换 Java 大版本（26.4.1 要 25、老版本要 21）要把启动器从最近任务里划掉重开。手机灭屏后系统随时回收后台进程，进程内 JVM 被判死同样只能划掉重开。
- 重打包的安卓 JRE 里**没有 `cacerts`**（Termux 把信任库放在 `ca-certificates` 包里），HTTPS 会在握手前抛 `trustAnchors` 异常，修法与 JNA aar 同一路子。
- 目前仍有一个 JIT 生成代码里的 SIGSEGV 未定位，所以进程内启动强制带 `-Xint`（解释模式下那发崩溃整发消失）。
- 横屏是「钉死」而不是「跟随」：手机倒过来拿时画面不会跟过去——这与 swapchain 真的能重建之前能做到的上限一致。
- 屏上操作层本轮**尚未在真机验证**（装机被 `INSTALL_FAILED_USER_RESTRICTED` 拦下），已通过的是桌面测试 + 两档交叉编译 + 整包出包链路。真机那一轮的判据写死：屏幕上有帧、按键有反应、挖得掉方块、打字进得去，才敢写「可用」。
- 要真玩整合包，当前推荐路线仍是「`.mrpack` → 手机上的 FCL / Zalith / Amethyst」，启动器负责导出与交接。

## 致谢

Aurora 依赖并受益于以下开源项目与公共服务（排名不分先后）：

- [SDL3](https://github.com/libsdl-org/SDL)（zlib）与 `org.libsdl.app` 官方 Java 胶水 — MC 26.4 起窗口后端从 `lwjgl-glfw` 换成 `lwjgl-sdl`，窗口层的地基就是这一份；触屏注入层的 ABI 事实（事件尺寸、字段偏移、键码与掩码规则、导出符号表）全部取自它的公开头文件与 tag `4efb4a0` 源码树。
- [LWJGL](https://github.com/lwjgl/lwjgl3)（BSD-3-Clause）— 属性层与绑定面的形状是照着它读的；`liblwjgl.so` 由 `scripts/lwjgl-core-pack.sh` 从 tag `3.4.3` 交叉编译。
- [libffi](https://github.com/libffi/libffi)（MIT）、[VulkanMemoryAllocator](https://github.com/GPUOpen-LibrariesAndSDKs/VulkanMemoryAllocator)（MIT，AMD）、[FreeType](https://git.savannah.gnu.org/cgit/freetype.git)（FTL）、[shaderc](https://github.com/google/shaderc) / [glslang](https://github.com/KhronosGroup/glslang) / [SPIRV-Cross](https://github.com/KhronosGroup/SPIRV-Cross) / [SPIRV-Tools](https://github.com/KhronosGroup/SPIRV-Tools)（Apache-2.0）、[OpenAL-soft](https://kcat.strangesoft.net/openal.html)（LGPL-2.1）、[zlib](https://zlib.net/) / [bzip2](https://sourceware.org/bzip2/) / [brotli](https://github.com/google/brotli) / [libpng](https://libpng.sourceforge.io/)。
- [Termux](https://github.com/termux/termux-packages) — 14 颗 bionic 组件库的来源；「安卓 Java 运行层怎么组织目录」这一整套口径也出自它。
- [Java Native Access (JNA)](https://github.com/java-native-access/jna)（Apache-2.0 / LGPL-2.1 双许可，取 Apache-2.0）— 安卓上用的是 JNA **自己发布**的 aar 产物，不是我们编的。
- [Rust](https://www.rust-lang.org/) 与 [`jni` crate](https://github.com/jni-rs/jni-rs)（MIT / Apache-2.0）、[cargo](https://doc.rust-lang.org/cargo/) 及整个开源工具链；[Tauri](https://tauri.app/) 移动工具链提供 APK 工程骨架与生成胶水。
- [Android NDK](https://developer.android.com/ndk)（BSD-style）与 [Khronos Vulkan](https://www.khronos.org/vulkan/) / [OpenGL](https://www.khronos.org/opengl/) / [EGL](https://www.khronos.org/egl/) 规范 — 常量的数值口径以 NDK 头为准，不靠记忆。
- [Mojang Studios](https://www.minecraft.net/) — 官方版本清单、`javaRuntime` 清单与 asset 索引让这一切有可校验的地基；输入契约与原生库清单是对其发布的 client jar 做**只读**字节码分析得到的，本项目不分发也不修改游戏本体。
- **安卓路线上的同行**：[FoldCraftLauncher](https://github.com/FCL-Team/FoldCraftLauncher)、[ZalithLauncher2](https://github.com/ZalithLauncher/ZalithLauncher2)、[Amethyst-Android](https://github.com/AngelAuraMC/Amethyst-Android)、[PojavLauncher](https://github.com/PojavLauncherTeam/PojavLauncher)、[MojoLauncher](https://github.com/MojoLauncher/MojoLauncher)、[FlameLauncher-SDL3](https://github.com/FlameLaunchers/FlameLauncher-SDL3) — 这几家踩过的坑是本项目最有价值的事实来源；按[来源与许可](#来源与许可)那条界线，**只吸收事实、不搬代码**（AGPL 那家连补丁内容都没读）。已核实：FCL / Zalith 为 GPL-3.0，Amethyst / Pojav 为 LGPL-3.0——这也正是「不能内嵌别人的运行层」这条结论的依据。
- 国内可达的构建镜像：[Maven Central via Aliyun](https://maven.aliyun.com/repository/central/)、[Huawei Cloud](https://repo.huaweicloud.com/repository/maven/)、[Gradle wrapper 镜像](https://mirrors.huaweicloud.com/gradle/)，按可达性依次尝试。
- 分发与验证用的自建基础设施：aurora.qlm.org.cn（静态站、运行层索引、moddb 签名链）与边缘代理，运维记录在 `server/`。

## 免责声明

1. Aurora Launcher 是独立的第三方 Minecraft 启动器，与 Mojang Studios / Microsoft 无关，不受其认可或支持；*Minecraft* 及相关名称是 Mojang Synergies AB 的商标。
2. 本启动器**不提供、不分发、不修改 Minecraft 游戏本体**：所有游戏文件均从 Mojang 官方源或公开镜像按官方版本清单校验下载；对 client jar 的分析限于运行所需的只读字节码查看。游玩 Minecraft 需自行持有合法访问权限。
3. 屏上虚拟按键用于让触屏设备完成游戏本来就支持的操作（点击、破坏、放置、攻击、跑步、游泳、输入命令、开关作弊）。作弊与指令是原版游戏自带的能力，请遵守你所游玩服务器的规则；在多人服务器上滥用指令存在封号风险，后果由使用者自行承担。
4. 第三方服务与上游项目的可用性与内容由其运营方负责；本项目不收集、不上传任何用户数据，联网行为仅限启动器声明的公开接口与用户自行配置的服务。
5. 本软件按 [MIT License](LICENSE) 提供，不附带任何明示或默示的担保；安卓线仍在实验阶段，实例数据与存档请在改动前自行备份。

## 许可

本仓库自己写的代码与文档按 [MIT License](LICENSE) 提供（Copyright (c) 2026 Aurora Launcher contributors）。随构建出现的第三方部分按其各自许可分发，来源、版本与取用方式逐条见[来源与许可](#来源与许可)；vendored 的 `org.libsdl.app` 保留上游文件头与 `NOTICE.txt` 署名，一个字节都没改。本仓库不提交任何第三方二进制产物——原生层要么在构建期由脚本按钉死的版本与哈希重编出来，要么在运行期作为可替换的组件包按官方发布物校验下载。
