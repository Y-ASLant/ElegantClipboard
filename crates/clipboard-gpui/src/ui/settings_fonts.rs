use super::settings_common::owner_state;
use super::settings_fields::settings_actions;
use super::settings_kit::{settings_grid, tiles_item};
use super::*;
use clipboard_core::preferences::FontPreference;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::NumberInput;
use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::setting::{SettingField, SettingItem};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FontPickerTarget {
    Ui,
    Card,
    Preview,
}

impl FontPickerTarget {
    fn default_label(self, language: LanguagePreference) -> &'static str {
        match self {
            Self::Ui => tr(language, "系统默认", "System default"),
            Self::Card => tr(language, "跟随界面字体", "Follow interface font"),
            Self::Preview => tr(language, "跟随卡片字体", "Follow card font"),
        }
    }
}

/// 下拉条目：空字体名保留为默认或继承选项的存储值。
#[derive(Clone)]
pub(super) struct FontItem {
    family: SharedString,
    label: SharedString,
}

impl SearchableListItem for FontItem {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.family
    }
}

pub(super) type FontSelectState = SelectState<SearchableVec<FontItem>>;

fn font_items(default_label: &'static str, saved_family: &str) -> Vec<FontItem> {
    let families = crate::fonts::system_font_families();
    let families = &families[..families.len().min(400)];
    let include_saved =
        !saved_family.is_empty() && !families.iter().any(|name| name.as_str() == saved_family);
    let mut items = Vec::with_capacity(families.len() + 1 + usize::from(include_saved));
    items.push(FontItem {
        family: "".into(),
        label: default_label.into(),
    });
    // Keep saved fonts selectable even if uninstalled or outside the displayed list.
    if include_saved {
        let family: SharedString = saved_family.into();
        items.push(FontItem {
            label: family.clone(),
            family,
        });
    }
    items.extend(families.iter().map(|name| FontItem {
        family: name.clone(),
        label: name.clone(),
    }));
    items
}

fn saved_family(fonts: &FontPreference, target: FontPickerTarget) -> &str {
    match target {
        FontPickerTarget::Ui => &fonts.ui_font,
        FontPickerTarget::Card => &fonts.card_font,
        FontPickerTarget::Preview => &fonts.preview_font,
    }
}

fn set_saved_family(fonts: &mut FontPreference, target: FontPickerTarget, family: &str) {
    match target {
        FontPickerTarget::Ui => fonts.ui_font = family.to_string(),
        FontPickerTarget::Card => fonts.card_font = family.to_string(),
        FontPickerTarget::Preview => fonts.preview_font = family.to_string(),
    }
}

