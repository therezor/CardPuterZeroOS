//! The C ABI from the languages that use it. The hellos in C, C++ and
//! Python, and the tour (`tests/tour`), are built against the library
//! cargo just made and run under `--sim` with a key script; each must
//! draw what the same page in Rust draws, byte for byte. The tour's
//! Network tool answers from the test driver's fake helper. The header must
//! name exactly what the library exports.
//!
//! A main of its own: run with `GH0ST_RUST_PAGE` set, this binary is the
//! Rust app the others are held to. A missing compiler or python3 skips
//! its language with a line that says so.

use gh0st_app::prelude::*;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command as Proc, Stdio};

const HELLO_KEYS: &str = "down esc\nwait 800\nup esc\n";
const TOUR_KEYS: &str = "wait 400\n5\n5\nn\ndown\nenter\ntype Bob\nenter\nwait 100\n";

struct Hello;

impl Page for Hello {
    fn title(&self) -> &str {
        "Hello"
    }

    fn draw(&self, ui: &mut Ui) {
        ui.heading("Hello, CardputerZero");
        ui.text("This page has the OS bars. Hold Esc to leave.");
    }
}

const RENAME: u32 = 1;
const NIGHT: u32 = 2;
const ASK: u32 = 7;

struct Tour {
    list: List,
    night: bool,
    ticked: bool,
    count: i32,
    name: String,
    line: String,
    tool_job: Option<Job>,
    tool: String,
}

impl Tour {
    fn ask(&self, cx: &mut Cx) {
        cx.ask(
            ASK,
            Dialog::text("Rename", "name")
                .value(&self.name)
                .yes("rename"),
        );
    }
}

impl Page for Tour {
    fn title(&self) -> &str {
        "Tour"
    }

    fn bars(&self) -> Bars {
        Bars::top().chip(5, Chip::new("plus", "More"))
    }

    fn commands(&self, c: &mut Commands) {
        c.add(Command::action(RENAME, "Rename").keys("r"));
        c.add(Command::toggle(NIGHT, "Night", self.night).keys("n"));
    }

    fn start(&mut self, cx: &mut Cx) {
        cx.spawn(&["echo", "from a job"]);
        self.tool_job = Some(cx.net_tool(&["nmap", "-sn", "10.0.0.0/24"]));
        cx.after(100);
    }

    fn job(&mut self, j: Job, e: JobEvent, _: &mut Cx) {
        if let JobEvent::Line(l) = e {
            match Some(j) == self.tool_job {
                true => self.tool = l,
                false => self.line = l,
            }
        }
    }

    fn timer(&mut self, _: Timer, _: &mut Cx) {
        self.ticked = true;
    }

    fn key(&mut self, key: Key, cx: &mut Cx) {
        if key == Key::Soft(5) {
            self.count += 1;
            return;
        }
        match self.list.key(key) {
            Some(Action::Open(1)) => self.ask(cx),
            Some(Action::Open(0) | Action::Change(0, _)) => self.night = !self.night,
            _ => {}
        }
    }

    fn command(&mut self, id: u32, _: Step, cx: &mut Cx) {
        match id {
            RENAME => self.ask(cx),
            NIGHT => self.night = !self.night,
            _ => {}
        }
    }

    fn answer(&mut self, id: u32, a: Answer, _: &mut Cx) {
        if let (ASK, Answer::Yes(t)) = (id, a) {
            self.name = t;
        }
    }

    fn draw(&self, ui: &mut Ui) {
        let count = self.count.to_string();
        let rows = [
            Row::toggle("Night", self.night).icon("sun"),
            Row::link("Rename").value(&self.name),
            Row::info("Count", &count),
            Row::info(&self.line, &self.tool),
            Row::text(if self.ticked { "Ticked" } else { "Waiting" }),
        ];
        ui.list(&self.list, &rows);
    }
}

