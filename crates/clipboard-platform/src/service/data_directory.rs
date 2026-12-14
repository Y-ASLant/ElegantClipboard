use super::data::lock_instance;
use crate::instance;
use anyhow::{Context, Result, bail};
use clipboard_core::backup::PROFILE_ENTRIES;
use directories::BaseDirs;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};

mod legacy;
pub use legacy::LegacyInstallation;

pub(super) struct DataDirectory {
    pub(super) path: PathBuf,
    pub(super) lock: File,
}

const LOCATION_FILE: &str = "data-location";
const PENDING_IMPORT_FILE: &str = ".pending-import";
const PENDING_RELOCATE_FILE: &str = ".pending-relocate";

/// 固定控制目录：默认数据根，也存放自定义路径指针与待处理任务。
pub fn control_root() -> Result<PathBuf> {
    let base = BaseDirs::new().context("无法确定用户数据目录")?;
    #[cfg(target_os = "linux")]
    let name = "elegantclipboard";
    #[cfg(not(target_os = "linux"))]
    let name = "ElegantClipboard";
    Ok(base.data_local_dir().join(name))
}

fn path_key(path: &Path) -> String {
    display_path(path).to_lowercase()
}

/// UI / 配置文件用路径：去掉 Windows `\\?\` 扩展前缀。
pub fn display_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let normalized = raw.replace('/', "\\");
    if let Some(rest) = normalized.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = normalized.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        raw.into_owned()
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    path_key(a) == path_key(b)
        || a.canonicalize()
            .ok()
            .zip(b.canonicalize().ok())
            .is_some_and(|(a, b)| path_key(&a) == path_key(&b))
}

/// 环境变量 / 显式路径优先；否则读控制目录中的 data-location；再否则控制目录本身。
pub(super) fn resolve(explicit: Option<&Path>) -> Result<PathBuf> {
    if let Some(path) = explicit {
        return Ok(path.to_owned());
    }
    let root = control_root()?;
    let location = root.join(LOCATION_FILE);
    if location.is_file() {
        let raw = fs::read_to_string(&location).context("无法读取自定义数据目录配置")?;
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }
    Ok(root)
}

/// 将自定义数据目录写入控制根。目标等于控制根时删除指针，恢复默认。
pub fn set_data_location(path: &Path) -> Result<()> {
    let root = control_root()?;
    fs::create_dir_all(&root).context("无法创建数据控制目录")?;
    let location = root.join(LOCATION_FILE);
    if same_path(path, &root) {
        let _ = fs::remove_file(&location);
        return Ok(());
    }
    let absolute = if path.is_absolute() {
        path.to_owned()
    } else {
        fs::canonicalize(path).context("无法解析自定义数据目录")?
    };
    let stored = display_path(&absolute);
    fs::write(&location, stored.as_bytes()).context("无法保存自定义数据目录")?;
    Ok(())
}

