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
    pub shortcut_error: Option<String>,
    pub test_error: Option<TranslationError>,
    pub window: Option<AnyWindowHandle>,
    pub document: Option<TranslationDocument>,
    window_opening: Option<u64>,
    request: Option<(u64, TranslationDestination)>,
    inline: HashMap<i64, InlineEntry>,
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum TranslationDestination {
    Test,
    Window,
    History(i64),
}

pub(super) enum InlineTranslation {
    Loading,
    Ready(SharedString),
    Failed(TranslationError),
}

struct InlineEntry {
    request: u64,
    hash: String,
    state: InlineTranslation,
    pending_layout: Option<InlineTranslation>,
}

impl TranslationUi {
    pub(super) fn new(
        config: TranslationConfig,
        window: &mut Window,
        cx: &mut Context<ClipboardView>,
    ) -> Self {
        let (hotkey_sender, events) = async_channel::bounded(1);
        let main = window.window_handle();
        let hotkey_events = cx.spawn_in(window, async move |view, cx| {
            while let Ok(target) = events.recv().await {
                if update_clipboard_window(&view, main, cx, |this, _, cx| {
                    if this.translation.hotkey.is_some() && !this.translation.busy() {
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
            settings_error: None,
            shortcut_error: None,
            test_error: None,
            window: None,
            document: None,
            window_opening: None,
            request: None,
            inline: HashMap::new(),
            next_id: 0,
            hotkey: None,
            pending_hotkey: None,
            hotkey_sender,
            _hotkey_events: hotkey_events,
        }
    }

    pub(super) fn set_shortcut_listening(&mut self, enabled: bool) -> anyhow::Result<()> {
        self.shortcut_error = None;
        self.hotkey = if enabled {
            register_shortcut(&self.config, &self.hotkey_sender)?
        } else {
            None
        };
        Ok(())
    }

    #[cfg(target_os = "linux")]
    pub(super) fn check_shortcut(&mut self, language: LanguagePreference) -> Option<String> {
        let error = self.hotkey.as_ref()?.take_error()?;
        self.hotkey = None;
        let hint = tr(
            language,
            "划词快捷键未启用，请检查桌面授权后重新保存翻译设置。",
            "Selection shortcut unavailable. Check desktop permissions and save translation settings again.",
        );
        self.shortcut_error = Some(format!("{hint} {error}"));
        Some(hint.to_owned())
    }

    pub(super) fn busy(&self) -> bool {
        self.saving || self.request.is_some()
    }

    pub(super) fn finish_window_open(&mut self) -> bool {
        let Some(id) = self.window_opening.take() else {
            return false;
        };
        // Finished can precede the native window, so the document outlives the request.
        self.document
            .as_ref()
            .is_some_and(|document| document.id == id)
            && !matches!(self.request, Some((pending, TranslationDestination::Window)) if pending != id)
    }

    pub(super) fn inline_for(&self, item: &DbClipboardItem) -> Option<&InlineTranslation> {
        let entry = self.inline.get(&item.id)?;
        (self.config.enabled && entry.hash == item.content_hash).then_some(&entry.state)
    }

    pub(super) fn retain_inline(&mut self, items: &crate::state::HistoryItems) {
        if !self.inline.is_empty() {
            let live: HashSet<_> = items
                .loaded()
                .filter_map(|(_, item)| self.inline_for(item).map(|_| item.id))
                .collect();
            self.inline.retain(|id, _| live.contains(id));
        }
    }

    pub(super) fn flush_inline_layout(&mut self) -> bool {
        let mut changed = false;
        for entry in self.inline.values_mut() {
            if let Some(result) = entry.pending_layout.take() {
                entry.state = result;
                changed = true;
            }
        }
        changed
    }
}

fn active_shortcut(config: &TranslationConfig) -> Option<&str> {
    (config.enabled && !config.selection_shortcut.is_empty() && selection_supported())
        .then_some(config.selection_shortcut.as_str())
}

fn register_shortcut(
    config: &TranslationConfig,
    sender: &async_channel::Sender<(isize, u32)>,
) -> anyhow::Result<Option<Hotkey>> {
    #[cfg(target_os = "linux")]
    let start = Hotkey::start_selection;
    #[cfg(not(target_os = "linux"))]
    let start = Hotkey::start;
    active_shortcut(config)
        .map(|shortcut| start(&HotkeyPreference::Shortcut(shortcut.into()), sender.clone()))
        .transpose()
}

impl ClipboardView {
    pub(super) fn configure_translation(
        &mut self,
        mut config: TranslationConfig,
        cx: &mut Context<Self>,
    ) {
        if self.translation.busy() || self.global_shortcuts.pending {
            return;
        }
        let listening = self.global_shortcuts.value;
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
            let replacement = (listening
                && (active_shortcut(&config) != active_shortcut(&state.config)
                    || (state.hotkey.is_none() && active_shortcut(&config).is_some())))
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
        if !matches!(source, TranslationSource::Test) && !self.translation.config.enabled {
            return;
        }
        let (destination, inline) = match &source {
            TranslationSource::Test => (TranslationDestination::Test, None),
            TranslationSource::History(row) => {
                if self.history.loading
                    || self.batch_mode
                    || self.batch_pending
                    || self.card_drag_active(cx)
                {
                    return;
                }
                let Some((_, item)) = self
                    .history
                    .items
                    .loaded()
                    .find(|(_, item)| item.id == *row)
                else {
                    return;
                };
                if !item.kind().is_some_and(|kind| kind.is_text_like()) {
                    return;
                }
                (
                    TranslationDestination::History(*row),
                    Some((
                        *row,
                        item.content_hash.clone(),
                        self.translation
                            .inline_for(item)
                            .is_none_or(|state| matches!(state, InlineTranslation::Ready(_))),
                    )),
                )
            }
            _ => (TranslationDestination::Window, None),
        };
        self.translation.next_id = self.translation.next_id.wrapping_add(1);
        let id = self.translation.next_id;
        match self
            .service
            .send(Command::Translation(TranslationCommand::Run { id, source }))
        {
            Ok(()) => {
                self.translation.request = Some((id, destination));
                if destination == TranslationDestination::Test {
                    self.translation.test_error = None;
                } else if destination == TranslationDestination::Window
                    && self.translation.window.is_none()
                {
                    // A superseded, not-yet-shown selection must stay discarded even if
                    // reading the next selection fails before it produces SourceReady.
                    self.translation.document = None;
                }
                if let Some((row, hash, resized)) = inline {
                    self.translation.inline.insert(
                        row,
                        InlineEntry {
                            request: id,
                            hash,
                            state: InlineTranslation::Loading,
                            pending_layout: None,
                        },
                    );
                    self.close_hover_preview("history_translation", cx);
                    if resized {
                        self.rebuild_rows_keeping_scroll();
                    }
                }
            }
            Err(error) => Notice::Error.show_desktop_notice(error.to_string(), cx),
        }
        cx.notify();
    }

    pub(super) fn toggle_inline_translation(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.card_drag_active(cx) {
            return;
        }
        if self
            .history
            .items
            .loaded()
            .any(|(_, item)| item.id == id && self.translation.inline_for(item).is_some())
        {
            self.translation.inline.remove(&id);
            self.close_hover_preview("history_translation_closed", cx);
            self.rebuild_rows_keeping_scroll();
            cx.notify();
        } else {
            self.start_translation(TranslationSource::History(id), cx);
        }
    }

    pub(super) fn copy_inline_translation(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Some(InlineTranslation::Ready(text)) = self
            .history
            .items
            .loaded()
            .find(|(_, item)| item.id == id)
            .and_then(|(_, item)| self.translation.inline_for(item))
        {
            self.copy_translation(text.to_string(), true, cx);
        }
    }

    pub(super) fn copy_translation(&self, text: String, translated: bool, cx: &App) {
        if let Err(error) = self
            .service
            .send(Command::Translation(TranslationCommand::Copy {
                text,
                translated,
            }))
        {
            Notice::Error.show_desktop_notice(error.to_string(), cx);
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
                            self.translation.shortcut_error = None;
                        }
                        self.translation.config = *config;
                        if !self.translation.config.enabled && !self.translation.inline.is_empty() {
                            self.translation.inline.clear();
                            self.rebuild_rows_keeping_scroll();
                        }
                        self.translation.revision = self.translation.revision.wrapping_add(1);
                        self.translation.settings_error = None;
                        self.translation.test_error = None;
                        Notice::Activity.show_desktop_notice(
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
                if self.translation.request != Some((id, TranslationDestination::Window)) {
                    return false;
                }
                self.translation.document = Some(TranslationDocument {
                    id,
                    original: text.into(),
                    status: TranslationStatus::Loading,
                });
                // The popup observes the live document. A newer selection can use the
                // same pending window without starting a second native open.
                if self.translation.window_opening.replace(id).is_none() {
                    self.show_translation_window(window, cx);
                }
            }
            TranslationEvent::Finished { id, result } => {
                let Some((_, destination)) = self
                    .translation
                    .request
                    .take_if(|(request, _)| *request == id)
                else {
                    return false;
                };
                let complete = tr(self.language, "翻译完成", "Translation complete");
                if let TranslationDestination::History(row) = destination {
                    let dragging = self.card_drag_active(cx);
                    if let Some(entry) = self
                        .translation
                        .inline
                        .get_mut(&row)
                        .filter(|entry| entry.request == id)
                        && self
                            .history
                            .items
                            .loaded()
                            .any(|(_, item)| item.id == row && item.content_hash == entry.hash)
                    {
                        let state = match result {
                            Ok(Some(text)) => InlineTranslation::Ready(text.text.into()),
                            Ok(None) => {
                                InlineTranslation::Failed(TranslationError::InvalidResponse)
                            }
                            Err(error) => InlineTranslation::Failed(error),
                        };
                        // A response replaces Loading. Only a translation adds a text body;
                        // the failure/retry header fits the same space as the spinner.
                        let resized = matches!(state, InlineTranslation::Ready(_));
                        if resized {
                            Notice::Translation.show_desktop_notice(complete, cx);
                        }
                        if resized && dragging {
                            entry.pending_layout = Some(state);
                        } else {
                            entry.state = state;
                            if resized {
                                self.rebuild_rows_keeping_scroll();
                            }
                        }
                    }
                } else if destination == TranslationDestination::Test {
                    self.translation.test_error = result.err();
                    if self.translation.test_error.is_none() {
                        Notice::Activity.show_desktop_notice(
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
                        Ok(Some(text)) => {
                            Notice::Translation.show_desktop_notice(complete, cx);
                            TranslationStatus::Ready(text)
                        }
                        Ok(None) => TranslationStatus::Preview,
                        Err(error) => TranslationStatus::Failed(error),
                    };
                } else if let Err(error) = result {
                    Notice::Error.show_desktop_notice(translation_error(self.language, error), cx);
                }
            }
            TranslationEvent::Copied(result) => match result {
                Ok(()) => Notice::Copy
                    .show_desktop_notice(tr(self.language, "已复制文本", "Text copied"), cx),
                Err(error) => Notice::Error.show_desktop_notice(error, cx),
            },
        }
        true
    }
}

pub(super) fn translation_error(language: LanguagePreference, error: TranslationError) -> String {
    let (zh, en) = match error {
        TranslationError::Disabled => ("翻译尚未开启", "Translation is disabled"),
        TranslationError::Busy => ("翻译正在进行", "A translation is already running"),
        TranslationError::NoText => ("没有可翻译的选中文本", "No selected text to translate"),
        TranslationError::SelectionUnavailable if crate::capabilities::wayland_session() => (
            "无法读取 Wayland 主选区，请确认桌面支持 data-control 且应用公开了选中文本。",
            "Cannot read the Wayland primary selection. Check that the desktop supports data-control and the app exposes selected text.",
        ),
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
        TranslationError::InvalidModel => (
            "请检查 Gemini 模型 ID 是否有效，并与接口地址中的模型一致",
            "Check the Gemini model ID and the model in the endpoint",
        ),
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
