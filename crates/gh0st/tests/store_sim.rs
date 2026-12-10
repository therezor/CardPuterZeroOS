//! The Store's engine end to end: the real `gh0st store job` with a fake
//! curl that serves a folder in place of M5's servers, and a fake apt-get
//! that logs. Nothing on the host changes. Real installs as root are
//! checked in the build container (docs/store.md).

use gh0st_core::store::{About, Catalog, Icons, Outcome, State};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

/// Copies `$SITE/<name>` to the `-o` file, as curl -f would; exit 22 when
/// the site lacks it, 7 when `$FAKE/offline` exists. With `-K` it serves
/// each `url` and `output` pair of the config and prints `-w`'s line for
/// each, as `--parallel` does.
const CURL: &str = r#"#!/bin/sh
echo "curl $*" >> "$FAKE/log"
[ -e "$GH0ST_STORE_RUN/progress" ] && cp "$GH0ST_STORE_RUN/progress" "$FAKE/progress-seen"
[ -e "$FAKE/offline" ] && exit 7
out=; url=; next=; cfg=
for a in "$@"; do
    if [ "$next" = o ]; then out=$a; next=; continue; fi
    if [ "$next" = K ]; then cfg=$a; next=; continue; fi
    if [ "$next" = url ]; then url=$a; continue; fi
    case $a in -o) next=o ;; -K) next=K ;; --) next=url ;; esac
