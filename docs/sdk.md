# Writing a gh0st app

`gh0st-app` is the SDK for CardputerZero apps written in Rust. An app is a
stack of pages. Each page says which OS bars it wants, draws itself, and
answers keys. The SDK runs the event loop, maps the keyboard, draws the bars,
and sends only the changed rows to the panel.

What every screen looks like, and what every key does, is in `design.md`.
The SDK draws all of it, so an app follows it by using the SDK.

For whole apps on this SDK alone, read the Rust starter
(`skills/gh0st-app/starter/rust`: a list, a menu, a dialog, a job and a
setting), the examples in `crates/gh0st-app/examples` (`hello`, `counter`,
`prefs`) and `crates/gh0st-app/tests/own_widget.rs`. Gh0st's own apps,
such as Settings, also use `gh0st-core` and `gh0st-ui`, which make no
promise to apps, so they are no model for one.

C, C++ and Python apps use the same SDK through `libgh0st_app`, its C
ABI: `sdk-c.md` for C and C++, `sdk-python.md` for Python. This page
stays the guide to what each part does. An app in any other language
uses the contract in `apps.md` directly.

The SDK draws the OS bars inside the app. Under Gh0st, on its panel driver,
the shell draws the top bar over the app instead, from what the page says
it shows, so an idle app keeps no clock of its own. A page sees no
difference.

## Hello

You need Rust, the latest stable (1.98 or newer), and the device's
target:

```sh
rustup target add aarch64-unknown-linux-musl
```

`Cargo.toml`:

```toml
[package]
name = "hello"
version = "0.1.0"
edition = "2024"

[dependencies]
gh0st-app = { git = "https://github.com/therezor/CardPuterZeroOS", branch = "sdk-v1" }

[profile.release]
opt-level = "s"
lto = "fat"
codegen-units = 1
panic = "abort"
strip = "symbols"
```

The release profile is Gh0st's own: small code, one unit, no symbols,
for a 512 MB device. Keep `panic = "abort"`. The SDK is written for it:
nothing in it catches a panic or expects to outlive one, so a panic must
end the app at once. With it, the binary also carries no unwind tables.

`src/main.rs`:

```rust,no_run
use gh0st_app::prelude::*;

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

fn main() {
    gh0st_app::run(Hello);
}
```

Run it on a Mac or Linux PC. `--sim` needs one of those; on Windows, use
WSL. Keys come from stdin, one per line (Tests, below), and each new
frame is saved as a PNG:

```sh
printf 'down esc\nwait 800\nup esc\n' | cargo run -- --sim frames
```

### Build for the device

A git dependency brings no `.cargo/config.toml`, so the project needs its
own. Put this in `.cargo/config.toml`, beside `Cargo.toml`:

```toml
# Static musl binary, linked by the rust-lld that ships with rustup.
# No cross gcc, zig or Docker needed on the build host.
#
# Tuned for the Cortex-A53, minus aes and sha2: the CM0's A53 lacks the
# crypto extension (its /proc/cpuinfo lists fp asimd crc32 only), and code
# using it dies with SIGILL.
[target.aarch64-unknown-linux-musl]
linker = "rust-lld"
rustflags = ["-C", "target-cpu=cortex-a53", "-C", "target-feature=-aes,-sha2"]
```

Then:

```sh
cargo build --release --target aarch64-unknown-linux-musl
```

The binary is `target/aarch64-unknown-linux-musl/release/hello`, static,
so it runs on Gh0st OS and on stock firmware alike.

### Install it

An app is four files:

```text
/usr/share/APPLaunch/bin/hello                  the binary, mode 0755
/usr/share/APPLaunch/applications/hello.desktop
/usr/share/APPLaunch/share/images/hello.png     its icon
/usr/share/doc/hello/gh0st-app-NOTICES.txt      the SDK's licences
```

`hello.desktop`:

```ini
[Desktop Entry]
Type=Application
Name=Hello
Exec=/usr/share/APPLaunch/bin/hello
Icon=share/images/hello.png
X-Gh0st-SDK=1
X-Gh0st-Screen=any
X-Gh0st-Permissions=
```

- `Icon` is a square PNG, its path relative to `/usr/share/APPLaunch`.
  Stock firmware hides an entry without a PNG icon. Use your own; a
  `gh0st:` symbol is for Gh0st's own apps.
- `X-Gh0st-SDK=1` says the app is built on SDK v1 (Versions, below).
- `X-Gh0st-Screen=any` says the app lays out on any screen, as every SDK
  app does. On a TV its window gets a screen of its own size.
- `X-Gh0st-Permissions` asks the sandbox for what the app uses:
  `network`, `camera`, `mic`, `keyboard`, `;` between them. Hello uses
  none. The first three are on unless the user turns them off; for
  `keyboard` (every input device) Gh0st asks the user first.

The other folder, `/usr/share/gh0st/applications`, is for the OS's own
apps. `apps.md` lists every key the file can have.

### Hello to a .deb

`skills/gh0st-app/starter/rust` is a fuller Hello, ready to pack: the
same `Cargo.toml` and `.cargo/config.toml`, a page with a menu, a dialog
and a job, the `.desktop` file, an icon, `DEBIAN/control`, the notices
and `build-deb.sh`, which lays out the four files above:

```sh
cargo build --release --target aarch64-unknown-linux-musl
./build-deb.sh                                   # needs dpkg-deb
sudo apt install ./hello-zero_0.1.0_arm64.deb    # on the device
```

Copy the folder and rename `hello-zero` in every file. Put your name in
`DEBIAN/control`. To list the app in the Store, follow
`skills/gh0st-app/reference/packaging.md`, Getting into M5's Store.

### On stock firmware

An SDK app runs on M5's stock firmware too, with no Gh0st shell. The SDK
then draws its own bars and keeps its own clock, opens the panel itself
(`$LV_LINUX_FBDEV_DEVICE`, else `/dev/fb_lcd`), and reads the keyboard
itself (`$LV_LINUX_KEYBOARD_DEVICE`, else the stock path). Stock's
launcher closes it on Esc held 3 s, as Gh0st does. With no shell link,
these do nothing or stay in the app:

- The keyring: `secret` reaches only a Secret Service that runs there.
- The file chooser: `cx.pick` has no portal, says "No file chooser" and
  answers None.
- Notices: `cx.post` writes one nobody shows. `cx.notify` is a toast in
  the app.
- The shared clipboard: `cx.copy` and `cx.paste` keep the app's own.
- The pointer: no mouse or touch reaches the app.
- The shell's top bar over the app, so the app draws its own and wakes
  each minute for the clock.
- The rest of the link: `keep_awake`, system sounds, `cx.open`,
  `open_file`, running behind other apps, Home in the menu.

Design for the device, and check both: what works without the shell is
the app's to finish.

## The screen

The panel is 320x170. A page picks its OS bars, and the rows a bar doesn't
use belong to the page:

| Bars | The page gets |
|---|---|
| `Bars::top()`, the default | 320x132, between the top bar and the action bar |
| `Bars::top_only()` | 320x152, below the top bar, for a page that takes every key |
| `Bars::actions()` | 320x150, above the action bar |
| `Bars::none()` | all 320x170 |
| `Bars::full()` | all 320x170, with the menu chip over the right rail's foot |
| `Bars::actions().over()` | all 320x170, with the action bar over its foot |

`Bars::full()` is for a page that wants the whole screen and its menu on 8,
such as a viewfinder. The SDK draws the ≡ chip in the bottom right corner,
`theme().m.rail_w` wide, so the page keeps that corner for it: a side rail,
as the camera has.

`.over()` lays the action bar on a translucent strip over the page, which
keeps all 170 rows: a viewfinder that wants its chips and its whole
picture. Leave the last `hint_h` rows free of marks, so the chips read.

### Other screens

The sizes above are the CardputerZero's panel. An app runs on any screen it
is given: the theme's metrics follow the framebuffer's size, so the page
area grows and a list or a grid shows more rows. Type and row heights stay
the same. Lay a page out from `ui.area()` and `theme().m`, never from 320
or 170.

Where no keys sit under the screen (`m.keys_under` is false), the chips
spread evenly across a taller bar, each with its key's number over it.

A page can say more where there is room. `Page::detail` returns label and
value pairs about what is selected, and the SDK shows them under the page
whenever the page still keeps the panel's 132 rows: on a 320x240 screen or
a TV window, never on the CardputerZero. Files shows a file's size and
date this way. Keep anything the user needs in the page itself.

`GH0ST_SIZE=320x240` runs `--sim` and the test driver at that size, so a
page can be checked at a size no device has yet:

```sh
GH0ST_SIZE=320x240 cargo test        # your Driver tests at that size
GH0ST_SIZE=320x240 cargo run -- --sim frames < keys.txt
```

The top bar shows where you are and the device. The action bar has the page's
chips over keys 5 to 7 and the menu on 8, or key hints while the page types.
A page can change its bars at any time, for example to hide them while a
video plays:

```rust
use gh0st_app::prelude::*;

struct Player {
    playing: bool,
}

impl Page for Player {
    fn title(&self) -> &str {
        "Player"
    }

    fn icon(&self) -> &str {
        "square-terminal"
    }

    fn bars(&self) -> Bars {
        if self.playing { Bars::none() } else { Bars::top() }
    }

    fn draw(&self, ui: &mut Ui) {
        ui.message("square-terminal", "Nothing playing");
    }
}
```

The top bar shows the page's `icon` and `title`. On a page above the first,
the app's name follows in grey, or the page's `context`. `status` puts one
word of the app's own on the right, in a tone: `("REC", Tone::Critical)`.
`tabs` numbers the app's sessions and underlines the front one.

## Pages

The page passed to `run` is the app. `cx.push(page)` opens another page on top,
and Esc closes the top page, but never the first. When the last page closes,
the app exits.

A page needs `title` and `draw`. The other methods have defaults:

| Method | Called when |
|---|---|
| `bars` | Before each frame. The default is the top bar and the action bar |
| `icon`, `context`, `status`, `tabs` | Before each frame, for the top bar |
| `key` | A key is pressed. Esc and 4 go to `back` instead |
| `back` | Esc or 4 is pressed. Return false to stay, say after leaving a mode |
| `typing` | Before each key. Return true while a text field has focus |
| `start` | The page opens |
| `uncovered` | The page above it closed |
| `timer` | A timer from `cx.after` or `cx.every` fires |
| `job` | A process from `cx.spawn` prints a line or exits |
| `stop` | The page closes or the app quits. Save state here |
| `covered` | Help, the menu, a dialog or the busy card comes over the page |
| `front` | The app comes to the front, or goes behind another |

