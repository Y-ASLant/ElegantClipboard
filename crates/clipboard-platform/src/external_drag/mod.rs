//! Native outbound OLE drag. Never writes to the Windows clipboard.
mod auto_hide;
mod data_object;
mod payload;
mod source;
#[cfg(test)]
mod tests;

use anyhow::{Context, Result, bail};
use parking_lot::Mutex;
pub use payload::PreparedExternalDrag;
pub(crate) use payload::prepare_content;
use std::{
    cell::Cell,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use windows::Win32::Foundation::{DRAGDROP_S_CANCEL, DRAGDROP_S_DROP};
use windows::Win32::{
    Foundation::{COLORREF, HWND, POINT, RECT},
    Graphics::{
        Dwm::{DWMNCRP_DISABLED, DWMWA_NCRENDERING_POLICY, DwmSetWindowAttribute},
        Gdi::{ClientToScreen, ScreenToClient},
    },
    System::{
        Ole::{
            DROPEFFECT_COPY, DROPEFFECT_NONE, DoDragDrop, IDropSource, OleInitialize,
            OleUninitialize,
        },
        Threading::{GetCurrentProcessId, GetCurrentThreadId},
    },
    UI::{
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, GetCapture, ReleaseCapture, SetCapture, VK_ESCAPE, VK_LBUTTON,
        },
        WindowsAndMessaging::{
            GWL_EXSTYLE, GetClientRect, GetCursorPos, GetForegroundWindow, GetParent,
            GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, HWND_TOPMOST, IsIconic,
            IsWindow, IsZoomed, LWA_ALPHA, SW_SHOWNOACTIVATE, SWP_HIDEWINDOW, SWP_NOACTIVATE,
            SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetLayeredWindowAttributes,
            SetWindowLongPtrW, SetWindowPos, ShowWindow, WS_EX_LAYERED, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WindowFromPoint,
        },
    },
};

pub use crate::drag_types::{DragPointerState, ExternalDragOptions, ExternalDragOutcome};

pub fn poll_drag_pointer() -> Result<DragPointerState> {
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point) }.context("无法读取拖放指针位置")?;
    Ok(DragPointerState {
        x: point.x,
        y: point.y,
        left_button_down: unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } < 0,
    })
}

pub fn drag_escape_pressed() -> bool {
    unsafe { GetAsyncKeyState(VK_ESCAPE.0 as i32) < 0 }
}

/// Windows input ownership for one held gesture, including a nonactivating source.
pub struct DragInput {
    source: HWND,
    foreground: HWND,
    captured: bool,
    cancelled: Arc<AtomicBool>,
}

impl DragInput {
    /// Record the foreground and mouse capture on the source window's UI thread.
    pub fn start(
        source: isize,
        interceptor: Option<&crate::key_intercept::KeyInterceptor>,
    ) -> Self {
        let source = HWND(source as *mut _);
        let foreground = unsafe { GetForegroundWindow() };
        let cancelled = Arc::new(AtomicBool::new(false));
        if let Some(interceptor) = interceptor {
            interceptor.track_drag_escape(foreground.0 as isize, &cancelled);
        }
        Self {
            source,
            foreground,
            captured: unsafe { GetCapture() } == source,
            cancelled,
        }
    }

    /// Check before committing a drop. Normal mouse-up may release capture.
    pub fn interrupted(&self, left_button_down: bool) -> bool {
        self.cancelled.load(Ordering::Relaxed)
            || foreground_changed(self.foreground)
            || (self.captured && left_button_down && unsafe { GetCapture() } != self.source)
    }

    /// Release only the old source's capture, after returning from GPUI callbacks.
    pub fn release_capture(&self) {
        if unsafe { GetCapture() } == self.source {
            let _ = unsafe { ReleaseCapture() };
        }
    }
}

fn foreground_changed(previous: HWND) -> bool {
    previous != unsafe { GetForegroundWindow() }
}

