use super::*;
use gpui_kit::base::Popover;

/// 触发器包装：Popover 展开时会对 trigger 调 `Selectable::open(true)`，
/// `Button` 把它画成选中深色。这里截住 open 状态，不再向 Button 传递，
/// 展开期间触发器保持常态。
#[derive(IntoElement)]
struct GroupSelectTrigger {
    button: Button,
    open: bool,
}

impl GroupSelectTrigger {
    fn new(button: Button) -> Self {
        Self {
            button,
            open: false,
        }
    }
}

impl Selectable for GroupSelectTrigger {
    fn selected(mut self, selected: bool) -> Self {
        self.button = self.button.selected(selected);
        self
    }

    fn is_selected(&self) -> bool {
        self.button.is_selected()
    }

    fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    fn is_open(&self) -> bool {
        self.open
    }
}

impl RenderOnce for GroupSelectTrigger {
    fn render(self, window: &mut Window, cx: &mut gpui_kit::App) -> impl IntoElement {
        RenderOnce::render(self.button, window, cx)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GroupChoice {
    Default,
    Existing(i64),
    Create,
    Edit,
    MoveUp,
    MoveDown,
}

#[derive(Clone)]
pub(super) struct GroupOption {
    pub choice: GroupChoice,
    pub title: SharedString,
    /// 操作项的行首图标；分组项为 None。
    pub icon: Option<gpui_kit::assets::IconName>,
}

pub(super) fn group_options(
    groups: &[Group],
    language: LanguagePreference,
    selected: Option<i64>,
) -> Vec<GroupOption> {
    let (default, create, edit, move_up, move_down) = match language {
        LanguagePreference::Chinese => ("默认分组", "新建分组", "编辑分组", "上移分组", "下移分组"),
        LanguagePreference::English => (
            "Default group",
            "New group",
            "Edit group",
            "Move group up",
            "Move group down",
        ),
    };

    // Group snapshots are already ordered by the repository.
    let selected_index = selected.and_then(|id| groups.iter().position(|group| group.id == id));
    let mut options = Vec::with_capacity(groups.len() + 5);
    options.push(GroupOption {
        choice: GroupChoice::Default,
        title: default.into(),
        icon: None,
    });
    options.extend(groups.iter().map(|group| GroupOption {
        choice: GroupChoice::Existing(group.id),
        title: group.name.clone().into(),
        icon: None,
    }));
    options.push(GroupOption {
        choice: GroupChoice::Create,
        title: create.into(),
        icon: Some(gpui_kit::assets::IconName::Plus),
    });
    if let Some(index) = selected_index {
        options.push(GroupOption {
            choice: GroupChoice::Edit,
            title: edit.into(),
            icon: Some(gpui_kit::assets::IconName::Settings),
        });
        if index > 0 {
            options.push(GroupOption {
                choice: GroupChoice::MoveUp,
                title: move_up.into(),
                icon: Some(gpui_kit::assets::IconName::ArrowUp),
            });
        }
        if index + 1 < groups.len() {
            options.push(GroupOption {
                choice: GroupChoice::MoveDown,
                title: move_down.into(),
                icon: Some(gpui_kit::assets::IconName::ArrowDown),
            });
        }
    }
    options
}

const MENU_PADDING: f32 = visual::SPACE_1;
const OPTION_PADDING: f32 = 6.;
const OPTION_GAP: f32 = 6.;

fn group_menu_width(
    options: &[GroupOption],
    selected: GroupChoice,
    trigger_width: Pixels,
    viewport: Pixels,
    rem: Pixels,
    measure: impl Fn(SharedString) -> Pixels,
) -> Pixels {
    let limit = viewport - px(PAGE_PADDING * 2.);
    let padding = px((MENU_PADDING + OPTION_PADDING) * 2.);
    // Kit's xsmall icons are 0.75rem. Only actions and the current group have one.
    let icon = rem * 0.75 + px(OPTION_GAP);
    // TopRight anchoring keeps the right edges together; never letting the menu
    // narrow below the trigger keeps the left edges aligned in the same stroke.
    let mut width = trigger_width.min(limit);
    for option in options {
        let mut row = padding + measure(option.title.clone());
        if option.icon.is_some() || option.choice == selected {
            row += icon;
        }
        width = width.max(row.ceil());
        if width >= limit {
            return limit;
        }
    }
    width
}

impl ClipboardView {
    pub(super) fn render_group_select(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Pixels, impl IntoElement + use<>) {
        let selected = self.history.group_id();
        let title = self
            .groups
            .iter()
            .find(|group| Some(group.id) == selected)
            .map(|group| SharedString::from(group.name.clone()))
            .unwrap_or_else(|| tr(self.language, "默认分组", "Default group").into());
        let width = px(visual::group_select_width(
            f32::from(window.viewport_size().width),
            f32::from(visual::toolbar_text_width(
                title.clone(),
                visual::FILTER_LABEL_SIZE.to_pixels(window.rem_size()),
                window,
                cx,
            )),
        ));
        let owner = cx.entity().downgrade();
        let selected_focus = window
            .use_keyed_state("selected-group-focus", cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let scroll = window
            .use_keyed_state("group-menu-scroll", cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        let open_scroll = scroll.clone();
        let selected_row = self
            .groups
            .iter()
            .position(|group| Some(group.id) == selected)
            .map_or(0, |index| index + 1);
        let trigger = Popover::new("group-menu")
            .anchor(Anchor::TopRight)
            .offset(px(4.))
            .track_focus(&selected_focus)
            .on_open_change(move |open, _, _| {
                if *open {
                    open_scroll.scroll_to_item(selected_row * 2);
                }
            })
            .trigger(GroupSelectTrigger::new(
                Button::new("group-select")
                    .outline()
                    .w_full()
                    .min_w_0()
                    .h(px(visual::CONTROL_HEIGHT))
                    .px(px(visual::SPACE_2))
                    .accessibility_label(title.clone())
                    .tooltip(title.clone())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(visual::FILTER_LABEL_SIZE)
                            .child(title),
                    )
                    .dropdown_caret(true)
                    .disabled(
                        self.group_save_pending
                            || self.group_delete_pending
                            || self.group_reorder_pending,
                    ),
            ))
            .content(move |_, window, cx| {
                let Some(owner) = owner.upgrade() else {
                    return div().into_any_element();
                };
                let view = owner.read(cx);
                let selected = view
                    .history
                    .group_id()
                    .map_or(GroupChoice::Default, GroupChoice::Existing);
                let options = group_options(&view.groups, view.language, view.history.group_id());
                let menu_width = group_menu_width(
                    &options,
                    selected,
                    width,
                    window.viewport_size().width,
                    window.rem_size(),
                    |title| {
                        visual::toolbar_text_width(
                            title,
                            visual::FILTER_LABEL_SIZE.to_pixels(window.rem_size()),
                            window,
                            cx,
                        )
                    },
                );
                let choices: Vec<GroupChoice> =
                    options.iter().map(|option| option.choice).collect();
                let key_owner = owner.downgrade();
                let focus_handles: Vec<_> = options
                    .iter()
                    .enumerate()
                    .map(|(index, option)| {
                        if option.choice == selected {
                            selected_focus.clone()
                        } else {
                            window
                                .use_keyed_state(("group-option-focus", index), cx, |_, cx| {
                                    cx.focus_handle()
                                })
                                .read(cx)
                                .clone()
                        }
                    })
                    .collect();
                let mut rows = div()
                    .id("group-menu-items")
                    .flex()
                    .flex_col()
                    .w_full()
                    .max_h(px(290.))
                    .track_scroll(&scroll)
                    .overflow_y_scroll();
                for (index, option) in options.into_iter().enumerate() {
                    if index > 0 {
                        rows = rows.child(div().flex_none().h(px(2.)));
                    }
                    let owner = owner.downgrade();
                    let choice = option.choice;
                    rows = rows.child(
                        Button::new(("group-option", index))
                            .ghost()
                            .flex_none()
                            .w_full()
                            .h(px(visual::CONTROL_HEIGHT_COMPACT))
                            .justify_start()
                            .px(px(OPTION_PADDING))
                            .track_focus(&focus_handles[index])
                            .accessibility_label(option.title.clone())
                            .tooltip(option.title.clone())
                            .selected(choice == selected)
                            .text_color(cx.theme().foreground)
                            .when(choice == selected, |button| button.bg(cx.theme().accent))
                            .child(
                                h_flex()
                                    .w_full()
                                    .min_w_0()
                                    .gap(px(OPTION_GAP))
                                    .when_some(option.icon, |row, icon| {
                                        row.child(
                                            Icon::new(icon)
                                                .xsmall()
                                                .flex_none()
                                                .text_color(cx.theme().muted_foreground),
                                        )
                                    })
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(visual::FILTER_LABEL_SIZE)
                                            .child(option.title),
                                    )
                                    .when(choice == selected, |row| {
                                        row.child(Icon::new(IconName::Check).xsmall().flex_none())
                                    }),
                            )
                            .on_click(cx.listener(move |popover, _, window, cx| {
                                popover.dismiss(window, cx);
                                let _ = owner.update(cx, |view, cx| {
                                    view.choose_group(choice, window, cx);
                                });
                            })),
                    );
                }
                let scroll = scroll.clone();
                let list = rows.on_key_down(cx.listener(
                    move |popover, event: &KeyDownEvent, window, cx| {
                        if focus_handles.is_empty() {
                            return;
                        }
                        let len = focus_handles.len();
                        let current = focus_handles
                            .iter()
                            .position(|handle| handle.is_focused(window))
                            .unwrap_or(0);
                        let next = match event.keystroke.key.as_str() {
                            "escape" => {
                                popover.dismiss(window, cx);
                                cx.stop_propagation();
                                return;
                            }
                            "enter" => {
                                let Some(choice) = choices.get(current).copied() else {
                                    return;
                                };
                                popover.dismiss(window, cx);
                                let _ = key_owner.update(cx, |view, cx| {
                                    view.choose_group(choice, window, cx);
                                });
                                cx.stop_propagation();
                                return;
                            }
                            "down" => (current + 1) % len,
                            "up" => (current + len - 1) % len,
                            "home" => 0,
                            "end" => len - 1,
                            _ => return,
                        };
                        focus_handles[next].focus(window, cx);
                        // Each preceding option contributes one row and one spacing element.
                        scroll.scroll_to_item(next * 2);
                        window.refresh();
                        cx.stop_propagation();
                    },
                ));
                v_flex()
                    .occlude()
                    .popover_style(cx)
                    .p(px(MENU_PADDING))
                    .w(menu_width)
                    .child(list)
                    .into_any_element()
            });
        (width, trigger)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        GroupChoice, GroupOption, LanguagePreference, group_menu_width, group_options, px,
    };

    #[test]
    fn menu_fits_actions_and_selected_check_without_widening_past_the_page() {
        let options = group_options(&[], LanguagePreference::English, None);
        let width = |options: &[GroupOption], selected, label_width| {
            group_menu_width(options, selected, px(0.), px(320.), px(18.), |_| {
                px(label_width)
            })
        };
        let other = GroupChoice::Existing(1);
        let plain = width(&options[..1], other, 80.);
        let with_check = width(&options[..1], GroupChoice::Default, 80.);
        assert!(with_check > plain);
        assert_eq!(width(&options, other, 80.), with_check);
        assert_eq!(
            width(&options, other, 500.),
            px(320. - 2. * super::PAGE_PADDING)
        );
    }

    #[test]
    fn menu_never_narrows_below_its_trigger() {
        let options = group_options(&[], LanguagePreference::Chinese, None);
        let trigger = px(132.);
        let narrow_content = group_menu_width(
            &options,
            GroupChoice::Default,
            trigger,
            px(412.),
            px(16.),
            |_| px(56.),
        );
        assert_eq!(narrow_content, trigger);

        let wide_content = group_menu_width(
            &options,
            GroupChoice::Default,
            px(48.),
            px(412.),
            px(16.),
            |_| px(400.),
        );
        assert_eq!(wide_content, px(412. - 2. * super::PAGE_PADDING));
        assert_eq!(
            group_menu_width(
                &options,
                GroupChoice::Default,
                px(500.),
                px(412.),
                px(16.),
                |_| px(56.),
            ),
            px(412. - 2. * super::PAGE_PADDING)
        );
    }
}
