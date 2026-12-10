use super::super::settings_common::settings_description;
use super::super::settings_kit::{settings_grid, stat_tile};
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
    let images_value = format!(
        "{} · {}{}",
        format_bytes(size.image_bytes),
        size.image_count,
        tr(language, " 个", ""),
    );
    let staged_bytes = if size.staged_count > 0 || size.staged_bytes > 0 {
        size.staged_bytes
    } else {
        0
    };
    let slices = [
        (
            SharedString::from(tr(language, "数据库", "Database")),
            size.database_bytes as f32,
            cx.theme().primary,
        ),
        (
            SharedString::from(tr(language, "图片", "Images")),
            size.image_bytes as f32,
            cx.theme().magenta,
        ),
        (
            SharedString::from(tr(language, "待清理", "Pending cleanup")),
            staged_bytes as f32,
            cx.theme().yellow,
        ),
    ];
    let total = slices.iter().map(|(_, value, _)| *value).sum::<f32>();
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
                    div().w(px(132.)).h(px(132.)).flex_shrink_0().child(
                        PieChart::new(slices.clone())
                            .id("data-usage-donut")
                            .inner_radius_ratio(0.62)
                            .value(|(_, value, _)| *value)
                            .color(|(_, _, color)| *color)
                            .tooltip_name(|(label, _, _)| label.clone())
                            .tooltip_value(|(label, value, _), _, _| {
                                SharedString::from(format!(
                                    "{} · {}",
                                    label,
                                    format_bytes(*value as u64)
                                ))
                            })
                            .appear(false),
                    ),
                )
                .child(
                    v_flex()
                        .min_w_0()
                        .flex_1()
                        .gap_2()
                        .children(slices.iter().map(|(label, value, color)| {
                            let share = if total > 0. {
                                format!("{:.0}%", *value / total * 100.)
                            } else {
                                "0%".to_owned()
                            };
                            h_flex()
                                .w_full()
                                .min_w_0()
                                .items_center()
                                .gap_2()
                                .child(div().size_2().flex_shrink_0().rounded_full().bg(*color))
                                .child(div().min_w_0().flex_1().text_sm().child(label.clone()))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_sm()
                                        .font_medium()
                                        .child(format_bytes(*value as u64)),
                                )
                                .child(
                                    div()
                                        .w(px(40.))
                                        .flex_shrink_0()
                                        .text_right()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(share),
                                )
                        })),
                ),
        )
        .child(
            settings_grid(3)
                .child(stat_tile(
                    tr(language, "总计", "Total"),
                    format_bytes(size.total_bytes),
                    None,
                    cx,
                ))
                .child(stat_tile(
                    tr(language, "数据库", "Database"),
                    format_bytes(size.database_bytes),
                    None,
                    cx,
                ))
                .child(stat_tile(
                    tr(language, "图片", "Images"),
                    images_value,
                    None,
                    cx,
                )),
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
