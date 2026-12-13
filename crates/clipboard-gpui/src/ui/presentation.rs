use super::*;

pub(super) fn app_icon(path: Option<&str>, size: Rems) -> AnyElement {
    let fallback = move || {
        Icon::new(gpui_kit::assets::IconName::AppWindow)
            .size(size)
            .flex_none()
            .into_any_element()
    };
    match path {
        Some(path) => img(PathBuf::from(path))
            .size(size)
            .flex_none()
            .object_fit(ObjectFit::Contain)
            .with_fallback(fallback)
            .into_any_element(),
        None => fallback(),
    }
}

pub(super) fn format_bytes(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = KIB * 1024;
    const GIB: u64 = MIB * 1024;
    let (unit_bytes, unit) = if bytes >= GIB {
        (GIB, "GiB")
    } else if bytes >= MIB {
        (MIB, "MiB")
    } else if bytes >= KIB {
        (KIB, "KiB")
    } else {
        return format!("{bytes} B");
    };
    format!("{:.1} {unit}", bytes as f64 / unit_bytes as f64)
}

pub(super) fn apply_theme(preference: ThemePreference, window: &mut Window, cx: &mut App) {
    match preference {
        ThemePreference::System => Theme::sync_system_appearance(Some(window), cx),
        ThemePreference::Light => Theme::change(ThemeMode::Light, Some(window), cx),
        ThemePreference::Dark => Theme::change(ThemeMode::Dark, Some(window), cx),
    }
    crate::design_system::apply(cx);
    #[cfg(windows)]
    acrylic::sync_theme(window, cx);
}

/// 所有窗口共用材质画布；内部表面由主题角色统一投影，浮层保持清晰。
pub(super) fn window_shell(cx: &App) -> Div {
    let background = crate::design_system::canvas_background(cx);
    div()
        .size_full()
        .flex()
        .flex_col()
        .bg(background)
        .text_color(cx.theme().foreground)
        .font_family(cx.theme().font_family.clone())
        .text_size(cx.theme().font_size)
        .line_height(relative(1.5))
}

pub(super) fn dialog_shell(
    dialog: gpui_kit::component::dialog::Dialog,
    cx: &App,
) -> gpui_kit::component::dialog::Dialog {
    dialog
        .w(px(visual::DIALOG_WIDTH))
        .p(px(visual::SPACE_4))
        .rounded(cx.theme().radius_lg)
        .bg(cx.theme().popover)
        .border_color(cx.theme().border)
        .close_button(false)
        .overlay_closable(false)
}

pub(super) fn dialog_title(title: impl IntoElement, cx: &App) -> Div {
    div()
        .pb_3()
        .border_b_1()
        .border_color(cx.theme().border)
        .text_size(px(visual::TEXT_DIALOG))
        .font_semibold()
        .child(title)
}

pub(super) fn dialog_footer(cx: &App) -> DialogFooter {
    DialogFooter::new()
        .pt_3()
        .gap(px(visual::SPACE_2))
        .border_t_1()
        .border_color(cx.theme().border)
}

pub(super) fn dialog_copy() -> Div {
    div()
        .text_size(px(visual::TEXT_BODY))
        .line_height(relative(visual::COPY_LINE_HEIGHT))
}

/// Static labels for a settings danger confirm (clear data / reset prefs).
#[derive(Clone, Copy)]
pub(super) struct SettingsDangerDialog {
    pub title: &'static str,
    pub body: &'static str,
    pub detail: &'static str,
    pub cancel_id: &'static str,
    pub confirm_id: &'static str,
    pub error_id: &'static str,
    pub cancel_label: &'static str,
    pub confirm_label: &'static str,
    pub pending_label: &'static str,
}

