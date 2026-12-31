# SDK v1 in C and C++

`libgh0st_app` is the Rust SDK (`sdk.md`) behind a C ABI. A C or C++ app
gets the same pages, OS bars, chips, menu, Help, lists, dialogs and look
as a Rust one, on Gh0st OS and on stock firmware. `gh0st_app.h` is the C
header. `gh0st_app.hpp` sits on it: C++17, header only.

`sdk.md` is the guide to what each part does. This page says how C and
C++ reach it. `lifecycle.md` has the order the hooks come in, and
`design.md` the look. The crate is `crates/gh0st-app-c`.

## The kit

Apps build against the SDK kit, `gh0st-app-sdk-1-arm64.tar.gz`:

```text
include/gh0st_app.h, gh0st_app.hpp
lib/libgh0st_app.a                 link this: the app carries the SDK
lib/libgh0st_app.so.1              the same, shared, for Python
lib/pkgconfig/gh0st_app.pc         the static link line
python/gh0st_app/                  the Python package (sdk-python.md)
examples/                          the hellos in C, C++ and Python
NOTICES.txt                        the licences an app must ship
```

The library is built for arm64 glibc, Debian trixie, as the device
runs. Three ways to get it:

- CI keeps it as the artifact `gh0st-app-sdk-1-arm64`, for pushes to
  `main`, `sdk-v1` and `sdk`, and for pull requests.
- `os/build.sh sdk` builds it in the image container, against trixie
  itself, into `os/out/sdk`.
- `crates/gh0st-app-c/kit.sh OUT` builds it on any arm64 Linux.

`kit.sh` packs a kit for the machine you develop on too, for runs under
`--sim`: `KIT_TARGET=aarch64-apple-darwin KIT_NAME=mac` on a Mac, or
`KIT_TARGET=x86_64-unknown-linux-gnu KIT_NAME=x86_64` on a PC.

There is no package of the SDK on the image. Stock firmware has no apt
source of ours, so an app that needed one would not install there. A C
or C++ app links the static library, which adds a megabyte or two, and
a Python app ships the `.so` beside its code.

## Hello

The Rust Hello in `sdk.md`, in C:

```c
#include "gh0st_app.h"

static void title(void *user, gh0st_text *out) {
    (void)user;
    gh0st_text_set(out, GH0ST_LIT("Hello"));
}

static void draw(void *user, gh0st_ui *ui) {
    (void)user;
    gh0st_ui_heading(ui, GH0ST_LIT("Hello, CardputerZero"));
    gh0st_ui_text(ui, GH0ST_LIT("This page has the OS bars. Hold Esc to leave."));
}

static const gh0st_page_vtable hello = {
    .size = sizeof(gh0st_page_vtable),
    .title = title,
    .draw = draw,
};

int main(int argc, char **argv) {
    return gh0st_run_args(&hello, NULL, argc, argv);
}
```

And in C++:

```cpp
#include "gh0st_app.hpp"

struct Hello : gh0st::Page {
    std::string_view title() const override { return "Hello"; }

    void draw(gh0st::Ui &ui) const override {
        ui.heading("Hello, CardputerZero");
        ui.text("This page has the OS bars. Hold Esc to leave.");
    }
};

int main(int argc, char **argv) {
    return gh0st::run(std::make_unique<Hello>(), argc, argv);
}
```

Run it on a PC with the kit for that PC. Keys come from stdin, one per
line, in the format of `gh0st_core::script`, and each new frame lands in
`frames` as a PNG:

```sh
export PKG_CONFIG_PATH=$KIT/lib/pkgconfig
c++ -std=c++17 hello.cpp $(pkg-config --cflags --libs gh0st_app) -o hello
printf 'down esc\nwait 800\nup esc\n' | ./hello --sim frames
```

## Build for the device

The device is arm64 with glibc. Build there, or on any arm64 Linux, with
the arm64 kit. On a Mac with Docker, a trixie container does it:

```sh
docker run --rm --platform linux/arm64 -v "$PWD:/app" -w /app debian:trixie \
    sh -c 'apt-get update -qq && apt-get install -y -qq g++ make pkg-config &&
           make GH0ST_SDK=/app/gh0st-app-sdk-1-arm64'
```

From an x86 PC, cross with Debian's or Ubuntu's `g++-aarch64-linux-gnu`:
`make CXX=aarch64-linux-gnu-g++ GH0ST_SDK=...`. A glibc older than
trixie's 2.41 is fine: a binary built against it runs on a newer one.

