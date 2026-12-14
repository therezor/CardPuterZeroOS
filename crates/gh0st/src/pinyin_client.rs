//! CPY1 as used by Store apps with their own candidate panel.
//! One socket-activated process owns one composition session.

use gh0st_core::{
    config::{self, Config},
    input_methods::InputMethod,
    keys::{self, Key, State, code},
};
use gh0st_ui::ime::{Ime, Input, PinyinScheme};
use std::io;

const MAGIC: u32 = 0x43505931;
const REQUEST: usize = 24;
const REPLY: usize = 0x784;
const PAGE: usize = 3;
const PREEDIT: usize = 256;
const CANDIDATE: usize = 160;
const COMMIT: usize = 1024;

const KEY: u32 = 1;
const RESET: u32 = 2;
const STATUS: u32 = 3;
const PING: u32 = 4;

struct Session {
    ime: Ime,
    page: usize,
    highlight: usize,
}

impl Session {
    fn new(scheme: PinyinScheme) -> Self {
        let mut ime = Ime::default();
        ime.set_scheme(scheme);
        ime.key(
            &Key {
                ctrl: true,
                ..press(code::SPACE, None)
            },
            None,
        );
        Self {
            ime,
            page: 0,
            highlight: 0,
        }
    }

    fn first_page(&mut self) {
        self.page = 0;
        self.highlight = 0;
    }

    fn select(&mut self, index: usize) -> String {
        if let Some(text) = self.ime.select(self.page * PAGE + index) {
            self.first_page();
            text
        } else {
            String::new()
        }
    }

    fn edit(&mut self, code: u16, ch: Option<char>) -> String {
        let result = self.ime.key(&press(code, ch), None);
        self.first_page();
        match result {
            Input::Commit(text) => text,
            Input::Pass => ch.map(String::from).unwrap_or_default(),
            _ => String::new(),
        }
    }

    fn key(&mut self, sym: u32) -> String {
        let composing = self.ime.composing();
        let total = self.ime.composition().1.len();
        let visible = total.saturating_sub(self.page * PAGE).min(PAGE);
        match sym {
            0xff08 => self.edit(code::BACKSPACE, None),
            0xff1b => self.edit(code::ESC, None),
            0xff51 | 0xff53 => String::new(), // Left and Right are handled by the app.
            0xff52 | 0xff54 => {
                if visible != 0 {
                    self.highlight = if sym == 0xff52 {
                        (self.highlight + visible - 1) % visible
                    } else {
                        (self.highlight + 1) % visible
                    };
                }
                String::new()
            }
            0xff55 | 0xff56 => {
                if sym == 0xff55 {
                    self.page = self.page.saturating_sub(1);
                } else if (self.page + 1) * PAGE < total {
                    self.page += 1;
                }
                self.highlight = 0;
                String::new()
            }
            0x20 | 0xff0d if composing => {
                if visible == 0 {
                    self.edit(code::ENTER, None)
                } else {
                    self.select(self.highlight)
                }
            }
            0x20 | 0xff0d => String::new(), // The app owns idle space and Enter.
            0x31..=0x33 if composing => self.select((sym - 0x31) as usize),
            _ => {
                let Some(ch) = char::from_u32(sym).filter(|ch| !ch.is_control()) else {
                    return String::new();
                };
                let ch = ch.to_ascii_lowercase();
                if (ch.is_ascii_lowercase() || ch == '\'')
                    && let Some(code) = keys::code_for_char(ch)
                {
                    return self.edit(code, Some(ch));
                }
                // Do not interpret arbitrary X11 keysyms as text. ASCII
                // punctuation selects the current word before it is typed.
                if !(33..127).contains(&sym) {
                    return String::new();
                }
                let mut commit = if composing {
                    if visible == 0 {
                        self.edit(code::ENTER, None)
                    } else {
                        self.select(self.highlight)
                    }
                } else {
                    String::new()
                };
                commit.push(ch);
                commit
            }
        }
    }

