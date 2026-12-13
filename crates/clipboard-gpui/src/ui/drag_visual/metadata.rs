use super::*;
use gpui_kit::component::tooltip::Tooltip;

/// Keep whole fields, in priority order. Only the first (a warning or time)
/// may itself need an ellipsis. These separators belong to row_summary, never
/// to a clipboard preview or a source application name.
fn summary_end(summary: &str, fits: impl Fn(usize) -> bool) -> usize {
    if fits(summary.len()) {
        return summary.len();
    }
    let mut end = summary.len();
    for (index, _) in summary.rmatch_indices(" · ") {
        end = index;
        if fits(index) {
            break;
        }
    }
    end
}

fn source_limit(available: Pixels, primary: Pixels, actions: Pixels) -> Pixels {
    let gap = px(visual::SPACE_2);
    let action_space = if actions > px(0.) {
        actions + gap
    } else {
        px(0.)
    };
    // Leave at least a short clickable name when no application icon exists.
    (available - primary - gap - action_space)
        .max(px(visual::CONTROL_HEIGHT))
        .min(available * 0.3)
        .min(px(200.))
}

impl HistoryCardSnapshot {
    pub(super) fn metadata_row(&self, surface: CardSurface<'_>, cx: &App) -> Div {
        let (window, action_width, actions, source_filter, drop_hint) = match surface {
            CardSurface::History {
                window,
                action_width,
                actions,
                source_filter,
                ..
            } => (Some(window), action_width, actions, source_filter, None),
            CardSurface::Drag(hint) => (None, px(0.), None, None, hint),
            CardSurface::Sample => (None, px(0.), None, None, None),
        };
        let gap = px(visual::SPACE_2);
        let font = px(visual::TEXT_SMALL);
        let mut available = window.map_or(px(0.), |w| {
            visual::history_body_width(w.viewport_size().width, self.display.card_density)
        });
        let number = self
            .display
            .show_card_number
            .then(|| SharedString::from((self.card_index + 1).to_string()));
        if let (Some(number), Some(window)) = (&number, window) {
            let text = visual::toolbar_text_width(number.clone(), font, window, cx).ceil();
            available -= gap + (text + px(2. * visual::SPACE_1)).max(px(visual::SPACE_6));
        }
        let summary = drop_hint.map_or_else(|| self.summary.clone(), SharedString::from);
        let line = window.map(|window| {
            let mut style = window.text_style();
            style.font_family = cx.theme().font_family.clone();
            window
                .text_system()
                .layout_line(&summary, font, &[style.to_run(summary.len())], None)
        });
        // Always plan for the buttons to avoid moving the filter under the
        // pointer. Only spend their reserved space while they are visible.
        let primary = line.as_ref().map_or(px(0.), |line| {
            let end = summary.find(" · ").unwrap_or(summary.len());
            line.x_for_index(end).ceil()
        });
        let source = self
            .source_badge(
                source_filter,
                window,
                source_limit(available, primary, action_width),
                cx,
            )
            .map(|(width, badge)| {
                available -= width + gap;
                badge
            });
        if actions.is_some() {
            available -= action_width + gap;
        }
        let (visible, hidden) = if let Some(line) = line {
            let end = summary_end(&summary, |end| line.x_for_index(end).ceil() <= available);
            let visible = if end == summary.len() {
                summary.clone()
            } else {
                summary[..end].to_owned().into()
            };
            (visible, line.width.ceil() > available)
        } else {
            (summary.clone(), false)
        };
        h_flex()
            .h(px(visual::METADATA_ROW_HEIGHT))
            .flex_none()
            .gap(gap)
            .text_size(font)
            .text_color(if self.file_warning {
                cx.theme().danger
            } else {
                cx.theme().muted_foreground.opacity(0.85)
            })
            .child(
                div()
                    .id(("history-summary", self.card_index))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(drop_hint.is_some(), |label| {
                        label.text_color(cx.theme().accent_foreground)
                    })
                    .when(hidden, |label| {
                        label
                            .aria_label(summary.clone())
                            .tooltip(move |window, cx| {
                                Tooltip::new(summary.clone()).build(window, cx)
                            })
                    })
                    .child(visible),
            )
            .children(actions)
            .children(source)
            .when_some(number, |footer, number| {
                footer.child(
                    div()
                        .flex_none()
                        .min_w(px(visual::SPACE_6))
                        .h(px(visual::SPACE_4))
                        .px(px(visual::SPACE_1))
                        .rounded_full()
                        .bg(cx.theme().primary.opacity(0.12))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(cx.theme().primary)
                        .child(number),
                )
            })
    }

