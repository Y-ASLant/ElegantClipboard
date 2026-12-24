#[cfg(windows)]
pub mod autostart;
#[cfg(windows)]
#[path = "windows/cf_dib.rs"]
mod cf_dib;
mod credentials;
mod drag_auto_hide;
mod drag_content;
pub mod drag_types;
#[cfg(windows)]
#[path = "windows/elevation.rs"]
pub mod elevation;
#[cfg(windows)]
pub mod external_drag;
#[cfg(windows)]
pub mod hotkey;
pub mod http_proxy;
#[cfg(windows)]
mod instance;
#[cfg(windows)]
#[path = "windows/key_intercept.rs"]
pub mod key_intercept;
#[cfg(any(windows, target_os = "linux"))]
mod key_intercept_types;
pub mod launch_env;
#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;
pub mod notification;
#[cfg(windows)]
pub mod outside_click;
pub mod paste_delivery;
pub mod paste_types;
mod shortcut_key;
#[cfg(windows)]
mod shortcut_parse;
#[cfg(windows)]
pub mod source_app;
pub mod source_app_types;
#[cfg(windows)]
#[path = "windows/win_v.rs"]
pub mod win_v;
pub mod window_effect;
#[cfg(target_os = "linux")]
pub use linux::{
    autostart, desktop, external_drag, hotkey, key_intercept, outside_click, source_app,
};
#[cfg(target_os = "macos")]
pub use macos::{autostart, desktop, external_drag, hotkey, outside_click, source_app};
#[cfg(unix)]
#[path = "unix/instance.rs"]
mod instance;
mod sequence;
mod service;
pub mod translation;
pub mod update;
pub mod webdav;
pub use sequence::clipboard_sequence;
pub use service::*;
