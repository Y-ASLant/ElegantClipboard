//! Explorer's per-user DisabledHotkeys is the source of truth, as in v1.2.10.

use crate::hotkey::Hotkey;
use anyhow::{Context, Result, anyhow, ensure};
use async_channel::Sender;
use clipboard_core::preferences::HotkeyPreference;
use std::{
    ffi::OsString,
    io::ErrorKind,
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    process::Command,
    sync::LazyLock,
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::{
            SystemInformation::GetWindowsDirectoryW,
            Threading::{
                CreateMutexW, OpenProcess, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
                PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, QueryFullProcessImageNameW, ReleaseMutex,
                TerminateProcess, WaitForSingleObject,
            },
        },
        UI::WindowsAndMessaging::{FindWindowW, GetShellWindow, GetWindowThreadProcessId},
    },
    core::{Owned, PCWSTR, PWSTR, w},
};
use winreg::{RegKey, enums::*, types::FromRegValue};

const EXPLORER_ADVANCED: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const DISABLED_HOTKEYS: &str = "DisabledHotkeys";

pub fn shortcut() -> &'static HotkeyPreference {
    static SHORTCUT: LazyLock<HotkeyPreference> =
        LazyLock::new(|| HotkeyPreference::Shortcut("Win+V".into()));
    &SHORTCUT
}

pub fn is_replaced() -> Result<bool> {
    match RegKey::predef(HKEY_CURRENT_USER).open_subkey(EXPLORER_ADVANCED) {
        Ok(key) => Ok(read_disabled(&key)?.as_deref().is_some_and(contains_v)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).context("读取 Explorer 快捷键设置"),
    }
}

// 切换锁覆盖注册表更新和 Explorer 重启；持有锁只跟随本应用的热键线程。
pub(crate) const SWITCH: WinVMutex = WinVMutex {
    name: w!("Local\\ElegantClipboard.WinVSwitch"),
    busy: "另一个实例正在切换 Win+V，请稍后重试",
};
pub(crate) const OWNER: WinVMutex = WinVMutex {
    name: w!("Local\\ElegantClipboard.WinVOwner"),
    busy: "另一个 ElegantClipboard 实例正在使用 Win+V，请在该实例中关闭替换或先退出该实例",
};

pub(crate) struct WinVMutex {
    name: PCWSTR,
    busy: &'static str,
}

pub(crate) struct WinVGuard(Owned<HANDLE>);

impl WinVMutex {
    pub(crate) fn acquire(&self) -> Result<WinVGuard> {
        let handle = unsafe { Owned::new(CreateMutexW(None, false, self.name)?) };
        match unsafe { WaitForSingleObject(*handle, 0) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(WinVGuard(handle)),
            WAIT_TIMEOUT => anyhow::bail!(self.busy),
            _ => Err(windows::core::Error::from_thread()).context("无法锁定 Win+V 设置"),
        }
    }
}

impl Drop for WinVGuard {
    fn drop(&mut self) {
        let _ = unsafe { ReleaseMutex(*self.0) };
    }
}

