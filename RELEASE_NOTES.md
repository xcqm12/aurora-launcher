# Aurora Launcher android-0.7.5.7（安卓线）

- **安卓线与桌面线彻底分开**：安卓只走 `aurora-launcher-android` 分支与 `android-<版本>` tag，桌面继续 `main` + `v*`。原因是 `build-windows.yml` 只认 `push.tags: v*`——`v0.7.5.6` 那次 CI 把 10 个桌面包重刷进同一条 Release 并盖掉了手传的 `SHA256SUMS.txt`。运行层索引 `download/runtimes/android/aurora-android-jre-index.json` 只 append 不重排（`pick_entry_for` 按 abi + 需要的 Java 主版本挑，与顺序无关，但重排会让线上文件和历史对不上），下载兜底顺序：分发站 → GitHub/Gitee 分支副本 → `android-*` tag → `v*` tag → `releases/latest`。
- **把 FCL / Zalith / Amethyst 的渲染档位做法汇编成数据表**（新模块 `src-tauri/src/android_renderer.rs`，8 项单测）：六个档位 zink / turnip / llvmpipe / angle / system-gles / gl4es，每条写清要哪些 `.so`、哪些 `share/vulkan/icd.d/*.json`、下发什么 env 与 `-D` 属性。可用性只看文件在不在、缺哪个报哪个，不看机型名单；`{prefix}` 展开到根目录、`{abi}` 同时用于 `needs` 与模板（ICD 清单名带 abi，写死 aarch64 在 32 位机上会指错）。吸收的是包名 / soname / 路径 / 约定这类协议层事实——上游 FCL、Zalith 是 GPL-3.0，Amethyst、Pojav 是 LGPL-3.0，本仓库 MIT，**没有一行代码来自它们**。
- **启动链接上档位**：`android_boot` 先从 classpath 的 jar 推窗口后端（`lwjgl-glfw` → GLFW，`lwjgl-sdl` → SDL），按 abi 选档位，env 走 `setenv`（Mesa/ANGLE 是运行时 `getenv`，JVM 起来再设就晚了；`LD_LIBRARY_PATH` 改了没用，linker 早缓存过），属性走 `-Dorg.lwjgl.librarypath` / `-Dorg.lwjgl.<模块>.libname`（接受绝对路径）/ `java.library.path`——**追加不是替换**，Termux 的 `$PREFIX/lib` 与系统目录都要在里面，Mesa 的兄弟依赖才找得到。选不出档位时 `renderer_note` 原样写进启动消息，不静默。
- **运行层索引补 Java 25**：四条 `abi × java`（aarch64/arm 各 21、25），Termux openjdk `25.0.5.1` 重打包（aarch64 64,311,846 B / 154 文件，arm 59,863,382 B / 153 文件）。一个进程只能一个 JVM，换 Java 主版本要把启动器从最近任务划掉重开。
- **修了 `system_dirs` 的 32 位真 bug**（`31eae9f`）：以前 `abi != "aarch64"` 只返回 `/system/lib/egl`，少了 `/system/lib` 与 `/vendor/lib`——32 位机器的系统库就在 `/system/lib`，写 `lib64` 等于没加。顺手删掉注释里那句没核对过的「Android 15（SDK 36）起 linker 不再隐式加 `/system/lib64`」，改成说清 `System.loadLibrary` 只读 `java.library.path`、Mesa/ANGLE 的 `DT_NEEDED` 会回落系统 `libEGL`/`libGLESv2`。wiki 的两处说明同步改掉。
- **找回被误删的 wiki 源页**：`97c024b` 连带删了 `.qoder/repowiki/zh/content/实例与启动管线/存档自动备份与崩档回退.md`（RepoWiki 自动刷新会把手写页折进别的页），线上一度只剩导出物；这次把源页恢复，并把 `docs/wiki/` 副本重出对齐——之前只提交了源页与站点，仓库里的副本还是旧的。
- **门禁结果原样**：`cargo test --offline --lib` **221 passed / 0 failed / 5 ignored**（含 `android_renderer` 8 项与新增的 `vanilla_library_items` 用例），`cargo check --target aarch64-linux-android` 与 `--target armv7-linux-androideabi` 都 0 退出（Windows 上 `cargo check` 不编译 `cfg(target_os="android")`，armv7 那条才是真闸门）；`check-egl-tokens.sh` 21/21 与 NDK 头一致，`check-jni-signatures.sh` 27/27 与 `android.jar` 一致且源码在用；符号门禁 arm64/universal 的 25 个 `egl*`/`gl*`/`ANativeWindow*` 未定义符号全部在 64 位真机导出表里，同一架构在单架构包与 universal 里逐名一致。
- **门禁当场抓到的两件事**：其一，`pull-devlibs.sh` 读 `AURORA_DEVLIBS` 只做最后计数、落盘路径却写死，导致给 64 位机拉库把 32 位基线缓存覆盖成了 ELF64（两份 `libEGL.so` md5 相同）——现在按目标目录落盘、可指定期望 ELF 类别、类别不符就退出；其二，armv7 包比已真机核对过的 `0.7.5.6-armv7` 多引入 `eglGetProcAddress`、`glGetError`、`glGetIntegerv` 三个名字（来自 `768a3ae` 的 GLES3 索引枚举修复），32 位真机表已经不在了，改按 NDK 的 LP32 stub 逐个认：三个名字分别在包里真的链了的 `libEGL.so` / `libGLESv2.so`（`DT_NEEDED` 实测）里导出，14 个 API 档全有。
- **补上了原版安装入口**（这一步是真机测出来的缺口，不是猜的）：「安装包 → Minecraft」档此前只有「创建原版实例」一个按钮，页面说明原样写着「游戏本体下载与启动链路仍在开发中」，而 Fabric / Forge 那侧才有 `下载安装器` / `安装到实例`——这就是进程内启动必然停在版本 JSON 预检的直接原因。现在 `loaders::install` 认 `loader == "vanilla"`：先由 `ensure_vanilla` 落版本 JSON 与本体 jar，再按 `launch::vanilla_library_items` 下**启动计划真正会去读的那批库**（同一套 `rules_allow` + `library_artifact`，所以不会装进一堆计划根本不看的 jar）；只下 artifact、不下 natives——安卓拿得到的只有 glibc 版 `.so`，bionic 在 ELF 类别那一步就拒，下下来纯属占手机存储，缺它们由 `missing_natives` 那条说明兜着。前端 Minecraft 档换成可选版本 / 选实例 / 带进度的一键下载。
- **修了新建实例弹窗在横屏矮视口里点不到按钮**：`.modal` 的 `max-height: calc(100vh - 70px)` 把动作行顶出可视区（真机 dump 到 `创建实例` 落在 1113–1200，超出弹窗可见底边），第一次点击落到 backdrop 上直接把弹窗关了。`.modal-actions` 改成 sticky 贴底并加分隔线，`.modal` 追加 `100dvh` 覆盖——先写 `vh` 再写 `dvh`，Chromium 97 不认 `dvh` 时是整条丢弃而不是回退。
- **安卓线改按「MIT 壳 + 运行时组件包」推进，自研垫片暂停**：结构定成——启动器界面继续走 Tauri/React 的 WebView，进游戏切全屏 SurfaceView + 进程内 JVM（JNI 挂 `libjvm`），Rust 只做编排（下载 / 安装 / 认证 / 属性下发），画面绝不走 WebView。进程内是硬约束：GLFW/SDL 垫片要通过 JNI 拿本进程的 `Surface`，`Command::spawn` 出来的子进程拿不到。运行层基线取**维护中的** `AngelAuraMC/Amethyst-Android@b0c24f8b7646aeda6dba23bdbb1c71d778ef904f`（LGPL-3.0，默认分支 `v3_openjdk`，未归档，最近推送 2026-12-30）；原始 `PojavLauncherTeam/PojavLauncher` 已 `archived=true`、最后推送停在 2025-09-23，**不作基线**。Amethyst 已经把这条路走通给我们看了：`jre_lwjgl3glfw/` 是独立 Gradle 模块，打过补丁的 `lwjgl-glfw.jar` 与 `angle-release.aar` / `kopper-zink-release.aar` 都以可替换组件分发——LGPL 的边界就按「独立组件、动态取用、可替换」执行，不链进 `libaurora_launcher_lib.so`。
- **许可分层量清楚了**：FCL 的 `FCL/src/main/jni/androidnsbypass/` 带的是 **MIT（alexytomi, 2026）+ BSD-2-Clause（Billy Laws, 2021）**，linker-namespace 绕过与 ELF soname patcher 这块在自研 MIT 线上按署名吸收即可；而窗口层那批——`FCL/src/main/java/org/lwjgl/glfw/CallbackBridge.java`（22,652 B）、`FCL/libs/SDL-release.aar` / `NG-GL4ES-release.aar` / `kopper-zink-release.aar`、`FCL/src/main/jni/native_hooks/sdl_hook.c`——出自 GPL-3.0 的 FCL，只能进独立的衍生分支 `aurora-launcher-android-gpl3`（同一份代码基整仓改按 GPL-3.0 发布，钉住上游锚点 `SevenZeroMeowTeam/FoldCraftLauncher@abc34f20bee747b02a29a301f642217a74418698`，清单见该分支的 `THIRD-PARTY-NOTICES.md`）。衍生分支此刻**只有许可与清单结构，没有搬进一行上游 GPL 代码**——它是派生工作的落点，不是完成度声明。 / `e_machine=62`（x86-64），真机 `dlopen` 报 `is 64-bit instead of 32-bit`；`DT_NEEDED` 是 `libc.so.6`/`libdl.so.2`/`libpthread.so.0`，bionic 上三个都没有；MC 26.4.1 的 natives classifier 里 android 条目为 0；测试机只有 PowerVR Rogue GE8320 / OpenGL ES 3.2，没有桌面 GL 3.3；六个档位的 `sdl_ready` 全为 false（MC 26.4 用 `lwjgl-sdl` 顶掉 `lwjgl-glfw`，Termux main 两个都没有，上游 Java 重写的 `org.lwjgl.glfw` 是 GPL 不能吸收）。**arm64 包这轮第一次真正跑上了 64 位真机**：25102RKBEC / Android 17 / `abilist32` 为空，`adb install -r -t` 成功——但要点掉 HyperOS `AdbInstallActivity` 那个倒计时的「USB安装提示」才过得去，否则原样回 `INSTALL_FAILED_USER_RESTRICTED: Install canceled by user`（改动前原值 `adb_install=null` 已备份）。装完先按 `md5sum` 核对设备上的 `base.apk` 与本地出货包逐字节相同（`93e524ca678c7ba73732ca6c62637b0b`），再点「渲染自测」，报告原样：`EGL 1.5 · OpenGL ES 3.2 V@0842.44.1 (GIT@c68cddd35e, I5623c5269d, 1785403797) (Date:07/30/26) · Adreno (TM) 840 · 输出 2608x1200 · 扩展 128 个 · 已上屏 3/3 帧`——Rust 侧自持 EGL 那条路在 arm64 上也通了，不再只有 32 位 PowerVR 一份证据。

# Aurora Launcher v0.7.5.6

