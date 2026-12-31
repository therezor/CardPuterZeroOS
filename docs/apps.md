# What the shell gives an app

This page is the contract between the shell and every app, stock or ours.
Everything past the home screen is an app, Settings and the terminal included.
SDK apps get all of it through the SDK: Rust (`sdk.md`), C and C++
(`sdk-c.md`) and Python (`sdk-python.md`). Apps in other languages, and
apps that draw their own, use this page directly. `skills/gh0st-app` is the short guide for app
developers, with a starter app and a skill for AI agents.

The `gh0st` package provides `applaunch`, the stock launcher's package
name, so a Store app that depends on it installs. Nothing of the stock
launcher ships.

## Finding apps

- The shell reads `.desktop` files in `/usr/share/APPLaunch/applications`
  (stock and Store installs) and `/usr/share/gh0st/applications` (ours).
- It reads these keys: `Name`, `Exec`, `Icon`, `Comment`, `TryExec`,
  `Terminal`, `Sysplause`, `Hidden`, `NoDisplay`, `MimeType`, `Type` (which
  must be `Application`), and our own `X-Gh0st-Background` (see Pausing)
  and `X-Gh0st-Sandbox`, which only our own apps
  may use (`isolation.md`, Leaving).
- `X-Gh0st-Permissions` names what the app needs from its sandbox. A
  request only: the shell asks the user about what is off by default
  before the first open (`isolation.md`, What an app asks for).
  `nettools` asks for Network tools: Kali's network tools run with the
  two network caps, once the user grants it in Settings > Apps
  (`kali.md`, Network tools).
- `X-Gh0st-SDK=1` says the app was built on SDK v1, digits only. The
  shell speaks to it as that SDK expects, and an app on a major newer
  than the shell knows doesn't open: the shell says it needs a newer
  Gh0st OS. An SDK app also says it in its `hello` (Shell link), which
  wins; this key lets any app say it, and gets the first `hello` right.
  Without either, the app is on this raw contract.
- `X-Gh0st-Screen=any` says the app lays out on a screen of any size, as SDK
  apps do. On the TV its window gets a screen of its own size at the
  user's scale, and `GH0ST_KEYS=apart` says no keys sit under it. Without
  it an app gets the panel's 320x170, scaled up.
- `Hidden=true` drops the entry. `NoDisplay=true` keeps it off home and
  Settings > Apps, but it may still open files.
- `Exec` follows the stock rule. It contains no `| & ; < > $ \` or backtick,
  and it starts with an absolute path to an executable or with one of
  `bash python3 vim vi nano sh`.
- `Icon` is a PNG path, absolute or relative to `/usr/share/APPLaunch`, or
  `gh0st:<name>` for a symbol built into gh0st. Without an icon the shell
  shows the first letter of the name. Stock drops such an entry.
- A system app is one in `/usr/share/gh0st/applications` with a `gh0st:`
  icon, such as Settings and Terminal. Its symbol draws in the theme's
  accent on the same neutral badge as a PNG icon. Every other symbol or
  letter badge takes a tint picked from the app's file name.
- `TryExec` names a program that must exist. If it doesn't, the shell hides
  the entry.
- An app with `Terminal=true` shows only when a terminal is installed.
- Every app runs in a sandbox and a cgroup of its own, unless the user
  takes it out with their password. Its uid, groups, devices and home
  stay; secrets and other apps don't (`isolation.md`). An app's sudo runs
  as root only after the user's password, never for ours, and never for
  an app the user blocked.

## Opening files

An app that opens files says which types in `MimeType=` and where the files
go in `Exec`, with a field code:

| Code | Gets |
|---|---|
| `%f` | One path |
| `%F` | Every path |
| `%u` | One `file://` URI |
| `%U` | Every URI |

```ini
Exec=/usr/bin/gh0st-text %f
MimeType=text/plain;
```

An entry without a field code opens no files.

- **Types.** gh0st names a file's type as shared-mime-info does: a known file
  name, then the extension, then the first bytes, then UTF-8 text with no
  NUL. Every `text/*` type is a kind of `text/plain`, so an app that opens
  `text/plain` opens code too. `image/*` covers every picture.
- **Which app.** For the file's type, then each type it is a kind of: the
  user's default in `~/.config/mimeapps.list`, then apps added there, then
  apps that declare it, ours before the rest. The first is the default; all
  of them make the Open-with list. Files' Open with, Always writes the
  default for the file's type; Settings > Default apps picks one app for
  a whole kind (text and code, pictures, video, music, folders), or goes
  back to the built-in choice.
