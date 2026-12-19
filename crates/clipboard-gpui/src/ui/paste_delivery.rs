use super::*;

// Give synchronous and short asynchronous targets a chance to read the
// injected clipboard before the optional restore. Sequence advancement stays
// blocked during this grace period. The target protocol still has no read ack.
const RESTORE_CLIPBOARD_GRACE: Duration = Duration::from_millis(100);

enum DeliveryPoll {
    Wait,
    Stop,
    Delivered { restore: bool },
}

impl ClipboardView {
    /// 替换剪贴板前先取消旧投递及其快照，新分配的请求保留到自己的投递结束。
    pub(super) fn interrupt_paste_except(&mut self, keep_request: Option<u64>) {
        let interrupted = self.paste_state.interrupt(keep_request);
        self.apply_paste_interruption(interrupted);
    }

    pub(super) fn apply_paste_interruption(&mut self, interrupted: paste_coordinator::Interrupted) {
        self.paste_state.clear_delivery_task();
        if let Some(request_id) = interrupted.request_id {
            let _ = self.service.send(Command::CancelPaste { request_id });
        }
        if interrupted.merge {
            self.batch_pending = false;
        }
        if interrupted.sequence {
            self.reset_selection();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn return_to_paste_target(
        &mut self,
        target: (isize, u32),
        clipboard_sequence: u32,
        pasted_id: Option<i64>,
        request_id: u64,
        wait: clipboard_platform::paste_delivery::PasteWaitPolicy,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.paste_state.clear_delivery_task();
        if !paste::is_external_target(window, target) {
            self.interrupt_paste_except(None);
            self.set_feedback_message(
                tr(
                    self.language,
                    "目标窗口已变化，内容已复制，请手动粘贴",
                    "The target window changed. The content was copied; paste it manually.",
                )
                .into(),
            );
            self.is_error = true;
            return;
        }
        self.paste_state.set_handoff(true);
        #[cfg(windows)]
        if let Some(interceptor) = &self.key_interceptor {
            interceptor.expect_paste_return(target);
        }
        let pending = match paste::PendingPaste::begin(
            target,
            clipboard_sequence,
            self.paste_key.value,
            wait,
        ) {
            Ok(pending) => pending,
            Err(error) => {
                #[cfg(windows)]
                if let Some(interceptor) = &self.key_interceptor {
                    interceptor.cancel_paste_return();
                }
                self.paste_state.set_handoff(false);
                self.interrupt_paste_except(None);
                self.set_feedback_message(localize_service_message(
                    self.language,
                    error.to_string(),
                ));
                self.is_error = true;
                return;
            }
        };
        let hide_window = self.paste_close_window.value && native_window::is_window_shown(window);
        if hide_window {
            self.hide_window(window, cx);
        }
        self.paste_state.set_handoff(false);
        if sound::enabled(self.audio.value, Sound::Paste, SoundTiming::Immediate) {
            sound::play(Sound::Paste);
        }
        let main_window = window.window_handle();
        let delivery_task = cx.spawn_in(window, async move |view, cx| {
            loop {
                cx.background_executor().timer(paste::POLL_INTERVAL).await;
                let result = update_clipboard_window(&view, main_window, cx, |this, window, cx| {
                    if !this.paste_state.delivering(request_id) {
                        return DeliveryPoll::Stop;
                    }
                    match pending.try_send(
                        #[cfg(target_os = "linux")]
                        this.key_interceptor.as_ref(),
                    ) {
                        Ok(false) => DeliveryPoll::Wait,
                        Ok(true) => {
                            if sound::enabled(
                                this.audio.value,
                                Sound::Paste,
                                SoundTiming::AfterSuccess,
                            ) {
                                sound::play(Sound::Paste);
                            }
                            let restore = this.restore_clipboard.value;
                            if restore {
                                this.paste_state.begin_restore();
                            }
                            this.paste_delivered(request_id, cx);
                            if let Some(id) = pasted_id.filter(|_| this.paste_move_to_top.value) {
                                this.send(Command::BumpToTop(id), cx);
                            }
                            cx.notify();
                            DeliveryPoll::Delivered { restore }
                        }
                        Err(error) => {
                            this.interrupt_paste_except(None);
                            if hide_window {
                                this.show_window(window, cx);
                            }
                            this.set_feedback_message(localize_service_message(
                                this.language,
                                error.to_string(),
                            ));
                            this.is_error = true;
                            cx.notify();
                            DeliveryPoll::Stop
                        }
                    }
                });
                let Ok(result) = result else {
                    break;
                };
                match result {
                    DeliveryPoll::Wait => continue,
                    DeliveryPoll::Delivered { restore: true } => {
                        cx.background_executor()
                            .timer(RESTORE_CLIPBOARD_GRACE)
                            .await;
                        let _ = update_clipboard_window(&view, main_window, cx, |this, _, cx| {
                            if this.restore_clipboard.value {
                                this.send(
                                    Command::RestoreStashedClipboard {
                                        request_id,
                                        clipboard_sequence,
                                    },
                                    cx,
                                );
                            }
                            this.paste_state.finish_restore();
                            cx.notify();
                        });
                        break;
                    }
                    DeliveryPoll::Delivered { restore: false } | DeliveryPoll::Stop => break,
                }
            }
        });
        self.paste_state.set_delivery_task(delivery_task);
    }
}
