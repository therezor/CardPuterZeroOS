# Testing

What keeps bugs out, the look the same and the device fast. CI
(`.github/workflows/ci.yml`) runs every layer but the device on a push to
main or a PR that touches the code, assets, docs, `os/store` or
`skills`. It runs on the same arm64 runner the image builds on, and also
makes the static device build. The device layer is run by hand.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## The layers

| Layer | Where | What it holds |
|---|---|---|
| Unit tests | next to the code | parsers, models, the config file, the lock field |
| Driver tests | `crates/*/tests`, `gh0st_app::testing::Driver` | a page's keys, dialogs, toasts and jobs, in virtual time |
| Sims | `crates/gh0st/tests/lock_sim.rs`, `crates/gh0st-settings/tests/*_sim.rs`, `forget.rs` | the real binary or a page with fake system tools first on `PATH` |
| Design lint | `gh0st_ui::lint`, the mockups, `crates/gh0st-settings/tests/pages.rs` | every screen in every palette keeps design.md's rules |
| Source rules | `crates/gh0st-ui/tests/rules.rs` | colours and faces only from the theme; no em dash |
| Idle budget | `Driver::idle_wakes`, `crates/gh0st-settings/tests/pages.rs` | an idle page wakes for the clock and nothing else |
| Languages | `crates/gh0st-app-c/tests/languages.rs` | the C, C++ and Python hellos and a tour, built against the library, draw what the same pages in Rust draw; the header names exactly what the library exports; a language whose compiler or `python3` is missing is skipped with a line |
| Store mirror | `os/store/test_mirror.py` | CI's mirror of M5's catalog, from a fixture registry |
| App checker | `skills/gh0st-app/tools/tests/test_check.py` | the skills' checker: a clean and a broken app, the starters, real false alarms, a `.deb` and ELF files it builds itself |
| Store registry | `gh0st_core::registry`, `crates/gh0st/tests/store_sim.rs` | the engine reads the same fixture registry as CI does, mangled registries never panic, and a bad list changes nothing |
| Sandbox | `crates/gh0st-core/tests/sandbox_run.rs` | an app in a real bwrap keeps its files and reaches no secret, start file, process or network; runs where bwrap and user namespaces work (CI sets the sysctl Ubuntu's AppArmor needs) |
| Browser | `crates/gh0st-browser/examples/live.rs`, `make -C crates/gh0st-browser/webd check` | the real helper on our WebKit over local pages, and its painting; run by hand in a container |
| Compat suites | `crates/gh0st-keyringd/tests/compat.sh`, `crates/gh0st-session/tests/compat.sh`, `crates/gh0st/tests/keyring_sim.sh`, `crates/gh0st/tests/links_sim.sh` | real D-Bus clients against our session services on a private bus, and the shell with both daemons |
| Device | `scripts/measure.sh` | PSS, wakeups and CPU at idle, before a release; `boot` gives the last boot, from the kernel to the shell's first frame |

## Sim scripts

`--sim DIR` on the shell or an SDK app reads one step a line from stdin
(`crates/gh0st-core/src/script.rs`), and `Driver::keys` takes the same:

| Line | Does |
|---|---|
| `s`, `enter`, `fn+z` | Taps a key, with a modifier held |
| `type notes` | Taps each character |
| `down esc`, `up esc` | Presses a key and holds it, or lets it go. Alone, `down` and `up` tap the arrows |
| `wait 3500` | Lets time pass, in ms |
| `move 40 60` | Moves the pointer to x 40, y 60, in screen pixels |
| `click 40 60` | Moves there, presses the button and lets it go |
| `press 40 60`, `release 40 60` | Moves there, then presses or lets go: a `move` between them drags |
| `wheel 40 60 2` | Turns the wheel over that spot: positive is down |
| `rclick 40 60` | The right button there: the menu, on what is under it |
| `mclick 40 60`, `back 40 60` | The middle button, or a side button for back, there: Esc |
| `mdown 40 60`, `mup 40 60` | The middle button down there, then up: a hold between them closes the app in front |
| `rdown 40 60`, `rup 40 60` | The right button down there, then up: a hold between them closes a stock app |
| `touch press 40 60` | A finger: `touch` before `move`, `click`, `press` or `release` |
| `cancel` | The mouse goes with its button down: the press ends with no click |

An SDK app takes a pointer line as the shell would forward it. The shell
takes it as its mouse: it draws the cursor into the sim's slot 2, acts on
its own screens, and forwards to a linked app (`crates/gh0st/tests/bar_sim.rs`
runs those against a fake app). With `GH0ST_LOG=debug` it logs `cursor at`,
`cursor hidden` and each `pointer` it sends.

## On a device

The suite runs on the device too, where the Linux-only paths are real. Build
it with a target dir the device can mirror, since the sims find the app
binaries by the path they were built at:

```sh
CARGO_TARGET_DIR=/tmp/gh0st-xtarget cargo build --workspace --bins --target aarch64-unknown-linux-musl
CARGO_TARGET_DIR=/tmp/gh0st-xtarget cargo test --workspace --no-run --target aarch64-unknown-linux-musl
```

Copy the test binaries anywhere, and the app binaries to that same debug
path (`/tmp` there is a 32 MB tmpfs, so link it to a folder in home). Run
each with `TMPDIR` and `HOME` in scratch folders under home. No root is
needed, and the tests stub every system tool they touch.

## The rules

- **A fix comes with the test that failed before it.** Prove a bug from an
  audit or a report this way before fixing it.
- **A new page joins the lint.** A Settings page goes in `pages()` in
  `crates/gh0st-settings/tests/pages.rs`. Any other screen gets a scene in
  its crate's `examples/mockups.rs`. Those examples are tests (`test = true`
  in `Cargo.toml`): `cargo test` draws every scene in every palette under
  the lint, and `cargo run --example mockups` writes the same scenes as PNGs
  to look at.
- **No golden images.** The lint holds the rules a picture would; a change
  of look is reviewed by eye from the mockups.
- **A page fits other screens.** `GH0ST_SIZE=320x240 cargo test` draws
  every mockup at that size under the lint, the shell's included, and the
  whole suite passes there. The shell's sims run at that size too. A test that counts the panel's rows asks for the panel:
  `Driver::sized(page, 320, 170)`. The camera's helper makes panel-sized
  previews, so its picture is the panel's size on a bigger screen.
- **A refactor keeps its pixels.** `scripts/frames-hash.sh` hashes every
  mockup, with the clock fixed by `GH0ST_CLOCK`. Run it before and after and
  diff the two. The hashes are not kept.
- **Shared keys have one reader.** A key more than one program reads is
  named in `gh0st_core::config::key`, with its default in one place.
- **Each setting has one home.** `no_setting_is_on_two_pages` fails if an
  action shows up on two Settings pages.

## The design lint

`gh0st_ui::lint` checks what is drawn while a test turns it on. Release
builds keep none of it. `Driver::lint()` draws a page's frame under it.

- Text whose ink leaves its box by more than a descender's 2 px.
- A page's text under the bars: the runtime tells the lint the page's area
  while it draws.
- A face under the 15 px floor, but for Mono's figures (design.md, Type).
- Chips off their keys: one goes on 6, two on 5 and 7, three on 5 to 7.

## What is not covered

- Rows flushed per frame: `GH0ST_LOG=debug` prints them on a device or
  under `--sim`.
- The terminal's grid: `crates/gh0st-term/tests/golden.rs` replays recorded
  programs as text.