- **安卓图标接上自己的品牌图**——`src-tauri/gen/android` 里那套 mipmap 一直是 Android Studio 模板留下的绿色机器人，清单又只引用 `@mipmap/ic_launcher`、工程里没有 `mipmap-anydpi-v26`，API 26+ 只能拿位图硬套系统遮罩。现在五档密度按标准尺寸重画（`mdpi48 / hdpi72 / xhdpi96 / xxhdpi144 / xxxhdpi192`，前景层 `108/162/216/324/432`），自适应图标拆两层：矢量底板沿用桌面版同一组渐变端点（`#090E1A → #141E34` + 右上角辉光），前景层只画星芒与极光带并带 alpha，按 1.15 缩进 `66/108` 安全区；补 `android:roundIcon`，删掉无人引用的 `drawable-v24/ic_launcher_foreground.xml`。顺手修掉一个老 bug：`hdpi` 之前实际只有 49px。
- **`generate-icons.mjs` 的 renderer 拆成 `plate` / 透明前景两层**，默认路径的算术保持逐位一致，所以 `src-tauri/icons/` 的全部桌面产物改前改后 `sha256sum` 完全相同（`DESKTOP-ICONS-BYTE-IDENTICAL`）。
- **包内对照**（0.7.5.5 armv7 包 vs 0.7.5.6 armv7 包，逐 zip 条目比 sha256）：935 → 937 个条目，`lib/` 下所有 `.so` 逐字节相同——后端确实没动；差异集中在 `res/`、`AndroidManifest.xml`（多了 `roundIcon`）以及随之重新生成的 `classes.dex`（7,822,036 → 7,822,020 字节）和签名块。APK 内部 `versionName` 仍是 `0.7.5`、`versionCode` 仍是 `7005`（Tauri 只接受三段 semver），系统「应用信息」里分辨不出这一版，只能靠 SHA256 或图标。
- **「安卓进不了游戏」这次是量出来的，不再是我推的**（Redmi 9A / armeabi-v7a / 自带 Java 21）：Mojang 的 `liblwjgl.so`（`linux/x64/org/lwjgl/liblwjgl.so`，539,424 字节）读 ELF 头是 **ELF64 / `e_machine=62`（x86-64）**，真机 `dlopen` 原样报 `dlopen failed: "...liblwjgl.so" is 64-bit instead of 32-bit`——链接器在 ELF 类别这一步就拒了，还没轮到符号；同一只探针 `dlopen` `/system/lib/libEGL.so` 与 `libc.so` 都是 `DLOPEN-OK`，所以不是探针坏了。第二道墙：它的 `DT_NEEDED` 是 `libc.so.6`、`libdl.so.2`、`libpthread.so.0`，这三个 soname 在 bionic 上一个都不存在。版本元数据也没有别的路：MC 26.4.1 的 natives classifier 只有 `linux 11 / macos 12 / windows 11`，android 条目为 0；`java-runtime-epsilon` 要求 Java 25；测试机驱动只有 PowerVR Rogue GE8320 / OpenGL ES 3.2。结论是引擎级的原生库与 GL 转译缺口，真要玩整合包仍然走 `.mrpack` 交给 FCL / Zalith / Amethyst。
- **tag 推上去后桌面包由 CI 一并重出**：`v0.7.5.6` 的 GitHub release 有 10 个桌面包 + 3 个 APK，桌面包与 v0.7.5.5 是同一份源码的第二次构建，哈希必然不同。本地把 `SHA256SUMS.txt` 补成覆盖全部 13 个二进制（流水线自己那张只含桌面），45 镜像与 `index.html` 同步到 0.7.5.6。

# Aurora Launcher v0.7.5.5

- **安卓进程内启动机器**——实例卡片新增「进程内启动」：复用运行层自检起过的那个 JVM（一个进程只能有一个，所以 `-cp` 这条路已经用不了），在已经 `eglMakeCurrent` 的 Surface 线程上依次走 ①附加线程 → ②`System.setProperty`（`org.lwjgl.librarypath` / `java.library.path` / `org.lwjgl.util.Debug`）→ ③`URLClassLoader`（真 jar，逐个 `File.toURI().toURL()`，不拼 `file://` 字符串）→ ④`Class.forName(mainClass, false, loader)` 并用 `getClassLoader` 比对确认类确实来自我们的 jar → ⑤`getMethod("main", String[].class)` → ⑥`invoke`。每个阶段单独记账，失败也保留已经走过的路；异常顺着 cause 链剥最多 4 层（`InvocationTargetException.toString()` 只有类名，真错在 cause 上），再取最深那一环的前 5 帧。
- **启动计划先算缺口再动手**——新增 `launch::plan_android`：只读实例的版本 JSON，给出真 classpath（客户端 jar 优先、`:` 分隔）、mainClass、要求的 Java 大版本、natives 解压任务，以及「缺 67 个库」「资源索引没下载」「版本 JSON 没给任何库留 android 原生包」这类结论，不联网也不 exec（APK 里不允许）。规则判定也不再硬编码 Windows：`os.name` 与 `arch` 按宿主平台算（安卓按 `linux` + 指针宽度），桌面行为与既有用例不变。
- **真机跑进了 Minecraft 自己的代码**（Redmi 9A / armeabi-v7a / 自带 Java 21，2026-12-30）：①—⑤ 全绿，⑥ 真实调用进了 Fabric Loader —— `java.lang.reflect.InvocationTargetException ← java.lang.RuntimeException: No game providers present on the class path!`，堆栈 `Knot.createGameProvider(Knot.java:208) · Knot.init(Knot.java:128) · Knot.launch(Knot.java:66) · KnotClient.main(KnotClient.java:23)`。这条错来自那个实例本身没装完整（盘上只有 8 个 jar、还缺 67 个，原版客户端与资源索引 36 都没下），不是反射链的问题——分阶段结论会同时写进该实例的日志面板和 logcat（前缀 `[aurora-boot]`；正式版 APK 不可 debuggable，`run-as` 用不了，日志面板又要翻页）。
- **仍然进不了游戏，原因写明白**：Mojang 的 LWJGL 只发 glibc 的 `natives-linux` `.so`，bionic 加载不了；这台机器也没有桌面 GL 3.3；MC 26.4.1 还要求 Java 25 而自带运行层是 21。所以现在真要玩整合包，仍然是「.mrpack → 手机上的 FCL / Zalith / Amethyst」；本版不假装能进游戏，只把「走到哪一步、还差什么」如实写进日志，并把 ANDROID RUNTIME 的说明改成这个结论。
- **两个只在交叉编译期暴露的坑**：`JObject` 出现在返回类型里必须写显式生命周期（Windows 上的 `cargo check` 根本不编译 `cfg(target_os="android")`，只有 armv7 构建能抓到）；`URLClassLoader.newInstance` 是协变返回，描述符得写 `([Ljava/net/URL;)Ljava/net/URLClassLoader;`，写成 `ClassLoader` 就是一条 `NoSuchMethodError`，和「这台 ROM 阉了这个 API」完全同形。第三道保险 `check-jni-signatures.sh` 现在按真机的 `android.jar`（API 30）核对 27 条描述符并要求源码确实在用，出包前必过。

# Aurora Launcher v0.7.5.4

- **后端整体过 Android 交叉编译**——`src-tauri` 的 crate-type 扩到 `["staticlib","cdylib","rlib"]`，`mobile_entry_point` 归位到 `run()`，26 700 行 / 111 个命令端点里只有三处真正挡住了 `aarch64-linux-android`：`rfd` 没有安卓后端（挪到 `cfg(not(target_os = "android"))`，8 个调用点统一走新增的 `picker.rs`，安卓侧返回空）、`update.rs` 里一个让尾部不可达的 `return`（拆成两个 cfg 分支）。桌面端行为不变，`cargo test` 182 项全绿。本版附带 `Aurora-Launcher-0.7.5.4-arm64-release.apk`：arm64 正式版签名，**已完成构建与包内校验，还没有真机跑过**，手机上遇到崩溃或功能缺口请回帖，别当成可用版本分发。
- **模组兼容性转换器（实例管理 → 手机兼容）**——把「这个模组能不能在手机加载器里跑」变成一次扫描一个结论：`analyze_jar` 只吃字节，按 ELF / PE / Mach-O 头判定 jar 内 `.so`/`.dll`/`.dylib` 的真实架构（不是看文件名），命中 AWT/Swing 类引用与键盘鼠标等桌面输入 API 单独计数，再顺着 `refmap` 看 Mixin 目标落在哪些客户端类，配合 `fabric.mod.json`/`mods.toml` 里声明的 MC 版本给出 `ready / rewritable / risky` 与人类可读的原因清单。
- **一键转换就地落盘**——可改写的包剔除桌面专用原生库、去掉签名块（`META-INF/*.SF|*.RSA|*.EC`，剔除后原签名必然校验失败）并写入 `aurora/compat.json` 记录改了什么；先写 `.jar.aurora-part` 再 rename，原包备份到 `mods/.aurora-compat/<name>.jar.bak`，重复执行幂等，转换失败只记该文件的错误、不动其它模组。建议清单按实例加载器与 MC 版本推导，并会给出补性能/兼容模组（含触屏虚拟按键用的 TouchController）。
- **虚拟按键的边界说清楚**——触屏注入必须发生在渲染 Surface 所属的那一层，Aurora 的 WebView 画不出能操作游戏的悬浮按键，所以手机端路线是「Aurora 负责实例与模组转换 + 把可运行的 `.mrpack` 交给外部运行层」，游戏内按键走 TouchController 模组；这一版先把转换器和适配过的触屏布局（≤1079px 单列、40px 触控目标、实例管理全屏化）落地。

# Aurora Launcher v0.7.5.3

- **AI 伙伴「小七」改为指令块行动空间**——对话不再靠关键词猜意图。模型在回复末尾输出一个标了 `command` 的代码块（`{"name": "...", "params": {...}}`），只有这个代码块会真的执行，所以小七可以在正文里谈论「我先去砍树」而不凭空动起来。18 条指令各自带参数类型与取值范围校验（跟随 / 待命 / 过来 / 看 / 探索 / 采集 / 拾取 / 合成 / 熔炼 / 放置 / 走过去 / 箱子存入 / 取出 / 查看 / 给东西 / 丢掉 / 战斗 / 说话）；代码块解析失败或参数不合法时，把完整错误句当成 system 轮次回灌给模型重想，最多三次，三次都不成就只说话、不乱执行。
- **补上「到底做成没有」这条回路**——小七把执行结果压进队列，客户端每 3 秒回灌一批（上限 8 条，超了丢最旧的）到启动器新增的 `/result` 端点，落成对话里的「（自动播报）」系统消息；提示词同时要求播报到达之前不把成功挂在嘴边。以前它会一直以为自己「我这就去」，现在知道自己砍到几个木头、箱子里到底有没有东西。
- **每轮都带现场上下文**——对话保留 30 轮，超出时按确定性规则折叠成摘要（不是按长度硬截断，同样输入得到同样结果）；小七自身现状（当前模式 + 随身 27 格物品栏）随每次提问一起上传，玩家位置 / 血量 / 受伤 / 死亡 / 维度切换继续按事件上报，模型看到的是现场而不是猜测。
- **配套模组升级到 1.0.3（三端）**——Fabric 1.21.1 / Fabric 1.21.4 / Forge 1.20.1 都新增真正能跑起来的动作：走过去（含卡住检测与到达判定）、箱子存入 / 取出 / 查看、放置、熔炼、指定战斗目标；`handleAction` 增加 `params` 透传，Forge 侧 `ActionMessage` 追加 `paramsJson` 字段并对旧包做兼容解码。Fabric 1.21.4 的「合成」仍是有意的提示桩——1.21.4 重做了配方 API，硬搬过去编译不过，宁可诚实报错也不假装做完了。
- **修升级后同一个模组装两份**——包文件名从 1.0.2 换成 1.0.3 后覆盖写不到一起，`mods/` 里留两份同名 mod id 会让 Fabric/Forge 直接拒绝启动。现在「安装 AI 伙伴」会先移除同前缀且后缀确实是个版本号的旧 jar，其它模组、`aurora-companion-forge-…` 这种同门异名包、`.disabled` 文件一概不碰，安装完成的提示里会写明移除了哪些旧包。
- **旧包用户不会被新协议绊倒**——启动器仍按实例加载器与 MC 版本选包；还没升级的 1.0.2 模组会忽略它不认识的 action 与 `params`，新指令在旧包上不执行也不报错，重新点一次「安装 AI 伙伴」即可拿到 1.0.3。