- **Desktop ids.** Our entries are also in `/usr/share/applications` as
  `gh0st-<name>.desktop`, the ids `gio` and `xdg-mime` write into
  `mimeapps.list`. Either name picks the same app.
- **Recent files.** Apps add what they open to
  `~/.local/share/recently-used.xbel`, the list GTK apps keep too. The
  newest 100 stay; other apps' entries are kept as written. Settings >
  Privacy turns it off, and its Clear empties it with where Media's clips
  stopped.
- **Our own apps** run with the files in place of the code. A third-party
  `Exec` still runs through `sh -c`, with the code turned into `${1+"$1"}`
  or `"$@"` and the files passed after it as `sh`'s arguments, so no name
  is ever part of the shell line, and no file is no argument.
- **A running app** that speaks link version 2 comes to the front and gets
  `open` with the path. One that doesn't (a stock app) is left as it is, and
  the shell says to close it first: nothing it holds is lost.
- **The way back** is a stack. Files opens Text, Text opens the chooser: each
  close brings back the one before.
- From the terminal, `gh0st open <path>` does the same.

## Running

- The app runs in its own process group, with cwd `/usr/share/APPLaunch`.
  Its stdin is `/dev/null`, and its stdout and stderr go to the journal.
- The shell runs a third-party `Exec` as `/bin/sh -c "<Exec>"`, as stock
  does. It runs ours from their argv, without a shell. Files to open go as
  described in Opening files.
- The app gets this environment:

  | Variable | Value |
  |---|---|
  | `LV_LINUX_FBDEV_DEVICE`, `APPLAUNCH_LINUX_FBDEV_DEVICE` | The panel, usually `/dev/fb_lcd` |
  | `LV_LINUX_KEYBOARD_DEVICE`, `APPLAUNCH_LINUX_KEYBOARD_DEVICE` | The keyboard's evdev node. In a sandbox that path is the app's own keyboard (Keys) |
  | `APPLAUNCH_LINUX_KEYBOARD_MAP` | The symbol-layer map file |
  | `GH0ST_SYSPLAUSE` | `1` when a terminal should wait for a key after its command exits |
  | `CAMERA_APP_KEYBOARD_GRAB` | `false`: the stock camera grabs the keyboard otherwise |
  | `GH0ST_SHELL_FD` | The app's end of the shell link (Shell link) |
  | `PULSE_PROP` | `gh0st.app=<desktop file stem>`, which names the app's sound streams |

- **Keys.** No app reads the keys typed into another, or types into one:
  - An app on the link that answers `hello` with `keys` (every SDK app)
    reads no keyboard. The shell sends it each key as `key`.
  - A sandboxed app sees one input device: a keyboard of its own, at the
    device keyboard's paths (`/dev/input/by-path/platform-3f804000.i2c-event`,
    `/dev/input/cardputer-zero-internal`). Root's helper makes it at the
    app's start (`gh0st-helper app-keyboard`, uinput), and the shell types
    into it only while the app is in front. As the app leaves the front, the
    keys held go up in it.
  - While either kind is in front, the shell holds the device's keyboard
    (`EVIOCGRAB`), so no other program reads it. It reads every key there
    itself, for Fn+Tab, Esc held, the volume and media keys, and the screen
    timeout. A headset's consumer keys come from its own evdev node.
  - Only a stock app outside a sandbox (Isolation off) or with Direct
    keyboard reads the device's keyboard itself: the shell lets go of it then.
    That app must not grab it, or those keys stop working.
  - The shell holds the keyboard too once the app has left the front:
    paused, dark or locked (see Pausing).
- While an app is in front, the shell draws over it only for a strip in
  the top bar's place (Esc or Tab held, or the battery about to run out)
  and for toasts. A
  toast comes for the brightness, volume, mute and screenshot keys, a new
  notice, or the app's own `toast`. The panel driver lays them over what
  the app draws, so the app's redraws never hide them and its own pixels
  are never touched. On M5's driver the shell draws them into the app's
  pixels instead, lays them on again when the app paints over them, and
  puts the app's pixels back when they go.
- The shell acts on the brightness, volume, mute and screenshot keys meanwhile.

## Shell link