/// Open a danger confirm bound to `ClipboardView` pending/error fields.
/// Callers supply clear/read/confirm so each action keeps its own state without a second dialog type.
pub(super) fn open_settings_danger_dialog(
    window: &mut Window,
    cx: &mut App,
    owner: WeakEntity<ClipboardView>,
    dialog: SettingsDangerDialog,
    mut clear_error: impl FnMut(&mut ClipboardView),
    read_state: impl Fn(&ClipboardView) -> (bool, Option<String>) + Clone + 'static,
    on_confirm: impl Fn(&mut ClipboardView, &mut Context<ClipboardView>) + Clone + 'static,
) {
    let _ = owner.update(cx, |view, cx| {
        clear_error(view);
        cx.notify();
    });
    let SettingsDangerDialog {
        title,
        body,
        detail,
        cancel_id,
        confirm_id,
        error_id,
        cancel_label,
        confirm_label,
        pending_label,
    } = dialog;
    window.open_dialog(cx, move |shell, _, cx| {
        let (pending, error) = owner
            .upgrade()
            .map(|entity| read_state(entity.read(cx)))
            .unwrap_or((false, None));

        // 一次工厂：pending 时不重复提交；loading 保持红底白字（不用 disabled 淡化）。
        let confirm = {
            let owner = owner.clone();
            let read_state = read_state.clone();
            let on_confirm = on_confirm.clone();
            move |window: &mut Window, cx: &mut App| {
                if owner
                    .upgrade()
                    .is_some_and(|entity| read_state(entity.read(cx)).0)
                {
                    return;
                }
                let _ = owner.update(cx, |view, cx| on_confirm(view, cx));
                window.refresh();
            }
        };
        let confirm_ok = confirm.clone();
        let cancel_owner = owner.clone();
        let read_cancel = read_state.clone();

        dialog_shell(shell, cx)
            .title(dialog_title(title, cx))
            .on_ok(move |_, window, cx| {
                confirm_ok(window, cx);
                false
            })
            .on_cancel(move |_, _, cx| {
                cancel_owner
                    .upgrade()
                    .is_none_or(|entity| !read_cancel(entity.read(cx)).0)
            })
            .child(
                dialog_copy()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(body)
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(detail),
                    )
                    .when_some(error, |content, error| {
                        content.child(Alert::error(error_id, error).small())
                    }),
            )
            .footer(
                dialog_footer(cx)
                    .child(
                        Button::new(cancel_id)
                            .outline()
                            .label(cancel_label)
                            .disabled(pending)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new(confirm_id)
                            .danger()
                            .loading(pending)
                            .label(if pending {
                                pending_label
                            } else {
                                confirm_label
                            })
                            .on_click(move |_, window, cx| confirm(window, cx)),
                    ),
            )
    });
}

fn reset_scope_checkbox(
    id: &'static str,
    label: &'static str,
    checked: bool,
    pending: bool,
    scope: Rc<std::cell::Cell<ResetApplicationScope>>,
    set: impl Fn(&mut ResetApplicationScope, bool) + 'static,
) -> gpui_kit::component::checkbox::Checkbox {
    super::settings_kit::settings_checkbox(id, label)
        .checked(checked)
        .disabled(pending)
        .on_change(move |checked, window, _cx| {
            let mut next = scope.get();
            set(&mut next, *checked);
            scope.set(next);
            window.refresh();
        })
}

