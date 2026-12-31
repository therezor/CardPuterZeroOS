//! Networks saved from a scanned code, over D-Bus: nmcli takes a new
//! profile's password only on its command line, where any user can read it.

use gh0st_core::wifi_code::{Code, Security};
use gh0st_dbus::{Conn, Kind, Message, Ty, Value};

const NAME: &str = "org.freedesktop.NetworkManager";
const PATH: &str = "/org/freedesktop/NetworkManager/Settings";
const SETTINGS: &str = "org.freedesktop.NetworkManager.Settings";
const PROFILE: &str = "org.freedesktop.NetworkManager.Settings.Connection";
const CALL_MS: u64 = 3000;

const TO_DISK: u32 = 1;
const IN_MEMORY: u32 = 2;
const NO_AUTOCONNECT: u32 = 0x20;

/// Where networks are saved. Tests have their own.
pub trait Store {
    /// The profiles that join this name, by path.
    fn known(&mut self, ssid: &str) -> Result<Vec<String>, String>;
    /// Adds a profile and returns its path. With `keep` it is saved, and
    /// joins by itself. Without, it is in memory alone and waits to be told.
    fn add(&mut self, code: &Code, keep: bool) -> Result<String, String>;
    /// Saves a profile that was in memory alone.
    fn keep(&mut self, path: &str) -> Result<(), String>;
    fn remove(&mut self, path: &str) -> Result<(), String>;
}

pub struct Nm;

fn call(conn: &mut Conn, m: Message) -> Result<Message, String> {
    let r = conn.call(m, CALL_MS).map_err(|e| e.to_string())?;
    if r.kind == Kind::Error {
        return Err(r.error_text());
    }
    Ok(r)
}

fn open() -> Result<Conn, String> {
    Conn::system().map_err(|_| "NetworkManager doesn't answer".to_string())
}

fn profile(code: &Code, uuid: &str) -> Value {
    let mut wifi = vec![
        ("ssid", Value::Bytes(code.ssid.as_bytes().to_vec())),
        ("mode", Value::str("infrastructure")),
    ];
    if code.hidden {
        wifi.push(("hidden", Value::Bool(true)));
    }
    let auto = || Value::props([("method", Value::str("auto"))]);
    let mut all = vec![
        (
            "connection",
            Value::props([
                ("id", Value::str(code.ssid.clone())),
                ("uuid", Value::str(uuid)),
                ("type", Value::str("802-11-wireless")),
            ]),
        ),
        ("802-11-wireless", Value::props(wifi)),
        ("ipv4", auto()),
        ("ipv6", auto()),
    ];
    let key_mgmt = match code.security {
        Security::Open => None,
        Security::Wpa => Some("wpa-psk"),
        Security::Sae => Some("sae"),
    };
    if let Some(k) = key_mgmt {
        let s = [
            ("key-mgmt", Value::str(k)),
            ("psk", Value::str(code.password.clone())),
        ];
        all.push(("802-11-wireless-security", Value::props(s)));
    }
    let inner = Ty::Array(Box::new(Ty::Entry(
        Box::new(Ty::Str),
        Box::new(Ty::Variant),
    )));
    Value::dict(
        Ty::Str,
        inner,
        all.into_iter().map(|(k, v)| (Value::str(k), v)),
    )
}

/// Whether a profile, as `GetSettings` tells it, joins `ssid` the way a code
/// does. Our own hotspot with that name doesn't, and neither does a company
/// network: a code can't replace its certificates.
fn joins(settings: &Value, ssid: &str) -> bool {
    let Some(w) = settings.get("802-11-wireless") else {
        return false;
    };
    let is = |k: &str| w.get(k).map(Value::inner);
    is("ssid").and_then(Value::as_bytes) == Some(ssid.as_bytes())
        && is("mode")
            .and_then(Value::as_str)
            .is_none_or(|m| m == "infrastructure")
        && settings.get("802-1x").is_none()
}