/// 恢复默认保存位置：已在控制根则清指针；否则排队迁回控制根（下次启动 apply）。
pub fn reset_location_to_default(current: &Path) -> Result<()> {
    let root = control_root()?;
    if same_path(current, &root) {
        return set_data_location(&root);
    }
    queue_pending_relocate(&root)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingImport {
    pub source: PathBuf,
    pub kind: String,
}

impl PendingImport {
    pub fn try_from_bytes(bytes: &[u8]) -> Result<Self> {
        Ok(serde_json::from_slice(bytes)?)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PendingRelocate {
    to: PathBuf,
}

pub fn queue_pending_import(data_dir: &Path, source: &Path, kind: &str) -> Result<()> {
    let source = fs::canonicalize(source).context("无法解析备份文件路径")?;
    if !source.is_file() {
        bail!("备份文件不存在");
    }
    fs::create_dir_all(data_dir).context("无法创建数据目录")?;
    let job = PendingImport {
        source,
        kind: kind.to_owned(),
    };
    let path = data_dir.join(PENDING_IMPORT_FILE);
    fs::write(&path, serde_json::to_vec_pretty(&job)?).context("无法写入导入任务")?;
    Ok(())
}

pub fn queue_pending_relocate(to: &Path) -> Result<()> {
    let root = control_root()?;
    fs::create_dir_all(&root).context("无法创建数据控制目录")?;
    let to = prepare_relocation_target(&resolve(None)?, to)?;
    let job = PendingRelocate { to };
    fs::write(
        root.join(PENDING_RELOCATE_FILE),
        serde_json::to_vec_pretty(&job)?,
    )
    .context("无法写入迁移任务")?;
    Ok(())
}

fn prepare_relocation_target(from: &Path, to: &Path) -> Result<PathBuf> {
    let from = from.canonicalize().context("无法解析当前数据目录")?;
    let to = create_relocation_target(&from, to)?;
    if same_path(&from, &to) {
        bail!("目标与当前保存位置相同，请选择其他空目录");
    }
    directory_is_usable_target(&to)?;
    Ok(to)
}

fn create_relocation_target(from: &Path, to: &Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(to).context("无法解析目标数据目录")?;
    let mut ancestor = absolute.as_path();
    let mut to = loop {
        match ancestor.canonicalize() {
            Ok(path) => break path,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                ancestor = ancestor.parent().context("找不到目标目录的父目录")?;
            }
            Err(error) => return Err(error).context("无法解析目标数据目录"),
        }
    };
    check_relocation_target(from, &to)?;
    // 创建每一级目录前都使用已解析的父路径，包括符号链接和目录联接。
    for component in absolute.strip_prefix(ancestor)?.components() {
        to.push(component);
        check_relocation_target(from, &to)?;
        fs::create_dir_all(&to).context("无法创建目标数据目录")?;
        to = to.canonicalize().context("无法解析目标数据目录")?;
        check_relocation_target(from, &to)?;
    }
    Ok(to)
}

fn check_relocation_target(from: &Path, to: &Path) -> Result<()> {
    if inside_profile_entry(from, to) {
        bail!("不能迁移到剪贴板自身的媒体或日志目录内");
    }
    Ok(())
}

fn inside_profile_entry(root: &Path, path: &Path) -> bool {
    #[cfg(windows)]
    let (root, path) = (path_key(root), path_key(path));
    #[cfg(windows)]
    let (root, path) = (Path::new(&root), Path::new(&path));
    let Ok(relative) = path.strip_prefix(root) else {
        return false;
    };
    let Some(std::path::Component::Normal(name)) = relative.components().next() else {
        return false;
    };
    PROFILE_ENTRIES
        .iter()
        .copied()
        .chain(["logs"])
        .any(|entry| name == entry)
}

fn is_ignorable_target_entry(name: &str) -> bool {
    matches!(
        name,
        "instance.lock"
            | ".pending-import"
            | ".pending-relocate"
            | "data-location"
            | "logs"
            | ".wait-for-instance"
            // Windows / macOS 空目录里常见的系统垃圾文件，不视为“非空”。
            | "desktop.ini"
            | "Thumbs.db"
            | ".DS_Store"
            | "ehthumbs.db"
    )
}

fn directory_is_usable_target(path: &Path) -> Result<()> {
    fs::create_dir_all(path).context("无法创建目标目录")?;
    for entry in fs::read_dir(path).context("无法读取目标目录")? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if is_ignorable_target_entry(name.as_ref()) {
            continue;
        }
        if PROFILE_ENTRIES.iter().any(|managed| *managed == name) {
            bail!("目标目录已有剪贴板数据，请选择空目录或先清空");
        }
        bail!("目标目录非空，请选择空目录");
    }
    Ok(())
}

/// 等旧实例释放 instance.lock（进程退出后 SQLite 句柄也会关掉，才能搬库）。
fn wait_for_instance_lock(data_dir: &Path) -> Result<File> {
    use std::{fs::OpenOptions, thread, time::Duration};
    fs::create_dir_all(data_dir).context("无法创建数据目录")?;
    let lock_path = data_dir.join("instance.lock");
    for attempt in 0..100 {
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&lock_path)
            .ok()
            .and_then(|file| file.try_lock().ok().map(|_| file));
        if let Some(lock) = lock {
            return Ok(lock);
        }
        if attempt + 1 == 100 {
            break;
        }
        thread::sleep(Duration::from_millis(200));
    }
    bail!("等待旧进程退出超时，请关闭已运行的实例后重试")
}

fn regular_metadata(path: &Path) -> std::io::Result<fs::Metadata> {
    let meta = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    let link = {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    };
    #[cfg(not(windows))]
    let link = meta.is_symlink();
    if link || !(meta.is_file() || meta.is_dir()) {
        return Err(std::io::Error::other(format!(
            "不能处理链接或特殊文件：{}",
            path.display()
        )));
    }
    Ok(meta)
}