impl SettingsWindowView {
    /// 建一个字体选择器并订阅确认事件；返回实体与必须存活的订阅。
    /// `language` 只需首屏值，后续语言切换由 `sync_font_selects` 重建列表。
    pub(super) fn bind_font_select(
        owner: &WeakEntity<ClipboardView>,
        fonts: &FontPreference,
        language: LanguagePreference,
        target: FontPickerTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<FontSelectState>, Subscription) {
        let saved = saved_family(fonts, target);
        let items = font_items(target.default_label(language), saved);
        let selected = items
            .iter()
            .position(|item| item.family.as_str() == saved)
            .unwrap_or(0);
        let select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(items),
                Some(gpui_kit::component::IndexPath::new(selected)),
                window,
                cx,
            )
            .searchable(true)
        });
        let owner = owner.clone();
        let subscription = cx.subscribe_in(
            &select,
            window,
            move |_this, _select, event: &SelectEvent<SearchableVec<FontItem>>, _window, cx| {
                let SelectEvent::Confirm(family) = event;
                let _ = owner.update(cx, |owner, cx| {
                    let mut next = owner.fonts.value.clone();
                    set_saved_family(&mut next, target, family.as_deref().unwrap_or(""));
                    owner.save_fonts(next, cx);
                });
            },
        );
        (select, subscription)
    }

    /// 偏好保存（含恢复默认）或语言变化后把三个选择器对齐到已存值。
    /// `language_changed` 时重建条目列表，让首项占位标签跟随新语言。
    pub(super) fn sync_font_selects(
        &mut self,
        fonts: &FontPreference,
        language: LanguagePreference,
        language_changed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pairs = [
            (FontPickerTarget::Ui, &self.ui_font_select),
            (FontPickerTarget::Card, &self.card_font_select),
            (FontPickerTarget::Preview, &self.preview_font_select),
        ];
        for (target, select) in pairs {
            let saved = saved_family(fonts, target);
            select.update(cx, |select, cx| {
                if language_changed {
                    select.set_items(
                        SearchableVec::new(font_items(target.default_label(language), saved)),
                        window,
                        cx,
                    );
                }
                if select.selected_value().map(|v| v.as_str()) != Some(saved) {
                    select.set_selected_value(&saved.into(), window, cx);
                }
            });
        }
    }

    /// Live sample of the three font roles, so a change is visible without
    /// leaving the page.
    pub(super) fn settings_fonts_preview_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = state.language;
        let fonts = state.fonts.value.clone();
        let owner = self.owner.clone();
        vec![tiles_item(
            &[
                "字体预览",
                "Font preview",
                "界面字体",
                "卡片字体",
                "预览字体",
            ],
            move |options, _, cx| {
                let owner = owner.clone();
                let roles = [
                    (
                        tr(language, "界面", "Interface"),
                        fonts.ui_font.clone(),
                        fonts.ui_font_size,
                        tr(language, "设置与菜单文字", "Settings and menu text"),
                    ),
                    (
                        tr(language, "卡片", "Card"),
                        fonts.card_font.clone(),
                        fonts.card_font_size,
                        tr(
                            language,
                            "历史卡片标题与正文",
                            "History card title and body",
                        ),
                    ),
                    (
                        tr(language, "预览", "Preview"),
                        fonts.preview_font.clone(),
                        fonts.preview_font_size,
                        tr(language, "悬停预览与详情", "Hover preview and details"),
                    ),
                ];
                v_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        settings_grid(3).children(roles.map(|(role, family, size, sample)| {
                            div()
                                .w_full()
                                .h_full()
                                .min_w_0()
                                .p_3()
                                .gap_1()
                                .rounded(cx.theme().radius)
                                .border_1()
                                .border_color(cx.theme().border)
                                .v_flex()
                                .child(
                                    h_flex()
                                        .w_full()
                                        .min_w_0()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(role),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(format!("{size} px")),
                                        ),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .whitespace_normal()
                                        .font_family(family.clone())
                                        .text_size(px(f32::from(size)))
                                        .child(sample),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .truncate()
                                        .child(family),
                                )
                        })),
                    )
                    .child(
                        settings_actions().child(
                            Button::new("reset-fonts")
                                .label(tr(language, "恢复默认", "Reset to defaults"))
                                .with_size(options.size())
                                .ghost()
                                .disabled(options.is_disabled())
                                .on_click(move |_, _, cx| {
                                    let _ = owner.update(cx, |owner, cx| {
                                        owner.save_fonts(FontPreference::default(), cx);
                                    });
                                }),
                        ),
                    )
            },
        )]
    }

    pub(super) fn settings_fonts_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = state.language;
        let pending = state.fonts.pending;
        let mut items = Vec::with_capacity(7);
        for (family_label, size_label, select, size_input) in [
            (
                ("界面字体", "Interface font"),
                ("界面字号", "Interface font size"),
                &self.ui_font_select,
                &self.ui_font_size,
            ),
            (
                ("卡片字体", "Card font"),
                ("卡片字号", "Card font size"),
                &self.card_font_select,
                &self.card_font_size,
            ),
            (
                ("预览字体", "Preview font"),
                ("预览字号", "Preview font size"),
                &self.preview_font_select,
                &self.preview_font_size,
            ),
        ] {
            let select = select.clone();
            let family_a11y = tr(language, family_label.0, family_label.1);
            let input = size_input.input().clone();
            let size_a11y = tr(language, size_label.0, size_label.1);
            items.push(
                self.setting(
                    family_label,
                    SettingField::render(move |options, _, _| {
                        Select::new(&select)
                            .with_size(options.size())
                            .w_48()
                            .max_w_full()
                            .disabled(options.is_disabled())
                            .accessibility_label(family_a11y)
                            .search_placeholder(tr(language, "搜索字体", "Search fonts"))
                    }),
                )
                .disabled(pending),
            );
            items.push(
                self.setting(
                    size_label,
                    SettingField::render(move |options, _, cx| {
                        NumberInput::new(&input)
                            .with_size(options.size())
                            .w(rems(9.))
                            .max_w_full()
                            .disabled(options.is_disabled())
                            .accessibility_label(size_a11y)
                            .suffix(
                                div()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("px"),
                            )
                    }),
                )
                .disabled(pending),
            );
        }
        items
    }
}
