use super::settings_fields::{SettingLabel, add_setting_keywords};
use super::*;
use gpui_kit::assets::IconName as KitIcon;
use gpui_kit::component::{
    group_box::GroupBoxVariant,
    setting::{SettingGroup, SettingItem, SettingPage, SettingSection, Settings},
};

const SETTINGS_ID: &str = "clipboard-settings";
const SIDEBAR_WIDTH: Pixels = px(212.);

const SECTIONS: [(SettingLabel, &[SettingsPage]); 3] = [
    (
        ("使用", "Use"),
        &[
            SettingsPage::General,
            SettingsPage::Shortcuts,
            SettingsPage::Translation,
            SettingsPage::Notifications,
        ],
    ),
    (
        ("外观", "Appearance"),
        &[SettingsPage::Appearance, SettingsPage::List],
    ),
    (
        ("数据", "Data"),
        &[
            SettingsPage::Capture,
            SettingsPage::Storage,
            SettingsPage::Sync,
            SettingsPage::About,
        ],
    ),
];

impl SettingsPage {
    fn label(self) -> SettingLabel {
        match self {
            Self::General => ("常规", "General"),
            Self::Shortcuts => ("快捷键", "Shortcuts"),
            Self::Translation => ("翻译", "Translation"),
            Self::Notifications => ("通知", "Notifications"),
            Self::Appearance => ("外观", "Appearance"),
            Self::List => ("列表", "List"),
            Self::Capture => ("采集", "Capture"),
            Self::Storage => ("存储", "Storage"),
            Self::Sync => ("同步", "Sync"),
            Self::About => ("关于", "About"),
        }
    }

    fn icon(self) -> KitIcon {
        match self {
            Self::General => KitIcon::Settings,
            Self::Shortcuts => KitIcon::Keyboard,
            Self::Translation => KitIcon::Languages,
            Self::Notifications => KitIcon::Bell,
            Self::Appearance => KitIcon::Palette,
            Self::List => KitIcon::List,
            Self::Capture => KitIcon::Clipboard,
            Self::Storage => KitIcon::HardDrive,
            Self::Sync => KitIcon::Cloud,
            Self::About => KitIcon::Info,
        }
    }
}

