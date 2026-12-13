use super::settings_common::{form_control, owner_state};
use super::settings_fields::settings_form;
use super::*;
use clipboard_core::preferences::FontPreference;
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::button::Button;
use gpui_kit::component::form::Field;
use gpui_kit::component::input::NumberInput;
use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::setting::SettingItem;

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

    pub(super) fn settings_fonts_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = state.language;
        let pending = state.fonts.pending;
        let fonts = &state.fonts.value;
        let roles = [
            (
                ("界面字体", "Interface font"),
                ("界面字号", "Interface font size"),
                ("设置与菜单文字", "Settings and menu text"),
                self.ui_font_select.clone(),
                self.ui_font_size.input.clone(),
                crate::fonts::resolve_ui_family(fonts),
                fonts.ui_font_size,
            ),
            (
                ("卡片字体", "Card font"),
                ("卡片字号", "Card font size"),
                ("历史卡片标题与正文", "History card title and body"),
                self.card_font_select.clone(),
                self.card_font_size.input.clone(),
                crate::fonts::resolve_card_family(fonts),
                fonts.card_font_size,
            ),
            (
                ("预览字体", "Preview font"),
                ("预览字号", "Preview font size"),
                ("悬停预览与详情", "Hover preview and details"),
                self.preview_font_select.clone(),
                self.preview_font_size.input.clone(),
                crate::fonts::resolve_preview_family(fonts),
                fonts.preview_font_size,
            ),
        ];
        let owner = self.owner.clone();
        let can_reset = !pending && *fonts != FontPreference::default();
        let terms = roles.each_ref().map(|role| [role.0, role.1, role.2]);
        vec![
            SettingItem::render(move |options, _, _| {
                let owner = owner.clone();
                // Kit's group title is text-only. Anchor the action to its line above
                // the 1 rem surface padding and 0.5 rem title gap.
                let reset = Button::new("reset-fonts")
                    .absolute()
                    .right(rems(-1.))
                    .top(rems(-2.875))
                    .h(rems(1.5))
                    .ghost()
                    .xsmall()
                    .icon(AssetIcon::RotateCcw)
                    .label(tr(language, "恢复默认", "Reset to defaults"))
                    .disabled(!can_reset || options.is_disabled())
                    .on_click(move |_, _, cx| {
                        let _ = owner.update(cx, |owner, cx| {
                            owner.save_fonts(FontPreference::default(), cx);
                        });
                    });
                v_flex()
                    .relative()
                    .w_full()
                    .gap_4()
                    .child(reset)
                    .children(roles.iter().map(
                        |&(
                            (font_zh, font_en),
                            (size_zh, size_en),
                            (sample_zh, sample_en),
                            ref select,
                            ref input,
                            ref family,
                            size,
                        )| {
                            let family = family.clone();
                            let font_label = tr(language, font_zh, font_en);
                            let size_label = tr(language, size_zh, size_en);
                            settings_form(options)
                                .child(
                                    Field::new()
                                        .flex_1()
                                        .min_w_0()
                                        .label(font_label)
                                        .child(
                                            form_control(Select::new(select), options.size())
                                                .w_full()
                                                .min_w_0()
                                                .disabled(options.is_disabled())
                                                .accessibility_label(font_label)
                                                .empty(move |_, _| {
                                                    list_surface::search_empty(tr(
                                                        language,
                                                        "没有匹配的字体",
                                                        "No matching fonts",
                                                    ))
                                                })
                                                .search_placeholder(tr(
                                                    language,
                                                    "搜索字体",
                                                    "Search fonts",
                                                )),
                                        )
                                        .description_fn(move |_, _| {
                                            div()
                                                .font_family(family.clone())
                                                .text_size(px(f32::from(size)))
                                                .whitespace_normal()
                                                .child(tr(language, sample_zh, sample_en))
                                        }),
                                )
                                .child(
                                    Field::new()
                                        .flex_none()
                                        .w(rems(11.))
                                        .label(format!("{size_label} · px"))
                                        .child(
                                            form_control(NumberInput::new(input), options.size())
                                                .w_full()
                                                .accessibility_label(size_label)
                                                .disabled(options.is_disabled()),
                                        ),
                                )
                        },
                    ))
            })
            .keywords(
                terms
                    .into_iter()
                    .flatten()
                    .flat_map(|(zh, en)| [zh, en])
                    .chain([
                        "px",
                        "字体预览",
                        "Font preview",
                        "恢复默认",
                        "Reset to defaults",
                        "重置字体",
                        "Reset fonts",
                    ]),
            )
            .disabled(pending),
        ]
    }
}
