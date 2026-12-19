use super::super::UpdateStatus;
use super::{Event, Worker};
use crate::update::{DownloadEvent, DownloadTask};
use anyhow::Result;
use clipboard_core::preferences::Preferences;
use std::{path::PathBuf, sync::Arc, thread};

impl Worker {
    /// 查询 GitHub Releases 是否有同通道新版本。
    pub(super) fn handle_check_update(&mut self) -> Result<()> {
        let events = self.events.clone();
        if let Err(error) = thread::Builder::new()
            .name("update-check".into())
            .spawn(move || {
                let result = crate::update::fetch_latest(env!("CARGO_PKG_VERSION"))
                    .map(|found| found.map_or(UpdateStatus::Current, UpdateStatus::Available))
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
                let result =
                    crate::update::download_setup(&running, &directory, |downloaded, total| {
                        let _ = events.try_send(Event::UpdateDownload(
                            Arc::clone(&running),
                            DownloadEvent::Progress { downloaded, total },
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

    /// 启动已下载的 NSIS 安装器（仅 Windows 真正执行）。
    pub(super) fn handle_install_update(&mut self, path: PathBuf) -> Result<()> {
        let result = crate::update::run_installer(&path).map_err(|error| error.to_string());
        self.send_event(Event::UpdateInstallStarted(result))
    }
}
