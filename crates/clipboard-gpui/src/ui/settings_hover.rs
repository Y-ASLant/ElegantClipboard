use super::settings_common::owner_state;
use super::settings_fields::{SettingLabel, choice_field};
use super::settings_kit::{checkbox_tile, settings_grid, tiles_heading, tiles_item};
use super::*;
use gpui_kit::component::{
    input::NumberInput,
    setting::{SettingField, SettingItem},
};

#[derive(Clone, Copy)]
struct DetailToggle {
    label: SettingLabel,
    get: fn(&HoverPreviewDetails) -> bool,
    set: fn(&mut HoverPreviewDetails, bool),
    requires_source: bool,
}

fn detail_toggle(
    label: SettingLabel,
    get: fn(&HoverPreviewDetails) -> bool,
    set: fn(&mut HoverPreviewDetails, bool),
) -> DetailToggle {
    DetailToggle {
        label,
        get,
        set,
        requires_source: false,
    }
}

fn detail_toggles() -> [DetailToggle; 12] {
    [
        detail_toggle(
            ("显示类型", "Show type"),
            |details| details.kind,
            |details, checked| details.kind = checked,
        ),
        detail_toggle(
            ("显示存储大小", "Show stored size"),
            |details| details.size,
            |details, checked| details.size = checked,
        ),
        detail_toggle(
            ("显示分辨率", "Show resolution"),
            |details| details.resolution,
            |details, checked| details.resolution = checked,
        ),
        detail_toggle(
            ("显示数量", "Show counts"),
            |details| details.amount,
            |details, checked| details.amount = checked,
        ),
        detail_toggle(
            ("显示名称", "Show name"),
            |details| details.name,
            |details, checked| details.name = checked,
        ),
        detail_toggle(
            ("显示路径", "Show path"),
            |details| details.path,
            |details, checked| details.path = checked,
        ),
        detail_toggle(
            ("显示扩展名", "Show extension"),
            |details| details.extension,
            |details, checked| details.extension = checked,
        ),
        detail_toggle(
            ("显示数据格式", "Show data format"),
            |details| details.formats,
            |details, checked| details.formats = checked,
        ),
        detail_toggle(
            ("显示来源", "Show source"),
            |details| details.source,
            |details, checked| details.source = checked,
        ),
        DetailToggle {
            label: ("显示来源网址", "Show source URL"),
            get: |details| details.source_url,
            set: |details, checked| details.source_url = checked,
            requires_source: true,
        },
        detail_toggle(
            ("显示采集时间", "Show capture time"),
            |details| details.captured_at,
            |details, checked| details.captured_at = checked,
        ),
        detail_toggle(
            ("显示操作提示", "Show hints"),
            |details| details.hint,
            |details, checked| details.hint = checked,
        ),
    ]
}

impl SettingsWindowView {
    /// Hover preview content and detail toggles as tile grids.
    pub(super) fn settings_hover_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = state.language;
        if let Some(reason) = crate::capabilities::positioning_unavailable_reason(language) {
            let message = SharedString::from(format!(
                "{reason}\n{}",
                tr(
                    language,
                    "悬停浮窗不可定位；仍可使用卡片预览按钮。",
                    "Use the card preview button instead of a positioned hover window.",
                )
            ));
            return vec![
                SettingItem::render(move |options, _, _| {
                    Alert::warning("hover-position-capability", message.clone())
                        .with_size(options.size())
                })
                .keywords(["悬停预览", "Hover preview"]),
            ];
        }

