use super::capture::WatchHandler;
use anyhow::Result;
use clipboard_rs::WatcherShutdown;
#[cfg(not(target_os = "macos"))]
use clipboard_rs::{ClipboardWatcher, ClipboardWatcherContext};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};

pub(super) fn start(
    mut handler: WatchHandler,
    stop: Arc<AtomicBool>,
) -> Result<(Option<WatcherShutdown>, JoinHandle<()>)> {
    #[cfg(target_os = "linux")]
    if matches!(
        &handler.clipboard,
        clipboard_rs::ClipboardContext::Wayland(_)
    ) {
        return start_wayland(handler, stop).map(|worker| (None, worker));
    }
    #[cfg(target_os = "macos")]
    {
        handler.startup_sequence = Some(crate::sequence::current_sequence(&handler.clipboard)?);
        start_macos(handler, stop).map(|worker| (None, worker))
    }
    #[cfg(not(target_os = "macos"))]
    {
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
}

#[cfg(target_os = "macos")]
#[derive(Debug, PartialEq, Eq)]
enum MacosSequenceChange {
    Unchanged,
    EmptyBaseline,
    Capture,
}

#[cfg(target_os = "macos")]
fn macos_sequence_change(last: u32, current: u32) -> MacosSequenceChange {
    if current == last {
        MacosSequenceChange::Unchanged
    } else if current == 0 {
        MacosSequenceChange::EmptyBaseline
    } else {
        MacosSequenceChange::Capture
    }
}

#[cfg(target_os = "macos")]
fn start_macos(mut handler: WatchHandler, stop: Arc<AtomicBool>) -> Result<JoinHandle<()>> {
    let mut last_sequence = handler.startup_sequence.unwrap_or(0);
    let mut last_error = None;
    // clipboard-rs 的 macOS watcher 在启动计数为 0 时，会把第一次非 0 变化当成初始化基线，
    // 因而稳定漏掉系统登录/粘贴板服务重启后的第一次复制。这里直接从启动序列号开始比较。
    Ok(thread::Builder::new()
        .name("clipboard-watcher".into())
        .spawn(move || {
            while !stop.load(Ordering::Acquire) {
                thread::sleep(std::time::Duration::from_millis(500));
                match crate::sequence::current_sequence(&handler.clipboard) {
                    Ok(sequence) => {
                        last_error = None;
                        match macos_sequence_change(last_sequence, sequence) {
                            MacosSequenceChange::Unchanged => {}
                            MacosSequenceChange::EmptyBaseline => {
                                let mut rechecked_sequence = None;
                                if let Ok(mut state) =
                                    super::capture::lock_capture_state(&handler.state)
                                {
                                    // 归零读取与状态重置必须在同一临界区内确认；否则复位后的
                                    // 自身写回可能在加锁前完成，新的 ignored_sequence 会被误清。
                                    let rechecked =
                                        crate::sequence::current_sequence(&handler.clipboard)
                                            .unwrap_or(0);
                                    if rechecked == 0 {
                                        state.reset_sequences();
                                        last_sequence = sequence;
                                    } else {
                                        rechecked_sequence = Some(rechecked);
                                    }
                                }
                                if let Some(rechecked) = rechecked_sequence {
                                    if let Err(error) = handler.read_change() {
                                        let error = error.to_string();
                                        if last_error.as_ref() != Some(&error) {
                                            handler.feedback.error(error.clone());
                                            last_error = Some(error);
                                        }
                                    }
                                    last_sequence = rechecked;
                                }
                            }
                            MacosSequenceChange::Capture => {
                                if let Err(error) = handler.read_change() {
                                    let error = error.to_string();
                                    if last_error.as_ref() != Some(&error) {
                                        handler.feedback.error(error.clone());
                                        last_error = Some(error);
                                    }
                                }
                                last_sequence = sequence;
                            }
                        }
                    }
                    Err(error) => {
                        let error = error.to_string();
                        if last_error.as_ref() != Some(&error) {
                            handler.feedback.error(error.clone());
                            last_error = Some(error);
                        }
                    }
                }
                handler.feedback.flush(&handler.events);
            }
        })?)
}

#[cfg(target_os = "linux")]
fn start_wayland(mut handler: WatchHandler, stop: Arc<AtomicBool>) -> Result<JoinHandle<()>> {
    let mut last_error = None;
    // clipboard-rs' Wayland watcher compares only MIME names and plain text, which
    // misses repeated image/file/RTF copies. CaptureState compares every offered payload.
    Ok(thread::Builder::new()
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
                thread::sleep(std::time::Duration::from_millis(250));
            }
        })?)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::{MacosSequenceChange, macos_sequence_change};

    #[test]
    fn zero_baseline_does_not_swallow_first_macos_clipboard_change() {
        assert_eq!(macos_sequence_change(0, 1), MacosSequenceChange::Capture);
        assert_eq!(
            macos_sequence_change(7, 0),
            MacosSequenceChange::EmptyBaseline
        );
        assert_eq!(macos_sequence_change(7, 7), MacosSequenceChange::Unchanged);
    }
}
