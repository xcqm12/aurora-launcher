//! 存档自动备份与崩档回退。
//!
//! 每次启动前给 `saves/` 下的世界留一份 zip 快照（指纹未变就跳过，不重复压），快照落在
//! 实例根的 `world-backups/`（独立于 saves/，否则世界列表会把备份目录当成存档）。
//! 只有在拿到硬证据时才回退：`level.dat` 与 `level.dat_old` 都解析不出来（世界根本进不去），
//! 或 `level.dat` 坏了但 `level.dat_old` 完好（只回填旧文件，进度一点不丢）。
//! 日志里的读档失败标记（如 `Could not read region file`）只提示、不自动覆盖，
//! 因为这类告警常常是非致命的，误回退会白白丢掉玩家这一局的进度。

use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{Emitter, Manager};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipArchive};

/// 快照根目录（实例根下）。
const BACKUP_DIR: &str = "world-backups";
/// 损坏副本隔离区（BACKUP_DIR 下）。
const CORRUPT_DIR: &str = "_corrupt";
/// 最近一次自动回退时间，用于冷却，避免修不好时反复回退。
const GUARD_FILE: &str = "restore-guard";
const MAX_WALK_FILES: usize = 80_000;
const MAX_PART_NAME_LEN: usize = 200;
const RESTORE_COOLDOWN_SECS: i64 = 3 * 3600;
const SNAPSHOT_TOTAL_CAP: u64 = 4 * 1024 * 1024 * 1024;
const MAX_LEVEL_DAT: u64 = 8 * 1024 * 1024;

/// 同一进程内串行化「改世界目录」的动作：游戏退出后的崩档检测线程与
/// 立刻重新启动时的启动前保护可能同时动同一个存档，交错执行会把刚修好的
/// 目录又当成损坏副本挪走。
static WORLD_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn world_lock() -> std::sync::MutexGuard<'static, ()> {
    WORLD_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 读档失败的日志特征，用于「提示用户去看备份」而不是自动覆盖。
