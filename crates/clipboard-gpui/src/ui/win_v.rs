use super::*;
use clipboard_platform::win_v;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    setting::{SettingField, SettingItem},
    spinner::Spinner,
};

impl SettingsWindowView {
    pub(super) fn win_v_setting(&self, state: &ClipboardView, pending: bool) -> SettingItem {
        let language = self.language;
        let owner = self.owner.clone();
        let label = ("替换系统 Win+V", "Replace system Win+V");
        let checked = state.win_v_replacement;
        let restarting = state.win_v_change.is_some();
        self.setting(label, SettingField::render(move |options, _, cx| {
            let owner = owner.clone();
            h_flex().gap_2()
                .when(restarting, |row| {
                    row.child(Spinner::new().small())
                        .child(div().text_sm().text_color(cx.theme().muted_foreground)
                            .child(tr(language, "正在重启资源管理器…", "Restarting File Explorer…")))
                })
                .child(Switch::new("replace-system-win-v")
                    .with_size(options.size())
                    .accessibility_label(tr(language, label.0, label.1))
                    .checked(checked)
                    .disabled(options.is_disabled())
                    .on_change(move |enabled, window, cx| {
                        let enabled = *enabled;
                        let owner = owner.clone();
                        window.open_alert_dialog(cx, move |dialog, _, _| {
                            let owner = owner.clone();
                            dialog
                                .confirm()
                                .title(if enabled {
                                    tr(language, "替换系统 Win+V？", "Replace system Win+V?")
                                } else {
                                    tr(language, "恢复系统 Win+V？", "Restore system Win+V?")
                                })
                                .description(tr(
                                    language,
                                    "切换需重启 Windows 资源管理器。任务栏会短暂消失，打开的资源管理器窗口可能关闭。请先完成文件操作。",
                                    "Changing this restarts File Explorer. The taskbar will briefly disappear and Explorer windows may close. Finish any file operations first.",
                                ))
                                .cancel_text(tr(language, "取消", "Cancel"))
                                .ok_text(tr(language, "重启并切换", "Restart and switch"))
                                .on_ok(move |_, _, cx| {
                                    let _ = owner.update(cx, |view, cx| {
                                        view.set_win_v_replacement(enabled, cx);
                                    });
                                    true
                                })
                        });
                    }))
        }))
        .description(tr(
            language,
            "开启后使用 Win+V 唤出；关闭后恢复原来的唤出键。切换会重启 Windows 资源管理器。",
            "Use Win+V to open history. Turning this off restores the custom shortcut. Changing this restarts File Explorer.",
        ))
        .disabled(pending || self.shortcut_editing == Some(ShortcutTarget::Main))
    }
}

impl ClipboardView {
    fn set_win_v_replacement(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.shortcut_change_pending() || self.win_v_replacement == enabled {
            return;
        }
        let previous = self.win_v_replacement;
        let custom = self.hotkey_choice.clone();
        let events = self.hotkey_sender.clone();
        let hotkey = self.hotkey.take();
        self.win_v_change = Some(cx.spawn(async move |view, cx| {
            let (replaced, hotkey, result) = cx
                .background_spawn(async move {
                    win_v::set_replacement(enabled, previous, custom, events, hotkey)
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.win_v_replacement = replaced;
                view.hotkey = hotkey;
                view.win_v_change = None;
                view.is_error = result.is_err();
                view.set_feedback_message(match result {
                    Ok(()) if replaced => {
                        tr(view.language, "已替换系统 Win+V", "System Win+V replaced").into()
                    }
                    Ok(()) => tr(
                        view.language,
                        "已关闭 Win+V 替换",
                        "Win+V replacement turned off",
                    )
                    .into(),
                    Err(error) => format!("Win+V: {error:#}"),
                });
                cx.notify();
            });
        }));
        cx.notify();
    }
}
