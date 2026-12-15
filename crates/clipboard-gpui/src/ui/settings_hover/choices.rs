use super::super::list_surface::{ChoiceList, choice_index};
use super::*;
use gpui_kit::component::{
    combobox::{Caret, Combobox, ComboboxEvent, ComboboxState},
    searchable_list::SearchableListItem,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Content {
    Image,
    Text,
    Files,
}

impl Content {
    const ALL: [Self; 3] = [Self::Image, Self::Text, Self::Files];

    fn selected(self, preference: HoverPreviewPreference) -> bool {
        match self {
            Self::Image => preference.image,
            Self::Text => preference.text,
            Self::Files => preference.files,
        }
    }

    fn label(self) -> SettingLabel {
        match self {
            Self::Image => ("图片", "Images"),
            Self::Text => ("文本", "Text"),
            Self::Files => ("文件", "Files"),
        }
    }

    fn icon(self) -> KitIcon {
        match self {
            Self::Image => KitIcon::Image,
            Self::Text => KitIcon::Type,
            Self::Files => KitIcon::Folder,
        }
    }
}

#[derive(Clone, Copy)]
struct Choice {
    content: Content,
    language: LanguagePreference,
}

impl Choice {
    fn items(language: LanguagePreference) -> ChoiceList<Self> {
        ChoiceList::new(Content::ALL.map(|content| Self { content, language }))
    }
}

impl SearchableListItem for Choice {
    type Value = Content;

    fn value(&self) -> &Content {
        &self.content
    }

    fn title(&self) -> SharedString {
        let (zh, en) = self.content.label();
        tr(self.language, zh, en).into()
    }

    fn matches(&self, query: &str) -> bool {
        let (zh, en) = self.content.label();
        zh.contains(query)
            || en
                .to_ascii_lowercase()
                .contains(&query.to_ascii_lowercase())
    }

    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        h_flex()
            .gap_2()
            .child(Icon::new(self.content.icon()).small())
            .child(self.title())
    }
}

pub(in crate::ui) struct HoverChoices {
    owner: WeakEntity<ClipboardView>,
    combo: Entity<ComboboxState<ChoiceList<Choice>>>,
    language: LanguagePreference,
    // The owner retains its last confirmed value until the worker replies.
    requested: Option<HoverPreviewPreference>,
    _subscription: Subscription,
}

impl HoverChoices {
    pub(in crate::ui) fn new(
        owner: &Entity<ClipboardView>,
        window: &mut Window,
        cx: &mut Context<SettingsWindowView>,
    ) -> Self {
        let state = owner.read(cx);
        let language = state.language;
        let selected = Content::ALL
            .into_iter()
            .enumerate()
            .filter(|(_, content)| content.selected(state.hover_preference.value))
            .map(|(index, _)| choice_index(index))
            .collect();
        let combo = cx.new(|cx| {
            ComboboxState::new(Choice::items(language), selected, window, cx)
                .multiple(true)
                .searchable(true)
        });
        let subscription = cx.subscribe_in(&combo, window, |this, _, event, window, cx| {
            if let ComboboxEvent::Change(values) = event {
                this.hover_choices.change(values, window, cx);
            }
        });
        Self {
            owner: owner.downgrade(),
            combo,
            language,
            requested: None,
            _subscription: subscription,
        }
    }

    fn change(
        &mut self,
        values: &[Content],
        window: &mut Window,
        cx: &mut Context<SettingsWindowView>,
    ) {
        let _ = self.owner.update(cx, |owner, cx| {
            // A list that was already open can still dispatch another choice while disabled.
            if !owner.hover_preference.pending {
                let next = HoverPreviewPreference {
                    image: values.contains(&Content::Image),
                    text: values.contains(&Content::Text),
                    files: values.contains(&Content::Files),
                    ..owner.hover_preference.value
                };
                owner.save_hover_preference(next, cx);
                self.requested = owner.hover_preference.pending.then_some(next);
            }
        });
        // Also cover a rejected send, for which there may be no owner notification.
        self.sync(window, cx);
    }

    pub(in crate::ui) fn sync(
        &mut self,
        window: &mut Window,
        cx: &mut Context<SettingsWindowView>,
    ) {
        let Some(state) = owner_state(&self.owner, cx) else {
            return;
        };
        let language = state.language;
        if !state.hover_preference.pending {
            self.requested = None;
        }
        let preference = self.requested.unwrap_or(state.hover_preference.value);
        let selection = self.combo.read(cx).selection();
        let relabel = self.language != language;
        if !relabel
            && Content::ALL.into_iter().all(|kind| {
                kind.selected(preference) == selection.iter().any(|(_, item)| item.content == kind)
            })
        {
            return;
        }
        self.language = language;
        let selected = Content::ALL
            .into_iter()
            .filter(|kind| kind.selected(preference))
            .collect::<Vec<_>>();
        self.combo.update(cx, |combo, cx| {
            if relabel {
                combo.set_items(Choice::items(language), window, cx);
            }
            // Resolve even filtered-out items and refresh the trigger's cloned labels.
            combo.set_selected_values(&selected, window, cx);
        });
    }

    pub(super) fn field(&self) -> SettingField<SharedString> {
        let combo = self.combo.clone();
        let language = self.language;
        SettingField::render(move |options, _, _| {
            div().w_64().max_w_full().child(
                settings_common::form_control(Combobox::new(&combo), options.size())
                    .w_full()
                    .disabled(options.is_disabled())
                    .empty(move |_, _| {
                        list_surface::search_empty(tr(
                            language,
                            "没有匹配的类型",
                            "No matching types",
                        ))
                    })
                    .search_placeholder(tr(language, "搜索内容类型", "Search content types"))
                    .render_trigger(move |trigger, _, cx| {
                        let muted = cx.theme().muted_foreground;
                        h_flex()
                            .w_full()
                            .gap_2()
                            .justify_between()
                            .child(
                                h_flex()
                                    .min_w_0()
                                    .gap_2()
                                    .when(trigger.selection().is_empty(), |row| {
                                        row.text_color(muted).child(tr(language, "不预览", "None"))
                                    })
                                    .children(trigger.selection().iter().map(|(_, item)| {
                                        h_flex()
                                            .gap_1()
                                            .child(Icon::new(item.content.icon()).xsmall())
                                            .child(item.title())
                                    })),
                            )
                            .child(Caret::new(trigger.size()).text_color(muted))
                    }),
            )
        })
    }
}
