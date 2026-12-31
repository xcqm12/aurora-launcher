# 安卓启动链与进程内 JVM

<cite>
**本文档引用的文件**
- [android_boot.rs](file://src-tauri/src/android_boot.rs)
- [android_gl.rs](file://src-tauri/src/android_gl.rs)
- [android_renderer.rs](file://src-tauri/src/android_renderer.rs)
- [android_runtime.rs](file://src-tauri/src/android_runtime.rs)
- [handoff.rs](file://src-tauri/src/handoff.rs)
- [picker.rs](file://src-tauri/src/picker.rs)
- [device.rs](file://src-tauri/src/device.rs)
</cite>

## 目录

1. [引言](#引言)
2. [项目结构](#项目结构)
3. [核心组件](#核心组件)
4. [架构总览](#架构总览)
5. [详细组件分析](#详细组件分析)
6. [依赖关系分析](#依赖关系分析)
7. [性能与风险](#性能与风险)
8. [故障排查指南](#故障排查指南)
9. [结论](#结论)

## 引言

这一组代码负责 Aurora 启动器在 Android 上的两个关键流程：

- **实例导出并交给外部运行层**。Aurora 不直接捆绑 GPL 的安卓 Minecraft 运行层，而是把实例打包成 `.mrpack`，用 `FileProvider` 生成 `content://` 链接，再交给系统选择 FCL、Zalith 或 Amethyst 来导入。
- **同一进程内拉起游戏 JVM**。桌面端通过子进程管线启动 Java；Android 端则尝试把已有的 `javaHome` 初始化到当前进程，再在 EGL 已经 current 的 Surface 线程上，用 URLClassLoader 加载真 classpath、反射调用主类 `main`，并把每个阶段的结果按顺序记录下来。

前者解决“怎么交出去”，后者回答“如果进程内这条路上还能走哪几步”。两者都共享 Android JNI 工具与异常清理习惯，并且都在缺少 Java 上下文时给出可操作的失败信息。

[本节为概念说明，不涉及具体实现细节引用]

## 项目结构

五个 Rust 源文件分别承担不同职责：

| 文件 | 职责 | 运行平台条件 |
| --- | --- | --- |
| [android_boot.rs](file://src-tauri/src/android_boot.rs) | 构建 `AndroidPlan`、准备 classpath、选择 Java 运行时与渲染预设、进入 Surface 线程执行六阶段 Java 自检 | Android 侧实际排队；非 Android 只返回计划 |
| [android_gl.rs](file://src-tauri/src/android_gl.rs) | 从 Kotlin `Surface` 取出 `ANativeWindow`，自己创建 EGL Display / Config / Context / Surface，执行探测帧；当前 thread 已 current 后调用 `boot_on_surface` 中的工作函数 | Android |
| [handoff.rs](file://src-tauri/src/handoff.rs) | 把实例导出为 `.mrpack`，构造 FileProvider URI 和 `ACTION_VIEW` Intent，探测可用目标，写 MediaStore 下载目录，组装结果 | Android |
| [picker.rs](file://src-tauri/src/picker.rs) | rfd 对话框封装；Android 上整个模块退化为空结果，由其他路径接管 | 全部平台 |
| [device.rs](file://src-tauri/src/device.rs) | 采集 ABI、API 级别、GPU 线索、内存与线程数，并在应用私有目录里执行可执行探针与 dlopen 探针 | Android 提供完整探针；非 Android 返回最小数据 |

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
    Plan --> Loader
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
- [android_gl.rs:300-440](file://src-tauri/src/android_gl.rs#L300-L440)
- [android_boot.rs:1-220](file://src-tauri/src/android_boot.rs#L1-L220)
- [handoff.rs:20-190](file://src-tauri/src/handoff.rs#L20-L190)
- [device.rs:1-180](file://src-tauri/src/device.rs#L1-L180)

**章节来源**
- [android_boot.rs:1-60](file://src-tauri/src/android_boot.rs#L1-L60)
- [android_gl.rs:1-30](file://src-tauri/src/android_gl.rs#L1-L30)
- [handoff.rs:1-40](file://src-tauri/src/handoff.rs#L1-L40)
- [picker.rs:1-15](file://src-tauri/src/picker.rs#L1-L15)
- [device.rs:1-20](file://src-tauri/src/device.rs#L1-L20)

## 核心组件

### AndroidPlan 与进程内启动前提

进程内启动的第一步不是直接起 JVM，而是算出本次启动需要的完整计划。计划包含客户端 jar、classpath、缺失库列表、原生包目录、主类名、所需最低 Java 版本和真实游戏参数。它同时充当“还没装完”和“能继续走”的分水岭：

1. 计算 plan 失败时，`BootAttempt` 停在“计划”阶段。
2. 把客户端 jar 放在 classpath 最前面，其余 jar 跟随其后。
3. 如果最终 classpath 为空，说明 jar 未安装完成，提示用户回到安装包页面。
4. 桌面端在这里直接退出，明确说明走子进程管线。
5. Android 端才真正进入 `boot_android`。

JVM 实例只能有一个。进程内先 `ensure_jvm`，得到之后才能查询 `java.version`，也才能在后续附加线程时用同一个虚拟机。Java 主版本不满足要求时不能自动换 JVM，因为一个进程中只能存在一个 JVM，只能通过重启启动器来重置。

**章节来源**
- [android_boot.rs:61-160](file://src-tauri/src/android_boot.rs#L61-L160)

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
- [android_gl.rs:300-360](file://src-tauri/src/android_gl.rs#L300-L360)
- [android_gl.rs:380-480](file://src-tauri/src/android_gl.rs#L380-L480)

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
- [android_boot.rs:225-440](file://src-tauri/src/android_boot.rs#L225-L440)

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
- [android_boot.rs:460-535](file://src-tauri/src/android_boot.rs#L460-L535)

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
- [handoff.rs:20-190](file://src-tauri/src/handoff.rs#L20-L190)
- [handoff.rs:200-430](file://src-tauri/src/handoff.rs#L200-L430)
- [handoff.rs:430-775](file://src-tauri/src/handoff.rs#L430-L775)

### 系统选择器降级

picker 模块是一个典型的两态适配：

- 非 Android 使用 rfd，支持单选、多选、选文件夹与保存对话框。
- Android 上由于 `rfd` crate 没有 `aarch64-linux-android` 的实现，所有选择函数直接返回空结果。

这意味着安卓上凡是调用 picker 的入口都必须走“系统文件选择器 + 字节上传”的替代路径，而不是假设能从回调取到本地磁盘路径。Picker 在这里扮演的是“不会静默回退到假路径”的安全护栏。

**章节来源**
- [picker.rs:1-72](file://src-tauri/src/picker.rs#L1-L72)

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
- [device.rs:1-140](file://src-tauri/src/device.rs#L1-L140)
- [device.rs:140-260](file://src-tauri/src/device.rs#L140-L260)
- [device.rs:260-456](file://src-tauri/src/device.rs#L260-L456)

## 架构总览

下图展示一次完整的 Android 自检到进程内启动的时序。注意命令调用是异步落库式的：排队的结果不能通过 `attempt` 的直接返回值获取，必须由前端读取上次结果。

```mermaid
sequenceDiagram
    participant UI as "Tauri 命令"
    participant Boot as "android_boot"
    participant Runtime as "android_runtime"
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
- [android_boot.rs:80-220](file://src-tauri/src/android_boot.rs#L80-L220)
- [android_gl.rs:300-370](file://src-tauri/src/android_gl.rs#L300-L370)

**章节来源**
- [android_boot.rs:80-220](file://src-tauri/src/android_boot.rs#L80-L220)
- [android_gl.rs:300-370](file://src-tauri/src/android_gl.rs#L300-L370)

## 详细组件分析

### AndroidBoot：计划、运行层与表面线程交接

`AndroidBoot` 并不是单纯地把 Java 程序启动起来，而是把问题拆解为“有没有计划”“能不能找到 JVM”“Surface 能不能 current”“反射链哪一段断了”。

它的判断顺序是：

1. 生成 `AndroidPlan`。
2. 拼装类路径，把客户端 jar 前置。
3. 检测缺失 jar 数量并给出补装提示。
4. 桌面端立即返回，避免误解进程内链在任何平台上都有同样含义。
5. Android 端确定 Java Home。
6. 从 jar 集合推导窗口后端，再根据 abi 选择渲染预设。
7. 提前设置环境变量与系统属性。
8. 确保 JVM，并记录 `running_java`。
9. 解压原生文件。
10. 比较实际运行的主版本号与要求版本。
11. 把工作闭包交给 `android_gl::boot_on_surface`。
12. 成功后把阶段文本追加进 `detail`。

值得注意的是，`plan.notes` 会被合并进 detail；natives 解压失败不会中断整条流程，只会作为补充说明出现。这说明“natives 不全”和“反射链失败”在本实现中被视为可以共存的缺陷。

**章节来源**
- [android_boot.rs:80-220](file://src-tauri/src/android_boot.rs#L80-L220)
- [android_boot.rs:225-245](file://src-tauri/src/android_boot.rs#L225-L245)

### AndroidGL：EGL 探测与工作队列

`android_gl` 是一个极小却敏感的 native 边界。它有意不用 `khronos-egl` 与 `gl` 高层 crate，只在离线构建、NDK 兼容性和运行时失败语义之间做取舍。

#### EGL 候选策略

配置选择从“资源最高”逐步退到“完全不指定 API”。五档分别是 ES3 + D24 + S8、ES3 + D16、ES3 + RGB565、ES2 + RGB565 和最后一条去掉 `RENDERABLE_TYPE` 的兜底项。只有当 `eglChooseConfig` 成功、返回 config 数量不为零且 config 指针非空时才接受。返回成功但 `num_config = 0` 的情况被单列为“无匹配”，用于区分“驱动拒绝 token”和“真的没有这个配置”。

#### GLES 扩展计数

扩展查询必须兼顾 GLES 2 与 GLES 3：

- 先用 `GL_NUM_EXTENSIONS` 取数量。
- 有错误位时清空后再继续。
- 能取到 `glGetStringi` 就按索引枚举最多 8192 项。
- 索引枚举结果为 0 时退回 `GL_EXTENSIONS` 的空格分隔字符串统计。
- 空串和 `"—"` 不被计入。

之所以不把 `glGetStringi` 写成编译期链接，是因为部分设备根本没有 `libGLESv3.so`，静态 DT_NEEDED 会让整个启动器连 `System.loadLibrary` 都失败。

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
- [android_gl.rs:400-620](file://src-tauri/src/android_gl.rs#L400-L620)

**章节来源**
- [android_gl.rs:300-420](file://src-tauri/src/android_gl.rs#L300-L420)
- [android_gl.rs:420-624](file://src-tauri/src/android_gl.rs#L420-L624)
- [android_gl.rs:624-683](file://src-tauri/src/android_gl.rs#L624-L683)

### AndroidRenderer：渲染档位预设

FCL / Zalith / Amethyst 在安卓上真正可迁移的优势不是代码，是一句做法：**换渲染后端 = 换一组 `-Dorg.lwjgl.*.libname` 属性 + 一组环境变量 + 一个能被 `dlopen` 到的 `.so`，游戏本体一个字节都不改**。`android_renderer` 把这句话落成一张纯数据表，不含任何上游源码（四家分别是 GPL-3.0 / LGPL-3.0，本仓库 MIT，边界见 README 致谢）。

表内六个档位与它们的前提：

| 档位 | 覆盖的绑定 | 关键 soname / 清单 | 前提 |
| --- | --- | --- | --- |
| `zink` | 桌面 GL（`org.lwjgl.opengl`） | `lib/libGL.so`、`lib/libGLdispatch.so`、`lib/libEGL_mesa.so`、`lib/dri/zink_dri.so`、`share/glvnd/egl_vendor.d/50_mesa.json` | glvnd 的 mesa vendor 清单必须落地，只有 `libGL.so` 会「加载成功但画不出东西」 |
| `turnip` | 同上 + 高通 Vulkan ICD | 再加 `lib/libvulkan.so`、`lib/libvulkan_freedreno.so`、`share/vulkan/icd.d/freedreno_icd.{abi}.json` | 只适用于 Adreno；`{abi}` 在 32 位展开成 `arm` |
| `llvmpipe` | 同上 + lavapipe | `lib/libvulkan_lvp.so`、`share/vulkan/icd.d/lvp_icd.{abi}.json` | CPU 光栅，够验证渲染链通不通，不够玩 |
| `angle` | 只覆盖 `org.lwjgl.opengles` | `opt/angle-android/vulkan/libEGL_angle.so`、`libGLESv2_angle.so` | ANGLE 给的是 GLES，桌面 GL 入口点还得配翻译层，单独用不起来 |
| `system-gles` | 什么都不覆盖 | — | 恒可用；价值是让游戏自己把「缺哪个符号」报出来 |
| `gl4es` | 桌面 GL→GLES 翻译 | `lib/libgl4es_114.so` | Termux main 没有这个包，本仓库也不分发别家编译产物；自备放进 prefix 的 `lib/` 才会被认到 |

**每条判据都是本地核对过的，不是照抄别家字符串**：

- 属性名取自 MC 26.4.1 实际携带的 `lwjgl-3.4.3-mojang.jar`。`org.lwjgl.<module>.libname` 接受绝对路径，且 3.3.3 / 3.3.6 / 3.4.1 / 3.4.3-mojang 里 `org.lwjgl.librarypath` 与 `SharedLibraryLoader` **都还在**——「3.3.6 起被移除」是流传很广的错误结论；这份 jar 还额外有 `org.lwjgl.sdl.libname` 与 `org.lwjgl.opengl.osmesa.libname`。
- soname 与清单路径取自 Termux main 的包文件清单：`libglvnd 1.7.1` 提供 `libGL.so` / `libGL.so.1` / `libGLdispatch.so` / `libGLX.so` / `libEGL.so`；`mesa 26.3.3` 提供 `libEGL_mesa.so`、`libGLX_mesa.so`、`libgallium-26.3.3.so`、`dri/{zink,swrast,virtio_gpu}_dri.so`、`share/glvnd/egl_vendor.d/50_mesa.json`，并且**既没有 `libOSMesa.so` 也没有 `libGL.so`**（所以 osmesa 兜底在 Termux 上根本不成立）；`angle-android` 在 `usr/opt/angle-android/{gl,vulkan,vulkan-null}/` 下给 `libEGL_angle.so` 等四只；`mesa-vulkan-icd-freedreno` / `-swrast` 分别给 `libvulkan_freedreno.so` + `freedreno_icd.aarch64.json`、`libvulkan_lvp.so` + `lvp_icd.aarch64.json`；`vulkan-loader-android 30` 给 `libvulkan.so`；`openal-soft` 给 `libopenal.so`。
- 许可证上 Mesa / glvnd / ANGLE 是 MIT 或 BSD，可以随运行层一起分发；gl4es 与 MobileGlues 系是另一套条款，而且它们在 Termux main 里压根没有包。

求解过程刻意保持"只看事实"：`prefix_roots` 先我们自己的 `<android-runtime>/renderer`、再 Termux 的 `$PREFIX`（同名 `libGL.so` 谁在前用谁）；`resolve` 逐项探 `needs`，把 `gl` / `egl` 两个 soname 解析成绝对路径写成 `-Dorg.lwjgl.{opengl,egl}.libname`，`{prefix}` / `{abi}` 在属性和环境变量两边用同一个值展开（否则会出现「文件认到了、`VK_ICD_FILENAMES` 却指向另一条不存在的路径」这种查不出来的故障）；缺什么就原样列进 `missing`。`java.library.path` 走**追加**而不是替换——覆盖写法会让 Mesa 找不到自己的 `libgallium-*.so`。

**为什么 `pick(..., WindowBackend::Sdl, "auto")` 现在老实返回 `None`**：MC 26.4 起版本 JSON 把 `org.lwjgl:lwjgl-glfw` 换成了 `org.lwjgl:lwjgl-sdl`（26.3-snapshot-3 及以前仍是 glfw，实测版本 JSON 对比得出）。上游各家能顶到 26.3 靠的是自己重写的 `org.lwjgl.glfw` Java 实现（GPL，搬不了），所以他们的「最高 26.3」不是 GPU 或 Java 的限制，而是**窗口后端换家**。Termux main 的 3087 个包里没有 `sdl` / `glfw`，我们也没有 bionic 版 SDL，于是这一档直接报「不可用 + 缺什么」，而不是退回第一个凑数、让用户以为开关坏了。

**章节来源**
- [android_renderer.rs:21-52](file://src-tauri/src/android_renderer.rs#L21-L52)
- [android_renderer.rs:76-201](file://src-tauri/src/android_renderer.rs#L76-L201)
- [android_renderer.rs:221-336](file://src-tauri/src/android_renderer.rs#L221-L336)
- [android_renderer.rs:347-401](file://src-tauri/src/android_renderer.rs#L347-L401)
- [android_boot.rs:119-172](file://src-tauri/src/android_boot.rs#L119-L172)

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
- [handoff.rs:180-360](file://src-tauri/src/handoff.rs#L180-L360)
- [handoff.rs:360-620](file://src-tauri/src/handoff.rs#L360-L620)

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
- [device.rs:1-160](file://src-tauri/src/device.rs#L1-L160)
- [device.rs:160-260](file://src-tauri/src/device.rs#L160-L260)
- [device.rs:320-456](file://src-tauri/src/device.rs#L320-L456)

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
- [picker.rs:1-72](file://src-tauri/src/picker.rs#L1-L72)

**章节来源**
- [picker.rs:1-72](file://src-tauri/src/picker.rs#L1-L72)

## 依赖关系分析

五个模块形成一条清晰的前后依赖链：

```mermaid
graph LR
    Picker["picker.rs"] --> Tauri["Tauri 上层调用"]
    Device["device.rs"] --> Tauri
    Handoff["handoff.rs"] --> Tauri
    Boot["android_boot.rs"] --> Plan["launch::AndroidPlan"]
    Boot --> Runtime["android_runtime"]
    Boot --> GL["android_gl.rs"]
    GL --> JNI["jni + android ndk"]
    Handoff --> JNI
    Handoff --> NdkCtx["ndk_context"]
    Boot --> JNI
    Device --> JNI
    Device --> NdkCtx
```

**图表来源**
- [android_boot.rs:1-220](file://src-tauri/src/android_boot.rs#L1-L220)
- [android_gl.rs:1-35](file://src-tauri/src/android_gl.rs#L1-L35)
- [handoff.rs:1-100](file://src-tauri/src/handoff.rs#L1-L100)
- [picker.rs:1-20](file://src-tauri/src/picker.rs#L1-L20)
- [device.rs:1-40](file://src-tauri/src/device.rs#L1-L40)

依赖要点：

- `android_boot` 同时依赖计划生成、JVM 生命周期与 surface 线程。它是本主题中最靠上层的协调者。
- `android_gl` 是 pure native 层，仅依赖 NDK 与 jni，不需要 Java 类完成 EGL 探测，但需要 `boot_on_surface` 的工作队列才能衔接进程内 JVM。
- `handoff` 与 device 都需要 `ndk_context` 提供的 JavaVM 和 Application Context，但它们访问时机早于大部分 Java 初始化。
- `handoff` 与 device 都复用 `take_exception` 风格处理 Java 异常，防止异常挂住后续 JNI 调用。
- `picker` 与这些模块耦合很弱，只在输入选型处产生行为差异。

**章节来源**
- [android_boot.rs:1-60](file://src-tauri/src/android_boot.rs#L1-L60)
- [handoff.rs:180-210](file://src-tauri/src/handoff.rs#L180-L210)
- [device.rs:200-260](file://src-tauri/src/device.rs#L200-L260)

## 性能与风险

这段代码的性能特征来自 Android 平台的固有约束，而不是单纯的算法复杂度：

| 关注点 | 现状 | 建议 |
| --- | --- | --- |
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
- [android_gl.rs:1-40](file://src-tauri/src/android_gl.rs#L1-L40)
- [android_gl.rs:520-620](file://src-tauri/src/android_gl.rs#L520-L620)

### 自检卡在某个阶段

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
- [android_boot.rs:140-220](file://src-tauri/src/android_boot.rs#L140-L220)

### 选了渲染档位却没换渲染器

先分清两种可能。其一，档位根本没被判为可用：`missing` 里列的就是这台机器真缺的文件（glvnd 在但 mesa 的 `50_mesa.json` 不在，是 `libGL.so` 能加载、画面却起不来的典型组合）。其二，窗口后端是 SDL（26.4 及以后）：这种情况下**任何**档位都不会被选中，日志会写「没有能顶住 SDL 窗口层的渲染档位」，这不是 bug 而是当前没有 bionic 版 SDL 的事实。另外运行期改 `LD_LIBRARY_PATH` 对 linker 无效（进程启动时就缓存过了），库的位置只能靠 `-Dorg.lwjgl.*.libname` 和 `java.library.path`。

**章节来源**
- [android_renderer.rs:347-401](file://src-tauri/src/android_renderer.rs#L347-L401)
- [android_runtime.rs:1-14](file://src-tauri/src/android_runtime.rs#L1-L14)

### 分享按钮点了没反应

首先要区分“没人能接收”和“根本问不出谁”。

1. 先检查 `Download/Aurora/<slug>.mrpack` 是否生成。
2. 如果生成成功但系统没有弹出应用列表，说明三种 mimeType 都返回 0，属于目标运行层尚未安装。
3. 如果提示里带有探测诊断信息，说明 PackageManager 询问过程抛异常，应按提示重装运行层后再试一次。
4. 如果仍然看不到目标，可以让系统自己决定是否报 `ActivityNotFoundException`，这条退路由 `Broken` 分支触发。

**章节来源**
- [handoff.rs:180-360](file://src-tauri/src/handoff.rs#L180-L360)
- [handoff.rs:560-775](file://src-tauri/src/handoff.rs#L560-L775)

### 安卓上文件选择弹窗不出现

这是 picker 的预期行为，不是 bug。`rfd` 在 `aarch64-linux-android` 上无实现，函数统一返回空结果。正确做法是让 UI 层走系统文件选择器并读取上传字节，不要消费该返回值继续拼路径。

**章节来源**
- [picker.rs:1-72](file://src-tauri/src/picker.rs#L1-L72)

### dlopen 探针失败但 exec 成功

二者不是同一种限制。exec 失败代表 Shell 式执行被拦；dlopen 失败代表 linker 不允许从数据目录加载共享库，进而影响 `libjli` + `JLI_Launch` 的进程内 JVM 路径。此时仍可尝试 shell 式方案，或改用运行层自带 Java。

**章节来源**
- [device.rs:200-260](file://src-tauri/src/device.rs#L200-L260)

## 结论

这套 Android 启动链路把原本容易混在一起的问题拆成了四层：

- **计划层**回答实例是否完整、是否需要特定 Java。
- **设备层**回答 SELinux、W^X、ABI、API 级别、exec 与 dlopen 的真实能力。
- **图形层**用 EGL 候选退避证明 Surface 能画出画面，并提供 EGL current 的生命周期。
- **反射层**把进程内启动拆成六个可观测阶段，保留失败前面的每一步。
- **档位层**把「换渲染后端」变成一张只看文件的预设表，能用的档下发绝对路径，不能用的档把缺项写清楚；窗口层换成 SDL 之后这一层暂时没有可用项，这是事实而不是开关坏了。

对外交接则采取保守策略：不内嵌 GPL 运行层，只做 mrpack 导出、`content://` 转发和共享目录备份，把选择权完全留给用户已安装的应用。picker 在 Android 上的空结果也是同样的原则——宁可让上层显式处理，也不伪造本地路径。

当前最需要注意的风险，仍是 Surface 线程同步运行 `main` 的模型：它保证了 LWJGL EGL 所要求的线程绑定语义，但也意味着游戏活跃期间这一页不会被回收。未来若想延长在线时间，应该围绕这个线程设计明确的事件边界，而不是简单地在闭包里直接阻塞。

[本节为总结，不再分析具体文件]