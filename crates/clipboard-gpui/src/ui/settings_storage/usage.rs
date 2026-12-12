use super::super::settings_common::settings_description;
use super::super::*;
use gpui_kit::component::chart::PieChart;

pub(super) fn data_usage(
    language: LanguagePreference,
    data_size: Option<&DataSizeInfo>,
    cx: &App,
) -> AnyElement {
    let Some(size) = data_size else {
        return settings_description(
            tr(
                language,
                "尚未统计，点击刷新占用",
                "Not calculated yet. Select Refresh usage.",
            ),
            cx,
        )
        .into_any_element();
    };
    let label = |zh, en| SharedString::from(tr(language, zh, en));
    let slices = [
        (
            label("数据库", "Database"),
            size.database_bytes,
            cx.theme().primary,
        ),
        (
            label("图片", "Images"),
            size.image_bytes,
            cx.theme().magenta,
        ),
        (
            label("待清理", "Pending cleanup"),
            size.staged_bytes,
            cx.theme().yellow,
        ),
    ];
    let total = slices
        .iter()
        .map(|(_, bytes, _)| *bytes as f64)
        .sum::<f64>();
    v_flex()
        .w_full()
        .min_w_0()
        .gap_3()
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap_4()
                .p_3()
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(cx.theme().border)
                .child(
                    v_flex()
                        .w(relative(0.32))
                        .items_center()
                        .gap_1()
                        .child(
                            div().size(rems(7.)).max_w_full().child(
                                PieChart::new(slices.clone())
                                    .id("data-usage-donut")
                                    .inner_radius_ratio(0.62)
                                    .value(|(_, bytes, _)| *bytes as f32)
                                    .color(|(_, _, color)| *color)
                                    .tooltip_name(|(label, _, _)| label.clone())
                                    .tooltip_value(|(_, bytes, _), _, _| {
                                        format_bytes(*bytes).into()
                                    })
                                    .appear(false),
                            ),
                        )
                        .child(
                            h_flex()
                                .flex_wrap()
                                .justify_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(label("总计", "Total")),
                                )
                                .child(div().font_semibold().child(format_bytes(size.total_bytes))),
                        ),
                )
                .child(
                    v_flex()
                        .min_w_0()
                        .flex_1()
                        .gap_2()
                        .child(
                            div()
                                .pb_2()
                                .border_b_1()
                                .border_color(cx.theme().border)
                                .text_sm()
                                .font_medium()
                                .child(label("占用构成", "Storage breakdown")),
                        )
                        .children(
                            slices
                                .iter()
                                .enumerate()
                                .map(|(ix, (label, bytes, color))| {
                                    let share = if total > 0. {
                                        *bytes as f64 / total
                                    } else {
                                        0.
                                    };
                                    let caption = if ix == 1 {
                                        SharedString::from(format!(
                                            "{label} ({})",
                                            size.image_count
                                        ))
                                    } else {
                                        label.clone()
                                    };
                                    h_flex()
                                        .min_w_0()
                                        .gap_2()
                                        .child(
                                            div()
                                                .size_2()
                                                .flex_shrink_0()
                                                .rounded_full()
                                                .bg(*color),
                                        )
                                        .child(div().min_w_0().flex_1().text_sm().child(caption))
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_sm()
                                                .child(format_bytes(*bytes)),
                                        )
                                        .child(
                                            div()
                                                .w_12()
                                                .flex_shrink_0()
                                                .text_right()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(format!("{:.0}%", share * 100.)),
                                        )
                                }),
                        ),
                ),
        )
        .when(size.staged_count > 0 || size.staged_bytes > 0, |column| {
            column.child(
                Alert::info(
                    "data-usage-staged",
                    match language {
                        LanguagePreference::English => format!(
                            "Legacy copies pending cleanup: {} items / {}",
                            size.staged_count,
                            format_bytes(size.staged_bytes)
                        ),
                        LanguagePreference::Chinese => format!(
                            "待清理旧副本 {} 个 / {}",
                            size.staged_count,
                            format_bytes(size.staged_bytes)
                        ),
                    },
                )
                .small(),
            )
        })
        .into_any_element()
}
