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

fn describe(share: Result<(), String>, file_name: &str) -> (bool, String) {
    match share {
        Ok(()) => (
            true,
            format!("已交给系统选择运行层，挑 FCL / Zalith / Amethyst 后在导入页确认 {file_name}"),
        ),
        Err(e) => (false, format!("整合包已导出，但交接没成功：{e}")),
    }
}

/// 打包实例并把 `.mrpack` 交给外部运行层。
pub fn export_and_share(app: tauri::AppHandle, instance_id: String) -> Result<HandoffResult, String> {
    let name = crate::packs::instance_name(&app, &instance_id)?;
    let file_name = format!("{}.mrpack", slug(&name));
    let target = handoff_dir(&app)?.join(&file_name);
    let summary = crate::packs::export_pack_to(app.clone(), instance_id, target.display().to_string())?;
    let (launched, message) = describe(
        share_file(&summary.path, "application/x-mrpack", "用哪个运行层打开"),
        &file_name,
    );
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
        share_file(&path, "application/x-mrpack", "用哪个运行层打开"),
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
fn share_file(_path: &str, _mime: &str, _title: &str) -> Result<(), String> {
    Err("桌面端没有外部运行层可交接，请直接用「导出整合包」拿到 .mrpack 再导入".into())
}

#[cfg(target_os = "android")]
fn share_file(path: &str, mime: &str, title: &str) -> Result<(), String> {
    use jni::objects::{JObject, JString, JValue};
    use jni::sys::jobject;

    // tao 在 ANativeActivity_onCreate 里把 JavaVM + Application Context 存进 ndk-context。
    let ctx = ndk_context::android_context();
    let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| format!("拿不到 JavaVM：{e}"))?;
    let mut guard = vm
        .attach_current_thread()
        .map_err(|e| format!("无法附着 JVM 线程：{e}"))?;
    let env = &mut *guard;

    // Java 侧异常会一直挂着，后续每个 JNI 调用都连坐失败，报错前必须先读走并清掉。
    macro_rules! java {
        ($expr:expr, $what:expr) => {
            match $expr {
                Ok(value) => value,
                Err(err) => {
                    let detail = take_exception(env);
                    return Err(if detail.is_empty() {
                        format!("{}：{}", $what, err)
                    } else {
                        format!("{}：{} / {}", $what, err, detail)
                    });
                }
            }
        };
    }

    let context = unsafe { JObject::from_raw(ctx.context() as jobject) };
    if context.is_null() {
        return Err("Android Context 还没就绪".into());
    }

    let authority = {
        let pkg = java!(
            java!(
                env.call_method(&context, "getPackageName", "()Ljava/lang/String;", &[]),
                "getPackageName"
            )
            .l(),
            "getPackageName 取值"
        );
        let pkg_ref: &JString = (&pkg).into();
        let pkg_text = String::from(java!(env.get_string(pkg_ref), "读包名"));
        java!(
            env.new_string(format!("{pkg_text}.fileprovider")),
            "构造 FileProvider authority"
        )
    };
    let file_arg = java!(env.new_string(path), "构造 File 路径");
    let file = java!(
        env.new_object("java/io/File", "(Ljava/lang/String;)V", &[JValue::Object(file_arg.as_ref())]),
        "new File"
    );
    let uri = java!(
        java!(
            env.call_static_method(
                "androidx/core/content/FileProvider",
                "getUriForFile",
                "(Landroid/content/Context;Ljava/lang/String;Ljava/io/File;)Landroid/net/Uri;",
                &[
                    JValue::Object(&context),
                    JValue::Object(authority.as_ref()),
                    JValue::Object(&file),
                ],
            ),
            "FileProvider.getUriForFile"
        )
        .l(),
        "Uri 取值"
    );
    if uri.is_null() {
        return Err("FileProvider 返回空 Uri：文件不在 cache-path 允许的目录里".into());
    }

    let action = java!(env.new_string("android.intent.action.VIEW"), "构造 action");
    let intent = java!(
        env.new_object(
            "android/content/Intent",
            "(Ljava/lang/String;)V",
            &[JValue::Object(action.as_ref())],
        ),
        "new Intent(ACTION_VIEW)"
    );
    let mime_arg = java!(env.new_string(mime), "构造 mimeType");
    java!(
        env.call_method(
            &intent,
            "setDataAndType",
            "(Landroid/net/Uri;Ljava/lang/String;)Landroid/content/Intent;",
            &[JValue::Object(&uri), JValue::Object(mime_arg.as_ref())],
        ),
        "Intent.setDataAndType"
    );
    java!(
        env.call_method(
            &intent,
            "addFlags",
            "(I)Landroid/content/Intent;",
            &[JValue::Int(0x0000_0001)],
        ),
        "Intent.addFlags(GRANT_READ)"
    );

    let title_arg = java!(env.new_string(title), "构造选择面板标题");
    let chooser = java!(
        java!(
            env.call_static_method(
                "android/content/Intent",
                "createChooser",
                "(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;",
                &[JValue::Object(&intent), JValue::Object(title_arg.as_ref())],
            ),
            "Intent.createChooser"
        )
        .l(),
        "chooser 取值"
    );
    if chooser.is_null() {
        return Err("系统没有能接收 .mrpack 的 App（先装 FCL / Zalith / Amethyst）".into());
    }
    // 交出去的是 Application Context，Android 要求它启动 Activity 必须带 NEW_TASK。
    java!(
        env.call_method(
            &chooser,
            "addFlags",
            "(I)Landroid/content/Intent;",
            &[JValue::Int(0x1000_0000 | 0x0000_0001)],
        ),
        "chooser.addFlags(NEW_TASK)"
    );
    java!(
        env.call_method(
            &context,
            "startActivity",
            "(Landroid/content/Intent;)V",
            &[JValue::Object(&chooser)],
        ),
        "startActivity"
    );
    Ok(())
}

/// 把挂起的 Java 异常读成一行文字并清除；没有异常时返回空串。
#[cfg(target_os = "android")]
pub(crate) fn take_exception(env: &mut jni::JNIEnv<'_>) -> String {
    use jni::objects::JString;
    if !env.exception_check().unwrap_or(false) {
        return String::new();
    }
    let mut detail = String::new();
    if let Ok(throwable) = env.exception_occurred() {
        if let Ok(value) = env.call_method(&throwable, "toString", "()Ljava/lang/String;", &[]) {
            if let Ok(obj) = value.l() {
                let as_string: &JString = (&obj).into();
                if let Ok(text) = env.get_string(as_string) {
                    detail = String::from(text);
                }
            }
        }
    }
    let _ = env.exception_clear();
    detail
}

#[cfg(test)]
mod tests {
    use super::slug;

    #[test]
    fn slug_keeps_readable_names() {
        assert_eq!(slug("空岛 1.21.1"), "空岛_1.21.1");
        assert_eq!(slug("FCL/测试:pack"), "FCL_测试_pack");
        assert_eq!(slug("  ..  "), "aurora-instance");
        assert_eq!(slug("hello.war"), "hello.war");
    }
}
