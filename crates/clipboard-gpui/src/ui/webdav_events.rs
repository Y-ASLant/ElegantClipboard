use super::*;
use clipboard_platform::webdav::{WebDavAction, WebDavConfig, WebDavReport, validate_server_url};

pub(super) struct WebDavState {
    pub config: WebDavConfig,
    pub revision: u64,
    pub last_sync: Option<String>,
    pub saving: bool,
    pub save_error: Option<String>,
    pub manual_error: Option<(WebDavAction, String)>,
    pub automatic_error: Option<String>,
    pub restart_needed: bool,
    valid_server: bool,
    manual: Option<WebDavAction>,
    active: Option<(WebDavAction, bool)>,
}

impl WebDavState {
    pub(super) fn new(config: WebDavConfig, last_sync: Option<String>) -> Self {
        Self {
            valid_server: validate_server_url(&config.connection.url).is_ok(),
            config,
            last_sync,
            revision: 0,
            saving: false,
            save_error: None,
            manual_error: None,
            automatic_error: None,
            restart_needed: false,
            manual: None,
            active: None,
        }
    }

    pub(super) fn operation(&self) -> Option<WebDavAction> {
        self.active.map(|(action, _)| action).or(self.manual)
    }

    pub(super) fn busy(&self) -> bool {
        self.saving || self.operation().is_some()
    }

    pub(super) fn can_run(&self, action: WebDavAction) -> bool {
        self.valid_server
            && !self.busy()
            && match action {
                WebDavAction::Upload | WebDavAction::Download => self.config.enabled,
                WebDavAction::Test | WebDavAction::ImportLegacy | WebDavAction::CleanLegacy => true,
            }
    }
}

impl ClipboardView {
    /// WebDAV 正在保存或传输时，移动、清空或收紧本地历史会和快照互相覆盖。
    pub(super) fn webdav_blocks_local_data(&self, cx: &App) -> bool {
        if !self.webdav.busy() {
            return false;
        }
        Self::notify_webdav_data_lock(self.language, cx);
        true
    }

    pub(super) fn notify_webdav_data_lock(language: LanguagePreference, cx: &App) {
        Self::show_desktop_notice(
            tr(
                language,
                "WebDAV 同步进行中，请稍后再更改本地数据。",
                "WebDAV sync is running. Change local data after it finishes.",
            ),
            cx,
        );
    }

    pub(super) fn configure_webdav(&mut self, config: WebDavConfig, cx: &mut Context<Self>) {
        if self.webdav.busy() || self.webdav.config == config {
            return;
        }
        self.webdav.save_error = None;
        match self
            .service
            .send(Command::ConfigureWebDav(Box::new(config)))
        {
            Ok(()) => self.webdav.saving = true,
            Err(error) => self.webdav.save_error = Some(error.to_string()),
        }
        cx.notify();
    }

    pub(super) fn run_webdav(&mut self, action: WebDavAction, cx: &mut Context<Self>) {
        if !self.webdav.can_run(action) {
            return;
        }
        match self.service.send(Command::RunWebDav(action)) {
            Ok(()) => self.webdav.manual = Some(action),
            Err(error) => self.webdav.manual_error = Some((action, error.to_string())),
        }
        cx.notify();
    }

    pub(super) fn apply_webdav_configured(
        &mut self,
        result: Result<Box<WebDavConfig>, String>,
        _cx: &App,
    ) -> bool {
        self.webdav.saving = false;
        match result {
            Ok(config) => {
                self.webdav.valid_server = validate_server_url(&config.connection.url).is_ok();
                self.webdav.config = *config;
                self.webdav.revision += 1;
                self.webdav.save_error = None;
                self.webdav.manual_error = None;
                self.webdav.automatic_error = None;
            }
            Err(error) => self.webdav.save_error = Some(error),
        }
        true
    }

    pub(super) fn apply_webdav_started(&mut self, action: WebDavAction, automatic: bool) -> bool {
        self.webdav.active = Some((action, automatic));
        true
    }

    pub(super) fn apply_webdav_finished(
        &mut self,
        action: WebDavAction,
        automatic: bool,
        last_sync: Option<String>,
        result: Result<WebDavReport, String>,
        cx: &App,
    ) -> bool {
        // A rejected manual request can finish while an automatic upload is still running.
        if self.webdav.active == Some((action, automatic)) {
            self.webdav.active = None;
        }
        if !automatic {
            self.webdav.manual = None;
        }
        if matches!(action, WebDavAction::Upload | WebDavAction::Download) && last_sync.is_some() {
            self.webdav.last_sync = last_sync;
        }
        let report = match result {
            Ok(report) => report,
            Err(error) => {
                if automatic {
                    self.webdav.automatic_error = Some(error);
                } else {
                    self.webdav.manual_error = Some((action, error));
                }
                return true;
            }
        };
        if automatic {
            self.webdav.automatic_error = None;
            return true;
        }
        if self
            .webdav
            .manual_error
            .as_ref()
            .is_some_and(|(failed, _)| *failed == action)
        {
            self.webdav.manual_error = None;
        }
        if action == WebDavAction::Upload {
            self.webdav.automatic_error = None;
        }
        let language = self.language;
        let message = match report {
            WebDavReport::Connected => {
                tr(language, "WebDAV 连接成功", "WebDAV connection succeeded").to_owned()
            }
            WebDavReport::Uploaded { items } => format!(
                "{}: {items}",
                tr(language, "WebDAV 已上传条目", "Items uploaded to WebDAV")
            ),
            WebDavReport::Downloaded {
                report: Some(report),
            } => {
                self.webdav.restart_needed |= report.settings_changed;
                let merged = format!(
                    "{}: {}",
                    tr(language, "WebDAV 已合并条目", "Items merged from WebDAV"),
                    report.items
                );
                if report.settings_changed {
                    format!(
                        "{merged} {}",
                        tr(
                            language,
                            "其中的设置需要重启后生效。",
                            "Settings in it apply after a restart.",
                        )
                    )
                } else {
                    merged
                }
            }
            WebDavReport::LegacyCleaned { removed } => {
                // Only a settings save bumps revision: a cleanup may finish during editing.
                self.webdav.config.legacy_warning = false;
                format!(
                    "{}: {removed}. {}",
                    tr(language, "已删除旧版文件", "Legacy files deleted"),
                    tr(
                        language,
                        "请手动清空服务器版本历史和回收站。",
                        "Clear server version history and trash manually.",
                    )
                )
            }
            WebDavReport::Downloaded { report: None } if action == WebDavAction::ImportLegacy => {
                tr(
                    language,
                    "服务器上没有旧版 WebDAV 快照",
                    "No legacy WebDAV snapshot on the server",
                )
                .to_owned()
            }
            WebDavReport::Downloaded { report: None } => tr(
                language,
                "WebDAV 服务器上还没有快照",
                "No WebDAV snapshot on the server yet",
            )
            .to_owned(),
        };
        Self::show_desktop_notice(message, cx);
        true
    }
}
