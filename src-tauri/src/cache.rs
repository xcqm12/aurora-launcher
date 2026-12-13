//! 游戏缓存清理：删除共享目录下的 `assets` 与实例下可重新下载的缓存文件。
//! 加载器实例的 `game/libraries` 必须保留——Forge / OptiFine 等安装器生成的
//! patched jar 无法重新下载，删掉会导致启动失败；原版实例的 libraries 可以放心清理。
//! 存档、配置、模组等用户数据不在清理范围内。

use serde::Serialize;
use std::path::{Path, PathBuf};

use crate::{read_instances, read_settings};

#[derive(Debug, Serialize, Clone)]
pub(crate) struct ClearCacheReport {
    freed_bytes: u64,
    cleared: usize,
    failed: Vec<String>,
}

fn dir_size(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len();
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    entries
        .filter_map(|entry| entry.ok())
        .map(|entry| dir_size(&entry.path()))
        .sum()
}

/// 规范化去重用键：Windows 路径大小写不敏感，共享目录与实例目录可能重叠。
fn dedupe_key(path: &Path) -> String {
    let text = path.to_string_lossy().replace('/', "\\");
    let trimmed = text.trim_end_matches('\\').to_string();
    if cfg!(windows) {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed
    }
}

pub(crate) fn clear_dirs(targets: &[PathBuf]) -> ClearCacheReport {
    let mut seen = std::collections::HashSet::new();
    let mut report = ClearCacheReport {
        freed_bytes: 0,
        cleared: 0,
        failed: Vec::new(),
    };
    for target in targets {
        if !seen.insert(dedupe_key(target)) {
            continue;
        }
        if !target.exists() {
            continue;
        }
        let size = dir_size(target);
        match std::fs::remove_dir_all(target) {
            Ok(()) => {
                report.freed_bytes += size;
                report.cleared += 1;
            }
            Err(error) => report
                .failed
                .push(format!("{}：{error}", target.display())),
        }
    }
    report
}

fn is_vanilla_loader(loader: &str) -> bool {
    let loader = loader.trim().to_ascii_lowercase();
    loader.is_empty() || loader == "vanilla"
}

fn cache_targets(shared_game_dir: &str, instances: &[(PathBuf, String)]) -> Vec<PathBuf> {
    let mut targets = Vec::new();
    let shared = shared_game_dir.trim();
    if !shared.is_empty() {
        let root = PathBuf::from(shared);
        if root.exists() {
            targets.push(root.join("assets"));
        }
    }
    for (dir, loader) in instances {
        let game = dir.join("game");
        targets.push(game.join("assets"));
        if is_vanilla_loader(loader) {
            targets.push(game.join("libraries"));
        }
    }
    targets
}

#[tauri::command]
pub(crate) fn clear_game_cache(app: tauri::AppHandle) -> Result<ClearCacheReport, String> {
    let settings = read_settings(&app);
    let instances = read_instances(&app)?;
    let instance_dirs: Vec<(PathBuf, String)> = instances
        .iter()
        .map(|instance| (PathBuf::from(&instance.directory), instance.loader.clone()))
        .collect();
    Ok(clear_dirs(&cache_targets(
        &settings.shared_game_dir,
        &instance_dirs,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_skip_shared_libraries_and_loader_libraries() {
        let root = std::env::temp_dir().join(format!(
            "aurora-cache-targets-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let targets = cache_targets(
            root.to_string_lossy().as_ref(),
            &[
                (PathBuf::from(r"D:\inst\a"), "vanilla".to_string()),
                (PathBuf::from(r"D:\inst\b"), "forge".to_string()),
                (PathBuf::from(r"D:\inst\c"), "".to_string()),
            ],
        );
        let texts: Vec<String> = targets.iter().map(|p| p.display().to_string()).collect();
        assert!(texts.contains(&root.join("assets").display().to_string()));
        assert!(!texts.contains(&root.join("libraries").display().to_string()));
        assert!(texts
            .iter()
            .any(|t| t.ends_with(r"a\game\assets") || t.ends_with("a/game/assets")));
        assert!(texts
            .iter()
            .any(|t| t.ends_with(r"a\game\libraries") || t.ends_with("a/game/libraries")));
        assert!(texts
            .iter()
            .any(|t| t.ends_with(r"c\game\libraries") || t.ends_with("c/game/libraries")));
        assert!(!texts
            .iter()
            .any(|t| t.ends_with(r"b\game\libraries") || t.ends_with("b/game/libraries")));
        assert_eq!(
            texts
                .iter()
                .filter(|t| t.ends_with(r"game\assets") || t.ends_with("game/assets"))
                .count(),
            3
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn clear_dirs_reports_bytes_and_dedupes() {
        let root = std::env::temp_dir().join(format!("aurora-cache-clear-{}", std::process::id()));
        let assets = root.join("game").join("assets");
        let libraries = root.join("game").join("libraries");
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::create_dir_all(&libraries).unwrap();
        std::fs::write(assets.join("a.bin"), vec![7u8; 1024]).unwrap();
        std::fs::write(libraries.join("b.bin"), vec![7u8; 512]).unwrap();
        let report = clear_dirs(&[assets.clone(), libraries, assets]);
        assert_eq!(report.cleared, 2);
        assert_eq!(report.freed_bytes, 1536);
        assert!(report.failed.is_empty());
        assert!(!root.join("game").join("assets").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
