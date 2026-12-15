use super::{Event, Worker};
use crate::{
    credentials,
    service::{
        TranslationCommand, TranslationEvent, TranslationSource, capture::lock_capture_state,
        file_actions::plain_text_for_copy,
    },
    translation::{
        MAX_TRANSLATION_BYTES, TranslatedText, TranslationConfig, TranslationError, read_selection,
    },
};
use anyhow::{Context, Result, ensure};
use clipboard_core::{MAX_TEXT_BYTES, database::SettingsRepository};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};

pub(in crate::service) struct TranslationWorker {
    config: Arc<TranslationConfig>,
    pub(super) settings: SettingsRepository,
    credentials_available: bool,
    running: Option<Running>,
    stop: Arc<AtomicBool>,
}

struct Running {
    id: u64,
    task: JoinHandle<Result<Option<TranslatedText>, TranslationError>>,
}

enum Input {
    Text(String),
    Selection((isize, u32)),
    Test,
}

#[cfg(unix)]
pub(super) fn wait_for_copy_keys(
    shortcut: &str,
    focused: &impl Fn() -> bool,
) -> Result<(), TranslationError> {
    use crate::desktop;
    use std::time::{Duration, Instant};

    let deadline = Instant::now() + Duration::from_millis(800);
    while desktop::modifiers_pressed() || desktop::shortcut_trigger_held(shortcut) {
        if Instant::now() >= deadline {
            return Err(TranslationError::SelectionChanged);
        }
        thread::sleep(Duration::from_millis(10));
    }
    if !focused() {
        return Err(TranslationError::SelectionChanged);
    }
    Ok(())
}

impl TranslationWorker {
    pub(in crate::service) fn new(
        config: TranslationConfig,
        settings: SettingsRepository,
        stop: Arc<AtomicBool>,
        credentials_available: bool,
    ) -> Self {
        Self {
            config: Arc::new(config),
            settings,
            credentials_available,
            running: None,
            stop,
        }
    }

    pub(super) fn busy(&self) -> bool {
        self.running.is_some()
    }

    pub(super) fn reset(&mut self) {
        self.config = Arc::default();
        self.credentials_available = true;
    }
}

impl Worker {
    pub(super) fn handle_translation(&mut self, command: TranslationCommand) -> Result<()> {
        match command {
            TranslationCommand::Configure(config) => {
                let result = (|| {
                    ensure!(!self.translation.busy(), TranslationError::Busy);
                    ensure!(self.translation.credentials_available, credentials::BLOCKED);
                    config.save(&self.translation.settings)?;
                    self.translation.config = Arc::new((*config).clone());
                    Ok(config)
                })();
                self.send_event(Event::Translation(TranslationEvent::Configured(
                    result.map_err(|error: anyhow::Error| error.to_string()),
                )))
            }
            TranslationCommand::Run { id, source } => match self.start_translation(id, source) {
                Ok(()) => Ok(()),
                Err(error) => self.send_event(Event::Translation(TranslationEvent::Finished {
                    id,
                    result: Err(error),
                })),
            },
            TranslationCommand::Copy { text, translated } => {
                let result = self
                    .copy_translation(&text, translated)
                    .map_err(|error| error.to_string());
                self.send_event(Event::Translation(TranslationEvent::Copied(result)))
            }
        }
    }

