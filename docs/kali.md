# Kali

Kali Linux runs in a root filesystem of its own, beside Gh0st OS. The
device stays Debian 13: Kali is never one of its apt sources, as Kali's
own docs warn that mixing them breaks the system. Nothing of Kali runs
until the user opens it, and it costs disk only.

## Use

```sh
gh0st kali install    # download, check and unpack the rootfs
gh0st kali            # a root shell in Kali
gh0st kali nmap -sn 192.168.1.0/24   # one command
gh0st kali update     # apt update and full-upgrade, inside Kali
gh0st kali status     # what is installed, and what is on offer
gh0st kali remove     # delete the rootfs and gh0st-kali
```

All but `status` ask for the password first, through sudo, at the
Terminal. Root is the user's alone (`isolation.md`). Install gets
`gh0st-kali` first, which puts a Kali tile on home. It opens the shell in
the Terminal, or says to install Kali if the download hasn't finished.

The rootfs is `kali-linux-core`: a shell, apt, tcpdump and netcat, about
65 MB to download and 230 MB unpacked. Tools come from Kali's apt,
`apt install nmap` and so on, straight from Kali's mirror.

## What a session sees

`gh0st kali` makes new mount, PID, IPC and UTS namespaces, then chroots
into `/var/lib/gh0st/kali`. Inside:

- `/dev` and `/sys` as the host has them, and a `/proc` of its own.
- The host's `/lib/modules`, read-only, so `modprobe` finds the kernel's
  modules.
- The host's resolver, read-only.
- The user's home at its own path, writable. The shell starts in the
  folder it was opened from. Files Kali writes there belong to root.
- tmpfs on `/tmp` and `/run`.
- The host's network: Wi-Fi, Ethernet, USB adapters and monitor mode.

It runs as root with every capability, as Kali's tools expect. The
mounts exist only inside the session, so the host never holds one into
the rootfs. The host's unmounts reach in: a drive ejected in Files is
let go by the session too. The session ends when its command does, and every process in
it goes too. Closing the Terminal ends it. The Terminal keeps running
behind other apps (`X-Gh0st-Background`), so a scan goes on while
another app is in front.

Kali runs no init. `/usr/sbin/policy-rc.d` refuses every service start,
so a package that would start its daemon on install doesn't start it on
the device. Start one by hand when a tool needs it.

## Network tools

An app on the device may run Kali's network tools without root.
It asks with `X-Gh0st-Permissions=nettools` in its `.desktop` file, and
the user turns on Network tools for it in Settings > Apps, with the
password. The policy is in `isolation.md` (Root).

A tool runs as the device user with `CAP_NET_RAW` and `CAP_NET_ADMIN` and
nothing else: raw sockets, capture, interface and route changes, TUN
devices. The SDK runs one as a job (`Cx::net_tool` in `sdk.md`, the same
in C and Python); other apps speak the socket's netstrings
(`gh0st_core::nettools`).

The tools on the list (`/usr/share/gh0st/kali/net-tools`, from
`gh0st-kali`):

| Tool | Path in Kali |
|---|---|
| nmap | `/usr/bin/nmap` (it runs with `NMAP_PRIVILEGED=1`) |
| arp-scan | `/usr/sbin/arp-scan` |
| tcpdump | `/usr/bin/tcpdump` |
| tshark | `/usr/bin/tshark` |
| airodump-ng | `/usr/sbin/airodump-ng` |
| aireplay-ng | `/usr/sbin/aireplay-ng` |
| hcxdumptool | `/usr/bin/hcxdumptool` |
| bettercap | `/usr/bin/bettercap` |
| iw | `/usr/sbin/iw` |

Only `kali-linux-core` comes in the rootfs. A listed tool that isn't
installed is refused with a line saying to `apt install` it in Kali, at
the Terminal. `airmon-ng` isn't on the list: it refuses any user but root. Nor is
masscan: without root it scans but never exits.
A tool that needs root stays at the Terminal, under `gh0st kali`.

The tool sees Kali's rootfs read-only, and one writable folder: its
app's `~/.local/share/net-tools/<stem>` (`<stem>` is the name of the
app's `.desktop` file), mounted as `/data`. It starts
there, so captures land there, and the app reads them from that path.
Its `/tmp` holds 64 MiB: tmpfs is RAM, and the tool runs outside its
app's cgroup. `TMPDIR` is `/data`, so what a tool spools, as a live
`tshark` does, goes to the card instead.
Its arguments pass through as given. The full list of what it sees is in
`isolation.md` (Root).

### Wi-Fi interfaces

An app may name an interface for the run (`Cx::net_tool_on`). Before the
tool starts, the helper:

1. Refuses the interface if it carries a NetworkManager connection or the
   hotspot, or another tool holds it. A USB adapter is the one to use.
2. Sets it unmanaged in NetworkManager, if it was managed. This replaces
   `airmon-ng check kill`, which stops NetworkManager and
   wpa_supplicant for every interface.
3. Unblocks its radio in rfkill, if it was soft-blocked.
4. Puts it in monitor mode, when asked: `ip link` down, `iw` set type
   monitor, up.

