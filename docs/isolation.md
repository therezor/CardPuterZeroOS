# App isolation

Every app the shell starts runs in a sandbox of its own and in a cgroup of
its own. The app is asked for nothing, so Store apps, stock apps and apps
installed by hand get it the same way ours do. The sandbox is bubblewrap
(`bwrap`), the launcher Flatpak uses. `crates/gh0st-core/src/sandbox.rs`
builds its command; the shell runs it from `launch`.

## What changes for an app

| | In a sandbox | Outside |
|---|---|---|
| User | UID 1000, its groups and devices | the same |
| Other processes | only its own: it can't trace, signal or read another app | all of UID 1000 |
| Input | one keyboard of its own, which the shell types into only while the app is in front; no other input device | every input device |
| Home | read-write, but start files, `~/bin`, `~/.local/bin`, user units, D-Bus, PipeWire and WirePlumber config, and our other apps' data are read-only | read-write |
| Secrets | `~/.ssh`, `~/.gnupg` and the keyring's vault folder are empty; `~/.bash_history` can't be read | readable |
| Runtime folder | only the session bus, PipeWire and pulse sockets | everything, systemd's private socket too |
| cgroups | `/sys/fs/cgroup` is empty: it can't leave its own | it can move |
| setuid | sudo is ours, which asks for the password; pkexec raises nothing | sudo is ours for a leading `sudo` and on PATH; pkexec has no terminal to ask on |

What the user can take away, in Settings > Apps > the app. Each counts
from the app's next start, and every app has all three until then.

| Switch | Off |
|---|---|
| Network | its own network namespace, loopback only, and no system bus: NetworkManager and BlueZ can't reach out for it either |
| Camera | the sensor, unicam, the ISP and their media devices are `/dev/null`; the codec Media plays through stays |
| Microphone | ALSA's capture nodes are gone; pulse comes through `pulse/native-nomic`, whose clients see no source and can't record what the device plays; no PipeWire socket |
| Isolation | none of the above: the app runs as any program of UID 1000 does. Turning it off asks for the user's password |

**Direct keyboard** gives a stock app what the user would otherwise turn
Isolation off for: /dev/input as it is, the device's keyboard, mice and
gamepads, in place of a keyboard of its own. It reads every key typed
while it runs, into any app or the shell, and can type into the device's
keyboard. The shell lets go of the keyboard while the app is in front. It
is off for every app until the user turns it on, and our apps have no
switch: they take keys from the shell.

## What an app asks for

An app names what it needs in its `.desktop` file:

```ini
X-Gh0st-Permissions=keyboard;network
```

The names are `network`, `camera`, `mic`, `keyboard` and `nettools`;
others are ignored. A declaration is a request, never a grant:

- What is on by default (network, camera, mic) stays as the user set it.
  Declaring it changes nothing, and leaving it out takes nothing away.
- What is off by default (`keyboard`) the shell asks about before the
  app's first open, on its own screen, as it asks for the keyring. **Once**
  opens it with the grant this time; **Always** keeps the grant; Esc keeps
  a no. Either kept answer shows in Settings > Apps and can change there.
- An app with no sandbox is not asked: it has the device's keyboard
  anyway. Ours are never asked.
- The answer lives in `~/.config/gh0st/settings.json` with the other
  grants, which a sandbox only reads: an app can't answer for the user.
- `nettools` is never asked for on open. Settings > Apps shows a Network
  tools switch for an app that declares it, and turning it on takes the
  password (Root, below).
- Root access is never declared: every app but ours has its switch, on
  until the user blocks the app (Root, below).

## Input methods

