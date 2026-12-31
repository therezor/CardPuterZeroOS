# CardPuterZeroOS

**Gh0st OS**, a lean OS for the M5Stack CardputerZero. This workspace is its
Rust shell (the launcher) and the apps that ship with it. The shell
replaces the stock C++/LVGL APPLaunch and keeps its app contract. The image
side is in `docs/image-build.md`.

## Writing style

Applies to chat replies, commit messages, docs and code comments.

- **No em dashes.** Not `—`, not `-` standing in for one. Use a full stop, a
  comma, a colon, or brackets.
- **Say it once.** No restating the request, no summary of what you just wrote.
- **Short words and short sentences.** Split anything past about 25 words.
- **Cut hedging.** Drop "just", "simply", "basically", "essentially", "probably".
- **Comments are minimal.** Say why, not what.

## Hardware

Raspberry Pi CM0 (4x Cortex-A53, 512 MB). ST7789V 320x170 RGB565 on SPI, driven
by DRM `panel-mipi-dbi-m` with fbdev emulation at `/dev/fb_lcd`. TCA8418
keyboard on evdev (`/dev/input/by-path/platform-3f804000.i2c-event`). BQ27220
battery in `/sys/class/power_supply`. The board, measurements and sources
are in `docs/hardware-facts.md`.

## Layout

- `crates/gh0st-ui`: RGB565 canvas, fonts and icons baked by `build.rs`, widgets,
  theme.
- `crates/gh0st-shell`: the home screen (grid, list or row, nav and search modes),
  the switcher, the dock and the mouse (`src/mouse.rs`). `examples/mockups.rs`
  renders its screens to PNG.
- `crates/gh0st-core`: syscalls, event loop, input, config, apps, children,
  and the sandbox each app runs in (`src/sandbox.rs`, `docs/isolation.md`).
  `src/input_dir.rs` follows `/dev/input` for the mice (`src/pointer.rs`)
  and a headset's keys (`src/media_keys.rs`); `src/player.rs` is the
  `player` line between the shell and `gh0st session`.
  `examples/sandboxed.rs` runs a command in an app's sandbox.
- `crates/gh0st-dbus`: our D-Bus codec and connection. SASL EXTERNAL, the
  wire format with every spec limit checked, fd passing, one poll loop and
  no threads. `tests/fuzz.rs` mutates real messages.
- `crates/gh0st-keyringd`: the keyring, `gh0st keyring`. The vault, the
  Secret Service and the shell link. `docs/keyring.md` is its guide.
- `crates/gh0st-keyring`: the Keyring app, an SDK app with its own binary.
  `examples/mockups.rs` renders its screens into `mockups/keyring` from the
  real Secret Service (`tests/common/fake.rs`).
- `crates/gh0st-session`: `gh0st session`, Notifications, ScreenSaver, the
  XDG portal and the clipboard on the session bus. It also connects paired
  Bluetooth audio devices when the adapter powers on, and follows the MPRIS
  players for the lock screen and the media keys (`src/player.rs`).
- `crates/gh0st-app`: the app SDK, SDK v1. Pages, OS bars, soft keys,
  lists, jobs, a sim backend and a test driver. It keeps its own version,
  apart from the OS (`CHANGELOG.md`), and promises every public item;
  `tests/surface.rs` names the `gfx`, `rt` and `dbus` ones. A
  third-party app depends on it alone; ours also use `gh0st-ui` and
  `gh0st-core` for what it doesn't promise. The guide
  is `docs/sdk.md`, which is also the crate's rustdoc, so its examples
  compile in `cargo test`.
- `crates/gh0st-app-c`: SDK v1 for C, C++ and Python. `libgh0st_app`, the
  C ABI over `gh0st-app`; `include/gh0st_app.h` written by hand and
  `gh0st_app.hpp` over it; `python/gh0st_app` on ctypes. `tests/languages.rs`
  holds the hellos and a tour in each language to the Rust ones, frame for
  frame. `kit.sh` packs the arm64 kit (`os/build.sh sdk`).
