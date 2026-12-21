use super::category_tabs::{CATEGORY_TAB_SPECS, category_tab_flags, set_category_tab_visible};
use super::settings_common::{choice_tabs, owner_state};
use super::settings_fields::{multi_toggle, segments, settings_field, settings_form};
use super::settings_kit::tiles_item;
use super::*;
use clipboard_core::preferences::{
    CardActionBarPosition, CardCornerPreference, HistoryLayoutMode, PinMarkerStyle,
};
use gpui_kit::assets::IconName as KitIcon;
use gpui_kit::component::setting::SettingItem;

impl SettingsWindowView {
    fn set_theme(
        owner: &mut ClipboardView,
        theme: ThemePreference,
        cx: &mut Context<ClipboardView>,
    ) {
        if !owner.theme_pending && owner.theme != theme && owner.send(Command::SetTheme(theme), cx)
        {
            owner.theme_pending = true;
            cx.notify();
        }
    }

    pub(super) fn settings_language_theme_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = state.language;
        let language_pending = state.language_pending;
        let theme = state.theme;
        let theme_pending = state.theme_pending;
        let owner = self.owner.clone();
        vec![
            tiles_item(
                &["语言", "Language", "主题", "Theme"],
                move |options, _, cx| {
                    settings_form(options)
                        .child(
                            settings_field()
                                .label(tr(language, "语言", "Language"))
                                .child(choice_tabs(
                                    "settings-language",
                                    &owner,
                                    [LanguagePreference::Chinese, LanguagePreference::English],
                                    ["简体中文", "English"],
                                    language,
                                    language_pending || options.is_disabled(),
                                    gpui_kit::component::Size::Medium,
                                    |owner| owner.language,
                                    |owner, language, cx| {
                                        if !owner.language_pending
                                            && owner.send(Command::SetLanguage(language), cx)
                                        {
                                            owner.language_pending = true;
                                            cx.notify();
                                        }
                                    },
                                    cx,
                                )),
                        )
                        .child(settings_field().label(tr(language, "主题", "Theme")).child(
                            choice_tabs(
                                "settings-theme",
                                &owner,
                                [
                                    ThemePreference::System,
                                    ThemePreference::Light,
                                    ThemePreference::Dark,
                                ],
                                [
                                    tr(language, "跟随系统", "System"),
                                    tr(language, "浅色", "Light"),
                                    tr(language, "深色", "Dark"),
                                ],
                                theme,
                                theme_pending || options.is_disabled(),
                                gpui_kit::component::Size::Medium,
                                |owner| owner.theme,
                                Self::set_theme,
                                cx,
                            ),
                        ))
                },
            ),
            self.settings_accent_item(cx),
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
                Some(SharedString::from(format!(
                    "{} · {value} px",
                    tr(language, "全局圆角", "Global corner radius")
                )))
            }
            _ => None,
        };
        let owner = self.owner.clone();
        let legacy_term = legacy.clone();
        let mut items = vec![
            SettingItem::render(move |options, _, cx| {
                let global_owner = owner.clone();
                let card_owner = owner.clone();
                settings_form(options)
                    .child(
                        settings_field()
                            .label(legacy.clone().unwrap_or_else(|| {
                                tr(language, "全局圆角", "Global corner radius").into()
                            }))
                            .child(segments(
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
                                corner.pending || options.is_disabled(),
                                cx,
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
                            )),
                    )
                    .child(
                        settings_field()
                            .label(tr(language, "卡片圆角", "Card corners"))
                            .child(segments(
                                "settings-card-corners",
                                [
                                    (CardCornerPreference::Half, tr(language, "默认", "Default")),
                                    (
                                        CardCornerPreference::Global,
                                        tr(language, "跟随全局", "Global"),
                                    ),
                                    (CardCornerPreference::Off, tr(language, "关闭", "Off")),
                                ],
                                card_corner.value,
                                card_corner.pending || options.is_disabled(),
                                cx,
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
                            )),
                    )
            })
            .keywords(
                [
                    "全局圆角",
                    "Global corner radius",
                    "卡片圆角",
                    "Card corners",
                    "剪贴板卡片和预览卡片。默认是全局圆角的一半。",
                    "Clipboard cards and preview cards. Default is half the global radius.",
                    "全局的一半",
                    "Half global",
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

    pub(super) fn settings_category_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = state.language;
        let display = state.display.value;
        let pending = state.display.pending;
        let owner = self.owner.clone();
        let flags = category_tab_flags(&display.category_tabs);
        let icons = [
            KitIcon::LayoutGrid,
            KitIcon::Star,
            KitIcon::FileText,
            KitIcon::Image,
            KitIcon::Link,
            KitIcon::Ellipsis,
        ];
        vec![
            SettingItem::render(move |options, _, _| {
                let owner = owner.clone();
                multi_toggle(
                    "settings-category",
                    std::array::from_fn::<_, 6, _>(|i| {
                        let (filter, zh, _, en) = CATEGORY_TAB_SPECS[i];
                        let locked = matches!(filter, None | Some(ContentCategory::All));
                        (
                            icons[i],
                            tr(language, zh, en),
                            locked || flags[i],
                            pending || locked || options.is_disabled(),
                        )
                    }),
                    options.size(),
                    move |i, checked, cx| {
                        let _ = owner.update(cx, |owner, cx| {
                            let mut next = owner.display.value;
                            set_category_tab_visible(&mut next.category_tabs, i, checked);
                            owner.save_display(next, cx);
                        });
                    },
                )
            })
            .keywords(
                CATEGORY_TAB_SPECS
                    .iter()
                    .flat_map(|&(_, zh, short, en)| [zh, short, en]),
            ),
        ]
    }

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
        let labels = [
            (KitIcon::Clock, "时间", "Time"),
            (KitIcon::CaseSensitive, "字符数", "Characters"),
            (KitIcon::HardDrive, "大小", "Size"),
            (KitIcon::AppWindow, "来源应用", "Source app"),
            (KitIcon::Hash, "序号", "Number"),
        ];
        vec![
            SettingItem::render(move |options, _, _| {
                let owner = owner.clone();
                multi_toggle(
                    "settings-card-detail",
                    std::array::from_fn::<_, 5, _>(|i| {
                        let (icon, zh, en) = labels[i];
                        (
                            icon,
                            tr(language, zh, en),
                            fields[i].1(&display),
                            pending || options.is_disabled(),
                        )
                    }),
                    options.size(),
                    move |i, checked, cx| {
                        let _ = owner.update(cx, |owner, cx| {
                            let mut next = owner.display.value;
                            fields[i].2(&mut next, checked);
                            owner.save_display(next, cx);
                        });
                    },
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
        let preview_lines = self.preview_lines.control();
        let preview_label = ("卡片预览行数", "Card preview lines");
        let position_label = ("操作栏位置", "Action bar position");
        let owner = self.owner.clone();
        let position_owner = owner.clone();
        vec![
            tiles_item(
                &[
                    "卡片密度",
                    "Card density",
                    "历史布局",
                    "History layout",
                    "列表",
                    "List",
                    "瀑布流",
                    "Masonry",
                    "置顶标识",
                    "Pin marker",
                    "燕尾缺口",
                    "Swallowtail",
                    "折角",
                    "Folded corner",
                    "双侧色条",
                    "Side bars",
                ],
                {
                    let owner = owner.clone();
                    move |options, _, cx| {
                        let layout_owner = owner.clone();
                        let density_owner = owner.clone();
                        let marker_owner = owner.clone();
                        settings_form(options)
                            .child(
                                settings_field()
                                    .label(tr(language, "历史布局", "History layout"))
                                    .child(segments(
                                        "settings-history-layout",
                                        [
                                            (HistoryLayoutMode::List, tr(language, "列表", "List")),
                                            (
                                                HistoryLayoutMode::Masonry,
                                                tr(language, "瀑布流", "Masonry"),
                                            ),
                                        ],
                                        display.layout_mode,
                                        pending || options.is_disabled(),
                                        cx,
                                        move |layout_mode, cx| {
                                            let _ = layout_owner.update(cx, |owner, cx| {
                                                owner.save_display(
                                                    DisplayPreference {
                                                        layout_mode,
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
                                    .label(tr(language, "卡片密度", "Card density"))
                                    .child(segments(
                                        "settings-card-density",
                                        [
                                            (CardDensity::Compact, tr(language, "紧凑", "Compact")),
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
                                        pending || options.is_disabled(),
                                        cx,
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
                                    )),
                            )
                            .child(
                                settings_field()
                                    .label(tr(language, "置顶标识", "Pin marker"))
                                    .child(segments(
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
                                            (
                                                PinMarkerStyle::SideBars,
                                                tr(language, "双侧色条", "Side bars"),
                                            ),
                                        ],
                                        display.pin_marker_style,
                                        pending || options.is_disabled(),
                                        cx,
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
                                    )),
                            )
                    }
                },
            ),
            tiles_item(&["瀑布流列数", "Masonry columns"], {
                let owner = owner.clone();
                move |options, _, cx| {
                    let owner = owner.clone();
                    settings_form(options).child(
                        settings_field()
                            .label(tr(language, "瀑布流列数", "Masonry columns"))
                            .child(segments(
                                "settings-masonry-columns",
                                [(2_u8, "2"), (3_u8, "3")],
                                display.masonry_columns,
                                pending
                                    || display.layout_mode != HistoryLayoutMode::Masonry
                                    || options.is_disabled(),
                                cx,
                                move |masonry_columns, cx| {
                                    let _ = owner.update(cx, |owner, cx| {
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
                }
            }),
            tiles_item(
                &[
                    preview_label.0,
                    preview_label.1,
                    position_label.0,
                    position_label.1,
                    "悬停操作栏",
                    "Hover actions",
                    "底部",
                    "Bottom",
                    "右上角",
                    "Top right",
                ],
                move |options, window, cx| {
                    let label = tr(language, preview_label.0, preview_label.1);
                    let owner = position_owner.clone();
                    settings_form(options)
                        .child(
                            settings_field()
                                .label(label)
                                .child(preview_lines(options, label, window, cx)),
                        )
                        .child(
                            settings_field()
                                .label(tr(language, position_label.0, position_label.1))
                                .child(segments(
                                    "settings-card-action-position",
                                    [
                                        (
                                            CardActionBarPosition::Bottom,
                                            tr(language, "底部", "Bottom"),
                                        ),
                                        (
                                            CardActionBarPosition::TopRight,
                                            tr(language, "右上角", "Top right"),
                                        ),
                                    ],
                                    display.action_bar_position,
                                    pending || options.is_disabled(),
                                    cx,
                                    move |action_bar_position, cx| {
                                        let _ = owner.update(cx, |owner, cx| {
                                            owner.save_display(
                                                DisplayPreference {
                                                    action_bar_position,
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
            .disabled(pending),
            tiles_item(
                &["时间格式", "Time format", "来源显示", "Source display"],
                move |options, _, cx| {
                    let time_owner = owner.clone();
                    let source_owner = owner.clone();
                    settings_form(options)
                        .child(
                            settings_field()
                                .label(tr(language, "时间格式", "Time format"))
                                .child(segments(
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
                                    pending || !display.show_time || options.is_disabled(),
                                    cx,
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
                                )),
                        )
                        .child(
                            settings_field()
                                .label(tr(language, "来源显示", "Source display"))
                                .child(segments(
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
                                    pending || !display.show_source_app || options.is_disabled(),
                                    cx,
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
                                )),
                        )
                },
            ),
        ]
    }
}