`lifecycle.md` draws the order: a page from `start` to `stop`, and the
app from launch to SIGTERM. `uncovered` was `resume` before SDK v1. A page
that still overrides `resume` hears it, through `uncovered`'s default.

After every event the SDK calls `draw` and compares the frame with the last
one. Only rows that changed go over SPI. A page never asks for a redraw and
never keeps a timer to animate an idle screen.

The SDK animates one thing of its own: a name too long for the selected row
of a list, an app list or a menu slides once to show its end, then rests on
its ellipsis. Its wakes end with it. It runs only in front, with nothing
over the page and `gh0st.animations` on, and starts again after a key press
or a click.

`cx.hold_screen(true)` stops frames until `cx.hold_screen(false)`, and with
them the clock's and battery's wakes. It is for a page whose screen another
program paints, or whose text is mid-change. Taken back, the screen is drawn
whole: the flush compares with the panel itself, so it rewrites whatever the
other program left.

An app never closes itself on Esc. Closing is the shell's, the same for
every app: Esc held 3 s sends SIGTERM, and its strip in the top bar's place
says so from 0.5 s. The SDK then calls `stop` on every page, top first, and
exits. Esc on the first page has no page to go back to, so the SDK tells
the shell (`close-hint`) and the strip shows at once. Without the shell,
stock's launcher holds Esc the same 3 s. A mouse's middle button held is
the same hold. Close app, the menu's last row, is the same close as a
command, for a mouse or a touch: it asks, then every page stops as on
SIGTERM. Under a shell that offers it, the menu has a Home row before
Close app: Fn+Tab as a row (`home`), and the shell pauses the app. `cx.quit()` ends the app from code.

## Keys

| Key | Physical key |
|---|---|
| `Key::Up`, `Down`, `Left`, `Right` | Fn+F, X, Z, C. Bare F, X, Z and C too, unless the page is typing |
| `Key::Enter`, `Tab`, `Backspace`, `Delete` | The key of that name |
| `Key::Back` | Esc, and 4 while not typing. It goes to `Page::back`, not `Page::key` |
| `Key::Soft(4)` to `Key::Soft(7)` | Number keys 4 to 7, under a chip the page shows |
| `Key::Char(c)` | Any key that types, with Shift, Caps and the Sym layer applied |
| `Key::Ctrl(c)`, `Key::Alt(c)` | Ctrl or Alt with a letter or digit |
| `Key::Other(code)` | Anything else, by Linux input code (`gh0st_app::codes`). Alt on its own comes here while the page types: a form shows a password on it |

8 opens the app menu and Fn+H opens Help; neither reaches a page. While the
page types, 8 types. Fn+Esc goes back as Esc does, except on a raw-key page,
where it is the Esc key itself. Under the shell, Fn+Tab switches apps and
the page never gets that Tab. Home (Fn+K) and End (Fn+N) are the page's:
they come as `Key::Other(codes::HOME)` and `Key::Other(codes::END)`.

The OS acts on the brightness, volume, mute and screenshot keys itself. They
still reach the page as `Key::Other`, so a page that shows those values can
read them again.

### Raw keys

