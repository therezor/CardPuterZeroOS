//! Root access (docs/isolation.md, Root access): an app's `sudo` runs its
//! command as root after the user's password, unless the user blocked the
//! app. Ours never get it.
//!
//! In every sandbox `/usr/bin/sudo` is our binary (`gh0st sudo`), and
//! outside one it comes first on the app's PATH. It sends the command,
//! with its stdin, stdout and stderr, to [`SOCKET`], where systemd starts
//! `gh0st-helper root-run` as root for each connection. The helper names
//! the app by its cgroup, checks the block list, and asks the shell for
//! the password over [`ASK`]: the password never enters the sandbox. The
//! command then runs as root in the app's own namespaces and cgroup.
//!
//! The wire to the helper is netstrings (`LEN:BYTES,`): the magic, `1` to
//! keep the app's environment, the folder to run in, the argument count,
//! the arguments, the variable count and the app's variables as
//! `NAME=VALUE`, then the count and the variables set on sudo's command
//! line.
//! The descriptors come with the first bytes (`SCM_RIGHTS`). The answer is
//! one line: `x CODE` the command's exit code, or `r WHY` a refusal.

use std::path::Path;

use crate::nettools::{Broken, put, take};

/// The socket systemd holds for the helper. Hidden in the sandbox of a
/// blocked app and of ours.
pub const SOCKET: &str = "/run/gh0st-root.sock";
/// The apps the user blocked. Root's, like `unsandboxed::LIST`: only
/// `gh0st-helper root` changes it, and taking an app off takes the
/// password.
pub const BLOCKED: &str = "/etc/gh0st/root-blocked";

/// The shell's socket, in `XDG_RUNTIME_DIR`, where root's helper asks for
/// the password. The shell takes only root on it.
pub const ASK: &str = "gh0st-root-ask";
/// Holds a `sudo` that is the gh0st binary, first on the PATH of an app
/// outside its sandbox.
pub const SHIM_DIR: &str = "/usr/lib/gh0st/root";
/// What a sandbox binds over [`SUDO`]: the gh0st binary, which runs as
/// `gh0st sudo` under that name.
pub const SHIM: &str = "/usr/bin/gh0st";
pub const SUDO: &str = "/usr/bin/sudo";
/// One file per command running as root, for the top bar's mark: the app
/// and the command, a line each.
pub const JOBS: &str = "/run/gh0st-root";
/// sudo's `secure_path` on Debian: a command is found here, never on the
/// app's PATH.
pub const SECURE_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

const MAGIC: &str = "gh0st-root/1";
const MAX_ARGS: usize = 4096;
const MAX_VARS: usize = 512;
const MAX_FIELD: usize = 128 << 10;
pub const MAX_REQUEST: usize = 512 << 10;

/// Whether the user blocked app `stem`.
pub fn blocked(stem: &str) -> bool {
    crate::unsandboxed::load(Path::new(BLOCKED))
        .iter()
        .any(|s| s == stem)
}

/// An app's command outside a sandbox, with a leading `sudo` made ours:
/// the real one, given a passwordless rule, would skip the password and
/// the block list. A third-party app's `Exec` comes as `sh -c LINE`, so the
/// line's first word counts too. A child that names `/usr/bin/sudo` itself
/// still finds the real one.
pub fn own_sudo(argv: &mut [std::ffi::OsString]) {
    use std::os::unix::ffi::OsStrExt;
    const SUDOS: [&str; 3] = ["sudo", "/usr/bin/sudo", "/bin/sudo"];
    let ours = format!("{SHIM_DIR}/sudo");
    if let Some(first) = argv.first_mut()
        && SUDOS.iter().any(|s| s.as_bytes() == first.as_bytes())
    {
        *first = ours.clone().into();
        return;
    }
    let Some(at) = argv.iter().position(|a| a == "-c") else {
        return;
    };
    let Some(line) = argv
        .get_mut(at + 1)
        .and_then(|l| l.to_str().map(String::from))
    else {
        return;
    };
    let body = line.trim_start();
    let lead = &line[..line.len() - body.len()];
    let word = body.split_whitespace().next().unwrap_or_default();
    if SUDOS.contains(&word) {
        argv[at + 1] = format!("{lead}{ours}{}", &body[word.len()..]).into();
    }
}