The Shell offers its own text-input service to sandboxed third-party
apps with Shell-managed keyboard input. **Input methods** in
Settings > Apps controls the offer at each launch. It defaults on
for the built-in service, and an app must announce a compatible
Unicode field before it receives text. Keys and commits use only
that app's private link while it is in front.
See the [text-input extension](apps.md#messages).

Eligible sandboxes also receive a read-only mount of the built-in
CPY1 socket directory at `$XDG_RUNTIME_DIR/cardputer-pinyin`. The app
needs Shell-managed keyboard input, its built-in input-method grant,
and system Pinyin enabled. Each connection composes only with the keys
submitted by its client and has no access to physical keyboard events
or selection history.
See [Store apps with a CPY1 client](i18n.md#store-apps-with-a-cpy1-client).

Store entries that use the system terminal can compose while typing
into their own PTY. The same built-in input-method grant applies.
Composition stays in the terminal, and a selected word goes to the
foreground program as UTF-8. Per-app selection history stays off inside
the sandbox. See [Store editors in the system terminal](i18n.md#store-editors-in-the-system-terminal).

Fcitx5 clients can use the session bus for their own input contexts.
The service replies only to the connection that owns the context. It
receives the keys the client submits while focused and keeps no selection
history. Clients draw their own candidate panel.

A Store input method, such as voice typing or pinyin, types into other
apps through a bridge: a library loaded into them with `LD_PRELOAD`. It
names the library in a drop-in for the stock launcher's unit,
`~/.config/systemd/user/APPLaunch.service.d/*.conf`, as on stock. The shell
reads those drop-ins at each launch (`sandbox::bridges`).

- An installed Store bridge takes precedence and loads only into an app
  for which the user explicitly enables **Input methods**. The built-in
  service saves its choice separately from the Store bridge grant.
- Only a library in a folder of its own under `/usr/lib`, both owned by
  root and writable by no one else, counts.
- With the switch on, the sandbox gets `LD_PRELOAD` and the bridge's
  folder in the runtime dir, named as its folder in `/usr/lib`:
  `/usr/lib/voice-input/` talks through `$XDG_RUNTIME_DIR/voice-input`.
  Outside a sandbox the app gets the same `LD_PRELOAD`.
- Without it, `LD_PRELOAD` is unset for the app, in a sandbox or not.
- User units are read-only in a sandbox, so an input method's own setup
  can't write its drop-in from there.

## Who runs outside a sandbox

- Ours that need the whole home or pkexec: Settings, Terminal, Files, Text,
  Store, Updates, Keyboard and Keyring (`X-Gh0st-Sandbox=false`). The key
  counts only in our own app folder. Camera and Media run sandboxed: they
  read files from anywhere.
- An app the user turned Isolation off for, with their password.
- Files' root worker, while root mode is on: `gh0st-helper files-worker`
  starts it as root after the user's password (`files.md`, Root mode).
- Desktop (`X-Gh0st-Sandbox=false`), and sway and swaybg under it. The
  apps it opens on the TV run sandboxed, each in its own cgroup, with
  only the Wayland socket from the runtime folder: not sway's IPC socket,
  which runs any command (`desktop.md`). They also get Xwayland's
  `DISPLAY`. Its socket in `/tmp/.X11-unix` is open to every sandbox, so
  while the desktop runs any app can read an X11 app's keys and windows.
  A device app on the TV gets a virtual panel and keyboard bound over the
  device's own.
- Kali (`kali.md`): its tile runs `gh0st kali` in the Terminal, which asks
  sudo for the password. What runs in Kali is the user's root, in its own
  mount and PID namespaces, on the host's network.

Nothing an app says takes it out: not sudo in its `Exec`, not a key in
its desktop file. Settings > Apps shows "Built in" for ours.

## Isolation off

The apps the user took out are listed in `/etc/gh0st/unsandboxed`, one
desktop file stem a line. The list and its folder are root's alone, or
the list counts for nothing. Only `gh0st-helper isolation STEM on|off`,
behind the password, changes it, so a program of the user outside a
sandbox can't take an app out. The Store's engine drops an app's line
when it removes the app.

## Root

An app's sudo asks for the user's password, on the shell's screen, and
runs the command as root once it is typed. No app runs as root without
it: there is no passwordless sudo. Ours never do, and the user can block
any other app. In a sandbox setuid raises nothing, so pkexec and doas
fail, and `/usr/bin/sudo` is ours.

### Root access

Settings > Apps > the app > Root access. It is on for every app but
ours, sandboxed or not: the app's sudo asks for the password. Turning it
off blocks the app's sudo at once, with no password. Turning it on again
shows a warning ("It could get you hacked. You wouldn't notice
anyway."), then takes the password, as Isolation off does. Our apps have
no switch.

- The block list is `/etc/gh0st/root-blocked`, root's like the
  unsandboxed list. Only `gh0st-helper root STEM on|off` changes it, on
  behind the password. The Store's engine drops an app's line when it
  removes the app.
- In every sandbox `/usr/bin/sudo` is the gh0st binary (`gh0st sudo`). It
  reads sudo's options (`-n`, `-E`, `-u root`, `-D`, `-v`, `-l`, `-k`,
  `-s`, `VAR=value`); one for another user, or a shell with no command,
  fails. `-n` asks all the same: an app that expects no password gets the
  prompt too. Outside a sandbox it comes first on the app's PATH, and a
  leading `sudo` in the app's `Exec` is made ours.
- For a blocked app, and ours, the socket is `/dev/null` and our sudo
  fails, saying where the switch is. An app that then closes as it opens
  gets a notice that says the same.
- Otherwise our sudo sends the command, its folder, its environment and
  its stdin, stdout and stderr to `/run/gh0st-root.sock`. systemd holds it
  and starts `gh0st-helper root-run` as root for each connection.
- The helper takes UID 1000 only and names the app by the cgroup of the
  pidfd the socket gives, then refuses ours and a blocked app. The app
  never names itself.
- The helper asks the shell for the password over
  `$XDG_RUNTIME_DIR/gh0st-root-ask`, where the shell takes root alone.
  The shell asks only while the asking app is in front and the screen is
  lit and unlocked; else the sudo fails at once, unasked. A question
  waiting when the screen locks or goes dark goes the same way. It parks
  the app and asks on its own screen, naming the app and the command.
  The password goes from the shell to the helper and never through the
  app. The helper checks it with the waits
  every verb has; three wrong ones refuse the command.
- A right password holds for one run of the app (its PID namespace, that
  namespace's first process and the cgroup) until 5 minutes pass with no
  command. A new run asks again. Commands the app starts together wait
  for one answer.
- Three noes in one run (Esc, three wrong passwords, or no answer) and
  the rest of the run's sudos fail unasked. A sudo refused for the lock
  or another app in front doesn't count. One no also answers the sudos
  that waited behind it.
- The command runs as root in the app's mount, PID, network, IPC and UTS
  namespaces, and in its cgroup. It sees the app's files and keyboard, is
  frozen when the app is paused, and goes when the app goes. A hang-up of
  our sudo ends its session: TERM, then KILL 2 s later.
- sudo's environment: the terminal, locale, display and `LV_*` and
  `APPLAUNCH_*` variables stay; `-E` keeps the rest but the loader's. PATH
  is Debian's `secure_path`, HOME is `/root`, and `SUDO_USER`, `SUDO_UID`
  and `SUDO_GID` name the user.
- The top bar shows a skull while a command runs as root, and the
  switcher shows "root" beside the app.

An app the user grants Network tools may run a tool on the Network tools
list, in the Kali rootfs, with `CAP_NET_RAW` and `CAP_NET_ADMIN` and
nothing else, after the password. Anything that needs more is root, and
root stays at the Terminal.

How (`kali.md`, Network tools):

- The grant list is `/etc/gh0st/nettools`, root's like the unsandboxed
  list. Only `gh0st-helper nettools STEM on|off`, behind the password,
  changes it.
- An app asks over `/run/gh0st-nettools.sock`. systemd holds it and starts
  `gh0st-helper net-tool` as root for each connection. A sandbox without
  the grant has `/dev/null` bound over the socket.
- The helper takes UID 1000 only, names the app by the cgroup of the
  pidfd the socket gives (`SO_PEERPIDFD`), checks the grant, the list and
  the password (the same 5 minutes of grace and the same waits as every
  verb), then runs the tool.
- The tool runs as UID 1000 with the two caps ambient, the bounding set
  cut to them, `SECBIT_NOROOT` and `SECBIT_NO_SETUID_FIXUP` locked, and
  `no_new_privs`. It sees the rootfs read-only and `nosuid`, so file
  caps on Kali's binaries do nothing. It has a `/dev` of its own with
  `null`, `zero`, `random`, `urandom`, `net/tun` and `rfkill` (on a
  read-only mount, which doesn't stop a write to a device node: the
  node's owner and mode decide), a read-only `/sys` and `/proc/sys`,
  tmpfs on `/tmp` (64 MiB) and `/run` (4 MiB), the host's resolver, and
  one writable folder: its app's
  `~/.local/share/net-tools/<stem>`, at `/data`. It gets new mount, PID,
  IPC and UTS namespaces, and keeps the host's network.
- A sandbox shows an app only its own `net-tools` folder, and only with
  the grant. Another app could otherwise leave a plugin there for a tool
  to load with the two caps.
- The top bar shows a crosshair while a tool runs, so one never runs
  unseen.

## The home folder

Stock apps write anywhere in home, so it stays writable. What a program
outside a sandbox later runs or loads is locked: an app that could write
`~/.bash_profile` or `~/.local/bin/ls` would leave its sandbox the next
time the terminal starts. A path a sandbox locks must exist, or the app
could make it first, so the shell makes these at start where missing:

- `~/.profile`, `~/.bashrc`, `~/.bash_logout`: empty, which reads the same
  as none.
- `~/.bash_profile`: it sources `~/.profile`, as bash does without one.
  Skipped when `~/.bash_login` exists.
- `~/.inputrc`: `$include /etc/inputrc`.
- `~/bin`, `~/.ssh`, `~/.gnupg`, and the locked folders under `~/.config`,
  `~/.local/share`, `~/.local/state` and `~/.local/lib`.
- Our apps' data and cache folders, `gh0st-<app>`. A sandboxed app writes
  only its own.

A lock is a mount over the path, and a mount stays on its folder when a
parent is renamed. So each folder between home and a locked path,
`~/.config`, `~/.local`, `~/.local/share`, `~/.local/state` and
`~/.cache`, is bound onto itself too. A mount point can't be renamed, so
an app can't move one aside and make its own in its place. The cost: in
a sandbox, a rename from one of them to another, or to the rest of home,
fails with `EXDEV`, as across drives. `mv` and most file managers copy
instead, but GLib's Trash refuses, so a sandboxed GTK app can't trash a
file from `~/Documents`.

## Identity

Each app runs in `app-<desktop stem>` right under the shell's cgroup
(`Delegate=yes` on `gh0st.service`). `gh0st_core::ident` reads it, so the
keyring and the session name a caller by its app. Our own programs keep
what they stored or were allowed before, under their old name
`exe:/usr/bin/gh0st-<app>`.

A sandboxed app posts notices into `notify/<stem>/`, bound over the shared
notice folder. The shell names such a notice by its folder, whatever the
file says, and Enter opens only that app.

Pulse reports a pid inside the sandbox, so the shell sets
`PULSE_PROP=gh0st.app=<stem>` and `gh0st audio` parks a paused app's
streams by that.

## The session bus

Every app is UID 1000, and the session bus lets any of them ask systemd to
start a process, which would run outside every sandbox.
`/usr/share/dbus-1/session.d/gh0st.conf` refuses, for everyone:

- anything sent to `org.freedesktop.systemd1`;
- `UpdateActivationEnvironment`, which would put `LD_PRELOAD` in every
  service started after;
- `BecomeMonitor` and eavesdropping, which would show every app's messages,
  the keyring's replies too.

`systemctl --user` keeps working through systemd's private socket. So does
`systemd-run --user`, except with `--wait`, `--pipe` or `--pty`, which take
the bus. `dbus-monitor` doesn't work.

## How it starts

The shell runs `bwrap` with its own user, mount, PID and IPC namespaces and
no new user namespaces inside. The app's process group, `LV_LINUX_*` env and
shell link pass through, so pause, resume and Esc held work as before. bwrap
adds two small processes, about 0.4 MB PSS.

- No `--die-with-parent`. With it, the shell's SIGTERM kills bwrap at once
  and bwrap the app, before the app's own handler can save.
- Grants are read at each start, not from the shell's copy of the config.
- No home, no runtime folder, or no `bwrap`: the app doesn't start, rather
  than start outside its sandbox.

The switches and the security keys (the terminal command, the lock, the
Store's mirror, recent files, the clipboard, mounting drives) live in
`~/.config/gh0st/settings.json`, which a sandbox can read but not write.
Stock apps write `config.json`, so a value one writes there for these keys
is ignored. The shell moves them out of `config.json` once.

gh0st-base's postinst makes its bus policy and audio rules hold at once:
the user's session bus reads its policy again and the audio services start
over. An update run by an older engine restarts only the shell, and the
session bus doesn't see a policy folder that is new until told. `gh0st`
needs the `gh0st-base` of its own build.

## Limits

- All apps are one user. An app outside a sandbox can do what UID 1000 can,
  including moving into another app's cgroup, which the keyring then takes
  for that app.
- A sandbox keeps the user's groups. A socket a root service opens to a
  group, as Mountable's is to `users`, is open to every app.
- An app granted the network keeps the system bus: NetworkManager and BlueZ
  answer it as they answer any program of the device user.
- The kernel has no Landlock and no Yama, so nothing narrows an app outside
  a sandbox. Any program of the user outside one, the Terminal or an SSH
  session included, can `ptrace` another outside one: Settings while it
  asks for the password, say. Outside a sandbox is the user.
- `gh0st-helper` verbs that need no password (power, radios, the hotspot
  on or off, the USB keyboard, an app's keyboard, and mounting or ejecting
  a USB drive) are open to any program of the user outside a sandbox. A
  sandbox can't reach pkexec.
- A mounted USB drive is open to every app, sandboxed or not: a sandbox
  sees the host's tree, and a drive mounted while an app runs shows in it
  too. Settings > USB > Auto-mount drives off keeps new drives unmounted.
- A sandboxed stock app reads no mouse, touchscreen or gamepad of its own:
  its /dev/input holds its keyboard alone. An app that needs one gets
  Direct keyboard. SDK apps get the mouse from the shell (`docs/apps.md`).
- An app with Direct keyboard can write key events into the device's
  keyboard, and they reach whoever holds it, the shell's own screens too.
  It is as trusted as an app outside a sandbox, for input.
- An app outside a sandbox, or with Direct keyboard, reads every input
  device. A stock one there
  reads the device's keyboard itself, so while it is in front the shell
  lets go of it, and a program outside a sandbox could read those keys
  too. Every other app, and the shell's own screens, hold it.
- An app the shell pauses is stopped as a process group, then its cgroup
  is frozen, so what it started outside its group (`setsid`) stops too.
  The shell thaws it before it asks the app to close. On a host, with no
  cgroup of its own, it is only stopped.
- While Files is in root mode, any program of the device user outside a
  sandbox could drive it: root mode is as strong as sudo, behind the same
  password, and ends when Files goes behind.
- Config files of programs installed later, a `.zshrc` say, are locked only
  once they exist.
- An app that needs a microphone to start may wait forever with the
  microphone off. Recorder does.
- A bridge's folder is bound as it is at the app's start. If its service
  makes the folder again while the app runs, the app sees the old one
  until it starts again.
- A program of the user outside a sandbox can move into a granted app's
  cgroup and pass as it to the Network tools helper. The password still
  gates it, and outside a sandbox is the user anyway.
- `CAP_NET_ADMIN` reconfigures the whole network: addresses, routes, the
  firewall, any interface. A granted tool can cut Wi-Fi or reroute
  traffic. The helper puts back only what it changed itself: routes,
  addresses or firewall rules a tool sets can last until a restart.
- An app is root once the password is typed for it. The prompt names the
  command, but the app can run anything as root: replace the system, read
  every file, hide what it does.
- An app can ask in a loop. The prompt only shows while it is in front,
  and three noes end its asking for the run; Root access off ends it for
  good.
- Within a grace, a program that joins an app's cgroup and PID namespace
  passes as it. Outside a sandbox only the cgroup tells apps apart, and
  the user's programs can join it.
- An app outside a sandbox whose child runs `/usr/bin/sudo` by its path
  gets the real sudo, which has no terminal and fails, unless a sudoers
  rule lets it skip the password. Gh0st OS ships none, but a Store app
  may: the Cap apps let the `gpio` group run their programs so. pkexec and doas
  fail everywhere.

## Tests

- `sandbox.rs` unit tests: the bwrap command for each switch and lock,
  the Network tools socket hidden without the grant, the Root access one
  hidden for a blocked app, our sudo in every sandbox, and each app's
  `net-tools` folder shown to it alone.
- `gh0st_core::root`: sudo's options, the request and the answers, and
  a leading `sudo` made ours. `gh0st::root`: the grace, one no for the
  sudos that waited, and three noes ending the asking. `gh0st-shell::rootask`: root
  alone asks; the shell's guard refuses under the lock, in the dark, and
  for an app not in front.
- `gh0st_core::unsandboxed`: a list anyone but root can write counts for
  nothing. `apps.rs`: sudo in `Exec` and the old `settings.json` key take
  no app out, every app but ours has Root access, and root's list blocks
  it.
- `crates/gh0st-core/tests/sandbox_run.rs`: a real bwrap, where it and user
  namespaces work (Linux CI, the device). An app keeps Documents, new
  folders and its notices, and reaches no secret, start file, other app's
  data, process or network.
- On the device: the escapes above, each refused through a real launch;
  Camera photo and video with sound, Media, a `Terminal=true` app, the
  Settings switches, pins, I2C, SPI, GPIO and serial ports. 19 stock and
  Store apps ran plain and sandboxed under `strace -f -Z`, first screen and
  no keys, with no new failures. `crates/gh0st-core/examples/sandboxed.rs`
  runs one by hand.
