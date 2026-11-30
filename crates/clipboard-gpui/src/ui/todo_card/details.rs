use super::super::todo_layout::TodoSection;
use super::super::*;
use chrono::{DateTime, Datelike, Local, NaiveDateTime};
use gpui_kit::component::tag::Tag;

#[derive(Clone)]
pub(super) struct TodoCardDetails {
    pub pinned: bool,
    reminder_label: Option<SharedString>,
    summary: Option<SharedString>,
}

impl TodoCardDetails {
    pub(super) fn new(view: &ClipboardView, todo: &Todo, now: NaiveDateTime) -> Self {
        let reminder_label = todo.reminder_at.and_then(|at| {
            let at = DateTime::from_timestamp(at, 0)?.with_timezone(&Local);
            let pattern = if at.year() == now.year() {
                "%m-%d %H:%M"
            } else {
                "%Y-%m-%d %H:%M"
            };
            let label = tr(view.language, "提醒", "Reminder");
            Some(format!("{label} {}", at.format(pattern)).into())
        });
        Self {
            pinned: todo.pinned,
            reminder_label,
            summary: todo_summary(view, todo, now),
        }
    }

    pub(super) fn metadata(&self, preview: Option<Button>, cx: &App) -> Option<Div> {
        if preview.is_none()
            && !self.pinned
            && self.reminder_label.is_none()
            && self.summary.is_none()
        {
            return None;
        }
        Some(
            div()
                .h(px(visual::METADATA_ROW_HEIGHT))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(visual::SPACE_1))
                .text_size(px(visual::TEXT_SMALL))
                .text_color(cx.theme().muted_foreground)
                // Keep the disclosure clear of the floating Add button.
                .children(preview)
                .when(self.pinned, |row| {
                    row.child(
                        Icon::new(gpui_kit::assets::IconName::Pin)
                            .size(px(visual::ICON_SMALL))
                            .text_color(cx.theme().primary),
                    )
                })
                .children(self.reminder_label.as_ref().map(|label| {
                    Tag::secondary()
                        .small()
                        .h(px(visual::METADATA_ROW_HEIGHT - 2.))
                        .px(px(visual::SPACE_1))
                        .text_size(px(visual::TEXT_SMALL))
                        .flex_none()
                        .child(label.clone())
                }))
                .children(
                    self.summary
                        .as_ref()
                        .map(|summary| div().flex_1().min_w_0().truncate().child(summary.clone())),
                ),
        )
    }
}

pub(super) fn render_todo_header(
    section: TodoSection,
    count: usize,
    height: Pixels,
    language: LanguagePreference,
    cx: &App,
) -> Div {
    div()
        .flex_none()
        .h(height)
        .px(px(PAGE_PADDING))
        .flex()
        .items_center()
        .gap(px(visual::SPACE_2))
        .text_size(px(visual::TEXT_SMALL))
        .text_color(cx.theme().muted_foreground)
        .child(
            div()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(section.label(language)),
        )
        .child(count.to_string())
        .child(div().flex_1().border_t_1().border_color(cx.theme().border))
}

fn todo_summary(view: &ClipboardView, todo: &Todo, now: NaiveDateTime) -> Option<SharedString> {
    let language = view.language;
    let preference = view.todo_preference.value;
    let mut summary = String::new();
    for (show, timestamp, label) in [
        (
            preference.show_created,
            &todo.created_at,
            tr(language, "创建 ", "Created "),
        ),
        (
            preference.show_edited,
            &todo.updated_at,
            tr(language, "编辑 ", "Edited "),
        ),
    ] {
        if show && !timestamp.is_empty() {
            if !summary.is_empty() {
                summary.push_str(" · ");
            }
            summary.push_str(label);
            summary.push_str(&format_card_time(
                timestamp,
                view.display.value.time_format,
                language,
                now,
            ));
        }
    }
    (!summary.is_empty()).then(|| summary.into())
}
