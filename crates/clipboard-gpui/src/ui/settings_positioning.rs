use super::settings_common::owner_state;
use super::settings_kit::{choice_tile, settings_grid, tiles_item};
use super::*;
use gpui_kit::assets::IconName as KitIcon;
use gpui_kit::component::setting::SettingItem;

impl SettingsWindowView {
    pub(super) fn settings_positioning_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = self.language;
        let reason = crate::capabilities::positioning_unavailable_reason(language);
        let pending = state.window_position.pending;
        let current = state.window_position.value;
        let owner = self.owner.clone();
        let choices = [
            (
                WindowPositionPreference::FollowCursor,
                KitIcon::MousePointer,
                ("跟随光标", "Follow cursor"),
                (
                    "在光标所在的屏幕唤出",
                    "Opens on the screen under the cursor",
                ),
            ),
            (
                WindowPositionPreference::ScreenCenter,
                KitIcon::Monitor,
                ("当前屏幕居中", "Center on screen"),
                ("在当前屏幕正中唤出", "Opens centered on the current screen"),
            ),
            (
                WindowPositionPreference::FixedPosition,
                KitIcon::Pin,
                ("保持位置", "Keep position"),
                (
                    "沿用上次关闭窗口时的位置",
                    "Reuses the position from the last session",
                ),
            ),
        ];
        let mut items = vec![tiles_item(
            &["唤出位置", "Open at", "窗口位置", "Window position"],
            move |_, _, cx| {
                settings_grid(3).children(choices.into_iter().enumerate().map(
                    |(index, (value, icon, (zh, en), (detail_zh, detail_en)))| {
                        let owner = owner.clone();
                        choice_tile(
                            SharedString::from(format!("settings-position-{index}")),
                            icon,
                            tr(language, zh, en),
                            Some(SharedString::from(tr(language, detail_zh, detail_en))),
                            current == value,
                            pending
                                || (reason.is_some()
                                    && value != WindowPositionPreference::FixedPosition),
                            move |_, cx| {
                                let _ = owner.update(cx, |owner, cx| {
                                    owner.save_pending(
                                        |owner| &mut owner.window_position,
                                        true,
                                        value,
                                        Command::SetWindowPosition,
                                        cx,
                                    );
                                });
                            },
                            cx,
                        )
                    },
                ))
            },
        )];
        if let Some(reason) = reason {
            items.push(
                SettingItem::render(move |_, _, _| {
                    Alert::warning("position-capability", reason).small()
                })
                .keywords(["唤出位置", "Open at"]),
            );
        }
        items
    }
}
