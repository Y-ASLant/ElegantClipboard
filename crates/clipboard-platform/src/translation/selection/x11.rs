use super::{MAX_TRANSLATION_BYTES, TranslationError, too_long};
use crate::linux::x11::X11;
use std::{
    thread,
    time::{Duration, Instant},
};
use x11rb::{
    COPY_DEPTH_FROM_PARENT, COPY_FROM_PARENT, NONE,
    connection::Connection,
    protocol::{
        Event,
        res::{Client, ClientIdMask, ClientIdSpec, ConnectionExt as _},
        xfixes::{ConnectionExt as _, SelectionEventMask},
        xproto::{
            Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, GetPropertyReply,
            PropMode, Property, Timestamp, Window, WindowClass,
        },
    },
    wrapper::ConnectionExt as _,
};

const TRANSFER_TIMEOUT: Duration = Duration::from_millis(750);

pub(super) fn read(target: (isize, u32)) -> Result<String, TranslationError> {
    let transfer = Transfer::new()?;
    let time = transfer.timestamp()?;
    let focus = transfer.focus(target)?;
    let owner = transfer.owner()?;
    if owner == NONE {
        return Err(TranslationError::NoText);
    }
    transfer.validate_owner(owner, focus, target)?;
    transfer.validate_stable(target, focus, owner)?;
    let selection = transfer.convert(time);
    transfer.validate_stable(target, focus, owner)?;
    selection
}

struct Transfer {
    x: X11,
    window: Window,
    utf8: Atom,
    property: Atom,
    incr: Atom,
    expires: Instant,
}

impl Transfer {
    fn new() -> Result<Self, TranslationError> {
        // Only this requestor's dedicated connection consumes selection events.
        let x = available(X11::connect_events())?;
        let window = available(x.connection.generate_id())?;
        let utf8 = available(x.atom("UTF8_STRING"))?;
        let property = available(x.atom("_ELEGANT_CLIPBOARD_SELECTION"))?;
        let incr = available(x.atom("INCR"))?;
        let c = &x.connection;
        available(
            available(c.create_window(
                COPY_DEPTH_FROM_PARENT,
                window,
                x.root,
                0,
                0,
                1,
                1,
                0,
                WindowClass::INPUT_OUTPUT,
                COPY_FROM_PARENT,
                &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
            ))?
            .check(),
        )?;
        available(available(c.xfixes_query_version(2, 0))?.reply())?;
        // Watch even transient owner changes while the conversion is in flight.
        available(
            available(c.xfixes_select_selection_input(
                window,
                AtomEnum::PRIMARY.into(),
                SelectionEventMask::SET_SELECTION_OWNER
                    | SelectionEventMask::SELECTION_WINDOW_DESTROY
                    | SelectionEventMask::SELECTION_CLIENT_CLOSE,
            ))?
            .check(),
        )?;
        Ok(Self {
            x,
            window,
            utf8,
            property,
            incr,
            expires: Instant::now() + TRANSFER_TIMEOUT,
        })
    }

    fn focus(&self, target: (isize, u32)) -> Result<Window, TranslationError> {
        if self.x.foreground().ok() != Some(target) {
            return Err(TranslationError::SelectionChanged);
        }
        let c = &self.x.connection;
        let focus = available(available(c.get_input_focus())?.reply())?.focus;
        let mut ancestor = focus;
        for _ in 0..128 {
            if ancestor == target.0 as Window {
                return Ok(focus);
            }
            // X11 reserves 0 and 1 for None and PointerRoot.
            if ancestor <= 1 || ancestor == self.x.root {
                break;
            }
            ancestor = available(available(c.query_tree(ancestor))?.reply())?.parent;
        }
        Err(TranslationError::SelectionChanged)
    }

    fn owner(&self) -> Result<Window, TranslationError> {
        let c = &self.x.connection;
        Ok(available(available(c.get_selection_owner(AtomEnum::PRIMARY.into()))?.reply())?.owner)
    }

    fn validate_owner(
        &self,
        owner: Window,
        focus: Window,
        target: (isize, u32),
    ) -> Result<(), TranslationError> {
        let c = &self.x.connection;
        let version = available(available(c.res_query_version(1, 2))?.reply())?;
        if (version.server_major, version.server_minor) < (1, 2) {
            return Err(TranslationError::SelectionUnavailable);
        }
        let clients = available(available(c.res_query_clients())?.reply())?.clients;
        if !clients
            .iter()
            .any(|client| same_client(client, owner, focus, target.0 as Window))
        {
            return Err(TranslationError::SelectionChanged);
        }
        // EWMH's _NET_WM_PID property is client-supplied. Require XRes to back it
        // with a real external local process; a PID match alone is not ownership.
        let ids = available(
            available(c.res_query_client_ids(&[ClientIdSpec {
                client: owner,
                mask: ClientIdMask::LOCAL_CLIENT_PID,
            }]))?
            .reply(),
        )?
        .ids;
        if !ids
            .iter()
            .any(|id| id.spec.mask == ClientIdMask::LOCAL_CLIENT_PID && id.value == [target.1])
        {
            return Err(TranslationError::SelectionUnavailable);
        }
        Ok(())
    }

    fn validate_stable(
        &self,
        target: (isize, u32),
        focus: Window,
        owner: Window,
    ) -> Result<(), TranslationError> {
        if self.focus(target)? != focus || self.owner()? != owner {
            return Err(TranslationError::SelectionChanged);
        }
        // The owner reply orders earlier queued XFixes notifications before it.
        while self.poll()?.is_some() {}
        Ok(())
    }

