use super::*;
use gpui_kit::assets::IconName as KitIcon;
use gpui_kit::component::Size;

pub(super) fn settings_stack() -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(visual::SPACE_4))
        .text_size(px(visual::TEXT_BODY))
        .font_normal()
        .line_height(relative(1.5))
        .whitespace_normal()
}

/// Onboarding switches share the history panel's compact row geometry.
pub(super) fn settings_toggle<T: Styled>(cx: &App, control: T) -> T {
    control
        .min_h(px(visual::CONTROL_HEIGHT))
        .py(px(visual::TOGGLE_PADDING_Y))
        .text_size(px(visual::TEXT_BODY))
        .font_family(crate::design_system::ui_font_family(cx))
        .font_normal()
        .line_height(relative(1.5))
        .whitespace_normal()
}

pub(super) fn settings_description(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .w_full()
        .min_w_0()
        .text_size(px(visual::TEXT_SMALL))
        .font_normal()
        .line_height(relative(1.5))
        .text_color(cx.theme().muted_foreground)
        .whitespace_normal()
        .child(text.into())
}

/// 设置各 section 共用的开场：升级 owner 弱引用并读取主窗口状态。
/// 返回 `None` 表示主窗口实体已释放，调用方应给出各自的占位元素。
pub(super) fn owner_state<'a>(
    owner: &WeakEntity<ClipboardView>,
    cx: &'a App,
) -> Option<&'a ClipboardView> {
    Some(owner.upgrade()?.read(cx))
}

// Kit inputs scale in rem while segmented tabs also use rem metrics. Keep the
// frame independent of the UI font size without resizing text, icons or popup rows.
pub(super) fn form_control<T: Styled + Sizable>(control: T, size: Size) -> T {
    control.with_size(size).h(px(visual::CONTROL_HEIGHT))
}

fn segmented_height(size: Size) -> Pixels {
    if matches!(size, Size::Large) {
        px(visual::CONTROL_HEIGHT_LARGE)
    } else {
        px(visual::CONTROL_HEIGHT)
    }
}

fn segmented_choice_with<T: Copy + PartialEq + 'static, const N: usize>(
    id: impl Into<ElementId>,
    choices: [(T, &'static str, Option<KitIcon>, bool); N],
    current: T,
    disabled: bool,
    size: Size,
    cx: &App,
    apply: impl Fn(T, &mut App) + 'static,
) -> TabBar {
    let font_family = crate::design_system::ui_font_family(cx);
    let selected = choices.iter().position(|&(value, ..)| value == current);
    let values = choices.map(|(value, ..)| value);
    let height = segmented_height(size);
    TabBar::new(id)
        .with_size(size)
        .h(height)
        .w_full()
        .min_w_0()
        .segmented()
        .last_empty_space(div().w_0())
        // An existing custom radius may not match any preset.
        .when_some(selected, |bar, index| bar.selected_index(index))
        .on_click(move |&index, _, cx| {
            if Some(index) != selected {
                apply(values[index], cx);
            }
        })
        .children(choices.map(|(_, label, icon, unavailable)| {
            let tab = Tab::new()
                .h(height)
                .text_size(px(visual::TEXT_BODY))
                .font_family(font_family.clone())
                .aria_label(label)
                .disabled(disabled || unavailable)
                .flex_1();
            // Tab::icon is icon-only; keep the label and icon inside the same indicator.
            match icon {
                Some(icon) => tab.child(
                    h_flex()
                        .gap_1p5()
                        .child(Icon::new(icon).small())
                        .child(label),
                ),
                None => tab.label(label),
            }
        }))
}

pub(super) fn segmented_choice<T: Copy + PartialEq + 'static, const N: usize>(
    id: impl Into<ElementId>,
    choices: [(T, &'static str, Option<KitIcon>, bool); N],
    current: T,
    disabled: bool,
    cx: &App,
    apply: impl Fn(T, &mut App) + 'static,
) -> TabBar {
    segmented_choice_with(id, choices, current, disabled, Size::Medium, cx, apply)
}

/// 枚举选择 TabBar 的统一构建。`choices` 与 `labels` 等长且顺序一致；
/// 点击时重新读取 `current_of`，值确实变化后才调用 `apply` 保存。
#[allow(clippy::too_many_arguments)]
pub(super) fn choice_tabs<T, const N: usize>(
    id: &'static str,
    owner: &WeakEntity<ClipboardView>,
    choices: [T; N],
    labels: [&'static str; N],
    current: T,
    disabled: bool,
    size: Size,
    current_of: impl Fn(&ClipboardView) -> T + 'static,
    apply: impl Fn(&mut ClipboardView, T, &mut Context<ClipboardView>) + 'static,
    cx: &App,
) -> TabBar
where
    T: Copy + PartialEq + 'static,
{
    let owner = owner.clone();
    segmented_choice_with(
        id,
        std::array::from_fn::<_, N, _>(|i| (choices[i], labels[i], None, false)),
        current,
        disabled,
        size,
        cx,
        move |value, cx| {
            let _ = owner.update(cx, |owner, cx| {
                if current_of(owner) != value {
                    apply(owner, value, cx);
                }
            });
        },
    )
}
