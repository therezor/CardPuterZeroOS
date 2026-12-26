# Hardware facts

Measured on the device unless marked.

## The board

From M5's documentation and device tree (Sources, below), not measured.

| Part | Detail |
|---|---|
| SoC | Raspberry Pi CM0 Lite: RP3A0 (BCM2710A1), 4x Cortex-A53 at 1.0 GHz |
| RAM | 512 MB LPDDR2, shared with the VideoCore GPU |
| Storage | microSD only, no eMMC |
| Panel | ST7789V3 320x170 RGB565 on SPI0 CS0, DC on GPIO25, TE on GPIO5, backlight PWM on M5IOE1 |
| Keyboard | TCA8418 at 0x34 on I2C1, IRQ on GPIO27 |
| Audio | ES8389 codec at 0x10 (I2S), AW8737A amplifier (enable GPIO24), headphone detect GPIO17 |
| Power | BQ27220 fuel gauge at 0x55, side switch on GPIO6, cut by an M5IOE1 timer, no suspend to RAM |
| IO expander | M5IOE1 at 0x4F: panel reset, backlight, keyboard and hub reset, Grove and HAT 5 V, mic mode |
| Other on I2C1 | BMI270 at 0x68, BMM150 (some units), RX8130CE RTC at 0x32 |
| Radios | CYW43439 Wi-Fi, 2.4 GHz only (SDIO, `brcmfmac`), Bluetooth over UART |
| USB | `dwc2`, then a GL852G hub: SR9900A Ethernet, USB-A, USB-C, HAT. A switch picks host or device |
| Camera | IMX219 on CSI, through unicam and libcamera. Not on the Lite |
| HDMI | VC4 KMS (`vc4-kms-v3d`) |
| SPI0 for Caps | CS1 on GPIO7 (`spidev0.1`, the Cap CC1101's radio). CS2 on GPIO22 through M5's `gpio-forwarder` (`spidev0.2`, the Cap CC1101's ST25R3916 NFC chip), only once an app loads `spi0-spidev2-gpio22-overlay` with `dtoverlay` |

## Measured

- Debian 13 trixie, kernel `6.18.39+rpt-rpi-v8`, 352 MB RAM visible to Linux
  at `gpu_mem=128`, 414 MB at `gpu_mem=64`.
- Bluetooth attaches in the kernel: `hci_uart_bcm` on `serial0` from the device
  tree finds the CYW4343A2. No `hciuart` or `pi-bluetooth`.
- The kernel has ext4 and the SD host drivers built in, and `CONFIG_LSM` is
  empty: root mounts without an initramfs, and no AppArmor.
- CPU features: `fp asimd evtstrm crc32 cpuid`. No `aes` or `sha2`: building
  with `target-cpu=cortex-a53` alone gives SIGILL, hence
  `-C target-feature=-aes,-sha2` in `.cargo/config.toml`.
- Panel: `/dev/fb_lcd` -> `fb0`, `panel-mipi-dbid`, 16 bpp, 320x170, stride
  640, group `video`. DRM card1 is `cardputer-zero-internal` (SPI).
- Keyboard: `tca8418c` at `/dev/input/by-path/platform-3f804000.i2c-event`.
  The sym map file exists. Fn sends 389 (`KEY_DVD`) and Sym 383 (`KEY_CD`),
  not `KEY_FN`. The kernel driver applies their layers itself: Fn+F/Z/X/C
  arrive as Up/Left/Down/Right, Fn+K as Home (102), Fn+H as Help (138),
  Fn+J as SysRq, Fn+A/S/D as mute and volume, Fn+U/I as brightness.
  Ctrl 29, Alt 56.
- The driver's layers are in the device tree (`tca8418@34`: `linux,keymap`,
  `keymap1` for Sym, `keymap2` for Fn). Fn changes every key but R, T, Y, G,
  V, Space, Enter, Tab, Esc and the modifiers: Fn+Q/W/E media keys,
  Fn+U/I brightness, Fn+J SysRq, Fn+L/M PgUp/PgDn, Fn+N End, Fn+B Insert,
  Fn+1..0 F1 to F10, Fn+O/P F11/F12, Fn+Bksp Delete.
- Fn+Esc keeps the Esc code: with Fn held, the reader sees Fn (389) down,
  Esc down, Esc up, Fn up. Plain Esc comes alone. Measured with a raw evdev
  read.
- Shift, Fn and Sym latch in the driver (`tca8418_fsm.c`). Tapped, the next
  key press takes the layer, and the modifier comes up right after that
  press: Fn down, Esc down, Fn up, Esc up. A second key in a fast rollover
  comes plain. A key pressed while one is held makes it a plain hold, so a
  fast chord leaves nothing latched. Tapped twice within 300 ms, it stays
  down until tapped again; no Caps Lock code comes.
- `os/kernel/m5-patches/tca8418-oneshot-release.patch` makes them so. Stock
  kept a tap down until every other key was up. A chord let go within
  300 ms latched the modifier for the next key, so a fast Fn+Tab turned
  the next Fn+Tab into a plain Tab.
- Ctrl is one-shot in the driver too: tapped, it stays down until the next
  key comes up, so Ctrl then C reads as Ctrl+C. Alt is a plain key.
- Fn then Alt reads as Alt with Fn held, and the next key comes plain: the
  Keyboard app's latch. Fn+Tab and Fn+Enter read as Tab and Enter with Fn
  held, and so do Fn+G and Fn+Y. Fn+J is SysRq. Sym then A reads as code 79
  (`;`).
- Fn+Q, W and E send 164 (play or pause), 165 (previous) and 163 (next).
  The shell sends them to the player that shows, through `gh0st session`,
  and reads a headset's consumer keys from its own evdev node too.
- The only side button is power/boot. It sends no key event.
- The side switch to Slave drops the hub (Ethernet, USB-A, the other USB-C)
  and every USB drive on it; back on Host the hub and the Ethernet chip come back in about 2 s. The
  chip (CoreChips `0fe6:9900`) has no address of its own and takes a random
  one at every plug. Its `enx` name followed it, and NetworkManager's stable
  wired address mixes in the name, so every plug got a new IP. The image
  names it `eth0` (`50-gh0st-lan.link`), stock's name, which stock apps
  look for: the address and the lease now stay the same across plugs and
  boots.
- First boot of the Gh0st OS image (kernel `6.18.60+rpt-rpi-v8`, stock
  firmware), read off the card: userspace in 6.5 s, 9.3 s in all.
  vc4 takes DRM minor 0, the panel minor 1 at 8.5 s; `fb_load` waits for
  `/dev/dri/card1` and shows the logo at 9.0 s. The keyboard, battery,
  Wi-Fi (BCM43439) and Bluetooth (CYW4343A2) all probe. The RTC
  (`rtc-ds1307` at 1-0032) logs "oscillator failed": it had no time to keep.
  The panel logs one "Timeout waiting for TE signal" before the logo.
- The data partition grown from 256 MiB to a 64 GB card with 1 KiB blocks
  came up with corrupt group descriptors (group 4128) and `/home` would not
  mount. The image makes it with 4 KiB blocks. The cause
  was the card, not the block size: see "A fake card" below. Group 4128 sits
  about 32 GiB into p3, past the card's real capacity.
- **A fake card**. The 64 GB test card, sold as Sony,
  reports manfid 0x05, OEM 0x000c, name "asdfg", serial 0x12, made 07/2025.
  On it, ext4's backup superblocks read back right up to 18 GiB and as
  garbage at 33 GiB and 46 GiB, so its real capacity is between them. Data
  past that stays readable only while it is in the page cache: under memory
  pressure, the home folder (inode table at 55 GiB) came back as random bytes,
  "Inode checksum does not match", and every login failed. With root and
  `/home` on one partition, system files can land there too.
- Panel timing: ST7789V on SPI0 CS0. `spi-max-frequency` is 60 MHz, but the
  400 MHz core clock divides to 50 MHz, so a full frame takes about 17.4 ms.
  The panel refreshes at 60.5 Hz by default (TE period 16.5 ms). With
  FRCTRL2 0x15 it measures 50.6 Hz (19.76 ms). TE is high for 0.58 ms of each
  period (blanking).
- TE is wired to GPIO5 (M5's overlay has the line commented out). With
  TEON sent it pulses once per refresh.
- The dev device runs the official 2026-09-29 image, drivers from
  m5stack-linux-dtoverlays `7551854` (`/etc/cardputerzero-dtoverlays.commit`).
  Its M5 panel module is the newest M5 version: the sysfs reset is in, and
  there is no TE code (M5 turned TE off on 2026-09-23 "until timing is
  verified"). That file is unchanged through `a3fd3e8` (2026-11-19), which the
  official 2026-11-19 image and Gh0st OS build from. Our driver started from it.
- The init file sets MADCTL 0xA0 (MV|MY): the panel refreshes across the
  landscape rows. gh0st's driver (`os/kernel/panel-mipi-dbi-m`) sends along
  the scan lines with MADCTL 0x90 and runs the panel at 50.6 Hz.
  0x40 is upside down, 0x80 still tears, 0x90 tears least. Those MADCTL tests
  ran while the TE wait was broken (see Frame pacing), so redo them.
- Backlight: `/sys/class/backlight/backlight`, max 100, group `video` writable.
  Stock leaves it at 0 after its idle timeout, so the shell must turn it on.
  The driver is `m5stack,pwm-backlight` on M5IOE1's pwm-3 (registers 0x21
  and 0x22, 20 kHz, 50 us period, levels 0 to 50000 ns in steps of 500). Its
  supply is a `regulator-fixed` with no GPIO, so `bl_power` cuts nothing.
  M5's driver stops the PWM at 0 because the node has a `power-supply`, and
  a stopped PWM leaves the LED at full: battery current 385 mA at 0, 381 mA
  at 90, 336 mA at 1. Level 1 (1% duty) still glows in a dark room. The PWM
  running at 0% duty is dark, about 7 mA under level 1. Our build of the
  driver (`os/kernel/m5-patches`) keeps the PWM running at 0, at shutdown
  and in suspend, and reports module version `gh0st-dark`. Dark writes 0
  with that driver, 1 with M5's, and a black frame either way.
- Battery: `bq27220-0`, `type=Battery`, with no interrupt in the device tree.
  The kernel polls it every 360 s (`poll_interval`). Nothing tells the kernel
  about the charger: no expander input, USB event or log line follows the
  cable. Reads of `status` follow plug and unplug, and a read makes the driver
  send a `change` uevent when something moved. On stock, `wf-panel-pi` (the
  HDMI desktop's panel) reads it every 5 s, so most uevents come from that.
  The delay from the cable to `status` is not timed.
  gh0st reads it every 2 s while a bar is lit. With the screen dark and
  nothing reading it, the gauge's own poll still sent a `change` uevent
  5 min 14 s in. The shell watches uevents in the dark too; its
  low-battery countdown firing from one is not yet seen on the device.
- LEDs: `ext_5v_out`, `grove_5v_out`, `ext_usb_gpio_fun`, `grove_fun`. All
  are 0 at boot, and the `gpio` group writes them. Written 1, they read
  back 255, whatever `max_brightness` (1) says.
- `grove_fun` picks what the Grove port carries: 0 is the UART, 1 joins it
  to I2C1, the keyboard's and the battery gauge's own bus. A unit that gains
  or loses 5 V there can hold the bus, so the port goes back to the UART
  before its power switches (`gh0st_core::ports`).
- `grove_fun` is GPIO4. At power on its own pull-up beats the board's
  pull-down and it reads high, I2C, until the LED driver loads after the
  expander. A restart keeps the driver's setting, so it reads low then.
  `gpio=4=op,dl` in config.txt drives it low before the kernel.
- If the bus is held as the keyboard's driver probes, M5's driver gives up
  at its first read and the kernel never tries again: no keyboard for that
  boot. Our build tries for 2 s (`os/kernel/m5-patches`).
- `wpctl`, `pw-play`, `aplay`, `bluetoothctl`, `nmcli`, `timedatectl`,
  `gpioset` are installed. `fb_load.service` has exited by the time the
  launcher runs. LightDM and labwc run too (HDMI desktop).

## The power switch

- Sliding the side switch off pulls GPIO6 low. The switch does not cut
  power itself: the M5IOE1 does, once the time since the flip passes its
  OFF_TIME register (0xB2, milliseconds, 16-bit little-endian, 2000 at
  every power on). Linux cannot hold power past it.
- The chip compares with the register as it is now. A write does not
  restart the count: 3000 written every second cut at 3.3 s. 65535 written
  at the flip held power, and 1000 written 9 s later cut it within 50 ms.
- M5's `powerfail_suo` ran SysRq U (read-only, no sync) 500 ms after the
  flip and turned the backlight off; the timer cut at about 2.4 s. Its last
  step, M5IOE1 pin 11 ("disabled"), does not cut power.
- `gh0st-power` (`os/kernel/gh0st-power`) replaces it. At the flip it writes
  65535 and starts a poweroff; at the end of that poweroff it writes 1000.
  A full shutdown with Wi-Fi and the shell running took 3.3 s from the flip
  to the journal's end.
- A poweroff with the switch on halts with the power on, as before. The
  power off moved to the switch alone.

## Keyring and isolation (kernel `6.18.60+rpt-rpi-v8`)

- The shell's environment has `XDG_RUNTIME_DIR=/run/user/1000` and
  `DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus`; apps inherit it.
- dbus-daemon 1.16.2 gives `ProcessFD` in `GetConnectionCredentials`.
- `/sys/kernel/security/lsm` lists `capability` only: no Landlock, no Yama
  (`/proc/sys/kernel/yama` is missing). The shell and the keyring make
  themselves non-dumpable instead.
- `CONFIG_PSI=y` with `CONFIG_PSI_DEFAULT_DISABLED=y`: no
  `/proc/pressure/memory` until `psi=1` is on the command line. The stock
  line has `cgroup_disable=memory`, so memcg events are out too. With
  `psi=1` the file is mode 0666, and UID 1000 sets triggers with a 2 s
  window. An awk filling 380 MB (206 MB of swap there) stalled tasks for
  533 ms, and `gh0st session` sent `LowMemoryWarning 255` once.
- `user.max_user_namespaces` is 1494. `unshare -Ur` and `unshare -Urm` work
  as UID 1000; inside, `/dev/fb_lcd` and `/dev/input` open and a tmpfs
  mounts.
- `gh0st.service` runs in `user@1000.service/app.slice/gh0st.service`.
  With `Delegate=yes` the shell makes `app-<stem>` there and moves an app
  in before exec; the freezer works on it, and an app with
  `/sys/fs/cgroup` hidden can't leave.
- bubblewrap 0.12.0 runs unprivileged: its own user, mount, PID and IPC
  namespaces, with the panel, keys, camera, codec and sound opening through
  group membership. Its two processes take about 0.4 MB PSS per app.
- Inside a sandbox the session bus refuses systemd, activation environment
  changes and monitoring once `session.d/gh0st.conf` is loaded; before
  that, a transient unit started from a sandbox ran in the host user
  namespace. Bus activation through systemd (dconf) still works.
- A pulse client on `native-nomic` lists no source; recording the sink's
  monitor fails with a protocol error. pipewire-pulse takes the socket from
  systemd's socket unit like `native`.
- The CoreChips SR9900A Ethernet chip (`0fe6:9900`) has no address of
  its own: it comes up as `enx4adbd2912288`, a locally administered MAC,
  with NetworkManager's "Wired connection 1". Its stable-id is now fixed
  (`50-gh0st.conf`) so the lease survives a replug.
- The keyring on the device (gh0st 11d399c): its daemon and `gh0st session`
  are one thread and about 490 kB PSS each, and woke 0 times in 20 s idle.
  `unix_chkpwd` takes 0.30 s. Argon2id (`examples/argon_bench`): 64 MiB
  three passes 1.50 s, two 1.03 s; 32 MiB two passes 0.51 s; 19 MiB two
  passes 0.30 s. opt-level 3 changes nothing: it is memory bound. With 32
  MiB, two passes, run beside `unix_chkpwd`: about 0.8 s from Enter on a
  prompt to the app holding its secret (0.95 s measured, less 0.12 s for
  the test's own key sender).
- Checked by hand there: open at start with the lock password off, an app
  storing and reading its own secret, a second app approved (always) and
  a third denied, a question lighting a dark screen, Show in the Keyring
  app after the password, Lock then a lookup that asks for it, a
  notification as a toast. Settings, Store, Terminal, Updates, Files,
  Camera, Weather and Music all start as before.

## Gh0st OS memory

On the release image after setup, idle on home, Wi-Fi up, read over SSH.

- 414 MB visible to Linux (`gpu_mem=64`; the 64 MB CMA pool counts, 58 MB of
  it free). About shows about 140 MB used, which is MemTotal minus
  MemAvailable. With an SSH session open it read 166 MB:

| Part | MB |
|---|---|
| Held back by MemAvailable: the high watermark, plus the low watermark of page cache and half the reclaimable slab | 53 |
| Programs (anon and shmem), about 5 MB of it the SSH session | 39 |
| Unreclaimable slab (kernfs, kmalloc, task structs) | 26 |
| vmalloc, 7.5 MB of it module code | 15 |
| Kernel stacks, page tables, per-CPU | 5 |
| Not in any counter: free pages in the per-CPU lists (10 to 20 MB), CMA in use (6 MB), driver pages | 32 |

- The watermarks come from `vm.min_free_kbytes = 16384`, the Raspberry Pi OS
  value: min 16 MB, low 20 MB, high 24 MB. The per-CPU free lists are sized
  from the low watermark: up to 5 MB a core, 19.8 MB in all at one read.
  MemFree leaves them out, so they count as used.
- Read twice after a 30 s settle: 16384 shows 152 and 156 MB used, 8192
  shows 129 MB twice. Under a 320 MB memory hog and 150 MB sent over Wi-Fi
  at 8192 there was no "page allocation failure", but brcmfmac logged
  SDIO read errors (CMD53 -5). Not tried at 16384, and the card above
  corrupted data in the same run, so 8192 is not proven safe.
- WirePlumber's v4l2, libcamera and MIDI monitors off: PipeWire 3.6 to
  1.9 MB private, WirePlumber unchanged (4.3 MB).
- Toggling SSH: `systemctl enable` or `disable` took 3.9 s, 2.6 s of it
  Debian's SysV sync (`update-rc.d`, Perl) and 1.25 s the manager reload.
  With `SYSTEMCTL_SKIP_SYSV=1` and `--no-reload`: 0.05 to 0.13 s. Start
  0.40 s, stop 0.07 s, `unix_chkpwd` on a yescrypt hash 0.30 s.
- PSS: NetworkManager 13.0 MB, WirePlumber 8.8, systemd 8.8, PipeWire 6.8,
  wpa_supplicant 6.8, systemd --user 4.4, udevd 3.8, polkitd 3.4, bluetoothd 3.0,
  logind 2.3, journald 2.2, (sd-pam) 2.0, timesyncd 2.0, the two dbus-daemons
  2.5, gh0st shell 1.8. 85 MB in all, 38 MB of it private.
- The camera stack loads at boot from `dtoverlay=imx219` with no camera app
  open: unicam, ISP, codec, legacy V4L2, MMAL and `vc_sm_cma`.
- No swap in use. Keys were made by the first SSH start in under a second.

## M5's Store

`gh0st-m5-appstore` 0.6.111+gh0st1 on the release image, opened from home
over Ethernet, read over SSH with `scripts/measure.sh` and `/proc`. The
baseline our Store is measured against (docs/store.md).

- **Open to list: about 100 s.** "Loading Artwork" then "Preparing Apps",
  62.5 s of CPU on the way. One app shows at a time.
- **Each open downloads 8.0 MB** (the interface's receive counter): the
  catalog again and all 179 icons. Its cache after one open is 11 MB: icons
  6.7 MB, the catalog 1.6 MB, kept debs 2.0 MB.
- **Memory on the list: 57 MB PSS**, 42 MB of it private anonymous, 65 MB
  RSS, 8 threads.
- **It never rests.** On the list with no key pressed, one thread runs a
  whole core: 5.1 s of CPU in every 5 s, about 600 context switches a
  second. Dark, the shell pauses it and the CPU stops.

## Our Store

`gh0st-store` built for the device, run as the user with `--sim` (frames to
PNG, no panel) against CI's catalog of 163 apps, keys from a script: scroll,
open an app, step the filters, search. Read from `/proc` over SSH. Not yet
through the shell on the panel: that needs the engine deployed as root.

- **Memory: 2.3 MB PSS**, 3.0 MB at its peak, one thread. The binary ran
  from tmpfs, so its 1.3 MB of pages count as shared memory; 1.0 MB is
  anonymous.
- **At rest: nothing.** 0 CPU ticks in 10 s, 0 wakeups in 5 s.
- **What a refresh downloads**: M5's registry, 1.2 MB for 290 apps (less
  compressed). The first refresh also fetches every icon once, about 13 MB,
  kept as 48 px PNGs; later ones fetch only new icons. On the device the
  catalog is 127 KB, the descriptions 390 KB and the icon pack 760 KB.
  Opening the Store downloads nothing.

## The stock system

Read without changing anything, on the stock M5 image with gh0st installed.

- 352 MB visible to Linux, 216 MB used and 93 MB in swap at idle.
- Swap is already zram: `rpi-swap` sets up `/dev/zram0` (352 MB, priority 100)
  from `/etc/rpi/swap.conf`, with a file on a loop device for writeback
  (`rpi-setup-loop@var-swap`) and `rpi-zram-writeback.timer`. That timer wakes
  the system and writes swap to the SD card.
  `config.txt` has `gpu_mem=128` and `dtoverlay=vc4-kms-v3d,cma-64`.
- Running: LightDM, avahi, rpcbind, nfs-blkmap, udisks2, accounts-daemon, cron,
  polkit, rtkit, wpa_supplicant, NetworkManager, bluetooth, timesyncd, sshd.
- Listening: sshd on 22, rpcbind on 111 (TCP and UDP), avahi on 5353, and two
  random UDP ports.
- memcg is off, though `CONFIG_MEMCG=y`. The firmware adds
  `cgroup_disable=memory` to the command line; it isn't in `cmdline.txt`. The
  Pi fix is `cgroup_enable=memory` in `cmdline.txt`.
- PSI is built in but off: there is no `/proc/pressure`. It needs `psi=1`.
- `cmdline.txt` sets `cfg80211.ieee80211_regdom=AE`.
- Kernel config: cgroup freezer, `CGROUP_BPF`, `NO_HZ_IDLE`, `HZ=250`. As modules:
  zram, zstd, Adiantum, ChaCha20, NHPoly1305 (with NEON), dm-crypt, nftables with
  `NFT_SOCKET`, WireGuard. Built in: fscrypt, seccomp.
- Missing: Landlock and Yama (the LSM list is `capability` only), suspend
  (`PM_SLEEP` is off), and a PSCI CPU idle driver.
- `/proc/PID/task/TID/children` is there (`CONFIG_PROC_CHILDREN`), so the
  switcher's figures walk the shell's own tree instead of all 167 processes.
  `CLK_TCK` is 100.
- Read from M5's image build (`CardputerZero/pi-gen`, branch
  `cardputerzero_v1.1`, `3b0e6f6`): the full Raspberry Pi OS desktop
  (stages 0 to 4), with labwc running headless. Build tools, kernel headers
  and both Noto CJK font sets stay in. User `pi`, password `raspberry`, SSH
  on, time zone Asia/Shanghai.
- M5's drivers come from their repo's `main`, unpinned, and build once into
  `/lib/modules/<kver>/extra` with no DKMS. A kernel upgrade drops the
  panel, keyboard and audio drivers.
- The launcher (`applaunch` 0.6.111) is about 99 MB installed, 35 MB of it
  programs. Its bundled ZClaw chat app fetches Cloudflare's trace, which
  returns the caller's IP and location, and a Microsoft connectivity URL
  at every start. Read from its binaries and `CardputerZero/launcher`.

## Dark current

The dev device on the stock image, shell dark (backlight 1, app paused),
Wi-Fi joined on the built-in `wlan0` (brcmfmac, SDIO), battery current
averaged over 10 to 20 s. Each change was reverted after its run.

| State | mA | USB IRQ/s |
|---|---|---|
| Dark, as shipped | 346 | 8,100 |
| Ethernet chip (`r8152`, no cable) `power/control=auto` | 348 | 8,600 |
| Same, and the TP-Link USB Wi-Fi dongle deauthorized | 214 | 0 |
| Wi-Fi radios blocked (rfkill) | 315 | 8,100 |
| Panel DISPOFF and SLPIN (debugfs `command`) | 339 | 8,100 |
| CPU 1 to 3 offline | 346 | 8,100 |

- The USB host fires about 8,100 IRQ/s while any device on the hub is
  awake. The Ethernet chip suspends on `auto`, but the dongle (2357:011e,
  `rtw88_8821au`, `supports_autosuspend=0`) never does, so the hub and dwc2
  stay up. With both asleep the whole bus suspends: 132 mA less.
- Wi-Fi off saves about 30 mA; a reconnect costs a burst over 400 mA.
- Panel sleep is within the noise (about 7 mA), and offlining cores saves
  nothing: idle cores already wait in WFI.
- Readings drift 20 to 60 mA after a radio comes back, so compare runs taken
  back to back.
- With the dongle unplugged, back to back: the Ethernet chip on `auto`
  takes dark from 305 to 212 mA with the bus suspended (0 IRQ/s); Wi-Fi off
  from 302 to 274 mA. Settings' USB power saving, run through pkexec as the
  user, gives the same 212 mA. Wi-Fi off in the dark at 1 min blocked the
  radio 61 s into the dark, through `nmcli` from the shell's unit. The wake
  turning it back on is not yet checked on the device.
- After a restart of Gh0st OS the Ethernet chip reads `power/control=auto`
  from the image's rule, the hub and root hub are suspended, and dwc2 fired
  no IRQ in 10 s.
- A USB stick in the USB-A port sits under `usb1/1-1/1-1.2` in sysfs, on
  port 2 of the hub. A FAT stick mounts after the unlock, owned by the user.
  Eject removes the mount and its folder, and the USB device's `remove`
  takes the stick off the bus: it leaves `lsusb`. A process with its cwd on
  the drive holds it, and the helper names that process. Turning the port
  off and on (`1-1-port2/disable`) brings the stick back as a new plug.

## Stock current, measured by others

From `InstantComet/cz-battery-saver` and `vasilpetrov/cardputerzero-batt-opt`
(Sources), on the stock image with a 1750 mAh battery.

| Cause | Cost |
|---|---|
| Stock idle, screen on | 416 mA, about 4.2 h |
| USB Ethernet chip never suspends: hub and `dwc2` awake, about 8000 IRQ/s | about 105 mA |
| Launcher keeps an audio stream open: ES8389 and I2S DMA never stop | 35 to 40 mA |
| Launcher keeps sending frames with the backlight off | about 30 mA |
| Wi-Fi on (screen off) | about 38 mA |
| PipeWire running (screen off) | about 36 mA |
| Backlight | about 30 mA |
| Moving through the launcher | 500 to 700 mA |
| Floor: the CM0 alone, everything off | about 173 mA |

Bluetooth, a 600 MHz CPU cap, HDMI and the camera made no measurable
difference.

## Sound of a paused app

Stock Music playing, then paused from the switcher, on Gh0st OS with the charger
in, so no current figures. Wakeups a second over 20 s of PipeWire's threads
(its and pipewire-pulse's data loops, pipewire-pulse's main loop) and
schedutil's `sugov` thread, which follow the screen less than the system
total does:

| State | Codec PCM | PipeWire and `sugov` | System total |
|---|---|---|---|
| Dark, no stream, PipeWire running | closed | 65 | 713 |
| Music stopped, its stream left open | RUNNING | 1,750 | 4,372 |
| The same stream on a null sink of quantum 8192 | closed | 100 | 830 |

The baseline was dark; the switcher showed for part of the other two.

- A stopped client's stream stays uncorked. pipewire-pulse goes on asking
  it for data at its own quantum (Music: `node.latency` 300/48000), so the
  sink, the codec and the I2S DMA keep running.
- A null sink with no other setting suspends the codec, but the graph still
  cycles at the app's quantum, driven by the Dummy-Driver. With
  `node.force-quantum=8192` on the sink it cycles about six times a second.
  A stream played meanwhile kept its own quantum on the ALSA sink (2048).
- Recorder opens a capture stream as soon as it starts, for its level
  meter. Stopped, it keeps the ADC running, and PipeWire and `sugov` wake
  about 500 times a second. Moved by hand to a null sink's monitor, the ADC
  suspends and they wake about 120 times.
- Unloading the null sink moves its streams back to the default device.
  Music played on, and the capture stream went back to the microphone.
- A move with pactl saves the new sink as the app's target in WirePlumber's
  `stream-properties`. WirePlumber restores a saved target only while a
  node of that name exists, so a target naming a gone sink falls back to
  the default. `state.restore-props=false` on a sink keeps the sink itself
  out of the file.
- The key is the first of `media.role`, `application.id`,
  `application.name`, so other apps can share it. While a parked sink
  exists, a new stream with that key would be restored onto it and play
  silent (`state-stream.lua`, not run). The image sets
  `node.stream.restore-target = false`: targets are still written, never
  restored.
- `pactl suspend-sink` on the null sink does nothing while a stream is
  linked to it.
- `gh0st audio park` took 0.25 s; with no audio library mapped in the group
  it returns in 19 ms without calling pactl.
- The AW8737A amplifier's enable (GPIO24, `pinctrl lev 24`) follows the
  stream: M5's `simple-amplifier.c` sets it in DAPM's POST_PMU and clears
  it in PRE_PMD. A new stream on a suspended sink set it 168 ms after
  `pacat` started, and the PCM ran at 246 ms. The PCM closed 5 s after the
  stream ended (the sink's suspend), and GPIO24 went low 5 s after that
  (the card's `pmdown_time`, 5000 ms).

## System sounds through `pacat`

Raw clips piped into `pacat --raw --latency-msec=30`, timed by recording
the board's own microphone, with the charger in.

- A held stream plays a clip as soon as it is written, an 18 ms tick
  included: nothing waits for the buffer to fill.
- With the sink suspended, a new stream's PCM was PREPARED after 169 ms
  and RUNNING after 192 ms; in a later run the first clip came about
  120 ms after its write.
- Levels below are the loudest 5 ms at the microphone (RMS), each against
  the same clip 2 s later on the same stream.
- A stream that starts while GPIO24 is still high plays its first clip
  whole: a Select 7 s and 8.8 s after the last stream ended, with the PCM
  closed, reached 763 and 841 (against 854 and 810).
- One that starts after GPIO24 went low loses most of it: a Select reached
  170 and 179 (against 861 and 707), and a Move was lost in the room's
  noise. Behind 50 to 300 ms of silence the same Select reached 743 to 873.
  A stream opened with 100 ms of silence, and a Select 500 ms later,
  played it whole (766 against 758).
- One `pacat` per clip instead adds 100 to 130 ms to every clip, the cold
  one included, and holds nothing open.
- A held stream with nothing to play still runs the graph: about 1,970
  wakeups a second (`sugov` 1,006, the data loops 475 and 235,
  pipewire-pulse 259), as a stopped app's open stream does.
- Closing its stdin ends `pacat` in 79 ms, and the sink suspends.
- `pipewire-pulse` takes 7.9 MB PSS once a pulse client has started it.

## Idle, 60 s on home (`scripts/measure.sh`)

| | Stock APPLaunch 0.6.105 | Shell (first device run) |
|---|---|---|
| PSS | 9,642 kB | 1,304 kB (944 kB of it the fb mapping) |
| Threads | 14 | 1 |
| Context switches | 35,026 | 24 |
| CPU | 5,430 ms | 10 ms |
| First frame | not measured | 79 ms after start, icons decoded eagerly |

Both screens went dark during the minute.

## Flush timing

Clock chain: `spi-max-frequency` 60 MHz (`0x03938700` in the DT). The VPU clock is fixed at
400 MHz (`vcgencmd measure_clock core`, `clk_summary`; `enable_uart=1`, `core_freq=400`). The RPi
docs say `enable_uart=1` implies `core_freq=250`, but this device measures 400. `spi-bcm2835`
rounds the divider up to even: 400/8 = 50 MHz. Driver params: `frctrl=0x15` (50 Hz),
`madctl_native=0x90`, `te=Y`, `te_timeout_ms=50`.

The fb.rs path: `flush` copies changed spans into the fbdev mapping. Each first write to a
page faults (`fb_deferred_io_mkwrite`, about 2 µs). The kernel sends nothing until the deferred-I/O
work runs **50 ms later** (`fbdefio.delay = HZ / 20` in `drm_fbdev_dma.c`). It then damages the
range from the lowest to the highest dirty page, at full width.

| | Full frame (first frame, 170 rows) | Clock tick (11 rows changed) |
|---|---|---|
| Pages faulted | 27 | 3 |
| Copy into the mapping | 0.26 ms | under 0.1 ms |
| Wait for deferred I/O | 50.5 ms | 49.5 to 50.6 ms |
| Wait for TE | 7.1 ms | 1.1 ms |
| SPI transfer (`RAMWR`) | 17.56 ms for 108,800 B = 49.6 Mbit/s | 2.14 ms, about 20 rows sent |
| Damage work total | 24.96 ms | 3.48 to 3.50 ms |
| Write to glass | 75.5 ms | about 53 ms |

- The SPI rate confirms 50 MHz. A full frame (17.6 ms) fits the 20 ms refresh with 2.4 ms to spare.
- A 4 KB page is 6.4 rows, so 11 changed rows sent about 20. Two changes far apart send every row
  between them.
- Before the fixes below, the 50 ms delay capped fbdev at about 13 to 19 updates a second.

### Fixes, measured (12 arrow-key presses, each a 7-frame highlight animation)

| | Before | `fsync()` in fb.rs | + driver `fbdev_delay=1` |
|---|---|---|---|
| Draw | 0.5 ms | 0.5 ms | 0.5 ms |
| Copy into the mapping (+ fsync) | 0.3 to 0.5 ms | 0.5 to 0.6 ms | 0.5 to 0.6 ms |
| `fsync()` call | none | 0.09 ms median, 2.9 ms max | 0.1 ms median, 4.0 ms max |
| First write to first frame on glass | 60.8 ms | 9.5 ms | 9.8 ms |
| Animation frames sent | 2 to 3 of 7 | 7 of 7 | 7 of 7 |
| Key frame to last frame on glass | 175 ms | 126 ms | 127 ms |

- **Draw is 0.5 ms.** The 21 ms seen on clock ticks happens between the wake and the draw
  (`wake to draw` in the log), in the work the tick does before drawing. It isn't draw or flush.
- **`fsync()` doesn't block the loop.** `fb_deferred_io_fsync` runs the deferred-I/O work now, but
  that work only queues `damage_work`. The SPI send happens in that worker after `fsync()` returns.
- **Driver `fbdev_delay`:** it defaults to 1 jiffy (`CONFIG_HZ=250`, so 4 ms). This helps apps
  that write `/dev/fb_lcd` without `fsync()`, such as stock apps. A test writer without `fsync()`
  measured 5.1 to 10.2 ms from write to send (median 6.6 ms), against 50 ms before. The cost is more
  write faults and SPI sends for apps that draw nonstop.
- One `Timeout waiting for TE signal` per boot, on the first frame. It was there before these
  changes too.
- **Tearing margin left alone.** 66.7 MHz (400 / 6) is above the DT's 60 MHz cap and the
  ST7789V's rated write clock. For more margin, slow the refresh with FRCTRL2 instead.

## Frame pacing

The first TE wait never waited. The driver disabled the TE IRQ between frames.
`pinctrl-bcm2835` has no `irq_disable`, so the disable was lazy. The next edge
was marked pending, and `enable_irq` replayed it from a tasklet 36 µs later.
Every send started at a random refresh phase. The "Wait for TE" times in the
table above are those replays, not real waits. The 39.9 fps full-frame rate was
the send time, not a panel limit.

The second cost was `drm_fb_swab`. It loaded each pixel from the
write-combined GEM buffer: 6.7 ms for a full frame.

What `os/kernel/panel-mipi-dbi-m` does now:
- **TE.** The TE IRQ timestamps both edges while frames flow. It learns the
  period (19.76 ms) and the blanking time (0.58 ms). The IRQ is unlazy, so a
  stale edge is dropped. It turns itself off after 20 edges without a send. Idle
  on home: `te_on 0`, and the IRQ count stays flat.
- **Send time.** A send starts where it can't cross the scan. That is before the
  scan reaches its first line (lead), or late enough that the scan passes its
  last line first (trail). Otherwise it sleeps until trail. Margin:
  `te_margin_us` (300). The wire time comes from measured sends: 163 ns/byte.
- **Fast copy.** Each row is memcpy'd out of the GEM buffer, then swapped and
  transposed in one pass. Prep went from 7.2 ms to 1.33 ms per full frame.
- **Present.** `GH0ST_FBIO_PRESENT` (`_IO('F', 0xC0)`) returns once the
  mapping's writes are on the wire. Stock fbdev answers ENOTTY.
- **Stats.** `/sys/bus/spi/devices/spi0.0/te_stats` shows period, blanking,
  wire speed, and lead/trail/sleep counts.

gh0st waits on `present` after each animation frame and draws the next one at
once, so animations lock to the refresh.

| | Before | Now |
|---|---|---|
| Key-press glide (partial rows) | about 21 ms timer, sends not synced | 77 of 94 sends one refresh apart (19.76 ms) |
| Full screen, back to back | 39.9 fps, random phase | 50.8 fps: 153 frames in 3 s, every gap 19 to 20 ms |
| Full frame: prep / RAMWR / total | 7.2 / 17.6 / 25.0 ms | 1.33 / 17.56 / 19.21 ms |

The other 17 key-press gaps are the first two sends of a glide: one leads in a
refresh, the next trails in the same refresh. The panel still shows one new
frame per refresh.

The model rests on TE being high during blanking and on the scan
following the send order (MADCTL ML).

## Paused apps and the keyboard

Measured with `python3` reading the evdev node directly.

- A client that stops reading keeps queuing keys. A paused app replays them
  on SIGCONT.
- Writing `EV_MSC/MSC_SCAN` + `SYN_REPORT` pairs to the node reaches every
  client. 64 pairs overflow a stopped client's queue: it then starts with
  `SYN_DROPPED` and holds none of the earlier keys. The keypad declares
  `MSC_SCAN` (`B: MSC=10`), so the core does not drop them. UID 1000 can
  open the node read-write (group `input`).
- `passwd` run as the user reads the current and new passwords from piped
  stdin (a wrong current password fails with exit 10).
- nmcli as UID 1000: `wifi.scan` and `enable-disable-wifi` yes;
  `network-control` and `settings.modify.*` need auth (no active session).
- `rfkill` and `evtest` are not installed. `/dev/rfkill` carries an ACL for
  the user while a session is open. `pkexec` is installed.
- `/etc/systemd/journald.conf.d/persist.conf` sets `Storage=persistent`.

## Boot files and root checks

- `/boot/firmware` is vfat (`fmask=0022`), so UID 1000 can read `config.txt`
  and `cmdline.txt`. A copy of `config.txt` is the test fixture in
  `gh0st-core/src/testdata`. Its `gpu_mem=128` sits at the top, before any
  section. The `[cm4]` and `[cm5]` sections don't apply to the CM0.
- `vcgencmd get_mem gpu` works as UID 1000 and prints `gpu=128M`.
  `/proc/cmdline` carries `cmdline.txt` after the firmware's own arguments.
- Password hashes are yescrypt (`$y$`). `/usr/sbin/unix_chkpwd` (libpam
  1.7.0, setgid shadow) exits 7 on a wrong password, with the password
  NUL-terminated or not.
- cpufreq: one `policy0` for all four cores, driver `cpufreq-dt`, 600 to
  1000 MHz, governors conservative, ondemand, userspace, powersave,
  performance and schedutil. Stock's udev rule `60-ondemand-governor.rules`
  (raspberrypi-sys-mods) sets ondemand when the CPUs appear.
- pkexec passes stdin through: a wrong password piped to
  `pkexec gh0st-helper gpu-mem 64` exits 11, no stdin exits 10, and the
  fourth wrong try exits 12 (`locked 5`).
- `/etc/hosts` has two `127.0.1.1` lines, `cardputerzero` and `RZR-ZERO`.
  `iw` is not installed. `/usr/share/zoneinfo/iso3166.tab` is.
- Swap on stock, the helper run as root over SSH (not yet through pkexec
  from Settings): `gh0st-helper swap 256` writes `FixedSizeMiB=256` to
  `/etc/rpi/swap.conf.d/90-gh0st-swap.conf`. After a restart zram0 is
  268435456 bytes. `swap 0` (`Mechanism=none`) boots with no swap and
  deletes `/var/swap`; `swap 256` after it brings both back. No failed units
  at any step; 900 is refused (cap 828 with 414 MB RAM).
- Stock runs zstd (the kernel's default; rpi-swap sets none) and swappiness 60
  (rpi-swap sets only `vm.page-cluster=0`, in `/run/sysctl.d/70-rpi-swap.conf`).
  `swap-comp lz4` boots zram0 with `[lz4]`, rpi-swap's size kept.
  `swappiness 150` applies at once and holds after a restart. Same root run
  over SSH.

## Wi-Fi access point (stock card)

Read on the stock Raspberry Pi OS card (pi-gen 2026-09-29), kernel
6.18.39+rpt-rpi-v8, brcmfmac firmware BCM43439/5 7.95.75, NetworkManager
1.52.1. Clients: an iPhone and a POCO X7 Pro. Design in `hotspot.md`.

- `iw list` gives two combinations: `#{managed} <= 2, P2P..., #channels <= 2`,
  and `#{managed} <= 1, #{AP} <= 1, #{P2P-client} <= 1, #{P2P-device} <= 1,
  #channels <= 1`. As UID 1000, `iw event`, `iw dev`, `station dump` and
  `SIOCGIWMODE` all work.
- **Alongside** (`uap0`, `type __ap`, wlan0 joined on channel 5): the access
  point starts on wlan0's channel and wlan0 stays up. But:
  - NetworkManager offers WPA2/WPA3 for `key-mgmt=wpa-psk`. The iPhone tried
    SAE and the firmware failed to send the auth replies
    (`brcmf_cyw_mgmt_tx: TX Auth frame operation is timedout`). With
    `pmf=disable` (WPA2 only) it joined.
  - `nmcli device wifi rescan` cut pings to a client from 0% to 56% lost over
    20 s, and the client was disconnected once.
  - Re-activating the access point logged `brcmf_cfg80211_stop_ap: setting AP
    mode failed -52` and dropped wlan0. wlan0 then could not rejoin its WPA3
    network while the access point ran ("No PMK set for PTK derivation",
    `brcmf_cyw_external_auth` failures), until the radio went off and on.
  - Stopping the access point alone left wlan0 up (the same -52 is logged).
- **On wlan0 alone**: WPA2/WPA3 mixed and WPA3-only (SAE, PMF required) both
  worked. Both phones joined over SAE, with a USB cable up for NAT (that a
  page loaded on them is not yet confirmed). NetworkManager picked channel 11
  when none was set. The
  BSSID was a locally administered address with `cloned-mac-address=stable`.
  `SIOCGIWMODE` on wlan0 reads 3 (master); `/proc/net/wireless` then has no
  wlan0 line.
- Shared mode sets `net.ipv4.ip_forward=1` and adds `table ip
  nm-shared-<iface>`. dnsmasq listens on 10.42.0.1:53 and 0.0.0.0:67 and uses
  4 MB RSS. Its lease file is root-only and holds client names.
- Battery `current_now`, screen on, cable in: 337 mA with the access point
  off, 375 mA on with two idle clients.
- Timing as UID 1000: `pkexec gh0st-helper` 150 to 300 ms, an nmcli call
  about 150 ms, `hotspot on` 2.4 s.

## Wi-Fi firmware at boot (release image)

- The BCM43439's firmware download can fail at boot: `brcmf_sdio_verifymemory:
  Downloaded RAM image is corrupted, block offset is 0, len is 780`, then
  `dongle nvram file download failed` and `mmc1: Controller never released
  inhibit bit(s)`. No `wlan0`, and NetworkManager reports `WIFI-HW missing`.
  The Bluetooth patch download to the same chip ran at the same moment.
- brcmfmac then unbinds both SDIO functions (`mmc1:0001:1` and `:2`, SDIO ID
  `04B4:BD3D`, function 1 has `OF_NAME=wifi`). Binding them again, or
  reloading the module, loads the firmware and `wlan0` comes up. How often it
  fails is not counted yet. `gh0st-wifi` binds them again on the unbind
  event, twice a boot at most.
- `iw phy` on the built-in chip lists IBSS, managed, AP and the P2P modes: no
  monitor (firmware 7.95.75).

## Wi-Fi country

Read on one card flashed with the test build of `a5eb8b3`, booted with
M5's overlay as shipped and with the patched one in turn: kernel
6.18.60+rpt-rpi-v8, brcmfmac firmware BCM43439/5 7.95.75, the country BE
from setup, and a saved network whose access points are on channel 13. The
driver's and the kernel's rules are from the Raspberry Pi kernel
(`rpi-6.18.y`, at 6.18.60), the region table from the pinned firmware
package (Sources, below).

- `brcmfmac` sends the country to the firmware only when the Wi-Fi node has
  a country map (`brcm,ccode-map` or `brcm,ccode-map-trivial`). It makes an
  exception for the chips it lists itself: 43430, 4345, 4356 and 43602. The
  CYW43439 is not listed, and the CM0's device tree has no map. So the
  country in `cmdline.txt` reaches the kernel, `iw reg get` says BE, and
  the firmware keeps its own.
- `ccode=` in the NVRAM file does not reach the firmware either: the
  Raspberry Pi kernel comments it out.
- The driver fills `iw phy`'s channel list from the firmware: at start, and
  again once the firmware took a country.
- With the overlay as shipped `iw phy` has channels 12 and 13 disabled.
  Three scans find networks on channels 1 to 11 and none above, and the
  device does not join its saved network. Another machine lists six
  networks on channel 13 at the same time. M5's issue 18 has the same on
  the stock image with the country GB.
- With `brcm,ccode-map-trivial` on the node `iw phy` has channels 12 and 13
  enabled. A scan lists five networks on channel 13, and the device joins
  one. The kernel log has no `Firmware rejected country setting`.
- The trivial map sends the ISO code at revision 0. The chip's region table
  (`cyfmac43439-sdio.clm_blob`, dated 2023-11-22) names 240 regions, every
  one at revision 0.
- Once joined, the kernel takes the country the access point announces, and
  the driver sends that one too. The access point's beacon said DE, and
  `iw reg get` then said DE with BE in `cmdline.txt`. On disconnect the
  kernel goes back to the country in `cmdline.txt`.
- Our patch to M5's v5 overlay adds the property (`os/kernel/m5-patches`).
  With the world country the driver still sends nothing. A new country
  applies from the next boot.

## Wi-Fi and Bluetooth together

Read on one board, kernel 6.18.60+rpt-rpi-v8, brcmfmac firmware BCM43439/5
7.95.75, joined on channel 9 with Wi-Fi power saving on. The host was an
Android phone, paired in Keyboard.

- The chip has one radio for both. Its firmware shares it between them only
  with `btc_mode=1`. Raspberry Pi's settings file for this chip
  (`cypress/cyfmac43439-sdio.txt`) says 0, and theirs for the 43430, 43436
  and 43436s say 1, with `btc_params8=0x4e20` and `btc_params1=0x7530`.
- As shipped the chip reads back `btc_mode` 0 and `btc_params` 1 and 8 as
  15000 and 45000.
- With those values a paired phone connected and encrypted, dropped after 7 s
  (Connection Timeout), came back, and dropped after 3 s (Instant Passed). On
  an earlier try it advertised for about a minute and no connection reached
  the board.
- With `btc_mode=1`, 30000 and 20000, set live with no restart between, the
  same phone connected and stayed for over nine minutes, until the app let it
  go. That included two minutes of Wi-Fi transfers and Wi-Fi off and on.
  With the same values from the package's file, after a restart, the link
  stayed up for 20 minutes, until Keyboard closed.
- The firmware takes all three from the settings file at boot, and keeps them
  when Wi-Fi goes off and on and while the access point runs.
- The driver asks for `brcm/brcmfmac43439-sdio.BOARD.txt` first, BOARD being
  the device tree's first `compatible` (`raspberrypi,0-compute-module`). The
  stock package has that name too, so a file under the plain name is never
  read. `gh0st-wifi` ships ours under `firmware/updates`, which comes first.
- Wi-Fi over SSH, three 30 MB runs each way, in Mbit/s:

  | | to the board | from the board |
  |---|---|---|
  | sharing off, Bluetooth off | 27 to 34 | 20 to 22 |
  | sharing on, Bluetooth off | 28 to 30 | 20 to 21 |
  | sharing on, a phone connected | 9 to 22 | 14 to 20 |

  Battery current stayed near 225 mA in all three.
- With sharing on a phone joined the access point, got an address, and stayed
  on it while its Bluetooth link to Keyboard was up. No station showed in the
  two starts before that one. Not compared with sharing off.

## Camera (`gh0st-camd --probe`)

- IMX219 at `/base/soc/i2c0mux/i2c@1/imx219@10`, libcamera v0.8.0+rpt20261104.
  Pixel array 3296x2480, of which 3280x2464 at (8, 8) reads out. Modes: 640x480, 1640x1232, 1920x1080, 3280x2464.
- `Rotation` is 180: the sensor sits upside down, and libcamera flips it.
- The ISP gives the preview at its own size: 226x170 (stride 480) for
  photos, 302x170 for video. In photo mode it is RGB565, and nothing is
  scaled or converted on the CPU. In video mode it is YUV420 (below).
- `ScalerCrop` max is 3280x2464 at (8, 8) in the binned mode and
  1920x1080 at (688, 700) in the 1080p crop.
- CMA: with libcamera's defaults (four raw buffers) an 8 MP still fails to
  allocate. Two raw buffers drop 1 to 5 frames in 5 s at 1080p30; three
  (`camd/vc4.yaml`) don't. Photos take two (`camd/vc4-photo.yaml`): the
  preview keeps 25 fps and a still works. `CmaFree` reads near zero at
  idle because the page cache borrows CMA; it moves out on demand.
- What the helper holds in dma-bufs (`--probe`, from `/proc/self/fdinfo`;
  each has a unique inode):

| | Before | Now |
|---|---|---|
| Photo preview | 7.9 MB | 5.4 MB |
| 8 MP still | 55.5 MB | 45.5 MB |
| 1080p, and the encoder's output | 30.0 + 6 MB | 26.8 + 3 MB |
| 720p, and the encoder's output | 18.1 + 6 MB | 16.6 + 3 MB |

- A still holds three raw buffers of 10.1 MB (now two), its 12.1 MB
  picture, and one more 12.1 MB picture libcamera keeps for the ISP
  itself. 1080p holds six video buffers of 3.1 MB (now five), three raw
  of 2.6 MB, the ISP's own 3.1 MB and the preview's.
- Video buffers and the encoder: five video buffers, three of them in the
  encoder, and six 512 KB outputs kept 0 lost and 0 dropped over 60 s at
  1080p and 720p. Four video buffers dropped a frame in 30 s.
- Two raw buffers against three in photo mode, in the same light at
  -2 EV: both 25.0 fps. In a dim room the exposure caps both near 17 fps.
  Moving between photo and video starts libcamera's camera manager again
  (it reads the pipeline file only then): the first video preview starts
  in about 160 ms instead of 85.
- Not always: after half a day up, an 8 MP still failed with `nomem` for
  minutes at a time (kernel 6.18.60). The ISP's 12 MB output (3003
  pages) found no free run: a few dirty ext4 page-cache pages with buffers
  (`/proc/kpageflags`: LRU, dirty, private, not uptodate) sat in the pool
  and would not move (`alloc_contig_range` EBUSY, the same pfn each
  try). `sync`, `drop_caches` and `compact_memory` did not free them. A
  few minutes later a still worked again.
- 8 MP still: 575 ms from the preview to the frame, JPEG 501 ms at q95
  (2.2 MB) and 391 ms at q85 (1.0 MB), preview back in about 170 ms.
  A 2x still (1640x1232): 367 ms, JPEG 159 ms.
- Preview start 57 to 64 ms, first frame 23 to 118 ms.
- The sensor runs 1.2x slower than libcamera's model of it: frames came
  40.0 ms apart while `FrameDuration` said 33.3, so 30 fps gave 25, and a
  15 fps cap gave 12.5. The ratio measured 1.200 to 1.202 in both video
  modes. gh0st-camd scales every time it sets or reads by it
  (`GH0ST_CAMD_CLOCK` overrides).
- In video mode the ISP's second output gives YUV420, not RGB565, at
  302x170: the helper converts it.
- Video, 5 s each, with the clock fixed: 1080p (the 1920x1080 crop) 149
  frames, no gaps, 12.0 Mb/s; 720p (binned, scaled) 149 frames. CMA free
  while recording 1080p: about 17 MB with six video buffers, 27 MB with
  five. Files decode clean in ffprobe: High profile, level 4.1, BT.709
  limited range.
- Looks on an 8 MP still, four cores: 85 ms without grain, 125 ms with it
  (JPEG at q95 takes 430 to 500 ms after).

## Media (`gh0st-mediad`'s `bench`, kernel `6.18.60+rpt-rpi-v8`)

Clips are ffmpeg's `testsrc2` at 30 fps, 10 s each, played silent to
302x170. The governor is schedutil, up to 1 GHz. A test pattern decodes
faster than film, so real clips need more.

| Video | Pictures/s | Dropped | CPU (one core 100%) | Peak RSS | First picture |
|---|---|---|---|---|---|
| H.264 480p, VPU | 29.9 | 0 | 20% | 35 MB | 92 ms |
| H.264 720p, VPU | 29.9 | 0 | 23% | 36 MB | 127 ms |
| H.264 1080p, VPU | 29.6 | 1 | 31% | 39 MB | 211 ms |
| H.264 480p, software | 29.9 | 0 | 74% | 45 MB | 87 ms |
| H.264 720p, software | 29.9 | 0 | 95% | 55 MB | 128 ms |
| H.264 1080p, software | 29.3 | 5 | 207% | 85 MB | 336 ms |
| HEVC 480p | 30.0 | 0 | 85% | 45 MB | 84 ms |
| HEVC 720p | 29.8 | 2 | 126% | 58 MB | 160 ms |
| HEVC 1080p | 27.5 | 25, one step down | 242% | 95 MB | 944 ms |
| VP9 480p | 30.0 | 0 | 59% | 37 MB | 64 ms |
| VP9 720p | 29.9 | 0 | 88% | 43 MB | 99 ms |
| VP9 1080p | 29.8 | 1 | 145% | 59 MB | 174 ms |
| AV1 480p | 30.0 | 0 | 75% | 44 MB | 63 ms |
| AV1 720p | 30.0 | 0 | 133% | 57 MB | 66 ms |
| AV1 1080p | 28.5 | 14 | 219% | 85 MB | 98 ms |

- The VPU's buffers come out of CMA. With ffmpeg's defaults for
  `h264_v4l2m2m` (16 buffers in, about 1.5 MB each at 1080p, and 20
  out) `CmaFree` read 46 to 49 MB before and, while it played, 32 MB at
  480p, 19 MB at 720p and 0 to 8 MB at 1080p. The player now asks for 4
  in and 6 out: 1080p leaves about 33 MB free.
- The firmware keeps the reference pictures itself: 4 out still played a
  1080p x264 clip with 3 B-frames and 4 references at 30 fps. With 6 out,
  x264 clips at 720p with 9 references and 480p with 16 played at 30 fps
  with no drops, seeks and the end included.
- An H.264 stream whose SPS names a colour matrix (bt709 and smpte170m
  tried) or a full range gives no picture from `h264_v4l2m2m`: the decoder
  takes its first packets and stops. The primaries or the transfer alone do
  no harm. The same stream with those two fields cleared plays. Seen with
  Debian's ffmpeg 7.1.6 at 720p, with 4 buffers in and 6 out.
- The same silence comes now and then on a clean stream too: 2 of 6 starts
  of a 720p30 clip once, none of 18 later. Opened again, the decoder plays.
  Before its first picture it takes 36 small packets, about 30 ms' worth.
- A 720p24 film (H.264 High, 1.8 Mb/s), played by `bench` on battery with
  the screen off, 5 min each way, from the fuel gauge: 810 mW idle, 936 mW
  on the VPU (19% of one core), 1317 mW in software (107%).
- A 12000x8400 JPEG (100 MP): probe 12 ms, the fitted view 536 ms, a 4x
  zoom 162 ms, peak 28 MB. A 1280x720 JPEG's view: 15 ms.
- A 6000x4000 PNG (24 MP): probe 643 ms (`avformat_find_stream_info`
  decodes it), the view 3.3 s, a zoom from the kept picture 11 ms, peak
  115 MB. The process held 45 MB with the picture kept, 30 MB after
  `forget`.

## Files' tools (Debian trixie arm64 container)

Checked in a container with trixie's packages, not on a device.

- curl 8.14.1 lists `ftp ftps http https sftp scp smb smbs` among its
  protocols. That SMB can't list a folder is from curl's documentation, not
  tried here.
- OpenSSH 10.0p1 (`openssh-client 1:10.0p1-7+deb13u4`) with
  `SSH_ASKPASS_REQUIRE=force`, no tty and no `DISPLAY` (`setsid`, stdin from
  `/dev/null`): the new-host question, fingerprint included, and then the
  password both go to the askpass program, one call each.
  `StrictHostKeyChecking=ask` writes the key to `UserKnownHostsFile`.
- `/usr/lib/openssh/sftp-server` is there (openssh-sftp-server).
- bsdtar 3.7.4 (libarchive-tools) listed a zip, a 7z, an iso, and tars with
  xz, zstd and bzip2. rar was not tried. It adds two packages,
  `libarchive-tools` and `libarchive13t64`; its other libraries are on the
  image already.
- `bsdtar -xf` of a tar holding `../escaped` refused the entry ("Path
  contains '..'"), wrote nothing outside the target, and exited 1.

## Still to check

| Check | Assumed now | Where it matters |
|---|---|---|
| Kernel key repeat | Ignored; gh0st repeats at 500/50 ms | `keys.rs` |
| Backlight GPIO | stock drives M5IOE1 line 9 low at boot; gh0st does not yet | cold boot |
| Remaining tearing | check by eye with `scripts/tear-test.sh`; if it tears, widen `te_margin_us` or slow the refresh (FRCTRL2). No faster SPI clock (above the DT cap and the ST7789V rating) | driver |
| Root actions | time and ADB need root; 5V rails do not. Reboot and power off: logind answers `challenge` outside an active seat session, which the shell (a user service) is not, so the shell and Settings go through `gh0st-helper power` | Settings, shell |
| `unix_chkpwd` right password | exits 0 with `password\0` on stdin, run by root | helper auth |
| `unix_chkpwd` as the user | exits 0 for the user's own password and 7 (`PAM_AUTH_ERR`) for a wrong one, run by UID 1000 (setgid `shadow`). Any other exit lets the user in and stops the lock asking | lock screen |
| `passwd -S` as the user | prints `<user> P ...` for the user's own account, `NP` or `L` otherwise | lock screen |
| Text: first screen of a 1 GB file | under 150 ms | `gh0st-text` bench (`examples/bench.rs`) |
| Text: PSS with a 1 GB file open | under 12 MB | `scripts/measure.sh gh0st-text` |
| Text: keystroke to flush | under 4 ms, one text row flushed | `GH0ST_LOG=debug` |
| Text: index and find slices | 8 ms at most each | `gh0st-text` bench |
| `EVIOCGRAB` while an app holds the grab | fails with `EBUSY` | dark over an app |
| Dark current | `current_now` lower with the terminal sent behind and the backlight off than on home | dark state |
| Restore-target off | a new stream with a parked app's key plays on the default device | `50-gh0st-streams.conf` |
| System sounds' current | lit home with sounds on draws no more than with them off, past the 2 s hold | `gh0st-shell/src/sound.rs` |
| A parked app's current | about 35 to 40 mA less than a stopped app with its stream open, as `cz-battery-saver` measured for the stock launcher | `gh0st audio` |
| Grace window | the helper's parent under pkexec is Settings, so a second change within 5 minutes skips the prompt | helper auth |
| `gpu_mem=64` | `vcgencmd` reads `gpu=64M` after a restart; camera and splash still work | Advanced |
| `61-gh0st-cpu.rules` | runs after stock's rule, so the governor survives a restart | Advanced |
| Swap on the image | `zram-size` in `/etc/systemd/zram-generator.conf.d/90-gh0st-swap-size.conf` beats `50-gh0st.conf`; 0 leaves no zram0 | Advanced |
| Swap compression and swappiness on the image | the same drop-ins work without rpi-swap | Advanced |
| USB drives | exFAT and NTFS mount (the modules load on demand); `blkid -p -o export` gives the type and label as root; a card pushed into a plugged reader raises a uevent; mountinfo raises POLLPRI on a mount and nothing else; a mount made after a sandboxed app starts shows inside it; the hub suspends after Eject; a label with a space and a non-ASCII letter comes through `blkid` export intact; a Mac's GPT stick prints `PART_ENTRY_TYPE` and its EFI part is skipped; Enter on the ready notice opens Files in the drive; the free space of a large FAT32 stick reads fast on the first Places load | `gh0st-helper drive`, Files |
| NetworkManager secret agent | accepted from UID 1000 with linger and no logind session; `psk-flags 1` calls `SaveSecrets`; registering clears `NO_SECRETS` | Wi-Fi in the keyring |

## Stock system baseline (`scripts/measure.sh system`)

Read on the stock M5 image with gh0st installed, 30 s idle, screen on, over
SSH.

| | Stock |
|---|---|
| MemTotal / MemAvailable | 415 / 212 MB, 108 MB in zram swap |
| CMA | 64 MB, 11 MB free |
| Packages, `/usr` | 1699, 5.1 GB |
| Running services | 20, including LightDM, avahi, rpcbind, udisks2, cron, rtkit |
| Timers | 9, including apt-daily and rpi-zram-writeback |
| Listening | sshd 22, rpcbind 111, avahi 5353, two random UDP ports |
| Boot | 5.1 s kernel + 30.2 s userspace |
| IRQs on dwc2, mmc, spi | about 8,000 a second |
| Battery current | 349 mA |

## Sources

- M5Stack: https://docs.m5stack.com/en/CardputerZero ,
  https://docs.m5stack.com/en/compute/cardputerzero/image
- CNX Software: https://www.cnx-software.com/2026/05/25/cardputerzero-a-raspberry-pi-cm0-pocket-computer-for-makers/
- M5's image build: https://github.com/CardputerZero/pi-gen (branch `cardputerzero_v1.1`)
- Drivers and overlays: https://github.com/m5stack/m5stack-linux-dtoverlays (`modules/CardputerZero`, `st7789v-1.0`)
- The Wi-Fi country: https://github.com/m5stack/m5stack-linux-dtoverlays/issues/18 ,
  and `cfg80211.c`, `of.c` and `firmware.c` in
  https://github.com/raspberrypi/linux/tree/rpi-6.18.y/drivers/net/wireless/broadcom/brcm80211/brcmfmac .
  The country an access point announces: `reg.c` and `sme.c` in
  https://github.com/raspberrypi/linux/tree/rpi-6.18.y/net/wireless
- Wi-Fi and Bluetooth sharing: the settings files in Raspberry Pi's
  `firmware-brcm80211`, the pinned version, and `firmware.c` and `of.c` in the
  driver above. The live read and write of the values, and the same fix found
  on another CardputerZero: https://github.com/nikeon6/airkeys-zero
- The stock launcher, source and release debs: https://github.com/CardputerZero/launcher
- A Kali image built the same way (mmdebstrap, the Raspberry Pi kernel, M5's drivers): https://github.com/on-my-machine-works/kali-on-cardputerzero
- Power: https://github.com/InstantComet/cz-battery-saver ,
  https://github.com/vasilpetrov/cardputerzero-batt-opt
- Bring-up notes, kernel and OS versions: https://github.com/oumike/camillia-mt/issues/155
- An index of CardputerZero repos: https://github.com/UnAneOnyme/CardputerZeroCollection
- M5's Imager fork: https://github.com/CardputerZero/m5stack-imager
