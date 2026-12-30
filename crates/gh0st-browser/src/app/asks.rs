//! What a page asks for, in the system's own dialogs: its messages and
//! questions, its lists, the files it wants and the ones it sends.

use super::logins::Login;
use super::{Browser, DOWNLOADS, PICKED};
use crate::proto::{AskKind, Cmd, Got};
use gh0st_app::prelude::*;
use gh0st_app::{Pick, PickSpec};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

pub(super) const ASK: u32 = 100;
const SECRET: u32 = 101;
/// More options than this and the list is no list any more.
const ITEMS_MAX: u32 = 500;
const NAME_MAX: usize = 100;

pub(super) struct Ask {
    pub id: u32,
    pub kind: AskKind,
    pub host: String,
    pub text: String,
    pub value: String,
}

struct Choice {
    id: u32,
    left: u32,
    items: Vec<(u32, String)>,
    now: Option<usize>,
}

/// The app that plays files.
const MEDIA: &str = "media.desktop";

struct Save {
    id: u32,
    path: PathBuf,
    /// Media opens it once it is here.
    media: bool,
}

#[derive(Default)]
pub(super) struct Asks {
    /// The one in the dialog is first.
    all: VecDeque<Ask>,
    /// A login's name, while its password is asked for.
    user: String,
    choice: Option<Choice>,
    /// The page waits for files: its question, and who picks them.
    upload: Option<(u32, Pick)>,
    /// Being copied to where the helper sees them.
    copying: Option<(u32, Job, Vec<PathBuf>)>,
    saves: Vec<Save>,
    /// The next file asked about is one Media is to open.
    pub for_media: bool,
    /// How far the newest one is, for the top bar.
    part: String,
}

/// A name a site gives a file, safe to save under.
fn file_name(given: &str) -> String {
    let last = given.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = last
        .chars()
        .filter(|c| !c.is_control())
        .take(NAME_MAX)
        .collect();
    let clean = clean.trim().trim_start_matches('.');
    if clean.is_empty() {
        "download".into()
    } else {
        clean.into()
    }
}