/// Whether `stem` is one of the OS's own apps, which never run as root.
/// Root's helper asks this: the installed folder, never the caller's
/// environment.
pub fn ours(stem: &str) -> bool {
    crate::unsandboxed::is_stem(stem)
        && crate::apps::Dirs::default()
            .ours
            .join(format!("{stem}.desktop"))
            .exists()
}

/// The list's text, for the helper to write.
pub fn blocked_text(stems: &[String]) -> String {
    let mut s = String::from("# Apps whose sudo is blocked: Settings > Apps > Root access.\n");
    for st in stems.iter().filter(|s| crate::unsandboxed::is_stem(s)) {
        s.push_str(st);
        s.push('\n');
    }
    s
}

/// What a `sudo` command line asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Run this command.
    Run(Vec<Vec<u8>>),
    /// `-v`, or `-l` with no command: ask for the password, run nothing.
    Validate,
    /// `-l` with no command: as `Validate`, then say what may run.
    List,
    /// `-k` or `-K` with no command: nothing to forget, so done.
    Forget,
    Version,
    Help,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sudo {
    pub action: Action,
    /// `-E`: the app's environment comes along.
    pub keep_env: bool,
    /// `NAME=VALUE` given before the command.
    pub env: Vec<Vec<u8>>,
    /// `-D`: the folder to run in.
    pub cwd: Option<Vec<u8>>,
}

fn is_root_user(u: &[u8]) -> bool {
    matches!(u, b"root" | b"0" | b"#0")
}

fn is_var(a: &[u8]) -> bool {
    let Some(eq) = a.iter().position(|&b| b == b'=') else {
        return false;
    };
    eq > 0
        && !a[0].is_ascii_digit()
        && a[..eq]
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'_')
}

/// Quotes `a` for `sh -c`, as `sudo -s` does.
fn shell_quote(a: &[u8], out: &mut Vec<u8>) {
    for &b in a {
        if !(b.is_ascii_alphanumeric() || b"_-./=:,+@%".contains(&b)) {
            out.push(b'\\');
        }
        out.push(b);
    }
}

