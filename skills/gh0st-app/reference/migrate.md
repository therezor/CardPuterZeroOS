# Porting an app to the rules

An app written for stock firmware often runs as root, picks devices by
number and changes the system from its install scripts. On Gh0st OS such
an app fails to start, or hurts the device. This file is the procedure to
bring one into line with `SKILL.md`. Follow it in order. An app is done
only when every check in `SKILL.md`, Before you ship, passes.

## 1. Find what breaks

Run these in the app's source and its `.deb` tree. Every hit needs a fix
from the table in step 2.

```sh
grep -rnE 'sudo|pkexec|doas|/root\b|setuid|os\.geteuid' .
grep -rnE '/dev/fb[0-9]|/dev/input/event[0-9]|tca8418|/proc/bus/input|/sys/class/input' .
grep -rnE 'EVIOCGRAB|\.grab\(\)' .
grep -rnE '^Exec=' *.desktop
grep -nE 'systemctl|pip|wget|curl|fstab|swap|mkswap|usermod|mask|/etc/' DEBIAN/*inst DEBIAN/*rm
grep -rnE '/opt/|/var/lib/|/usr/share/APPLaunch' .   # check each hit for a write
```

Then run the app once on the device with logs on (Settings > Privacy >
Logs) and read `journalctl --user -u gh0st -f`. A permission error there
names the next thing to fix.

## 2. Fix each problem

| You find | Why it fails or hurts | Fix |
|---|---|---|
| `sudo`, `pkexec` or `doas` in `Exec` or the code | No app gets root. `sudo` fails in the sandbox, so the app quits at once | Run the app as the user. Move the privileged work into a helper (step 3) |
| A root service written by `postinst` into `/etc/systemd/system`, enabled at boot | It runs all day outside any sandbox, and apt never removes it | Ship the unit in the `.deb` under `/usr/lib/systemd/system`. Use a dynamic user with only the capabilities it needs. Start it by socket, or only while the app is open |
| `postinst` makes a swap file, edits `/etc/fstab` or other files it doesn't own | It changes the whole system and fills the user's card | Remove it. Use less memory, or say in the app what it needs |
| `postinst` runs `pip install`, `wget` or `curl` | Install fails offline, downloads unchecked code as root, can break Debian's Python | Depend on Debian packages in `Depends:`, or vendor the library in the app's folder |
| `postinst` masks, stops or disables another package's service | It breaks something the user installed | Remove it. Pick a free port or a different resource |
| `postinst` adds the user to many groups | Every app the user runs gets those groups too | Add only the groups the app uses, or let a helper hold the access |
| Data under `/root`, `/opt`, `/var/lib` or the app's install folder | The app can't write there | `~/.local/share/<app>` for data, `~/.config/<app>` for settings, paths from `$HOME` |
| `/dev/fb0` or `/dev/fb1` | The number changes between boots and setups | `$LV_LINUX_FBDEV_DEVICE`, then `/dev/fb_lcd`. Size and stride from the driver |
| `/dev/input/eventN`, a search by device name, or `/proc/bus/input/devices` | In the sandbox only the app's own keyboard exists, at known paths | `$LV_LINUX_KEYBOARD_DEVICE`, then `/dev/input/cardputer-zero-internal`, then `/dev/input/by-path/platform-3f804000.i2c-event` |
| `EVIOCGRAB` or `.grab()` | It takes Esc held, Tab held and Fn+Tab from the OS: the user can't leave | Never grab |
| A long Esc or Tab press does something in the app | The OS owns both | Use other keys |
| SIGTERM ignored, or children left running | After 3 s the OS kills the whole group, and unsaved work is lost | Handle SIGTERM: save, stop children, exit |
| A loop that redraws or polls on a timer | It drains the battery and holds the SPI bus | Wait in `poll`/`select`. Redraw only on a change |
| Units or files installed but not removed | They stay after the app is gone | Ship every file in the `.deb`. `prerm` disables every unit it enabled |

## 3. Split out the privileged part

Most ports need this step. List every action that fails without root: raw
sockets, monitor mode, iptables, a USB reset, a GPIO the user's groups
don't reach. Move only those into a helper service, and keep the UI a
normal user program.

The helper:

- is started by its socket, so nothing runs until the app asks;
- runs as `DynamicUser=yes` with only the capabilities its job needs;
- has `ProtectSystem=strict`, no home, no IP access unless the job needs
  it, and the other protections in `packaging.md`;
- offers a short, fixed list of commands and checks every argument. Any
  app the user runs can reach its socket, so "run this command" is never
  one of them.

`packaging.md`, Need a privilege? Ship a helper, has the units and the
install scripts to copy.

## 4. Move to the SDK, if you can

An app that draws its own UI keeps working once steps 1 to 3 are done.
Moving it to SDK v1 gives it the Gh0st look, and the SDK takes care of
the screen, the keys, pausing and exit. A Python app keeps its logic and
replaces its drawing with `gh0st_app` pages (`starter/python`). A C or
C++ app does the same with `gh0st_app.h` or `gh0st_app.hpp`. An app on
its own engine, such as a game, stays as it is and follows the rules by
hand (`starter/plain-python`).

## 5. Test

1. `--sim` on a PC, for an SDK app: keys from stdin, frames as PNGs.
2. Install the `.deb` on the device and open the app from home.
3. Go through `SKILL.md`, Before you ship. Every box must pass.
4. Remove the app with `sudo apt remove` and check nothing is left:
   `systemctl list-unit-files | grep <app>`, `ls /etc/systemd/system`.
