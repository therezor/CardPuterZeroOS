<div align="center">

# 👻 Gh0st OS

**A lean, private OS for the M5Stack CardputerZero.**
Faster than stock, private by default, and every CardputerZero app still runs.

[⬇️ Download v0.5.2 beta](https://github.com/therezor/CardPuterZeroOS/releases/tag/v0.5.2) ·
[⚡ Flash in 5 minutes](#-flash-it) ·
[🧪 Tester notes](docs/beta.md) ·
[📝 Changelog](CHANGELOG.md)

<img src="docs/screenshots/home.png" width="640" alt="The Gh0st OS home screen on a CardputerZero">

</div>

## ✨ What you get

<img src="docs/screenshots/lock.png" width="400" alt="The lock screen over the Aurora wallpaper"> <img src="docs/screenshots/switcher.png" width="400" alt="The app switcher">

🎨 **A look made for 320x170.** Small text is Terminus, a pixel font that stays
sharp on the panel. Icons sit on coloured tiles, and each action sits right
above the key that runs it. Pick a wallpaper (Aurora, Contour or your own
photo) and a palette: Mint, Nord, Paper, Catppuccin, Dracula, Gruvbox, Rosé
Pine, Solarized, Tokyo Night, or [your own](docs/design.md#custom-colour-schemes).

🔀 **Jump between apps.** Fn+K pauses the app in front and shows every open
app with the memory it uses. Go back to one where you left it, or close it.

🔍 **Find any app in a keystroke.** Press S and type. Pin favourites with P.
Group apps in folders. Show home as a grid, a list or a row.

🔒 **A real lock screen.** Your password, the time large over your wallpaper,
and how many notifications wait, but never what they say. Keys pressed in a
pocket can't unlock it, because it takes Tab and then Enter.

🛍️ **A better Store.** The same CardputerZero apps as M5's Store, from a
signed mirror of its catalog. Browse by category, search, and install,
update or remove with real progress. It sends no account and no device ID.

📷 **A new Camera.** Photos and video with zoom, exposure, a grid, a timer and
a shutter sound, on the CardputerZero's camera.

📁 **Files.** One pane with two sides, archives that open as folders, and
SFTP, FTP and WebDAV servers with their passwords in the keyring. Enter opens
a file in the app for its type; O offers the others.

📝 **Text.** A code and text editor that opens files of any size, colours
the common languages, finds and replaces, holds four files at once, and
brings back unsaved edits after a crash.

🖼️ **Media.** Pictures, video and music in one app. Music plays on behind
other apps, with Pause and Next in its notification.

🎧 **Bluetooth audio.** Pair headphones and speakers in Settings. They
connect again when Bluetooth comes back on.

⌨️ **Keyboard.** The CardputerZero as a keyboard, mouse and media remote for
a computer or phone, over Bluetooth or a USB cable.

🔑 **Keyring.** Passwords for servers and apps, locked with your login
password. An app asks before it reads one.

🛡️ **Apps kept apart.** Every app runs in a sandbox of its own. It can't
read your SSH keys or passwords, change what your terminal runs, or see
other apps. Take its network, camera or microphone away in Settings, app
by app.

📋 **Apps that work together.** Copy and paste between apps, open any file
in its app, and a file chooser for apps that ask for one. Apps that use the
standard desktop portal get it too.

🔊 **System sounds.** Soft ticks and chimes as you move, choose and unlock.
Settings turns them off.

⚙️ **Settings, a terminal and Updates, built in.** Wi-Fi, a Wi-Fi hotspot with
a QR code, Bluetooth, display, sound, look, time zone, SSH and logs, all from
the keyboard. The terminal has tabs, zoom and searchable history.

🔄 **Updates over the air.** The device checks once a day, tells you what it
found, and installs only when you say so. Your files and settings stay.

🧩 **Your apps keep working.** CardputerZero apps install and launch the way
they always have. Hold Esc to close one that hangs.

<img src="docs/screenshots/settings.png" width="400" alt="Settings: the network, camera and microphone switches for one app"> <img src="docs/screenshots/store.png" width="400" alt="The Store">

<img src="docs/screenshots/camera.png" width="400" alt="The Camera app"> <img src="docs/screenshots/paper.png" width="400" alt="Home in the Paper palette">

## 📊 Compared with stock

Measured on a CardputerZero. Stock is the M5Stack image with APPLaunch 0.6.105.

| | Stock | Gh0st OS |
|---|---|---|
| 🧠 Launcher memory | ❌ 9.6 MB | ✅ 2.1 MB |
| 💤 Launcher CPU, one idle minute | ❌ 5,430 ms | ✅ 0 to 10 ms |
| ⏰ Launcher wakeups, one idle minute | ❌ 35,026 | ✅ 12 to 24 |
| 🧵 Launcher threads | ❌ 14 | ✅ 1 |
| 🖥️ Full-screen redraws | ❌ 40 fps, tearing | ✅ 50.8 fps, no tearing |
| 💾 RAM used at idle | ❌ 216 MB, plus 93 MB in swap | ✅ About 140 MB, no swap |
| 🔋 Battery current, screen off | ❌ 305 mA, no saver | ✅ 212 mA with USB power saving |
| 🛡️ Apps | ❌ Each can read every file and every other app | ✅ Each in a sandbox; network, camera and mic per app |
| 🔐 SSH | ❌ On by default | ✅ Off until you turn it on |
| 📝 Logs | ❌ Kept on the SD card | ✅ Off until you turn them on |
| 📡 Name on the network | ❌ Announced over mDNS, sent when joining | ✅ Not announced, not sent |
| 🔄 Updates | ❌ Checks run on timers | ✅ Once a day, asks before it installs |
| 🧩 CardputerZero apps | ✅ Yes | ✅ Yes |

The sources for each number are in [docs/hardware-facts.md](docs/hardware-facts.md).

## ⚡ Flash it

**Hardware:** You need a CardputerZero and a genuine microSD card of 8 GB or more.

**Software:** You need either [Raspberry Pi Imager](https://www.raspberrypi.com/software/) 2.0.2 or later, or [Rufus](https://rufus.ie/).

Flashing erases all data on the microSD card.

1. ⬇️ Go to the [Releases page](https://github.com/therezor/CardPuterZeroOS/releases) and download the latest release file named `gh0st-release-DATE.img.xz`.
2. 🔥 Open your preferred flashing tool:
   - **Raspberry Pi Imager:** Select **Raspberry Pi Zero 2 W** as the device, choose **Use custom** as the OS, and select the `.img.xz` file. Don't unpack it.
   - **Rufus:** Select your microSD card, choose the `.img.xz` file, and start the flashing process using the recommended settings.
3. 💳 Make sure the correct microSD card is selected. Both tools will erase its contents.
4. 🚫 In Raspberry Pi Imager, when prompted for OS customisation, select **No**. Setup on the device does that job.
5. ✍️ Write the image and wait for the process to complete.
6. 🔌 Put the card in the CardputerZero and power it on.

Setup starts within about 15 seconds. It teaches the keys in nine short
lessons (6 skips them), then asks for your country, time zone, privacy
choices, Wi-Fi, account and look. The full walk-through, checksums and known
issues are in the [tester notes](docs/beta.md).

## ⌨️ Keys

| Key | Does |
|---|---|
| Enter / Esc | Open / back |
| 4 to 8 | The action named above the key. 8 opens the menu |
| F, Z, X, C or the Fn arrows | Move |
| S | Search |
| Fn+H | Help for the screen in front |
| Fn+K | Switch apps |
| Hold Esc | Close the app in front |
| Hold Tab | Lock |
| Tab, then Enter | Unlock |

The brightness, volume, mute and screenshot keys work everywhere, over apps
too.

## 🚧 Status

**v0.5.2 is a beta.** It runs every day on our test device, but it can
still break, and the SDK can still change. To report a bug,
open an issue with the Build from Settings > About. The
[tester notes](docs/beta.md) list what else to include.

## 🛠️ For developers

Gh0st OS is Debian 13, built from pinned inputs in a container
([docs/image-build.md](docs/image-build.md)). The shell, Settings, the
terminal, the Store app, Updates, Camera, Files, Text, Media, Keyboard and
Keyring are Rust. Each is a static binary of 1 to 2 MB with its fonts and
icons built in, and each runs one thread with one `poll` loop. Camera and
Media decode in small C++ helpers, so a bad file can't take the app down.

```sh
cargo test --workspace
cargo build --release --target aarch64-unknown-linux-musl   # static, no cross compiler
cargo run -p gh0st -- shell --sim DIR                       # the shell on any host
GH0ST_HOST=<user>@<device> scripts/deploy.sh                # install on a device
```

Under `--sim`, keys come from a script on stdin and frames land in DIR as
PNGs. The screenshots above come from the simulator, home with a real
device's apps.

- 📘 [docs/sdk.md](docs/sdk.md): write an app with the Gh0st SDK.
- 🎨 [docs/design.md](docs/design.md): the design system.
- 📦 [docs/apps.md](docs/apps.md): what the shell gives any app.
- 🔄 [docs/updates.md](docs/updates.md): the update engine and the apt repo.
- 🖥️ [docs/panel-driver.md](docs/panel-driver.md): how a frame reaches the panel.
- 🤝 [CONTRIBUTING.md](CONTRIBUTING.md): send a pull request (to `dev`).

## 📜 Licenses

The Rust code is MIT, see [LICENSE](LICENSE). The panel driver is GPL-2.0,
from M5Stack and Noralf Trønnes. Inter, JetBrains Mono and Terminus are under
the SIL Open Font License, and the Lucide icons under ISC. The mark is the
Tabler "components" icon, MIT.