const DAMAGE_MARKERS: &[&str] = &[
    "Failed to load level",
    "Unable to load level",
    "LevelStorageException",
    "Could not read region file",
    "Region file error",
    "is in the wrong compression",
    "java.util.zip.DataFormatException",
    "A fatal error occurred while loading the save",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct WorldSnapshot {
    world: String,
    id: String,
    created_at: i64,
    files: usize,
    bytes: u64,
    fingerprint: u64,
    /// launch（启动前自动）| manual（存档面板手动）。
    trigger: String,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct WorldRestoreReport {
    world: String,
    snapshot_id: String,
    snapshot_at: i64,
    quarantined: String,
    files: usize,
    reason: String,
}

#[derive(Debug, Default)]
pub(crate) struct SessionRecovery {
    restores: Vec<WorldRestoreReport>,
    warnings: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
struct WorldAction {
    world: String,
    kind: String,
    detail: String,
}

#[derive(Clone, Serialize)]
struct WorldRollbackPayload {
    instance_id: String,
    message: String,
    actions: Vec<WorldAction>,
    warnings: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WorldStats {
    files: usize,
    bytes: u64,
    newest: i64,
    /// 文件数超过上限提前停止遍历，指纹不可信，跳过自动快照。
    capped: bool,
}

impl WorldStats {
    fn fingerprint(&self) -> u64 {
        (self.files as u64)
            .wrapping_mul(1_000_003)
            ^ self.bytes.wrapping_mul(31)
            ^ (self.newest as u64).wrapping_mul(7)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LevelHealth {
    Ok,
    /// level.dat 坏了但 level.dat_old 可用。
    Recoverable,
    Broken,
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub(crate) fn backups_root(instance_dir: &Path) -> PathBuf {
    instance_dir.join(BACKUP_DIR)
}

/// 世界目录名就是存档文件夹名，可能是中文，不能走 safe_filename（会把非 ASCII 打平成 `_`）。
fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', ':', '\0'])
        && !name.starts_with('.')
        && name.chars().count() <= MAX_PART_NAME_LEN
}

fn world_backup_dir(instance_dir: &Path, world: &str) -> Option<PathBuf> {
    if !name_ok(world) {
        return None;
    }
    Some(backups_root(instance_dir).join(world))
}

/// saves/ 下看起来像世界的目录。
pub(crate) fn list_worlds(instance_dir: &Path) -> Vec<String> {
    let saves = instance_dir.join("saves");
    let Ok(entries) = fs::read_dir(&saves) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if !name_ok(&name) {
            continue;
        }
        if path.join("level.dat").exists()
            || path.join("level.dat_old").exists()
            || path.join("region").is_dir()
        {
            out.push(name);
        }
    }
    out.sort();
    out
}

fn mtime_secs(meta: &fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn file_mtime(path: &Path) -> i64 {
    fs::metadata(path).map(|meta| mtime_secs(&meta)).unwrap_or(0)
}

/// 统计世界的文件数/字节数/最新修改时间；超过上限时置 capped。
pub(crate) fn world_stats(dir: &Path) -> WorldStats {
    let mut stats = WorldStats {
        files: 0,
        bytes: 0,
        newest: 0,
        capped: false,
    };
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            stats.files += 1;
            if stats.files > MAX_WALK_FILES {
                stats.capped = true;
                return stats;
            }
            let Ok(meta) = entry.metadata() else { continue };
            stats.bytes = stats.bytes.saturating_add(meta.len());
            let modified = mtime_secs(&meta);
            if modified > stats.newest {
                stats.newest = modified;
            }
        }
    }
    stats
}

pub(crate) fn level_health(world_dir: &Path) -> LevelHealth {
    if crate::content::read_level_dat(&world_dir.join("level.dat")).is_some() {
        return LevelHealth::Ok;
    }
    if crate::content::read_level_dat(&world_dir.join("level.dat_old")).is_some() {
        return LevelHealth::Recoverable;
    }
    LevelHealth::Broken
}

fn snapshot_sidecar(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.json"))
}

fn snapshot_zip(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.zip"))
}

/// 压一份世界快照：先写 `.part.zip` 再改名，中断不会留下半截快照。
/// 区块文件内部已是 zlib 流，再 deflate 基本不省体积却慢一个数量级，直接原样存。
fn already_packed(file_name: &str) -> bool {
    let ext = file_name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    matches!(ext.as_str(), "mca" | "mcr" | "mcregion")
}

/// 世界目录 -> zip。逐文件选择压缩方式，并对异常目录（软链成环）设上限。
fn pack_world(
    archive: &mut zip::ZipWriter<fs::File>,
    source: &Path,
    prefix: &str,
) -> Result<usize, String> {
    let mut count = 0usize;
    let mut stack = vec![(source.to_path_buf(), prefix.to_string())];
    while let Some((dir, head)) = stack.pop() {
        let entries = fs::read_dir(&dir).map_err(|e| format!("读取目录失败：{e}"))?;
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            let relative = format!("{head}{name}");
            if path.is_dir() {
                stack.push((path, format!("{relative}/")));
                continue;
            }
            if !path.is_file() {
                continue;
            }
            if count >= MAX_WALK_FILES {
                return Err(format!("世界文件数超过 {MAX_WALK_FILES}，已停止"));
            }
            let method = if already_packed(&name) {
                CompressionMethod::Stored
            } else {
                CompressionMethod::Deflated
            };
            archive
                .start_file(relative, SimpleFileOptions::default().compression_method(method))
                .map_err(|e| format!("写入压缩包失败：{e}"))?;
            let mut file = fs::File::open(&path).map_err(|e| format!("读取文件失败：{e}"))?;
            let mut buffer = vec![0u8; 128 * 1024];
            loop {
                let read = file.read(&mut buffer).map_err(|e| format!("读取文件失败：{e}"))?;
                if read == 0 {
                    break;
                }
                archive
                    .write_all(&buffer[..read])
                    .map_err(|e| format!("写入压缩包失败：{e}"))?;
            }
            count += 1;
        }
    }
    Ok(count)
}

pub(crate) fn create_snapshot(
    instance_dir: &Path,
    world: &str,
    trigger: &str,
) -> Result<WorldSnapshot, String> {
    if !name_ok(world) {
        return Err("世界名称无效".into());
    }
    let source = instance_dir.join("saves").join(world);
    if !source.is_dir() {
        return Err(format!("世界目录不存在：{world}"));
    }
    let dir = world_backup_dir(instance_dir, world).ok_or_else(|| "世界名称无效".to_string())?;
    fs::create_dir_all(&dir).map_err(|e| format!("创建备份目录失败：{e}"))?;
    let stats = world_stats(&source);
    let stamp = unix_now();
    let mut id = format!("w{stamp}");
    let mut seq = 1;
    while snapshot_sidecar(&dir, &id).exists() || snapshot_zip(&dir, &id).exists() {
        seq += 1;
        id = format!("w{stamp}-{seq}");
    }
    let tmp = dir.join(format!("{id}.part.zip"));
    let files = (|| -> Result<usize, String> {
        let file = fs::File::create(&tmp).map_err(|e| format!("创建快照文件失败：{e}"))?;
        let mut archive = zip::ZipWriter::new(file);
        let count = pack_world(&mut archive, &source, &format!("{world}/"))?;
        archive
            .finish()
            .map_err(|e| format!("完成压缩包失败：{e}"))?;
        Ok(count)
    })();
    let files = match files {
        Ok(count) => count,
        Err(error) => {
            let _ = fs::remove_file(&tmp);
            return Err(error);
        }
    };
    let target = snapshot_zip(&dir, &id);
    if let Err(error) = fs::rename(&tmp, &target) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("快照落位失败：{error}"));
    }
    let snapshot = WorldSnapshot {
        world: world.to_string(),
        id,
        created_at: stamp,
        files,
        bytes: stats.bytes,
        fingerprint: stats.fingerprint(),
        trigger: trigger.to_string(),
    };
    if let Err(error) = fs::write(
        snapshot_sidecar(&dir, &snapshot.id),
        serde_json::to_vec_pretty(&snapshot).map_err(|e| e.to_string())?,
    ) {
        let _ = fs::remove_file(&target);
        return Err(format!("写入快照清单失败：{error}"));
    }
    Ok(snapshot)
}

/// 全部快照，按时间从新到旧；zip 已被手动删除的条目忽略。
pub(crate) fn list_snapshots(instance_dir: &Path) -> Vec<WorldSnapshot> {
    let root = backups_root(instance_dir);
    let Ok(entries) = fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if !dir.is_dir() || name == CORRUPT_DIR || name.starts_with('.') {
            continue;
        }
        let Ok(metas) = fs::read_dir(&dir) else {
            continue;
        };
        for meta in metas.flatten() {
            let path = meta.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                continue;
            }
            let Some(text) = fs::read_to_string(&path).ok() else {
                continue;
            };
            let Ok(snapshot) = serde_json::from_str::<WorldSnapshot>(&text) else {
                continue;
            };
            if !snapshot_zip(&dir, &snapshot.id).is_file() {
                continue;
            }
            out.push(snapshot);
        }
    }
    out.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| a.world.cmp(&b.world))
            .then_with(|| b.id.cmp(&a.id))
    });
    out
}

