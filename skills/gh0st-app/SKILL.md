---
name: gh0st-app
description: Build, port or review an app for the M5Stack CardputerZero that runs on stock firmware and on Gh0st OS. Use for APPLaunch apps, M5 Store apps, .desktop files, framebuffer drawing, evdev keys, .deb packaging, root helpers, and fixing an app that fails to start or misbehaves under Gh0st OS.
---

# Apps for the CardputerZero and Gh0st OS

Gh0st OS is a lean OS for the M5Stack CardputerZero. It keeps the stock
app contract, so a stock app runs on it. It also runs every app in a
sandbox, gives no app root, and shares one keyboard between apps. An app
that follows the rules below works on both.

The device: 320x170 RGB565 screen, a small keyboard, 4 slow cores, 512 MB
of RAM, a battery. Debian 13 (trixie), arm64, Python 3.13.

## Use this skill

- **Claude Code:** copy this folder to `.claude/skills/gh0st-app/` in your
  app's repo, or to `~/.claude/skills/gh0st-app/` for every project.
- **Other AI agents:** copy the folder into your repo and add this line to
  `AGENTS.md` (or your agent's rules file): "Before you work on the app,
  read `skills/gh0st-app/SKILL.md` and follow it."
- **People:** read on. The reference files have the details.

## The rules

Each rule says why. Break one and the app fails on Gh0st, or hurts the
device.

1. **Put the `.desktop` file in `/usr/share/APPLaunch/applications`.**
   That is where the launcher looks for apps. `/usr/share/gh0st/` is the
   OS's own: never install there.
2. **`Exec` starts with an absolute path, or with `python3`, `sh` or
   `bash`.** None of `| & ; < > $ \` or backticks. The launcher hides an
   entry that breaks this, so a bare `sudo` hides it too. Any `sudo` fails
   in the sandbox. Give it an `Icon=` too: stock hides an entry without
   one.
3. **Find the screen from the environment.** Open `$LV_LINUX_FBDEV_DEVICE`,
   or `/dev/fb_lcd` if it is unset. Ask the driver for the size and the row
   stride (`FBIOGET_VSCREENINFO`, `FBIOGET_FSCREENINFO`). The fb number
   changes between boots and setups, and a TV gives other sizes.
4. **Find the keyboard from the environment.** Open
   `$LV_LINUX_KEYBOARD_DEVICE`, or `/dev/input/cardputer-zero-internal`
   and then `/dev/input/by-path/platform-3f804000.i2c-event`.
   Never pick `/dev/input/eventN` by number or by name. In the sandbox that
   path is your app's own keyboard, and it is the only input device there.
5. **Never grab the keyboard** (`EVIOCGRAB`). The OS needs to see Esc held,
   Tab held and Fn+Tab. A grab takes away the user's way out.
6. **Leave the OS keys alone.** Esc held 3 s closes your app. Tab held 3 s
   locks the device. Fn+Tab switches apps. Don't make a long Esc or Tab
   press, or Fn+Tab, do anything in your app.
7. **Exit within 3 s of SIGTERM.** Save your state, then exit. After 3 s
   the OS kills the whole process group with SIGKILL. A child left running
   keeps your app "open", so stop your children too.
8. **Never need root.** Gh0st gives no app root: `sudo` fails in the
   sandbox. For raw sockets, capture or monitor mode, run Kali's tools
   through Network tools: ask with `nettools` (rule 11), and the SDK's
   `net_tool` runs a listed tool with only `CAP_NET_RAW` and
   `CAP_NET_ADMIN`, after the user's grant and password. A tool that
   needs full root stays at the Terminal (`gh0st kali`). For another
   privilege (a reset, a pin), ship a small system service that does only
   that job and talks over a socket. `reference/packaging.md` has one to
   copy.
9. **Write only in your home folder.** Use `~/.local/share/<app>` for
   data and `~/.config/<app>` for settings. The working directory is
   `/usr/share/APPLaunch`, which you can't write: use absolute paths.
   In the sandbox, `~/.config`, `~/.local/share`, `~/.local/state` and
   `~/.cache` are mounts of their own: a rename between them, or to the
   rest of home, fails with `EXDEV`. Write a temp file beside its target,
   or copy and delete.
10. **Keep install scripts small.** Your `postinst` runs as root on the
    user's device. No swap files, no `fstab` edits, no `pip install`, no
    downloads, no masking other services, no edits to files you don't own.
    Put what you need in `Depends:`.
11. **Ask only for what you use.** Add `X-Gh0st-Permissions=` to the
    `.desktop` file with any of `network`, `camera`, `mic`, `keyboard`,
    `nettools`. `keyboard` (every input device, mice and gamepads too)
    makes Gh0st ask the user first. `nettools` stays off until the user
    turns on Network tools for the app in Settings > Apps. The rest are on
    unless the user turns them off.
12. **Sleep when idle.** Wait in `select`/`poll` on your keyboard and your
    other files. Redraw only when something changes. No busy loops, no
    timers that tick for nothing. The panel is on SPI and the device runs
    on a battery.

## Pick a path

SDK v1 gives an app the Gh0st look: the OS bars, chips over keys 5 to 7,
the menu on 8, Help on Fn+H, lists, dialogs. It draws to the panel,
reads the keys, pauses and exits as the rules say, so rules 3 to 7 and
12 come with it. It runs on stock firmware too. One SDK, four languages:

| Language | Use | Guide |
|---|---|---|
| Python | `starter/python`: the `gh0st_app` package | [docs/sdk-python.md](https://github.com/therezor/CardPuterZeroOS/blob/main/docs/sdk-python.md) |
| C++ | `starter/cpp`: `gh0st_app.hpp`, linked static | [docs/sdk-c.md](https://github.com/therezor/CardPuterZeroOS/blob/main/docs/sdk-c.md) |
| C | `gh0st_app.h`, linked static | [docs/sdk-c.md](https://github.com/therezor/CardPuterZeroOS/blob/main/docs/sdk-c.md) |
| Rust | `starter/rust`: the `gh0st-app` crate | [docs/sdk.md](https://github.com/therezor/CardPuterZeroOS/blob/main/docs/sdk.md) |

Python, C and C++ build on the SDK kit, `gh0st-app-sdk-1-arm64.tar.gz`:
the library, the headers and the Python package (`docs/sdk-c.md`, The
kit). Rust depends on the branch, on the latest stable Rust (1.98 or
newer):

```toml
[dependencies]
gh0st-app = { git = "https://github.com/therezor/CardPuterZeroOS", branch = "sdk-v1" }

# Small for a 512 MB device. The SDK is written for panic = "abort":
# nothing in it catches a panic, so one must end the app at once.
[profile.release]
opt-level = "s"
lto = "fat"
codegen-units = 1
panic = "abort"
strip = "symbols"
```

A git dependency brings no `.cargo/config.toml`, so a Rust app keeps its
own, `.cargo/config.toml`, for the device build:

```toml
[target.aarch64-unknown-linux-musl]
linker = "rust-lld"
rustflags = ["-C", "target-cpu=cortex-a53", "-C", "target-feature=-aes,-sha2"]
```

It links a static binary with the rust-lld rustup ships, so no cross
compiler is needed. The device's Cortex-A53 lacks the crypto extension:
code built with AES or SHA-2 instructions dies there with SIGILL. Add the
target once, `rustup target add aarch64-unknown-linux-musl`, then
`cargo build --release --target aarch64-unknown-linux-musl`.
`starter/rust` has all of it.

An SDK app says `X-Gh0st-SDK=1` in its `.desktop` file. Start new apps
on the SDK: in Python, from `starter/python`. Some apps must draw
every pixel themselves, such as a game on its own engine or an LVGL
port. They follow the rules by hand: `starter/plain-python` draws with
Pillow and shows how. On a PC it needs `pip install pillow` first.

## Steps

Porting an app that already exists? Follow `reference/migrate.md` first,
then step 4 on.

1. Copy `starter/python`, `starter/cpp` or `starter/rust`, and rename
   `hello-zero` to your app's name in every file (`DEBIAN/control`,
   `Cargo.toml`, the `.desktop` file, `APP_ID` in `app.py`, the keys in
   `main.cpp` and `main.rs`). Put your name in `Maintainer`. Don't start
   the name with `gh0st`: those names are the OS's. Each starter's
   `README.md` says how to run and build it.
2. Test on a Mac or Linux PC (on Windows, in WSL). Keys come from stdin,
   frames land as PNGs: `printf 'down\nenter\n' | python3 app.py --sim
   frames`, the same with `./hello-zero`, or `cargo run -- --sim frames`.
   Python and C++ need the SDK kit for that PC.
3. Build: `GH0ST_SDK=path/to/kit ./build-deb.sh` for Python;
   `make GH0ST_SDK=...` on arm64 Linux, then the same `./build-deb.sh`,
   for C++; `cargo build --release --target aarch64-unknown-linux-musl`,
   then `./build-deb.sh`, for Rust. All need `dpkg-deb`.
4. On the device: `sudo apt install ./your-app_0.1.0_arm64.deb`, then
   open it from the home screen. Check the list below.
5. List it in M5's catalog: an `app-builder.json` with a `store`
   section, then `czdev publish` or the upload page at
   [dev.cardputer.cc](https://dev.cardputer.cc). The first release needs
   a video of the app on a device. Gh0st's Store lists every app in that
   catalog. `reference/packaging.md`, Getting into M5's Store, has the
   steps and the fields.

## Before you ship

- [ ] Opens from the home screen on stock and on Gh0st OS.
- [ ] Keys work. Fn+Tab switches away, and the app comes back drawn whole.
- [ ] Esc held 3 s closes it, with no process left behind (`ps -ef`).
- [ ] No `sudo`, `pkexec` or `/root` anywhere in the app.
- [ ] No `/dev/fb0`, `/dev/fb1` or `/dev/input/eventN` hardcoded.
- [ ] No `EVIOCGRAB` (Python: no `.grab()`).
- [ ] Writes only under `$HOME`.
- [ ] `postinst` does only what `reference/packaging.md` allows.
- [ ] Idle at 0% CPU: `top` shows it at 0.0 while you don't type.
- [ ] An SDK app: `X-Gh0st-SDK=1` in the `.desktop` file, and the SDK
      inside the `.deb` (linked static, or the `.so` beside the code).
- [ ] Every dependency is in `Depends:` and in Debian trixie arm64.
- [ ] An SDK app ships the SDK's notices as
      `/usr/share/doc/<package>/gh0st-app-NOTICES.txt`: its fonts, icons
      and code are under OFL, ISC, MIT and Apache-2.0. The starters'
      `build-deb.sh` do it. The app's own licence can be any, closed
      source too.
- [ ] Screenshots for the Store are 320x170 PNGs under 2 MB.
- [ ] `Maintainer` in `DEBIAN/control` is you, not the starter's.
- [ ] M5's `store.permissions` and `X-Gh0st-Permissions` say the same.

## More

- `reference/contract.md`: what the launcher gives your app. The
  `.desktop` keys, the environment, the screen, keys, pausing, closing, the
  sandbox, notifications.
- `reference/link.md`: the optional Gh0st shell link. Toasts, keeping the
  screen on, and pausing well. Any language can use it.
- `reference/packaging.md`: the `.deb`, install scripts, the root helper
  pattern, and the Store's checks.
- `reference/migrate.md`: porting an existing app. How to find what
  breaks, the fix for each problem, and splitting out a helper.
- `starter/`: `python`, `cpp` and `rust` on SDK v1, and `plain-python`,
  which draws with Pillow and speaks the contract by hand.
