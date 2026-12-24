//! Preview geometry uses one source-monitor coordinate space, never a popup's stale DPI.
use anyhow::{Context, Result, ensure};
use clipboard_core::preferences::NotificationCorner;
use gpui_kit::{Bounds, DisplayId, Pixels, Window, point, px, size};
use windows::Win32::{
    Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::{
        Dwm::{
            DWMNCRP_DISABLED, DWMNCRP_ENABLED, DWMWA_BORDER_COLOR, DWMWA_COLOR_DEFAULT,
            DWMWA_COLOR_NONE, DWMWA_NCRENDERING_POLICY, DWMWA_WINDOW_CORNER_PREFERENCE,
            DWMWCP_DONOTROUND, DWMWCP_ROUND, DWMWCP_ROUNDSMALL, DwmExtendFrameIntoClientArea,
            DwmSetWindowAttribute,
        },
        Gdi::{
            ClientToScreen, GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
            MonitorFromWindow,
        },
    },
    System::Threading::GetCurrentThreadId,
    UI::{
        Controls::MARGINS,
        HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GWL_EXSTYLE, GWL_STYLE, GWLP_HWNDPARENT, GetClientRect, GetWindowLongPtrW,
            GetWindowRect, GetWindowThreadProcessId, HTCLIENT, HTTRANSPARENT, HWND_TOPMOST,
            IsWindow, LWA_ALPHA, MA_NOACTIVATE, NCCALCSIZE_PARAMS, SWP_FRAMECHANGED,
            SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetLayeredWindowAttributes,
            SetWindowLongPtrW, SetWindowPos, WM_MOUSEACTIVATE, WM_NCCALCSIZE, WM_NCDESTROY,
            WM_NCHITTEST, WS_CLIPSIBLINGS, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
            WS_EX_TRANSPARENT, WS_POPUP, WS_THICKFRAME, WS_VISIBLE,
        },
    },
};

pub(crate) struct PreviewGeometry {
    pub owner: Bounds<Pixels>,
    pub work_area: Bounds<Pixels>,
    pub scale_factor: f32,
    pub display_id: DisplayId,
}

/// GPUI normalizes visible bounds with the target monitor's effective DPI.
/// A hidden, not-yet-positioned popup may still be on another monitor.
pub(crate) fn display_scale(display_id: DisplayId) -> Result<f32> {
    let monitor = HMONITOR(u64::from(display_id) as *mut _);
    let (mut x, mut y) = (0, 0);
    unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) }?;
    Ok(x as f32 / 96.)
}

pub(crate) fn geometry(window: &Window) -> Result<PreviewGeometry> {
    let hwnd = super::window::window_hwnd(window).context("预览来源窗口句柄不可用")?;
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    ensure!(dpi != 0, "无法读取预览来源 DPI");
    let scale = dpi as f32 / 96.;
    let owner = client_rect(hwnd)?;
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    ensure!(
        unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool(),
        "无法读取预览显示器工作区"
    );
    let normalize = |rect: RECT| {
        Bounds::new(
            point(px(rect.left as f32 / scale), px(rect.top as f32 / scale)),
            size(
                px((rect.right - rect.left) as f32 / scale),
                px((rect.bottom - rect.top) as f32 / scale),
            ),
        )
    };
    Ok(PreviewGeometry {
        owner: normalize(owner),
        work_area: normalize(info.rcWork),
        scale_factor: scale,
        // gpui-pre-windows identifies displays by HMONITOR, not enumeration order.
        display_id: DisplayId::new(monitor.0 as u64),
    })
}

fn client_rect(hwnd: HWND) -> Result<RECT> {
    let mut rect = RECT::default();
    unsafe { GetClientRect(hwnd, &mut rect) }?;
    let mut origin = POINT::default();
    ensure!(
        unsafe { ClientToScreen(hwnd, &mut origin) }.as_bool(),
        "无法读取预览客户区原点"
    );
    Ok(RECT {
        left: origin.x,
        top: origin.y,
        right: origin.x + rect.right,
        bottom: origin.y + rect.bottom,
    })
}

