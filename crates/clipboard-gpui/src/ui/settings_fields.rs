use super::settings_common::{form_control, owner_state, segmented_choice};
use super::*;
use gpui_kit::assets::IconName as KitIcon;
use gpui_kit::component::{
    Size,
    form::{Field, Form},
    setting::{AnySettingField, RenderOptions, SettingField, SettingItem},
};

pub(super) type SettingLabel = (&'static str, &'static str);

pub(super) const PROXY_URL_EXAMPLE: &str = "http://127.0.0.1:7890";

impl SettingsWindowView {
    pub(super) fn setting(
        &self,
        (zh, en): SettingLabel,
        field: impl AnySettingField + 'static,
    ) -> SettingItem {
        SettingItem::new(tr(self.language, zh, en), field).keywords([tr(self.language, en, zh)])
    }

    pub(super) fn owner_switch(
        &self,
        get: impl Fn(&ClipboardView) -> bool + 'static,
        apply: impl Fn(&mut ClipboardView, bool, &mut Context<ClipboardView>) + 'static,
    ) -> SettingField<bool> {
        let owner = self.owner.clone();
        SettingField::switch(
            move |cx| owner_state(&owner, cx).is_some_and(&get),
            self.update_owner(apply),
        )
    }

    pub(super) fn update_owner<T: 'static>(
        &self,
        apply: impl Fn(&mut ClipboardView, T, &mut Context<ClipboardView>) + 'static,
    ) -> impl Fn(T, &mut App) + 'static {
        let owner = self.owner.clone();
        move |value, cx| {
            let _ = owner.update(cx, |owner, cx| apply(owner, value, cx));
        }
    }
}

pub(super) fn settings_actions() -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(visual::SPACE_2))
}

