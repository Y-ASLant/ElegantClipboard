use super::super::settings_fields::SettingLabel;
use super::*;

type Detail = (
    KitIcon,
    SettingLabel,
    fn(&mut DisplayPreference) -> &mut bool,
);

const PANEL: [Detail; 2] = [
    (KitIcon::AppWindow, ("粘贴目标", "Paste target"), |p| {
        &mut p.show_paste_target
    }),
    (KitIcon::List, ("记录条数", "Item count"), |p| {
        &mut p.show_item_count
    }),
];

const CARD: [Detail; 7] = [
    (KitIcon::Clock, ("时间", "Time"), |p| &mut p.show_time),
    (KitIcon::CaseSensitive, ("字符数", "Characters"), |p| {
        &mut p.show_char_count
    }),
    (KitIcon::HardDrive, ("大小", "Size"), |p| {
        &mut p.show_byte_size
    }),
    (KitIcon::AppWindow, ("来源应用", "Source app"), |p| {
        &mut p.show_source_app
    }),
    (KitIcon::Hash, ("序号", "Number"), |p| {
        &mut p.show_card_number
    }),
    (KitIcon::Tags, ("类型", "Type"), |p| {
        &mut p.show_content_type
    }),
    (KitIcon::Image, ("图片文件名", "Image filename"), |p| {
        &mut p.show_image_filename
    }),
];

impl SettingsWindowView {
    pub(in crate::ui) fn settings_panel_detail_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        vec![
            self.setting(
                ("启用分组", "Enable groups"),
                self.owner_switch(
                    |owner| owner.display.value.groups_enabled,
                    |owner, groups_enabled, cx| {
                        owner.save_display(
                            DisplayPreference {
                                groups_enabled,
                                ..owner.display.value
                            },
                            cx,
                        );
                    },
                ),
            )
            .description(tr(
                state.language,
                "关闭后只显示默认分组，已有分组和记录会保留。",
                "When off, only the default group is shown. Other groups and their items are kept.",
            ))
            .disabled(
                state.display.pending
                    || state.group_editor_open
                    || state.group_move_pending
                    || state.group_reorder_pending
                    || state.group_delete_pending,
            ),
            self.display_details(
                "settings-panel-detail",
                &PANEL,
                None,
                &[
                    "显示粘贴目标",
                    "Show paste target",
                    "显示记录条数",
                    "Show item count",
                ],
                state,
            ),
        ]
    }

    pub(in crate::ui) fn settings_card_detail_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        vec![self.display_details(
            "settings-card-detail",
            &CARD,
            Some((
                "图片文件名仅适用于单张图片文件。隐藏文件名不会隐藏备注或文件失效提示。",
                "Hiding filenames applies to single image files only. Notes and missing file warnings stay visible.",
            )),
            &[
                "显示时间",
                "Show time",
                "显示字符数",
                "Show character count",
                "显示大小",
                "Show size",
                "显示来源应用",
                "Show source app",
                "显示卡片序号",
                "Show card number",
                "显示内容类型",
                "Show content type",
                "显示图片文件名",
                "Show image filename",
            ],
            state,
        )]
    }

    fn display_details<const N: usize>(
        &self,
        id: &'static str,
        fields: &'static [Detail; N],
        description: Option<SettingLabel>,
        keywords: &[&'static str],
        state: &ClipboardView,
    ) -> SettingItem {
        let language = state.language;
        let display = state.display.value;
        let pending = state.display.pending;
        let owner = self.owner.clone();
        SettingItem::render(move |options, _, cx| {
            let owner = owner.clone();
            let mut current = display;
            let disabled = pending || options.is_disabled();
            let controls = multi_toggle(
                id,
                fields.map(|(icon, (zh, en), field)| {
                    (icon, tr(language, zh, en), *field(&mut current), disabled)
                }),
                options.size(),
                move |i, checked, cx| {
                    let _ = owner.update(cx, |owner, cx| {
                        let mut next = owner.display.value;
                        *fields[i].2(&mut next) = checked;
                        owner.save_display(next, cx);
                    });
                },
            );
            v_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .child(controls)
                .children(description.map(|(zh, en)| {
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .whitespace_normal()
                        .child(tr(language, zh, en))
                }))
        })
        .keywords(
            fields
                .iter()
                .flat_map(|&(_, (zh, en), _)| [zh, en])
                .chain(keywords.iter().copied()),
        )
    }

    pub(super) fn settings_image_layout_item(
        &self,
        display: DisplayPreference,
        pending: bool,
    ) -> SettingItem {
        let language = self.language;
        let owner = self.owner.clone();
        tiles_item(
            &[
                "瀑布流列数",
                "Masonry columns",
                "图片展示",
                "Image display",
                "缩略图",
                "Thumbnail",
                "大图",
                "Large image",
            ],
            move |options, _, cx| {
                let columns_owner = owner.clone();
                let image_owner = owner.clone();
                let disabled = pending || options.is_disabled();
                settings_form(options)
                    .child(
                        settings_field()
                            .label(tr(language, "瀑布流列数", "Masonry columns"))
                            .child(segments(
                                "settings-masonry-columns",
                                [(2_u8, "2"), (3_u8, "3")],
                                display.masonry_columns,
                                disabled || display.layout_mode != HistoryLayoutMode::Masonry,
                                cx,
                                move |masonry_columns, cx| {
                                    let _ = columns_owner.update(cx, |owner, cx| {
                                        owner.save_display(
                                            DisplayPreference {
                                                masonry_columns,
                                                ..owner.display.value
                                            },
                                            cx,
                                        );
                                    });
                                },
                            )),
                    )
                    .child(
                        settings_field()
                            .label(tr(language, "图片展示", "Image display"))
                            .child(segments(
                                "settings-image-display",
                                [
                                    (false, tr(language, "缩略图", "Thumbnail")),
                                    (true, tr(language, "大图", "Large image")),
                                ],
                                display.large_image,
                                disabled,
                                cx,
                                move |large_image, cx| {
                                    let _ = image_owner.update(cx, |owner, cx| {
                                        owner.save_display(
                                            DisplayPreference {
                                                large_image,
                                                ..owner.display.value
                                            },
                                            cx,
                                        );
                                    });
                                },
                            )),
                    )
            },
        )
    }
}