/// 每个世界保留最新 `keep` 份，再按总量上限从旧到新继续删，返回删除的快照 id。
pub(crate) fn prune_snapshots(instance_dir: &Path, keep: usize) -> Vec<String> {
    let keep = keep.clamp(1, 50);
    let mut removed = Vec::new();
    let mut by_world: BTreeMap<String, Vec<WorldSnapshot>> = BTreeMap::new();
    for snapshot in list_snapshots(instance_dir) {
        by_world
            .entry(snapshot.world.clone())
            .or_default()
            .push(snapshot);
    }
    for (world, mut list) in by_world {
        list.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| b.id.cmp(&a.id)));
        while list.len() > keep {
            let old = list.pop().expect("len > keep");
            if delete_snapshot(instance_dir, &world, &old.id) {
                removed.push(old.id);
            }
        }
    }
    let mut live = list_snapshots(instance_dir);
    live.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| b.id.cmp(&a.id)));
    let mut total: u64 = live.iter().map(|item| item.bytes).sum();
    for snapshot in live.iter().rev() {
        if total <= SNAPSHOT_TOTAL_CAP {
            break;
        }
        if delete_snapshot(instance_dir, &snapshot.world, &snapshot.id) {
            total = total.saturating_sub(snapshot.bytes);
            removed.push(snapshot.id.clone());
        }
    }
    removed
}

fn delete_snapshot(instance_dir: &Path, world: &str, id: &str) -> bool {
    let Some(dir) = world_backup_dir(instance_dir, world) else {
        return false;
    };
    let Ok(base) = fs::canonicalize(&dir) else {
        return false;
    };
    let Ok(zip_path) = fs::canonicalize(snapshot_zip(&dir, id)) else {
        return false;
    };
    if !zip_path.starts_with(&base) {
        return false;
    }
    let sidecar = snapshot_sidecar(&dir, id);
    let removed = fs::remove_file(&zip_path).is_ok();
    if sidecar.exists() {
        let _ = fs::remove_file(&sidecar);
    }
    removed
}

fn entry_path(raw: &str) -> Result<PathBuf, String> {
    let normalized = raw.replace('\\', "/");
    if normalized.starts_with('/') || normalized.contains("..") || normalized.contains(':') {
        return Err(format!("快照内路径不安全：{raw}"));
    }
    let mut out = PathBuf::new();
    for part in normalized.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if !name_ok(part) {
            return Err(format!("快照内名称无效：{part}"));
        }
        out.push(part);
    }
    if out.as_os_str().is_empty() {
        return Err("快照内路径为空".into());
    }
    Ok(out)
}

/// 解快照到目标目录（拒绝越界路径），返回写出的文件数。
fn extract_zip(zip_path: &Path, target: &Path) -> Result<usize, String> {
    let file = fs::File::open(zip_path).map_err(|e| format!("无法打开快照：{e}"))?;
    let mut archive = ZipArchive::new(file).map_err(|e| format!("快照不是有效 zip：{e}"))?;
    fs::create_dir_all(target).map_err(|e| format!("无法创建临时目录：{e}"))?;
    let base = fs::canonicalize(target).map_err(|e| format!("临时目录不可用：{e}"))?;
    let mut count = 0usize;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|e| format!("读取快照条目失败：{e}"))?;
        let name = entry.name().to_string();
        if name.ends_with('/') {
            continue;
        }
        let relative = entry_path(&name)?;
        let output = base.join(relative);
        if let Some(parent) = output.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("无法创建目录：{e}"))?;
        }
        let mut out = fs::File::create(&output).map_err(|e| format!("无法写入文件：{e}"))?;
        std::io::copy(&mut entry, &mut out).map_err(|e| format!("解压失败：{e}"))?;
        count += 1;
    }
    Ok(count)
}

/// 只把快照里的 level.dat 取出来验一遍，避免为「这份快照能不能用」解压整个世界。
fn snapshot_usable(zip_path: &Path) -> bool {
    let Ok(file) = fs::File::open(zip_path) else {
        return false;
    };
    let mut archive = match ZipArchive::new(file) {
        Ok(archive) => archive,
        Err(_) => return false,
    };
    for index in 0..archive.len() {
        let mut entry = match archive.by_index(index) {
            Ok(entry) => entry,
            Err(_) => return false,
        };
        if !entry.name().ends_with("level.dat") || entry.size() > MAX_LEVEL_DAT {
            continue;
        }
        let mut buffer = Vec::new();
        if entry.read_to_end(&mut buffer).is_err() {
            return false;
        }
        let probe = std::env::temp_dir().join(format!(
            "aurora-level-probe-{}-{index}.dat",
            std::process::id()
        ));
        if fs::write(&probe, &buffer).is_err() {
            return false;
        }
        let healthy = crate::content::read_level_dat(&probe).is_some();
        let _ = fs::remove_file(&probe);
        if healthy {
            return true;
        }
    }
    false
}

fn guarded(instance_dir: &Path) -> bool {
    let path = backups_root(instance_dir).join(GUARD_FILE);
    fs::read_to_string(path)
        .ok()
        .and_then(|text| text.trim().parse::<i64>().ok())
        .map(|last| unix_now().saturating_sub(last) < RESTORE_COOLDOWN_SECS)
        .unwrap_or(false)
}

fn mark_guard(instance_dir: &Path) {
    let root = backups_root(instance_dir);
    let _ = fs::create_dir_all(&root);
    let _ = fs::write(root.join(GUARD_FILE), unix_now().to_string());
}

/// 最近一份可用于回退的快照：必须早于 `before`，且自身带可用的 level.dat。
fn pick_snapshot(instance_dir: &Path, world: &str, before: i64) -> Option<WorldSnapshot> {
    let dir = world_backup_dir(instance_dir, world)?;
    list_snapshots(instance_dir)
        .into_iter()
        .filter(|snapshot| snapshot.world == world && snapshot.created_at < before)
        .find(|snapshot| snapshot_usable(&snapshot_zip(&dir, &snapshot.id)))
}