A terminal needs every key as it is. A page whose `raw_keys` returns true gets
each press, repeat and release in `Page::raw`, as a `RawKey` with its code, its
text and Shift, Ctrl, Alt and Fn. Plain Esc still goes to `back`, as on every
page; Fn+Esc comes to `raw` as plain Esc, for vim and the like. Every
key but Esc and the modifiers repeats. `RawKey::text` keeps the character
under Ctrl and Alt, so Ctrl+[ can become ESC. Nothing is drawn after a raw key
unless the page calls `cx.redraw()`.

Help, the menu, a dialog and the busy card take the keys while they show,
releases too. A page that passes held keys on, to a program or a host,
lets go of them in `covered`, as it does in `front(false)`.

## Commands

A page lists what the user can do once, in `commands`. The SDK builds four
things from that list, so they never disagree:

- **The app menu.** 8 opens it in every app. Rows come in the order the page
  adds them, under the group headings it sets. The SDK adds Help and Close
  app last.
- **Help.** Fn+H opens it: the page's `about` text if it has one, the chips
  on screen, Esc and Enter, every command with keys under the mode it works
  in, then the keys that work everywhere.
  The menu's Help row opens it too, and so does `cx.show_keys()`.
  A page whose `esc_menu` returns true opens the menu when Esc on its
  first page is let go before the shell's strip shows (0.5 s). Held
  longer, Esc is the shell's. The terminal does this while typing.
- **The keys.** A command's keys run it while its mode is on. They also pick
  its row while the menu is open.
- **Chips.** `.chip(5, "search", "Find")` puts a chip over key 5 that runs
  the command while it is live. A chip the page sets in `bars` wins.

Three kinds of command:

| Kind | Menu row | Keys and Enter |
|---|---|---|
| `Command::action` | Label, keys on the right. A chevron with `.opens()` | Run it. From the menu, the menu closes first |
| `Command::toggle` | A switch | Flip it in place: the menu stays open |
| `Command::choice` | `‹ value ›` | Left and Right step it in place. Enter lists every value, given `.options` |

The page hears each one in `command(id, step, cx)`. `step` is `Run` for an
action, `Prev` or `Next` for a toggle or a choice, and `Nth(n)` for a key
from a range such as `1-9` or a pick from a choice's list. A toggle flips
on any step.

`.options(["Small", "Medium", "Large"])` gives a choice all its values, in
order, named as its value is. Enter on its menu row then opens the full
list over the menu, the value set checked. Up and Down move, Enter or a
digit from 1 to 7 picks, and Esc or 8 goes back to the menu with nothing
changed. Without
options Enter steps forward.

```rust
use gh0st_app::prelude::*;

const SIZE: u32 = 1;
const NIGHT: u32 = 2;
const FIND: u32 = 3;
const DOWN: u32 = 4;

const SIZES: &[&str] = &["Small", "Medium", "Large"];

struct Reader {
    size: usize,
    night: bool,
}

impl Page for Reader {
    fn title(&self) -> &str {
        "Reader"
    }

    fn commands(&self, c: &mut Commands) {
        c.group("View");
        // One row, two keys: r steps back, t forward. Enter lists all three.
        c.add(
            Command::choice(SIZE, "Text size", SIZES[self.size])
                .keys("r t")
                .options(SIZES.iter().copied()),
        );
        c.add(Command::toggle(NIGHT, "Night", self.night).keys("b"));
        // A menu row, the n key, and a chip over 5.
        c.add(Command::action(FIND, "Find").keys("n").chip(5, "search", "Find").opens());
        // Keys only: in Help, not in the menu.
        c.add(Command::action(DOWN, "Scroll down").keys("x").keys_only().repeats());
    }

    fn command(&mut self, id: u32, step: Step, _: &mut Cx) {
        match (id, step) {
            (SIZE, Step::Prev) => self.size = self.size.saturating_sub(1),
            (SIZE, Step::Nth(n)) => self.size = n.min(SIZES.len() - 1),
            (SIZE, _) => self.size = (self.size + 1).min(SIZES.len() - 1),
            (NIGHT, _) => self.night = !self.night,
            _ => {}
        }
    }

    fn draw(&self, ui: &mut Ui) {
        ui.text(SIZES[self.size]);
    }
}
```

### Keys

`keys` takes the keys as the keyboard shows them, split by spaces:

| Spec | Key |
|---|---|
| `n` | N, without Shift |
| `G` | Shift+G |
| `f x z c` | F, X, Z and C, or Fn with them (the arrows) |
| `Esc`, `Enter`, `Tab`, `Space`, `Bksp` | The key of that name |
| `PgUp`, `PgDn`, `Up`, `Del` ... | Keys of the Fn layer. They show as the device's keys: `Fn+L`, `Fn+M`, `Fn+F`, `Fn+Bksp` |
| `Shift+PgUp`, `Ctrl+s`, `Alt+x` | With modifiers |
| `1-9` | Digits 1 to 9: `Step::Nth(0)` to `Nth(8)` |

A choice with two keys steps back on the first and forward on the second.

- **Modes.** `.mode("Scroll mode", on)` names the mode a command's keys work
  in, for Help, and says whether it is on now. Its keys do
  nothing while it is off, but its menu row and the menu's letter for it
  still work.
- **Typing.** While `typing()` is true, letters, digits and symbols type, so
  commands bound to them don't run. Named keys still do.
- **Repeat.** A command runs once per press. With `.repeats()`, a held key
  runs it again and again. Once a press has run a command, that key's
  repeats and release never reach the page, even when the command changed
  the mode.
- **Asking first.** With `.confirm()`, a menu row needs pressing twice; it
  says "Press again" in between. Close app always does.
- **Mode switches.** A toggle with `.closes()` closes the menu once flipped,
  for a mode the user wants to use at once.
- **Hints.** `.hint(word)` names a command for a page that draws its own
  hint bar: `Commands::hints()` lists the live ones.
- **Fn.** Fn with Space, Enter, R, T, Y, G or V arrives as that key with
  Fn held: `"Fn+Space"`, `"Fn+r"`. The Fn layer changes every other key, and
  no program reads Fn, so these are free for an app's own commands even
  while it types. Fn+Tab is not: under the shell it switches apps.
- **Disabled.** `.enabled(false)` dims the row and its keys do nothing.
- **Raw keys.** Commands come first for raw-key pages too: `raw` gets only
  the keys no live command took.
- **Ids.** Keep yours below `0xffff_fff0`. The SDK's rows use the top ones.

8 and Fn+H never reach a page. `design.md` has the rules for the menu and
Help.

## A grid of tiles

`Tiles` keeps a grid's selection and scroll; `ui.pictures` draws it as a
grid of pictures, as the camera's gallery and Media's folders do. Each tile
is `theme().m.thumb_w` by `thumb_h`, `tile_gap` apart, and as many fit as
the page has room for: a bigger screen shows more of them. The closure says
what each tile on screen shows: its picture, an icon in its place, a
warning when it could not be drawn, and a badge in its corner. The selected
tile is ringed, and a pointer press on a tile selects it as the arrows
would; the release opens it, as Enter.

`Tiles::fitting(&m)` starts a grid with the room the page has between the
bars, so the tiles to ask a helper for are known before the first frame.
That frame learns the room it really has (a detail panel takes rows), and
`window()` then says which tiles show. `c.arrows(ids, labels)` binds the
four arrows as commands; step the grid with `Tiles::step`.

```rust
use gh0st_app::Tiles;
use gh0st_app::gfx::theme::CARDPUTER;
use gh0st_app::media::{Picture, Thumb};
use gh0st_app::prelude::*;

const LEFT: u32 = 1;
const RIGHT: u32 = 2;
const UP: u32 = 3;
const DOWN: u32 = 4;

struct Shots {
    pics: Vec<Picture>,
    grid: Tiles,
}

impl Page for Shots {
    fn title(&self) -> &str {
        "Shots"
    }

    fn commands(&self, c: &mut Commands) {
        c.arrows([LEFT, RIGHT, UP, DOWN], ["Left", "Right", "Up", "Down"]);
    }

    fn command(&mut self, id: u32, _: Step, _: &mut Cx) {
        let (dx, dy) = match id {
            LEFT => (-1, 0),
            RIGHT => (1, 0),
            UP => (0, -1),
            _ => (0, 1),
        };
        self.grid.step(dx, dy);
    }

    fn draw(&self, ui: &mut Ui) {
        ui.pictures(&self.grid, |i| match &self.pics[i] {
            p if p.is_empty() => Thumb::waiting(),
            p => Thumb::picture(p).badge("video"),
        });
    }
}

let mut grid = Tiles::fitting(&CARDPUTER);
grid.set_len(40);
assert_eq!(grid.window(), (0, 15)); // five across, three rows on the panel
# let _ = Shots { pics: Vec::new(), grid };
```

## Chips

The screen sits right above the number keys. A chip over 5, 6 or 7 runs when
its key is pressed, and arrives as `Key::Soft(n)`. Key 4 is Back, as in the
template, unless the page puts a chip there too; Esc is still Back. A chip
with no word shows its icon, and Help names it by the command it runs.

```rust
use gh0st_app::prelude::*;

struct Counter {
    n: i32,
}

impl Page for Counter {
    fn title(&self) -> &str {
        "Counter"
    }

    fn bars(&self) -> Bars {
        Bars::top()
            .chip(5, Chip::new("minus", "Less"))
            .chip(6, Chip::new("rotate-cw", "Reset").danger())
            .chip(7, Chip::new("plus", "More"))
    }

    fn key(&mut self, key: Key, _: &mut Cx) {
        match key {
            Key::Soft(5) => self.n -= 1,
            Key::Soft(6) => self.n = 0,
            Key::Soft(7) => self.n += 1,
            _ => {}
        }
    }

    fn draw(&self, ui: &mut Ui) {
        ui.big(&self.n.to_string());
    }
}
```

- **No chip for Enter or Esc.** Back, Open, Cancel and Save are on those
  keys; the bar is for the actions nobody would guess.
- **4 is Esc** and has no chip. **8 is the menu**, an icon-only chip the SDK
  adds. `.no_menu()` drops it for a page under its own menu.
- **One word**, 54 px at most in Label style: Reload fits, Refresh
  doesn't. A chip shows its word alone; the icon shows only on a chip with
  no word, such as the menu's.
- **Looks.** `.danger()` for taking something away, `.hold()` for loss that
  can't be undone (it runs only after its key is held 0.7 s), `.armed(true)`
  for a press-again step, `.on(true)` for a toggle that is on, `.main()` for
  a main action not on Enter, `.disabled(true)` and `.busy(true)`.
- **Commands.** `Chip::new(..).runs(id)` runs a command instead of sending
  `Key::Soft`; `Command::chip` does the same from the command's side.
- **While typing** digits type, so the bar shows `Bars::hints` instead.
- Icons are the Lucide names gh0st has built in (`assets/icons`).

## Lists

Most settings pages are a list. Keep a `List` in the page for the selection,
and build the rows in `draw`:

```rust
use gh0st_app::prelude::*;

struct Prefs {
    list: List,
    sounds: bool,
}

impl Page for Prefs {
    fn title(&self) -> &str {
        "Preferences"
    }

    fn key(&mut self, key: Key, cx: &mut Cx) {
        match self.list.key(key) {
            Some(Action::Open(0) | Action::Change(0, _)) => self.sounds = !self.sounds,
            Some(Action::Open(1)) => cx.toast("Version 1.0"),
            _ => {}
        }
    }

    fn draw(&self, ui: &mut Ui) {
        ui.list(
            &self.list,
            &[
                Row::toggle("Key sounds", self.sounds).icon("volume-2"),
                Row::link("About").icon("info"),
            ],
        );
    }
}
```

`list.key` moves the selection on Up and Down. It returns `Action::Open(i)`
for Enter and `Action::Change(i, -1 or 1)` for Left and Right. The list
scrolls to keep the selection in view.

| Row | Right side |
|---|---|
| `Row::link(label)` | A chevron. `.value("80%")` adds the current value |
| `Row::toggle(label, on)` | A switch |
| `Row::choice(label, value)` | The value between arrows, stepped with Left and Right. On Enter, `cx.choose` lists every value |
| `Row::info(label, value)` | A value, read only |
| `Row::level(label, percent)` | A bar and a percent, stepped with Left and Right |
| `Row::pick(label, picked)` | A check on the one picked, in a list of choices |
| `Row::tag(label, word, tone)` | A count or a word in a tone: "3", "New" |
| `Row::signal(label, level, secure)` | Signal bars and a lock, for a network |
| `Row::text(label)` | Nothing |

`.icon(name)` adds an icon on the left, on a tile of its tint; `.plain()`
drops the tile, for long lists of files. `.blank()` keeps the icon's column
empty, so options line up beside the one with a check. `.danger()` tints the
icon critical, for a row that takes something away. `.dim()` greys the icon
of a row that isn't available yet. `.disabled("needs a cable")` draws a row
that can't be used now, faint, with why on its right. `.armed(true)` says
"Press again" on its right while the row waits for a second press
(design.md, Asking first); the page keeps which row that is, and any other
key lets it go. A long list fills the rest of the page; a short one leaves
room for more below it.

The list learns its row count when it is drawn. A page whose rows change on
a key, before the next frame, tells it with `list.set_len(n)`, so a key
pressed in between moves over the new rows. `list.first()` is the first row
on screen, where a digit that picks a row counts from.

A long list, such as a folder's, wants `List::stopping()`: Up and Down stop
at its ends instead of wrapping. Every list moves a screen at a time on PgUp
and PgDn (Fn+L and Fn+M). Home (Fn+K) goes to its first row and End (Fn+N)
to its last. `.marked(true)` picks a row for an action on many, as files to
copy: an accent wash, and a check in place of its icon. The page keeps
which rows are marked.

## Text input

A page with a text field returns true from `typing` while the field has focus.
Letters and digits then type instead of moving or running chips, so the action
bar shows the page's hints instead of its chips. Name what Esc and Enter do;
Enter's pill is filled:

```rust
use gh0st_app::prelude::*;

struct Rename {
    name: TextField,
}

impl Page for Rename {
    fn title(&self) -> &str {
        "Rename"
    }

    fn bars(&self) -> Bars {
        Bars::top().hints([("Esc", "cancel"), ("Enter", "save")])
    }

    fn typing(&self) -> bool {
        true
    }

    fn key(&mut self, key: Key, cx: &mut Cx) {
        if self.name.key(key) == Some(Edit::Submit) {
            cx.settings().set_str("rename.name", self.name.text());
            cx.back();
        }
    }

    fn draw(&self, ui: &mut Ui) {
        ui.note("New name");
        ui.field(&self.name, "Name", true);
    }
}
```

`TextField::masked()` shows dots, for passwords.

A field has a caret. Left and Right (Fn+Z, Fn+C) move it, Home (Fn+K)
takes it to the start and End (Fn+N) to the end. Typing goes in at the
caret. Backspace deletes before it, and so does Delete (Fn+Bksp), since Fn
is often still held from moving. `key` returns `Edit::Moved` for these
keys, even when the caret can't go further, so a page doesn't also act on
Left or Right. A command the page binds runs before the field sees the
key, so a page that binds `del` turns it off while a field has focus.

### Forms

Two or more fields on a page go in a `Form`. Each has a label above it, Tab
moves between them, and one that is wrong gets a red edge and a line under it
until the user types in it. Alt shows and hides the password with focus.
`hints` names Tab's job for you, or Alt's on a password:

```rust
use gh0st_app::prelude::*;

struct Account {
    form: Form,
}

impl Page for Account {
    fn title(&self) -> &str {
        "Account"
    }

    fn bars(&self) -> Bars {
        Bars::top().hints(self.form.hints("back", "next"))
    }

    fn typing(&self) -> bool {
        true
    }

    fn key(&mut self, key: Key, cx: &mut Cx) {
        if self.form.key(key) != Some(Edit::Submit) {
            return;
        }
        if self.form.value(1).len() < 4 {
            self.form.error(1, "Too short: 4 or more");
            return;
        }
        let password = self.form.take(1);
        cx.spawn_with_input(&["passwd"], password.as_bytes());
        password.into_bytes().fill(0);
    }

    fn draw(&self, ui: &mut Ui) {
        ui.form(&self.form);
    }
}

let page = Account {
    form: Form::new().text("Your name").password("Password, 4 or more"),
};
# let _ = page;
```

A form zeroes its fields when dropped, and its `Debug` shows labels only.

### Dialogs

A question or one line of text that shouldn't take a page is a dialog: a
card over the page that takes every key until it closes. `cx.ask(id,
dialog)` opens it, and `Page::answer(id, answer)` hears how it ended:
`Answer::Yes(text)` on Enter, `Answer::No` on Esc.

```rust
use gh0st_app::prelude::*;

const RENAME: u32 = 1;

struct File {
    name: String,
}

impl Page for File {
    fn title(&self) -> &str {
        "File"
    }

    fn key(&mut self, key: Key, cx: &mut Cx) {
        if key == Key::Char('r') {
            cx.ask(RENAME, Dialog::text("Rename", "name").value(&self.name).yes("rename"));
        }
    }

    fn answer(&mut self, id: u32, answer: Answer, cx: &mut Cx) {
        match (id, answer) {
            (RENAME, Answer::Yes(name)) if name.contains('/') => {
                cx.ask(RENAME, Dialog::text("Rename", "name").value(&name).error("No / in a name"));
            }
            (RENAME, Answer::Yes(name)) => self.name = name,
            _ => {}
        }
    }

    fn draw(&self, ui: &mut Ui) {
        ui.heading(&self.name);
    }
}
```

| Dialog | Asks |
|---|---|
| `Dialog::text(title, placeholder)` | One line, up to 255 bytes, with a caret. A long one shows the part around the caret |
| `Dialog::password(title)` | A password: dots, and Alt shows it |
| `Dialog::device_password()` | The user's own password, before a root change or a secret shows. One card in every app |
| `Dialog::confirm(title, line)` | A question to read before deciding |

`.value(text)` fills the field, `.line(text)` adds a line under it,
`.yes(word)` and `.no(word)` name the keys, and `.error(why)` reopens it with
what was wrong. A dialog that loses data adds `.danger().hold()`: Enter does
nothing, and yes is a red chip on 7 held 0.7 s. A question with a second
answer that loses data, as Save or discard, adds `.also("discard")`: Enter
still says yes and Esc no, and the red chip on 7, held, comes back as
`Answer::Also`.

### Search

A long list gets type-to-search, as home has. Keep a `Search` in the page.
Start it from a Find chip on 6 or the `s` key. While it is active the page
is typing, and `Bars::search` puts the query in the action bar in place of
the chips. Fn+Z and Fn+C move the caret, Fn+F and Fn+X move the selection,
Enter picks, and Esc leaves search before it leaves the page. A caret key
comes back as `Edit::Moved`: return on it, so Left doesn't also step the
list:

```rust
use gh0st_app::prelude::*;

const NAMES: &[&str] = &["Camera", "Music", "Notes"];

struct Apps {
    list: List,
    search: Search,
}

impl Apps {
    /// The rows that match, best first.
    fn shown(&self) -> Vec<usize> {
        self.search.rank(NAMES.len(), |i| self.search.score(&[NAMES[i]]))
    }
}

impl Page for Apps {
    fn title(&self) -> &str {
        "Apps"
    }

    fn bars(&self) -> Bars {
        Bars::top()
            .chip(6, Chip::new("search", "Find"))
            .search(&self.search)
    }

    fn typing(&self) -> bool {
        self.search.active()
    }

    fn back(&mut self, _: &mut Cx) -> bool {
        !self.search.cancel()
    }

    fn key(&mut self, key: Key, cx: &mut Cx) {
        if !self.search.active() && matches!(key, Key::Soft(6) | Key::Char('s')) {
            return self.search.start();
        }
        match self.search.key(key) {
            Some(Edit::Changed) => return self.list.select(0),
            Some(Edit::Moved) => return,
            _ => {}
        }
        if let Some(Action::Open(i)) = self.list.key(key) {
            cx.toast(NAMES[self.shown()[i]]);
            self.search.cancel();
        }
    }

    fn draw(&self, ui: &mut Ui) {
        let rows: Vec<Row> = self.shown().into_iter().map(|i| Row::text(NAMES[i])).collect();
        ui.list(&self.list, &rows);
    }
}
```

The same bar finds text in a page of its own, as Text and the terminal
do. Give it the keys that step through matches with `Bars::hints`: with a
search active they go on the bar's right in place of `Esc cancel`, as many
as leave the query room. A page that takes raw keys types the query with
`search.raw(&k)`, and its caret moves the same way.

`score` takes the fields to search, best first: a match in a later field
ranks one step lower. It ranks a match at the start of a field first, then
at the start of a word, then anywhere, then the letters in order. Home
ranks the same way, and settles ties itself (`docs/design.md`).

### Long text and app lists

A text longer than the page scrolls. Keep a `Scroll` in the page, pass it
Up and Down, and draw with `ui.scroll_text`. It wraps the text, draws from
the scrolled line and adds a scrollbar. A page that draws its own lines
asks `scroll.layout(lines, fit)` for the first one to draw.

`ui.apps` draws apps as home's list does: a picture, a name, a line under
it and a tag on the right, such as "Update" or "45%". Its items are
`gfx::widgets::AppItem`s, and a `List` holds the selection:

```rust
use gh0st_app::gfx::widgets::{AppItem, Visual};
use gh0st_app::prelude::*;

struct About {
    scroll: Scroll,
    list: List,
}

impl Page for About {
    fn title(&self) -> &str {
        "About"
    }

    fn key(&mut self, key: Key, _: &mut Cx) {
        if !self.scroll.key(key) {
            self.list.key(key);
        }
    }

    fn draw(&self, ui: &mut Ui) {
        let tint = ui.theme().c.tints[0];
        let app = AppItem {
            label: "Notes",
            note: "Write things down",
            visual: Visual::Letter { ch: 'N', tint },
            pinned: false,
            count: 0,
            tag: Some(("Update", Tone::Info)),
        };
        ui.apps(&self.list, &[app]);
        ui.scroll_text(&self.scroll, "A long text, wrapped to the width.");
    }
}
```

`ui.tiles` draws the same items as home's grid: a badge and a name each, four
to a row, as many rows as fit. A `Grid` holds the selection: Left and Right
step along the rows, Up and Down move a row, and `key` returns the tile Enter
opened. The Store's home is one, with a list in its place when the user
picks List.

## A pointer

A mouse, or a touch, acts where it lands, as the keys for that spot would.
Each frame records what it drew: `ui.list` and `ui.apps` mark their rows,
`ui.tiles` and `ui.pictures` their tiles, and the bar its chips. So a page
built from these takes a pointer with no code of its own:

| Pointer | Does |
|---|---|
| Press on a row or a tile | Selects it, as Up and Down, or Left and Right, would |
| Release on the same one | Opens it, as Enter |
| Press on the top bar's back arrow, or the title after it | Esc. The arrow leads the bar on every page over the first, on a first page whose `can_back` returns true, and under the menu, Help or a dialog. With no top bar it is a chip on 4 |
| Press on a chip | Presses its key; the release lets it go, so a hold chip wants a hold |
| Press on a printed key (`ui.keys`, `ui.notice`, a header's, the hint bar's, the search bar's) | Runs its command, or presses the key its pill names until the release: `Enter`, `Bksp`, `5`, `s`, `Fn h`. Each pill of `f x` is its own |
| Press on a menu row | Selects it; the release runs it, as Enter. A row that asks first takes a second click |
| Press on a dialog's key pill | Presses its key: Enter says yes, Esc no. A held answer still wants its chip held |
| Press off the menu, Help or a dialog | Goes back, as Esc: a dialog cancels, never says yes. A press on a dialog's own ground does nothing |
| The right button | The page's menu, as key 8 opens it, on the row or tile under it. Over the menu it closes it, as 8 does. Over a dialog or the busy card, nothing. On a page that types every key, where 8 types, it is the way to the menu |
| The middle button, or a side button for back | Esc, a tap. Held 3 s, the shell closes the app, as Esc held: the page hears only the tap |
| The wheel | Up or Down, a notch a step, stopping at a list's or a menu's ends. Turned under a press on a row, the release opens nothing |
| A drag from a row or a tile, mouse or finger | Scrolls the list or grid with the pointer, a whole row each time it passes a row's height. The press clicks nothing |
| A drag over the menu or Help | Steps it as the wheel does, a line for each one passed, so a finger can scroll them. The press clicks nothing |
| Motion with no button down | Nothing: the shell moves the cursor, and the page hears no move |
| Motion with the button down, elsewhere | Comes to `Page::pointer` as a drag; nothing else |
| A cancel: the mouse pulled out mid-press | A key the press held goes up, nothing opens, and `Page::pointer` hears `PointerKind::Cancel` to drop a drag |
| The menu, Help or a dialog comes over a held press | The same cancel: the release will land on the cover, so the page drops its drag now |
| A press or a release read before the frame it changed is drawn | Nothing. A second click queued behind one that opened a page, a folder, the menu or a dialog, moved the selection or scrolled was aimed at the frame before: it is never that dialog's Enter or a row of the new folder, and a right click opens no menu on the wrong row. Its release goes nowhere either. Wheel notches read together stop at the list's end |

A page that draws its own marks a spot with `ui.hit(rect, Target::Raw(id))`,
`Target::Command(id)` to run a command on a press, or `Target::Key(code)` to
hold a key down while the button is. `Page::pointer`
hears every press, release and wheel first, with what is under it; return
true to take it. `e.fraction()` is how far across its target the press
is, 0 to 1: where a seek bar or a slider goes.

While the button is down, motion comes as `PointerKind::Move`, with the
target and rect the press landed on, wherever the pointer is now: a slider
follows it off its track, and `fraction()` stops at the ends. `e.from` is
where the press landed, and `e.touch` says a finger made it, not a mouse.
A page that takes a move is drawn again, at most once a panel refresh
(20 ms); one that doesn't is not. Bare motion reaches no page: there is no
hover.

Which drag scrolls: a press on a row of `ui.list` or `ui.apps`, or a tile
of `ui.tiles` or `ui.pictures`, that moves more than `theme::DRAG_SLOP`
(6 px). The page hears `PointerKind::Cancel` for the press, the release
clicks nothing, and the list starts a row further on for each row's
height the pointer went up, down to its ends. The selection moves with
the arrows, as the wheel's does, only as far as keeps it on screen. A frame
is drawn each time a row is passed, and no faster than the panel. A page
that takes the press in `Page::pointer` keeps the drag as its own: a
slider, a seek bar, a row that moves a pin. A press on a spot of the
page's own (`Target::Raw`) never scrolls. A page whose content scrolls by
itself, as Text's and the terminal's, takes its moves and scrolls with
`e.from` and `e.touch`: by convention a mouse drag over text selects it
and a finger's scrolls it. There is no fling: the list stops where the
pointer lets go.

```rust
use gh0st_app::gfx::Rect;
use gh0st_app::prelude::*;

const SWATCH: u32 = 1;

struct Paint {
    picked: bool,
}

impl Page for Paint {
    fn title(&self) -> &str {
        "Paint"
    }

    fn pointer(&mut self, e: &Pointer, _: &mut Cx) -> bool {
        let hit = e.target == Some(Target::Raw(SWATCH)) && e.kind == PointerKind::Press;
        self.picked |= hit;
        hit
    }

    fn draw(&self, ui: &mut Ui) {
        let a = ui.area();
        let r = Rect::new(a.x + 10, a.y + 10, 40, 40);
        let accent = ui.theme().c.accent;
        ui.canvas().fill(r, accent);
        ui.hit(r, Target::Raw(SWATCH));
    }
}
```

The right button opens the menu key 8 opens, over the whole page, after
it selects the row or tile under the pointer.

`testing::Driver` has `click`, `press`, `release`, `wheel`, `move_to` and
`hits`, and `keys` takes a script's pointer lines (`move`, `click`,
`press`, `release`, `wheel`, `rclick`, `mclick`, `back`, `touch ...`;
Tests, below).

### Where it comes from

An app opens no mouse or touchscreen and draws no cursor. The mouse is the
Gh0st shell's, as on a desktop: it draws the one cursor, and tells the app
in front what lands on its page over the link (`pointer`, version 5,
`apps.md`). The SDK routes those as above. On stock M5 OS, and with no
shell, there is no pointer. Under `--sim` the script's pointer lines stand
in for it, and `Driver::shell_pointer` sends the link's message.
`Driver::shell_burst` sends several with no frame between, as a slow frame
leaves them.

## Drawing

Each `Ui` call stacks below the last, inside the page's area, with the OS
margins, fonts and colours:

| Call | Draws |
|---|---|
| `heading`, `text`, `note` | A title line, body text, smaller grey text. Text wraps |
| `styled` | Text in a face, colour and leading of the page's own, wrapped: a page with a voice, as setup's training |
| `header` | A bold title, with an app's picture and a line beside it, a tag or keys on its right, and tags under it: `Header::new(name).picture(v).meta(line).tag("Installed", Tone::Ok)`. A key with a command runs it on a pointer press |
| `section`, `readout` | A small accent label, then label and value pairs |
| `list`, `field` | A list or a text field, as above |
| `big` | Large centred text, for a number or a word |
| `message` | An icon and a line, centred, for an empty or waiting state |
| `notice` | An icon in a tone, a line, a note and the keys that act: empty lists, errors |
| `progress` | A labelled bar, or a moving segment while the end isn't known |
| `pictures` | A grid of pictures, as above |
| `viewer` | A picture on the whole screen, for a page whose bars leave it all: `media::Viewer::new(&pic).place("3 of 14").details(&lines)`, with `.zoom(&view)`, `.failed(why)`, a play mark (`.mark("play", target)`) and a video's `.seek(bar, id)`. `.halves(prev, next)` makes a press on either half step through the pictures |
| `qr` | A QR code for a phone camera, with labelled values beside it |
| `space` | A gap, in pixels |

### Layout

Calls stack down the page. To place things otherwise:

| Call | Does |
|---|---|
| `ui.columns(&[Size::Share(2), Size::Px(100)], \|ui, i\| ..)` | The rest of the page side by side; each part stacks on its own, and a list in it fills it |
| `ui.region(rect, \|ui\| ..)` | Any rect as a page of its own |
| `ui.take(h)` | `h` rows of the flow as a rect, to draw by hand |
| `ui.keys(&[KeyHint::new("Enter", "open"), KeyHint::new("s", "save").runs(SAVE)])` | Keys and what they do, centred; a pointer press runs one's command, or presses the key |
| `ui.pills(x, y, "z c")` | Key pills where a control prints the keys that move it; a pointer press on one presses its key |
| `ui.slider(rect, &slider, ink, id)` | A `Slider` across `rect`: a track, a tick at its default and a knob. Its keys step it (`Slider::step`, `Slider::key`); a pointer press comes to `Page::pointer` as `Target::Raw(id)`, and `Slider::point` puts the knob there |

Text wraps with `gh0st_app::gfx::text::wrap`, the same wrap `ui.text` uses.

Text may hold emoji: every widget and `font.draw` show them as pictures,
flags, skin tones and joined ones included. In a field each is one character
to the caret and Backspace. A symbol such as ▶ is text until U+FE0F follows
it. The pictures come from Gh0st OS's `gh0st-emoji` package.
Without it, as on stock, an emoji is a box, and `font.drawable(text)` tells.
`GH0ST_EMOJI_PACK` names another copy of the file.

For anything else, draw pixels yourself. `ui.area()` is the page's rect in
screen coordinates, `ui.column()` where text starts and how wide it wraps, `ui.canvas()` is clipped to it, and `ui.theme()` has the
palette and fonts. `gh0st_app::gfx` has what a page draws with:

| Module | Has |
|---|---|
| `gfx` | `Canvas`, `Color`, `Rect`, `Theme`, `Font` and `Image`, the ones a page names most |
| `canvas` | `Canvas`: fills, rounded rects, circles, masks, `blit565` and `image` |
| `color` | `rgb`, `hex`, `parse_hex`, `to_rgb8`, `mix`, `blend`, `luminance`, `contrast` |
| `geom` | `Rect` |
| `font`, `text` | A face's `measure`, `draw` and `draw_elided`; `text::wrap` and `wrap_max` |
| `icon` | `icon(name, size)` and `draw`, by Lucide name, in an `IconSize` |
| `image` | `Image::from_png` and `load_png`, scaled once |
| `theme` | `Theme`, `Palette`, `Metrics`, `Fonts`, `Tone`, `Syntax`, `PALETTES` and `CARDPUTER` |
| `cells` | `CellGrid`, below |
| `widgets` | `AppItem` and `Visual` for `ui.apps`, `Look` for a chip, `caret` and `scrollbar` |

That is all of it. The OS's own programs draw with more of `gh0st-ui`, the
crate underneath, which makes no promise to apps.

```rust
use gh0st_app::gfx::Rect;
use gh0st_app::prelude::*;

struct Bar;

impl Page for Bar {
    fn title(&self) -> &str {
        "Level"
    }

    fn draw(&self, ui: &mut Ui) {
        let a = ui.area();
        let accent = ui.theme().c.accent;
        ui.canvas().fill(Rect::new(a.x + 20, a.y + 60, 140, 12), accent);
    }
}
```

Never pick colours or sizes by hand. Take them from the theme by role, so the
app follows the palette the user picks in Settings, custom schemes included:
`theme().c.fg`, `.muted`, `.accent`, `.surface`, `.border`, `.c.soft()`,
`.c.disabled()`, and a tone's colour with `.c.tone(Tone::Warning)`.
`design.md` lists every role. `cx.toast_tone(Tone::Ok, "Saved")` gives a
toast a tone. A toast wraps and stays longer for each line, but it is cut
past six: put more in a dialog or a notice.

`canvas.blit565(x, y, w, h, stride, &px)` copies RGB565 pixels as they are,
clipped, a row at a time: a camera frame or a video. It is the fast path;
`canvas.image` blends and is for icons and pictures with alpha.

### Your own widget

A control the SDK lacks is a struct of your own with three methods, the
shape `Slider` has: `draw` takes its rows of the flow with `ui.take`,
draws in the theme's roles and marks its spots with `ui.hit`; `key` and
`pointer` change it and say whether they did. The page holds it, forwards
keys and pointer events to it, and gives each copy its own ids. Because
it draws with the same canvas, theme and hit map as the SDK's parts, it
scales with the screen, follows the palette and takes a mouse.
`crates/gh0st-app/tests/own_widget.rs` is a full one, tested at three
sizes with the lint on.

```rust
use gh0st_app::gfx::Rect;
use gh0st_app::prelude::*;

/// A number Left and Right step, or a press on its sign.
struct Stepper {
    value: i32,
}

impl Stepper {
    fn draw(&self, ui: &mut Ui, id: u32) {
        let t = *ui.theme();
        let r = ui.take(t.m.row_h);
        let (x, w) = ui.column();
        let plus = Rect::new(x + w - r.h, r.y, r.h, r.h);
        let base = r.y + (r.h + t.f.body.cap()) / 2;
        let n = self.value.to_string();
        t.f.body.draw(ui.canvas(), x, base, &n, t.c.accent);
        ui.canvas().round_rect(plus, t.m.radius, t.c.border);
        t.f.body_bold.draw(ui.canvas(), plus.x + 6, base, "+", t.c.fg);
        ui.hit(plus, Target::Raw(id));
    }

    fn key(&mut self, key: Key) -> bool {
        let by = match key {
            Key::Left => -1,
            Key::Right => 1,
            _ => return false,
        };
        self.value += by;
        true
    }

    fn pointer(&mut self, e: &Pointer, id: u32) -> bool {
        let hit = e.kind == PointerKind::Press && e.target == Some(Target::Raw(id));
        self.value += hit as i32;
        hit
    }
}

struct Copies {
    count: Stepper,
}

impl Page for Copies {
    fn title(&self) -> &str {
        "Print"
    }

    fn key(&mut self, key: Key, _: &mut Cx) {
        self.count.key(key);
    }

    fn pointer(&mut self, e: &Pointer, _: &mut Cx) -> bool {
        self.count.pointer(e, 1)
    }

    fn draw(&self, ui: &mut Ui) {
        ui.heading("Copies");
        self.count.draw(ui, 1);
        ui.note("Left and Right change it.");
    }
}
# let _ = Copies { count: Stepper { value: 1 } };
```

Test it as any page: `Driver::sized` at the sizes it must fit, `d.lint()`
for text off its box or under the bars, `click` on the spots `d.hits()`
lists. A widget every app wants belongs in the SDK: it moves into
`gh0st-app` with its drawing in `gh0st_ui::widgets`, and the apps that
drew their own copy use it.

### Text in cells

A page of monospaced text, as Text and the terminal draw, sets it in
`gfx::cells::CellGrid`. `CellGrid::sized(i)` is text size `i` of
Terminus, the face both use: the cell's width and height, its baseline,
the regular, bold and icon faces. `fit(w, h)` is the columns and rows that
fit a rect, `cell(x, y, col, row)` a cell's rect, and `at(x, y, px, py)`
the cell under a point, for a pointer press. `draw_in(c, font, cell, s,
color)` draws a char in its cell, or an emoji scaled to it. A bigger screen fits more
cells, never bigger ones. Text runs to the page's edge, so leave
`theme().m.scrollbar_w` on the right for `widgets::scrollbar`, the scroll
mark every list draws.

Where text goes, draw the caret with `gfx::widgets::caret(c, t, x, top, h,
typing)`: `theme().m.caret_w` wide, in the accent while keys type there and
muted while they don't. Fields, the search bar, Text and setup's lesson
all draw this one, so a caret looks the same in every app.

## Work in the background

`cx.spawn` runs a program without a shell. Its output reaches `job` a line at
a time, then its exit code. It runs in the app's own event loop, so nothing
blocks and no thread starts:

```rust
use gh0st_app::prelude::*;

struct Volume {
    level: String,
}

impl Page for Volume {
    fn title(&self) -> &str {
        "Volume"
    }

    fn start(&mut self, cx: &mut Cx) {
        cx.spawn(&["wpctl", "get-volume", "@DEFAULT_AUDIO_SINK@"]);
    }

    fn job(&mut self, _: Job, event: JobEvent, _: &mut Cx) {
        match event {
            JobEvent::Line(line) => self.level = line,
            JobEvent::Done(code) if code != Some(0) => self.level = "No audio".into(),
            _ => {}
        }
    }

    fn draw(&self, ui: &mut Ui) {
        ui.text(&self.level);
    }
}
```

Work the user waits for, such as a root helper, gets `cx.busy("Applying…")`
and `cx.idle()` when it ends. After 0.3 s the page dims under a card with
that text, and keys wait until `idle`, so a second press can't start it
again; Esc hides the card. Quicker work never shows it.

`cx.after(ms)` fires `timer` once. `cx.every(ms)` fires it until
`cx.cancel(timer)`. Each firing wakes the CPU, so keep timers for things on
screen. Closing a page stops its timers and kills its jobs. A page that
shows the time arms `cx.after(cx.to_next_minute())`, and again from its
timer: the wall clock's next minute on a device, the test driver's own
minutes in tests.

### Your own fds and children

A job hands out whole lines and closes stdin. When an app needs more, a PTY
or a socket, it joins its own fd to the loop:

- `cx.watch(fd)` returns a `Watch`. `Page::ready` runs when the fd is
  readable or its other end closed. Read until it would block. Make the fd
  non-blocking.
- `cx.write(watch, bytes)` writes without blocking. What doesn't fit waits in
  order and goes out when the fd has room.
- `cx.watch_priority(fd)` wakes `ready` on priority data (POLLPRI) only.
  An open `/proc/self/mountinfo` raises it when a mount comes or goes, and
  always reads as readable, so a plain watch would spin. Files lists USB
  drives this way.
- `cx.unwatch(watch)` takes the fd out. The page still owns it and closes it.
- `cx.hold_reads(watch, true)` stops `ready` for it until false. What comes
  waits in the fd, and its writer blocks once that is full. Writes still go
  out. The terminal holds a tab's output this way while its text is selected.
- `cx.adopt(pid)` takes a child the page started itself. Its exit comes to
  `Page::exited`. The SDK reaps every child, so never call `waitpid`.

`ready` and `exited` draw only when the page calls `cx.redraw()`, so output
that changes nothing on screen costs no frame. A page that changes faster
than the panel shows returns its least gap from `Page::frame_ms`; the SDK
then draws the latest state at most that often.

```rust,no_run
use gh0st_app::prelude::*;
use std::os::fd::RawFd;

struct Tail {
    fd: RawFd,
    lines: usize,
}

impl Page for Tail {
    fn title(&self) -> &str {
        "Tail"
    }

    fn start(&mut self, cx: &mut Cx) {
        cx.watch(self.fd);
    }

    fn ready(&mut self, _: Watch, cx: &mut Cx) {
        let mut buf = [0u8; 4096];
        // SAFETY: reads into a stack buffer of its own length.
        let n = unsafe { libc::read(self.fd, buf.as_mut_ptr().cast(), buf.len()) };
        if n > 0 {
            self.lines += buf[..n as usize].iter().filter(|&&b| b == b'\n').count();
            cx.redraw();
        }
    }

    fn frame_ms(&self) -> u64 {
        20
    }

    fn draw(&self, ui: &mut Ui) {
        ui.big(&self.lines.to_string());
    }
}
```

### A helper beside the app

Some work needs a library an app can't link: libcamera, ffmpeg. That work
runs in a helper program the app starts, a sidecar. The camera's
`gh0st-camd` and the media app's `gh0st-mediad` are two.

- `sidecar::Sidecar::spawn(argv, env, ring)` starts it in its own process
  group with its ends of a socket pair and of a `frames::Ring`, as fd
  numbers in the two variables `env` names. Watch `fd()`, adopt `pid`,
  and drain `recv()` in `ready`. `Sidecar::thread` runs a fake in its
  place, for tests and mockups.
- `frames::Ring` is shared memory in slots of RGB565, each with a sequence
  number. The helper draws a picture into a slot and names the slot in a
  message, so pictures never cross the socket. `native/av/ring.cpp` is the
  C++ writer.
- `media` draws what comes back. `Picture` reads a slot and draws it
  centred. `PictureView` keeps a picture's zoom steps, fit or fill, and
  where the view is, and asks for no more than the screen shows.
  `SeekBar` draws a video's time and progress, and `AskQueue` keeps one ask
  in flight so the newest view is never stuck behind a page of tiles.

### Network tools

An app the user grants Network tools runs Kali's network tools as jobs,
with `CAP_NET_RAW` and `CAP_NET_ADMIN` and no root (`kali.md`). Ask for it
in the `.desktop` file:

```ini
X-Gh0st-Permissions=nettools
```

`cx.net_tool(argv)` runs a tool on the list; `cx.net_tool_on(iface,
monitor, argv)` makes a Wi-Fi interface ready first, in monitor mode if
asked, and puts it back after. Lines and the exit code reach `job` as
for `spawn`. When the helper wants the password, the SDK asks for it
with the device's password dialog, and asks again after a wrong one. A
refusal is one line saying why, then an exit code:

| Code | Why |
|---|---|
| 210 | The password: wrong too often, or the dialog was cancelled |
| 211 | No grant: Settings > Apps > Network tools is off |
| 212 | The tool isn't on the list |
| 213 | Kali isn't installed |
| 214 | The interface is in use: a connection, the hotspot or another tool |
| 215 | Anything else, said in the line |

The tool starts in `cx.net_tool_folder()`, `~/.local/share/net-tools/<stem>`:
captures land there. Closing the page hangs up, and the tool ends.

```rust
use gh0st_app::prelude::*;

struct Scan {
    hosts: Vec<String>,
    note: String,
}

impl Page for Scan {
    fn title(&self) -> &str {
        "Scan"
    }

    fn key(&mut self, key: Key, cx: &mut Cx) {
        if key == Key::Enter {
            self.hosts.clear();
            cx.net_tool(&["nmap", "-sn", "-oG", "-", "192.168.1.0/24"]);
        }
    }

    fn job(&mut self, _: Job, event: JobEvent, _: &mut Cx) {
        match event {
            JobEvent::Line(l) if l.starts_with("Host:") => self.hosts.push(l),
            JobEvent::Line(l) => self.note = l,
            JobEvent::Done(Some(0)) => self.note = format!("{} up", self.hosts.len()),
            _ => {}
        }
    }

    fn draw(&self, ui: &mut Ui) {
        ui.text(&self.note);
    }
}
```

`testing::FakeNetTools` stands in for the helper in tests: a password, a
tool's fixed output and code, and the requests it heard.

### Running behind

When the user allows it (Settings > Apps, or `X-Gh0st-Background=true` in the
`.desktop` file), an app keeps running while another is in front. The shell
tells the SDK over the shell link, and the SDK stops drawing and reading keys
until the app is back. Timers, jobs and watched fds go on. `cx.in_front()`
says which. `cx.notify(text)` reaches the user either way: a toast in the
app, or one the shell draws over whatever is in front.

Every page hears `Page::front(false)` when the app leaves the front, and
`front(true)` when it is back. An app not allowed to run behind is stopped
right after, so `front(false)` is where it lets go of a device, such as a
camera, and finishes a file it was writing.

### The clipboard

`cx.copy(bytes)` puts text on the clipboard every app shares, through
`gh0st session`, about 1 MB at most; `cx.paste()` gives back what was
copied last, by this app or another. Bytes stay as they are, so text that
isn't UTF-8 survives. Only the app in front may copy or paste: an app
behind gets None, so it can't watch what the user copies. `cx.copy` is
false when the session refuses: the app is behind, or the copy is past
what one bus message carries. The lock clears the clipboard, so keep no
copy of your own to paste when `cx.paste()` gives None. Ctrl+V types the
first line with text into a typing page or a dialog's field, by itself,
leaving out bytes that aren't UTF-8. Off the device, and in a test, the
app keeps its own: `Driver::clipboard()` reads it, `Driver::set_clipboard()`
fills it and `Driver::clear_clipboard()` empties it as the lock does.

### The network

A link or an address that comes or goes (a cable pulled, Wi-Fi joined, an
address renewed) redraws the top bar at once, and every page hears
`Page::network_changed(cx)`: read again what the page shows of the
network. The SDK learns it from netlink; nothing polls. Behind another
app the SDK doesn't listen, and the pages hear it once when the app is
back, if anything changed meanwhile. `Driver::network_changed()` sends it
in a test.

### Low memory

The device has 512 MB. When memory runs short, every page hears
`Page::low_memory(level, cx)`: 50 low, 100 medium, 255 critical. Drop
what can be built again, such as caches and decoded pictures. A page behind
others hears it too. `Driver::low_memory(level)` sends it in a test.

```rust
use gh0st_app::{Cx, Page, Ui};

struct Viewer {
    thumbs: Vec<Vec<u16>>,
}

impl Page for Viewer {
    fn title(&self) -> &str {
        "Viewer"
    }

    fn draw(&self, _: &mut Ui) {}

    fn low_memory(&mut self, _level: u8, _cx: &mut Cx) {
        self.thumbs = Vec::new();
    }
}
```

### Notifications

A notice outlives the toast: it waits in the shell's notifications until the
user clears it, and puts a count on the app's tile. `cx.post(tag, title,
body)` posts one; posting the same `tag` again replaces it, and
`cx.unpost(tag)` takes it back. The shell toasts a new one over whatever is
in front, never while the device is locked.

```rust
use gh0st_app::prelude::*;

