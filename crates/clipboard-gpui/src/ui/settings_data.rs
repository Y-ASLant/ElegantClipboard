use super::settings_common::{owner_state, segmented_choice};
use super::settings_fields::{SettingLabel, multi_toggle};
use super::settings_kit::{settings_grid, stat_tile, tiles_item};
use super::*;
use gpui_kit::assets::IconName as KitIcon;
use gpui_kit::component::{
    chart::BarChart,
    empty::{Empty, EmptyDescription},
    setting::SettingItem,
};

impl SettingsWindowView {
    pub(super) fn settings_monitor_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(owner) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = owner.language;
        let saved = owner.monitor_types;
        let owner = self.owner.clone();
        type MonitorChoice = (
            SettingLabel,
            fn(MonitorTypesPreference) -> bool,
            fn(&mut MonitorTypesPreference, bool),
        );
        let choices: [MonitorChoice; 6] = [
            (("文本", "Text"), |p| p.text, |p, value| p.text = value),
            (("网址", "URL"), |p| p.url, |p, value| p.url = value),
            (("HTML", "HTML"), |p| p.html, |p, value| p.html = value),
            (("RTF", "RTF"), |p| p.rtf, |p, value| p.rtf = value),
            (("图片", "Images"), |p| p.image, |p, value| p.image = value),
            (("文件", "Files"), |p| p.files, |p, value| p.files = value),
        ];
        let icons = [
            KitIcon::FileText,
            KitIcon::Globe,
            KitIcon::Code,
            KitIcon::ScrollText,
            KitIcon::Image,
            KitIcon::Files,
        ];
        vec![
            SettingItem::render(move |options, _, _| {
                let owner = owner.clone();
                multi_toggle(
                    "settings-monitor",
                    std::array::from_fn::<_, 6, _>(|i| {
                        let ((zh, en), get, set) = choices[i];
                        let checked = get(saved.value);
                        let mut next = saved.value;
                        set(&mut next, !checked);
                        (
                            icons[i],
                            tr(language, zh, en),
                            checked,
                            saved.pending || !next.valid() || options.is_disabled(),
                        )
                    }),
                    options.size(),
                    move |i, checked, cx| {
                        let _ = owner.update(cx, |owner, cx| {
                            let mut next = owner.monitor_types.value;
                            choices[i].2(&mut next, checked);
                            owner.save_monitor_types(next, cx);
                        });
                    },
                )
            })
            .keywords(
                choices
                    .into_iter()
                    .flat_map(|((zh, en), ..)| [zh, en])
                    .chain(["监听", "Monitor"]),
            ),
        ]
    }

    /// One deduplication strategy, independent of clipboard restoration.
    pub(super) fn settings_dedup_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(owner) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = owner.language;
        let strategy = owner.dedup_strategy.value;
        let strategy_pending = owner.dedup_strategy.pending;
        let restore_pending = owner.restore_clipboard.pending;
        let owner = self.owner.clone();
        let choices = [
            (
                DedupStrategy::MoveToTop,
                KitIcon::ArrowUp,
                ("移到列表顶部", "Move to top"),
                ("合并为同一条记录", "Merges copies into one entry"),
            ),
            (
                DedupStrategy::AlwaysNew,
                KitIcon::Copy,
                ("各存一条", "Keep separate entries"),
                (
                    "保留每次复制的独立时间线",
                    "Keeps every copy on the timeline",
                ),
            ),
        ];
        let restore_label = ("粘贴后恢复原剪贴板", "Restore clipboard after pasting");
        let restore_description = (
            "受控粘贴完成后把粘贴前的内容写回；个别应用可能需要再次手动粘贴。",
            "Writes the pre-paste clipboard content back afterwards; some apps may need a manual paste.",
        );
        vec![
            SettingItem::render(move |options, _, cx| {
                let owner = owner.clone();
                segmented_choice(
                    "settings-dedup",
                    choices.map(|(value, icon, (zh, en), _)| {
                        (value, tr(language, zh, en), Some(icon), false)
                    }),
                    strategy,
                    options.is_disabled(),
                    cx,
                    move |value, cx| {
                        let _ = owner.update(cx, |owner, cx| {
                            if !owner.dedup_strategy.pending
                                && owner.dedup_strategy.value != value
                                && owner.send(Command::SetDedupStrategy(value), cx)
                            {
                                owner.dedup_strategy.pending = true;
                                cx.notify();
                            }
                        });
                    },
                )
            })
            .disabled(strategy_pending)
            .keywords(
                choices
                    .into_iter()
                    .flat_map(|(_, _, label, detail)| [label, detail])
                    .flat_map(|(zh, en)| [zh, en])
                    .chain(["监听", "Monitor"]),
            ),
            self.setting(
                restore_label,
                self.owner_switch(
                    |owner| owner.restore_clipboard.value,
                    |owner, enabled, cx| {
                        if !owner.restore_clipboard.pending
                            && owner.restore_clipboard.value != enabled
                            && owner.send(Command::SetRestoreClipboard(enabled), cx)
                        {
                            owner.restore_clipboard.pending = true;
                            cx.notify();
                        }
                    },
                ),
            )
            .disabled(restore_pending)
            .keywords([
                restore_label.0,
                restore_label.1,
                restore_description.0,
                restore_description.1,
                "Monitor",
            ]),
        ]
    }

    pub(super) fn settings_daily_counts_items(&self, cx: &App) -> Vec<SettingItem> {
        let Some(owner) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = owner.language;
        let owner = self.owner.clone();
        vec![tiles_item(
            &["最近 7 天", "Past 7 days", "每日条数", "Daily counts"],
            move |_, _, cx| {
                let counts = owner_state(&owner, cx).and_then(|owner| owner.daily_counts.clone());
                daily_counts_view(language, counts.as_deref(), cx)
            },
        )]
    }
}

