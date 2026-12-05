use super::*;
use clipboard_platform::{
    TranslationCommand, TranslationEvent, TranslationSource,
    translation::{TranslatedText, TranslationConfig, TranslationError, selection_supported},
};

pub(super) struct TranslationUi {
    pub config: TranslationConfig,
    pub revision: u64,
    pub saving: bool,
    pub settings_error: Option<String>,
    pub test_error: Option<TranslationError>,
    pub window: Option<AnyWindowHandle>,
    pub document: Option<TranslationDocument>,
    request: Option<(u64, bool)>,
    next_id: u64,
    hotkey: Option<Hotkey>,
    pending_hotkey: Option<Option<Hotkey>>,
    hotkey_sender: async_channel::Sender<(isize, u32)>,
    _hotkey_events: Task<()>,
}

pub(super) struct TranslationDocument {
    pub id: u64,
    pub original: SharedString,
    pub status: TranslationStatus,
}

pub(super) enum TranslationStatus {
    Loading,
    Preview,
    Ready(TranslatedText),
    Failed(TranslationError),
}

impl TranslationUi {
    pub(super) fn new(
        config: TranslationConfig,
        window: &mut Window,
        cx: &mut Context<ClipboardView>,
    ) -> Self {
        let (hotkey_sender, events) = async_channel::bounded(1);
        let (hotkey, settings_error) = match register_shortcut(&config, &hotkey_sender) {
            Ok(hotkey) => (hotkey, None),
            Err(error) => (None, Some(error.to_string())),
        };
        let main = window.window_handle();
        let hotkey_events = cx.spawn_in(window, async move |view, cx| {
            while let Ok(target) = events.recv().await {
                if update_clipboard_window(&view, main, cx, |this, _, cx| {
                    if !this.translation.busy() {
                        this.start_translation(TranslationSource::Selection(target), cx);
                    }
                })
                .is_err()
                {
                    break;
                }
            }
        });
        Self {
            config,
            revision: 0,
            saving: false,
            settings_error,
            test_error: None,
            window: None,
            document: None,
            request: None,
            next_id: 0,
            hotkey,
            pending_hotkey: None,
            hotkey_sender,
            _hotkey_events: hotkey_events,
        }
    }

    pub(super) fn busy(&self) -> bool {
        self.saving || self.request.is_some()
    }
}

fn active_shortcut(config: &TranslationConfig) -> Option<&str> {
    (config.enabled && !config.selection_shortcut.is_empty() && selection_supported())
        .then(|| config.selection_shortcut.as_str())
}

fn register_shortcut(
    config: &TranslationConfig,
    sender: &async_channel::Sender<(isize, u32)>,
) -> anyhow::Result<Option<Hotkey>> {
    active_shortcut(config)
        .map(|shortcut| Hotkey::start(&HotkeyPreference::Shortcut(shortcut.into()), sender.clone()))
        .transpose()
}

impl ClipboardView {
    pub(super) fn configure_translation(
        &mut self,
        mut config: TranslationConfig,
        cx: &mut Context<Self>,
    ) {
        if self.translation.busy() {
            return;
        }
        let state = &mut self.translation;
        let result = (|| -> anyhow::Result<()> {
            if config.enabled
                && selection_supported()
                && !config.selection_shortcut.trim().is_empty()
            {
                config.selection_shortcut = clipboard_platform::hotkey::normalize_main_shortcut(
                    &config.selection_shortcut,
                )?;
            }
            let replacement = (active_shortcut(&config) != active_shortcut(&state.config)
                || (state.hotkey.is_none() && active_shortcut(&config).is_some()))
            .then(|| register_shortcut(&config, &state.hotkey_sender))
            .transpose()?;
            self.service
                .send(Command::Translation(TranslationCommand::Configure(
                    Box::new(config),
                )))?;
            state.pending_hotkey = replacement;
            Ok(())
        })();
        state.saving = result.is_ok();
        state.settings_error = result.err().map(|error| error.to_string());
        cx.notify();
    }

    pub(super) fn start_translation(&mut self, source: TranslationSource, cx: &mut Context<Self>) {
        if self.translation.busy() {
            return;
        }
        let test = matches!(source, TranslationSource::Test);
        if !test && !self.translation.config.enabled {
            return;
        }
        self.translation.next_id = self.translation.next_id.wrapping_add(1);
        let id = self.translation.next_id;
        match self
            .service
            .send(Command::Translation(TranslationCommand::Run { id, source }))
        {
            Ok(()) => {
                self.translation.request = Some((id, test));
                if test {
                    self.translation.test_error = None;
                }
            }
            Err(error) => Self::show_desktop_notice(error.to_string(), cx),
        }
        cx.notify();
    }

    pub(super) fn copy_translation(&self, text: String, translated: bool, cx: &App) {
        if let Err(error) = self
            .service
            .send(Command::Translation(TranslationCommand::Copy {
                text,
                translated,
            }))
        {
            Self::show_desktop_notice(error.to_string(), cx);
        }
    }

