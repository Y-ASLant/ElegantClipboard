use super::settings_common::owner_state;
use super::settings_fields::{SettingLabel, labeled_radios, paired_columns};
use super::*;
use gpui_kit::assets::IconName as KitIcon;
use gpui_kit::component::setting::SettingItem;
use gpui_kit::component::switch::Switch;

impl SoundChannel {
    fn labels(self) -> [SettingLabel; 3] {
        match self {
            Self::Copy => [
                ("启用复制音效", "Enable copy sound"),
                ("复制音效播放时机", "Copy sound timing"),
                ("试听复制音效", "Preview copy sound"),
            ],
            Self::Paste => [
                ("启用粘贴音效", "Enable paste sound"),
                ("粘贴音效播放时机", "Paste sound timing"),
                ("试听粘贴音效", "Preview paste sound"),
            ],
        }
    }

    fn title(self, language: LanguagePreference) -> SharedString {
        match self {
            Self::Copy => tr(language, "复制", "Copy").into(),
            Self::Paste => tr(language, "粘贴", "Paste").into(),
        }
    }

    fn icon(self) -> KitIcon {
        match self {
            Self::Copy => KitIcon::Sparkles,
            Self::Paste => KitIcon::Zap,
        }
    }

    fn enabled(self, audio: AudioPreference) -> bool {
        match self {
            SoundChannel::Copy => audio.copy_enabled,
            SoundChannel::Paste => audio.paste_enabled,
        }
    }

    fn timing(self, audio: AudioPreference) -> SoundTiming {
        match self {
            SoundChannel::Copy => audio.copy_timing,
            SoundChannel::Paste => audio.paste_timing,
        }
    }

    fn set_timing(self, audio: &mut AudioPreference, timing: SoundTiming) {
        match self {
            SoundChannel::Copy => audio.copy_timing = timing,
            SoundChannel::Paste => audio.paste_timing = timing,
        }
    }

    fn set_enabled(self, audio: &mut AudioPreference, enabled: bool) {
        match self {
            SoundChannel::Copy => audio.copy_enabled = enabled,
            SoundChannel::Paste => audio.paste_enabled = enabled,
        }
    }

    fn sound(self) -> Sound {
        match self {
            SoundChannel::Copy => Sound::Copy,
            SoundChannel::Paste => Sound::Paste,
        }
    }
}

impl SettingsWindowView {
    pub(super) fn settings_audio_items(&self, cx: &App) -> Vec<SettingItem> {
        if let Some(reason) = crate::capabilities::audio_unavailable_reason() {
            return vec![
                SettingItem::render(move |_, _, _| {
                    Alert::warning("audio-capability", reason).small()
                })
                .keywords(["音效", "Audio", "反馈音", "Feedback sounds"]),
            ];
        }
        let Some(state) = owner_state(&self.owner, cx) else {
            return Vec::new();
        };
        let language = self.language;
        let audio = state.audio.value;
        let pending = state.audio.pending;
        let owner = self.owner.clone();
        let channels = [SoundChannel::Copy, SoundChannel::Paste];
        vec![
            SettingItem::render(move |options, _, cx| {
                paired_columns(channels.map(|channel| {
                        let owner = owner.clone();
                        let enabled = channel.enabled(audio);
                        let [enabled_label, timing_label, preview_label] = channel.labels();
                        div()
                            .w_full()
                            .min_w_0()
                            .h_full()
                            .p_3()
                            .gap_3()
                            .rounded(cx.theme().radius)
                            .border_1()
                            .border_color(cx.theme().border)
                            .v_flex()
                            .child(
                                h_flex()
                                    .w_full()
                                    .min_w_0()
                                    .items_center()
                                    .gap_2()
                                    .child(Icon::new(channel.icon()).small().flex_shrink_0())
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .text_sm()
                                            .font_medium()
                                            .child(channel.title(language)),
                                    )
                                    .child(
                                        Switch::new(SharedString::from(format!(
                                            "audio-enabled-{}",
                                            channel as u8
                                        )))
                                        .with_size(options.size())
                                        .accessibility_label(tr(
                                            language,
                                            enabled_label.0,
                                            enabled_label.1,
                                        ))
                                        .checked(enabled)
                                        .disabled(pending || options.is_disabled())
                                        .on_change({
                                            let owner = owner.clone();
                                            move |&checked, _, cx| {
                                                let _ = owner.update(cx, |owner, cx| {
                                                    let mut next = owner.audio.value;
                                                    channel.set_enabled(&mut next, checked);
                                                    owner.save_audio(next, cx);
                                                });
                                            }
                                        }),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(tr(language, timing_label.0, timing_label.1)),
                                    )
                                    .child(
                                        labeled_radios(
                                            match channel {
                                                SoundChannel::Copy => "audio-timing-copy",
                                                SoundChannel::Paste => "audio-timing-paste",
                                            },
                                            [
                                                (SoundTiming::Immediate, tr(language, "立即", "Immediate")),
                                                (SoundTiming::AfterSuccess, tr(language, "成功后", "After success")),
                                            ],
                                            channel.timing(audio),
                                            options.size(),
                                            {
                                                let owner = owner.clone();
                                                move |timing, cx| {
                                                    let _ = owner.update(cx, |owner, cx| {
                                                        let mut next = owner.audio.value;
                                                        channel.set_timing(&mut next, timing);
                                                        owner.save_audio(next, cx);
                                                    });
                                                }
                                            },
                                        )
                                        .disabled(pending || options.is_disabled() || !enabled),
                                    ),
                            )
                            .child(
                                Button::new(SharedString::from(format!(
                                    "audio-preview-{}",
                                    channel as u8
                                )))
                                .outline()
                                .with_size(options.size())
                                .icon(IconName::Play)
                                .label(tr(language, preview_label.0, preview_label.1))
                                .disabled(pending || options.is_disabled() || !enabled)
                                .on_click({
                                    let play = owner.clone();
                                    move |_, _, cx| {
                                        if !sound::play(channel.sound()) {
                                            let _ = play.update(cx, |owner, cx| {
                                                owner.set_feedback_message(
                                                    tr(
                                                        owner.language,
                                                        "音频设备不可用，无法试听",
                                                        "Audio device unavailable; preview could not play",
                                                    )
                                                    .into(),
                                                );
                                                owner.is_error = true;
                                                cx.notify();
                                            });
                                        }
                                    }
                                }),
                            )
                }))
            })
            .keywords(
                channels.into_iter()
                    .flat_map(SoundChannel::labels)
                    .flat_map(|(zh, en)| [zh, en]),
            ),
        ]
    }
}
