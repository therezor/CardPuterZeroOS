# Desktop

`gh0st-desktop` puts a window desktop on the HDMI port. It is a work in
progress. The image ships it, and migration `0007-desktop` adds it to
devices flashed before. Nothing of it runs until the desktop opens, and
closing it ends everything it started.

## What runs

- **sway**, a tiling Wayland compositor, on DRM card0 (vc4, HDMI). The
  panel is card1 and stays the device's. Windows tile with 6 px gaps and
  1 px borders, `accent` on the focused one; a lone window fills the TV.
  Dialogs and device apps float.
- **pixman**, sway's CPU renderer. GL in the compositor costs about 50 MB
  more and needs one 16 MB contiguous block of CMA for vc4's binner, which
  the 64 MB pool can't promise while page cache sits in it. Apps then get
  only software GL.
- **libseat's noop backend**, so no seat daemon runs. The device user is in
  `video`, `render` and `input`. `99-cardputer-zero-keyboard.rules` puts the
  built-in keyboard and the panel on `seat-cardputer-zero`, so sway never
  takes either.
- **swaybg** for the wallpaper, which sway starts, and Xwayland only while
  an X11 app is open.

## The look

The desktop takes the device's palette (`gh0st.palette`) and wallpaper
(`gh0st.wallpaper`) at each start. `gh0st-desktop session` writes:

| What | Where | From |
|---|---|---|
| sway's config | `$XDG_RUNTIME_DIR/gh0st-desktop/sway/config` | the mode, the wallpaper, 1 px borders in `border` and `accent` on the focused window, 6 px gaps, tab titles on `surface` in Inter, the keys |
| GTK 3 | `share/themes/Gh0st/gtk-3.0/gtk.css` | Adwaita, dark or light by `bg`, with the palette over grounds, text, selection, focus and "on" states |
| Editors | `share/gtksourceview-4/styles/gh0st.xml` | the Text app's syntax colours |
| foot | `etc/foot/foot.ini` | the palette's ANSI colours |
| Wallpaper | `~/.cache/gh0st-desktop/wallpaper.png` | the built-in picture drawn at the desktop's size; the user's own picture as picked |

`XDG_DATA_DIRS` and `XDG_CONFIG_DIRS` put these folders first, so the
user's own files in `~/.config` still win. GTK on Wayland reads
`org/gnome/desktop/interface` from GSettings; the session keeps GSettings
in `~/.config/glib-2.0/settings/keyfile` (no dconf daemon) and sets the
theme, fonts, cursor, no blinking caret and no animations there at each
start. Mousepad's scheme starts as `gh0st` and stays what the user picks.

Inter and JetBrains Mono come with the package, in
`/usr/share/fonts/truetype/gh0st/`.

## The Desktop app

Desktop on home runs the session and stays on the panel while it runs.
It starts on Enter, at `gh0st.desktop.mode`, and shows the TV's windows.

| View | Shows | Keys |
|---|---|---|
| Windows | the open windows, the focused one marked | Enter focuses one and sends the keys there; 5 Apps, 6 Close, 7 TV; T floats or tiles, F fills the TV |
| Apps | the apps that come with the desktop, then the device's own | Enter opens one and sends the keys there |
| Keys on TV | the focused window's title | every key goes to the TV, the digits too; Fn+Esc sends Esc; Esc or Fn+Enter comes back; Fn+Space is the mouse |
| Mouse on TV | the same | the arrows and bare F, Z, X, C move; Enter clicks, Space right-clicks, Backspace middle-clicks, PgUp and PgDn scroll; Esc goes back to typing |

- The keys go through `zwp_virtual_keyboard_manager_v1`, the pointer
  through `zwlr_virtual_pointer_manager_v1`, both on the app's own Wayland
  connection. No root helper and no uinput: sway offers both protocols to
  its clients.
- The virtual keyboard is US. The device's driver applies Fn and Sym, so
  its codes come final; a symbol-layer key whose character differs from the
  US key on that code goes as the US key for that character.
