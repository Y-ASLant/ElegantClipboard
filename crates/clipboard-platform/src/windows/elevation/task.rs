//! Task Scheduler is only an elevation mechanism, never a login trigger.

use super::Launch;
use anyhow::{Context, Result, ensure};
use std::path::{Component, Path, Prefix};
use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, RPC_E_CHANGED_MODE, VARIANT_FALSE, VARIANT_TRUE},
        Storage::FileSystem::GetDriveTypeW,
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
            TaskScheduler::{
                IExecAction, IRegisteredTask, ITaskDefinition, ITaskFolder, ITaskService,
                TASK_ACTION_EXEC, TASK_CREATE, TASK_INSTANCES_PARALLEL,
                TASK_LOGON_INTERACTIVE_TOKEN, TASK_LOGON_NONE, TASK_RUNLEVEL_HIGHEST,
                TASK_RUNLEVEL_LUA, TaskScheduler,
            },
            Variant::VARIANT,
            WindowsProgramming::DRIVE_FIXED,
        },
    },
    core::{BSTR, Interface, PCWSTR},
};

const PREFIX: &str = "ElegantClipboard_AdminElevation-";
const DESCRIPTION: &str = "ElegantClipboard Admin Elevation";

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

fn with_scheduler<T>(operation: impl FnOnce(&ITaskService) -> Result<T>) -> Result<T> {
    // GPUI may have initialized COM already. Balance only our own successful call.
    let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _apartment = if initialized == RPC_E_CHANGED_MODE {
        None
    } else {
        initialized.ok()?;
        Some(Apartment)
    };
    let service: ITaskService =
        unsafe { CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)? };
    let empty = VARIANT::default();
    unsafe { service.Connect(&empty, &empty, &empty, &empty)? };
    operation(&service)
}

fn definition(service: &ITaskService, launch: &Launch) -> Result<ITaskDefinition> {
    // The scheduler expands environment variables and $(ArgN) substitutions.
    // Never grant an action whose target or arguments can change at Run time.
    for value in [&launch.exe, &launch.arguments] {
        ensure!(
            !value.contains('%') && !value.contains("$("),
            "计划任务路径包含可展开变量"
        );
    }
    unsafe {
        let task = service.NewTask(0)?;
        let settings = task.Settings()?;
        settings.SetAllowDemandStart(VARIANT_TRUE)?;
        settings.SetMultipleInstances(TASK_INSTANCES_PARALLEL)?;
        settings.SetDisallowStartIfOnBatteries(VARIANT_FALSE)?;
        settings.SetStopIfGoingOnBatteries(VARIANT_FALSE)?;
        settings.SetExecutionTimeLimit(&BSTR::from("PT0S"))?;
        let principal = task.Principal()?;
        principal.SetLogonType(TASK_LOGON_INTERACTIVE_TOKEN)?;
        principal.SetRunLevel(TASK_RUNLEVEL_HIGHEST)?;
        let action: IExecAction = task.Actions()?.Create(TASK_ACTION_EXEC)?.cast()?;
        action.SetPath(&BSTR::from(&launch.exe))?;
        action.SetArguments(&BSTR::from(&launch.arguments))?;
        task.RegistrationInfo()?
            .SetDescription(&BSTR::from(DESCRIPTION))?;
        Ok(task)
    }
}

fn launch_action(task: &ITaskDefinition) -> Result<Option<(BSTR, BSTR)>> {
    unsafe {
        let mut count = 0;
        task.Triggers()?.Count(&raw mut count)?;
        if count != 0 {
            return Ok(None);
        }
        let actions = task.Actions()?;
        actions.Count(&raw mut count)?;
        if count != 1 {
            return Ok(None);
        }
        let principal = task.Principal()?;
        let mut level = TASK_RUNLEVEL_LUA;
        let mut logon = TASK_LOGON_NONE;
        principal.RunLevel(&raw mut level)?;
        principal.LogonType(&raw mut logon)?;
        let action: IExecAction = actions.get_Item(1)?.cast()?;
        let mut path = BSTR::default();
        let mut arguments = BSTR::default();
        action.Path(&raw mut path)?;
        action.Arguments(&raw mut arguments)?;
        Ok(
            (level == TASK_RUNLEVEL_HIGHEST && logon == TASK_LOGON_INTERACTIVE_TOKEN)
                .then_some((path, arguments)),
        )
    }
}

