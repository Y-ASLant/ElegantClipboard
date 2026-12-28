use anyhow::{Result, bail};
use std::path::PathBuf;

/// Internal launch mode. Windows login and elevation use explicit arguments
/// because neither Explorer nor Task Scheduler can pass our process environment.
pub struct Options {
    pub data_dir: Option<PathBuf>,
    pub monitor: bool,
    pub smoke_test: bool,
    pub start_hidden: bool,
    /// One-shot: wait longer for the previous instance to release its lock.
    pub wait_for_instance: bool,
}

impl Options {
    pub fn from_process() -> Result<Self> {
        use clipboard_platform::launch_env;
        let options = Self {
            data_dir: launch_env::data_dir(),
            monitor: launch_env::monitor(),
            smoke_test: launch_env::smoke_test(),
            start_hidden: launch_env::start_hidden(),
            wait_for_instance: false,
        };
        #[cfg(windows)]
        let options = match launch_env::WindowsLaunch::parse(std::env::args_os().skip(1)) {
            Some((mode, path)) => {
                use launch_env::WindowsLaunch;
                let start_hidden = match mode {
                    WindowsLaunch::Autostart => true,
                    WindowsLaunch::Elevation => {
                        clipboard_platform::elevation::accept_relaunch(&path)?
                    }
                };
                Self {
                    data_dir: Some(path),
                    start_hidden,
                    wait_for_instance: mode == WindowsLaunch::Elevation,
                    ..options
                }
            }
            None => options,
        };
        if options.smoke_test && options.data_dir.is_none() {
            bail!("冒烟测试需要设置环境变量 ELEGANTCLIPBOARD_DATA_DIR");
        }
        if options.smoke_test && options.start_hidden {
            bail!("冒烟测试不能与后台启动同时使用");
        }
        Ok(options)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn clear_launch_env() {
        use clipboard_platform::launch_env::{DATA_DIR, NO_MONITOR, SMOKE_TEST, START_HIDDEN};
        for name in [DATA_DIR, NO_MONITOR, SMOKE_TEST, START_HIDDEN] {
            // SAFETY: tests hold ENV_LOCK; no other threads read these keys here.
            unsafe { std::env::remove_var(name) };
        }
    }

    #[test]
    fn env_smoke_requires_data_dir_and_disables_monitor() -> Result<()> {
        let _guard = ENV_LOCK.lock().unwrap();
        clear_launch_env();
        // SAFETY: exclusive ENV_LOCK.
        unsafe {
            std::env::set_var(clipboard_platform::launch_env::SMOKE_TEST, "1");
        }
        assert!(Options::from_process().is_err());
        // SAFETY: exclusive ENV_LOCK.
        unsafe {
            std::env::set_var(clipboard_platform::launch_env::DATA_DIR, r"C:\isolated");
        }
        let options = Options::from_process()?;
        assert!(options.smoke_test);
        assert!(!options.monitor);
        assert!(!options.start_hidden);
        assert_eq!(
            options.data_dir.as_deref(),
            Some(std::path::Path::new(r"C:\isolated"))
        );
        clear_launch_env();
        Ok(())
    }

    #[test]
    fn start_hidden_from_env() -> Result<()> {
        let _guard = ENV_LOCK.lock().unwrap();
        clear_launch_env();
        // SAFETY: exclusive ENV_LOCK.
        unsafe {
            std::env::set_var(clipboard_platform::launch_env::START_HIDDEN, "1");
        }
        let options = Options::from_process()?;
        assert!(options.start_hidden);
        assert!(options.monitor);
        clear_launch_env();
        Ok(())
    }
}