/// `name` in `dir`, or `name (1)` when that is there already.
fn free_path(dir: &Path, name: &str) -> PathBuf {
    let name = file_name(name);
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.clone(), String::new()),
    };
    let mut to = dir.join(&name);
    let mut n = 1;
    while to.symlink_metadata().is_ok() {
        to = dir.join(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    to
}

impl Asks {
    /// How far the newest download is, while one runs.
    pub fn saving(&self) -> Option<&str> {
        (!self.saves.is_empty()).then_some(&self.part)
    }

    /// A list whose picker is open, or was left.
    pub fn listing(&self) -> bool {
        self.choice.as_ref().is_some_and(|c| c.left == 0)
    }

    /// The page or the helper is gone, and its questions with it.
    pub fn forget(&mut self) {
        *self = Asks {
            saves: std::mem::take(&mut self.saves),
            part: std::mem::take(&mut self.part),
            ..Asks::default()
        };
    }
}

impl Browser {
    pub(super) fn asked(&mut self, ask: Ask, cx: &mut Cx) {
        self.asks.all.push_back(ask);
        self.show_ask(cx);
    }

    /// The next question, once no other dialog is open.
    pub(super) fn show_ask(&mut self, cx: &mut Cx) {
        if cx.asking() {
            return;
        }
        // A login the keyring has is answered unasked, once.
        if let Some(a) = self.asks.all.front()
            && a.kind == AskKind::Login
            && a.value == "https"
        {
            let (id, host) = (a.id, a.host.clone());
            if let Some((text, secret)) = self.known_login(&host) {
                self.asks.user = text.clone();
                self.asks.all.pop_front();
                self.send(Cmd::Answer {
                    id,
                    yes: true,
                    text,
                    secret,
                });
                return self.show_ask(cx);
            }
        }
        let Some(a) = self.asks.all.front() else {
            return;
        };
        let host = if a.host.is_empty() {
            "This page"
        } else {
            a.host.as_str()
        };
        let d = match a.kind {
            AskKind::Alert => Dialog::confirm(host, &a.text).no("close"),
            AskKind::Confirm => Dialog::confirm(host, &a.text),
            AskKind::Prompt => Dialog::text(host, "").value(&a.value).line(&a.text),
            AskKind::Leave => {
                Dialog::confirm("Leave this page?", "What you typed on it may be lost.")
                    .yes("leave")
                    .no("stay")
                    .danger()
            }
            AskKind::Login | AskKind::LoginAgain => {
                let d = Dialog::text(&format!("Sign in to {host}"), "Name")
                    .value(&self.asks.user)
                    .yes("next");
                if a.kind == AskKind::LoginAgain {
                    d.error("Wrong name or password")
                } else {
                    d.line(&a.text)
                }
            }
            AskKind::Save => {
                let size = a.value.parse::<u64>().unwrap_or(0);
                let line = if size > 0 {
                    format!("{} from {host}", gh0st_core::update::size_text(size))
                } else {
                    format!("From {host}")
                };
                Dialog::confirm(&format!("Save {}?", file_name(&a.text)), &line).yes("save")
            }
        };
        cx.ask(ASK, d);
    }

    /// Its dialog closed.
    pub(super) fn ask_answered(&mut self, id: u32, answer: Answer, cx: &mut Cx) {
        let Some(a) = self.asks.all.front() else {
            return;
        };
        let (yes, mut text) = match answer {
            Answer::Yes(t) => (true, t),
            _ => (false, String::new()),
        };
        let login = matches!(a.kind, AskKind::Login | AskKind::LoginAgain);
        if login && yes && id == ASK {
            let host = a.host.clone();
            self.asks.user = text;
            let who = format!("{} on {host}", self.asks.user);
            cx.ask(SECRET, Dialog::password("Password").line(&who));
            return;
        }
        let ask = a.id;
        if login && yes && a.value == "https" {
            let used = Login::new(&a.host, &self.asks.user, &text);
            self.login_used(used);
        }
        let Some(a) = self.asks.all.front() else {
            return;
        };
        let mut secret = String::new();
        if login {
            (text, secret) = (self.asks.user.clone(), text);
        }
        let media = a.kind == AskKind::Save && std::mem::take(&mut self.asks.for_media);
        if a.kind == AskKind::Save && yes {
            let dir = self.downloads();
            let _ = std::fs::create_dir_all(&dir);
            let to = free_path(&dir, &a.text);
            text = to.to_string_lossy().into_owned();
            self.asks.saves.push(Save {
                id: ask,
                path: to,
                media,
            });
            self.asks.part = "0%".into();
            self.show_bars(true);
        }
        self.send(Cmd::Answer {
            id: ask,
            yes,
            text,
            secret,
        });
        self.asks.all.pop_front();
        self.show_ask(cx);
        cx.redraw();
    }

    pub(super) fn choice(&mut self, id: u32, n: u32) {
        self.asks.choice = Some(Choice {
            id,
            left: n.min(ITEMS_MAX),
            items: Vec::new(),
            now: None,
        });
    }

    pub(super) fn item(&mut self, id: u32, n: u32, now: bool, text: String, cx: &mut Cx) {
        let Some(c) = self.asks.choice.as_mut().filter(|c| c.id == id) else {
            return;
        };
        if now {
            c.now = Some(c.items.len());
        }
        c.items.push((n, text));
        c.left = c.left.saturating_sub(1);
        if c.left == 0 {
            let labels: Vec<&str> = c.items.iter().map(|(_, t)| t.as_str()).collect();
            cx.choose(PICKED, "Choose one", &labels, c.now);
        }
    }

    /// An option was picked, or with none the list was left.
    pub(super) fn chosen(&mut self, i: Option<usize>) {
        if let Some(c) = self.asks.choice.take() {
            let item = i.and_then(|i| c.items.get(i)).map(|(n, _)| *n);
            self.send(Cmd::Pick { id: c.id, item });
        }
    }

    pub(super) fn unpick(&mut self, id: u32) {
        self.asks.choice.take_if(|c| c.id == id);
    }

    pub(super) fn upload(&mut self, id: u32, many: bool, types: Vec<String>, cx: &mut Cx) {
        let mut spec = PickSpec::open();
        spec.multiple = many;
        spec.accept = Some("send".into());
        let globs: Vec<String> = types
            .iter()
            .map(|t| match t.strip_prefix('.') {
                Some(e) => format!("*.{e}"),
                None => t.clone(),
            })
            .filter(|t| t != "*/*")
            .collect();
        if !globs.is_empty() {
            let globs: Vec<&str> = globs.iter().map(String::as_str).collect();
            spec = spec.filter("What it takes", &globs);
        }
        self.asks.upload = Some((id, cx.pick(spec)));
    }

    /// The files picked, copied to the one folder the helper sees: it never
    /// gets to the rest of the user's files.
    pub(super) fn files_picked(&mut self, pick: Pick, paths: Option<Vec<PathBuf>>, cx: &mut Cx) {
        let Some((id, _)) = self.asks.upload.take_if(|(_, p)| *p == pick) else {
            return;
        };
        let paths = paths.unwrap_or_default();
        let dir = self.uploads(cx).join(id.to_string());
        if paths.is_empty() || std::fs::create_dir_all(&dir).is_err() {
            self.send(Cmd::Files {
                id,
                paths: Vec::new(),
            });
            return;
        }
        let to: Vec<PathBuf> = paths
            .iter()
            .filter_map(|p| p.file_name())
            .map(|n| dir.join(n))
            .collect();
        let mut argv: Vec<String> = vec!["cp".into(), "--".into()];
        argv.extend(paths.iter().map(|p| p.to_string_lossy().into_owned()));
        argv.push(dir.to_string_lossy().into_owned());
        let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
        self.asks.copying = Some((id, cx.spawn(&argv), to));
        cx.busy("Adding files");
    }

    pub(super) fn copied(&mut self, job: Job, event: JobEvent, cx: &mut Cx) {
        let JobEvent::Done(code) = event else {
            return;
        };
        let Some((id, _, to)) = self.asks.copying.take_if(|(_, j, _)| *j == job) else {
            return;
        };
        cx.idle();
        let paths = if code == Some(0) {
            to.iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect()
        } else {
            cx.toast_tone(Tone::Critical, "The files can't be read");
            Vec::new()
        };
        self.send(Cmd::Files { id, paths });
    }

    pub(super) fn got(&mut self, id: u32, got: Got, cx: &mut Cx) {
        let Some(i) = self.asks.saves.iter().position(|s| s.id == id) else {
            return;
        };
        if let Got::Part(p) = got {
            self.asks.part = format!("{p}%");
            return;
        }
        let s = self.asks.saves.remove(i);
        if s.media && got == Got::Done && cx.in_front() {
            cx.open_with(MEDIA, &s.path);
            return;
        }
        let name = s.path.file_name().unwrap_or_default().to_string_lossy();
        let (tone, text) = if got == Got::Done {
            (Tone::Ok, format!("Saved {name}"))
        } else {
            (Tone::Critical, format!("Not saved: {name}"))
        };
        if cx.in_front() {
            cx.toast_tone(tone, &text);
        } else {
            cx.notify(&text);
        }
    }

    pub(super) fn stop_saving(&mut self) {
        for s in &self.asks.saves {
            self.send(Cmd::Cancel(s.id));
        }
    }

    pub(super) fn downloads(&self) -> PathBuf {
        match &self.dir {
            Some(d) => d.join(DOWNLOADS),
            None => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(DOWNLOADS),
        }
    }

    /// Where a page's files wait to be sent.
    fn uploads(&self, cx: &Cx) -> PathBuf {
        self.web_dir(cx).join("uploads")
    }

    pub(super) fn clear_uploads(&self, cx: &Cx) {
        let _ = std::fs::remove_dir_all(self.uploads(cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_cannot_choose_where_a_file_goes() {
        assert_eq!(file_name("../../.ssh/authorized_keys"), "authorized_keys");
        assert_eq!(file_name("..\\x\\.bashrc"), "bashrc");
        assert_eq!(file_name("a\nb\u{7}.pdf"), "ab.pdf");
        assert_eq!(file_name("/"), "download");
        assert_eq!(file_name("..."), "download");
        assert_eq!(file_name(&"x".repeat(900)).len(), NAME_MAX);
    }

    #[test]
    fn a_name_taken_gets_a_number() {
        let d = std::env::temp_dir().join(format!("gh0st-browser-free-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(free_path(&d, "a.tar.gz"), d.join("a.tar.gz"));
        std::fs::write(d.join("a.tar.gz"), "").unwrap();
        // A link that leads nowhere is there too.
        std::os::unix::fs::symlink("/nowhere", d.join("b")).unwrap();
        assert_eq!(free_path(&d, "a.tar.gz"), d.join("a.tar (1).gz"));
        assert_eq!(free_path(&d, "b"), d.join("b (1)"));
    }
}
