//! What the user typed in the address field: an address, or a search.

/// Where searches go, `%s` for the words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Engine {
    pub name: &'static str,
    pub url: &'static str,
}

/// The first is the default.
pub const ENGINES: [Engine; 5] = [
    Engine {
        name: "DuckDuckGo",
        url: "https://duckduckgo.com/?q=%s",
    },
    Engine {
        name: "Startpage",
        url: "https://www.startpage.com/sp/search?query=%s",
    },
    Engine {
        name: "Google",
        url: "https://www.google.com/search?q=%s",
    },
    Engine {
        name: "Bing",
        url: "https://www.bing.com/search?q=%s",
    },
    Engine {
        name: "Wikipedia",
        url: "https://en.m.wikipedia.org/w/index.php?search=%s",
    },
];

pub fn engine(name: &str) -> Engine {
    ENGINES
        .into_iter()
        .find(|e| e.name == name)
        .unwrap_or(ENGINES[0])
}

impl Engine {
    pub fn search(&self, words: &str) -> String {
        self.url.replace("%s", &escape(words.trim()))
    }
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The address `typed` names, or None when it reads as a search. Only web
/// addresses count: `javascript:` and `file:` are searched for.
pub fn url_of(typed: &str) -> Option<String> {
    let s = typed.trim();
    if s.is_empty() || s.contains(char::is_whitespace) {
        return None;
    }
    if is_web(s) {
        return (!host(s).is_empty()).then(|| s.to_string());
    }
    if s.contains("://") {
        return None;
    }
    let rest = s.find(['/', '?', '#']).unwrap_or(s.len());
    let (name, port) = match s[..rest].rsplit_once(':') {
        Some((n, p)) => {
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            (n, true)
        }
        None => (&s[..rest], false),
    };
    if name.is_empty() || name.contains('@') {
        return None;
    }
    let ip = name.parse::<std::net::Ipv4Addr>().is_ok();
    let local = name == "localhost" || name.ends_with(".local") || ip;
    if !local && !is_name(name) && !(port && is_label(name)) {
        return None;
    }
    // A device on the desk has no certificate; the web does.
    let scheme = if local || port { "http" } else { "https" };
    Some(format!("{scheme}://{s}"))
}

pub fn is_web(url: &str) -> bool {
    let has = |p: &str| {
        url.get(..p.len())
            .is_some_and(|h| h.eq_ignore_ascii_case(p))
    };
    has("http://") || has("https://")
}

fn is_label(l: &str) -> bool {
    !l.is_empty()
        && !l.starts_with('-')
        && !l.ends_with('-')
        && l.chars().all(|c| c.is_alphanumeric() || c == '-')
}

/// `example.com`: labels, the last of letters, so `3.14` is a search.
fn is_name(s: &str) -> bool {
    let s = s.strip_suffix('.').unwrap_or(s);
    let Some((_, last)) = s.rsplit_once('.') else {
        return false;
    };
    let end = last.starts_with("xn--") || last.chars().all(char::is_alphabetic);
    s.split('.').all(is_label) && last.chars().count() >= 2 && end
}

/// The host in `url`, without a login or a port.
pub fn host(url: &str) -> &str {
    let s = url.split_once("://").map_or(url, |(_, r)| r);
    let s = &s[..s.find(['/', '?', '#']).unwrap_or(s.len())];
    let s = s.rsplit_once('@').map_or(s, |(_, h)| h);
    if s.starts_with('[') {
        return s.find(']').map_or(s, |i| &s[..=i]);
    }
    s.split_once(':').map_or(s, |(h, _)| h)
}

/// The host as the top bar shows it: no `www.`.
pub fn site(url: &str) -> &str {
    let h = host(url);
    h.strip_prefix("www.").unwrap_or(h)
}

/// An address as a list shows it: no scheme, no `www.`, no lone slash.
pub fn short(url: &str) -> &str {
    let s = url.split_once("://").map_or(url, |(_, r)| r);
    let s = s.strip_prefix("www.").unwrap_or(s);
    match s.strip_suffix('/') {
        Some(h) if !h.contains('/') => h,
        _ => s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_told_from_searches() {
        for (typed, url) in [
            ("example.com", Some("https://example.com")),
            (
                " news.bbc.co.uk/a?b=1 ",
                Some("https://news.bbc.co.uk/a?b=1"),
            ),
            ("http://plain.org", Some("http://plain.org")),
            ("HTTPS://Loud.org/", Some("HTTPS://Loud.org/")),
            ("192.168.0.1", Some("http://192.168.0.1")),
            ("localhost:8080/x", Some("http://localhost:8080/x")),
            ("nas.local", Some("http://nas.local")),
            ("nas:5000", Some("http://nas:5000")),
            ("m\u{fc}nchen.de", Some("https://m\u{fc}nchen.de")),
            ("weather", None),
            ("what is 3.14", None),
            ("3.14", None),
            ("v1.2.3", None),
            ("me@example.com", None),
            ("javascript:alert(1)", None),
            ("file:///etc/passwd", None),
            ("data:text/html,hi", None),
            ("https://", None),
            ("", None),
        ] {
            assert_eq!(url_of(typed).as_deref(), url, "{typed}");
        }
    }

    #[test]
    fn a_search_keeps_its_words() {
        assert_eq!(
            engine("nope").search(" caf\u{e9} & co "),
            "https://duckduckgo.com/?q=caf%C3%A9+%26+co"
        );
    }

    #[test]
    fn a_login_cant_pass_for_the_host() {
        assert_eq!(host("https://bank.com@evil.net:8/x@y"), "evil.net");
        assert_eq!(host("https://evil.net/@bank.com"), "evil.net");
        assert_eq!(host("http://[::1]:80/"), "[::1]");
        assert_eq!(site("https://www.example.com/a"), "example.com");
    }

    #[test]
    fn a_list_shows_an_address_short() {
        assert_eq!(short("https://www.example.com/"), "example.com");
        assert_eq!(short("https://a.org/b/"), "a.org/b/");
    }
}