fn checked_window(handle: isize) -> Result<HWND> {
    let hwnd = HWND(handle as *mut _);
    ensure!(unsafe { IsWindow(Some(hwnd)) }.as_bool(), "预览窗口已关闭");
    ensure!(
        unsafe { GetWindowThreadProcessId(hwnd, None) } == unsafe { GetCurrentThreadId() },
        "预览窗口线程不匹配"
    );
    Ok(hwnd)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PopupFrame {
    Overlay,
    Menu,
    Notification { rounded: bool },
}

/// All mutations run on the owning UI thread, outside GPUI borrows.
pub(crate) fn configure_overlay(handle: isize) -> Result<()> {
    configure_popup(handle, PopupFrame::Overlay).map(|_| ())
}

/// Request the Win11 frame on the actual HWND. Older DWM versions reject the
/// corner attribute; keep the full transparent shadow gutter in that case.
pub(crate) fn configure_notification(handle: isize, corner: NotificationCorner) -> Result<bool> {
    let frame = match corner {
        NotificationCorner::System => PopupFrame::Notification { rounded: true },
        NotificationCorner::Off => PopupFrame::Notification { rounded: false },
        NotificationCorner::Card => PopupFrame::Overlay,
    };
    configure_popup(handle, frame)
}

fn configure_popup(handle: isize, decoration: PopupFrame) -> Result<bool> {
    let hwnd = checked_window(handle)?;
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let ex =
            (ex | (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW).0 as isize) & !(WS_EX_APPWINDOW.0 as isize);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex);
        ensure!(
            GetWindowLongPtrW(hwnd, GWL_EXSTYLE) == ex,
            "无法设置预览窗口扩展样式"
        );
        // Per-window subclassing never changes main/settings framing.
        ensure!(
            SetWindowSubclass(hwnd, Some(preview_proc), 2, 0).as_bool(),
            "无法设置预览窗口消息处理"
        );
        // DWM needs a frame for the outer shadow. The subclass keeps it all client area.
        let corners = match decoration {
            PopupFrame::Overlay | PopupFrame::Notification { rounded: false } => DWMWCP_DONOTROUND,
            PopupFrame::Menu => DWMWCP_ROUNDSMALL,
            PopupFrame::Notification { rounded: true } => DWMWCP_ROUND,
        };
        let supports_corners = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corners as *const _ as *const _,
            size_of_val(&corners) as u32,
        )
        .is_ok();
        let framed = match decoration {
            PopupFrame::Overlay => false,
            PopupFrame::Menu => true,
            PopupFrame::Notification { .. } => supports_corners,
        };
        let (frame, nc_policy) = if framed {
            (WS_THICKFRAME.0 as isize, DWMNCRP_ENABLED)
        } else {
            (0, DWMNCRP_DISABLED)
        };
        let style = (GetWindowLongPtrW(hwnd, GWL_STYLE) & WS_VISIBLE.0 as isize)
            | (WS_POPUP | WS_CLIPSIBLINGS).0 as isize
            | frame;
        SetWindowLongPtrW(hwnd, GWL_STYLE, style);
        ensure!(
            GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 == style as u32,
            "无法移除预览窗口边框: requested={style:#x}, actual={:#x}",
            GetWindowLongPtrW(hwnd, GWL_STYLE)
        );
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_POLICY,
            &nc_policy as *const _ as *const _,
            size_of_val(&nc_policy) as u32,
        )?;
        if framed {
            // GPUI hides borders on popups. Use the real system stroke only
            // for notifications, not menu panels with their own chrome.
            let border = if decoration == PopupFrame::Menu {
                DWMWA_COLOR_NONE
            } else {
                DWMWA_COLOR_DEFAULT
            };
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                &border as *const _ as *const _,
                size_of_val(&border) as u32,
            );
        }
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        )?;
        if framed {
            let margins = MARGINS {
                cxLeftWidth: 1,
                cxRightWidth: 1,
                cyTopHeight: 1,
                cyBottomHeight: 1,
            };
            if let Err(error) = DwmExtendFrameIntoClientArea(hwnd, &margins) {
                tracing::warn!(%error, "failed to extend DWM popup frame");
            }
        }
        Ok(framed)
    }
}

/// Keep the full menu client area and stack the nonactivating popup above its owner.
pub(crate) fn prepare_menu(handle: isize, owner: Option<isize>) -> Result<()> {
    configure_popup(handle, PopupFrame::Menu)?;
    if let Some(owner) = owner {
        let hwnd = checked_window(handle)?;
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, owner);
            ensure!(
                GetWindowLongPtrW(hwnd, GWLP_HWNDPARENT) == owner,
                "无法关联菜单的父窗口"
            );
        }
    }
    Ok(())
}

