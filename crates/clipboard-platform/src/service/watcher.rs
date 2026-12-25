use super::capture::WatchHandler;
use anyhow::Result;
use clipboard_rs::WatcherShutdown;
#[cfg(not(target_os = "macos"))]
use clipboard_rs::{ClipboardWatcher, ClipboardWatcherContext};
#[cfg(unix)]
use std::time::Duration;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};

#[cfg(target_os = "macos")]
pub(super) fn start(
    handler: WatchHandler,
    stop: Arc<AtomicBool>,
) -> Result<(Option<WatcherShutdown>, JoinHandle<()>)> {
    // clipboard-rs treats the first change after zero as initialization. Take the
    // baseline before spawning instead, even when the pasteboard is empty.
    super::capture::lock_capture_state(&handler.state)?.set_baseline(
        crate::sequence::current_sequence(&handler.clipboard)?,
        false,
    );
    start_polling(handler, stop, Duration::from_millis(150))
}

#[cfg(not(target_os = "macos"))]
pub(super) fn start(
    mut handler: WatchHandler,
    stop: Arc<AtomicBool>,
) -> Result<(Option<WatcherShutdown>, JoinHandle<()>)> {
    #[cfg(target_os = "linux")]
    if matches!(
        &handler.clipboard,
        clipboard_rs::ClipboardContext::Wayland(_)
    ) {
        // clipboard-rs compares only MIME names and plain text on Wayland.
        return start_polling(handler, stop, Duration::from_millis(250));
    }
    handler.startup_sequence = Some(crate::sequence::current_sequence(&handler.clipboard)?);
    let mut watcher = ClipboardWatcherContext::new()
        .map_err(|error| anyhow::anyhow!("初始化监听失败：{error}"))?;
    #[cfg(target_os = "linux")]
    if std::env::var_os("WAYLAND_DISPLAY").is_some()
        && !matches!(&watcher, ClipboardWatcherContext::Wayland(_))
    {
        anyhow::bail!("Wayland 剪贴板监听不可用，拒绝退回仅能读取 X11 应用的监听器");
    }
    let events = handler.events.clone();
    let feedback = handler.feedback.clone();
    watcher.add_handler(handler);
    let shutdown = watcher.get_shutdown_channel();
    let worker = thread::Builder::new()
        .name("clipboard-watcher".into())
        .spawn(move || {
            watcher.start_watch();
            if !stop.load(Ordering::Acquire) {
                feedback.error("剪贴板监听已停止，请重启应用".into());
                feedback.flush(&events);
            }
        })?;
    Ok((Some(shutdown), worker))
}

#[cfg(unix)]
fn start_polling(
    mut handler: WatchHandler,
    stop: Arc<AtomicBool>,
    interval: Duration,
) -> Result<(Option<WatcherShutdown>, JoinHandle<()>)> {
    let mut last_error = None;
    let worker = thread::Builder::new()
        .name("clipboard-watcher".into())
        .spawn(move || {
            while !stop.load(Ordering::Acquire) {
                match handler.read_change() {
                    Ok(()) => last_error = None,
                    Err(error) => {
                        let error = error.to_string();
                        if last_error.as_ref() != Some(&error) {
                            handler.feedback.error(error.clone());
                            last_error = Some(error);
                        }
                    }
                }
                handler.feedback.flush(&handler.events);
                thread::sleep(interval);
            }
        })?;
    Ok((None, worker))
}