    fn start_translation(
        &mut self,
        id: u64,
        source: TranslationSource,
    ) -> Result<(), TranslationError> {
        if self.translation.busy() {
            return Err(TranslationError::Busy);
        }
        let config = &self.translation.config;
        if !self.translation.credentials_available
            || (!config.enabled && !matches!(source, TranslationSource::Test))
        {
            return Err(TranslationError::Disabled);
        }
        if let Err(error) = config.check_credentials(&self.translation.settings) {
            let _ = self.send_event(Event::BackgroundError(format!("翻译已暂停：{error}")));
            return Err(TranslationError::MissingCredentials);
        }
        let history = matches!(source, TranslationSource::History(_));
        let input = match source {
            TranslationSource::History(id) => {
                let item = self
                    .history
                    .item(id)
                    .map_err(|_| TranslationError::HistoryUnavailable)?;
                if !item.kind().is_some_and(|kind| kind.is_text_like()) {
                    return Err(TranslationError::NoText);
                }
                let text = plain_text_for_copy(&item).map_err(|_| TranslationError::NoText)?;
                Input::Text(text.into_owned())
            }
            TranslationSource::Selection(target) => {
                if config.selection_shortcut.is_empty() {
                    return Err(TranslationError::Disabled);
                }
                Input::Selection(target)
            }
            TranslationSource::Text(text) => Input::Text(text),
            TranslationSource::Test => Input::Test,
        };
        let config = config.clone();
        let capture = self.state.clone();
        let stop = self.translation.stop.clone();
        let events = self.events.clone();
        let task = thread::Builder::new()
            .name("translation".into())
            .spawn(move || {
                if stop.load(Ordering::Acquire) {
                    return Err(TranslationError::Disabled);
                }
                // PRIMARY can outlive a highlight. AppKit cannot attest to a copy's writer.
                let mut preview = cfg!(target_os = "linux") && matches!(input, Input::Selection(_));
                let text = match input {
                    Input::Text(text) => text,
                    Input::Selection(target) => read_selection(target, |focused| {
                        preview |= cfg!(target_os = "macos");
                        super::selection_copy::read(
                            target,
                            &capture,
                            &config.selection_shortcut,
                            || !stop.load(Ordering::Acquire) && focused(),
                        )
                    })?,
                    Input::Test => return config.translate("Hello").map(Some),
                };
                if text.trim().is_empty() {
                    return Err(TranslationError::NoText);
                }
                if text.len() > MAX_TRANSLATION_BYTES {
                    return Err(TranslationError::TooLong {
                        limit: MAX_TRANSLATION_BYTES,
                        bytes: true,
                    });
                }
                if stop.load(Ordering::Acquire) {
                    return Err(TranslationError::Disabled);
                }
                let publish = |text| {
                    events
                        .send_blocking(Event::Translation(TranslationEvent::SourceReady {
                            id,
                            text,
                        }))
                        .map_err(|_| TranslationError::Disabled)
                };
                if preview {
                    publish(text)?;
                    return Ok(None);
                }
                if !history {
                    publish(text.clone())?;
                    if stop.load(Ordering::Acquire) {
                        return Err(TranslationError::Disabled);
                    }
                }
                config.translate(&text).map(Some)
            })
            .map_err(|_| TranslationError::Network)?;
        self.translation.running = Some(Running { id, task });
        Ok(())
    }

    pub(in crate::service) fn tick_translation(&mut self) -> Result<()> {
        if let Some(Running { id, task }) = self
            .translation
            .running
            .take_if(|job| job.task.is_finished())
        {
            let result = task
                .join()
                .unwrap_or(Err(TranslationError::InvalidResponse));
            self.send_event(Event::Translation(TranslationEvent::Finished {
                id,
                result,
            }))?;
        }
        Ok(())
    }

    fn copy_translation(&mut self, text: &str, translated: bool) -> Result<()> {
        ensure!(
            !text.is_empty() && text.len() <= MAX_TEXT_BYTES,
            "没有可复制的文本，或文本过长"
        );
        {
            let mut state = lock_capture_state(&self.state)?;
            #[cfg(windows)]
            {
                use clipboard_rs::Clipboard as _;
                use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
                self.clipboard
                    .set_text(text.to_owned())
                    .map_err(|_| anyhow::anyhow!("无法写入剪贴板"))?;
                state.ignored_sequence = super::clipboard_write::verified_copy_sequence(
                    || unsafe { GetClipboardSequenceNumber() },
                    || {
                        self.clipboard
                            .get_text()
                            .is_ok_and(|current| current == text)
                    },
                )?;
            }
            #[cfg(unix)]
            super::clipboard::write_verified(
                &self.clipboard,
                vec![clipboard_rs::ClipboardContent::Text(text.to_owned())],
                &mut state.ignored_sequence,
            )?;
        }
        if translated && self.translation.config.record_translation {
            self.history
                .capture(text)
                .context("已复制译文，但无法记录到历史")?;
            self.snapshot()?;
        }
        Ok(())
    }
}
