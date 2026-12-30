//! 本机运行条件探针。
//!
//! 桌面端起 Java 是既定事实，安卓端行不行却取决于机型：Android 9/10 起，应用域 SELinux 策略
//! 与 W^X 会拒绝执行应用私有目录里的文件，而这正是"把 JRE 放进 APK 数据目录再 exec"这条路线的
//! 生死线。与其按 API 级别推断，不如在真机上写一个 `chmod 755` 的脚本再 exec 一次，把结果读回来。
//!
//! 这里只负责采集事实，不承诺"这台能跑 Minecraft"——最终判定还得真机跑一次。

use serde::Serialize;
use std::fs;
use std::path::Path;
use tauri::Manager;

/// 探针结果。字段名与 `src/api.ts` 里的 `DeviceProbe` 保持一致。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceProbe {
    pub android: bool,
    /// `arm64` / `armv7` / `x86_64` / `x86`，决定该取哪套 native 运行层。
    pub abi: String,
    pub bitness: u8,
    /// Android API 级别，非安卓或读不到时为 0。
    pub api_level: i32,
    pub model: String,
    /// GPU 线索：sysfs 里的型号，读不到时退化为 `Build.SOC_MODEL` / `Build.HARDWARE`。
    pub gpu_hint: String,
    pub ram_total_mib: u64,
    pub cpu_cores: usize,
    /// `Enforcing` / `Permissive` / `unknown`。
    pub selinux: String,
    /// 能否执行应用私有目录里 `chmod 755` 的文件。
    pub exec_ok: bool,
    pub exec_detail: String,
    /// 能否 dlopen 应用私有目录里的共享库。进程内起 JVM（dlopen libjli + JLI_Launch）只看这条，
    /// 跟 exec 是两条独立判定。
    pub dlopen_ok: bool,
    pub dlopen_detail: String,
}

/// 与 compat.rs 的 `NativeArch::label` 用同一套说法。
fn host_abi() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "arm" => "armv7",
        "x86_64" => "x86_64",
        "x86" => "x86",
        _ => "unknown",
    }
}

fn read_first_line(path: &Path) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| {
            text.lines()
                .next()
                .map(|line| line.trim().to_string())
                .filter(|value| !value.is_empty())
        })
}

pub(crate) fn ram_total_mib() -> u64 {
    // /proc/meminfo 首行形如 "MemTotal:       15728640 kB"
    fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|text| {
            text.lines().find_map(|line| {
                line.strip_prefix("MemTotal:")
                    .and_then(|rest| rest.trim().split_whitespace().next())
                    .and_then(|value| value.parse::<u64>().ok())
            })
        })
        .map(|kb| kb / 1024)
        .unwrap_or(0)
}

fn selinux_mode() -> String {
    match read_first_line(Path::new("/sys/fs/selinux/enforce")).as_deref() {
        Some("1") => "Enforcing".to_string(),
        Some("0") => "Permissive".to_string(),
        _ => "unknown".to_string(),
    }
}

/// 先试 sysfs 里的显式型号，再退化到 SoC 名——Adreno 还是 Mali 直接决定 GL4ES/ANGLE 怎么挑。
fn gpu_hint(soc_model: &str, hardware: &str) -> String {
    for path in [
        "/sys/class/kgsl/kgsl-3d0/gpu_model",
        "/sys/class/misc/mali0/device/gpuinfo",
    ] {
        if let Some(value) = read_first_line(Path::new(path)) {
            return value;
        }
    }
    if !soc_model.is_empty() {
        return soc_model.to_string();
    }
    if !hardware.is_empty() {
        return hardware.to_string();
    }
    "unknown".to_string()
}

fn detail(action: &str, reason: &str) -> String {
    format!("{action}失败：{reason}")
}

