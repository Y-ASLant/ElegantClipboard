use super::*;
use crate::ui::drag_visual::{CardSurface, CardText, HistoryCardSnapshot};

/// A sample, never a row from the user's clipboard. The history renderer owns
/// typography, density, metadata placement and the independent card radius.
pub(super) fn card(
    language: LanguagePreference,
    display: DisplayPreference,
    font_size: u8,
    accent: Option<ThemeColor>,
    disabled: bool,
    window: &mut Window,
    cx: &mut App,
) -> Button {
    let selection = window.use_keyed_state("appearance-preview-selected", cx, |_, _| true);
    let selected = accent.is_some() || *selection.read(cx);
    let text = tr(
        language,
        "周五 14:30 · 设计评审",
        "Friday at 2:30 PM · Design review",
    );
    let sample = HistoryCardSnapshot {
        media: None,
        is_pinned: false,
        card_index: 0,
        source_app_name: display
            .show_source_app
            .then(|| tr(language, "备忘录", "Notes").into()),
        source_app_icon: None,
        display,
        language,
        summary: summary(text, display, language).into(),
        title: CardText::plain(text),
        is_note: false,
        source_match: None,
        thumbnail_path: None,
        thumbnail: None,
        file_warning: false,
        file_icon: IconName::File,
        selected,
    };
    let card = sample
        .surface(CardSurface::Sample, cx)
        .w_full()
        .font_normal()
        .when_some(accent, |card, accent| {
            let (wash, stroke) =
                crate::design_system::preview_selection(accent, cx.theme().is_dark());
            card.bg(wash).border_color(stroke)
        });
    let density = display.card_density;
    let line = f32::from(font_size) * visual::COPY_LINE_HEIGHT;
    let height = visual::row_height_for_body(density, line) - 2. * visual::card_spacing(density);
    let action = if selected {
        tr(language, "预览未选中卡片", "Preview unselected card")
    } else {
        tr(language, "预览选中卡片", "Preview selected card")
    };
    Button::new("appearance-preview")
        .ghost()
        .disabled(disabled)
        .w_full()
        .h(px(height))
        .p_0()
        .accessibility_label(action)
        .tooltip(action)
        .child(card)
        .on_click(move |_, window, cx| {
            selection.update(cx, |value, _| *value = !*value);
            window.refresh();
        })
}

fn summary(text: &str, display: DisplayPreference, language: LanguagePreference) -> String {
    use std::fmt::Write as _;

    let mut result = match (display.show_time, display.time_format) {
        (false, _) if display.show_content_type => tr(language, "文本", "Text"),
        (false, _) => "",
        (true, TimeFormat::Absolute) => tr(language, "今天 09:41", "Today 09:41"),
        (true, TimeFormat::Relative) => tr(language, "刚刚", "Just now"),
    }
    .to_owned();
    if display.show_char_count {
        if !result.is_empty() {
            result.push_str(" · ");
        }
        let unit = tr(language, "字符", "characters");
        let _ = write!(result, "{} {unit}", text.chars().count());
    }
    if display.show_byte_size {
        if !result.is_empty() {
            result.push_str(" · ");
        }
        result.push_str(&format_bytes(text.len() as u64));
    }
    result
}
