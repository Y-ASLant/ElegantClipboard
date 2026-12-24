//! Text input and GPUI recording share one spelling for each physical key.

pub(crate) struct ShortcutParts<'a> {
    pub modifiers: &'a str,
    pub key: &'a str,
    pub implied_shift: bool,
}

impl<'a> ShortcutParts<'a> {
    pub fn parse(value: &'a str) -> Option<Self> {
        let value = value.trim();
        // In `Ctrl++` the final plus is a key; `Ctrl+` is still incomplete.
        let (modifiers, token) = match value.strip_suffix('+') {
            Some(prefix) => (prefix.trim_end().strip_suffix('+')?, "+"),
            None => value.rsplit_once('+')?,
        };
        let token = token.trim();
        if token.is_empty() || modifiers.trim().is_empty() {
            return None;
        }
        let (key, implied_shift) = base_key(token);
        Some(Self {
            modifiers,
            key,
            implied_shift,
        })
    }
}

// GPUI can deliver the shifted symbol with the Shift flag already consumed.
// Keep Shift explicit in storage so registration and collision checks agree.
fn base_key(token: &str) -> (&str, bool) {
    if token.len() == 1 {
        let plain = match token {
            "~" => "`",
            "_" => "-",
            "+" => "=",
            "{" => "[",
            "}" => "]",
            "|" => "\\",
            ":" => ";",
            "\"" => "'",
            "<" => ",",
            ">" => ".",
            "?" => "/",
            "!" => "1",
            "@" => "2",
            "#" => "3",
            "$" => "4",
            "%" => "5",
            "^" => "6",
            "&" => "7",
            "*" => "8",
            "(" => "9",
            ")" => "0",
            _ => return (token, false),
        };
        return (plain, true);
    }
    for (name, key) in [
        ("Backquote", "`"),
        ("Backtick", "`"),
        ("Grave", "`"),
        ("Minus", "-"),
        ("Equal", "="),
        ("Equals", "="),
        ("BracketLeft", "["),
        ("BracketRight", "]"),
        ("Backslash", "\\"),
        ("Semicolon", ";"),
        ("Quote", "'"),
        ("Apostrophe", "'"),
        ("Comma", ","),
        ("Period", "."),
        ("Slash", "/"),
    ] {
        if token.eq_ignore_ascii_case(name) {
            return (key, false);
        }
    }
    if token.eq_ignore_ascii_case("Plus") {
        return ("=", true);
    }
    (token, false)
}

#[cfg(test)]
mod tests {
    use crate::hotkey::{
        normalize_main_shortcut, normalize_paste_shortcut, validate_paste_shortcuts,
        validate_sequence_shortcut,
    };
    use clipboard_core::preferences::{HotkeyPreference, PasteShortcutConfig};

    #[test]
    fn punctuation_aliases_and_shifted_symbols_share_bindings() -> anyhow::Result<()> {
        let names = [
            "Backquote",
            "Minus",
            "Equal",
            "BracketLeft",
            "BracketRight",
            "Backslash",
            "Semicolon",
            "Quote",
            "Comma",
            "Period",
            "Slash",
        ];
        for ((plain, shifted), name) in "`-=[]\\;',./"
            .chars()
            .zip("~_+{}|:\"<>?".chars())
            .zip(names)
        {
            let base = format!("Alt+{plain}");
            let with_shift = format!("Alt+Shift+{plain}");
            for normalize in [normalize_main_shortcut, normalize_paste_shortcut] {
                assert_eq!(normalize(&format!("alt + {name}"))?, base);
                assert_eq!(normalize(&format!("Alt+{shifted}"))?, with_shift);
                assert_eq!(normalize(&format!("Shift+Alt+{shifted}"))?, with_shift);
                assert_eq!(normalize(&with_shift)?, with_shift);
            }
            let mut slots = PasteShortcutConfig::default();
            slots.set_slot(true, 1, format!("Alt+{shifted}"))?;
            let main = HotkeyPreference::Shortcut(base);
            validate_paste_shortcuts(&slots, &main)?;
            assert!(validate_sequence_shortcut(&slots, &with_shift, &main).is_err());
            assert!(
                validate_paste_shortcuts(&slots, &HotkeyPreference::Shortcut(with_shift)).is_err()
            );
        }
        Ok(())
    }

    #[test]
    fn plus_as_the_main_key_does_not_allow_empty_or_repeated_modifiers() {
        assert_eq!(
            normalize_main_shortcut(" Ctrl + + ").unwrap(),
            "Ctrl+Shift+="
        );
        assert_eq!(
            normalize_main_shortcut("Ctrl+Plus").unwrap(),
            "Ctrl+Shift+="
        );
        for invalid in [
            "+",
            "++",
            "Ctrl+",
            "Ctrl+++",
            "Ctrl++A",
            "Shift+?",
            "Ctrl+Shift+Shift++",
            "`",
        ] {
            assert!(normalize_main_shortcut(invalid).is_err(), "{invalid}");
        }
    }
}
