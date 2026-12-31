//! Current-user Windows startup entries.

use crate::instance::{to_wide, to_wide_bytes};
use anyhow::{Context, Result, bail, ensure};
use registry::{Key, Value};
use std::path::{Path, PathBuf};
use windows::Win32::System::Registry::REG_SZ;

mod registry;
#[cfg(test)]
mod tests;

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const APPROVAL_KEY: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";

const PREFIX: &str = "ElegantClipboard-";

fn is_startup_name(name: &str) -> bool {
    name.get(..PREFIX.len())
        .is_some_and(|s| s.eq_ignore_ascii_case(PREFIX))
        && name.len() == PREFIX.len() + 16
        && name.as_bytes()[PREFIX.len()..]
            .iter()
            .all(u8::is_ascii_hexdigit)
}

fn startup_name(data_dir: &Path) -> Result<String> {
    if !data_dir.is_absolute() {
        bail!("开机启动数据目录必须为绝对路径");
    }
    let normalized = data_dir.to_string_lossy().to_lowercase();
    let hash = clipboard_core::backup::hash_token(normalized.as_bytes());
    Ok(format!("{PREFIX}{}", &hash[..16]))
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
fn parse_command(saved: &str) -> Option<(&Path, &Path)> {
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
        && Path::new(data).is_absolute())
    .then_some((path, Path::new(data)))
}

fn owned_executable<'a>(saved: &'a str, data_dir: &Path) -> Option<&'a Path> {
    let (exe, data) = parse_command(saved)?;
    (path_key(data) == path_key(data_dir)).then_some(exe)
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

struct Startup<'a> {
    exe: &'a Path,
    run: &'a str,
    approval: &'a str,
}

impl<'a> Startup<'a> {
    fn new(exe: &'a Path) -> Self {
        Self {
            exe,
            run: RUN_KEY,
            approval: APPROVAL_KEY,
        }
    }

    fn owns(&self, name: &str, value: &Value) -> bool {
        let Some(text) = value.string() else {
            return false;
        };
        let Some((exe, data)) = parse_command(&text) else {
            return false;
        };
        path_key(exe) == path_key(self.exe)
            && startup_name(data).is_ok_and(|expected| name.eq_ignore_ascii_case(&expected))
    }

    fn registered(&self, run: &Key, dir: &Path) -> Result<bool> {
        let name = startup_name(dir)?;
        Ok(run
            .read(&name)?
            .is_some_and(|v| self.owns(&name, &v) && belongs_to(&v, dir)))
    }

    // Explorer may have queued both commands before either copy has started.
    // Never let an obsolete command open a second database, or bypass a disabled
    // entry for the selected directory. A lone stale command follows the move.
    fn login_directory(&self, requested: &Path, selected: &Path) -> Result<Option<PathBuf>> {
        if path_key(requested) != path_key(selected)
            && let Some(run) = Key::open(self.run, false)?
        {
            let requested_registered = self.registered(&run, requested)?;
            let target = startup_name(selected)?;
            if let Some(value) = run.read(&target)? {
                // Another installation can own the selected profile. Don't
                // race its executable for the lock or change its registration.
                if belongs_to(&value, selected)
                    && (requested_registered || self.owns(&target, &value))
                {
                    return Ok(None);
                }
            } else if requested_registered {
                return Ok(Some(selected.to_owned()));
            }
        }
        Ok(Some(requested.to_owned()))
    }

    fn approval_for(&self, name: &str) -> Result<Option<Value>> {
        match Key::open(self.approval, false)? {
            Some(key) => key.read(name),
            None => Ok(None),
        }
    }

    fn remove(&self, run: &Key, name: &str, saved: &Value) -> Result<()> {
        let approval = self.approval_for(name)?;
        ensure!(
            run.read(name)?.as_ref() == Some(saved),
            "开机启动项已更改，请重试"
        );
        run.remove(name)?;
        if let Some(old) = approval {
            let key = Key::open(self.approval, true)?.context("无法打开开机启动状态")?;
            if run.read(name)?.is_none() && key.read(name)?.as_ref() == Some(&old) {
                key.remove(name)?;
            }
        }
        Ok(())
    }

    // Windows keys StartupApproved by value name. Stage it before publishing
    // the new command, so a disabled entry never becomes enabled on a failed move.
    fn transfer(
        &self,
        run: &Key,
        source: &str,
        saved: &Value,
        target: &str,
        command: &Value,
    ) -> Result<()> {
        let approval = self.approval_for(source)?;
        let previous = self.approval_for(target)?;
        let state = if approval.is_some() && approval != previous {
            Some(Key::open(self.approval, true)?.context("无法打开开机启动状态")?)
        } else {
            None
        };
        ensure!(run.read(target)?.is_none(), "开机启动设置被其他程序占用");
        let result = (|| -> Result<()> {
            if let (Some(key), Some(value)) = (&state, &approval) {
                key.write_verified(target, value)?;
            }
            ensure!(
                run.read(source)?.as_ref() == Some(saved)
                    && self.approval_for(source)? == approval
                    && run.read(target)?.is_none(),
                "开机启动项已更改，请重试"
            );
            run.write_verified(target, command)
        })();
        if let Err(error) = result {
            if let Some(key) = state
                && run.read(target)?.is_none()
                && key.read(target)? == approval
            {
                match previous {
                    Some(old) => key.write_verified(target, &old)?,
                    None => key.remove(target)?,
                }
            }
            return Err(error);
        }
        Ok(())
    }

