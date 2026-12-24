use super::{Hotkey, Worker};
use crate::linux::shortcut::Shortcut;
use anyhow::{Context, Result, bail, ensure};
use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
use async_channel::Sender;
use futures_lite::{StreamExt, future};
use std::{pin::pin, thread};

const HISTORY: &str = "show-history";
const TRANSLATE: &str = "translate-selection";

pub(super) fn start_history(shortcut: &Shortcut, events: Sender<(isize, u32)>) -> Result<Hotkey> {
    start_portal(
        shortcut,
        events,
        HISTORY,
        "Show clipboard history",
        "wayland-history-shortcut",
        false,
    )
}

pub(super) fn start_selection(shortcut: &Shortcut, events: Sender<(isize, u32)>) -> Result<Hotkey> {
    start_portal(
        shortcut,
        events,
        TRANSLATE,
        "Translate selected text",
        "wayland-translation-shortcut",
        true,
    )
}

fn start_portal(
    shortcut: &Shortcut,
    events: Sender<(isize, u32)>,
    shortcut_id: &'static str,
    description: &'static str,
    thread_name: &'static str,
    require_primary_selection: bool,
) -> Result<Hotkey> {
    let trigger = preferred_trigger(shortcut)?;
    let (stop, stopping) = async_channel::bounded(1);
    let (error_sender, errors) = async_channel::bounded(1);
    let thread = thread::Builder::new()
        .name(thread_name.into())
        .spawn(move || {
            // Cancelling also drops the dedicated bus connection and any pending
            // permission dialog. Never wait for a portal response on the UI thread.
            let result = future::block_on(future::or(
                async {
                    let _ = stopping.recv().await;
                    Ok(())
                },
                listen(
                    &trigger,
                    events,
                    shortcut_id,
                    description,
                    require_primary_selection,
                ),
            ));
            if let Err(error) = result {
                let _ = error_sender.try_send(format!("Wayland GlobalShortcuts: {error:#}"));
            }
        })?;
    Ok(Hotkey {
        worker: Worker {
            stop,
            thread: Some(thread),
            errors,
        },
    })
}

async fn listen(
    trigger: &str,
    events: Sender<(isize, u32)>,
    shortcut_id: &str,
    description: &str,
    require_primary_selection: bool,
) -> Result<()> {
    if require_primary_selection {
        ensure!(
            wl_clipboard_rs::utils::is_primary_selection_supported()?,
            "The compositor does not support primary selection via data-control"
        );
    }
    let connection = ashpd::zbus::Connection::session().await?;
    let portal = GlobalShortcuts::with_connection(connection).await?;
    let session = portal.create_session(Default::default()).await?;
    // ashpd serializes Session as its D-Bus path. Ignore activations from a
    // previous registration while a new shortcut is being saved.
    let path = serde_json::to_value(&session)?;
    let mut closed = pin!(session.receive_closed().await?);
    let mut activated = pin!(portal.receive_activated().await?);
    let shortcut = NewShortcut::new(shortcut_id, description).preferred_trigger(trigger);
    let bound = portal
        .bind_shortcuts(&session, &[shortcut], None, Default::default())
        .await?
        .response()?;
    ensure!(
        bound.shortcuts().iter().any(|s| s.id() == shortcut_id),
        "The desktop did not authorize the requested shortcut"
    );
    loop {
        let event = future::or(
            async {
                closed.next().await;
                None
            },
            activated.next(),
        )
        .await;
        let Some(event) = event else {
            bail!("The desktop closed the global shortcut session");
        };
        if event.shortcut_id() == shortcut_id && path == event.session_handle().as_str() {
            // Wayland has no global foreground window. Selection translation reads PRIMARY.
            let _ = events.try_send((0, 0));
        }
    }
}

fn preferred_trigger(shortcut: &Shortcut) -> Result<String> {
    let key = xkeysym::Keysym::new(shortcut.key)
        .name()
        .and_then(|name| name.strip_prefix("XK_"))
        .context("Unsupported Wayland shortcut key")?;
    let mut trigger = String::new();
    for (mask, name) in [(4, "CTRL+"), (8, "ALT+"), (1, "SHIFT+"), (64, "LOGO+")] {
        if shortcut.modifiers & mask != 0 {
            trigger.push_str(name);
        }
    }
    trigger.push_str(key);
    Ok(trigger)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::shortcut::parse;

    #[test]
    fn portal_trigger_uses_xkb_names_for_non_letter_keys() -> Result<()> {
        for (input, trigger) in [
            ("Super+Enter", "LOGO+Return"),
            ("Alt+Shift+Numpad1", "ALT+SHIFT+KP_1"),
            ("Ctrl+Alt+T", "CTRL+ALT+t"),
            ("Alt+Backquote", "ALT+grave"),
            ("Ctrl++", "CTRL+SHIFT+equal"),
            ("Alt+?", "ALT+SHIFT+slash"),
            ("Ctrl+Shift+\\", "CTRL+SHIFT+backslash"),
        ] {
            assert_eq!(preferred_trigger(&parse(input, true)?)?, trigger);
        }
        Ok(())
    }
}
