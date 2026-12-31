use super::*;
use std::path::PathBuf;
use windows::Win32::System::Registry::REG_BINARY;

// Use real Windows value types, enumeration and read-back, never the user's Run keys.
struct Sandbox {
    root: String,
    run: String,
    approval: String,
    _temp: tempfile::TempDir,
    old: PathBuf,
    new: PathBuf,
}

impl Sandbox {
    fn new() -> Result<Self> {
        let root = format!(r"Software\ElegantClipboardTests-{}", uuid::Uuid::new_v4());
        let temp = tempfile::tempdir()?;
        let profile = |name| -> Result<PathBuf> {
            let path = temp.path().join(name);
            std::fs::create_dir(&path)?;
            Ok(path.canonicalize()?)
        };
        Ok(Self {
            run: format!(r"{root}\Run"),
            approval: format!(r"{root}\Approved"),
            root,
            old: profile("Local")?,
            new: profile("历史 & 记录")?,
            _temp: temp,
        })
    }

    fn startup(&self) -> Startup<'_> {
        Startup {
            exe: Path::new(r"C:\Program Files\ElegantClipboard.exe"),
            run: &self.run,
            approval: &self.approval,
        }
    }

    fn keys(&self) -> Result<(registry::Key, registry::Key)> {
        Ok((
            registry::Key::open(&self.run, true)?.unwrap(),
            registry::Key::open(&self.approval, true)?.unwrap(),
        ))
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ =
            winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).delete_subkey_all(&self.root);
    }
}

fn approval(bytes: &[u8]) -> registry::Value {
    registry::Value {
        kind: REG_BINARY,
        bytes: bytes.to_vec(),
    }
}

fn legacy(exe: &Path, data_dir: &Path) -> registry::Value {
    startup_value(&format!(
        r#"cmd.exe /c set "ELEGANTCLIPBOARD_START_HIDDEN=1"&& set "ELEGANTCLIPBOARD_DATA_DIR={}"&& start "" /B "{}""#,
        data_dir.display(),
        exe.display()
    ))
}

#[test]
fn relocation_moves_run_and_disabled_approval_once_without_enabling_a_fresh_install() -> Result<()>
{
    let s = Sandbox::new()?;
    let app = s.startup();
    let (run, approvals) = s.keys()?;
    let old = startup_name(&s.old)?;
    let new = startup_name(&s.new)?;
    assert!(!app.reconcile(&s.new)?);
    assert!(run.startup_names()?.is_empty());
    run.write_verified(&old, &legacy(app.exe, &s.old))?;
    let disabled = approval(&[3, 0, 0, 0, 20, 55, 10, 16, 3, 0, 0, 1]);
    approvals.write_verified(&old, &disabled)?;
    assert!(app.reconcile(&s.new)?);
    assert_eq!(run.read(&new)?, Some(value(app.exe, &s.new)));
    assert_eq!(approvals.read(&new)?, Some(disabled));
    assert_eq!(run.read(&old)?, None);
    assert_eq!(approvals.read(&old)?, None);
    assert!(!app.reconcile(&s.new)?);
    Ok(())
}

#[test]
fn duplicate_login_uses_saved_location_regardless_of_launch_order() -> Result<()> {
    let s = Sandbox::new()?;
    let app = s.startup();
    let (run, approvals) = s.keys()?;
    let old = startup_name(&s.old)?;
    let new = startup_name(&s.new)?;
    let disabled = approval(&[3; 12]);
    run.write_verified(&old, &legacy(app.exe, &s.old))?;
    run.write_verified(&new, &legacy(app.exe, &s.new))?;
    approvals.write_verified(&old, &approval(&[2; 12]))?;
    approvals.write_verified(&new, &disabled)?;
    assert_eq!(app.login_directory(&s.old, &s.new)?, None);
    assert_eq!(app.login_directory(&s.new, &s.new)?, Some(s.new.clone()));
    assert!(app.reconcile(&s.new)?);
    assert_eq!(run.startup_names()?, std::slice::from_ref(&new));
    assert_eq!(run.read(&new)?, Some(value(app.exe, &s.new)));
    assert_eq!(approvals.read(&new)?, Some(disabled));
    assert_eq!(approvals.read(&old)?, None);
    // Explorer can dispatch the old command even after its entry was removed.
    assert_eq!(app.login_directory(&s.old, &s.new)?, None);
    Ok(())
}

#[test]
fn reconciliation_leaves_other_installations_unrelated_names_and_modified_commands_alone()
-> Result<()> {
    let s = Sandbox::new()?;
    let app = s.startup();
    let (run, approvals) = s.keys()?;
    let foreign = Path::new(r"D:\Portable\ElegantClipboard.exe");
    let bad = s.old.join("malformed");
    let unrelated = [
        (startup_name(&s.old)?, value(foreign, &s.old)),
        (
            startup_name(&bad)?,
            startup_value(&format!("{} --extra", command(app.exe, &bad))),
        ),
        (
            startup_name(&s.old.join("mismatch"))?,
            value(app.exe, &s.old),
        ),
        ("MyShortcut".into(), legacy(app.exe, &s.old)),
        ("X".repeat(120), value(app.exe, &s.old)),
        (startup_name(&s.old.join("binary"))?, approval(&[4; 12])),
    ];
    for (name, saved) in &unrelated {
        run.write_verified(name, saved)?;
        approvals.write_verified(name, &approval(&[8; 12]))?;
    }
    let stale = s.old.join("already removed");
    let stale_name = startup_name(&stale)?;
    run.write_verified(&stale_name, &value(app.exe, &stale))?;
    app.set_enabled(&s.new, true, true)?;
    assert!(app.registered(&run, &s.new)?);
    assert_eq!(run.read(&stale_name)?, None);
    app.set_enabled(&s.new, false, true)?;
    for (name, saved) in unrelated {
        assert_eq!(run.read(&name)?, Some(saved));
        assert_eq!(approvals.read(&name)?, Some(approval(&[8; 12])));
    }
    Ok(())
}