fn main() {
    match std::env::var("GH0ST_RUST_PAGE").as_deref() {
        Ok("hello") => gh0st_app::run(Hello),
        Ok("tour") => gh0st_app::run(Tour {
            list: List::new(),
            night: false,
            ticked: false,
            count: 0,
            name: "Ann".into(),
            line: String::new(),
            tool_job: None,
            tool: String::new(),
        }),
        _ => {}
    }
    let tests: [(&str, fn()); 4] = [
        (
            "the_header_names_what_the_library_exports",
            header_matches_exports,
        ),
        ("c_draws_as_rust_does", || same_as_rust(Lang::C)),
        ("cpp_draws_as_rust_does", || same_as_rust(Lang::Cpp)),
        ("python_draws_as_rust_does", || same_as_rust(Lang::Python)),
    ];
    // `cargo test -- c_draws` runs the tests whose names hold a word.
    let words: Vec<String> = std::env::args()
        .skip(1)
        .filter(|a| !a.starts_with('-'))
        .collect();
    let mut failed = 0;
    for (name, f) in tests {
        if !words.is_empty() && !words.iter().any(|w| name.contains(w.as_str())) {
            continue;
        }
        match std::panic::catch_unwind(f) {
            Ok(()) => println!("test {name} ... ok"),
            Err(_) => {
                println!("test {name} ... FAILED");
                failed += 1;
            }
        }
    }
    if failed > 0 {
        std::process::exit(1);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Lang {
    C,
    Cpp,
    Python,
}

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn scratch(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("languages")
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("scratch dir");
    d
}

/// The library, built for the host in the dev profile. `cargo test`
/// builds the crate's tests, not its cdylib, so a clean target dir has
/// none: build it here. When it is fresh, cargo does nothing.
fn library() -> PathBuf {
    static BUILT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    BUILT.get_or_init(build_library).clone()
}

fn build_library() -> PathBuf {
    // Cargo says where it put the library: test binaries move between
    // cargo versions, so a path guessed from this one breaks.
    let target_dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .parent()
        .expect("the target dir");
    let out = Proc::new(env!("CARGO"))
        .args(["build", "--quiet", "--lib", "-p", "gh0st-app-c"])
        .args(["--message-format", "json"])
        .arg("--manifest-path")
        .arg(crate_dir().join("Cargo.toml"))
        .arg("--target-dir")
        .arg(target_dir)
        .stderr(Stdio::inherit())
        .output()
        .expect("run cargo");
    assert!(out.status.success(), "cargo build -p gh0st-app-c failed");
    let json = String::from_utf8_lossy(&out.stdout);
    json.split('"')
        .find(|s| {
            let name = Path::new(s).file_name().and_then(|n| n.to_str());
            matches!(name, Some("libgh0st_app_c.so" | "libgh0st_app_c.dylib"))
        })
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("cargo built no libgh0st_app_c"))
}

fn have(tool: &str) -> bool {
    Proc::new(tool)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// The library under the names the kit gives it, in `out/lib`: on Linux
/// a binary asks for the soname, `libgh0st_app.so.1`, not the file
/// cargo wrote. The macOS one keeps the name it was built with.
fn kit_names(out: &Path) -> PathBuf {
    let lib = library();
    let dir = out.join("lib");
    std::fs::create_dir_all(&dir).expect("lib dir");
    let built = lib.file_name().expect("name").to_owned();
    let names = [
        "libgh0st_app.so.1".as_ref(),
        "libgh0st_app.so".as_ref(),
        "libgh0st_app.dylib".as_ref(),
        built.as_os_str(),
    ];
    for n in names {
        std::os::unix::fs::symlink(&lib, dir.join(n)).expect("link the library");
    }
    dir
}

/// Builds `src` against the header and the library, or None without a
/// compiler.
fn compile(lang: Lang, src: &Path, out: &Path) -> Option<PathBuf> {
    let (var, default, std) = match lang {
        Lang::C => ("CC", "cc", "-std=c99"),
        _ => ("CXX", "c++", "-std=c++17"),
    };
    let cc = std::env::var(var).unwrap_or_else(|_| default.into());
    if !have(&cc) {
        println!("skip: no {cc} for {}", src.display());
        return None;
    }
    let dir = kit_names(out);
    let exe = out.join(src.file_stem().expect("stem"));
    let st = Proc::new(&cc)
        .args([std, "-Wall", "-Wextra", "-Werror", "-pedantic"])
        .arg("-I")
        .arg(crate_dir().join("include"))
        .arg(src)
        .arg("-o")
        .arg(&exe)
        .arg(format!("-L{}", dir.display()))
        .arg("-lgh0st_app")
        .arg(format!("-Wl,-rpath,{}", dir.display()))
        .status()
        .expect("run the compiler");
    assert!(st.success(), "{cc} failed on {}", src.display());
    Some(exe)
}

/// Runs an app under `--sim` with `keys` on stdin; its frames, in order.
fn frames(mut cmd: Proc, keys: &str, dir: &Path) -> Vec<Vec<u8>> {
    use std::io::Write;
    let frames = dir.join("frames");
    let home = dir.join("home");
    std::fs::create_dir_all(&home).expect("home");
    let mut child = cmd
        .arg("--sim")
        .arg(&frames)
        .env("HOME", &home)
        .env("GH0ST_CLOCK", "9:41")
        .env("GH0ST_NETTOOLS", net_tools().path())
        .env_remove("GH0ST_SIZE")
        .env_remove("GH0ST_SHELL_FD")
        .stdin(Stdio::piped())
        .spawn()
        .expect("start the app");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(keys.as_bytes())
        .expect("keys");
    let st = child.wait().expect("the app");
    assert!(st.success(), "{cmd:?} exited {st}");
    let mut names: Vec<PathBuf> = std::fs::read_dir(&frames)
        .expect("frames")
        .map(|e| e.expect("entry").path())
        .collect();
    names.sort();
    assert!(!names.is_empty(), "{cmd:?} drew nothing");
    names
        .iter()
        .map(|p| std::fs::read(p).expect("frame"))
        .collect()
}

/// The fake Network tools helper every run of the tour asks.
fn net_tools() -> &'static gh0st_app::testing::FakeNetTools {
    static FAKE: std::sync::OnceLock<gh0st_app::testing::FakeNetTools> = std::sync::OnceLock::new();
    FAKE.get_or_init(|| {
        gh0st_app::testing::FakeNetTools::new("1234")
            .grace()
            .tool("nmap", "Up\n", 0)
            .start()
            .expect("the fake helper")
    })
}

/// The frames of this binary as the Rust `page`.
fn rust(page: &str, keys: &str) -> Vec<Vec<u8>> {
    let mut cmd = Proc::new(std::env::current_exe().expect("test binary"));
    cmd.env("GH0ST_RUST_PAGE", page);
    frames(cmd, keys, &scratch(&format!("rust-{page}")))
}

/// The frames of `src` in `lang`, or None when its tool is missing.
fn other(lang: Lang, src: &Path, keys: &str, dir: &Path) -> Option<Vec<Vec<u8>>> {
    let mut cmd = match lang {
        Lang::Python => {
            if !have("python3") {
                println!("skip: no python3 for {}", src.display());
                return None;
            }
            let mut c = Proc::new("python3");
            c.arg(src)
                .env("GH0ST_APP_LIB", library())
                .env("PYTHONPATH", crate_dir().join("python"))
                .env("PYTHONDONTWRITEBYTECODE", "1");
            c
        }
        _ => Proc::new(compile(lang, src, dir)?),
    };
    cmd.env_remove("GH0ST_RUST_PAGE");
    Some(frames(cmd, keys, dir))
}

fn same_as_rust(lang: Lang) {
    let (ext, dir) = match lang {
        Lang::C => ("c", "c"),
        Lang::Cpp => ("cpp", "cpp"),
        Lang::Python => ("py", "python"),
    };
    let hello = crate_dir()
        .join("examples")
        .join(dir)
        .join(format!("hello.{ext}"));
    let out = scratch(&format!("{dir}-hello"));
    if let Some(got) = other(lang, &hello, HELLO_KEYS, &out) {
        assert!(
            got == rust("hello", HELLO_KEYS),
            "{} drew other frames than the Rust Hello: {}",
            hello.display(),
            out.display()
        );
    }
    let tour = crate_dir().join("tests/tour").join(format!("tour.{ext}"));
    let out = scratch(&format!("{dir}-tour"));
    if let Some(got) = other(lang, &tour, TOUR_KEYS, &out) {
        // The job's line and the timer race the first frames; the last
        // frame comes after both.
        let want = rust("tour", TOUR_KEYS);
        assert!(
            got.last() == want.last(),
            "{} ended on another frame than the Rust tour: {}",
            tour.display(),
            out.display()
        );
    }
}

/// The functions the header declares: a name before `(`, not a hook's
/// `(*name)`, a typedef or a macro.
fn declared() -> BTreeSet<String> {
    let h = std::fs::read_to_string(crate_dir().join("include/gh0st_app.h")).expect("header");
    let mut flat = String::new();
    let mut comment = false;
    let mut macro_ = false;
    for line in h.lines() {
        let mut l = line.trim();
        // A macro, and the lines its backslashes carry on to.
        let continued = macro_;
        macro_ = (continued || l.starts_with('#')) && l.ends_with('\\');
        if continued {
            continue;
        }
        if comment {
            match l.find("*/") {
                Some(i) => {
                    l = &l[i + 2..];
                    comment = false;
                }
                None => continue,
            }
        }
        if let Some(i) = l.find("/*") {
            comment = !l[i..].contains("*/");
            l = &l[..i];
        }
        if l.starts_with('#') {
            continue;
        }
        flat.push_str(l);
        flat.push(' ');
    }
    let mut names = BTreeSet::new();
    for stmt in flat.split([';', '{', '}']) {
        let s = stmt.trim();
        if s.contains("(*") || s.starts_with("typedef") {
            continue;
        }
        let Some(open) = s.find('(') else { continue };
        let head = s[..open].trim_end();
        let start = head
            .rfind(|c: char| !(c.is_alphanumeric() || c == '_'))
            .map_or(0, |i| i + 1);
        let name = &head[start..];
        if name.starts_with("gh0st_") {
            names.insert(name.to_string());
        }
    }
    names
}

fn header_matches_exports() {
    let names = declared();
    assert!(names.len() > 100, "the header parse found only {names:?}");
    let lib = library();
    let path = std::ffi::CString::new(lib.as_os_str().as_encoded_bytes()).expect("path");
    // SAFETY: a path to a library this build made; its init does nothing.
    let h = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
    assert!(!h.is_null(), "dlopen {}", lib.display());
    let missing: Vec<&String> = names
        .iter()
        .filter(|n| {
            let c = std::ffi::CString::new(n.as_str()).expect("name");
            // SAFETY: a handle dlopen gave, and a NUL-terminated name.
            unsafe { libc::dlsym(h, c.as_ptr()) }.is_null()
        })
        .collect();
    assert!(missing.is_empty(), "declared, not exported: {missing:?}");

    // The other way, where nm is there: nothing exported that the header
    // leaves out. macOS puts an underscore before every name.
    let Ok(out) = Proc::new("nm").arg("-g").arg(&lib).output() else {
        println!("skip: no nm to list the library's exports");
        return;
    };
    let exported: BTreeSet<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace().rev();
            let name = w.next()?;
            (w.next()? == "T").then_some(name)
        })
        .map(|n| {
            n.strip_prefix('_')
                .filter(|_| cfg!(target_os = "macos"))
                .unwrap_or(n)
        })
        .filter(|n| n.starts_with("gh0st_"))
        .map(str::to_string)
        .collect();
    assert!(!exported.is_empty(), "nm listed no gh0st_ exports");
    let hidden: Vec<&String> = exported.difference(&names).collect();
    assert!(hidden.is_empty(), "exported, not in the header: {hidden:?}");
}