fn matches_launch(task: &ITaskDefinition, launch: &Launch) -> Result<bool> {
    Ok(launch_action(task)?
        .is_some_and(|(path, args)| path == launch.exe && args == launch.arguments))
}

fn task_name(service: &ITaskService, launch: &Launch) -> Result<BSTR> {
    let identity = unsafe {
        format!(
            "{}\\{}\0{}",
            service.ConnectedDomain()?.display(),
            service.ConnectedUser()?.display(),
            launch.scope
        )
    };
    let hash = clipboard_core::backup::hash_token(identity.as_bytes());
    Ok(BSTR::from(format!("{PREFIX}{}", &hash[..24])))
}

// A disconnected share, removable drive or inaccessible file is not evidence of a move.
fn missing_local_file(path: &Path) -> bool {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
        return false;
    };
    let root = [letter as u16, b':' as u16, b'\\' as u16, 0];
    path.is_absolute()
        && unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) } == DRIVE_FIXED
        && matches!(path.try_exists(), Ok(false))
}

fn obsolete(
    service: &ITaskService,
    current: &Launch,
    name: &BSTR,
    task: &ITaskDefinition,
) -> Result<bool> {
    let mut description = BSTR::default();
    unsafe { task.RegistrationInfo()?.Description(&raw mut description)? };
    if description != DESCRIPTION {
        return Ok(false);
    }
    let Some((exe, args)) = launch_action(task)? else {
        return Ok(false);
    };
    let args = String::from_utf16(&args)?;
    let Some(raw) = args
        .strip_prefix("--admin-launch --data-dir \"")
        .and_then(|s| s.strip_suffix('"'))
    else {
        return Ok(false);
    };
    // WindowsLaunch doubles a trailing backslash before the closing quote.
    let dir = Path::new(
        raw.strip_suffix(r"\\")
            .map_or(raw, |_| &raw[..raw.len() - 1]),
    );
    if !dir.is_absolute() || raw.contains(['"', '\0']) {
        return Ok(false);
    }
    let previous = Launch::new(String::from_utf16(&exe)?, dir);
    if previous.arguments != args || task_name(service, &previous)? != *name {
        return Ok(false);
    }
    // A different *live* executable or database may be a separate installation/profile.
    if previous.exe == current.exe && previous.arguments != current.arguments {
        return Ok(missing_local_file(&dir.join("clipboard.db")));
    }
    Ok(previous.arguments == current.arguments
        && previous.exe != current.exe
        && missing_local_file(Path::new(&previous.exe)))
}

struct Registration {
    root: ITaskFolder,
    name: BSTR,
    task: Option<IRegisteredTask>,
}

impl Registration {
    fn lookup(service: &ITaskService, launch: &Launch) -> Result<Self> {
        unsafe {
            let root = service.GetFolder(&BSTR::from("\\"))?;
            let name = task_name(service, launch)?;
            let task = match root.GetTask(&name) {
                Ok(task) => {
                    ensure!(
                        matches_launch(&task.Definition()?, launch)?,
                        "管理员计划任务与当前程序不匹配"
                    );
                    Some(task)
                }
                Err(error) if error.code() == ERROR_FILE_NOT_FOUND.to_hresult() => None,
                Err(error) => return Err(error.into()),
            };
            Ok(Self { root, name, task })
        }
    }

    fn remove_obsolete(&self, service: &ITaskService, launch: &Launch) -> Result<()> {
        let tasks = unsafe { self.root.GetTasks(0)? };
        let prefix = &self.name[..PREFIX.len()]; // ASCII prefix in the generated UTF-16 name.
        for index in (1..=unsafe { tasks.Count()? }).rev() {
            let result = (|| -> Result<()> {
                let name = unsafe { tasks.get_Item(&VARIANT::from(index))?.Name()? };
                if name.len() != self.name.len() || !name.starts_with(prefix) || name == self.name {
                    return Ok(());
                }
                // Re-open by name rather than trusting the enumerated snapshot.
                let task = unsafe { self.root.GetTask(&name)?.Definition()? };
                if obsolete(service, launch, &name, &task)? {
                    unsafe { self.root.DeleteTask(&name, 0)? };
                }
                Ok(())
            })();
            if let Err(error) = result {
                tracing::warn!(%error, "Cannot reconcile a previous administrator launch task");
            }
        }
        Ok(())
    }
}

