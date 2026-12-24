use super::*;
use gpui_kit::component::kbd::Kbd;
pub(super) fn paste_registration_summary(
    language: LanguagePreference,
    warnings: &[PasteRegistrationWarning],
) -> Option<String> {
    let sequence = warnings.iter().find(|warning| warning.slot == 0);
    let mut message = sequence.map(|warning| match language {
        LanguagePreference::Chinese => format!("序列粘贴推进键不可用：{warning}"),
        LanguagePreference::English => {
            format!("The sequence paste advance key is unavailable: {warning}")
        }
    });
    if let Some(first) = warnings.iter().find(|warning| warning.slot != 0) {
        let count = warnings.len() - usize::from(sequence.is_some());
        let slots = match language {
            LanguagePreference::Chinese => format!(
                "{count} 个快速粘贴组合键不可用（如 {first}）；可在设置 → 快捷键中更换或关闭快速粘贴"
            ),
            LanguagePreference::English => format!(
                "{count} quick paste shortcuts are unavailable (e.g. {first}); change or disable them in Settings → Shortcuts"
            ),
        };
        if let Some(message) = &mut message {
            message.push_str("; ");
            message.push_str(&slots);
        } else {
            return Some(slots);
        }
    }
    message
}

pub(super) fn hover_zoom_modifier(modifiers: Modifiers) -> bool {
    if cfg!(target_os = "macos") {
        modifiers.platform
    } else {
        modifiers.control
    }
}

pub(super) fn hotkey_label(language: LanguagePreference, choice: &HotkeyPreference) -> &str {
    if *choice == HotkeyPreference::Disabled {
        tr(language, "关闭", "Disabled")
    } else {
        choice.label()
    }
}

/// Renders a Kit `Kbd` chip when the string parses; otherwise plain fallback text.
pub(super) fn shortcut_binding_display(
    shortcut: &str,
    fallback: impl Into<SharedString>,
) -> AnyElement {
    let fallback = fallback.into();
    if shortcut.trim().is_empty() {
        return div().flex_none().child(fallback).into_any_element();
    }
    shortcut_kbd(shortcut).map_or_else(
        || {
            div()
                .flex_none()
                .child(shortcut.to_owned())
                .into_any_element()
        },
        |kbd| kbd.into_any_element(),
    )
}

pub(super) fn shortcut_kbd(shortcut: &str) -> Option<Kbd> {
    let mut parts = shortcut.split('+');
    let key = parts.next_back()?.trim();
    if key.is_empty() {
        return None;
    }
    let mut modifiers = Modifiers::default();
    for part in parts {
        if part.eq_ignore_ascii_case("ctrl") || part.eq_ignore_ascii_case("control") {
            modifiers.control = true;
        } else if part.eq_ignore_ascii_case("alt") {
            modifiers.alt = true;
        } else if part.eq_ignore_ascii_case("shift") {
            modifiers.shift = true;
        } else if ["win", "cmd", "command", "super"]
            .iter()
            .any(|name| part.eq_ignore_ascii_case(name))
        {
            modifiers.platform = true;
        } else {
            return None;
        }
    }
    Some(Kbd::new(Keystroke {
        key: key.to_ascii_lowercase(),
        modifiers,
        ..Default::default()
    }))
}

pub(super) fn shortcut_from_keystroke(
    keystroke: &Keystroke,
    shift_down: bool,
    main: bool,
) -> Result<String, String> {
    let modifiers = keystroke.modifiers;
    if modifiers.function || (!main && modifiers.platform && !cfg!(target_os = "macos")) {
        return Err("不支持此修饰键".into());
    }
    let mut parts = Vec::new();
    if modifiers.control {
        parts.push("Ctrl");
    }
    if modifiers.alt {
        parts.push("Alt");
    }
    if shift_down {
        parts.push("Shift");
    }
    if modifiers.platform {
        parts.push(if cfg!(target_os = "macos") {
            "Cmd"
        } else {
            "Win"
        });
    }
    parts.push(keystroke.key.as_str());
    if main {
        clipboard_platform::hotkey::normalize_main_shortcut(&parts.join("+"))
    } else {
        normalize_paste_shortcut(&parts.join("+"))
    }
    .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::{
        LanguagePreference, PasteRegistrationWarning, paste_registration_summary,
        shortcut_from_keystroke,
    };
    use gpui_kit::{Keystroke, Modifiers};

    #[test]
    fn gpui_keystrokes_become_paste_shortcuts() {
        let stroke = Keystroke {
            modifiers: Modifiers {
                control: true,
                alt: true,
                ..Default::default()
            },
            key: "z".into(),
            ..Default::default()
        };
        assert_eq!(
            shortcut_from_keystroke(&stroke, false, false).unwrap(),
            "Ctrl+Alt+Z"
        );
        let shifted_digit = Keystroke {
            modifiers: Modifiers {
                alt: true,
                ..Default::default()
            },
            key: "!".into(),
            ..Default::default()
        };
        assert_eq!(
            shortcut_from_keystroke(&shifted_digit, true, false).unwrap(),
            "Alt+Shift+1"
        );
        let windows = Keystroke {
            modifiers: Modifiers {
                platform: true,
                ..Default::default()
            },
            key: "f9".into(),
            ..Default::default()
        };
        assert_eq!(
            shortcut_from_keystroke(&windows, false, true).unwrap(),
            if cfg!(target_os = "macos") {
                "Cmd+F9"
            } else if cfg!(target_os = "linux") {
                "Super+F9"
            } else {
                "Win+F9"
            }
        );
        assert_eq!(
            shortcut_from_keystroke(&windows, false, false).is_ok(),
            cfg!(target_os = "macos")
        );
        let bare = Keystroke {
            key: "z".into(),
            ..Default::default()
        };
        assert!(shortcut_from_keystroke(&bare, false, false).is_err());
    }

    #[test]
    fn recording_keeps_the_base_key_when_gpui_consumes_shift() {
        let mut stroke = Keystroke {
            modifiers: Modifiers {
                alt: true,
                ..Default::default()
            },
            ..Default::default()
        };
        for (plain, shifted) in "`-=[]\\;',./".chars().zip("~_+{}|:\"<>?".chars()) {
            stroke.key = plain.to_string();
            assert_eq!(
                shortcut_from_keystroke(&stroke, false, true).unwrap(),
                format!("Alt+{plain}")
            );
            let with_shift = format!("Alt+Shift+{plain}");
            assert_eq!(
                shortcut_from_keystroke(&stroke, true, false).unwrap(),
                with_shift
            );
            stroke.key = shifted.to_string();
            assert_eq!(
                shortcut_from_keystroke(&stroke, false, true).unwrap(),
                with_shift
            );
            assert_eq!(
                shortcut_from_keystroke(&stroke, true, false).unwrap(),
                with_shift
            );
        }
    }

    #[test]
    fn many_failures_produce_one_bounded_status_with_a_representative_error() {
        let warnings = (0..32)
            .map(|index| PasteRegistrationWarning {
                slot: 1,
                favorite: false,
                message: format!("conflict-{index}"),
            })
            .collect::<Vec<_>>();
        for language in [LanguagePreference::Chinese, LanguagePreference::English] {
            assert!(paste_registration_summary(language, &[]).is_none());
            let summary = paste_registration_summary(language, &warnings).unwrap();
            assert!(summary.contains("32"));
            assert!(summary.contains("conflict-0"));
            assert!(!summary.contains("conflict-31"));
            assert!(summary.chars().count() < 170);
        }
    }
}