# Aurora Launcher v0.7.5.2

- **内置 Java 运行时**——按 Mojang 官方 `javaRuntime` 清单（原版启动器同一条 `all.json` → 每平台 `manifest.json` → 逐文件 SHA-1）下载并缓存官方精简 runtime 到 `<数据目录>/runtime/<平台>/<组件>-<版本>/`，机器上没装 Java、或装的版本不匹配也能启动；1.21.1 取 `java-runtime-delta`（Java 21，401 个文件 / 86 MiB，跳过只有 javac 才需要的 `lib/ct.sym`），不引入任何第三方 JDK。设置 → 启动与性能 三档策略：**自动**（系统 Java 不满足要求时才下载，默认）/ **内置优先**（始终用自带 runtime）/ **关闭**（只用系统 Java）；实例里手动指定过 Java 时不抢方向盘，内置下载或自检失败就退回原来的「请安装 Java 17/21」提示，不会把启动卡死。缓存目录不在「清除游戏缓存」的清理目标里，下载一次长期复用；设置页列出版本、文件数、占用与 `java -version` 自检结果，可按组件单个删除。Linux 下按清单的 `executable` 补可执行位，macOS / windows-arm64 同样在平台表内。实测：完整下载 86 MiB → 逐文件校验 → `openjdk 21.0.13.1 LTS` 可运行 → 二次调用直接走缓存不再联网。
- **修并行下载临时文件撞名**——`.aurora.part` 之前用 `with_extension` 生成，`bin/java.exe` 与 `bin/java.dll` 这种同主名文件会写进同一个临时文件：先完成的一方 rename 走，另一方报 `os error 2`，更糟的是两路字节流交织会让 DLL 落盘损坏（`Unable to load native library`）。临时名改为保留原后缀（`java.exe.aurora.part`）。

# Aurora Launcher v0.7.5.1

- **存档自动备份**——每个实例的存档快照写入 `<实例>/world-backups/<世界>/<时间>.zip`（放在 `saves/` 之外，游戏和世界列表都看不到，也不会被误当成存档）。启动 Java 进程之前先跑一遍保护：修坏档、再为每个世界补一份快照；按「文件数 + 总大小 + 最新修改时间」算指纹，没变化就不重复压缩。默认每个世界保留 8 份、快照总量超过 4 GB 时从最旧的开始清理，单个世界大于设定阈值（默认 1024 MB）跳过自动快照，这些都能在 设置 → 启动与性能 里改。
- **崩档自动回退**——游戏退出后只按硬证据判断损坏：`level.dat` 和 `level.dat_old` 都解析不出来，且它们的修改时间晚于本次启动。能读到 `level.dat_old` 就原地回填（一点进度都不丢）；读不出来才回退到该世界本次启动之前最近一份「解压后 level.dat 确实能打开」的快照。被替换下来的目录改名移进 `world-backups/_corrupt/` 保留，不删除，随时能手动取回。日志里出现读档失败标记但存档仍打得开时只提示、不自动覆盖，避免把刚打进去的进度回滚掉；同一世界 3 小时内只自动回退一次，防止反复回滚。
- **存档面板新增「回退点」**——实例管理 → 存档 每行提供「存回退点 / 回退点 N / 修复 / 导出 / 打开 / 删除」，展开可看每份快照的时间、来源（启动前 / 手动）、文件数与体积，支持逐份回退或删除；备份清单与校验在 Rust 侧完成，实例运行中一律拦截并提示先退出游戏。启动日志与界面通知会写明「修了哪个世界、回到哪一份、损坏副本留在哪里」。

# Aurora Launcher v0.7.5

- **中文名库改为签名校验**——MC百科中文名库（`moddb.json.gz`）现在随库发布 ECDSA P-256 签名，启动器内置公钥逐个候选源取 `<url>.sig` 验签：签名不符的源直接跳过（内容被改过就不采信），验签通过的源优先于无签名的快照源；jsDelivr / GitHub 快照没有签名时仍作为兜底，不会因此失去精准匹配。发布侧（mc.qlm.org.cn、aurora.qlm.org.cn）已同步提供签名文件。
- **中文名库源全部 HTTPS**——删除明文 HTTP 回退源（中间人改一份库就能把用户导向同名恶意模组），并对下载载荷与解压结果加大小上限，防 gzip 炸弹灌进内存。
- **服务端配套加固**——分发站与中文名库统一安全响应头、按 IP 限流并联动 fail2ban 封禁；CurseForge 反代接入限流，避免公开刷爆 API 配额。均为服务端变更，旧版启动器照常可用。

# Aurora Launcher v0.7.4.9

- **模组升级回退**——每次升级在 `mods/backup/mod-upgrade-<时间>/` 写入 `mod-upgrade-manifest.json`（记录旧文件、替换后的新文件、自动补齐的前置与回退状态）；「实例管理 → 模组」新增「升级备份（可回退）」面板，支持单条回退、勾选回退与「全部回退」，恢复旧版本文件并移除对应新版本文件，保留 `.disabled` 状态；兼容此前无清单的旧备份（按 jar 内 modId / 文件名前缀自动配对当前文件）。实例运行中会拦截回退。
- **启动崩溃自动回退并重启**——记录每个实例最近一次成功启动时间（同时监听游戏输出与 `logs/latest.log`，出现主菜单 / 音效引擎 / 进入世界标记，或进程存活超过观察期）；若启动阶段异常退出，或日志出现 Mixin / ModLoading / 注册失败等致命错误（包括进程停在 Forge“Error loading mods”错误界面），启动器自动结束异常进程、回退最近一次成功启动之后尚未回退的模组升级备份，在控制台与通知中显示回退结果，并自动重新启动游戏一次；若重启后仍崩溃则停止自动重试并提示手动处理。
- **修复启动日志读取中断**——子进程输出改为按字节读取 + UTF-8 有损解码，不再因日志中的系统编码字符提前结束读取导致日志面板停更；退出回调前会等待输出线程读完最后一批日志，避免崩溃检测遗漏末尾的 FATAL 行。

# Aurora Launcher v0.7.4.8

- **模组更新自动检查**——打开「实例管理」或「模组」页时自动向 Modrinth / CurseForge 双源检查已安装模组的更新（10 分钟缓存、并发去重），「模组」页签显示「更新 N」徽标，面板内显示「正在自动检查更新… / 发现 N 个可更新 / 已是最新」；自动检查失败只在面板内提示，不弹全局通知；工具栏「检查更新」按钮可强制刷新。检查为只读操作，实例运行中也可用。
- **选择性更新**——更新列表逐项带复选框（默认全选可下载项，支持全选 / 全不选 / 行内单独升级），「更新所选 (k)」只升级勾选的模组；升级前旧文件备份到 `mods/backup/`，下载校验后原子替换并保留 `.disabled` 状态，完成后该条从列表与页签徽标中移除。

# Aurora Launcher v0.7.4.7

- **AI 伙伴「小七」改为服务端独立实体**——三端模组（Forge 1.20.1 / Fabric 1.21.1 / Fabric 1.21.4，1.0.2）移除旧的客户端 `CompanionBot`，不再模拟玩家按键、挖掘、攻击或操作背包；小七由服务端生成并由自身状态机完成跟随 / 待命 / 探索 / 收集 / 拾取 / 战斗，自带 27 格随身物品栏，靠近玩家 3.2 格自动交付战利品，下线/换维度时迁移与交还，`come` 指令直接传送到玩家身边。多人服务器未安装本模组时回退为只跟随 / 待命 / 探索的本地幽灵。
- **指令解析扩展**——`#ai` 动作新增「探索」（逛逛 / 转转 / 四处看看）与「拾取」（捡东西 / 捡掉落 / 收集物品），`come` 支持「回来 / 回我 / 回到我 / 回身边」，`collect` 补充矿石（`ore`）目标并调整石头 / 矿石的优先匹配；Forge 与 Fabric 1.21.1 支持服务端随身 2×2 合成（Fabric 1.21.4 暂以提示替代）。
- **配套模组升级 1.0.2**——三端模组重新构建为 1.0.2，「安装 AI 伙伴」包表指向 v0.7.4.7 的 1.0.2 新包并更新 SHA-256；Forge 1.20.1 新包已部署到活跃实例，实机验证跟随、`come` 传送与收集指令。

# Aurora Launcher v0.7.4.6

- **修复 AI 伙伴模组导致游戏启动崩溃**——银铃网格数据 `silver_bell_mesh.json` 原先放在 `geo/` 目录，GeckoLib 会把 `geo/` 下所有 JSON 当作骨骼模型解析而抛 `GeckoLibException`，游戏停在加载界面。现已把网格数据移到 `mesh/` 目录，Forge 1.20.1 / Fabric 1.21.1 / Fabric 1.21.4 三套模组重建为 1.0.1（已实测 Forge 1.20.1 启动到主菜单无异常），「安装 AI 伙伴」的包表同步指向 v0.7.4.6 的 1.0.1 新包与新 SHA-256。
- **新增实例「模组升级」按钮**——每个实例的「实例管理 → 模组」页新增「升级模组」：按 Modrinth（SHA-512 精确匹配）与 CurseForge（文件指纹）双源检查已安装模组的更新，行内显示「可升级 → 新版本」徽标与「升级」按钮，也可一键「全部升级」。升级前会把旧文件备份到 `mods/backup/mod-upgrade-<时间>/`，下载经大小与哈希校验后原子替换，保留模组的禁用（`.disabled`）状态；Modrinth 来源会自动补齐缺失的必需前置（已装的按哈希与文件名双重判断），CurseForge 无官方直链的文件标为「需手动下载」；排序新增「有更新优先」。
- **修复 CurseForge 文件列表接口的自建代理路径**——原路径少拼 `/v1/mods`，未配置 API Key 时拉取文件列表会失败；现已修正为 `/v1/mods/{id}/files`，免 Key 也能正常读取。

# Aurora Launcher v0.7.4.5

