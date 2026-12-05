use clipboard_core::database::{Database, SettingsRepository};

use super::*;
use crate::http_proxy::ProxyMode;

#[test]
fn automatic_direction_handles_han_mixed_kana_and_non_chinese_text() {
    use TranslationLanguage::{Auto, Chinese, English};
    for (input, expected) in [
        ("中文翻译", (Chinese, English)),
        ("𠀀𠀁", (Chinese, English)),
        ("漢字讀音かな", (Auto, Chinese)),
        ("漢字讀音ｶﾅ", (Auto, Chinese)),
        ("Hello, world!", (Auto, Chinese)),
        ("Bonjour !", (Auto, Chinese)),
        ("123 ...", (Auto, Chinese)),
    ] {
        assert_eq!(automatic_languages(input), expected, "{input}");
    }
}

#[test]
fn invalid_manual_languages_and_blank_input_fail_before_network() {
    use TranslationLanguage::{Auto, English};
    let mut config = TranslationConfig {
        automatic: false,
        source_language: English,
        target_language: Auto,
        ..TranslationConfig::default()
    };
    assert_eq!(
        config.translate(" \r\n　").err(),
        Some(TranslationError::NoText)
    );
    assert_eq!(
        config.translate("hello").err(),
        Some(TranslationError::InvalidLanguages)
    );
    config.target_language = English;
    assert_eq!(
        config.translate("hello").err(),
        Some(TranslationError::InvalidLanguages)
    );
}

#[test]
fn legacy_enable_flags_and_shortcut_are_independent() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let db = Database::new(dir.path().join("settings.db"))?;
    let repo = SettingsRepository::new(&db);
    repo.set_batch(&[
        ("translate_enabled", "true"),
        ("translate_selection_shortcut", "Ctrl+Alt+T"),
        ("translate_language_mode", "manual"),
        ("translate_source_language", "ja"),
        ("translate_target_language", "en"),
        ("translate_provider", "google_free"),
    ])?;
    let config = TranslationConfig::load(&repo)?;
    assert!(!config.enabled);
    assert!(config.selection_shortcut.is_empty());
    assert!(!config.automatic);
    assert_eq!(config.source_language, TranslationLanguage::Japanese);
    assert_eq!(config.target_language, TranslationLanguage::English);
    assert_eq!(config.provider, TranslationProvider::GoogleFree);

    repo.set_batch(&[
        ("plugin_translate_enabled", "true"),
        ("translate_selection_enabled", "true"),
    ])?;
    let config = TranslationConfig::load(&repo)?;
    assert!(config.enabled);
    assert_eq!(config.selection_shortcut, "Ctrl+Alt+T");
    repo.set("translate_enabled", "false")?;
    assert!(!TranslationConfig::load(&repo)?.enabled);
    Ok(())
}

#[test]
fn drafts_persist_but_invalid_enable_never_overwrites_saved_settings() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let db = Database::new(dir.path().join("settings.db"))?;
    let repo = SettingsRepository::new(&db);
    let mut draft = TranslationConfig {
        provider: TranslationProvider::DeepLx,
        proxy: ProxyMode::None,
        ..TranslationConfig::default()
    };
    draft.save(&repo)?;
    draft.enabled = true;
    draft.record_translation = true;
    assert_eq!(
        draft.save(&repo).unwrap_err().downcast_ref(),
        Some(&TranslationError::MissingEndpoint)
    );
    let saved = TranslationConfig::load(&repo)?;
    assert!(!saved.enabled);
    assert!(!saved.record_translation);

    draft.provider = TranslationProvider::Microsoft;
    draft.deeplx_endpoint = "not an endpoint".into();
    draft.selection_shortcut = "Ctrl+Alt+T".into();
    draft.save(&repo)?;
    let saved = TranslationConfig::load(&repo)?;
    assert!(saved == draft);
    Ok(())
}

#[test]
fn malformed_endpoint_errors_never_report_url_credentials() {
    let config = TranslationConfig {
        provider: TranslationProvider::DeepLx,
        proxy: ProxyMode::None,
        deeplx_endpoint: "https://private-user:private-password@example.com/translate".into(),
        ..TranslationConfig::default()
    };
    let error = config.translate("private-source").err().unwrap();
    assert_eq!(error, TranslationError::InvalidEndpoint);
    assert!(!format!("{error} {error:?}").contains("private-"));
}