        let preference = state.hover_preference.value;
        let pending = state.hover_preference.pending;
        let owner = self.owner.clone();
        let content = [
            (
                ("预览图片", "Preview images"),
                (|pref: &HoverPreviewPreference| pref.image) as fn(&HoverPreviewPreference) -> bool,
                (|pref: &mut HoverPreviewPreference, value| pref.image = value)
                    as fn(&mut HoverPreviewPreference, bool),
                false,
            ),
            (
                ("预览文本", "Preview text"),
                |pref| pref.text,
                |pref, value| pref.text = value,
                false,
            ),
            (
                ("预览文件", "Preview files"),
                |pref| pref.files,
                |pref, value| pref.files = value,
                false,
            ),
            (
                ("大图使用更大浮窗", "Expand image hover window"),
                |pref| pref.expanded_image,
                |pref, value| pref.expanded_image = value,
                !preference.image,
            ),
        ];
        let content_values = content.map(|(_, get, _, _)| get(&preference));
        let details = detail_toggles();
        let detail_values = details.map(|toggle| (toggle.get)(&preference.details));
        let source_on = preference.details.source;
        vec![tiles_item(
            &[
                "悬停预览",
                "Hover preview",
                "预览内容",
                "Preview content",
                "预览信息",
                "Preview details",
            ],
            move |options, _, cx| {
                v_flex()
                    .w_full()
                    .gap_2()
                    .child(tiles_heading(
                        tr(language, "预览内容", "Preview content"),
                        cx,
                    ))
                    .child(settings_grid(2).children(
                        content.into_iter().zip(content_values).enumerate().map(
                            |(index, ((label, _, set, unavailable), checked))| {
                                let owner = owner.clone();
                                checkbox_tile(
                                    SharedString::from(format!("settings-hover-content-{index}")),
                                    tr(language, label.0, label.1),
                                    None,
                                    checked,
                                    pending || unavailable || options.is_disabled(),
                                    options.size(),
                                    move |checked, _, cx| {
                                        let checked = *checked;
                                        let _ = owner.update(cx, |owner, cx| {
                                            let mut next = owner.hover_preference.value;
                                            set(&mut next, checked);
                                            owner.save_hover_preference(next, cx);
                                        });
                                    },
                                    cx,
                                )
                            },
                        ),
                    ))
                    .child(tiles_heading(
                        tr(language, "预览信息", "Preview details"),
                        cx,
                    ))
                    .child(settings_grid(3).children(
                        details.into_iter().zip(detail_values).enumerate().map(
                            |(index, (toggle, checked))| {
                                let owner = owner.clone();
                                checkbox_tile(
                                    SharedString::from(format!("settings-hover-detail-{index}")),
                                    tr(language, toggle.label.0, toggle.label.1),
                                    None,
                                    checked,
                                    pending
                                        || (toggle.requires_source && !source_on)
                                        || options.is_disabled(),
                                    options.size(),
                                    move |checked, _, cx| {
                                        let checked = *checked;
                                        let _ = owner.update(cx, |owner, cx| {
                                            let mut next = owner.hover_preference.value;
                                            (toggle.set)(&mut next.details, checked);
                                            owner.save_hover_preference(next, cx);
                                        });
                                    },
                                    cx,
                                )
                            },
                        ),
                    ))
            },
        )]
    }

    /// Hover timing and placement rows.
    pub(super) fn settings_hover_behavior_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = state.language;
        if crate::capabilities::positioning_unavailable_reason(language).is_some() {
            return Vec::new();
        }
        let preference = state.hover_preference.value;
        let pending = state.hover_preference.pending;
        let delay_input = self.hover_delay.input().clone();
        let delay_label = ("停留延时", "Hover delay");
        let zoom_input = self.hover_zoom.input().clone();
        let zoom_label = ("图片缩放步进", "Image zoom step");
        vec![
            self.setting(
                delay_label,
                SettingField::render(move |options, _, _| {
                    NumberInput::new(&delay_input)
                        .with_size(options.size())
                        .w(rems(9.))
                        .max_w_full()
                        .accessibility_label(tr(language, delay_label.0, delay_label.1))
                        .disabled(options.is_disabled())
                }),
            )
            .description(tr(language, "100–2000 毫秒。", "100–2000 ms."))
            .disabled(pending),
            self.setting(
                ("浮窗位置", "Position"),
                choice_field(
                    [
                        (HoverPreviewPosition::Auto, tr(language, "自动", "Auto")),
                        (HoverPreviewPosition::Left, tr(language, "左侧", "Left")),
                        (HoverPreviewPosition::Right, tr(language, "右侧", "Right")),
                    ],
                    preference.position,
                    self.update_owner(|owner, position, cx| {
                        owner.save_hover_preference(
                            HoverPreviewPreference {
                                position,
                                ..owner.hover_preference.value
                            },
                            cx,
                        );
                    }),
                ),
            )
            .layout(Axis::Vertical)
            .disabled(pending),
            self.setting(
                zoom_label,
                SettingField::render(move |options, _, _| {
                    NumberInput::new(&zoom_input)
                        .with_size(options.size())
                        .w(rems(9.))
                        .max_w_full()
                        .accessibility_label(tr(language, zoom_label.0, zoom_label.1))
                        .disabled(options.is_disabled())
                }),
            )
            .description(tr(language, "5–50。", "5–50."))
            .disabled(pending),
        ]
    }
}
