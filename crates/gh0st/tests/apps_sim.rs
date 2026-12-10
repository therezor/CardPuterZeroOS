//! A launcher app keeps its version over another archive's package of its
//! name: the real `gh0st update install` with fake apt-get, apt-cache,
//! dpkg-query and dpkg first on PATH. Nothing on the host changes.

use gh0st_core::update::{Group, Outcome, Package, Restart, State};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

/// `upgradable` holds `name from to origin` lines. A package the
/// preferences pin (`Dir::Etc::Preferences`) stays where it is, as apt
/// keeps a version pinned above 1000. A real upgrade logs what it takes.
const APT_GET: &str = r#"#!/bin/sh
echo "apt-get $*" >> "$FAKE/log"
sim=; verb=; pref=
for a in "$@"; do
    case $a in
        -s) sim=1 ;;
        Dir::Etc::Preferences=*) pref=${a#Dir::Etc::Preferences=} ;;
        -*|*=*) ;;
        install|upgrade|clean|update|remove|autoremove) [ -z "$verb" ] && verb=$a ;;
    esac
done
pinned() { [ -n "$pref" ] && [ -e "$pref" ] && grep -qx "Package: $1" "$pref"; }
[ "$verb" = upgrade ] || exit 0
: > "$FAKE/left"
while read -r n from to origin; do
    if pinned "$n"; then
        echo "$n $from $to $origin" >> "$FAKE/left"
    elif [ -n "$sim" ]; then
        echo "Inst $n [$from] ($to $origin:13/stable [arm64])"
    else
        echo "upgraded $n" >> "$FAKE/log"
    fi
done < "$FAKE/upgradable"
[ -n "$sim" ] || mv "$FAKE/left" "$FAKE/upgradable"
exit 0
"#;

const OK: &str = "#!/bin/sh\nexit 0\n";

struct Sim {
    dir: PathBuf,
}

impl Sim {
    fn new(name: &str) -> Sim {
        let dir = std::env::temp_dir().join(format!("gh0st-apps-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for d in [
            "bin",
            "state",
            "run",
            "notify",
            "migrations",
            "power",
            "store",
            "info",
        ] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        for (n, body) in [
            ("apt-get", APT_GET),
            ("apt-cache", OK),
            ("dpkg-query", OK),
            ("dpkg", OK),
        ] {
            let p = dir.join("bin").join(n);
            std::fs::write(&p, body).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::fs::write(dir.join("status"), "").unwrap();
        Sim { dir }
    }

    /// Updates waiting, as a check listed them.
    fn waiting(&self, list: &[(&str, &str, &str, &str)]) {
        let lines: String = list
            .iter()
            .map(|(n, f, t, o)| format!("{n} {f} {t} {o}\n"))
            .collect();
        std::fs::write(self.dir.join("upgradable"), lines).unwrap();
        let st = State {
            checked: now(),
            packages: list
                .iter()
                .map(|(n, f, t, _)| Package {
                    name: n.to_string(),
                    from: f.to_string(),
                    to: t.to_string(),
                    size: 1000,
                    group: Group::System,
                    restart: Restart::None,
                    summary: String::new(),
                })
                .collect(),
            ..State::default()
        };
        std::fs::write(self.dir.join("state/state"), st.text()).unwrap();
    }

    /// dpkg's file list for `name`, with an app in the launcher's folder
    /// when `app`.
    fn package(&self, name: &str, app: bool) {
        let mut list = format!("/.\n/usr\n/usr/share/doc/{name}\n");
        if app {
            list += "/usr/share/APPLaunch\n/usr/share/APPLaunch/applications\n";
            list += &format!("/usr/share/APPLaunch/applications/{name}.desktop\n");
        }
        std::fs::write(self.dir.join("info").join(format!("{name}.list")), list).unwrap();
    }

    fn install(&self) -> State {
        let path = format!(
            "{}:{}",
            self.dir.join("bin").display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let out = Command::new(env!("CARGO_BIN_EXE_gh0st"))
            .args(["update", "install"])
            .env("PATH", path)
            .env("FAKE", &self.dir)
            .env("GH0ST_UPDATE_STATE", self.dir.join("state"))
            .env("GH0ST_UPDATE_RUN", self.dir.join("run"))
            .env("GH0ST_NOTIFY_SYSTEM", self.dir.join("notify"))
            .env("GH0ST_MIGRATIONS", self.dir.join("migrations"))
            .env("GH0ST_POWER_SUPPLY", self.dir.join("power"))
            .env("GH0ST_STORE_STATE", self.dir.join("store"))
            .env("GH0ST_DPKG_STATUS", self.dir.join("status"))
            .env("GH0ST_DPKG_INFO", self.dir.join("info"))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        State::read(&self.dir.join("state/state"))
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("log")).unwrap_or_default()
    }
}

impl Drop for Sim {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

#[test]
fn a_store_app_keeps_its_version_over_a_debian_package_of_its_name() {
    let sim = Sim::new("store");
    sim.package("2048", true);
    sim.package("libssl3t64", false);
    sim.package("gh0st-m5-appstore", true);
    sim.waiting(&[
        ("2048", "0.1.0-m5stack1", "1.0.3-1", "Debian"),
        ("libssl3t64", "3.5.9-1", "3.5.10-1", "Debian-Security"),
        ("gh0st-m5-appstore", "1", "2", "Gh0st"),
    ]);
    let st = sim.install();
    assert_eq!(st.outcome, Outcome::Ok, "{}", st.why);
    let log = sim.log();
    assert!(log.contains("upgraded libssl3t64\n"), "{log}");
    assert!(log.contains("upgraded gh0st-m5-appstore\n"), "ours: {log}");
    assert!(!log.contains("upgraded 2048"), "the app stays: {log}");
    assert!(
        st.packages.is_empty(),
        "nothing waits, the app included: {:?}",
        st.packages
    );
    let pins = std::fs::read_to_string(sim.dir.join("run/apps.pref")).unwrap();
    assert_eq!(
        pins,
        "Package: 2048\nPin: version 0.1.0-m5stack1\nPin-Priority: 1001\n\n"
    );
    assert!(
        log.lines()
            .filter(|l| l.contains(" upgrade") && !l.contains(" -s "))
            .all(|l| l.contains("Dir::Etc::Preferences=")),
        "the real upgrade reads the pins: {log}"
    );
}

#[test]
fn without_an_app_in_the_way_nothing_is_pinned() {
    let sim = Sim::new("plain");
    sim.package("tzdata", false);
    sim.waiting(&[("tzdata", "1", "2", "Debian")]);
    let st = sim.install();
    assert_eq!(st.outcome, Outcome::Ok, "{}", st.why);
    assert!(sim.log().contains("upgraded tzdata\n"), "{}", sim.log());
    assert!(!sim.dir.join("run/apps.pref").exists());
}
