use super::clipboard_write::{write_html_locked, write_native_formats_locked, write_rtf_locked};
use super::{Event, StashedClipboard, Worker};
use crate::service::read_html::{HTML_FORMAT, cf_html_for_write};
use crate::service::{CapturedClipboard, capture::lock_capture_state};
use anyhow::{Context, Result, anyhow};
use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;

impl Worker {
    pub(super) fn handle_restore_stash(
        &mut self,
        request_id: u64,
        clipboard_sequence: u32,
    ) -> Result<()> {
        let restored = self
            .take_stash_for_restore(request_id, clipboard_sequence)
            .map_or(Ok(false), |stash| self.write_stashed(&stash))
            .map_err(|error| error.to_string());
        self.send_event(Event::ClipboardRestored(restored))
    }

    fn write_stashed(&self, stash: &StashedClipboard) -> Result<bool> {
        let image_dib = match &stash.content {
            CapturedClipboard::Image { png, .. } => Some(crate::cf_dib::from_png(png)?),
            _ => None,
        };
        let cf_html = match &stash.content {
            CapturedClipboard::Rich {
                html: Some(html), ..
            } => Some(cf_html_for_write(
                html,
                stash
                    .extra
                    .iter()
                    .filter(|f| f.name.eq_ignore_ascii_case(HTML_FORMAT))
                    .map(|f| f.data.as_slice()),
            )),
            _ => None,
        };
        let mut state = lock_capture_state(&self.state)?;
        let mut touched = false;
        let mut warning = None;
        let result = (|| {
            let clipboard = clipboard_win::Clipboard::new_attempts(10)
                .map_err(|error| anyhow!("打开剪贴板失败：{error}"))?;
            // 与写入持有同一系统锁，避免用户新复制发生在序列检查与清空之间。
            if !stash.is_current(unsafe { GetClipboardSequenceNumber() }) {
                return Ok(false);
            }
            clipboard_win::raw::empty().map_err(|error| anyhow!("清空剪贴板失败：{error}"))?;
            touched = true;
            write_content_locked(stash, image_dib.as_deref(), cf_html.as_deref())?;
            warning = write_native_formats_locked(
                stash
                    .extra
                    .iter()
                    .map(|format| (format.name.as_str(), format.data.as_slice())),
            );
            drop(clipboard);
            Ok(true)
        })();
        if touched {
            state.ignored_sequence = unsafe { GetClipboardSequenceNumber() };
        }
        drop(state);
        if let Some(warning) = warning {
            self.send_event(Event::Status(warning))?;
        }
        result
    }
}

fn write_content_locked(
    stash: &StashedClipboard,
    image_dib: Option<&[u8]>,
    cf_html: Option<&[u8]>,
) -> Result<()> {
    match &stash.content {
        CapturedClipboard::Text(text) => write_text_locked(text),
        CapturedClipboard::Rich { rtf, text, .. } => {
            if let Some(text) = text {
                write_text_locked(text)?;
            }
            if let Some(html) = cf_html {
                write_html_locked(html)?;
            }
            if let Some(rtf) = rtf {
                write_rtf_locked(rtf)?;
            }
            Ok(())
        }
        CapturedClipboard::Files(paths) => {
            clipboard_win::raw::set_file_list_with(paths, clipboard_win::options::NoClear)
                .map_err(|error| anyhow!("恢复文件列表失败：{error}"))
        }
        CapturedClipboard::Image { png, .. } => {
            clipboard_win::raw::set_without_clear(8, image_dib.context("恢复图片位图缺失")?)
                .map_err(|error| anyhow!("恢复图片位图失败：{error}"))?;
            let format = clipboard_win::register_format("PNG").context("注册 PNG 格式失败")?;
            clipboard_win::raw::set_without_clear(format.get(), png)
                .map_err(|error| anyhow!("恢复 PNG 失败：{error}"))
        }
    }
}

fn write_text_locked(text: &str) -> Result<()> {
    clipboard_win::raw::set_string_with(text, clipboard_win::options::NoClear)
        .map_err(|error| anyhow!("恢复文本失败：{error}"))
}
