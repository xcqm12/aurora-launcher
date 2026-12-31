//! 实例 → `.mrpack` → 外部安卓运行层（FCL / Zalith / Amethyst）的交接。
//!
//! Aurora 是 MIT，而能跑 Minecraft 的安卓运行层全是 GPL / LGPL / AGPL，内嵌或 fork 都会把
//! APK 变成 copyleft，所以这里只做「导出 + `ACTION_VIEW` 交接」，运行层由用户自己安装。
//! 交接走 FileProvider 的 `content://` URI（`gen/android` 已声明
//! `${applicationId}.fileprovider` + `cache-path "."`），因此不需要任何存储权限。

use serde::Serialize;
use std::path::PathBuf;
use tauri::Manager;

/// 一次交接的结果，前端按 `launched` 决定文案。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoffResult {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub files: usize,
    pub launched: bool,
    pub message: String,
}

/// 交接目录：应用专属缓存目录，FileProvider 的 `cache-path "."` 覆盖得到。
fn handoff_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join("handoff");
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建交接目录失败：{e}"))?;
    Ok(dir)
}

/// 文件名要跨过别的 App 的 pathPattern，只留字母数字和 `-_.`（中文按字母数字保留）。
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    let mut padding = false;
    for ch in name.trim().chars() {
        if ch.is_alphanumeric() || matches!(ch, '-' | '_' | '.') {
            out.push(ch);
            padding = false;
        } else if !padding {
            out.push('_');
            padding = true;
        }
    }
    let trimmed = out.trim_matches(|c: char| c == '_' || c == '.').to_string();
    if trimmed.is_empty() {
        "aurora-instance".to_string()
    } else {
        trimmed
    }
}

/// 候选 mimeType：Modrinth 官方类型 → 历史别名 → zip（部分运行层只登记了压缩包）。
#[cfg(target_os = "android")]
const MRPACK_MIMES: [&str; 3] = [
    "application/x-modrinth-modpack",
    "application/x-mrpack",
    "application/zip",
];

/// MediaStore 的 `relative_path` 相对存储根，得连 `Download/` 一起写，只给子目录会落到 /sdcard 根。
#[cfg(target_os = "android")]
const SHARED_SUBDIR: &str = "Download/Aurora/";

/// 写共享目录时的分块大小：够摊薄 JNI 往返，又不会让一次交接占住几百 MB 堆。
#[cfg(target_os = "android")]
const WRITE_CHUNK: usize = 512 * 1024;

/// 交接的两条出路：系统里有人认领，或者根本没有运行层。
///
/// `note` 带的是探测本身失败的原因——探测不出来时我们照样弹选择器（不能反过来弄丢交接），
/// 但用户看到的「没人接」和「问不出来」得能区分开。
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
enum Handoff {
    /// `startActivity` 已发出；`mime` 是命中的类型，`saved` 表示共享下载目录那份写成了。
    Launched {
        mime: &'static str,
        saved: bool,
        note: String,
    },
    /// 没有任何 App 认领 `.mrpack`；`saved` 是写共享目录的结果。
    NoRuntime { saved: Result<(), String>, note: String },
}

/// 只在探测本身出问题时追加，正常路径不想让用户看到内部术语。
fn diagnostic(note: &str) -> String {
    if note.is_empty() {
        String::new()
    } else {
        format!("（探测：{note}）")
    }
}

fn describe(share: Handoff, file_name: &str) -> (bool, String) {
    match share {
        Handoff::Launched {
            mime,
            saved,
            note,
        } => {
            let tail = if saved {
                format!("列表里没有就在运行层的整合包导入页手动选「下载/Aurora/{file_name}」")
            } else {
                "共享下载目录那份没写成，列表里没有就重新导出一次".to_string()
            };
            (
                true,
                format!(
                    "已交给系统选择运行层（{mime}），挑 FCL / Zalith / Amethyst 后在导入页确认 \
                     {file_name}；{tail}{}",
                    diagnostic(&note)
                ),
            )
        }
        Handoff::NoRuntime { saved, note } => match saved {
            Ok(()) => (
                false,
                format!(
                    "手机里还没有能接收 .mrpack 的运行层。已把包写到「下载/Aurora/{file_name}」，\
                     装好 FCL / Zalith / Amethyst 后在它的整合包导入页选这个文件{}",
                    diagnostic(&note)
                ),
            ),
            Err(e) => (
                false,
                format!(
                    "手机里还没有能接收 .mrpack 的运行层，也没能写进共享下载目录（{e}）；\
                     先装 FCL / Zalith / Amethyst 再点一次{}",
                    diagnostic(&note)
                ),
            ),
        },
    }
}