`pkg-config --libs gh0st_app` gives the static library and the system
libraries it needs, as rustc listed them when the kit was built. To link
the shared library instead, pass `-L$KIT/lib -lgh0st_app` and ship
`libgh0st_app.so.1` with the app.

## The boundary

- **Strings** are UTF-8, a pointer and a length (`gh0st_str`), never NUL
  terminated. `GH0ST_LIT("x")` makes one from a literal. The library
  copies what it keeps, so a string need only live through the call.
  Bytes that aren't UTF-8 draw as U+FFFD; paths stay bytes.
- **Strings handed out** (an answer, a job's line, a setting, a field's
  text) stay valid until the hook returns, or the next call on the same
  handle that hands one out. A field's text lives until the field
  changes. Copy to keep.
- **Handles given to a hook** (`gh0st_ui`, `gh0st_cx`, `gh0st_bars`,
  `gh0st_commands`, `gh0st_text`) are valid only during that hook.
- **Hooks that return text** fill an out string with `gh0st_text_set`.
- **Ownership.** `user` is the page's own pointer. From `gh0st_run` or
  `gh0st_cx_push` on, the library owns it and calls `destroy` once when
  the page is gone. `gh0st_list_new` and its kind are the app's to free.
- **NULL hooks** do what the Rust SDK's defaults do.
- **Growth.** Structs the app fills start with `size`: set it to
  `sizeof`. A later SDK v1 appends fields and hooks; the library reads
  only what `size` covers, so an app built against an older header
  works on a newer library. Enums are `uint32_t`; ignore values this
  header doesn't name.
- **Checks.** Every call checks its pointers and lengths and does
  nothing with a NULL. A pointer freed twice, or a length past its
  buffer, is the app's bug. No panic or exception crosses the boundary:
  a bug inside the library aborts the process.
- **One app per process**, on the thread that called `gh0st_run`.
  `gh0st_run` returns once every page has stopped. `gh0st_quit()` ends
  the app from any hook, even `draw`, as SIGTERM would.

C++ wraps all of this. `gh0st::Page` owns its state; `gh0st::List`,
`Grid`, `Field` and `Scroll` free themselves. Text goes in as
`std::string_view`. An exception that leaves a hook ends the app, and
`gh0st::run` throws it again once every page has stopped.

## A page

A C page is a `gh0st_page_vtable` and its `user` pointer. A C++ page
derives from `gh0st::Page`. The hooks are `Page`'s (`sdk.md`, Pages):

| C hook | C++ | Called when |
|---|---|---|
| `title`, `draw` | `title()`, `draw(Ui&)` | Before each frame |
| `icon`, `context`, `about`, `status` | the same | Before each frame, for the top bar and Help |
| `bars`, `commands`, `typing` | the same | Before each frame and each key |
| `start`, `stop` | `start(Cx&)`, `stop(Cx&)` | The page opens; it closes or the app quits |
| `covered`, `uncovered` | the same | Help, the menu or a dialog comes over it; the page above it closed |
| `front` | `front(bool, Cx&)` | The app comes to the front, or goes behind |
| `key`, `back` | the same | A key; Esc or 4 (return false to stay) |
| `command` | `command(id, Step, Cx&)` | A command ran |
| `answer` | `answer(id, Answer, Cx&)` | A dialog closed |
| `timer`, `job`, `ready` | the same | A timer fired; a job printed a line or ended; a watched fd is readable |
| `opened`, `network_changed`, `low_memory`, `locked`, `pointer` | the same | As in `sdk.md` |

`draw` and the other hooks run for every frame change no state. In C++
they are `const`.

## Bars and commands

```c
static void bars(void *user, gh0st_bars *b) {
    gh0st_bars_chip(b, 5, GH0ST_LIT("minus"), GH0ST_LIT("Less"), 0);
    gh0st_bars_chip(b, 6, GH0ST_LIT("rotate-cw"), GH0ST_LIT("Reset"), GH0ST_CHIP_DANGER);
}

static void commands(void *user, gh0st_commands *c) {
    struct reader *r = user;
    gh0st_commands_group(c, GH0ST_LIT("View"));
    gh0st_commands_toggle(c, NIGHT, GH0ST_LIT("Night"), r->night);
    gh0st_commands_keys(c, GH0ST_LIT("b"));
    gh0st_commands_action(c, FIND, GH0ST_LIT("Find"));
    gh0st_commands_keys(c, GH0ST_LIT("n"));
    gh0st_commands_chip(c, 7, GH0ST_LIT("search"), GH0ST_LIT("Find"));
}
```

