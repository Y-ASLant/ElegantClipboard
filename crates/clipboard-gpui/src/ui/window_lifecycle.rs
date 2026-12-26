use super::*;

pub(super) fn log_window_geometry(window: &Window, cx: &App, operation: &'static str) {
    tracing::debug!(
        operation,
        window_id = ?window.window_handle().window_id(),
        native_window = ?native_window::window_id(window),
        display_id = ?window.display(cx).map(|display| display.id()),
        bounds = ?window.bounds(),
        scale = window.scale_factor(),
        "Window lifecycle geometry"
    );
    #[cfg(windows)]
    if let Some(hwnd) = native_window::window_id(window) {
        native_window::log_native_geometry(hwnd, operation);
    }
}

// Settings also observes the view, so its implicit GPUI window association can
// point at the settings window. Flush effects even when the main window is hidden.
pub(super) fn update_clipboard_window<R>(
    view: &WeakEntity<ClipboardView>,
    handle: AnyWindowHandle,
    cx: &AsyncApp,
    update: impl FnOnce(&mut ClipboardView, &mut Window, &mut Context<ClipboardView>) -> R,
) -> anyhow::Result<R> {
    cx.update(|cx| {
        handle.update(cx, |_, window, cx| {
            view.update(cx, |view, cx| update(view, window, cx))
        })?
    })
}

/// Drop an owner-held window handle when it still points at `window_id`.
fn clear_handle_if_id<H: Copy + Into<AnyWindowHandle>>(
    slot: &mut Option<H>,
    window_id: WindowId,
) -> bool {
    slot.take_if(|handle| (*handle).into().window_id() == window_id)
        .is_some()
}

/// `remove_window` does not run `on_window_should_close`. Satellite roots call this
/// from `on_release` so owner slots cannot keep a dead handle (or a stuck editor draft).
pub(super) fn bind_satellite_release<V: 'static>(
    owner: WeakEntity<ClipboardView>,
    window: &Window,
    cx: &mut Context<V>,
) {
    let window_id = window.window_handle().window_id();
    cx.on_release(move |_, cx| {
        let _ = owner.update(cx, |owner, cx| {
            owner.release_satellite_window(window_id, cx);
        });
    })
    .detach();
}

impl ClipboardView {
    /// Clear any satellite handle still pointing at `window_id`, and drop the
    /// content-editor session when that editor window itself is gone.
    pub(super) fn release_satellite_window(&mut self, window_id: WindowId, cx: &mut Context<Self>) {
        let mut changed = clear_handle_if_id(&mut self.history_menu_window, window_id);
        changed |= clear_handle_if_id(&mut self.settings_window, window_id);
        if clear_handle_if_id(&mut self.update_controller.window, window_id) {
            changed = true;
            if let Some(trigger) = self.update_controller.return_focus.take()
                && let Some(settings) = self.settings_window
                && !self.exiting.get()
            {
                let owner = cx.weak_entity();
                cx.defer(move |cx| {
                    let Some(owner) = owner.upgrade() else { return };
                    let view = owner.read(cx);
                    if view.update_controller.opening || view.update_controller.window.is_some() {
                        return;
                    }
                    let _ = settings.update(cx, |_, window, cx| {
                        if let Some(trigger) = trigger.upgrade()
                            && !window.has_active_dialog(cx)
                            && native_window::is_window_shown(window)
                        {
                            window.focus(&trigger, cx);
                            native_window::activate_for_input(window);
                        }
                    });
                });
            }
        }
        changed |= clear_handle_if_id(&mut self.hover_popup, window_id);
        if clear_handle_if_id(&mut self.translation.window, window_id) {
            self.translation.document = None;
            changed = true;
        }
        if self
            .editor_window
            .take_if(|handle| handle.window_id() == window_id)
            .is_some()
        {
            changed = true;
            // Save in flight: keep draft/id so the command result can still finish.
            if !self.editor_pending() && !self.todo_edit_saving {
                self.release_editor_session();
            }
            self.restore_main_after_editor(cx);
        }
        if changed {
            cx.notify();
        }
    }

    pub(super) fn set_capture_paused(&mut self, paused: bool, cx: &mut Context<Self>) {
        if self.monitoring
            && !self.pause_pending
            && self.paused != paused
            && self.send(Command::Pause(paused), cx)
        {
            self.pause_pending = true;
            cx.notify();
        }
    }

