//! 系统字体目录与界面、卡片、预览字体的继承关系。

use clipboard_core::preferences::FontPreference;
use gpui_kit::{Pixels, SharedString, px};
use resvg::usvg::fontdb::Database;
use std::sync::LazyLock;

#[cfg(windows)]
const DEFAULT_UI_FONT_FAMILY: &str = "Microsoft YaHei UI";
#[cfg(not(windows))]
const DEFAULT_UI_FONT_FAMILY: &str = ".SystemUIFont";

#[derive(Clone)]
pub struct ResolvedFont {
    pub family: SharedString,
    pub size: Pixels,
}

pub struct ResolvedFonts {
    pub ui: ResolvedFont,
    pub card: ResolvedFont,
    pub preview: ResolvedFont,
}

impl From<&FontPreference> for ResolvedFonts {
    fn from(preference: &FontPreference) -> Self {
        fn resolve(name: &str, size: u8, inherited: &SharedString) -> ResolvedFont {
            let family = match name.trim() {
                "" if name.is_empty() => inherited.clone(),
                "" => DEFAULT_UI_FONT_FAMILY.into(),
                name => name.into(),
            };
            ResolvedFont {
                family,
                size: px(f32::from(size)),
            }
        }

        let ui = resolve(
            &preference.ui_font,
            preference.ui_font_size,
            &DEFAULT_UI_FONT_FAMILY.into(),
        );
        let card = resolve(&preference.card_font, preference.card_font_size, &ui.family);
        let preview = resolve(
            &preference.preview_font,
            preference.preview_font_size,
            &card.family,
        );
        Self { ui, card, preview }
    }
}

pub fn system_font_families() -> &'static [SharedString] {
    static FAMILIES: LazyLock<Vec<SharedString>> = LazyLock::new(|| {
        // DirectWrite's localized display name alone loses searchable aliases like LXGW.
        let mut database = Database::new();
        database.load_system_fonts();
        let mut names: Vec<_> = database
            .faces()
            .flat_map(|face| face.families.iter().map(|(name, _)| name.as_str()))
            .filter(|name| !is_decorative_font(name))
            .collect();
        names.sort_by_cached_key(|name| name.to_ascii_lowercase());
        names.dedup_by(|left, right| left.eq_ignore_ascii_case(right));
        names
            .into_iter()
            .take(400)
            .map(SharedString::from)
            .collect()
    });
    &FAMILIES
}

fn is_decorative_font(name: &str) -> bool {
    const SKIP_PREFIXES: &[&str] = &[
        "Webdings",
        "Wingdings",
        "MT Extra",
        "Symbol",
        "Bookshelf Symbol",
        "MS Outlook",
        "High Tower Text",
        "Pristina",
        "Jokerman",
        "Vivaldi",
        "Kristen IT",
        "French Script",
        "Playbill",
        "Mistral",
        "Papyrus",
    ];
    SKIP_PREFIXES
        .iter()
        .any(|prefix| name.eq_ignore_ascii_case(prefix) || name.starts_with(prefix))
}
