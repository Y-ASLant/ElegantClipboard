use super::settings_common::{form_control, owner_state};
use super::*;
use gpui_kit::component::{setting::SettingItem, tag::Tag};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CaptureFormatInputError {
    Invalid,
    Limit,
    Busy,
}

impl SettingsWindowView {
    pub(super) fn settings_capture_formats_items(
        &self,
        cx: &mut Context<Self>,
    ) -> Vec<SettingItem> {
        let Some(owner) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = owner.language;
        let pending = owner.capture_formats.pending;
        let tags_owner = self.owner.clone();
        let input = self.capture_format_input.clone();
        let error = self
            .capture_format_error
            .map(|error| error_text(language, error));
        let settings = cx.weak_entity();
        let expanded = (!owner.capture_formats.value.all
            && owner.capture_formats.value.names.is_empty())
            || error.is_some()
            || !self.navigation.read(cx).query(cx).trim().is_empty();
        vec![
            self.setting(
                ("读取全部格式", "Read all formats"),
                self.owner_switch(
                    |owner| owner.capture_formats.value.all,
                    |owner, all, cx| {
                        let mut next = owner.capture_formats.value.clone();
                        next.all = all;
                        owner.save_capture_formats(next, cx);
                    },
                ),
            )
            .disabled(pending),
            SettingItem::render(move |options, window, cx| {
                let Some(owner) = owner_state(&tags_owner, cx) else {
                    return div().into_any_element();
                };
                let count = owner.capture_formats.value.names.len();
                let label = tr(language, "读取格式名单", "Read format list");
                let title = SharedString::from(format!("{label} · {count}"));
                let input = settings_common::draft_state(&input, options.is_disabled(), window, cx);
                settings_kit::details(
                    "capture-formats", title, expanded, options, window, cx, |cx| {
                        let settings = settings.clone();
                        let restore = tags_owner.clone();
                        let disabled = options.is_disabled();
                        let Some(owner) = owner_state(&tags_owner, cx) else { return div() };
                        let formats = &owner.capture_formats.value;
                        v_flex().w_full().gap_3().pt_1()
                            .child(h_flex().w_full().gap_2()
                                .child(div().flex_1().min_w_0().child(
                                    form_control(Input::new(&input), options.size())
                                        .aria_label(tr(language, "剪贴板格式名", "Clipboard format name"))
                                        .disabled(disabled).w_full()
                                ))
                                .child(form_control(Button::new("capture-format-add"), options.size())
                                    .outline()
                                    .icon(IconName::Plus)
                                    .label(tr(language, "添加", "Add"))
                                    .accessibility_label(tr(language, "添加格式名", "Add format name"))
                                    .disabled(disabled)
                                    .on_click(move |_, window, cx| {
                                        let _ = settings.update(cx, |view, cx| view.add_capture_format(window, cx));
                                    }))
                                .child(form_control(Button::new("capture-formats-restore"), options.size())
                                    .ghost()
                                    .label(tr(language, "恢复默认", "Restore defaults"))
                                    .disabled(disabled)
                                    .on_click(move |_, _, cx| {
                                        let _ = restore.update(cx, |owner, cx| {
                                            let next = owner.capture_formats.value.clone().with_default_names();
                                            owner.save_capture_formats(next, cx);
                                        });
                                    })))
                            .when_some(error, |row, error| {
                                row.child(Alert::error("capture-format-error", error).small())
                            })
                            .when(!formats.all && formats.names.is_empty(), |row| {
                                row.child(Alert::warning("capture-formats-empty", tr(language,
                                    "名单为空，当前不会采集新的剪贴板内容。",
                                    "The list is empty. New clipboard content will not be captured.",
                                )).small())
                            })
                            .when(!formats.names.is_empty(), |row| {
                                row.child(h_flex().flex_wrap().gap_2().children(formats.names.iter().map(|name| {
                                    let owner = tags_owner.clone();
                                    removable_tag(name, language, disabled, move |name, cx| {
                                        let _ = owner.update(cx, |owner, cx| {
                                            let next = owner.capture_formats.value.clone().without_name(name);
                                            owner.save_capture_formats(next, cx);
                                        });
                                    })
                                })))
                            })
                    }
                ).into_any_element()
            })
            .keywords(["读取格式名单", "Read format list", "剪贴板格式名", "Clipboard format name", "添加格式名", "Add format name", "恢复默认", "Restore defaults"])
            .disabled(pending),
        ]
    }

    pub(super) fn add_capture_format(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.capture_format_input.read(cx).value();
        let name = name.trim().to_owned();
        if name.is_empty() {
            return;
        }
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let outcome = owner.update(cx, |owner, cx| {
            if owner.capture_formats.pending {
                return AddOutcome::Busy;
            }
            let Some(next) = owner.capture_formats.value.clone().with_name(&name) else {
                return if CaptureFormatPreference::valid_name(&name) {
                    AddOutcome::Limit
                } else {
                    AddOutcome::Invalid
                };
            };
            if next == owner.capture_formats.value {
                return AddOutcome::Accepted;
            }
            owner.save_capture_formats(next, cx);
            if owner.capture_formats.pending {
                AddOutcome::Accepted
            } else {
                AddOutcome::Busy
            }
        });
        self.capture_format_error = match outcome {
            AddOutcome::Accepted => None,
            AddOutcome::Invalid => Some(CaptureFormatInputError::Invalid),
            AddOutcome::Limit => Some(CaptureFormatInputError::Limit),
            AddOutcome::Busy => Some(CaptureFormatInputError::Busy),
        };
        if outcome == AddOutcome::Accepted {
            self.capture_format_input
                .update(cx, |input, cx| input.set_value(String::new(), window, cx));
        }
        cx.notify();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AddOutcome {
    Accepted,
    Invalid,
    Limit,
    Busy,
}

fn error_text(language: LanguagePreference, error: CaptureFormatInputError) -> &'static str {
    match error {
        CaptureFormatInputError::Limit => tr(
            language,
            "名单已满。请先移除一个格式再添加。",
            "The list is full. Remove a format before adding another.",
        ),
        CaptureFormatInputError::Busy => tr(
            language,
            "尚未保存，请重试。",
            "Couldn’t save yet. Try again.",
        ),
        CaptureFormatInputError::Invalid => tr(
            language,
            "请填写剪贴板格式名，不要填写“图片”或“文本”。",
            "Enter a clipboard format name, not a category.",
        ),
    }
}

fn removable_tag(
    name: &str,
    language: LanguagePreference,
    disabled: bool,
    remove: impl Fn(&str, &mut App) + 'static,
) -> Tag {
    let name: SharedString = name.to_owned().into();
    let remove_label = match language {
        LanguagePreference::Chinese => format!("移除 {name}"),
        LanguagePreference::English => format!("Remove {name}"),
    };
    Tag::secondary()
        .max_w_full()
        .min_w_0()
        .gap_1()
        .child(div().min_w_0().truncate().child(name.clone()))
        .child(
            Button::new(format!("capture-format-remove-{name}"))
                .ghost()
                .xsmall()
                .flex_shrink_0()
                .icon(IconName::Close)
                .accessibility_label(remove_label.clone())
                .tooltip(remove_label)
                .disabled(disabled)
                .on_click(move |_, _, cx| remove(&name, cx)),
        )
}