/// Return the persisted mode, the live shortcut, and any operation or recovery error.
/// With listening off, restore Explorer without registering a custom or recovery key.
pub fn set_replacement(
    enabled: bool,
    was_replaced: bool,
    custom: HotkeyPreference,
    events: Option<Sender<(isize, u32)>>,
    mut hotkey: Option<Hotkey>,
) -> (bool, Option<Hotkey>, Result<()>) {
    let _switch = match SWITCH.acquire() {
        Ok(guard) => guard,
        Err(error) => return (was_replaced, hotkey, Err(error)),
    };
    let settings = (|| {
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey_with_flags(EXPLORER_ADVANCED, KEY_QUERY_VALUE | KEY_SET_VALUE)
            .context("打开 Explorer 快捷键设置")?;
        let original = read_disabled(&key)?;
        Ok((key, original))
    })();
    let (key, original) = match settings {
        Ok(settings) => settings,
        Err(error) => return (was_replaced, hotkey, Err(error)),
    };
    let next = match replacement_keys(original.as_deref(), enabled, hotkey.as_ref(), &OWNER) {
        Ok(next) => next,
        Err(error) => {
            return (
                original.as_deref().is_some_and(contains_v),
                hotkey,
                Err(error),
            );
        }
    };
    let changed = (|| {
        let shell = Explorer::current()?;
        let registry_changed = next.as_deref() != original.as_deref();
        if registry_changed {
            write_disabled(&key, next.as_deref())?;
        }
        // Otherwise Windows cannot register its own Win+V as Explorer starts.
        drop(hotkey.take());
        let applied = shell.restart().and_then(|()| {
            if enabled && let Some(events) = &events {
                hotkey = Some(Hotkey::start(shortcut(), events.clone())?);
            }
            Ok(())
        });
        if let Err(error) = applied {
            let restored = (|| {
                if registry_changed {
                    write_disabled(&key, original.as_deref())?;
                }
                shell.recover(registry_changed)
            })();
            return Err(match restored {
                Ok(()) => error,
                Err(restore) => anyhow!("{error:#}；恢复 Explorer 快捷键设置失败：{restore:#}"),
            });
        }
        Ok(())
    })();
    let replaced = if changed.is_ok() {
        enabled
    } else {
        is_replaced().unwrap_or(was_replaced)
    };
    let choice = if replaced { shortcut() } else { &custom };
    let registration = if let Some(events) = events
        && hotkey.is_none()
        && *choice != HotkeyPreference::Disabled
    {
        Hotkey::start(choice, events).map(|registered| hotkey = Some(registered))
    } else {
        Ok(())
    };
    let result = match (changed, registration) {
        (Err(change), Err(register)) => Err(anyhow!("{change:#}；{register:#}")),
        (Err(error), _) | (_, Err(error)) => Err(error),
        _ => Ok(()),
    };
    (replaced, hotkey, result)
}

fn read_disabled(key: &RegKey) -> Result<Option<String>> {
    let value = match key.get_raw_value(DISABLED_HOTKEYS) {
        Ok(value) => value,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).context("读取 DisabledHotkeys"),
    };
    ensure!(value.vtype == REG_SZ, "DisabledHotkeys 不是字符串，未修改");
    Ok(Some(String::from_reg_value(&value)?))
}

fn write_disabled(key: &RegKey, value: Option<&str>) -> Result<()> {
    match value {
        Some(value) => key.set_value(DISABLED_HOTKEYS, &value),
        None => match key.delete_value(DISABLED_HOTKEYS) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            result => result,
        },
    }
    .context("更新 DisabledHotkeys")
}

fn contains_v(keys: &str) -> bool {
    keys.contains(['V', 'v'])
}

fn replacement_keys(
    keys: Option<&str>,
    enabled: bool,
    hotkey: Option<&Hotkey>,
    owner: &WinVMutex,
) -> Result<Option<String>> {
    // RegisterHotKey 失败也可能是系统或其他应用占用，不能据此阻止关闭。
    // SWITCH 已阻止新注册，只需检查是否仍有其他实例持有 Win+V。
    if keys.is_some_and(contains_v) && !hotkey.is_some_and(Hotkey::holds_win_v) {
        drop(owner.acquire()?);
    }
    Ok(disabled_with_win_v(keys, enabled))
}

fn disabled_with_win_v(keys: Option<&str>, disabled: bool) -> Option<String> {
    if keys.is_some_and(contains_v) == disabled {
        return keys.map(str::to_owned);
    }
    if disabled {
        let mut next = keys.unwrap_or_default().to_owned();
        next.push('V');
        Some(next)
    } else {
        let next = keys.unwrap_or_default().replace(['V', 'v'], "");
        (!next.is_empty()).then_some(next)
    }
}

struct Explorer {
    pid: u32,
    process: Owned<HANDLE>,
    executable: PathBuf,
}

