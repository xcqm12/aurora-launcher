//! 文件/目录选择对话框的平台适配层。
//!
//! `rfd` 没有 Android 后端（`FilePickerDialogImpl` 等 trait 在该 target 下没有实现，
//! 整个 crate 无法为 `aarch64-linux-android` 编译），因此它被降级成
//! `cfg(not(target_os = "android"))` 的可选依赖，安卓侧一律返回空结果：
//! 导入入口在安卓上走系统文件选择器 + 字节上传，不传路径。

pub fn pick_file(title: &str, extensions: &[&str]) -> Option<String> {
    #[cfg(not(target_os = "android"))]
    {
        let mut dialog = rfd::FileDialog::new().set_title(title);
        if !extensions.is_empty() {
            dialog = dialog.add_filter(title, extensions);
        }
        dialog.pick_file().map(|path| path.display().to_string())
    }
    #[cfg(target_os = "android")]
    {
        let _ = (title, extensions);
        None
    }
}

pub fn pick_files(title: &str, extensions: &[&str]) -> Vec<String> {
    #[cfg(not(target_os = "android"))]
    {
        let mut dialog = rfd::FileDialog::new().set_title(title);
        if !extensions.is_empty() {
            dialog = dialog.add_filter(title, extensions);
        }
        dialog
            .pick_files()
            .map(|paths| paths.iter().map(|p| p.display().to_string()).collect())
            .unwrap_or_default()
    }
    #[cfg(target_os = "android")]
    {
        let _ = (title, extensions);
        Vec::new()
    }
}

pub fn pick_folder() -> Option<String> {
    #[cfg(not(target_os = "android"))]
    {
        rfd::FileDialog::new()
            .pick_folder()
            .map(|path| path.display().to_string())
    }
    #[cfg(target_os = "android")]
    {
        None
    }
}

pub fn save_file(title: &str, extensions: &[&str], default_name: &str) -> Option<String> {
    #[cfg(not(target_os = "android"))]
    {
        let mut dialog = rfd::FileDialog::new()
            .set_title(title)
            .set_file_name(default_name);
        if !extensions.is_empty() {
            dialog = dialog.add_filter(title, extensions);
        }
        dialog.save_file().map(|path| path.display().to_string())
    }
    #[cfg(target_os = "android")]
    {
        let _ = (title, extensions, default_name);
        None
    }
}
