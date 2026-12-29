use super::CopyMode;
use anyhow::{Context, Result, bail};
use clipboard_core::{History, database::ClipboardItem};
#[cfg(windows)]
use std::path::PathBuf;
use std::{borrow::Cow, path::Path};

/// 必须在加载完整条目后决定：槽位和序列粘贴在 UI 端可能只有 id。
pub(super) fn prepare_copy_mode(mode: CopyMode, item: &mut ClipboardItem) -> Result<CopyMode> {
    if !mode.is_default_paste() {
        return Ok(mode);
    }
    if !item.kind().is_some_and(|kind| kind.is_text_like()) {
        return Ok(CopyMode::Original);
    }
    match clipboard_core::html_text::item_plain_text(item)? {
        Some(Cow::Borrowed(_)) => Ok(mode),
        Some(Cow::Owned(text)) => {
            item.text_content = Some(text);
            Ok(mode)
        }
        // 无文本表示的 RTF 等记录不能因偏好设置而消失。
        None => Ok(CopyMode::Original),
    }
}

pub(super) fn plain_text_for_copy(item: &ClipboardItem) -> Result<Cow<'_, str>> {
    if !item.kind().is_some_and(|kind| kind.is_text_like()) {
        bail!("该记录不支持纯文本复制");
    }
    clipboard_core::html_text::item_plain_text(item)?.context("记录没有可复制的纯文本")
}

pub(super) fn item_paths_for_action(item: &ClipboardItem) -> Result<Vec<String>> {
    let paths = match item.content_type.as_str() {
        "files" => History::file_paths_for_copy(item)?,
        "image" => vec![item.image_path.clone().context("图片文件路径缺失")?],
        _ => bail!("该记录不是文件或图片"),
    };
    if paths.iter().any(|path| !Path::new(path).exists()) {
        bail!("源文件、文件夹或图片已不存在");
    }
    Ok(paths)
}

pub(super) fn reveal_in_explorer(path: &Path) -> Result<()> {
    let mut command = explorer_command(path)?;
    #[cfg(windows)]
    command.spawn().context("无法启动资源管理器")?;
    #[cfg(unix)]
    if !command.status().context("无法启动文件管理器")?.success() {
        bail!("文件管理器未能定位文件");
    }
    Ok(())
}

#[cfg(windows)]
pub(super) fn explorer_command(path: &Path) -> Result<std::process::Command> {
    let mut command = std::process::Command::new(explorer_executable()?);
    command.arg("/select,").arg(path);
    Ok(command)
}

#[cfg(windows)]
fn explorer_executable() -> Result<PathBuf> {
    let system_root = std::env::var_os("SystemRoot").context("无法确定 Windows 系统目录")?;
    let explorer = PathBuf::from(system_root).join("explorer.exe");
    if !explorer.is_file() {
        bail!("找不到 Windows 资源管理器");
    }
    Ok(explorer)
}

#[cfg(target_os = "macos")]
pub(super) fn explorer_command(path: &Path) -> Result<std::process::Command> {
    let mut command = std::process::Command::new("/usr/bin/open");
    command.arg("-R").arg(path);
    Ok(command)
}

#[cfg(target_os = "linux")]
pub(super) fn explorer_command(path: &Path) -> Result<std::process::Command> {
    let path = path.canonicalize().context("无法解析文件路径")?;
    let uri = url::Url::from_file_path(path).map_err(|_| anyhow::anyhow!("无法转换文件 URI"))?;
    let mut command = std::process::Command::new("dbus-send");
    command.args([
        "--session",
        "--print-reply",
        "--dest=org.freedesktop.FileManager1",
        "/org/freedesktop/FileManager1",
        "org.freedesktop.FileManager1.ShowItems",
    ]);
    command
        .arg(format!("array:string:{}", uri.as_str().replace(',', "%2C")))
        .arg("string:");
    Ok(command)
}

pub(super) fn open_data_directory(data_dir: &Path) -> Result<()> {
    let mut command = data_directory_command(data_dir)?;
    #[cfg(windows)]
    command.spawn().context("无法打开数据目录")?;
    #[cfg(unix)]
    if !command.status().context("无法打开数据目录")?.success() {
        bail!("文件管理器未能打开数据目录");
    }
    Ok(())
}

pub(super) fn data_directory_command(data_dir: &Path) -> Result<std::process::Command> {
    if !data_dir.is_dir() {
        bail!("数据目录不存在");
    }
    #[cfg(windows)]
    let mut command = std::process::Command::new(explorer_executable()?);
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("/usr/bin/open");
    #[cfg(target_os = "linux")]
    let mut command = std::process::Command::new("xdg-open");
    command.arg(data_dir);
    Ok(command)
}

pub(super) fn save_item_as(item: &ClipboardItem, destination: &Path) -> Result<u64> {
    if !destination.is_absolute() {
        bail!("另存为目标必须是绝对路径");
    }
    let destination_name = destination.file_name().context("另存为目标缺少文件名")?;
    let destination_parent = destination.parent().context("另存为目标缺少父目录")?;
    if !destination_parent.is_dir() {
        bail!("另存为目标目录不存在");
    }
    if destination.is_dir() {
        bail!("另存为目标不能是文件夹");
    }

    let paths = item_paths_for_action(item)?;
    let source = Path::new(&paths[0]);
    if !source.is_file() {
        bail!("文件夹不支持另存为，请先在资源管理器中复制");
    }
    let canonical_source = source.canonicalize().context("无法解析另存为源文件")?;
    let canonical_destination = if destination.exists() {
        destination
            .canonicalize()
            .context("无法解析另存为目标文件")?
    } else {
        destination_parent
            .canonicalize()
            .context("无法解析另存为目标目录")?
            .join(destination_name)
    };
    if canonical_source == canonical_destination {
        bail!("不能将文件另存为其自身");
    }
    std::fs::copy(&canonical_source, destination).with_context(|| {
        format!(
            "无法将 {} 另存为 {}",
            canonical_source.display(),
            destination.display()
        )
    })
}
