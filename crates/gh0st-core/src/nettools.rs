//! Network tools (docs/kali.md): an app the user granted it runs a listed
//! Kali tool holding `CAP_NET_RAW` and `CAP_NET_ADMIN` and nothing else.
//! It asks over a socket, as pkexec raises nothing in a sandbox; root's
//! `gh0st-helper net-tool` answers each connection.
//!
//! The wire is netstrings (`LEN:BYTES,`). A request is a fixed list: the
//! magic, the password (empty when none is offered), the interface to
//! prepare (empty for none), `1` for monitor mode, the argument count,
//! then the tool and its arguments. The answer is frames, each a netstring
//! whose first byte says what it is: `o` output, `x` exit code, `r` a
//! refusal, `s` the tool started.

use std::path::Path;

/// The socket systemd holds for the helper. Bound into a sandbox only
/// while its app holds the grant.
pub const SOCKET: &str = "/run/gh0st-nettools.sock";
/// One file per running tool, for the top bar's mark: the app, the tool
/// and the interface, a line each.
pub const JOBS: &str = "/run/gh0st-nettools";
/// The apps the user granted it. Root's, like `unsandboxed::LIST`: only
/// `gh0st-helper nettools`, behind the password, changes it.
pub const GRANTED: &str = "/etc/gh0st/nettools";
/// The tools that may run, from `gh0st-kali`: `NAME PATH` a line, PATH
/// inside the rootfs.
pub const TOOLS: &str = "/usr/share/gh0st/kali/net-tools";
/// Under home: each app's folder for what its tools write, `DATA/<stem>`.
/// A sandbox sees only its own app's.
pub const DATA: &str = ".local/share/net-tools";

const MAGIC: &str = "gh0st-nettools/1";
const MAX_ARGS: usize = 256;
const MAX_ARG: usize = 4096;
const MAX_REQUEST: usize = 64 << 10;
/// An output frame never carries more, so a reader's buffer stays small.
pub const MAX_CHUNK: usize = 16 << 10;

/// Whether the user granted app `stem`.
pub fn granted(stem: &str) -> bool {
    crate::unsandboxed::load(Path::new(GRANTED))
        .iter()
        .any(|s| s == stem)
}

/// The list's text, for the helper to write.
pub fn granted_text(stems: &[String]) -> String {
    let mut s = String::from("# Apps granted Network tools: Settings > Apps.\n");
    for st in stems.iter().filter(|s| crate::unsandboxed::is_stem(s)) {
        s.push_str(st);
        s.push('\n');
    }
    s
}

/// A tool name: what an app passes as argv[0].
pub fn is_tool_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
}

/// An interface name as the kernel allows: 1 to 15 bytes, no slash,
/// space or colon.
pub fn is_iface(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 15
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// The path of tool `name` inside the rootfs, from the list's text. A path
/// must be absolute, under a bin folder, without `..`.
pub fn tool_path(list: &str, name: &str) -> Option<String> {
    list.lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#'))
        .find_map(|l| {
            let (n, p) = l.split_once(char::is_whitespace)?;
            let p = p.trim();
            (n == name && sane_path(p)).then(|| p.to_string())
        })
}

fn sane_path(p: &str) -> bool {
    ["/usr/bin/", "/usr/sbin/", "/bin/", "/sbin/"]
        .iter()
        .any(|d| p.starts_with(d))
        && !p.split('/').any(|s| s == ".." || s == ".")
        && !p.contains(char::is_whitespace)
}

/// A tool running now, from its file in [`JOBS`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    /// The app's desktop file stem.
    pub app: String,
    pub tool: String,
}

/// The tools running now, for the top bar's mark and the switcher.
pub fn running(dir: &Path) -> Vec<Running> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<Running> = rd
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.parse::<u32>().is_ok())
        })
        .filter_map(|e| {
            let t = std::fs::read_to_string(e.path()).ok()?;
            let field = |k: &str| {
                t.lines()
                    .find_map(|l| l.strip_prefix(k)?.strip_prefix(' '))
                    .map(String::from)
            };
            let tool = field("tool").filter(|n| is_tool_name(n))?;
            Some(Running {
                app: field("app")?,
                tool,
            })
        })
        .collect();
    out.sort_by(|a, b| (&a.app, &a.tool).cmp(&(&b.app, &b.tool)));
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    /// Empty when the client offers none: the helper may still hold an
    /// earlier one for this process.
    pub password: Vec<u8>,
    /// The interface the helper unblocks, and sets to monitor mode when
    /// asked, for the tool's run.
    pub iface: Option<String>,
    pub monitor: bool,
    /// The tool's name, then its arguments.
    pub argv: Vec<String>,
}

