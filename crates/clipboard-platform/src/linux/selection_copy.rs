use crate::{
    linux::desktop::{
        CopyKeys,
        selection_transfer::{TRANSFER_TIMEOUT, Transfer, available, owns},
    },
    sequence::clipboard_sequence,
    service::{
        capture::{CaptureState, lock_capture_state},
        read_formats::X11_META_FORMATS,
    },
    translation::TranslationError::{self, NoText, SelectionChanged, SelectionUnavailable},
};
use std::{
    sync::{Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};
use x11rb::{
    CURRENT_TIME, NONE,
    connection::{Connection, RequestConnection},
    protocol::{Event, xfixes, xproto::*},
    wrapper::ConnectionExt as _,
};

const SNAPSHOT_LIMIT: usize = 8 * 1024 * 1024;

pub(super) fn read(
    target: (isize, u32),
    capture: &Mutex<CaptureState>,
    shortcut: &str,
    focused: impl Fn() -> bool,
) -> Result<String, TranslationError> {
    super::translation::wait_for_copy_keys(shortcut, &focused)?;
    let mut state = available(lock_capture_state(capture))?;
    let mut transfer = Transfer::new("CLIPBOARD")?;
    let keys = available(CopyKeys::prepare(&transfer.x, shortcut))?;
    let focus = transfer.focus(target)?;
    let original = transfer.owner()?;
    let snapshot = Snapshot::save(&transfer, original)?;
    let dispatch_time = transfer.timestamp()?;
    if !focused() {
        return Err(SelectionChanged);
    }
    let client = with_server_grab(&transfer, || {
        if transfer.focus(target)? != focus {
            return Err(SelectionChanged);
        }
        let client = transfer.active_client(target, focus)?;
        transfer.stable(original)?;
        available(keys.send(&transfer.x))?;
        Ok(client)
    })?;

    // Require an actual ownership notification, even if the same window
    // already owned CLIPBOARD. A timeout must never return its old contents.
    let copied = wait_for_copy(&transfer, dispatch_time)?;
    if !owns(&client, &[copied]) || !owns(&transfer.active_client(target, focus)?, &[copied]) {
        return Err(SelectionChanged);
    }
    transfer.stable(copied)?;
    transfer.restart_timeout();
    let text = if focused() {
        transfer.text()
    } else {
        Err(SelectionChanged)
    };
    snapshot.restore(transfer, copied, &mut state)?;
    drop(state);
    if !focused() {
        return Err(SelectionChanged);
    }
    text
}

// Only issue requests on this connection during the grab. No sleeping, other
// connections, application locks, or conversions that need another X client.
fn with_server_grab<T>(
    transfer: &Transfer,
    run: impl FnOnce() -> Result<T, TranslationError>,
) -> Result<T, TranslationError> {
    let c = &transfer.x.connection;
    available(available(c.grab_server())?.check())?;
    let result = run();
    available(available(c.ungrab_server())?.check())?;
    result
}

fn copy_owner(
    event: xfixes::SelectionNotifyEvent,
    window: Window,
    selection: Atom,
    since: Timestamp,
) -> Result<Window, TranslationError> {
    // X timestamps are 32-bit milliseconds. An older ownership claim may
    // arrive after dispatch, and a genuine new one may straddle rollover.
    if event.response_type & 0x80 != 0
        || event.subtype != xfixes::SelectionEvent::SET_SELECTION_OWNER
        || event.window != window
        || event.selection != selection
        || event.owner == NONE
        || event.selection_timestamp.wrapping_sub(since) > i32::MAX as u32
    {
        return Err(SelectionChanged);
    }
    Ok(event.owner)
}

fn wait_for_copy(transfer: &Transfer, since: Timestamp) -> Result<Window, TranslationError> {
    let deadline = Instant::now() + TRANSFER_TIMEOUT;
    while Instant::now() < deadline {
        match available(transfer.x.connection.poll_for_event())? {
            Some(Event::XfixesSelectionNotify(event)) => {
                return copy_owner(event, transfer.window, transfer.selection, since);
            }
            Some(_) => (),
            None => thread::sleep(Duration::from_millis(5)),
        }
    }
    Err(NoText)
}

struct Snapshot {
    server: Option<mpsc::Sender<Transfer>>,
}

impl Snapshot {
    fn save(transfer: &Transfer, owner: Window) -> Result<Self, TranslationError> {
        if owner == NONE {
            return Ok(Self { server: None });
        }
        let time = transfer.timestamp()?;
        let formats = transfer.formats(time)?;
        let timestamp = available(transfer.x.atom("TIMESTAMP"))?;
        let incr = available(transfer.x.atom("INCR"))?;
        // A restored property must fit in one ChangeProperty request, including
        // its header and padding. Decline the copy if any payload cannot round-trip.
        let max_property = transfer
            .x
            .connection
            .maximum_request_bytes()
            .saturating_sub(32);
        let mut remaining = SNAPSHOT_LIMIT;
        let mut targets = vec![transfer.targets, timestamp];
        let mut data = Vec::new();
        for (atom, name) in formats {
            if metadata(&name) || targets.contains(&atom) {
                continue;
            }
            if matches!(name.as_str(), "PIXMAP" | "BITMAP" | "DRAWABLE" | "COLORMAP") {
                return Err(SelectionUnavailable);
            }
            let limit = remaining.min(max_property);
            let reply = transfer.convert(time, atom, limit)?;
            if reply.type_ == incr
                || reply.type_ == NONE
                || !matches!(reply.format, 8 | 16 | 32)
                || reply.bytes_after != 0
                || reply.value.len() > limit
            {
                return Err(SelectionUnavailable);
            }
            remaining -= reply.value.len();
            targets.push(atom);
            data.push((atom, reply));
        }
        if data.is_empty() {
            return Err(SelectionUnavailable);
        }
        let saved = Contents {
            timestamp,
            targets,
            data,
        };
        // Establish the responder before injecting. Abandoning the snapshot
        // closes the channel, and losing ownership ends the event loop.
        let (server, receiver) = mpsc::channel();
        available(
            thread::Builder::new()
                .name("x11-restored-clipboard".into())
                .spawn(move || {
                    if let Ok(transfer) = receiver.recv() {
                        saved.serve(transfer);
                    }
                }),
        )?;
        Ok(Self {
            server: Some(server),
        })
    }

    fn restore(
        self,
        transfer: Transfer,
        copied: Window,
        state: &mut CaptureState,
    ) -> Result<(), TranslationError> {
        let restored = if self.server.is_some() {
            transfer.window
        } else {
            NONE
        };
        with_server_grab(&transfer, || {
            // Include all XFixes events up to the owner reply. A concurrent
            // re-copy by the same X window also cancels this restoration.
            transfer.stable(copied)?;
            available(
                available(transfer.x.connection.set_selection_owner(
                    restored,
                    transfer.selection,
                    CURRENT_TIME,
                ))?
                .check(),
            )
        })?;
        // Sample the watcher's sequence first. If a new owner slipped in, its
        // generation belongs to the user and must remain eligible for capture.
        let sequence = available(clipboard_sequence());
        let current = transfer.owner();
        if let Some(server) = self.server {
            available(server.send(transfer))?;
        }
        if current? != restored {
            return Err(SelectionChanged);
        }
        state.ignored_sequence = sequence?;
        Ok(())
    }
}

fn metadata(name: &str) -> bool {
    X11_META_FORMATS.contains(&name)
        || matches!(name, "INSERT_SELECTION" | "INSERT_PROPERTY" | "NULL")
}

struct Contents {
    timestamp: Atom,
    targets: Vec<Atom>,
    data: Vec<(Atom, GetPropertyReply)>,
}

impl Contents {
    fn serve(self, transfer: Transfer) {
        let c = &transfer.x.connection;
        let mut acquired = CURRENT_TIME;
        while let Ok(event) = c.wait_for_event() {
            match event {
                Event::XfixesSelectionNotify(event) if event.response_type & 0x80 == 0 => {
                    if event.owner != transfer.window {
                        break;
                    }
                    acquired = event.selection_timestamp;
                }
                Event::SelectionClear(event) if event.response_type & 0x80 == 0 => break,
                Event::SelectionRequest(request)
                    if request.response_type & 0x80 == 0
                        && request.owner == transfer.window
                        && request.selection == transfer.selection =>
                {
                    // A requestor can disappear before its reply. Keep serving
                    // the remaining clients until the selection itself changes.
                    let _ = self.respond(&transfer, request, acquired);
                }
                _ => (),
            }
        }
    }

    fn respond(
        &self,
        transfer: &Transfer,
        request: SelectionRequestEvent,
        acquired: Timestamp,
    ) -> anyhow::Result<()> {
        let c = &transfer.x.connection;
        let property = if request.property == NONE {
            request.target
        } else {
            request.property
        };
        let result = if request.target == transfer.targets {
            c.change_property32(
                PropMode::REPLACE,
                request.requestor,
                property,
                AtomEnum::ATOM,
                &self.targets,
            )?
            .check()
        } else if request.target == self.timestamp {
            c.change_property32(
                PropMode::REPLACE,
                request.requestor,
                property,
                AtomEnum::INTEGER,
                &[acquired],
            )?
            .check()
        } else if let Some((_, reply)) = self.data.iter().find(|(atom, _)| *atom == request.target)
        {
            c.change_property(
                PropMode::REPLACE,
                request.requestor,
                property,
                reply.type_,
                reply.format,
                reply.value_len,
                &reply.value,
            )?
            .check()
        } else {
            return notify(transfer, request, NONE);
        };
        let accepted = if result.is_ok() { property } else { NONE };
        notify(transfer, request, accepted)
    }
}

fn notify(
    transfer: &Transfer,
    request: SelectionRequestEvent,
    property: Atom,
) -> anyhow::Result<()> {
    let event = SelectionNotifyEvent {
        response_type: SELECTION_NOTIFY_EVENT,
        sequence: 0,
        time: request.time,
        requestor: request.requestor,
        selection: request.selection,
        target: request.target,
        property,
    };
    transfer
        .x
        .connection
        .send_event(false, request.requestor, EventMask::NO_EVENT, event)?
        .check()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn require_a_fresh_server_ownership_change_even_across_timestamp_rollover() {
        let mut event = xfixes::SelectionNotifyEvent {
            subtype: xfixes::SelectionEvent::SET_SELECTION_OWNER,
            window: 11,
            selection: 12,
            owner: 13,
            selection_timestamp: 1,
            ..Default::default()
        };
        assert_eq!(copy_owner(event, 11, 12, u32::MAX), Ok(13));
        assert_eq!(copy_owner(event, 11, 12, 2), Err(SelectionChanged));
        assert_eq!(copy_owner(event, 11, 14, 1), Err(SelectionChanged));
        event.response_type |= 0x80;
        assert_eq!(copy_owner(event, 11, 12, 1), Err(SelectionChanged));
    }

    #[test]
    fn never_convert_targets_with_side_effects_when_saving_clipboard() {
        for name in [
            "DELETE",
            "INSERT_SELECTION",
            "INSERT_PROPERTY",
            "SAVE_TARGETS",
            "MULTIPLE",
        ] {
            assert!(metadata(name), "{name}");
        }
        assert!(!metadata("x-special/gnome-copied-files"));
    }
}