/// 往应用缓存目录写一个 shell 脚本，`chmod 755` 后试着执行——这就是 exec 能力的一手判据。
fn exec_probe(dir: &Path) -> (bool, String) {
    let script = dir.join("aurora-probe.sh");
    if let Err(error) = fs::create_dir_all(dir) {
        return (false, detail("建探针目录", &error.to_string()));
    }
    if let Err(error) = fs::write(&script, b"#!/system/bin/sh\necho aurora-probe-ok\n") {
        return (false, detail("写探针脚本", &error.to_string()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(error) = fs::set_permissions(&script, fs::Permissions::from_mode(0o755)) {
            return (false, detail("chmod", &error.to_string()));
        }
    }
    match std::process::Command::new(&script).output() {
        Ok(output) if output.status.success() => {
            let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if text.contains("aurora-probe-ok") {
                (
                    true,
                    "可以执行应用私有目录里的程序：这台机器没有把“自带运行层”这条路堵死。".to_string(),
                )
            } else {
                (true, format!("执行成功但输出对不上：{text}"))
            }
        }
        Ok(output) => (false, format!("执行返回非零退出码 {:?}", output.status.code())),
        Err(error) => {
            let reason = match error.kind() {
                std::io::ErrorKind::PermissionDenied => {
                    "应用私有目录被判定为不可执行（W^X / SELinux），自带运行层得换放置目录或用 loader。"
                        .to_string()
                }
                std::io::ErrorKind::InvalidData => {
                    "内核不认这个可执行格式（ENOEXEC），需要 ELF loader 而不是直接 exec。".to_string()
                }
                std::io::ErrorKind::NotFound => "系统里找不到解释器，探针测不出结论。".to_string(),
                kind => format!("{kind:?}"),
            };
            (false, reason)
        }
    }
}

/// bionic 的 `RTLD_*` 数值在 LP32 和 LP64 上不是一套：NDK 的 `<dlfcn.h>` 里 LP64 是
/// `RTLD_NOW=0x2 / RTLD_GLOBAL=0x100`，LP32 却是 `RTLD_NOW=0 / RTLD_GLOBAL=0x2`
/// （头文件自己写着 "LP32 is broken for historical reasons"）。按 LP64 的数值在
/// 32 位机上 dlopen，linker 回 `invalid flags to dlopen: a`，一个库都进不来——
/// 真机上第一次跑进程内自检就是撞在这。
#[cfg(target_os = "android")]
pub(crate) fn dlopen_now_global() -> std::os::raw::c_int {
    dlopen_flags(std::mem::size_of::<usize>() * 8, true)
}

/// 只要求「立刻解析」，符号不外泄给别的库。LP32 上 `RTLD_NOW` 就是 0。
#[cfg(target_os = "android")]
pub(crate) fn dlopen_now_local() -> std::os::raw::c_int {
    dlopen_flags(std::mem::size_of::<usize>() * 8, false)
}

const fn dlopen_flags(width: usize, global: bool) -> std::os::raw::c_int {
    if width == 64 {
        if global {
            0x0002 | 0x00100
        } else {
            0x0002
        }
    } else if global {
        0x0002
    } else {
        0x0000
    }
}

/// dlopen 在 Android 上就是 libc 里的符号，不必额外依赖 libc crate。
#[cfg(target_os = "android")]
mod ffi {
    use std::os::raw::{c_char, c_int, c_void};

    extern "C" {
        pub fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
        pub fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        pub fn dlclose(handle: *mut c_void) -> c_int;
        pub fn dlerror() -> *mut c_char;
        pub fn __system_property_get(name: *const c_char, value: *mut c_char) -> c_int;
    }
}

/// 起 JVM 之前就得知道机型身份，这时候还没有 Java 层，只能读 bionic 属性区。
/// 读不到一律返回空串：属性名在部分 ROM 上被裁掉，不该因此让自检失败。
#[cfg(target_os = "android")]
pub(crate) fn system_property(key: &str) -> String {
    use std::ffi::CString;

    const VALUE_MAX: usize = 92; // bionic PROP_VALUE_MAX - 1
    let Ok(name) = CString::new(key) else {
        return String::new();
    };
    let mut buf = vec![0u8; VALUE_MAX + 1];
    let written = unsafe {
        ffi::__system_property_get(
            name.as_ptr(),
            buf.as_mut_ptr() as *mut std::os::raw::c_char,
        )
    };
    if written <= 0 {
        return String::new();
    }
    let len = (written as usize).min(VALUE_MAX);
    String::from_utf8_lossy(&buf[..len]).trim().to_string()
}

/// 桌面端没有属性区，返回空串让调用方自己决定要不要下发。
#[cfg(not(target_os = "android"))]
pub(crate) fn system_property(_key: &str) -> String {
    String::new()
}

/// API 等级（`ro.build.version.sdk`），拿不到时为 0。
pub(crate) fn api_level() -> i32 {
    system_property("ro.build.version.sdk").parse().unwrap_or(0)
}

/// SoC 名字，给 `-Dcpu.name` 用。新 ROM 才导出了 `ro.soc.model`，
/// 老机器退回 `ro.hardware`（总归比让 oshi 一类库自己去猜强）。
pub(crate) fn soc_name() -> String {
    let model = system_property("ro.soc.model");
    if !model.is_empty() {
        return model;
    }
    system_property("ro.hardware")
}

/// 复制一个依赖干净的系统库到应用私有目录再 dlopen：FCL 那条"进程内起 JVM"的路线只需要
/// linker 允许从数据目录加载，跟能不能 exec 无关，所以这两件事要分开测。
#[cfg(target_os = "android")]
fn dlopen_probe(dir: &Path) -> (bool, String) {
    use std::ffi::{CStr, CString};

    let candidates: &[&str] = if cfg!(target_pointer_width = "64") {
        &["/system/lib64/libz.so", "/apex/com.android.runtime/lib64/bionic/libz.so"]
    } else {
        &["/system/lib/libz.so", "/apex/com.android.runtime/lib/bionic/libz.so"]
    };
    let Some(source) = candidates.iter().map(Path::new).find(|path| path.exists()) else {
        return (false, "找不到可复制的系统库，dlopen 探针没测成。".to_string());
    };
    if let Err(error) = fs::create_dir_all(dir) {
        return (false, detail("建探针目录", &error.to_string()));
    }
    let target = dir.join("libauroraprobe.so");
    if let Err(error) = fs::copy(source, &target) {
        return (false, detail("复制探针库", &error.to_string()));
    }
    let outcome = (|path: &Path| -> (bool, String) {
        let Ok(c_path) = CString::new(path.to_string_lossy().as_ref()) else {
            return (false, "探针路径里有 NUL，无法传给 dlopen。".to_string());
        };
        let handle = unsafe { ffi::dlopen(c_path.as_ptr(), dlopen_now_local()) };
        if handle.is_null() {
            let message = unsafe { CStr::from_ptr(ffi::dlerror()) }
                .to_string_lossy()
                .to_string();
            return (false, format!("dlopen 被拒：{message}"));
        }
        let symbol = CString::new("uncompress").map(|name| unsafe { ffi::dlsym(handle, name.as_ptr()) });
        unsafe { ffi::dlclose(handle) };
        match symbol {
            Ok(pointer) if !pointer.is_null() => (
                true,
                "可以从应用私有目录 dlopen 共享库：进程内起 JVM 这条路 linker 没堵。".to_string(),
            ),
            Ok(_) => (false, "库加载了但取不到符号，linker 可能只放行了部分路径。".to_string()),
            Err(_) => (false, "符号名里有 NUL，探针没测成。".to_string()),
        }
    })(&target);
    let _ = fs::remove_file(&target);
    outcome
}

#[cfg(not(target_os = "android"))]
fn dlopen_probe(_dir: &Path) -> (bool, String) {
    (false, "桌面端不做这个探针。".to_string())
}

#[cfg(target_os = "android")]
mod android {
    use jni::objects::JString;

    #[derive(Default)]
    pub struct Info {
        pub api_level: i32,
        pub model: String,
        pub hardware: String,
        pub soc_model: String,
    }

    /// 挂起的 Java 异常必须读走并清掉，否则同一个 JNIEnv 上后面的调用会连带失败——
    /// 这个坑复用 handoff 里已经踩过一遍的处理。
    fn drain(env: &mut jni::JNIEnv<'_>) {
        crate::handoff::take_exception(env);
    }

    fn string_field(env: &mut jni::JNIEnv<'_>, class: &str, field: &str) -> String {
        let Ok(clazz) = env.find_class(class) else {
            drain(env);
            return String::new();
        };
        let Ok(value) = env.get_static_field(&clazz, field, "Ljava/lang/String;") else {
            drain(env);
            return String::new();
        };
        let Ok(obj) = value.l() else {
            drain(env);
            return String::new();
        };
        if obj.is_null() {
            return String::new();
        }
        let as_string: &JString = (&obj).into();
        let text = match env.get_string(as_string) {
            Ok(text) => String::from(text),
            Err(_) => {
                drain(env);
                return String::new();
            }
        };
        drain(env);
        text
    }

    pub fn collect() -> Info {
        let Ok(vm) = (unsafe { jni::JavaVM::from_raw(ndk_context::android_context().vm().cast()) })
        else {
            return Info::default();
        };
        let Ok(mut env) = vm.attach_current_thread() else {
            return Info::default();
        };
        let api_level = env
            .find_class("android/os/Build$VERSION")
            .ok()
            .and_then(|class| {
                env.get_static_field(&class, "SDK_INT", "I")
                    .ok()
                    .and_then(|value| value.i().ok())
            })
            .unwrap_or(0);
        drain(&mut env);
        Info {
            api_level,
            model: string_field(&mut env, "android/os/Build", "MODEL"),
            hardware: string_field(&mut env, "android/os/Build", "HARDWARE"),
            soc_model: string_field(&mut env, "android/os/Build", "SOC_MODEL"),
        }
    }
}

/// 非安卓端没有 Java 层，给一个空壳让上层代码不必到处 cfg。
#[cfg(not(target_os = "android"))]
mod android {
    #[derive(Default)]
    pub struct Info {
        pub api_level: i32,
        pub model: String,
        pub hardware: String,
        pub soc_model: String,
    }

    pub fn collect() -> Info {
        Info::default()
    }
}

pub fn probe(app: &tauri::AppHandle) -> Result<DeviceProbe, String> {
    let android = cfg!(target_os = "android");
    let dir = app
        .path()
        .app_cache_dir()
        .map_err(|error| error.to_string())?
        .join("runtime-probe");
    let (exec_ok, exec_detail) = if android {
        exec_probe(&dir)
    } else {
        (false, "桌面端不做这个探针。".to_string())
    };
    let (dlopen_ok, dlopen_detail) = dlopen_probe(&dir);
    let info = android::collect();
    Ok(DeviceProbe {
        android,
        abi: host_abi().to_string(),
        bitness: if cfg!(target_pointer_width = "64") {
            64
        } else {
            32
        },
        api_level: info.api_level,
        model: info.model,
        gpu_hint: gpu_hint(&info.soc_model, &info.hardware),
        ram_total_mib: ram_total_mib(),
        cpu_cores: std::thread::available_parallelism()
            .map(|value| value.get())
            .unwrap_or(0),
        selinux: selinux_mode(),
        exec_ok,
        exec_detail,
        dlopen_ok,
        dlopen_detail,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dlopen_flags_split_by_pointer_width_like_bionic() {
        assert_eq!(dlopen_flags(64, false), 0x0002);
        assert_eq!(dlopen_flags(64, true), 0x0002 | 0x00100);
        assert_eq!(dlopen_flags(32, false), 0x0000);
        assert_eq!(dlopen_flags(32, true), 0x0002);
        // 32 位上把 LP64 的 GLOBAL=0x100 或 glibc 的 0x8 传下去，linker 会回
        // "invalid flags to dlopen"，一个库都进不来（真机第一次自检就撞在这）。
        assert_eq!(dlopen_flags(32, true) & 0x00100, 0);
        assert_eq!(dlopen_flags(64, true) & 0x00100, 0x00100);
    }

    #[test]
    fn abi_labels_stay_in_known_set() {
        assert!(matches!(
            host_abi(),
            "arm64" | "armv7" | "x86_64" | "x86" | "unknown"
        ));
    }

    #[test]
    fn meminfo_parsing_survives_missing_file() {
        // 桌面 CI 上没有 /proc/meminfo，读不到就报 0，不能让探针炸掉。
        assert_eq!(read_first_line(Path::new("/proc/nope")), None);
        let _ = ram_total_mib();
    }

    #[test]
    fn detail_carries_the_reason() {
        assert_eq!(detail("chmod", "denied"), "chmod失败：denied");
    }
}