- `crates/gh0st-settings`: Settings, an SDK app with its own binary. The page
  model is in `src/model`, the controller in `src/app.rs`.
  `examples/mockups.rs` renders every page into `mockups/settings`.
- `crates/gh0st-term`: the terminal, an SDK app with its own binary. `src/vt`
  is the emulator on `vte`; `docs/terminal.md` is its guide.
- `crates/gh0st-update`: Updates, an SDK app with its own binary. It shows
  what the update engine found and asks gh0st-helper to check or install.
  `examples/mockups.rs` renders its pages into `mockups/update-app`.
- `crates/gh0st-store`: the Store, an SDK app with its own binary. It lists
  CardputerZero apps from M5's catalog, which the engine reads straight
  from M5 (`gh0st_core::registry`), and asks gh0st-helper to install them. `examples/mockups.rs` renders its screens
  into `mockups/store`.
- `crates/gh0st-camera`: Camera, an SDK app with its own binary. It drives
  `gh0st-camd` (`camd/`, C++ against libcamera, built in the image
  container) over a socket pair and a frame ring. `src/fake.rs` stands in
  for the helper on a host. `examples/mockups.rs` renders its screens into
  `mockups/camera`.
- `crates/gh0st-media`: Media, an SDK app with its own binary: pictures,
  video and music. `gh0st-mediad` (`mediad/`, C++ on FFmpeg, libheif,
  LibRaw, libwebpdemux and libass, built in the image container) decodes
  every file. `src/fake.rs` stands in for it on a host.
  `examples/mockups.rs` renders its screens into `mockups/media`.
- `native/av`: the C++ both helpers share: the JPEG reader, the player,
  the link and the frame ring.
- `crates/gh0st-text`: Text, an SDK app with its own binary. A code and text
  editor that reads only what is on screen, so a gigabyte file opens at
  once. `examples/bench.rs` times it; `docs/text.md` is its guide.
- `crates/gh0st-files`: Files, an SDK app with its own binary. One pane with
  two sides, archives as folders, SFTP, FTP(S) and WebDAV servers with their
  passwords in the keyring. `src/engine.rs` is what the page asks of its
  worker, `src/fake.rs` a worker for tests. `examples/mockups.rs` renders its
  screens into `mockups/files`.
- `crates/gh0st-keyboard`: Keyboard, an SDK app with its own binary. The
  device as a keyboard, mouse and remote for a computer or phone, over
  Bluetooth LE (BlueZ, `src/link/ble.rs`) or USB (`gh0st-helper usb-hid
  hold`, `src/link/usb.rs`). `src/engine.rs` turns keys into HID reports,
  `src/link/fake.rs` stands in for both links. `examples/mockups.rs` renders
  its screens into `mockups/keyboard`; `docs/keyboard.md` is its guide.
- `crates/gh0st-browser`: Browser, an SDK app with its own binary. The
  screen, the pointer and the keys; `gh0st-webd` (`webd/`, C++ on our WPE
  WebKit, built in the image container) runs the pages in a box of its own.
  `src/fake.rs` stands in for it on a host. `examples/live.rs` checks the
  real helper, `examples/mockups.rs` renders its screens into
  `mockups/browser`; `docs/browser.md` is its guide.
- `crates/gh0st-desktop`: the HDMI desktop, its own package in the
  image, and Desktop, the SDK app on the panel that runs it. sway on card0
  with the device's look: `src/sway.rs` writes sway's config from the
  palette and speaks its IPC, `src/look.rs` the GTK, editor and foot
  colours, `src/session.rs` runs sway, `src/app.rs` is the page (windows,
  apps, keys and mouse on the TV), `src/bar.rs` the TV's top bar and its
  menus and `src/topbar.rs` them live, `src/tree.rs` sway's tree through
  `src/json.rs`, a small JSON reader, `src/panel.rs` a device app on a
  `gh0st-vfb` virtual panel, `src/real.rs` its TV and `src/fake.rs` a fake
  one. `examples/mockups.rs` renders its screens into `mockups/desktop`;
  `docs/desktop.md` is its guide.
