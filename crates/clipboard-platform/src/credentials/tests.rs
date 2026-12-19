use super::*;
use crate::{
    http_proxy::ProxyMode,
    translation::{LlmConfig, TranslationConfig},
    webdav::{WebDavConfig, WebDavConnection},
};
use clipboard_core::database::Database;

fn store_id(repo: &SettingsRepository) -> Result<Option<Uuid>> {
    Store::read(repo)?.map(|store| store.id()).transpose()
}

fn webdav() -> WebDavConfig {
    WebDavConfig {
        connection: WebDavConnection {
            url: "https://dav.example.org/private-path/".into(),
            username: "alice".into(),
            password: "dav-private-password".into(),
            proxy: ProxyMode::None,
            proxy_url: "http://alice:proxy-secret@localhost:1080".into(),
            ..WebDavConnection::default()
        },
        encryption_passphrase: " independent passphrase ".into(),
        enabled: true,
        auto_sync: true,
        ..WebDavConfig::default()
    }
}

#[test]
fn legacy_config_is_sealed_and_stays_disabled_until_explicit_opt_in() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = Database::new(dir.path().join("settings.db"))?;
    let repo = SettingsRepository::new(&db);
    let legacy = [
        ("webdav_url", "http://dav.example.org/old-server"),
        ("webdav_password", "legacy-password-fingerprint"),
        ("webdav_username", "legacy-account"),
        (
            "webdav_proxy_url",
            "http://alice:secret-proxy@proxy.example.org/",
        ),
    ];
    repo.set_batch(&legacy)?;
    repo.set_batch(&[
        ("plugin_webdav_enabled", "true"),
        ("webdav_enabled", "true"),
        ("webdav_auto_sync", "true"),
        ("webdav_sync_settings", "true"),
        ("webdav_sync_image", "false"),
        ("webdav_accept_invalid_certs", "true"),
        ("gpui_theme_mode", "dark"),
    ])?;
    repo.checkpoint()?;
    let old = WebDavConfig::load(&repo)?;
    assert!(old.legacy_warning);
    assert!(!old.enabled && !old.auto_sync && !old.selection.settings && !old.selection.images);
    assert_eq!(old.connection.url, legacy[0].1);
    assert_eq!(old.connection.password, legacy[1].1);
    assert_eq!(old.connection.username, legacy[2].1);
    assert_eq!(old.connection.proxy_url, legacy[3].1);
    let bytes = std::fs::read(db.path())?;
    for (name, secret) in legacy {
        assert!(repo.get(name)?.is_none());
        assert!(!bytes.windows(secret.len()).any(|w| w == secret.as_bytes()));
    }
    assert!(repo.get("webdav_accept_invalid_certs")?.is_none());
    assert_eq!(repo.get("gpui_theme_mode")?.as_deref(), Some("dark"));
    assert!(old.save(&repo).is_err());
    assert!(WebDavConfig::load(&repo)? == old);

    let mut next = webdav();
    next.selection.settings = true;
    next.save(&repo)?;
    let mut loaded = WebDavConfig::load(&repo)?;
    assert!(loaded.legacy_warning && loaded.selection.settings);
    assert_eq!(loaded.encryption_passphrase, next.encryption_passphrase);
    assert!(repo.get("webdav_encryption_passphrase")?.is_none());
    loaded.clear_legacy_warning(&repo)?;
    assert!(WebDavConfig::load(&repo)? == next);
    Ok(())
}

#[test]
fn downgrade_saves_cannot_reactivate_sealed_accounts_or_leave_plaintext() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = Database::new(dir.path().join("settings.db"))?;
    let repo = SettingsRepository::new(&db);
    let mut dav = webdav();
    dav.enabled = false;
    dav.auto_sync = false;
    dav.save(&repo)?;
    let translation = TranslationConfig {
        openai: LlmConfig {
            api_key: "sealed-key".into(),
            ..LlmConfig::default()
        },
        ..TranslationConfig::default()
    };
    translation.save(&repo)?;
    repo.set_batch(&[
        ("plugin_webdav_enabled", "true"),
        ("webdav_enabled", "true"),
        ("webdav_auto_sync", "true"),
        ("webdav_sync_settings", "true"),
        ("webdav_url", "https://other.example.org/"),
        ("webdav_password", "other-password"),
        ("plugin_translate_enabled", "true"),
        ("translate_enabled", "true"),
        ("translate_openai_api_key", "other-key"),
    ])?;

    dav.legacy_warning = true;
    for _ in 0..2 {
        assert!(WebDavConfig::load(&repo)? == dav);
        assert!(TranslationConfig::load(&repo)? == translation);
    }
    for key in ["webdav_url", "webdav_password", "translate_openai_api_key"] {
        assert!(repo.get(key)?.is_none());
    }
    Ok(())
}

