use super::super::settings_common::form_control;
use super::super::translation_events::translation_error;
use super::*;
use clipboard_platform::translation::TranslationError;
use gpui_kit::assets::IconName as KitIcon;
use gpui_kit::component::{
    combobox::{Caret, Combobox, ComboboxEvent, ComboboxState},
    setting::{SettingField, SettingItem},
};

type ModelSelect = ComboboxState<ChoiceList<SharedString>>;

#[derive(Clone, PartialEq, Eq)]
struct Source {
    protocol: LlmProtocol,
    endpoint: SharedString,
    key: SharedString,
    proxy: ProxyMode,
    proxy_url: SharedString,
}

impl Source {
    fn saved(&self, config: &TranslationConfig) -> bool {
        let saved = config.llm(self.protocol);
        self.endpoint.trim() == saved.endpoint.trim()
            && self.key.trim() == saved.api_key.trim()
            && self.proxy == config.proxy
            && (self.proxy != ProxyMode::Custom || self.proxy_url.trim() == config.proxy_url.trim())
    }
}

pub(super) struct Catalog {
    source: Source,
    state: CatalogState,
}

enum CatalogState {
    Loading {
        _task: Task<()>,
    },
    Ready {
        select: Entity<ModelSelect>,
        count: usize,
        _subscription: Subscription,
    },
    Empty,
    Failed(TranslationError),
}

impl TranslationForm {
    fn model_source(&self, cx: &App) -> Option<Source> {
        let TranslationProvider::Llm(protocol) = self.provider else {
            return None;
        };
        let value = |field| self.input(field).read(cx).value();
        let key = value(Field::ApiKey(protocol));
        if key.trim().is_empty() {
            return None;
        }
        Some(Source {
            protocol,
            endpoint: value(Field::Endpoint(protocol)),
            key,
            proxy: self.proxy,
            proxy_url: if self.proxy == ProxyMode::Custom {
                value(Field::ProxyUrl)
            } else {
                SharedString::default()
            },
        })
    }
}

impl SettingsWindowView {
    pub(in crate::ui) fn sync_translation_models(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.navigation.read(cx).selected_index().page_ix == SettingsPage::Translation as usize {
            self.fetch_models(false, window, cx);
        }
    }

    fn fetch_models(&mut self, refresh: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.translation.model_source(cx) else {
            self.translation.catalog = None;
            return;
        };
        if let Some(catalog) = &self.translation.catalog
            && catalog.source == source
            && (!refresh || matches!(catalog.state, CatalogState::Loading { .. }))
        {
            return;
        }
        // Dropping the previous task also cancels its UI continuation. Never send a
        // saved key to an address being edited unless the user explicitly refreshes.
        self.translation.catalog = None;
        if !refresh
            && !owner_state(&self.owner, cx)
                .is_some_and(|owner| source.saved(&owner.translation.config))
        {
            return;
        }
        let query = source.clone();
        let task = cx.spawn_in(window, async move |view, cx| {
            let (query, result) = cx
                .background_executor()
                .spawn(async move {
                    let result = query.protocol.list_models(
                        &query.endpoint,
                        &query.key,
                        query.proxy,
                        &query.proxy_url,
                    );
                    (query, result)
                })
                .await;
            let _ = view.update_in(cx, |this, window, cx| {
                let Some(catalog) = this
                    .translation
                    .catalog
                    .as_mut()
                    .filter(|c| c.source == query)
                else {
                    return;
                };
                catalog.state = match result {
                    Ok(ids) if ids.is_empty() => CatalogState::Empty,
                    Ok(ids) => Self::model_choices(ids, window, cx),
                    Err(error) => CatalogState::Failed(error),
                };
                cx.notify();
            });
        });
        self.translation.catalog = Some(Catalog {
            source,
            state: CatalogState::Loading { _task: task },
        });
    }