- `crates/gh0st-wayland`: our Wayland client, as `gh0st-dbus` is for D-Bus.
  The wire format with every length checked, one poll loop, and the wlroots
  protocols the desktop uses: windows (list, focus, close), a virtual
  keyboard and pointer, the display's power, the lock, idle, and surfaces
  of our own (toplevels, layer-shell, the pointer over them).
  `tests/fuzz.rs` mutates real events; `examples/windows.rs` drives a
  running compositor.
- `crates/gh0st`: one multi-call binary. The name it runs under picks the
  program. `gh0st update` is the update engine and `gh0st store` the
  Store's, both run as root by systemd. `gh0st audio` parks a paused
  app's streams on a null sink, run by the shell. `gh0st kali`
  (`src/kali`) installs Kali's rootfs and opens it as root from the
  Terminal (`docs/kali.md`). `gh0st-helper net-tool`, behind
  `gh0st-nettools.socket`, runs a granted app's Network tool in Kali with
  the two network caps (`src/kali/tool.rs`, `gh0st_core::nettools`).
  `gh0st sudo` is every app's sudo (`src/sudo.rs`). For an app the user
  hasn't blocked, `gh0st-helper root-run`, behind `gh0st-root.socket`, runs
  its command as root after the password the shell asks for
  (`src/root.rs`, `gh0st_core::root`, the shell's `src/rootask.rs`).
- `skills/`: three drop-in AI skills for third-party app developers,
  shipped as a zip on each release (`skills/README.md` is the people's
  guide). `gh0st-app` builds: rules, the contract in short, dependencies,
  architecture, services, packaging, M5's LVGL template, starters in
  Python, C++ and Rust on the SDK and one in Python that draws itself
  (`starter/`), and `tools/gh0st-app-check`, which checks a source tree or
  `.deb` (`--device` on a board). `gh0st-app-port` brings an app into
  line, `gh0st-app-audit` reviews one.
- `os/store/mirror.py`: CI's mirror of M5's registry, a signed catalog on
  our Pages for older engines (`os/build.sh store`).
- `assets/`: Inter, JetBrains Mono and Terminus (OFL; the Terminus BDFs are
  kept as published), Lucide icons (ISC), our mark, and the terminal's Nerd
  Font icons (a subset, `assets/fonts/nerd/README.md`). Twemoji's emoji
  pictures (CC BY 4.0) in one file, the `gh0st-emoji` package
  (`assets/emoji/README.md`, `scripts/build-emoji-pack.py`).
- `docs/design.md`: the design system. Frame, colour roles, type, the top bar,
  chips over keys 5-8, keys, dialogs, feedback. `crates/gh0st-ui/examples/design.rs`
  renders its pictures.
- `docs/apps.md`: what the shell gives an app, and the shell link. Everything past
  home is an app built to it, ours and stock alike.
- `docs/lifecycle.md`: a page's and an app's life in the SDK: start,
  covered, uncovered, front, pause, resume and stop, in order.
- `docs/sdk-c.md`, `docs/sdk-python.md`: the SDK from C and C++, and from
  Python. The kit, the boundary's rules, packaging, and what the C ABI
  covers.
- `docs/updates.md`: the update engine, the Updates app, notifications and
  our apt repo on GitHub Pages (`os/repo/publish.sh`).
- `docs/testing.md`: the test layers, the design lint, and what a change
  must add.
- `docs/store.md`: the Store, how it reads M5's catalog, what is and isn't
  checked, the engine and the screens.
- `docs/setup.md`: first-boot setup, the steps and how it hands over to the
  shell.
- `docs/camera.md`: the camera, its quality ceiling, the helper protocol
  and the milestones.
- `docs/hotspot.md`: the Wi-Fi access point, why it takes wlan0, its security
  and its tests.
- `docs/isolation.md`: the sandbox and cgroup every app runs in, what the
  user can take away, who runs outside, the bus policy and the limits.
- `docs/keyring.md`: the keyring and session services, the vault, prompts,
  password changes and the limits.
- `docs/files.md`: Files, its two sides, keys, servers, passwords, archives,
  the worker and the file chooser.
- `docs/portal.md`: the XDG portal `gh0st session` serves: FileChooser and
  OpenURI, requests, who may ask.
- `docs/keyboard.md`: Keyboard, its screens and modes, the keys, Bluetooth,
  the USB gadget and the helper's protocol.
- `docs/browser.md`: Browser, its keys, the helper, memory, privacy, our
  WebKit and its releases, and the limits.
- `docs/text.md`: Text, opening big files, editing, unsaved edits, keys,
  saving, colour, budgets and limits.
- `docs/media.md`: Media, its views and keys, the formats, the helper and
  its messages, and the limits.
- `docs/desktop.md`: the HDMI desktop, what runs, the look, keys, the apps
  and their size.
- `docs/kali.md`: Kali beside the OS, install, what a session sees, what
  fits in 512 MB, and the rootfs's trust chain (`os/kali`).
- `docs/panel-driver.md`: how a frame reaches the panel, how the driver times
  sends against the scan, the present ioctl that paces animations, and the
  overlays it lays over an app.
- `packaging/`: the systemd drop-in that swaps the stock launcher binary, and
  our `.desktop` entries. The `gh0st` package installs from here too.
- `os/`: the image build. `os/build.sh` runs it in a container, `os/lock.json`
  pins every input, `os/packages/` holds our debs. How: `docs/image-build.md`.
  `os/kernel/` holds our modules: the panel driver, `gh0st-power`, and
  `gh0st-vfb`, the Desktop's virtual panels.
- `scripts/deploy.sh`, `scripts/measure.sh`: install on a device, measure it.
- `scripts/frames-hash.sh`: hash every mockup, to diff before and after a
  refactor that must not change a pixel.
  `scripts/flash.sh`: write an image to an SD card.

## Rules

- **Performance first.** 512 MB, an SPI panel, a battery. No timer runs while
  idle unless it shows something (the clock ticks once a minute). Nothing polls
  in the background: use inotify, netlink, uevents, signalfd. The one system
  timer is the daily update check, which Settings turns off.
- **Draw cheap, flush less.** A frame redraws the 320x170 back buffer (about
  a millisecond); the flush then writes only the rows that changed, which is
  where SPI time goes. After an app or the boot splash, write every row.
- **No threads at idle.** One `poll` loop. Slow helpers are child processes
  whose pipes join the loop.
- **Geometry and colour live in `theme.rs`.** Widgets never hardcode either.
- **Keep the stock app contract.** `.desktop` files in
  `/usr/share/APPLaunch/applications`, cwd `/usr/share/APPLaunch`, the
  `LV_LINUX_*` and `APPLAUNCH_LINUX_*` env, ESC held 3 s sends SIGTERM to the
  group, SIGKILL 3 s later. No app reads another's keys: the shell types
  into an SDK app over the link and into a sandboxed app's own keyboard, and
  holds the device's keyboard (`EVIOCGRAB`) while one of those is in front,
  and while it is in front itself with apps paused, dark, or locked. Only a
  stock app outside a sandbox, or granted Direct keyboard, reads the
  device's keyboard, ungrabbed.
- **Shared config.** `~/.config/cardputerzero/config.json` is read by stock
  apps too. Keep unknown keys. Our keys use a `gh0st.` prefix. Stock apps
  write it too, so keys an app must not set (`config::is_secure`: the
  terminal, the lock, app grants) live in `~/.config/gh0st/settings.json`,
  which a sandbox only reads.
- New dependencies need a reason. Today: `libc`, `png`, `ab_glyph`,
  `qrcodegen` (the hotspot's QR code; no dependencies of its own), and in the
  terminal `vte` (the DEC parser, without std so its OSC buffer is bounded) and
  `unicode-width` (wcwidth). In the keyring: `argon2`, `chacha20poly1305`
  and `zeroize`, RustCrypto's, because crypto is never ours to write. Build
  only: `resvg`. On the image, `bubblewrap` runs each app's sandbox:
  sandbox setup is as subtle as crypto, and Flatpak's launcher is audited.
  The camera helper is C++
  because libcamera has no C API: it links libcamera and libjpeg-turbo, both
  on the stock image already, and for sound and playback ffmpeg's libraries
  (the image has ffmpeg for the terminal and Store apps) and libpulse
  (PipeWire's client library). ZBar reads the QR codes Camera scans,
  and loads only then: finding a code in a camera's picture is not ours to
  write.
  The media helper is C++ for the same libraries, with libheif (HEIC grids
  and rotation, which FFmpeg leaves to the caller), LibRaw (a camera RAW's
  preview), libwebpdemux (animated WebP) and libass (subtitles); all but
  libwebpdemux, and libavfilter, load only when a file needs them. Its
  picture, player and link code is the camera helper's, in `native/av`.
  The desktop package brings sway, swaybg and Xwayland, and light
  apps that share GTK 3: no daemons behind them. They cost disk, not
  memory, until the desktop opens.

## Build and test

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --release --target aarch64-unknown-linux-musl   # static, rust-lld
```

`.github/workflows/ci.yml` runs these and `cargo fmt --check` on a push to
main or a PR that touches the code, assets, docs or `os/store`. Core, the
shell and the SDK deny `unwrap` outside tests: release builds abort on a
panic.

The image (Docker Desktop running; details in `docs/image-build.md`):

```sh
os/build.sh fetch && os/build.sh debs && os/build.sh image release && os/build.sh check release
```

Mockups. Both env vars are optional: without `GH0ST_STOCK` app tiles fall back
to letter badges, and without `GH0ST_CJK_FONT` CJK text draws as empty boxes.

```sh
GH0ST_STOCK=<launcher>/projects/APPLaunch/APPLaunch \
GH0ST_CJK_FONT=$GH0ST_STOCK/share/font/NotoSansCJK-Regular.ttc \
cargo run -p gh0st-shell --example mockups   # writes mockups/*.png
```

## Device loop

```sh
GH0ST_HOST=pi@<device> scripts/deploy.sh            # build, install, restart
GH0ST_HOST=pi@<device> scripts/deploy.sh rollback   # back to stock
GH0ST_HOST=pi@<device> scripts/measure.sh gh0st       # PSS, wakeups, CPU idle
GH0ST_HOST=pi@<device> scripts/measure.sh boot        # the last boot, to the first frame
GH0ST_HOST=pi@<device> scripts/tear-test.sh 10    # full-screen stripes at the panel rate
GH0ST_HOST=pi@<device> scripts/tear-test.sh 10 4 overlay2   # the same under two overlays
```

`GH0ST_LOG=debug` logs the first frame time and, for each frame, the rows flushed and
the wake-to-draw, draw and flush times. SDK apps log each wake and what caused it (`signal`,
`shell`, `keys`, `portal`, `net`, `job`, `watch`, or none for a timer). The shell doesn't pass
`GH0ST_LOG` on: set it in a wrapper around the app's binary.

## Host runs

`gh0st shell --sim DIR`, and `--sim DIR` on any SDK app such as
`gh0st-settings`, runs the real loop on any host: keys come from a script
on stdin (format in `crates/gh0st-core/src/script.rs`), frames land in DIR as
PNGs. Point it at test apps and a scratch home so nothing real changes:

```sh
HOME=/tmp/gh0st-home GH0ST_APPS_OURS=... GH0ST_APPS_STOCK=... GH0ST_ICON_ROOT=... \
GH0ST_LOG=debug cargo run -p gh0st -- shell --sim /tmp/frames < session.txt
```

The shell starts on the lock screen. A session opens with `tab` then `enter`,
or sets `"gh0st.lock.password": false` in the scratch config.json before
the first run (the shell then moves it to `.config/gh0st/settings.json`).
Under `--sim` apps start unsandboxed.
`GH0ST_PASSWD` and `GH0ST_CHKPWD` swap `passwd -S` and `unix_chkpwd` for test
scripts.
`GH0ST_CLOCK=9:41` fixes the top bar's clock, so frames come out the same
on every run.
`GH0ST_SIZE=320x240` gives `--sim`, the mockups and the test driver a
screen of that size, the shell's too.
Under `--sim` the shell leaves USB drives alone unless `GH0ST_SYS` names a
fake sysfs tree (with a `mountinfo` file) and `GH0ST_DRIVE_HELPER` a
stand-in for `gh0st-helper drive`.