    fn timestamp(&self) -> Result<Timestamp, TranslationError> {
        let c = &self.x.connection;
        available(
            available(c.change_property8(
                PropMode::REPLACE,
                self.window,
                self.property,
                AtomEnum::INTEGER,
                &[0],
            ))?
            .check(),
        )?;
        let time = self.wait_property()?;
        available(available(c.delete_property(self.window, self.property))?.check())?;
        Ok(time)
    }

    fn convert(&self, time: Timestamp) -> Result<String, TranslationError> {
        let c = &self.x.connection;
        available(
            available(c.convert_selection(
                self.window,
                AtomEnum::PRIMARY.into(),
                self.utf8,
                self.property,
                time,
            ))?
            .check(),
        )?;
        loop {
            if let Event::SelectionNotify(event) = self.wait_event()?
                && event.requestor == self.window
                && event.selection == Atom::from(AtomEnum::PRIMARY)
                && event.target == self.utf8
                && event.time == time
            {
                if event.property != self.property {
                    return Err(TranslationError::SelectionUnavailable);
                }
                break;
            }
        }

        let first = self.read_property(MAX_TRANSLATION_BYTES)?;
        let bytes = if first.type_ == self.incr {
            self.read_incremental(first)?
        } else {
            utf8_bytes(first, self.utf8, MAX_TRANSLATION_BYTES)?
        };
        String::from_utf8(bytes).map_err(|_| TranslationError::SelectionUnavailable)
    }

    fn read_incremental(&self, header: GetPropertyReply) -> Result<Vec<u8>, TranslationError> {
        // INCR's size is only a lower bound. Never allocate based on it.
        let size = header
            .value32()
            .filter(|_| header.value_len == 1 && header.bytes_after == 0)
            .and_then(|mut sizes| sizes.next())
            .ok_or(TranslationError::SelectionUnavailable)?;
        if size as usize > MAX_TRANSLATION_BYTES {
            return Err(too_long());
        }
        let mut bytes = Vec::new();
        loop {
            self.wait_property()?;
            let remaining = MAX_TRANSLATION_BYTES - bytes.len();
            let chunk = utf8_bytes(self.read_property(remaining)?, self.utf8, remaining)?;
            if chunk.is_empty() {
                return Ok(bytes);
            }
            if bytes.is_empty() {
                bytes = chunk;
            } else {
                bytes.extend(chunk);
            }
        }
    }

    fn read_property(&self, limit: usize) -> Result<GetPropertyReply, TranslationError> {
        // Delete only our private requestor property to acknowledge an INCR chunk.
        available(
            available(self.x.connection.get_property(
                true,
                self.window,
                self.property,
                AtomEnum::ANY,
                0,
                limit.div_ceil(4) as u32,
            ))?
            .reply(),
        )
    }

    fn wait_property(&self) -> Result<Timestamp, TranslationError> {
        loop {
            if let Event::PropertyNotify(event) = self.wait_event()?
                && event.window == self.window
                && event.atom == self.property
                && event.state == Property::NEW_VALUE
            {
                return Ok(event.time);
            }
        }
    }

    fn poll(&self) -> Result<Option<Event>, TranslationError> {
        if Instant::now() >= self.expires {
            return Err(TranslationError::SelectionUnavailable);
        }
        let event = available(self.x.connection.poll_for_event())?;
        if matches!(event, Some(Event::XfixesSelectionNotify(_))) {
            return Err(TranslationError::SelectionChanged);
        }
        Ok(event)
    }

    fn wait_event(&self) -> Result<Event, TranslationError> {
        loop {
            if let Some(event) = self.poll()? {
                return Ok(event);
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
}

fn same_client(client: &Client, owner: Window, focus: Window, active: Window) -> bool {
    [owner, focus, active]
        .into_iter()
        .all(|window| window & !client.resource_mask == client.resource_base)
}

fn utf8_bytes(
    reply: GetPropertyReply,
    utf8: Atom,
    limit: usize,
) -> Result<Vec<u8>, TranslationError> {
    if reply.type_ != utf8 || reply.format != 8 {
        return Err(TranslationError::SelectionUnavailable);
    }
    if reply.bytes_after != 0 || reply.value.len() > limit {
        return Err(too_long());
    }
    Ok(reply.value)
}

fn available<T, E>(result: Result<T, E>) -> Result<T, TranslationError> {
    result.map_err(|_| TranslationError::SelectionUnavailable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_owner_can_use_a_helper_window_but_must_be_the_focused_x_client() {
        let client = Client {
            resource_base: 0x400000,
            resource_mask: 0x1fffff,
        };
        assert!(same_client(&client, 0x400010, 0x400011, 0x400012));
        assert!(!same_client(&client, 0x600010, 0x400011, 0x400012));
        assert!(!same_client(&client, 0x400010, 0x600011, 0x400012));
    }

    #[test]
    fn bounded_property_read_does_not_translate_truncated_prefix() {
        let utf8 = 42;
        let property = GetPropertyReply {
            format: 8,
            sequence: 1,
            length: 1,
            type_: utf8,
            bytes_after: 1,
            value_len: 4,
            value: b"abcd".to_vec(),
        };
        assert_eq!(utf8_bytes(property, utf8, 4), Err(too_long()));
    }
}
