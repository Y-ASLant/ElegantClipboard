use super::settings_common::{owner_state, segmented_choice};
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
                KitIcon::LocateFixed,
                ("当前屏幕居中", "Center on screen"),
                ("在当前屏幕正中唤出", "Opens centered on the current screen"),
            ),
            (
                WindowPositionPreference::FixedPosition,
                KitIcon::Pin,
                ("保持位置", "Keep position"),
                (
                    "沿用上次关闭窗口时的位置",
                    "Reuses the last window position",
                ),
            ),
        ];
        let mut items = vec![
            SettingItem::render(move |options, _, cx| {
                let owner = owner.clone();
                segmented_choice(
                    "settings-position",
                    choices.map(|(value, icon, (zh, en), _)| {
                        (
                            value,
                            tr(language, zh, en),
                            Some(icon),
                            reason.is_some() && value != WindowPositionPreference::FixedPosition,
                        )
                    }),
                    current,
                    pending || options.is_disabled(),
                    cx,
                    move |value, cx| {
                        let _ = owner.update(cx, |owner, cx| {
                            SettingsController::save_pending(
                                owner,
                                |owner| &mut owner.window_position,
                                true,
                                value,
                                Command::SetWindowPosition,
                                cx,
                            );
                        });
                    },
                )
            })
            .keywords(
                choices
                    .into_iter()
                    .flat_map(|(_, _, (zh, en), (detail_zh, detail_en))| {
                        [zh, en, detail_zh, detail_en]
                    })
                    .chain(["唤出位置", "Open at"]),
            ),
        ];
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
