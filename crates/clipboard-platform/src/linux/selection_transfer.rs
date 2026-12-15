use crate::{
    linux::x11::X11,
    service::read_formats::PRIVATE_FORMATS,
    translation::{
        MAX_TRANSLATION_BYTES,
        TranslationError::{self, NoText, SelectionChanged, SelectionUnavailable},
    },
};
use std::{
    cell::Cell,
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
        xproto::*,
    },
    wrapper::ConnectionExt as _,
};

pub(crate) const TRANSFER_TIMEOUT: Duration = Duration::from_millis(750);
const MAX_TARGETS: usize = 128;
const TOO_LONG: TranslationError = TranslationError::TooLong {
    limit: MAX_TRANSLATION_BYTES,
    bytes: true,
};

pub(crate) fn available<T, E>(result: Result<T, E>) -> Result<T, TranslationError> {
    result.map_err(|_| SelectionUnavailable)
}

pub(crate) struct Transfer {
    pub(crate) x: X11,
    pub(crate) window: Window,
    pub(crate) selection: Atom,
    pub(crate) targets: Atom,
    property: Atom,
    incr: Atom,
    changed: Cell<bool>,
    expires: Instant,
}

impl Transfer {
    pub(crate) fn new(name: &str) -> Result<Self, TranslationError> {
        // A dedicated connection keeps our XFixes and conversion events isolated.
        let x = available(X11::connect_events())?;
        let c = &x.connection;
        let window = available(c.generate_id())?;
        let selection = available(x.atom(name))?;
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
        available(
            available(c.xfixes_select_selection_input(
                window,
                selection,
                SelectionEventMask::SET_SELECTION_OWNER
                    | SelectionEventMask::SELECTION_WINDOW_DESTROY
                    | SelectionEventMask::SELECTION_CLIENT_CLOSE,
            ))?
            .check(),
        )?;
        Ok(Self {
            targets: available(x.atom("TARGETS"))?,
            property: available(x.atom("_ELEGANT_CLIPBOARD_SELECTION"))?,
            incr: available(x.atom("INCR"))?,
            x,
            window,
            selection,
            changed: Cell::new(false),
            expires: Instant::now() + TRANSFER_TIMEOUT,
        })
    }

    pub(crate) fn restart_timeout(&mut self) {
        self.expires = Instant::now() + TRANSFER_TIMEOUT;
    }

    pub(crate) fn focus(&self, target: (isize, u32)) -> Result<Window, TranslationError> {
        if self.x.foreground().ok() != Some(target) {
            return Err(SelectionChanged);
        }
        let c = &self.x.connection;
        let focus = available(available(c.get_input_focus())?.reply())?.focus;
        let mut ancestor = focus;
        for _ in 0..128 {
            if ancestor == target.0 as Window {
                return Ok(focus);
            }
            if ancestor <= 1 || ancestor == self.x.root {
                break;
            }
            ancestor = available(available(c.query_tree(ancestor))?.reply())?.parent;
        }
        Err(SelectionChanged)
    }

    pub(crate) fn owner(&self) -> Result<Window, TranslationError> {
        let cookie = available(self.x.connection.get_selection_owner(self.selection))?;
        Ok(available(cookie.reply())?.owner)
    }

    pub(crate) fn active_client(
        &self,
        target: (isize, u32),
        focus: Window,
    ) -> Result<Client, TranslationError> {
        let c = &self.x.connection;
        let version = available(available(c.res_query_version(1, 2))?.reply())?;
        if (version.server_major, version.server_minor) < (1, 2) {
            return Err(SelectionUnavailable);
        }
        let clients = available(available(c.res_query_clients())?.reply())?.clients;
        let client = clients
            .into_iter()
            .find(|client| owns(client, &[focus, target.0 as Window]))
            .ok_or(SelectionChanged)?;
        // _NET_WM_PID is supplied by the client. Ask XRes to attest the local PID.
        let ids = available(
            available(c.res_query_client_ids(&[ClientIdSpec {
                client: target.0 as Window,
                mask: ClientIdMask::LOCAL_CLIENT_PID,
            }]))?
            .reply(),
        )?
        .ids;
        if !ids
            .iter()
            .any(|id| id.spec.mask == ClientIdMask::LOCAL_CLIENT_PID && id.value == [target.1])
        {
            return Err(SelectionUnavailable);
        }
        Ok(client)
    }

    pub(crate) fn stable(&self, owner: Window) -> Result<(), TranslationError> {
        if self.changed.get() || self.owner()? != owner {
            return Err(SelectionChanged);
        }
        // The owner reply orders even same-window reselections before it.
        let deadline = Instant::now() + TRANSFER_TIMEOUT;
        while let Some(event) = available(self.x.connection.poll_for_event())? {
            self.check_event(&event)?;
            if Instant::now() >= deadline {
                return Err(SelectionUnavailable);
            }
        }
        Ok(())
    }

    fn check_event(&self, event: &Event) -> Result<(), TranslationError> {
        if matches!(event, Event::XfixesSelectionNotify(_)) {
            // Remember a change consumed during a failed read so a later
            // same-window copy cannot be overwritten during restoration.
            self.changed.set(true);
            return Err(SelectionChanged);
        }
        Ok(())
    }

