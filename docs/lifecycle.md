# The life of a page and an app

What the SDK calls on a page, and when, from the app's start to its end.
`sdk.md` says what each call is for; this page says the order. The SDK
reads the shell's messages (`apps.md`, Shell link) and turns them into
these calls.

## A page

```text
            cx.push(page), or run(page) for the first
                          |
                          v
                       start ----> opened(files)   first page, files to open
                          |
                          v
   +---------------->  on top  <-------------------------+
   |                   |  |  |                           |
   |  Help, the menu,  |  |  | cx.push(other)            |
   |  a dialog or the  |  |  v                           |
   |  busy card        |  |  under another page          |
   |  comes over it    |  |  (no call; other gets start) |
   |                   |  |  |                           |
   |                   v  |  | the page above closes:    |
   |             covered  |  | its stop, then this one's |
   |                   |  |  +---> uncovered ------------+
   | it closes         |  |
   | (no call)         |  |
   +-------------------+  |
                          | Esc (back returns true), cx.back(),
                          | cx.done(), cx.quit(), SIGTERM
                          v
                        stop ----> its timers, jobs, watches and
                                   picks end; jobs get SIGTERM
```

- **`start`**: the page has opened. A page pushed from another starts
  once the call that pushed it returns. The first page starts when the
  loop does, and hears `opened` right after if the app was started with
  files.
- **`covered`**: Help, the menu, a dialog or the busy card has come over
  the top page: right after the call that asked for a dialog returns,
  and when the busy card shows, 0.3 s after `cx.busy`. Keys, releases
  too, go there until it closes. It comes once per cover. When the cover closes there is no call: the page is
  drawn again, and a dialog's answer comes to `answer`.
- **`uncovered`**: the page above this one closed and this one is on
  top again. The page above heard `stop` first. A push makes no call on
  the page it covers: the pushed page hears `start`. `uncovered` was
  called `resume` before SDK v1. Its default calls `resume`, so a page
  that overrides only `resume` still hears it, and a page that
  overrides `uncovered` never hears `resume`.
- **`stop`**: the page is closing, or the app is quitting. Save state
  here. When it returns, the SDK cancels its timers, sends SIGTERM to its
  jobs, drops its watched fds and adopted children, and forgets its
  picks, so no answer reaches a page pushed in its place.

Esc goes to `back`; true closes the page, but the first page never closes
on Esc. `cx.done()` closes the page as Esc would, for a step. When the
last page closes the app exits, unless it runs with `closable: false`.

## An app

```text
  launch: the shell says hello, the app says hello
     |
     v
  first page: start                  SIGTERM (Esc held 3 s, a closing
     |                               shell), Close app, cx.quit()
     v                                           |
   front  ---- pause ---->  behind               v
     ^         (front(false)              stop on every page,
     |          on every page,            top first; the app exits.
     |          then paused)              The shell's SIGKILL comes
     |                         |          3 s after its SIGTERM.
     +------- resume ----------+
              (front(true) on every page,
               the whole screen drawn)
```

- **Launch.** The shell starts the app with its end of the link and says
  `hello` first. The SDK answers with its own (`hello 5 keys sdk=1`),
  then calls `start` on the first page.
- **`pause`.** The app leaves the front: Fn+Tab, the screen going dark, a
  lock, or another app opened over it. The SDK closes the menu and Help
  (a dialog stays for its answer), ends a press as a pointer `Cancel`,
  forgets held keys, and calls `front(false)` on every page, the first
  page first. Then it answers `paused`, and stops drawing and reading
  keys. An app not allowed to run behind is stopped (SIGSTOP) right
  after, so `front(false)` is where a page lets go of a device and
  finishes a file. One that may run behind goes on: timers, jobs and
  watched fds still fire.
- **`resume`.** The app is in front again. The SDK reads the settings
  again (the palette may have changed), calls `front(true)` on every
  page, the first page first, and draws the whole screen. If the network
  changed while it was behind, every page hears `network_changed` once.
- **Quit.** Esc held 3 s makes the shell send SIGTERM. Close app, the
  menu's last row, asks and then ends the app the same way, as do
  `cx.quit()` and SIGINT. The SDK calls `stop` on every page, top first,
  and exits. The shell sends SIGKILL to the group 3 s after SIGTERM.

Some calls reach every page whatever is on top, top first: `locked` when
the device locks or unlocks, `low_memory`, and `network_changed`.
`notice_action` goes to the first page, in front or behind. A file the
shell hands over while the app runs goes to `opened` on the top page.

Without the shell (stock firmware, or no link) there is no `pause`,
`resume` or `front`: the app is always in front, and stock's launcher
sends SIGTERM on Esc held 3 s as the shell does.