#[test]
fn lan_http_consent_is_sealed_bound_to_one_url_and_revoked_on_switch() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let database = Database::new(dir.path().join("settings.db"))?;
    let repo = SettingsRepository::new(&database);
    let url = "http://192.168.10.2:8080/private-dav/";
    let mut dav = webdav();
    dav.connection.url = url.into();
    assert!(dav.save(&repo).is_err());
    dav.connection.confirmed_http_url = Some(url.into());
    dav.save(&repo)?;
    let mut loaded = WebDavConfig::load(&repo)?;
    assert!(loaded == dav);
    loaded.check_credentials(&repo)?;
    assert!(repo.get("webdav_confirmed_http_url")?.is_none());
    loaded.connection.url = "http://192.168.10.3:8080/private-dav/".into();
    assert!(loaded.save(&repo).is_err());
    assert!(loaded.check_credentials(&repo).is_err());
    assert!(WebDavConfig::load(&repo)? == dav);

    loaded.connection.url = "https://dav.example.org/".into();
    loaded.save(&repo)?;
    let secure = WebDavConfig::load(&repo)?;
    assert!(secure.enabled && secure.auto_sync);
    assert!(secure.connection.confirmed_http_url.is_none());
    assert!(dav.check_credentials(&repo).is_err());
    Ok(())
}

#[test]
fn plaintext_or_legacy_flags_cannot_authorize_http_even_for_manual_tests() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let database = Database::new(dir.path().join("settings.db"))?;
    let repo = SettingsRepository::new(&database);
    let url = "http://localhost:8080/dav/";
    repo.set_batch(&[
        ("webdav_url", url),
        ("webdav_confirmed_http_url", url),
        ("webdav_accept_invalid_certs", "true"),
        ("webdav_enabled", "true"),
        ("plugin_webdav_enabled", "true"),
        ("webdav_auto_sync", "true"),
        ("webdav_encryption_passphrase", "separate sync passphrase"),
    ])?;
    for _ in 0..2 {
        let config = WebDavConfig::load(&repo)?;
        assert_eq!(config.connection.url, url);
        assert!(!config.enabled && !config.auto_sync);
        assert!(config.connection.validate_server().is_err());
        assert!(config.save(&repo).is_err());
    }
    assert!(repo.get("webdav_confirmed_http_url")?.is_none());
    Ok(())
}

#[test]
fn locked_vault_preserves_migration_input_and_blocks_cached_credentials() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = Database::new(dir.path().join("settings.db"))?;
    let repo = SettingsRepository::new(&db);
    vault::LOCKED.set(true);
    repo.set("gpui_theme_mode", "dark")?;
    assert!(WebDavConfig::load(&repo)? == WebDavConfig::default());
    TranslationConfig::default().save(&repo)?;
    assert!(store_id(&repo)?.is_none());
    repo.set_batch(&[
        ("webdav_url", "https://dav.example.org/"),
        ("webdav_password", "never-print-this"),
        ("webdav_enabled", "true"),
        ("plugin_webdav_enabled", "true"),
    ])?;
    let mut warning = Some("another issue".to_owned());
    let (config, available) = startup("WebDAV", WebDavConfig::load(&repo), &mut warning);
    assert!(!available && !config.enabled && !config.auto_sync);
    let warning = warning.unwrap();
    assert!(warning.contains("another issue") && !warning.contains("never-print-this"));
    assert_eq!(
        repo.get("webdav_password")?.as_deref(),
        Some("never-print-this")
    );
    assert_eq!(repo.get("webdav_enabled")?.as_deref(), Some("true"));
    assert!(store_id(&repo)?.is_none());

    vault::LOCKED.set(false);
    let migrated = WebDavConfig::load(&repo)?;
    assert_eq!(migrated.connection.password, "never-print-this");
    let enabled = webdav();
    enabled.save(&repo)?;
    vault::LOCKED.set(true);
    assert!(enabled.check_credentials(&repo).is_err());
    assert!(WebDavConfig::default().save(&repo).is_err());
    assert!(WebDavConfig::load(&repo).is_err());
    vault::LOCKED.set(false);
    enabled.check_credentials(&repo)?;
    assert!(WebDavConfig::load(&repo)?.enabled);
    Ok(())
}