- **AI 伙伴「小七」形象升级**——跟随实体换成银铃（GLM 狐娘）GeckoLib 3D 骨骼模型与双贴图网格层，带待机 / 走路 / 跑步 / 挖矿 / 敲打 / 浇水 / 攻击动画；Forge 1.20.1、Fabric 1.21.1、Fabric 1.21.4 三个模组版本同步，并已内嵌 GeckoLib 无需另装。
- **AI 伙伴真实自动执行**——`#ai` 指令现在能指挥小七在游戏里收集材料（砍树 / 挖矿 / 挖石头 / 捡掉落）、打怪（寻敌、近身按攻击冷却挥砍）、合成（2×2 配方，Fabric 1.21.4 走配方书 `RecipeDisplayId`），也可开启自主游玩模式：自动打怪、砍树挖石、用木板合成木棍与工作台。所有动作都通过玩家自己的客户端输入与数据包执行，不改服务端规则。
- **新增智谱 GLM 接入**——AI 设置页新增「智谱 GLM · 狐娘」与「DeepSeek」预设按钮，支持 `https://open.bigmodel.cn/api/paas/v4`（默认模型 `glm-5.4`，未填模型时自动回退）及其他 OpenAI 兼容接口；`/chat` 响应新增 `action / target / count` 动作协议供模组执行。
- **修复 AI 伙伴模组安装目录**——安装按钮此前写入 `<实例>/game/mods`，而启动器实际游戏目录是实例根目录，导致 Forge / Fabric 不加载该模组；现写入 `<实例>/mods`，并按实例加载器与版本自动匹配模组包（Fabric 1.21.4 使用专用包，不再误装 1.21.1 版本）。
- **分发站与文档同步**——README 与分发站首页更新 AI 伙伴、智谱 GLM 与服务商说明；三个模组包随本 Release 一并发布，安装按钮直接下载新版。

# Aurora Launcher v0.7.4.4

- **在线更新适配 Linux 及其他变体**——检查更新时按「平台 + 架构 + 发行变体」筛选 Release 资产，不再只认 Windows exe：Windows 仍列出 setup / portable，Linux 列出 AppImage / deb / rpm，macOS 的 dmg 仅下载并提示手动安装；arm64 等跨架构资产不会误投给 x64 客户端。
- **Linux 一键更新**——AppImage 复用便携版自替换流程（`$APPIMAGE` 定位真实文件，替换后自动重启）；deb / rpm 经 pkexec 弹出系统授权后由 apt/dpkg 或 dnf/rpm 安装并自动拉起新版；旧文件自动清理，实例、账户与设置数据保留。
- **新增 Linux x64 预览构建**——CI 为 standard / cn-restricted 双变体构建 AppImage、deb、rpm 并随 Release 发布，分发站与 `SHA256SUMS.txt` 同步收录。Linux 版为早期预览：界面与在线更新可用，游戏启动与加载器安装链路仍以 Windows 为主。
- **deb / rpm 同版本也能升级**——发布用小版本（`0.7.4.4` 的第四段）进不了包版本（Tauri 要求 semver，包版本停在大版本 `0.7.4`），apt / dnf 会判定「已是最新版本」而跳过安装；更新流程改为直接强制安装下载好的包文件（`dpkg -i` / `rpm -Uvh --replacepkgs`），依赖不满足时再交给包管理器补齐。AppImage 便携自替换仅在 AppImage 运行形态下开放，deb / rpm 安装的程序由包管理器管理，会提示改用对应安装包更新。

# Aurora Launcher v0.7.4.3

- **在线更新下载加速**——下载正式安装包时不再只走 GitHub：先探测自建分发站镜像（aurora.qlm.org.cn/download，与 Release 同名资产），5 秒内可达即优先使用，国内网络通常快数倍；镜像失败或尚未同步时自动回退 GitHub Releases，两源共享断点续传进度，SHA256 校验不变。

# Aurora Launcher v0.7.4.2

- **修复：清除游戏缓存不再删除 libraries**——上一版对原版实例仍会清理 `game/libraries`，其中既有 Minecraft 原版库，也可能混有 Forge / OptiFine 安装器生成的文件。现在「清除游戏缓存」只删除共享目录与各实例的 `assets`（声音、语言等可重新下载的资源），`libraries` 一律保留，避免误删后需要重新下载或无法恢复。

# Aurora Launcher v0.7.4.1

- **新增：便携版在线更新一键完成**——下载并校验 SHA256 通过后，启动器复制新版到程序目录、由自身拉起替换助手：备份旧程序为 `*.old` 后新版顶替原位并自动重启，旧版本文件在下次启动时自动清除；实例、账户、设置完整保留，与安装版一样不再需要手动替换文件。
- **安全边界**：便携版更新同样严格校验——只接受更新目录内、文件名带 `portable` 的 exe；程序目录不可写（如安装版装在 Program Files）时直接提示改用安装版更新包，不会动旧程序。

# Aurora Launcher v0.7.4

- **模组 / 资源下载加速与弱网修复**——下载改用资源专用客户端：不再受 45 秒总超时限制（慢速国际链路下光影包、大模组会被中途掐断），改为连接 15 秒 + 30 秒无数据判超时；流式写盘边下边校验，断流后按 Range 断点续传，不再整块读入内存。
- **Modrinth 双源测速**——下载前并发探测官方 CDN 与自建镜像的首字节耗时，自动使用更快的源（结果缓存 10 分钟，同一网络下只探测一次）；国内网络不再先卡在慢源上重试三轮才切镜像。
- **重复下载跳过**——目标文件已存在且大小、哈希一致时直接复用，多实例安装同一模组秒完成。
- 版本号第三段顺延（0.7.3 → 0.7.4），安装包命名随之为 v0.7.4。

# Aurora Launcher v0.7.3.9

- **修复：清除游戏缓存导致 Forge 实例启动失败**——上一版「清除游戏缓存」会删掉实例的 `game/libraries` 与共享目录的 `libraries`，把 Forge 安装器生成的 patched jar（`client-*-srg.jar`、`forge-*-client.jar` 等）一并删除，这些文件无法通过版本 JSON 重新下载，启动时 Mojang 定位器报 `Invalid paths argument, contained no existing paths`。现在共享目录只清理 `assets`，加载器实例的 `libraries` 完整保留；纯原版实例的 `libraries` 仍会清理。
- **新增：启动前自检**——启动 Forge 实例时先检查安装文件目录，缺失时直接提示「Forge 安装文件缺失，请在 实例管理 → 设置 → 加载器版本 中重新安装 Forge」，不再抛 Java 异常；之前已被清坏的实例在实例管理里点一次「重新安装」即可恢复。

# Aurora Launcher v0.7.3.8

- **新增：实例管理随时更新 / 降级模组加载器**——实例管理 → 设置里的「加载器版本」改为版本下拉列表（Fabric、Legacy Fabric、NeoForge、OptiFine 来自各自官方元数据，Forge 取 Maven 全部适配版本），当前版本与最新版本直接标注；按钮随所选版本自动显示「更新到 x / 降级到 x / 重新安装」。安装完成即切换启动版本，旧版本文件保留可随时切回；版本列表拉取失败时回退为手动输入。LiteLoader / Cleanroom 固定安装官方最新构建；实例运行中会拦截操作，避免安装器写坏版本文件。

# Aurora Launcher v0.7.3.7

- **新增：设置 → 清除游戏缓存**——一键删除共享目录与所有实例下的 `assets`、`libraries`（可按需重新下载的官方文件），完成后显示清理目录数与释放空间；存档、模组、资源包、配置、日志不受影响。共享目录与实例目录重叠时自动去重，被占用的文件会单独列出。
- **修复：检查更新报 GitHub HTTP 401**——本地配置的 `AURORA_GITHUB_TOKEN` 过期/被吊销时，Release 查询、SHA256SUMS 拉取与安装包下载都会 401。现在带令牌请求返回 401 会自动改用匿名请求重试，更新流程不再被失效令牌卡死。
- **新增：源码 Wiki 上线**——RepoWiki 生成的 93 页实现文档（架构、启动管线、账户认证、加载器安装、更新机制、分发服务等，含 Mermaid 架构图）已随仓库同步到 `docs/wiki/`，并发布到 https://aurora.qlm.org.cn/wiki/ ，分发站导航与文档区新增 Wiki 入口。

# Aurora Launcher v0.7.3.6

- **LittleSkin 授权登录白名单已通过**：官方已批准外置 Yggdrasil 设备代码流白名单（OAuth 客户端 ID 800），当前为**测试阶段**，开发完成后申请正式。设置页说明与 `invalid_client` 错误提示同步更新：不再引导用户发工单申请，改为提示确认回调地址并反馈问题；同时移除过时的「复制白名单申请」按钮。

# Aurora Launcher v0.7.3.5

- **新增：安装版在线更新一键完成**——下载并校验 SHA256 通过后自动静默运行安装器：就地覆盖旧版本（原安装位置、快捷方式沿用），实例、账户、设置等**数据完整保留**，装完自动重启启动器，不再需要手动打开更新目录执行安装包。便携版仍保留下载后打开目录手动替换（单文件、不写注册表，不能走安装器）。
- **安全边界**：安装包路径严格校验——只接受更新目录内、文件名带 `setup` 的 exe，其余文件（含便携版）一律拒绝自动执行。

# Aurora Launcher v0.7.3.4

- **修复：CurseForge 搜不到「精妙背包核心」等中文名模组**——CurseForge 官方检索对中文几乎无结果（`searchFilter` 传中文返回空列表），对英文名的排序也很差（实测「Sophisticated Core」前 5 条不含本体）。本版给 CurseForge 搜索补上与 Modrinth 对称的 **中文精准反查**：中文名库/解析服务 → 英文名 → 按 CF 项目 **slug 等值查询**（含首字母缩写回退，JEI 这类缩写 slug 也能命中；仍未命中再用名称检索 + 宽松同名过滤兜底），精准命中置顶；常规中文搜索被相关性校验拒绝时直接用精准结果兜底，不再误报「搜不到」。反查请求并发执行，搜索耗时与单次 CF 请求相当。
- **词库补充**：「精妙背包核心」「精妙背包前置」等口语化别名映射到 Sophisticated Core（解析服务种子库，服务端已生效）。
- 分发站页面顺带修正 SEO 元数据里残留的旧分发域名（mcdles.us.ci → aurora.qlm.org.cn）。

# Aurora Launcher v0.7.3.3

- **联机共享节点换为自建**：内置默认节点从三个失效公共域名（public.easytier.cn/top/kkrainbow.top，已 NXDOMAIN）换为自建常驻节点：`tcp://qlm.bbroot.com:11010`、`tcp://mct.ddns.ge:11010`、`tcp://45.205.23.64:11010`（EasyTier 2.6.4，systemd 常驻、--no-tun 纯中继、防火墙已放行；两域名与 IP 同指一台中继，多节点冗余）；设置 → 联机共享节点可覆盖（逗号分隔多个）。

# Aurora Launcher v0.7.3.2（历史）
# Aurora Launcher v0.7.3.2（历史）

- **服务端角色重划**：mcdles.us.ci 停用分发站，转为 **API 代理**（海外直连上游，服务端注入 CF Key——本版起 CurseForge 搜索与文件列表**无需用户自配 Key 即可用**，有自定义 Key/代理的仍优先走自己的）；分发站全量迁移至 **aurora.qlm.org.cn**（45 服务器，mirror+CDN 同机）。
- CurseForge 候选链：自定义代理 > **自建免 Key 代理（新增）** > 官方（需 Key）；中文查询仍 MCIM（mcimirror.top）优先，MCIM 保留不动。
- 中文名库 MODDB 源新增 `aurora.qlm.org.cn` 镜像（与 mc.qlm.org.cn 同机同源，每日自动同步）。
- README 分发页链接更新为 aurora.qlm.org.cn。