done
serve() { name=${1##*/}; [ -f "$SITE/$name" ] || return 22; cp "$SITE/$name" "$2"; }
if [ -n "$cfg" ]; then
    code=0
    while read -r key _ val; do
        val=${val#\"}; val=${val%\"}
        case $key in
            url) u=$val ;;
            output)
                echo "icon $u" >> "$FAKE/log"
                if serve "$u" "$val"; then echo "0 $val"; else echo "22 $val"; code=22; fi ;;
        esac
    done < "$cfg"
    exit $code
fi
serve "$url" "$out" || exit 22
"#;

/// Logs. A real remove empties the status file, as if dpkg removed the
/// one app it lists. A simulated install lists each package as new, fails
/// on one with a `$FAKE/broken-<name>`, and removes a package for one with
/// a `$FAKE/removes-<name>`.
const APT_GET: &str = r#"#!/bin/sh
echo "apt-get $*" >> "$FAKE/log"
if [ "$1 $3" = "-s install" ]; then
    shift 4
    for a in "$@"; do [ -e "$FAKE/broken-$a" ] && { echo "E: Unable to locate package $a"; exit 100; }; done
    for a in "$@"; do
        case $a in
            /*) echo "Inst acidzero (0.2.0 local-deb [arm64])" ;;
            *) echo "Inst $a (2 Debian:13 [arm64])"
               [ -e "$FAKE/removes-$a" ] && echo "Remv udisks2 [1]" ;;
        esac
    done
    exit 0
fi
case "$1 $2" in "remove -y") : > "$GH0ST_DPKG_STATUS" ;; esac
exit 0
"#;

/// The deb the site serves is the one the catalog pins: its control says
/// so, at `$FAKE/deb-version` or 0.2.0.
const DPKG_DEB: &str = r#"#!/bin/sh
v=$(cat "$FAKE/deb-version" 2>/dev/null || echo 0.2.0)
printf 'Package: acidzero\nVersion: %s\n' "$v"
"#;

const APT_MARK: &str = "#!/bin/sh\necho \"apt-mark $*\" >> \"$FAKE/log\"\n";

struct Sim {
    dir: PathBuf,
}

/// One app of a registry this test publishes.
struct Entry {
    package: &'static str,
    version: &'static str,
    sha256: String,
    size: usize,
}

impl Entry {
    fn new(package: &'static str) -> Entry {
        Entry {
            package,
            version: "0.2.0",
            sha256: "e".repeat(64),
            size: 58_940,
        }
    }
}

const POOL: &str = "https://raw.githubusercontent.com/CardputerZero/packages/main/pool/main";
const RELEASE: &str = "https://github.com/CardputerZero/packages/releases/download/apt-pool";

/// M5's registry, schema 2, with these apps.
fn registry(apps: &[Entry], description: &str) -> String {
    let apps: Vec<String> = apps
        .iter()
        .map(|e| {
            let (p, v) = (e.package, e.version);
            format!(
                r#"{{"title": "AcidZero", "summary": "Synth", "description": "{description}",
                "categories": ["Games"], "author": {{"display_name": "me"}}, "version": "{v}",
                "license": "MIT", "share_code": "ACID",
                "download": {{"type": "deb", "package": "{p}", "sha256": "{}", "size": {},
                  "url": "{RELEASE}/{p}_{v}_arm64.deb"}},
                "permissions": {{"network": true}},
                "icon": "{POOL}/{p}/{p}_icon.png",
                "screenshots": ["{POOL}/{p}/screenshots/{p}-0.png"]}}"#,
                e.sha256, e.size
            )
        })
        .collect();
    format!(r#"{{"schema_version": 2, "apps": [{}]}}"#, apps.join(","))
}

/// A small PNG, as M5's icons are.
fn icon_png() -> Vec<u8> {
    gh0st_ui::wallpaper::encode(&gh0st_ui::wallpaper::Picture {
        w: 96,
        h: 96,
        px: vec![[200.0, 40.0, 40.0]; 96 * 96],
    })
}

fn sha256(data: &[u8]) -> String {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let p = std::env::temp_dir().join(format!("gh0st-store-sha-{}-{n}", std::process::id()));
    std::fs::write(&p, data).unwrap();
    let h = gh0st_core::store::file_sha256(&p).unwrap();
    std::fs::remove_file(&p).unwrap();
    h
}

impl Sim {
    fn new(name: &str) -> Sim {
        let dir = std::env::temp_dir().join(format!("gh0st-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for d in [
            "bin", "site", "state", "run", "cache", "urun", "notify", "info",
        ] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        for (n, body) in [
            ("curl", CURL),
            ("apt-get", APT_GET),
            ("dpkg-deb", DPKG_DEB),
            ("apt-mark", APT_MARK),
        ] {
            let p = dir.join("bin").join(n);
            std::fs::write(&p, body).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::fs::write(dir.join("status"), "").unwrap();
        Sim { dir }
    }

    fn site(&self, name: &str, data: impl AsRef<[u8]>) {
        std::fs::write(self.dir.join("site").join(name), data).unwrap();
    }

    /// Publishes a registry with acidzero, its icon and no deb.
    fn publish(&self, description: &str) {
        self.site(
            "registry.json",
            registry(&[Entry::new("acidzero")], description),
        );
        self.site("acidzero_icon.png", icon_png());
    }

    /// The registry of [`publish`](Sim::publish), with a deb on the site
    /// that matches it.
    fn publish_deb(&self) {
        self.publish_version("0.2.0");
    }

    /// acidzero at `version`, its deb the only one on the site, as M5
    /// deletes an app's old deb when it publishes the next.
    fn publish_version(&self, version: &'static str) {
        for f in std::fs::read_dir(self.dir.join("site")).unwrap() {
            let f = f.unwrap().path();
            if f.extension().is_some_and(|e| e == "deb") {
                std::fs::remove_file(f).unwrap();
            }
        }
        let deb = format!("not really acidzero {version}");
        self.site(&format!("acidzero_{version}_arm64.deb"), &deb);
        std::fs::write(self.dir.join("deb-version"), version).unwrap();
        let e = Entry {
            version,
            sha256: sha256(deb.as_bytes()),
            size: deb.len(),
            ..Entry::new("acidzero")
        };
        self.site("registry.json", registry(&[e], "A synth."));
        self.site("acidzero_icon.png", icon_png());
    }

    fn set(&self, what: &str, on: bool) {
        let p = self.dir.join(what);
        if on {
            std::fs::write(p, b"").unwrap();
        } else {
            let _ = std::fs::remove_file(p);
        }
    }

    fn job(&self, job: &str) -> State {
        std::fs::write(self.dir.join("run/job"), job).unwrap();
        let path = format!(
            "{}:{}",
            self.dir.join("bin").display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let out = Command::new(env!("CARGO_BIN_EXE_gh0st"))
            .args(["store", "job"])
            .env("PATH", path)
            .env("FAKE", &self.dir)
            .env("SITE", self.dir.join("site"))
            .env("GH0ST_STORE_REGISTRY", "https://m5.example/registry.json")
            .env(
                "GH0ST_STORE_CN_REGISTRY",
                "https://cn.example/cn-registry.json",
            )
            .env("GH0ST_DPKG_INFO", self.dir.join("info"))
            .env("GH0ST_STORE_STATE", self.dir.join("state"))
            .env("GH0ST_STORE_RUN", self.dir.join("run"))
            .env("GH0ST_STORE_CACHE", self.dir.join("cache"))
            .env("GH0ST_UPDATE_RUN", self.dir.join("urun"))
            .env("GH0ST_POWER_SUPPLY", self.dir.join("power"))
            .env("GH0ST_NOTIFY_SYSTEM", self.dir.join("notify"))
            .env("GH0ST_DPKG_STATUS", self.dir.join("status"))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            !self.dir.join("run/job").exists(),
            "the job is gone once read"
        );
        State::parse(&std::fs::read_to_string(self.dir.join("state/state")).unwrap())
    }

    fn catalog(&self) -> Option<String> {
        std::fs::read_to_string(self.dir.join("state/catalog")).ok()
    }

    fn about(&self) -> Option<String> {
        std::fs::read_to_string(self.dir.join("state/about")).ok()
    }

    fn icons(&self) -> Option<Icons> {
        Icons::parse(std::fs::read(self.dir.join("state/icons")).ok()?)
    }

    fn app(&self) -> gh0st_core::store::App {
        let c = Catalog::parse(&self.catalog().unwrap()).unwrap();
        c.find("acidzero").unwrap().clone()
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

#[test]
fn a_refresh_builds_the_catalog_from_m5s_list() {
    let sim = Sim::new("refresh");
    sim.publish("A synth.");
    let st = sim.job("refresh\nmirror auto\n");
    assert_eq!((st.op.as_str(), st.outcome), ("refresh", Outcome::Ok));
    assert!(st.refreshed > 0 && st.ended > 0);
    let c = Catalog::parse(&sim.catalog().unwrap()).unwrap();
    assert!(c.date >= st.refreshed && c.expires >= c.date + 29 * 86_400);
    let a = sim.app();
    assert_eq!(
        (a.version.as_str(), a.title.as_str()),
        ("0.2.0", "AcidZero")
    );
    assert_eq!(a.flags.text(), "network");
    assert!(a.desktop.is_empty() && a.cn_url.is_empty());
    let about = About::find(&sim.about().unwrap(), "acidzero").unwrap();
    assert_eq!(about.description, "A synth.");
    assert_eq!(about.shots[0].0, "-");
    assert!(c.about.matches(&sim.dir.join("state/about")));
    assert!(c.icons.matches(&sim.dir.join("state/icons")));
    let icon = sim.icons().unwrap();
    let png = icon.png("acidzero").unwrap();
    assert_eq!(gh0st_ui::image::png_size(png), Some((48, 48)));
    let log = sim.log();
    assert!(log.contains("--proto =https"), "{log}");
    assert!(
        log.contains("icon https://raw.githubusercontent.com/"),
        "{log}"
    );
    assert!(
        !sim.dir.join("run/progress").exists(),
        "progress goes at the end"
    );

    // Again: the icon comes from the cache.
    std::fs::write(sim.dir.join("log"), "").unwrap();
    let again = sim.job("refresh\nmirror auto\n");
    assert_eq!(again.outcome, Outcome::Ok);
    assert!(again.ended >= st.ended);
    assert!(!sim.log().contains("icon "), "{}", sim.log());
    assert_eq!(sim.icons().unwrap().png("acidzero"), Some(png));

    // A new version may bring a new icon at the same URL.
    let reg = std::fs::read_to_string(sim.dir.join("site/registry.json")).unwrap();
    sim.site("registry.json", reg.replace("\"0.2.0\"", "\"0.3.0\""));
    sim.job("refresh\nmirror auto\n");
    assert!(sim.log().contains("icon "), "{}", sim.log());
}

#[test]
fn an_update_posts_one_notice_and_it_goes_when_none_are_left() {
    let sim = Sim::new("notice");
    std::fs::write(
        sim.dir.join("status"),
        "Package: acidzero\nStatus: install ok installed\nVersion: 0.1.0\n\n",
    )
    .unwrap();
    sim.publish("A synth.");
    sim.job("refresh\nmirror auto\n");
    let notice = std::fs::read_to_string(sim.dir.join("notify/gh0st-store.apps")).unwrap();
    assert!(notice.contains("1 app update"), "{notice}");
    assert!(notice.contains("AcidZero"), "{notice}");
    std::fs::write(
        sim.dir.join("status"),
        "Package: acidzero\nStatus: install ok installed\nVersion: 0.2.0\n\n",
    )
    .unwrap();
    sim.job("refresh\nmirror auto\n");
    assert!(!sim.dir.join("notify/gh0st-store.apps").exists());
}

#[test]
fn a_list_this_version_cant_read_changes_nothing() {
    let sim = Sim::new("schema");
    sim.publish("Old.");
    sim.job("refresh\nmirror auto\n");
    let old = sim.catalog().unwrap();
    for bad in [
        registry(&[Entry::new("acidzero")], "New.")
            .replace("\"schema_version\": 2", "\"schema_version\": 3"),
        "{\"schema_version\": 2, \"apps\": [".to_string(),
    ] {
        sim.site("registry.json", bad);
        let st = sim.job("refresh\nmirror auto\n");
        assert_eq!(st.outcome, Outcome::Failed, "{}", st.detail);
        assert_eq!(sim.catalog().as_deref(), Some(old.as_str()));
        assert!(sim.about().unwrap().contains("Old."));
    }
}

#[test]
fn an_empty_or_shrunken_list_keeps_the_old_one() {
    let sim = Sim::new("shrunk");
    let three = [
        Entry::new("acidzero"),
        Entry::new("bsnake"),
        Entry::new("czero"),
    ];
    sim.site("registry.json", registry(&three, "Old."));
    sim.job("refresh\nmirror auto\n");
    let old = sim.catalog().unwrap();
    assert_eq!(Catalog::parse(&old).unwrap().apps.len(), 3);
    sim.site("registry.json", registry(&three[..1], "New."));
    let st = sim.job("refresh\nmirror auto\n");
    assert_eq!(st.outcome, Outcome::Failed);
    assert!(st.detail.contains("down from 3"), "{}", st.detail);
    sim.site("registry.json", registry(&[], "New."));
    assert_eq!(sim.job("refresh\nmirror auto\n").outcome, Outcome::Failed);
    assert_eq!(sim.catalog().as_deref(), Some(old.as_str()));
    // Two of three is still most of it.
    sim.site("registry.json", registry(&three[..2], "New."));
    assert_eq!(sim.job("refresh\nmirror auto\n").outcome, Outcome::Ok);
}

#[test]
fn chinas_list_gives_its_urls_and_its_absence_none() {
    let sim = Sim::new("china");
    sim.publish("A synth.");
    let url = "https://cardputer-zero-repo.oss-cn-shenzhen.aliyuncs.com/packages/pool/main/acidzero/acidzero_0.2.0_arm64.deb";
    sim.site(
        "cn-registry.json",
        format!(
            r#"{{"schema_version": 2, "apps": [{{"download": {{"package": "acidzero", "sha256": "{}", "url": "{url}"}}}}]}}"#,
            "e".repeat(64)
        ),
    );
    assert_eq!(sim.job("refresh\nmirror auto\n").outcome, Outcome::Ok);
    assert_eq!(sim.app().cn_url, url);
    // GitHub's users don't fetch it.
    std::fs::write(sim.dir.join("log"), "").unwrap();
    sim.job("refresh\nmirror github\n");
    assert!(!sim.log().contains("cn-registry"), "{}", sim.log());
    assert!(sim.app().cn_url.is_empty());
    // Gone: the list still builds, without it.
    std::fs::remove_file(sim.dir.join("site/cn-registry.json")).unwrap();
    assert_eq!(sim.job("refresh\nmirror china\n").outcome, Outcome::Ok);
    assert!(sim.app().cn_url.is_empty());
}

#[test]
fn a_bad_icon_is_left_out_and_a_missing_one_asked_again() {
    let sim = Sim::new("icons");
    sim.publish("A synth.");
    sim.site("acidzero_icon.png", b"not a png");
    assert_eq!(sim.job("refresh\nmirror auto\n").outcome, Outcome::Ok);
    assert_eq!(sim.icons().unwrap().png("acidzero"), None);
    // Fetched once: a bad icon isn't fetched every day.
    std::fs::write(sim.dir.join("log"), "").unwrap();
    sim.job("refresh\nmirror auto\n");
    assert!(!sim.log().contains("icon "), "{}", sim.log());

    // A new URL is a new icon; one that didn't come is asked for again.
    let reg = std::fs::read_to_string(sim.dir.join("site/registry.json")).unwrap();
    sim.site(
        "registry.json",
        reg.replace("acidzero_icon.png", "new_icon.png"),
    );
    sim.job("refresh\nmirror auto\n");
    assert!(sim.log().contains("icon ") && sim.log().contains("new_icon.png"));
    std::fs::write(sim.dir.join("log"), "").unwrap();
    sim.site("new_icon.png", icon_png());
    sim.job("refresh\nmirror auto\n");
    assert!(sim.log().contains("new_icon.png"), "{}", sim.log());
    assert!(sim.icons().unwrap().png("acidzero").is_some());
    let cached: Vec<_> = std::fs::read_dir(sim.dir.join("state/icon-cache"))
        .unwrap()
        .collect();
    assert_eq!(cached.len(), 1, "the old URL's file goes");
}

#[test]
fn an_older_engines_catalog_is_replaced_and_its_signature_goes() {
    let sim = Sim::new("old-engine");
    let old = format!(
        "gh0st-store 1\ndate 1\nexpires 2\nabout {h} 1\nicons {h} 1\n\
         app-pin\tacidzero\t0.1.0\t1\t{h}\tGames\t-\tAcidZero\t\t\t\t\
         https://github.com/x/a.deb\t\t\tacidzero\tgpg\n",
        h = "e".repeat(64)
    );
    std::fs::write(sim.dir.join("state/catalog"), old).unwrap();
    std::fs::write(sim.dir.join("state/catalog.sig"), "sig").unwrap();
    sim.publish("A synth.");
    assert_eq!(sim.job("refresh\nmirror auto\n").outcome, Outcome::Ok);
    assert_eq!(sim.app().version, "0.2.0");
    assert!(!sim.dir.join("state/catalog.sig").exists());
}

#[test]
fn offline_says_so() {
    let sim = Sim::new("offline");
    sim.set("offline", true);
    let st = sim.job("refresh\nmirror auto\n");
    assert_eq!(st.outcome, Outcome::Offline);
}

#[test]
fn a_deb_that_doesnt_match_never_reaches_apt() {
    let sim = Sim::new("checksum");
    sim.publish("A synth.");
    sim.job("refresh\nmirror auto\n");
    assert!(Catalog::parse(&sim.catalog().unwrap()).is_ok());
    // The site serves the deb, but not the bytes the catalog pins.
    sim.site("acidzero_0.2.0_arm64.deb", vec![0u8; 58_940]);
    let st = sim.job("install acidzero\nmirror github\n");
    assert_eq!(st.outcome, Outcome::Checksum, "{}", st.detail);
    assert_eq!(st.failed, "acidzero");
    assert!(!sim.log().contains("apt-get"), "{}", sim.log());
    let left: Vec<_> = std::fs::read_dir(sim.dir.join("cache")).unwrap().collect();
    assert!(left.is_empty(), "a bad deb is deleted");
}

#[test]
fn an_app_that_changed_since_the_user_looked_is_not_installed() {
    let sim = Sim::new("seen");
    sim.publish("A synth.");
    sim.job("refresh\nmirror auto\n");
    // The user saw 0.1.0; the list now has 0.2.0.
    let st = sim.job("install acidzero=0.1.0\nmirror github\n");
    assert_eq!(st.outcome, Outcome::Changed, "{}", st.detail);
    assert_eq!(st.failed, "acidzero");
    assert_eq!(st.packages, ["acidzero"]);
    assert!(!sim.log().contains("apt-get"), "{}", sim.log());
    // The version shown passes the check (the sim has no deb to fetch).
    let st = sim.job("install acidzero=0.2.0\nmirror github\n");
    assert!(!st.detail.contains("changed"), "{}", st.detail);
    assert!(sim.log().contains("curl"), "{}", sim.log());
}

#[test]
fn an_install_refreshes_the_list_first() {
    let sim = Sim::new("moved");
    sim.publish_deb();
    sim.job("refresh\nmirror auto\n");
    // Within the day M5 publishes 0.3.0 and deletes 0.2.0's deb.
    sim.publish_version("0.3.0");
    let st = sim.job("install acidzero=0.2.0\nmirror github\n");
    assert_eq!(st.outcome, Outcome::Changed, "{}", st.detail);
    assert_eq!(st.failed, "acidzero");
    assert_eq!(sim.app().version, "0.3.0");
    assert!(!sim.log().contains("apt-get"), "{}", sim.log());
    // The user sees 0.3.0 and asks again.
    let st = sim.job("install acidzero=0.3.0\nmirror github\n");
    assert_eq!(st.outcome, Outcome::Ok, "{}", st.detail);
    assert!(sim.log().contains("apt-get install -y"), "{}", sim.log());
}

#[test]
fn update_all_installs_what_m5_has_now() {
    let sim = Sim::new("upmoved");
    sim.publish_deb();
    sim.job("refresh\nmirror auto\n");
    std::fs::write(
        sim.dir.join("status"),
        "Package: acidzero\nStatus: install ok installed\nVersion: 0.1.0\n\n",
    )
    .unwrap();
    sim.publish_version("0.3.0");
    let st = sim.job("upgrade\nmirror auto\n");
    assert_eq!(st.outcome, Outcome::Ok, "{}", st.detail);
    assert_eq!(st.packages, ["acidzero"]);
    assert!(
        sim.log().contains("acidzero_0.3.0_arm64.deb"),
        "{}",
        sim.log()
    );
}

#[test]
fn an_installs_own_refresh_shows_as_that_install() {
    let sim = Sim::new("stale");
    sim.publish("A synth.");
    sim.job("refresh\nmirror auto\n");
    // A day later the install refreshes the list first.
    let st = std::fs::read_to_string(sim.dir.join("state/state")).unwrap();
    let st = st.replace(
        &format!("refreshed={}", State::parse(&st).refreshed),
        "refreshed=1",
    );
    std::fs::write(sim.dir.join("state/state"), st).unwrap();
    sim.job("install acidzero\nmirror github\n");
    let seen = std::fs::read_to_string(sim.dir.join("progress-seen")).unwrap();
    let p = gh0st_core::update::Progress::parse(&seen).unwrap();
    assert!(p.install, "{seen}");
    assert_eq!(p.item, "acidzero", "{seen}");
}

#[test]
fn a_held_lock_reads_as_locked() {
    let sim = Sim::new("locked");
    let f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(sim.dir.join("urun/lock"))
        .unwrap();
    use std::os::fd::AsRawFd;
    // SAFETY: flock on a file this test owns.
    assert_eq!(unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX) }, 0);
    let st = sim.job("install acidzero\nmirror auto\n");
    assert_eq!(st.outcome, Outcome::Locked);
    assert_eq!(st.packages, ["acidzero"]);
}

#[test]
fn an_app_installs_alone() {
    let sim = Sim::new("alone");
    sim.publish_deb();
    sim.job("refresh\nmirror auto\n");
    let st = sim.job("install acidzero\nmirror github\n");
    assert_eq!(st.outcome, Outcome::Ok, "{}", st.detail);
    let log = sim.log();
    let install = log
        .lines()
        .find(|l| l.starts_with("apt-get install -y"))
        .unwrap();
    assert!(install.ends_with(".deb"), "{install}");
    assert!(!log.contains("apt-mark"), "{log}");

    // Up to date: an upgrade installs nothing.
    std::fs::write(
        sim.dir.join("status"),
        "Package: acidzero\nStatus: install ok installed\nVersion: 0.2.0\n\n",
    )
    .unwrap();
    std::fs::write(sim.dir.join("log"), "").unwrap();
    let st = sim.job("upgrade\nmirror auto\n");
    assert_eq!(st.outcome, Outcome::Ok, "{}", st.detail);
    assert!(!sim.log().contains("apt-get install"), "{}", sim.log());

    // Removed: apt runs, and the stem comes from dpkg's list first.
    std::fs::write(
        sim.dir.join("info/acidzero.list"),
        "/usr/share/APPLaunch/applications/acid.desktop\n",
    )
    .unwrap();
    let st = sim.job("remove acidzero\nmirror auto\n");
    assert_eq!(st.outcome, Outcome::Ok, "{}", st.detail);
    assert!(sim.log().contains("apt-get remove -y"), "{}", sim.log());
}
