use super::*;

impl ClipboardView {
    pub(super) fn apply_quick_paste_resolved(
        &mut self,
        request_id: u64,
        result: Result<i64, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(quick) = self.paste_state.resolve_quick(request_id) else {
            return false;
        };
        match result {
            Ok(id) if paste::is_external_target(window, quick.target) => {
                let wait = self.paste_wait_for_slot(quick.slot, quick.favorite);
                let request_id = self.paste_state.begin_copy(quick.target, wait);
                if !self.send(
                    Command::Copy {
                        id,
                        mode: self.default_paste_mode(),
                        purpose: CopyPurpose::Paste { request_id },
                    },
                    cx,
                ) {
                    self.interrupt_paste_except(None);
                }
            }
            Ok(_) => {
                self.set_feedback_message(
                    tr(
                        self.language,
                        "目标窗口已变化，快速粘贴已取消",
                        "Target window changed; quick paste was canceled",
                    )
                    .into(),
                );
                self.is_error = true;
            }
            Err(error) => {
                self.set_feedback_message(error);
                self.is_error = true;
            }
        }
        true
    }
}
