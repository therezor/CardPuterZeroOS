//! What a Wi-Fi QR code says: `WIFI:T:WPA;S:name;P:password;H:true;;`.
//! `hotspot::wifi_qr` writes the same form.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Security {
    Open,
    /// WPA2, or WPA2 and WPA3 together.
    Wpa,
    /// WPA3 alone.
    Sae,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Code {
    pub ssid: String,
    pub password: String,
    pub security: Security,
    pub hidden: bool,
}

/// Without the password, so that no log or test output shows one.
impl fmt::Debug for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Code({:?}, {:?}, {})",
            self.ssid, self.security, self.hidden
        )
    }
}

impl Drop for Code {
    fn drop(&mut self) {
        let mut p = std::mem::take(&mut self.password).into_bytes();
        crate::password::wipe(&mut p);
    }
}

/// Longest code taken. With every field full and escaped, one stays under
/// 400 bytes.
const MAX: usize = 1024;

/// Splits at `;` and undoes the backslashes. Quotes around a whole value are
/// dropped when nothing escapes them: some makers quote a name that could be
/// read as hex.
fn fields(s: &str) -> Vec<(String, String)> {
    let mut all = Vec::new();
    let (mut key, mut value) = (None, String::new());
    // Where the value has a quote that no backslash comes before.
    let mut quotes = Vec::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => value.extend(chars.next()),
            ':' if key.is_none() => key = Some(std::mem::take(&mut value)),
            ';' => {
                let mut v = std::mem::take(&mut value);
                if v.len() >= 2
                    && quotes.first() == Some(&0)
                    && quotes.last() == Some(&(v.len() - 1))
                {
                    v = v[1..v.len() - 1].to_string();
                }
                quotes.clear();
                if let Some(k) = key.take() {
                    all.push((k, v));
                }
            }
            c => {
                if c == '"' && key.is_some() {
                    quotes.push(value.len());
                }
                value.push(c);
            }
        }
    }
    // The last `;` is missing in some codes.
    if let Some(k) = key {
        all.push((k, value));
    }
    all
}

