use super::{http::DavClient, is_lan_http_url, validate_passphrase};
use crate::{credentials::Profile, http_proxy::ProxyMode};
use anyhow::{Result, ensure};
use clipboard_core::{database::SettingsRepository, webdav::SyncSelection};

#[derive(Clone, PartialEq, Eq)]
pub struct WebDavConnection {
    pub url: String,
    /// Local consent applies only to this exact URL, never to the next server.
    pub confirmed_http_url: Option<String>,
    pub username: String,
    pub password: String,
    pub remote_dir: String,
    pub proxy: ProxyMode,
    pub proxy_url: String,
}

impl Default for WebDavConnection {
    fn default() -> Self {
        Self {
            url: String::new(),
            confirmed_http_url: None,
            username: String::new(),
            password: String::new(),
            remote_dir: "/elegant-clipboard".into(),
            proxy: ProxyMode::System,
            proxy_url: String::new(),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct WebDavConfig {
    pub connection: WebDavConnection,
    pub encryption_passphrase: String,
    pub legacy_warning: bool,
    pub selection: SyncSelection,
    pub enabled: bool,
    pub auto_sync: bool,
    pub interval_secs: u64,
}

impl Default for WebDavConfig {
    fn default() -> Self {
        Self {
            connection: WebDavConnection::default(),
            encryption_passphrase: String::new(),
            legacy_warning: false,
            selection: SyncSelection::default(),
            enabled: false,
            auto_sync: false,
            interval_secs: 60,
        }
    }
}

const INTERVAL: std::ops::RangeInclusive<u64> = 30..=86_400;
const LEGACY_WARNING: &str = "webdav_legacy_warning";
const INVALID_CERTS: &str = "webdav_accept_invalid_certs";
const HTTP_CONSENT: &str = "webdav_confirmed_http_url";
pub(crate) const LAST_SYNC_KEY: &str = "webdav_last_sync_time";
pub(crate) const DEVICE_KEY: &str = "device_id";

impl WebDavConfig {
    pub(crate) fn load(repo: &SettingsRepository) -> Result<Self> {
        let get = |key| repo.get(key);
        let boolean = |key, default| -> Result<bool> {
            Ok(get(key)?
                .and_then(|value| value.parse().ok())
                .unwrap_or(default))
        };
        let number = |key, default| -> Result<u64> {
            Ok(get(key)?
                .and_then(|value| value.parse().ok())
                .unwrap_or(default))
        };
        let default = Self::default();
        let mut secrets = Profile::WebDav.load(repo)?;
        let mut connection = WebDavConnection {
            url: secrets.get("webdav_url")?,
            confirmed_http_url: None,
            username: secrets.get("webdav_username")?,
            password: secrets.get("webdav_password")?,
            remote_dir: get("webdav_remote_dir")?.unwrap_or(default.connection.remote_dir),
            proxy: ProxyMode::from_key(&get("webdav_proxy_mode")?.unwrap_or_default()),
            proxy_url: secrets.get("webdav_proxy_url")?,
        };
        let encryption_passphrase = secrets.get("webdav_encryption_passphrase")?;
        let confirmed = secrets.get(HTTP_CONSENT)?;
        // Legacy plaintext settings and downgraded clients cannot grant consent.
        if secrets.has_record()
            && !secrets.legacy()
            && confirmed == connection.url
            && is_lan_http_url(&confirmed)
        {
            connection.confirmed_http_url = Some(confirmed);
        }
        let ready = connection.validate_server().is_ok()
            && validate_passphrase(&encryption_passphrase, &connection.password).is_ok();
        let mut config = Self {
            enabled: ready
                && boolean("plugin_webdav_enabled", false)?
                && boolean("webdav_enabled", false)?,
            auto_sync: ready && boolean("webdav_auto_sync", false)?,
            encryption_passphrase,
            legacy_warning: boolean(LEGACY_WARNING, false)?,
            interval_secs: number("webdav_sync_interval", default.interval_secs)?
                .clamp(*INTERVAL.start(), *INTERVAL.end()),
            connection,
            selection: SyncSelection {
                text: boolean("webdav_sync_text", default.selection.text)?,
                images: boolean("webdav_sync_image", default.selection.images)?,
                files: boolean("webdav_sync_files", default.selection.files)?,
                settings: boolean("webdav_sync_settings", default.selection.settings)?,
                max_image_kib: number("webdav_max_image_size_kb", default.selection.max_image_kib)?,
                max_file_kib: number("webdav_max_file_size_kb", default.selection.max_file_kib)?,
            },
        };
        if secrets.legacy() || (!secrets.has_record() && has_legacy_options(repo)?) {
            // Old versions defaulted settings sync to true. Migration must
            // never implicitly opt a user into the new upload protocol.
            config.enabled = false;
            config.auto_sync = false;
            config.selection.settings = false;
            config.legacy_warning = true;
            Profile::WebDav.save(
                repo,
                &config.credentials(),
                &[
                    ("plugin_webdav_enabled", "false"),
                    ("webdav_enabled", "false"),
                    ("webdav_auto_sync", "false"),
                    ("webdav_sync_settings", "false"),
                    (LEGACY_WARNING, "true"),
                ],
                &[INVALID_CERTS],
            )?;
            repo.checkpoint()?;
        }
        Ok(config)
    }

    fn credentials(&self) -> [(&'static str, &str); 6] {
        let confirmed = self
            .connection
            .confirmed_http_url
            .as_deref()
            .filter(|url| *url == self.connection.url && is_lan_http_url(url))
            .unwrap_or_default();
        [
            ("webdav_url", &self.connection.url),
            (HTTP_CONSENT, confirmed),
            ("webdav_username", &self.connection.username),
            ("webdav_password", &self.connection.password),
            ("webdav_proxy_url", &self.connection.proxy_url),
            ("webdav_encryption_passphrase", &self.encryption_passphrase),
        ]
    }

    pub(crate) fn check_credentials(&self, repo: &SettingsRepository) -> Result<()> {
        Profile::WebDav.check(repo, &self.credentials())
    }

    pub(crate) fn clear_legacy_warning(&mut self, repo: &SettingsRepository) -> Result<()> {
        repo.set(LEGACY_WARNING, "false")?;
        self.legacy_warning = false;
        Ok(())
    }

    pub(crate) fn save(&self, repo: &SettingsRepository) -> Result<()> {
        let connection = &self.connection;
        let selection = &self.selection;
        if self.enabled || !connection.url.trim().is_empty() {
            connection.validate_server()?;
        }
        if self.enabled || !self.encryption_passphrase.is_empty() {
            validate_passphrase(&self.encryption_passphrase, &connection.password)?;
        }
        if self.enabled {
            DavClient::new(connection)?;
            ensure!(
                selection.text || selection.images || selection.files || selection.settings,
                "请至少选择一项 WebDAV 同步内容"
            );
        }
        ensure!(
            INTERVAL.contains(&self.interval_secs),
            "自动上传间隔范围为 30–86400 秒"
        );
        Profile::WebDav.save(
            repo,
            &self.credentials(),
            &[
                (
                    "plugin_webdav_enabled",
                    if self.enabled { "true" } else { "false" },
                ),
                (
                    "webdav_enabled",
                    if self.enabled { "true" } else { "false" },
                ),
                (
                    "webdav_auto_sync",
                    if self.auto_sync { "true" } else { "false" },
                ),
                ("webdav_sync_interval", &self.interval_secs.to_string()),
                ("webdav_remote_dir", &connection.remote_dir),
                ("webdav_proxy_mode", connection.proxy.key()),
                ("webdav_sync_text", &selection.text.to_string()),
                ("webdav_sync_image", &selection.images.to_string()),
                ("webdav_sync_files", &selection.files.to_string()),
                ("webdav_sync_settings", &selection.settings.to_string()),
                (
                    "webdav_max_image_size_kb",
                    &selection.max_image_kib.to_string(),
                ),
                (
                    "webdav_max_file_size_kb",
                    &selection.max_file_kib.to_string(),
                ),
            ],
            &[INVALID_CERTS],
        )
    }
}

fn has_legacy_options(repo: &SettingsRepository) -> Result<bool> {
    for key in [
        "plugin_webdav_enabled",
        "webdav_enabled",
        "webdav_auto_sync",
        "webdav_sync_interval",
        "webdav_remote_dir",
        "webdav_proxy_mode",
        "webdav_sync_text",
        "webdav_sync_image",
        "webdav_sync_files",
        "webdav_sync_settings",
        "webdav_max_image_size_kb",
        "webdav_max_file_size_kb",
        INVALID_CERTS,
        LAST_SYNC_KEY,
    ] {
        if repo.get(key)?.is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}
