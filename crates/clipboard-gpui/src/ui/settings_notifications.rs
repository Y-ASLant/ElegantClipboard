use super::settings_common::{form_control, owner_state};
use super::settings_fields::{
    SettingLabel, choice_field, label_with_tooltip, paired_columns, segment_field,
};
use super::*;
use clipboard_core::preferences::{
    NotificationCorner, NotificationPosition, NotificationPreference, NotificationStyle,
};
use gpui_kit::component::{
    radio::{Radio, RadioGroup},
    setting::{SettingField, SettingItem},
    switch::Switch,
    tooltip::Tooltip,
};

impl SettingsWindowView {
    fn edit_notifications<T: 'static>(
        &self,
        change: impl Fn(&mut NotificationPreference, T) + 'static,
    ) -> impl Fn(T, &mut App) + 'static {
        self.update_owner(move |owner, value, cx| {
            let mut next = owner.notifications.value;
            change(&mut next, value);
            if owner.notifications.pending || next == owner.notifications.value {
                return;
            }
            SettingsController::save_pending(
                owner,
                |view| &mut view.notifications,
                true,
                next,
                Command::SetNotifications,
                cx,
            );
            owner.notification_error =
                (!owner.notifications.pending).then(|| owner.message.clone());
        })
    }

    pub(super) fn settings_notification_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = self.language;
        let PendingPref { value, pending } = state.notifications;
        let enabled = Rc::new(self.edit_notifications(|p, enabled| p.enabled = enabled));
        let title = tr(language, "桌面通知", "Desktop notifications");
        let preview = tr(language, "预览通知", "Preview");
        let mut items = vec![
            SettingItem::render(move |options, _, _| {
                let enabled = enabled.clone();
                h_flex()
                    .w_full()
                    .gap(px(visual::SPACE_3))
                    .child(div().flex_1().child(title))
                    .child(
                        form_control(
                            Button::new("preview-notification").outline(),
                            options.size(),
                        )
                        .label(preview)
                        .disabled(options.is_disabled() || !value.enabled)
                        .on_click(move |_, _, cx| {
                            Notice::Preview.show_desktop_notice(
                                tr(
                                    language,
                                    "这是一条示例通知",
                                    "This is a sample notification",
                                ),
                                cx,
                            );
                        }),
                    )
                    .child(
                        Switch::new("notifications-enabled")
                            .with_size(options.size())
                            .accessibility_label(title)
                            .checked(value.enabled)
                            .disabled(options.is_disabled())
                            .on_change(move |&checked, _, cx| enabled(checked, cx)),
                    )
            })
            .disabled(pending)
            .keywords([
                "桌面通知",
                "Desktop notifications",
                "预览通知",
                "Preview",
                "全局通知",
                "Toast",
            ]),
        ];
        if let Some(error) = state.notification_error.clone() {
            items.push(SettingItem::render(move |_, _, _| {
                Alert::error("notification-save-error", error.clone())
                    .small()
                    .whitespace_normal()
            }));
        }
        items
    }

    pub(super) fn settings_notification_events(&self, cx: &App) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let PendingPref { value, pending } = state.notifications;
        type Flag = fn(&mut NotificationPreference) -> &mut bool;
        const EVENTS: &[(SettingLabel, Flag)] = &[
            (("复制成功", "Copy success"), |p| &mut p.copy),
            (
                ("粘贴与序列进度", "Paste and sequence progress"),
                |p| &mut p.paste,
            ),
            (("应用启动", "App startup"), |p| &mut p.startup),
            (
                ("采集暂停与恢复", "Capture paused or resumed"),
                |p| &mut p.capture,
            ),
            (
                ("快捷键监听开关", "Global shortcuts on or off"),
                |p| &mut p.shortcuts,
            ),
            (("删除与清空历史", "History deletion"), |p| {
                &mut p.deletion
            }),
            (
                ("另存为与导出备份", "Save as and backup export"),
                |p| &mut p.export,
            ),
            (("翻译完成", "Translation complete"), |p| {
                &mut p.translation
            }),
            (("待办提醒", "TODO reminders"), |p| &mut p.reminders),
            (("版本更新", "App updates"), |p| &mut p.updates),
            (("其他操作结果", "Other operation results"), |p| {
                &mut p.activity
            }),
            (("错误与警告", "Errors and warnings"), |p| {
                &mut p.errors
            }),
        ];
        let language = self.language;
        let apply = Rc::new(
            self.edit_notifications(|p, (field, checked): (Flag, bool)| *field(p) = checked),
        );
        EVENTS
            .chunks(2)
            .map(|pair| {
                let apply = apply.clone();
                SettingItem::render(move |options, _, _| {
                    paired_columns(pair.iter().map(|&((zh, en), field)| {
                        let mut current = value;
                        let title = tr(language, zh, en);
                        let apply = apply.clone();
                        h_flex()
                            .min_h(px(visual::SPACE_6))
                            .gap(px(visual::SPACE_2))
                            .child(div().flex_1().min_w_0().child(title))
                            .child(
                                Switch::new(en)
                                    .with_size(options.size())
                                    .checked(*field(&mut current))
                                    .accessibility_label(title)
                                    .disabled(options.is_disabled())
                                    .on_change(move |&checked, _, cx| apply((field, checked), cx)),
                            )
                    }))
                    .gap_x(px(visual::SPACE_6 * 2.))
                })
                .disabled(pending || !value.enabled)
                .keywords(pair.iter().flat_map(|&((zh, en), _)| [zh, en]))
            })
            .collect()
    }

    pub(super) fn settings_notification_appearance(&self, cx: &App) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = self.language;
        let label = |zh, en| tr(language, zh, en);
        let PendingPref { value, pending } = state.notifications;
        let disabled = pending || !value.enabled;
        let system_only = crate::capabilities::positioning_unavailable_reason(language).is_some();
        let style = cx.global::<desktop_notice::DesktopNotices>().0.style;
        let mut items = vec![
            self.setting(
                ("通知样式", "Style"),
                segment_field(
                    [
                        (NotificationStyle::System, label("系统", "System"), false),
                        (
                            NotificationStyle::Compact,
                            label("简洁", "Compact"),
                            system_only,
                        ),
                        (
                            NotificationStyle::Detailed,
                            label("详细", "Detailed"),
                            system_only,
                        ),
                    ],
                    style,
                    self.edit_notifications(|p, style| p.style = style),
                ),
            )
            .layout(Axis::Vertical)
            .disabled(disabled)
            .keywords([
                "通知样式",
                "Style",
                "系统",
                "System",
                "简洁",
                "Compact",
                "详细",
                "Detailed",
                "通知位置",
                "Position",
                "通知圆角",
                "Notification corners",
                "Corner radius",
                "显示时长",
                "Duration",
                "鼠标穿透",
                "Click-through",
            ]),
        ];
        if style == NotificationStyle::System {
            let title = label("自定义通知", "Custom notifications");
            let hint = if system_only {
                label(
                    "当前桌面环境仅支持系统通知。",
                    "Only system notifications are available in this desktop session.",
                )
            } else {
                label(
                    "选择简洁或详细样式后，可设置通知位置、显示时长、圆角和鼠标穿透。",
                    "Choose Compact or Detailed to adjust position, duration, corners and click-through.",
                )
            };
            items.push(
                SettingItem::render(move |_, _, cx| {
                    h_flex()
                        .w_full()
                        .justify_between()
                        .child(
                            label_with_tooltip(title, cx, move |window, cx| {
                                Tooltip::new(hint)
                                    .max_w(rems(24.))
                                    .whitespace_normal()
                                    .build(window, cx)
                            })
                            .aria_description(hint),
                        )
                        .child(div().text_color(cx.theme().muted_foreground).child(tr(
                            language,
                            "跟随系统",
                            "System default",
                        )))
                })
                .keywords([
                    "位置",
                    "Position",
                    "时长",
                    "Duration",
                    "通知圆角",
                    "Notification corners",
                    "Corner radius",
                ]),
            );
            return items;
        }
        items.push(
            self.setting(
                ("通知圆角", "Notification corners"),
                choice_field(
                    [
                        (NotificationCorner::System, label("跟随系统", "System")),
                        (NotificationCorner::Card, label("跟随卡片", "Match cards")),
                        (NotificationCorner::Off, label("关闭", "Off")),
                    ],
                    value.corner_radius,
                    self.edit_notifications(|p, corner| p.corner_radius = corner),
                ),
            )
            .layout(Axis::Vertical)
            .disabled(disabled)
            .keywords([
                "通知圆角",
                "Notification corners",
                "Corner radius",
                "跟随系统",
                "System",
                "跟随卡片",
                "Match cards",
            ]),
        );
        items.push(
            self.notification_position_item(value.position)
                .disabled(disabled),
        );
        items.push(
            self.setting(
                ("显示时长", "Duration"),
                choice_field(
                    [
                        (2, label("2 秒", "2 s")),
                        (3, label("3 秒", "3 s")),
                        (5, label("5 秒", "5 s")),
                    ],
                    value.duration_secs,
                    self.edit_notifications(|p, duration| p.duration_secs = duration),
                ),
            )
            .disabled(disabled),
        );
        items.push(
            self.setting(
                ("鼠标穿透", "Click-through"),
                SettingField::switch(
                    move |_| value.mouse_passthrough,
                    self.edit_notifications(|p, enabled| p.mouse_passthrough = enabled),
                ),
            )
            .disabled(disabled),
        );
        items
    }

    fn notification_position_item(&self, current: NotificationPosition) -> SettingItem {
        use NotificationPosition::*;
        let positions = [
            (TopLeft, "左上", "Top left"),
            (TopCenter, "上方居中", "Top center"),
            (TopRight, "右上", "Top right"),
            (BottomLeft, "左下", "Bottom left"),
            (BottomCenter, "下方居中", "Bottom center"),
            (BottomRight, "右下", "Bottom right"),
        ];
        let language = self.language;
        let apply = Rc::new(self.edit_notifications(|p, position| p.position = position));
        self.setting(
            ("通知位置", "Position"),
            SettingField::<SharedString>::render(move |options, _, _| {
                let apply = apply.clone();
                RadioGroup::horizontal("notification-position")
                    .w_full()
                    .selected_index(
                        positions
                            .iter()
                            .position(|&(position, ..)| position == current),
                    )
                    .disabled(options.is_disabled())
                    .children(positions.map(|(_, zh, en)| {
                        Radio::new(en)
                            .label(tr(language, zh, en))
                            .small()
                            .flex_1()
                            .flex_basis(relative(0.29))
                            .min_w_0()
                    }))
                    .on_change(move |&index, _, cx| apply(positions[index].0, cx))
            }),
        )
        .layout(Axis::Vertical)
        .keywords(
            positions
                .into_iter()
                .flat_map(|(_, zh, en)| [zh, en])
                .chain(["通知位置", "Position"]),
        )
    }
}