struct Recorder;

impl Page for Recorder {
    fn title(&self) -> &str {
        "Recorder"
    }

    fn start(&mut self, cx: &mut Cx) {
        cx.post("saved", "Recording saved", "Memo 12 · 4:31");
    }

    fn draw(&self, ui: &mut Ui) {
        ui.text("Saved");
    }
}
```

`cx.post_with` takes a `Post` for more: a count on the tile, a tone,
another app for Enter to open, chips and a file (below, Opening files).
`cx.open(name)` asks the shell for another app, by
its desktop file stem or its program: this app pauses and comes back when
that one closes.

### The screen timeout

After `dark_time` with no key, the shell turns the screen off and pauses the
app in front, or sends it behind when it may run in the background. An app
the user watches without typing, a player or a clock, calls
`cx.keep_awake(true)` and the screen stays on while it is in front.
`cx.keep_awake(false)` lets it go dark again. Ask only while it matters:
the screen is the biggest drain after Wi-Fi.

### The lock

When the device locks, every page hears `Page::locked(true, cx)`, in front
or behind, and `locked(false, cx)` when it unlocks. An app that shows
something past the panel hides it there: the Desktop locks its TV. A
background app keeps running while the device is locked, so this is where
it stops showing or taking input. `Driver::locked(on)` sends it in a test.

### Sounds

Keys sound on their own while the user has System sounds on: a tick when
the selection moves, a blip for Enter, a chip, a command or a menu entry,
and a falling blip for a step back. A raw-key page makes none, so a game
or the terminal stays quiet, and so does a page whose `quiet` is true, as
a camera's viewfinder. For an event no key shows, ask for one:
`cx.sound(Sound::Error)` when a scan finds nothing, `Sound::Notice` when a
download is done, `Sound::Shutter` for a photo. An ask plays on a quiet
page too. The shell plays them, and only for the app in front.

## Settings and files

`cx.settings()` reads and writes `~/.config/cardputerzero/config.json`. The
shell and the stock apps share this file. Each write re-reads it first, so
changes others made meanwhile stay. Start your keys with your app's name and a
dot (`prefs.sounds`).

Some keys belong to the OS. Writing `gh0st.palette` re-themes the app at
once, and the shell when the app exits. `brightness` and `dark_time` hold the
screen's brightness and timeout.

`cx.data_dir()` is a directory for the app's own files,
`~/.local/share/<app id>`.

Passwords and tokens go in the keyring, never in a file. From Rust, use
`gh0st_app::secret`; other languages use the standard Secret Service API
(libsecret, python `keyring`). The keyring encrypts them, and only your app
reads its own without asking the user (`docs/keyring.md`).

```rust,no_run
use gh0st_app::secret::{Keyring, Lookup};