    /// 托盘命令事件循环（从 view_init 拆分）。
    pub(super) fn spawn_tray_events(
        receiver: async_channel::Receiver<TrayCommand>,
        main_window: AnyWindowHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        cx.spawn_in(window, async move |view, cx| {
            while let Ok(command) = receiver.recv().await {
                if let Err(error) = update_clipboard_window(
                    &view,
                    main_window,
                    cx,
                    |this, window, cx| match command {
                        TrayCommand::Toggle => {
                            if this.window_show_task.is_some()
                                || (native_window::is_window_shown(window)
                                    && !native_window::is_window_minimized(window))
                            {
                                this.hide_visible_window(window, cx);
                            } else {
                                this.paste_state.set_target(None);
                                this.show_window(window, cx);
                                cx.notify();
                            }
                        }
                        TrayCommand::TogglePause => this.set_capture_paused(!this.paused, cx),
                        TrayCommand::ToggleShortcuts => {
                            this.set_global_shortcuts_enabled(!this.global_shortcuts.value, cx);
                        }
                        TrayCommand::Settings => {
                            this.open_settings_window(SettingsPage::General, cx)
                        }
                        TrayCommand::CheckUpdate => this.show_update_window(window, None, cx),
                        TrayCommand::Restart => this.restart_application(window, cx),
                        TrayCommand::Quit => this.request_app_exit(window, cx),
                    },
                ) {
                    tracing::warn!(%error, "Tray event window update failed");
                    break;
                }
            }
        })
    }

    /// 开机启动设置读取失败的启动提示（仅失败时产生一条）。
    pub(super) fn autostart_startup_error(
        language: LanguagePreference,
        autostart: &Result<bool, anyhow::Error>,
    ) -> Option<String> {
        autostart.as_ref().err().map(|error| {
            tracing::error!(%error, "Reading autostart settings failed");
            format!(
                "{}: {error}",
                tr(
                    language,
                    "无法读取开机启动设置",
                    "Unable to read startup settings"
                )
            )
        })
    }