/// 打包实例并把 `.mrpack` 交给外部运行层。
pub fn export_and_share(app: tauri::AppHandle, instance_id: String) -> Result<HandoffResult, String> {
    let name = crate::packs::instance_name(&app, &instance_id)?;
    let file_name = format!("{}.mrpack", slug(&name));
    let target = handoff_dir(&app)?.join(&file_name);
    let summary = crate::packs::export_pack_to(app.clone(), instance_id, target.display().to_string())?;
    let (launched, message) = describe(share_file(&summary.path, "用哪个运行层打开")?, &file_name);
    Ok(HandoffResult {
        path: summary.path,
        name,
        size: summary.size,
        files: summary.files,
        launched,
        message,
    })
}

/// 重新分享一个已经导出过的整合包（用户在系统面板里点错或取消时用）。
pub fn share_existing(path: String) -> Result<HandoffResult, String> {
    let file = PathBuf::from(&path);
    if !file.is_file() {
        return Err("整合包文件不存在，请重新导出".into());
    }
    let size = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
    let name = file
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let (launched, message) = describe(
        share_file(&path, "用哪个运行层打开")?,
        &file
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default(),
    );
    Ok(HandoffResult {
        path,
        name,
        size,
        files: 0,
        launched,
        message,
    })
}

#[cfg(not(target_os = "android"))]
fn share_file(_path: &str, _title: &str) -> Result<Handoff, String> {
    Err("桌面端没有外部运行层可交接，请直接用「导出整合包」拿到 .mrpack 再导入".into())
}

/// Java 侧异常会一直挂着，后续每个 JNI 调用都连坐失败，报错前必须先读走并清掉。
#[cfg(target_os = "android")]
macro_rules! j {
    ($env:expr, $expr:expr, $what:expr) => {
        match $expr {
            Ok(value) => value,
            Err(err) => {
                let detail = take_exception($env);
                return Err(if detail.is_empty() {
                    format!("{}：{}", $what, err)
                } else {
                    format!("{}：{} / {}", $what, err, detail)
                });
            }
        }
    };
}

/// 拿 PackageManager，两条路都试过才认输。
///
/// Redmi 9A 的 MIUI 上 `Application.getPackageManager()` 直接抛 `NoSuchMethodError`（真机读数），
/// 所以 `getSystemService("package")` 不是「null 时的备胎」，而是抛异常时也必须走到的退路。
#[cfg(target_os = "android")]
fn package_manager<'e>(
    env: &mut jni::JNIEnv<'e>,
    context: &jni::objects::JObject<'_>,
) -> Result<jni::objects::JObject<'e>, String> {
    use jni::objects::{JObject, JValue};

    // 不能用 `j!`：这台 MIUI 上 getPackageManager 是直接抛 NoSuchMethodError 的，
    // 用 j! 就当场返回 Err，下面那条 getSystemService 退路永远走不到。
    // 返回类型是 `android/content/pm/PackageManager`，不是 `android/content/PackageManager`：
    // 描述符写错时 ART 报 NoSuchMethodError，和「这台 ROM 阉了这个方法」一模一样。
    let first_err = match env.call_method(context, "getPackageManager", "()Landroid/content/pm/PackageManager;", &[])
    {
        Ok(value) => match value.l() {
            Ok(pm) if !pm.is_null() => return Ok(pm),
            Ok(_) => "getPackageManager 返回 null".to_string(),
            Err(err) => format!("getPackageManager：{err} / {}", take_exception(env)),
        },
        Err(err) => format!("getPackageManager：{err} / {}", take_exception(env)),
    };

    let svc = j!(env, env.new_string("package"), "构造 SERVICE 名");
    let via_service = j!(
        env,
        env.call_method(
            context,
            "getSystemService",
            "(Ljava/lang/String;)Ljava/lang/Object;",
            &[JValue::Object(svc.as_ref())],
        ),
        "getSystemService(package)"
    );
    let pm: JObject = j!(env, via_service.l(), "PackageManager 取值");
    if pm.is_null() {
        return Err(format!("{first_err}；getSystemService(package) 也返回 null"));
    }
    Ok(pm)
}