/// Reads sudo's arguments, without its name, the way sudo does for the
/// options apps use. One that runs as another user, or that sudo would
/// handle and we can't, is an error naming it.
pub fn parse(args: &[Vec<u8>]) -> Result<Sudo, String> {
    let mut s = Sudo {
        action: Action::Run(Vec::new()),
        keep_env: false,
        env: Vec::new(),
        cwd: None,
    };
    let (mut validate, mut list, mut forget, mut shell, mut version, mut help) =
        (false, false, false, false, false, false);
    let mut i = 0;
    let value = |i: &mut usize, inline: &[u8], name: &str| -> Result<Vec<u8>, String> {
        if !inline.is_empty() {
            return Ok(inline.to_vec());
        }
        *i += 1;
        args.get(*i)
            .cloned()
            .ok_or_else(|| format!("option requires an argument -- '{name}'"))
    };
    while i < args.len() {
        let a = &args[i];
        if a.as_slice() == b"--" {
            i += 1;
            break;
        }
        if let Some(long) = a.strip_prefix(b"--") {
            let (name, inline) = match long.iter().position(|&b| b == b'=') {
                Some(eq) => (&long[..eq], Some(&long[eq + 1..])),
                None => (long, None),
            };
            let mut arg = |what: &str| value(&mut i, inline.unwrap_or_default(), what);
            match name {
                b"non-interactive" | b"stdin" | b"askpass" | b"set-home" => {}
                b"reset-timestamp" => forget = true,
                b"preserve-env" => s.keep_env = true,
                b"remove-timestamp" => forget = true,
                b"validate" => validate = true,
                b"list" => list = true,
                b"shell" | b"login" => shell = true,
                b"version" => version = true,
                b"help" => help = true,
                b"user" => {
                    let u = arg("user")?;
                    if !is_root_user(&u) {
                        return Err("only root can be asked for".into());
                    }
                }
                b"group" => {
                    let g = arg("group")?;
                    if !is_root_user(&g) {
                        return Err("only root's group can be asked for".into());
                    }
                }
                b"chdir" => s.cwd = Some(arg("chdir")?),
                b"prompt" | b"close-from" => {
                    arg("prompt")?;
                }
                _ => {
                    return Err(format!(
                        "unrecognized option '--{}'",
                        String::from_utf8_lossy(name)
                    ));
                }
            }
            i += 1;
            continue;
        }
        if a.len() < 2 || a[0] != b'-' {
            break;
        }
        let mut j = 1;
        while j < a.len() {
            let c = a[j];
            let rest = &a[j + 1..];
            let name = (c as char).to_string();
            match c {
                b'n' | b'S' | b'A' | b'H' => {}
                b'E' => s.keep_env = true,
                b'k' | b'K' => forget = true,
                b'v' => validate = true,
                b'l' => list = true,
                b's' | b'i' => shell = true,
                b'V' => version = true,
                b'h' => help = true,
                b'u' | b'g' | b'p' | b'C' | b'D' => {
                    let v = value(&mut i, rest, &name)?;
                    match c {
                        b'u' | b'g' if !is_root_user(&v) => {
                            return Err("only root can be asked for".into());
                        }
                        b'D' => s.cwd = Some(v),
                        _ => {}
                    }
                    break;
                }
                _ => return Err(format!("invalid option -- '{}'", c as char)),
            }
            j += 1;
        }
        i += 1;
    }
    while args.get(i).is_some_and(|a| is_var(a)) {
        s.env.push(args[i].clone());
        i += 1;
    }
    let cmd: Vec<Vec<u8>> = args[i..].to_vec();
    s.action = if version {
        Action::Version
    } else if help {
        Action::Help
    } else if cmd.is_empty() {
        match (validate, list, forget, shell) {
            (_, true, _, _) => Action::List,
            (true, _, _, _) => Action::Validate,
            (_, _, true, _) => Action::Forget,
            (_, _, _, true) => return Err("no shell without a terminal".into()),
            _ => return Err("a command is needed".into()),
        }
    } else if shell {
        let mut line = Vec::new();
        for (n, a) in cmd.iter().enumerate() {
            if n > 0 {
                line.push(b' ');
            }
            shell_quote(a, &mut line);
        }
        Action::Run(vec![b"/bin/sh".to_vec(), b"-c".to_vec(), line])
    } else {
        Action::Run(cmd)
    };
    Ok(s)
}

/// What the shim sends the helper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub keep_env: bool,
    /// Where to run: the app's folder, or `-D`'s.
    pub cwd: Vec<u8>,
    pub argv: Vec<Vec<u8>>,
    /// `NAME=VALUE`: the app's environment, which sudo's rules filter.
    pub env: Vec<Vec<u8>>,
    /// `NAME=VALUE` given before the command: set whatever `-E` says.
    pub set: Vec<Vec<u8>>,
}