# Aurora Launcher v0.7.3.1（历史）
# Aurora Launcher v0.7.3.1（历史）

- **前置依赖检查对齐 PCL CE**：安装 Modrinth 模组时先索引实例 mods 目录（含 `.jar.disabled`），**必需前置已存在（按 slug/名称与文件名匹配）直接标记「已存在（跳过）」**，不再重复下载——离线或网络受限时依赖检查照样通过（此前「精妙背包」的前置「精妙核心」明明已在实例里，却因重复下载被网络问题卡成失败）。
- **失败原因行内显示**：前置安装失败不再只报「失败」，每行直接显示具体错误（截断 60 字符），配合汇总提示快速定位。

# Aurora Launcher v0.7.3（历史）
# Aurora Launcher v0.7.3（历史）

- **修复：Modrinth 模组文件下载被墙时前置/大文件装不上**——真机复现：安装「精妙背包」时主文件成功、前置「精妙核心」连续失败（cdn.modrinth.com 对同一进程的连续下载被干扰）。现给自建镜像补 **CDN 反代**（`mc.qlm.org.cn/modrinth-cdn`，jar 不可变缓存 24h），文件下载候选改为「官方直链 → 自建反代」逐个尝试，SHA-512/SHA-1 校验通过才算成功——前置依赖自动安装从此不再受单点网络抖动影响。
- 本版为 0.7.2 系列顺延（四段小版本已到 .9 封顶），版本号升为三段 0.7.3。

# Aurora Launcher v0.7.2.9（历史）
# Aurora Launcher v0.7.2.9（历史）

- **新增：下载模组时自动补齐前置依赖**——安装 Modrinth 模组时，安装抽屉显示「前置依赖」列表（来自所选文件版本声明的必需依赖，含图标与简介，可逐个勾选），主文件安装成功后自动为每个前置挑选与实例版本/加载器匹配的最新文件一并安装，并逐个显示「安装中/已安装/失败」状态；某个前置失败不影响其余，汇总提示。
- **新增：自建 Modrinth API 反代镜像**（`mc.qlm.org.cn/modrinth`，部署于自有服务器，nginx 缓存 10 分钟）——覆盖 MCIM 缺失的端点（`/project/{id}/dependencies`、`/projects?ids=` 批量），大响应不截断。文件列表/英文搜索/热门浏览/精准反查全部接入：国内直连稳定（反查请求超时 8s→6s），官方接口仅作兜底。
- **提速：搜索与浏览缓存**——发现页同参数结果 60 秒缓存（切标签/翻回来秒开）；中文精准命中按（查询词, 类型）10 分钟缓存（换版本/加载器筛选、翻页不再重跑反查链）。

# Aurora Launcher v0.7.2.8

- **修复：慢速网络下在线更新必然超时**——更新下载复用全局 45s 超时客户端，弱网/国际链路（实测 GitHub 资产 ~50-90KB/s）下 7MiB 级安装包永远下不完，3 次重试又都从头开始。现改为**专用 600s 超时客户端 + HTTP Range 断点续传**：
  - 下载写入 `updates/*.part` 临时文件，进度实时上报，中断后从已收字节继续（最多 5 次）；
  - 服务器不支持 Range（返回 200）时自动丢弃重下；Range 越界（416）自动重置；
  - SHA-256 流式计算，校验通过才把 `.part` 改名为正式文件，半截文件不会冒充安装包。

# Aurora Launcher v0.7.2.7

- **中文名数据库扩展：模组 + 整合包，服务端每天自动同步 MC百科**——新增 `scripts/sync-mcmod-db.py`，抓取 MC百科模组全库（`modlist`，约 3.3 万条）与整合包列表（约 1500 条），条目带 `kind` 类型；服务器 `aurora-moddb-sync.timer` 每天 04:20 自动重建并原子替换 `https://mc.qlm.org.cn/moddb.json.gz`（启动器首选源，其余静态快照兜底）。
- **中文精准搜索按内容类型过滤**：发现页「整合包 / 数据包 / 资源包 / 光影包」标签页的精准命中只取对应类型；新增材质包/数据包/光影包中文名种子（互补光影、更好的树叶、地形生成、地牢与酒馆等），`/resolve` 支持 `kind` 参数并单独缓存。
- **修正 Modrinth 数据包类型校验**：Modrinth API 对数据包返回 `project_type: mod`（以 datapack loader 发布），此前精准命中会被类型校验丢弃；现按 datapack 语义放行。
- 数据库升级为 schema v2（`moddb-v2.json`）：客户端升级后自动重新下载，不会沿用只能搜模组的旧库。

# Aurora Launcher v0.7.2.6（历史）

- **修复：`背包` 搜不到「旅行者背包」「精妙背包」等主模组**——根因是自建中文名库来自 MC百科分类目录，而这两个模组在目录里只有英文标题（未收录中文名），且 MC百科搜索页每次返回的子集不稳定。现自建**中文名解析服务**（`mc.qlm.org.cn/resolve`）：
  - **种子库**：覆盖 MC百科目录未收录的知名模组（旅行者背包/精妙背包/机械动力/JEI 等约 180 条），子串匹配稳定命中；
  - **实时搜索合并**：种子库之外再用 MC百科搜索补长尾，结果按「以查询词结尾优先」排序；
  - **服务端缓存**：解析结果 JSON 24h 缓存（nginx + 本地双层），二次查询毫秒级。
  实测「背包」一次返回 8 个英文名（含 Traveler's Backpack、Sophisticated Backpacks），精准置顶展示。
- 启动器优先调用 `/resolve`（JSON 直出），失败自动回落搜索页解析与直连；解析服务不可用不影响常规搜索。
- **旧缓存自动失效**：本机中文名缓存键升级（30 天 TTL），从旧版本升级后不会沿用旧的错误英文名顺序（否则「背包」在缓存期内仍会漏掉旅行者/精妙背包）。

# Aurora Launcher v0.7.2.5（历史）

- **中文搜索提速 + 兜底服务化**：精准反查的多个英文名请求由串行改**并发**（4 个请求从 2-4s 降至约 1s），主搜索与精准链路**并行**执行（总耗时取较大值）；MC百科运行时兜底改走自有缓存代理 `mc.qlm.org.cn/search2/`（nginx 反代 + 24h 磁盘缓存 + 上游 WAF 会话自动续期），直连 search.mcmod.cn 仅作备用——国内命中稳定且二次查询毫秒级。
- 分发站版本引用同步至 0.7.2.5。

# Aurora Launcher v0.7.2.3

- **补齐 v0.7.2.2 缺失的核心改动 + 兜底触发条件修正**：v0.7.2.2 提交时漏掉了 `lib.rs` 的集成调用，「运行时 MC百科搜索兜底」实际未生效，本版补上。同时修正触发条件：中文名库里只有「包含/相似」这类弱匹配（如「背包」命中「背包编辑器」却漏掉主模组 旅行者背包/精妙背包）时即触发 MC百科搜索兜底，兜底命中的英文名优先反查——实测「背包」可正常搜到 旅行者背包 / 精妙背包；「旅人」这类精确/前缀命中不触发额外外呼。

# Aurora Launcher v0.7.2.2（历史）

- **修复：知名模组中文名搜不到**——「旅行背包」「精妙背包」这类主模组在自建中文名库里缺收录（MC百科分类目录页这些条目标题只有英文原名），导致精准匹配漏报。现新增**运行时兜底**：中文名库未命中时直连 MC百科公开搜索页解析「中文名 (英文名)」（解析结果本机缓存 30 天，命中过的查询不再外呼），再反查 Modrinth 置顶展示——实测「背包」可搜到 旅行者背包 / 精妙背包 等主模组。
- MC百科搜索失败静默降级，不影响常规搜索；Modrinth 镜像与精准匹配逻辑不变。

# Aurora Launcher v0.7.2.1（历史）

- **修复：精准命中被实例版本过滤挡掉**——中文精准匹配反查 Modrinth 时不再携带当前实例的版本/加载器过滤：1.20.1 实例现在也能搜到 1.21.x 的模组（如「旅人」→ Traveler's Titles），命中后自行切版本安装即可；常规搜索的版本过滤不受影响。
- **moddb 中文名库多源分发**：除分发站外新增 jsDelivr、GitHub Release 直链与自有网关 mc.qlm.org.cn（Let's Encrypt 正式证书，已上线）作为备用下载源，启动器按可用性自动择源下载（14 天缓存刷新）。
- 分发站页面版本引用同步至 0.7.2.1。

# Aurora Launcher v0.7.2（历史）

- **模组中文名精准匹配**：中文搜索「旅人」「旅行标题」等关键词，现在能直接命中 Traveler's Titles 这类以中文名收录的模组，精准结果置顶并带「精准」徽章。原理：MCIM 搜索只索引翻译后的简介文本，中文名命中不可靠；现自建「MC百科中文名 ↔ 平台项目」映射库（约 4700 条主流模组，构建管线 `scripts/build-mcmod-db.py`，发布于分发站），启动器自动下载缓存（14 天刷新），按「完全相等 > 前缀 > 包含 > 相似度」打分，再用英文名反查 Modrinth 官方接口。映射库下载失败只影响精准匹配，常规搜索不受影响。
- **修复精准命中被版本过滤挡掉**：精准反查 Modrinth 时不再携带当前实例的版本/加载器过滤（1.20.1 实例也能搜到 1.21.x 的 Traveler's Titles，命中后自行切版本安装）；常规搜索的版本过滤不受影响。
- 数据地址：`mcdles.us.ci/download/moddb.json.gz`（主）与 `mc.qlm.bbroot.com`（备用，待网关注册生效）；数据为事实性名称映射，版权归 MC百科，已在致谢中标注。

# Aurora Launcher v0.7.1.9（历史）

- **修复：中文搜索 CurseForge 来源仍会混入无关热门模组**——v0.7.1.8 的相关性校验只覆盖了 MCIM 镜像候选；实测发现官方 CurseForge 接口对中文关键词同样返回无关全量列表（`searchFilter=背包` 返回 JEI / GeckoLib / Mouse Tweaks 等，`totalCount=10000+`）。现把相关性校验扩展到**所有** CurseForge 候选（镜像 / 官方 / 自定义代理）：结果里没有任何条目命中查询词即整批拒收——「全部」来源下 Modrinth 的中文结果照常展示，仅 CurseForge 来源的中文搜索会得到明确提示（建议改用 Modrinth 来源或英文关键词），不再展示垃圾列表。
- 实测截图过程中发现并修复；中文搜索推荐用法不变：发现页直接输中文，Modrinth（MCIM 翻译索引）命中率最高。

# Aurora Launcher v0.7.1.8