#[test]
fn old_installation_cannot_win_the_selected_profile_lock_or_delete_its_entry() -> Result<()> {
    let s = Sandbox::new()?;
    let app = s.startup();
    let (run, _) = s.keys()?;
    let other = Path::new(r"D:\Other\ElegantClipboard.exe");
    let target = startup_name(&s.new)?;
    let foreign = value(other, &s.new);
    run.write_verified(&startup_name(&s.old)?, &legacy(app.exe, &s.old))?;
    run.write_verified(&target, &foreign)?;
    assert_eq!(app.login_directory(&s.old, &s.new)?, None);
    assert!(app.reconcile(&s.new).is_err());
    assert_eq!(run.read(&target)?, Some(foreign));
    assert_eq!(run.startup_names()?.len(), 2);
    Ok(())
}

#[test]
fn conflicting_target_and_concurrent_changes_do_not_destroy_startup_settings() -> Result<()> {
    let s = Sandbox::new()?;
    let app = s.startup();
    let (run, approvals) = s.keys()?;
    let old = startup_name(&s.old)?;
    let new = startup_name(&s.new)?;
    let saved = value(app.exe, &s.old);
    let other = startup_value("unrelated");
    run.write_verified(&old, &saved)?;
    run.write_verified(&new, &other)?;
    approvals.write_verified(&old, &approval(&[3; 12]))?;
    approvals.write_verified(&new, &approval(&[2; 12]))?;
    assert!(app.reconcile(&s.new).is_err());
    assert!(app.set_enabled(&s.new, true, true).is_err());
    assert_eq!(run.read(&old)?.as_ref(), Some(&saved));
    assert_eq!(run.read(&new)?.as_ref(), Some(&other));
    run.remove(&new)?;
    run.write_verified(&old, &other)?;
    assert!(
        app.transfer(&run, &old, &saved, &new, &value(app.exe, &s.new))
            .is_err()
    );
    assert!(app.remove(&run, &old, &saved).is_err());
    assert_eq!(run.read(&old)?, Some(other));
    assert_eq!(run.read(&new)?, None);
    assert_eq!(approvals.read(&old)?, Some(approval(&[3; 12])));
    assert_eq!(approvals.read(&new)?, Some(approval(&[2; 12])));
    Ok(())
}

#[test]
fn disabling_selected_profile_removes_all_duplicates_without_resurrection() -> Result<()> {
    let s = Sandbox::new()?;
    let app = s.startup();
    let (run, approvals) = s.keys()?;
    run.write_verified(&startup_name(&s.old)?, &value(app.exe, &s.old))?;
    assert_eq!(app.login_directory(&s.old, &s.new)?, Some(s.new.clone()));
    run.write_verified(&startup_name(&s.new)?, &value(app.exe, &s.new))?;
    approvals.write_verified(&startup_name(&s.new)?, &approval(&[3; 12]))?;
    assert!(app.set_enabled(&s.old, true, false).is_err());
    app.set_enabled(&s.new, false, true)?;
    assert!(run.startup_names()?.is_empty());
    assert!(approvals.startup_names()?.is_empty());
    assert!(!app.reconcile(&s.new)?);
    Ok(())
}

#[test]
fn multiple_orphans_require_an_explicit_choice_only_when_approval_states_conflict() -> Result<()> {
    let s = Sandbox::new()?;
    let app = s.startup();
    let (run, approvals) = s.keys()?;
    let third = s.old.join("previous");
    let first = startup_name(&s.old)?;
    let second = startup_name(&third)?;
    run.write_verified(&first, &legacy(app.exe, &s.old))?;
    run.write_verified(&second, &value(app.exe, &third))?;
    approvals.write_verified(&first, &approval(&[3; 12]))?;
    approvals.write_verified(&second, &approval(&[2; 12]))?;
    assert!(app.reconcile(&s.new).is_err());
    assert_eq!(run.startup_names()?.len(), 2);
    assert_eq!(run.read(&startup_name(&s.new)?)?, None);
    app.set_enabled(&s.new, true, true)?;
    assert_eq!(run.startup_names()?, [startup_name(&s.new)?]);
    assert!(approvals.startup_names()?.is_empty());

    run.remove(&startup_name(&s.new)?)?;
    run.write_verified(&first, &legacy(app.exe, &s.old))?;
    run.write_verified(&second, &value(app.exe, &third))?;
    assert!(app.reconcile(&s.new)?);
    assert_eq!(run.startup_names()?, [startup_name(&s.new)?]);
    Ok(())
}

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