impl Request {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        put(&mut out, MAGIC.as_bytes());
        put(&mut out, if self.keep_env { b"1" } else { b"0" });
        put(&mut out, &self.cwd);
        put(&mut out, self.argv.len().to_string().as_bytes());
        for a in &self.argv {
            put(&mut out, a);
        }
        for list in [&self.env, &self.set] {
            put(&mut out, list.len().to_string().as_bytes());
            for v in list {
                put(&mut out, v);
            }
        }
        out
    }

    /// Why the helper would refuse it, in words.
    pub fn check(&self) -> Result<(), String> {
        if self.argv.is_empty() || self.argv[0].is_empty() {
            return Err("a command is needed".into());
        }
        if self.argv.len() > MAX_ARGS {
            return Err("too many arguments".into());
        }
        let nul = |f: &Vec<u8>| f.contains(&0) || f.len() > MAX_FIELD;
        if self.argv.iter().any(nul) || nul(&self.cwd) {
            return Err("an argument is too long or holds a NUL byte".into());
        }
        if self.encode().len() > MAX_REQUEST {
            return Err("the command is too long".into());
        }
        Ok(())
    }

    /// A whole request, or `Ok(None)` while it is still coming.
    pub fn decode(b: &[u8]) -> Result<Option<Request>, Broken> {
        if b.len() > MAX_REQUEST {
            return Err(Broken);
        }
        let mut at = 0;
        let next = |at: &mut usize| -> Result<Option<&[u8]>, Broken> {
            match take(&b[*at..], MAX_FIELD)? {
                Some((f, n)) => {
                    *at += n;
                    Ok(Some(f))
                }
                None => Ok(None),
            }
        };
        let count = |f: &[u8], max: usize| -> Result<usize, Broken> {
            std::str::from_utf8(f)
                .ok()
                .and_then(|s| s.parse().ok())
                .filter(|&n| n <= max)
                .ok_or(Broken)
        };
        macro_rules! field {
            () => {
                match next(&mut at)? {
                    Some(f) => f,
                    None => return Ok(None),
                }
            };
        }
        if field!() != MAGIC.as_bytes() {
            return Err(Broken);
        }
        let keep_env = match field!() {
            b"0" => false,
            b"1" => true,
            _ => return Err(Broken),
        };
        let cwd = field!().to_vec();
        let argc = count(field!(), MAX_ARGS)?;
        if argc == 0 {
            return Err(Broken);
        }
        let mut argv = Vec::with_capacity(argc);
        for _ in 0..argc {
            argv.push(field!().to_vec());
        }
        let mut lists: [Vec<Vec<u8>>; 2] = [Vec::new(), Vec::new()];
        for list in &mut lists {
            let n = count(field!(), MAX_VARS)?;
            for _ in 0..n {
                let v = field!();
                if !is_var(v) || v.contains(&0) {
                    return Err(Broken);
                }
                list.push(v.to_vec());
            }
        }
        let [env, set] = lists;
        if at != b.len()
            || argv[0].is_empty()
            || argv.iter().any(|a| a.contains(&0))
            || cwd.contains(&0)
        {
            return Err(Broken);
        }
        Ok(Some(Request {
            keep_env,
            cwd,
            argv,
            env,
            set,
        }))
    }
}

/// The helper's answer to the shim.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Exit(i32),
    Refused(String),
}

impl Reply {
    pub fn line(&self) -> String {
        match self {
            Reply::Exit(c) => format!("x {c}\n"),
            Reply::Refused(why) => format!("r {}\n", one_line(why, 300)),
        }
    }

    pub fn parse(l: &str) -> Option<Reply> {
        let l = l.strip_suffix('\n').unwrap_or(l);
        if let Some(c) = l.strip_prefix("x ") {
            return c.parse().ok().map(Reply::Exit);
        }
        l.strip_prefix("r ").map(|w| Reply::Refused(w.to_string()))
    }
}

/// `s` on one line of at most `max` characters, control characters made
/// spaces.
pub fn one_line(s: &str, max: usize) -> String {
    let mut out: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(max)
        .collect();
    if s.chars().count() > max {
        out.push('\u{2026}');
    }
    out
}

/// The command as a person reads it: the program's name, then its
/// arguments.
pub fn command_text(argv: &[Vec<u8>]) -> String {
    let mut parts: Vec<String> = argv
        .iter()
        .map(|a| String::from_utf8_lossy(a).into_owned())
        .collect();
    if let Some(first) = parts.first_mut()
        && let Some((_, name)) = first.rsplit_once('/')
        && !name.is_empty()
    {
        *first = name.to_string();
    }
    one_line(&parts.join(" "), 160)
}

/// What the shell and root's helper say over [`ASK`], a line each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// helper: app `stem` wants `command` run as root; `retry` after a
    /// wrong password.
    Ask {
        stem: String,
        retry: bool,
        command: String,
    },
    /// helper: it runs; the question is over.
    Done,
    /// helper: too many wrong tries, for this many seconds.
    Locked(u64),
}