impl Store for Nm {
    fn known(&mut self, ssid: &str) -> Result<Vec<String>, String> {
        let mut c = open()?;
        let list = call(
            &mut c,
            Message::call(NAME, PATH, SETTINGS, "ListConnections"),
        )?;
        let paths = list.body.first().and_then(Value::as_array).unwrap_or(&[]);
        let mut found = Vec::new();
        for p in paths.iter().filter_map(Value::as_str) {
            // One may have gone since.
            let Ok(r) = call(&mut c, Message::call(NAME, p, PROFILE, "GetSettings")) else {
                continue;
            };
            if r.body.first().is_some_and(|s| joins(s, ssid)) {
                found.push(p.to_string());
            }
        }
        Ok(found)
    }

    fn add(&mut self, code: &Code, keep: bool) -> Result<String, String> {
        let uuid =
            std::fs::read_to_string("/proc/sys/kernel/random/uuid").map_err(|e| e.to_string())?;
        let m = Message::call(NAME, PATH, SETTINGS, "AddConnection2")
            .arg(profile(code, uuid.trim()))
            .arg(Value::U32(if keep {
                TO_DISK
            } else {
                IN_MEMORY | NO_AUTOCONNECT
            }))
            .arg(Value::props(Vec::<(String, Value)>::new()));
        let r = call(&mut open()?, m)?;
        let path = r.body.first().and_then(Value::as_str);
        path.map(String::from)
            .ok_or_else(|| "NetworkManager didn't save it".into())
    }

    fn keep(&mut self, path: &str) -> Result<(), String> {
        call(&mut open()?, Message::call(NAME, path, PROFILE, "Save")).map(|_| ())
    }

    fn remove(&mut self, path: &str) -> Result<(), String> {
        call(&mut open()?, Message::call(NAME, path, PROFILE, "Delete")).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gh0st_core::wifi_code::parse;

    #[test]
    fn a_profile_joins_its_own_name() {
        let c = parse("WIFI:T:WPA;S:Skúška;P:password1;H:true;;").unwrap();
        let p = profile(&c, "u");
        assert_eq!(p.ty().sig(), "a{sa{sv}}");
        assert!(joins(&p, "Skúška") && !joins(&p, "Other"));
        let s = p.get("802-11-wireless-security").unwrap();
        assert_eq!(s.get("key-mgmt").unwrap().inner().as_str(), Some("wpa-psk"));
        assert_eq!(s.get("psk").unwrap().inner().as_str(), Some("password1"));
        assert_eq!(
            p.get("802-11-wireless")
                .unwrap()
                .get("hidden")
                .unwrap()
                .inner()
                .as_bool(),
            Some(true)
        );
    }

    #[test]
    fn an_open_network_has_no_security() {
        let p = profile(&parse("WIFI:T:nopass;S:Cafe;;").unwrap(), "u");
        assert!(p.get("802-11-wireless-security").is_none());
    }

    #[test]
    fn a_hotspot_is_not_a_saved_network() {
        let w = Value::props([
            ("ssid", Value::Bytes(b"zero".to_vec())),
            ("mode", Value::str("ap")),
        ]);
        let inner = w.ty();
        let p = Value::dict(Ty::Str, inner, [(Value::str("802-11-wireless"), w)]);
        assert!(!joins(&p, "zero"));
    }

    #[test]
    fn a_company_network_is_not_one_to_replace() {
        let w = Value::props([("ssid", Value::Bytes(b"Corp".to_vec()))]);
        let x = Value::props([("identity", Value::str("me"))]);
        let inner = w.ty();
        let all = [("802-11-wireless", w), ("802-1x", x)];
        let one = |n| {
            let some = all.iter().take(n).cloned();
            let some = some.map(|(k, v)| (Value::str(k), v));
            Value::dict(Ty::Str, inner.clone(), some)
        };
        assert!(joins(&one(1), "Corp") && !joins(&one(2), "Corp"));
    }
}