let mut kr = Keyring::connect();
let who = [("server", "nas.local"), ("user", "me")];
kr.store("nas.local", &who, b"hunter2", true).ok();
match kr.lookup(&who) {
    Lookup::Found(pw) => { let _ = pw.as_bytes(); }
    // Locked, or another app's: the shell asks the user. Watch `kr.fd()`
    // and look again once `kr.ended(&prompt)` says it went through.
    Lookup::Locked(items) => { let _prompt = kr.unlock(&items); }
    _ => {}
}
```

`store` with `replace` gives an item of yours with the same attributes the
new secret. A `Secret` zeroes its bytes when it drops. `delete(item)`
returns a prompt: the keyring confirms with the user first. Notifications go through
`org.freedesktop.Notifications` or a notice file (`docs/apps.md`).

### Opening files

An app that opens files says which in its `.desktop` file, with a field
code in `Exec` (`docs/apps.md`, Opening files):

```ini
Exec=/usr/share/APPLaunch/bin/my-viewer %f
MimeType=text/plain;image/png;
```

The files it was started with come to `Page::opened` right after `start`.
So does each file another app opens here while it runs: the shell brings
it to the front and hands the file over. The page on top hears it.

```rust
use gh0st_app::prelude::*;
use std::path::PathBuf;

struct Viewer {
    file: Option<PathBuf>,
}

