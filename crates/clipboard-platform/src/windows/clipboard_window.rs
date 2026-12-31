use anyhow::{Context, Result};
use windows::{
    Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
        },
    },
    core::w,
};

/// 独立 HWND 区分同进程的并发会话，避免 OpenClipboard(NULL) 相互关闭。
/// 窗口在调用线程创建和销毁，生命周期覆盖所有读取重试和写回。
pub(super) struct ClipboardWindow(HWND);

impl ClipboardWindow {
    pub(super) fn new() -> Result<Self> {
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!(""),
                WINDOW_STYLE::default(),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        }
        .context("创建剪贴板窗口失败")?;
        Ok(Self(window))
    }

    pub(super) fn open(&self) -> clipboard_win::SysResult<clipboard_win::Clipboard> {
        clipboard_win::Clipboard::new_for(self.0.0)
    }

    pub(super) fn owns_clipboard(&self) -> bool {
        clipboard_win::get_owner().is_some_and(|owner| owner.as_ptr() == self.0.0)
    }
}

impl Drop for ClipboardWindow {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
    }
}
