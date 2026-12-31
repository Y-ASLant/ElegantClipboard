use super::super::CapturedClipboard;
use super::{Event, Worker};
use crate::source_app;
use anyhow::Result;
use clipboard_core::{NativeFormatCapture, is_url_text, preferences::MonitorTypesPreference};

impl Worker {
    pub(super) fn capture_files(&self, paths: &[String]) -> Result<i64> {
        self.history.capture_files(paths, &self.images_dir)
    }

    pub(crate) fn handle_observed_capture(
        &mut self,
        content: CapturedClipboard,
        extra: Vec<NativeFormatCapture>,
        formats: Vec<String>,
        source: Option<source_app::SourceApp>,
        silent: bool,
    ) -> Result<()> {
        self.discard_changed_stash();
        let excluded = self.app_filter.excludes(
            source.as_ref().map(|app| app.name.as_str()),
            source.as_ref().and_then(|app| app.executable.as_deref()),
        );
        let filtered = (!excluded)
            .then(|| filter_observed_capture(content, self.monitor_types))
            .flatten();
        let Some(content) = filtered else {
            return Ok(());
        };
        let id =
            match content {
                CapturedClipboard::Text(text) => {
                    self.history.capture_with_media(&text, &self.images_dir)?
                }
                CapturedClipboard::Rich { html, rtf, text } => Some(self.history.capture_rich(
                    html.as_deref(),
                    rtf.as_deref(),
                    text.as_deref(),
                    &self.images_dir,
                )?),
                CapturedClipboard::Files(paths) => Some(self.capture_files(&paths)?),
                CapturedClipboard::Image { png, width, height } => Some(
                    self.history
                        .capture_image(&png, width, height, &self.images_dir)?,
                ),
            };
        let Some(id) = id else {
            return Ok(());
        };
        self.snapshot_pending = true;
        self.history.set_captured_formats(id, &formats)?;
        if let Some(source) = source {
            let icon = source.executable.as_deref().and_then(|executable| {
                source_app::extract_and_cache_icon(executable, &self.icons_dir)
            });
            self.history
                .set_source_app(id, &source.history_label(), icon.as_deref())?;
        }
        #[cfg(windows)]
        let extra = {
            let mut extra = extra;
            extra.retain(|format| {
                !super::super::read_formats::is_drop_effect(&format.name)
                    && (self.monitor_types.html
                        || !format
                            .name
                            .eq_ignore_ascii_case(super::super::read_html::HTML_FORMAT))
            });
            extra
        };
        if !extra.is_empty() {
            // 主记录已提交。具体失败原因由存储层记录，仍需刷新历史列表。
            let warning = match self.history.attach_native_formats(id, extra) {
                Ok(skips) if skips.is_empty() => None,
                Ok(skips) => {
                    let names: Vec<String> = skips
                        .iter()
                        .map(|skip| format!("{}（{}）", skip.name, skip.reason))
                        .collect();
                    Some(format!("部分原生格式未保存：{}", names.join("、")))
                }
                Err(_) => Some("部分原生格式未保存，主内容已保存到历史记录".into()),
            };
            if let Some(warning) = warning {
                self.capture_feedback.status(warning);
                self.capture_feedback.flush(&self.events);
                return Ok(());
            }
        }
        if !silent && self.notifications.enabled && self.notifications.copy {
            // 通知可丢弃，不让繁忙的 UI 阻塞后续采集。
            let _ = self.events.try_send(Event::ClipboardCaptured);
        }
        Ok(())
    }
}
pub(in crate::service) fn filter_observed_capture(
    content: CapturedClipboard,
    allowed: MonitorTypesPreference,
) -> Option<CapturedClipboard> {
    match content {
        CapturedClipboard::Text(text) => {
            let enabled = if is_url_text(&text) {
                allowed.url
            } else {
                allowed.text
            };
            enabled.then_some(CapturedClipboard::Text(text))
        }
        CapturedClipboard::Rich { html, rtf, text } => {
            let html = html.filter(|_| allowed.html);
            let rtf = rtf.filter(|_| allowed.rtf);
            if html.is_some() || rtf.is_some() {
                Some(CapturedClipboard::Rich { html, rtf, text })
            } else {
                text.and_then(|text| {
                    filter_observed_capture(CapturedClipboard::Text(text), allowed)
                })
            }
        }
        CapturedClipboard::Image { .. } if !allowed.image => None,
        CapturedClipboard::Files(_) if !allowed.files => None,
        content => Some(content),
    }
}
