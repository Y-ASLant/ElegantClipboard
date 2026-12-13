//! 三平台外部拖放共用的事件与结果类型；坐标语义见各平台实现注释。

/// 拖拽期间轮询到的指针状态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DragPointerState {
    pub x: i32,
    pub y: i32,
    pub left_button_down: bool,
}

/// 拖放会话参数：源窗口、预览浮窗及其相对光标的偏移。
#[derive(Clone, Copy, Debug)]
pub struct ExternalDragOptions {
    pub source_window: isize,
    pub preview_window: Option<isize>,
    /// Cursor minus preview origin, in physical screen pixels.
    pub preview_offset: (i32, i32),
    /// Temporarily clear the source panel while the pointer stays outside it.
    pub auto_hide: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExternalDragOutcome {
    Dropped,
    Cancelled,
    ReturnedToSource,
    /// OLE cancelled its self-drop; the UI should commit its internal drop.
    ReleasedInSource,
}

/// GPUI keeps the source drag alive until Wayland finishes reading its URI list.
#[cfg(target_os = "linux")]
pub struct WaylandFiles(
    pub(crate) crate::drag_content::DropFiles,
    pub(crate) std::sync::mpsc::Sender<crate::drag_content::DropFileLease>,
);

#[cfg(target_os = "linux")]
impl WaylandFiles {
    pub fn entries(&self) -> impl Iterator<Item = (std::path::PathBuf, bool)> + '_ {
        self.0.paths.iter().map(|path| {
            let path = std::path::PathBuf::from(path);
            let directory = path.is_dir();
            (path, directory)
        })
    }
}

#[cfg(target_os = "linux")]
impl Drop for WaylandFiles {
    fn drop(&mut self) {
        // Wayland's end notification does not distinguish drop from cancellation.
        self.0.retain(&self.1);
    }
}
