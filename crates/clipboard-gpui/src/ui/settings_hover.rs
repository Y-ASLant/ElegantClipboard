mod choices;

use super::settings_common::owner_state;
use super::settings_fields::{SettingLabel, add_setting_keywords, choice_field, multi_toggle};
use super::*;
pub(super) use choices::HoverChoices;
use gpui_kit::assets::IconName as KitIcon;
use gpui_kit::component::setting::{RenderOptions, SettingField, SettingItem};

#[derive(Clone, Copy)]
struct DetailToggle {
    icon: KitIcon,
    label: SettingLabel,
    field: fn(&mut HoverPreviewDetails) -> &mut bool,
    requires_source: bool,
}

const fn detail(
    icon: KitIcon,
    label: SettingLabel,
    field: fn(&mut HoverPreviewDetails) -> &mut bool,
) -> DetailToggle {
    DetailToggle {
        icon,
        label,
        field,
        requires_source: false,
    }
}

struct DetailGroup {
    id: &'static str,
    label: SettingLabel,
    toggles: [DetailToggle; 3],
}

const DETAIL_GROUPS: [DetailGroup; 4] = [
    DetailGroup {
        id: "hover-content-details",
        label: ("内容", "Content"),
        toggles: [
            detail(KitIcon::Tags, ("类型", "Type"), |d| &mut d.kind),
            detail(KitIcon::Database, ("存储大小", "Size"), |d| &mut d.size),
            detail(KitIcon::Layers, ("数量", "Count"), |d| &mut d.amount),
        ],
    },
    DetailGroup {
        id: "hover-file-details",
        label: ("文件", "Files"),
        toggles: [
            detail(KitIcon::File, ("名称", "Name"), |d| &mut d.name),
            detail(KitIcon::Folder, ("路径", "Path"), |d| &mut d.path),
            detail(KitIcon::FileText, ("扩展名", "Extension"), |d| {
                &mut d.extension
            }),
        ],
    },
    DetailGroup {
        id: "hover-origin-details",
        label: ("来源", "Source"),
        toggles: [
            detail(KitIcon::AppWindow, ("应用", "App"), |d| &mut d.source),
            DetailToggle {
                requires_source: true,
                ..detail(KitIcon::Link, ("网址", "URL"), |d| &mut d.source_url)
            },
            detail(KitIcon::Clock, ("采集时间", "Capture time"), |d| {
                &mut d.captured_at
            }),
        ],
    },
    DetailGroup {
        id: "hover-display-details",
        label: ("显示", "Display"),
        toggles: [
            detail(KitIcon::Scan, ("分辨率", "Resolution"), |d| {
                &mut d.resolution
            }),
            detail(KitIcon::Code, ("数据格式", "Formats"), |d| {
                &mut d.formats
            }),
            detail(KitIcon::MousePointer, ("操作提示", "Hints"), |d| {
                &mut d.hint
            }),
        ],
    },
];

impl DetailGroup {
    fn row(
        self,
        owner: WeakEntity<ClipboardView>,
        language: LanguagePreference,
        mut details: HoverPreviewDetails,
        options: &RenderOptions,
        cx: &App,
    ) -> Div {
        let choices = self.toggles.map(|toggle| {
            let (zh, en) = toggle.label;
            (
                toggle.icon,
                tr(language, zh, en),
                *(toggle.field)(&mut details),
                options.is_disabled() || (toggle.requires_source && !details.source),
            )
        });
        let controls = multi_toggle(
            self.id,
            choices,
            options.size(),
            move |index, checked, cx| {
                let toggle = self.toggles[index];
                let _ = owner.update(cx, |owner, cx| {
                    let mut next = owner.hover_preference.value;
                    if !toggle.requires_source || next.details.source {
                        *(toggle.field)(&mut next.details) = checked;
                        owner.save_hover_preference(next, cx);
                    }
                });
            },
        );
        let (zh, en) = self.label;
        h_flex()
            .w_full()
            .gap_2()
            .child(
                div()
                    .w(rems(5.))
                    .flex_shrink_0()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr(language, zh, en)),
            )
            .child(div().flex_1().min_w_0().child(controls))
    }
}