/// 重置应用：勾选范围。默认勾选设置+保存位置；历史默认不勾。
pub(super) fn open_reset_application_dialog(
    window: &mut Window,
    cx: &mut App,
    owner: WeakEntity<ClipboardView>,
    language: LanguagePreference,
) {
    use std::cell::Cell;
    use std::rc::Rc;

    let _ = owner.update(cx, |view, cx| {
        view.reset_settings_error = None;
        cx.notify();
    });
    let scope = Rc::new(Cell::new(ResetApplicationScope::recommended()));
    window.open_dialog(cx, move |shell, _, cx| {
        let (pending, error) = owner
            .upgrade()
            .map(|entity| {
                let view = entity.read(cx);
                (view.reset_settings_pending, view.reset_settings_error.clone())
            })
            .unwrap_or((false, None));
        let current = scope.get();
        let confirm = {
            let owner = owner.clone();
            let scope = scope.clone();
            move |window: &mut Window, cx: &mut App| {
                if owner
                    .upgrade()
                    .is_some_and(|entity| entity.read(cx).reset_settings_pending)
                {
                    return;
                }
                let chosen = scope.get();
                if !chosen.any() {
                    let _ = owner.update(cx, |view, cx| {
                        view.reset_settings_error = Some(
                            tr(view.language, "请至少勾选一项", "Select at least one item").into(),
                        );
                        cx.notify();
                    });
                    window.refresh();
                    return;
                }
                let _ = owner.update(cx, |view, cx| view.confirm_reset_application(chosen, cx));
                window.refresh();
            }
        };
        let confirm_ok = confirm.clone();
        let cancel_owner = owner.clone();

        let confirm_label = if pending {
            tr(language, "正在重置", "Resetting")
        } else if current.needs_restart() {
            tr(language, "重置并重启", "Reset and restart")
        } else {
            tr(language, "重置", "Reset")
        };
        dialog_shell(shell, cx)
            .title(dialog_title(
                tr(language, "重置应用？", "Reset the app?"),
                cx,
            ))
            .on_ok(move |_, window, cx| {
                confirm_ok(window, cx);
                false
            })
            .on_cancel(move |_, _, cx| {
                cancel_owner
                    .upgrade()
                    .is_none_or(|entity| !entity.read(cx).reset_settings_pending)
            })
            .child(
                dialog_copy()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(tr(
                        language,
                        "勾选要恢复的范围。历史默认不勾，勾选后不可恢复。",
                        "Choose what to restore. History is off by default and cannot be undone once selected.",
                    ))
                    .child(reset_scope_checkbox(
                        "reset-scope-settings",
                        tr(
                            language,
                            "应用设置（主题、热键、粘贴、采集等）",
                            "App settings (theme, hotkeys, paste, capture, …)",
                        ),
                        current.settings,
                        pending,
                        scope.clone(),
                        |scope, checked| scope.settings = checked,
                    ))
                    .child(reset_scope_checkbox(
                        "reset-scope-location",
                        tr(
                            language,
                            "保存位置（迁回默认数据目录）",
                            "Save location (move back to the default data folder)",
                        ),
                        current.data_location,
                        pending,
                        scope.clone(),
                        |scope, checked| scope.data_location = checked,
                    ))
                    .child(reset_scope_checkbox(
                        "reset-scope-history",
                        tr(
                            language,
                            "剪贴板历史与媒体（不可恢复）",
                            "Clipboard history and media (cannot be undone)",
                        ),
                        current.history,
                        pending,
                        scope.clone(),
                        |scope, checked| scope.history = checked,
                    ))
                    .when_some(error, |content, error| {
                        content.child(Alert::error("reset-settings-error", error).small())
                    }),
            )
            .footer(
                dialog_footer(cx)
                    .child(
                        Button::new("reset-settings-cancel")
                            .outline()
                            .label(tr(language, "取消", "Cancel"))
                            .disabled(pending)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("reset-settings-confirm")
                            .danger()
                            .loading(pending)
                            .label(confirm_label)
                            .on_click(move |_, window, cx| confirm(window, cx)),
                    ),
            )
    });
}

pub(super) fn tr(
    language: LanguagePreference,
    chinese: &'static str,
    english: &'static str,
) -> &'static str {
    match language {
        LanguagePreference::Chinese => chinese,
        LanguagePreference::English => english,
    }
}

