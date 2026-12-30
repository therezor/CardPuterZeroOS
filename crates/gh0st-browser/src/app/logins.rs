//! Passwords of sites, in the keyring. A field of a sign-in form opens
//! filled when the keyring has its login, and one typed is offered to it
//! once the page has taken it. Only over https, and never a private tab's.

use super::Browser;
use crate::address;
use crate::proto::FieldKind;
use gh0st_app::dbus::Value;
use gh0st_app::prelude::*;
use gh0st_app::secret::{Keyring, wipe};
use std::collections::HashSet;

pub(super) const KEEP: u32 = 102;
const SCHEMA: (&str, &str) = ("xdg:schema", "org.gh0st.Browser.Login");
const ITEM: &str = "org.freedesktop.Secret.Item";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

#[derive(PartialEq, Eq)]
pub(super) struct Login {
    site: String,
    user: String,
    secret: String,
}

impl Login {
    pub fn new(site: &str, user: &str, secret: &str) -> Login {
        Login {
            site: site.into(),
            user: user.into(),
            secret: secret.into(),
        }
    }
}

impl Drop for Login {
    fn drop(&mut self) {
        wipe(&mut std::mem::take(&mut self.secret).into_bytes());
    }
}

/// What waits for the keyring to open.
enum Then {
    Fill(u32),
    Keep(Login),
}

#[derive(Default)]
pub(super) struct Logins {
    /// Reached at the first sign-in form, not before.
    ring: Option<Keyring>,
    watch: Option<Watch>,
    wait: Option<(String, Then)>,
    /// Sites the user said no for, until the app ends.
    no: HashSet<String>,
    /// The last name typed, and its site: some ask the password a page on.
    name: Option<(String, String)>,
    /// Typed, and not yet offered to the keyring.
    typed: Option<Login>,
    /// The page has taken it.
    due: bool,
    /// From the keyring: it has this one.
    known: Option<Login>,
}

enum Found {
    Some(Login),
    Locked(Vec<String>),
    None,
}

impl Logins {
    pub fn over(ring: Keyring) -> Logins {
        Logins {
            ring: Some(ring),
            ..Logins::default()
        }
    }

    fn ring(&mut self) -> &mut Keyring {
        self.ring.get_or_insert_with(Keyring::connect)
    }

    /// The login of `site`, of `user` when it is known.
    fn find(&mut self, site: &str, user: &str) -> Found {
        let mut attrs = vec![SCHEMA, ("site", site)];
        if !user.is_empty() {
            attrs.push(("user", user));
        }
        let kr = self.ring();
        if !kr.present() {
            return Found::None;
        }
        let (open, shut) = match kr.search(&attrs) {
            Ok(r) => r,
            Err(e) if e.ends_with("IsLocked") => return Found::Locked(Vec::new()),
            Err(_) => return Found::None,
        };
        let Some(item) = open.first() else {
            return match shut.is_empty() {
                true => Found::None,
                false => Found::Locked(shut),
            };
        };
        let Some(secret) = kr.item_secret(item) else {
            return Found::Locked(vec![item.clone()]);
        };
        let args = vec![Value::str(ITEM), Value::str("Attributes")];
        let user = kr
            .call(item, PROPERTIES, "Get", args)
            .ok()
            .and_then(|b| b.first()?.inner().get("user")?.as_str().map(String::from))
            .unwrap_or_default();
        Found::Some(Login::new(site, &user, secret.as_str().unwrap_or("")))
    }

    fn store(&mut self, l: &Login) -> Result<(), String> {
        let label = match l.user.as_str() {
            "" => l.site.clone(),
            u => format!("{} ({u})", l.site),
        };
        let attrs = [SCHEMA, ("site", &l.site), ("user", &l.user)];
        self.ring().store(&label, &attrs, l.secret.as_bytes(), true)
    }
}

impl Browser {
    /// Asks the keyring to open, and what to do once it has.
    fn wait_for_ring(&mut self, items: &[String], then: Then, cx: &mut Cx) {
        match self.logins.ring().unlock(items) {
            Ok(None) => self.ring_open(then, cx),
            Ok(Some(p)) => match self.logins.ring().ended(&p) {
                Some(false) => self.ring_open(then, cx),
                Some(true) => {}
                None => {
                    self.logins.wait = Some((p, then));
                    if self.logins.watch.is_none()
                        && let Some(fd) = self.logins.ring().fd()
                    {
                        self.logins.watch = Some(cx.watch(fd));
                    }
                }
            },
            Err(e) => eprintln!("gh0st-browser: the keyring: {e}"),
        }
    }

    /// False for a watch that isn't the keyring's.
    pub(super) fn ring_said(&mut self, watch: Watch, cx: &mut Cx) -> bool {
        if self.logins.watch != Some(watch) {
            return false;
        }
        let path = self.logins.wait.as_ref().map(|(p, _)| p.clone());
        let Some(path) = path else {
            self.logins.ring().changed();
            return true;
        };
        if let Some(dismissed) = self.logins.ring().ended(&path)
            && let Some((_, then)) = self.logins.wait.take()
        {
            if !dismissed {
                self.ring_open(then, cx);
            } else if let Then::Fill(_) = then {
                // The user would rather type here.
                let site = address::host(&self.doc.url).to_string();
                self.logins.no.insert(site);
            }
        }
        true
    }