    pub(crate) fn timestamp(&self) -> Result<Timestamp, TranslationError> {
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

    pub(crate) fn formats(&self, time: Timestamp) -> Result<Vec<(Atom, String)>, TranslationError> {
        let reply = self.convert(time, self.targets, MAX_TARGETS * 4)?;
        if reply.type_ != Atom::from(AtomEnum::ATOM) || reply.bytes_after != 0 {
            return Err(SelectionUnavailable);
        }
        let mut formats = Vec::new();
        for atom in reply.value32().ok_or(SelectionUnavailable)? {
            let cookie = available(self.x.connection.get_atom_name(atom))?;
            let name = available(String::from_utf8(available(cookie.reply())?.name))?;
            if PRIVATE_FORMATS.contains(&name.as_str()) {
                return Err(NoText);
            }
            if name == "CanIncludeInClipboardHistory" {
                let flag = self.convert(time, atom, 4).map_err(|_| NoText)?;
                if flag.bytes_after != 0
                    || flag.type_ == self.incr
                    || flag.value != 1u32.to_le_bytes()
                {
                    return Err(NoText);
                }
            }
            formats.push((atom, name));
        }
        Ok(formats)
    }

    pub(crate) fn text(&self) -> Result<String, TranslationError> {
        let time = self.timestamp()?;
        let formats = self.formats(time)?;
        let (target, _) = formats
            .iter()
            .filter_map(|(atom, name)| text_priority(name).map(|priority| (*atom, priority)))
            .min_by_key(|(_, priority)| *priority)
            .ok_or(SelectionUnavailable)?;
        let first = self.convert(time, target, MAX_TRANSLATION_BYTES)?;
        let utf8 = available(self.x.atom("UTF8_STRING"))?;
        let bytes = if first.type_ == self.incr {
            self.read_incremental(first, target, utf8)?
        } else {
            text_bytes(first, target, utf8, MAX_TRANSLATION_BYTES)?
        };
        available(String::from_utf8(bytes))
    }

    pub(crate) fn convert(
        &self,
        time: Timestamp,
        target: Atom,
        limit: usize,
    ) -> Result<GetPropertyReply, TranslationError> {
        if Instant::now() >= self.expires {
            return Err(SelectionUnavailable);
        }
        let c = &self.x.connection;
        available(
            available(c.convert_selection(
                self.window,
                self.selection,
                target,
                self.property,
                time,
            ))?
            .check(),
        )?;
        loop {
            if let Event::SelectionNotify(event) = self.wait_event()?
                && event.requestor == self.window
                && event.selection == self.selection
                && event.target == target
                && event.time == time
            {
                if event.property != self.property {
                    return Err(SelectionUnavailable);
                }
                return self.read_property(limit);
            }
        }
    }

    fn read_incremental(
        &self,
        header: GetPropertyReply,
        target: Atom,
        utf8: Atom,
    ) -> Result<Vec<u8>, TranslationError> {
        // INCR's size is only a lower bound. Never allocate based on it.
        let size = header
            .value32()
            .filter(|_| header.value_len == 1 && header.bytes_after == 0)
            .and_then(|mut sizes| sizes.next())
            .ok_or(SelectionUnavailable)?;
        if size as usize > MAX_TRANSLATION_BYTES {
            return Err(TOO_LONG);
        }
        let mut bytes = Vec::new();
        loop {
            self.wait_property()?;
            let remaining = MAX_TRANSLATION_BYTES - bytes.len();
            let chunk = text_bytes(self.read_property(remaining)?, target, utf8, remaining)?;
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
        // Deleting our requestor property acknowledges an INCR chunk.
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

    fn wait_event(&self) -> Result<Event, TranslationError> {
        loop {
            if Instant::now() >= self.expires {
                return Err(SelectionUnavailable);
            }
            if let Some(event) = available(self.x.connection.poll_for_event())? {
                self.check_event(&event)?;
                return Ok(event);
            }
            thread::sleep(Duration::from_millis(3));
        }
    }
}

pub(crate) fn owns(client: &Client, windows: &[Window]) -> bool {
    windows
        .iter()
        .all(|&window| window != NONE && window & !client.resource_mask == client.resource_base)
}

fn text_priority(name: &str) -> Option<u8> {
    if name == "UTF8_STRING" {
        Some(0)
    } else if name.eq_ignore_ascii_case("text/plain;charset=utf-8") {
        Some(1)
    } else if name == "text/plain" {
        Some(2)
    } else {
        None
    }
}

fn text_bytes(
    reply: GetPropertyReply,
    target: Atom,
    utf8: Atom,
    limit: usize,
) -> Result<Vec<u8>, TranslationError> {
    if ![target, utf8].contains(&reply.type_) || reply.format != 8 {
        return Err(SelectionUnavailable);
    }
    if reply.bytes_after != 0 || reply.value.len() > limit {
        return Err(TOO_LONG);
    }
    Ok(reply.value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_owner_can_use_a_helper_window_of_the_focused_x_client() {
        let client = Client {
            resource_base: 0x400000,
            resource_mask: 0x1fffff,
        };
        assert!(owns(&client, &[0x400010, 0x400011, 0x400012]));
        assert!(!owns(&client, &[0x600010, 0x400011, 0x400012]));
        assert!(!owns(&client, &[0x400010, 0x600011, 0x400012]));
        assert!(!owns(&client, &[NONE]));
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
        assert_eq!(text_bytes(property, utf8, utf8, 4), Err(TOO_LONG));
    }
}
