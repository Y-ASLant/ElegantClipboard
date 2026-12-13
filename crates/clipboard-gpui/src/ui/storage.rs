use super::*;
use directories::UserDirs;

impl ClipboardView {
    pub(super) fn refresh_data_size(&mut self, cx: &mut Context<Self>) {
        if self.data_size_pending {
            return;
        }
        if self.send(Command::QueryDataSize, cx) {
            self.data_size_pending = true;
            cx.notify();
        }
    }

    pub(super) fn refresh_daily_counts(&mut self, cx: &mut Context<Self>) {
        let start = chrono::Local::now().date_naive() - chrono::Duration::days(6);
        self.send(Command::QueryDailyCounts(start.to_string()), cx);
    }
    /// 「选路径 → 发命令」的共享骨架：文档目录优先、service.data_dir 兜底；
    /// pending 由调用方设置，命令构造和错误文案由调用方提供。
    fn pick_path_and_send(
        &mut self,
        suggested_name: &str,
        error_label: (&'static str, &'static str),
        interrupted_label: (&'static str, &'static str),
        make_command: impl FnOnce(PathBuf) -> Command + 'static,
        clear_pending: impl FnOnce(&mut Self) + 'static,
        cx: &mut Context<Self>,
    ) {
        let directory = UserDirs::new()
            .and_then(|dirs| dirs.document_dir().map(|path| path.to_path_buf()))
            .unwrap_or_else(|| self.service.data_dir.clone());
        cx.notify();
        let selection = cx.prompt_for_new_path(&directory, Some(suggested_name));
        cx.spawn(async move |view, cx| {
            let result = selection.await;
            let _ = view.update(cx, |this, cx| {
                match result {
                    Ok(Ok(Some(path))) => {
                        if !this.send(make_command(path), cx) {
                            clear_pending(this);
                        }
                    }
                    Ok(Ok(None)) => clear_pending(this),
                    Ok(Err(error)) => {
                        clear_pending(this);
                        this.set_feedback_message(format!(
                            "{}: {error}",
                            tr(this.language, error_label.0, error_label.1)
                        ));
                        this.is_error = true;
                    }
                    Err(error) => {
                        clear_pending(this);
                        this.set_feedback_message(format!(
                            "{}: {error}",
                            tr(this.language, interrupted_label.0, interrupted_label.1)
                        ));
                        this.is_error = true;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn start_export(&mut self, cx: &mut Context<Self>) {
        if self.export_pending {
            return;
        }
        if self.webdav_blocks_local_data(cx) {
            return;
        }
        self.export_pending = true;
        self.pick_path_and_send(
            "ElegantClipboard_backup.zip",
            ("无法选择备份路径", "Unable to select a backup path"),
            ("备份路径选择中断", "Backup path selection was interrupted"),
            Command::ExportBackup,
            |this| this.export_pending = false,
            cx,
        );
    }

    pub(super) fn start_save_as(
        &mut self,
        id: i64,
        suggested_name: String,
        cx: &mut Context<Self>,
    ) {
        if self.save_as_pending.is_some() {
            return;
        }
        self.save_as_pending = Some(id);
        self.pick_path_and_send(
            &suggested_name,
            ("无法选择另存为路径", "Unable to select a destination"),
            (
                "另存为路径选择中断",
                "Destination selection was interrupted",
            ),
            move |destination| Command::SaveAs { id, destination },
            |this| this.save_as_pending = None,
            cx,
        );
    }
    pub(super) fn apply_saved_as(
        &mut self,
        id: i64,
        result: Result<std::path::PathBuf, String>,
        cx: &App,
    ) -> bool {
        if self.save_as_pending != Some(id) {
            return false;
        }
        self.save_as_pending = None;
        match result {
            Ok(_) => {
                self.is_error = false;
                Notice::Export
                    .show_desktop_notice(tr(self.language, "文件已保存", "File saved"), cx);
            }
            Err(error) => {
                self.set_feedback_message(format!(
                    "{}: {error}",
                    tr(self.language, "另存为失败", "Save as failed")
                ));
                self.is_error = true;
            }
        }
        true
    }
    pub(super) fn apply_data_size(&mut self, result: Result<DataSizeInfo, String>) -> bool {
        self.data_size_pending = false;
        match result {
            Ok(size) => {
                self.data_size = Some(size);
            }
            Err(error) => {
                self.set_feedback_message(format!(
                    "{}: {error}",
                    tr(
                        self.language,
                        "统计数据占用失败",
                        "Failed to calculate storage usage"
                    )
                ));
                self.is_error = true;
            }
        }
        true
    }

    pub(super) fn apply_daily_counts(
        &mut self,
        result: Result<Vec<(String, i64)>, String>,
    ) -> bool {
        match result {
            Ok(counts) => self.daily_counts = Some(counts),
            Err(error) => {
                self.daily_counts = None;
                self.set_feedback_message(format!(
                    "{}: {error}",
                    tr(
                        self.language,
                        "统计每日历史失败",
                        "Failed to count daily history"
                    )
                ));
                self.is_error = true;
            }
        }
        true
    }

    pub(super) fn apply_backup_exported(
        &mut self,
        result: Result<BackupReport, String>,
        cx: &App,
    ) -> bool {
        self.export_pending = false;
        match result {
            Ok(report) => {
                let missing_media = report.missing_images + report.missing_icons;
                let missing_blobs = report.missing_blobs;
                self.is_error = missing_media != 0 || missing_blobs != 0;
                if self.is_error {
                    let included_media = report.included_images + report.included_icons;
                    let included_blobs = report.included_blobs;
                    self.set_feedback_message(if self.language == LanguagePreference::English {
                        format!(
                            "Incomplete backup: {} items, {included_media} image/icon attachments and {included_blobs} native-format attachments saved to {}. Missing: {missing_media} image/icon attachments and {missing_blobs} native-format attachments.",
                            report.total_items,
                            report.destination.display(),
                        )
                    } else {
                        format!(
                            "备份不完整：已将 {} 条记录、{included_media} 个图片或图标附件和 {included_blobs} 个原生格式附件保存到 {}。缺失：{missing_media} 个图片或图标附件、{missing_blobs} 个原生格式附件。",
                            report.total_items,
                            report.destination.display(),
                        )
                    });
                } else {
                    Notice::Export.show_desktop_notice(
                        tr(self.language, "备份已导出", "Backup exported"),
                        cx,
                    );
                }
            }
            Err(error) => {
                self.set_feedback_message(format!(
                    "{}: {error}",
                    tr(self.language, "导出备份失败", "Failed to export backup")
                ));
                self.is_error = true;
            }
        }
        true
    }

    pub(super) fn confirm_reset_application(
        &mut self,
        scope: ResetApplicationScope,
        cx: &mut Context<Self>,
    ) {
        if self.reset_settings_pending || self.data_import_phase.is_some() {
            return;
        }
        if !scope.any() {
            self.reset_settings_error =
                Some(tr(self.language, "请至少勾选一项", "Select at least one item").into());
            cx.notify();
            return;
        }
        self.reset_settings_error = None;
        if self.send(Command::ResetApplication(scope), cx) {
            self.reset_settings_pending = true;
        } else {
            self.reset_settings_error = Some(self.message.clone());
        }
        cx.notify();
    }
}
