use super::settings_fields::radio_field;
use super::*;
use clipboard_platform::window_effect::{WindowEffectBackend, WindowEffectCapabilities};
use gpui_kit::component::{
    setting::{SettingField, SettingItem},
    slider::Slider,
};

impl SettingsWindowView {
    pub(super) fn add_window_effect_items(
        &self,
        state: &ClipboardView,
        cx: &App,
        items: &mut Vec<SettingItem>,
    ) {
        let language = state.language;
        let preference = state.window_effect.value;
        let pending = state.window_effect.pending;
        let capabilities = WindowEffectCapabilities::current();
        let backend = capabilities.resolve(preference.effect);
        let supported = capabilities.supports(preference.effect);
        let option = |effect| {
            (
                effect,
                effect_label(language, effect),
                !capabilities.supports(effect),
            )
        };
        let visible = |effect| capabilities.supports(effect) || effect == preference.effect;
        let opaque = option(WindowEffect::Opaque);
        let frosted = option(WindowEffect::Frosted);
        let mica = option(WindowEffect::Mica);
        let apply = self.update_owner(move |owner, effect, cx| {
            if capabilities.supports(effect)
                && !owner.window_effect.pending
                && owner.window_effect.value.effect != effect
            {
                owner.save_window_effect(
                    WindowEffectPreference {
                        effect,
                        ..owner.window_effect.value
                    },
                    cx,
                );
            }
        });
        let field = match (visible(WindowEffect::Frosted), visible(WindowEffect::Mica)) {
            (true, true) => radio_field([opaque, frosted, mica], preference.effect, apply),
            (true, false) => radio_field([opaque, frosted], preference.effect, apply),
            (false, true) => radio_field([opaque, mica], preference.effect, apply),
            (false, false) => radio_field([opaque], preference.effect, apply),
        };
        let material_label = ("背景材质", "Background material");
        let mut material = self
            .setting(material_label, field)
            .layout(Axis::Vertical)
            .disabled(pending);
        if supported && backend == WindowEffectBackend::LegacyAcrylic {
            material = material.description(tr(
                language,
                "当前通过 Windows 兼容模式呈现毛玻璃。",
                "Frosted glass is using the Windows compatibility backend.",
            ));
        }
        items.push(material);

        let warning = if !supported {
            let saved = effect_label(language, preference.effect);
            let actual = effect_label(language, backend.effect());
            Some(match language {
                LanguagePreference::Chinese => format!(
                    "已保存的材质“{saved}”在本机不受支持，按平台能力使用“{actual}”。原偏好仍保留；选择上方选项后才会修改保存值。"
                ),
                LanguagePreference::English => format!(
                    "The saved material “{saved}” is unavailable on this platform, which uses “{actual}” instead. Your preference is retained until you choose a supported option above."
                ),
            })
        } else if preference.effect == WindowEffect::Opaque
            && !capabilities.supports(WindowEffect::Frosted)
        {
            Some(tr(
                language,
                "当前环境没有可用的原生背景模糊能力，使用不透明背景。",
                "Native background blur is unavailable in this environment. The background remains opaque.",
            ).to_owned())
        } else {
            None
        };
        if let Some(message) = warning {
            let message = SharedString::from(message);
            items.push(
                SettingItem::render(move |options, _, _| {
                    Alert::warning("window-effect-fallback", message.clone())
                        .with_size(options.size())
                })
                .keywords([material_label.0, material_label.1]),
            );
        }

        if backend != WindowEffectBackend::Opaque {
            let slider = self.window_opacity.state().clone();
            let density = self.window_opacity.displayed(cx).clamp(
                i32::from(MIN_WINDOW_EFFECT_OPACITY),
                i32::from(MAX_WINDOW_EFFECT_OPACITY),
            );
            let label = ("背景浓度", "Background density");
            items.push(
                self.setting(
                    label,
                    SettingField::render(move |options, _, cx| {
                        div()
                            .h_flex()
                            .w_full()
                            .min_w_0()
                            .gap_2()
                            .child(
                                div().flex_1().min_w_0().child(
                                    Slider::new(&slider)
                                        .w_full()
                                        .disabled(options.is_disabled())
                                        .accessibility_label(tr(language, label.0, label.1)),
                                ),
                            )
                            .child(
                                div()
                                    .w_12()
                                    .flex_none()
                                    .text_right()
                                    .font_family("monospace")
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!("{density}%")),
                            )
                    }),
                )
                .layout(Axis::Vertical)
                .description(tr(
                    language,
                    "拖动调整 0–100，数值越高背景越实。窗口、侧栏与内容卡片共享材质层次；文字、控件和浮层保持清晰，不改变系统模糊半径。",
                    "Drag 0–100. Higher density makes the background more solid. The window, sidebar and content cards share material surfaces; text, controls and overlays stay clear. The system blur radius is unchanged.",
                ))
                .disabled(pending),
            );
        }
    }
}

fn effect_label(language: LanguagePreference, effect: WindowEffect) -> &'static str {
    match effect {
        WindowEffect::Opaque => tr(language, "无", "None"),
        WindowEffect::Frosted => tr(language, "毛玻璃", "Frosted glass"),
        WindowEffect::Mica => tr(language, "云母", "Mica"),
    }
}
