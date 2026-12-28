//! Task Scheduler is only an elevation mechanism, never a login trigger.

use super::Launch;
use anyhow::{Context, Result, ensure};
use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, RPC_E_CHANGED_MODE, VARIANT_FALSE, VARIANT_TRUE},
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
        },
    },
    core::{BSTR, Interface},
};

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
            .SetDescription(&BSTR::from("ElegantClipboard Admin Elevation"))?;
        Ok(task)
    }
}

fn matches_launch(task: &ITaskDefinition, launch: &Launch) -> Result<bool> {
    unsafe {
        let mut count = 0;
        task.Triggers()?.Count(&raw mut count)?;
        if count != 0 {
            return Ok(false);
        }
        let actions = task.Actions()?;
        actions.Count(&raw mut count)?;
        if count != 1 {
            return Ok(false);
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
        Ok(level == TASK_RUNLEVEL_HIGHEST
            && logon == TASK_LOGON_INTERACTIVE_TOKEN
            && path == launch.exe
            && arguments == launch.arguments)
    }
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
            let identity = format!(
                "{}\\{}\0{}",
                service.ConnectedDomain()?.display(),
                service.ConnectedUser()?.display(),
                launch.scope
            );
            let hash = clipboard_core::backup::hash_token(identity.as_bytes());
            let name = BSTR::from(format!("ElegantClipboard_AdminElevation-{}", &hash[..24]));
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
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
