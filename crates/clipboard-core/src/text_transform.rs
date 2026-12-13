//! 复制/粘贴前的文本转换（大小写、去空白）。core 纯函数，无平台依赖。

use heck::{ToKebabCase, ToLowerCamelCase};
use unicode_segmentation::UnicodeSegmentation;

/// 可用的文本转换。顺序即菜单展示顺序。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextTransform {
    Trim,
    RemoveLineBreaks,
    Uppercase,
    Lowercase,
    InvertCase,
    CapitalizeWords,
    CamelCase,
    Slugify,
}

impl TextTransform {
    pub fn apply(self, text: &str) -> String {
        match self {
            Self::Trim => text.trim().to_owned(),
            Self::RemoveLineBreaks => text
                .split(['\r', '\n'])
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect::<Vec<_>>()
                .join(" "),
            Self::Uppercase => text.to_uppercase(),
            Self::Lowercase => text.to_lowercase(),
            Self::InvertCase => {
                let mut output = String::with_capacity(text.len());
                for ch in text.chars() {
                    if ch.is_uppercase() {
                        output.extend(ch.to_lowercase());
                    } else {
                        output.extend(ch.to_uppercase());
                    }
                }
                output
            }
            Self::CapitalizeWords => {
                let mut output = String::with_capacity(text.len());
                for part in text.split_word_bounds() {
                    let mut chars = part.chars();
                    if let Some(first) = chars.next() {
                        output.extend(first.to_uppercase());
                        output.extend(chars.flat_map(char::to_lowercase));
                    }
                }
                output
            }
            Self::CamelCase => text.to_lower_camel_case(),
            Self::Slugify => text.to_kebab_case(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::TextTransform::*;

    #[test]
    fn transforms_cover_the_common_special_paste_cases() {
        assert_eq!(Trim.apply("  中文 x  "), "中文 x");
        assert_eq!(RemoveLineBreaks.apply("a\r\nb\n\nc"), "a b c");
        assert_eq!(Uppercase.apply("Straße"), "STRASSE");
        assert_eq!(Lowercase.apply("ABC 中文"), "abc 中文");
        assert_eq!(
            InvertCase.apply("AbC Straße Éé\r\n中文 123!"),
            "aBc sTRASSE éÉ\r\n中文 123!"
        );
    }

    #[test]
    fn capitalizing_words_preserves_layout_and_apostrophes() {
        assert_eq!(
            CapitalizeWords.apply("  hELLO,\tWoRLD!\r\nDON'T panic — élÈve 中文"),
            "  Hello,\tWorld!\r\nDon't Panic — Élève 中文"
        );
    }

    #[test]
    fn identifiers_fold_separators_and_recognize_existing_case_boundaries() {
        let text = "  HTTPServer__response-code / v2!  ";
        assert_eq!(CamelCase.apply(text), "httpServerResponseCodeV2");
        assert_eq!(Slugify.apply(text), "http-server-response-code-v2");
        assert_eq!(
            Slugify.apply("中文 标题：Hello World"),
            "中文-标题-hello-world"
        );
        assert_eq!(CamelCase.apply("helloWorld"), "helloWorld");
        assert_eq!(Slugify.apply(" --__! "), "");
    }
}
