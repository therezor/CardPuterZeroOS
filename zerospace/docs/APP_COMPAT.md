# Our apps on Gh0st OS

`zerospace/tools/compat_check.py`, run on 2026-12-07 on DeskTasks (ca69430),
cardterm (ad14e27) and File Commander 1.9.2 (the built .deb). It reads the
files. It does not run the apps. Every BREAK was read by hand.

## What is different on Gh0st OS

1. **No root.** Every app runs in a sandbox as the user. sudo, pkexec and
   doas do nothing. Root is only for the user, at the Terminal or over SSH.
2. **No /root.** The user is UID 1000 with its own home. Root is locked.
3. **~/.ssh is empty** inside the sandbox.
4. **Full-screen apps** (Terminal=false) keep working: the app gets its own
   keyboard at the usual device paths, and it draws to the panel as before.
5. **Terminal apps** run in gh0st-term. An Esc tap opens its menu. The app
   gets Esc from Fn+Esc. The screen is 53x12 (Fit) or an 80x24 grid you pan
   (Magnify), not 45x10.

## DeskTasks (full-screen, C)

No BREAK. Things to check on the device:

- `voice/deskvoice.py` uses `/root/voice`, `/root/.local/bin/askclaude-stt` and
  reads `~/.ssh`. These paths do not exist for the user on Gh0st OS.
  Use `$HOME` and keep a key in `~/.config/askclaude/`.
- `pixel.c` opens `/dev/fb_lcd`, then `/dev/fb1`, then `/dev/fb0`. Read
  `LV_LINUX_FBDEV_DEVICE` first: the shell sets it to the real panel.
- It reads the keyboard at `/dev/input/cardputer-zero-internal`. That works:
  the sandbox makes that path.
- One message tells the user to `sudo apt install alsa-utils`. It will not work
  there: Gh0st ships alsa-utils.

## cardterm (terminal app, Python)

One BREAK: `cardterm_web.py` falls back to `sudo nmcli` when NetworkManager
refuses. In the sandbox that fails. Settings' Wi-Fi page is the way to join a
network on Gh0st OS, so hide the fallback when `sudo` is not usable.
No Esc or screen-size problems were found.

## File Commander 1.9.2 (full-screen, Python)

Fifteen BREAK lines, all one cause: it runs root commands with sudo.

| Feature | What breaks | Way out |
|---|---|---|
| Install a .deb (Enter on a file) | `sudo apt install ./file.deb` | ask gh0st-helper, or hand the file to the Store engine |
| USB mode | `usbmode.sh` uses sudo and system systemctl | needs a `gh0st-helper usb-mass-storage` verb |
| Reboot and power off | tries `systemctl reboot` first, then sudo | the first try works if the app keeps its network switch on |
| Web UI as root | `sudo` for protected files | Gh0st's own Files app has root mode behind a password |

The rest of it, browsing, copying, the Web UI and its server, needs no
change. Its icon and desktop file are correct.

## Not scanned

ZeroLabs, Task Commander, Ask Claude, CardTube, CardCam, PhoneMirror,
CardKeys, Retro-Zero and the off-grid apps are not in the repos this
session can reach. Run the checker on each .deb.

## Next

- Add a `gh0st-helper` verb for "install this .deb" and for USB mass storage,
  so File Commander can keep those features.
- Teach each app to read `$HOME`, `$LV_LINUX_FBDEV_DEVICE` and to skip
  sudo steps when they would fail.
