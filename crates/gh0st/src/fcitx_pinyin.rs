//! Fcitx5's session-bus frontend for clients that draw their own input panel.

use gh0st_core::{
    config::{self, Config},
    input_methods::InputMethod,
    keys::{self, Key, State, code},
    rt,
};
use gh0st_dbus::{Conn, Kind, Message, Ty, Value, bus};
use gh0st_ui::ime::{Ime, Input, PinyinScheme};
use std::collections::HashMap;

const NAME: &str = "org.fcitx.Fcitx5";
const FRONTEND: &str = "org.fcitx.Fcitx.InputMethod1";
const CONTEXT: &str = "org.fcitx.Fcitx.InputContext1";
const PORTAL: &str = "/org/freedesktop/portal/inputmethod";
const MAX_CONTEXTS: usize = 64;
const CLIENT_PANEL: u64 = 1 << 39;
// Password, email, digit, URL, dialable, number, sensitive, disable.
const DIRECT_ONLY: u64 =
    (1 << 3) | (1 << 7) | (1 << 8) | (1 << 12) | (1 << 13) | (1 << 14) | (1 << 36) | (1 << 40);

struct Context {
    owner: String,
    ime: Ime,
    cap: u64,
    focused: bool,
    allowed: bool,
    toggle_down: bool,
}

impl Context {
    fn accepts_text(&self) -> bool {
        self.focused && self.allowed && self.cap & (CLIENT_PANEL | DIRECT_ONLY) == CLIENT_PANEL
    }

    fn signal(&self, path: &str, name: &str) -> Message {
        let mut signal = Message::signal(path, CONTEXT, name);
        signal.destination = Some(self.owner.clone());
        signal
    }

    fn current(&self, path: &str) -> Message {
        let (display, name, language) = if self.accepts_text() && self.ime.enabled() {
            let cfg = Config::load(&config::default_path());
            let zh = cfg.get_str(config::key::LANGUAGE) == Some("zh-CN");
            (if zh { "拼音" } else { "Pinyin" }, "pinyin", "zh_CN")
        } else {
            ("ABC", "keyboard-us", "en_US")
        };
        self.signal(path, "CurrentIM")
            .arg(Value::str(display))
            .arg(Value::str(name))
            .arg(Value::str(language))
    }

    fn panel(&self, path: &str) -> Message {
        let (preedit, _) = self.ime.composition();
        let (page, _, prev, next) = self.ime.candidate_page();
        let segment =
            (!preedit.is_empty()).then(|| Value::Struct(vec![Value::str(preedit), Value::I32(0)]));
        self.signal(path, "UpdateClientSideUI")
            .arg(Value::Array(
                Ty::Struct(vec![Ty::Str, Ty::I32]),
                segment.into_iter().collect(),
            ))
            .arg(Value::I32(preedit.len() as i32))
            .arg(Value::Array(Ty::Struct(vec![Ty::Str, Ty::I32]), vec![]))
            .arg(Value::Array(Ty::Struct(vec![Ty::Str, Ty::I32]), vec![]))
            .arg(Value::Array(
                Ty::Struct(vec![Ty::Str, Ty::Str]),
                page.iter()
                    .enumerate()
                    .map(|(i, word)| {
                        Value::Struct(vec![Value::str(format!("{}.", i + 1)), Value::str(word)])
                    })
                    .collect(),
            ))
            .arg(Value::I32(if page.is_empty() { -1 } else { 0 }))
            .arg(Value::I32(0))
            .arg(Value::Bool(prev))
            .arg(Value::Bool(next))
    }

    fn key(
        &mut self,
        call: &Message,
        path: &str,
        sym: u32,
        mods: u32,
        release: bool,
    ) -> (Message, Vec<Message>) {
        let toggle = sym == 0x20 && mods & 0x0d == 4;
        if sym == 0x20 && release {
            self.toggle_down = false;
        }
        if !self.accepts_text() || release {
            return (Message::reply(call).arg(Value::Bool(false)), vec![]);
        }
        let before = self.ime.enabled();
        let was_composing = self.ime.composing();
        let key = xkb_key(sym, mods);
        let result = if toggle && self.toggle_down {
            Input::Handled
        } else {
            self.toggle_down |= toggle;
            self.ime.key(&key, None)
        };
        let handled = !matches!(result, Input::Pass | Input::Unavailable);
        let mut signals = Vec::new();
        if let Input::Commit(text) = result {
            signals.push(self.signal(path, "CommitString").arg(Value::str(text)));
        }
        if before != self.ime.enabled() {
            signals.push(self.current(path));
        }
        if was_composing || self.ime.composing() {
            signals.push(self.panel(path));
        }
        (Message::reply(call).arg(Value::Bool(handled)), signals)
    }
}

