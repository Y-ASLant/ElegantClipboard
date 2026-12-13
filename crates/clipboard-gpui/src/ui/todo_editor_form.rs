use super::*;
use chrono::{Local, LocalResult, NaiveDate, TimeZone};
use gpui_kit::Edges;
use gpui_kit::component::badge::Badge;
use gpui_kit::component::calendar::{Calendar, CalendarEvent, CalendarState};
use gpui_kit::component::date_picker::DateTime;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::time_field::{TimeField, TimeFieldEvent, TimeFieldState, TimePrecision};

fn reminder_popover_limits(
    viewport: gpui_kit::Size<Pixels>,
    frame: &Edges<Pixels>,
    rem: Pixels,
) -> gpui_kit::Size<Pixels> {
    // The popover starts below the title bar. Its padding is inside these bounds.
    let margins = px(2. * visual::SPACE_2);
    let width = viewport.width - frame.left - frame.right - margins;
    let height = viewport.height - frame.top - frame.bottom - TITLE_BAR_HEIGHT - margins;
    // Keep the small calendar's native width plus the scrollbar rail, and allow
    // the English month header and time/clear row to grow with the UI font.
    let content = (rem * 17.).max(px(220. + visual::SCROLLBAR_RAIL_WIDTH));
    size(width.min(content + px(2. * visual::SPACE_3)), height)
}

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

fn local_reminder(reminder_at: Option<i64>) -> DateTime {
    DateTime::Single(
        reminder_at
            .and_then(|at| chrono::DateTime::from_timestamp(at, 0))
            .and_then(|at| {
                at.with_timezone(&Local)
                    .naive_local()
                    .to_string()
                    .parse()
                    .ok()
            }),
    )
}

pub(super) fn todo_save_status(
    view: &ClipboardView,
    draft: TodoDraft,
    editing_here: bool,
    dirty: bool,
    cx: &App,
) -> Stateful<Div> {
    let language = view.language;
    let theme = cx.theme();
    let (color, label) = if editing_here && view.todo_edit_saving {
        (theme.blue, tr(language, "保存中", "Saving"))
    } else if editing_here && view.editor_error.is_some() {
        (theme.danger, tr(language, "保存失败", "Save failed"))
    } else if draft == TodoDraft::New || dirty {
        (theme.muted_foreground, tr(language, "未保存", "Unsaved"))
    } else {
        (theme.success, tr(language, "已保存", "Saved"))
    };
    div()
        .id("todo-save-status")
        .flex_none()
        .role(gpui_kit::Role::Status)
        .aria_label(label)
        .child(Badge::new().dot().color(color).child(div().size(px(6.))))
}

pub(super) struct TodoForm {
    pub(super) draft: TodoDraft,
    pub(super) open: bool,
    calendar: Entity<CalendarState>,
    time: Entity<TimeFieldState>,
    date: DateTime,
    reminder_at: Result<Option<i64>, ReminderTimeError>,
    original_date: DateTime,
    original_reminder_at: Option<i64>,
    _calendar_subscription: Subscription,
    _time_subscription: Subscription,
}

impl TodoForm {
    pub(super) fn new(
        draft: TodoDraft,
        reminder_at: Option<i64>,
        window: &mut Window,
        cx: &mut Context<ContentEditorWindow>,
    ) -> Self {
        let date = local_reminder(reminder_at);
        let calendar = cx.new(|cx| {
            let mut state = CalendarState::new(window, cx);
            state.set_date(date.date(), window, cx);
            state
        });
        let time = cx.new(|cx| {
            let mut state = TimeFieldState::new(window, cx).precision(TimePrecision::Second);
            let time = date.start().map(|at| at.time()).unwrap_or_default();
            state.set_time(time, window, cx);
            state
        });
        let calendar_subscription =
            cx.subscribe_in(&calendar, window, |this, _, event, window, cx| {
                let CalendarEvent::Selected(date) = event;
                if let Some(form) = &this.todo {
                    let time = form.time.read(cx).time();
                    let selected =
                        DateTime::Single(date.start().map(|date| date.to_datetime(time)));
                    this.change_reminder(selected, window, cx);
                }
            });
        let time_subscription = cx.subscribe_in(&time, window, |this, _, event, window, cx| {
            let TimeFieldEvent::Change(time) = event;
            if let Some(at) = this.todo.as_ref().and_then(|form| form.date.start()) {
                this.change_reminder(
                    DateTime::Single(Some(at.date().to_datetime(*time))),
                    window,
                    cx,
                );
            }
        });
        Self {
            draft,
            open: false,
            calendar,
            time,
            date,
            reminder_at: Ok(reminder_at),
            original_date: date,
            original_reminder_at: reminder_at,
            _calendar_subscription: calendar_subscription,
            _time_subscription: time_subscription,
        }
    }

