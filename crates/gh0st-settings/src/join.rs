//! Joining the network of a Wi-Fi QR code. The portal hands Settings the
//! code's text (`docs/portal.md`, OpenURI), whichever app read it.

use crate::model::net;
use crate::nm::{Nm, Store};
use gh0st_core::wifi_code::{Code, Security};

/// What the list says of the code's network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Here,
    Active,
    Away,
}

/// A code's network on its way in: the profiles saved for it before stay
/// until the new one works.
pub struct Joining {
    store: Box<dyn Store>,
    code: Option<Code>,
    /// The profiles the question said would go.
    old: Vec<String>,
    /// The one being tried, in memory until it works.
    new: Option<String>,
}

impl Joining {
    pub fn new(code: Code) -> Joining {
        Joining::with(code, Box::new(Nm))
    }

    pub fn with(code: Code, store: Box<dyn Store>) -> Joining {
        Joining {
            store,
            code: Some(code),
            old: Vec::new(),
            new: None,
        }
    }

    /// The title and the line that ask about the network.
    pub fn question(&mut self) -> (String, String) {
        let Some(code) = &self.code else {
            return Default::default();
        };
        // Trouble shows when it is added.
        self.old = self.store.known(&code.ssid).unwrap_or_default();
        let mut line = match code.security {
            Security::Open => "Open, not encrypted",
            Security::Wpa => "WPA2",
            Security::Sae => "WPA3",
        }
        .to_string();
        if code.hidden {
            line += ", hidden";
        }
        if !self.old.is_empty() {
            line += ", replaces the saved one";
        }
        let name = format!("\u{201c}{}\u{201d}", shown(&code.ssid));
        if name.chars().count() > TITLE {
            return ("Join this network?".into(), format!("{name}: {line}"));
        }
        (format!("Join {name}?"), line)
    }

    pub fn name(&self) -> String {
        self.code
            .as_ref()
            .map_or_else(String::new, |c| shown(&c.ssid))
    }

    pub fn hidden(&self) -> bool {
        self.code.as_ref().is_some_and(|c| c.hidden)
    }

    /// Reads nmcli's list. Many codes say WPA for a WPA3 network, and some
    /// the other way round: the security becomes what the network takes.
    pub fn looked(&mut self, list: &str) -> Look {
        let Some(code) = &mut self.code else {
            return Look::Away;
        };
        let Some(s) = net::seen(list, &code.ssid) else {
            return Look::Away;
        };
        // In use, so there is a saved one that works.
        if s.active {
            return Look::Active;
        }
        match code.security {
            Security::Wpa if s.wpa3_only => code.security = Security::Sae,
            Security::Sae if s.no_wpa3 && (8..=63).contains(&code.password.len()) => {
                code.security = Security::Wpa;
            }
            _ => {}
        }
        Look::Here
    }

    /// Adds the network to try it.
    pub fn add(&mut self) -> Result<(), String> {
        let code = self.code.as_ref().ok_or("The code is gone")?;
        self.new = Some(self.store.add(code, false)?);
        Ok(())
    }

    /// Saves the network untried. The ones saved before stay: nobody knows
    /// yet that this one works.
    pub fn save(&mut self) -> Result<(), String> {
        let code = self.code.as_ref().ok_or("The code is gone")?;
        self.store.add(code, true).map(|_| ())
    }

    /// The new profile, as nmcli takes it.
    pub fn path(&self) -> &str {
        self.new.as_deref().unwrap_or_default()
    }

    /// The new profile works: it is saved, and takes the place of the old
    /// ones. They stay if it can't be saved.
    pub fn done(&mut self) -> Result<(), String> {
        if let Some(path) = self.new.take() {
            self.store.keep(&path)?;
            for path in std::mem::take(&mut self.old) {
                // One left behind only fails to join after ours did.
                let _ = self.store.remove(&path);
            }
        }
        Ok(())
    }

    /// The new profile goes, the old ones stay. The code can be tried again.
    pub fn undo(&mut self) {
        if let Some(path) = self.new.take() {
            let _ = self.store.remove(&path);
        }
    }
}

/// Longest quoted name a dialog's title shows whole.
const TITLE: usize = 20;

/// A name for the screen: codes come from strangers. What can't be seen, or
/// turns the text round, shows as a mark.
fn shown(name: &str) -> String {
    let odd = |c: char| {
        c.is_control()
            || matches!(c,
                '\u{ad}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{180e}' | '\u{3164}'
                | '\u{feff}' | '\u{ffa0}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}' | '\u{e0000}'..='\u{e007f}')
    };
    name.replace(odd, "\u{fffd}")
}
