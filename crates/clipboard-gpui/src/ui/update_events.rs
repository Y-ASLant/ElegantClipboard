use super::*;
use clipboard_platform::update::{DownloadEvent, DownloadTask};
use std::sync::Arc;

/// Closing the update window never cancels a download or discards a staged installer.
#[derive(Debug)]
pub(super) enum UpdateCheck {
    Idle,
    Checking {
        automatic: bool,
    },
    UpToDate,
    Available(Arc<ReleaseInfo>),
    Downloading {
        task: Arc<DownloadTask>,
        downloaded: u64,
        total: u64,
    },
    Ready {
        path: PathBuf,
        release: Arc<ReleaseInfo>,
    },
    Installing,
    Failed(String),
}

pub(super) struct UpdateController {
    pub(super) state: UpdateCheck,
    pub(super) window: Option<AnyWindowHandle>,
    pub(super) opening: bool,
}

impl UpdateController {
    pub(super) fn new() -> Self {
        Self {
            state: UpdateCheck::Idle,
            window: None,
            opening: false,
        }
    }

    fn apply_download(
        &mut self,
        source: &Arc<DownloadTask>,
        event: DownloadEvent,
    ) -> Result<bool, String> {
        let UpdateCheck::Downloading {
            task,
            downloaded,
            total,
        } = &mut self.state
        else {
            return Ok(false);
        };
        // 同一版本可以立即重试；版本号不能区分已经排队的旧事件。
        if !Arc::ptr_eq(task, source) {
            return Ok(false);
        }
        match event {
            DownloadEvent::Progress {
                downloaded: current,
                total: size,
            } => {
                *downloaded = current;
                if size > 0 {
                    *total = size;
                }
            }
            DownloadEvent::Finished(result) => {
                self.state = UpdateCheck::Ready {
                    path: result?.persist().map_err(|error| error.to_string())?,
                    release: Arc::clone(&task.release),
                };
            }
        }
        Ok(true)
    }
}