impl SettingsWindowView {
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
                    "悬停浮窗不可定位；可点击历史列表右上角的“查看详情”。",
                    "Use “View details” at the top right of the history list instead.",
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
        let content = self.setting(("预览内容", "Preview content"), self.hover_choices.field());
        let expanded_image = self.setting(
            ("大图使用更大浮窗", "Larger image preview"),
            self.owner_switch(
                |owner| owner.hover_preference.value.expanded_image,
                |owner, expanded_image, cx| {
                    let current = owner.hover_preference.value;
                    if current.image {
                        owner.save_hover_preference(
                            HoverPreviewPreference {
                                expanded_image,
                                ..current
                            },
                            cx,
                        );
                    }
                },
            ),
        );
        vec![
            add_setting_keywords(
                content,
                &[
                    "预览图片",
                    "Preview images",
                    "预览文本",
                    "Preview text",
                    "预览文件",
                    "Preview files",
                    "内容类型",
                    "Content types",
                ],
            )
            .disabled(pending),
            add_setting_keywords(
                expanded_image,
                &["放大镜", "Loupe", "Expand image hover window", "图片预览"],
            )
            .disabled(pending || !preference.image),
            self.hover_detail_item(preference.details, cx)
                .disabled(pending),
        ]
    }

    fn hover_detail_item(&self, details: HoverPreviewDetails, cx: &App) -> SettingItem {
        let language = self.language;
        let owner = self.owner.clone();
        let searching = !self.navigation.read(cx).query(cx).trim().is_empty();
        SettingItem::render(move |options, window, cx| {
            settings_kit::details(
                "settings-hover-details",
                tr(language, "预览信息", "Preview details"),
                searching,
                options,
                window,
                cx,
                |cx| {
                    v_flex().w_full().gap_2().pt_1().children(
                        DETAIL_GROUPS
                            .map(|group| group.row(owner.clone(), language, details, options, cx)),
                    )
                },
            )
        })
        .keywords([
            "悬停预览",
            "Hover preview",
            "预览信息",
            "Preview details",
            "高级显示",
            "Advanced display",
            "内容",
            "Content",
            "文件",
            "Files",
            "显示",
            "Display",
            "显示类型",
            "Show type",
            "显示存储大小",
            "Show stored size",
            "显示分辨率",
            "Show resolution",
            "显示数量",
            "Show counts",
            "显示名称",
            "Show name",
            "显示路径",
            "Show path",
            "显示扩展名",
            "Show extension",
            "显示数据格式",
            "Show data format",
            "Formats",
            "显示来源",
            "Show source",
            "来源应用",
            "Source app",
            "显示来源网址",
            "Show source URL",
            "显示采集时间",
            "Show capture time",
            "显示操作提示",
            "Show hints",
        ])
    }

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
        let delay_input = self.hover_delay.control();
        let delay_label = ("停留延时（毫秒）", "Hover delay (ms)");
        let zoom_input = self.hover_zoom.control();
        let zoom_label = ("图片缩放步进", "Image zoom step");
        vec![
            self.setting(
                delay_label,
                SettingField::render(move |options, window, cx| {
                    delay_input(
                        options,
                        tr(language, delay_label.0, delay_label.1),
                        window,
                        cx,
                    )
                }),
            )
            .layout(Axis::Vertical)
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
            .disabled(pending),
            self.setting(
                zoom_label,
                SettingField::render(move |options, window, cx| {
                    zoom_input(
                        options,
                        tr(language, zoom_label.0, zoom_label.1),
                        window,
                        cx,
                    )
                }),
            )
            .layout(Axis::Vertical)
            .disabled(pending),
        ]
    }
}