impl Ask {
    pub fn line(&self) -> String {
        match self {
            Ask::Ask {
                stem,
                retry,
                command,
            } => format!(
                "ask\t{stem}\t{}\t{}\n",
                u8::from(*retry),
                one_line(command, 200)
            ),
            Ask::Done => "done\n".into(),
            Ask::Locked(s) => format!("locked\t{s}\n"),
        }
    }

    pub fn parse(l: &str) -> Option<Ask> {
        let l = l.strip_suffix('\n').unwrap_or(l);
        let mut f = l.splitn(4, '\t');
        match f.next()? {
            "ask" => {
                let stem = f.next()?;
                let retry = match f.next()? {
                    "0" => false,
                    "1" => true,
                    _ => return None,
                };
                crate::unsandboxed::is_stem(stem).then(|| Ask::Ask {
                    stem: stem.to_string(),
                    retry,
                    command: f.next().unwrap_or_default().to_string(),
                })
            }
            "done" => Some(Ask::Done),
            "locked" => f.next()?.parse().ok().map(Ask::Locked),
            _ => None,
        }
    }
}

/// The shell's answer: `ok<TAB>password`, sized up front so it never moves
/// and leaves a copy behind. The caller wipes it.
pub fn answer_ok(pw: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(4 + pw.len());
    v.extend_from_slice(b"ok\t");
    v.extend_from_slice(pw);
    v.push(b'\n');
    v
}

pub const ANSWER_NO: &[u8] = b"no\n";

/// The shell's answer when it can't ask now: the screen is locked or off,
/// or another app is in front. Not the user's no.
pub fn answer_busy(why: &str) -> Vec<u8> {
    format!("busy\t{}\n", one_line(why, 100)).into_bytes()
}

/// The password in a shell's answer line (newline already gone), or None
/// for anything else.
pub fn answer_password(line: &[u8]) -> Option<&[u8]> {
    line.strip_prefix(b"ok\t")
}

/// Why the shell couldn't ask, in its answer line (newline already gone).
pub fn answer_busy_why(line: &[u8]) -> Option<String> {
    line.strip_prefix(b"busy\t")
        .map(|w| String::from_utf8_lossy(w).into_owned())
}

/// The variables a command run as root starts with, sudo's way:
/// `env_reset` keeps the terminal, the locale, the display and the stock
/// app contract's variables; `-E` keeps all but the loader's. PATH is
/// always `secure_path`, and the `SUDO_*` say who asked.
pub fn root_env(
    req: &Request,
    user: &str,
    uid: u32,
    gid: u32,
    command: &[u8],
) -> Vec<(Vec<u8>, Vec<u8>)> {
    let keep = |name: &[u8]| -> bool {
        if name.starts_with(b"LD_") || matches!(name, b"BASH_ENV" | b"ENV" | b"IFS") {
            return false;
        }
        req.keep_env
            || matches!(
                name,
                b"TERM"
                    | b"COLORTERM"
                    | b"LANG"
                    | b"LANGUAGE"
                    | b"TZ"
                    | b"DISPLAY"
                    | b"WAYLAND_DISPLAY"
                    | b"XAUTHORITY"
                    | b"XDG_RUNTIME_DIR"
            )
            || name.starts_with(b"LC_")
            || name.starts_with(b"LV_")
            || name.starts_with(b"APPLAUNCH_")
    };
    // As sudo: -E keeps the caller's HOME, else it is root's.
    let own_home = req.keep_env && req.env.iter().any(|v| v.starts_with(b"HOME="));
    let mut out: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    let mut set = |k: &[u8], v: &[u8]| {
        out.retain(|(n, _)| n != k);
        out.push((k.to_vec(), v.to_vec()));
    };
    for v in &req.env {
        if let Some(eq) = v.iter().position(|&b| b == b'=')
            && keep(&v[..eq])
        {
            set(&v[..eq], &v[eq + 1..]);
        }
    }
    for v in &req.set {
        if let Some(eq) = v.iter().position(|&b| b == b'=')
            && !v.starts_with(b"LD_")
        {
            set(&v[..eq], &v[eq + 1..]);
        }
    }
    set(b"PATH", SECURE_PATH.as_bytes());
    if !own_home {
        set(b"HOME", b"/root");
    }
    set(b"USER", b"root");
    set(b"LOGNAME", b"root");
    set(b"SHELL", b"/bin/sh");
    set(b"SUDO_USER", user.as_bytes());
    set(b"SUDO_UID", uid.to_string().as_bytes());
    set(b"SUDO_GID", gid.to_string().as_bytes());
    set(b"SUDO_HOME", format!("/home/{user}").as_bytes());
    set(b"SUDO_COMMAND", command);
    out
}