/// 快照 zip 的顶层通常是世界目录名，也兼容手动导入时的其它顶层文件夹名。
fn find_world_root(staging: &Path, world: &str) -> Option<PathBuf> {
    let direct = staging.join(world);
    if direct.join("level.dat").exists() || direct.join("region").is_dir() {
        return Some(direct);
    }
    for entry in fs::read_dir(staging).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() && (path.join("level.dat").exists() || path.join("region").is_dir()) {
            return Some(path);
        }
    }
    None
}

/// 用快照覆盖世界：当前（损坏）副本先移入隔离区，绝不直接删。
pub(crate) fn restore_snapshot(
    instance_dir: &Path,
    world: &str,
    id: &str,
    reason: &str,
) -> Result<WorldRestoreReport, String> {
    if !name_ok(world) || !name_ok(id) {
        return Err("世界名称或快照名称无效".into());
    }
    let dir = world_backup_dir(instance_dir, world).ok_or_else(|| "世界名称无效".to_string())?;
    let zip_path = snapshot_zip(&dir, id);
    if !zip_path.is_file() {
        return Err(format!("快照不存在：{id}"));
    }
    let saves = instance_dir.join("saves");
    fs::create_dir_all(&saves).map_err(|e| format!("无法创建 saves 目录：{e}"))?;
    let staging = saves.join(format!(".aurora-restore-{}-{id}", unix_now()));
    let extracted = match extract_zip(&zip_path, &staging) {
        Ok(count) => count,
        Err(error) => {
            let _ = fs::remove_dir_all(&staging);
            return Err(error);
        }
    };
    let source = match find_world_root(&staging, world) {
        Some(path) => path,
        None => {
            let _ = fs::remove_dir_all(&staging);
            return Err("快照里没有可用的世界（缺少 level.dat）".into());
        }
    };
    if level_health(&source) != LevelHealth::Ok {
        let _ = fs::remove_dir_all(&staging);
        return Err("快照自身也已损坏，请改用更早的快照或手动导入".into());
    }
    let target = saves.join(world);
    let mut quarantined = String::new();
    if target.exists() {
        let dest_root = backups_root(instance_dir).join(CORRUPT_DIR);
        fs::create_dir_all(&dest_root).map_err(|e| format!("创建隔离目录失败：{e}"))?;
        let dest = dest_root.join(format!("{world}.{id}"));
        if let Err(error) = fs::rename(&target, &dest) {
            copy_tree(&target, &dest)
                .map_err(|e| format!("转移损坏副本失败：{e}（rename: {error}）"))?;
            fs::remove_dir_all(&target).map_err(|e| format!("清理损坏副本失败：{e}"))?;
        }
        quarantined = dest.display().to_string();
    }
    let moved = match fs::rename(&source, &target) {
        Ok(()) => Ok(()),
        Err(_) => copy_tree(&source, &target).map(|_| ()),
    };
    let _ = fs::remove_dir_all(&staging);
    moved.map_err(|e| format!("还原世界失败：{e}"))?;
    mark_guard(instance_dir);
    let snapshot_at = fs::read_to_string(snapshot_sidecar(&dir, id))
        .ok()
        .and_then(|text| serde_json::from_str::<WorldSnapshot>(&text).ok())
        .map(|snapshot| snapshot.created_at)
        .filter(|value| *value > 0)
        .unwrap_or_else(|| fs::metadata(&zip_path).map(|meta| mtime_secs(&meta)).unwrap_or(0));
    Ok(WorldRestoreReport {
        world: world.to_string(),
        snapshot_id: id.to_string(),
        snapshot_at,
        quarantined,
        files: extracted,
        reason: reason.to_string(),
    })
}

fn copy_tree(source: &Path, target: &Path) -> Result<usize, String> {
    let mut count = 0usize;
    let mut stack = vec![(source.to_path_buf(), PathBuf::new())];
    fs::create_dir_all(target).map_err(|e| e.to_string())?;
    while let Some((dir, rel)) = stack.pop() {
        for entry in fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten() {
            let path = entry.path();
            let next_rel = rel.join(entry.file_name());
            if path.is_dir() {
                fs::create_dir_all(target.join(&next_rel)).map_err(|e| e.to_string())?;
                stack.push((path, next_rel));
            } else if path.is_file() {
                if let Some(parent) = target.join(&next_rel).parent() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                fs::copy(&path, target.join(&next_rel)).map_err(|e| e.to_string())?;
                count += 1;
            }
        }
    }
    Ok(count)
}

/// `level.dat` 坏但 `level.dat_old` 可用时，只回填旧文件，进度几乎不丢。
fn salvage_from_old(instance_dir: &Path, world: &str) -> Result<(), String> {
    let dir = instance_dir.join("saves").join(world);
    let current = dir.join("level.dat");
    let backup = dir.join("level.dat_old");
    if crate::content::read_level_dat(&backup).is_none() {
        return Err("level.dat_old 同样无法读取".into());
    }
    if current.exists() {
        fs::remove_file(&current).map_err(|e| format!("无法移除损坏的 level.dat：{e}"))?;
    }
    fs::copy(&backup, &current).map_err(|e| format!("回填 level.dat_old 失败：{e}"))?;
    Ok(())
}

#[derive(Debug, Default)]
pub(crate) struct GuardReport {
    actions: Vec<WorldAction>,
    warnings: Vec<String>,
    snapshots: usize,
}

impl GuardReport {
    pub(crate) fn is_empty(&self) -> bool {
        self.actions.is_empty() && self.warnings.is_empty() && self.snapshots == 0
    }
}

