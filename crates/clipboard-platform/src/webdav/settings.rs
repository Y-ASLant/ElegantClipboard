use super::http::DavClient;
use anyhow::{Result, ensure};
use clipboard_core::{database::SettingsRepository, webdav::SyncSelection};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProxyMode {
    #[default]
    System,
    None,
    Custom,
}

impl ProxyMode {
    fn key(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::None => "none",
            Self::Custom => "custom",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct WebDavConnection {
    pub url: String,
    pub username: String,
    pub password: String,
    pub remote_dir: String,
    pub proxy: ProxyMode,
    pub proxy_url: String,
    pub accept_invalid_certs: bool,
}

impl Default for WebDavConnection {
    fn default() -> Self {
        Self {
            url: String::new(),
            username: String::new(),
            password: String::new(),
            remote_dir: "/elegant-clipboard".into(),
            proxy: ProxyMode::System,
            proxy_url: String::new(),
            accept_invalid_certs: false,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct WebDavConfig {
    pub connection: WebDavConnection,
    pub selection: SyncSelection,
    pub enabled: bool,
    pub auto_sync: bool,
    pub interval_secs: u64,
}

impl Default for WebDavConfig {
    fn default() -> Self {
        Self {
            connection: WebDavConnection::default(),
            selection: SyncSelection::default(),
            enabled: false,
            auto_sync: false,
            interval_secs: 60,
        }
    }
}

const INTERVAL: std::ops::RangeInclusive<u64> = 30..=86_400;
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
        let url = get("webdav_url")?.unwrap_or_default();
        let enabled = !url.trim().is_empty()
            && boolean("plugin_webdav_enabled", false)?
            && boolean("webdav_enabled", false)?;
        Ok(Self {
            enabled,
            auto_sync: boolean("webdav_auto_sync", false)?,
            interval_secs: number("webdav_sync_interval", default.interval_secs)?
                .clamp(*INTERVAL.start(), *INTERVAL.end()),
            connection: WebDavConnection {
                url,
                username: get("webdav_username")?.unwrap_or_default(),
                password: get("webdav_password")?.unwrap_or_default(),
                remote_dir: get("webdav_remote_dir")?.unwrap_or(default.connection.remote_dir),
                proxy: match get("webdav_proxy_mode")?.as_deref() {
                    Some("none") => ProxyMode::None,
                    Some("custom") => ProxyMode::Custom,
                    _ => ProxyMode::System,
                },
                proxy_url: get("webdav_proxy_url")?.unwrap_or_default(),
                accept_invalid_certs: boolean("webdav_accept_invalid_certs", false)?,
            },
            selection: SyncSelection {
                text: boolean("webdav_sync_text", default.selection.text)?,
                images: boolean("webdav_sync_image", default.selection.images)?,
                files: boolean("webdav_sync_files", default.selection.files)?,
                settings: boolean("webdav_sync_settings", default.selection.settings)?,
                max_image_kib: number("webdav_max_image_size_kb", default.selection.max_image_kib)?,
                max_file_kib: number("webdav_max_file_size_kb", default.selection.max_file_kib)?,
            },
        })
    }

    pub(crate) fn save(&self, repo: &SettingsRepository) -> Result<()> {
        let connection = &self.connection;
        let selection = &self.selection;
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
        repo.set_batch(&[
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
            ("webdav_url", &connection.url),
            ("webdav_username", &connection.username),
            ("webdav_password", &connection.password),
            ("webdav_remote_dir", &connection.remote_dir),
            ("webdav_proxy_mode", connection.proxy.key()),
            ("webdav_proxy_url", &connection.proxy_url),
            (
                "webdav_accept_invalid_certs",
                &connection.accept_invalid_certs.to_string(),
            ),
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
        ])?;
        Ok(())
    }
}