Each app has a socket to the shell, for the messages below. An app draws
all 170 rows, its own action bar included. Where gh0st's panel driver
holds overlays, the shell offers to draw the top bar (`hello 5 bar`): the
app sends what the bar shows with `bar`, leaves its top rows blank, and
keeps no clock or battery of its own. Elsewhere, and with no shell, the app
draws the top bar too. Where the shell reads a mouse or a touchscreen, it
offers that too (`hello 5 bar pointer`): what lands on the app's page
comes as `pointer`, and the app opens no pointer device and draws no
cursor. The SDK does all of this for Rust apps (`sdk.md`). An app that
never speaks on the link sees no change, and gets no pointer.

### Transport

- Every app gets one end of a `socketpair(AF_UNIX, SOCK_SEQPACKET)`.
  `GH0ST_SHELL_FD` holds its fd number. Without that variable there is no
  shell.
- Set `FD_CLOEXEC` on the fd once you have it, so your children don't inherit
  it.
- The socket has no path and no listener. Only the app holds its end.
- It is `SOCK_SEQPACKET` on Linux. A host without it gets datagrams, which keep
  message bounds too.
- Nothing privileged goes over it. Root actions belong to the root helper.

### Messages

Each packet carries one message, in UTF-8. Tabs separate the fields:
`verb<TAB>arg<TAB>arg`. Both sides ignore verbs they don't know.

- **Version 2** messages may be 8 KB. A version 1 peer reads 512 bytes, so
  each side sends `open` and anything longer only once the other said
  `hello 2`. A message too long is never cut: it is not sent.
- **Version 3** adds `lock`, sent only to an app that said `hello 3`, and
  `inuse` from the app.
- **Version 5** adds `pointer`, sent only to an app that said `hello 5`
  while it is in front, and `mouse` from the app. Its `menu` and `back`
  kinds and a press's `touch` came later in version 5: an app from before
  drops a kind it doesn't know and reads past the extra field. So did
  `close-hint`, which a shell from before ignores, and `keys`: an app
  whose `hello` lacks it reads the keyboard as before, and a shell from
  before never offers it.
  `cursor`, offered to our own apps alone, came the same way.
- **An SDK major** goes in the app's `hello` as `sdk=1`, after the
  version. The shell then speaks to the app as that SDK expects: one
  table in `gh0st-core` (`link::for_sdk`) maps each major to the link
  version and the words its `hello` offers. Major 1 gets all of
  version 5, as an app with no major does. A shell from before ignores
  the word.
- **A path** is one field, with `%XX` for `%`, control bytes and bytes that
  are not UTF-8, so tabs and newlines in a name survive.

App to shell:

| Message | Meaning |
|---|---|
| `hello` `5` [`keys`] [`sdk=1`] | The app speaks the link, at that version. Without it the shell treats the app as stock. `keys`: it reads no keyboard and takes the shell's `key` messages, if the shell offered them. `sdk=1`: it was built on SDK v1 |
| `bar` `1` icon title context status tone tabs front [back] | Version 4, when the shell offered `bar`: what the top bar shows, sent again when it changes. `icon` a Lucide name, `status` one word or empty, `tone` `info`, `ok`, `warning` or `critical`, `tabs` how many sessions and `front` the one in front. `back` is `1` on a page with a step to go back: the bar then leads with a back arrow in the icon's place, and a press on it or on the title comes as `pointer back`. Left out, it is `0`. The shell lays the bar over rows 0 to 17 while the app is in front |
| `bar` `0` | The page shows no top bar now: the shell takes its bar off |
| `paused` | The answer to `pause`: the app draws nothing and reads no keys now |
| `inuse` `1` or `0` | The user is at the app away from the panel (the Desktop's TV): the device doesn't lock while it holds, though the panel may go dark. Our own apps only; `0` starts the Lock after count again |
| `mouse` `1` or `0` | The app's own session reads every mouse, as the Desktop's sway does: the shell reads none and draws no cursor while it holds. Our own apps only; `0`, or the app's end, gives the mouse back |
| `cursor` [x y] | The page's keys hold the cursor there, in screen pixels: sent when it moves by them, not by the mouse. Alone, they let go of it. Our own apps only, when the shell offered `cursor` |
| `media` `1` or `0` | Fn+Q, W and E are the app's own while it is in front, as the Keyboard's for the computer it types into: the shell sends them to no player. A headset's keys still go to the player. Our own apps only; `0`, or the app's end, gives them back |
| `lock` | Lock the device, as a long Tab does; with an app in front it parks first. Our own apps only: the Desktop's Lock on the TV |
| `unlock` HEX | A password typed past the panel, as on the Desktop's TV, hex-encoded: the shell checks it as its lock screen does, the try count and waits included, and wipes it. Our own apps only. A wrong one, or one too early, gets `unlock-refused` |
| `toast` text | A short message above the bottom bar for 1.5 s, and 1.2 s more for each line it wraps to. Not shown while the device is locked |
| `awake` `1` or `0` | Keep the screen on while the app is in front, for a player or a clock. `0` lets it go dark again |
| `open` name | Bring up app `name` (its desktop file stem, or the program its `Exec` runs). Only the app in front may ask. It pauses, and comes back when `name` closes |
| `sound` name | Play a system sound: `move`, `select`, `back`, `open`, `close`, `lock`, `unlock`, `error`, `notice`, `warn`, `boot`, `shutter`, `rec-start`, `rec-stop` or `count`. Only the app in front may ask, and only while the user has sounds on (`gh0st.sounds`): the app checks the setting, so a change in Settings counts at once. The shell plays nothing while dark or muted |
| `open-file` path | Open a file in the app its type opens with, as `open` does. The path is absolute and the file exists. The shell toasts if none does |
| `open-with` name path | Open a file in app `name`. The path is absolute and the file exists |
| `leave` | Step back without closing: the app that opened this one comes back, or home, and this one runs on behind if it may (a player whose music plays on) |
| `home` | Go home, as Fn+Tab: the app is paused and the switcher opens on it. The menu's Home row sends it. Only the app in front, and only to a shell whose `hello` offered `home` |
| `close-hint` | Esc reached the app's first page, where it has no page to go back to: the shell shows its strip at once, "Hold Esc to close" the app, for 2 s or while Esc is held. Only the app in front, and only one the user may close |

Shell to app:

| Message | Meaning |
|---|---|
| `hello` `5` [`bar`] [`pointer`] [`home`] [`keys`] [`cursor`] | The protocol version, sent first, as the app starts: for an app's `X-Gh0st-SDK` major, what that SDK speaks. `bar`: the shell draws the top bar, if the app sends `bar`. `pointer`: the shell reads a mouse or a touchscreen, and sends `pointer`. `home`: the shell takes `home`. `keys`: the shell types into the app, if its `hello` says `keys` too. `cursor`, to our own apps: the shell takes `cursor` |
| `key` code value | A key of the device's keyboard, as evdev gives it: 1 down, 0 up, 2 a repeat. Only to an app that answered `keys`, while it is in front |
| `pointer` kind x y [n] | Version 5: the shell's mouse or a touch on the app's page, in screen pixels. `kind` is `press`, `release`, `move`, `wheel` (n notches, positive down), `cancel`, `menu` (the right button: the page's menu, on what is under it) or `back` (the middle or a side button: tap Esc). A press from a touchscreen ends in `touch`. A move comes only while the button is down, or while the app's keys hold the cursor. A release or a cancel goes to the app that had the press, wherever the pointer is. A cancel ends a press with no click: the mouse was pulled out, or the shell took it back |
| `open` path | Open this file: another app opened it here. The app is in front |
| `action` tag id | Action `id` of this app's notice `tag` was picked in the notifications |
| `lowmem` level | Memory is short: 50 low, 100 medium, 255 critical. Drop caches. Sent to every linked app, in front or behind |
| `lock` `1` or `0` | The device locked or unlocked: at the lock screen, or once a dark outlasts Lock after. Sent to every app on version 3, in front or behind: hide what shows past the panel |
| `unlock-refused` SECONDS | The app's `unlock` failed: wrong, or the next try counts after SECONDS |
| `pause` | The app runs behind now. Stop drawing, close the keyboard, answer `paused` |
| `resume` | The app is in front again. Open the keyboard and draw all of the screen |

### Rules

- The shell sends without blocking. A message to an app whose queue is
  full is lost.
- Send with `MSG_NOSIGNAL`. If the shell goes away, keep running.
- A toast shows three lines and rolls to the rest. Past six lines it is cut.
  A new one replaces the one showing.

### Chips

The screen sits right above the number keys 4 to 8, so the bottom bar's
slots belong to those keys. `design.md` has the rules; in short:

- 4 is Esc, as in the template apps, unless the page puts a chip there
  (Files' Mark, Camera's Photos). 5, 6 and 7 hold the page's actions. 8 is
  the app's menu.
- No chip repeats Enter or Esc.
- The keys send plain `KEY_4` to `KEY_8`, and the app reads them itself like
  every other key.
- In text entry the digits must type. Show key hints instead of chips while
  a text field has focus.
- Slot centres follow the keys. Stock puts them at x = 49, 105, 161, 217 and
  273. Ours are in `theme.rs`.

## The mouse

The shell owns the mouse, as a desktop does. Where gh0st's panel driver
holds overlays it reads every mouse, touchscreen and tablet in
`/dev/input`, follows them coming and going with inotify, and never grabs
one. On M5's driver, and on stock M5 OS, there is no mouse.

- **One cursor**, in the driver's slot 2, over the app, the top bar,
  the strip and toasts. It shows once a mouse moves and goes at the next key
  press. Moving it draws no frame, and a still mouse wakes nothing. A touch
  needs none. A driver without slot 2 shows none, and then only a touch
  works. Screenshots leave it out.
- **Input.** Motion, a press or the wheel counts as a key does: it puts
  off the dim and the dark, and wakes a dark screen without doing more,
  its release included. The lock screen still wants the keyboard for the
  password.
- **An app of version 5** hears what lands on its page as `pointer`: the
  press, the release, the wheel, and motion only while the button is down,
  one move a wake. The release, or a cancel, goes to the app that had the
  press. The rows where the shell draws the bar are the shell's.
- **An app whose keys move the cursor**, the Browser, says where it is with
  `cursor`. The shell shows the one cursor there, and a key no longer hides
  it. A mouse goes on from that place, and the app hears bare motion too,
  so the keys go on from where the mouse left it.
- **Any other app**, stock ones included, hears nothing, and the cursor
  hides over it.
- **On the bar**, a click does what a key would. Over an app, its icon goes
  home, as Fn+Tab. On a page with a step to go back the icon is a
  back arrow: a click or a tap on it, or on the title after it, is the
  app's Esc. A finger and a two-button mouse go back this way, and go
  home from there by the menu's Home row. The
  notifications lead with the same arrow, which leaves them. On home and the switcher, the mark is home, an
  app's slot in the dock brings it up as its card would, and the bell opens
  the notifications. The clock, the battery, the network, tabs and titles
  do nothing.
- **The shell's screens.** On home a press on a tile, a row or one of the
  row's cards selects it, and the release on it opens it, as Enter; the
  wheel steps as the arrows, across in the row. The switcher's cards work
  the same, its wheel across. A press on a chip on home, home's menu, the
  power dialog, the switcher or the notifications is its key, held while
  the button is. A press on a row of home's menu selects it and the
  release runs it, as Enter. Off the menu or the power dialog, a press
  closes it, as Esc. On a prompt its key pills press their keys and an
  approval's chips theirs; off its card a press is Esc, which says no and
  never yes. A notification's row works as a tile does: the release on it
  opens its app. The notifications take the wheel. In search, on the lock
  screen and in a password prompt the digits type, so chips there take no
  press. A press on search's "Esc cancel" leaves it.
- **Drags.** On home, the switcher and the notifications, a press that
  moves past 6 px (`theme::DRAG_SLOP`) scrolls, mouse or finger: the list,
  the grid a page, the row and the switcher's strip a card for each one
  the pointer passes, and the release opens nothing. It moves at most once
  a panel refresh and stops where the pointer lets go: there is no fling.
  Over an app the moves go to it, and the SDK decides (`sdk.md`).
- **The Desktop.** While sway runs, the Desktop says `mouse 1`: sway reads
  every mouse on the TV, and the shell reads none and draws no cursor.

The buttons:

| Button | Over a linked app | On the shell's screens |
|---|---|---|
| Left | `pointer press`, `move`, `release` | Clicks, as above; a drag scrolls |
| Right | `pointer menu`: the app's menu, as its 8 opens it, the bar over it included | Home: its menu, as 8 opens it, on the item under it; over the menu it closes it. The switcher and the notifications: nothing, as the switcher's 8 closes an app |
| Middle, side back | `pointer back`: the app taps Esc. Held 3 s, it closes the app, as Esc held | Esc, a tap: never the hold that asks to restart |
| Wheel | `pointer wheel` | The arrows |

A stock app hears no button: the shell types into no app. Any mouse
button held 3 s over it closes it, as Esc held does: the left and the
right too, since they do nothing else there and a mouse may have no
middle one. The hold is the shell's own, so a mouse alone can leave any
app. The cursor stays hidden there, and the strip shows the hold. A finger
held is not a hold: a stock app may read the touchscreen itself. One that
reads the mouse itself would close under a 3 s press.

## Notifications

A notice is a small file, so any app, in any language, posts one without a
daemon, and it waits even when the app is gone. The shell watches two
folders with inotify:

- `~/.local/state/gh0st/notify/` for apps,
- `/var/lib/gh0st/notify/` for system services.

The file name is `<app>.<tag>`: `app` is the desktop file stem or the
program name, `tag` names the notice. Both are lowercase letters, digits,
`-` and `_`. Posting the same name again replaces the notice. Write a hidden
file (a name starting with `.`) and rename it, so the shell never reads half
of one. The body is `key=value` lines:

| Key | Holds |
|---|---|
| `title` | One line, up to 60 characters. Without it the file is not a notice |
| `body` | The text under it, up to 1000 characters, on one line of the file. A row shows its start; the selected one shows it all and scrolls |
| `tone` | `info`, `ok`, `warning` or `critical` |
| `time` | Seconds since the epoch. The newest shows first |
| `open` | The app Enter opens, named as `app` is. Empty: the poster |
| `count` | A number for the app's tile, such as how many updates |
| `file` | A file Enter opens in its app; the path escaped as on the shell link |
| `action.<id>` | A chip in the notifications, up to three: its label. Picked, the app hears `action <tag> <id>` on its link, and stays where it is |
| `default` | The action Enter runs, before the file or the app opens |
| `via` | `bus`: posted through D-Bus. Its actions go back to the poster as signals |
| `until` | What ends a notice that states something still true. `poster`: the poster removes the file once it isn't. `shell`: Gh0st starts after `time`, a boot included. `boot`: the device boots after `time`. Left out, the notice is news the user clears |

The shell toasts a new notice over whatever is in front, keeps it in the
notifications (5 in the switcher, or home's menu), lights a bell in its top
bar, and puts the count, or how many notices the app has, on its tile.
Enter clears a notice, unless it has `until`. A notice whose `shell` or
`boot` has come is gone at once, though its file stays until its poster
removes it. Clearing an app's notice deletes its file; clearing a system
one hides it until it is posted again with a new `time`. While locked, the
lock screen says only how many there are.

## Session services

The shell runs these on the session bus before any app starts
(`docs/keyring.md`):

| Name | What it does |
|---|---|
| `org.freedesktop.secrets` | The keyring. An app reads its own secrets; another app's take the user's yes on a shell screen |
| `org.freedesktop.Notifications` | Each notification becomes a notice, as above. Its actions are chips; `ActionInvoked` and `NotificationClosed` go back to the poster. A program installed by root, in a folder only root writes, posts under its file name. Any other adds a hash of its path, so a copy can't post as the program it copies |
| `org.freedesktop.ScreenSaver` | Inhibit keeps the app's screen on, as `awake 1` does. A program an app started counts as that app. Its holds and the portal's count together: the screen may dim once the last ends |
| `org.freedesktop.portal.Desktop` | The XDG portal (`docs/portal.md`): files, opening, notifications, the look, inhibit, the user's name |
| `org.gh0st.Clipboard` | One clipboard for every app: `Set(s mime, ay)`, `Get(s mime)`, `Types`, `Clear`, and `Changed`. Only the app in front, or a program it started, may use it. 1 MiB less 4 KiB at most: one D-Bus message carries it. The lock clears it, unless Settings > Privacy keeps it |

`gh0st session` also follows every MPRIS player on the bus
(`org.mpris.MediaPlayer2.*`). The one that shows is the newest playing,
else the newest paused. It reaches the shell as one line on their link,
`player` `playing` or `paused`, title, artist, or `player` alone when
nothing plays, sent when it changes. The lock screen shows it. The shell
answers a media key with `player` and `toggle`, `next`, `previous` or
`stop`, which the session sends to that player. With none showing it goes
to the newest stopped player, so play starts it again. The shell has no bus
connection and names no player, so any MPRIS player works, not only Media.

The keyring's questions show on a shell screen. The app in front is parked
for it, as Fn+Tab parks it, and gets `pause` and `resume` on its link.

## Pausing

- Fn+Tab pauses the app in front and opens the switcher. On home it opens
  the switcher too, and in the switcher or the notifications it goes back.
  On home a tap of Tab opens the switcher as well, and closes it. Tab held
  3 s on home or in the switcher locks; Fn+Tab held does not. An app the
  shell types into sees Fn but never that Tab. One that reads the device's
  keyboard itself sees Fn down, Tab down and Tab up. The shell waits until
  every key is up, then sends SIGSTOP to the group.
- Fn+K is Home, a key like any other: the app in front gets it.
- Over an app a plain Tab still reaches the app, and the shell listens too. Held
  alone, the strip says "Hold Tab to lock" at 1.5 s, its line filling to
  3 s; then it says to let go, and the lock comes when Tab is up, so the app sees the whole press.
  Another key while Tab is down means the app is in use: no lock. An app
  that grabs the keyboard hides Tab from the shell, so it can't be locked
  this way.
- The shell keeps the app's last frame. Before it sends SIGCONT, it puts that
  frame back on the panel, so an app that redraws only what changed still
  looks right.
- The screen going dark pauses the app in front the same way, without the
  switcher. So does a lock. A key after a dark shorter than Lock after
  resumes the app once every key is up. Past Lock after it wakes the lock
  screen, and the app resumes after Tab then Enter (and the password, when
  asked). The key that wakes the screen never reaches the app.
- Dark comes `dark_time` seconds after the last key the shell saw. Before
  it pauses the app, the shell takes the keyboard. If the app holds it (an
  `EVIOCGRAB` of its own), the shell can't see keys, so it leaves the app
  alone and the screen on. An app that sent `awake 1` stays in front too.
- While apps are paused and the shell is in front, while it is dark, and
  while the lock screen shows, the shell grabs the keyboard. A background app
  never reads the password. Before an app resumes, the shell lets go and writes `MSC_SCAN`
  events to the device until every paused reader's queue overflows, so the
  app reads `SYN_DROPPED` instead of keys typed elsewhere. Ignore `EV_MSC`.
- A stopped app's sound is parked. A stopped app leaves its streams open,
  which keeps the codec and PipeWire running. `gh0st audio park` moves its
  uncorked playback and capture streams to a null sink of its own, and the
  codec sleeps. On resume, or once the app is gone, the sink is unloaded
  and PipeWire moves the streams back to the default device. An app that
  runs behind is not parked.
- Closing a paused app from the switcher sends SIGTERM and SIGCONT together,
  then SIGKILL 3 s later. So does a stopping shell.
- The switcher shows each app's memory: PSS plus swapped PSS, summed over
  its group and every descendant, so a terminal's inner shell counts. A
  paused app is read once per pause, and the figure shows at once on the
  next open. An app running in the background is read every second while
  the switcher shows, with its CPU share. The first CPU figure comes 250 ms
  after opening. Nothing is read while the switcher is closed.
- An app allowed to run in the background (Settings > Apps) is not stopped.
  `X-Gh0st-Background=true` in its `.desktop` file makes that the default for
  an app that answered `hello`.
- An app on the link gets `pause` when it leaves the front, whether it may run
  behind or not. The shell waits up to 100 ms for `paused`. The app then draws
  nothing and reads no keys. One that may run behind goes on, and the shell
  keeps no copy of its frame and doesn't guard the panel. Any other is then
  stopped, so it first lets go of what a stop would freeze: a camera
  streaming, a file half written. On return the shell sends `resume` and the
  app draws all of its screen. It sends `resume` to an app that answered
  late too: that app paused all the same.
- An app off the link, or one that doesn't answer, is guarded as before.
  While the shell is in front it gets no keys (the shell holds the grab),
  and the shell repaints over anything it draws, keeping its pixels for its
  return. Nothing tells the shell when another process writes the panel, so
  it looks every 500 ms while such an app runs and the screen is lit: the
  one check that polls. An app on the link never needs it. While another app is in front it reads that app's keys and its
  drawing shows over it.
- A paused app is stopped as a process group and its cgroup is frozen, so
  what it started on its own (`setsid`) stops too. One whose group won't
  stop (a member stuck in the kernel) stays in front; Fn+Tab says so, and it
  keeps the screen on, as the shell can't stop it drawing over the lock.

## The app menu

Every app has one menu, and every SDK app gets it built from its commands
(`sdk.md`, Commands). Key 8 opens it, from a chip that is always there.
Fn+H, which sends `KEY_HELP` (138), opens Help: every key of the page. The
OS acts on neither. Apps off the SDK should draw both and have them behave
the same.

**Opening and closing**
- 8 opens the menu over the app and closes it again; its chip is lit while
  it is open. While a field has focus 8 types, so Help, then 8, opens it.
- Esc steps back one level: from Help to the menu, from the menu to the
  page. Never open a menu with plain Esc: Esc is back.
- It opens at the top, on the most used row. Right after a setting was
  changed in place, it opens on that setting, to change it again.
- F and X (or Fn with them) move, wrapping at the ends.

**Rows**
- An action closes the menu, then acts. A row that opens a page shows a
  chevron.
- A toggle flips in place on Enter, Z or C. A choice shows `‹ value ›` and
  steps in place on Z and C. The menu stays open and shows the new value,
  so a setting can be tried and tried again.
- Enter on a choice lists every value under its name, the one set
  checked. Up and Down move, Enter or a digit from 1 to 7 picks, Esc or 8
  goes back to the menu with nothing changed. Home's Layout and Sort, and every choice in
  Settings, work the same way.
- A row's key shows in a pill on the right. Pressing it while the menu is
  open picks the row.
- A row that loses work asks first: the first press shows "Press again".
  Close app always asks.
- A dimmed row can't be used now, as Paste with nothing copied.

**What goes in it**
- The app's actions and settings, most used first: about five show without
  scrolling. Group them under short headings.
- Settings the user changes often go in the menu as toggles and choices.
  The rest stay on the app's settings page, opened from the menu.
- The SDK adds Help and Close app last. Close app is what Esc held does,
  as a row: it asks first. Under the shell, Home sits between them: it is
  Fn+Tab as a row, for a finger or a mouse on a page whose bar shows
  the back arrow.

**Help**
- Help lists the chips on screen, what Esc and Enter do, every key of the
  page grouped by the mode it works in, and the keys that work in every app.
  F and X scroll it; Esc goes back to the menu, or to the page.
- It comes from the same list as the menu and the chips, so they never
  disagree. An app with modes names each one: Typing, Scroll mode, Find.

**Keys**
- Letters and digits. Symbols need an extra press of Sym.
- Lowercase in pills; an uppercase letter means Shift with it.
- Not F, X, Z or C: those are the arrows on a page that isn't typing.
- The same letter for the same thing in every app:

| Key | Item |
|---|---|
| `s` | Settings |
| `n` | Find |
| `Fn h` | Help |
| `r`, `t` | Smaller, larger (text size) |
| `v`, `p` | Copy, paste |
| `o`, `w` | New, close (tab, document) |
| `b` | Top bar |
| `u` | Refresh: scan, reload, check |

## Leaving

- Exit normally. The shell returns when the whole process group is gone, so
  a background child keeps the app open.
- Esc held 3 s closes the app in front, on any page: the shell sends
  SIGTERM to the group, and SIGKILL 3 s later. It is the one gesture, for
  our apps and stock ones alike, and stock's launcher keeps the same
  timing. An SDK app's menu ends in Close app, the same close as a
  command, for a mouse or a touch.
  Apps should exit cleanly on SIGTERM, and never close themselves on a
  held Esc.
- From 0.5 s held, a strip in the top bar's place shows the app's icon,
  "Hold Esc to close" and its name, and a line that fills to 3 s. Then it
  says "Closing", and "Force closing" at SIGKILL. A tap shows nothing
  unless the app sends `close-hint`, as the SDK does for an Esc on its
  first page.
- A mouse's middle or back button held is the same hold, over any app.
  Over a stock app, so is its left or right button held.
  Its strip says "Hold to close" and the name: a mouse has no Esc to
  name.
- The shell repaints the whole panel when the app is gone, and when it is
  paused.

## Terminal

- The terminal command comes from `gh0st.terminal` in config.json, a key set
  by hand: no screen sets it. The default is `/usr/bin/gh0st-term -e`, built
  from `crates/gh0st-term`.
- The shell runs a `Terminal=true` entry as `<terminal> /bin/sh -c "<Exec>"`.
  A program in it that opens the panel and draws on it itself gets the
  screen: the terminal draws nothing until it closes the panel
  (`terminal.md`).
- With `GH0ST_SYSPLAUSE=1`, the terminal waits for a key press after the
  command exits, then exits.
- Programs in it see `TERM=xterm-256color` and `COLORTERM=truecolor`. Each
  runs in its own session, so pausing the terminal's group never stops them,
  and closing the terminal hangs them up. A program that ignores SIGHUP
  outlives the terminal and is not counted in the switcher's memory figure.
- The terminal runs in the background by default and reads its programs'
  output there, so a build doesn't stall while another app is in front.

## Config

The shell and stock apps share `~/.config/cardputerzero/config.json`. The
shell re-reads it after every app exits, so a change an app made takes effect
on the home screen then.

A program outside the shell asks for a re-read with SIGHUP, which also scans
the apps again:

```sh
systemctl --user kill -s HUP --kill-whom=main gh0st
```

Not `pkill -HUP gh0st`: that name matches our apps and services too, and the
signal ends them. The lock's keys are in `~/.config/gh0st/settings.json`
(`isolation.md`), which the shell reads again too.