/// A request or stream that isn't in the format: hang up on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Broken;

pub(crate) fn put(out: &mut Vec<u8>, b: &[u8]) {
    out.extend_from_slice(b.len().to_string().as_bytes());
    out.push(b':');
    out.extend_from_slice(b);
    out.push(b',');
}

/// One netstring from the front of `b`: its bytes and what it took.
/// `Ok(None)` wants more bytes.
pub(crate) fn take(b: &[u8], max: usize) -> Result<Option<(&[u8], usize)>, Broken> {
    let Some(colon) = b.iter().take(8).position(|&c| c == b':') else {
        return if b.len() >= 8 || b.iter().any(|c| !c.is_ascii_digit()) {
            Err(Broken)
        } else {
            Ok(None)
        };
    };
    let digits = &b[..colon];
    if digits.is_empty()
        || !digits.iter().all(u8::is_ascii_digit)
        || (digits.len() > 1 && digits[0] == b'0')
    {
        return Err(Broken);
    }
    let n: usize = std::str::from_utf8(digits)
        .ok()
        .and_then(|s| s.parse().ok())
        .ok_or(Broken)?;
    if n > max {
        return Err(Broken);
    }
    let end = colon + 1 + n;
    if b.len() <= end {
        return Ok(None);
    }
    if b[end] != b',' {
        return Err(Broken);
    }
    Ok(Some((&b[colon + 1..end], end + 1)))
}

impl Request {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        put(&mut out, MAGIC.as_bytes());
        put(&mut out, &self.password);
        put(&mut out, self.iface.as_deref().unwrap_or("").as_bytes());
        put(&mut out, if self.monitor { b"1" } else { b"0" });
        put(&mut out, self.argv.len().to_string().as_bytes());
        for a in &self.argv {
            put(&mut out, a.as_bytes());
        }
        out
    }

    /// Why [`decode`](Request::decode) would refuse it, in words a person
    /// reads. The helper only hangs up on such a request, so the app
    /// checks first and says why.
    pub fn check(&self) -> Result<(), String> {
        let Some(tool) = self.argv.first() else {
            return Err("No tool named".into());
        };
        if !is_tool_name(tool) {
            return Err(format!("\"{tool}\" isn't a tool name"));
        }
        if self.argv.len() > MAX_ARGS {
            return Err(format!("More than {MAX_ARGS} arguments"));
        }
        if let Some(a) = self
            .argv
            .iter()
            .find(|a| a.len() > MAX_ARG || a.contains('\0'))
        {
            return Err(match a.contains('\0') {
                true => "An argument holds a NUL byte".into(),
                false => format!("An argument is longer than {MAX_ARG} bytes"),
            });
        }
        // Empty encodes as none, which the helper takes.
        match self.iface.as_deref().filter(|i| !i.is_empty()) {
            Some(i) if !is_iface(i) => return Err(format!("\"{i}\" isn't an interface name")),
            None if self.monitor => return Err("Monitor mode needs an interface".into()),
            _ => {}
        }
        if self.password.len() > MAX_ARG || self.encode().len() > MAX_REQUEST {
            return Err("The request is too long".into());
        }
        Ok(())
    }

    /// A whole request, or `Ok(None)` while it is still coming. Anything
    /// malformed or too big is an error: the helper hangs up.
    pub fn decode(b: &[u8]) -> Result<Option<Request>, Broken> {
        if b.len() > MAX_REQUEST {
            return Err(Broken);
        }
        let mut at = 0;
        let mut fields: Vec<&[u8]> = Vec::new();
        let mut want = 5;
        while fields.len() < want {
            let Some((f, n)) = take(&b[at..], MAX_ARG)? else {
                return Ok(None);
            };
            at += n;
            fields.push(f);
            if fields.len() == 5 {
                let argc: usize = std::str::from_utf8(f)
                    .ok()
                    .and_then(|s| s.parse().ok())
                    .ok_or(Broken)?;
                if argc == 0 || argc > MAX_ARGS {
                    return Err(Broken);
                }
                want = 5 + argc;
            }
        }
        if at != b.len() || fields[0] != MAGIC.as_bytes() {
            return Err(Broken);
        }
        let text = |f: &[u8]| String::from_utf8(f.to_vec()).map_err(|_| Broken);
        let iface = text(fields[2])?;
        let iface = if iface.is_empty() {
            None
        } else if is_iface(&iface) {
            Some(iface)
        } else {
            return Err(Broken);
        };
        let monitor = match fields[3] {
            b"0" => false,
            b"1" if iface.is_some() => true,
            _ => return Err(Broken),
        };
        let argv = fields[5..]
            .iter()
            .map(|f| text(f))
            .collect::<Result<Vec<_>, _>>()?;
        if !is_tool_name(&argv[0]) || argv.iter().any(|a| a.contains('\0')) {
            return Err(Broken);
        }
        Ok(Some(Request {
            password: fields[1].to_vec(),
            iface,
            monitor,
            argv,
        }))
    }
}