/// 有多少 App 声明能接这个 Intent。`Err` = 问不成，调用方按「可能有人接」处理。
///
/// Android 11+ 的包可见性会过滤掉清单 `<queries>` 里没登记的目标，所以 `gen/android`
/// 的清单声明了 `.mrpack` 的三种 mimeType，这个计数才当得了真。
#[cfg(target_os = "android")]
fn resolver_count(
    env: &mut jni::JNIEnv<'_>,
    context: &jni::objects::JObject<'_>,
    intent: &jni::objects::JObject<'_>,
) -> Result<i32, String> {
    use jni::objects::{JObject, JValue};

    let pm = package_manager(env, context)?;
    let list_value = j!(
        env,
        env.call_method(
            &pm,
            "queryIntentActivities",
            "(Landroid/content/Intent;I)Ljava/util/List;",
            &[JValue::Object(intent), JValue::Int(0)],
        ),
        "queryIntentActivities"
    );
    let list: JObject = j!(env, list_value.l(), "List 取值");
    if list.is_null() {
        return Ok(0);
    }
    let size = j!(env, env.call_method(&list, "size", "()I", &[]), "List.size");
    let n = j!(env, size.i(), "List.size 取值");
    Ok(n)
}

/// `.mrpack` 探测器问出来的三种结果。
///
/// `Broken` 和 `Empty` 必须分开：前者是「问不出来」，弹自己的 chooser 就是用户在 selftest9
/// 看到的空面板；后者才是真的没人接，该直接说清楚缺什么。
#[cfg(target_os = "android")]
enum Probe {
    /// 至少一个 App 声明能接，可以安全弹选择器。
    Found,
    /// 三种 mimeType 都问到了确定的零。
    Empty,
    /// 探测调用本身失败（MIUI 的 PackageManager 在工作线程上会抛异常）。
    Broken,
}

/// 把 Intent 直接交给系统，让系统自己挑目标或报错。
///
/// 探测失败时走这条路：`startActivity` 在同一个 Context 上是验证过能用的（渲染自测页就是这么
/// 打开的），它抛 `ActivityNotFoundException` 就等价于「没人接」，比我们的探测可信。
/// 有人接时系统会弹自己的「用哪个应用打开」，那个列表来自框架，不会被我们的包可见性弄空。
#[cfg(target_os = "android")]
fn start_intent(
    env: &mut jni::JNIEnv<'_>,
    context: &jni::objects::JObject<'_>,
    intent: &jni::objects::JObject<'_>,
) -> Result<(), String> {
    use jni::objects::JValue;

    // Application Context 起 Activity 必须带 NEW_TASK；GRANT_READ 在调用方已经挂好了。
    if env
        .call_method(intent, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(0x1000_0000)])
        .is_err()
    {
        let detail = take_exception(env);
        return Err(if detail.is_empty() {
            "Intent.addFlags(NEW_TASK) 调用失败".into()
        } else {
            format!("Intent.addFlags(NEW_TASK) 调用失败：{detail}")
        });
    }
    match env.call_method(context, "startActivity", "(Landroid/content/Intent;)V", &[JValue::Object(intent)]) {
        Ok(_) => Ok(()),
        Err(err) => {
            let detail = take_exception(env);
            Err(format!("startActivity：{err} / {detail}"))
        }
    }
}