A chip's key comes to `key` as `GH0ST_KEY_SOFT` with the number in
`code`, unless `gh0st_bars_chip_runs` gives it a command. Each command
add starts a new one, and the calls after it shape it, as the builder
calls do in Rust. In C++ they chain:

```cpp
void commands(gh0st::Commands &c) const override {
    c.group("View");
    c.toggle(NIGHT, "Night", night).keys("b");
    c.action(FIND, "Find").keys("n").chip(7, "search", "Find");
}
```

Key specs, groups, modes, hints and chip words are kept once each for the
life of the process. Draw them from a fixed set, not from text that
changes. `gh0st_commands_keys` returns false for a word that names no key.

## Lists

The page keeps a `gh0st_list` for the selection and builds rows in
`draw`:

```c
static void key(void *user, gh0st_cx *cx, const gh0st_key *k) {
    struct prefs *p = user;
    gh0st_action a;
    if (!gh0st_list_key(p->list, k, &a)) return;
    if (a.index == 0) p->sounds = !p->sounds;
    if (a.index == 1 && a.kind == GH0ST_ACTION_OPEN) gh0st_cx_toast(cx, GH0ST_LIT("Version 1.0"));
}

static void draw(void *user, gh0st_ui *ui) {
    struct prefs *p = user;
    gh0st_row rows[2] = {
        {.size = sizeof(gh0st_row), .kind = GH0ST_ROW_TOGGLE, .label = GH0ST_LIT("Key sounds"),
         .icon = GH0ST_LIT("volume-2"), .flags = p->sounds ? GH0ST_ROW_ON : 0},
        {.size = sizeof(gh0st_row), .kind = GH0ST_ROW_LINK, .label = GH0ST_LIT("About"),
         .icon = GH0ST_LIT("info")},
    };
    gh0st_ui_list(ui, p->list, rows, 2);
}
```

In C++ the rows are built as in Rust, and `List` frees itself:

```cpp
void key(const gh0st::Key &k, gh0st::Cx &cx) override {
    auto a = list.key(k);
    if (a && a->index == 0) sounds = !sounds;
    if (a && a->index == 1 && a->kind == gh0st::Action::Open) cx.toast("Version 1.0");
}

void draw(gh0st::Ui &ui) const override {
    ui.list(list, {gh0st::Row::toggle("Key sounds", sounds).icon("volume-2"),
                   gh0st::Row::link("About").icon("info")});
}
```

A row points at its strings until `ui.list` returns. `gh0st_ui_apps` and
`gh0st_ui_tiles` draw `gh0st_item`s as home's list and grid do.
`gh0st_scroll` and `gh0st_ui_scroll_text` scroll a long text.

## Text fields and dialogs

A page with a `gh0st_field` returns true from `typing` while it has
focus, passes it keys with `gh0st_field_key`, and draws it with
`gh0st_ui_field`. `GH0ST_EDIT_SUBMIT` is Enter. `GH0ST_EDIT_OTHER` is a
key that moved the caret and left the text as it was: Left, Right, Home,
End, or Delete at the end. Stop there, or a list under a search moves too.

A dialog is a card over the page. Fill a `gh0st_dialog` and ask:

```c
gh0st_dialog d = {.size = sizeof d, .kind = GH0ST_DIALOG_TEXT,
                  .title = GH0ST_LIT("Rename"), .placeholder = GH0ST_LIT("name"),
                  .yes = GH0ST_LIT("rename")};
gh0st_cx_ask(cx, RENAME, &d);
```

The answer comes to `answer` with that id: `GH0ST_ANSWER_YES` and the
text, or `GH0ST_ANSWER_NO`. C++ takes a lambda instead:

```cpp
cx.ask(gh0st::Dialog::text("Rename", "name").yes("rename"),
       [this](gh0st::Cx &, const gh0st::Answer &a) {
           if (a.yes()) name = std::string(a.text);
       });
```

## Jobs and timers

`gh0st_cx_spawn` runs a program, no shell, in the app's own loop. Its
lines and its end come to `job`. `gh0st_cx_after` and `gh0st_cx_every`
start timers that come to `timer`. Closing a page ends its timers and
sends SIGTERM to its jobs. In C++ each takes a lambda:

