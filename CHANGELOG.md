# Changelog

## Unreleased

- 🌐 **Browser.** The web as on a computer: see the whole page, press 7 to
  read close up and 5 to go back. The arrows or a mouse move the pointer,
  and Enter opens a field across the screen to type in. It has tabs, private
  tabs, bookmarks, downloads and a reader, blocks ads, and keeps passwords in
  the keyring. Big sites are slow to load, and Lite helps with those.
- 📷 **Camera reads QR codes.** Press `q`, or pick Scan QR code in its menu.
  A Wi-Fi code opens Settings, which shows the network and asks before it
  joins. A network out of range can be saved for later. A web link opens in
  the Browser.
- 🔌 **Starts with a Grove module plugged in.** The Grove port stays off the
  keyboard's bus while the device starts. If the keyboard is still missing,
  the screen says so instead of the endless start animation.
- ↕️ **Home's grid pages slide up and down**, as its scrollbar does. Left and
  Right go tile by tile, on to the next row and then the next page. Thanks to
  [@jmas](https://github.com/jmas).
- 🎬 **A playing video has the screen to itself.** The buttons, the time and
  the seek bar go 3 seconds after the last key, and any key brings them
  back. Hide controls in the menu has 3, 5 or 10 seconds, or Never. Thanks to
  [@jose1711](https://github.com/jose1711).
- 🕹️ **Fuse ZX Spectrum installs from the Store.** Debian's non-free packages
  are now there for apps that need them. Thanks to
  [@markjhealey](https://github.com/markjhealey) and
  [@jmas](https://github.com/jmas).
- 📡 **Phones and computers can join a WPA3 hotspot.** They said the password
  was wrong. WPA2/WPA3 now offers both, not WPA2 alone, and the device uses
  WPA3 on home networks that have both. Thanks to
  [@jose1711](https://github.com/jose1711).
- 🎬 **Films play smoothly in Media.** Many 720p files said "Too heavy to play
  smoothly here". The video chip now decodes them, on less battery. Thanks to
  [@jose1711](https://github.com/jose1711).
- 😀 **Emoji show in colour** in messages, names, notifications and Text, flags
  and skin tones too. They were empty boxes before. Thanks to
  [@jmas](https://github.com/jmas).

## v0.7.2 beta

- 🔑 **Apps can use root, with your password.** When an app runs `sudo`, you
  see the command and type your password once. It lasts until the app
  closes. Settings > Apps > the app > Root access has Ask once, Never and
  Always.
- ◀️ **Left and Right turn the page** at the end of a row in the home grid,
  and stay on the same row. Up and Down change rows. Thanks to
  [@jmas](https://github.com/jmas).
- 💬 **Long messages show in full.** The selected notification grows to fit
  its text, up to 1000 characters, and Up and Down scroll one longer than
  the screen. Pop-up messages wrap to three lines, stay longer, and roll on
  to show the rest. Thanks to [@DavisW9](https://github.com/DavisW9).
- 🔌 **5 V for modules.** Settings > ExtPort switches it on for the EXT
  header and the Grove port, as on stock. Both are off after a restart.
  Grove mode there sets the Grove port to UART or I2C.
- ⌨️ **Keyboard pairs and stays connected over Bluetooth** with Wi-Fi on.
  Restart the device once after the update. Thanks to
  [@GiorgioAresu](https://github.com/GiorgioAresu) and
  [@nikeon6](https://github.com/nikeon6).
- ⌨️ **A phone that connects but gets no keys or mouse** now gets them by
  itself, most often within 15 seconds. Leave Keyboard open.
- 📋 **Enter lists every choice** on a row with ‹ ›, in Settings, home's
  menu and the apps. A digit picks one. Left and Right still step.
- 🏠 **Home shows every app.** It stopped at 128 before.
- 🛍️ **The Store in China** reads its list, pictures and apps from M5's
  server there.
- 📶 No Wi-Fi icon while Wi-Fi is off.
- 🐛 Fixes: a new app shows on home without a restart. Keyboard sits right
  before Keyboard Guide. A tool that changes the shell's settings can make
  it read them again ([how](docs/apps.md)). Thanks to
  [@josedamianm](https://github.com/josedamianm).

## v0.7.1 beta

- 🗂️ **Sort home** by Default, Name or Installed, from home's menu or
  Settings > Appearance. Pins stay first. Thanks to
  [@DavisW9](https://github.com/DavisW9).
- 🧩 **Skills for app developers.** Three drop-in skills teach an AI
  assistant to make, fix and check apps that run on M5's system and on
  Gh0st OS. Download `gh0st-app-skills.zip` from the release; the
  [guide](skills/README.md) shows how to set them up.
- 🔤 **Stock's fonts** are in the image, so Store apps that need them,
  such as ZeroPower's Battery screen, open.
- 📺 On the TV, X11 apps such as VLC open with their full window.
- 🐛 Fixes: a Store install no longer fails after M5 publishes a new
  version of the app. "Restart to finish updating" goes away after the
  restart. A service that a Store app installs starts, as on Debian.

## v0.7.0 beta

- ⚠️ **Fn+Tab switches apps now.** Fn+K is Home, as its keycap says, in
  every app. On the TV, Desktop's keys toggle on Fn+Enter.
- 🐉 **Kali Linux beside Gh0st.** In the Terminal, `gh0st kali install`
  fetches it, and its tile opens a root shell. It costs disk only. An app
  can ask for Network tools such as nmap and tcpdump; you allow it in
  Settings > Apps, with your password.
- 🎵 **Media keys.** A headset's buttons and Fn+Q, W and E play, pause and
  skip, with the screen dark too. The lock screen shows what plays;
  Settings > Privacy hides it. Thanks to [@jmas](https://github.com/jmas).
- 📷 **USB webcams** in Camera. Thanks to [@jmas](https://github.com/jmas).
- 📸 **libcamera 0.8**, as on M5's firmware, so Store camera apps made
  for it install. A Store app that still needs libcamera 0.7 keeps the
  old Camera until you remove it.
- ✏️ **A caret in every text field.** Fn+Z and Fn+C move it. A long name
  on the selected row slides once to show its end.
- 🎮 A Bluetooth gamepad with no name shows as a gamepad. Thanks to
  [@jmas](https://github.com/jmas).
- 📶 Wi-Fi finds channels 12 and 13 where your country allows them.
  Thanks to [@bdevloed](https://github.com/bdevloed).
- 📂 The file chooser is a dialog: Cancel on 5, and one Esc leaves it.
- 👻 The Gh0st mark shows from the moment you power on.
- 🧑‍💻 For developers: Fn+Tab is the OS's, and Home reaches your app.
  Caret keys return `Edit::Moved`. Apps can run Kali's network tools. The
  [SDK changelog](crates/gh0st-app/CHANGELOG.md) has it all.
- 🐛 Fixes: a quick tap of Fn or Shift is no longer lost (thanks
  [@UiharuKazari2008](https://github.com/UiharuKazari2008)). The update
  count moves while it installs, logs read without sudo, and Bluetooth
  stays off after a power off (thanks
  [@olliemaller](https://github.com/olliemaller)). Media plays damaged
  songs, and Fn alone wakes a dark screen. Updates no longer swap a Store
  app, such as 2048, for a Debian package of the same name.

## v0.6.0 beta

- 🖱️ **Mouse.** Plug in a USB mouse. Click, drag and scroll anywhere.
  The right button opens the menu, and the arrow in the top bar goes
  back.
- 💾 **USB drives.** Plug in a stick and it shows in Files. Eject it
  there before you pull it out. Settings > USB turns auto-mount off.
- 📺 **A desktop on your TV.** Plug in HDMI and open Desktop. Windows
  tile, and your device apps run on the TV too. It uses no memory until
  you open it. It is a work in progress, so expect rough edges.
- 📶 **Share Wi-Fi with a QR code.** Settings shows one for a saved
  network, after your password. Thanks to
  [@DavisW9](https://github.com/DavisW9).
- 👻 **A new boot screen**, and home is ready about 5 seconds sooner.
  Thanks to [@DavisW9](https://github.com/DavisW9), who built the boot
  animation.
- 📂 Put an app in a folder from home's menu (O).
- 🛍️ The Store lists every app in M5's catalog, read straight from M5, so
  new versions show at once.
- 🔐 **No app gets root.** Apps that ask for it, which v0.5.1 let run,
  now fail. Turning an app's Isolation off takes your password. Apps are
  kept apart more strictly. Thanks to
  [@Zhaolin-Yu](https://github.com/Zhaolin-Yu) for the security report.
- 🔋 Updates install only with 30% battery or the charger.
- 🧑‍💻 For developers: SDK v1, for apps in Rust, C, C++ and Python, and
  a guide to building one ([skills/gh0st-app](skills/gh0st-app)).
- 🐛 Fixes: the screen is fully dark when it turns off, and the LoRa Cap
  works in its apps.

## v0.5.2 beta

- 📂 **Folders on home.** Put apps in a folder in Settings > Apps >
  Folder. A folder shows its apps' pictures. Enter opens it, and Esc takes
  you back. Find in a folder looks only inside it. Thanks to
  [@maxrenke](https://github.com/maxrenke), who built folders in their
  first pull request.
- 📌 **Pin folders too.** P pins what is selected, an app or a folder. A
  pin puts it first where it sits, on home or inside its folder.
- 🐛 Fixes: apps like Mountable can reach what they share with you again.

## v0.5.1 beta

- 🔐 **Apps that need root open again.** RaspyJack and apps like it ask
  for your password on Gh0st's own screen. Or let one run as root without
  asking, as on stock firmware: the Store asks when you install it, and
  Settings > Apps can take it back.
- 💻 **Terminal.** Tap Esc for its menu, and select text to copy with
  Fn+V. Programs that draw their own screen, like Clawputer, no longer
  flicker.
- 🧰 The tools stock apps expect are there: gpg, amixer, aplay, zstd, xz
  and bzip2.
- 🐛 Fixes: an app that adds a broken update source no longer stops your
  updates.

## v0.5.0 beta

- 🎧 **Bluetooth headphones and speakers.** Pair them in Settings and play
  through them. They connect again when Bluetooth comes back on.
- 🏠 **Row, a new home layout.** One large app in the middle with its
  neighbours either side, like the stock launcher. Apps with their own
  picture fill their card.
- 🔌 **The side switch shuts down properly.** The screen says it is
  shutting down, and nothing is lost. Hold Esc on home to restart.
- 🔒 Hold Tab to lock over an app too. The lock screen slides away as you
  unlock.
- 📁 Files can open protected folders after you type your password.
- 🛍️ Every app in the Store installs.
- 🧪 Try what comes next: Settings > System > Updates > Channel > Edge.
- 🐛 Fixes: Bluetooth stays off after a restart, notices over apps no
  longer flicker, and network apps from the Store find the Ethernet port.

## v0.4.0 beta

- 🛡️ **Apps kept apart.** Every app runs in a sandbox of its own. It can't
  read your SSH keys or passwords, change what your terminal runs, or see
  other apps.
- 🎚️ **Network, camera and microphone per app.** Turn any of them off for
  an app in Settings > Apps.
- 🛍️ The Store marks apps that need full access to your device, and asks
  before it installs one.
- 📷 **Film looks** for photos in Camera, and a shutter that answers while
  the last photo saves.
- 🔔 The switcher shows a bell when notifications wait.
- 🌍 Setup and Settings find your country as you type its name.
- 🐛 Fixes: Camera and video use less memory, the first sound after the
  screen wakes plays whole, an app that pauses late comes back, and
  Settings shows whether logs are really kept.

## v0.3.0 alpha

- 📁 **Files.** Browse the card, open zip files like folders, and connect to
  your servers. Any file opens in the right app.
- 📝 **Text.** A simple editor for notes and code. It opens files of any size
  and brings back unsaved changes after a crash.
- 🖼️ **Media.** Photos, videos and music in one app. Music keeps playing while
  you use other apps.
- ⌨️ **Keyboard.** Use the CardputerZero as a keyboard, mouse and remote for
  your computer or phone.
- 🔑 **Keyring.** Keeps your passwords safe. Apps ask before they read one.
- 📋 **Copy and paste** between apps. Locking clears what you copied.
- 🔊 **Sounds.** Soft clicks as you move and choose, and a shutter sound in
  Camera. Turn them off in Settings.
- 🌐 **Network details** in Settings, updated as soon as a connection changes.
- 🔁 Files and Media replace M5's Files and Music apps.
- 🐛 Many fixes, including a way past the lock screen.

Known issue: after some hours, a photo can fail to save. Restart the device.

## v0.2.0 alpha

- 🎨 A new look with sharper text and actions shown above their keys.
- 🖼️ Wallpapers, including your own photos.
- 🔒 A lock screen with the time and your notifications count.
- 🛍️ A better Store with categories, search and install progress.
- 📷 Our own Camera, with photos and 1080p video.
- 🧰 Command-line tools for the pins and the Grove port.

## v0.1.0

The first release.
