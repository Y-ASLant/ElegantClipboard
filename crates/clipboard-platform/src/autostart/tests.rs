use super::*;

fn value(exe: &Path, data_dir: &Path) -> registry::Value {
    registry::Value {
        kind: REG_SZ,
        bytes: to_wide_bytes(&command(exe, data_dir)),
    }
}

#[test]
fn previous_executable_and_verbatim_data_path_still_identify_owned_startup() {
    let old = Path::new(r"C:\Users\用户\AppData\Roaming\ElegantClipboard-GPUI");
    let saved = value(Path::new(r"D:\old release\ElegantClipboard.exe"), old);
    assert!(belongs_to(
        &saved,
        Path::new(r"\\?\C:\Users\用户\AppData\Roaming\ElegantClipboard-GPUI")
    ));
    assert!(!belongs_to(
        &saved,
        Path::new(r"C:\Users\用户\AppData\Roaming\ElegantClipboard")
    ));
    let other = value(Path::new(r"D:\another-app.exe"), old);
    assert!(!belongs_to(&other, old));
}

#[test]
fn startup_identity_rejects_other_arguments_and_corrupt_values() {
    let data_dir = Path::new(r"D:\history");
    let mut saved = value(Path::new(r"D:\ElegantClipboard.exe"), data_dir);
    saved.bytes = to_wide_bytes(&format!("{} --reset", saved.string().unwrap()));
    assert!(!belongs_to(&saved, data_dir));
    saved.bytes = to_wide_bytes(&format!(
        "{}\0garbage",
        command(Path::new(r"D:\ElegantClipboard.exe"), data_dir)
    ));
    assert!(!belongs_to(&saved, data_dir));
    saved.bytes.pop();
    assert!(!belongs_to(&saved, data_dir));
}

#[test]
fn legacy_migration_only_accepts_the_complete_owned_command() {
    let dir = Path::new(r"\\?\D:\用户\A & B");
    let legacy = r#"cmd.exe /c set "ELEGANTCLIPBOARD_START_HIDDEN=1"&& set "ELEGANTCLIPBOARD_DATA_DIR=D:\用户\A & B"&& start "" /B "D:\old release\ElegantClipboard.exe""#;
    assert_eq!(
        owned_executable(legacy, dir),
        Some(Path::new(r"D:\old release\ElegantClipboard.exe"))
    );
    assert!(!belongs_to(&startup_value(legacy), Path::new(r"D:\other")));
    assert!(!belongs_to(
        &startup_value(&format!("{legacy} && extra")),
        dir
    ));
    assert!(!belongs_to(
        &startup_value(&legacy.replace("=1", "=0")),
        dir
    ));
}

#[test]
fn windows_launch_roundtrips_hidden_and_elevated_paths_without_a_shell() {
    use crate::launch_env::WindowsLaunch;
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows::{
        Win32::{
            Foundation::{HLOCAL, LocalFree},
            UI::Shell::CommandLineToArgvW,
        },
        core::PCWSTR,
    };

    let exe = Path::new(r"C:\Program Files\ElegantClipboard.exe");
    for dir in [
        Path::new(r"\\?\D:\剪贴板 & notes\user data"),
        Path::new(r"D:\"),
    ] {
        for mode in [WindowsLaunch::Autostart, WindowsLaunch::Elevation] {
            let cmd = match mode {
                WindowsLaunch::Autostart => command(exe, dir),
                WindowsLaunch::Elevation => {
                    format!("\"{}\" {}", exe.display(), mode.arguments(dir))
                }
            };
            let wide = to_wide(&cmd);
            let mut count = 0;
            let argv = unsafe { CommandLineToArgvW(PCWSTR(wide.as_ptr()), &mut count) };
            assert!(!argv.is_null());
            let args: Vec<_> = unsafe { std::slice::from_raw_parts(argv, count as usize) }
                .iter()
                .map(|arg| OsString::from_wide(unsafe { arg.as_wide() }))
                .collect();
            unsafe {
                let _ = LocalFree(Some(HLOCAL(argv.cast())));
            }
            assert_eq!(args[0], exe.as_os_str());
            assert_eq!(
                WindowsLaunch::parse(args.into_iter().skip(1)),
                Some((mode, dir.to_owned()))
            );
        }
    }
}
