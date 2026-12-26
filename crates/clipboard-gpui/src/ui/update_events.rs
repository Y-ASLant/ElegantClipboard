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
    Available {
        release: Arc<ReleaseInfo>,
        download_error: Option<String>,
    },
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
    pub(super) history: Arc<[clipboard_platform::update::ReleaseNote]>,
    pub(super) window: Option<AnyWindowHandle>,
    pub(super) opening: bool,
    pub(super) return_focus: Option<WeakFocusHandle>,
}

impl UpdateController {
    pub(super) fn new() -> Self {
        Self {
            state: UpdateCheck::Idle,
            history: Arc::default(),
            window: None,
            opening: false,
            return_focus: None,
        }
    }

    pub(super) fn fail(&mut self, message: String) {
        self.state = match &self.state {
            UpdateCheck::Downloading { task, .. } => UpdateCheck::Available {
                release: Arc::clone(&task.release),
                download_error: Some(message),
            },
            _ => UpdateCheck::Failed(message),
        };
    }

    fn download_task(&self) -> Option<Arc<DownloadTask>> {
        let UpdateCheck::Available { release, .. } = &self.state else {
            return None;
        };
        release.setup_url.as_ref()?;
        Some(Arc::new(DownloadTask::new(Arc::clone(release))))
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
        let Some(task) = self.update_controller.download_task() else {
            return;
        };
        let total = task.release.download_size;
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
            self.update_controller.state = UpdateCheck::Available {
                release: Arc::clone(&task.release),
                download_error: None,
            };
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
            Ok(status) => {
                self.update_controller.history = status.history;
                let Some(release) = status.available else {
                    self.update_controller.state = UpdateCheck::UpToDate;
                    return true;
                };
                if self.update_controller.window.is_none() && !self.update_controller.opening {
                    Notice::Updates.show_desktop_notice(
                        tr(self.language, "发现新版本", "An update is available"),
                        cx,
                    );
                }
                self.update_controller.state = UpdateCheck::Available {
                    release: Arc::new(release),
                    download_error: None,
                };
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
        self.update_controller.fail(message);
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, DownloadEvent, DownloadTask, ReleaseInfo, UpdateCheck, UpdateController};

    fn release() -> Arc<ReleaseInfo> {
        Arc::new(ReleaseInfo {
            version: "2.0.1".into(),
            setup_url: Some("https://example.org/app-setup.exe".into()),
            sha256_url: Some("https://example.org/app-setup.exe.sha256".into()),
            download_size: 100,
        })
    }

    #[test]
    fn failed_download_retries_the_same_release_without_a_second_lookup() {
        let task = Arc::new(DownloadTask::new(release()));
        let mut controller = UpdateController {
            state: UpdateCheck::Downloading {
                task: Arc::clone(&task),
                downloaded: 42,
                total: 100,
            },
            ..UpdateController::new()
        };
        let error = controller
            .apply_download(&task, DownloadEvent::Finished(Err("interrupted".into())))
            .unwrap_err();
        controller.fail(error);
        let retry = controller.download_task().unwrap();
        assert!(Arc::ptr_eq(&task.release, &retry.release));
        assert!(!Arc::ptr_eq(&task, &retry));
        assert!(matches!(
            controller.state,
            UpdateCheck::Available {
                download_error: Some(_),
                ..
            }
        ));
        assert_eq!(
            controller.apply_download(
                &task,
                DownloadEvent::Progress {
                    downloaded: 99,
                    total: 100
                }
            ),
            Ok(false)
        );
    }

    #[test]
    fn retry_ignores_queued_progress_and_failure_from_cancelled_attempt() {
        let release = release();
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