impl Explorer {
    fn current() -> Result<Self> {
        let pid = shell_pid();
        ensure!(pid != 0, "未找到当前桌面的 Explorer，请先打开资源管理器");
        let process = unsafe {
            Owned::new(OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE,
                false,
                pid,
            )?)
        };
        let mut windows = [0u16; 260];
        let length = unsafe { GetWindowsDirectoryW(Some(&mut windows)) } as usize;
        ensure!(
            (1..windows.len()).contains(&length),
            "无法找到 Windows 目录"
        );
        let executable =
            PathBuf::from(OsString::from_wide(&windows[..length])).join("explorer.exe");
        let mut image = [0u16; 1024];
        let mut length = image.len() as u32;
        unsafe {
            QueryFullProcessImageNameW(
                *process,
                PROCESS_NAME_FORMAT(0),
                PWSTR::from_raw(image.as_mut_ptr()),
                &mut length,
            )?;
        }
        ensure!(
            executable
                .as_os_str()
                .eq_ignore_ascii_case(OsString::from_wide(&image[..length as usize])),
            "当前桌面使用自定义 Shell，未重启"
        );
        Ok(Self {
            pid,
            process,
            executable,
        })
    }

    fn restart(&self) -> Result<()> {
        ensure!(shell_pid() == self.pid, "Explorer 已变化，未重启旧进程");
        unsafe { TerminateProcess(*self.process, 0) }.context("无法结束当前桌面的 Explorer")?;
        ensure!(
            unsafe { WaitForSingleObject(*self.process, 5000) } == WAIT_OBJECT_0,
            "等待 Explorer 退出超时"
        );
        if !wait_for_shell(self.pid, Duration::from_secs(2)) {
            self.launch()?;
        }
        Ok(())
    }

    fn recover(&self, registry_changed: bool) -> Result<()> {
        match shell_pid() {
            0 => self.launch(),
            pid if pid != self.pid && registry_changed => Self::current()?.restart(),
            _ => Ok(()),
        }
    }

    fn launch(&self) -> Result<()> {
        Command::new(&self.executable)
            .spawn()
            .context("无法启动 Explorer")?;
        ensure!(
            wait_for_shell(self.pid, Duration::from_secs(8)),
            "等待 Explorer 恢复任务栏超时"
        );
        Ok(())
    }
}

fn shell_pid() -> u32 {
    let mut pid = 0;
    let window = unsafe { GetShellWindow() };
    if !window.is_invalid() {
        unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    }
    pid
}

fn wait_for_shell(old_pid: u32, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        let pid = shell_pid();
        if pid != 0 && pid != old_pid && unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.is_ok() {
            return true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabling_without_a_live_hotkey_is_blocked_only_by_another_instance() -> Result<()> {
        let name = crate::instance::to_wide(&format!(
            "Local\\ElegantClipboard.Test.WinVOwner.{}",
            std::process::id()
        ));
        let owner = || WinVMutex {
            name: PCWSTR(name.as_ptr()),
            ..OWNER
        };
        let disable = || replacement_keys(Some("EvQ"), false, None, &owner());
        let held = owner().acquire()?;
        // Windows 互斥量可在同一线程重入，另一实例必须从不同线程探测。
        let blocked = thread::scope(|scope| scope.spawn(disable).join().unwrap());
        assert!(blocked.is_err());
        drop(held);
        assert_eq!(disable()?.as_deref(), Some("EQ"));
        Ok(())
    }

    #[test]
    fn toggling_win_v_preserves_other_disabled_hotkeys() {
        let enabled = disabled_with_win_v(Some("EQ"), true);
        assert_eq!(enabled.as_deref(), Some("EQV"));
        assert_eq!(
            disabled_with_win_v(enabled.as_deref(), false).as_deref(),
            Some("EQ")
        );
    }

    #[test]
    fn removes_only_win_v_when_the_registry_already_contains_it() {
        assert_eq!(disabled_with_win_v(Some("Vv"), false), None);
        assert_eq!(disabled_with_win_v(Some("vE"), true).as_deref(), Some("vE"));
        assert_eq!(disabled_with_win_v(None, false), None);
    }
}