impl Page for Viewer {
    fn title(&self) -> &str {
        "Viewer"
    }

    fn draw(&self, ui: &mut Ui) {
        let _ = ui;
    }

    fn opened(&mut self, paths: &[PathBuf], cx: &mut Cx) {
        self.file = paths.first().cloned();
        cx.redraw();
    }
}
```

To open a file elsewhere, `cx.open_file(path)` uses the app its type opens
with, and `cx.open_with(id, path)` a chosen one. This app pauses and comes
back when that one closes. `cx.handlers(path)` lists the apps that open a
file, the default first, for an Open-with list. `cx.always_open_with(path,
id)` makes one the default for the file's type, in
`~/.config/mimeapps.list`.

`cx.open_uri(uri)` opens a web address in the app that takes those, or hands
the text of a Wi-Fi QR code to Settings, which asks the user before it joins.
Both go through the portal (`portal.md`). A toast says so if nothing can open
it.

To ask the user for a file, `cx.pick(spec)` goes through the file portal
(`portal.md`): Files comes up over the app as the chooser, and the answer
comes to `Page::picked`, the paths or None.

```rust
use gh0st_app::prelude::*;
use gh0st_app::{Pick, PickSpec};
use std::path::PathBuf;

struct Editor;

impl Page for Editor {
    fn title(&self) -> &str {
        "Editor"
    }