The helper writes each step to `/run/gh0st-nettools/<pid>` before it
makes it, and the interface's link flags. When the tool ends, it undoes
them in reverse order: the interface back to managed mode, its flags as
they were (airodump-ng leaves an adapter promiscuous), the radio blocked
again, and NetworkManager managing it again. If the helper dies, its
file stays, and the next helper to start, or the socket unit's stop,
undoes it.

### Seeing it

The top bar shows a crosshair while any tool runs: on home, the lock and
the switcher, and over SDK apps. The switcher names the tool after its
app, as in "Scanner · nmap". Closing the page or the app hangs up the
socket. The helper then asks the tool to stop with SIGTERM, so it saves
its capture, and kills it if it is still running 2 s later. Then the
interface goes back.

The tool isn't in its app's cgroup, so pausing the app doesn't pause it.
Its output still goes through the app, though, and a paused app reads
nothing: once the socket fills, a tool with a lot of output waits. An app
whose scans should run on behind sets `X-Gh0st-Background=true`.

## On 512 MB

These should fit: nmap, the aircrack-ng suite, hcxtools, bettercap,
tcpdump and tshark, sqlmap, hydra, john, hashcat on the CPU (slow),
impacket and responder.

These are too big to be useful: Metasploit (Ruby and PostgreSQL), Burp
and ZAP (Java), Ghidra.

## Trust

Kali's own rootfs tarballs list an unsigned `SHA256SUMS`, so ours is built
from Kali's archive instead:

1. `os/build.sh kali` runs `mmdebstrap` against `http.kali.org`. apt checks
   Kali's Release against `kali-archive-keyring`, pinned in `os/lock.json`
   by its SHA-256 and the fingerprint of Kali's signing key.
2. The tarball is a release asset, `kali-YYYYMMDD`, that never becomes
   Latest.
3. `os/kali/rootfs` names it: URL, SHA-256, sizes. The `gh0st-kali` deb
   carries that file, and apt checks the deb against our repo key.
4. `gh0st kali install` gets `gh0st-kali` first if it isn't installed,
   downloads over HTTPS only,
   and unpacks nothing whose SHA-256 differs.

After install, Kali updates from Kali, with Kali's keyring, only when the
user runs `gh0st kali update`. No timer.

## Updating the rootfs

The `kali` workflow builds the rootfs once a month, and by hand. It puts the
manifest in its summary. Commit it as `os/kali/rootfs`, and the next apt
publish takes `gh0st-kali` to devices. An installed Kali keeps its own
packages: a new rootfs is for new installs.

`gh0st-kali` builds only once `os/kali/rootfs` exists.

## Remove

`gh0st kali remove` refuses while a session or a Network tool runs (a
lock in `/run/gh0st-kali`, root's alone), while anything is mounted under
the rootfs, and when it can't read the mount table. It then moves
`/var/lib/gh0st/kali`, a fixed path, aside to `kali.new` and deletes it
there, on its own filesystem only, and purges `gh0st-kali`. A remove cut
short leaves no rootfs that counts as installed, and the next install or
remove clears what is left.

Install and remove hold the same lock alone; update is a session. A
session opened during an install waits for it, saying so; a Network tool
is refused with "Kali is busy". Install syncs the unpacked rootfs to the card before it moves it
into place, so a power cut never leaves one of empty files.

## Tests

- `crates/gh0st/src/kali`: the mount plan keeps every mount inside the
  rootfs and every host file read-only but the home; the manifest refuses
  a non-HTTPS URL, a bad hash, date or size; remove refuses while a session
  holds the lock, which is root's alone; a tree goes only when nothing is
  mounted under it; a tool's tmpfs has a cap.
- By hand in the build container, as root, with `GH0ST_KALI_TARBALL`
  pointing install at a local tarball: install, a session (PID 1 of its
  own, the home, the resolver, exit codes), no host mount left, remove
  refused while a session is open, then remove.
- `crates/gh0st/src/kali/radio.rs`: an interface made ready is put back
  step for step, a connected one or one another tool holds is refused
  untouched, a dead helper's job is found. `gh0st_core::nettools`: the request and frames round trip,
  and a broken stream is refused. `helper.rs`: the grant takes the
  password.
- `crates/gh0st-app/tests/net_tool.rs`: the password asked once, a wrong
  one asked again, a cancel, an interface, each refusal's code, a
  malformed request said and not sent, the password asked again after a
  page over it closes, against
  `testing::FakeNetTools`. The tour in `crates/gh0st-app-c` runs a tool in
  C, C++ and Python.
- By hand in the build container, as root: a fake app's cgroup, the
  refusals, an `nmap -sS`, the tool's caps (`0x3000` in every set,
  `NoNewPrivs` 1, UID 1000), `/etc/shadow` refused, `/etc` read-only,
  `/data` writable, a hang-up stops the tool, no job or mount left.
- On the device: install over Wi-Fi, the tile, `nmap -sS`, monitor mode on
  a USB adapter, a scan behind another app and through dark and lock, idle
  unchanged with Kali installed, nothing left after remove. Network tools:
  refused without the grant and with a wrong password, `nmap -sS` from a
  sandboxed app, `airodump-ng` on a USB adapter with wlan0's Wi-Fi up and
  the adapter managed again after, a blocked radio blocked again after,
  the app killed mid-scan, the mark and the switcher.
