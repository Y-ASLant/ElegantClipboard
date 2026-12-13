//! Preview geometry uses one source-monitor coordinate space, never a popup's stale DPI.
use anyhow::{Context, Result, ensure};
use gpui_kit::{Bounds, DisplayId, Pixels, Window, point, px, size};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::{
        Dwm::{
            DWMNCRP_DISABLED, DWMNCRP_ENABLED, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE,
            DWMWA_NCRENDERING_POLICY, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
            DWMWCP_ROUND, DWMWCP_ROUNDSMALL, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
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
            IsWindow, MA_NOACTIVATE, NCCALCSIZE_PARAMS, SWP_FRAMECHANGED, SWP_NOACTIVATE,
            SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos,
            WM_MOUSEACTIVATE, WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST, WS_CLIPSIBLINGS,
            WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP, WS_THICKFRAME,
            WS_VISIBLE,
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

/// All mutations run on the owning UI thread, outside GPUI borrows.
pub(crate) fn configure_overlay(handle: isize) -> Result<()> {
    configure_popup(handle, false)
}

fn configure_popup(handle: isize, menu: bool) -> Result<()> {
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
            SetWindowSubclass(hwnd, Some(preview_proc), 2, usize::from(menu)).as_bool(),
            "无法设置预览窗口消息处理"
        );
        // DWM needs a frame for the outer shadow. The subclass keeps it all client area.
        let (frame, nc_policy, corners) = if menu {
            (WS_THICKFRAME.0 as isize, DWMNCRP_ENABLED, DWMWCP_ROUNDSMALL)
        } else {
            (0, DWMNCRP_DISABLED, DWMWCP_DONOTROUND)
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
        // Border color and corner preferences are Windows 11 hints.
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corners as *const _ as *const _,
            size_of_val(&corners) as u32,
        );
        if menu {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                &DWMWA_COLOR_NONE as *const _ as *const _,
                size_of_val(&DWMWA_COLOR_NONE) as u32,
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
        if menu {
            let margins = MARGINS {
                cxLeftWidth: 1,
                cxRightWidth: 1,
                cyTopHeight: 1,
                cyBottomHeight: 1,
            };
            if let Err(error) = DwmExtendFrameIntoClientArea(hwnd, &margins) {
                tracing::warn!(%error, "failed to extend DWM menu frame");
            }
        }
    }
    Ok(())
}

/// Keep the full menu client area and stack the nonactivating popup above its owner.
pub(crate) fn prepare_menu(handle: isize, owner: Option<isize>) -> Result<()> {
    configure_popup(handle, true)?;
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

/// Set the physical CLIENT rectangle, correcting once after a synchronous DPI change.
pub(crate) fn set_bounds(handle: isize, bounds: Bounds<Pixels>, scale: f32) -> Result<()> {
    ensure!(scale.is_finite() && scale > 0., "预览缩放比例无效");
    let hwnd = checked_window(handle)?;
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
                Some(HWND_TOPMOST),
                x - (client.left - outer.left),
                y - (client.top - outer.top),
                width + (outer.right - outer.left) - (client.right - client.left),
                height + (outer.bottom - outer.top) - (client.bottom - client.top),
                SWP_NOACTIVATE,
            )
        }?;
    }
    Ok(())
}

unsafe extern "system" fn preview_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    menu: usize,
) -> LRESULT {
    unsafe {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            // WS_THICKFRAME is only for composition, not an interactive resize border.
            WM_NCHITTEST if menu != 0 => LRESULT(HTCLIENT as isize),
            WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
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
