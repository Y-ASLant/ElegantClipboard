//! Windows 系统背板：亚克力（Acrylic）与云母（Mica）。
//!
//! 显式 DWM 系统背板覆盖整个窗口；保留缩放边框，不接管 WM_NCCALCSIZE，也不修改系统圆角策略。
//! 主窗口的系统标题栏样式由 `suppress_system_caption` 单独去掉，与材质无关；设置/编辑窗口保留 Kit TitleBar。
//! 客户区由 GPUI 透明交换链与应用外壳染色共同绘制。
//!
//! 此模块只配置原生背板；组件表面由 design_system 按材质状态统一投影。
//! 窗口仅绘制一次底色；控件使用材质中性色，浮层与带阴影的选中面保留独立实底。
//!
//! 生效值通过 Global 广播：主窗口和设置窗口在创建时套用，
//! 偏好保存成功后推送给已打开的 Root 窗口；预览与拖拽浮层始终透明。

use ::windows::Win32::Foundation::HWND;
use ::windows::Win32::Graphics::Dwm::{
    DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWINDOWATTRIBUTE, DwmSetWindowAttribute,
};
use ::windows::core::BOOL;
use clipboard_core::preferences::{WindowEffect, WindowEffectPreference};
use clipboard_platform::window_effect::{WindowEffectBackend, WindowEffectCapabilities};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{App, Window, WindowBackgroundAppearance};

/// Resolve native capabilities before the first GPUI frame, then configure the window.
pub(crate) fn init_window_effect(
    preference: WindowEffectPreference,
    window: &mut Window,
    cx: &mut App,
) {
    let backend = WindowEffectCapabilities::current().resolve(preference.effect);
    let actual = if apply(backend, window, false).is_ok() {
        backend.effect()
    } else {
        fallback_to_opaque(window, cx)
    };
    crate::window_effect::record(preference, actual, cx);
}

/// Root windows share a theme. Commit a material only if every window accepted it.
pub(crate) fn apply_to_open_windows(
    effect: WindowEffect,
    window: &mut Window,
    cx: &mut App,
) -> WindowEffect {
    let backend = WindowEffectCapabilities::current().resolve(effect);
    let transparent_target_ready = crate::window_effect::active(cx).effect != WindowEffect::Opaque;
    if !apply_all(backend, window, cx, transparent_target_ready)
        && backend != WindowEffectBackend::Opaque
    {
        return fallback_to_opaque(window, cx);
    }
    backend.effect()
}

fn fallback_to_opaque(window: &mut Window, cx: &mut App) -> WindowEffect {
    // Clear even windows already updated before another HWND failed.
    let _ = apply_all(WindowEffectBackend::Opaque, window, cx, false);
    cx.refresh_windows();
    WindowEffect::Opaque
}

fn apply_all(
    backend: WindowEffectBackend,
    window: &Window,
    cx: &mut App,
    transparent_target_ready: bool,
) -> bool {
    let mut all_applied = apply(backend, window, transparent_target_ready).is_ok();
    let current = window.window_handle().window_id();
    for handle in cx.windows() {
        if handle.window_id() == current || handle.downcast::<gpui_kit::base::Root>().is_none() {
            continue;
        }
        let updated = handle.update(cx, |_, window, _| {
            apply(backend, window, transparent_target_ready)
        });
        all_applied &= updated.flatten().is_ok();
    }
    all_applied
}

/// Match the OS material palette to the app theme, without touching frame geometry.
pub(crate) fn sync_theme(window: &Window, cx: &mut App) {
    if !WindowEffectCapabilities::current().supports_system_backdrop() {
        return;
    }
    let dark = BOOL::from(cx.theme().is_dark());
    let apply = |window: &Window| {
        if let Some(hwnd) = super::window::window_hwnd(window) {
            // SAFETY: This attribute takes a BOOL, live for the duration of the call.
            if let Err(error) = unsafe { set_attribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark) }
            {
                tracing::warn!(%error, "failed to match native material to app theme");
            }
        }
    };
    apply(window);
    let current = window.window_handle().window_id();
    for handle in cx.windows() {
        if handle.window_id() != current && handle.downcast::<gpui_kit::base::Root>().is_some() {
            let _ = handle.update(cx, |_, window, _| apply(window));
        }
    }
}

