use super::settings_fields::{SettingLabel, add_setting_keywords};
use super::*;
use gpui_kit::component::{
    group_box::GroupBoxVariant,
    setting::{SettingGroup, SettingItem, SettingPage, SettingSection, Settings},
    text::Text,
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
        ],
    ),
];

impl SettingsPage {
    fn label(self) -> SettingLabel {
        match self {
            Self::General => ("常规", "General"),
            Self::Shortcuts => ("快捷键", "Shortcuts"),
            Self::Translation => ("翻译", "Translation"),
            Self::Appearance => ("外观", "Appearance"),
            Self::List => ("列表", "List"),
            Self::Capture => ("采集", "Capture"),
            Self::Storage => ("存储", "Storage"),
            Self::Sync => ("同步", "Sync"),
            Self::About => ("关于", "About"),
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::General => IconName::Settings,
            Self::Shortcuts => IconName::SquareTerminal,
            Self::Translation => IconName::FileText,
            Self::Appearance => IconName::Palette,
            Self::List => IconName::Eye,
            Self::Capture => IconName::Copy,
            Self::Storage => IconName::HardDrive,
            Self::Sync => IconName::RefreshCw,
            Self::About => IconName::Info,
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
                    title,
                    description,
                    keywords,
                    ..
                } => {
                    terms.push(title.clone());
                    if let Some(Text::String(description)) = description {
                        terms.push(description.clone());
                    }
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
                    .gap_1()
                    .px_4()
                    .py_3()
                    .text_lg()
                    .font_semibold(),
            );
        let group =
            |title: Option<SettingLabel>, aliases: &[&'static str], items: Vec<SettingItem>| {
                let mut group = SettingGroup::new().variant(GroupBoxVariant::Normal);
                if let Some((zh, en)) = title {
                    group = group.gap_2().title(tr(language, zh, en));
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
        let tiles = |title, aliases: &[&'static str], items| group(Some(title), aliases, items);
        let rows = |title, aliases: &[&'static str], items| {
            tiles(title, aliases, items).variant(GroupBoxVariant::Outline)
        };
        let mut actions = match page {
            SettingsPage::Translation => self.settings_translation_action_items(cx),
            SettingsPage::Sync => self.settings_webdav_action_items(cx),
            _ => Vec::new(),
        };
        let mut draft =
            |title: Option<SettingLabel>, aliases: &[&'static str], items: Vec<SettingItem>| {
                link_form_actions(&mut actions, title, aliases, &items);
                group(title, aliases, items)
            };
        let copy = |zh, en| tr(language, zh, en);
        match page {
            SettingsPage::General => page_view.groups([
                tiles(("窗口位置", "Window position"), &[], self.settings_positioning_items(cx)),
                rows(("窗口行为", "Window behavior"), &[], self.settings_behavior_items(cx)),
                rows(("开机启动", "Startup"), &[], self.settings_startup_items(cx)),
                tiles(
                    ("反馈音", "Feedback sounds"),
                    &["音效", "Audio", "复制音效", "粘贴音效"],
                    self.settings_audio_items(cx),
                ),
                rows(("诊断", "Diagnostics"), &[], self.settings_diagnostics_items(cx)),
            ]),
            SettingsPage::Shortcuts => page_view.groups([
                rows(("唤出", "Open history"), &[], self.settings_shortcut_items(cx)),
                rows(("快速粘贴", "Quick paste"), &[], self.settings_quick_paste_items(cx))
                    .description(copy(
                        "从其他应用粘贴当前分组靠前的记录，默认关闭。",
                        "Paste top items in the current group from other apps. Off by default.",
                    )),
                tiles(
                    ("粘贴槽位", "Paste slots"),
                    &["快速粘贴", "Quick paste", "普通槽位", "Recent slots", "收藏槽位", "Favorite slots"],
                    vec![self.settings_paste_slots_item(cx)],
                ),
            ]),
            SettingsPage::Translation => page_view.description(copy(
                "保存后应用服务、语言与划词快捷键的更改。",
                "Save to apply changes to the provider, languages, and selection shortcut.",
            )).groups([
                draft(None, &[], self.settings_translation_toggle_items(cx)),
                draft(
                    Some(("服务与语言", "Provider and languages")),
                    &[],
                    self.settings_translation_service_items(cx),
                ).variant(GroupBoxVariant::Outline),
                draft(
                    Some(("划词翻译", "Selection translation")),
                    &["快捷键", "Shortcut"],
                    self.settings_translation_shortcut_items(cx),
                ).variant(GroupBoxVariant::Outline),
                rows(("操作", "Actions"), &[], actions),
            ]),
            SettingsPage::Appearance => page_view.groups([
                rows(("语言与主题", "Language and theme"), &[], self.settings_language_theme_items(cx)),
                rows(("圆角与材质", "Corners and material"), &[], self.settings_radius_material_items(cx)),
                rows(("字体", "Fonts"), &[], self.settings_fonts_items(cx)),
            ]),
            SettingsPage::List => page_view.groups([
                tiles(
                    ("分类筛选标签", "Category filter tabs"),
                    &["历史列表", "History list", "显示", "Display"],
                    self.settings_category_items(cx),
                ),
                rows(
                    ("卡片外观", "Card appearance"),
                    &["历史列表", "History list", "显示", "Display"],
                    self.settings_card_layout_items(cx),
                ),
                rows(
                    ("卡片信息", "Card details"),
                    &["历史列表", "History list", "显示", "Display"],
                    self.settings_card_detail_items(cx),
                ),
                tiles(
                    ("悬停预览", "Hover preview"),
                    &["显示", "Display"],
                    self.settings_hover_items(cx),
                ),
                rows(
                    ("悬停参数", "Hover tuning"),
                    &["悬停预览", "Hover preview", "显示", "Display"],
                    self.settings_hover_behavior_items(cx),
                ),
                tiles(("待办", "TODO"), &["显示", "Display"], self.settings_todo_items(cx)),
                rows(("待办卡片", "TODO cards"), &["显示", "Display"], self.settings_todo_density_items(cx)),
            ]),
            SettingsPage::Capture => page_view.groups([
                tiles(("内容类型", "Content types"), &["监听"], self.settings_monitor_items(cx))
                    .description(copy("至少保留一种。", "Keep at least one content type.")),
                rows(("采集格式", "Capture formats"), &["监听"], self.settings_capture_formats_items(cx)),
                tiles(("去重", "Deduplication"), &["监听"], self.settings_dedup_items(cx)),
                rows(("来源应用", "Source apps"), &["监听", "应用过滤", "App filter"], self.settings_app_filter_items(cx)),
            ]),
            SettingsPage::Storage => page_view.groups([
                tiles(("数据概览", "Data overview"), &["数据", "Data"], self.settings_overview_items(cx)),
                {
                    let description = (
                        "每个分组独立限制；置顶和收藏不计入、不自动删除。0 表示关闭该限制。",
                        "Limits apply per group. Pinned and favorite items are excluded and protected. 0 disables a limit.",
                    );
                    rows(("保留", "Retention"), &["数据", "Data", description.0, description.1], self.settings_retention_items(cx))
                        .description(copy(description.0, description.1))
                },
                tiles(("每日条数", "Daily counts"), &["数据", "Data"], self.settings_daily_counts_items(cx))
                    .description(copy(
                        "最近 7 天每天保存的剪贴板记录数（含今天）。",
                        "Retained clipboard items per day for the past 7 days, including today.",
                    )),
                rows(
                    ("本机", "Local"),
                    &["数据", "Data", "删除全部历史", "Delete all history", "本地数据", "Local data"],
                    self.settings_storage_items(cx),
                ),
                rows(("导入与恢复", "Import & restore"), &["数据", "Data"], self.settings_import_items(cx))
                    .description(copy(
                        "导入/恢复写入当前保存位置（可先在「本机」更改），会替换该处历史并重启。旧版 ZIP 只导入历史与媒体；GPUI 备份含设置。重置应用可勾选设置、保存位置与历史，默认勾选前两项。",
                        "Import or restore replaces history in the current save location, then restarts. You can change the location under Local first. Legacy ZIPs contain history and media only; GPUI backups include settings. Reset app lets you choose settings, save location, and history; the first two are checked by default.",
                    )),
            ]),
            SettingsPage::Sync => page_view.description(copy(
                "通过 WebDAV 同步剪贴板；更改连接和同步选项后需要保存。",
                "Sync your clipboard over WebDAV. Save changes to the connection or sync options.",
            )).groups([
                tiles(("同步状态", "Sync status"), &["WebDAV"], self.settings_webdav_status_items(cx)),
                draft(Some(("连接", "Connection")), &["WebDAV"], self.settings_webdav_connection_items(cx)).variant(GroupBoxVariant::Outline),
                draft(Some(("同步内容", "Sync content")), &["WebDAV", "同步选项", "Sync options"], self.settings_webdav_selection_items(cx)),
                draft(Some(("限制与计划", "Limits and schedule")), &["WebDAV", "同步选项", "Sync options"], self.settings_webdav_limits_items(cx)).variant(GroupBoxVariant::Outline),
                rows(("同步操作", "Sync actions"), &["WebDAV"], actions),
            ]),
            SettingsPage::About => page_view.group(group(None, &[], self.settings_about_items(cx))),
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        let navigation = self.navigation.clone();
        let settings = SECTIONS
            .into_iter()
            .fold(
                Settings::new(SETTINGS_ID)
                    .state(&navigation)
                    .with_size(gpui_kit::component::Size::Medium)
                    .sidebar_width(SIDEBAR_WIDTH)
                    .sidebar_size_range(px(200.)..px(300.))
                    .sidebar_style(&StyleRefinement::default().bg(cx.theme().sidebar))
                    .with_group_variant(GroupBoxVariant::Outline),
                |settings, ((zh, en), pages)| {
                    settings.section(
                        SettingSection::new(tr(language, zh, en))
                            .pages(pages.iter().map(|&page| self.settings_page(page, cx))),
                    )
                },
            )
            .page(self.settings_page(SettingsPage::About, cx));
        shell.child(
            div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                // A single theme scrim keeps text legible over native materials.
                .when(
                    window_effect::active(cx).effect != WindowEffect::Opaque,
                    |pane| pane.bg(cx.theme().group_box),
                )
                .child(settings),
        )
    }
}

#[cfg(test)]
mod page_order {
    use super::{SECTIONS, SettingsPage::*};

    #[test]
    fn settings_open_at_the_requested_sidebar_page() {
        assert_eq!(
            SECTIONS.map(|(_, pages)| pages),
            [
                [General, Shortcuts, Translation].as_slice(),
                [Appearance, List].as_slice(),
                [Capture, Storage, Sync].as_slice(),
            ]
        );
        for (index, &page) in SECTIONS
            .iter()
            .flat_map(|(_, pages)| pages.iter())
            .chain(&[About])
            .enumerate()
        {
            assert_eq!(page as usize, index);
        }
    }
}