- **修复：中文搜索 CurseForge 返回一堆无关热门模组**——MCIM 镜像的 `/curseforge/v1/mods/search` 服务端目前忽略 `searchFilter`（任意查询，中英文都复现，一律返回全量列表），这批无关结果按下载量排序后把真实命中完全淹没，看起来就是「中文搜索搜不到相关模组」。现对镜像响应做相关性校验：结果里没有任何条目命中查询词即判定镜像故障，自动回落官方接口（无 Key 时明确提示），不再展示无关列表；MCIM 修复后无需更新启动器即可自动恢复镜像加速（已在 mcim-rust-api issue #12 反馈上游）。Modrinth 的中文搜索镜像不受影响，继续照常工作。
- **CurseForge 中文结果补官方中文名**：中文查询命中的 CurseForge 模组批量调 MCIM 翻译接口，标题显示「中文名（英文名）」，与 Modrinth 中文搜索体验对齐。
- **新增在线更新**：设置 → 关于 → 「检查更新」，直接比对 GitHub Release 最新版本（四段小版本比较，`0.7.1.8 > 0.7.1.7`，界面版本号现在显示 tag 全量版本）；发现新版本时一键下载与本机发行变体一致的安装包（标准/锁区 × 便携/安装），SHA256 与 Release 校验一致才落盘到数据目录 `updates/` 并打开所在文件夹——**不会自动运行安装器**，是否安装由你确认。
- User-Agent 统一为 `AuroraLauncher/<版本号>`（此前各处硬编码 0.3/0.4/0.6 混用），并已按 MCIM 接入规范完成登记。

# Aurora Launcher v0.7.1.7

- **修复：歌单在线播放点了不出声**——网易云 / QQ 音乐的官方匿名音频签发接口 2026-11 起全线下线（网易云 `enhance/player/url` 与 `outer/url` 一律返回 404，QQ vkey 接口返回错误码），v0.7.1.6 引入的在线播放拿不到音频直链。现改由网易云增强 API（api.qlm.org.cn）签发 128k mp3 试听直链，并按「新接口多档音质 → 旧版接口 → 官方接口」逐级兜底；上游节点轮换导致的偶发空回包也能自动换路重试。
- **按名搜索同样兜底**：换源匹配（QQ 无版权曲换网易云同名曲）与旧收藏歌单（无平台 id）的歌名搜索，在官方搜索之外增加增强 API 兜底，搜索失败不再导致整条链路中断。
- 新增联网冒烟测试（`cargo test --lib music_stream_network -- --ignored`），发版前可一键校验签发→下载→音频字节全链路。
- 实测：启动器导入歌单后在线播放持续推进（进度条走动、LRCLIB 歌词命中）；网页版 Sound Deck 同步修复（经本站同源代理签发 + 回源）。

# Aurora Launcher v0.7.1.6（历史）

- **歌单「缺歌」直接在线播放**：其他平台歌单（网易云音乐 / QQ 音乐）导入后不再要求本地有歌——点任意曲目即播：曲库里有同名的放本地文件，其余走平台试听流（后台解析直链并缓存，分块回传拼 Blob 播放，与本地曲目同一管线，CSP 不用放行外域音频）。
- **换源兜底**：QQ 音乐无版权 / 付费曲目自动改播网易云同名同曲（名称精确 / 互相包含匹配 + 时长 ±8s 校验，避免错播翻唱与 Remix）；旧版收藏的歌单（曲目没存平台 id）也自动按歌名搜索匹配，无需重新收藏。
- **在线曲目也有歌词**：无本地文件可读内嵌标签时按歌名 / 歌手查词（LRCLIB → 网易云兜底），带时间戳的歌词照样随播放滚动；拿到真实时长后自动带时长重试一次，提高匹配率。
- 播完自动在歌单内续播（循环），播放中的行高亮「在线」徽章；在线流只读平台公开试听接口，缓存仅存内存（最多 16 首 / 160MB，LRU 淘汰），不落盘、不上传；VIP / 无版权歌曲明确报错不硬播。网页版音乐舱（Sound Deck）同步支持在线播放——音频经本站同源代理回源（CDN 域名白名单），规避跨域与混合内容拦截。

# Aurora Launcher v0.7.1.5

- **修复：网易云移动端分享链接抓不到歌单**——App 分享出的 `music.163.com/#/my/m/music/playlist?id=…` 形态链接，id 藏在 # 片段里，而片段永远不会随 HTTP 请求发出：启动器先请求落地页再看最终地址，整段片段被丢掉，误报「没有找到歌单/单曲 id」。现改为先用原链接本身解析（片段保留在 URL 对象里），只有短链与未知域名才跟随重定向；已实测抓取 69 首歌单成功。
- **曲目右键菜单**：右键任意曲目弹出「播放 / 删除」菜单（含曲名标题，Esc / 点击空白处关闭）——删除不再只依赖悬停垃圾桶按钮。

# Aurora Launcher v0.7.1.4

- **修复：其他平台分享链接无法获取歌单**——网易云 / QQ 音乐的**单曲分享链接**现也支持（此前贴单曲链接会被误判为「不支持的平台」），抓成单曲目歌单；分享文本支持全角冒号等中文输入法字符与零宽字符自动归一化；识别到平台但缺 id 时给出明确提示而非笼统报错。酷狗 / 酷我等平台未开放公开接口（防爬），暂不支持。
- **曲库删除增强**：曲目删除按钮改为常显（此前只悬停出现，不易发现）；新增「清空曲库」一键删除全部音频（两段式确认防误删；歌词缓存与歌单收藏保留）。

# Aurora Launcher v0.7.1.3

- **自动获取歌词**：音乐舱播放时自动匹配歌词，优先级为文件内嵌（ID3v2 USLT / FLAC LYRICS / MP4 ©lyr）→ LRCLIB 开源歌词库 → 网易云搜索兜底（中文歌命中率高）；带时间戳的 LRC 随播放滚动高亮当前行，纯文本歌词整段展示；结果缓存到本机 music/lyrics/，不重复外网请求。
- **其他平台歌单导入**：音乐舱新增「PLAYLIST LINK」面板——粘贴网易云音乐 / QQ 音乐分享链接或整段口令文本（支持 163cn.tv、QQ 短链，自动跟随跳转），抓取歌单名 / 封面 / 曲目清单（歌名 / 歌手 / 时长，上限 1000 首）；每首与本地曲库自动匹配，已导入的点选即播本地文件，缺歌一目了然；歌单可收藏（仅存曲目元数据，上限 50 个），保存在 music/playlists.json。
- 只抓取平台公开接口与曲目元数据，不上传任何本地信息；歌词与歌单数据均存本机。

# Aurora Launcher v0.7.1.2（历史）

- **JVM 优化预设扩充（启动速度与内存）**：G1 预设新增 16M 大区域（减少 Forge 大对象跨区）、引用并行处理（缩短 GC 停顿）、字符串去重（降内存）、Metaspace 预分配 256M（Forge 巨量类加载不再反复扩容——启动提速实测大头）、禁用显式 System.gc()（模组启动期常触发拖慢）；ZGC 预设同步预分配 Metaspace。
- **固定初始堆**：新增 `-Xms = Xmx/2`（夹在 512M..2048M），启动期省去多次堆扩容与伴随 GC，小内存机器不至于开局占满。
- 以上随「JVM 优化预设」开关生效（设置 → 启动与性能），兼容模式行为不变；已在真实 JVM 冒烟验证全部参数有效。

# Aurora Launcher v0.7.1.1（历史）

- **修复：Fabric / Legacy Fabric 实例启动崩溃**——继承型版本 JSON 被误按 Forge 处理，Knot 启动器靠扫描 classpath 定位游戏，缺原版 jar 直接抛 "Minecraft game provider couldn't locate the game"。现按 mainClass 特征识别启动器家族：Fabric/LegacyFabric 必须放原版 jar；Forge/NeoForge/Cleanroom 仍然不放（模块冲突）；老 Forge/LiteLoader（Launchwrapper）与 OptiFine 同样必须放。
- **AI 伙伴支持 Forge 1.20.1**：伙伴模组新增 Forge 版（「小七」功能与 Fabric 版一致——跟随玩家、观察操作、#ai 聊天），安装器按实例加载器与版本自动选择 Fabric / Forge 发行包（SHA-256 校验）。「自我意识」是角色扮演设定，伙伴不会替你操作游戏。

# Aurora Launcher v0.7.1（历史）

- **极光渐变签名**：薄荷 → 天蓝 → 紫的极光渐变贯穿全局——品牌徽标、品牌字、侧边栏激活指示条、主按钮、下载进度条、页眉圆点，暗亮两主题共用同一套品牌色，一眼可辨。
- **新增亮色主题**：设置 → 外观可选 深色（默认）/ 亮色 / 跟随系统（监听 Windows 深浅色自动切换）；顶栏新增日 / 月按钮一键切换。全站样式重构为 token 体系（~185 处硬编码色归一化），彩色分类图标、樱花背景、音乐舱频谱与唱盘均随主题自动适配。
- **中文搜索模组**：Modrinth / CurseForge 搜索支持中文关键词——中文查询自动路由 MCIM 翻译索引（PCL2 / HMCL 同款社区服务），搜不到再回落官方；CurseForge 中文搜索免 API Key，无 Key 也能直接用。英文搜索行为不变。
- 实测：双主题浏览器截图验证（首页 / 设置 / 音乐舱）；「背包」中文搜索返回相关结果。

# Aurora Launcher v0.7.0（历史）

- **Rust 原生启动管线提速**：资源索引先行取回后，client jar、libraries 与数千个资源对象合成一个大批次并行下载（消除旧两阶段串行等待）；并发提升（官方 8→16、BMCLAPI 2→6）；每个下载候选 URL 3 次退避重试（4xx 立即换源）；流式写盘 + 边写边 SHA-1 校验（client jar 不再整块驻留内存，`.part` 原子改名无半成品落盘）；Java 探测并发化并加 5 分钟缓存（多 JDK 机器每次启动省 1–3 秒）；natives 缓存标记记录 client jar SHA-1，修复重装换 jar 后自动重解压；版本清单走镜像候选 + 重试。游戏本体仍由 Java（JVM）运行。
- **JVM 优化预设（设置 → 启动与性能）**：G1GC（HMCL 社区验证参数，含 fml 证书修复 flags，自动加 `-XX:+UnlockExperimentalVMOptions`）/ ZGC（JDK 15+，21+ 自动 ZGenerational，老 JVM 自动回退 G1）/ 不注入；注入前自动移除版本 JSON 自带的冲突收集器 flags，防 JVM 拒绝启动。支持「额外 JVM 参数」「额外游戏参数」自定义。
- **默认窗口尺寸与全屏设置**：新增全局窗口宽/高与全屏开关，替换旧硬编码 854×480。
- **兼容模式**：设置 → 启动管线可切换「兼容」，完全沿用 0.6.9 及之前的下载与参数逻辑（串行两阶段、单次尝试、无 JVM 优化），新管线出问题时可一键回退对比。
- **修复自定义镜像设置失效**：保存设置时 `custom:<base>` 下载源被静默重置为官方，自定义镜像保存后即失效；现按白名单（official/bmclapi/auto/custom:）完整保留。
- 实测：vanilla 1.20.1 双模式真实启动冒烟通过（native 含 G1 预设 JVM 正常创建，compat 行为与旧版一致）。

# Aurora Launcher v0.6.9（历史）