```cpp
void start(gh0st::Cx &cx) override {
    cx.spawn({"uname", "-r"}, [this](gh0st::Cx &, const gh0st::JobEvent &e) {
        if (e.kind == gh0st::JobEvent::Line) kernel = std::string(e.line);
    });
    cx.after(cx.to_next_minute(), [this](gh0st::Cx &) { tick(); });
}
```

The library reaps every child. Start programs with `spawn`, never
`fork` and `waitpid`. Start no threads: the loop sleeps until a key, a
job, a timer or a watched fd (`gh0st_cx_watch`).

### Network tools

An app with `X-Gh0st-Permissions=nettools`, once the user grants it,
runs Kali's network tools as jobs with the two network caps
(`sdk.md`, Network tools). `gh0st_cx_net_tool(cx, argv, argc)` runs one;
`gh0st_cx_net_tool_on(cx, iface, monitor, argv, argc)` readies a Wi-Fi
interface first. The library asks for the password. A refusal is a
line, then exit 210 to 215. `gh0st_cx_net_tool_folder` is where the tool
writes. In C++:

```cpp
cx.net_tool({"nmap", "-sn", "192.168.1.0/24"}, [this](gh0st::Cx &, const gh0st::JobEvent &e) {
    if (e.kind == gh0st::JobEvent::Line) last = std::string(e.line);
});
```

## Drawing your own

`gh0st_ui_area` is the page's rect, `gh0st_ui_take` the next rows of the
flow. Take colours by role (`gh0st_ui_color`, `GH0ST_COLOR_ACCENT`) and
faces from the theme (`GH0ST_FACE_BODY`), never by hand, so the app
follows the palette. `gh0st_ui_fill`, `gh0st_ui_round_rect`,
`gh0st_ui_draw_text` and `gh0st_ui_blit565` draw; `gh0st_ui_hit` marks a
spot a pointer press comes to `pointer` from.

## Packaging

`skills/gh0st-app/starter/cpp` is a starter: the app, a `Makefile` over
the kit's pkg-config file, and `build-deb.sh`. The `.deb` holds the
binary, the `.desktop` file and a PNG icon:

```ini
[Desktop Entry]
Type=Application
Name=Hello Zero
Exec=/usr/share/APPLaunch/bin/hello-zero
Icon=share/images/hello-zero.png
X-Gh0st-SDK=1
X-Gh0st-Screen=any
X-Gh0st-Permissions=
```

`X-Gh0st-Screen=any` and `X-Gh0st-Permissions` are as in `sdk.md`,
Install it. `X-Gh0st-SDK=1` says the app is built on SDK v1 (`sdk.md`, Versions).
Stock firmware hides an entry without `Icon`. The control file says
`Architecture: arm64` and `Depends: libc6, libgcc-s1, libstdc++6`.

The library carries the SDK's fonts, icons and code, so the `.deb` ships
their licences: the kit's `NOTICES.txt`, as
`/usr/share/doc/<package>/gh0st-app-NOTICES.txt`. The starter's
`build-deb.sh` installs it. Any licence suits the app itself, closed
source included (`sdk.md`, Licences).

## What the C ABI covers

The calls a typical app uses: pages and their hooks, the bars and chips,
commands, the text calls of `Ui`, lists, apps and tiles of `gh0st_item`,
text fields, long text, key hints, notices, progress, colours, faces,
fills, text and pixels of the page's own, dialogs, toasts, notices,
busy, jobs, timers, watched fds, settings, `data_dir`, the clipboard,
sounds, opening apps and files, and the pointer.

Not yet: forms, search, steps, sliders, headers, columns and regions,
raw keys, a choice's full list (Enter on a choice still steps it), the
portal's file chooser, opening web addresses and Wi-Fi codes, notices with
chips, pictures and the media views, helpers and sidecars, D-Bus, the keyring (use
libsecret), and the test driver. They come on the `sdk-v1` branch, as
additions: new calls, new hooks at the end of `gh0st_page_vtable`, new
fields at the end of the structs.

## Versions

`GH0ST_SDK_MAJOR` in the header is 1, and so is `gh0st_sdk_major()` in
the library. `gh0st_run` is a macro that passes the header's major;
`gh0st_run_v` refuses another with `GH0ST_ERR_MAJOR`. The shared
library's soname is `libgh0st_app.so.1`. A later major gets a new
header, a new soname and its own branch, `sdk-v2`.