/// 内容类型的本地化标签；历史卡片与悬停信息共用，避免译名分叉。
pub(super) fn content_type_label(language: LanguagePreference, content_type: &str) -> &'static str {
    match content_type {
        "image" => tr(language, "图片", "Image"),
        "files" => tr(language, "文件", "Files"),
        "html" => "HTML",
        "rtf" => tr(language, "富文本", "Rich text"),
        "url" => tr(language, "链接", "Link"),
        _ => tr(language, "文本", "Text"),
    }
}
pub(super) fn localize_service_message(language: LanguagePreference, message: String) -> String {
    // 含 "Ctrl+V" 的消息只产自 Windows 平台层；macOS 的按键符号由
    // capabilities::paste_key_label 持有，这里不重复替换。
    if language == LanguagePreference::Chinese {
        return message;
    }
    match message.as_str() {
        "目标窗口已关闭，内容已复制，请手动粘贴" =>
            "The target window has closed. The content was copied; paste it manually.".into(),
        "前台窗口已变化，已取消自动粘贴，请检查后手动粘贴" =>
            "The active window changed. Automatic paste was cancelled; check the target and paste manually.".into(),
        "剪贴板内容已变化，已取消自动粘贴，请检查后手动粘贴" =>
            "The clipboard changed. Automatic paste was cancelled; check its contents before pasting manually.".into(),
        "无法聚焦原窗口，内容已复制，请手动粘贴" =>
            "Unable to focus the previous window. The content was copied; paste it manually.".into(),
        "目标窗口未接受粘贴快捷键，内容已复制，请手动粘贴" =>
            "The paste shortcut could not be sent. The content was copied; paste it manually.".into(),
        "等待修饰键释放超时，已取消自动粘贴；请松开按键后手动粘贴" =>
            "Timed out waiting for modifier keys. Automatic paste was cancelled; release the keys and paste manually.".into(),
        "富文本超过 1 MiB，按纯文本保存" => {
            "Rich text exceeded 1 MiB and was saved as plain text".into()
        }
        "已在资源管理器中定位" => "Located in file manager".into(),
        "已打开数据目录" => "Data folder opened".into(),
        "已添加到收藏" => "Added to favorites".into(),
        "已取消收藏" => "Removed from favorites".into(),
        "路径已复制，可切换到目标应用按 Ctrl+V 粘贴" => {
            "Paths copied; switch to the target app and press Ctrl+V".into()
        }
        "纯文本已复制，可切换到目标应用按 Ctrl+V 粘贴" => {
            "Plain text copied; switch to the target app and press Ctrl+V".into()
        }
        "图片文件已复制，可切换到目标应用按 Ctrl+V 粘贴" => {
            "Image file copied; switch to the target app and press Ctrl+V".into()
        }
        "图片已复制，可切换到目标应用按 Ctrl+V 粘贴" => {
            "Image copied; switch to the target app and press Ctrl+V".into()
        }
        "文件路径已复制，可切换到目标应用按 Ctrl+V 粘贴" => {
            "Files copied; switch to the target app and press Ctrl+V".into()
        }
        "富文本已复制，可切换到目标应用按 Ctrl+V 粘贴" => {
            "Rich text copied; switch to the target app and press Ctrl+V".into()
        }
        "富文本格式未写回，已按纯文本复制" => {
            "Rich-text formatting could not be restored; copied as plain text".into()
        }
        "已复制，可切换到目标应用按 Ctrl+V 粘贴" => {
            "Copied; switch to the target app and press Ctrl+V".into()
        }
        "HTML 已复制，可切换到目标应用按 Ctrl+V 粘贴" => {
            "HTML copied; switch to the target app and press Ctrl+V".into()
        }
        "RTF 已复制，可切换到目标应用按 Ctrl+V 粘贴" => {
            "RTF copied; switch to the target app and press Ctrl+V".into()
        }
        "转换后的文本已复制，可切换到目标应用按 Ctrl+V 粘贴" => {
            "Transformed text copied; switch to the target app and press Ctrl+V".into()
        }
        // Unix 复制路径的短形式消息（不带「可切换…」后缀）。
        "内容已复制" => "Content copied".into(),
        "富文本已复制" => "Rich text copied".into(),
        "HTML 已复制" => "HTML copied".into(),
        "RTF 已复制" => "RTF copied".into(),
        "转换后的文本已复制" => "Transformed text copied".into(),
        "恢复原剪贴板失败" => "Failed to restore the previous clipboard".into(),
        _ if message.starts_with("恢复原剪贴板失败：") => message.replacen(
            "恢复原剪贴板失败：",
            "Failed to restore the previous clipboard: ",
            1,
        ),
        _ if message.starts_with("部分原生格式未写回：") => message.replacen(
            "部分原生格式未写回：",
            "Some native formats were not restored: ",
            1,
        ),
        _ if message.starts_with("部分原生格式未保存：") => message.replacen(
            "部分原生格式未保存：",
            "Some native formats were not saved: ",
            1,
        ),
        _ if message.starts_with("已在资源管理器中定位第一项，共") => message.replacen(
            "已在资源管理器中定位第一项，共",
            "Located the first item in the file manager; ",
            1,
        ).replacen("项", " items total", 1),
        _ if message.starts_with("警告：文件路径已保存，但部分暂存操作未完成：") => message.replacen(
            "警告：文件路径已保存，但部分暂存操作未完成：",
            "Warning: file paths were saved, but some staging steps failed: ",
            1,
        ),
        _ => message,
    }
}