    fn draw(&self, ui: &mut Ui) {
        let _ = ui;
    }

    fn key(&mut self, key: Key, cx: &mut Cx) {
        if key == Key::Enter {
            cx.pick(PickSpec::save("notes.txt").filter("Text", &["text/plain"]));
        }
    }

    fn picked(&mut self, _pick: Pick, paths: Option<Vec<PathBuf>>, cx: &mut Cx) {
        if let Some(p) = paths.and_then(|p| p.into_iter().next()) {
            cx.toast(&format!("Saving to {}", p.display()));
        }
    }
}
```

`PickSpec::open()`, `save(name)` and `folder()` say what to ask;
`filter`, `multiple` and `starting_in` refine it. A page that closes
takes its pick with it: the chooser goes, and no answer reaches the page
in its place. If the session leaves before it answers, the answer is
None. In tests, `Driver::picks` lists what was asked and
`Driver::answer_pick` answers.

`cx.post_with(tag, title, body, Post { actions, default, file,
..Post::default() })` posts a notice with up to three chips, the action
Enter runs, and a file Enter opens. A picked chip comes to
`Page::notice_action(tag, id)`, even while the app runs behind: a
player's Pause and Next work without it coming to the front.

`gh0st_app::watch::DirWatch` watches a folder with inotify: hand its `fd()`
to `cx.watch` and read `changes()` in `ready`. A file's own changes show up
as its name in its folder, so watch the folder to see an editor save by
rename.


### Recent files

`cx.recent(path)` puts a file the app opened or saved at the top of the
recent list every app shares (`docs/apps.md`, Opening files), unless the
user turned that off. `cx.recent_files(n)` reads it back, newest first,
only files still there. `Driver::recent()` reads it in a test.
## The device

`gh0st_app::system` reads the hardware from sysfs and procfs. None of it needs
root:

| Call | Returns |
|---|---|
| `brightness()`, `set_brightness(percent)` | The screen, 0 to 100 |
| `battery()` | Charge, charging, mAh, and `health()` against the design charge |
| `memory()`, `storage(path)` | Used and total, in MB; `storage` for the filesystem holding `path` |
| `kernel()`, `version()`, `build()` | The kernel release, the gh0st version, and the image build's time and commit |

Wi-Fi, Bluetooth, time and the other root jobs go through the root helper,
`gh0st-helper`. Its sensitive verbs ask for the user's password on stdin, so an
app can't flip them unseen. `helper::Helper` runs a verb that ends;
`helper::Held` runs one that stays up, Files' root worker: it starts pkexec
with one end of a socket as stdin, sends the password line, and hands the
page the other end. The helper's exit before the program greets the page
asks for the password, as for `Helper`. Both ask with
`helper::password_dialog(wrong)`: "Password required", with "Wrong
password" under the field after a refused one. A page that asks the helper
itself uses it too, so the card is the same in every app.

## Steps

A run of pages the user walks in order, as first-boot setup is, goes in
`Steps`. It is a page that opens one step at a time above itself, so each step
is an ordinary page and its timers, jobs and dialogs end when it closes. A
step calls `cx.done()` to go on; Esc goes to the step before. The first step's
bar shows no back arrow, since Esc makes it again (`Page::back_over`, which
a page that stands unseen under others answers the same way).

Each step is made as it opens, from a maker that gets its label for the top
bar. A maker that returns `None` is skipped, in whichever direction the user
is going:

```rust
use gh0st_app::prelude::*;

struct Welcome(String);

impl Page for Welcome {
    fn title(&self) -> &str {
        "Welcome"
    }

    // "Setup 1 of 3", after the title.
    fn context(&self) -> Option<&str> {
        Some(&self.0)
    }

    fn draw(&self, ui: &mut Ui) {
        ui.text("Press Enter to start.");
    }

    fn key(&mut self, key: Key, cx: &mut Cx) {
        if key == Key::Enter {
            cx.done();
        }
    }
}

let clock_synced = true;
let setup = Steps::new("Setup")
    .step(|label| Welcome(label.into()))
    .optional(move |label| (!clock_synced).then(|| Welcome(label.into())))
    .step(|label| Welcome(label.into()))
    .on_step(|i| eprintln!("now on step {i}"));
# let _ = setup;
```

`part("Tour")` starts a part numbered on its own: "Tour 2 of 7", then
"Setup 1 of 8" after `part("Setup")`. A part named "" gives empty labels, for
a welcome screen.

Going back makes a step again, so keep what the user chose outside the
steps, in state they share. `Steps::from(i)` opens at step `i`, to resume
after a power cut; `on_step` hears each step as it opens, to save where the
user is. A step that runs a job calls `done` only after the job's `Done`:
closing the step stops its jobs.

### An app that can't close

First-boot setup must be finished. `run_with` takes `Options`:

```rust,no_run
use gh0st_app::{Options, Steps, run_with};

run_with(
    Steps::new("Setup"),
    Options {
        closable: false,
        ..Options::default()
    },
);
```

The shell is never asked to show its close strip, the menu has no Close
app, and the last page never closes. `cx.quit()` and SIGTERM still end the app, so the
last step quits once its work is done.

## Tests

`gh0st_app::testing::Driver` runs a page without a panel. Feed it keys and
check the frame:

```rust
use gh0st_app::prelude::*;
use gh0st_app::testing::Driver;

struct Count(u32);

impl Page for Count {
    fn title(&self) -> &str {
        "Count"
    }

    fn key(&mut self, key: Key, _: &mut Cx) {
        if key == Key::Enter {
            self.0 += 1;
        }
    }