/// On the same volume move atomically. Across volumes leave the source intact
/// until *every* profile entry has arrived and the location pointer is saved.
fn transfer_entry(source: &Path, destination: &Path) -> Result<bool> {
    let meta = regular_metadata(source)?;
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("无法创建目标父目录：{}", parent.display()))?;
    }
    match fs::rename(source, destination) {
        Ok(()) => Ok(false),
        Err(error) if error.kind() == std::io::ErrorKind::CrossesDevices => {
            let stage = tempfile::Builder::new()
                .prefix(".relocate-")
                .tempdir_in(destination.parent().context("迁移目标缺少父目录")?)?;
            let path = stage.path().join("entry");
            if meta.is_dir() {
                copy_dir_recursive(source, &path)?;
            } else {
                fs::copy(source, &path)?;
            }
            fs::rename(path, destination)?;
            Ok(true)
        }
        Err(error) => Err(error.into()),
    }
}

fn remove_entry(path: &Path) -> Result<()> {
    if regular_metadata(path)?.is_dir() {
        fs::remove_dir_all(path)?;
    } else {
        fs::remove_file(path)?;
    }
    Ok(())
}

fn move_entry(source: &Path, destination: &Path) -> Result<()> {
    if transfer_entry(source, destination)? {
        remove_entry(source)?;
    }
    Ok(())
}