// Kit filters each item independently. Carry the form's searchable metadata
// into the action row so its save button and validation feedback stay together.
fn link_form_actions(
    actions: &mut [SettingItem],
    title: Option<SettingLabel>,
    aliases: &[&'static str],
    fields: &[SettingItem],
) {
    for action in actions {
        let terms = match action {
            SettingItem::Item { keywords, .. } | SettingItem::Element { keywords, .. } => keywords,
        };
        if let Some((zh, en)) = title {
            terms.extend([SharedString::from(zh), SharedString::from(en)]);
        }
        terms.extend(aliases.iter().copied().map(SharedString::from));
        for field in fields {
            let keywords = match field {
                SettingItem::Item {
                    title, keywords, ..
                } => {
                    terms.push(title.clone());
                    keywords
                }
                SettingItem::Element { keywords, .. } => keywords,
            };
            terms.extend_from_slice(keywords);
        }
    }
}

impl SettingsWindowView {
    fn settings_page(&self, page: SettingsPage, cx: &mut Context<Self>) -> SettingPage {
        let language = self.language;
        let (zh, en) = page.label();
        let page_view = SettingPage::new(tr(language, zh, en))
            .icon(page.icon())
            .default_open(self.navigation.read(cx).selected_index().page_ix == page as usize)
            .header_style(
                &StyleRefinement::default()
                    .px_5()
                    .py_2()
                    .bg(cx.theme().group_box)
                    .text_lg()
                    .font_semibold(),
            );
        let build_group =
            |title: Option<SettingLabel>, aliases: &[&'static str], items: Vec<SettingItem>| {
                let mut group = SettingGroup::new().gap_2();
                if let Some((zh, en)) = title {
                    group = group.title(tr(language, zh, en));
                }
                group.items(items.into_iter().map(|item| {
                    let item = add_setting_keywords(item, &[zh, en]);
                    let item = match title {
                        Some((zh, en)) => add_setting_keywords(item, &[zh, en]),
                        None => item,
                    };
                    add_setting_keywords(item, aliases)
                }))
            };
        let group =
            |title, aliases: &[&'static str], items| build_group(Some(title), aliases, items);
        let mut actions = match page {
            SettingsPage::Translation => self.settings_translation_action_items(cx),
            SettingsPage::Sync => self.settings_webdav_action_items(cx),
            _ => Vec::new(),
        };
        let mut draft =
            |title: Option<SettingLabel>, aliases: &[&'static str], items: Vec<SettingItem>| {
                link_form_actions(&mut actions, title, aliases, &items);
                build_group(title, aliases, items)
            };
        match page {
            SettingsPage::General => page_view.groups([
                group(
                    ("窗口位置", "Window position"),
                    &[],
                    self.settings_positioning_items(cx),
                ),
                group(
                    ("窗口行为", "Window behavior"),
                    &[],
                    self.settings_behavior_items(cx),
                ),
                group(
                    ("开机启动", "Startup"),
                    &[],
                    self.settings_startup_items(cx),
                ),
                group(
                    ("诊断", "Diagnostics"),
                    &[],
                    self.settings_diagnostics_items(cx),
                ),
            ]),
            SettingsPage::Shortcuts => page_view.groups([
                group(
                    ("按键绑定", "Key bindings"),
                    &["唤出", "Open history"],
                    self.settings_shortcut_items(cx),
                ),
                 group(
                     ("文本粘贴", "Text paste"),
                     &["纯文本", "Plain text", "原格式", "Original format"],
                     self.settings_plain_text_paste_items(cx),
                 ),
                group(
                    ("快速粘贴", "Quick paste"),
                    &[],
                    self.settings_quick_paste_items(cx),
                ),
                group(
                    ("粘贴槽位", "Paste slots"),
                    &[
                        "快速粘贴",
                        "Quick paste",
                        "普通槽位",
                        "Recent slots",
                        "收藏槽位",
                        "Favorite slots",
                    ],
                    vec![self.settings_paste_slots_item(cx)],
                ),
            ]),
            SettingsPage::Translation => page_view.groups([
                draft(
                    None,
                    &["翻译开关", "Translation switches"],
                    self.settings_translation_toggle_items(cx),
                ),
                draft(
                    Some(("服务与语言", "Provider and languages")),
                    &[],
                    self.settings_translation_service_items(cx),
                ),
                draft(
                    Some(("划词翻译", "Selection translation")),
                    &["快捷键", "Shortcut"],
                    self.settings_translation_shortcut_items(cx),
                ),
                group(("操作", "Actions"), &[], actions),
            ]),
            SettingsPage::Notifications => page_view.groups([
                build_group(None, &["全局通知", "Notifications"], self.settings_notification_items(cx)),
                group(
                    ("通知类型", "Notify me about"),
                    &[],
                    self.settings_notification_events(cx),
                ),
                group(
                    ("显示方式", "Appearance"),
                    &[],
                    self.settings_notification_appearance(cx),
                ),
                group(
                    ("反馈音效", "Feedback sounds"),
                    &["音效", "声音", "Audio", "复制音效", "粘贴音效"],
                    self.settings_audio_items(cx),
                ),
            ]),
            SettingsPage::Appearance => page_view.groups([
                group(
                    ("语言与主题", "Language and theme"),
                    &[],
                    self.settings_language_theme_items(cx),
                ),
                group(
                    ("圆角与材质", "Corners and material"),
                    &[],
                    self.settings_radius_material_items(cx),
                ),
                group(("字体", "Fonts"), &[], self.settings_fonts_items(cx)),
            ]),
            SettingsPage::List => page_view.groups([
                group(
                    ("面板信息", "Panel details"),
                    &["历史列表", "History list", "显示", "Display"],
                    self.settings_panel_detail_items(cx),
                ),
                group(
                    ("分类筛选标签", "Category filter tabs"),
                    &["历史列表", "History list", "显示", "Display"],
                    self.settings_category_items(cx),
                ),
                group(
                    ("卡片外观", "Card appearance"),
                    &["历史列表", "History list", "显示", "Display"],
                    self.settings_card_layout_items(cx),
                ),
                group(
                    ("卡片信息", "Card details"),
                    &["历史列表", "History list", "显示", "Display"],
                    self.settings_card_detail_items(cx),
                ),
                group(
                    ("悬停预览", "Hover preview"),
                    &["显示", "Display"],
                    self.settings_hover_items(cx),
                ),
                group(
                    ("悬停参数", "Hover tuning"),
                    &["悬停预览", "Hover preview", "显示", "Display"],
                    self.settings_hover_behavior_items(cx),
                ),
                group(
                    ("待办", "TODO"),
                    &["显示", "Display"],
                    self.settings_todo_items(cx),
                ),
                group(
                    ("待办卡片", "TODO cards"),
                    &["显示", "Display"],
                    self.settings_todo_density_items(cx),
                ),
            ]),
            SettingsPage::Capture => page_view.groups([
                group(
                    ("内容类型", "Content types"),
                    &["监听"],
                    self.settings_monitor_items(cx),
                ),
                group(
                    ("采集格式", "Capture formats"),
                    &["监听"],
                    self.settings_capture_formats_items(cx),
                ),
                group(
                    ("去重", "Deduplication"),
                    &["监听"],
                    self.settings_dedup_items(cx),
                ),
                group(
                    ("来源应用", "Source apps"),
                    &["监听", "应用过滤", "App filter"],
                    self.settings_app_filter_items(cx),
                ),
            ]),
            SettingsPage::Storage => page_view.groups([
                group(
                    ("数据概览", "Data overview"),
                    &["数据", "Data"],
                    self.settings_overview_items(cx),
                ),
                group(
                    ("保留", "Retention"),
                    &[
                        "数据",
                        "Data",
                        "每个分组独立限制；置顶和收藏不计入、不自动删除。0 表示关闭该限制。",
                        "Limits apply per group. Pinned and favorite items are excluded and protected. 0 disables a limit.",
                    ],
                    self.settings_retention_items(cx),
                ),
                group(
                    ("每日条数 · 近 7 天", "Daily counts · Last 7 days"),
                    &["数据", "Data"],
                    self.settings_daily_counts_items(cx),
                ),
                group(
                    ("数据管理", "Data management"),
                    &[
                        "本机",
                        "Local",
                        "数据",
                        "Data",
                        "删除全部历史",
                        "Delete all history",
                        "本地数据",
                        "Local data",
                    ],
                    self.settings_storage_items(cx),
                ),
                group(
                    ("导入与恢复", "Import & restore"),
                    &["数据", "Data"],
                    self.settings_import_items(cx),
                ),
            ]),
            SettingsPage::Sync => page_view.groups([
                group(
                    ("同步状态", "Sync status"),
                    &["WebDAV"],
                    self.settings_webdav_status_items(cx),
                ),
                draft(
                    Some(("连接", "Connection")),
                    &["WebDAV"],
                    self.settings_webdav_connection_items(cx),
                ),
                draft(
                    Some(("同步内容", "Sync content")),
                    &["WebDAV", "同步选项", "Sync options"],
                    self.settings_webdav_selection_items(cx),
                ),
                draft(
                    Some(("限制与计划", "Limits and schedule")),
                    &["WebDAV", "同步选项", "Sync options"],
                    self.settings_webdav_limits_items(cx),
                ),
                group(("同步操作", "Sync actions"), &["WebDAV"], actions),
            ]),
            SettingsPage::About => page_view.group(build_group(None, &[], self.settings_about_items(cx))),
        }
    }
}

fn settings_title_bar(language: LanguagePreference, cx: &App) -> TitleBar {
    TitleBar::new().bg(cx.theme().sidebar).child(
        div()
            .text_size(cx.theme().font_size)
            .font_family(cx.theme().font_family.clone())
            .font_medium()
            .child(tr(language, "设置", "Settings")),
    )
}

impl Render for SettingsWindowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let language = self.language;
        let shell = window_shell(cx).child(settings_title_bar(language, cx));
        if self.owner.upgrade().is_none() {
            return shell.child(div().p_3().child(
                Alert::error(
                    "settings-owner-unavailable",
                    tr(
                        language,
                        "主窗口已关闭，无法继续更改设置。请关闭此窗口并重新启动应用。",
                        "The main window is no longer available. Close this window and restart the app to change settings.",
                    ),
                )
                .small()
                .min_w_0()
                .whitespace_normal(),
            ));
        }
        self.sync_translation_models(window, cx);
        let navigation = self.navigation.clone();
        let settings = SECTIONS.into_iter().fold(
            Settings::new(SETTINGS_ID)
                .state(&navigation)
                .with_size(gpui_kit::component::Size::Medium)
                .sidebar_width(SIDEBAR_WIDTH)
                .sidebar_size_range(px(200.)..px(300.))
                .sidebar_style(&StyleRefinement::default().bg(cx.theme().sidebar))
                .with_group_variant(GroupBoxVariant::Fill),
            |settings, ((zh, en), pages)| {
                settings.section(
                    SettingSection::new(tr(language, zh, en))
                        .pages(pages.iter().map(|&page| self.settings_page(page, cx))),
                )
            },
        );
        let settings = div().size_full().child(settings);
        let settings = if cx.reduce_motion() {
            settings.into_any_element()
        } else {
            settings
                .with_animation(
                    "settings-window-content",
                    Animation::new(crate::motion::PANEL_IN).with_easing(ease_out_quint()),
                    |element, progress| {
                        element
                            .top(px(visual::SPACE_3 * (1. - progress)))
                            .opacity(progress)
                    },
                )
                .into_any_element()
        };
        shell.child(
            div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .bg(
                    if window_effect::active(cx).effect == WindowEffect::Opaque {
                        cx.theme().muted
                    } else {
                        cx.theme().group_box
                    },
                )
                .child(settings),
        )
    }
}

#[cfg(test)]
mod page_order {
    use super::SECTIONS;

    #[test]
    fn settings_open_at_the_requested_sidebar_page() {
        for (index, &page) in SECTIONS
            .iter()
            .flat_map(|(_, pages)| pages.iter())
            .enumerate()
        {
            assert_eq!(page as usize, index);
        }
    }
}
