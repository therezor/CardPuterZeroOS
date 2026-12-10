//! Media keys end to end: the real shell under `--sim`, keys from a script,
//! and a fake app that speaks the link. Under `--sim` there is no session,
//! so the shell logs each `player` line it would send.

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// A linked app. It answers `pause` and follows `$SIM_DIR/<name>.plan`:
/// `wait <ms>` and `send <fields>` (tab-separated).
const APP: &str = r#"#!/usr/bin/env python3
import os, select, socket, sys, time
d = os.environ["SIM_DIR"]
me = os.path.basename(sys.argv[0])
s = socket.socket(fileno=int(os.environ["GH0ST_SHELL_FD"]))
def send(*f):
    s.send("\t".join(f).encode())
send("hello", "4")
def pump(t):
    r, _, _ = select.select([s], [], [], t)
    if not r:
        return
    m = s.recv(8192)
    if not m:
        sys.exit(0)
    if m.split(b"\t")[0] == b"pause":
        send("paused")
for line in open(d + "/" + me + ".plan").read().splitlines():
    verb, _, rest = line.partition(" ")
    if verb == "wait":
        end = time.monotonic() + int(rest) / 1000
        while time.monotonic() < end:
            pump(end - time.monotonic())
    elif verb == "send":
        send(*rest.split("\t"))
while True:
    pump(None)
"#;

struct Sim {
    dir: PathBuf,
}

impl Sim {
    /// With more top-level keys in config.json: `"dark_time": 1, `.
    fn with(name: &str, top: &str) -> Sim {
        let dir = std::env::temp_dir().join(format!("gh0st-player-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let config = dir.join("home/.config/cardputerzero");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(
            config.join("config.json"),
            format!("{{{top}\"gh0st\": {{\"lock\": {{\"password\": false}}}}}}"),
        )
        .unwrap();
        for d in ["frames", "ours", "stock", "icons"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        Sim { dir }
    }

    /// One of our apps, `name`, following `plan`.
    fn app(&self, name: &str, plan: &[&str]) {
        let exe = self.dir.join(name);
        std::fs::write(&exe, APP).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(
            self.dir.join("ours").join(format!("{name}.desktop")),
            format!(
                "[Desktop Entry]\nType=Application\nName={name}\nExec={}\n",
                exe.display()
            ),
        )
        .unwrap();
        std::fs::write(self.dir.join(format!("{name}.plan")), plan.join("\n")).unwrap();
    }

    /// The shell's log over `keys`.
    fn run(&self, keys: &str) -> String {
        let mut child = Command::new(env!("CARGO_BIN_EXE_gh0st"))
            .args(["shell", "--sim"])
            .arg(self.dir.join("frames"))
            .env("HOME", self.dir.join("home"))
            .env("XDG_CONFIG_HOME", self.dir.join("home/.config"))
            .env("GH0ST_APPS_OURS", self.dir.join("ours"))
            .env("GH0ST_APPS_STOCK", self.dir.join("stock"))
            .env("GH0ST_ICON_ROOT", self.dir.join("icons"))
            .env("GH0ST_LOG", "debug")
            .env("SIM_DIR", &self.dir)
            .env("GH0ST_CLOCK", "9:41")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        {
            use std::io::Write;
            let mut stdin = child.stdin.take().unwrap();
            stdin.write_all(keys.as_bytes()).unwrap();
        }
        let out = child.wait_with_output().unwrap();
        String::from_utf8_lossy(&out.stderr).into_owned()
    }
}

impl Drop for Sim {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn verbs(log: &str) -> Vec<&str> {
    log.lines()
        .filter_map(|l| l.strip_prefix("gh0st shell: player "))
        .collect()
}

#[test]
fn media_keys_reach_the_player_from_home_and_over_an_app() {
    let s = Sim::with("home", "");
    s.app("a", &["wait 20000"]);
    let log = s.run("wait 600\nplaypause\nprevious\nenter\nwait 800\nnext\nstop\nwait 300\n");
    assert_eq!(verbs(&log), ["toggle", "previous", "next", "stop"], "{log}");
}

#[test]
fn an_app_that_takes_the_media_keys_keeps_them_while_in_front() {
    let s = Sim::with("claim", "");
    s.app("kbd", &["send media\t1", "wait 20000"]);
    // In front: its own. Behind, from home: the player's again.
    let log =
        s.run("wait 600\nenter\nwait 800\nprevious\nwait 300\nfn+tab\nwait 800\nnext\nwait 300\n");
    assert_eq!(verbs(&log), ["next"], "{log}");
}

#[test]
fn in_the_dark_a_media_key_plays_and_the_screen_stays_dark() {
    let s = Sim::with("dark", "\"dark_time\": 1, ");
    // Fn held for Fn+W, as the keyboard sends it: Fn alone doesn't wake.
    let log = s.run("wait 2500\ndown fn\nprevious\nup fn\nwait 600\n");
    assert_eq!(verbs(&log), ["previous"], "{log}");
    let dark = log.find("gh0st shell: dark").expect(&log);
    assert!(log[..dark].contains("flushed"), "{log}");
    let after = &log[dark..];
    assert!(!after.contains("gh0st shell: lit"), "woken:\n{log}");
    assert!(!after.contains("flushed"), "a frame in the dark:\n{log}");
}

#[test]
fn in_the_dark_fn_alone_wakes_on_its_release() {
    let s = Sim::with("fn", "\"dark_time\": 1, ");
    let log = s.run("wait 2500\ndown fn\nwait 100\nup fn\nwait 600\n");
    assert!(verbs(&log).is_empty(), "{log}");
    let dark = log.find("gh0st shell: dark").expect(&log);
    assert!(
        log[dark..].contains("gh0st shell: lit"),
        "still dark:\n{log}"
    );
}