fn xkb_key(sym: u32, mods: u32) -> Key {
    let ch = char::from_u32(sym).filter(|v| v.is_ascii_graphic());
    let code = match sym {
        0x20 => code::SPACE,
        0xff08 => code::BACKSPACE,
        0xff09 => code::TAB,
        0xff0d | 0xff8d => code::ENTER,
        0xff1b => code::ESC,
        0xff51 => code::LEFT,
        0xff53 => code::RIGHT,
        0xff55 => code::PAGEUP,
        0xff56 => code::PAGEDOWN,
        _ => ch
            .and_then(|c| keys::code_for_char(c.to_ascii_lowercase()))
            .unwrap_or(0),
    };
    Key {
        code,
        state: State::Press,
        ch: ch.filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '\''),
        text: ch,
        shift: mods & 1 != 0,
        ctrl: mods & 4 != 0,
        alt: mods & (8 | (1 << 26)) != 0,
        fn_: false,
    }
}

#[derive(Default)]
struct Service {
    next_id: u64,
    contexts: HashMap<String, Context>,
}

impl Service {
    fn dispatch(&mut self, call: &Message) -> (Message, Vec<Message>) {
        let error = |name, text| (Message::error(call, name, text), Vec::new());
        let (Some(sender), Some(path)) = (call.sender.as_deref(), call.path.as_deref()) else {
            return error(bus::err::INVALID_ARGS, "missing message headers");
        };
        if call.is(FRONTEND, "CreateInputContext") && path == PORTAL {
            if call.signature() != "a(ss)" {
                return error(bus::err::INVALID_ARGS, "expected input context options");
            }
            if self.contexts.len() >= MAX_CONTEXTS {
                return error(bus::err::LIMITS, "too many input contexts");
            }
            self.next_id = self.next_id.wrapping_add(1);
            let id = self.next_id;
            let path = format!("{PORTAL}/gh0st_{id}");
            self.contexts.insert(
                path.clone(),
                Context {
                    owner: sender.to_owned(),
                    ime: Ime::default(),
                    cap: 0,
                    focused: false,
                    allowed: false,
                    toggle_down: false,
                },
            );
            let mut identifier = vec![0; 16];
            identifier[..8].copy_from_slice(&id.to_le_bytes());
            return (
                Message::reply(call)
                    .arg(Value::path(path))
                    .arg(Value::Bytes(identifier)),
                vec![],
            );
        }
        let Some(ctx) = self.contexts.get_mut(path) else {
            return error(bus::err::UNKNOWN_OBJECT, "no such input context");
        };
        if ctx.owner != sender {
            return error(
                bus::err::ACCESS_DENIED,
                "input context belongs to another connection",
            );
        }
        if call.interface.as_deref() != Some(CONTEXT) {
            return error(bus::err::UNKNOWN_INTERFACE, "unknown input interface");
        }

        let mut signals = Vec::new();
        match (call.member.as_deref(), call.body.as_slice()) {
            (
                Some("ProcessKeyEvent"),
                [
                    Value::U32(sym),
                    Value::U32(_),
                    Value::U32(mods),
                    Value::Bool(release),
                    Value::U32(_),
                ],
            ) => {
                return ctx.key(call, path, *sym, *mods, *release);
            }
            (Some("SetCapability"), [Value::U64(cap)]) => {
                let was_accepting = ctx.accepts_text();
                ctx.cap = *cap;
                if !ctx.accepts_text() {
                    ctx.ime.clear();
                    signals.push(ctx.panel(path));
                }
                if was_accepting != ctx.accepts_text() {
                    signals.push(ctx.current(path));
                }
            }
            (Some("FocusIn"), []) => {
                let cfg = Config::load(&config::default_path());
                ctx.allowed = InputMethod::ChinesePinyin.enabled(&cfg);
                ctx.ime.set_scheme(PinyinScheme::of(&cfg));
                ctx.focused = true;
                signals.push(ctx.current(path));
            }
            (Some("FocusOut" | "Reset"), []) => {
                ctx.focused &= call.member.as_deref() != Some("FocusOut");
                ctx.toggle_down = false;
                ctx.ime.clear();
                signals.push(ctx.panel(path));
            }
            (Some("SelectCandidate"), [Value::I32(i)]) => {
                if ctx.accepts_text() {
                    let (page, start, _, _) = ctx.ime.candidate_page();
                    if (0..page.len() as i32).contains(i)
                        && let Some(text) = ctx.ime.select(start + *i as usize)
                    {
                        signals.push(ctx.signal(path, "CommitString").arg(Value::str(text)));
                        signals.push(ctx.panel(path));
                    }
                }
            }
            (Some("PrevPage" | "NextPage"), []) => {
                if ctx.accepts_text() {
                    let sym = if call.member.as_deref() == Some("PrevPage") {
                        0xff55
                    } else {
                        0xff56
                    };
                    ctx.ime.key(&xkb_key(sym, 0), None);
                    signals.push(ctx.panel(path));
                }
            }
            (
                Some("SetCursorRect"),
                [Value::I32(_), Value::I32(_), Value::I32(_), Value::I32(_)],
            ) => {}
            (Some("DestroyIC"), []) => {
                self.contexts.remove(path);
            }
            _ => {
                return error(
                    bus::err::UNKNOWN_METHOD,
                    "method not supported by this input frontend",
                );
            }
        }
        (Message::reply(call), signals)
    }
}