- **修复音乐舱曲名乱码**：导入时曲目文件名被按 mod 包的 ASCII 白名单清洗，中文等非 ASCII 字符全部被碾成下划线（如 `光辉岁月-Beyond.flac` → `______-Beyond.flac`）。现曲目文件名保留 Unicode，仅替换路径/Windows 非法字符与控制字符，并处理结尾点、Windows 保留设备名（CON/NUL/COM1…）与超长截断。
- **修复打包版音乐舱无法播放**：打包版 CSP 只有 `default-src 'self'` 而没有 `media-src`，播放用的 `blob:` 音频 URL 被 CSP 拦截，等待就绪（`canplay`）的播放逻辑永远等不到、也没有错误提示——表现为点了曲目或播放键后无声、界面停在待命（开发模式页面不经这层 CSP，因此此前未暴露）。现 CSP 增加 `media-src 'self' blob: data:`，音频 Blob 按扩展名携带 MIME，解码失败给出明确提示而非无声卡死。
- 注意：已导入曲目的磁盘文件名在旧版导入时就已碾成乱码、无法还原，升级后请在音乐舱删除旧曲目并重新导入一次；新导入的曲目将正确保留中文名。

# Aurora Launcher v0.6.8（历史）

- **音乐舱**：侧边栏新增「音乐舱」，导入自己喜欢的本地音乐（mp3 / flac / ogg / wav / m4a 等，多选或逐首），文件复制到数据目录 `music/` 持久保存（上限 2000 首、单首 200 MB）；Web Audio 实时频谱可视化（56 根渐变柱 + 峰顶）、迷你电平条、转盘随播放旋转；播放/暂停/上下曲/进度/音量齐全，文件仅在本机播放、不上传。
- **修复播放器切曲失效**：换曲后立即 `play()` 会因资源未就绪被浏览器静默挂起（表现为自动播放下一首失效、停在原地）。现等待 `canplay` 后再播放；被自动播放策略拒绝时降级为「已就绪，点播放继续」的真实待命状态，不再假播放。

# Aurora Launcher v0.6.7（历史）
- **修复「虚拟 IP 一直在分配中」**：EasyTier 2.6.4 的 DHCP 模式在未能连接共享节点时不会创建 TUN 网卡（实测 70 秒无任何 dhcp 日志），虚拟 IP 永远停在「分配中…」。改为启动前确定地址：房主固定 10.144.144.1，客人从房间码确定性派生 10.144.144.2–254（FNV 哈希，同一房间码恒得同一 IP，与房主固定地址不冲突）；实测固定 IP 模式 15 秒内 TUN 就绪。
- **联机健壮性**：对端连接计数支持断开递减（不再虚高）；已有会话运行时阻止重复创建/加入；EasyTier 启动失败提示管理员权限要求，进程异常退出按日志给出具体排查方向（权限/端口占用/节点不可达/密钥不匹配）。
- **GitHub API 可选认证**：EasyTier / Cleanroom 版本接口支持 `AURORA_GITHUB_TOKEN`（运行时环境变量优先，其次编译期注入），认证后限流从 60 次/小时提升到 5000 次/小时；未配置时保持匿名请求，行为不变。CI 构建注入 `AURORA_GITHUB_TOKEN` Secret。
- **EasyTier / Cleanroom 版本接口重试**：接入统一重试助手，限流/断流不再一次失败即中止，错误响应的 message 原文透出。

# Aurora Launcher v0.6.6（历史）

- **修复 v0.6.5 的启动修复未生效**：版本继承合并（`load_version` → `merge_child`）时 `inheritsFrom` 标记被丢弃，启动时仍判定为「原版」并把 `1.20.1.jar` 放上 classpath，Forge 继续报 `Modules minecraft and _1._20._1 export package ...` 并退出。现合并结果保留继承来源，并新增走真实合并路径的回归测试（原测试直接构造继承对象，未覆盖合并）。

# Aurora Launcher v0.6.5（历史）

- **修复 Forge/NeoForge/Fabric 启动即退**（`Modules minecraft and _1._20._1 export package ...`）：继承型版本 JSON（安装器生成，带 `inheritsFrom`）不再把原版 client jar 放上 classpath——Forge 的 BootstrapLauncher 依据 `--ignoreList` 与模块层自行装配 SRG 客户端，原版 jar 在场会被当成自动模块 `_1._20._1`，与生成的 `minecraft` 模块导出同样的包。原版启动不受影响； Fabric 场景同样按继承型处理。

# Aurora Launcher v0.6.4（历史）

- **自定义 MC 镜像源**：设置 → 下载源新增「自定义镜像」，填入镜像站地址（BMCLAPI 兼容布局，内置适配 mc.elingfeng.com），版本清单、client jar、assets、libraries、Forge/NeoForge/Fabric 安装器全部走镜像，官方自动兜底；映射规则有单测覆盖。
- 配套自建镜像说明：镜像站用 nginx 磁盘缓存反代 Mojang/Forge 官方源，Forge 老版本（官方 maven 已下架）经 USTC BMCLAPI 节点兜底，每日 cron 从 files.minecraftforge.net 同步版本清单与安装器到本地。
- **修复 Forge/NeoForge 启动即退**：见 0.6.5（0.6.4 期间发布的首个修复版本检测不完整，0.6.5 已改为按 `inheritsFrom` 判定）。
- **修复：安装器卡死不再无限等待**：官方安装器内部网络请求没有超时，弱网下会永远挂在「运行安装器」；现每次尝试限时 15 分钟，超时自动终止并重试，错误信息带回安装器已输出的日志。
- **修复：并发安装互斥**：同一实例同时只允许一个安装任务，重复点击「自动安装」会得到明确提示，不再出现两个安装器同时写同一目录；关闭界面后后台安装器进程也会被终止，不留僵尸 java。
- **改进：安装器库预置**：Forge/NeoForge/Cleanroom 安装前先把 install_profile 声明的全部库经镜像候选（含自定义镜像）下载并做 SHA-1 校验，官方安装器检测到本地文件匹配即跳过自身无重试的下载，弱网安装成功率大幅提升。

# Aurora Launcher v0.6.3（历史）

- **加载器安装全链路重试**：版本 JSON/元数据、安装器下载、整合包文件等 8 处裸请求全部接入统一重试（每地址最多 3 次），修复网络抖动/代理断流导致的安装失败（error decoding response body 不再直接中止）。
- **OptiFine 安装增强（参考 PCL-CE）**：版本列表优先走 BMCLAPI JSON（不再只依赖官网 HTML 反爬解析），失败自动回退官网；官网抓取带 UA/Referer 并重试。
- **二进制反逆向加固**：发布 exe 剥离全部符号（strip=symbols）、fat LTO、单编译单元、panic=abort；源码仓库保持 MIT 开源不变。
- **网络诊断工具**：`python scripts/network_check.py` 一键扫描 GitHub 官方 IP 段可用 IP（本机实测 62/72）与加载器全部下载端点，定位安装失败是网络问题还是程序问题。

# Aurora Launcher v0.6.2（历史）

- 修复：AI 伙伴的 JVM 参数被拆成两个元素（`-Daurora.ai.port` 与端口号分开），JVM 把端口号当主类名导致启动即退（"找不到或无法加载主类 8123"，exit 1）；现已合并为单个 `-Daurora.ai.port=8123`。AI 服务默认开启，这是 v0.6.1 所有实例首次启动失败的原因。
- 修复：所有网络下载（加载器、游戏文件、资源、EasyTier）在传输中途断流（reqwest 报 error decoding response body）时自动重试最多 3 次（4xx 除外），错误信息改为中文说明原因。
- 改进：游戏进程异常退出且全程无输出时，日志给出排查提示（JVM 参数格式、Java 兼容性、内存设置）。
- 樱花主题增强：默认改为内置三源随机轮换（dmoe.cc / paugram / alcy.cc），单源失败自动换下一个；顶栏新增「换一张」按钮，启用背景后无需进设置页即可随机换图。

# Aurora Launcher v0.6.1（历史）

- 实例内容管理：实例管理弹窗改为分页布局，新增 8 个内容页，与原有「设置」页并列，标签显示数量角标。
  - 模组：列出 `mods/` 下的 .jar，可禁用/启用（重命名为 `.jar.disabled`，保留原文件名大小写）与删除。
  - 光影包 / 资源包：列表、删除、从磁盘导入 `.zip`，可直接打开对应目录。
  - 存档：解析 `level.dat` 显示世界名、最后游玩时间与占用空间，可打开或删除。
  - 截图：分批加载缩略图，点击查看大图，支持单张删除。
  - 原理图：列出 `.litematic` / `.schem` / `.schematic` / `.nbt`，支持导入与删除。
  - 服务器：直接读写 `servers.dat`（gzip + NBT），可改名称/地址、设置隐藏、增删条目；保存前自动备份（保留最近 3 份 `servers.dat.aurora-bak-*`）。
  - 配置：编辑 `options.txt` 与 `config/` 下的文本文件（≤1 MB），支持搜索与新建，保存时生成 `*.aurora-bak-*` 备份。
- 安全边界：内容操作按实例根目录做路径规范化校验（拒绝 `..` 与绝对路径）；删除世界/目录需二次确认；配置写入限制在 `options.txt` 与 `config/` 子树。
- 模组元数据：本地读取 jar 内的 `fabric.mod.json` / `quilt.mod.json` / `META-INF/mods.toml` / `mcmod.info`，显示真实名称、版本与加载器标签（不联网，按文件大小与修改时间缓存）。
- 内容搜索与配置编辑：各内容页支持关键字过滤（模组可按名称/ID/版本搜）；配置编辑器切换文件前会提示未保存改动，支持 Ctrl+S 保存。
- 截图预览支持 ←/→ 切换与 Esc 关闭。
- 批量与拖拽：模组支持勾选后批量启用/禁用，可按「启用优先」排序；模组/光影包/资源包/原理图/存档页支持把文件直接拖进面板导入（按扩展名过滤，逐个报告成功与失败）。
- 存档页整合导入/备份：导入世界从设置页移到「存档」页，并改为「导入 / 还原备份」；每个世界可一键备份为 zip（复用整合包的 zip 打包逻辑）。
- 修复：模组启停不再把文件名整体转小写（此前 `JEI-1.20.jar` 会变成 `jei-1.20.jar.disabled`）。

# Aurora Launcher v0.6.0（历史）

- AI 伙伴（实验）：游戏内 Companion 模组（Fabric 1.21.x），自动随玩家进入世界、观察操作过程形成记忆、`#ai` 对话与主动吐槽；单机模式有跟随实体。
- 启动器内置本地回环服务 + OpenAI 兼容 LLM 代理：模组不持有任何密钥，API Key 在启动器内 DPAPI 加密、仅 Rust 侧使用、绝不写日志；实例页一键安装模组，设置页可测试对话。
- 边界声明：「自我意识」为人格设定；伙伴不自动代玩。

# Aurora Launcher v0.5.4（历史）

- 数据目录可自定义（设置页浏览选择）：保存后自动把账户、实例索引、EasyTier/注入器缓存复制到新位置（原件保留），引导配置 settings.json 固定留在默认位置存放指针，下次启动自动定位。
- 与实例存储目录配合：数据目录是根，实例存储目录可进一步指定新实例的位置。

# Aurora Launcher v0.5.3（历史）

- 实例存储目录可选（设置 → 浏览选择），新实例不再固定写入 C 盘 AppData；已有实例路径保持不变。
- 樱花主题安全化：随机图接口可替换为自建/可信来源（https），保留“不受控内容 + IP 暴露”风险提示；背景叠加更深的渐变遮罩；加载失败自动回退默认主题并提示原因，坏缓存同步清理。

# Aurora Launcher v0.5.2（历史）