fn daily_counts_view(
    language: LanguagePreference,
    counts: Option<&[(String, i64)]>,
    cx: &App,
) -> AnyElement {
    let empty = |text| {
        Empty::new()
            .p_0()
            .items_start()
            .text_left()
            .child(EmptyDescription::new().child(text))
            .into_any_element()
    };
    let Some(counts) = counts else {
        return empty(tr(
            language,
            "尚未获取每日统计",
            "Daily counts are not available",
        ));
    };
    let today = chrono::Local::now().date_naive();
    let data = (0..7)
        .rev()
        .map(|offset| {
            let day = (today - chrono::Duration::days(offset)).to_string();
            let count = counts
                .iter()
                .find(|(date, _)| date == &day)
                .map_or(0, |(_, count)| *count);
            (day, count)
        })
        .collect::<Vec<_>>();
    if data.iter().all(|(_, count)| *count == 0) {
        return empty(tr(
            language,
            "最近 7 天没有历史记录",
            "No items in the past 7 days",
        ));
    }
    let total: i64 = data.iter().map(|(_, count)| *count).sum();
    let peak = data.iter().map(|(_, count)| *count).max().unwrap_or(0);
    v_flex()
        .w_full()
        .min_w_0()
        .gap_3()
        .child(
            div()
                .w_full()
                .min_w_0()
                .p_3()
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .h(px(visual::DAILY_CHART_HEIGHT))
                        .child(
                            BarChart::new(data.clone())
                                .id("daily-clipboard-counts")
                                .name(tr(language, "历史条数", "Items"))
                                .band(|(date, _)| date[5..].to_owned())
                                .value(|(_, count)| *count as f64)
                                .label(|(_, count)| count.to_string())
                                .grid(false),
                        ),
                ),
        )
        .child(
            settings_grid(3)
                .child(stat_tile(
                    tr(language, "7 天合计", "7-day total"),
                    total.to_string(),
                    None,
                    cx,
                ))
                .child(stat_tile(
                    tr(language, "单日峰值", "Peak day"),
                    peak.to_string(),
                    None,
                    cx,
                ))
                .child(stat_tile(
                    tr(language, "日均", "Daily average"),
                    format!("{:.1}", total as f64 / 7.),
                    None,
                    cx,
                )),
        )
        .into_any_element()
}