/// A command running as root now, from its file in [`JOBS`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    pub app: String,
    pub command: String,
}

/// What runs as root now, for the top bar's mark and the switcher.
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
            Some(Running {
                app: field("app").filter(|a| crate::unsandboxed::is_stem(a))?,
                command: field("command").unwrap_or_default(),
            })
        })
        .collect();
    out.sort_by(|a, b| (&a.app, &a.command).cmp(&(&b.app, &b.command)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &str) -> Vec<Vec<u8>> {
        s.split_whitespace()
            .map(|w| w.as_bytes().to_vec())
            .collect()
    }

    fn run(s: &str) -> Vec<Vec<u8>> {
        a(s)
    }

    #[test]
    fn the_options_apps_use_come_through() {
        let s = parse(&a("-n zero-net-mon-wifiscan scan wlan1")).unwrap();
        assert_eq!(
            s.action,
            Action::Run(run("zero-net-mon-wifiscan scan wlan1"))
        );
        assert!(!s.keep_env);
        let s = parse(&a("-nE -u root dtoverlay spi0-spidev2")).unwrap();
        assert_eq!(s.action, Action::Run(run("dtoverlay spi0-spidev2")));
        assert!(s.keep_env);
        let s = parse(&a("--user=root --preserve-env=PATH -- id -u")).unwrap();
        assert_eq!(s.action, Action::Run(run("id -u")));
        assert!(s.keep_env);
        let s = parse(&a("-uroot -p x true")).unwrap();
        assert_eq!(s.action, Action::Run(run("true")));
        let s = parse(&a("-D /tmp FOO=1 ls -l")).unwrap();
        assert_eq!(s.cwd.as_deref(), Some(&b"/tmp"[..]));
        assert_eq!(s.env, [b"FOO=1".to_vec()]);
        assert_eq!(s.action, Action::Run(run("ls -l")));
        // The command's own options are its own.
        let s = parse(&a("-n ls -u nobody")).unwrap();
        assert_eq!(s.action, Action::Run(run("ls -u nobody")));
    }

    #[test]
    fn no_command_is_a_probe_or_an_error() {
        assert_eq!(parse(&a("-v")).unwrap().action, Action::Validate);
        assert_eq!(parse(&a("-n -l")).unwrap().action, Action::List);
        assert_eq!(parse(&a("-k")).unwrap().action, Action::Forget);
        assert_eq!(parse(&a("-K")).unwrap().action, Action::Forget);
        assert_eq!(parse(&a("-V")).unwrap().action, Action::Version);
        assert!(parse(&a("-s")).is_err(), "no terminal for a shell");
        assert!(parse(&a("-n")).is_err());
        assert!(parse(&[]).is_err());
    }

    #[test]
    fn a_shell_option_runs_the_command_in_sh() {
        let s = parse(&a("-s echo a$b")).unwrap();
        assert_eq!(
            s.action,
            Action::Run(vec![
                b"/bin/sh".to_vec(),
                b"-c".to_vec(),
                b"echo a\\$b".to_vec()
            ])
        );
    }

    #[test]
    fn only_root_and_known_options() {
        assert!(parse(&a("-u pi id")).is_err());
        assert!(parse(&a("--user=nobody id")).is_err());
        assert!(parse(&a("-g pi id")).is_err());
        assert!(parse(&a("-x id")).is_err());
        assert!(parse(&a("--frobnicate id")).is_err());
        assert!(parse(&a("-u")).is_err(), "-u wants a user");
    }

    #[test]
    fn a_request_round_trips_and_refuses_junk() {
        let r = Request {
            keep_env: true,
            cwd: b"/usr/share/APPLaunch".to_vec(),
            argv: run("zero-net-mon-wifiscan list"),
            env: vec![b"TERM=dumb".to_vec(), b"A=b=c".to_vec()],
            set: vec![b"FOO=1".to_vec()],
        };
        assert!(r.check().is_ok());
        let b = r.encode();
        assert_eq!(Request::decode(&b), Ok(Some(r.clone())));
        // Every prefix is still coming, never an error.
        for n in 0..b.len() {
            assert_eq!(Request::decode(&b[..n]), Ok(None), "at {n}");
        }
        let mut more = b.clone();
        more.push(b'x');
        assert_eq!(Request::decode(&more), Err(Broken));
        let mut bad = r.clone();
        bad.env = vec![b"=x".to_vec()];
        assert_eq!(Request::decode(&bad.encode()), Err(Broken));
        bad = r.clone();
        bad.argv = vec![b"a\0b".to_vec()];
        assert!(bad.check().is_err());
        assert_eq!(Request::decode(&bad.encode()), Err(Broken));
        bad = r;
        bad.argv.clear();
        assert!(bad.check().is_err());
    }

    #[test]
    fn replies_and_asks_are_lines() {
        for r in [
            Reply::Exit(0),
            Reply::Exit(127),
            Reply::Refused("no grant".into()),
        ] {
            assert_eq!(Reply::parse(&r.line()), Some(r));
        }
        assert_eq!(
            Reply::Refused("a\nb".into()).line(),
            "r a b\n",
            "one line, whatever the reason holds"
        );
        let q = Ask::Ask {
            stem: "zero-net-mon".into(),
            retry: true,
            command: "zero-net-mon-wifiscan scan wlan1".into(),
        };
        assert_eq!(Ask::parse(&q.line()), Some(q));
        let tab = Ask::Ask {
            stem: "x".into(),
            retry: false,
            command: "a\tb".into(),
        };
        assert_eq!(
            Ask::parse(&tab.line()),
            Some(Ask::Ask {
                stem: "x".into(),
                retry: false,
                command: "a b".into(),
            })
        );
        let busy = answer_busy("the screen is locked");
        assert_eq!(
            answer_busy_why(busy.strip_suffix(b"\n").unwrap()).as_deref(),
            Some("the screen is locked")
        );
        assert_eq!(answer_password(&busy), None, "busy is no password");
        assert_eq!(Ask::parse("done\n"), Some(Ask::Done));
        assert_eq!(Ask::parse("locked\t20\n"), Some(Ask::Locked(20)));
        assert_eq!(Ask::parse("ask\t../x\t0\tls\n"), None);
        assert_eq!(Ask::parse("ask\tx\t2\tls\n"), None);
        let mut ok = answer_ok(b"pa\tss");
        assert_eq!(
            answer_password(ok.strip_suffix(b"\n").unwrap()),
            Some(&b"pa\tss"[..])
        );
        assert_eq!(answer_password(b"no"), None);
        crate::password::wipe(&mut ok);
    }

    #[test]
    fn the_command_reads_by_its_name() {
        assert_eq!(
            command_text(&run("/usr/bin/zero-net-mon-wifiscan scan wlan1")),
            "zero-net-mon-wifiscan scan wlan1"
        );
        assert_eq!(command_text(&[b"a\nb".to_vec()]), "a b");
    }

    #[test]
    fn root_starts_with_sudos_environment() {
        let mut r = Request {
            keep_env: false,
            cwd: b"/".to_vec(),
            argv: run("x"),
            env: vec![
                b"TERM=xterm".to_vec(),
                b"LV_LINUX_FBDEV_DEVICE=/dev/fb_lcd".to_vec(),
                b"HOME=/home/pi".to_vec(),
                b"SECRET=1".to_vec(),
                b"LD_PRELOAD=/x.so".to_vec(),
                b"PATH=/home/pi/bin".to_vec(),
            ],
            set: vec![b"MODE=fast".to_vec(), b"LD_LIBRARY_PATH=/x".to_vec()],
        };
        let get = |e: &[(Vec<u8>, Vec<u8>)], k: &str| {
            e.iter()
                .find(|(n, _)| n == k.as_bytes())
                .map(|(_, v)| String::from_utf8_lossy(v).into_owned())
        };
        let e = root_env(&r, "pi", 1000, 1000, b"/usr/bin/x");
        assert_eq!(get(&e, "TERM").as_deref(), Some("xterm"));
        assert_eq!(
            get(&e, "LV_LINUX_FBDEV_DEVICE").as_deref(),
            Some("/dev/fb_lcd")
        );
        assert_eq!(get(&e, "HOME").as_deref(), Some("/root"));
        assert_eq!(get(&e, "PATH").as_deref(), Some(SECURE_PATH));
        assert_eq!(get(&e, "SUDO_USER").as_deref(), Some("pi"));
        assert_eq!(get(&e, "SECRET"), None);
        assert_eq!(get(&e, "LD_PRELOAD"), None);
        assert_eq!(get(&e, "MODE").as_deref(), Some("fast"), "set on the line");
        assert_eq!(get(&e, "LD_LIBRARY_PATH"), None);
        r.keep_env = true;
        let e = root_env(&r, "pi", 1000, 1000, b"/usr/bin/x");
        assert_eq!(get(&e, "SECRET").as_deref(), Some("1"));
        assert_eq!(get(&e, "LD_PRELOAD"), None, "never the loader's");
        assert_eq!(get(&e, "PATH").as_deref(), Some(SECURE_PATH));
        assert_eq!(e.iter().filter(|(n, _)| n == b"HOME").count(), 1);
        assert_eq!(get(&e, "HOME").as_deref(), Some("/home/pi"), "-E keeps it");
    }

    #[test]
    fn a_leading_sudo_outside_a_sandbox_is_ours() {
        let mut a: Vec<std::ffi::OsString> = ["/usr/bin/sudo", "-n", "--", "/opt/x"]
            .map(Into::into)
            .into();
        own_sudo(&mut a);
        assert_eq!(a[0], format!("{SHIM_DIR}/sudo").as_str());
        assert_eq!(a[3], "/opt/x");
        let mut b: Vec<std::ffi::OsString> = ["/opt/x", "sudo"].map(Into::into).into();
        own_sudo(&mut b);
        assert_eq!(b[0], "/opt/x", "only a leading one");
        let mut c: Vec<std::ffi::OsString> = Vec::new();
        own_sudo(&mut c);
        // A third-party app's Exec, through sh as the launcher runs it.
        let mut d: Vec<std::ffi::OsString> = ["/bin/sh", "-c", "/usr/bin/sudo -n -- /opt/x"]
            .map(Into::into)
            .into();
        own_sudo(&mut d);
        assert_eq!(d[2], format!("{SHIM_DIR}/sudo -n -- /opt/x").as_str());
        let mut e: Vec<std::ffi::OsString> = ["/bin/sh", "-c", "/opt/sudo-ish sudo"]
            .map(Into::into)
            .into();
        own_sudo(&mut e);
        assert_eq!(e[2], "/opt/sudo-ish sudo", "only the line's first word");
    }

    #[test]
    fn the_list_takes_stems_only() {
        let t = blocked_text(&["zero-net-mon".into(), "../x".into()]);
        assert_eq!(crate::unsandboxed::parse(&t), ["zero-net-mon"]);
    }

    #[test]
    fn running_commands_are_read_by_app() {
        let d = std::env::temp_dir().join(format!("gh0st-root-jobs-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("42"), "app zero-net-mon\ncommand wifiscan list\n").unwrap();
        std::fs::write(d.join("43"), "app ../x\ncommand y\n").unwrap();
        std::fs::write(d.join("tmp"), "app z\n").unwrap();
        assert_eq!(
            running(&d),
            [Running {
                app: "zero-net-mon".into(),
                command: "wifiscan list".into()
            }]
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}
