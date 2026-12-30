//! Autostart end to end: the real shell under `--sim` opens a background
//! app behind home, leaves apps that are not background alone, and brings
//! the hidden app to the front when the user picks it.

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// A linked app. It logs its argv and every message, and answers `pause`.
const APP: &str = r#"#!/usr/bin/env python3
import os, select, socket, sys, time
d = os.environ["SIM_DIR"]
me = os.path.basename(sys.argv[0])
def log(*a):
    with open(d + "/log", "a") as f:
        f.write(" ".join((me,) + a) + "\n")
log("argv", *sys.argv[1:])
s = socket.socket(fileno=int(os.environ["GH0ST_SHELL_FD"]))
def send(*f):
    s.send("\t".join(f).encode())
send("hello", "2")
def pump(t):
    r, _, _ = select.select([s], [], [], t)
    if not r:
        return
    m = s.recv(8192)
    if not m:
        sys.exit(0)
    f = m.decode("utf-8", "replace").split("\t")
    if f[0] == "pause":
        send("paused")
    log("got", *f)
while True:
    pump(None)
"#;

struct Sim {
    dir: PathBuf,
}

impl Sim {
    fn new(name: &str) -> Sim {
        let dir =
            std::env::temp_dir().join(format!("gh0st-autostart-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let config = dir.join("home/.config/cardputerzero");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(
            config.join("config.json"),
            "{\"gh0st\": {\"lock\": {\"password\": false}}}",
        )
        .unwrap();
        for d in ["frames", "ours", "stock", "icons"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        Sim { dir }
    }

    fn app(&self, name: &str, label: &str, extra: &str) {
        let exe = self.dir.join(name);
        std::fs::write(&exe, APP).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(
            self.dir.join("ours").join(format!("{name}.desktop")),
            format!(
                "[Desktop Entry]\nType=Application\nName={label}\nExec={}\n{extra}",
                exe.display()
            ),
        )
        .unwrap();
    }

    /// Runs the shell over `keys`; returns the apps' log and the shell's.
    fn run(&self, keys: &str) -> (String, String) {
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
        let log = std::fs::read_to_string(self.dir.join("log")).unwrap_or_default();
        let shell = String::from_utf8_lossy(&out.stderr).into_owned();
        (log, shell)
    }
}

impl Drop for Sim {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn autostart_starts_a_background_app_hidden_and_resumes_it_on_open() {
    let s = Sim::new("hidden");
    s.app(
        "a",
        "Alpha",
        "X-Gh0st-Background=true\nX-Gh0st-Autostart=true\n",
    );
    s.app("b", "Beta", "X-Gh0st-Autostart=true\n");
    let (log, shell) = s.run("wait 800\nenter\nwait 800\n");
    assert!(log.contains("a argv"), "{log}\n{shell}");
    assert!(
        !log.contains("b argv"),
        "not a background app, so no autostart: {log}\n{shell}"
    );
    let pause = log.find("a got pause").expect(&log);
    let resume = log.find("a got resume").expect(&log);
    assert!(pause < resume, "{log}");
    assert!(shell.contains("started Alpha"), "{shell}");
    assert!(!shell.contains("started Beta"), "{shell}");
    assert!(shell.contains("resumed Alpha"), "{shell}");
}
