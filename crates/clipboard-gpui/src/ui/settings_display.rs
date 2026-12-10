use super::category_tabs::{CATEGORY_TAB_SPECS, category_tab_flags, set_category_tab_visible};
use super::settings_common::{choice_tabs, owner_state};
use super::settings_fields::choice_field;
use super::settings_kit::{
    checkbox_tile, choice_tile, settings_grid, tile_frame, tiles_heading, tiles_item,
};
use super::theme_color::{COLORS, color_name};
use super::*;
use clipboard_core::preferences::{CardCornerPreference, PinMarkerStyle};
use gpui_kit::assets::IconName as KitIcon;
use gpui_kit::component::{
    input::NumberInput,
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
        let owner = self.owner.clone();
        let themes = [
            (
                ThemePreference::System,
                Icon::new(KitIcon::Monitor),
                ("跟随系统", "System"),
                ("随系统明暗切换", "Follows the system appearance"),
            ),
            (
                ThemePreference::Light,
                Icon::new(IconName::Sun),
                ("浅色", "Light"),
                ("始终使用浅色界面", "Always uses the light appearance"),
            ),
            (
                ThemePreference::Dark,
                Icon::new(IconName::Moon),
                ("深色", "Dark"),
                ("始终使用深色界面", "Always uses the dark appearance"),
            ),
        ];
        vec![tiles_item(
            &["语言", "Language", "主题", "Theme", "主题色", "Theme color"],
            move |_, _, cx| {
                let owner = owner.clone();
                v_flex()
                    .w_full()
                    .gap_2()
                    .child(tiles_heading(tr(language, "语言", "Language"), cx))
                    // Two languages are a segmented choice, not two wide cards.
                    .child(choice_tabs(
                        "settings-language",
                        &owner,
                        [LanguagePreference::Chinese, LanguagePreference::English],
                        ["简体中文", "English"],
                        language,
                        language_pending,
                        |owner| owner.language,
                        |owner, value, cx| {
                            if !owner.language_pending
                                && owner.language != value
                                && owner.send(Command::SetLanguage(value), cx)
                            {
                                owner.language_pending = true;
                                cx.notify();
                            }
                        },
                        cx,
                    ))
                    .child(tiles_heading(tr(language, "主题", "Theme"), cx))
                    .child(settings_grid(3).children(themes.iter().enumerate().map(
                        |(index, &(value, ref icon, (zh, en), (detail_zh, detail_en)))| {
                            let owner = owner.clone();
                            choice_tile(
                                SharedString::from(format!("settings-theme-{index}")),
                                icon.clone(),
                                tr(language, zh, en),
                                Some(SharedString::from(tr(language, detail_zh, detail_en))),
                                theme == value,
                                theme_pending,
                                move |_, cx| {
                                    let _ = owner.update(cx, |owner, cx| {
                                        if !owner.theme_pending
                                            && owner.theme != value
                                            && owner.send(Command::SetTheme(value), cx)
                                        {
                                            owner.theme_pending = true;
                                            cx.notify();
                                        }
                                    });
                                },
                                cx,
                            )
                        },
                    )))
                    .child(tiles_heading(tr(language, "主题色", "Theme color"), cx))
                    .child(
                        settings_grid(4).children(COLORS.into_iter().enumerate().map(
                            |(index, color)| {
                                let owner = owner.clone();
                                let selected = theme_color == color;
                                let primary = cx.theme().primary;
                                tile_frame(selected, cx)
                                    .id(SharedString::from(format!("settings-theme-color-{index}")))
                                    .v_flex()
                                    .items_center()
                                    .gap_2()
                                    .when(theme_color_pending, |tile| {
                                        tile.opacity(0.5).cursor_not_allowed()
                                    })
                                    .when(!theme_color_pending, |tile| {
                                        tile.cursor_pointer()
                                            .hover(move |hover| hover.border_color(primary))
                                    })
                                    .on_click(move |_, _, cx| {
                                        let _ = owner.update(cx, |owner, cx| {
                                            owner.save_theme_color(color, cx);
                                        });
                                    })
                                    .child(
                                        div()
                                            .size_6()
                                            .rounded_full()
                                            .bg(crate::design_system::accent_swatch(color)),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .whitespace_normal()
                                            .child(color_name(language, color)),
                                    )
                            },
                        )),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .whitespace_normal()
                            .child(tr(
                                language,
                                "主按钮、链接和悬停连线使用的颜色。",
                                "Color used by primary buttons, links, and the hover connector.",
                            )),
                    )
            },
        )]
    }

    pub(super) fn settings_radius_material_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = state.language;
        let corner = state.corner_radius;
        let mut global_radius = self
            .setting(
                ("全局圆角", "Global corner radius"),
                choice_field(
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
                    self.update_owner(|owner, value, cx| {
                        if !owner.corner_radius.pending
                            && owner.corner_radius.value != value
                            && owner.send(Command::SetCornerRadius(value), cx)
                        {
                            owner.corner_radius.pending = true;
                            cx.notify();
                        }
                    }),
                ),
            )
            .layout(Axis::Vertical)
            .disabled(corner.pending);
        if let CornerRadiusPreference::Fixed(value) = corner.value
            && ![0, 4, 16].contains(&value)
        {
            global_radius = global_radius.description(match language {
                LanguagePreference::Chinese => {
                    format!("当前保留旧设置：{value} px。选择一个选项后更新。")
                }
                LanguagePreference::English => {
                    format!("Keeping the saved legacy radius: {value} px. Choose an option to update it.")
                }
            });
        }

        let mut items = vec![
            global_radius,
            self.setting(
                ("卡片圆角", "Card corners"),
                choice_field(
                    [
                        (CardCornerPreference::Half, tr(language, "默认", "Default")),
                        (
                            CardCornerPreference::Global,
                            tr(language, "跟随全局", "Global"),
                        ),
                        (CardCornerPreference::Off, tr(language, "关闭", "Off")),
                    ],
                    state.card_corner.value,
                    self.update_owner(|owner, value, cx| {
                        if !owner.card_corner.pending
                            && owner.card_corner.value != value
                            && owner.send(Command::SetCardCorner(value), cx)
                        {
                            owner.card_corner.pending = true;
                            cx.notify();
                        }
                    }),
                ),
            )
            .layout(Axis::Vertical)
            .description(tr(
                language,
                "剪贴板卡片和预览卡片。默认是全局圆角的一半。",
                "Clipboard cards and preview cards. Default is half the global radius.",
            ))
            .disabled(state.card_corner.pending),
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

    /// Card metadata toggles as checkbox tiles.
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
        vec![tiles_item(
            &["卡片信息", "Card details", "显示", "Display"],
            move |options, _, cx| {
                settings_grid(3).children(fields.into_iter().zip(values).enumerate().map(
                    |(index, ((label, _, set), checked))| {
                        let owner = owner.clone();
                        checkbox_tile(
                            SharedString::from(format!("settings-card-detail-{index}")),
                            tr(language, label.0, label.1),
                            None,
                            checked,
                            pending || options.is_disabled(),
                            options.size(),
                            move |checked, _, cx| {
                                let checked = *checked;
                                let _ = owner.update(cx, |owner, cx| {
                                    let mut next = owner.display.value;
                                    set(&mut next, checked);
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

    /// Card layout rows: density, pin marker, preview lines, time and source.
    pub(super) fn settings_card_layout_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = state.language;
        let display = state.display.value;
        let pending = state.display.pending;
        let preview_lines = self.preview_lines.input().clone();
        let preview_label = ("卡片预览行数", "Card preview lines");
        vec![
            self.setting(
                ("卡片密度", "Card density"),
                choice_field(
                    [
                        (CardDensity::Compact, tr(language, "紧凑", "Compact")),
                        (CardDensity::Standard, tr(language, "标准", "Standard")),
                        (CardDensity::Spacious, tr(language, "宽松", "Spacious")),
                    ],
                    display.card_density,
                    self.update_owner(|owner, density, cx| {
                        owner.save_display(
                            DisplayPreference {
                                card_density: density,
                                ..owner.display.value
                            },
                            cx,
                        );
                    }),
                ),
            )
            .layout(Axis::Vertical)
            .disabled(pending),
            self.setting(
                ("置顶标识", "Pin marker"),
                choice_field(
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
                    self.update_owner(|owner, style, cx| {
                        owner.save_display(
                            DisplayPreference {
                                pin_marker_style: style,
                                ..owner.display.value
                            },
                            cx,
                        );
                    }),
                ),
            )
            .layout(Axis::Vertical)
            .disabled(pending),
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
            self.setting(
                ("时间格式", "Time format"),
                choice_field(
                    [
                        (TimeFormat::Absolute, tr(language, "绝对时间", "Absolute")),
                        (TimeFormat::Relative, tr(language, "相对时间", "Relative")),
                    ],
                    display.time_format,
                    self.update_owner(|owner, format, cx| {
                        owner.save_display(
                            DisplayPreference {
                                time_format: format,
                                ..owner.display.value
                            },
                            cx,
                        );
                    }),
                ),
            )
            .layout(Axis::Vertical)
            .disabled(pending || !display.show_time),
            self.setting(
                ("来源显示", "Source display"),
                choice_field(
                    [
                        (
                            SourceAppDisplay::Both,
                            tr(language, "名称和图标", "Name and icon"),
                        ),
                        (SourceAppDisplay::Name, tr(language, "仅名称", "Name only")),
                        (SourceAppDisplay::Icon, tr(language, "仅图标", "Icon only")),
                    ],
                    display.source_app_display,
                    self.update_owner(|owner, mode, cx| {
                        owner.save_display(
                            DisplayPreference {
                                source_app_display: mode,
                                ..owner.display.value
                            },
                            cx,
                        );
                    }),
                ),
            )
            .layout(Axis::Vertical)
            .disabled(pending || !display.show_source_app),
        ]
    }
}