- Fn, Sym, Fn+Tab, help, the volume, mute, brightness, SysRq and
  screenshot keys stay with the OS. Fn+K goes to the focused window as
  Home. Apps repeat held keys themselves, at sway's rate.
- The app lets go of every key when it leaves the front or something
  covers its page. Fn+Tab leaves the session running behind
  (`X-Gh0st-Background=true`).
- Esc goes back and Fn+Esc is the Esc key, as in every app. Esc held
  3 s closes the app, and Close app in its menu does too: either ends
  the session first, and kills what is left after 2 s.
- One session at a time: `$XDG_RUNTIME_DIR/gh0st-desktop.lock`. sway gets
  a death signal from the app, and the app, a subreaper, ends sway's apps
  when sway goes.
- USB and Bluetooth keyboards and mice reach sway directly, on seat0.
- While sway runs, in front or behind, the app tells the shell it has the
  mice (link `mouse 1`, `docs/apps.md`). The shell then reads none and
  draws no cursor on the panel, so one mouse never drives both screens.
- When the device locks, the shell says so to every app on link version 3
  (`lock`, `docs/apps.md`), the Desktop too while it runs behind. It locks
  the session with `ext_session_lock_manager_v1`: the TV goes black and no
  app gets input, a plugged-in keyboard's included. Unlocking the device
  gives the session back as it was. Each output shows a lock screen of
  ours (`ext_session_lock_surface_v1`): the time, the date and a password
  field, a card on black. A keyboard on the TV types there; Enter sends
  the password to the shell (`cx.unlock_device`, link `unlock`), which
  checks it as its own lock screen does, tries and waits included. A
  wrong one shows on the card. The device's own keys stay with the
  device's lock screen.
- The panel going dark doesn't touch the TV: it may be in use from a
  plugged-in keyboard, or showing a video.

## Keys and pointer

Inside the session, Alt does what Super would on a computer, since the
device has no Super key.

| Keys | Does |
|---|---|
| Alt+Tab, Alt+Shift+Tab | next and previous window |
| Alt+Space | the app menu |
| Alt+Shift+Space | the focused window's menu |
| Alt+1 to 4 | that workspace |
| Alt+Shift+1 to 4 | move the focused window there |
| Alt+Return | a terminal |
| Alt+F4 | close the window |
| Alt+arrows | focus the window that way |
| Alt+Shift+arrows | move the window that way |

Super does the same on a plugged-in keyboard (Super+D for the app menu),
and more: Super+F fills the
TV, Super+Shift+Space floats or tiles, Super+W stacks windows as tabs,
Super+E splits them again, Super+Q closes.

With a mouse, a click focuses. Windows have no title bars: the bar names
every one. On a tab title, in a tabbed or stacked layout, the middle
button closes the window and the right one floats or tiles it. Alt with
the left or right button drags or resizes a window from anywhere in it,
since the device has no Super key; a floating one also resizes by its
edges.

## The bar

A bar across the top of the TV, drawn by the Desktop app with the
device's fonts, icons and palette (`src/bar.rs`, geometry in
`gh0st-ui`'s `theme::TV`). sway keeps its strip clear of windows. A
window filling the TV covers it; the pointer at the top edge brings it
back over the window until the pointer leaves it.

Left to right:

- **Apps** opens the app menu, as Alt+Space does (Super+D on a plugged-in
  keyboard).
- **Workspaces 1 to 4**: filled when one has windows, `accent` for the
  one on the TV, the number in `critical` when a window there wants
  attention. A click goes there; Alt+1 to 4 do too, and Alt+Shift+1 to 4
  move the focused window.
- **The layout** the focused window sits in: side by side, above and
  below, stacked or tabbed, as an icon. A click steps side by side,
  stacked, tabbed; a right click lists them.
- **A button for each window on this workspace**, the focused one marked
  in `accent`. A click focuses; the middle button, or the cross that
  shows under the pointer, closes; scrolling over them steps the focus. A
  right click opens the window's menu: float, full screen, move to
  another workspace, close. Alt+Shift+Space opens it for the focused
  window. An app asked to open shows as an outlined button with a timer
  until its window comes (20 s at most).
