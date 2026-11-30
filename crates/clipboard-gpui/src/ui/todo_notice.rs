use super::*;
use clipboard_core::TodoReminder;
use std::borrow::Cow;

fn markdown_excerpt(text: &str) -> Cow<'_, str> {
    let Some(line) = text.lines().map(str::trim).find(|line| !line.is_empty()) else {
        return Cow::Borrowed("");
    };
    let mut excerpt = Cow::Borrowed(line.trim_start_matches(['#', '-', '*', '`', '>', ' ']));
    for marker in ["**", "__"] {
        if excerpt.contains(marker) {
            excerpt = Cow::Owned(excerpt.replace(marker, ""));
        }
    }
    if excerpt.trim().is_empty() {
        Cow::Borrowed("")
    } else {
        excerpt
    }
}

fn truncate_excerpt(text: Cow<'_, str>, max_chars: usize) -> Cow<'_, str> {
    let Some((end, _)) = text.char_indices().nth(max_chars) else {
        return text;
    };
    Cow::Owned(match text {
        Cow::Borrowed(text) => format!("{}…", &text[..end]),
        Cow::Owned(mut text) => {
            text.truncate(end);
            text.push('…');
            text
        }
    })
}

pub(super) fn show_due_reminders(
    reminders: Vec<TodoReminder>,
    language: LanguagePreference,
    cx: &App,
) {
    cx.background_executor()
        .spawn(async move {
            let title = tr(language, "待办提醒", "TODO reminder");
            for reminder in reminders {
                let excerpt = markdown_excerpt(&reminder.text);
                let message = if excerpt.is_empty() {
                    Cow::Borrowed(tr(
                        language,
                        "待办已到提醒时间",
                        "A TODO is due for a reminder",
                    ))
                } else {
                    truncate_excerpt(excerpt, 100)
                };
                if let Err(error) = clipboard_platform::notification::show(title, &message) {
                    tracing::warn!(id = reminder.id, %error, "Could not show TODO reminder");
                }
            }
        })
        .detach();
}

#[cfg(test)]
mod tests {
    use super::{markdown_excerpt, truncate_excerpt};

    #[test]
    fn reminder_excerpt_truncates_multibyte_text_by_character() {
        let source = format!("# {}", "待".repeat(120));
        let excerpt = truncate_excerpt(markdown_excerpt(&source), 100);
        assert_eq!(excerpt.chars().count(), 101);
        assert!(excerpt.starts_with('待'));
        assert!(excerpt.ends_with('…'));
    }
}
