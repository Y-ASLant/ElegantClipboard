use super::settings_common::owner_state;
use super::*;
use gpui_kit::component::{
    empty::{Empty, EmptyDescription},
    setting::{SettingField, SettingItem},
    tag::Tag,
};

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
        let restore_owner = self.owner.clone();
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
            .description(tr(
                language,
                "读取来源应用提供的全部格式，兼容性更好；复制大内容时可能让来源应用变慢。开启时不会使用下方名单；关闭后已保存名单继续生效。",
                "Reads every format the source app offers. More compatible, but large copies can briefly slow that app. While on, the list below is unused; turn off to use the saved list again.",
            ))
            .disabled(pending),
            self.setting(
                ("读取格式名单", "Read format list"),
                SettingField::render(move |options, _, cx| {
                    let Some(owner) = owner_state(&tags_owner, cx) else {
                        return div().into_any_element();
                    };
                    let formats = &owner.capture_formats.value;
                    if formats.names.is_empty() {
                        let message = if formats.all {
                            tr(language, "名单为空", "The list is empty")
                        } else {
                            tr(
                                language,
                                "名单为空。关闭“读取全部格式”后，不会采集新的剪贴板内容。",
                                "The list is empty. New clipboard content is not captured while Read all formats is off.",
                            )
                        };
                        return Empty::new()
                            .p_0()
                            .items_start()
                            .text_left()
                            .child(EmptyDescription::new().child(message))
                            .into_any_element();
                    }
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .children(formats.names.iter().map(|name| {
                            let owner = tags_owner.clone();
                            removable_tag(
                                "capture-format-remove",
                                name,
                                language,
                                options.is_disabled(),
                                move |name, cx| {
                                    let _ = owner.update(cx, |owner, cx| {
                                        let next =
                                            owner.capture_formats.value.clone().without_name(name);
                                        owner.save_capture_formats(next, cx);
                                    });
                                },
                            )
                        }))
                        .into_any_element()
                }),
            )
            .layout(Axis::Vertical)
            .disabled(pending),
            self.setting(
                ("剪贴板格式名", "Clipboard format name"),
                SettingField::render(move |options, _, _| {
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            Input::new(&input)
                                .aria_label(tr(language, "剪贴板格式名", "Clipboard format name"))
                                .with_size(options.size())
                                .disabled(options.is_disabled())
                                .w_full(),
                        )
                        .when_some(error, |row, error| {
                            row.child(Alert::error("capture-format-error", error).small())
                        })
                }),
            )
            .layout(Axis::Vertical)
            .description(tr(
                language,
                "填写剪贴板实际名称，例如 CF_UNICODETEXT、HTML Format、PNG 或 Biff12，不要填写“图片”或“文本”。",
                "Enter the exact clipboard name, such as CF_UNICODETEXT, HTML Format, PNG, or Biff12. Do not enter categories such as image or text.",
            )),
            self.setting_action(("添加格式名", "Add format name"), move |options, _, _| {
                let settings = settings.clone();
                Button::new("capture-format-add")
                    .outline()
                    .with_size(options.size())
                    .label(tr(language, "添加", "Add"))
                    .accessibility_label(tr(language, "添加格式名", "Add format name"))
                    .disabled(options.is_disabled())
                    .on_click(move |_, window, cx| {
                        let _ = settings.update(cx, |view, cx| view.add_capture_format(window, cx));
                    })
            })
            .disabled(pending),
            self.setting_action(("恢复默认", "Restore defaults"), move |options, _, _| {
                let owner = restore_owner.clone();
                Button::new("capture-formats-restore")
                    .ghost()
                    .with_size(options.size())
                    .label(tr(language, "恢复默认", "Restore defaults"))
                    .disabled(options.is_disabled())
                    .on_click(move |_, _, cx| {
                        let _ = owner.update(cx, |owner, cx| {
                            let next = owner.capture_formats.value.clone().with_default_names();
                            owner.save_capture_formats(next, cx);
                        });
                    })
            })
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

// Kit 0.12's Tag is presentational. Compose its close affordance with a Kit Button.
pub(super) fn removable_tag(
    id: &'static str,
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
            Button::new(format!("{id}-{name}"))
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