/// Convert physical screen coordinates to GPUI logical client coordinates.
/// Supply the source window's current scale factor (including per-monitor DPI).
pub fn drag_pointer_in_client(
    hwnd: isize,
    pointer: DragPointerState,
    scale_factor: f32,
) -> Result<(f32, f32)> {
    if !scale_factor.is_finite() || scale_factor <= 0.0 {
        bail!("拖放窗口缩放比例无效");
    }
    let mut point = POINT {
        x: pointer.x,
        y: pointer.y,
    };
    if !unsafe { ScreenToClient(HWND(hwnd as *mut _), &mut point) }.as_bool() {
        return Err(windows::core::Error::from_thread().into());
    }
    Ok((point.x as f32 / scale_factor, point.y as f32 / scale_factor))
}

pub fn pointer_outside_source(hwnd: isize, pointer: DragPointerState) -> Result<bool> {
    Ok(!contains(source_rect(hwnd)?, pointer))
}

thread_local! {
    static WINDOW_PROBE: Cell<bool> = const { Cell::new(false) };
}

/// True while `pointer_targets_window` runs `WindowFromPoint`, which sends
/// `WM_NCHITTEST` synchronously to this thread's windows.
pub fn window_probe_active() -> bool {
    WINDOW_PROBE.get()
}

/// Whether the deepest window under `pointer` belongs to `hwnd` (itself or a child).
pub fn pointer_targets_window(hwnd: isize, pointer: DragPointerState) -> bool {
    let target = HWND(hwnd as *mut _);
    WINDOW_PROBE.set(true);
    let mut current = unsafe {
        WindowFromPoint(POINT {
            x: pointer.x,
            y: pointer.y,
        })
    };
    WINDOW_PROBE.set(false);
    while !current.0.is_null() {
        if current == target {
            return true;
        }
        current = match unsafe { GetParent(current) } {
            Ok(parent) if !parent.0.is_null() => parent,
            _ => HWND::default(),
        };
    }
    false
}

fn source_rect(hwnd: isize) -> Result<RECT> {
    let mut rect = RECT::default();
    let hwnd = HWND(hwnd as *mut _);
    unsafe { GetClientRect(hwnd, &mut rect) }.context("无法读取拖放源窗口范围")?;
    let mut origin = POINT::default();
    if !unsafe { ClientToScreen(hwnd, &mut origin) }.as_bool() {
        return Err(windows::core::Error::from_thread().into());
    }
    Ok(RECT {
        left: origin.x,
        top: origin.y,
        right: origin.x + rect.right,
        bottom: origin.y + rect.bottom,
    })
}

fn contains(rect: RECT, pointer: DragPointerState) -> bool {
    pointer.x >= rect.left
        && pointer.x < rect.right
        && pointer.y >= rect.top
        && pointer.y < rect.bottom
}

/// Configure a nonactivating overlay. Drag and hover previews always pass clicks through.
/// Call every native preview mutation outside all GPUI App/Window/entity borrows:
/// SetWindowPos and style changes can synchronously dispatch window messages.
pub fn configure_drag_preview(hwnd: isize, mouse_passthrough: bool) -> Result<()> {
    validate_window_thread(hwnd)?;
    let hwnd = HWND(hwnd as *mut _);
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_POLICY,
            &DWMNCRP_DISABLED as *const _ as *const std::ffi::c_void,
            size_of_val(&DWMNCRP_DISABLED) as u32,
        )?;
        let mut style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE)
            | (WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW).0 as isize;
        if mouse_passthrough {
            style |= WS_EX_TRANSPARENT.0 as isize;
        } else {
            style &= !(WS_EX_TRANSPARENT.0 as isize);
        }
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style);
        // Layered windows remain invisible until their attributes are initialized.
        SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        )?;
    }
    Ok(())
}

/// Current outer origin in physical screen pixels.
pub fn window_screen_origin(hwnd: isize) -> Result<(i32, i32)> {
    validate_window_thread(hwnd)?;
    let mut rect = RECT::default();
    unsafe { GetWindowRect(HWND(hwnd as *mut _), &mut rect) }?;
    Ok((rect.left, rect.top))
}

