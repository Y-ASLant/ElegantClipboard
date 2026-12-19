//! GPUI shell appearance and shared effect state, independent of native window setup.

use clipboard_core::preferences::{WindowEffect, WindowEffectPreference};
use gpui_kit::base::{Root, RootPlugin};
use gpui_kit::{
    App, Context, Div, Global, Hsla, IntoElement, Render, Stateful, StyleRefinement, Window, div,
    prelude::*, transparent_black,
};

#[derive(Clone, Copy, Default)]
pub(crate) struct WindowEffectSetting(pub(crate) WindowEffectPreference);

impl Global for WindowEffectSetting {}

/// 保存已由平台能力解析的实际效果；用户请求值仍留在视图和 SQLite 中。
pub(crate) fn record(preference: WindowEffectPreference, effect: WindowEffect, cx: &mut App) {
    let resolved = WindowEffectPreference {
        effect,
        ..preference
    };
    if active(cx) == resolved {
        return;
    }
    cx.set_global(WindowEffectSetting(resolved));
    crate::design_system::apply(cx);
}

pub(crate) fn active(cx: &App) -> WindowEffectPreference {
    cx.try_global::<WindowEffectSetting>()
        .map_or_else(WindowEffectPreference::default, |setting| setting.0)
}

/// Drag-time density preview: updates shell tint without rewriting control tokens.
pub(crate) fn preview_opacity(opacity: u8, cx: &mut App) {
    let current = active(cx);
    if current.effect == WindowEffect::Opaque || current.opacity == opacity {
        return;
    }
    cx.set_global(WindowEffectSetting(WindowEffectPreference {
        opacity,
        ..current
    }));
    crate::design_system::apply(cx);
}

/// 在应用初始化之后注册，晚于 gpui-component 的 `WindowState`。
///
/// GPUI 的直接混合状态是 `SrcBlendAlpha = ONE, DestBlendAlpha = ONE`，即 **alpha
/// 加法累积**：任何一层不透明 quad 一旦落笔，整个客户区的 alpha 就被钉死成 1，
/// 之后无论叠多少半透明层都救不回来。gpui-component 的 `WindowState::style` 恰恰
/// 给根 div 刷了一层不透明 `theme().tokens.background`，表现就是「边框透出背板、
/// 内容区纯黑」——DComp 只看到 alpha=1。
///
/// 根插件按注册顺序依次 `refine`，后注册者覆盖先注册者，所以这里在效果开启时把根背景
/// 改写为**全透明**：GPUI 的 `paint_quad` 会直接跳过透明背景，alpha 不再被钉死。
struct MaterialRootPlugin;

impl Render for MaterialRootPlugin {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl RootPlugin for MaterialRootPlugin {
    fn style(&self, surface: &mut Stateful<Div>, _: &mut Window, cx: &mut App) {
        if active(cx).effect == WindowEffect::Opaque {
            return;
        }
        surface
            .style()
            .refine(&StyleRefinement::default().bg(transparent_black()));
    }
}

/// 注册根插件。必须在 `gpui_kit::init` 之后调用才有覆盖 `WindowState` 的资格，
/// 且只影响之后创建的窗口。
pub(crate) fn register_root_plugin(cx: &mut App) {
    Root::register_plugin::<MaterialRootPlugin>(cx, |_, _| MaterialRootPlugin);
}

/// DWM material already carries the theme-matched tint. Keep the app's
/// full-window veil strong enough for readable content while leaving the
/// Windows 11 backdrop visible. The slider maps 0..100 into this budget.
const MATERIAL_SHELL_MAX_ALPHA: f32 = 0.32;

/// The shell owns the base tint; lightweight container surfaces are projected by the theme.
pub(crate) fn shell_background(base: Hsla, preference: WindowEffectPreference) -> Hsla {
    if preference.effect == WindowEffect::Opaque {
        return base;
    }
    Hsla {
        a: f32::from(preference.opacity) / 100.0 * MATERIAL_SHELL_MAX_ALPHA,
        ..base
    }
}

#[cfg(test)]
mod tests {
    use super::{MATERIAL_SHELL_MAX_ALPHA, shell_background};
    use clipboard_core::preferences::{WindowEffect, WindowEffectPreference};
    use gpui_kit::Hsla;

    #[test]
    fn material_shell_veil_stays_within_the_backdrop_budget() {
        let base = Hsla {
            h: 0.,
            s: 0.,
            l: 0.1,
            a: 1.,
        };
        let opaque = shell_background(
            base,
            WindowEffectPreference {
                effect: WindowEffect::Opaque,
                opacity: 72,
            },
        );
        assert_eq!(opaque.a, 1.);
        let material = shell_background(
            base,
            WindowEffectPreference {
                effect: WindowEffect::Mica,
                opacity: 100,
            },
        );
        assert_eq!(material.a, MATERIAL_SHELL_MAX_ALPHA);
        let standard = shell_background(
            base,
            WindowEffectPreference {
                effect: WindowEffect::Mica,
                opacity: 72,
            },
        );
        assert!((standard.a - 0.2304).abs() < f32::EPSILON);
        let clear = shell_background(
            base,
            WindowEffectPreference {
                effect: WindowEffect::Frosted,
                opacity: 0,
            },
        );
        assert_eq!(clear.a, 0.);
    }
}