- 加载器安装全程进度条：安装器下载、MC 本体下载、OptiFine 官网下载、EasyTier 下载流式上报（每 256 KiB），运行安装器与预下载缺失库显示阶段进度；创建实例对话框、实例管理、加载器页三处入口均显示。
- README 精简为只显示当前版本更新内容，历史版本记录移至 RELEASE_NOTES.md。

# Aurora Launcher v0.5.1（历史）

- 加载器安装失败自动恢复：解析 Forge/NeoForge 安装器的失败库清单，从 BMCLAPI / Sponge 仓库 / Maven Central 预下载到实例 libraries，再自动重试安装器（最多 3 次），瞬时坏镜像（如 creeperhost 返回损坏的 trove/mixin）不再导致整个安装中止。
- 坐标解析支持带 classifier 的库；每次尝试日志保留在安装结果里。

# Aurora Launcher v0.5.0（历史）

- 模组/材质/光影/整合包文件下载改为流式并显示实时进度（百分比 + 已下载/总大小），Modrinth 与 CurseForge 均支持。
- 新增联机功能（EasyTier，对齐 PCL-CE 方案）：创建/加入房间、房间码 `网络名#密钥`、虚拟 IP 展示与联机日志；主机固定 10.144.144.1，客人 DHCP 自动取址（已实测分配 10.144.144.2/24）。
- EasyTier 首次使用自动从 GitHub Releases 下载并解包；共享节点可在设置页自定义（官方公共节点 2026-11 已下线，跨网联机需要自建/社区节点）。
- TUN 虚拟网卡需要管理员权限运行启动器。

# Aurora Launcher v0.4.10（历史）

- 自动下载源探测：auto 模式并发探测 Mojang 官方与 BMCLAPI，选响应更快的一边，缓存 10 分钟；启动与所有安装流程共用。
- Forge / NeoForge 安装器、版本元数据与 ensure_vanilla（版本清单/JSON/client jar）接入 BMCLAPI 镜像候选，失败回退官方；NeoForge 镜像去掉 /releases 前缀（实测可下载完整安装器）。
- mirror_url 新增 Forge/NeoForge maven 映射，启动期 library 下载同样受益；Fabric/GitHub/optifine.net/LiteLoader 等未镜像源自动模式直接走官方。
- 设置页“自动”文案更新为“探测最优下载源”。

# Aurora Launcher v0.4.9（历史）

- 创建实例时即可选择加载器，创建完成自动下载官方安装器并执行；失败可重试。
- OptiFine 全自动：解析 optifine.net 官网版本列表，按 `adloadx → downloadx` 官方流程下载，内置反射驱动调用 `optifine.Installer.doInstall` 无头安装到所选实例（已实测生成 1.20.1-OptiFine_HD_U_I6）。
- LiteLoader 按官方元数据直装（≤1.12.2）：versions.json + maven-metadata 解析快照，预下载 launchwrapper/asm/mixin，按官方安装器产物构造 launchwrapper 版本 JSON；官方 md5 已过期，按内容校验放行并记录日志。
- LabyMod 4 为独立启动器且官网反爬：创建后自动打开官方下载页，提示选择实例 game 目录。
- 已知边界：LiteLoader 自动安装未经真实进游戏验证（本机无 Java 8）。

# Aurora Launcher v0.4.8（历史）

- **内置 Aurora 自有 Azure 应用的 Client ID**（ae897ba3-93b3-4998-a4fb-b80bad87b538）。该应用于 2026-10-31 通过 Mojang appID 白名单审核（Mojang Enforcement 邮件确认），微软正版登录开箱即用，不再要求先注册 Azure。
- 设置页 Client ID 留空即用内置 ID；“验证”按钮在留空时检测内置 ID；设置页、环境变量、构建注入三种覆盖方式不变。
- 说明与 README 更新：Client ID 非机密可内置；客户端 Secret 绝不入库（设备码流程不需要）。
- LittleSkin 设备代码流白名单仍未通过（实测仍 invalid_client），密码登录不受影响。

# Aurora Launcher v0.4.7（历史）

- LittleSkin OAuth 授权登录申请 `offline_access`，OAuth 刷新令牌与 Yggdrasil 令牌一起 DPAPI 加密保存。
- Yggdrasil 令牌失效且 `authserver/refresh` 失败时，自动用 OAuth 刷新令牌重新签发 Minecraft 令牌，避免重复扫码；两者都失败才提示重新授权。
- UUID 统一转为无符号形式再请求 `authserver/oauth`，并补充单元测试。
- 设备代码流白名单仍未通过时，授权与刷新接口都会返回 `invalid_client`，界面与 README 保持对应提示。

# Aurora Launcher v0.4.6（历史）

- 设置页 LittleSkin 授权登录新增「LittleSkin 应用管理」与「复制白名单申请」按钮：一键打开 OAuth 应用配置页，或把应用名称、客户端 ID 800、Yggdrasil 权限列表与申请理由复制到剪贴板。
- 说明文字更新为当前状态：回调已配置为 https://open.littleskin.cn/oauth/callback，但设备代码流白名单仍需邮件申请；未通过时接口返回 invalid_client。
- README 记录实测结果，区分“改回调”与“通过白名单”两件事。

# Aurora Launcher v0.4.5（历史）

- 新增 LittleSkin OAuth 授权登录（设备代码流，客户端 ID 800）：浏览器授权并选角色，再用 `authserver/oauth` 换取 Minecraft 令牌，无需密码与客户端 Secret。
- 授权失败会提示可执行原因：未加入设备代码流白名单（回调需设为 https://open.littleskin.cn/oauth/callback 并发送工单）、scope 冲突、授权过期等；初次通过多为测试模式，仅创建者可授权。
- 保留 LittleSkin 账号密码（传统 Yggdrasil）登录作为备选。
- 修复控制台窗口闪现：Java 版本探测、加载器安装器、taskkill 等子进程统一使用 `CREATE_NO_WINDOW`；发布版主程序保持 windows 子系统。
- 不把客户端 Secret 写入仓库或二进制；图中 Secret 已在对话中暴露，建议在 LittleSkin 应用管理页重置。

# Aurora Launcher v0.4.4（历史）

- 新增 LittleSkin 登录（Yggdrasil）：设置页用 LittleSkin 邮箱/密码登录，令牌 DPAPI 保存；启动前先 validate，失效自动 refresh，失败提示重新登录。
- 启动时注入 authlib-injector：从官方接口读取版本与 SHA-256，校验后缓存到应用数据目录，传 `-javaagent` 与 Base64 元数据；接口不可达时使用缓存。
- 多角色账户在设置页选择角色；待选会话 10 分钟过期，令牌不经过前端。
- 账户列表区分“LittleSkin”；启动参数里的启动器版本改为编译期读取，不再硬编码。
- 密码只通过 HTTPS 发送给 littleskin.cn，不保存、不写日志。

# Aurora Launcher v0.4.3（历史）

第三方启动器的微软登录需要**自己注册并通过 Mojang 审核**的 Client ID。本版把这条路径做成可操作的功能，并明确不冒用他人凭据：

- 设置页新增“验证”：检查 Client ID 是否为合法 GUID，并用它请求一次微软设备码，提前发现应用不存在（AADSTS700016）、未启用公共客户端流（7000218/7000215）、权限不足（65001）等问题。
- 设置页新增“Azure 应用注册”“Minecraft 应用审核”按钮；说明文字更新为 Web 平台重定向 `https://www.microsoft.com/link` + 允许公共客户端流 + 审核要求。
- 新增 `docs/mce-review-application.md`：申请前准备、可直接改写的英文申请模板、审核通过后的配置方式、常见拒绝原因。
- 明确产品边界：不内置、不提取、不冒用 PCL2/HMCL 等他人已审核的 Client ID；审核结果只会在完整登录拉取档案时体现，验证按钮不冒充审核结果。

# Aurora Launcher v0.4.2（历史）

参照 lmaml 教程第二章《微软 OAuth 登录》补齐设备码流程的细节：

- 设备码请求带 `?mkt=zh-CN` 与 `Accept-Language: zh-CN`，微软返回中文提示与本地化错误描述。
- 设备码接口失败时按 AADSTS 错误码给出可执行建议：应用不存在（700016）、未启用公共客户端流（7000218/7000215）、权限不足（700005）、未过 Minecraft 应用审核（HTTP 404，附 aka.ms/mce-reviewappid）。
- 轮询结果区分终态（`pending`/`slow_down` 之外全部停止自动轮询）：过期、拒绝、设备码被复用、Client ID 无效都有独立状态与中文提示，不再无限轮询已被消耗的设备码。
- 无游戏所有权/无许可证时返回 `no_license` 状态并在设置页显示“打开 Minecraft 商店”按钮（对齐教程中的商店跳转）。
- 支持微软返回的 `verification_uri_complete`，有则直接打开带代码的登录链接。
- README 补充 Azure 注册要点：账户类型、Web 平台重定向 `https://www.microsoft.com/link`、允许公共客户端流、品牌信息必填与审核表单。

# Aurora Launcher v0.4.1（历史）

- 微软登录修正：MC 令牌过期时间、所有权检查、XErr 映射、uhs 校验、access token DPAPI 加密。
- 设备码自动打开浏览器、复制代码、自动轮询与 slow_down/过期处理。
- 构建时可通过 `AURORA_MS_CLIENT_ID` 注入 Client ID；仍不内置第三方 ID。
- Worker 支持 `/aurora` 路径前缀，预置 `qlmtest.dpdns.org/aurora/*` 路由（未部署）。

# Aurora Launcher v0.4.0（历史）

## 核心更新

- 真正启动 Minecraft：版本继承、client/libraries/assets 下载、natives 解压、classpath/参数、Java 选择、进程启动、实时日志与停止。
- 已用本机 1.20.1、1.21.1 与 Fabric 1.20.1 实测启动；Fabric 自动安装生成 `fabric-loader-0.16.0-1.20.1` 并可启动。
- 镜像下载：官方 / BMCLAPI / 自动；BMCLAPI 主机映射与低并发。
- 共享游戏目录：只复用只读 assets/libraries/vanilla 版本，实例 mods/saves/config 仍隔离。
- 加载器自动安装：Fabric、Legacy Fabric、Forge、NeoForge、Cleanroom；OptiFine、LabyMod、LiteLoader 手动导入。
- 微软设备码登录（需自己的 Azure Client ID）与离线账户；刷新令牌 DPAPI 加密。
- `.mrpack` / CurseForge zip 导入、世界导入、`.mrpack` 导出。
- Windows 签名脚本（PFX 或证书 thumbprint）与 CI 可选签名。
- Cloudflare Worker 锁区网关模板（按 CF-IPCountry 拦截并代理资产）。

## 安全

- CurseForge 密钥与微软刷新令牌均 DPAPI 保存，不写入日志或前端。
- 下载仅 HTTPS 与来源白名单，校验哈希/大小，临时文件原子替换。
- 不内置任何第三方 Azure Client ID；不代管云账号或签名证书。

## 已知限制

- 微软登录未配置 Client ID 时只支持离线账户。
- 服务端锁区未部署；GitHub Release 资产本身仍公开。
- 本机签名为自签名证书，仅本机信任。
- OptiFine/LabyMod/LiteLoader 没有可靠无头安装接口。
- 安装包未配置正式证书时不会签名，可能出现 SmartScreen 提示。