    fn source_badge(
        &self,
        source_filter: Option<WeakEntity<ClipboardView>>,
        window: Option<&Window>,
        limit: Pixels,
        cx: &App,
    ) -> Option<(Pixels, AnyElement)> {
        if !self.display.show_source_app {
            return None;
        }
        let font = px(visual::TEXT_SMALL);
        let name = self.source_app_name.clone().unwrap_or_default();
        let icon = self
            .source_app_icon
            .as_deref()
            .filter(|path| !path.is_empty());
        let (show_name, show_icon) =
            source_app_parts(self.display.source_app_display, icon.is_some());
        let show_name = show_name
            && !name.is_empty()
            && (!show_icon
                || window.is_none()
                || limit >= px(visual::ICON_SIZE + visual::SPACE_1) + font * 2.);
        if !show_name && !show_icon {
            return None;
        }
        let width = window.map(|window| {
            let mut width = if show_icon {
                px(visual::ICON_SIZE)
            } else {
                px(0.)
            };
            if show_name {
                if show_icon {
                    width += px(visual::SPACE_1);
                }
                width += visual::toolbar_text_width(name.clone(), font, window, cx).ceil();
            }
            width.min(limit)
        });
        let badge = h_flex()
            .text_size(font)
            .font_normal()
            .text_color(cx.theme().muted_foreground.opacity(0.85))
            .gap(px(visual::SPACE_1))
            .max_w(px(200.))
            .when_some(width, |badge, width| badge.w(width))
            .overflow_hidden()
            .when_some(icon.filter(|_| show_icon), |badge, path| {
                badge.child(
                    img(PathBuf::from(path))
                        .size(px(visual::ICON_SIZE))
                        .flex_none()
                        .object_fit(ObjectFit::Contain)
                        .with_fallback(|| div().into_any_element()),
                )
            })
            .when(show_name, |badge| {
                badge.child(div().min_w_0().truncate().child(name.clone()))
            });
        let Some(owner) = source_filter.filter(|_| !name.is_empty()) else {
            return Some((width.unwrap_or_default(), badge.into_any_element()));
        };
        let hint = tr(self.language, "仅看此应用", "Filter by this app");
        let icon = self.source_app_icon.clone();
        Some((
            width.unwrap_or_default(),
            Button::new(("filter-source", self.card_index))
                .ghost()
                .xsmall()
                .p_0()
                .border_0()
                .flex_none()
                .when_some(width, |button, width| button.w(width))
                .h(px(visual::METADATA_ROW_HEIGHT))
                .tooltip(format!("{hint} · {name}"))
                .child(badge)
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    let _ = owner.update(cx, |view, cx| {
                        view.select_source_app(
                            Some(crate::state::SourceAppFilter {
                                name: name.to_string(),
                                icon: icon.as_deref().map(str::to_owned),
                            }),
                            window,
                            cx,
                        );
                    });
                })
                .into_any_element(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{px, source_limit, summary_end, visual};

    #[test]
    fn narrow_source_badge_leaves_timestamp_visible_when_actions_appear() {
        let available = px(242.);
        let time = px(72.);
        let buttons = px(visual::METADATA_ROW_HEIGHT) * 6;
        let source = source_limit(available, time, buttons);
        assert!(source >= px(visual::ICON_SIZE));
        assert!(source + buttons + time + px(2. * visual::SPACE_2) <= available);
    }

    #[test]
    fn tight_footer_drops_whole_fields_without_losing_the_warning() {
        let text = "源文件已失效 · 12:30 · 3 项 · 16 MB";
        for (fits_through, expected) in [
            ("源", "源文件已失效"),
            ("源文件已失效 · 12:30 · 3", "源文件已失效 · 12:30"),
            (text, text),
        ] {
            assert_eq!(
                &text[..summary_end(text, |end| end <= fits_through.len())],
                expected
            );
        }
    }
}