impl ClipboardView {
    pub(super) fn schedule_startup_update_check(&mut self, cx: &mut Context<Self>) {
        if !self.auto_check_update.value {
            return;
        }
        cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(30))
                .await;
            let _ = view.update(cx, |this, cx| {
                if this.auto_check_update.value
                    && matches!(this.update_controller.state, UpdateCheck::Idle)
                {
                    this.request_update_check(true, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn start_update_check(&mut self, cx: &mut Context<Self>) {
        self.request_update_check(false, cx);
    }

    fn request_update_check(&mut self, automatic: bool, cx: &mut Context<Self>) {
        match &mut self.update_controller.state {
            UpdateCheck::Checking {
                automatic: background,
            } => {
                // A user opening the window should see the result of the in-flight check.
                *background &= automatic;
                return;
            }
            UpdateCheck::Idle | UpdateCheck::UpToDate | UpdateCheck::Failed(_) => {}
            _ => return,
        }
        if self.send(Command::CheckUpdate, cx) {
            self.update_controller.state = UpdateCheck::Checking { automatic };
            cx.notify();
        } else {
            self.update_controller.state = UpdateCheck::Failed(
                tr(
                    self.language,
                    "无法启动检查，请稍后重试",
                    "Could not start the check. Try again later.",
                )
                .into(),
            );
        }
    }

    pub(super) fn start_update_download(&mut self, cx: &mut Context<Self>) {
        let UpdateCheck::Available(release) = &self.update_controller.state else {
            return;
        };
        if release.setup_url.is_none() {
            return;
        }
        let total = release.download_size;
        let task = Arc::new(DownloadTask::new(Arc::clone(release)));
        if self.send(Command::DownloadUpdate(Arc::clone(&task)), cx) {
            self.update_controller.state = UpdateCheck::Downloading {
                task,
                downloaded: 0,
                total,
            };
            cx.notify();
        }
    }

    pub(super) fn cancel_update_download(&mut self, cx: &mut Context<Self>) {
        if let UpdateCheck::Downloading { task, .. } = &self.update_controller.state {
            task.cancel();
            self.update_controller.state = UpdateCheck::Available(Arc::clone(&task.release));
            cx.notify();
        }
    }

    pub(super) fn start_update_install(&mut self, cx: &mut Context<Self>) {
        let owner = cx.weak_entity();
        let main = self.main_window;
        cx.defer(move |cx| {
            let _ = main.update(cx, |_, window, cx| {
                let _ = owner.update(cx, |view, cx| view.install_update(window, cx));
            });
        });
    }

    fn install_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let UpdateCheck::Ready { path, .. } = &self.update_controller.state else {
            return;
        };
        if !self.prepare_app_exit(cx) {
            return;
        }
        let path = path.clone();
        // 不在这里退出：worker 启动安装器成功后经 apply_update_install_started 退出，
        // 失败时 app 还活着能展示错误。
        if self.send(Command::InstallUpdate(path), cx) {
            self.update_controller.state = UpdateCheck::Installing;
            self.close_editor(window, cx);
            cx.notify();
        }
    }

    pub(super) fn apply_update_checked(
        &mut self,
        result: Result<UpdateStatus, String>,
        cx: &App,
    ) -> bool {
        let automatic = matches!(
            self.update_controller.state,
            UpdateCheck::Checking { automatic: true }
        );
        match result {
            Ok(UpdateStatus::Current) => self.update_controller.state = UpdateCheck::UpToDate,
            Ok(UpdateStatus::Available(release)) => {
                if self.update_controller.window.is_none() && !self.update_controller.opening {
                    Notice::Updates.show_desktop_notice(
                        tr(self.language, "发现新版本", "An update is available"),
                        cx,
                    );
                }
                self.update_controller.state = UpdateCheck::Available(Arc::new(release))
            }
            Err(error) if automatic => {
                tracing::warn!(%error, "Automatic update check failed");
                self.update_controller.state = UpdateCheck::Idle;
            }
            Err(error) => self.fail_update(error),
        }
        true
    }

    pub(super) fn apply_update_download(
        &mut self,
        task: &Arc<DownloadTask>,
        event: DownloadEvent,
        cx: &App,
    ) -> bool {
        match self.update_controller.apply_download(task, event) {
            Ok(false) => return false,
            Ok(true)
                if matches!(self.update_controller.state, UpdateCheck::Ready { .. })
                    && self.update_controller.window.is_none() =>
            {
                Notice::Updates.show_desktop_notice(
                    tr(
                        self.language,
                        "更新已下载，可以安装",
                        "Update ready to install",
                    ),
                    cx,
                );
            }
            Ok(true) => {}
            Err(error) => self.fail_update(error),
        }
        true
    }

    pub(super) fn apply_update_install_started(
        &mut self,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) -> bool {
        match result {
            // 安装器已接管，退出当前实例让它替换文件。
            Ok(()) => {
                self.exiting.set(true);
                cx.quit();
            }
            Err(error) => self.fail_update(error),
        }
        true
    }

    fn fail_update(&mut self, error: String) {
        let title = match self.update_controller.state {
            UpdateCheck::Downloading { .. } => tr(self.language, "更新下载失败", "Download failed"),
            UpdateCheck::Installing => tr(self.language, "安装启动失败", "Installation failed"),
            _ => tr(self.language, "检查更新失败", "Update check failed"),
        };
        let message = format!("{title}：{error}");
        if self.update_controller.window.is_none() && !self.update_controller.opening {
            self.set_feedback_message(message.clone());
            self.is_error = true;
        }
        self.update_controller.state = UpdateCheck::Failed(message);
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, DownloadEvent, DownloadTask, ReleaseInfo, UpdateCheck, UpdateController};

    #[test]
    fn retry_ignores_queued_progress_and_failure_from_cancelled_attempt() {
        let release = Arc::new(ReleaseInfo {
            version: "2.0.1".into(),
            setup_url: Some("https://example.org/app-setup.exe".into()),
            sha256_url: None,
            notes_url: String::new(),
            notes: String::new(),
            published_at: String::new(),
            download_size: 100,
        });
        let old = Arc::new(DownloadTask::new(Arc::clone(&release)));
        old.cancel();
        let retry = Arc::new(DownloadTask::new(release));
        let mut controller = UpdateController {
            state: UpdateCheck::Downloading {
                task: Arc::clone(&retry),
                downloaded: 0,
                total: 100,
            },
            ..UpdateController::new()
        };
        let progress = |downloaded| DownloadEvent::Progress {
            downloaded,
            total: 100,
        };
        assert_eq!(controller.apply_download(&retry, progress(12)), Ok(true));
        assert_eq!(controller.apply_download(&old, progress(99)), Ok(false));
        assert_eq!(
            controller.apply_download(&old, DownloadEvent::Finished(Err("cancelled".into()))),
            Ok(false)
        );
        assert!(matches!(
            controller.state,
            UpdateCheck::Downloading { downloaded: 12, .. }
        ));
    }
}