/// Place and show a regular window without changing its stacking level or activation.
/// Call on the owning UI thread, outside GPUI borrows.
pub fn show_window_at(
    handle: isize,
    x: i32,
    y: i32,
    client_size: Option<(f32, f32)>,
) -> Result<()> {
    let hwnd = HWND(handle as *mut _);
    // Hidden GPUI windows have not applied their initial placement yet.
    let (width, height, size_flags) = if let Some((width, height)) = client_size {
        let scale = drag_preview_scale(handle)?;
        let (width, height) = outer_size_for_client(
            hwnd,
            (width * scale).round() as i32,
            (height * scale).round() as i32,
        )?;
        (width, height, Default::default())
    } else {
        validate_window_thread(handle)?;
        (0, 0, SWP_NOSIZE)
    };
    unsafe {
        if IsIconic(hwnd).as_bool() || IsZoomed(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        SetWindowPos(
            hwnd,
            None,
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW | size_flags,
        )
    }?;
    Ok(())
}

pub fn move_drag_preview(hwnd: isize, x: i32, y: i32) -> Result<()> {
    validate_window_thread(hwnd)?;
    unsafe {
        SetWindowPos(
            HWND(hwnd as *mut _),
            Some(HWND_TOPMOST),
            x,
            y,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOSIZE,
        )
    }?;
    Ok(())
}

/// Show an already configured/positioned preview. Call outside all GPUI borrows.
pub fn show_drag_preview(hwnd: isize) -> Result<()> {
    set_preview_visibility(hwnd, true)
}

/// Hide for reuse without destroying the popup. Call outside all GPUI borrows.
pub fn hide_drag_preview(hwnd: isize) -> Result<()> {
    set_preview_visibility(hwnd, false)
}

fn set_preview_visibility(hwnd: isize, visible: bool) -> Result<()> {
    validate_window_thread(hwnd)?;
    unsafe {
        SetWindowPos(
            HWND(hwnd as *mut _),
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE
                | SWP_NOMOVE
                | SWP_NOSIZE
                | if visible {
                    SWP_SHOWWINDOW
                } else {
                    SWP_HIDEWINDOW
                },
        )?;
    }
    Ok(())
}

/// The preview's current monitor scale, after any synchronous DPI change.
pub fn drag_preview_scale(hwnd: isize) -> Result<f32> {
    validate_window_thread(hwnd)?;
    let dpi = unsafe { GetDpiForWindow(HWND(hwnd as *mut _)) };
    if dpi == 0 {
        bail!("无法读取拖放预览 DPI");
    }
    Ok(dpi as f32 / 96.)
}

/// Set CLIENT size in physical pixels without moving/showing, outside GPUI borrows.
/// A GPUI popup can still have a nonclient frame; SetWindowPos expects outer size.
pub fn resize_drag_preview(hwnd: isize, width: i32, height: i32) -> Result<()> {
    validate_window_thread(hwnd)?;
    if width <= 0 || height <= 0 {
        bail!("拖放预览窗口尺寸无效");
    }
    let hwnd = HWND(hwnd as *mut _);
    let (width, height) = outer_size_for_client(hwnd, width, height)?;
    unsafe {
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            width,
            height,
            SWP_NOACTIVATE | SWP_NOMOVE,
        )?;
    }
    Ok(())
}

fn outer_size_for_client(hwnd: HWND, width: i32, height: i32) -> Result<(i32, i32)> {
    let mut outer = RECT::default();
    let mut client = RECT::default();
    unsafe {
        GetWindowRect(hwnd, &mut outer)?;
        GetClientRect(hwnd, &mut client)?;
    }
    Ok((
        width + (outer.right - outer.left) - (client.right - client.left),
        height + (outer.bottom - outer.top) - (client.bottom - client.top),
    ))
}