/// Hide a visible window from the taskbar without blocking later activation.
pub(crate) fn hide_from_taskbar(handle: isize) -> Result<()> {
    let hwnd = checked_window(handle)?;
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let ex = (ex | WS_EX_TOOLWINDOW.0 as isize) & !(WS_EX_APPWINDOW.0 as isize);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex);
        // Tool windows otherwise get the small corner radius on Windows 11.
        // Older Windows ignores this hint.
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &DWMWCP_ROUND as *const _ as *const _,
            size_of_val(&DWMWCP_ROUND) as u32,
        );
        SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
        )?;
    }
    Ok(())
}

pub(crate) fn set_bounds(handle: isize, bounds: Bounds<Pixels>, scale: f32) -> Result<()> {
    set_client_bounds(handle, bounds, scale, Some(HWND_TOPMOST))
}

impl PreviewGeometry {
    /// Unlike a passive popup, a reader keeps its own level and activation state.
    pub(crate) fn set_detail_bounds(&self, handle: isize, bounds: Bounds<Pixels>) -> Result<()> {
        set_client_bounds(handle, bounds, self.scale_factor, None)
    }
}

/// Set the physical CLIENT rectangle, correcting once after a synchronous DPI change.
fn set_client_bounds(
    handle: isize,
    bounds: Bounds<Pixels>,
    scale: f32,
    after: Option<HWND>,
) -> Result<()> {
    ensure!(scale.is_finite() && scale > 0., "预览缩放比例无效");
    let hwnd = checked_window(handle)?;
    let flags = if after.is_some() {
        SWP_NOACTIVATE
    } else {
        SWP_NOACTIVATE | SWP_NOZORDER
    };
    let x = (f32::from(bounds.origin.x) * scale).round() as i32;
    let y = (f32::from(bounds.origin.y) * scale).round() as i32;
    let width = (f32::from(bounds.size.width) * scale).round().max(1.) as i32;
    let height = (f32::from(bounds.size.height) * scale).round().max(1.) as i32;
    for _ in 0..2 {
        let client = client_rect(hwnd)?;
        if client.left == x
            && client.top == y
            && client.right - client.left == width
            && client.bottom - client.top == height
        {
            break;
        }
        let mut outer = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut outer) }?;
        unsafe {
            SetWindowPos(
                hwnd,
                after,
                x - (client.left - outer.left),
                y - (client.top - outer.top),
                width + (outer.right - outer.left) - (client.right - client.left),
                height + (outer.bottom - outer.top) - (client.bottom - client.top),
                flags,
            )
        }?;
    }
    Ok(())
}

/// The outer origin includes any DWM frame adjustment already made by set_bounds.
pub(crate) struct NotificationMotion {
    handle: isize,
    origin: (i32, i32),
}

impl NotificationMotion {
    pub(crate) fn new(handle: isize) -> Result<Self> {
        let origin = clipboard_platform::external_drag::window_screen_origin(handle)?;
        Ok(Self { handle, origin })
    }

    pub(crate) fn apply(&self, dx: i32, dy: i32, opacity: f32) -> Result<()> {
        let hwnd = checked_window(self.handle)?;
        let alpha = (opacity * 255.).round() as u8;
        unsafe {
            SetWindowPos(
                hwnd,
                None,
                self.origin.0 + dx,
                self.origin.1 + dy,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
            )?;
            SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA)?;
        }
        Ok(())
    }
}

unsafe extern "system" fn preview_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            // Use the overlay's actual input policy, not its frame or menu style.
            WM_NCHITTEST
                if GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TRANSPARENT.0 as isize != 0 =>
            {
                LRESULT(HTTRANSPARENT as isize)
            }
            WM_NCHITTEST => LRESULT(HTCLIENT as isize),
            WM_NCCALCSIZE if w.0 != 0 && l.0 != 0 => {
                let params = l.0 as *mut NCCALCSIZE_PARAMS;
                let rect = std::ptr::addr_of_mut!((*params).rgrc[0]);
                let bounds = rect.read();
                DefSubclassProc(hwnd, msg, w, l);
                rect.write(bounds);
                LRESULT(0)
            }
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(hwnd, Some(preview_proc), id);
                DefSubclassProc(hwnd, msg, w, l)
            }
            _ => DefSubclassProc(hwnd, msg, w, l),
        }
    }
}