- **Status**: where the device's keys go (the keyboard in `accent` while
  they type on the TV), Bluetooth (dim when off), the network and the
  battery, as the device's own top bar shows them.
- **The clock**: a click shows the date.
- **Power**: Lock, which locks the device and with it the TV, and Stop
  desktop.
- With no window open, the bar says **Alt+Space opens the apps**.

There is no volume yet: nothing on the device keeps one to show.

The menu is the keyboard's way to everything the bar does, so the
device's keyboard needs no pointer:

| Key | Does |
|---|---|
| Letters, digits | find: only rows whose name holds what was typed show |
| Up, Down | move; the list scrolls to the row |
| Right, Enter on a submenu's row | open it; Left back |
| Tab | between the column and the submenu |
| Enter | open the row; on nothing found, nothing |
| Backspace | take back a letter |
| Esc | clear what was typed, then close |

The menu is one column of a fixed width: the search field, the desktop's
apps, then a row for the device's apps and one for the windows, with
their counts, and Stop desktop at the foot. Each of those rows opens a
submenu beside the column: the pointer over it, Enter, or Right. Left or
Esc goes back. The windows' submenu lists each window, then float or
tile, full screen and close for the focused one. A list longer than the
TV scrolls, by the wheel or as the current row moves, with a thin bar at
its edge. The pointer over a row selects it, so mouse and keys agree on
the current row. Typing finds rows in every list, in the column; a click
off the menu closes it.

The bar reads sway's tree over its IPC: `get_tree` after each window or
workspace event, one asked for at a time however many come, parsed by a
small JSON reader of ours (`src/json.rs`, `src/tree.rs`). It acts on
windows by container id. Without the IPC it falls back to Wayland's list
of windows, with no workspaces or layout to offer.

The bar is a `zwlr_layer_shell_v1` surface in the top layer. The menu is
one in the overlay layer that takes the keyboard while open, over a clear
catcher: one transparent pixel (`wp_single_pixel_buffer_manager_v1`)
stretched over the screen by `wp_viewporter`, so it costs no buffer. A
click on the catcher closes the menu. While a window fills the TV, a
clear strip one pixel high in the overlay layer lies along the top edge:
the pointer entering it moves the bar to the overlay layer, and leaving
the bar moves it back. Our surfaces set the arrow cursor through
`wp_cursor_shape_manager_v1`.

Nothing polls. The clock moves once a minute while the session runs,
behind or not. The battery and charger come with uevents, the network
with rtnetlink, and both are read again on the minute too. Alt+Space and
Super+D are sway bindings to `nop gh0st menu`, which reach the app as IPC
binding events: no process starts.

## The window list

The Desktop app sees sway's windows through `gh0st-wayland`, our own
client, with no libwayland. It binds `zwlr_foreign_toplevel_manager_v1`
(version 3) for each window's title, app id and state, and to focus and
close it; `wl_seat` to focus; and
`zwlr_output_power_manager_v1` to turn the display off and on,
`zwp_virtual_keyboard_manager_v1` and `zwlr_virtual_pointer_manager_v1` to
type and point, and `ext_session_lock_manager_v1` to lock. The keyboard's
XKB keymap goes to sway in a memfd; nothing it binds sends file
descriptors back, and any that come are closed.

sway ignores a request to minimize or maximize. Floating and fullscreen go
through sway's IPC instead: the window takes focus, a round trip makes sure
sway has it, then `floating toggle` or `fullscreen toggle`. The IPC socket
runs any command, so no app reaches it: the sandbox binds only the Wayland
socket from the runtime folder, and an app's env has no `SWAYSOCK` or
`I3SOCK`.

The connection stays open for the session. libwayland drops a client as
soon as it hangs up, without reading what it sent, so a one-shot client
must round-trip before it exits. `examples/windows.rs` does:

```sh
cargo build --release --target aarch64-unknown-linux-musl -p gh0st-wayland --example windows
windows                       # list
windows watch                 # print changes as they come
windows focus|close|min|max|restore ID
windows power off|on
windows type WORDS
windows point DX DY
windows click left|right|middle
windows lock SECONDS
windows globals
```