/// 往共享下载目录写一份：运行层的文件选择页只认真实文件，不认 `content://`。
///
/// 走 MediaStore 而不是直接写路径——Android 10 起分区存储生效，公共目录只能由 MediaStore
/// 代发，好处是不需要任何存储权限。
#[cfg(target_os = "android")]
fn save_to_downloads(
    env: &mut jni::JNIEnv<'_>,
    context: &jni::objects::JObject<'_>,
    path: &str,
    display_name: &str,
) -> Result<(), String> {
    use jni::objects::{JObject, JValue};

    let sdk_field = j!(
        env,
        env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I"),
        "读 SDK_INT"
    );
    let sdk = j!(env, sdk_field.i(), "SDK_INT 取值");
    if sdk < 29 {
        return Err("Android 10 以下写不进共享下载目录".into());
    }

    let values = j!(env, env.new_object("android/content/ContentValues", "()V", &[]), "new ContentValues");
    // 不写 mime_type：MediaProvider 见到 mime 就把 `_display_name` 换成该 mime 的规范扩展名，
    // `application/zip` 会把「我的新世界.mrpack」悄悄改成「我的新世界.mrpack.zip」（真机读数），
    // 而运行层的导入页按 .mrpack 后缀过滤，多一段 .zip 就选不到。留空时它按文件名猜类型、
    // 原样保存，落盘名和界面文案一致。
    for (key, value) in [("_display_name", display_name), ("relative_path", SHARED_SUBDIR)] {
        let k = j!(env, env.new_string(key), "构造列名");
        let v = j!(env, env.new_string(value), "构造列值");
        // put 是 void，不是 boolean：写成 `Z` 时 ART 报 NoSuchMethodError，共享目录那份永远写不成。
        j!(
            env,
            env.call_method(
                &values,
                "put",
                "(Ljava/lang/String;Ljava/lang/String;)V",
                &[JValue::Object(k.as_ref()), JValue::Object(v.as_ref())],
            ),
            "ContentValues.put"
        );
    }

    let base_value = j!(
        env,
        env.get_static_field(
            "android/provider/MediaStore$Downloads",
            "EXTERNAL_CONTENT_URI",
            "Landroid/net/Uri;",
        ),
        "读 MediaStore.Downloads"
    );
    let base: JObject = j!(env, base_value.l(), "Downloads Uri 取值");
    let resolver_value = j!(
        env,
        env.call_method(context, "getContentResolver", "()Landroid/content/ContentResolver;", &[]),
        "getContentResolver"
    );
    let resolver: JObject = j!(env, resolver_value.l(), "ContentResolver 取值");
    let target_value = j!(
        env,
        env.call_method(
            &resolver,
            "insert",
            "(Landroid/net/Uri;Landroid/content/ContentValues;)Landroid/net/Uri;",
            &[JValue::Object(&base), JValue::Object(&values)],
        ),
        "MediaStore.insert"
    );
    let target: JObject = j!(env, target_value.l(), "insert 返回的 Uri 取值");
    if target.is_null() {
        return Err("MediaStore.insert 返回空 Uri".into());
    }

    let mode = j!(env, env.new_string("w"), "构造写入模式");
    // `openOutputStream(Uri, String)` 返回的是 `java.io.OutputStream`，不是 `ParcelFileDescriptor`
    // ——后者是 `openFileDescriptor`。之前按 PFD 写，ART 直接 NoSuchMethodError，共享目录那份
    // 永远停在「insert 成功、内容没写进去」的空行上。直接用 OutputStream 还能少两次 JNI 往返。
    let stream_value = j!(
        env,
        env.call_method(
            &resolver,
            "openOutputStream",
            "(Landroid/net/Uri;Ljava/lang/String;)Ljava/io/OutputStream;",
            &[JValue::Object(&target), JValue::Object(mode.as_ref())],
        ),
        "openOutputStream"
    );
    let out: JObject = j!(env, stream_value.l(), "OutputStream 取值");
    if out.is_null() {
        return Err("openOutputStream 返回空流".into());
    }

    // 分块读，不把整包读进内存：几百 MB 的整合包在 8 GB 内存的手机上，`fs::read` 一把梭
    // 会在 GC 之前先把 Java 堆和 RSS 一起顶爆，表现为点完「交给手机运行层」直接没反应。
    let mut file = std::fs::File::open(path).map_err(|e| format!("打开整合包失败：{e}"))?;
    let mut slab = vec![0u8; WRITE_CHUNK];
    loop {
        let n = std::io::Read::read(&mut file, &mut slab).map_err(|e| format!("读整合包失败：{e}"))?;
        if n == 0 {
            break;
        }
        let chunk = j!(env, env.byte_array_from_slice(&slab[..n]), "构造写入块");
        j!(
            env,
            env.call_method(&out, "write", "([B)V", &[JValue::Object(chunk.as_ref())]),
            "OutputStream.write"
        );
        // 每块一个 JNI 局部引用，函数返回前不会自动收；ART 的局部引用表上限是几百项，
        // 几百 MB 的包上千次迭代不主动释放就是 local reference table overflow 直接 abort。
        j!(env, env.delete_local_ref(chunk), "释放写入块");
    }
    j!(env, env.call_method(&out, "close", "()V", &[]), "关闭输出流");
    Ok(())
}