    fn model_choices(
        ids: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CatalogState {
        let count = ids.len();
        let items = ids.into_iter().map(SharedString::from).collect::<Vec<_>>();
        let select = cx.new(|cx| {
            ComboboxState::new(ChoiceList::new(items), Vec::new(), window, cx).searchable(true)
        });
        let subscription = cx.subscribe_in(&select, window, |this, select, event, window, cx| {
            let ComboboxEvent::Change(values) = event else {
                return;
            };
            let Some(value) = values.first() else {
                return;
            };
            let Some(Catalog {
                source,
                state:
                    CatalogState::Ready {
                        select: current, ..
                    },
            }) = &this.translation.catalog
            else {
                return;
            };
            if current != select
                || owner_state(&this.owner, cx).is_none_or(|owner| owner.translation.saving)
            {
                return;
            }
            let input = this.translation.input(Field::Model(source.protocol));
            input.update(cx, |input, cx| input.replace_all(value.clone(), window, cx));
            select.update(cx, |select, cx| select.set_selected_values(&[], window, cx));
            cx.notify();
        });
        CatalogState::Ready {
            select,
            count,
            _subscription: subscription,
        }
    }

    pub(super) fn translation_model_item(
        &self,
        protocol: LlmProtocol,
        saving: bool,
        cx: &Context<Self>,
    ) -> SettingItem {
        let language = self.language;
        let label = |zh, en| tr(language, zh, en);
        let field = Field::Model(protocol);
        let input = self.translation.input(field).clone();
        let state = self
            .translation
            .catalog
            .as_ref()
            .map(|catalog| &catalog.state);
        let loading = matches!(state, Some(CatalogState::Loading { .. }));
        let enabled = !self
            .translation
            .input(Field::ApiKey(protocol))
            .read(cx)
            .value()
            .trim()
            .is_empty();
        let choices = match state {
            Some(CatalogState::Ready { select, count, .. }) => {
                Some((select.clone(), SharedString::from(count.to_string())))
            }
            _ => None,
        };
        let warning = match state {
            Some(CatalogState::Failed(error)) => {
                let reason = match error {
                    TranslationError::InvalidResponse => {
                        label("模型列表格式无效", "Invalid model catalog").to_owned()
                    }
                    _ => translation_error(language, *error),
                };
                Some(format!(
                    "{reason}{}",
                    label(
                        "。可手填模型或刷新列表。",
                        ". Enter a model manually or refresh the list."
                    )
                ))
            }
            Some(CatalogState::Empty) => Some(
                label(
                    "未找到可用模型，可手动填写。",
                    "No models listed. Enter a model manually.",
                )
                .to_owned(),
            ),
            _ => None,
        };
        let settings = cx.weak_entity();
        let refresh = label(
            "使用当前配置刷新模型列表",
            "Refresh models with the current settings",
        );
        let refresh_hint = if enabled && !loading && choices.is_none() && warning.is_none() {
            label(
                "保存后自动获取模型，也可点此立即刷新。",
                "Save to load models automatically, or click here to refresh now.",
            )
        } else {
            refresh
        };
        self.setting(
            field.label(),
            SettingField::render(move |options, window, cx| {
                let disabled = options.is_disabled();
                let settings = settings.clone();
                let refresh_button = move || {
                    let settings = settings.clone();
                    Button::new("translation-model-refresh")
                        .ghost()
                        .xsmall()
                        .icon(KitIcon::RefreshCw)
                        .tooltip(refresh_hint)
                        .accessibility_label(refresh)
                        .loading(loading)
                        .disabled(disabled || !enabled || loading)
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            let _ = settings.update(cx, |view, cx| {
                                view.fetch_models(true, window, cx);
                                cx.notify();
                            });
                        })
                };
                let size = options.size();
                let input = settings_common::draft_state(&input, disabled, window, cx).into_owned();
                let editor = move || {
                    Input::new(&input)
                        .with_size(size)
                        .aria_label(tr(language, "模型", "Model"))
                        .disabled(disabled)
                };
                // The full field is the popup anchor, not just the trailing count.
                let control = if let Some((select, count)) = choices.clone() {
                    Combobox::new(&select)
                        .small()
                        .w_full()
                        .h(px(visual::CONTROL_HEIGHT))
                        .p_0()
                        .menu_max_h(rems(16.))
                        .disabled(disabled)
                        .search_placeholder(tr(language, "搜索模型", "Search models"))
                        .empty(move |_, _| {
                            list_surface::search_empty(tr(
                                language,
                                "没有匹配的模型",
                                "No matching models",
                            ))
                        })
                        .render_trigger(move |trigger, _, cx| {
                            // Input::h only affects multiline editors. Fit the single-line
                            // frame between the trigger's two 1 px borders at any rem size.
                            let editor = Styled::h(editor(), px(visual::CONTROL_HEIGHT - 2.))
                                .py_0()
                                .appearance(false)
                                .focus_bordered(false);
                            h_flex()
                                .w_full()
                                .min_w_0()
                                .gap_2()
                                .child(
                                    div()
                                        .id("translation-model-editor")
                                        .flex_1()
                                        .min_w_0()
                                        .on_click(|_, _, cx| cx.stop_propagation())
                                        .child(editor),
                                )
                                .child(
                                    h_flex()
                                        .id("translation-model-choices")
                                        .gap_2()
                                        .aria_label(tr(language, "选择模型", "Choose model"))
                                        .text_color(cx.theme().muted_foreground)
                                        .child(count.clone())
                                        .child(Caret::new(trigger.size())),
                                )
                                .child(refresh_button())
                        })
                        .into_any_element()
                } else {
                    form_control(editor().suffix(refresh_button()), size)
                        .w_full()
                        .into_any_element()
                };
                v_flex()
                    .min_w_0()
                    .gap_1()
                    .map(|v| field.size_control(v, options.layout()))
                    .child(control)
                    .when_some(warning.clone(), |v, message| {
                        v.child(
                            Alert::warning("translation-model-error", message)
                                .small()
                                .whitespace_normal(),
                        )
                    })
            }),
        )
        .disabled(saving)
    }
}
