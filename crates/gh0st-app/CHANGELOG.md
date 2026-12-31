# gh0st-app changelog

The SDK's own versions, apart from Gh0st OS's (`docs/sdk.md`, Versions).
Versions are majors only, each a branch: apps depend on `sdk-v1`. There
are no point releases. Additions land on the branch and are listed under
their major, by date.

## SDK v1

The first versioned SDK. What lands on `sdk-v1` only adds to it.

- Pages in a stack, each with its title, bars and chips, drawn in
  immediate mode. Layout by columns and regions; one text wrap.
- Lists, grids, tiles, forms, text fields, search, steps, sliders, dialogs
  and menus, all from the design system.
- Any screen: the theme's metrics follow the display, the 320x170 panel,
  a 320x240 one, and a TV through the Desktop. A detail panel where there
  is room.
- Keys from the shell over link 5, or the device's keyboard on stock.
  The shell's pointer: clicks, drags, the wheel and the right button,
  each mapped to the key its target stands for.
- Work in the background: jobs, helpers in child processes and fds of
  your own, all in the one poll loop, file watches, timers. No threads.
- The system: notices, the clipboard, the portal's file chooser, the
  keyring, settings, sounds, the lock, and the permissions an app
  declares (`X-Gh0st-Permissions`).
- A test driver and a sim backend, for apps tested on any host.
- 2026-12-02: `Cx::watch_priority`, a watch that wakes on POLLPRI only,
  for mountinfo.
- 2026-12-02: Alt shows and hides a password, in a dialog and in a form,
  where Tab did. Tab is the shell's lock key held, and in a form it only
  moves. Alt on its own reaches a typing page as `Key::Other`.
- 2026-12-03: fields have a caret: a `TextField`, a search, a form and a
  dialog's field. Left and Right move it, End takes it to the end, and
  typing goes in at it. Backspace and Delete delete before it. `TextField::caret` says
  where it is. A change in behaviour: these keys returned `None` and now
  return `Edit::Moved`, new, so a page that passed `None` on to a list
  must stop at `Moved` (the Search example in `docs/sdk.md`). In C, C++
  and Python they returned `GH0ST_EDIT_NONE` and now return
  `GH0ST_EDIT_OTHER` (3).
- 2026-12-03: a name too long for the selected row of a list, an app list
  or a menu slides once to show its end, then rests on its ellipsis. Off
  with animations. For drawing of your own: `BakedFont::draw_slid` and
  `Metrics::marquee_px_s`.
- 2026-12-05: Network tools (`docs/kali.md`). `Cx::net_tool` and
  `Cx::net_tool_on` run a listed Kali tool as a job, with `CAP_NET_RAW`
  and `CAP_NET_ADMIN` only. The SDK asks for the password.
  `Cx::net_tool_folder` is where the tool writes. An app asks with
  `X-Gh0st-Permissions=nettools`. `testing::FakeNetTools` stands in for
  the helper in tests.
- 2026-12-08: Fn+Tab switches apps under the shell, so it is no longer
  free for an app's own commands. Fn+K is Home, and reaches pages as
  `Key::Other(codes::HOME)`. On Home a field moves its caret to the start
  and a list goes to its first row.
- 2026-12-11: a choice's full list. `Command::options` gives a choice
  every value; Enter on its menu row then lists them, the one set checked,
  where Enter stepped forward. `Cx::choose` opens the same list from a
  page, for Enter on a `Row::choice`. A pick reaches `command` as
  `Step::Nth`; Esc changes nothing.
- 2026-12-23: a toast too long for one line wraps, stays longer, and rolls
  past three lines. A notice's body holds 1000 characters, where it held
  120. For drawing of your own: `Metrics::tight_h`.
- 2026-12-27: Help lists the chips a page puts on `Bars::none()`, and 8.
  They aren't drawn, but their keys work.
- 2026-12-30: text draws emoji as colour pictures, on Gh0st OS with its
  `gh0st-emoji` package. A flag, a skin tone or a joined emoji measures as
  one and is never cut in two, and a field's caret and Backspace take it
  as one. For cells of your own: `CellGrid::draw_in`.
- 2026-12-30: icons `mail`, `message-circle`, `paperclip`, `user-plus` and
  `users`.
- 2026-12-30: `Page::key_up`: a key `Page::key` got was let go, for a
  page that tells a tap from a hold.
- 2026-12-30: `Bars::float`: both bars over the page, which keeps the
  whole screen. `Bars::hidden` takes them off the screen while their keys
  still work.
- 2026-12-30: `TextArea`, a text of many lines with a caret, and
  `Ui::text_area` to draw it.
- 2026-12-31: `Cx::open_uri`, a web address or a Wi-Fi code opened through
  the portal, and `Driver::opened_uris` for its tests. `portal::take_uri`
  and `portal::done_uri` are Settings' side of a code.

Other languages, through `libgh0st_app` (`crates/gh0st-app-c`):

- 2026-12-01: a C ABI, `gh0st_app.h`, written by hand: pages as vtables
  of hooks, bars, commands, the text calls of `Ui`, lists, apps, tiles,
  fields, long text, dialogs, jobs, timers, watched fds, settings, the
  clipboard, sounds and drawing of the page's own (`docs/sdk-c.md`).
  Structs carry their size, so the ABI grows by additions.
- 2026-12-01: C++17 over it, header only: `gh0st_app.hpp`.
- 2026-12-01: Python over it: the `gh0st_app` package, pure Python on
  ctypes (`docs/sdk-python.md`).
- 2026-12-01: the SDK kit for arm64 glibc, `os/build.sh sdk`.
- 2026-12-05: Network tools: `gh0st_cx_net_tool`, `gh0st_cx_net_tool_on`
  and `gh0st_cx_net_tool_folder`; `net_tool`, `net_tool_on` and
  `net_tool_folder` in C++; `Cx.net_tool` and `Cx.net_tool_folder` in
  Python.

What changed on the way to v1:

- `gfx` names what a page draws with: the canvas, colours, rects, the
  theme, fonts, text, icons, pictures, cells and a few widgets. It no
  longer re-exports all of `gh0st-ui`.
- `rt` is `now_ms`, `local_at` and `Local`. `dbus` names the connection,
  messages, values and the bus calls an MPRIS player or a portal client
  needs. Neither re-exports a whole crate now.
- `notify` is gone. `Post` gained `count`, `tone` and `open`, so
  `cx.post_with` posts any notice. `testing::Driver::notices` returns
  the SDK's own `testing::Notice`.
- `Page::resume` is `Page::uncovered`. `resume` stays, deprecated, until
  SDK v2: a page that overrides it still hears it.
- `Nav`, what `RawKey::nav` returns, is at the crate root.
- `gh0st_app::SDK` is the major, 1. The SDK names it in its `hello`, and
  an app says it in its `.desktop` file with `X-Gh0st-SDK=1`.
- `system::version` is Gh0st OS's version, as before; the SDK's is `SDK`.
- Enums that may grow are `#[non_exhaustive]`: `Key`, `Action`, `Edit`,
  `Answer`, `Step`, `JobEvent`, `Size`, `Target`, `PointerKind`,
  `PickMode`, `Outcome`, `HeldEvent`, `Lookup`, `Sound`, `Tone`, `Look`,
  `Visual`, `IconSize`, `Syntax`, and `dbus::Error` and `dbus::Addr`.
  Match them with a `_` arm. `Pointer`
  and `Handler` may gain fields.