    pub(super) fn refresh_tray_menu(&mut self) -> anyhow::Result<()> {
        let state = tray::MenuState {
            language: self.language,
            paused: self.paused,
            monitoring: self.monitoring,
            global_shortcuts: self.global_shortcuts.value,
        };
        if let Some(tray) = &self._tray {
            tray::update_menu(tray, state)?;
        } else {
            self._tray = Some(tray::create(self.tray_sender.clone(), state)?);
            self.tray_enabled.set(true);
        }
        Ok(())
    }
    pub(super) fn window_bounds_changed(&mut self, window: &Window, cx: &mut Context<Self>) {
        log_window_geometry(window, cx, "main_bounds_changed");
        self.close_history_menu(cx);
        self.close_hover_preview("owner_bounds_changed", cx);
        if self.suppress_window_size_persist
            || !self.persist_window_size
            || self.persist_window_size_pending
        {
            return;
        }
        let WindowBounds::Windowed(bounds) = window.window_bounds() else {
            return;
        };
        let Some(size) = WindowSizePreference::new(
            f32::from(bounds.size.width).round() as u32,
            f32::from(bounds.size.height).round() as u32,
        ) else {
            return;
        };
        if self.last_window_size == Some(size) {
            return;
        }
        self.window_size_task = Some(cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let _ = view.update(cx, |this, cx| {
                if this.persist_window_size && !this.persist_window_size_pending {
                    this.send(Command::SetWindowSize(size), cx);
                }
            });
        }));
    }
    pub(super) fn handle_outside_click(
        &mut self,
        position: (i32, i32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !native_window::is_window_shown(window)
            || self.onboarding_visible()
            || self.external_drag.is_some()
            || cx.has_active_drag()
            || self._tray.is_none()
            || self.settings_window.is_some()
            || self.settings_window_opening
            || self.paste_state.pending()
            || self.paste_state.merging()
            || self.batch_pending
            || self.confirmation.is_some()
            // Independent editor windows stay open; only in-main note dialog used to block hide.
            || self
                ._tray
                .as_ref()
                .is_some_and(|tray| tray::is_tray_click(tray, position))
        {
            return;
        }
        self.hide_window(window, cx);
    }

    pub(super) fn hide_visible_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.main_hide_blocker(cx).is_some()
            || self.paste_state.pending()
            || self.paste_state.merging()
            || self.batch_pending
            || self.group_delete_pending
        {
            return;
        }
        if let Some(kind) = self.confirmation {
            self.cancel_confirmation(kind, cx);
            window.close_dialog(cx);
        }
        self.hide_window(window, cx);
    }

    /// 窗口失去激活时：如果用户是切去**别的应用**，就把悬停预览收掉，并丢弃待粘贴目标。
    ///
    /// 关键是把两种「主窗口失活」区分开：
    /// - 用户点到别的应用 → 我们确实不再被使用，预览该消失、自动粘贴也不可能完成；
    /// - 用户点的是**我们自己的浮窗**（比如按预览里的缩放按钮）→ 前台窗口仍然属于本进程，
    ///   只是在操作预览，什么都不该关。
    ///
    /// 判据用「前台窗口属于哪个进程」，**不要**用「浮窗此刻是不是激活窗口」——
    /// 失活回调触发的那一刻浮窗往往还没被系统标记为激活，会把点浮窗误判成切走，
    /// 结果预览被一点就没（之前就是这么错的）。
    pub(super) fn handle_window_deactivated(&mut self, cx: &mut Context<Self>) {
        self.close_history_menu(cx);
        if crate::native::foreground_window_is_ours() {
            if self.settings_window.is_some() || self.settings_window_opening {
                self.close_hover_preview("settings_focused", cx);
            }
            return;
        }
        self.close_hover_preview("main_deactivated", cx);
        self.dismiss_onboarding_transients(cx);
        // 回贴会在隐藏面板前聚焦原目标；正常失活须保留等待中的投递和序列。
        let foreground = crate::native::foreground_target();
        let Some((interrupted, was_active)) = self.paste_state.deactivate(foreground) else {
            return;
        };
        let lost_paste =
            interrupted.request_id.is_some() || interrupted.sequence || interrupted.merge;
        self.apply_paste_interruption(interrupted);
        if !was_active {
            return;
        }
        // 只是点回原应用时目标失效即可，不必每次都弹通知。
        if lost_paste {
            Notice::Paste.show_desktop_notice(
                tr(
                    self.language,
                    "已离开历史窗口；如需自动粘贴，请从目标应用重新唤出",
                    "The history window lost focus. Open it again from the target app to paste automatically.",
                ),
                cx,
            );
            self.is_error = false;
        }
        cx.notify();
    }

    pub(super) fn close_history_menu(&mut self, cx: &mut App) -> bool {
        let pending = self.pending_history_menu.take().is_some();
        let Some(menu) = self.history_menu_window.take() else {
            return pending;
        };
        cx.defer(move |cx| {
            let _ = menu.update(cx, |this, window, cx| this.close(window, cx));
        });
        true
    }

    /// Only an in-panel note blocks hiding; standalone editors remain usable.
    pub(super) fn main_hide_blocker(&self, cx: &App) -> Option<&'static str> {
        if self.card_drag_active(cx) && !self.onboarding_visible() {
            Some(tr(
                self.language,
                "请先结束拖动，然后重试。",
                "Finish dragging, then try again.",
            ))
        } else if self.note_original.is_some() {
            self.editor_draft_blocker(cx)
        } else {
            None
        }
    }

    pub(super) fn hide_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.main_hide_blocker(cx).is_some()
            || (self.note_original.is_some() && !self.close_editor(window, cx))
        {
            return;
        }
        self.prepare_to_hide(window, cx);
        log_window_geometry(window, cx, "main_hide_requested");
        native_window::set_window_visible(window, false);
        log_window_geometry(window, cx, "main_hidden");
        self.schedule_image_release(cx);
        cx.notify();
    }

    pub(super) fn prepare_to_hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.history_press = None;
        #[cfg(windows)]
        if let Some(interceptor) = &self.key_interceptor {
            interceptor.end_session();
        }
        self.scroll_top_position.finish();
        self.scroll_to_top_task = None;
        self.list_smooth_scroll.reset();
        self.close_history_menu(cx);
        self.source_picker.close();
        self.window_show_task = None;
        self.suspend_onboarding(cx);
        if self.onboarding_visible() {
            self.cancel_onboarding_drag(window, cx);
            self.paste_state.set_target(None);
            return;
        }
        self.close_hover_preview("main_hiding", cx);
        self.close_memo_preview(cx);
        if let Some(interrupted) = self.paste_state.hide() {
            self.apply_paste_interruption(interrupted);
        }
        if self.paste_state.sequence_remaining().is_none() {
            self.reset_selection();
        }
        if self.auto_reset_state.value && self.paste_state.sequence_remaining().is_none() {
            self.search
                .update(cx, |input, cx| input.set_value("", window, cx));
            self.located = None;
            let reload = self.history.reset_filters();
            self.scroll_to_top();
            self.arm_history_query(reload, false, cx);
        }
    }
    /// 按 Esc 处理当前编辑器或覆盖层。
    pub(super) fn active_overlay(&self) -> Option<Overlay> {
        if self.note_original.is_some() {
            Some(Overlay::Editor)
        } else if let Some(kind) = self.confirmation {
            Some(Overlay::Confirmation(kind))
        } else if self.group_move_id.is_some() {
            Some(Overlay::GroupMove)
        } else if self.group_editor_open {
            Some(Overlay::GroupEditor)
        } else if self.batch_mode {
            Some(Overlay::BatchMode)
        } else {
            None
        }
    }

    pub(super) fn dismiss_or_hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.source_picker.close() {
            window.focus(&self.list_focus, cx);
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if self.close_history_menu(cx) {
            cx.stop_propagation();
            return;
        }
        if self.onboarding_visible() {
            self.dismiss_onboarding(window, cx);
            cx.stop_propagation();
            return;
        }
        self.close_hover_preview("dismiss", cx);
        if self.card_drag_active(cx) {
            self.cancel_card_drag(window, cx);
            return;
        }
        match self.active_overlay() {
            Some(Overlay::Editor) => {
                self.request_editor_close(true, window, cx);
            }
            Some(Overlay::Confirmation(kind)) => {
                if self.cancel_confirmation(kind, cx) {
                    window.close_dialog(cx);
                }
            }
            Some(Overlay::GroupMove) => {
                if !self.group_move_pending {
                    self.group_move_id = None;
                    cx.notify();
                }
            }
            Some(Overlay::GroupEditor) => {
                if self.cancel_group_edit(window, cx) {
                    window.close_dialog(cx);
                }
            }
            Some(Overlay::BatchMode) => {
                if !self.batch_pending {
                    self.reset_selection();
                    cx.notify();
                }
            }
            None => {
                if self.close_memo_preview(cx) {
                    window.focus(&self.list_focus, cx);
                    return;
                }
                if self.paste_state.pending() || self.paste_state.merging() {
                    return;
                }
                self.paste_state.set_target(None);
                if self._tray.is_some() {
                    self.hide_window(window, cx);
                } else {
                    self.request_app_exit(window, cx);
                }
            }
        }
    }

    /// 托盘「重启程序」：标记实例锁等待后拉起同数据目录子进程，再退出本进程。
    pub(super) fn restart_application(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.prepare_app_exit(cx) {
            return;
        }
        let data_dir = self.service.data_dir.clone();
        if let Err(error) = clipboard_platform::launch_env::mark_wait_for_instance(&data_dir) {
            self.set_feedback_message(format!(
                "{}: {error}",
                tr(self.language, "重启失败", "Failed to restart")
            ));
            self.is_error = true;
            cx.notify();
            return;
        }
        let spawn = std::env::current_exe().and_then(|executable| {
            let mut command = std::process::Command::new(executable);
            clipboard_platform::launch_env::apply(&mut command, Some(&data_dir));
            command.spawn()
        });
        match spawn {
            Ok(_child) => {
                self.close_editor(window, cx);
                self.exiting.set(true);
                cx.quit();
            }
            Err(error) => {
                let _ = clipboard_platform::launch_env::take_wait_for_instance(&data_dir);
                self.set_feedback_message(format!(
                    "{}: {error}",
                    tr(self.language, "重启失败", "Failed to restart")
                ));
                self.is_error = true;
                cx.notify();
            }
        }
    }

    pub(super) fn request_app_exit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.prepare_app_exit(cx) {
            self.close_editor(window, cx);
            self.exiting.set(true);
            cx.quit();
        }
    }

    /// 「立即以管理员重启」：同步落盘偏好后发 UAC 重启，成功即退出本进程。
    /// 设置走 worker 的异步命令在退出前可能来不及落库，因此这里直写数据库。
    #[cfg(windows)]
    pub(super) fn relaunch_as_admin(&mut self, cx: &mut Context<Self>) {
        if !self.prepare_app_exit(cx) {
            return;
        }
        let save = || -> anyhow::Result<()> {
            let db = clipboard_core::database::Database::new(
                self.service.data_dir.join("clipboard.db"),
            )?;
            clipboard_core::preferences::Preferences::new(&db).set_run_as_admin(true)
        };
        if let Err(error) = save() {
            self.set_feedback_message(format!(
                "{}: {error}",
                tr(
                    self.language,
                    "保存管理员启动设置失败",
                    "Failed to save admin launch setting"
                )
            ));
            self.is_error = true;
            cx.notify();
            return;
        }
        let _ = clipboard_platform::launch_env::mark_wait_for_instance(&self.service.data_dir);
        match clipboard_platform::elevation::relaunch_elevated() {
            Ok(()) => {
                self.run_as_admin.value = true;
                self.exiting.set(true);
                cx.quit();
            }
            Err(error) => {
                self.set_feedback_message(format!(
                    "{}: {error}",
                    tr(
                        self.language,
                        "管理员权限请求被拒绝或失败",
                        "Administrator request denied or failed"
                    )
                ));
                self.is_error = true;
                cx.notify();
            }
        }
    }
}