    pub(super) fn apply_translation_event(
        &mut self,
        event: TranslationEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match event {
            TranslationEvent::Configured(result) => {
                self.translation.saving = false;
                let replacement = self.translation.pending_hotkey.take();
                match result {
                    Ok(config) => {
                        if let Some(replacement) = replacement {
                            self.translation.hotkey = replacement;
                        }
                        self.translation.config = *config;
                        self.translation.revision = self.translation.revision.wrapping_add(1);
                        self.translation.settings_error = None;
                        self.translation.test_error = None;
                        Self::show_desktop_notice(
                            tr(
                                self.language,
                                "翻译设置已保存",
                                "Translation settings saved",
                            ),
                            cx,
                        );
                    }
                    Err(error) => self.translation.settings_error = Some(error),
                }
            }
            TranslationEvent::SourceReady { id, text } => {
                if self.translation.request != Some((id, false)) {
                    return false;
                }
                self.translation.document = Some(TranslationDocument {
                    id,
                    original: text.into(),
                    status: TranslationStatus::Loading,
                });
                self.show_translation_window(window, cx);
            }
            TranslationEvent::Finished { id, result } => {
                let Some((_, test)) = self
                    .translation
                    .request
                    .take_if(|(request, _)| *request == id)
                else {
                    return false;
                };
                if test {
                    self.translation.test_error = result.err();
                    if self.translation.test_error.is_none() {
                        Self::show_desktop_notice(
                            tr(self.language, "翻译测试成功", "Translation test succeeded"),
                            cx,
                        );
                    }
                } else if let Some(document) = self
                    .translation
                    .document
                    .as_mut()
                    .filter(|document| document.id == id)
                {
                    document.status = match result {
                        Ok(Some(text)) => TranslationStatus::Ready(text),
                        Ok(None) => TranslationStatus::Preview,
                        Err(error) => TranslationStatus::Failed(error),
                    };
                } else if let Err(error) = result {
                    Self::show_desktop_notice(translation_error(self.language, error), cx);
                }
            }
            TranslationEvent::Copied(result) => Self::show_desktop_notice(
                result
                    .err()
                    .unwrap_or_else(|| tr(self.language, "已复制文本", "Text copied").into()),
                cx,
            ),
        }
        true
    }
}

pub(super) fn translation_error(language: LanguagePreference, error: TranslationError) -> String {
    let (zh, en) = match error {
        TranslationError::Disabled => ("翻译尚未开启", "Translation is disabled"),
        TranslationError::Busy => ("翻译正在进行", "A translation is already running"),
        TranslationError::NoText => ("没有可翻译的选中文本", "No selected text to translate"),
        TranslationError::SelectionUnavailable => (
            "无法读取选区，请检查应用支持或辅助功能权限",
            "Cannot read the selection; check app support and accessibility permission",
        ),
        TranslationError::SelectionChanged => (
            "前台应用或选区已变化，请重试",
            "The active app or selection changed; try again",
        ),
        TranslationError::TooLong { limit, bytes } => {
            return if language == LanguagePreference::Chinese {
                let unit = if bytes { "字节" } else { "字符" };
                format!("文本超过服务限制（{limit} {unit}）")
            } else {
                let unit = if bytes { "bytes" } else { "characters" };
                format!("Text exceeds the service limit ({limit} {unit})")
            };
        }
        TranslationError::MissingCredentials => (
            "请填写翻译服务凭据",
            "Enter credentials for the translation service",
        ),
        TranslationError::MissingEndpoint => {
            ("请填写翻译服务地址", "Enter a translation service URL")
        }
        TranslationError::InvalidEndpoint => {
            ("翻译服务地址无效", "Invalid translation service URL")
        }
        TranslationError::InvalidProxy => ("翻译代理地址无效", "Invalid translation proxy address"),
        TranslationError::InvalidLanguages => (
            "请指定有效且不同的源语言和目标语言",
            "Choose valid, distinct source and target languages",
        ),
        TranslationError::Network => (
            "无法连接翻译服务，请检查网络或代理",
            "Cannot reach the translation service; check network or proxy settings",
        ),
        TranslationError::TimedOut => ("翻译服务响应超时", "The translation service timed out"),
        TranslationError::HttpStatus(code) => {
            return format!(
                "{}（HTTP {code}）",
                tr(language, "翻译服务请求失败", "Translation request failed")
            );
        }
        TranslationError::Rejected => (
            "翻译服务拒绝请求，请检查凭据或额度",
            "The translation service rejected the request; check credentials or quota",
        ),
        TranslationError::InvalidResponse => (
            "翻译服务未返回有效译文",
            "The translation service did not return a valid translation",
        ),
        TranslationError::HistoryUnavailable => (
            "这条历史记录已不可用",
            "This clipboard history item is no longer available",
        ),
    };
    tr(language, zh, en).into()
}