#[test]
fn atomic_rollback_preserves_old_fields_on_migration_and_rotation_failure() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = Database::new(dir.path().join("settings.db"))?;
    let repo = SettingsRepository::new(&db);
    let reject = "CREATE TEMP TRIGGER reject_secret BEFORE INSERT ON settings
        WHEN NEW.key = '_credential_webdav_v1' BEGIN SELECT RAISE(ABORT, 'not-for-logs'); END;";
    repo.set("webdav_password", "retryable-password")?;
    db.write_connection().lock().execute_batch(reject)?;
    let failure = WebDavConfig::load(&repo).err().unwrap();
    assert!(!format!("{failure:#}").contains("not-for-logs"));
    assert!(store_id(&repo)?.is_none());
    assert_eq!(
        repo.get("webdav_password")?.as_deref(),
        Some("retryable-password")
    );
    db.write_connection()
        .lock()
        .execute_batch("DROP TRIGGER reject_secret")?;
    let mut old = WebDavConfig::load(&repo)?;
    old.clear_legacy_warning(&repo)?;
    let original = webdav();
    original.save(&repo)?;
    db.write_connection().lock().execute_batch(reject)?;
    let mut changed = original.clone();
    changed.connection.password = "replacement-password".into();
    changed.interval_secs = 180;
    changed.encryption_passphrase = "replacement passphrase".into();
    assert!(changed.save(&repo).is_err());
    assert!(WebDavConfig::load(&repo)? == original);
    original.check_credentials(&repo)?;
    assert!(changed.check_credentials(&repo).is_err());
    Ok(())
}

#[test]
fn tampered_substituted_or_missing_keys_never_revert_to_plaintext() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let a = Database::new(dir.path().join("a.db"))?;
    let b = Database::new(dir.path().join("b.db"))?;
    let a = SettingsRepository::new(&a);
    let b = SettingsRepository::new(&b);
    let config = webdav();
    config.save(&a)?;
    config.save(&b)?;
    let id = store_id(&a)?.unwrap();
    assert_ne!(store_id(&b)?, Some(id));
    let slot = Profile::WebDav.slot();
    let record = a.get(slot)?.unwrap();
    config.save(&a)?;
    assert_ne!(a.get(slot)?.unwrap(), record);
    let translation = TranslationConfig {
        openai: LlmConfig {
            api_key: "private-openai".into(),
            ..LlmConfig::default()
        },
        ..TranslationConfig::default()
    };
    translation.save(&a)?;
    a.set(Profile::Translation.slot(), &record)?;
    assert!(TranslationConfig::load(&a).is_err());
    a.set(slot, "")?;
    assert!(WebDavConfig::load(&a).is_err());
    a.set(slot, &b.get(slot)?.unwrap())?;
    assert!(WebDavConfig::load(&a).is_err());
    let mut modified = STANDARD.decode(&record)?;
    modified[0] ^= 1;
    a.set(slot, &STANDARD.encode(modified))?;
    assert!(config.check_credentials(&a).is_err());
    assert!(config.save(&a).is_err());
    a.set(slot, &record)?;
    vault::delete(id)?;
    a.set("webdav_password", "injected-plaintext")?;
    assert!(WebDavConfig::load(&a).is_err());
    assert!(config.save(&a).is_err());
    config.check_credentials(&b)?;
    Ok(())
}

#[test]
fn disabled_draft_and_reset_do_not_reuse_credentials() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = Database::new(dir.path().join("settings.db"))?;
    let repo = SettingsRepository::new(&db);
    let mut config = webdav();
    config.encryption_passphrase.clear();
    assert!(config.save(&repo).is_err());
    config.enabled = false;
    config.auto_sync = false;
    config.save(&repo)?;
    let id = store_id(&repo)?.unwrap();
    assert!(WebDavConfig::load(&repo)? == config);
    config
        .encryption_passphrase
        .clone_from(&config.connection.password);
    assert!(config.save(&repo).is_err());
    config.connection.url = "http://localhost/".into();
    config.encryption_passphrase.clear();
    assert!(config.save(&repo).is_err());
    let translated = TranslationConfig {
        openai: LlmConfig {
            api_key: "translation-only".into(),
            ..LlmConfig::default()
        },
        ..TranslationConfig::default()
    };
    translated.save(&repo)?;
    WebDavConfig::default().save(&repo)?;
    assert!(WebDavConfig::load(&repo)? == WebDavConfig::default());
    assert!(TranslationConfig::load(&repo)? == translated);
    TranslationConfig::default().save(&repo)?;
    assert!(store_id(&repo)?.is_none() && vault::get(id).is_err());
    translated.save(&repo)?;
    let next_id = store_id(&repo)?.unwrap();
    assert_ne!(id, next_id);
    repo.set("_migration_preserved", "done")?;
    assert!(reset(&repo)?.is_none());
    assert!(store_id(&repo)?.is_none() && vault::get(next_id).is_err());
    assert!(translated.check_credentials(&repo).is_err());
    assert_eq!(repo.get("_migration_preserved")?.as_deref(), Some("done"));
    assert!(TranslationConfig::load(&repo)? == TranslationConfig::default());
    Ok(())
}
