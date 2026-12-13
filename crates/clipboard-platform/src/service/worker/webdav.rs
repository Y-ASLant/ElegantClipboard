use super::{Event, Worker};
use crate::webdav::{
    DEVICE_KEY, LAST_SYNC_KEY, WebDavAction, WebDavConfig, WebDavJob, WebDavReport, WebDavTransfer,
};
use anyhow::{Context, Result, anyhow, ensure};
use clipboard_core::database::SettingsRepository;
use std::{
    sync::{Arc, atomic::AtomicBool},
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
    handle: JoinHandle<Result<WebDavTransfer>>,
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
        let result = (|| {
            ensure!(!self.webdav.busy(), "WebDAV 正在同步");
            self.webdav.require_credentials()?;
            let config = &self.webdav.config;
            ensure!(!action.is_sync() || config.enabled, "WebDAV 同步未开启");
            config.check_credentials(&self.webdav.settings)?;
            let root = std::path::absolute(&self.data_dir)?;
            let stage = || {
                tempfile::Builder::new()
                    .prefix(".webdav-download-")
                    .tempdir_in(&root)
            };
            let job = match action {
                WebDavAction::Test => WebDavJob::Test,
                WebDavAction::Upload => WebDavJob::Upload {
                    device: self.webdav.device_id()?,
                },
                WebDavAction::Download => WebDavJob::Download(stage()?),
                WebDavAction::ImportLegacy => WebDavJob::ImportLegacy(stage()?),
                WebDavAction::CleanLegacy => WebDavJob::CleanLegacy,
            };
            let config = Arc::clone(config);
            let stop = self.webdav.stop.clone();
            let handle = thread::Builder::new()
                .name("webdav-sync".into())
                .spawn(move || job.run(&config, &root, &stop))?;
            self.webdav.job = Some(RunningJob {
                action,
                automatic,
                handle,
            });
            Ok(())
        })();
        match result {
            Ok(()) => self.send_event(Event::WebDavStarted { action, automatic }),
            Err(error) => self.send_event(Event::WebDavFinished {
                action,
                automatic,
                last_sync: None,
                result: Err(format!("{error:#}")),
            }),
        }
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
        let mut result = job
            .handle
            .join()
            .map_err(|_| anyhow!("WebDAV 同步任务异常终止"))
            .and_then(|result| result)
            .and_then(|transfer| {
                transfer.finish(
                    &self.history,
                    &std::path::absolute(&self.data_dir)?,
                    &self.webdav.stop,
                )
            });
        let mut last_sync = None;
        if let Ok(WebDavReport::Downloaded {
            report: Some(report),
        }) = &result
        {
            let refresh = if report.items > 0 {
                self.send_groups().and_then(|_| self.snapshot())
            } else if report.empty_groups_added > 0 {
                self.send_groups()
            } else {
                Ok(())
            };
            if let Err(error) = refresh {
                self.send_event(Event::BackgroundError(format!(
                    "WebDAV 下载已合并，但刷新历史失败：{error:#}"
                )))?;
            }
        }
        if matches!(result, Ok(WebDavReport::LegacyCleaned { .. }))
            && let Err(error) =
                Arc::make_mut(&mut self.webdav.config).clear_legacy_warning(&self.webdav.settings)
        {
            result = Err(error.context("旧版文件已清理，但未保存清理状态"));
        }
        if job.action.is_sync() {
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
            action: job.action,
            automatic: job.automatic,
            last_sync,
            result: result.map_err(|error| format!("{error:#}")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
