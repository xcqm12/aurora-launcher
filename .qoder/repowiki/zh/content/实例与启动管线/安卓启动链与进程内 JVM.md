# 安卓启动链与进程内 JVM


**本文档引用的文件**

- [android_boot.rs](../../src-tauri/src/android_boot.rs)
- [android_gl.rs](../../src-tauri/src/android_gl.rs)
- [android_renderer.rs](../../src-tauri/src/android_renderer.rs)
- [handoff.rs](../../src-tauri/src/handoff.rs)
- [picker.rs](../../src-tauri/src/picker.rs)
- [device.rs](../../src-tauri/src/device.rs)
- [lib.rs](../../src-tauri/src/lib.rs)



## 目录

1. [引言](#引言)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [渲染档位预设](#渲染档位预设)
5. [架构总览](#架构总览)
6. [详细组件分析](#详细组件分析)
7. [依赖关系分析](#依赖关系分析)
8. [性能与风险](#性能与风险)
9. [故障排查指南](#故障排查指南)
10. [真机证据与路线定调](#真机证据与路线定调)
11. [64 位真机跑到的位置（2026-12-31）](#64-位真机跑到的位置2026-12-31)
12. [窗口层自研设计（SDL 路线的量与不量）](#窗口层自研设计sdl-路线的量与不量)
13. [纯自研线与衍生产品不混用](#纯自研线与衍生产品不混用)
14. [结论](#结论)

## 引言

这一组代码负责 Aurora 启动器在 Android 上的两个关键流程：

- **实例导出并交给外部运行层**。Aurora 不直接捆绑 GPL 的安卓 Minecraft 运行层，而是把实例打包成 `.mrpack`，用 `FileProvider` 生成 `content://` 链接，再交给系统选择 FCL、Zalith 或 Amethyst 来导入。
- **同一进程内拉起游戏 JVM**。桌面端通过子进程管线启动 Java；Android 端则尝试把已有的 `javaHome` 初始化到当前进程，再在 EGL 已经 current 的 Surface 线程上，用 URLClassLoader 加载真 classpath、反射调用主类 `main`，并把每个阶段的结果按顺序记录下来。

前者解决“怎么交出去”，后者回答“如果进程内这条路上还能走哪几步”。两者都共享 Android JNI 工具与异常清理习惯，并且都在缺少 Java 上下文时给出可操作的失败信息。

[本节为概念说明，不涉及具体实现细节引用]

## 项目结构

六个 Rust 源文件分别承担不同职责：

| 文件 | 职责 | 运行平台条件 |
| --- | --- | --- |
| [android_boot.rs](../../src-tauri/src/android_boot.rs) | 构建 `AndroidPlan`、准备 classpath、匹配目标 Java 对应的内置运行层、选择渲染档位、进入 Surface 线程执行六阶段 Java 自检 | Android 侧实际排队；非 Android 只返回计划 |
| [android_renderer.rs](../../src-tauri/src/android_renderer.rs) | 按窗口后端与 ABI 求解 Mesa / ANGLE / GL4ES 等渲染后端档位，产出 env、props、found、missing 与可供 `java.library.path` 追加的目录 | Android |
| [android_gl.rs](../../src-tauri/src/android_gl.rs) | 从 Kotlin `Surface` 取出 `ANativeWindow`，自己创建 EGL Display / Config / Context / Surface，执行探测帧；当前 thread 已 current 后调用 `boot_on_surface` 中的工作函数 | Android |
| [handoff.rs](../../src-tauri/src/handoff.rs) | 把实例导出为 `.mrpack`，构造 FileProvider URI 和 `ACTION_VIEW` Intent，探测可用目标，写 MediaStore 下载目录，组装结果 | Android |
| [picker.rs](../../src-tauri/src/picker.rs) | rfd 对话框封装；Android 上整个模块退化为空结果，由其他路径接管 | 全部平台 |
| [device.rs](../../src-tauri/src/device.rs) | 采集 ABI、API 级别、GPU 线索、内存与线程数，并在应用私有目录里执行可执行探针与 dlopen 探针 | Android 提供完整探针；非 Android 返回最小数据 |
| [lib.rs](../../src-tauri/src/lib.rs) | 声明上述 `mod` 入口，并注册 `android_runtime_status` / `android_runtime_install` / `android_runtime_selftest` / `android_gl_probe` 等 Tauri 命令 | 全部平台 |

```mermaid
graph TB
    subgraph "Android 入口"
        Kotlin["Kotlin Activity<br/>SurfaceHolder.Callback"]
        Native["Rust ndk-context<br/>JavaVM + Application Context"]
    end

    subgraph "图形探测"
        EGL["EGL 初始化解耦候选"]
        GL["GLES 能力与扩展统计"]
        Current["eglMakeCurrent 后的队列"]
    end

    subgraph "进程内 JVM"
        Plan["AndroidPlan 与 classpath"]
        Renderer["WindowBackend → 渲染档位"]
        Loader["URLClassLoader"]
        Main["反射 main(String[])"]
        Stages["①～⑥ 阶段日志"]
    end

    subgraph "交接"
        Pack[".mrpack 导出"]
        Provider["FileProvider content://"]
        Intent["ACTION_VIEW + PackageManager"]
        MediaStore["MediaStore Download/Aurora"]
    end

    subgraph "设备"
        ExecProbe["chmod + exec 探针"]
        DlProbe["dlopen libz 探针"]
        SysProp["bionic 属性读取"]
    end

    Kotlin --> Native
    Native --> EGL
    EGL --> GL
    GL --> Current
    Current --> Plan
    Plan --> Renderer
    Renderer --> Loader
    Loader --> Main
    Main --> Stages

    Pack --> Provider
    Provider --> Intent
    Intent --> MediaStore
    MediaStore --> MediaStore

    ExecProbe --> SysProp
    DlProbe --> SysProp
```

**图表来源**

- [android_gl.rs:300-440](../../src-tauri/src/android_gl.rs#L300-L440)
- [android_boot.rs:1-220](../../src-tauri/src/android_boot.rs#L1-L220)
- [android_renderer.rs:200-430](../../src-tauri/src/android_renderer.rs#L200-L430)
- [handoff.rs:20-190](../../src-tauri/src/handoff.rs#L20-L190)
- [device.rs:1-180](../../src-tauri/src/device.rs#L1-L180)

**章节来源**

- [android_boot.rs:1-60](../../src-tauri/src/android_boot.rs#L1-L60)
- [android_gl.rs:1-30](../../src-tauri/src/android_gl.rs#L1-L30)
- [android_renderer.rs:1-30](../../src-tauri/src/android_renderer.rs#L1-L30)
- [lib.rs:1-25](../../src-tauri/src/lib.rs#L1-L25)
- [handoff.rs:1-40](../../src-tauri/src/handoff.rs#L1-L40)
- [picker.rs:1-15](../../src-tauri/src/picker.rs#L1-L15)
- [device.rs:1-20](../../src-tauri/src/device.rs#L1-L20)

## 核心组件

### AndroidPlan 与进程内启动前提

进程内启动的第一步不是直接起 JVM，而是算出本次启动需要的完整计划。计划包含客户端 jar、classpath、缺失库列表、原生包目录、JVM 临时目录（`tmp_dir`，见「64 位真机跑到的位置」）、主类名、所需最低 Java 版本和真实游戏参数。它同时充当“还没装完”和“能继续走”的分水岭：

1. 计算 plan 失败时，`BootAttempt` 停在“计划”阶段。
2. 把客户端 jar 放在 classpath 最前面，其余 jar 跟随其后。
3. 如果最终 classpath 为空，说明 jar 未安装完成，提示用户回到安装包页面。
4. 桌面端在这里直接退出，明确说明走子进程管线。
5. Android 端才真正进入 `boot_android`。

JVM 实例只能有一个。进程内先 `ensure_jvm`，得到之后才能查询 `java.version`，也才能在后续附加线程时用同一个虚拟机。Java 主版本不满足要求时不能自动换 JVM，因为一个进程中只能存在一个 JVM，只能通过重启启动器来重置。

**章节来源**

- [android_boot.rs:61-160](../../src-tauri/src/android_boot.rs#L61-L160)

### Surface 线程与 EGL current 约束

Minecraft 使用的 LWJGL EGL 后端需要 OpenGL 上下文与调用线程绑定。Android 的 `GLSurfaceView` 会把渲染线程交给框架管理，但这里反而要反其道而行：从 Activity 拿到 `Surface`，转入 native，自己在独立线程里创建 EGL 上下文。

`android_gl` 模块的核心约定是：

- `surfaceCreated` 中只做三件事：从 Surface 取 `ANativeWindow`、建立退出信号、启动名为 `aurora-gl` 的线程。
- 真正的 EGL 初始化、配置选择、上下文创建都在该线程上完成。
- `eglMakeCurrent` 成功之前不能开始真正的游戏逻辑。
- Surface 销毁时会置位停止标志，线程循环检查它并在适当时机释放上下文。
- `report` 和 `pending_job` 由渲染线程独占写入，命令侧通过 Android 命令接口读取。

这种模型的成本是：一旦游戏 `main` 同步跑起来，Surface 线程会一直被占用，直到进程退出。这是当前实现的硬约束，而不是可以忽略的性能问题。

**章节来源**

- [android_gl.rs:300-360](../../src-tauri/src/android_gl.rs#L300-L360)
- [android_gl.rs:380-480](../../src-tauri/src/android_gl.rs#L380-L480)

### 六阶段 Java 自检

真正的反射启动在 Surface 线程上执行，返回值是一串以 “→” 连接的人工可读阶段描述。每一步失败都会立即返回，但之前的阶段仍保留在字符串中。这六个阶段是理解“这次到底卡在哪”的主线：

| 阶段 | 动作 | 典型失败原因 |
| --- | --- | --- |
| ① 附加线程 | 把当前 Surface 线程 attach 到已有 JVM | 已在别的线程附加，或 JVM 处于损坏状态 |
| ② 系统属性 | 逐条 `System.setProperty` | 属性名/值非法，JNI 抛出的 Java 异常 |
| ③ 类加载器 | `URLClassLoader.newInstance(file://... URL[])` | URL 转换失败、jar 不可读或已是无效归档 |
| ④ 主类 | `Class.forName(mainClass, false, loader)` | 主类不在 classpath、重复命中父类加载器 |
| ⑤ main 方法 | 查找 `main(String[])` | 方法签名错写成 `String.class`、类里没有 `main` |
| ⑥ 调用 | 以 `Object[]` 包裹 `String[]` 调用 `invoke` | 静态初始化失败、参数数组格式错误、主类抛出 |

其中几个细节非常关键：

- `forName` 的 initialize 参数传 `false`，以便把“类能否找到”和“静态初始化会不会炸”分开。
- 找到类后还会对比类加载器是否就是自己创建的 `URLClassLoader`，避免命中系统加载器里的同名残留。
- 找 `main` 时必须传 `String[].class` 描述符 `[Ljava/lang/String;`，否则会收到看起来像“游戏没有 main”的错误。
- `invoke` 的第二个参数必须是包含一个 `String[]` 的 `Object[]`，否则变长参数会被摊开并报参数个数错误。
- 反射调用的外层通常是 `InvocationTargetException`，因此必须取 cause 链。

```mermaid
flowchart TD
    Start(["Surface 线程任务"]) --> Attach["① attach_current_thread"]
    Attach --> Prop["② 设置系统属性"]
    Prop --> Loader["③ URLClassLoader.newInstance"]
    Loader --> ForName["④ Class.forName 主类"]
    ForName --> FindMain["⑤ getMethod main(String[])"]
    FindMain --> Invoke["⑥ Object[] 包裹 String[] 调用 invoke"]
    Invoke --> Done(["按顺序拼接阶段描述"])

    Attach -->|失败| FailAttach["返回已走过的阶段加错误"]
    Prop -->|失败| FailProp["返回已走过的阶段加错误"]
    Loader -->|失败| FailLoader["返回已走过的阶段加错误"]
    ForName -->|失败| FailForName["返回已走过的阶段加错误"]
    FindMain -->|失败| FailFindMain["返回已走过的阶段加错误"]
    Invoke -->|失败| FailInvoke["返回已走过的阶段加错误"]
```

**图表来源**

- [android_boot.rs:225-440](../../src-tauri/src/android_boot.rs#L225-L440)

### URLClassLoader 与路径编码

进程内的 JVM 无法再用命令行 `-cp`，只能动态建加载器。实现走的是 `java/io/File → toURI → toURL` 全链路：

1. 为每个 jar 创建 `java.lang.String`。
2. 调用 `new File(path)`。
3. 调用 `File.toURI()`。
4. 调用 `URI.toURL()`。
5. 写入 URL 数组。
6. 使用 `URLClassLoader.newInstance(urls)` 创建加载器。

注释明确指出：如果直接拼接 `file://` 字符串，路径中的百分号会被当作 URL 转义处理，带中文或空格的实例目录可能导致加载到错误文件，而报错又只会说找不到类。此外，工厂方法返回类型声明为 `URLClassLoader`，写成更基类的 `ClassLoader` 在 ART 上会触发 `NoSuchMethodError`，这也是 API 契约的一部分。

**章节来源**

- [android_boot.rs:460-535](../../src-tauri/src/android_boot.rs#L460-L535)

### 共享目录交接

handoff 的目标不是把 GPL 运行层塞进 APK，而是把 `.mrpack` 交给用户已经安装的运行层。流程包括：

1. 使用 App 缓存目录下的 `handoff` 子目录。
2. 用实例名生成 slug，只保留字母数字以及 `-_.`，连续非法字符压缩成一个下划线，首尾下划线与点被修剪，结果为空时使用 `aurora-instance`。
3. 把实例导出为 `.mrpack`。
4. 通过 FileProvider 构造 `content://` URI，authority 形如 `${applicationId}.fileprovider`。
5. 对三种 MIME 逐个探测可用活动数量：Modrinth 官方类型、历史别名和 `application/zip`。
6. 始终尝试把包写一份到 `Download/Aurora/`，让不支持 `content://` 的选择页也能看到。
7. 若确实无目标且探测正常，返回“尚未有运行层”的结果；若探测本身失败，则把 `ACTION_VIEW` 直接交给系统，由其决定报 `ActivityNotFoundException` 还是弹出真实选择器。
8. 有人接时才使用 `Intent.createChooser` 显示统一选择面板。

MediaStore 写入需要注意若干平台陷阱：

- SDK_INT < 29 不支持该路径。
- `_display_name` 配合相对路径 `Download/Aurora/`，单独给子目录会落到存储根。
- 不填 `mime_type`，否则 MediaProvider 可能把 `我的新世界.mrpack` 改为 `我的新世界.mrpack.zip`，导致运行层按 `.mrpack` 后缀过滤不到。
- `ContentValues.put` 返回 void，描述符不能用 `Z`。
- 写入用的是 `openOutputStream(Uri, mode)` 返回的 `OutputStream`，不是 `ParcelFileDescriptor`。
- 大文件采用 512 KiB 分块写入，减少单次 JNI 数据复制压力。

**章节来源**

- [handoff.rs:20-190](../../src-tauri/src/handoff.rs#L20-L190)
- [handoff.rs:200-430](../../src-tauri/src/handoff.rs#L200-L430)
- [handoff.rs:430-775](../../src-tauri/src/handoff.rs#L430-L775)

### 系统选择器降级

picker 模块是一个典型的两态适配：

- 非 Android 使用 rfd，支持单选、多选、选文件夹与保存对话框。
- Android 上由于 `rfd` crate 没有 `aarch64-linux-android` 的实现，所有选择函数直接返回空结果。

这意味着安卓上凡是调用 picker 的入口都必须走“系统文件选择器 + 字节上传”的替代路径，而不是假设能从回调取到本地磁盘路径。Picker 在这里扮演的是“不会静默回退到假路径”的安全护栏。

**章节来源**

- [picker.rs:1-72](../../src-tauri/src/picker.rs#L1-L72)

### 设备探测

`DeviceProbe` 收集机器事实，并不承诺“这台能跑 Minecraft”。它至少输出：

- 是否运行于 Android。
- ABI 标签。
- 指针宽度。
- Android API 级别。
- 机型与 GPU 线索。
- 总内存近似值。
- CPU 核数。
- SELinux 模式。
- exec_ok 与 dlopen_ok 两条可执行探针结果。

exec 探针会写一个 shell 脚本、尝试 chmod 755、调用 `std::process::Command`，并根据返回码、NUL 输出、`PermissionDenied`、`InvalidData`、`NotFound` 区分“可执行目录被 W^X / SELinux 拦截”、“内核 ELF loader 不可用”和“找不到解释器”。

dlopen 探针从 64 位或 32 位系统库中选择 libz，复制到应用缓存目录后用原生 `dlopen` 打开，再解析 `uncompress` 符号。这样把“能不能 exec”和“linker 是否允许从数据目录加载共享库”分成两次探测——前者影响 shell 式执行，后者影响 `libjli` 加 `JLI_Launch` 的进程内路线。

Linux 32 位 bionic 中 LP32 的全局 dlopen 标志与 LP64 不同，源码中显式实现了按指针宽度分支的 flag 常量，并用测试覆盖。

GPU 线索优先读 `/sys/class/kgsl/kgsl-3d0/gpu_model` 或 mali 路径；都没有时退回 `ro.soc.model`、`ro.hardware`，都拿不到时报告 `unknown`。这些信息会影响 Android 渲染驱动与 GL4ES/ANGLE 的选择。

**章节来源**

- [device.rs:1-140](../../src-tauri/src/device.rs#L1-L140)
- [device.rs:140-260](../../src-tauri/src/device.rs#L140-L260)
- [device.rs:260-456](../../src-tauri/src/device.rs#L260-L456)

## 渲染档位预设

这部分是 Android 进程内启动链新加入的一环：在 JVM 启动前，根据 JAR 清单推导窗口后端、按 ABI 求出一套可用的 Mesa / ANGLE / GL4ES 渲染后端，把环境变数和 `-Dorg.lwjgl.*.libname` 属性下发给 Java。

### 设计原则：表不是移植代码

`android_renderer` 模块被刻意写成“数据表，不是移植代码”。上游（FCL / Zalith / Amethyst）的做法是“换渲染后端 = 换一组 `-Dorg.lwjgl.*.libname` 属性 + 一组环境变量 + 一个能被 dlopen 到的 `.so`，游戏本体一个字节都不改”，这套约定可以直接复用。本仓库维护 MIT，而上游是 GPL-3.0 / LGPL-3.0，所以共享的只有协议事实：LWJGL 的配置属性名、Mesa 的 `MESA_*` / `GALLIUM_DRIVER`、ANGLE 的 `libEGL_angle.so` 这类 soname 和清单路径。

表中每一个 soname 都是实测出来的，来源是 Termux main 的 `mesa 26.3.3`、`libglvnd 1.7.1`、`angle-android 2.1.24923`、`mesa-vulkan-icd-*`、`vulkan-loader-android 30`、`openal-soft 1.25.2` 这几个 deb 的文件清单，不是照抄别家的字符串。

### 窗口后端来自版本 JAR 清单

`WindowBackend` 只有两档：GLFW 与 SDL。判据来自实测的版本 JSON —— 26.3-snapshot-3 及以前列的是 `org.lwjgl:lwjgl-glfw`，MC 26.4 起换成 `org.lwjgl:lwjgl-sdl`。注意这不是对 GPU 能力的判断：窗口层换家才是真正的停步点。两个名字都认不出时按覆盖面更广的 GLFW 处理，猜错的代价只是多报一次“缺 SDL”。

| 入口片段 | 判定结果 |
| --- | --- |
| `lwjgl-sdl` / `lwjgl3-sdl` | `Sdl` |
| `lwjgl-glfw` | `Glfw` |
| 均未出现 | `Glfw`（兜底，代价是可能多出“缺 SDL”告警） |

这一点非常重要：26.4+ 上 `WindowBackend::Sdl` 会让任何一档都因为 `sdl_ready == false` 而被拒绝，此时 `select` 返回 `None`，调用方会把“探了几档、各缺几项”原样贴给用户，而不是用一个默认档位掩盖真实的限制。

### 六个档位的含义与取舍

| id | label | gl | egl | needs 要点 | sdl_ready | 使用场景 |
| --- | --- | --- | --- | --- | --- | --- |
| zink | Mesa Zink（桌面 GL→Vulkan，走 glvnd 分发） | `libGL.so` | `libEGL.so` | glvnd dispatch、GLX、EGL_mesa、`zink_dri.so`、`50_mesa.json` | false | 有 Mesa/Zink 的设备首选，可随仓库分发 |
| turnip | Mesa Zink + Turnip（高通 Adreno 的 Vulkan ICD） | `libGL.so` | `libEGL.so` | zink 全套 + `libvulkan.so` + `libvulkan_freedreno.so` + freedreno ICD 清单 | false | 高通 Adreno，仅 64 位验证过 |
| llvmpipe | Mesa Zink + lavapipe（CPU 兜底） | `libGL.so` | `libEGL.so` | zink 全套 + `libvulkan_lvp.so` + lvp ICD 清单 | false | 无 GPU 加速时只够验证渲染链通不通 |
| angle | ANGLE（GLES-on-Vulkan，仅覆盖 opengles 绑定） | 空 | `libEGL_angle.so` | `libEGL_angle.so` + `libGLESv2_angle.so` | false | 单用不够，需搭配 GL4ES / MobileGlues 之类的翻译层 |
| system-gles | 系统 GLES 直通（不装翻译层） | 空 | 空 | 无 | false | 什么都不覆盖，纯粹为了让启动日志把缺哪个符号报清楚 |
| gl4es | GL4ES（桌面 GL→GLES 翻译层） | `libgl4es_114.so` | `libEGL.so` | `libgl4es_114.so` + `libEGL.so` | false | 自备 .so 到运行层 `lib/` 下即可 |

注意这几条边界：

- GL4ES 在 Termux main 中不存在包，仓库也不分发别家编译产物，只能由用户自己放进运行层目录。
- Angle 只提供 GLES 层，而 MC 桌面版要的是 `org.lwjgl.opengl`（桌面 GL 入口点），所以这一档单独用不起来。
- `system-gles` 的 `needs` 为空，因此 `usable` 恒为 true——它的价值是让游戏自己报缺哪个符号。
- 现在没有任何一档标记 `sdl_ready`，所以 26.4+ 下 `pick(backend=Sdl)` 一定返回 `None`；这是行为上的真实边界。

### 求解链路：prefix → locate → resolve → evaluate → pick

```mermaid
flowchart LR
    A["from_jars(classpath)"] --> B["WindowBackend"]
    B --> C["prefix_roots(store, termux_prefix)"]
    C --> D["evaluate(PROFILES, abi)"]
    D --> E{"forced != auto?"}
    E -->|是| F["按 id 精确匹配（即使不可用也要返回）"]
    E -->|否| G["筛选 usable 且满足窗口层需求的第一档"]
    G --> H{"能找到?"}
    H -->|是| I["Selection{chosen, summary 行}"]
    H -->|否| J["summary 列出每档缺几项"]
```

`prefix_roots` 的顺序是经过刻意安排的：`store/renderer` 排在前头，Termux `$PREFIX` 排在后面。理由很简单——`libGL.so` 谁在前面就用谁，随运行层一起分发的那份版本可控，不该被机器上任意一份 Termux mesa 顶掉。当 store 为空时不会往列表里塞空路径，只剩一条 Termux 前缀。

`locate` 对每个 `needs` 模板做 `{abi}` 展开后再逐目录查找，命中时记住的是**根目录**而不是命中的文件本身——因为 `{prefix}` 要被展开成根目录，如果把文件路径当成 prefix 会拼出类似 `.../lib/libGL.so/lib/dri` 的畸形路径。模板中的 `{prefix}` 与 `{abi}` 都在 `expand` 里做一次替换，确保 `GLIBGL_DRIVERS_PATH` 指向的是正确的 driver 目录而非上层目录。

`resolve` 依次做三件事：遍历 `needs` 记录命中与缺失、单独查 `org.lwjgl.opengl.libname` 与 `org.lwjgl.egl.libname` 对应的 `lib/<soname>`（空串跳过）、最后按 `hit_root → roots.first() → "/"` 的顺序推演出 env 与 props 用到的根。只要 `missing` 非空就说明该档不可用，note 里会带上“缺 N 项：xxx”的明细。

`evaluate` 把所有 Profile 解出来并按 `!usable` 排序——可用的排前面，彼此之间保持表内优先级顺序。这正是“列表顺序就是回退顺序”的统一写法。

`pick` 接受一个 `forced` 参数：`auto` 等价于“表里第一个可用且能顶住这个窗口后端的”，指定 id 时**即使不可用也会返回**，这是为了让用户手工选择的档位仍然能拿到详细的失败原因。

### 命中前后的传播链路

`boot_android` 里的顺序决定了“什么东西在 JVM 启动之前就已经落地”：

1. 从 `plan.required_java` 挑运行层：`26.4.1 要 Java 25，老版本要 21，两份可以并存`。
2. 用 `runtime_root(app) + abi` 求 `renderer`；abi 拿不到（比如 x86 手机）直接 `None`，调用方在消息里补一句“本机架构不是 aarch64/arm，没有对应的渲染预设”。
3. 取 `chosen`：`selected.chosen` 为 None 时整块 env/props 都不会下发。
4. 先填充 `extra_dirs`：ABI 合法时取 `system_dirs(abi)`，再把命中项 `.so` 所在目录追加进去——Termux 形状下的 `<prefix>/lib` 要进 `java.library.path`，Mesa 兄弟依赖（`libgallium-*.so` 那一堆）正是靠 linker 在同一目录里找到的。
5. 算 `sys_props` 清单：**纯字符串逻辑，主机上就能测**；JNI 那侧只负责逐条 `setProperty`。固定下发的有三条——`org.lwjgl.librarypath` 指向 `plan.natives_dir`、`java.library.path` 用 `library_path(plan.natives_dir, &extra_dirs)` 拼装、`org.lwjgl.util.Debug=true`；随后把 `chosen.props` 合并进去。
6. 记录 `renderer_note`：“命中那一档的来路”或“本机架构不是 aarch64/arm，没有对应的渲染预设”。
7. **把命中详情拼进 `out.detail`，不挤进度卡片那行**。
8. `ensure_jvm`、解压 natives、比较 Java 主版本。
9. 把工作闭包交给 `android_gl::boot_on_surface`，成功后把阶段文本追加到 `detail` 末尾。

注释给出了为什么必须在起 JVM 之前就设好的理由：Mesa 那些变量是运行时 `getenv` 的，等 Java 侧跑起来再设就晚了；`LD_LIBRARY_PATH` 更特殊——linker 在进程启动时就缓存过了，运行期改了没用，所以库的位置只能走 `-D` 属性，见 `android_runtime` 模块头。

`system_dirs(abi)` 追加的是系统分区里那批图形库所在的目录。`java.library.path` 只管 `System.loadLibrary` 找得到 `liblwjgl.so` 这一层，Mesa / ANGLE 自己的兄弟依赖（`libGL.so` 拉 `libgallium-*.so`）走的是 linker，所以把 `/system` 与 `/vendor` 的库目录连同 `egl` 子目录一起递过去。按 ABI 分是因为 32 位机器的系统库在 `/system/lib`，写 `lib64` 等于没加：`aarch64` 追加 `/system/lib64`、`/vendor/lib64`、`/system/lib64/egl`，其它 ABI 追加 `/system/lib`、`/vendor/lib`、`/system/lib/egl`。不按 SDK 分档，因为目录不存在时 linker 直接跳过，多带几条没有代价。

`library_path(store, extra)` 的作用是**追加而不是替换**：Termux 的 `$PREFIX/lib` 和系统目录都得在里面，覆盖写法会让 Mesa 找不到自己的 `libgallium`。结果先放 store，再 extend extra，最后 `dedup` 去重并按 `:` 连接——linker 是按顺序找第一个的，所以顺序同样重要。

### 缺项写实例日志的行为

`BootAttempt.stage` 只有在计划阶段、classpath 为空、Java Home 找不到、`ensure_jvm` 失败和 Surface 起不来时才会更新。命中渲染档位后的行为是：

- `message` 里带上“已排队：classpath …、游戏参数 …、mainClass …；运行时 Java X 低于 Y……；Mesa 渲染档位……”一段；
- `out.detail` 里追加“{} 渲染档位 {label}：{note}”，其中 note 来自 `Resolution.note`，即“备注｜缺 N 项：xxx”或原版备注；
- Surface 成功时，又把六阶段的阶段文本以空格拼接追加进 `detail`。

这意味着**“本机架构没有对应预设”“这一档缺哪几项”“六阶段每条属性都打 ✓ 还是 ✗”**全部落在 `detail`（实例日志）里，不会污染进度卡片那行提示。上游看的是“这档能到哪个版本、在这台机器上差什么”，属于值得留着回看的诊断信息。

```mermaid
flowchart TD
    Plan["AndroidPlan<br/>plan.required_java"] --> Rm["installed_java_home(required_java)"]
    Rm --> Be["WindowBackend.from_jars(classpath + missing_natives)"]
    Be --> Sel["select(root, abi, backend)"]
    Sel --> Hit{"chosen 非空?"}
    Hit -->|"是"| Env["set_env(key,val) × 命中档 env"]
    Env --> Extra["extra_dirs += system_dirs(abi) + found(.so) 父目录"]
    Extra --> Props["sys_props += org.lwjgl.librarypath / java.library.path / Debug"]
    Props --> MoreProps["合并 chosen.props（org.lwjgl.*.libname 等）"]
    MoreProps --> Detail["out.detail 追加「渲染档位 label」+ note"]
    Detail --> Boot["ensure_jvm → unpack_android_natives"]
    Boot --> Surface["boot_on_surface(六阶段闭包)"]
    Surface --> Ok["ok=true，阶段文本追加 detail"]
    Hit -->|"否"| Note["renderer_note 写进 message：无对应预设"]
    Note --> Boot
```

**图表来源**

- [android_boot.rs:120-220](../../src-tauri/src/android_boot.rs#L120-L220)
- [android_renderer.rs:260-430](../../src-tauri/src/android_renderer.rs#L260-L430)
- [android_renderer.rs:396-424](../../src-tauri/src/android_renderer.rs#L396-L424)

**章节来源**

- [android_renderer.rs:1-30](../../src-tauri/src/android_renderer.rs#L1-L30)
- [android_renderer.rs:30-190](../../src-tauri/src/android_renderer.rs#L30-L190)
- [android_renderer.rs:190-430](../../src-tauri/src/android_renderer.rs#L190-L430)
- [android_renderer.rs:396-424](../../src-tauri/src/android_renderer.rs#L396-L424)
- [android_renderer.rs:600-664](../../src-tauri/src/android_renderer.rs#L600-L664)

## 架构总览

下图展示一次完整的 Android 自检到进程内启动的时序。注意命令调用是异步落库式的：排队的结果不能通过 `attempt` 的直接返回值获取，必须由前端读取上次结果。

```mermaid
sequenceDiagram
    participant UI as "Tauri 命令"
    participant Boot as "android_boot"
    participant Runtime as "android_runtime"
    participant Renderer as "android_renderer"
    participant GL as "android_gl"
    participant Jvm as "JVM 线程"
    participant Stage as "反射启动六阶段"

    UI->>Boot: attempt(app, ctx)
    Boot->>Runtime: 推导 AndroidPlan
    alt 非 Android
        Boot-->>UI: 只带回计划
    else Android
        Boot->>Runtime: installed_java_home(required_java)
        Runtime-->>Boot: javaHome
        Boot->>Renderer: from_jars(classpath + missing_natives)
        Renderer-->>Boot: WindowBackend
        Boot->>Runtime: runtime_root + abi
        Boot->>Renderer: select(root, abi, backend)
        Renderer-->>Boot: Selection{chosen?, line}
        Boot->>Boot: set_env + sys_props 提前注入
        Boot->>Runtime: ensure_jvm(javaHome)
        Runtime-->>Boot: 已有或新建 JVM
        Boot->>GL: boot_on_surface(任务闭包)
        Note over GL,Jvm: 等待 EGL 已 current 的表面线程
        GL->>Jvm: 在该线程执行任务闭包
        Jvm->>Stage: attach_current_thread
        Stage->>Jvm: setProperty
        Stage->>Jvm: URLClassLoader.newInstance
        Stage->>Jvm: Class.forName(mainClass)
        Stage->>Jvm: getMethod main
        Stage->>Jvm: invoke(Object, String[])
        Stage-->>Jvm: 阶段描述字符串
        Jvm-->>GL: 阶段描述
        GL-->>Boot: last_result()
        Boot-->>UI: ok + stage + message + detail
    end
```

**图表来源**

- [android_boot.rs:80-220](../../src-tauri/src/android_boot.rs#L80-L220)
- [android_gl.rs:300-370](../../src-tauri/src/android_gl.rs#L300-L370)
- [android_renderer.rs:260-395](../../src-tauri/src/android_renderer.rs#L260-L395)

**章节来源**

- [android_boot.rs:80-220](../../src-tauri/src/android_boot.rs#L80-L220)
- [android_gl.rs:300-370](../../src-tauri/src/android_gl.rs#L300-L370)
- [lib.rs:7009-7040](../../src-tauri/src/lib.rs#L7009-L7040)

## 详细组件分析

### AndroidBoot：计划、运行层、渲染档与表面线程交接

`AndroidBoot` 并不是单纯地把 Java 程序启动起来，而是把问题拆解为“有没有计划”“能不能找到 JVM”“Surface 能不能 current”“反射链哪一段断了”。

它的判断顺序是：

1. 生成 `AndroidPlan`。
2. 拼装类路径，把客户端 jar 前置。
3. 检测缺失 jar 数量并给出补装提示。
4. 桌面端立即返回，避免误解进程内链在任何平台上都有同样含义。
5. Android 端确定 Java Home——`required_java` 决定用哪一份自带运行层（26.4.1 要 Java 25，老版本要 21，两份可以并存）。
6. 从 jar 集合推导窗口后端，再根据 abi 选择渲染预设。
7. 提前设置环境变量与系统属性——`org.lwjgl.librarypath`、`java.library.path` 与 `org.lwjgl.util.Debug=true` 之外，还有 `chosen.props` 透传的 `-Dorg.lwjgl.*.libname` 等。
8. 确保 JVM，并记录 `running_java`。
9. 解压原生文件。
10. 比较实际运行的主版本号与要求版本。
11. 把工作闭包交给 `android_gl::boot_on_surface`。
12. 成功后把阶段文本追加进 `detail`。

值得注意的是，`plan.notes` 会被合并进 `out.detail`；natives 解压失败不会中断整条流程，只会作为补充说明出现。这说明“natives 不全”和“反射链失败”在本实现中被视为可以共存的缺陷。而“命中这一档的来路和缺项”也是同样的做法——不进进度卡片，只留在实例日志里方便回看。

**章节来源**

- [android_boot.rs:80-220](../../src-tauri/src/android_boot.rs#L80-L220)
- [android_boot.rs:225-245](../../src-tauri/src/android_boot.rs#L225-L245)

### AndroidGL：EGL 探测与工作队列

`android_gl` 是一个极小却敏感的 native 边界。它有意不用 `khronos-egl` 与 `gl` 高层 crate，只在离线构建、NDK 兼容性和运行时失败语义之间做取舍。

#### 不再静态链接 libGLESv3.so

文档中的原始表述是“不需要额外链 `libGLESv3`”，源码注释进一步说明了动机：GLES 3 才有的入口点一律用 `eglGetProcAddress` 现取，这样 GLES 2.0-only 的机器（系统里没有 `libGLESv3.so`）也不会连库都装不上。NDK stub 里 `glGetStringi` 只在 `libGLESv3.so`，如果写死一条 DT_NEEDED，在不支持的机器上是 `System.loadLibrary` 直接失败、整个启动器一个字节都起不来，而不是“少一个探测信息”。因此 `gl_get_stringi()` 通过 `eglGetProcAddress(b"glGetStringi\0")` 动态取，取不到就返回 None——部分驱动甚至对不认识的函数名回一个会置 `GL_INVALID_ENUM` 的桩，调用方还得靠错误位判断。

#### 双路径扩展枚举

`gl_extension_count()` 现在的行为是：先用 `eglGetIntegerv(GL_NUM_EXTENSIONS, ...)` 取数量，出错位就清空；能取到 `glGetStringi` 就按索引枚举最多 8192 项，且必须真的列出过条目才算走通索引路径；回退到 `GL_EXTENSIONS` 的空格分隔字符串统计，并把 `"—"` 过滤掉。之所以不把 `glGetStringi` 写成编译期链接，就是因为 GLES 2-only 设备上静态 DT_NEEDED 会让 `System.loadLibrary` 失败。

#### EGL 候选策略

配置选择从“资源最高”逐步退到“完全不指定 API”。五档分别是 ES3 + D24 + S8、ES3 + D16、ES3 + RGB565、ES2 + RGB565 和最后一条去掉 `RENDERABLE_TYPE` 的兜底项。只有当 `eglChooseConfig` 成功、返回 config 数量不为零且 config 指针非空时才接受。返回成功但 `num_config = 0` 的情况被单列为“无匹配”，用于区分“驱动拒绝 token”和“真的没有这个配置”。

#### 三帧测试

探测帧序列依次用 `(0.10, 0.72, 0.55)`、`(0.94, 0.55, 0.13)`、`(0.20, 0.42, 0.92)` 清屏并 swap，中间间隔 700 ms。这样截图既能看出画没画，又能确认缓冲交换是否真的提交到屏幕。成功交换帧数和 swap 失败次数都会进入最终报告。

```mermaid
flowchart TD
    Init["eglGetDisplay<br/>+ eglInitialize"] --> Bind["eglBindAPI<br/>OPENGL_ES_API"]
    Bind --> Choose{"eglChooseConfig"}
    Choose -->|成功| Ctx["eglCreateContext"]
    Choose -->|失败| Reject["记录标签与 egl 错误"]
    Reject --> Next["尝试下一个候选"]
    Next --> Choose
    Choose -->|全部失败| ReportFail["报告 eglChooseConfig 全部都不行"]
    Ctx --> Surface["eglCreateWindowSurface"]
    Surface -->|失败| MakeFail["报告 eglCreateWindowSurface"]
    Surface --> Current["eglMakeCurrent"]
    Current -->|失败| MakeCurrentFail["报告 eglMakeCurrent"]
    Current --> Job{"是否有排队任务"}
    Job -->|有| RunJob["同步执行六阶段反射启动"]
    RunJob --> Cleanup["清除上下文、销毁 Surface 和 Display"]
    Job -->|无| Frames["绘制三帧并统计 swap 结果"]
    Frames --> WriteReport["写入 REPORT"]
    WriteReport --> Cleanup
```

**图表来源**

- [android_gl.rs:400-620](../../src-tauri/src/android_gl.rs#L400-L620)

**章节来源**

- [android_gl.rs:1-30](../../src-tauri/src/android_gl.rs#L1-L30)
- [android_gl.rs:230-300](../../src-tauri/src/android_gl.rs#L230-L300)
- [android_gl.rs:300-420](../../src-tauri/src/android_gl.rs#L300-L420)
- [android_gl.rs:420-624](../../src-tauri/src/android_gl.rs#L420-L624)
- [android_gl.rs:624-683](../../src-tauri/src/android_gl.rs#L624-L683)

### Handoff：MRPack 交付三条路

`share_file` 的逻辑需要根据 MIUI 等平台差异区分三种结果：

| 探测结果 | 含义 | 用户可见行为 |
| --- | --- | --- |
| Found | 至少一个 mimeType 有可用活动 | 弹出系统选择器，并把包写进下载目录备用 |
| Empty | 三种 mimeType 都确定返回 0 | 说明运行层尚未安装，返回“无人接手”消息 |
| Broken | 探测过程抛异常 | 直接把原始 ACTION_VIEW 交给系统，由框架反馈 `ActivityNotFoundException` 或真实列表 |

`package_manager` 的两个来源也必须都覆盖：部分 ROM 的 `getPackageManager()` 会直接抛 `NoSuchMethodError`，此时必须退到 `getSystemService("package")`。因此第一个错误的完整信息要保留，而不能因为捕获了异常就丢弃。

resolver_count 的零值具有特殊含义：Android 11+ 包可见性机制会严格按 `<queries>` 过滤，所以 `gen/android` 清单里的 `.mrpack` MIME 注册直接决定了这次计数是否可信。

 chooser 和直接 startActivity 的区别也要讲清楚：chooser 来自应用自己构造的系统选择面板，而直接 startActivity 失败时的诊断更强，因为它走的是框架自己的验证。

**章节来源**

- [handoff.rs:180-360](../../src-tauri/src/handoff.rs#L180-L360)
- [handoff.rs:360-620](../../src-tauri/src/handoff.rs#L360-L620)

### DeviceProbe：执行能力与链接能力分离

设备探针的最大价值是把两类容易混淆的系统限制拆开：

| 探针 | 验证内容 | 失败常见语义 |
| --- | --- | --- |
| exec_probe | 应用私有目录可写、可 chmod、可 exec | SELinux / W^X 禁止、解释器缺如、ELF 格式不可直接执行 |
| dlopen_probe | 应用私有目录中的共享库能被 linker 打开并可取符号 | link 放行规则不同、`RTLD_*` 标志位随位数变化 |
| api_level | 设备 Android 版本 | 影响 MediaStore 路径与权限判断 |
| gpu_hint | SoC / GPU 型号 | 决定 GL4ES 或 ANGLE 相关预处理 |
| ram_total_mib | `/proc/meminfo` 的 `MemTotal` | 不存在时退化为 0 |

`dlopen_now_global` 与 `dlopen_now_local` 暴露的是按指针宽度推导出的 flag，测试明确要求 32 位全局标志不应携带 LP64 的 `0x100`，否则 bionic 会报 “invalid flags to dlopen”。

**章节来源**

- [device.rs:1-160](../../src-tauri/src/device.rs#L1-L160)
- [device.rs:160-260](../../src-tauri/src/device.rs#L160-L260)
- [device.rs:320-456](../../src-tauri/src/device.rs#L320-L456)

### Picker：Android 上的隐式降级

picker 的三个读取函数和一个写入函数，在 Android 上都返回空容器，不会向界面抛异常也不会返回虚假路径。

这种设计的副作用很明显：任何依赖 picker 返回值继续处理本地文件的入口，都必须在 Android 上另有实现。对于文件导入而言，安卓侧应改用系统选择器并接收字节数据流，而不是沿用桌面端的 `PathBuf` 语义。

```mermaid
flowchart LR
    Call["pick_file<br/>pick_files<br/>pick_folder<br/>save_file"] --> Target{"target_os == android?"}
    Target -->|"否"| RFD["rfd::FileDialog"]
    RFD --> ResultDesktop["返回真实路径"]
    Target -->|"是"| Drop["丢弃 title 与 extensions"]
    Drop --> ResultAndroid["返回 None 或空 Vec"]
```

**图表来源**

- [picker.rs:1-72](../../src-tauri/src/picker.rs#L1-L72)

**章节来源**

- [picker.rs:1-72](../../src-tauri/src/picker.rs#L1-L72)

## 依赖关系分析

六个模块形成一条清晰的前后依赖链：

```mermaid
graph LR
    Picker["picker.rs"] --> Tauri["Tauri 上层调用"]
    Device["device.rs"] --> Tauri
    Handoff["handoff.rs"] --> Tauri
    Boot["android_boot.rs"] --> Plan["launch::AndroidPlan"]
    Boot --> Runtime["android_runtime"]
    Boot --> GL["android_gl.rs"]
    Boot --> Renderer["android_renderer.rs"]
    Renderer --> Path["std::path"]
    GL --> JNI["jni + android ndk"]
    Handoff --> JNI
    Handoff --> NdkCtx["ndk_context"]
    Boot --> JNI
    Device --> JNI
    Device --> NdkCtx
```

**图表来源**

- [android_boot.rs:1-220](../../src-tauri/src/android_boot.rs#L1-L220)
- [android_gl.rs:1-35](../../src-tauri/src/android_gl.rs#L1-L35)
- [android_renderer.rs:1-30](../../src-tauri/src/android_renderer.rs#L1-L30)
- [handoff.rs:1-100](../../src-tauri/src/handoff.rs#L1-L100)
- [picker.rs:1-20](../../src-tauri/src/picker.rs#L1-L20)
- [device.rs:1-40](../../src-tauri/src/device.rs#L1-L40)
- [lib.rs:1-25](../../src-tauri/src/lib.rs#L1-L25)

依赖要点：

- `android_boot` 同时依赖计划生成、JVM 生命周期、`android_renderer` 与 surface 线程。它是本主题中最靠上层的协调者。
- `android_renderer` 是纯数据表，只有 std::path 一个依赖，所有真正碰文件系统的逻辑都集中在 `resolve` / `evaluate` / `select` 三个函数里，方便单元测试在主机上跑通（tests 用 `temp` 目录 + 写 ELf 体验证）。
- `android_gl` 是 pure native 层，仅依赖 NDK 与 jni，不需要 Java 类完成 EGL 探测，但需要 `boot_on_surface` 的工作队列才能衔接进程内 JVM。
- `handoff` 与 device 都需要 `ndk_context` 提供的 JavaVM 和 Application Context，但它们访问时机早于大部分 Java 初始化。
- `handoff` 与 device 都复用 `take_exception` 风格处理 Java 异常，防止异常挂住后续 JNI 调用。
- `picker` 与这些模块耦合很弱，只在输入选型处产生行为差异。
- `lib.rs` 在第 3~5 行把 `android_renderer` 与 `android_runtime` 同时 mod 进来，并向上暴露 `android_runtime_status` / `android_runtime_install` / `android_runtime_selftest`、`android_gl_probe` / `android_gl_status` 等命令。

**章节来源**

- [android_boot.rs:1-60](../../src-tauri/src/android_boot.rs#L1-L60)
- [lib.rs:1-25](../../src-tauri/src/lib.rs#L1-L25)
- [lib.rs:7009-7040](../../src-tauri/src/lib.rs#L7009-L7040)
- [handoff.rs:180-210](../../src-tauri/src/handoff.rs#L180-L210)
- [device.rs:200-260](../../src-tauri/src/device.rs#L200-L260)
- [android_renderer.rs:600-664](../../src-tauri/src/android_renderer.rs#L600-L664)

## 性能与风险

这段代码的性能特征来自 Android 平台的固有约束，而不是单纯的算法复杂度：

| 关注点 | 现状 | 建议 |
| --- | --- | --- |
| 渲染档位求解 | `evaluate` 最多遍历 6 个 profile，每个 profile 的 `needs` 走文件系统 exists 检查，常数级开销 | 每次自检做一次足够，无需缓存 |
| prefix_roots 去重 | `roots.dedup()` 保证同一份 Termux prefix 不重复参与查找 | 无额外成本 |
| `{prefix}/{abi}` 展开 | 只在 `expand` 内做一次 `replace` | 无额外成本 |
| Java 启动链 | `library_path` 对 `parts` 做一次 `dedup` 后 `join(":")` | 已按 linker 顺序拼接 |
| JNI 局部引用表 | 每条 classpath 占约三个局部引用，几十个 jar 约二百个；安卓上 `PushLocalFrame` 不可用 | 保持逐 jar 创建，不要在循环里新增大量临时对象 |
| 类加载 | `URLClassLoader.newInstance` 只一次 | 不应在每次自检时重建 |
| classpath 扫描 | 反射只按名称定位主类 | 首次失败时考虑把 classpath 长度加入日志，便于区分“太慢”和“找不到” |
| 主类反射 | 四步 find_class、array、getMethod、toString | 可考虑缓存主类 Class 与 Method，前提是确保加载器一致 |
| 异常链遍历 | 最多向下剥四层 cause，堆栈只取五条帧 | 已经是合理上限 |
| Surface 线程占用 | `main` 同步运行期间一直持有 | 如需长时间在线，必须改为事件驱动或把控制权交还 Activity 生命周期 |
| 下载目录写入 | 按 512 KiB 分块 | 适合大 mrpack，但不应在 UI 线程中阻塞写入 |
| EGL 候选 | 最多五个配置 | 固定常数级，开销可忽略 |
| 扩展枚举 | 上限 8192 | 多数设备远小于该值，可结合驱动扩展名短名单提前截断 |

安全风险方面尤其值得注意：

1. 把 mrpack 放进 `Download/Aurora` 后，其他应用也可能读到该文件；这是为了让不支持 `content://` 的运行层能选中，属于受控妥协而非绝对隔离。
2. `chmod 755` 只在应用私有缓存目录下执行，且脚本内容是固定的探针，不属于任意路径可执行逻辑，但仍应视作可被恶意实例修改的数据区。
3. Intent 带有 GRANT_READ 标记，意味着目标应用能获得 URI 的读权限，应限制其只用于读取单一 mrpack。
4. 未对 mrpack 大小与条目数量做前置校验的话，导出与共享步骤仍是资源消耗点。
5. 渲染档位求解会把 `{prefix}` 和 `{abi}` 展开进 `LIBGL_DRIVERS_PATH` / `VK_ICD_FILENAMES` 等 env 与 props，这些值最终通过 `System.setProperty` 下发——虽然值来自自身 `store/renderer` 或 Termux prefix，但如果用户能在运行时向这两处写入任意文件，就可能间接影响 Mesa / Vulkan 驱动的加载顺序。当前实现假设 store 与 prefix 不受普通应用改写。

[本节为通用优化建议，不涉及具体代码片段分析]

## 故障排查指南

### 启动器根本起不来

这类问题不在 Minecraft 内，而在 EGL 或进程入口阶段。应先检查：

- `gl_probe_status` 是否能在三帧内上屏。
- EGL 候选是从哪一档失败的。
- 是否报告 `eglChooseConfig 全部候选都不行`。
- Android 上是否因 `libGLESv3.so` 缺失而被迫使用 `glGetStringi` 动态解析。
- 是否发生 `startActivity` 的 `ActivityNotFoundException`。

若问题是“一个字节都起不来”，通常指向 `android_gl` 中直接链接的库或 JNI 符号。

**章节来源**

- [android_gl.rs:1-40](../../src-tauri/src/android_gl.rs#L1-L40)
- [android_gl.rs:520-620](../../src-tauri/src/android_gl.rs#L520-L620)

### 找不到能顶住窗口层的渲染档位

这类问题的第一手材料在 `message.renderer_note` 和 `detail` 中，不在 `stage`。对照以下路径快速区分：

| 表现 | 应看的位置 |
| --- | --- |
| `message` 带“本机架构不是 aarch64/arm，没有对应的渲染预设” | `select` 收到了 `None` 的 abi，没有走 `evaluate` |
| `detail` 带“没有能顶住 {backend} 窗口层的渲染档位；探了 N 档：zink 缺 3 项、turnip 缺 2 项……” | `select` 求完了全部 profile，`pick` 找不到任一可用档 |
| `detail` 带“{label}｜窗口层 SDL｜属性 N 条、环境变量 M 项” | 命中了一档，但 26.4+ 下 `sdl_ready` 全为 false，调用方主动返回 None 并贴出探表 |
| 命中了 `system-gles` 但画不出来 | 正确行为：该档永不缺失，日志只记录“让它自己报缺哪个符号” |
| GL4ES 相关日志 | 需要用户在运行层 `lib/` 下自备 `libgl4es_114.so` |
| Angle 相关日志 | Angle 只提供 GLES，还需要 GL→GLES 翻译层 |

`window_layer_comes_from_the_version_jar_list` 这条测试正是为了防误诊：如果从 JAR 名单把 SDL 误判成 GLFW，就会把“窗口后端换家”的失败伪装成“GPU 不行”。`pick` 还有一条常被忽略的特性——指定 `forced=id` 时哪怕档不可用也返回它，让用户能看到详细缺项；`auto` 才会严格过滤。

### 启动器卡在某个阶段

`BootAttempt.stage` 与 `detail` 已经记录了到达的阶段。对照以下路径可以快速定位：

| 表现 | 应看的位置 |
| --- | --- |
| 停留在“计划” | 实例未完成安装或 `plan_android` 推导出错 |
| 停在“classpath” | jar 缺失数量出现在提示信息中 |
| 停在“运行层” | `installed_java_home(required_java)` 返回错误 |
| 停在“JVM” | `ensure_jvm` 失败，可能是目录不可执行或版本不匹配 |
| 停在“Surface” | EGL 探测失败 |
| 六阶段第 ② 步失败 | 查看哪个属性设置失败及对应 Java 异常 |
| 第 ③ 步失败 | URL 数组创建或 jar 不可访问 |
| 第 ④ 步失败 | 主类不存在、加载器不匹配或 `Class.forName` 抛出 |
| 第 ⑤ 步失败 | 方法签名写错、找不到 `main(String[])` |
| 第 ⑥ 步失败 | 参数数组包裹方式、静态初始化或主类自身异常 |

### 反射报 UnsupportedClassVersionError

这个错误不能只当成普通启动失败。文档中明确区分了两条路：JVM 主版本低于要求的失败，与普通 classpath 不完整带来的失败。由于一个进程只能有一个 JVM，第二次点击自检不会自动替换已运行的虚拟机，所以提示会要求从最近任务中划掉启动器重开。

**章节来源**

- [android_boot.rs:140-220](../../src-tauri/src/android_boot.rs#L140-L220)

### 分享按钮点了没反应

首先要区分“没人能接收”和“根本问不出谁”。

1. 先检查 `Download/Aurora/<slug>.mrpack` 是否生成。
2. 如果生成成功但系统没有弹出应用列表，说明三种 mimeType 都返回 0，属于目标运行层尚未安装。
3. 如果提示里带有探测诊断信息，说明 PackageManager 询问过程抛异常，应按提示重装运行层后再试一次。
4. 如果仍然看不到目标，可以让系统自己决定是否报 `ActivityNotFoundException`，这条退路由 `Broken` 分支触发。

**章节来源**

- [handoff.rs:180-360](../../src-tauri/src/handoff.rs#L180-L360)
- [handoff.rs:560-775](../../src-tauri/src/handoff.rs#L560-L775)

### 安卓上文件选择弹窗不出现

这是 picker 的预期行为，不是 bug。`rfd` 在 `aarch64-linux-android` 上无实现，函数统一返回空结果。正确做法是让 UI 层走系统文件选择器并读取上传字节，不要消费该返回值继续拼路径。

**章节来源**

- [picker.rs:1-72](../../src-tauri/src/picker.rs#L1-L72)

### dlopen 探针失败但 exec 成功

二者不是同一种限制。exec 失败代表 Shell 式执行被拦；dlopen 失败代表 linker 不允许从数据目录加载共享库，进而影响 `libjli` + `JLI_Launch` 的进程内 JVM 路径。此时仍可尝试 shell 式方案，或改用运行层自带 Java。

**章节来源**

- [device.rs:200-260](../../src-tauri/src/device.rs#L200-L260)

### Mesa 变量或 ld.so 搜不到兄弟依赖

如果日志里出现了 `MESA_GL_VERSION_OVERRIDE` / `GALLIUM_DRIVER=zink` / `LIBGL_DRIVERS_PATH` 但没有画面，重点查三条：

- `java.library.path` 是不是**追加**而不是替换——`library_path(store, extra)` 会先把 store 拼上，再 extend extra，`dedup` 之后再按 `:` 连接。若是覆盖写法，Mesa 找不到自己的 `libgallium`。
- `extra_dirs` 里有没有命中项 `.so` 的父目录——那是 Mesa 兄弟依赖所在的 `<prefix>/lib`。
- `{prefix}` 展开到的是根目录而不是命中文件本身，`locate` 记住的是 `Hit.root`，避免 `LIBGL_DRIVERS_PATH` 拼成 `…/lib/libGL.so/lib/dri` 这类畸形路径。

`system_dirs(abi)` 按 `aarch64` / 其它 ABI 分别追加 `/system/lib64`+`/vendor/lib64`+`/system/lib64/egl` 与 `/system/lib`+`/vendor/lib`+`/system/lib/egl`——32 位机器上写 `lib64` 等于没加，这一条是 31eae9f 修回来的。不按 SDK 分档是因为目录不存在时 linker 会直接跳过，多带几条没有代价；反而读不到 `ro.build.version.sdk` 的机器最需要这条。

`LD_LIBRARY_PATH` 和 `org.lwjgl.*.libname` 的区别也要分清：前者是 link-time / preload 侧的搜索路径，linker 在进程启动时就缓存过了，运行期改不了；后者才是给 `System.setProperty` 下发的。所以 Mesa 的库位置最终靠 `-Dorg.lwjgl.opengl.libname` 等属性下发，而兄弟依赖靠 `java.library.path` 与 `LD_LIBRARY_PATH` 一起补。

**章节来源**

- [android_boot.rs:120-200](../../src-tauri/src/android_boot.rs#L120-L200)
- [android_renderer.rs:396-424](../../src-tauri/src/android_renderer.rs#L396-L424)

### 只有一帧上屏或全部上屏失败

三帧颜色分别是 `(0.10, 0.72, 0.55)`、`(0.94, 0.55, 0.13)`、`(0.20, 0.42, 0.92)`，间隔 700 ms。报告中会写明 `已上屏 N/3 帧 · M 次上屏失败`，失败次数不等于 0 时尾部追加这一串。三帧之后还有一段 2000 ms 的延迟，原因是“一画完就 `eglDestroySurface`，屏幕上只剩黑，截图永远证不了上过屏”。如果报告是“退到 {label}”，说明五档候选逐档失败，`rejected` 里保留了每一档的原因。

**章节来源**

- [android_gl.rs:480-620](../../src-tauri/src/android_gl.rs#L480-L620)

## 真机证据与路线定调

图形层与反射层各自在两台机器上量过，结论只到"这一步通了"，不外推：

| 设备 | ABI | GPU | 「渲染自测」报告（原样） |
| --- | --- | --- | --- |
| Redmi 9A | armeabi-v7a | PowerVR Rogue GE8320 | 三帧全部上屏，OpenGL ES 3.2 |
| 25102RKBEC（Android 17，`abilist32` 为空） | arm64-v8a | Adreno (TM) 840 | `EGL 1.5 · OpenGL ES 3.2 V@0842.44.1 (GIT@c68cddd35e, I5623c5269d, 1785403797) (Date:07/30/26) · Adreno (TM) 840 · 输出 2608x1200 · 扩展 128 个 · 已上屏 3/3 帧` |

64 位那次装机先按 `md5sum` 核对设备上的 `base.apk` 与本地出货包逐字节相同（`a07e2bf11bcdd2c10b21d9e06444edeb`），
不是只比 `versionCode`——APK 一直是 `versionCode=7005` / `versionName=0.7.5`，四段小版本进不了 Tauri 的 semver，
所以认包只能认哈希。HyperOS 还有一道闸门：`adb install -r -t` 会回
`INSTALL_FAILED_USER_RESTRICTED: Install canceled by user`，光开「USB 安装」不够，
`com.miui.permcenter.install.AdbInstallActivity` 那个带倒计时的「USB安装提示」必须当场点掉「继续安装」。

路线在这一轮改成**两条线并行**，而不是把自研停下：窗口层的自研继续按下一节量出来的账推进，
衍生形态（别人的运行层成品）只进 `aurora-launcher-android-gpl3` 与可替换的运行时组件包，
两边不混用。「壳 + 运行时组件包」这条结构本身仍然成立，因为它量的不是口味而是硬约束：

```
Android Activity
├─ 启动器界面：Tauri / React（WebView），现有 UI 直接复用
├─ 进入游戏：全屏 SurfaceView + 进程内 JVM（JNI 挂 libjvm）——画面绝不走 WebView
└─ 通信：Rust 只做编排（下载 / 安装 / 认证 / 属性下发）→ JNI 与事件桥 → WebView ↔ 原生
```

进程内起 JVM 是硬约束而不是偏好：GLFW / SDL 垫片要通过 JNI 拿**本进程**的 `Surface`，
`Command::spawn` 出来的子进程拿不到 SurfaceFlinger 句柄，所以 Rust 侧只能是编排层。
上面那两台机器的 3/3 帧与 `[aurora-boot]` 分阶段日志，正是这条约束已经成立的证据。

运行层基线取维护中的 `AngelAuraMC/Amethyst-Android@b0c24f8b7646aeda6dba23bdbb1c71d778ef904f`
（LGPL-3.0，默认分支 `v3_openjdk`，未归档）；原始 `PojavLauncherTeam/PojavLauncher` 已 `archived=true`、
最后推送停在 2025-09-23，**不作基线**。Amethyst 的形态已经把这条路走通：`jre_lwjgl3glfw/` 是独立 Gradle 模块，
打过补丁的 `lwjgl-glfw.jar` 与 `angle-release.aar` / `kopper-zink-release.aar` 都以可替换组件分发。
LGPL 边界按「独立组件、动态取用、可替换」执行，不链进 `libaurora_launcher_lib.so`。

许可分层要读整棵树才分得清，不能只看仓库级 license：

- FCL 的 `FCL/src/main/jni/androidnsbypass/` 自带 **MIT（alexytomi, 2026）+ BSD-2-Clause（Billy Laws, 2021）**，
  linker-namespace 绕过与 ELF soname 改写这块在 MIT 自研线按署名吸收即可。
- 窗口层那批是 GPL：`FCL/src/main/java/org/lwjgl/glfw/CallbackBridge.java`（22,652 B）、
  `FCL/libs/SDL-release.aar` / `NG-GL4ES-release.aar` / `kopper-zink-release.aar`、
  `FCL/src/main/jni/native_hooks/sdl_hook.c`。它们只进衍生分支 `aurora-launcher-android-gpl3`
  （整仓改按 GPL-3.0-only 发布，锚点 `SevenZeroMeowTeam/FoldCraftLauncher@abc34f20bee747b02a29a301f642217a74418698`）。
- Zalith 的正确地址是 `ZalithLauncher/ZalithLauncher2`（GPL-3.0，未归档）；`zalith-dev/Zalith` 已 404。

原版安装入口的缺失也是这台 64 位机测出来的：「安装包 → Minecraft」档只有「创建原版实例」，没有任何下载入口，
所以进程内启动一定停在版本 JSON 预检。补法见
[安装管线总览与公共能力](../加载器自动安装/安装管线总览与公共能力.md) 的 `loader == "vanilla"` 一节。

## 64 位真机跑到的位置（2026-12-31）

「进不了游戏」在这一轮从一句感觉变成了两条能分别修掉的栈。同一台 arm64 机（25102RKBEC / Android 17）、
同一个实例 `------1798691796`，点「进程内启动」之后 logcat 原样读回来的排队结论：

```
[aurora-boot] 【进程内启动·已排队】已排队：classpath 68 条（缺 0 个库）、游戏参数 20 个、
mainClass net.minecraft.client.main.Main；运行时满足版本要求的 Java 25；没有能顶住 SDL 窗口层的渲染档位；
探了 6 档：system-gles缺0项、zink缺9项、turnip缺10项、llvmpipe缺10项、angle缺3项、gl4es缺4项。
[aurora-boot] 计划：mainClass net.minecraft.client.main.Main · 要求 Java 25 · jar 68 条（缺 0）·
natives 可解压 0 个（缺原生包 0）· 游戏参数 20 个 · 资源 未下载 ·
natives 目录 /data/user/0/com.aurora.launcher/instances/------1798691796/game/natives/26.4.1
	JVM: OpenJDK 64-Bit Server VM v25.0.5.1 by Termux
```

也就是说反射调用那条链是通的：JVM 真在我们的进程里起来了，`net.minecraft.client.main.Main` 真被调到了，
连 Minecraft 自己的 logger 都在跑（`[06:11:15] [Thread-0/WARN]`）。挡在前面的两处，栈都是原样抄回来的。

**其一：LWJGL 核心的 `liblwjgl.so` 没有。** 注意这跟「没有 bionic 的 GLFW/SDL」是两件事——
核心那颗 .so 是所有 LWJGL 绑定的地基，它一缺，MC 连"自己是跑在什么平台上"都报不出来：

```
[LWJGL] Loading JNI library: lwjgl
	liblwjgl.so not found in org.lwjgl.librarypath=/data/user/0/com.aurora.launcher/instances/
	------1798691796/game/natives/26.4.1
	linux/arm64/org/lwjgl/liblwjgl.so not found in java.library.path=/data/user/0/com.aurora.launcher/
	instances/------1798691796/game/natives/26.4.1:/system/lib64:/vendor/lib64:/system/lib64/egl
[LWJGL] Failed to load a library. Possible solutions:
	a) Add the directory that contains the shared library to -Djava.library.path or -Dorg.lwjgl.librarypath.
	b) Add the JAR that contains the shared library to the classpath.
[06:11:15] [Thread-0/WARN]: Failed to get system info for SDL Platform
java.lang.UnsatisfiedLinkError: Failed to locate library: liblwjgl.so
	at org.lwjgl.system.Library.loadSystem(Library.java:177)
	at org.lwjgl.system.Library.<clinit>(Library.java:55)
	at org.lwjgl.sdl.SDL.<clinit>(SDL.java:12)
	at org.lwjgl.sdl.SDLPlatform$Functions.<clinit>(SDLPlatform.java:25)
	at com.mojang.blaze3d.platform.Window.getPlatform(Window.java:145)
	at net.minecraft.SystemReport.setDetail(SystemReport.java:107)
	at net.minecraft.client.main.Main.main(Main.java:146)
```

`org.lwjgl.sdl.SDLPlatform` 这个包名顺带把上一节的判断钉死了：MC 26.4.1 的窗口层绑定是 **lwjgl-sdl**，
不是 glfw——所以自研要顶上去的是 SDL3，`libglfw.so` 那条退路对这个版本已经没有意义。
`Platform available on classpath: linux/x64` 是 LWJGL 自己按 `SharedLibraryLoader` 的 os 表回来的，
它说明 jar 里带的只有 glibc 那份，跟"版本 JSON 没给任何库留 android 原生包"那条提示是同一个事实的两种说法。

**其二：JNA 的临时目录在机上不存在。** 这条与 LWJGL 无关，是纯工程问题，也是本轮唯一当场修掉的：

```
---- Minecraft Crash Report ----
Description: Loading JNA
java.lang.UnsatisfiedLinkError: Failed to create temporary file for /com/sun/jna/linux-aarch64/libjnidispatch.so
library: JNA temporary directory '/data/data/com.termux/files/usr/tmp' does not exist
	at com.sun.jna.Native.loadNativeDispatchLibraryFromClasspath(Native.java:1126)
	at com.sun.jna.Native.<clinit>(Native.java:231)
	at com.mojang.blaze3d.platform.NativeLibrariesBootstrap.loadJNA(NativeLibrariesBootstrap.java:127)
	at com.mojang.blaze3d.platform.NativeLibrariesBootstrap.loadLibraries(NativeLibrariesBootstrap.java:65)
	at net.minecraft.client.main.Main.main(Main.java:141)
```

原因不在权限，在那颗 JVM 的**默认值**：我们打包的运行层出自 Termux 的 OpenJDK 25，它把
`java.io.tmpdir` 建在 `/data/data/com.termux/files/usr/tmp`，而启动器的私有数据目录是
`/data/user/0/com.aurora.launcher`，那个路径压根没被创建过，`does not exist` 是字面意思。
修法是把它指回实例自己的目录并当场建出来——`AndroidPlan` 多带一个 `tmp_dir` 字段
（`<game>/tmp`），`android_boot` 在算属性清单时 `create_dir_all` 之后同时下发
`java.io.tmpdir` 与 `jna.tmpdir`，后者钉住是防 JNA 按自己的探测再挑回那个不存在的路径。

改动落在 [android_boot.rs](../../../src-tauri/src/android_boot.rs) 的属性清单那一段（`sys_props`），
**不是**桌面用的 `prepare()`。这个区分是当场踩出来的：先前误把 `-D` 加进 `prepare()`，
桌面启动会一并跟着改临时目录，而进程内那条链根本不读 `prepare()` 的参数——
安卓侧的 `-D` 只能走 `sys_props`，因为进程内没有命令行，只有 `JavaVMInitArgs` 和 `setProperty`。
现有用例也补了断言：`plan.tmp_dir` 必须以 `tmp` 结尾且落在 `ctx.game_dir` 之下。

修完之后剩下的就是第一处，也就是纯自研线接下来要还的账：**编一颗 bionic 的 `liblwjgl.so`**。
LWJGL 核心是 BSD-3-Clause，与 MIT 自研线兼容，性质和 SDL 的 zlib 一样——不是别家启动器改过的成品，
而是我们自己从上游源码为 bionic 重编的一块地基。可核验的落点是让
`<natives>/linux/arm64/org/lwjgl/liblwjgl.so` 这条 `java.library.path` 搜索路径命中，
或者把同名条目塞进 classpath 里的一颗 jar（LWJGL 报错文案给的两条出路就是这两条）。

### 要编几颗 .so：把 Mojang 的 natives jar 逐个拆开数

这一步不用猜，`libraries.minecraft.net` 上那两个 jar 的文件清单就是答案：

| jar | 里面的唯一 .so |
| --- | --- |
| `lwjgl-3.4.3-mojang-natives-linux.jar` (139,879 B) | `linux/x64/org/lwjgl/liblwjgl.so` |
| `lwjgl-sdl-3.4.3-mojang-natives-linux.jar` (1,670,981 B) | `linux/x64/org/lwjgl/sdl/libSDL3.so` |

关键的一点是**没有** `liblwjgl_sdl.so`：`org/lwjgl/sdl/SDL.class` 里的常量是
`SDL_LIBRARY_NAME = "SDL3"`，绑定类自己不带原生实现，所有对 SDL 的调用都走 core 那颗
`liblwjgl.so` 里的 `Java_org_lwjgl_system_JNI_invokeXX/callXX` 跳板。所以要编的只有两颗：
**LWJGL core（BSD-3-Clause）+ SDL3（zlib-LICENSE）**，都与 MIT 自研线兼容，
都是从上游源码自己为 bionic 重编，不是别家启动器改过的成品。

core 的量也当场数过：`javap -p` 扫 core jar 的 392 个基线类（`META-INF/versions/11` 的多版本副本不算），
共 **2,276 个 native 方法**，
其中 `org.lwjgl.system.JNI` 一个类就占 **1,775**，其余分布在
`liburing.LibURing` 217、`libffi.LibFFI` 52、`jni.JNINativeInterface` 50、`libc.LibCString` 25，
以及一批 windows/macosx 家族。这些 C 在 3.4.3 的 tag 里已经是生成好的：`modules/lwjgl/core/src/` 下共 26 个 .c
（`main/c` 5 个手写 + `generated/c` 11 个跨平台 + `generated/c/linux` 10 个），单文件最大的
`generated/c/org_lwjgl_system_JNI.c` 有 876,245 B / 8,773 行，不需要跑它们的生成器。
上游 `config/linux/build.xml` 的 core 目标给的编译行是
`-O3 -flto=auto -fPIC -pthread -DNDEBUG -DLWJGL_LINUX -DLWJGL_<arch>` 再链 `-ldl` 与 `libffi.a`；
我们的取舍记在 `scripts/lwjgl-core-pack.sh` 里：**去掉 libffi、liburing、UIO 三块**，只编 20 个 .c——
前两者要额外的第三方静态库与内核头而 MC 的调用链碰不到，
`UIO.c` 要的 `process_vm_readv`/`process_vm_writev` 在 bionic 里根本没有。

编出来的结果（NDK 30.0.14904198 clang，`--target=*-android24`，脚本连跑两次哈希一致）：

| 产物 | 大小 | `Java_org_lwjgl_*` | 其中 `system.JNI` | DT_NEEDED |
| --- | --- | --- | --- | --- |
| `liblwjgl-arm64-v8a.so` | 410,920 B | 1,926 | **1,775**（与 jar 逐类对齐） | libdl / liblog / libc |
| `liblwjgl-armeabi-v7a.so` | 325,664 B | 1,926 | 1,775 | libdl / liblog / libc |

`1775 == 1775` 是必看的等式：少一个都会在真机上变成一条懒加载的 `UnsatisfiedLinkError`。
SHA-256：arm64 `e4c322eace8094eb51eec765bfd0d47879e58ac001b22fbe6844ce0d8c7a2683`、
armv7 `7abc6ed99a68754e340e1ecd81d152d6255d83c958885a87757ebfddbc2d97a2`。
SDL3（上游 3.4.x，zlib-LICENSE，同一份 CMake 配置分别出两档）strip 后：

| 产物 | 大小 | `SDL_*@@SDL3` 导出 | DT_NEEDED |
| --- | --- | --- | --- |
| `libSDL3-arm64-v8a.so` | 2,259,712 B | 1,269 | libm / libOpenSLES / libdl / liblog / libandroid / libGLESv1_CM / libGLESv2 / libc |
| `libSDL3-armeabi-v7a.so` | 1,680,176 B | 1,269 | 同上 |

两档的 soname 都是 `libSDL3.so`，导出数一致；符号带 `@@SDL3_0.0.0` 默认版本，
`dlsym("SDL_CreateWindow")` 这种不带版本名的查找能命中。SHA-256：arm64
`ac4b3f2cd98429c95bb5e6b353ed825d44619b7e00b17bf83f18ef010e69e268`、armv7
`36fdc2adb6c6d33b77f5fe8ccc6948aa03ef5dc5122b2b28f7ac9eef8ce95fe1`。

落盘方式随 APK：两颗 .so 进 `jniLibs/<abi>/`，启动时在 natives 解压之后按
`/proc/self/maps` 里 `libaurora_launcher_lib.so` 所在目录（APK 解出的 native 目录每次安装都变，
从包名拼不出来）把它们复制进 `plan.natives_dir`——那正是 `org.lwjgl.librarypath` 与
`java.library.path` 的头一项，不需要额外的 `-D`。

## 窗口层自研设计（SDL 路线的量与不量）

「赌 SDL」这个判断要成立，得先承认它的前提是错的。这一轮把前提逐条量了一遍：

**「Mojang 自带 bionic SDL」不成立。** MC 26.4.1 的版本 JSON 里 `lwjgl-glfw` 出现 0 次、
`org.lwjgl:lwjgl-sdl:3.4.3-mojang` 出现 6 次——窗口后端确实换家了。但它的 natives 只有
`linux` / `macos` / `macos-arm64` / `windows` / `windows-arm64` 五个 classifier；
`libraries.minecraft.net` 上 `lwjgl-sdl-3.4.3-mojang-natives-android-arm64-v8a.jar` 回 **404**，
Maven Central 的 `org.lwjgl:lwjgl-sdl` 最早只到 **3.4.0**（没有 3.3.0），同样没有 android 分类器；
26.4.1 客户端 jar 的 35,199 个条目里 `android` 命名的有 0 个，内嵌 `version.json`（427 B）也不提 android。
所以窗口层不是 Mojang 已经替我们填好的坑，**它仍然是我们的活**。

**「Termux 有现成 bionic SDL」也不成立。** termux-main 索引（3,087 条）里既没有 sdl 也没有 glfw；
termux-x11 仓库（1,208 条）有 `sdl2 2.32.10` / `sdl3 3.4.22` / `glfw 3.5.1-4`，但那是给 X11/Wayland 用的：
索引里这三个包的 `Depends` 直接挂着 libx11、libxcursor、libwayland、libdecor、libxkbcommon、libxss、pulseaudio；
它的 `libSDL2.so` 里 `Java_org_libsdl_app*` 导出 0 个，DT_NEEDED 同样满是 libX11、libwayland-*、libdecor、
libxkbcommon、libiconv——**Android video backend 根本没编进去**。

**自建是通的，而且已经通了。** SDL 3.4.22 用本机 NDK + cmake 3.22.1 + Ninja 一次编过
（`-DCMAKE_ANDROID_ARCH_ABI=arm64-v8a -DANDROID_PLATFORM=android-24`），它自报
`Video drivers: android dummy offscreen`——android 后端在里面。产物 soname `libSDL3.so`，
DT_NEEDED 全是 bionic/系统库。对着 MC 实际带的那份 `lwjgl-sdl-3.4.3-mojang.jar` 里
48 个 `*$Functions.class` 提取出的 **1,047 个 dlsym 名**（去重，`_REAL` 结尾 0 个）比一遍：
命中 99.81%，缺的只有 `SDL_RegisterApp` / `SDL_UnregisterApp`——那是 SDL2 的 Windows 专有函数，
**任何 SDL3 都没有**。也就是说符号闭包实际是满的，`CreateWindow` / `GL_CreateContext` /
`GL_SwapWindow` / `PollEvent` 这些逐个确认在闭包内。

**JNI 绑定不是名字解析，是 `RegisterNatives`。** 这一点最容易搞错：SDL3 的
`src/dynapi/SDL_dynapi.sym:1275` 是 `local: *;`，全文没有 `Java_`，所以编出来的 `.so` 里
`Java_org_libsdl_app_*` 导出是 0——**但这不妨碍绑定**。真正的入口是
`src/core/android/SDL_android.c:578 JNI_OnLoad`，它对五个类调 `register_methods()` →
`RegisterNatives`：`SDLActivity`、`SDLInputConnection`、`SDLAudioManager`、`SDLControllerManager`、
`HIDDeviceManager`。两个直接后果：

1. `JNI_OnLoad` 必须由 ART 调起来。Rust 侧裸 `dlopen` **不会**触发它，所以 libSDL3 要么从 Java
   侧 `System.loadLibrary` 加载，要么 dlopen 之后自己 `dlsym("JNI_OnLoad")` 调一次（它是导出的）。
2. `register_methods` 的类名是写死的字符串 `"org/libsdl/app/SDLActivity"`，而 `SDL_JAVA_PREFIX`
   （`SDL_android.c:49`）是个不可从构建系统覆盖的普通 `#define`。所以我们的 Java 胶水要么就留在
   `org.libsdl.app` 包名，要么改这两处——改自己构建的 SDL 是 zlib 允许的，但必须记进
   `THIRD-PARTY-NOTICES.md`。

**Surface 是「拉」模型，不是「塞」。** `SDL_android.c:1705 Android_JNI_GetNativeWindow()` →
`:1711 CallStaticObjectMethod(mActivityClass, midGetNativeSurface)` → `:1713 ANativeWindow_fromSurface`；
`mActivityClass` 在 `nativeSetupJNI`（`:619`）里 `:660 NewGlobalRef(cls)` 赋值、`:669` 绑上
`getNativeSurface`。全库只有这一个 getter，调用点在 `SDL_androidwindow.c:72` 与 `SDL_android.c:1269`，
而 `Android_VideoInit`（`SDL_androidvideo.c:163`）不碰 surface。注意 `nativeInit` / `nativeSetSurface`
这两个名字在 SDL3 源码里各 0 命中——那是 SDL2 的接口，别照 SDL2 的教程做。
所以要给 SDL 的是**一个带静态 `getNativeSurface()` 的 Activity 类**，不是往它里面塞 window 指针。

**输入桥为什么跟着一起解决。** `MinecraftActivity.kt` 现在只交了 Surface，`onTouchEvent` 一个字都没有。
走 SDL 之后这块不用自己写：`org.libsdl.app` 的胶水负责把 touch / key / IME 灌进 SDL 事件队列，
LWJGL 的 `org.lwjgl.sdl` 再翻成 MC 认的鼠标键盘事件。这是选 SDL 而不是自制 bionic `libglfw.so`
的真正理由——不是为了少编一个库，是为了把输入桥一起拿掉。

**但胶水不是三行，量出来的数是 67 + 41 + 6,152。** 这一节要给的是决策依据，所以把 SDL 3.4.22 源码里
的契约数清楚：`register_methods` 要注册的原生方法共 **67 个**（`SDLActivity` 44、`SDLControllerManager` 10、
`HIDDeviceManager` 8 —— 那张表在 `src/hidapi/android/hid.h:33` 声明为 `HIDDeviceManager_tab[8]` ——
`SDLInputConnection` 2、`SDLAudioManager` 3），这正好等于我们之前给 `SDL_dynapi.sym` 补导出时数到的
67 个 `Java_org_libsdl_app_*`，两头对得上。另一半更容易被低估：`nativeSetupJNI` 拿到
`mActivityClass` 之后要 `GetStaticMethodID` **41 个静态方法**——`clipboardGetText`、`getContext`、
`getNativeSurface`、`initTouch`、`setOrientation`、`showTextInput`、`openFileDescriptor` 等等，
缺一个就是拿到 `null` mid，等到运行时才炸。承载这些东西的是上游那 12 个 `.java`，**6,152 行**
（`SDLActivity.java` 一个文件 2,240 行，`SDLControllerManager.java` 1,045 行）。
`register_methods`（`:568`）在 `FindClass` 失败时只打日志然后 `return`，`JNI_OnLoad` 照样回
`JNI_VERSION_1_4`，所以**少类不会当场报错**——它把坑推到后面，这也是别指望「先塞个空 Activity 试试」的原因。
结论：走 SDL 的净账是「我们编的一个 `.so` + 上游 zlib 的整个 `org.libsdl.app` 包」，
而 `MinecraftActivity` 得变成 SDL 那个 Activity（`mSurface` 由它建），不是继续在我们自己的 SurfaceView 旁边加垫片。

**音频是独立的小活，已经量完。** Termux `openal-soft 1.25.2-3`（aarch64，728,624 B）实测 soname
`libopenal.so`，DT_NEEDED 里挂着 `libc++_shared.so`——**不给它 libc++_shared 就 dlopen 失败**，
这是最容易漏的一项。`resolve()` 现在会在找得到 `lib/libopenal.so` 时下发
`-Dorg.lwjgl.openal.libname=<绝对路径>`，找不到就不写这个属性，也不把它算进档位的「缺项」：
没声音是可用的降级，不该把整档判成不可用（用例 `openal_is_wired_when_present_and_never_blocks_a_tier`）。

**生命周期：结论必须活过进程。** 真机读数：`[aurora-boot]` 报「已排队…运行时满足版本要求的 Java 25」之后
1.5 秒，`ActivityManager: Process com.aurora.launcher (pid 5680) has died: fg TOP`，
`isCrashing=false`、无 `Fatal signal`——是 `main` 跑完（或游戏自己 exit）把整个进程带走，不是崩溃。
`RESULT` 是进程内静态量，进程一没，下次打开启动器只能显示「没有结论」。所以 `set_result` 现在
除了写内存，还打一行 stdout（release 包不可调试，logcat 是唯一现场）并把结论落进
`<运行层目录>/boot-result.txt`，`last_result(app)` 内存为空时回读文件。

## 纯自研线与衍生产品不混用

界线按**产物来源**判，不按「许可证名字」判，一句话：**上游项目自己改过或重打包的东西一律不进自研线**。

- 自研线（`aurora-launcher-android`，MIT）只用三类东西：① 我们自己从 SDL 官方源码构建的
  `libSDL3.so`（zlib，改动逐条记档）；② SDL 官方 `android-project` 里那份原始
  `org.libsdl.app` Java 胶水（文件头就是 `Licensed under the zlib license`，署名即可）；
  ③ 作为**运行时组件包**按需下载的 bionic 上游包（mesa / libglvnd / openal-soft / Vulkan ICD），
  它们不链进 `libaurora_launcher_lib.so`，用户可随时替换或删除。
- 衍生线（`aurora-launcher-android-gpl3`）承接别人做好的成品：Amethyst 的 `SDL-release.aar`
  （实测含 arm64 `libSDL3.so` 2,040,128 B、armv7 1,310,804 B，只导出 `JNI_OnLoad`、
  `Java_org_libsdl_app*` 为 0）、`lwjgl-3.4.1-natives-release.aar`、`openal-soft-release.aar`、
  `angle-release.aar`、`kopper-zink-release.aar`，以及 FCL 的窗口层
  （`org/lwjgl/glfw/CallbackBridge.java` 22,652 B、`native_hooks/sdl_hook.c`）。
- 一个必须看清的坑：Amethyst 树里 `org/libsdl/app/SDLSurface.java` 的文件头写着 zlib，
  内容却 `import static org.lwjgl.glfw.CallbackBridge.windowWidth`——**它已经被改成耦合自己的
  GPL 窗口层了**。看文件头判断许可会误判，得看内容。自研线要这份胶水就只能取 SDL 上游原始版本。

顺带一句：`gl4es` 是 GPL，所以档位表里那一格在自研线上永远只能显示「需要外部提供」，
不能因为我们能下载它就说它是自研能力。

## 触屏注入层：MC 的事件契约、三条状态通道与可自定义映射

> 代码：`src-tauri/src/android_input.rs`（1,589 行 / 15 个单元测试）与
> `src-tauri/gen/android/app/src/main/java/com/aurora/launcher/AuroraInputOverlay.kt`（794 行）。
> 状态：**已通过桌面测试、两档交叉编译与整包出包链路；尚未在真机上验证**（装机被
> `INSTALL_FAILED_USER_RESTRICTED` 拦下）。按本页口径，没上屏验证过的事实一律标注状态。

### 为什么只能合成鼠标 + 键盘

MC 26.4 的 `SDLEventHandler.pollEvents()` 只认这几类事件（`javap -c` 数出来的分派表，不是猜的）：

| SDL 事件 | 值 | 游戏里的用途 |
| --- | --- | --- |
| `KEY_DOWN` / `KEY_UP` | 768 / 769 | `InputConstants` 的按键表 |
| `TEXT_EDITING` / `TEXT_INPUT` | 770 / 771 | 聊天框、命名框的打字 |
| `KEYMAP_CHANGED` | 772 | 键盘布局切换 |
| `MOTION` / `BUTTON_DOWN` / `BUTTON_UP` / `WHEEL` | 1024–1027 | 指针移动、点击、滚轮切快捷栏 |
| `DROP_FILE` / `DROP_TEXT` / `DROP_BEGIN` | 4096 / 4098 / 4099 | 拖放 |

**没有任何触屏 / 手指分支**。所以「点得动、挖得掉、打得了怪、能跑步游泳、能打字发指令」这件事，
唯一的路径是把手指翻译成一个鼠标加一块键盘——这也意味着这一层不需要改游戏本体一个字节，
不需要 mixin、不需要注字节码，与 `gl4es` / FCL 那类「改窗口层」的做法完全无关。

### 三条状态通道，缺一条就是静默失败

| 通道 | 原生 API | 谁在读 | 只喂别的通道的后果 |
| --- | --- | --- | --- |
| 事件队列 | `SDL_PushEvent` | `pollEvents()` 的分派表 | `InputConstants.isKeyDown` 不看队列 → 走路键时好时坏 |
| 状态数组 | `SDL_GetKeyboardState` | `InputConstants.isKeyDown` 每帧轮询 | **`PushEvent` 不会更新这个数组** → 按住类动作（疾跑、潜行、持续挖方块）全部无效 |
| 修饰键 | `SDL_SetModState` | 鼠标事件的按钮修饰位**现问这里** | 按键事件体里的 `mod` 字段不算数 → Shift+点击这类组合对不上 |

鼠标还得**同时给绝对坐标与相对位移**：`MouseHandler.onMove(window, x, y, dx, dy)` 在指针抓取
状态下用 `dx/dy`，未抓取时用 `x - xpos`。只给一种的表现是「转视角正常，但菜单里点偏」。
`window == 0` 是被接受的，所以不需要真的拿到 SDL 的 `SDL_Window*`。

文本必须走 `TEXT_INPUT`（771）而不是逐键 `KEY_DOWN`——那是输入法那条路。而且
`SDL_AddEvent` **接管** `event.text.text` 并用 `SDL_free` 释放，所以字符串只能用 `SDL_malloc`
分配、交出去之后绝不自己释放；只有 push 失败时才由我们 `SDL_free`。这条写错的表现是
偶发崩溃或堆损坏，而不是「打字没反应」，最难查。

### SDL3 ABI 事实（对着 tag `4efb4a0` 的头逐字段核对，并进了测试断言）

- `sizeof(SDL_Event) == 128`（`static assert` 在测试里钉住）。
- 字段偏移：`KeyboardEvent` kind@24 scancode@28 mod@32 down@34 repeat@36 padding@37；
  `MotionEvent` state@24 x@28（绝对）… xrel@40（相对写回）；`ButtonEvent` button@24 down@25 x@28；
  `WheelEvent` x@24 direction@32 integer_y@48；`TextInputEvent` text@24。
- `SDL_Button` 与掩码：`SDL_BUTTON_LEFT=1 MIDDLE=2 RIGHT=3`，
  `SDL_BUTTON_MASK(X) = 1u << ((X) - 1)` → 左 1 / 中 2 / 右 4；`state` 字段放的是掩码，不是按钮号。
- 可打印键码就是 ASCII：字母**小写**、`RETURN=0x0d`、`ESC=0x1b`、`BACKSPACE=0x08`、`TAB=0x09`、
  `SPACE=0x20`、`SLASH=0x2f`、`DELETE=0x7f`；不可打印的是 `SDLK_SCANCODE_MASK (1u<<30) | scancode`。
  注意 `ZERO` 的 scancode 是 39 而不是 30（数字 1–9 = 30–38），所以 `'0'` 这个特例不能按算式推。
- 用到的导出符号七个：`SDL_PushEvent`、`SDL_GetKeyboardFocus`、`SDL_GetKeyboardState`、
  `SDL_GetModState`、`SDL_SetModState`、`SDL_GetWindowSize`、`SDL_malloc`（`exports.txt` 共 1,269 个 `SDL_*@@SDL3`）。
  解析时七个都在才认为注入层就绪，缺任何一个就退回「没有屏上控件」，绝不半接线。

**scancode 是 HID 使用表顺序，不是键盘物理排布**：字母按 A=4…Z=29 字母序，所以
Q=20、R=21、T=23，而不是按物理位置猜的 16/17/19；S=22、W=26、E=8、D=7、F=9、C=6、X=27；
数字 1–9 = 30–38、0 = 39；`RETURN=40 ESC=41 BACKSPACE=42 TAB=43 SPACE=44 MINUS=45 EQUALS=46 SLASH=56`；
`F1=58 F3=60 F5=62`；方向键 `RIGHT=79 LEFT=80 DOWN=81 UP=82`；修饰键
`LCTRL=224 LSHIFT=225 LALT=226 LGUI=227 RCTRL=228 RSHIFT=229`。
这一条本轮真踩过：猜值能编过、测试能过一半、真机上「聊天」键静默发到别的键。
现在 `keymap_roundtrip` 与 `broken_keymap_entries_are_dropped_not_fatal` 两个测试都把
`sc::Q == 20` 当断言写着，改错就红。

### 动作目录与自定义映射：语义全在 Rust，Kotlin 只画几何

`ACTIONS` 是 27 条 `ActionSpec{id,label,desc,group,hold,default}`，分 5 组
（移动 / 姿态 / 交互 / 界面 / 快捷栏）。三条设计约束：

1. **摇杆不绑 scancode，绑动作 id**。`STICK_IDS = ["forward","back","left","right"]`，
   摇杆向量 → `stick_axes(vx, vy, dead_zone)` → 该按住哪些 id → 查当前映射 → 发键。
   所以把「前进」改成方向键，摇杆真的跟着变；`stick_targets_are_action_ids_not_scancodes` 钉住这点。
2. **存档只写与默认不同的条目**（`{"command":{"kind":"key","code":56}}`）。默认表将来改了，
   旧存档不会把过时的键塞回来。解析时认不出的动作名 / kind / 越界 code 一律丢掉——
   键位表是用户能改的，改坏了最多是「这个键没反应」，不该让整份映射失效。
3. **`nativeSetBinding` 换键时先用旧绑定发一次抬起**。否则那个槽位正按着就换绑定，旧键永远
   卡在下行状态（人物一直往前走的经典成因）。`nativeKeymapApply` 同理，先 `nativeReleaseAll`，
   并打一行「换映射时松开了 N 个按住的槽位」。

按住集合是**每次重算**而不是增量维护（`refresh_masks` 从 `held` 重新折算鼠标掩码与修饰键），
这样任何一条路径漏发 UP 也不会漂移。「屏幕上显示可执行操作」的数据源就是这份目录
（`catalog_json`：分组、动作、说明、当前绑定、34 个候选项、摇杆占的四条），
Kotlin 侧渲染它，所以面板写着什么键，按下去发出去的就是什么键。

### 验证口径

```bash
cd src-tauri
cargo test --offline --lib android_input   # 15 个测试，桌面就能跑（事件布局 cfg 只在 64 位断言）
cargo check --offline --target aarch64-linux-android --lib
cargo check --offline --target armv7-linux-androideabi --lib   # 32 位那遍才是真门
```

把语义放在 Rust 正是为了让 `cargo test` 覆盖得到：桌面 `cargo check` 默认根本不编译
`cfg(target_os = "android")`，所以事件构造、映射折算、目录 JSON 这些纯逻辑必须能在桌面上测。
真机那一轮的判据也写死在这里：屏幕上有帧、按键有反应、挖得掉方块、打字进得去，
并且 logcat 里 `aurora-input` 打出「窗口 ID / 窗口尺寸 / 光标 / 按住槽位 / 改过的键位数 / 灵敏度」
那行诊断，才算这一层成立。

## 结论

这套 Android 启动链路把原本容易混在一起的问题拆成了五层：

- **计划层**回答实例是否完整、是否需要特定 Java。
- **设备层**回答 SELinux、W^X、ABI、API 级别、exec 与 dlopen 的真实能力。
- **渲染档位层**回答“哪一组 `org.lwjgl.*.libname` + 环境变量能在这台机器上找到 Mesa / ANGLE / GL4ES”，并把命中项与缺项原样留在实例日志。
- **图形层**用 EGL 候选退避证明 Surface 能画出画面，并提供 EGL current 的生命周期；GLES 3 入口点一律通过 `eglGetProcAddress` 动态取，GLES 2 上的扩展列表回退到 `GL_EXTENSIONS` 字符串统计。
- **反射层**把进程内启动拆成六个可观测阶段，保留失败前面的每一步。
- **输入层**回答「这块屏上没有鼠标键盘的设备，怎么被游戏当成有」：把手指翻译成 MC 本来就认的
  鼠标 / 键盘事件，三条状态通道同时喂，映射与语义都在 Rust 里被桌面测试覆盖。

对外交接则采取保守策略：不内嵌 GPL 运行层，只做 mrpack 导出、`content://` 转发和共享目录备份，把选择权完全留给用户已安装的应用。picker 在 Android 上的空结果也是同样的原则——宁可让上层显式处理，也不伪造本地路径。

当前最需要注意的风险，仍是 Surface 线程同步运行 `main` 的模型：它保证了 LWJGL EGL 所要求的线程绑定语义，但也意味着游戏活跃期间这一页不会被回收。另外，26.4+ 下 `WindowBackend::Sdl` 会让所有档位都因为 `sdl_ready == false` 而被拒绝——这是窗口后端换家导致的真实边界，不能被一个默认档位糊过去。未来若想延长在线时间，应该围绕这个线程设计明确的事件边界，而不是简单地在闭包里直接阻塞。