    fn reply(&mut self, bytes: &[u8]) -> Option<[u8; REPLY]> {
        if bytes.len() != REQUEST || word(bytes, 0) != MAGIC {
            return None;
        }
        let commit = match word(bytes, 8) {
            KEY => self.key(word(bytes, 12)),
            RESET => {
                self.ime.clear();
                self.first_page();
                String::new()
            }
            STATUS | PING => String::new(),
            _ => return None,
        };
        let (spelling, candidates) = self.ime.composition();
        let row = &candidates[(self.page * PAGE).min(candidates.len())..];
        let mut out = [0; REPLY];
        write_word(&mut out, 0, MAGIC);
        write_word(&mut out, 4, word(bytes, 4));
        write_word(&mut out, 8, 1);
        write_word(&mut out, 12, u32::from(self.ime.composing()));
        write_word(&mut out, 16, row.len().min(PAGE) as u32);
        write_word(&mut out, 20, self.page as u32);
        write_word(&mut out, 24, self.highlight as u32);
        let n = write_text(&mut out[36..36 + PREEDIT], spelling);
        write_word(&mut out, 32, n as u32);
        let start = 36 + PREEDIT;
        let (cells, _) = out[start..start + PAGE * CANDIDATE].as_chunks_mut::<CANDIDATE>();
        for (cell, candidate) in cells.iter_mut().zip(row) {
            write_text(cell, candidate);
        }
        let start = start + PAGE * CANDIDATE;
        write_text(&mut out[start..start + COMMIT], &commit);
        Some(out)
    }
}

fn press(code: u16, ch: Option<char>) -> Key {
    Key {
        code,
        state: State::Press,
        ch,
        text: ch,
        shift: false,
        ctrl: false,
        alt: false,
        fn_: false,
    }
}

fn word(data: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(data[off..off + 4].try_into().unwrap())
}

fn write_word(data: &mut [u8], off: usize, word: u32) {
    data[off..off + 4].copy_from_slice(&word.to_le_bytes());
}

fn write_text(out: &mut [u8], text: &str) -> usize {
    let n = text.floor_char_boundary(text.len().min(out.len() - 1));
    out[..n].copy_from_slice(&text.as_bytes()[..n]);
    n
}

fn serve() -> io::Result<()> {
    let socket = libc::STDIN_FILENO;
    let mut kind: libc::c_int = 0;
    let mut len = std::mem::size_of_val(&kind) as libc::socklen_t;
    // SAFETY: kind and len are writable for their indicated lengths.
    if unsafe {
        libc::getsockopt(
            socket,
            libc::SOL_SOCKET,
            libc::SO_TYPE,
            (&mut kind as *mut libc::c_int).cast(),
            &mut len,
        )
    } != 0
        || kind != libc::SOCK_SEQPACKET
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected CPY1 socket",
        ));
    }
    let config = Config::load(&config::default_path());
    if !InputMethod::ChinesePinyin.enabled(&config) {
        return Ok(());
    }
    let mut session = Session::new(PinyinScheme::of(&config));
    let mut bytes = [0; REQUEST];
    loop {
        // SAFETY: bytes is writable and its length is passed to recv.
        let len = unsafe {
            libc::recv(
                socket,
                bytes.as_mut_ptr().cast(),
                bytes.len(),
                libc::MSG_TRUNC,
            )
        };
        if len == 0 {
            return Ok(());
        }
        if len < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        if len != REQUEST as isize {
            continue;
        }
        if let Some(reply) = session.reply(&bytes) {
            #[cfg(target_os = "linux")]
            let flags = libc::MSG_NOSIGNAL;
            #[cfg(not(target_os = "linux"))]
            let flags = 0;
            // SAFETY: reply is readable for the duration of send.
            if unsafe { libc::send(socket, reply.as_ptr().cast(), reply.len(), flags) }
                != REPLY as isize
            {
                return Err(io::Error::last_os_error());
            }
        }
    }
}

pub fn main() -> i32 {
    match serve() {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("gh0st pinyin-client: {error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_keep_the_wire_layout_and_ignore_invalid_frames() {
        let mut session = Session::new(PinyinScheme::Full);
        let mut packet = [0; REQUEST];
        assert!(session.reply(&packet).is_none());
        write_word(&mut packet, 0, MAGIC);
        write_word(&mut packet, 4, 42);
        write_word(&mut packet, 8, PING);
        assert!(session.reply(&packet[..20]).is_none());
        let reply = session.reply(&packet).unwrap();
        assert_eq!(word(&reply, 0), MAGIC);
        assert_eq!(word(&reply, 4), 42);
        assert_eq!(word(&reply, 8), 1);
        assert_eq!(word(&reply, 12), 0);
        assert_eq!(reply.len(), 1924);
        write_word(&mut packet, 8, 99);
        assert!(session.reply(&packet).is_none());
    }

    #[test]
    fn fixed_width_text_never_splits_utf8() {
        let mut cell = [0; 6];
        assert_eq!(write_text(&mut cell, "你好"), 3);
        assert_eq!(&cell[..3], "你".as_bytes());
        assert_eq!(cell[3], 0);
    }
}
