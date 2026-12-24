use super::{Event, Worker};
use crate::webdav::{
    DEVICE_KEY, LAST_SYNC_KEY, WebDavAction, WebDavConfig, WebDavJob, WebDavReport, WebDavTransfer,
};
use anyhow::{Context, Result, anyhow, ensure};
use clipboard_core::{History, database::SettingsRepository};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub(in crate::service) struct WebDavWorker {
    config: Arc<WebDavConfig>,
    settings: SettingsRepository,
    credentials_available: bool,
    job: Option<RunningJob>,
    next_upload: Option<Instant>,
    stop: Arc<AtomicBool>,
}

struct RunningJob {
    action: WebDavAction,
    automatic: bool,
    handle: JoinHandle<Result<(WebDavTransfer, PathBuf)>>,
}

impl Drop for WebDavWorker {
    fn drop(&mut self) {
        if let Some(job) = self.job.take() {
            // Keep the instance lock until the transfer has stopped using the data directory.
            self.stop.store(true, Ordering::Release);
            let _ = job.handle.join();
        }
    }
}

fn history_changed(report: &WebDavReport) -> bool {
    matches!(
        report,
        WebDavReport::Downloaded { report: Some(import) }
            if import.items > 0 || import.empty_groups_added > 0
    )
}

fn next_upload(config: &WebDavConfig, now: Instant) -> Option<Instant> {
    (config.enabled
        && config.auto_sync
        && crate::webdav::validate_passphrase(
            &config.encryption_passphrase,
            &config.connection.password,
        )
        .is_ok())
    .then(|| now + Duration::from_secs(config.interval_secs))
}

impl WebDavWorker {
    pub(in crate::service) fn new(
        config: WebDavConfig,
        settings: SettingsRepository,
        stop: Arc<AtomicBool>,
        credentials_available: bool,
    ) -> Self {
        Self {
            next_upload: next_upload(&config, Instant::now()),
            config: Arc::new(config),
            settings,
            credentials_available,
            job: None,
            stop,
        }
    }

    pub(super) fn busy(&self) -> bool {
        self.job.is_some()
    }

    pub(super) fn reset(&mut self) {
        self.config = Arc::default();
        self.credentials_available = true;
        self.next_upload = None;
    }

    fn require_credentials(&self) -> Result<()> {
        ensure!(self.credentials_available, crate::credentials::BLOCKED);
        Ok(())
    }

    fn device_id(&self) -> Result<String> {
        if let Some(id) = self.settings.get(DEVICE_KEY)?.filter(|id| !id.is_empty()) {
            return Ok(id);
        }
        let id = uuid::Uuid::new_v4().to_string();
        self.settings.set(DEVICE_KEY, &id)?;
        Ok(id)
    }

    fn start(&mut self, action: WebDavAction, automatic: bool, data_dir: &Path) -> Event {
        match self.spawn(action, automatic, data_dir) {
            Ok(job) => {
                self.job = Some(job);
                Event::WebDavStarted { action, automatic }
            }
            Err(error) => Event::WebDavRejected {
                action,
                automatic,
                message: format!("{error:#}"),
            },
        }
    }

    fn spawn(&self, action: WebDavAction, automatic: bool, data_dir: &Path) -> Result<RunningJob> {
        ensure!(!self.busy(), "WebDAV 正在同步");
        self.require_credentials()?;
        ensure!(
            !action.is_sync() || self.config.enabled,
            "WebDAV 同步未开启"
        );
        self.config.check_credentials(&self.settings)?;
        let root = std::path::absolute(data_dir)?;
        let stage = || {
            tempfile::Builder::new()
                .prefix(".webdav-download-")
                .tempdir_in(&root)
        };
        let job = match action {
            WebDavAction::Test => WebDavJob::Test,
            WebDavAction::Upload => WebDavJob::Upload {
                device: self.device_id()?,
            },
            WebDavAction::Download => WebDavJob::Download(stage()?),
            WebDavAction::ImportLegacy => WebDavJob::ImportLegacy(stage()?),
            WebDavAction::CleanLegacy => WebDavJob::CleanLegacy,
        };
        let config = Arc::clone(&self.config);
        let stop = Arc::clone(&self.stop);
        let handle = thread::Builder::new()
            .name("webdav-sync".into())
            .spawn(move || {
                let transfer = job.run(&config, &root, &stop)?;
                Ok((transfer, root))
            })?;
        Ok(RunningJob {
            action,
            automatic,
            handle,
        })
    }
}

impl RunningJob {
    fn finish(self, history: &History, stop: &AtomicBool) -> Result<WebDavReport> {
        let (transfer, root) = self
            .handle
            .join()
            .map_err(|_| anyhow!("WebDAV 同步任务异常终止"))??;
        transfer.finish(history, &root, stop)
    }
}

impl Worker {
    pub(super) fn configure_webdav(&mut self, config: Box<WebDavConfig>) -> Result<()> {
        let result = (|| {
            ensure!(!self.webdav.busy(), "WebDAV 正在同步，请完成后再修改设置");
            self.webdav.require_credentials()?;
            config.save(&self.webdav.settings)?;
            self.webdav.next_upload = next_upload(&config, Instant::now());
            self.webdav.config = Arc::new((*config).clone());
            Ok(config)
        })();
        self.send_event(Event::WebDavConfigured(
            result.map_err(|error: anyhow::Error| format!("{error:#}")),
        ))
    }

    pub(super) fn start_webdav(&mut self, action: WebDavAction, automatic: bool) -> Result<()> {
        let event = self.webdav.start(action, automatic, &self.data_dir);
        self.send_event(event)
    }

