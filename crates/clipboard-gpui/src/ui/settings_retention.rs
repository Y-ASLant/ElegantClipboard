use super::settings_common::{form_control, owner_state};
use super::settings_fields::{
    MIN_COLUMN_WIDTH, settings_actions, settings_field, settings_form, settings_primary_button,
};
use super::*;
use clipboard_core::{DeletionOutcome, retention::RetentionPolicy};
use gpui_kit::component::{input::NumberInput, setting::SettingItem};

impl ClipboardView {
    fn save_retention(&mut self, policy: RetentionPolicy, confirmed: bool, cx: &mut Context<Self>) {
        if self.webdav_blocks_local_data(cx) {
            return;
        }
        if !self.retention.pending
            && (!self.retention_saved || policy != self.retention.value)
            && self.send(Command::SetRetention { policy, confirmed }, cx)
        {
            self.retention.pending = true;
            cx.notify();
        }
    }

    pub(super) fn apply_retention_saved(
        &mut self,
        result: Result<(RetentionPolicy, DeletionOutcome), String>,
        cx: &mut Context<Self>,
    ) -> bool {
        self.retention.pending = false;
        match result {
            Ok((policy, outcome)) => {
                self.retention.value = policy;
                self.retention_saved = true;
                if let Some(warning) = outcome.cleanup_warning {
                    self.set_feedback_message(format!(
                        "{}: {warning}",
                        tr(
                            self.language,
                            "策略已保存，但附件回收不完整",
                            "Policy saved, but media cleanup is incomplete"
                        )
                    ));
                    self.is_error = true;
                } else {
                    self.is_error = false;
                }
                self.refresh_data_size(cx);
                self.refresh_daily_counts(cx);
            }
            Err(error) => {
                self.set_feedback_message(format!(
                    "{}: {error}",
                    tr(
                        self.language,
                        "保存保留策略失败",
                        "Unable to save retention policy"
                    )
                ));
                self.is_error = true;
            }
        }
        true
    }
}

impl SettingsWindowView {
    pub(super) fn settings_retention_items(&self, cx: &mut Context<Self>) -> Vec<SettingItem> {
        let Some(owner) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let pending = owner.retention.pending;
        let save_disabled = pending || owner.webdav.busy();
        let language = self.language;
        let fields = [
            (
                ("保留天数", "Retention days"),
                self.retention_days_input.clone(),
            ),
            (
                ("每组数量", "Items per group"),
                self.retention_count_input.clone(),
            ),
        ];
        let error = self.retention_error.clone().map(SharedString::from);
        let settings = cx.weak_entity();
        let save = ("保存保留策略", "Save retention policy");
        let terms = fields.each_ref().map(|(title, _)| *title);
        vec![
            SettingItem::render(move |options, window, cx| {
                // Wrap Save before splitting the pair so it never narrows just the second input.
                let form = settings_form(options)
                    .flex_1()
                    .flex_basis(MIN_COLUMN_WIDTH * 2. + window.rem_size())
                    .items_end()
                    .children(fields.iter().map(|&((zh, en), ref input)| {
                        let label = tr(language, zh, en);
                        let input = settings_common::draft_state(input, pending, window, cx);
                        // Kit reserves a gap for the empty description below the input.
                        settings_field().gap_0().label(label).child(
                            form_control(NumberInput::new(&input), options.size())
                                .w_full()
                                .accessibility_label(label)
                                .placeholder(tr(language, "0 不限", "0 = unlimited"))
                                .disabled(pending),
                        )
                    }));
                let settings = settings.clone();
                let button = form_control(
                    settings_primary_button("save-retention", save_disabled, cx),
                    options.size(),
                )
                .px_4()
                .label(tr(language, "保存", "Save"))
                .accessibility_label(tr(language, save.0, save.1))
                .on_click(move |_, window, cx| {
                    let _ = settings.update(cx, |view, cx| view.request_retention_save(window, cx));
                });
                v_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        settings_actions()
                            .w_full()
                            .items_end()
                            .gap_x_4()
                            .child(form)
                            .child(button.ml_auto()),
                    )
                    .when_some(error.clone(), |body, error| {
                        body.child(Alert::error("retention-invalid", error).small())
                    })
            })
            .keywords(
                terms
                    .into_iter()
                    .chain([save])
                    .flat_map(|(zh, en)| [zh, en]),
            ),
        ]
    }

    fn request_retention_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let days = self.retention_days_input.read(cx).value().parse::<u32>();
        let count = self.retention_count_input.read(cx).value().parse::<u32>();
        let (Ok(days), Ok(max_count)) = (days, count) else {
            self.retention_error = Some(
                tr(
                    self.language,
                    "请输入 0 到 4294967295 之间的整数",
                    "Enter whole numbers from 0 to 4294967295",
                )
                .into(),
            );
            cx.notify();
            return;
        };
        self.retention_error = None;
        let policy = RetentionPolicy { days, max_count };
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let saved = owner.read(cx).retention;
        let explicitly_saved = owner.read(cx).retention_saved;
        if saved.pending || (explicitly_saved && policy == saved.value) {
            return;
        }
        if explicitly_saved && !policy.requires_confirmation(saved.value) {
            owner.update(cx, |owner, cx| owner.save_retention(policy, false, cx));
            return;
        }
        let owner = self.owner.clone();
        let language = self.language;
        let days = if policy.days == 0 {
            tr(language, "不限天数", "no age limit").to_owned()
        } else if language == LanguagePreference::English {
            format!("{} days", policy.days)
        } else {
            format!("{} 天", policy.days)
        };
        let count = if policy.max_count == 0 {
            tr(language, "不限条数", "no item limit").to_owned()
        } else if language == LanguagePreference::English {
            format!("{} items per group", policy.max_count)
        } else {
            format!("每组 {} 条", policy.max_count)
        };
        let description = if language == LanguagePreference::English {
            format!(
                "Apply {days} and {count} to every group, including existing custom groups? Unpinned, non-favorite items beyond either limit are deleted immediately and cannot be recovered. Export a backup first if needed."
            )
        } else {
            format!(
                "将「{days}、{count}」应用到全部分组（含现有自定义分组）？超出限制的未置顶、未收藏记录会立即删除且无法恢复。需要时请先导出备份。"
            )
        };
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let owner = owner.clone();
            let save = move |cx: &mut App| {
                let _ = owner.update(cx, |owner, cx| owner.save_retention(policy, true, cx));
            };
            let save_key = save.clone();
            dialog
                .title(tr(language, "保存保留策略？", "Save retention policy?"))
                .description(description.clone())
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("retention-cancel")
                                .outline()
                                .label(tr(language, "取消", "Cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("retention-confirm")
                                .danger()
                                .label(tr(language, "保存并删除记录", "Save and delete items"))
                                .on_click(move |_, window, cx| {
                                    save(cx);
                                    window.close_dialog(cx);
                                }),
                        ),
                )
                .on_ok(move |_, _, cx| {
                    save_key(cx);
                    true
                })
        });
        cx.notify();
    }
}
