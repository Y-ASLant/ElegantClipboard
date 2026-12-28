use super::*;

impl ClipboardView {
    pub(super) fn apply_diagnostics_enabled_saved(&mut self, result: Result<bool, String>) -> bool {
        if let Ok(enabled) = result.as_ref()
            && let Some(diagnostics) = &self.diagnostics
        {
            diagnostics.set_enabled(*enabled);
        }
        SettingsController::acknowledge_save(
            self,
            result,
            |this| &mut this.diagnostics_enabled,
            ("保存日志记录设置失败", "Failed to save diagnostics setting"),
        );
        true
    }

    pub(super) fn apply_auto_check_update_saved(&mut self, result: Result<bool, String>) -> bool {
        SettingsController::acknowledge_save(
            self,
            result,
            |this| &mut this.auto_check_update,
            (
                "保存自动检查更新设置失败",
                "Failed to save update check setting",
            ),
        );
        true
    }

    pub(super) fn apply_run_as_admin_saved(&mut self, result: Result<bool, String>) -> bool {
        #[cfg(windows)]
        let task_error = result.as_ref().ok().and_then(|&enabled| {
            clipboard_platform::elevation::sync_task(&self.service.data_dir, enabled).err()
        });
        let notice = match result.as_ref() {
            Ok(true) => Some((
                "已开启管理员启动，下次启动生效",
                "Admin launch enabled; takes effect on next start",
            )),
            Ok(false) => Some((
                "已关闭管理员启动，下次启动生效",
                "Admin launch disabled; takes effect on next start",
            )),
            Err(_) => None,
        };
        SettingsController::acknowledge_save(
            self,
            result,
            |this| &mut this.run_as_admin,
            (
                "保存管理员启动设置失败",
                "Failed to save admin launch setting",
            ),
        );
        #[cfg(windows)]
        if let Some(error) = task_error {
            self.set_feedback_message(format!(
                "{}: {error}",
                tr(
                    self.language,
                    "管理员启动设置已保存，但计划任务更新失败",
                    "Admin launch setting saved, but the scheduled task could not be updated"
                )
            ));
            self.is_error = true;
            return true;
        }
        if let Some((chinese, english)) = notice {
            self.set_feedback_message(tr(self.language, chinese, english).into());
            self.is_error = false;
        }
        true
    }
}
