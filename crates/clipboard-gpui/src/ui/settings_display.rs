use super::category_tabs::{CATEGORY_TAB_SPECS, category_tab_flags, set_category_tab_visible};
use super::settings_common::owner_state;
use super::settings_fields::{labeled_radios, radio_group, settings_field, settings_form};
use super::settings_kit::{checkbox_tile, settings_grid, tiles_item};
use super::theme_color::{COLORS, color_name};
use super::*;
use clipboard_core::preferences::{CardCornerPreference, PinMarkerStyle};
use gpui_kit::component::{
    checkbox::Checkbox,
    input::NumberInput,
    radio::Radio,
    setting::{SettingField, SettingItem},
};

impl SettingsWindowView {
    pub(super) fn settings_language_theme_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = state.language;
        let language_pending = state.language_pending;
        let theme = state.theme;
        let theme_pending = state.theme_pending;
        let theme_color = state.theme_color;
        let theme_color_pending = state.theme_color_pending;
        let save_language = Rc::new(self.update_owner(|owner, value, cx| {
            if !owner.language_pending
                && owner.language != value
                && owner.send(Command::SetLanguage(value), cx)
            {
                owner.language_pending = true;
                cx.notify();
            }
        }));
        let save_theme = Rc::new(self.update_owner(|owner, value, cx| {
            if !owner.theme_pending
                && owner.theme != value
                && owner.send(Command::SetTheme(value), cx)
            {
                owner.theme_pending = true;
                cx.notify();
            }
        }));
        let save_color = self.owner.clone();
        vec![
            tiles_item(
                &["语言", "Language", "主题", "Theme"],
                move |options, _, _| {
                    let save_language = save_language.clone();
                    let save_theme = save_theme.clone();
                    settings_form(options)
                        .child(
                            settings_field()
                                .label(tr(language, "语言", "Language"))
                                .child(
                                    labeled_radios(
                                        "settings-language",
                                        [
                                            (LanguagePreference::Chinese, "简体中文"),
                                            (LanguagePreference::English, "English"),
                                        ],
                                        language,
                                        options.size(),
                                        move |value, cx| save_language(value, cx),
                                    )
                                    .disabled(language_pending),
                                ),
                        )
                        .child(
                            settings_field().label(tr(language, "主题", "Theme")).child(
                                labeled_radios(
                                    "settings-theme",
                                    [
                                        (
                                            ThemePreference::System,
                                            tr(language, "跟随系统", "System"),
                                        ),
                                        (ThemePreference::Light, tr(language, "浅色", "Light")),
                                        (ThemePreference::Dark, tr(language, "深色", "Dark")),
                                    ],
                                    theme,
                                    options.size(),
                                    move |value, cx| save_theme(value, cx),
                                )
                                .disabled(theme_pending),
                            ),
                        )
                },
            ),
            self.setting(
                ("主题色", "Theme color"),
                SettingField::render(move |options, _, _| {
                    let owner = save_color.clone();
                    radio_group(
                        "settings-theme-color",
                        COLORS.map(|color| {
                            let label = color_name(language, color);
                            (
                                color,
                                Radio::new(label)
                                    .with_size(options.size())
                                    .accessibility_label(label)
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .size_3()
                                                    .flex_shrink_0()
                                                    .rounded_full()
                                                    .bg(crate::design_system::accent_swatch(color)),
                                            )
                                            .child(label),
                                    ),
                            )
                        }),
                        theme_color,
                        move |color, cx| {
                            let _ = owner.update(cx, |owner, cx| owner.save_theme_color(color, cx));
                        },
                    )
                    .disabled(options.is_disabled())
                }),
            )
            .description(tr(
                language,
                "用于主按钮、链接和悬停连线。",
                "Used for primary buttons, links, and the hover connector.",
            ))
            .layout(Axis::Vertical)
            .disabled(theme_color_pending),
        ]
    }

    pub(super) fn settings_radius_material_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = state.language;
        let corner = state.corner_radius;
        let card_corner = state.card_corner;
        let legacy = match corner.value {
            CornerRadiusPreference::Fixed(value) if ![0, 4, 16].contains(&value) => {
                Some(SharedString::from(match language {
                    LanguagePreference::Chinese => {
                        format!("当前保留旧设置：{value} px。选择一个选项后更新。")
                    }
                    LanguagePreference::English => format!(
                        "Keeping the saved legacy radius: {value} px. Choose an option to update it."
                    ),
                }))
            }
            _ => None,
        };
        let owner = self.owner.clone();
        let description = (
            "剪贴板卡片和预览卡片。默认是全局圆角的一半。",
            "Clipboard cards and preview cards. Default is half the global radius.",
        );
        let legacy_term = legacy.clone();
        let mut items = vec![
            SettingItem::render(move |options, _, _| {
                let global_owner = owner.clone();
                let card_owner = owner.clone();
                settings_form(options)
                    .child(
                        settings_field()
                            .label(tr(language, "全局圆角", "Global corner radius"))
                            .when_some(legacy.clone(), |field, description| {
                                field.description(description)
                            })
                            .child(
                                labeled_radios(
                                    "settings-global-radius",
                                    [
                                        (
                                            CornerRadiusPreference::System,
                                            tr(language, "跟随系统", "System"),
                                        ),
                                        (
                                            CornerRadiusPreference::Fixed(0),
                                            tr(language, "关闭", "Off"),
                                        ),
                                        (CornerRadiusPreference::Fixed(4), "4 px"),
                                        (CornerRadiusPreference::Fixed(16), "16 px"),
                                    ],
                                    corner.value,
                                    options.size(),
                                    move |value, cx| {
                                        let _ = global_owner.update(cx, |owner, cx| {
                                            if !owner.corner_radius.pending
                                                && owner.corner_radius.value != value
                                                && owner.send(Command::SetCornerRadius(value), cx)
                                            {
                                                owner.corner_radius.pending = true;
                                                cx.notify();
                                            }
                                        });
                                    },
                                )
                                .disabled(corner.pending),
                            ),
                    )
                    .child(
                        settings_field()
                            .label(tr(language, "卡片圆角", "Card corners"))
                            .description(tr(language, description.0, description.1))
                            .child(
                                labeled_radios(
                                    "settings-card-corners",
                                    [
                                        (
                                            CardCornerPreference::Half,
                                            tr(language, "默认", "Default"),
                                        ),
                                        (
                                            CardCornerPreference::Global,
                                            tr(language, "跟随全局", "Global"),
                                        ),
                                        (CardCornerPreference::Off, tr(language, "关闭", "Off")),
                                    ],
                                    card_corner.value,
                                    options.size(),
                                    move |value, cx| {
                                        let _ = card_owner.update(cx, |owner, cx| {
                                            if !owner.card_corner.pending
                                                && owner.card_corner.value != value
                                                && owner.send(Command::SetCardCorner(value), cx)
                                            {
                                                owner.card_corner.pending = true;
                                                cx.notify();
                                            }
                                        });
                                    },
                                )
                                .disabled(card_corner.pending),
                            ),
                    )
            })
            .keywords(
                [
                    "全局圆角",
                    "Global corner radius",
                    "卡片圆角",
                    "Card corners",
                    description.0,
                    description.1,
                    "4 px",
                    "16 px",
                ]
                .into_iter()
                .map(SharedString::from)
                .chain(legacy_term),
            ),
        ];
        self.add_window_effect_items(state, cx, &mut items);
        items
    }

    /// Category filter tabs as checkbox tiles.
    pub(super) fn settings_category_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = state.language;
        let display = state.display.value;
        let pending = state.display.pending;
        let owner = self.owner.clone();
        let flags = category_tab_flags(&display.category_tabs);
        vec![tiles_item(
            &["分类筛选标签", "Category filter tabs", "显示", "Display"],
            move |options, _, cx| {
                settings_grid(3).children(CATEGORY_TAB_SPECS.iter().enumerate().map(
                    |(index, &(filter, zh, _, en))| {
                        // Favorites is the `None` filter. Both it and All stay on.
                        let locked = matches!(filter, None | Some(ContentCategory::All));
                        let owner = owner.clone();
                        checkbox_tile(
                            SharedString::from(format!("settings-category-{index}")),
                            tr(language, zh, en),
                            (index == 0).then(|| {
                                SharedString::from(tr(
                                    language,
                                    "「全部」和「收藏」始终显示。",
                                    "“All” and “Favorites” always stay on.",
                                ))
                            }),
                            locked || flags[index],
                            pending || locked || options.is_disabled(),
                            options.size(),
                            move |checked, _, cx| {
                                let checked = *checked;
                                let _ = owner.update(cx, |owner, cx| {
                                    let mut next = owner.display.value;
                                    set_category_tab_visible(
                                        &mut next.category_tabs,
                                        index,
                                        checked,
                                    );
                                    owner.save_display(next, cx);
                                });
                            },
                            cx,
                        )
                    },
                ))
            },
        )]
    }

    /// Independent metadata fields share one compact checklist.
    pub(super) fn settings_card_detail_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = state.language;
        let display = state.display.value;
        let pending = state.display.pending;
        let owner = self.owner.clone();
        let fields = [
            (
                ("显示时间", "Show time"),
                (|pref: &DisplayPreference| pref.show_time) as fn(&DisplayPreference) -> bool,
                (|pref: &mut DisplayPreference, value| pref.show_time = value)
                    as fn(&mut DisplayPreference, bool),
            ),
            (
                ("显示字符数", "Show character count"),
                |pref| pref.show_char_count,
                |pref, value| pref.show_char_count = value,
            ),
            (
                ("显示大小", "Show size"),
                |pref| pref.show_byte_size,
                |pref, value| pref.show_byte_size = value,
            ),
            (
                ("显示来源应用", "Show source app"),
                |pref| pref.show_source_app,
                |pref, value| pref.show_source_app = value,
            ),
            (
                ("显示卡片序号", "Show card number"),
                |pref| pref.show_card_number,
                |pref, value| pref.show_card_number = value,
            ),
        ];
        let values = fields.map(|(_, get, _)| get(&display));
        vec![
            SettingItem::render(move |options, _, _| {
                h_flex().flex_wrap().gap_4().children(
                    fields.into_iter().zip(values).enumerate().map(
                        |(index, (((zh, en), _, set), checked))| {
                            let owner = owner.clone();
                            Checkbox::new(("settings-card-detail", index))
                                .flex_auto()
                                .label(tr(language, zh, en))
                                .with_size(options.size())
                                .checked(checked)
                                .disabled(pending || options.is_disabled())
                                .on_change(move |&checked, _, cx| {
                                    let _ = owner.update(cx, |owner, cx| {
                                        let mut next = owner.display.value;
                                        set(&mut next, checked);
                                        owner.save_display(next, cx);
                                    });
                                })
                        },
                    ),
                )
            })
            .keywords(fields.into_iter().flat_map(|((zh, en), _, _)| [zh, en])),
        ]
    }

    /// Pair visual choices and metadata formats; line count stays a numeric field.
    pub(super) fn settings_card_layout_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = state.language;
        let display = state.display.value;
        let pending = state.display.pending;
        let preview_lines = self.preview_lines.input().clone();
        let preview_label = ("卡片预览行数", "Card preview lines");
        let owner = self.owner.clone();
        vec![
            tiles_item(
                &["卡片密度", "Card density", "置顶标识", "Pin marker"],
                {
                    let owner = owner.clone();
                    move |options, _, _| {
                        let density_owner = owner.clone();
                        let marker_owner = owner.clone();
                        settings_form(options)
                            .child(
                                settings_field()
                                    .label(tr(language, "卡片密度", "Card density"))
                                    .child(
                                        labeled_radios(
                                            "settings-card-density",
                                            [
                                                (
                                                    CardDensity::Compact,
                                                    tr(language, "紧凑", "Compact"),
                                                ),
                                                (
                                                    CardDensity::Standard,
                                                    tr(language, "标准", "Standard"),
                                                ),
                                                (
                                                    CardDensity::Spacious,
                                                    tr(language, "宽松", "Spacious"),
                                                ),
                                            ],
                                            display.card_density,
                                            options.size(),
                                            move |card_density, cx| {
                                                let _ = density_owner.update(cx, |owner, cx| {
                                                    owner.save_display(
                                                        DisplayPreference {
                                                            card_density,
                                                            ..owner.display.value
                                                        },
                                                        cx,
                                                    );
                                                });
                                            },
                                        )
                                        .disabled(pending),
                                    ),
                            )
                            .child(
                                settings_field()
                                    .label(tr(language, "置顶标识", "Pin marker"))
                                    .child(
                                        labeled_radios(
                                            "settings-pin-marker",
                                            [
                                                (
                                                    PinMarkerStyle::Swallowtail,
                                                    tr(language, "燕尾缺口", "Swallowtail"),
                                                ),
                                                (
                                                    PinMarkerStyle::FoldedCorner,
                                                    tr(language, "折角", "Folded corner"),
                                                ),
                                            ],
                                            display.pin_marker_style,
                                            options.size(),
                                            move |pin_marker_style, cx| {
                                                let _ = marker_owner.update(cx, |owner, cx| {
                                                    owner.save_display(
                                                        DisplayPreference {
                                                            pin_marker_style,
                                                            ..owner.display.value
                                                        },
                                                        cx,
                                                    );
                                                });
                                            },
                                        )
                                        .disabled(pending),
                                    ),
                            )
                    }
                },
            ),
            self.setting(
                preview_label,
                SettingField::render(move |options, _, _| {
                    NumberInput::new(&preview_lines)
                        .with_size(options.size())
                        .w(rems(9.))
                        .max_w_full()
                        .accessibility_label(tr(language, preview_label.0, preview_label.1))
                        .disabled(options.is_disabled())
                }),
            )
            .disabled(pending),
            tiles_item(
                &["时间格式", "Time format", "来源显示", "Source display"],
                move |options, _, _| {
                    let time_owner = owner.clone();
                    let source_owner = owner.clone();
                    settings_form(options)
                        .child(
                            settings_field()
                                .label(tr(language, "时间格式", "Time format"))
                                .child(
                                    labeled_radios(
                                        "settings-card-time-format",
                                        [
                                            (
                                                TimeFormat::Absolute,
                                                tr(language, "绝对时间", "Absolute"),
                                            ),
                                            (
                                                TimeFormat::Relative,
                                                tr(language, "相对时间", "Relative"),
                                            ),
                                        ],
                                        display.time_format,
                                        options.size(),
                                        move |time_format, cx| {
                                            let _ = time_owner.update(cx, |owner, cx| {
                                                owner.save_display(
                                                    DisplayPreference {
                                                        time_format,
                                                        ..owner.display.value
                                                    },
                                                    cx,
                                                );
                                            });
                                        },
                                    )
                                    .disabled(pending || !display.show_time),
                                ),
                        )
                        .child(
                            settings_field()
                                .label(tr(language, "来源显示", "Source display"))
                                .child(
                                    labeled_radios(
                                        "settings-card-source-display",
                                        [
                                            (
                                                SourceAppDisplay::Both,
                                                tr(language, "名称和图标", "Name and icon"),
                                            ),
                                            (
                                                SourceAppDisplay::Name,
                                                tr(language, "仅名称", "Name only"),
                                            ),
                                            (
                                                SourceAppDisplay::Icon,
                                                tr(language, "仅图标", "Icon only"),
                                            ),
                                        ],
                                        display.source_app_display,
                                        options.size(),
                                        move |source_app_display, cx| {
                                            let _ = source_owner.update(cx, |owner, cx| {
                                                owner.save_display(
                                                    DisplayPreference {
                                                        source_app_display,
                                                        ..owner.display.value
                                                    },
                                                    cx,
                                                );
                                            });
                                        },
                                    )
                                    .disabled(pending || !display.show_source_app),
                                ),
                        )
                },
            ),
        ]
    }
}