/// Measure inside the resizable sidebar's content pane without fixing the
/// height: wrapped buttons and stacked labels must grow with their content.
pub(super) fn responsive_row(
    id: &'static str,
    row: Div,
    full_width: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> (Div, bool) {
    let state = window.use_keyed_state(id, cx, |_, _| true);
    let compact = *state.read(cx);
    let row = row.w_full().on_prepaint(move |bounds, window, _| {
        let next = bounds.size.width < full_width;
        if next != compact {
            window.on_next_frame(move |_, cx| {
                state.update(cx, |compact, cx| {
                    *compact = next;
                    cx.notify();
                });
            });
        }
    });
    (row, compact)
}

pub(super) fn settings_primary_button(id: &'static str, disabled: bool, cx: &App) -> Button {
    Button::new(id)
        .primary()
        .disabled(disabled)
        .when(disabled, |button| {
            button
                .bg(cx.theme().primary.opacity(0.1))
                .border_color(transparent_black())
                .text_color(cx.theme().accent_foreground.opacity(0.65))
        })
}

pub(super) const MIN_COLUMN_WIDTH: Pixels = px(300.);

// Use the space inside the group, not Kit's 480 px page breakpoint. The
// percentage keeps a third column from fitting even in a maximized window.
fn paired_column<T: Styled>(item: T) -> T {
    item.flex_1()
        .flex_basis(relative(0.4))
        .min_w(MIN_COLUMN_WIDTH)
        // A tile's grid height (100%) would span every wrapped row.
        .h_auto()
        .self_stretch()
}

pub(super) fn paired_columns<T: Styled + IntoElement>(items: impl IntoIterator<Item = T>) -> Div {
    div()
        .flex()
        .flex_wrap()
        .w_full()
        .gap_2()
        .children(items.into_iter().map(paired_column))
}

pub(super) fn settings_field() -> Field {
    paired_column(Field::new())
}

pub(super) fn label_with_tooltip(
    title: &'static str,
    cx: &App,
    build: impl Fn(&mut Window, &mut App) -> AnyView + 'static,
) -> Stateful<Div> {
    h_flex()
        .id(title)
        .items_center()
        .gap_1()
        .child(title)
        .child(
            Icon::new(KitIcon::Info)
                .xsmall()
                .flex_none()
                .text_color(cx.theme().muted_foreground),
        )
        .when(!GlobalState::is_in_deferred_context(cx), |label| {
            label.tooltip(build)
        })
}

pub(super) fn settings_form(options: &RenderOptions) -> Form {
    Form::vertical()
        .flex()
        .flex_row()
        .flex_wrap()
        .with_size(options.size())
        .min_w_0()
        .gap_x_4()
        .gap_y_3()
}

pub(super) fn multi_toggle<const N: usize>(
    id: &'static str,
    options: [(KitIcon, &'static str, bool, bool); N],
    size: Size,
    apply: impl Fn(usize, bool, &mut App) + 'static,
) -> ToggleGroup {
    let current = options.map(|(_, _, checked, _)| checked);
    ToggleGroup::new(id)
        .with_size(size)
        .outline()
        .w_full()
        .flex_wrap()
        .children(
            options
                .into_iter()
                .enumerate()
                .map(|(i, (icon, label, checked, disabled))| {
                    form_control(Toggle::new((id, i)), size)
                        .line_height(relative(1.))
                        .icon(Icon::new(icon))
                        .label(label)
                        .gap_1p5()
                        .checked(checked)
                        .disabled(disabled)
                        .flex_1()
                        .min_w_0()
                        .when(N == 6, |item| item.flex_basis(relative(0.29)))
                        .when(N == 5, |item| item.min_w(rems(7.)))
                        .when(N == 4, |item| {
                            item.flex_basis(relative(0.2)).min_w(rems(10.))
                        })
                        .when(disabled, |item| item.opacity(0.55))
                        .when(checked, |item| item.font_semibold())
                }),
        )
        .on_click(move |next, _, cx| {
            if let Some(i) = next.iter().zip(current).position(|(&a, b)| a != b) {
                apply(i, next[i], cx);
            }
        })
}

pub(super) fn segments<T: Copy + PartialEq + 'static, const N: usize>(
    id: &'static str,
    choices: [(T, &'static str); N],
    current: T,
    disabled: bool,
    cx: &App,
    apply: impl Fn(T, &mut App) + 'static,
) -> TabBar {
    segmented_choice(
        id,
        choices.map(|(v, label)| (v, label, None, false)),
        current,
        disabled,
        cx,
        apply,
    )
}

pub(super) fn choice_field<T: Copy + PartialEq + 'static, const N: usize>(
    choices: [(T, &'static str); N],
    current: T,
    apply: impl Fn(T, &mut App) + 'static,
) -> SettingField<SharedString> {
    segment_field(
        choices.map(|(value, label)| (value, label, false)),
        current,
        apply,
    )
}

pub(super) fn segment_field<T: Copy + PartialEq + 'static, const N: usize>(
    choices: [(T, &'static str, bool); N],
    current: T,
    apply: impl Fn(T, &mut App) + 'static,
) -> SettingField<SharedString> {
    let apply = Rc::new(apply);
    SettingField::render(move |options, _, cx| {
        let apply = apply.clone();
        let id = SharedString::from(format!(
            "settings-choice-{}-{}-{}",
            options.page_ix(),
            options.group_ix(),
            options.item_ix(),
        ));
        div()
            .when(options.layout().is_horizontal(), |field| field.w_64())
            .child(segmented_choice(
                id,
                choices.map(|(value, label, disabled)| (value, label, None, disabled)),
                current,
                options.is_disabled(),
                cx,
                move |value, cx| apply(value, cx),
            ))
    })
}

pub(super) fn add_setting_keywords(mut item: SettingItem, terms: &[&'static str]) -> SettingItem {
    let keywords = match &mut item {
        SettingItem::Item { keywords, .. } | SettingItem::Element { keywords, .. } => keywords,
    };
    keywords.extend(terms.iter().copied().map(SharedString::from));
    item
}
