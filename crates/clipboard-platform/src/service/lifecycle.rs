use super::protocol::LegacyMigrationStatus;
use super::{
    Command, Event,
    capture::{CaptureState, WatchHandler},
    data_directory,
    queue::{CaptureFeedback, CommandQueue},
    worker::{TranslationWorker, WebDavWorker, Worker},
};
use crate::credentials;
use crate::instance::InstanceSignal;
use crate::sequence::current_sequence;
use crate::translation::TranslationConfig;
use crate::webdav::{LAST_SYNC_KEY, WebDavConfig};
use anyhow::Result;
use clipboard_core::{
    ContentCategory, History,
    database::{Database, SettingsRepository},
    preferences::{PreferenceSnapshot, Preferences},
};
use clipboard_rs::WatcherShutdown;
use std::{
    fs::File,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

pub struct Service {
    commands: Arc<CommandQueue>,
    drag_files: mpsc::Sender<crate::drag_content::DropFileLease>,
    #[cfg(target_os = "linux")]
    drag_history: History,
    stop: Arc<AtomicBool>,
    shutdown: Option<WatcherShutdown>,
    watcher: Option<JoinHandle<()>>,
    worker: Option<JoinHandle<()>>,
    pub(super) instance_signal: Option<InstanceSignal>,
    pub(super) events: async_channel::Sender<Event>,
    _instance_lock: File,
    pub data_dir: PathBuf,
    pub previous_version: Option<String>,
    pub initial_data_warning: Option<String>,
    pub initial_legacy_migration: Option<LegacyMigrationStatus>,
    pub initial_preferences: PreferenceSnapshot,
    pub initial_webdav: WebDavConfig,
    pub initial_webdav_last_sync: Option<String>,
    pub initial_translation: TranslationConfig,
}

impl Service {
    pub fn start(
        data_dir: Option<PathBuf>,
        monitor: bool,
    ) -> Result<(Self, async_channel::Receiver<Event>)> {
        let data_directory = data_directory::prepare(data_dir)?;
        let data_dir = data_directory.path;
        let instance_lock = data_directory.lock;
        // Startup precedes the UI event loop; the worker owns subsequent database writes.
        let db = Database::new(data_dir.join("clipboard.db"))?;
        let history = History::new(&db);
        let migration = history.legacy_migration_status(&data_dir)?;
        let (initial_legacy_migration, mut initial_data_warning) = if migration.pending {
            (
                Some(LegacyMigrationStatus {
                    pending: true,
                    staged_bytes: migration.staged_bytes,
                    staged_count: migration.staged_count,
                    residual_payloads: migration.residual_payloads,
                }),
                None,
            )
        } else {
            // 已确认完成但仍有残留目录时静默重试删除。
            let warning = history
                .remove_file_copies(&data_dir)
                .err()
                .map(|error| format!("清理旧文件副本未完成，将在下次启动重试：{error:#}"));
            (None, warning)
        };
        // The instance lock is held and no editor can have an unsaved draft yet.
        if let Err(error) = history.sweep_todo_assets_on_startup(&data_dir) {
            let warning = format!("清理待办附件未完成，将在下次启动重试：{error:#}");
            initial_data_warning = Some(match initial_data_warning {
                Some(previous) => format!("{previous}\n{warning}"),
                None => warning,
            });
        }
        let preferences = Preferences::new(&db);
        let mut initial_preferences = preferences.snapshot()?;
        if !initial_preferences.onboarding_completed
            && (history.count("", false)? > 0
                || history.groups()?.iter().any(|group| group.item_count > 0))
        {
            // Existing GPUI data predates the introduction of onboarding.
            preferences.set_onboarding_completed()?;
            initial_preferences.onboarding_completed = true;
        }
        let writer = crate::sequence::new_clipboard()?;
        let commands = Arc::new(CommandQueue::default());
        let incoming = commands.clone();
        let capture_feedback = Arc::new(CaptureFeedback::default());
        let (events, outgoing) = async_channel::bounded(64);
        let state = Arc::new(Mutex::new(CaptureState::new(
            initial_preferences.paused,
            initial_preferences.capture_formats.clone(),
        )));
        let stop = Arc::new(AtomicBool::new(false));
        let webdav_settings = SettingsRepository::new(&db);
        let (initial_webdav, webdav_available) = credentials::startup(
            "WebDAV",
            WebDavConfig::load(&webdav_settings),
            &mut initial_data_warning,
        );
        let initial_webdav_last_sync = webdav_settings.get(LAST_SYNC_KEY)?;
        let webdav = WebDavWorker::new(
            initial_webdav.clone(),
            webdav_settings,
            stop.clone(),
            webdav_available,
        );
        let translation_settings = SettingsRepository::new(&db);
        let (initial_translation, translation_available) = credentials::startup(
            "翻译",
            TranslationConfig::load(&translation_settings),
            &mut initial_data_warning,
        );
        let translation = TranslationWorker::new(
            initial_translation.clone(),
            translation_settings,
            stop.clone(),
            translation_available,
        );
        let monitor_types = initial_preferences.monitor_types;
        let notifications = initial_preferences.notifications;
        let app_filter = initial_preferences.app_filter.clone();
        let (drag_files, dropped_files) = mpsc::channel();
        let mut service = Self {
            commands: commands.clone(),
            drag_files,
            #[cfg(target_os = "linux")]
            drag_history: History::new(&db),
            stop: stop.clone(),
            shutdown: None,
            watcher: None,
            worker: None,
            instance_signal: None,
            events: events.clone(),
            _instance_lock: instance_lock,
            // Missing local upgrade metadata only hides the previous-version tag.
            previous_version: crate::update::record_version(&data_dir, env!("CARGO_PKG_VERSION"))
                .unwrap_or_default(),
            initial_data_warning,
            initial_legacy_migration,
            initial_preferences,
            initial_webdav,
            initial_webdav_last_sync,
            initial_translation,
            data_dir,
        };
        let worker_state = state.clone();
        let worker_events = events.clone();
        let worker_feedback = capture_feedback.clone();
        let images_dir = service.data_dir.join("images");
        let icons_dir = service.data_dir.join("icons");
        let staged_dir = service.data_dir.join("staged");
        let worker_data_dir = service.data_dir.clone();
        service.worker = Some(thread::Builder::new().name("history-worker".into()).spawn(
            move || {
                let mut worker = Worker {
                    history,
                    preferences,
                    clipboard: writer,
                    images_dir,
                    staged_dir,
                    icons_dir,
                    data_dir: worker_data_dir,
                    state: worker_state,
                    monitor_types,
                    notifications,
                    app_filter,
                    transient: super::worker::transient::TransientWindow::new(),
                    clipboard_stash: None,
                    search: String::new(),
                    favorite_only: false,
                    category: ContentCategory::All,
                    group_id: None,
                    source_app: None,
                    limit: clipboard_core::HISTORY_PAGE_ROWS as i64,
                    offset: 0,
                    generation: 0,
                    snapshot_pending: false,
                    events: worker_events,
                    capture_feedback: worker_feedback.clone(),
                    webdav,
                    translation,
                };
                if let Err(error) = worker.maintain_retention() {
                    worker_feedback.error(format!("执行保留策略失败：{error}"));
                }
                // 启动清扫：上次运行遗留的 blob pending 临时文件与图片临时文件。
                if let Err(error) = worker.sweep_temp_media() {
                    worker_feedback.error(format!("清理临时文件失败：{error}"));
                }
                let mut retention_checked = std::time::Instant::now();
                let mut todo_clock = super::todo_clock::TodoClock::new();
                // The worker wakes at least every 250 ms. Dropping it also removes
                // unexpired exports on early quit/restart, unlike a detached timer.
                let mut drag_leases = std::collections::VecDeque::new();
                if let Err(error) = worker.send_groups().and_then(|_| worker.snapshot()) {
                    let _ = worker.events.send_blocking(Event::Error(error.to_string()));
                }
                loop {
                    if !stop.load(Ordering::Acquire) {
                        drag_leases.extend(dropped_files.try_iter());
                        while drag_leases
                            .front()
                            .is_some_and(|(until, _)| *until <= std::time::Instant::now())
                        {
                            drag_leases.pop_front();
                        }
                        if let Err(error) = todo_clock.tick(&worker) {
                            worker_feedback.error(format!("检查待办提醒失败：{error}"));
                        }
                        if retention_checked.elapsed() >= Duration::from_secs(300) {
                            retention_checked = std::time::Instant::now();
                            if let Err(error) = worker.maintain_retention() {
                                worker_feedback.error(format!("执行保留策略失败：{error}"));
                            }
                        }
                        worker_feedback.flush(&worker.events);
                        if let Err(error) = worker.tick_webdav() {
                            worker_feedback.error(error.to_string());
                        }

                        if let Err(error) = worker.flush_capture_snapshot() {
                            worker_feedback.error(error.to_string());
                        }
                    }
                    // 已到期采集先于队列里的后续命令确认，避免 worker 繁忙时无限顺延。
                    if !worker.transient.is_empty() {
                        deliver_transient_due(&mut worker, &worker_feedback);
                    }
                    let timeout = worker
                        .transient
                        .next_deadline()
                        .map(|deadline| {
                            let now = std::time::Instant::now();
                            deadline
                                .saturating_duration_since(now)
                                .min(Duration::from_millis(250))
                        })
                        .unwrap_or(Duration::from_millis(250));
                    match incoming.recv_timeout(timeout) {
                        Ok((command, permit)) => {
                            let observed_capture =
                                matches!(command, Command::ObservedCapture { .. });
                            if stop.load(Ordering::Acquire)
                                && !matches!(
                                    command,
                                    Command::ObservedCapture { .. }
                                        | Command::SetMonitorTypes(_)
                                        | Command::SetCaptureFormats(_)
                                        | Command::SetAppFilter(_)
                                )
                            {
                                continue;
                            }
                            // 真实 watcher 的采集先进 300ms 瞬时确认窗口。
                            if let Command::ObservedCapture {
                                sequence,
                                content,
                                source,
                                extra,
                                formats,
                                deferred: true,
                                silent,
                            } = command
                            {
                                let now = std::time::Instant::now();
                                let observed_at = super::capture::lock_capture_state(&worker.state)
                                    .ok()
                                    .and_then(|state| state.sequence_observed_at(sequence))
                                    .unwrap_or(now);
                                for flushed in worker.transient.push(
                                    super::worker::transient::new_pending(
                                        sequence,
                                        content,
                                        extra,
                                        formats,
                                        source,
                                        silent,
                                        observed_at,
                                    )
                                    .hold_permit(permit),
                                ) {
                                    if let Err(error) = worker.handle_observed_capture(
                                        flushed.content,
                                        flushed.extra,
                                        flushed.formats,
                                        flushed.source,
                                        flushed.silent,
                                    ) {
                                        worker_feedback.error(error.to_string());
                                    }
                                }
                                continue;
                            }
                            if matches!(
                                &command,
                                Command::AddTodo { .. }
                                    | Command::UpdateTodo { .. }
                                    | Command::SetTodoStatus { .. }
                                    | Command::DeleteTodo(_)
                                    | Command::SetTodoPreference(_)
                            ) {
                                todo_clock.invalidate();
                            }
                            let failure_kind = command.failure_kind();
                            if let Err(error) = worker.handle(command) {
                                match failure_kind {
                                    None if observed_capture => {
                                        worker_feedback.error(error.to_string());
                                    }
                                    None => {
                                        let _ = worker.events.send_blocking(
                                            Event::BackgroundError(error.to_string()),
                                        );
                                    }
                                    Some(kind) => {
                                        let _ = worker.events.send_blocking(Event::CommandFailed {
                                            kind,
                                            message: error.to_string(),
                                        });
                                    }
                                }
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                    // 瞬时窗口到期确认：在 CaptureState 临界区内重读当前剪贴板。
                    if !worker.transient.is_empty() {
                        deliver_transient_due(&mut worker, &worker_feedback);
                    }
                }
                // 退出时丢弃未确认的瞬时条目（<300ms 窗口内，重启后无损失）。
                worker.transient.drain();
            },
        )?);
        if monitor {
            let clipboard = crate::sequence::new_clipboard()?;
            let (shutdown, watcher) = super::watcher::start(
                WatchHandler {
                    clipboard,
                    startup_sequence: None,
                    state,
                    commands,
                    events: events.clone(),
                    feedback: capture_feedback,
                },
                service.stop.clone(),
            )?;
            service.shutdown = shutdown;
            service.watcher = Some(watcher);
        }
        match InstanceSignal::start(&service.data_dir, events.clone()) {
            Ok(signal) => service.instance_signal = Some(signal),
            Err(error) => {
                let _ = events.try_send(Event::BackgroundError(format!(
                    "重复启动唤出不可用：{error}"
                )));
            }
        }
        Ok((service, outgoing))
    }

    pub fn retain_dropped_files(&self, payload: &crate::external_drag::PreparedExternalDrag) {
        if let Some(files) = payload.dropped_files() {
            files.retain(&self.drag_files);
        }
    }

    /// Wayland requires paths synchronously on the edge-crossing pointer event.
    #[cfg(target_os = "linux")]
    pub fn wayland_drag_files(
        &self,
        ids: &[i64],
        files_only: bool,
    ) -> Result<crate::drag_types::WaylandFiles> {
        use crate::drag_content::{DragContent, DragFile, DropFiles};
        let files = match DragContent::load(&self.drag_history, ids, files_only || ids.len() == 1)?
        {
            DragContent::Files(files) => files,
            DragContent::Text {
                kind: clipboard_core::database::ContentType::Text,
                text: Some(text),
                ..
            } => vec![DragFile::Text(text)],
            _ => anyhow::bail!("Wayland 仅支持文件拖放"),
        };
        Ok(crate::drag_types::WaylandFiles(
            DropFiles::materialize(&files)?,
            self.drag_files.clone(),
        ))
    }

    pub fn send(&self, command: Command) -> Result<()> {
        self.commands.try_send(command)
    }
}

/// 逐条确认到期的瞬时条目：在 CaptureState 临界区内重读当前剪贴板，
/// 与 watcher 的稳定读互斥（模式同 handle_copy 的写回锁）。
/// undecidable 标记内容无法判定（读取静默失败），此时按序列号/格式保守判定。
fn deliver_transient_due(worker: &mut Worker, feedback: &CaptureFeedback) {
    let mut deliver = Vec::new();
    {
        let Ok(state) = super::capture::lock_capture_state(&worker.state) else {
            return;
        };
        let ignored_sequence = state.ignored_sequence;
        let mut reread = || {
            let sequence = current_sequence(&worker.clipboard)?;
            let allowed = state.formats.clone();
            let (content, formats, undecidable) =
                super::read_formats::read_current_capture(&worker.clipboard, &allowed)?;
            anyhow::ensure!(
                current_sequence(&worker.clipboard)? == sequence,
                "确认瞬时内容时剪贴板已变化"
            );
            Ok((sequence, content, formats, undecidable))
        };
        let sequence_observed_at = |sequence| state.sequence_observed_at(sequence);
        for (entry, outcome) in worker.transient.poll_due(
            std::time::Instant::now(),
            ignored_sequence,
            &sequence_observed_at,
            &mut reread,
        ) {
            if matches!(outcome, super::worker::transient::PollOutcome::Deliver) {
                deliver.push(entry);
            }
        }
        drop(state);
    }
    for entry in deliver {
        if let Err(error) = worker.handle_observed_capture(
            entry.content,
            entry.extra,
            entry.formats,
            entry.source,
            entry.silent,
        ) {
            feedback.error(error.to_string());
        } else {
            worker.snapshot_pending = true;
        }
    }
    // 确认入库后与直通路径一致地推送列表快照。
    if worker.snapshot_pending
        && let Err(error) = worker.flush_capture_snapshot()
    {
        feedback.error(error.to_string());
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.commands.close();
        // Release blocked replies before draining accepted captures and joining producers.
        self.events.close();
        self.instance_signal = None;
        if let Some(shutdown) = self.shutdown.take() {
            shutdown.stop();
        }
        if let Some(watcher) = self.watcher.take() {
            let _ = watcher.join();
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