## The apps

The package brings foot, PCManFM, NetSurf, Mousepad, AbiWord, Gnumeric,
zathura, imv and mpv. The Apps view lists those installed. Pictures is
imv on `~/Pictures` and the folders in it, or the home folder when there
is none. mpv plays H.264
on the VPU (`--hwdec=v4l2m2m-copy`) and draws through shared memory. Each
runs in the app sandbox, in a cgroup of its own named for it
(`app-foot`), with the Wayland socket and no device input or display.

X11 apps, such as VLC, open through Xwayland. Every app on the TV gets
`DISPLAY`, which sway's autostart writes beside the Wayland socket's
name. X11 keeps no walls between its clients, and its socket in
`/tmp/.X11-unix` is open to every sandbox: while the desktop runs, any
app on the device can connect and read an X11 app's keys and windows.
Wayland apps' keys and windows stay out of its reach.

## Device apps on the TV

The Apps view lists the device's own apps after the desktop's, ours and
stock alike, as home shows them. Each opens on a virtual panel and
keyboard from `gh0st-vfb` (`os/kernel/gh0st-vfb`, in
`gh0st-panel-modules`), which the package loads at install and at boot:

- Each open of `/dev/gh0st-vfb` makes a 320x170 RGB565 framebuffer (or one
  of the size `GH0ST_VFB_SIZE` asks, before the app starts) and a
  keyboard. Deferred I/O tracks the app's writes; `read()` and `poll()`
  on the control fd give the rows that changed, so nothing polls.
  `write()` types into the keyboard. Closing the fd removes both. At most
  8 pairs.
- The keyboard sits on a seat of its own (`60-gh0st-vfb.rules`), so
  neither sway nor the shell reads it.
- The app runs in its sandbox and its own cgroup, with the pair bound over
  `/dev/fb0`, `/dev/fb1`, the keyboard's by-path and `cardputer-zero-internal`
  names and `event3`: stock apps open those by name.
- A window of ours shows the panel at a whole-number scale (3 at 720p, 5 at
  1080p to start). sway floats it. Resized, by Alt and the right button
  or tiled, it takes the largest whole scale that fits, centred on black;
  it is never smaller than the panel. Its keys go to the pair as the
  device's own codes.
- The app gets a link as the shell gives one (`docs/apps.md`, Shell
  link), offering only `pointer`: no bar, keys or home. An app that
  answers `hello`, every SDK app, hears the TV's mouse over its window as
  the shell's: a press, moves while it is held and the release, the wheel,
  the right button as its menu and the middle or a side one as Esc. The
  black around the picture takes no press. A stock app hears nothing.
- Closing the window ends the app; the app ending closes the window.
  Ending the Desktop ends them all. Killed outright, it can't: each device
  app gets SIGTERM from the kernel when the Desktop dies
  (`PR_SET_PDEATHSIG`), a sandboxed one through bwrap.

Apps that open DRM directly can't be redirected.

## Size

At 720p, measured on the board:

| Open | PSS |
|---|---|
| sway and foot | 28 MB |
| NetSurf on a Wikipedia page | 106 MB |
| AbiWord | 53 MB |
| Mousepad, Gnumeric, zathura | 24 to 27 MB each |
| PCManFM | 15 MB |

With sway, foot, AbiWord and NetSurf open, 122 MB stays available. At
idle the session takes no CPU and no wakeups. mpv at 720p30 takes 70 MB
and about 1.8 cores.

`gh0st.desktop.mode` picks the mode: `1280x720` (the default),
`1920x1080`, or `auto` for the display's own.

`gh0st.desktop.scale` (the Desktop's App scale) is how many TV pixels an
app's pixel takes: `auto`, or 2 to 6. An app marked `X-Gh0st-Screen=any`
gets a panel of its window's room divided by it (`gh0st_ui::screen::fit`):
at 720p, Auto is 4x, about the panel's size, and 2x gives 640x344 with
twice the rows. Any other app keeps 320x170. The size is fixed when the
window opens: a device app has no link to hear a resize on.
