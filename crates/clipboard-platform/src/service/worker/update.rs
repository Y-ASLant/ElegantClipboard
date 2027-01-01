use super::{Event, Worker};
use crate::update::{DownloadEvent, DownloadTask, VerifiedSetup};
use anyhow::Result;
use clipboard_core::preferences::Preferences;
use std::{sync::Arc, thread};

impl Worker {
    /// 查询签名清单是否有同通道新版本。
    pub(super) fn handle_check_update(&mut self) -> Result<()> {
        let events = self.events.clone();
        if let Err(error) = thread::Builder::new()
            .name("update-check".into())
            .spawn(move || {
                let result = crate::update::fetch_latest(env!("CARGO_PKG_VERSION"))
                    .map_err(|error| error.to_string());
                let _ = events.send_blocking(Event::UpdateChecked(result));
            })
        {
            return self.send_event(Event::UpdateChecked(Err(error.to_string())));
        }
        Ok(())
    }

    pub(super) fn handle_download_update(&mut self, task: Arc<DownloadTask>) -> Result<()> {
        let events = self.events.clone();
        let directory = self.data_dir.join("update");
        let running = Arc::clone(&task);
        if let Err(error) = thread::Builder::new()
            .name("update-download".into())
            .spawn(move || {
                let result = crate::update::download_setup(&running, &directory, |downloaded| {
                    let _ = events.try_send(Event::UpdateDownload(
                        Arc::clone(&running),
                        DownloadEvent::Progress { downloaded },
                    ));
                })
                .map_err(|error| error.to_string());
                let _ = events.send_blocking(Event::UpdateDownload(
                    running,
                    DownloadEvent::Finished(result),
                ));
            })
        {
            return self.send_event(Event::UpdateDownload(
                task,
                DownloadEvent::Finished(Err(error.to_string())),
            ));
        }
        Ok(())
    }

    pub(super) fn handle_set_auto_check_update(&mut self, enabled: bool) -> Result<()> {
        self.save_setting(
            enabled,
            Preferences::set_auto_check_update,
            Event::AutoCheckUpdateSaved,
        )
    }

    /// 复验需要重新读取整个安装包，不能阻塞剪贴板服务。
    pub(super) fn handle_install_update(&mut self, setup: VerifiedSetup) -> Result<()> {
        let events = self.events.clone();
        if let Err(error) = thread::Builder::new()
            .name("update-install".into())
            .spawn(move || {
                let result =
                    crate::update::run_installer(&setup).map_err(|error| error.to_string());
                let _ = events.send_blocking(Event::UpdateInstallStarted(result));
            })
        {
            return self.send_event(Event::UpdateInstallStarted(Err(error.to_string())));
        }
        Ok(())
    }
}