    pub(super) fn load_reminder(
        &mut self,
        reminder_at: Option<i64>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.date = local_reminder(reminder_at);
        self.reminder_at = Ok(reminder_at);
        self.original_date = self.date;
        self.original_reminder_at = reminder_at;
        self.sync_picker(window, cx);
    }

    fn sync_picker(&self, window: &mut Window, cx: &mut App) {
        self.calendar
            .update(cx, |state, cx| state.set_date(self.date.date(), window, cx));
        self.time.update(cx, |state, cx| {
            let time = self.date.start().map(|at| at.time()).unwrap_or_default();
            state.set_time(time, window, cx);
        });
    }

    fn set_reminder(&mut self, value: DateTime) {
        self.date = value;
        // A stored instant in a repeated local hour can be kept as-is.
        self.reminder_at = if value == self.original_date {
            Ok(self.original_reminder_at)
        } else {
            reminder_timestamp(value)
        };
    }

    pub(super) fn reminder_at(&self) -> Option<Option<i64>> {
        self.reminder_at.ok()
    }

    pub(super) fn mark_saved(&mut self, id: i64) {
        self.draft = TodoDraft::Edit(id);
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

    pub(super) fn render_reminder(
        &self,
        language: LanguagePreference,
        disabled: bool,
        window: &Window,
        cx: &Context<ContentEditorWindow>,
    ) -> Popover {
        let label = tr(language, "提醒时间", "Reminder");
        let time = self.date.format("%Y-%m-%d %H:%M:%S");
        let has_date = self.date.start().is_some();
        let tooltip: SharedString =
            time.map_or_else(|| label.into(), |at| format!("{label}: {at}").into());
        Popover::new("todo-reminder-popover")
            .anchor(Anchor::TopCenter)
            .open(self.open)
            .on_open_change(cx.listener(move |this, open: &bool, window, cx| {
                if *open && disabled {
                    return;
                }
                let Some(form) = &mut this.todo else {
                    return;
                };
                form.open = *open;
                this.release_idle_desk_session(window, cx);
                cx.notify();
            }))
            .trigger(
                editor_title_button(
                    "todo-reminder",
                    gpui_kit::assets::IconName::AlarmClock,
                    tooltip,
                    has_date,
                )
                .disabled(disabled),
            )
            .when(self.open, |popover| {
                let limits = reminder_popover_limits(
                    window.viewport_size(),
                    &window_paddings(window),
                    window.rem_size(),
                );
                popover
                    .w(limits.width)
                    .max_h(limits.height)
                    .p(px(visual::SPACE_3))
                    .gap(px(visual::SPACE_2))
                    .child(
                        v_flex()
                            .w_full()
                            .h_auto()
                            .min_h_0()
                            .pr(px(visual::SCROLLBAR_RAIL_WIDTH))
                            .overflow_y_scrollbar()
                            .child(
                                Calendar::new(&self.calendar)
                                    .small()
                                    .w_full()
                                    .border_0()
                                    .p_0(),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_none()
                            .flex_wrap()
                            .gap(px(visual::SPACE_2))
                            .justify_between()
                            .pt(px(visual::SPACE_2))
                            .border_t_1()
                            .border_color(cx.theme().border)
                            .child(
                                TimeField::new(&self.time)
                                    .small()
                                    .disabled(disabled || !has_date)
                                    .invalid(self.reminder_at.is_err()),
                            )
                            .child(
                                Button::new("todo-clear-reminder")
                                    .small()
                                    .ghost()
                                    .label(tr(language, "清除提醒", "Clear reminder"))
                                    .disabled(disabled || !has_date)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.change_reminder(DateTime::Single(None), window, cx);
                                    })),
                            ),
                    )
            })
    }
}