    fn other_entries(&self, run: &Key, target: &str) -> Result<Vec<(String, Value)>> {
        let mut entries = Vec::new();
        for name in run.startup_names()? {
            if !name.eq_ignore_ascii_case(target)
                && let Some(saved) = run.read(&name)?
                && self.owns(&name, &saved)
            {
                entries.push((name, saved));
            }
        }
        Ok(entries)
    }

    // Run after the selected profile has opened. This handles both a successful
    // relocation and an upgrade from 2.0.0, and retries incomplete cleanup.
    fn reconcile(&self, selected: &Path) -> Result<bool> {
        let Some(read) = Key::open(self.run, false)? else {
            return Ok(false);
        };
        let target = startup_name(selected)?;
        let existing = read.read(&target)?;
        let others = self.other_entries(&read, &target)?;
        let expected = startup_value(&command(self.exe, selected));
        if existing.as_ref() == Some(&expected) && others.is_empty() {
            return Ok(false);
        }
        if let Some(saved) = &existing {
            if !self.owns(&target, saved) || !belongs_to(saved, selected) {
                ensure!(others.is_empty(), "开机启动设置被其他程序占用");
                return Ok(false);
            }
        } else if others.is_empty() {
            return Ok(false);
        }
        let run = Key::open(self.run, true)?.context("无法更新开机启动命令")?;
        if let Some(saved) = existing {
            if saved != expected {
                ensure!(
                    run.read(&target)? == Some(saved),
                    "开机启动项已更改，请重试"
                );
                run.write_verified(&target, &expected)?;
            }
        } else if let Some(((name, saved), rest)) = others.split_first() {
            // No target value to break the tie. Registry enumeration order
            // cannot decide whether Windows should allow this app at login.
            let approval = self.approval_for(name)?;
            for (other, _) in rest {
                ensure!(
                    self.approval_for(other)? == approval,
                    "旧启动项的启用状态不同，请在当前保存位置重新开启开机启动"
                );
            }
            self.transfer(&run, name, saved, &target, &expected)?;
        }
        for (name, saved) in &others {
            ensure!(
                run.read(&target)?.as_ref() == Some(&expected),
                "开机启动项已更改，请重试"
            );
            self.remove(&run, name, saved)?;
        }
        Ok(!others.is_empty())
    }

    fn set_enabled(&self, dir: &Path, enabled: bool, primary: bool) -> Result<()> {
        let run = Key::open(self.run, true)?.context("无法打开开机启动设置")?;
        let name = startup_name(dir)?;
        let saved = run.read(&name)?;
        if enabled {
            if saved.as_ref().is_some_and(|s| !belongs_to(s, dir)) {
                bail!("开机启动设置被其他程序占用");
            }
            if !primary && !self.other_entries(&run, &name)?.is_empty() {
                bail!("另一个数据目录已开启开机启动，请先关闭该目录的开机启动");
            }
            run.write_verified(&name, &startup_value(&command(self.exe, dir)))?;
            if primary {
                self.reconcile(dir)?;
            }
        } else {
            if primary {
                for (other, value) in self.other_entries(&run, &name)? {
                    self.remove(&run, &other, &value)?;
                }
            }
            if let Some(value) = saved
                && self.owns(&name, &value)
                && belongs_to(&value, dir)
            {
                self.remove(&run, &name, &value)?;
            }
        }
        Ok(())
    }
}

fn selected_directory() -> Result<PathBuf> {
    crate::resolve_data_directory(None)?
        .canonicalize()
        .context("无法解析当前保存位置")
}

/// Only login launches consult this guard. Manual profiles and administrator
/// handoffs retain their explicit directory.
pub fn login_directory(requested: &Path) -> Result<Option<PathBuf>> {
    let selected = selected_directory()?;
    Startup::new(&std::env::current_exe()?).login_directory(requested, &selected)
}

/// Repair this installation's startup entries only from the selected profile.
pub fn reconcile(data_dir: &Path) -> Result<bool> {
    let dir = data_dir.canonicalize()?;
    if path_key(&selected_directory()?) != path_key(&dir) {
        return Ok(false);
    }
    Startup::new(&std::env::current_exe()?).reconcile(&dir)
}

pub fn enabled(data_dir: &Path) -> Result<bool> {
    let Some(key) = Key::open(RUN_KEY, false)? else {
        return Ok(false);
    };
    let canonical = data_dir.canonicalize().context("无法解析数据目录")?;
    Startup::new(&std::env::current_exe()?).registered(&key, &canonical)
}

pub fn set_enabled(data_dir: &Path, enabled: bool) -> Result<()> {
    let dir = data_dir.canonicalize().context("无法解析数据目录")?;
    let primary = path_key(&selected_directory()?) == path_key(&dir);
    Startup::new(&std::env::current_exe()?).set_enabled(&dir, enabled, primary)
}
