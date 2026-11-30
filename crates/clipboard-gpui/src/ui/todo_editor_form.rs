use super::*;
use chrono::{Local, LocalResult, NaiveDate, TimeZone};
use gpui_kit::component::date_picker::{DatePicker, DatePickerEvent, DatePickerState, DateTime};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::time_field::TimePrecision;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReminderTimeError {
    Nonexistent,
    Ambiguous,
}

fn reminder_timestamp(value: DateTime) -> Result<Option<i64>, ReminderTimeError> {
    let Some(value) = value.start() else {
        return Ok(None);
    };
    let local = NaiveDate::from_ymd_opt(
        value.year().into(),
        value.month() as u32,
        value.day() as u32,
    )
    .and_then(|date| {
        date.and_hms_opt(
            value.hour() as u32,
            value.minute() as u32,
            value.second() as u32,
        )
    })
    .ok_or(ReminderTimeError::Nonexistent)?;
    match Local.from_local_datetime(&local) {
        LocalResult::Single(date) => Ok(Some(date.timestamp())),
        LocalResult::None => Err(ReminderTimeError::Nonexistent),
        LocalResult::Ambiguous(_, _) => Err(ReminderTimeError::Ambiguous),
    }
}

pub(super) fn todo_save_status(view: &ClipboardView, draft: TodoDraft, cx: &App) -> Tag {
    let language = view.language;
    let (tag, label) = if view.todo_edit_saving {
        (Tag::info(), tr(language, "保存中", "Saving"))
    } else if view.editor_error.is_some() {
        (Tag::danger(), tr(language, "保存失败", "Save failed"))
    } else if draft == TodoDraft::New || view.editor_draft_dirty(cx) {
        (Tag::secondary(), tr(language, "未保存", "Unsaved"))
    } else {
        (Tag::success(), tr(language, "已保存", "Saved"))
    };
    tag.small().flex_none().child(label)
}

pub(super) struct TodoForm {
    pub(super) title: Entity<InputState>,
    picker: Entity<DatePickerState>,
    date: DateTime,
    reminder_at: Result<Option<i64>, ReminderTimeError>,
    original_date: DateTime,
    original_reminder_at: Option<i64>,
    _title_subscription: Subscription,
    _picker_subscription: Subscription,
}

impl TodoForm {
    pub(super) fn new(
        title: SharedString,
        reminder_at: Option<i64>,
        window: &mut Window,
        cx: &mut Context<ContentEditorWindow>,
    ) -> Self {
        let title = cx.new(|cx| InputState::new(window, cx).default_value(title));
        let title_subscription = cx.subscribe(&title, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let original_date = DateTime::Single(
            reminder_at
                .and_then(|at| chrono::DateTime::from_timestamp(at, 0))
                .and_then(|at| {
                    at.with_timezone(&Local)
                        .naive_local()
                        .to_string()
                        .parse()
                        .ok()
                }),
        );
        let picker = cx.new(|cx| {
            let mut state = DatePickerState::new(window, cx)
                .time_precision(TimePrecision::Second)
                .date_format("%Y-%m-%d %H:%M:%S");
            state.set_date_time(original_date, window, cx);
            state
        });
        let subscription = cx.subscribe_in(&picker, window, |this, _, event, window, cx| {
            let DatePickerEvent::Change(value) = event;
            let disabled = this.todo_form_disabled(cx);
            if let Some(form) = &mut this.todo {
                if disabled {
                    form.picker.update(cx, |picker, cx| {
                        picker.set_date_time(form.date, window, cx);
                    });
                    return;
                }
                form.date = *value;
                // A stored instant in a repeated local hour can be kept as-is.
                // Newly entered ambiguous times must still be rejected.
                form.reminder_at = if *value == form.original_date {
                    Ok(form.original_reminder_at)
                } else {
                    reminder_timestamp(*value)
                };
                this.sync_todo_details_dirty(cx);
            }
        });
        Self {
            title,
            picker,
            date: original_date,
            reminder_at: Ok(reminder_at),
            original_date,
            original_reminder_at: reminder_at,
            _title_subscription: title_subscription,
            _picker_subscription: subscription,
        }
    }

    pub(super) fn close_reminder_picker(&self, window: &mut Window, cx: &mut App) {
        self.picker.update(cx, |picker, cx| {
            picker.set_date(picker.date(), window, cx);
        });
    }

    pub(super) fn reminder_at(&self) -> Option<Option<i64>> {
        self.reminder_at.ok()
    }

    pub(super) fn mark_saved(&mut self) {
        if let Ok(reminder_at) = self.reminder_at {
            self.original_date = self.date;
            self.original_reminder_at = reminder_at;
        }
    }

    pub(super) fn error(&self, language: LanguagePreference) -> Option<&'static str> {
        match self.reminder_at {
            Err(ReminderTimeError::Nonexistent) => Some(tr(
                language,
                "此时间在本地不存在，请选择其他时间。",
                "This local time does not exist. Choose a different time.",
            )),
            Err(ReminderTimeError::Ambiguous) => Some(tr(
                language,
                "此时间在本地出现两次，请选择其他时间。",
                "This local time occurs twice. Choose a different time.",
            )),
            Ok(_) => None,
        }
    }

    fn is_dirty(&self) -> bool {
        self.reminder_at != Ok(self.original_reminder_at)
    }

    pub(super) fn render_heading(
        &self,
        language: LanguagePreference,
        readonly: bool,
        cx: &App,
    ) -> impl IntoElement {
        let title_label = tr(language, "标题（可选）", "Title (optional)");
        h_flex()
            .flex_none()
            .gap(px(visual::SPACE_3))
            .px(px(visual::SPACE_4))
            .pt(px(visual::SPACE_3))
            .pb(px(visual::SPACE_2))
            .border_b_1()
            .border_color(cx.theme().border)
            .child(div().flex_none().text_sm().font_medium().child(title_label))
            .child(
                Input::new(&self.title)
                    .small()
                    .flex_1()
                    .min_w_0()
                    .readonly(readonly)
                    .aria_label(title_label),
            )
    }

    pub(super) fn render_reminder(
        &self,
        language: LanguagePreference,
        pending: bool,
    ) -> impl IntoElement {
        let label = tr(language, "提醒时间", "Reminder");
        h_flex()
            .id("todo-editor-details")
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(visual::SPACE_2))
            .child(div().flex_none().text_sm().font_medium().child(label))
            .child(
                div()
                    .id("todo-editor-reminder")
                    .role(gpui_kit::Role::Group)
                    .aria_label(label)
                    .w(px(208.))
                    .min_w_0()
                    .child(
                        DatePicker::new(&self.picker)
                            .small()
                            .placeholder(tr(language, "未设置提醒", "No reminder"))
                            .cleanable(true)
                            .disabled(pending),
                    ),
            )
    }
}

impl ContentEditorWindow {
    fn todo_form_disabled(&self, cx: &App) -> bool {
        self.owner.upgrade().is_none_or(|owner| {
            let view = owner.read(cx);
            view.editor_pending()
                || view.todos_pending
                || view.todo_reorder_pending
                || view.todo_edit_saving
                || view.editor_discard_open
        })
    }

    fn sync_todo_details_dirty(&self, cx: &mut Context<Self>) {
        let dirty = self.todo.as_ref().is_some_and(TodoForm::is_dirty);
        let _ = self
            .owner
            .update(cx, |owner, _| owner.todo_details_dirty = dirty);
        cx.notify();
    }
}