impl ContentEditorWindow {
    pub(super) fn begin_desk_edit(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let (true, Some(TodoDraft::Edit(id))) = (self.detached, self.todo_draft()) else {
            return true;
        };
        // Restored notes share one edit session; only claim it on interaction.
        let handle = window.window_handle();
        self.owner
            .update(cx, |view, cx| {
                if self.editing_here(view, window) {
                    return true;
                }
                if !view.can_open_todo_editor(window, cx) {
                    return false;
                }
                view.todo_draft = Some(TodoDraft::Edit(id));
                view.editor_window = Some(handle);
                view.editor_input = Some(self.editor.clone());
                view.yield_panel_to_active_editor(window, cx);
                cx.notify();
                true
            })
            .unwrap_or(false)
    }

    pub(super) fn release_idle_desk_session(&self, window: &Window, cx: &mut Context<Self>) {
        if !self.detached
            || window.is_window_active()
            || self.todo.as_ref().is_some_and(|form| form.open)
        {
            return;
        }
        let _ = self.owner.update(cx, |view, cx| {
            if self.editing_here(view, window)
                && !view.editor_discard_open
                && view.editor_draft_blocker(cx).is_none()
            {
                view.editor_window = None;
                view.release_editor_session();
                view.restore_main_after_editor(cx);
                cx.notify();
            }
        });
    }

    fn change_reminder(&mut self, date: DateTime, window: &mut Window, cx: &mut Context<Self>) {
        if self.todo.as_ref().is_none_or(|form| form.date == date) {
            return;
        }
        let blocked = self.owner.upgrade().is_none_or(|owner| {
            let view = owner.read(cx);
            view.todo_mutation_pending()
                || (self.editing_here(view, window)
                    && (view.todo_edit_saving || view.editor_discard_open))
        });
        let allowed = !blocked && self.begin_desk_edit(window, cx);
        if let Some(form) = &mut self.todo {
            if allowed {
                form.set_reminder(date);
                let dirty = form.is_dirty();
                let _ = self
                    .owner
                    .update(cx, |view, _| view.todo_details_dirty = dirty);
            }
            if !allowed || date.start().is_none() {
                form.sync_picker(window, cx);
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{Edges, TITLE_BAR_HEIGHT, px, reminder_popover_limits, size, visual};

    #[test]
    fn large_reminder_keeps_actions_and_scrollable_dates_below_the_title() {
        let rem = px(18.);
        for height in [280., 340.] {
            let limits =
                reminder_popover_limits(size(px(420.), px(height)), &Edges::all(px(0.)), rem);
            let inner = limits.width - px(2. * visual::SPACE_3);
            assert!(inner >= rem * (7. * 1.75) + px(visual::SCROLLBAR_RAIL_WIDTH));
            assert!(inner >= rem * 15., "room for HH:MM:SS and Clear reminder");
            let actions = rem * 1.5 + px(2. * visual::SPACE_2 + visual::BORDER_WIDTH);
            let dates = limits.height - px(2. * visual::SPACE_3) - actions;
            let row = rem * 1.75;
            assert!(
                dates >= row * 3.,
                "navigation, weekdays and at least one week"
            );
            assert!(dates < row * 8., "a six-week month must scroll");
            assert!(TITLE_BAR_HEIGHT + rem * 0.25 + limits.height + px(4.) <= px(height));
        }
    }

    #[test]
    fn reminder_stays_inside_the_client_frame_on_resize() {
        let frame = Edges::all(px(20.));
        let small = reminder_popover_limits(size(px(420.), px(280.)), &frame, px(18.));
        let large = reminder_popover_limits(size(px(640.), px(480.)), &frame, px(18.));
        assert!(small.width + px(40.) < px(420.));
        assert!(small.height + px(40.) + TITLE_BAR_HEIGHT < px(280.));
        assert!(large.height > px(8. * 1.75 * 18. + 2. * visual::SPACE_3 + 48.));
    }
}
