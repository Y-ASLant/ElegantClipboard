use super::{clipboard_window::ClipboardWindow, read_content::retry_clipboard_read};
use anyhow::{Result, anyhow};

pub(super) fn read_files() -> Result<Vec<String>> {
    let window = ClipboardWindow::new()?;
    retry_clipboard_read(|| {
        let _session = window.open()?;
        // get 不会再次打开会话；不能替换成 get_clipboard 或 clipboard-rs getter。
        clipboard_win::get(clipboard_win::formats::FileList)
    })
    .map_err(|error| anyhow!("读取剪贴板文件失败：{error}"))
}
