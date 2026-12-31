//! Windows 管理员启动。登录自启和手动启动共用同一个已授权的按需任务。

#[path = "elevation/task.rs"]
mod task;

use crate::{instance::to_wide, launch_env::WindowsLaunch};
use anyhow::{Context, Result, ensure};
use std::{env, io, mem::size_of, path::Path};
use windows::{
    Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0},
        Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
        System::Threading::{
            CreateEventW, EVENT_MODIFY_STATE, GetCurrentProcess, OpenEventW, OpenProcessToken,
            SetEvent, WaitForSingleObject,
        },
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    },
    core::{Owned, PCWSTR, w},
};

pub fn is_elevated() -> io::Result<bool> {
    let mut token = HANDLE::default();
    let mut elevation = TOKEN_ELEVATION::default();
    let mut returned = 0u32;
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).map_err(io::Error::other)?;
        let token = Owned::new(token);
        GetTokenInformation(
            *token,
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        )
        .map_err(io::Error::other)?;
    }
    Ok(elevation.TokenIsElevated != 0)
}

struct Launch {
    exe: String,
    arguments: String,
    scope: String,
}

impl Launch {
    fn current(data_dir: &Path) -> Result<Self> {
        let exe = env::current_exe()?
            .into_os_string()
            .into_string()
            .map_err(|_| anyhow::anyhow!("无法编码程序路径"))?;
        let data_dir = data_dir
            .canonicalize()
            .context("无法解析管理员启动数据目录")?;
        Ok(Self::new(exe, &data_dir))
    }

    fn new(exe: String, data_dir: &Path) -> Self {
        let arguments = WindowsLaunch::Elevation.arguments(data_dir);
        let scope = clipboard_core::backup::hash_token(
            format!("{exe}\0{arguments}").to_lowercase().as_bytes(),
        );
        Self {
            exe,
            arguments,
            scope,
        }
    }

    fn event(&self, hidden: bool) -> Vec<u16> {
        to_wide(&format!(
            "Local\\ElegantClipboard.Admin.{}.{hidden}",
            self.scope
        ))
    }

    fn pending(&self, hidden: bool) -> Result<Owned<HANDLE>> {
        let name = self.event(hidden);
        let ready = unsafe { Owned::new(CreateEventW(None, false, false, PCWSTR(name.as_ptr()))?) };
        ensure!(
            unsafe { GetLastError() } != ERROR_ALREADY_EXISTS,
            "已有管理员启动请求"
        );
        Ok(ready)
    }

    fn acknowledge(&self) -> Result<bool> {
        for hidden in [true, false] {
            let name = self.event(hidden);
            if let Ok(event) =
                unsafe { OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(name.as_ptr())) }
            {
                let event = unsafe { Owned::new(event) };
                unsafe { SetEvent(*event)? };
                return Ok(hidden);
            }
        }
        anyhow::bail!("管理员启动请求已失效")
    }

    fn request_consent(&self) -> Result<()> {
        let exe = to_wide(&self.exe);
        let arguments = to_wide(&self.arguments);
        let result = unsafe {
            ShellExecuteW(
                None,
                w!("runas"),
                PCWSTR(exe.as_ptr()),
                PCWSTR(arguments.as_ptr()),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if (result.0 as usize) <= 32 {
            return Err(io::Error::last_os_error().into());
        }
        Ok(())
    }
}

/// A queued task is not proof that a process started. The elevated process
/// acknowledges before attempting to acquire the original instance's lock.
/// The event also carries the one-shot visibility choice, never task arguments.
pub fn relaunch_elevated(data_dir: &Path, hidden: bool) -> Result<()> {
    let launch = Launch::current(data_dir)?;
    let ready = launch.pending(hidden)?;
    let acknowledged = || unsafe { WaitForSingleObject(*ready, 5000) == WAIT_OBJECT_0 };
    if task::run(&launch).is_ok() && acknowledged() {
        return Ok(());
    }
    launch.request_consent()?;
    ensure!(acknowledged(), "等待管理员实例启动超时");
    Ok(())
}

/// Reject stale/unsolicited task invocations, including a delayed task after
/// UAC was cancelled. A non-elevated child must never recurse into runas.
pub fn accept_relaunch(data_dir: &Path) -> Result<bool> {
    ensure!(is_elevated()?, "管理员实例未获得权限");
    Launch::current(data_dir)?.acknowledge()
}

/// Only an already elevated instance can authorize the fixed action. Failure
/// to register never prevents the user's next explicit UAC request.
pub fn sync_task(data_dir: &Path, enabled: bool) -> Result<()> {
    if enabled && !is_elevated()? {
        return Ok(());
    }
    task::sync(&Launch::current(data_dir)?, enabled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handoff_is_scoped_to_the_requested_directory_and_expires_with_the_parent() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let other = tempfile::tempdir()?;
        let launch = Launch::current(dir.path())?;
        for hidden in [true, false] {
            let ready = launch.pending(hidden)?;
            assert!(Launch::current(other.path())?.acknowledge().is_err());
            assert!(launch.pending(hidden).is_err());
            let child = Launch::current(&dir.path().canonicalize()?)?;
            assert_eq!(child.acknowledge()?, hidden);
            assert_eq!(unsafe { WaitForSingleObject(*ready, 0) }, WAIT_OBJECT_0);
            drop(ready);
            assert!(child.acknowledge().is_err());
        }
        Ok(())
    }
}