fn serve() -> gh0st_dbus::Result<()> {
    let mut conn = Conn::session()?;
    if !bus::own(&mut conn, NAME)? {
        // An installed Fcitx instance keeps its existing clients.
        return Ok(());
    }
    bus::add_match(
        &mut conn,
        "type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',arg2=''",
    )?;
    let mut service = Service::default();
    loop {
        // The call that subscribed to bus signals may have buffered work.
        // Drain it before waiting for the socket again.
        while let Some(call) = conn.recv()? {
            if call.kind == Kind::Call {
                let (reply, signals) = service.dispatch(&call);
                for signal in signals {
                    conn.send(signal)?;
                }
                if !call.no_reply() {
                    conn.send(reply)?;
                }
            } else if call.kind == Kind::Signal
                && call.sender.as_deref() == Some(bus::NAME)
                && call.is(bus::NAME, "NameOwnerChanged")
                && let [Value::Str(name), _, Value::Str(new)] = call.body.as_slice()
                && name.starts_with(':')
                && new.is_empty()
            {
                service.contexts.retain(|_, ctx| &ctx.owner != name);
            }
        }
        conn.flush()?;
        if conn.closed() {
            return Ok(());
        }
        let mut fds = [rt::pollfd_rw(conn.fd(), true, conn.wants_write())];
        rt::wait(&mut fds, None)?;
        if rt::readable(&fds[0]) {
            conn.fill()?;
        }
    }
}

pub fn main() -> i32 {
    match serve() {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("gh0st fcitx-pinyin: {error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(owner: &str, path: &str, interface: &str, member: &str) -> Message {
        let mut call = Message::call(NAME, path, interface, member);
        call.sender = Some(owner.to_owned());
        call.serial = 1;
        call
    }

    #[test]
    fn input_contexts_and_panel_signals_belong_to_their_own_connection() {
        let mut service = Service::default();
        let create = call(":1.2", PORTAL, FRONTEND, "CreateInputContext")
            .arg(Value::Array(Ty::Struct(vec![Ty::Str, Ty::Str]), vec![]));
        let (reply, _) = service.dispatch(&create);
        assert_eq!(reply.signature(), "oay");
        let path = reply.body[0].as_str().unwrap();
        let forged = call(":1.3", path, CONTEXT, "DestroyIC");
        let (reply, _) = service.dispatch(&forged);
        assert_eq!(reply.error_name.as_deref(), Some(bus::err::ACCESS_DENIED));
        let (_, signals) = service.dispatch(&call(":1.2", path, CONTEXT, "Reset"));
        assert_eq!(signals[0].destination.as_deref(), Some(":1.2"));
        assert_eq!(signals[0].signature(), "a(si)ia(si)a(si)a(ss)iibb");
    }

    #[test]
    fn password_and_unfocused_contexts_leave_the_shortcut_as_direct_input() {
        let path = "/inputcontext/1";
        let mut ctx = Context {
            owner: ":1.2".into(),
            ime: Ime::default(),
            cap: CLIENT_PANEL | (1 << 3),
            focused: true,
            allowed: true,
            toggle_down: false,
        };
        let call = call(":1.2", path, CONTEXT, "ProcessKeyEvent");
        for (cap, focused) in [(ctx.cap, true), (CLIENT_PANEL, false), (0, true)] {
            ctx.cap = cap;
            ctx.focused = focused;
            let (reply, signals) = ctx.key(&call, path, 0x20, 4, false);
            assert_eq!(reply.body, [Value::Bool(false)]);
            assert!(signals.is_empty());
        }
    }
}