fn copy_dir_recursive(source: &Path, destination: &Path) -> Result<()> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let from = entry.path();
        let to = destination.join(entry.file_name());
        if regular_metadata(&from)?.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else {
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

fn apply_pending_relocate() -> Result<()> {
    let root = control_root()?;
    let job_path = root.join(PENDING_RELOCATE_FILE);
    if !job_path.is_file() {
        return Ok(());
    }
    let job: PendingRelocate =
        serde_json::from_slice(&fs::read(&job_path).context("无法读取迁移任务")?)
            .context("迁移任务损坏")?;
    let from = resolve(None)?;
    let to = job.to;
    if same_path(&from, &to) {
        let _ = fs::remove_file(&job_path);
        return set_data_location(&to);
    }
    // The target must still be unused after the previous instance releases its lock.
    let _from_lock = wait_for_instance_lock(&from)?;
    let from = fs::canonicalize(&from)?;
    let to = match create_relocation_target(&from, &to) {
        Ok(path) => path,
        Err(error) => {
            let _ = fs::remove_file(&job_path);
            return Err(error);
        }
    };
    let _to_lock = lock_instance(&to)?;
    let to = fs::canonicalize(&to)?;
    if let Err(error) =
        check_relocation_target(&from, &to).and_then(|_| directory_is_usable_target(&to))
    {
        let _ = fs::remove_file(&job_path);
        return Err(error);
    }
    let mut transfers = Vec::new();
    let result = (|| -> Result<()> {
        let assets = from.join(clipboard_core::todo_assets::DIRECTORY);
        match fs::symlink_metadata(&assets) {
            Ok(_) => {
                regular_metadata(&assets)?;
                for entry in fs::read_dir(&assets)? {
                    if !regular_metadata(&entry?.path())?.is_file() {
                        bail!("待办附件目录包含非普通文件");
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        for name in PROFILE_ENTRIES {
            let source = from.join(name);
            if fs::symlink_metadata(&source)
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
            {
                continue;
            }
            let destination = to.join(name);
            let copied = transfer_entry(&source, &destination)
                .with_context(|| format!("无法移动 {name} 到新数据目录"))?;
            transfers.push((source, destination, copied));
        }
        set_data_location(&to)
    })();
    if let Err(error) = result {
        for (source, destination, copied) in transfers.into_iter().rev() {
            if copied {
                remove_entry(&destination)?;
            } else {
                fs::rename(&destination, &source).context("迁移失败，无法还原原数据目录")?;
            }
        }
        let _ = fs::remove_file(job_path);
        return Err(error);
    }
    let _ = fs::remove_file(&job_path);
    for (source, _, copied) in transfers {
        if copied {
            remove_entry(&source).context("已迁移到新目录，但无法清理源副本")?;
        }
    }
    let logs = from.join("logs");
    if logs.is_dir() && !to.join("logs").exists() {
        let _ = move_entry(&logs, &to.join("logs"));
    }
    Ok(())
}

pub fn has_pending_import(data_dir: &Path) -> bool {
    data_dir.join(PENDING_IMPORT_FILE).is_file()
}

pub fn apply_pending_import(data_dir: &Path) -> Result<Option<String>> {
    apply_pending_import_with_progress(data_dir, &mut |_, _| {})
}

/// `progress(percent 0..=100, label)` 供启动进度窗刷新。
pub fn apply_pending_import_with_progress(
    data_dir: &Path,
    progress: &mut dyn FnMut(f32, &str),
) -> Result<Option<String>> {
    let job_path = data_dir.join(PENDING_IMPORT_FILE);
    if !job_path.is_file() {
        return Ok(None);
    }
    let job: PendingImport =
        serde_json::from_slice(&fs::read(&job_path).context("无法读取导入任务")?)
            .context("导入任务损坏")?;
    // 无论成败都清任务，避免启动反复弹失败窗。
    let clear_job = || {
        let _ = fs::remove_file(&job_path);
    };

    progress(1.0, "等待其他实例释放数据目录");
    // 旧进程占着 clipboard.db 时删除会 os error 32。
    let _lock = match wait_for_instance_lock(data_dir) {
        Ok(lock) => lock,
        Err(error) => {
            clear_job();
            return Err(error);
        }
    };

    let result = match job.kind.as_str() {
        "legacy" => {
            let report = clipboard_core::legacy_backup::replace_with_legacy_backup(
                &job.source,
                data_dir,
                progress,
            );
            report.map(|report| Some(format!("已导入旧版数据 {} 条", report.items.total_items)))
        }
        "gpui" => {
            let report = clipboard_core::backup::replace_backup_with_progress(
                &job.source,
                data_dir,
                progress,
            );
            report.map(|report| Some(format!("已恢复备份 {} 条", report.total_items)))
        }
        other => Err(anyhow::anyhow!("未知导入类型：{other}")),
    };
    clear_job();
    result
}

/// 启动前只处理目录迁移；导入改在可见进度窗执行。
pub fn apply_startup_jobs(explicit: Option<&Path>) -> Result<PathBuf> {
    apply_pending_relocate()?;
    resolve(explicit)
}

pub(super) fn prepare(data_dir: Option<PathBuf>) -> Result<DataDirectory> {
    let path = resolve(data_dir.as_deref())?;
    let lock = lock_instance(&path)?;
    Ok(DataDirectory { path, lock })
}

pub(super) fn show_existing(data_dir: Option<PathBuf>) -> Result<bool> {
    instance::show_existing(&resolve(data_dir.as_deref())?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn rejected_relocation_leaves_the_todo_asset_tree_untouched() -> Result<()> {
        let temporary = tempfile::tempdir()?;
        let from = temporary.path();
        let assets = from.join(clipboard_core::todo_assets::DIRECTORY);
        fs::create_dir(&assets)?;
        let attachment = assets.join("attachment.png");
        fs::write(&attachment, b"existing attachment")?;

        let target = assets.join("missing").join("nested");
        assert!(prepare_relocation_target(from, &target).is_err());
        assert_eq!(fs::read_dir(&assets)?.count(), 1);
        assert_eq!(fs::read(attachment)?, b"existing attachment");
        Ok(())
    }

    #[test]
    fn empty_target_allows_desktop_ini() -> Result<()> {
        let temporary = tempfile::tempdir()?;
        let target = temporary.path().join("empty");
        fs::create_dir_all(&target)?;
        fs::write(target.join("desktop.ini"), b"[.ShellClassInfo]")?;
        directory_is_usable_target(&target)?;
        Ok(())
    }

    #[test]
    fn display_path_strips_verbatim_prefix() {
        assert_eq!(display_path(Path::new(r"\\?\S:\data")), r"S:\data");
        assert_eq!(
            display_path(Path::new(r"\\?\UNC\server\share")),
            r"\\server\share"
        );
    }

    #[test]
    fn move_entry_copies_when_needed() -> Result<()> {
        let temporary = tempfile::tempdir()?;
        let source = temporary.path().join("src.txt");
        let dest = temporary.path().join("nested").join("dst.txt");
        fs::write(&source, b"payload")?;
        move_entry(&source, &dest)?;
        assert_eq!(fs::read(&dest)?, b"payload");
        assert!(!source.exists());
        Ok(())
    }
}