    pub(in crate::service) fn tick_webdav(&mut self) -> Result<()> {
        if let Some(job) = self.webdav.job.take_if(|job| job.handle.is_finished()) {
            self.finish_webdav(job)?;
        }
        let now = Instant::now();
        if !self.webdav.busy()
            && self
                .webdav
                .next_upload
                .is_some_and(|deadline| now >= deadline)
        {
            self.webdav.next_upload = next_upload(&self.webdav.config, now);
            self.start_webdav(WebDavAction::Upload, true)?;
        }
        Ok(())
    }

    fn finish_webdav(&mut self, job: RunningJob) -> Result<()> {
        let action = job.action;
        let automatic = job.automatic;
        let mut result = job.finish(&self.history, &self.webdav.stop);
        if result.as_ref().is_ok_and(history_changed)
            && let Err(error) = self.send_groups().and_then(|_| self.snapshot())
        {
            self.send_event(Event::BackgroundError(format!(
                "WebDAV 下载已合并，但刷新历史失败：{error:#}"
            )))?;
        }
        if matches!(result, Ok(WebDavReport::LegacyCleaned { .. }))
            && let Err(error) =
                Arc::make_mut(&mut self.webdav.config).clear_legacy_warning(&self.webdav.settings)
        {
            result = Err(error.context("旧版文件已清理，但未保存清理状态"));
        }
        let mut last_sync = None;
        if action.is_sync() {
            self.webdav.next_upload = next_upload(&self.webdav.config, Instant::now());
            if result.is_ok() {
                let time = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
                match self
                    .webdav
                    .settings
                    .set(LAST_SYNC_KEY, &time)
                    .context("同步已完成，但保存同步时间失败")
                {
                    Ok(()) => last_sync = Some(time),
                    Err(error) => result = Err(error),
                }
            }
        }
        self.send_event(Event::WebDavFinished {
            action,
            automatic,
            last_sync,
            result: result.map_err(|error| format!("{error:#}")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clipboard_core::{
        database::Database,
        webdav::{SyncArchive, SyncSelection},
    };

    #[test]
    fn downloads_refresh_for_empty_groups_and_for_items() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let local = History::open(dir.path().join("local.db"))?;
        let merge = |archive| -> Result<WebDavReport> {
            Ok(WebDavReport::Downloaded {
                report: Some(local.merge_webdav(archive)?),
            })
        };
        let groups = || SyncArchive {
            empty_groups: vec!["Remote".into()],
            ..SyncArchive::default()
        };
        assert!(history_changed(&merge(groups())?));
        assert!(!history_changed(&merge(groups())?));

        let source = dir.path().join("source.db");
        History::open(source.clone())?.capture("remote item")?;
        let archive = SyncArchive::snapshot(&source, &SyncSelection::default())?;
        assert!(history_changed(&merge(archive)?));
        Ok(())
    }

    #[test]
    fn rejected_requests_do_not_release_an_uncollected_transfer() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = Database::new(dir.path().join("clipboard.db"))?;
        let mut worker = WebDavWorker::new(
            WebDavConfig::default(),
            SettingsRepository::new(&db),
            Arc::default(),
            true,
        );
        // An empty server URL fails locally, even if the transfer runs before start returns.
        assert!(matches!(
            worker.start(WebDavAction::Test, false, dir.path()),
            Event::WebDavStarted { .. }
        ));
        for action in [WebDavAction::Download, WebDavAction::Test] {
            assert!(matches!(
                worker.start(action, false, dir.path()),
                Event::WebDavRejected { message, .. } if message == "WebDAV 正在同步"
            ));
        }
        let job = worker.job.take().unwrap();
        assert!(job.finish(&History::new(&db), &worker.stop).is_err());
        assert!(matches!(
            worker.start(WebDavAction::Test, false, dir.path()),
            Event::WebDavStarted { .. }
        ));
        Ok(())
    }

    #[test]
    fn shutdown_cancels_and_joins_an_active_transfer() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = Database::new(dir.path().join("clipboard.db"))?;
        let stop = Arc::new(AtomicBool::new(false));
        let mut worker = WebDavWorker::new(
            WebDavConfig::default(),
            SettingsRepository::new(&db),
            stop.clone(),
            true,
        );
        let transfer_stop = stop.clone();
        let stage = tempfile::tempdir_in(dir.path())?;
        let path = stage.path().to_owned();
        worker.job = Some(RunningJob {
            action: WebDavAction::Download,
            automatic: false,
            handle: thread::spawn(move || {
                let deadline = Instant::now() + Duration::from_secs(5);
                while !transfer_stop.load(Ordering::Acquire) && Instant::now() < deadline {
                    thread::park_timeout(Duration::from_millis(1));
                }
                drop(stage);
                Err(anyhow!("cancelled"))
            }),
        });
        drop(worker);
        assert!(stop.load(Ordering::Acquire));
        assert!(!path.exists());
        Ok(())
    }

    #[test]
    fn disabled_sync_never_schedules_an_upload() {
        let now = Instant::now();
        let mut config = WebDavConfig {
            auto_sync: true,
            ..WebDavConfig::default()
        };
        assert_eq!(next_upload(&config, now), None);
        config.enabled = true;
        assert_eq!(next_upload(&config, now), None);
        config.encryption_passphrase = "test-only vault passphrase".into();
        config.interval_secs = 180;
        assert_eq!(
            next_upload(&config, now),
            Some(now + Duration::from_secs(180))
        );
        config.auto_sync = false;
        assert_eq!(next_upload(&config, now), None);
    }
}