/// Why the helper won't run a tool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// It needs the user's password: ask, then ask the helper again.
    Password,
    Wrong,
    /// Seconds until the next try.
    Locked(u64),
    /// The user hasn't granted this app Network tools.
    NoGrant,
    /// The tool isn't on the list.
    NotListed,
    /// Kali isn't installed.
    NoKali,
    /// The interface is in use: a connection or the hotspot holds it.
    Busy(String),
    Failed(String),
}

impl Refusal {
    pub fn text(&self) -> String {
        match self {
            Refusal::Password => "password".into(),
            Refusal::Wrong => "wrong".into(),
            Refusal::Locked(s) => format!("locked {s}"),
            Refusal::NoGrant => "no-grant".into(),
            Refusal::NotListed => "not-listed".into(),
            Refusal::NoKali => "no-kali".into(),
            Refusal::Busy(i) => format!("busy {i}"),
            Refusal::Failed(m) => format!("failed {m}"),
        }
    }

    pub fn parse(s: &str) -> Option<Refusal> {
        let (w, rest) = s.split_once(' ').unwrap_or((s, ""));
        Some(match w {
            "password" => Refusal::Password,
            "wrong" => Refusal::Wrong,
            "locked" => Refusal::Locked(rest.parse().ok()?),
            "no-grant" => Refusal::NoGrant,
            "not-listed" => Refusal::NotListed,
            "no-kali" => Refusal::NoKali,
            "busy" if is_iface(rest) => Refusal::Busy(rest.into()),
            "failed" => Refusal::Failed(rest.into()),
            _ => return None,
        })
    }

    /// The exit code an app sees for it, past any a tool uses.
    pub fn code(&self) -> i32 {
        match self {
            Refusal::Password | Refusal::Wrong | Refusal::Locked(_) => 210,
            Refusal::NoGrant => 211,
            Refusal::NotListed => 212,
            Refusal::NoKali => 213,
            Refusal::Busy(_) => 214,
            Refusal::Failed(_) => 215,
        }
    }

    /// One line a person reads.
    pub fn say(&self) -> String {
        match self {
            Refusal::Password => crate::i18n::tr("Needs your password").into(),
            Refusal::Wrong => crate::i18n::tr("Wrong password").into(),
            Refusal::Locked(s) => crate::i18n::tr_arg("Too many tries. Wait {secs} s", "{secs}", s),
            Refusal::NoGrant => {
                crate::i18n::tr("Turn on Network tools for this app in Settings > Apps").into()
            }
            Refusal::NotListed => {
                crate::i18n::tr("That tool isn't one of the Network tools").into()
            }
            Refusal::NoKali => {
                crate::i18n::tr("Kali isn't installed. In the Terminal: gh0st kali install").into()
            }
            Refusal::Busy(i) => crate::i18n::tr_arg(
                "{interface} is in use: a connection, the hotspot or another tool",
                "{interface}",
                i,
            ),
            Refusal::Failed(m) => crate::i18n::tr(m).to_string(),
        }
    }
}