    fn draw(&self, ui: &mut Ui) {
        ui.big(&self.0.to_string());
    }
}

let mut d = Driver::new(Count(0));
d.keys("enter\nenter");
assert_eq!(d.depth(), 1);
// Esc never closes the first page: held 3 s, the shell sends SIGTERM.
d.keys("down esc").wait(4000);
assert!(!d.quit());
d.terminate();
assert!(d.quit());
```

`d.keys(script)` takes the same script `--sim` reads on stdin, one step
a line:

```text
s                 tap a key: a letter, digit or a name (enter, esc, tab...)
fn+z              tap with a modifier held (fn, shift, ctrl, alt)
type notes        tap each character
down esc          press and hold
up esc            release
wait 3500         let time pass, in milliseconds
move 40 60        the pointer to x 40, y 60, in screen pixels
click 40 60       move there, press the button and let it go
press 40 60       move there and press; `release X Y` lets go there
wheel 40 60 2     turn the wheel over it: 2 notches down, -2 up
rclick 40 60      the right button there: the menu
rdown 40 60       the right button down there; `rup X Y` lets it go
mclick 40 60      the middle button there: back
back 40 60        a side button for back there
mdown 40 60       the middle button down there; `mup X Y` lets it go
touch press 40 60 a finger: `touch` before move, click, press, release
cancel            the mouse is pulled out with its button down
# comment
```

Alone on a line, `down` and `up` are the arrows, as `fn+x` and `fn+f`
are. The named keys are `enter`, `esc`, `tab`, `backspace`, `delete`,
`space`, `up`, `down`, `left`, `right`, `pageup`, `pagedown`, `home`,
`end`, `insert`, `fn`, `shift`, `ctrl`, `alt`, `volup`, `voldown`, `mute`, `brightup`,
`brightdown`, `print`, `help`, `minus` and `equal`; any other letter,
digit or symbol is itself.

What a test reads and does with the `Driver`:

| Call | Does |
|---|---|
| `Driver::new(page)`, `sized(page, w, h)`, `with(page, opts)` | A driver on the panel's size, another size, or `run_with`'s options |
| `keys(script)`, `wait(ms)` | Keys and time, as above |
| `click(x, y)`, `press`, `release`, `wheel`, `move_to`, `hits()` | The pointer, and the spots the last frame marked |
| `frame()`, `save(path)`, `frames()` | The last frame as a `Canvas`, saved as a PNG at 2x, and how many were drawn |
| `lint()` | The frame under the design lint: text that doesn't fit its box or the screen, faces under 15 px, chips off their keys. Empty when it keeps the rules |
| `title()`, `status()`, `toast()`, `dialog()`, `busy()`, `menu_open()`, `depth()` | What the screen shows now |
| `jobs(ms)`, `pump(ms)` | Runs the real loop until the page's jobs end, or its watched fds and children are done |
| `notices()`, `notice_action(tag, id)` | The notices posted, and a chip picked on one |
| `picks()`, `answer_pick(paths)`, `opened_requests()`, `opened_uris()`, `open(files)` | The file chooser, opening files, and web addresses and Wi-Fi codes |
| `clipboard()`, `set_clipboard(b)`, `clear_clipboard()`, `recent()` | The clipboard and the recent files |
| `pause()`, `resume()`, `locked(on)`, `network_changed()`, `low_memory(level)`, `terminate()` | What the shell and the system send |
| `palette(name)`, `awake()`, `idle_wakes(ms)` | Another palette, whether the app keeps the screen on, and how often an idle page wakes in `ms` |
| `quit()`, `left()` | Whether the app ended, and whether a page stepped back to the app that opened it |
| `home()` | The scratch home the driver gives the app |

`d.jobs(ms)` runs the real loop until every job the page spawned has ended,
the rest wait on a dialog, or `ms` of wall time has passed: lines and exit
codes arrive as on the device. `d.pump(ms)` does the same for watched fds
and adopted children. `d.net_tools(&fake)` sends the page's Network tools
to a `testing::FakeNetTools`.
`Driver::with(page, opts)` runs a page as `run_with` would, and
`d.palette("Nord")` shows it in another palette. `d.lint()` after each
step catches text that a longer word or another size pushes out:

```rust
use gh0st_app::prelude::*;
use gh0st_app::testing::Driver;

struct Hi;

impl Page for Hi {
    fn title(&self) -> &str {
        "Hi"
    }

    fn draw(&self, ui: &mut Ui) {
        ui.text("Short and clean.");
    }
}

for (w, h) in [(320, 170), (320, 240), (640, 360)] {
    let mut d = Driver::sized(Hi, w, h);
    d.keys("wait 100");
    assert!(d.lint().is_empty(), "{w}x{h}: {:?}", d.lint());
}
```

A mockup that draws its own bars hands a page's body a `Ui` with
`testing::draw(&mut canvas, &theme, area, |ui| ..)`.

## Licences

The SDK is MIT, as the rest of Gh0st's Rust code (`LICENSE`). An app on it
may have any licence, closed source included. What it must do is ship the
notices of what the SDK builds into it:

- The SDK's own code, MIT.
- Inter, JetBrains Mono and Terminus, the faces every page draws with,
  under the SIL Open Font License 1.1.
- The Lucide icons (ISC, with Feather's icons under MIT), and the Gh0st
  mark, Tabler's "components" icon (MIT).
- The Symbols Nerd Font subset that text cells draw (`gfx::cells`): MIT,
  with its icon sets under their own licences, CC BY 4.0 and Apache-2.0
  among them.
- Rust's standard library and the crates the SDK links in: MIT, and
  Apache-2.0 for `ab_glyph`, `ab_glyph_rasterizer` and
  `owned_ttf_parser`.

`crates/gh0st-app/NOTICES.txt` has all of them in full. Ship it whole with
every app, whichever parts it uses: in a `.deb`, as
`/usr/share/doc/<package>/gh0st-app-NOTICES.txt`. Every starter's
`build-deb.sh` installs it, and the kit for C, C++ and Python carries it
as `NOTICES.txt` (`sdk-c.md`, The kit).

The file also names musl, the C library of a static
`aarch64-unknown-linux-musl` build. It covers the SDK only: the app's own
dependencies need notices of their own.

## Versions

The SDK has its own version, apart from Gh0st OS's. This is SDK v1, and
`gh0st_app::SDK` is 1. Versions are majors only. An app depends on the
`sdk-v1` branch, and additions land there: `cargo update` picks them up.
There are no point releases. `crates/gh0st-app/CHANGELOG.md` lists each
addition under `## SDK v1`, by date. Work that breaks an app goes to a
later branch, `sdk-v2`.

Nothing that lands on `sdk-v1` breaks an app built on v1: it only adds.
The promise covers every public item: the crate root, `prelude`, every
module, and in `gfx`, `rt` and `dbus` each item they name (`gfx` is
not all of `gh0st-ui`, the crate underneath). It covers what a page
sees too: the bars, chips, dialogs, lists and key meanings `design.md`
sets. `tests/surface.rs` names each item of `gfx`, `rt` and `dbus`, and
the foreign types the SDK's signatures hand back, so taking one away
breaks the build.

To add without breaking:

- Read-only structs a page only receives (`Theme`, `Palette`, `Metrics`,
  `Fonts`, `CellGrid`, `rt::Local`, `testing::Notice`) may gain fields.
  Read them; never build or match them whole.
- Build `Post` and `Options` with `..Default::default()`: they may gain
  fields too.
- A new `Page` method always has a default.
- Enums that may grow are `#[non_exhaustive]`, so a `match` on one needs
  a `_` arm: `Key`, `Action`, `Edit`, `Answer`, `Step`, `JobEvent`,
  `Size`, `Target`, `PointerKind`, `PickMode`, `helper::Outcome`,
  `helper::HeldEvent`, `secret::Lookup`, `Sound`, and in `gfx` `Tone`,
  `Look`, `Visual`, `IconSize` and `Syntax`, and in `dbus` `Error` and
  `Addr`. `Pointer` and `Handler`,
  which a page only receives, may gain fields.
- A few stay closed, because what they name is fixed: `Nav`, the four
  arrows; `KeyState`, the kernel's press, repeat and release; and in
  `dbus` `Kind`, `Ty` and `Value`, which the D-Bus spec sets.
- Structs an app builds stay open, fields and all: `AppItem`, `Image`,
  `canvas::Backdrop`, `RawKey` (a test builds one) and `KeyHint`.

Some items are public and outside the promise, hidden from these docs.
`Settings::config` hands our own apps the OS's config reader; read your
keys with `get_str`, `get_int` and `get_bool`. `embed` is what the C
library (`sdk-c.md`) needs, built from the same commit. The Desktop's
calls to the shell (`Cx::in_use`, `takes_mouse`, `lock_device`,
`unlock_device`, `Page::unlock_refused` and the `Driver` calls that
test them) and the Browser's `Page::cursor` are Gh0st's own: the shell
honours them only for its own apps. Any of these may change at any time.

A deprecated item stays until SDK v2. `Page::resume`, now `uncovered`,
is one.

Found a bug in the SDK? Open an issue with the SDK bug form on GitHub
(`.github/ISSUE_TEMPLATE/sdk-bug.yml`): it asks for the language, the
`sdk-v1` commit or the kit, and the smallest page that shows it, and
labels the issue `sdk`.

SDK v1 speaks shell link 5 (`apps.md`, Shell link) and names its major in
its `hello`, as `sdk=1`. A newer shell keeps speaking to it as SDK v1
expects: one table in the OS maps each major to the link it gets. Say it
in the `.desktop` file too, `X-Gh0st-SDK=1`: the shell then knows before
the app starts, and a Gh0st OS that knows the key but not the major
says it needs a newer one instead of opening the app. A Gh0st OS from
before the key ignores it. On stock firmware, with no shell, the SDK draws
its own bars.

## Rules

- Draw only in your area. The OS owns the bar rows.
- Start no threads and keep no idle timers. The SDK's loop sleeps until a key,
  a job or a timer.
- Open no network connection at start. Wait until the user asks for something
  that needs one.
- Never grab the keyboard (`EVIOCGRAB`). Under the shell the app reads no
  keyboard at all: the shell types into it over the link, and no other
  program reads those keys (`docs/apps.md`, Keys). The shell reads them
  too, for Esc, the global keys and the screen timeout.
- Exit quickly on SIGTERM. `stop` runs first.