fn apply(
    backend: WindowEffectBackend,
    window: &Window,
    transparent_target_ready: bool,
) -> anyhow::Result<()> {
    let backdrop = match backend {
        WindowEffectBackend::Opaque => {
            // Opaque clears the GPUI render target even if DWM cleanup fails.
            window.set_background_appearance(WindowBackgroundAppearance::Opaque);
            if !WindowEffectCapabilities::current().supports_system_backdrop() {
                return Ok(());
            }
            DWMSBT_NONE
        }
        WindowEffectBackend::LegacyAcrylic | WindowEffectBackend::NativeBlur => {
            window.set_background_appearance(WindowBackgroundAppearance::Blurred);
            return Ok(());
        }
        WindowEffectBackend::Acrylic => DWMSBT_TRANSIENTWINDOW,
        WindowEffectBackend::Mica => DWMSBT_MAINWINDOW,
    };
    let hwnd = super::window::window_hwnd(window)
        .ok_or_else(|| anyhow::anyhow!("Missing HWND for {backend:?}"))?;
    if backend != WindowEffectBackend::Opaque && !transparent_target_ready {
        // GPUI 0.3 Transparent installs a WCA accent. MicaBackdrop clears the
        // render target to transparent and also requests Mica without reporting
        // errors. Always finish with our checked write, including for Mica.
        window.set_background_appearance(WindowBackgroundAppearance::Opaque);
        window.set_background_appearance(WindowBackgroundAppearance::MicaBackdrop);
    }
    // SAFETY: The live HWND receives a DWM_SYSTEMBACKDROP_TYPE for this attribute.
    unsafe { set_attribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &backdrop) }.inspect_err(
        |error| tracing::error!(?backend, %error, "failed to apply DWM background material"),
    )?;
    tracing::debug!(?backend, "applied DWM background material");
    Ok(())
}

/// Main clipboard window only: never show system caption/min/max/close.
/// Keeps `WS_THICKFRAME` for edge resize and DWM shadow. Settings/editor keep Kit TitleBar.
pub(crate) fn suppress_system_caption(window: &Window) {
    let Some(hwnd) = super::window::window_hwnd(window) else {
        return;
    };
    if let Err(error) = suppress_system_caption_hwnd(hwnd) {
        tracing::warn!(%error, "failed to suppress main window system caption");
    }
}

fn suppress_system_caption_hwnd(hwnd: HWND) -> ::windows::core::Result<()> {
    use ::windows::Win32::UI::Controls::{
        SetWindowThemeAttribute, WTA_NONCLIENT, WTA_OPTIONS, WTNCA_NODRAWCAPTION, WTNCA_NODRAWICON,
        WTNCA_NOSYSMENU,
    };
    use ::windows::Win32::UI::WindowsAndMessaging::{
        GWL_STYLE, GetWindowLongPtrW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos, WS_CAPTION, WS_MAXIMIZEBOX, WS_MINIMIZEBOX,
        WS_SYSMENU,
    };
    let buttons = (WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0) as isize;
    let mask = WTNCA_NODRAWCAPTION | WTNCA_NODRAWICON | WTNCA_NOSYSMENU;
    let options = WTA_OPTIONS {
        dwFlags: mask,
        dwMask: mask,
    };
    unsafe {
        let current = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let style = current & !buttons;
        if style != current {
            SetWindowLongPtrW(hwnd, GWL_STYLE, style);
            if GetWindowLongPtrW(hwnd, GWL_STYLE) != style {
                return Err(::windows::core::Error::from_thread());
            }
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
        SetWindowThemeAttribute(
            hwnd,
            WTA_NONCLIENT,
            (&options as *const WTA_OPTIONS).cast(),
            std::mem::size_of::<WTA_OPTIONS>() as u32,
        )?;
    }
    Ok(())
}

/// # Safety
///
/// `value` 在调用期间必须保持存活，且属性参数要求的布局与 `T` 一致。
unsafe fn set_attribute<T>(
    hwnd: HWND,
    attribute: DWMWINDOWATTRIBUTE,
    value: &T,
) -> ::windows::core::Result<()> {
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            attribute,
            (value as *const T).cast(),
            std::mem::size_of::<T>() as u32,
        )
    }
}