/// 启动前：先修坏档，再为每个世界补一份快照（指纹未变则跳过）。
pub(crate) fn pre_launch_guard(
    instance_dir: &Path,
    keep: usize,
    max_world_mb: u32,
    auto_restore: bool,
) -> GuardReport {
    let _serial = world_lock();
    let mut report = GuardReport::default();
    let max_bytes = u64::from(max_world_mb.clamp(16, 262_144)) * 1024 * 1024;
    for world in list_worlds(instance_dir) {
        let dir = instance_dir.join("saves").join(&world);
        match level_health(&dir) {
            LevelHealth::Recoverable => {
                if !auto_restore {
                    report.warnings.push(format!(
                        "{world}：level.dat 无法读取，但留有可用的 level.dat_old（可在存档面板点「修复」回填）"
                    ));
                    continue;
                }
                match salvage_from_old(instance_dir, &world) {
                    Ok(()) => report.actions.push(WorldAction {
                        world: world.clone(),
                        kind: "salvage".into(),
                        detail: "level.dat 无法读取，已用 level.dat_old 回填".into(),
                    }),
                    Err(error) => report.warnings.push(format!("{world}：{error}")),
                }
            }
            LevelHealth::Broken => {
                if !auto_restore {
                    report.warnings.push(format!("{world}：level.dat 无法读取，自动回退已关闭"));
                    continue;
                }
                if guarded(instance_dir) {
                    report.warnings.push(format!(
                        "{world}：刚做过自动回退仍读不出来，已暂停自动回退 3 小时（损坏副本在 world-backups/_corrupt）"
                    ));
                    continue;
                }
                let picked = pick_snapshot(instance_dir, &world, unix_now() + 1);
                match picked.and_then(|snapshot| {
                    restore_snapshot(instance_dir, &world, &snapshot.id, "启动前发现存档损坏")
                        .ok()
                        .map(|result| (snapshot, result))
                }) {
                    Some((snapshot, result)) => report.actions.push(WorldAction {
                        world: world.clone(),
                        kind: "restore".into(),
                        detail: format!(
                            "已回退到 {} 的快照（{}），损坏副本保留在 {}",
                            result.snapshot_id,
                            human_delta(snapshot.created_at),
                            result.quarantined
                        ),
                    }),
                    None => report.warnings.push(format!(
                        "{world}：level.dat 无法读取，且没有可用快照（进这个世界之前请先手动备份）"
                    )),
                }
            }
            LevelHealth::Ok => {}
        }
    }
    let mut latest: HashMap<String, WorldSnapshot> = HashMap::new();
    for snapshot in list_snapshots(instance_dir) {
        latest.entry(snapshot.world.clone()).or_insert(snapshot);
    }
    for world in list_worlds(instance_dir) {
        let dir = instance_dir.join("saves").join(&world);
        if level_health(&dir) == LevelHealth::Broken {
            continue;
        }
        let stats = world_stats(&dir);
        if stats.capped {
            report
                .warnings
                .push(format!("{world}：文件数超过 {MAX_WALK_FILES}，跳过自动快照"));
            continue;
        }
        if stats.bytes > max_bytes {
            report.warnings.push(format!(
                "{world}：体积 {:.0} MiB 超过自动快照上限，跳过（可在存档面板手动备份）",
                stats.bytes as f64 / 1024.0 / 1024.0
            ));
            continue;
        }
        if latest
            .get(&world)
            .map(|snapshot| snapshot.fingerprint == stats.fingerprint())
            .unwrap_or(false)
        {
            continue;
        }
        match create_snapshot(instance_dir, &world, "launch") {
            Ok(snapshot) => {
                report.snapshots += 1;
                report.actions.push(WorldAction {
                    world: world.clone(),
                    kind: "snapshot".into(),
                    detail: format!(
                        "已快照 {} 个文件（{:.1} MiB）",
                        snapshot.files,
                        snapshot.bytes as f64 / 1024.0 / 1024.0
                    ),
                });
                latest.insert(world.clone(), snapshot);
            }
            Err(error) => report.warnings.push(format!("{world}：自动快照失败：{error}")),
        }
    }
    prune_snapshots(instance_dir, keep);
    report
}

fn human_delta(secs: i64) -> String {
    if secs <= 0 {
        return "未知时间".into();
    }
    let delta = unix_now().saturating_sub(secs);
    if delta < 60 {
        "刚刚".into()
    } else if delta < 3600 {
        format!("{} 分钟前", delta / 60)
    } else if delta < 86_400 {
        format!("{} 小时前", delta / 3600)
    } else {
        format!("{} 天前", delta / 86_400)
    }
}

/// 本次会话里被写坏的世界（硬证据）：level.dat 解析失败且该世界在本次启动后被动过。
pub(crate) fn damaged_worlds(instance_dir: &Path, started_at: i64) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for world in list_worlds(instance_dir) {
        let dir = instance_dir.join("saves").join(&world);
        let health = level_health(&dir);
        if health == LevelHealth::Ok {
            continue;
        }
        let touched = file_mtime(&dir.join("level.dat")).max(file_mtime(&dir.join("level.dat_old")))
            >= started_at;
        if !touched {
            continue;
        }
        let reason = match health {
            LevelHealth::Recoverable => "level.dat 无法读取，留有可用的 level.dat_old",
            _ => "level.dat 与 level.dat_old 都无法读取",
        };
        out.push((world, reason.to_string()));
    }
    out
}

pub(crate) fn logs_hint_world_damage(logs: &[String]) -> bool {
    logs.iter().rev().take(4000).any(|line| {
        DAMAGE_MARKERS
            .iter()
            .any(|marker| line.contains(marker))
    })
}