/// A frame of the helper's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Frame {
    Started,
    Output(Vec<u8>),
    Exit(i32),
    Refused(Refusal),
}

impl Frame {
    pub fn encode(&self) -> Vec<u8> {
        let mut body = Vec::new();
        match self {
            Frame::Started => body.push(b's'),
            Frame::Output(b) => {
                body.push(b'o');
                body.extend_from_slice(b);
            }
            Frame::Exit(c) => {
                body.push(b'x');
                body.extend_from_slice(c.to_string().as_bytes());
            }
            Frame::Refused(r) => {
                body.push(b'r');
                body.extend_from_slice(r.text().as_bytes());
            }
        }
        let mut out = Vec::new();
        put(&mut out, &body);
        out
    }
}

/// Frames from a byte stream, as it arrives.
#[derive(Default)]
pub struct Decoder {
    buf: Vec<u8>,
}

impl Decoder {
    /// The frames `bytes` complete. An error means the stream is broken:
    /// stop reading it.
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<Frame>, Broken> {
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        let mut at = 0;
        while let Some((body, n)) = take(&self.buf[at..], MAX_CHUNK + 1)? {
            at += n;
            let (&kind, rest) = body.split_first().ok_or(Broken)?;
            out.push(match kind {
                b's' if rest.is_empty() => Frame::Started,
                b'o' => Frame::Output(rest.to_vec()),
                b'x' => Frame::Exit(
                    std::str::from_utf8(rest)
                        .ok()
                        .and_then(|s| s.parse().ok())
                        .ok_or(Broken)?,
                ),
                b'r' => Frame::Refused(
                    std::str::from_utf8(rest)
                        .ok()
                        .and_then(Refusal::parse)
                        .ok_or(Broken)?,
                ),
                _ => return Err(Broken),
            });
        }
        self.buf.drain(..at);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_tools_come_from_their_job_files() {
        let d = std::env::temp_dir().join(format!("gh0st-nt-run-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("20"), "app scanner\ntool nmap\niface wlan1\n").unwrap();
        std::fs::write(d.join("10"), "app sniff\ntool tcpdump\n").unwrap();
        std::fs::write(d.join("30"), "app bad\ntool ../x\n").unwrap();
        std::fs::write(d.join(".tmp"), "app a\ntool nmap\n").unwrap();
        assert_eq!(
            running(&d),
            [
                Running {
                    app: "scanner".into(),
                    tool: "nmap".into()
                },
                Running {
                    app: "sniff".into(),
                    tool: "tcpdump".into()
                },
            ]
        );
        assert!(running(&d.join("none")).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    fn req() -> Request {
        Request {
            password: b"pass word".to_vec(),
            iface: Some("wlan1".into()),
            monitor: true,
            argv: vec!["airodump-ng".into(), "-w".into(), "cap, 1:2".into()],
        }
    }

    #[test]
    fn request_round_trips_whole_and_in_pieces() {
        let r = req();
        let b = r.encode();
        assert_eq!(Request::decode(&b), Ok(Some(r.clone())));
        for cut in 0..b.len() {
            assert_eq!(Request::decode(&b[..cut]), Ok(None), "cut {cut}");
        }
    }

    #[test]
    fn request_refuses_what_it_must() {
        let mut no_tool = req();
        no_tool.argv[0] = "../bin/sh".into();
        let mut monitor_alone = req();
        monitor_alone.iface = None;
        let mut bad_iface = req();
        bad_iface.iface = Some("wlan0/../x".into());
        for r in [no_tool, monitor_alone, bad_iface] {
            assert_eq!(Request::decode(&r.encode()), Err(Broken), "{r:?}");
        }
        let mut extra = req().encode();
        extra.extend_from_slice(b"1:x,");
        assert_eq!(Request::decode(&extra), Err(Broken));
        assert_eq!(Request::decode(b"0016:gh0st-nettools/1,"), Err(Broken));
        assert_eq!(Request::decode(b"99999999:"), Err(Broken));
        assert_eq!(Request::decode(b"x:"), Err(Broken));
    }

    #[test]
    fn frames_round_trip_and_split_anywhere() {
        let frames = [
            Frame::Started,
            Frame::Output(b"Starting Nmap\n,1:".to_vec()),
            Frame::Refused(Refusal::Busy("wlan0".into())),
            Frame::Refused(Refusal::Locked(30)),
            Frame::Refused(Refusal::Failed("no such interface".into())),
            Frame::Exit(-1),
        ];
        let bytes: Vec<u8> = frames.iter().flat_map(Frame::encode).collect();
        let mut d = Decoder::default();
        let mut got = Vec::new();
        for b in &bytes {
            got.extend(d.push(std::slice::from_ref(b)).unwrap());
        }
        assert_eq!(got, frames);
    }

    #[test]
    fn check_refuses_what_decode_would() {
        let ok = Request {
            password: b"pw".to_vec(),
            iface: Some("wlan1".into()),
            monitor: true,
            argv: vec!["airodump-ng".into(), "wlan1".into()],
        };
        assert_eq!(ok.check(), Ok(()));
        let long = "x".repeat(MAX_ARG + 1);
        let many = vec!["a".to_string(); MAX_ARGS + 1];
        let big = vec!["a".repeat(MAX_ARG); 20];
        let bad: [fn(&mut Request); 9] = [
            |r| r.argv.clear(),
            |r| r.argv[0] = "/bin/sh".into(),
            |r| r.argv[0] = String::new(),
            |r| r.argv.push("a\0b".into()),
            |r| r.iface = Some("wlan/1".into()),
            |r| r.iface = Some(String::new()),
            |r| r.iface = None,
            |r| r.password = vec![b'p'; MAX_ARG + 1],
            |r| r.argv[1] = "x".repeat(MAX_ARG + 1),
        ];
        for (n, f) in bad.iter().enumerate() {
            let mut r = ok.clone();
            f(&mut r);
            assert!(r.check().is_err(), "{n}");
            assert!(Request::decode(&r.encode()).is_err(), "{n}");
        }
        // An empty interface is none, to both.
        let mut none = ok.clone();
        none.iface = Some(String::new());
        none.monitor = false;
        assert_eq!(none.check(), Ok(()));
        assert!(Request::decode(&none.encode()).is_ok_and(|r| r.is_some()));
        for argv in [many, big, vec!["nmap".into(), long]] {
            let mut r = ok.clone();
            r.argv = argv;
            r.argv[0] = "nmap".into();
            assert!(r.check().is_err());
            assert!(Request::decode(&r.encode()).is_err());
        }
    }

    #[test]
    fn decoder_stops_on_garbage() {
        assert!(Decoder::default().push(b"2:q1,").is_err());
        assert!(Decoder::default().push(b"abc").is_err());
        assert!(Decoder::default().push(b"1:s;").is_err());
    }

    #[test]
    fn tool_paths_stay_in_bin_folders() {
        let list = "# name path\nnmap /usr/bin/nmap\nevil /etc/shadow\nup /usr/bin/../../etc/x\n";
        assert_eq!(tool_path(list, "nmap").as_deref(), Some("/usr/bin/nmap"));
        assert_eq!(tool_path(list, "evil"), None);
        assert_eq!(tool_path(list, "up"), None);
        assert_eq!(tool_path(list, "ssh"), None);
    }

    #[test]
    fn names_and_interfaces() {
        assert!(is_tool_name("airodump-ng"));
        assert!(!is_tool_name("a/b"));
        assert!(is_iface("wlan1"));
        assert!(!is_iface("toolonginterface"));
        assert!(!is_iface(".."));
    }

    #[test]
    fn refusals_round_trip_with_their_own_codes() {
        let all = [
            Refusal::Password,
            Refusal::Wrong,
            Refusal::Locked(5),
            Refusal::NoGrant,
            Refusal::NotListed,
            Refusal::NoKali,
            Refusal::Busy("wlan0".into()),
            Refusal::Failed("x y".into()),
        ];
        for r in &all {
            assert_eq!(Refusal::parse(&r.text()).as_ref(), Some(r));
            assert!(r.code() >= 210);
        }
    }
}