/// FileProvider 的 authority 是 `${applicationId}.fileprovider`，只能问运行时。
#[cfg(target_os = "android")]
fn fileprovider_authority<'a>(
    env: &mut jni::JNIEnv<'a>,
    context: &jni::objects::JObject<'_>,
) -> Result<jni::objects::JObject<'a>, String> {
    use jni::objects::{JObject, JString};

    let pkg_value = j!(
        env,
        env.call_method(context, "getPackageName", "()Ljava/lang/String;", &[]),
        "getPackageName"
    );
    let pkg: JObject = j!(env, pkg_value.l(), "getPackageName 取值");
    let pkg_ref: &JString = (&pkg).into();
    let pkg_text = String::from(j!(env, env.get_string(pkg_ref), "读包名"));
    let authority = j!(
        env,
        env.new_string(format!("{pkg_text}.fileprovider")),
        "构造 FileProvider authority"
    );
    Ok(authority.into())
}

#[cfg(target_os = "android")]
fn share_file(path: &str, title: &str) -> Result<Handoff, String> {
    use jni::objects::{JObject, JValue};
    use jni::sys::jobject;

    // tao 在 ANativeActivity_onCreate 里把 JavaVM + Application Context 存进 ndk-context。
    let ctx = ndk_context::android_context();
    let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| format!("拿不到 JavaVM：{e}"))?;
    let mut guard = vm
        .attach_current_thread()
        .map_err(|e| format!("无法附着 JVM 线程：{e}"))?;
    let env = &mut *guard;

    let context = unsafe { JObject::from_raw(ctx.context() as jobject) };
    if context.is_null() {
        return Err("Android Context 还没就绪".into());
    }

    let authority = fileprovider_authority(env, &context)?;
    let file_arg = j!(env, env.new_string(path), "构造 File 路径");
    let file = j!(
        env,
        env.new_object("java/io/File", "(Ljava/lang/String;)V", &[JValue::Object(file_arg.as_ref())]),
        "new File"
    );
    let uri_value = j!(
        env,
        env.call_static_method(
            "androidx/core/content/FileProvider",
            "getUriForFile",
            "(Landroid/content/Context;Ljava/lang/String;Ljava/io/File;)Landroid/net/Uri;",
            &[
                JValue::Object(&context),
                JValue::Object(&authority),
                JValue::Object(&file),
            ],
        ),
        "FileProvider.getUriForFile"
    );
    let uri: JObject = j!(env, uri_value.l(), "Uri 取值");
    if uri.is_null() {
        return Err("FileProvider 返回空 Uri：文件不在 cache-path 允许的目录里".into());
    }

    let action = j!(env, env.new_string("android.intent.action.VIEW"), "构造 action");
    let intent = j!(
        env,
        env.new_object(
            "android/content/Intent",
            "(Ljava/lang/String;)V",
            &[JValue::Object(action.as_ref())],
        ),
        "new Intent(ACTION_VIEW)"
    );
    // 读权限挂在 Intent 上，运行层才拿得到 content://。
    j!(
        env,
        env.call_method(&intent, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(0x0000_0001)]),
        "Intent.addFlags(GRANT_READ)"
    );

    // 探测有三种结果，「问不出来」必须和「问到了、确实没人接」分开：前者不能弹空选择器
    // （selftest9 就是栽在这里），但也不能干脆不交接。
    let mut outcome = Probe::Empty;
    let mut picked = MRPACK_MIMES[0];
    let mut note = String::new();
    for mime in MRPACK_MIMES {
        let mime_arg = j!(env, env.new_string(mime), "构造 mimeType");
        j!(
            env,
            env.call_method(
                &intent,
                "setDataAndType",
                "(Landroid/net/Uri;Ljava/lang/String;)Landroid/content/Intent;",
                &[JValue::Object(&uri), JValue::Object(mime_arg.as_ref())],
            ),
            "Intent.setDataAndType"
        );
        picked = mime;
        match resolver_count(env, &context, &intent) {
            Ok(0) => outcome = Probe::Empty,
            Ok(_) => {
                outcome = Probe::Found;
                note.clear();
                break;
            }
            Err(err) => {
                outcome = Probe::Broken;
                note = err;
                break;
            }
        }
    }

    let file_name = std::path::Path::new(path)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let saved = save_to_downloads(env, &context, path, &file_name);
    // 确认零命中才自己说清楚缺什么；系统那个空弹窗只会显示「没有应用可执行此操作」。
    if let Probe::Empty = outcome {
        return Ok(Handoff::NoRuntime { saved, note });
    }

    // 探测本身报错时不能弹 chooser——那正是用户看到的空面板。改成把 VIEW 意图直接交给系统：
    // 没人接会抛 ActivityNotFoundException，我们据此报「没有运行层」；有人接则系统自己弹
    // 「用哪个应用打开」，那个列表非空，不会误导。
    if let Probe::Broken = outcome {
        return match start_intent(env, &context, &intent) {
            Ok(()) => Ok(Handoff::Launched { mime: picked, saved: saved.is_ok(), note }),
            Err(err) if err.contains("ActivityNotFoundException") => Ok(Handoff::NoRuntime {
                saved,
                note: format!("{note}；系统也报 ActivityNotFoundException"),
            }),
            Err(err) => Err(err),
        };
    }

    let title_arg = j!(env, env.new_string(title), "构造选择面板标题");
    let chooser_value = j!(
        env,
        env.call_static_method(
            "android/content/Intent",
            "createChooser",
            "(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;",
            &[JValue::Object(&intent), JValue::Object(title_arg.as_ref())],
        ),
        "Intent.createChooser"
    );
    let chooser: JObject = j!(env, chooser_value.l(), "chooser 取值");
    if chooser.is_null() {
        return Ok(Handoff::NoRuntime {
            saved,
            note: if note.is_empty() {
                "createChooser 返回空 Intent".into()
            } else {
                note
            },
        });
    }
    // 交出去的是 Application Context，Android 要求它启动 Activity 必须带 NEW_TASK。
    j!(
        env,
        env.call_method(
            &chooser,
            "addFlags",
            "(I)Landroid/content/Intent;",
            &[JValue::Int(0x1000_0000 | 0x0000_0001)],
        ),
        "chooser.addFlags(NEW_TASK)"
    );
    let started = env.call_method(
        &context,
        "startActivity",
        "(Landroid/content/Intent;)V",
        &[JValue::Object(&chooser)],
    );
    if let Err(err) = started {
        let detail = take_exception(env);
        // 计数说有人接但系统仍找不到目标（可见性过滤、ROM 差异），退回下载目录那条路。
        if detail.contains("ActivityNotFoundException") {
            return Ok(Handoff::NoRuntime {
                saved,
                note: if note.is_empty() {
                    "系统也报 ActivityNotFoundException".into()
                } else {
                    note
                },
            });
        }
        return Err(format!("startActivity：{err} / {detail}"));
    }
    Ok(Handoff::Launched {
        mime: picked,
        saved: saved.is_ok(),
        note,
    })
}
/// 把挂起的 Java 异常读成一行文字并清除；没有异常时返回空串。
///
/// 顺序是「取出 → 先清 → 再 toString」：JNI 规范里异常挂着时只有 `ExceptionOccurred` /
/// `ExceptionClear` 这批函数保证可用，`CallObjectMethod` 属于「未定义行为」，MIUI 上直接
/// 失败——selftest9 读回来的 detail 因此是空的，只知道抛了异常，不知道抛的哪一种。
#[cfg(target_os = "android")]
pub(crate) fn take_exception(env: &mut jni::JNIEnv<'_>) -> String {
    use jni::objects::JString;

    let throwable = match env.exception_occurred() {
        Ok(value) => value,
        Err(_) => return String::new(),
    };
    if throwable.is_null() {
        let _ = env.exception_clear();
        return String::new();
    }
    let _ = env.exception_clear();
    // toString 给的是「类名: message」，比只报类名多一句人话；它自己再抛异常就退回类名。
    if let Ok(value) = env.call_method(&throwable, "toString", "()Ljava/lang/String;", &[]) {
        if let Ok(obj) = value.l() {
            if !obj.is_null() {
                let as_string: &JString = (&obj).into();
                if let Ok(text) = env.get_string(as_string) {
                    let detail = String::from(text);
                    let _ = env.exception_clear();
                    return detail;
                }
            }
        }
    }
    let _ = env.exception_clear();
    match env.get_object_class(&throwable) {
        Ok(class) => match env.call_method(&class, "getName", "()Ljava/lang/String;", &[]) {
            Ok(value) => match value.l() {
                Ok(obj) => {
                    let as_string: &JString = (&obj).into();
                    let name = env
                        .get_string(as_string)
                        .map(|s| String::from(s))
                        .unwrap_or_default();
                    let _ = env.exception_clear();
                    name
                }
                Err(_) => String::new(),
            },
            Err(_) => String::new(),
        },
        Err(_) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::{describe, slug, Handoff};

    #[test]
    fn no_runtime_names_the_shared_folder_and_stays_unlaunched() {
        let (launched, message) = describe(
            Handoff::NoRuntime {
                saved: Ok(()),
                note: String::new(),
            },
            "我的新世界.mrpack",
        );
        assert!(!launched, "没装运行层时不能谎称已交接");
        assert!(message.contains("下载/Aurora/我的新世界.mrpack"), "{message}");
        assert!(message.contains("FCL"), "{message}");
        assert!(!message.contains("探测："), "正常结论里不该掺内部术语：{message}");

        let (launched, message) = describe(
            Handoff::NoRuntime {
                saved: Err("Android 9 不支持".into()),
                note: String::new(),
            },
            "a.mrpack",
        );
        assert!(!launched);
        assert!(message.contains("Android 9 不支持"), "{message}");
    }

    #[test]
    fn launched_only_when_the_chooser_actually_went_out() {
        let (launched, message) = describe(
            Handoff::Launched {
                mime: "application/x-modrinth-modpack",
                saved: true,
                note: String::new(),
            },
            "a.mrpack",
        );
        assert!(launched);
        assert!(message.contains("application/x-modrinth-modpack"), "{message}");
        assert!(message.contains("下载/Aurora/a.mrpack"), "{message}");

        let (_, message) = describe(
            Handoff::Launched {
                mime: "application/zip",
                saved: false,
                note: String::new(),
            },
            "a.mrpack",
        );
        assert!(!message.contains("下载/Aurora/a.mrpack"), "没写成共享目录就不该指那条路：{message}");
    }

    /// 探测问不成时仍然会把选择器弹出去，但提示要能看出「是问不出来，不是真没人接」。
    #[test]
    fn probe_failure_is_surfaced_without_changing_the_outcome() {
        let (launched, message) = describe(
            Handoff::Launched {
                mime: "application/x-modrinth-modpack",
                saved: false,
                note: "queryIntentActivities：java.lang.SecurityException".into(),
            },
            "a.mrpack",
        );
        assert!(launched);
        assert!(message.contains("探测：queryIntentActivities"), "{message}");

        let (_, message) = describe(
            Handoff::NoRuntime {
                saved: Ok(()),
                note: "getPackageManager 返回 null".into(),
            },
            "a.mrpack",
        );
        assert!(message.contains("探测：getPackageManager 返回 null"), "{message}");
    }

    #[test]
    fn slug_keeps_readable_names() {
        assert_eq!(slug("空岛 1.21.1"), "空岛_1.21.1");
        assert_eq!(slug("FCL/测试:pack"), "FCL_测试_pack");
        assert_eq!(slug("  ..  "), "aurora-instance");
        assert_eq!(slug("hello.war"), "hello.war");
    }
}