/// 游戏退出后：修复/回退被写坏的世界；日志有读档标记但世界仍能读时只提示，不自动覆盖。
pub(crate) fn recover_after_session(
    instance_dir: &Path,
    started_at: i64,
    logs: &[String],
    keep: usize,
    auto_restore: bool,
) -> SessionRecovery {
    let _serial = world_lock();
    let mut out = SessionRecovery::default();
    let damaged = damaged_worlds(instance_dir, started_at);
    if damaged.is_empty() {
        if auto_restore && logs_hint_world_damage(logs) {
            out.warnings.push(
                "日志出现读档失败标记，但存档仍能打开；如进不去世界，可在 存档 → 回退点 里手动回退"
                    .into(),
            );
        }
        return out;
    }
    if !auto_restore {
        for (world, reason) in damaged {
            out.warnings.push(format!("{world}：{reason}（自动回退已关闭）"));
        }
        return out;
    }
    for (world, reason) in damaged {
        let dir = instance_dir.join("saves").join(&world);
        if level_health(&dir) == LevelHealth::Recoverable {
            match salvage_from_old(instance_dir, &world) {
                Ok(()) => out.restores.push(WorldRestoreReport {
                    world,
                    snapshot_id: String::new(),
                    snapshot_at: unix_now(),
                    quarantined: String::new(),
                    files: 0,
                    reason: format!("{reason}；已用 level.dat_old 回填"),
                }),
                Err(error) => out.warnings.push(format!("{world}：{error}")),
            }
            continue;
        }
        if guarded(instance_dir) {
            out.warnings.push(format!(
                "{world}：{reason}；刚做过自动回退仍读不出来，已暂停自动回退 3 小时"
            ));
            continue;
        }
        let Some(snapshot) = pick_snapshot(instance_dir, &world, started_at) else {
            out.warnings
                .push(format!("{world}：{reason}；没有可用快照，未自动回退"));
            continue;
        };
        match restore_snapshot(instance_dir, &world, &snapshot.id, "游戏退出后检测到存档损坏") {
            Ok(result) => out.restores.push(WorldRestoreReport {
                reason: format!("{reason}；已回退到 {} 的快照", snapshot.id),
                ..result
            }),
            Err(error) => out
                .warnings
                .push(format!("{world}：{reason}；自动回退失败：{error}")),
        }
    }
    prune_snapshots(instance_dir, keep);
    out
}

/// 启动前保护结果：写进日志面板并通知界面。
pub(crate) fn notify(app: &tauri::AppHandle, instance_id: &str, report: &GuardReport) {
    if report.is_empty() {
        return;
    }
    let mut parts = Vec::new();
    for action in &report.actions {
        parts.push(format!("{}：{}", action.world, action.detail));
    }
    if report.snapshots > 0 {
        parts.push(format!("已为 {} 个世界做启动前快照", report.snapshots));
    }
    parts.extend(report.warnings.iter().cloned());
    let message = parts.join("；");
    push_log(app, instance_id, &format!("[Aurora] 存档保护：{message}"));
    let _ = app.emit(
        "world-rollback",
        WorldRollbackPayload {
            instance_id: instance_id.to_string(),
            message,
            actions: report.actions.clone(),
            warnings: report.warnings.clone(),
        },
    );
}

pub(crate) fn notify_restores(app: &tauri::AppHandle, instance_id: &str, out: &SessionRecovery) {
    if out.restores.is_empty() && out.warnings.is_empty() {
        return;
    }
    let mut parts: Vec<String> = out
        .restores
        .iter()
        .map(|item| {
            let target = if item.snapshot_id.is_empty() {
                item.reason.clone()
            } else {
                format!(
                    "已回退到 {}（{}），损坏副本保留在 {}",
                    item.snapshot_id,
                    human_delta(item.snapshot_at),
                    if item.quarantined.is_empty() {
                        "未保留".to_string()
                    } else {
                        item.quarantined.clone()
                    }
                )
            };
            format!("{}：{}", item.world, target)
        })
        .collect();
    parts.extend(out.warnings.iter().cloned());
    let message = parts.join("；");
    push_log(app, instance_id, &format!("[Aurora] 崩档回退：{message}"));
    let actions = out
        .restores
        .iter()
        .map(|item| WorldAction {
            world: item.world.clone(),
            kind: "restore".into(),
            detail: item.reason.clone(),
        })
        .collect();
    let _ = app.emit(
        "world-rollback",
        WorldRollbackPayload {
            instance_id: instance_id.to_string(),
            message,
            actions,
            warnings: out.warnings.clone(),
        },
    );
}

fn push_log(app: &tauri::AppHandle, instance_id: &str, line: &str) {
    if let Some(state) = app.try_state::<crate::LaunchState>() {
        state.push_log(instance_id, line);
    }
    let _ = app.emit(
        "game-log",
        crate::GameLogPayload {
            instance_id: instance_id.to_string(),
            line: line.to_string(),
        },
    );
}

fn instance_root_dir(app: &tauri::AppHandle, instance_id: &str) -> Result<PathBuf, String> {
    let instance = crate::read_instances(app)?
        .into_iter()
        .find(|item| item.id == instance_id)
        .ok_or_else(|| "实例不存在".to_string())?;
    Ok(PathBuf::from(instance.directory))
}

