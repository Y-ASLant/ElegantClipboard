use anyhow::{Context, Result};
use clipboard_core::preferences::LanguagePreference;
use std::{
    sync::{Arc, Mutex},
    time::Instant,
};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem},
};

#[cfg(target_os = "linux")]
#[path = "linux/tray.rs"]
mod linux;

#[derive(Clone, Copy)]
pub enum TrayCommand {
    Toggle,
    TogglePause,
    ToggleShortcuts,
    Settings,
    CheckUpdate,
    Restart,
    Quit,
}

#[derive(Clone, Copy)]
pub struct MenuState {
    pub language: LanguagePreference,
    pub paused: bool,
    pub monitoring: bool,
    pub global_shortcuts: bool,
}

pub fn create(sender: async_channel::Sender<TrayCommand>, state: MenuState) -> Result<TrayIcon> {
    #[cfg(target_os = "linux")]
    linux::initialize()?;
    let menu = create_menu(state)?;
    let builder = TrayIconBuilder::new()
        .with_tooltip(tooltip_text(state.language, state.paused, state.monitoring))
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false);
    #[cfg(target_os = "macos")]
    let builder = builder.with_icon_templated(menu_bar_icon()?);
    #[cfg(not(target_os = "macos"))]
    let builder = builder.with_icon(app_icon()?);
    let tray = builder.build().context("无法启动系统托盘")?;
    let menu_sender = sender.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        let command = match event.id.as_ref() {
            "toggle" => Some(TrayCommand::Toggle),
            "toggle-pause" => Some(TrayCommand::TogglePause),
            "toggle-shortcuts" => Some(TrayCommand::ToggleShortcuts),
            "settings" => Some(TrayCommand::Settings),
            "check-update" => Some(TrayCommand::CheckUpdate),
            "restart" => Some(TrayCommand::Restart),
            "quit" => Some(TrayCommand::Quit),
            _ => None,
        };
        if let Some(command) = command {
            let _ = menu_sender.try_send(command);
        }
    })));
    let last_left_click = Mutex::new(None::<Instant>);
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
            && let Ok(mut previous) = last_left_click.lock()
        {
            let now = Instant::now();
            let double_click_interval = crate::native::input::double_click_interval();
            if previous.is_none_or(|last| now.duration_since(last) > double_click_interval) {
                let _ = sender.try_send(TrayCommand::Toggle);
            }
            *previous = Some(now);
        }
    }));
    Ok(tray)
}

pub fn update_menu(tray: &TrayIcon, state: MenuState) -> Result<()> {
    tray.set_menu(Some(Box::new(create_menu(state)?)));
    tray.set_tooltip(Some(tooltip_text(
        state.language,
        state.paused,
        state.monitoring,
    )))
    .context("无法更新托盘提示")
}

/// 托盘悬浮提示随监听状态变化，避免“图标在却没在记录”的误判。
fn tooltip_text(language: LanguagePreference, paused: bool, monitoring: bool) -> String {
    if !monitoring {
        if language == LanguagePreference::English {
            "ElegantClipboard (clipboard monitoring off)".into()
        } else {
            "ElegantClipboard（未监听剪贴板）".into()
        }
    } else if paused {
        if language == LanguagePreference::English {
            "ElegantClipboard (recording paused)".into()
        } else {
            "ElegantClipboard（已暂停记录）".into()
        }
    } else {
        "ElegantClipboard".into()
    }
}

/// 暂停菜单项按状态显示将要执行的动作；未监听时禁用并如实标注。
fn pause_item_label(
    language: LanguagePreference,
    paused: bool,
    monitoring: bool,
) -> (&'static str, bool) {
    let english = language == LanguagePreference::English;
    if !monitoring {
        (
            if english {
                "Monitoring disabled"
            } else {
                "监听未启用"
            },
            false,
        )
    } else if paused {
        (
            if english {
                "Resume recording"
            } else {
                "恢复记录"
            },
            true,
        )
    } else {
        (
            if english {
                "Pause recording"
            } else {
                "暂停记录"
            },
            true,
        )
    }
}

fn create_menu(state: MenuState) -> Result<Menu> {
    let label = |zh, en| {
        if state.language == LanguagePreference::English {
            en
        } else {
            zh
        }
    };
    let (pause_label, pause_enabled) =
        pause_item_label(state.language, state.paused, state.monitoring);
    let supported = crate::capabilities::supports_shortcut_listening(state.language);
    Menu::with_items(&[
        &MenuItem::with_id("toggle", label("显示 / 隐藏", "Show / hide"), true, None),
        &MenuItem::with_id("toggle-pause", pause_label, pause_enabled, None),
        &CheckMenuItem::with_id(
            "toggle-shortcuts",
            label("快捷键监听", "Global shortcuts"),
            supported,
            supported && state.global_shortcuts,
            None,
        ),
        &MenuItem::with_id("settings", label("设置", "Settings"), true, None),
        &MenuItem::with_id(
            "check-update",
            label("检查更新", "Check for updates"),
            true,
            None,
        ),
        &MenuItem::with_id(
            "restart",
            label("重启程序", "Restart application"),
            true,
            None,
        ),
        &MenuItem::with_id("quit", label("退出程序", "Exit application"), true, None),
    ])
    .context("无法创建托盘菜单")
}

pub fn is_tray_click(tray: &TrayIcon, position: (i32, i32)) -> bool {
    tray.rect().is_some_and(|rect| {
        let x = f64::from(position.0);
        let y = f64::from(position.1);
        x >= rect.position.x
            && x < rect.position.x + f64::from(rect.size.width)
            && y >= rect.position.y
            && y < rect.position.y + f64::from(rect.size.height)
    })
}

/// 44×44 px alpha-only glyph shown at 22 pt; AppKit tints it for the menu bar appearance.
#[cfg(target_os = "macos")]
fn menu_bar_icon() -> Result<Icon> {
    let image = image::load_from_memory_with_format(
        include_bytes!("../../../assets/tray-template.png"),
        image::ImageFormat::Png,
    )
    .context("无法读取菜单栏图标")?
    .to_rgba8();
    let (width, height) = image.dimensions();
    Icon::from_rgba(image.into_raw(), width, height).context("无法创建托盘图标")
}

#[cfg(not(target_os = "macos"))]
fn app_icon() -> Result<Icon> {
    let image = image::load_from_memory_with_format(
        include_bytes!("../../../App.ico"),
        image::ImageFormat::Ico,
    )
    .context("无法读取应用图标")?;
    let pixels = image::imageops::resize(
        &image.to_rgba8(),
        32,
        32,
        image::imageops::FilterType::Lanczos3,
    );
    Icon::from_rgba(pixels.into_raw(), 32, 32).context("无法创建托盘图标")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tray_recording_control_tracks_monitoring_availability() {
        for language in [LanguagePreference::Chinese, LanguagePreference::English] {
            for monitoring in [false, true] {
                for paused in [false, true] {
                    let (_, enabled) = pause_item_label(language, paused, monitoring);
                    assert_eq!(enabled, monitoring);
                }
            }
        }
    }
}
