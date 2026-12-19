use super::*;

/// 统一处理偏好设置的发送、在途状态和失败反馈。
pub(super) struct SettingsController;

impl SettingsController {
    pub(super) fn save_pending<T: PartialEq>(
        view: &mut ClipboardView,
        preference: impl Fn(&mut ClipboardView) -> &mut PendingPref<T>,
        valid: bool,
        value: T,
        command: impl FnOnce(T) -> Command,
        cx: &mut Context<ClipboardView>,
    ) {
        let pending = &mut preference(view);
        let idle_and_changed = !pending.pending && valid && value != pending.value;
        if idle_and_changed && view.send(command(value), cx) {
            preference(view).pending = true;
            cx.notify();
        }
    }

    pub(super) fn acknowledge_save<T>(
        view: &mut ClipboardView,
        result: Result<T, String>,
        preference: impl FnOnce(&mut ClipboardView) -> &mut PendingPref<T>,
        failure_message: (&'static str, &'static str),
    ) {
        match preference(view).acknowledge(result) {
            Ok(()) => view.is_error = false,
            Err(error) => {
                view.set_feedback_message(format!(
                    "{}: {error}",
                    tr(view.language, failure_message.0, failure_message.1)
                ));
                view.is_error = true;
            }
        }
    }
}