/// `Err` says why the code is no use, in words for the screen.
pub fn parse(text: &str) -> Result<Code, &'static str> {
    let text = text
        .trim_start_matches('\u{feff}')
        .trim_end_matches(['\r', '\n']);
    let head = text.get(..5).filter(|h| h.eq_ignore_ascii_case("WIFI:"));
    if head.is_none() || text.len() > MAX {
        return Err("Not a Wi-Fi code");
    }
    let all = fields(&text[5..]);
    let get = |k: &str| {
        all.iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(k))
            .map_or("", |(_, v)| v.as_str())
    };
    let (ssid, password) = (get("S"), get("P"));
    if ssid.is_empty() || ssid.len() > 32 {
        return Err("The code has no valid name");
    }
    let security = match get("T").to_ascii_uppercase().as_str() {
        "" | "NOPASS" if password.is_empty() => Security::Open,
        "NOPASS" => Security::Open,
        "" | "WPA" | "WPA2" | "WPA/WPA2" | "WPA2/WPA3" => Security::Wpa,
        "SAE" | "WPA3" => Security::Sae,
        "WEP" => return Err("WEP networks don't work here"),
        t if t.contains("EAP") => return Err("Company Wi-Fi needs a user name"),
        _ => return Err("Unknown kind of Wi-Fi security"),
    };
    let good = match security {
        Security::Open => true,
        Security::Wpa => {
            (8..=63).contains(&password.len())
                || password.len() == 64 && password.bytes().all(|b| b.is_ascii_hexdigit())
        }
        Security::Sae => !password.is_empty(),
    };
    if !good || password.contains(['\0', '\n']) {
        return Err("The password in the code is not valid");
    }
    Ok(Code {
        ssid: ssid.into(),
        password: if security == Security::Open {
            String::new()
        } else {
            password.into()
        },
        security,
        hidden: get("H").eq_ignore_ascii_case("true"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(s: &str) -> (String, String, Security, bool) {
        let c = parse(s).unwrap();
        (c.ssid.clone(), c.password.clone(), c.security, c.hidden)
    }

    #[test]
    fn reads_the_usual_forms() {
        let want = |s: &str, p: &str, k, h| (s.to_string(), p.to_string(), k, h);
        use Security::*;
        assert_eq!(
            ok("WIFI:T:WPA;S:Home;P:password1;;"),
            want("Home", "password1", Wpa, false)
        );
        // Another order, a hidden network, lower case, no end.
        assert_eq!(
            ok("wifi:S:Home;H:true;P:password1;T:wpa2"),
            want("Home", "password1", Wpa, true)
        );
        // Android writes R: and an empty H:.
        assert_eq!(
            ok("WIFI:S:Home;T:SAE;P:x;R:1;H:;;"),
            want("Home", "x", Sae, false)
        );
        assert_eq!(
            ok("WIFI:T:nopass;S:Cafe;P:;;"),
            want("Cafe", "", Open, false)
        );
        assert_eq!(ok("WIFI:S:Cafe;;"), want("Cafe", "", Open, false));
        assert_eq!(
            ok("WIFI:S:Home;P:password1;;"),
            want("Home", "password1", Wpa, false)
        );
    }

    #[test]
    fn undoes_the_escapes() {
        // The forms Gh0st OS itself makes.
        let (s, p, ..) = ok(r#"WIFI:T:WPA;S:a\;b\:c;P:p\\w\,\"x\"yz;;"#);
        assert_eq!((s.as_str(), p.as_str()), ("a;b:c", r#"p\w,"x"yz"#));
        // A colon some makers leave alone, and spaces that belong to it.
        let (s, p, ..) = ok("WIFI:T:WPA;S: My: Net ;P:pass:word ;;");
        assert_eq!((s.as_str(), p.as_str()), (" My: Net ", "pass:word "));
        assert_eq!(
            ok("WIFI:T:WPA;S:Skúška ľščťž;P:heslo1234;;").0,
            "Skúška ľščťž"
        );
    }

    #[test]
    fn drops_only_quotes_around_a_whole_value() {
        assert_eq!(ok(r#"WIFI:T:WPA;S:"abcd";P:"12345678";;"#).0, "abcd");
        assert_eq!(ok(r#"WIFI:T:WPA;S:"abcd";P:"12345678";;"#).1, "12345678");
        assert_eq!(ok(r#"WIFI:T:WPA;S:\"abcd\";P:12345678;;"#).0, r#""abcd""#);
        assert_eq!(ok(r#"WIFI:T:WPA;S:a"b;P:"1234567;;"#).1, r#""1234567"#);
    }

    #[test]
    fn says_what_is_wrong() {
        for (s, why) in [
            ("https://example.com", "Not a"),
            ("", "Not a"),
            ("WIF\u{ed}", "Not a"),
            ("WIFI:T:WPA;P:password1;;", "no valid name"),
            ("WIFI:T:WPA;S:Home;P:short;;", "password"),
            ("WIFI:T:WPA;S:Home;P:;;", "password"),
            ("WIFI:T:WEP;S:Home;P:12345;;", "WEP"),
            (
                "WIFI:T:WPA2-EAP;S:Corp;E:PEAP;I:me;P:password1;;",
                "Company",
            ),
        ] {
            assert!(parse(s).unwrap_err().contains(why), "{s}");
        }
        let much = format!("WIFI:S:Home;X:{};;", "x".repeat(MAX));
        assert!(parse(&much).is_err());
        let long = "x".repeat(33);
        assert!(parse(&format!("WIFI:T:nopass;S:{long};;")).is_err());
        let hex = "0123456789abcdef".repeat(4);
        assert!(parse(&format!("WIFI:T:WPA;S:a;P:{hex};;")).is_ok());
        assert!(parse(&format!("WIFI:T:WPA;S:a;P:{};;", "z".repeat(64))).is_err());
    }

    #[test]
    fn debug_hides_the_password() {
        let c = parse("WIFI:T:WPA;S:Home;P:password1;;").unwrap();
        assert!(!format!("{c:?}").contains("password1"));
    }

    #[test]
    fn reads_what_the_hotspot_and_share_pages_write() {
        use crate::hotspot;
        let (name, psk) = (r#"a;b:c\,"d""#, r#"p\w;,:"x"12"#);
        let c = parse(&hotspot::wifi_qr(name, psk, hotspot::Security::Mixed)).unwrap();
        assert_eq!((c.ssid.as_str(), c.password.as_str()), (name, psk));
        let c = parse(&hotspot::wifi_qr_with_options(
            "Home",
            psk,
            "SAE",
            Some(true),
        ))
        .unwrap();
        assert!(c.hidden && c.security == Security::Sae && c.password == psk);
    }
}