    fn ring_open(&mut self, then: Then, cx: &mut Cx) {
        match then {
            Then::Fill(id) => {
                if self.typing.as_ref().is_some_and(|t| t.field.id == id) {
                    self.fill(false, cx);
                }
            }
            Then::Keep(l) => self.keep_login(l, false, cx),
        }
    }

    /// The open field is ready: its login goes in, if the keyring has it
    /// and nothing is there. Only a password may ask to open the keyring.
    pub(super) fn fill(&mut self, may_ask: bool, cx: &mut Cx) {
        let Some(t) = self.typing.as_ref().filter(|_| self.doc.secure) else {
            return;
        };
        let Some(typed) = t.field.login.clone().filter(|_| t.text().is_empty()) else {
            return;
        };
        let id = t.field.id;
        let password = t.field.kind == FieldKind::Password;
        let site = address::host(&self.doc.url).to_string();
        let user = match &self.logins.name {
            Some((s, u)) if password && typed.is_empty() && *s == site => u.clone(),
            _ => typed,
        };
        match self.logins.find(&site, &user) {
            Found::Some(l) => {
                let Some(t) = &mut self.typing else {
                    return;
                };
                let text = if password { &l.secret } else { &l.user };
                if text.is_empty() {
                    return;
                }
                t.set(text);
                let set = t.sent();
                self.send(set);
                if password {
                    cx.toast("From your keyring");
                }
                self.logins.known = Some(l);
            }
            Found::Locked(items) if password && may_ask && !self.logins.no.contains(&site) => {
                self.wait_for_ring(&items, Then::Fill(id), cx);
            }
            _ => {}
        }
    }

    /// The open field closes: a name or a password may be in it.
    pub(super) fn typed_login(&mut self) {
        let Some(t) = self.typing.as_ref().filter(|_| self.doc.secure) else {
            return;
        };
        let (text, site) = (t.text(), address::host(&self.doc.url));
        if text.is_empty() {
            return;
        }
        match t.field.kind {
            FieldKind::Password => {
                let named = match &self.logins.name {
                    Some((s, u)) if s == site => u.as_str(),
                    _ => "",
                };
                let user = t.field.login.as_deref().filter(|u| !u.is_empty());
                let l = Login::new(site, user.unwrap_or(named), text);
                self.login_used(l);
            }
            FieldKind::Text | FieldKind::Email | FieldKind::Phone => {
                self.logins.name = Some((site.to_string(), text.to_string()));
            }
            _ => {}
        }
    }

    /// `l` went to its site, for [`offer_login`](Browser::offer_login).
    pub(super) fn login_used(&mut self, l: Login) {
        let private = self.tabs.now().private;
        self.logins.due = false;
        self.logins.typed = Some(l)
            .filter(|l| !private && !self.logins.no.contains(&l.site))
            .filter(|l| self.logins.known.as_ref() != Some(l));
    }

    /// A page came after a password went in: it can be kept.
    pub(super) fn offer_login(&mut self, came: bool, cx: &mut Cx) {
        self.logins.due |= came;
        if !self.logins.due || cx.asking() {
            return;
        }
        if !self.logins.ring.as_ref().is_none_or(Keyring::present) {
            self.logins.typed = None;
        }
        if let Some(l) = &self.logins.typed {
            let who = match l.user.as_str() {
                "" => l.site.clone(),
                u => format!("{u} on {}", l.site),
            };
            let d = Dialog::confirm("Keep this password?", &who);
            cx.ask(KEEP, d.yes("keep").no("no"));
        }
    }

    pub(super) fn login_answered(&mut self, yes: bool, cx: &mut Cx) {
        let Some(l) = self.logins.typed.take() else {
            return;
        };
        if yes {
            self.keep_login(l, true, cx);
        } else {
            self.logins.no.insert(l.site.clone());
        }
    }

    fn keep_login(&mut self, l: Login, may_ask: bool, cx: &mut Cx) {
        match self.logins.store(&l) {
            Ok(()) => {
                cx.toast_tone(Tone::Ok, "Kept in your keyring");
                self.logins.known = Some(l);
            }
            Err(e) if may_ask && e.ends_with("IsLocked") => {
                self.wait_for_ring(&[], Then::Keep(l), cx);
            }
            Err(e) => {
                eprintln!("gh0st-browser: the keyring: {e}");
                cx.toast_tone(Tone::Critical, "The keyring didn't keep it");
            }
        }
    }

    /// The answer to a site's own login, when the keyring has it open.
    pub(super) fn known_login(&mut self, site: &str) -> Option<(String, String)> {
        match self.logins.find(site, "") {
            Found::Some(l) => {
                let both = (l.user.clone(), l.secret.clone());
                self.logins.known = Some(l);
                Some(both)
            }
            _ => None,
        }
    }
}
