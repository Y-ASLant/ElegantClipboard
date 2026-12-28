//! Internal launch switches for the GUI binary. Windows Run and Task Scheduler
//! launch the executable directly and cannot supply a custom environment.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

pub const DATA_DIR: &str = "ELEGANTCLIPBOARD_DATA_DIR";
pub const START_HIDDEN: &str = "ELEGANTCLIPBOARD_START_HIDDEN";
pub const NO_MONITOR: &str = "ELEGANTCLIPBOARD_NO_MONITOR";
pub const SMOKE_TEST: &str = "ELEGANTCLIPBOARD_SMOKE_TEST";

const WAIT_FLAG: &str = ".wait-for-instance";

#[cfg(windows)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowsLaunch {
    Autostart,
    Elevation,
}

#[cfg(windows)]
impl WindowsLaunch {
    pub(crate) fn arguments(self, data_dir: &Path) -> String {
        let mode = match self {
            Self::Autostart => "--start-hidden",
            Self::Elevation => "--admin-launch",
        };
        let path = data_dir.to_string_lossy();
        let trailing = &path[path.trim_end_matches('\\').len()..];
        format!("{mode} --data-dir \"{path}{trailing}\"")
    }

    /// Only consume the two private, complete launch forms. In particular,
    /// unrelated command lines must not switch the active data directory.
    pub fn parse(mut args: impl Iterator<Item = std::ffi::OsString>) -> Option<(Self, PathBuf)> {
        let mode = match args.next()?.to_str()? {
            "--start-hidden" => Self::Autostart,
            "--admin-launch" => Self::Elevation,
            _ => return None,
        };
        if args.next()? != "--data-dir" {
            return None;
        }
        let path = PathBuf::from(args.next()?);
        (path.is_absolute() && args.next().is_none()).then_some((mode, path))
    }
}

pub fn truthy(name: &str) -> bool {
    match env::var(name) {
        Ok(value) => matches!(
            value.trim(),
            "1" | "true" | "TRUE" | "yes" | "YES" | "on" | "ON"
        ),
        Err(_) => false,
    }
}

pub fn data_dir() -> Option<PathBuf> {
    env::var_os(DATA_DIR)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

pub fn start_hidden() -> bool {
    truthy(START_HIDDEN)
}

pub fn monitor() -> bool {
    !truthy(NO_MONITOR) && !truthy(SMOKE_TEST)
}

pub fn smoke_test() -> bool {
    truthy(SMOKE_TEST)
}

/// Mark the next process using this data directory to wait for the instance lock.
pub fn mark_wait_for_instance(data_dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(data_dir)?;
    fs::write(data_dir.join(WAIT_FLAG), b"")
}

/// Consume a one-shot wait flag left by a restart or import.
pub fn take_wait_for_instance(data_dir: &Path) -> bool {
    let path = data_dir.join(WAIT_FLAG);
    if !path.is_file() {
        return false;
    }
    let _ = fs::remove_file(&path);
    true
}

/// Apply launch env on a child process. `None` clears DATA_DIR so the child
/// reads `data-location` after a pending relocate (must not inherit the old path).
pub fn apply(command: &mut std::process::Command, data_dir: Option<&Path>) {
    match data_dir {
        Some(path) => {
            command.env(DATA_DIR, path);
        }
        None => {
            command.env_remove(DATA_DIR);
        }
    }
}

pub fn apply_no_monitor(command: &mut std::process::Command) {
    command.env(NO_MONITOR, "1");
}

pub fn apply_start_hidden(command: &mut std::process::Command) {
    command.env(START_HIDDEN, "1");
}

pub fn apply_smoke_test(command: &mut std::process::Command) {
    command.env(SMOKE_TEST, "1");
    command.env(NO_MONITOR, "1");
}
