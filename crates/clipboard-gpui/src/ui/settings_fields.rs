use super::settings_common::owner_state;
use super::*;
use gpui_kit::base::RadioGroup as ChoiceGroup;
use gpui_kit::component::{
    radio::Radio,
    setting::{AnySettingField, RenderOptions, SettingField, SettingItem},
};

pub(super) type SettingLabel = (&'static str, &'static str);

impl SettingsWindowView {
    pub(super) fn setting(
        &self,
        (zh, en): SettingLabel,
        field: impl AnySettingField + 'static,
    ) -> SettingItem {
        SettingItem::new(tr(self.language, zh, en), field).keywords([tr(self.language, en, zh)])
    }

    pub(super) fn setting_action<E: IntoElement>(
        &self,
        (zh, en): SettingLabel,
        render: impl Fn(&RenderOptions, &mut Window, &mut App) -> E + 'static,
    ) -> SettingItem {
        SettingItem::render(move |options, window, cx| {
            settings_actions().child(render(options, window, cx))
        })
        .keywords([zh, en])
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

/// A row of actions only as tall and wide as its buttons. Do not stretch it:
/// a full-width `justify_end` row leaves a blank panel beside each button.
pub(super) fn settings_actions() -> Div {
    div().flex().flex_wrap().items_center().gap_2()
}

pub(super) fn choice_field<T: Copy + PartialEq + 'static, const N: usize>(
    choices: [(T, &'static str); N],
    current: T,
    apply: impl Fn(T, &mut App) + 'static,
) -> SettingField<SharedString> {
    radio_field(
        choices.map(|(value, label)| (value, label, false)),
        current,
        apply,
    )
}

pub(super) fn radio_field<T: Copy + PartialEq + 'static, const N: usize>(
    choices: [(T, &'static str, bool); N],
    current: T,
    apply: impl Fn(T, &mut App) + 'static,
) -> SettingField<SharedString> {
    let apply = Rc::new(apply);
    let selected = choices.iter().position(|(value, ..)| *value == current);
    SettingField::render(move |options, _, _| {
        let apply = apply.clone();
        let size = options.size();
        let disabled = options.is_disabled();
        let page = options.page_ix();
        let group = options.group_ix();
        let item = options.item_ix();
        // One stable row. Measuring then switching axis calls refresh every frame:
        // the measured width depends on the axis just chosen, so the row jitters.
        ChoiceGroup::new(SharedString::from(format!(
            "settings-choice-{page}-{group}-{item}"
        )))
        .axis(Axis::Horizontal)
        .child(
            h_flex().flex_wrap().items_center().gap_3().children(
                choices
                    .into_iter()
                    .enumerate()
                    .map(|(index, (value, label, option_disabled))| {
                        let apply = apply.clone();
                        Radio::new(SharedString::from(format!(
                            "settings-choice-{page}-{group}-{item}-{index}"
                        )))
                        .with_size(size)
                        .label(label)
                        .checked(selected == Some(index))
                        .disabled(disabled || option_disabled)
                        .on_change(move |checked, _, cx| {
                            if *checked && !option_disabled && value != current {
                                apply(value, cx);
                            }
                        })
                    }),
            ),
        )
    })
}

pub(super) fn add_setting_keywords(mut item: SettingItem, terms: &[&'static str]) -> SettingItem {
    let keywords = match &mut item {
        SettingItem::Item { keywords, .. } | SettingItem::Element { keywords, .. } => keywords,
    };
    keywords.extend(terms.iter().copied().map(SharedString::from));
    item
}
