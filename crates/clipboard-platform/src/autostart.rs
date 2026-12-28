//! Current-user Windows startup entries.

use crate::instance::{to_wide, to_wide_bytes};
use anyhow::{Context, Result, bail};
use std::path::Path;
use windows::Win32::System::Registry::REG_SZ;

mod registry;
#[cfg(test)]
mod tests;

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const APPROVAL_KEY: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";

fn startup_name(data_dir: &Path) -> Result<String> {
    if !data_dir.is_absolute() {
        bail!("开机启动数据目录必须为绝对路径");
    }
    let normalized = data_dir.to_string_lossy().to_lowercase();
    let hash = clipboard_core::backup::hash_token(normalized.as_bytes());
    Ok(format!("ElegantClipboard-{}", &hash[..16]))
}

fn command(exe: &Path, data_dir: &Path) -> String {
    let args = crate::launch_env::WindowsLaunch::Autostart.arguments(data_dir);
    format!("\"{}\" {args}", exe.display())
}

fn path_key(path: &Path) -> String {
    let value = path.to_string_lossy().replace('/', "\\").to_lowercase();
    if let Some(unc) = value.strip_prefix("\\\\?\\unc\\") {
        format!("\\\\{unc}")
    } else {
        value.strip_prefix("\\\\?\\").unwrap_or(&value).to_owned()
    }
}

// Only accept complete commands written by this application. Older releases
// used cmd to set two environment variables before launching the GUI.
fn owned_executable<'a>(saved: &'a str, data_dir: &Path) -> Option<&'a Path> {
    let (exe, data) = if let Some(direct) = saved.strip_prefix('"') {
        let (exe, args) = direct.split_once('"')?;
        let data = args
            .strip_prefix(" --start-hidden --data-dir \"")?
            .strip_suffix('"')?;
        // Windows doubles trailing backslashes before a closing quote.
        let data = data
            .strip_suffix(r"\\")
            .map_or(data, |_| &data[..data.len() - 1]);
        if saved != command(Path::new(exe), Path::new(data)) {
            return None;
        }
        (exe, data)
    } else {
        let legacy = saved.strip_prefix(concat!(
            "cmd.exe /c set \"ELEGANTCLIPBOARD_START_HIDDEN=1\"&& ",
            "set \"ELEGANTCLIPBOARD_DATA_DIR=",
        ))?;
        let (data, exe) = legacy.split_once("\"&& start \"\" /B \"")?;
        (exe.strip_suffix('"')?, data)
    };
    let path = Path::new(exe);
    (path.is_absolute()
        && path
            .file_name()?
            .eq_ignore_ascii_case("ElegantClipboard.exe")
        && !exe.contains(['"', '\0'])
        && !data.contains(['"', '\0'])
        && path_key(Path::new(data)) == path_key(data_dir))
    .then_some(path)
}

fn belongs_to(value: &registry::Value, data_dir: &Path) -> bool {
    value
        .string()
        .is_some_and(|s| owned_executable(&s, data_dir).is_some())
}

fn startup_value(command: &str) -> registry::Value {
    registry::Value {
        kind: REG_SZ,
        bytes: to_wide_bytes(command),
    }
}

pub fn enabled(data_dir: &Path) -> Result<bool> {
    let canonical = data_dir.canonicalize().context("无法解析数据目录")?;
    let Some(key) = registry::Key::open(RUN_KEY, false)? else {
        return Ok(false);
    };
    let name = startup_name(&canonical)?;
    let Some(saved) = key.read(&name)? else {
        return Ok(false);
    };
    let Some(text) = saved.string() else {
        return Ok(false);
    };
    let exe = std::env::current_exe()?;
    let expected = command(&exe, &canonical);
    if text == expected {
        return Ok(true);
    }
    if !owned_executable(&text, &canonical).is_some_and(|old| path_key(old) == path_key(&exe)) {
        return Ok(false);
    }
    // In-place upgrade preserves StartupApproved, including Task Manager's
    // disabled state. Don't recreate an entry removed while opening the app.
    let key = registry::Key::open(RUN_KEY, true)?.context("无法更新开机启动命令")?;
    if key.read(&name)?.as_ref() != Some(&saved) {
        return Ok(false);
    }
    key.write_verified(&name, &startup_value(&expected))?;
    Ok(true)
}

fn remove_approval(name: &str) -> Result<()> {
    if let Some(key) = registry::Key::open(APPROVAL_KEY, false)?
        && key.read(name)?.is_some()
    {
        registry::Key::open(APPROVAL_KEY, true)?
            .context("无法打开开机启动状态")?
            .remove(name)?;
    }
    Ok(())
}

pub fn set_enabled(data_dir: &Path, enabled: bool) -> Result<()> {
    let canonical = data_dir.canonicalize().context("无法解析数据目录")?;
    let Some(key) = registry::Key::open(RUN_KEY, true)? else {
        return Ok(());
    };
    let entry_name = startup_name(&canonical)?;
    if enabled {
        if let Some(saved) = key.read(&entry_name)?
            && !belongs_to(&saved, &canonical)
        {
            bail!("开机启动设置被其他程序占用");
        }
        let command = command(&std::env::current_exe()?, &canonical);
        key.write_verified(&entry_name, &startup_value(&command))?;
    } else if let Some(value) = key.read(&entry_name)?
        && belongs_to(&value, &canonical)
    {
        key.remove(&entry_name)?;
        remove_approval(&entry_name)?;
    }
    Ok(())
}
