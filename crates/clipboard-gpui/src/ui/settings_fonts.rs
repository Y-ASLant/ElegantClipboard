use super::settings_common::{form_control, owner_state};
use super::settings_fields::{SettingLabel, settings_form};
use super::*;
use clipboard_core::preferences::FontPreference;
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::button::Button;
use gpui_kit::component::form::Field;
use gpui_kit::component::input::NumberInput;
use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::setting::SettingItem;
use gpui_kit::component::tooltip::Tooltip;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FontPickerTarget {
    Ui,
    Card,
    Preview,
}

impl FontPickerTarget {
    fn labels(self) -> [SettingLabel; 3] {
        match self {
            Self::Ui => [
                ("界面字体", "Interface font"),
                ("界面字号", "Interface font size"),
                ("设置与菜单文字", "Settings and menu text"),
            ],
            Self::Card => [
                ("卡片字体", "Card font"),
                ("卡片字号", "Card font size"),
                ("历史卡片标题与正文", "History card title and body"),
            ],
            Self::Preview => [
                ("预览字体", "Preview font"),
                ("预览字号", "Preview font size"),
                ("悬停预览与详情", "Hover preview and details"),
            ],
        }
    }

    fn label(self, title: &'static str, sample: &'static str, cx: &App) -> Stateful<Div> {
        h_flex()
            .id(title)
            .items_center()
            .gap_1()
            .child(title)
            .child(
                Icon::new(AssetIcon::Info)
                    .xsmall()
                    .text_color(cx.theme().muted_foreground),
            )
            .when(!GlobalState::is_in_deferred_context(cx), |label| {
                label.tooltip(move |window, cx| {
                    Tooltip::element(move |_, cx| {
                        let fonts = crate::design_system::active_fonts(cx);
                        let font = match self {
                            Self::Ui => &fonts.ui,
                            Self::Card => &fonts.card,
                            Self::Preview => &fonts.preview,
                        };
                        v_flex()
                            .py_0p5()
                            .gap_1()
                            .font_normal()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(sample),
                            )
                            .child(
                                div()
                                    .font_family(font.family.clone())
                                    .text_size(font.size)
                                    .line_height(relative(1.4))
                                    .child("Aa 123 中文"),
                            )
                    })
                    .build(window, cx)
                })
            })
    }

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

fn font_items(default_label: &'static str, saved_family: &str) -> (SearchableVec<FontItem>, usize) {
    let families = crate::fonts::system_font_families();
    let selected = if saved_family.is_empty() {
        Some(0)
    } else {
        families
            .iter()
            .position(|name| name.as_str() == saved_family)
            .map(|ix| ix + 1)
    };
    let mut items = Vec::with_capacity(families.len() + 1 + usize::from(selected.is_none()));
    items.push(FontItem {
        family: "".into(),
        label: default_label.into(),
    });
    // Keep saved fonts selectable even if uninstalled or outside the displayed list.
    if selected.is_none() {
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
    (SearchableVec::new(items), selected.unwrap_or(1))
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
        let (items, selected) = font_items(target.default_label(language), saved);
        let select = cx.new(|cx| {
            SelectState::new(
                items,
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
                    let (items, _) = font_items(target.default_label(language), saved);
                    select.set_items(items, window, cx);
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
                FontPickerTarget::Ui,
                self.ui_font_select.clone(),
                self.ui_font_size.input.clone(),
            ),
            (
                FontPickerTarget::Card,
                self.card_font_select.clone(),
                self.card_font_size.input.clone(),
            ),
            (
                FontPickerTarget::Preview,
                self.preview_font_select.clone(),
                self.preview_font_size.input.clone(),
            ),
        ];
        let owner = self.owner.clone();
        let can_reset = !pending && *fonts != FontPreference::default();
        let terms = roles.each_ref().map(|(role, ..)| role.labels());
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
                    .children(roles.iter().map(|&(role, ref select, ref input)| {
                        let [
                            (font_zh, font_en),
                            (size_zh, size_en),
                            (sample_zh, sample_en),
                        ] = role.labels();
                        let font_label = tr(language, font_zh, font_en);
                        let sample = tr(language, sample_zh, sample_en);
                        let size_label = tr(language, size_zh, size_en);
                        settings_form(options)
                            .child(
                                Field::new()
                                    .flex_1()
                                    .min_w_0()
                                    .label_fn(move |_, cx| role.label(font_label, sample, cx))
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
                                    ),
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
                    }))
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