pub(super) fn run(launch: &Launch) -> Result<()> {
    with_scheduler(|service| {
        let task = Registration::lookup(service, launch)?
            .task
            .context("尚未授权管理员计划任务")?;
        unsafe { task.Run(&VARIANT::default())? };
        Ok(())
    })
}

pub(super) fn sync(launch: &Launch, enabled: bool) -> Result<()> {
    with_scheduler(|service| {
        let entry = Registration::lookup(service, launch)?;
        if enabled && entry.task.is_none() {
            let task = definition(service, launch)?;
            let empty = VARIANT::default();
            unsafe {
                entry.root.RegisterTaskDefinition(
                    &entry.name,
                    &task,
                    TASK_CREATE.0,
                    &empty,
                    &empty,
                    TASK_LOGON_INTERACTIVE_TOKEN,
                    &empty,
                )?;
            }
        } else if !enabled && entry.task.is_some() {
            unsafe { entry.root.DeleteTask(&entry.name, 0)? };
        }
        if let Err(error) = entry.remove_obsolete(service, launch) {
            tracing::warn!(%error, "Cannot enumerate administrator launch tasks");
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_requires_a_missing_target_and_an_exact_owned_task() -> Result<()> {
        let current_dir = tempfile::tempdir()?;
        let other_dir = tempfile::tempdir()?;
        let current = Launch::current(current_dir.path())?;
        let old_dir = Launch::current(other_dir.path())?;
        let other_exe = other_dir.path().join("ElegantClipboard.exe");
        let old_exe = Launch::new(
            other_exe.to_string_lossy().into_owned(),
            &current_dir.path().canonicalize()?,
        );
        with_scheduler(|service| {
            let old_name = task_name(service, &old_dir)?;
            let moved = definition(service, &old_dir)?;
            let upgraded = definition(service, &old_exe)?;
            let exe_name = task_name(service, &old_exe)?;
            let db = other_dir.path().join("clipboard.db");
            std::fs::write(&db, [])?;
            std::fs::write(&other_exe, [])?;
            assert!(!obsolete(service, &current, &old_name, &moved)?);
            assert!(!obsolete(service, &current, &exe_name, &upgraded)?);
            std::fs::remove_file(db)?;
            std::fs::remove_file(&other_exe)?;
            assert!(obsolete(service, &current, &old_name, &moved)?);
            assert!(obsolete(service, &current, &exe_name, &upgraded)?);
            assert!(!obsolete(service, &current, &exe_name, &moved)?);
            assert!(!obsolete(service, &old_exe, &old_name, &moved)?);
            assert!(!obsolete(service, &old_dir, &old_name, &moved)?);
            unsafe { moved.Actions()?.Create(TASK_ACTION_EXEC)? };
            assert!(!obsolete(service, &current, &old_name, &moved)?);
            Ok(())
        })
    }

    #[test]
    fn scheduler_rejects_redirected_or_extended_actions_without_registering_a_task() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let launch = Launch::current(dir.path())?;
        with_scheduler(|service| {
            assert!(Registration::lookup(service, &launch)?.task.is_none());
            let task = definition(service, &launch)?;
            assert!(matches_launch(&task, &launch)?);
            let actions = unsafe { task.Actions()? };
            let action: IExecAction = unsafe { actions.get_Item(1)?.cast()? };
            unsafe { action.SetPath(&BSTR::from(r"C:\elsewhere\ElegantClipboard.exe"))? };
            assert!(!matches_launch(&task, &launch)?);
            unsafe {
                action.SetPath(&BSTR::from(&launch.exe))?;
                action.SetArguments(&BSTR::from("--admin-launch --data-dir \"C:\\other\""))?;
            }
            assert!(!matches_launch(&task, &launch)?);
            unsafe {
                action.SetArguments(&BSTR::from(&launch.arguments))?;
                actions.Create(TASK_ACTION_EXEC)?;
            }
            assert!(!matches_launch(&task, &launch)?);
            Ok(())
        })
    }
}