/// 运行中/准备中都不允许动世界目录。
fn ensure_idle(app: &tauri::AppHandle, instance_id: &str) -> Result<(), String> {
    if let Some(state) = app.try_state::<crate::LaunchState>() {
        let active = state
            .status
            .lock()
            .ok()
            .and_then(|status| status.get(instance_id).cloned())
            .map(|value| value == "running" || value == "preparing")
            .unwrap_or(false);
        if active {
            return Err("实例正在运行，请先退出游戏再操作存档快照".into());
        }
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn instance_world_backups(
    app: tauri::AppHandle,
    instance_id: String,
) -> Result<Vec<WorldSnapshot>, String> {
    let root = instance_root_dir(&app, &instance_id)?;
    Ok(list_snapshots(&root))
}

#[tauri::command]
pub(crate) fn instance_world_backup_now(
    app: tauri::AppHandle,
    instance_id: String,
    world: String,
) -> Result<WorldSnapshot, String> {
    ensure_idle(&app, &instance_id)?;
    let root = instance_root_dir(&app, &instance_id)?;
    let _serial = world_lock();
    let snapshot = create_snapshot(&root, &world, "manual")?;
    let settings = crate::read_settings(&app);
    prune_snapshots(&root, settings.world_backup_keep as usize);
    Ok(snapshot)
}

#[tauri::command]
pub(crate) fn instance_world_restore(
    app: tauri::AppHandle,
    instance_id: String,
    world: String,
    backup_id: String,
) -> Result<WorldRestoreReport, String> {
    ensure_idle(&app, &instance_id)?;
    let root = instance_root_dir(&app, &instance_id)?;
    let _serial = world_lock();
    restore_snapshot(&root, &world, &backup_id, "手动回退")
}

#[tauri::command]
pub(crate) fn instance_world_repair(
    app: tauri::AppHandle,
    instance_id: String,
    world: String,
) -> Result<String, String> {
    ensure_idle(&app, &instance_id)?;
    let root = instance_root_dir(&app, &instance_id)?;
    let _serial = world_lock();
    salvage_from_old(&root, &world)?;
    Ok(format!("{world}：已用 level.dat_old 回填 level.dat"))
}

#[tauri::command]
pub(crate) fn instance_world_backup_delete(
    app: tauri::AppHandle,
    instance_id: String,
    world: String,
    backup_id: String,
) -> Result<(), String> {
    ensure_idle(&app, &instance_id)?;
    let root = instance_root_dir(&app, &instance_id)?;
    let _serial = world_lock();
    if delete_snapshot(&root, &world, &backup_id) {
        Ok(())
    } else {
        Err("快照不存在".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn fresh(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("aurora-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("saves")).unwrap();
        root
    }

    /// level.dat = gzip 压缩的最小 NBT（root compound → Data → LevelName）。
    fn fake_level_dat(name: &str) -> Vec<u8> {
        let mut nbt = vec![0x0a_u8];
        push_str(&mut nbt, "");
        nbt.push(0x0a);
        push_str(&mut nbt, "Data");
        nbt.push(0x08);
        push_str(&mut nbt, "LevelName");
        push_str(&mut nbt, name);
        nbt.push(0x00);
        nbt.push(0x00);
        let mut encoder =
            flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&nbt).unwrap();
        encoder.finish().unwrap()
    }

    fn push_str(out: &mut Vec<u8>, value: &str) {
        let bytes = value.as_bytes();
        out.extend_from_slice(&((bytes.len() as u16).to_be_bytes()));
        out.extend_from_slice(bytes);
    }

    fn make_world(root: &Path, world: &str) -> PathBuf {
        let dir = root.join("saves").join(world);
        fs::create_dir_all(dir.join("region")).unwrap();
        fs::write(dir.join("region").join("r.0.0.mca"), b"chunk-data").unwrap();
        fs::write(dir.join("level.dat"), fake_level_dat("测试世界")).unwrap();
        dir
    }

    fn seed_snapshot(root: &Path, world: &str, stamp: i64, usable: bool) -> String {
        let dir = world_backup_dir(root, world).unwrap();
        fs::create_dir_all(&dir).unwrap();
        let id = format!("w{stamp}");
        let payload = if usable {
            fake_level_dat("测试世界")
        } else {
            b"truncated".to_vec()
        };
        let stage = std::env::temp_dir().join(format!(
            "aurora-seed-{}-{world}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&stage);
        let world_dir = stage.join(world);
        fs::create_dir_all(world_dir.join("region")).unwrap();
        fs::write(world_dir.join("level.dat"), payload).unwrap();
        {
            let file = fs::File::create(snapshot_zip(&dir, &id)).unwrap();
            let mut archive = zip::ZipWriter::new(file);
            crate::packs::add_dir_to_zip(&mut archive, &world_dir, &format!("{world}/")).unwrap();
            archive.finish().unwrap();
        }
        let _ = fs::remove_dir_all(&stage);
        fs::write(
            snapshot_sidecar(&dir, &id),
            serde_json::to_vec(&WorldSnapshot {
                world: world.into(),
                id: id.clone(),
                created_at: stamp,
                files: 1,
                bytes: 128,
                fingerprint: stamp as u64,
                trigger: "launch".into(),
            })
            .unwrap(),
        )
        .unwrap();
        id
    }

    #[test]
    fn snapshot_roundtrip_restores_broken_world() {
        let root = fresh("worldbak-roundtrip");
        let world = make_world(&root, "world1");
        let snapshot = create_snapshot(&root, "world1", "launch").unwrap();
        assert!(snapshot.files >= 2);
        fs::remove_file(world.join("level.dat")).unwrap();
        fs::write(world.join("region").join("r.0.0.mca"), b"garbage").unwrap();
        assert_eq!(level_health(&world), LevelHealth::Broken);
        let report = restore_snapshot(&root, "world1", &snapshot.id, "测试").unwrap();
        assert_eq!(
            level_health(&root.join("saves").join("world1")),
            LevelHealth::Ok
        );
        assert!(PathBuf::from(&report.quarantined).join("region").is_dir());
        assert_eq!(
            fs::read_to_string(root.join("saves").join("world1").join("region").join("r.0.0.mca"))
                .unwrap(),
            "chunk-data"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn fingerprint_skips_unchanged_and_detects_change() {
        let root = fresh("worldbak-fingerprint");
        let world = make_world(&root, "world2");
        let first = create_snapshot(&root, "world2", "launch").unwrap();
        assert_eq!(first.fingerprint, world_stats(&world).fingerprint());
        fs::create_dir_all(world.join("data")).unwrap();
        fs::write(world.join("data").join("raids.dat"), b"new").unwrap();
        assert_ne!(first.fingerprint, world_stats(&world).fingerprint());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn prune_keeps_newest_and_drops_oldest() {
        let root = fresh("worldbak-prune");
        for index in 0..5 {
            seed_snapshot(&root, "world3", 1_700_000_000 + index, true);
        }
        assert_eq!(list_snapshots(&root).len(), 5);
        let removed = prune_snapshots(&root, 2);
        assert_eq!(
            removed,
            vec![
                "w1700000000".to_string(),
                "w1700000001".to_string(),
                "w1700000002".to_string()
            ]
        );
        let left = list_snapshots(&root);
        assert_eq!(left.len(), 2);
        assert_eq!(left[0].created_at, 1_700_000_004);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn pre_launch_salvages_recoverable_and_snapshots_healthy() {
        let root = fresh("worldbak-salvage");
        let broken = make_world(&root, "world4");
        fs::write(broken.join("level.dat_old"), fake_level_dat("测试世界")).unwrap();
        fs::write(broken.join("level.dat"), b"truncated").unwrap();
        make_world(&root, "world5");
        assert_eq!(level_health(&broken), LevelHealth::Recoverable);
        let report = pre_launch_guard(&root, 4, 1024, true);
        assert_eq!(level_health(&broken), LevelHealth::Ok);
        assert_eq!(report.snapshots, 2);
        assert!(report
            .actions
            .iter()
            .any(|item| item.kind == "salvage" && item.world == "world4"));
        // 第二次跑：指纹未变，不再重复快照。
        let again = pre_launch_guard(&root, 4, 1024, true);
        assert_eq!(again.snapshots, 0);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn pre_launch_without_auto_restore_only_warns() {
        let root = fresh("worldbak-off");
        let world = make_world(&root, "world6");
        fs::write(world.join("level.dat"), b"truncated").unwrap();
        let report = pre_launch_guard(&root, 4, 1024, false);
        assert_eq!(level_health(&world), LevelHealth::Broken);
        assert!(report
            .warnings
            .iter()
            .any(|line| line.contains("自动回退已关闭")));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn auto_restore_uses_snapshot_and_skips_broken_snapshot() {
        let root = fresh("worldbak-pick");
        let world = make_world(&root, "world7");
        seed_snapshot(&root, "world7", 1_700_000_000, true);
        // 新快照自身也是坏的，应跳过它、用更早那份能读出来的。
        let dir = world_backup_dir(&root, "world7").unwrap();
        let newer = snapshot_zip(&dir, "w1800000000");
        fs::write(
            &newer,
            fs::read(snapshot_zip(&dir, "w1700000000")).unwrap(),
        )
        .unwrap();
        fs::write(
            snapshot_sidecar(&dir, "w1800000000"),
            serde_json::to_vec(&WorldSnapshot {
                world: "world7".into(),
                id: "w1800000000".into(),
                created_at: 1_800_000_000,
                files: 1,
                bytes: 10,
                fingerprint: 1,
                trigger: "launch".into(),
            })
            .unwrap(),
        )
        .unwrap();
        fs::write(world.join("level.dat"), b"truncated").unwrap();
        fs::remove_file(world.join("level.dat_old")).ok();
        let report = pre_launch_guard(&root, 4, 1024, true);
        assert_eq!(level_health(&world), LevelHealth::Ok);
        assert!(report
            .actions
            .iter()
            .any(|item| item.kind == "restore" && item.world == "world7"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn damaged_worlds_only_reports_touched_worlds() {
        let root = fresh("worldbak-damage");
        let active = make_world(&root, "world8");
        make_world(&root, "world9");
        fs::write(active.join("level.dat"), b"broken").unwrap();
        assert_eq!(damaged_worlds(&root, 0).len(), 1);
        assert_eq!(damaged_worlds(&root, 0)[0].0, "world8");
        assert!(damaged_worlds(&root, unix_now() + 3600).is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn session_recovery_logs_marker_only_warns() {
        let root = fresh("worldbak-marker");
        make_world(&root, "world10");
        let out = recover_after_session(
            &root,
            0,
            &["[Server thread/ERROR]: Could not read region file".to_string()],
            4,
            true,
        );
        assert!(out.restores.is_empty());
        assert!(out
            .warnings
            .iter()
            .any(|line| line.contains("存档仍能打开")));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_unsafe_names_and_paths() {
        let root = fresh("worldbak-paths");
        make_world(&root, "world11");
        assert!(restore_snapshot(&root, "..", "w1", "测试").is_err());
        assert!(restore_snapshot(&root, "world11", "../w", "测试").is_err());
        assert!(create_snapshot(&root, "a/b", "manual").is_err());
        assert!(entry_path("../../etc/passwd").is_err());
        assert!(entry_path("C:/windows/x").is_err());
        assert_eq!(
            entry_path("world11/region/r.0.0.mca").unwrap(),
            PathBuf::from("world11").join("region").join("r.0.0.mca")
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn cooldown_stops_repeated_auto_restore() {
        let root = fresh("worldbak-cooldown");
        let world = make_world(&root, "world12");
        seed_snapshot(&root, "world12", 1_700_000_000, true);
        fs::write(world.join("level.dat"), b"truncated").unwrap();
        let first = pre_launch_guard(&root, 4, 1024, true);
        assert_eq!(level_health(&world), LevelHealth::Ok);
        assert!(first
            .actions
            .iter()
            .any(|item| item.kind == "restore" && item.world == "world12"));
        // 回退后依然读不出来（模拟回退没治好）：冷却期内不再自动回退。
        fs::write(world.join("level.dat"), b"truncated again").unwrap();
        fs::remove_file(world.join("level.dat_old")).ok();
        let report = pre_launch_guard(&root, 4, 1024, true);
        assert_eq!(level_health(&world), LevelHealth::Broken);
        assert!(report
            .warnings
            .iter()
            .any(|line| line.contains("已暂停自动回退")));
        let _ = fs::remove_dir_all(&root);
    }
}