fn validate_window_thread(hwnd: isize) -> Result<()> {
    let hwnd = HWND(hwnd as *mut _);
    let mut process_id = 0;
    let thread_id = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process_id)) };
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool()
        || thread_id != unsafe { GetCurrentThreadId() }
        || process_id != unsafe { GetCurrentProcessId() }
    {
        bail!("原生拖放必须在源窗口所属的 UI 线程执行");
    }
    Ok(())
}

struct OleGuard;
impl OleGuard {
    fn initialize() -> Result<Self> {
        unsafe { OleInitialize(None) }.context("初始化 OLE 拖放失败")?;
        Ok(Self)
    }
}
impl Drop for OleGuard {
    fn drop(&mut self) {
        unsafe { OleUninitialize() };
    }
}

/// Blocks in the OLE message loop. Call on the source window's main thread,
/// outside all GPUI entity/App/Window borrows: OLE dispatches nested messages.
/// Native preview motion is performed here. Preparation can run on a worker.
pub fn run_external_drag(
    payload: PreparedExternalDrag,
    options: ExternalDragOptions,
    input: &DragInput,
) -> Result<ExternalDragOutcome> {
    validate_window_thread(options.source_window)?;
    let _ole = OleGuard::initialize()?;
    if let Some(preview) = options.preview_window {
        validate_window_thread(preview)?;
    }
    let pointer = poll_drag_pointer()?;
    let rect = source_rect(options.source_window)?;
    if drag_escape_pressed() || input.interrupted(pointer.left_button_down) {
        return Ok(ExternalDragOutcome::Cancelled);
    }
    if !pointer.left_button_down {
        return Ok(if contains(rect, pointer) {
            ExternalDragOutcome::ReleasedInSource
        } else {
            // A release before OLE starts cannot deliver data to another app.
            ExternalDragOutcome::Cancelled
        });
    }
    let returned = Arc::new(Mutex::new(None));
    let failed = Arc::new(AtomicBool::new(false));
    let data = data_object::data_object(payload);
    let source: IDropSource = source::DragSource {
        foreground: input.foreground.0 as isize,
        cancelled: input.cancelled.clone(),
        rect,
        has_left: AtomicBool::new(!contains(rect, pointer)),
        returned: Arc::clone(&returned),
        failed: Arc::clone(&failed),
        last_preview_position: Mutex::new(None),
        options,
    }
    .into();
    let source_hwnd = HWND(options.source_window as *mut _);
    let mut panel = options
        .auto_hide
        .then(|| auto_hide::SourceGuard::start(source_hwnd, input.foreground, rect, pointer))
        .transpose()?;
    let had_capture = unsafe { GetCapture() } == source_hwnd;
    if had_capture {
        unsafe { ReleaseCapture() }?;
    }
    let mut effect = DROPEFFECT_NONE;
    let result = unsafe { DoDragDrop(&data, &source, DROPEFFECT_COPY, &mut effect) };
    if failed.load(Ordering::Relaxed) {
        bail!("拖放预览更新失败");
    }
    if let Some(outcome) = *returned.lock() {
        if foreground_changed(input.foreground) {
            return Ok(ExternalDragOutcome::Cancelled);
        }
        if outcome == ExternalDragOutcome::ReturnedToSource
            && had_capture
            && poll_drag_pointer().is_ok_and(|pointer| pointer.left_button_down)
            && unsafe { IsWindow(Some(source_hwnd)) }.as_bool()
        {
            unsafe { SetCapture(source_hwnd) };
        }
        return Ok(outcome);
    }
    if result == DRAGDROP_S_DROP && effect.0 & DROPEFFECT_COPY.0 != 0 {
        if let Some(panel) = &mut panel {
            panel.dropped = true;
        }
        Ok(ExternalDragOutcome::Dropped)
    } else if result == DRAGDROP_S_CANCEL || result == DRAGDROP_S_DROP {
        Ok(ExternalDragOutcome::Cancelled)
    } else {
        result.ok().context("原生拖放失败")?;
        Ok(ExternalDragOutcome::Cancelled)
    }
}
