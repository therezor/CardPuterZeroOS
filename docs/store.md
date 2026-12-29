# The Store

The Store installs CardputerZero apps: the ones M5Stack lists in its own
AppStore, from the same packages. It replaces M5's AppStore, which the image
carried repacked as `gh0st-m5-appstore`. Migration `0002-store` removes that
from devices that had it.

## What was wrong with M5's

Read from its source (`CardputerZero/Store` at 1ceeaed7, the commit
launcher-v0.6.111 pins) and measured on the device (`hardware-facts.md`):

- It takes about 100 s from open to the list, and holds 57 MB PSS there.
- On screen and idle, one thread spins a whole CPU core.

- **On every open** it wipes its cache and downloads the 754 KB catalog
  again, uncompressed and with no ETag. Then it fetches all 179 icons, 6.6 MB
  of PNGs up to 512 px, and decodes each in full.
- It runs `dpkg-query` twice per app: 358 processes, about 30 s on a device.
- It loads two Noto CJK faces, 46 MB of font files. The serif one is unused.
- It keeps every deb it downloads, forever.
- The default catalog URL redirects to plain HTTP. The only check on a deb
  is an MD5 from that same unsigned file. The catalog's SHA-256 is ignored.
- It asks the password for every action, and shows one app per screen.
- "Update available" is a string compare, so an older version counts too.

## How ours works

```text
Store app ──> gh0st-helper store-install ──> /run/gh0st-store/job ──> gh0st-store.service
gh0st store job: refresh ──> M5's registry.json ──> catalog, about, icons in /var/lib/gh0st/store
                 install ──> deb from the same server ──> SHA-256 ──> apt-get install ./x.deb
Store app: reads those files and watches them with inotify
```

- **The engine reads M5's catalog itself.** It fetches M5's
  `registry.json` over HTTPS and turns it into a small line format: the
  catalog, the descriptions and a pack of 48 px icons. No server of ours
  sits between the device and M5.
- **One of M5's two servers gives everything**: the list, the icons, the
  screenshots and the debs. It is GitHub, or in China M5's copy on Alibaba
  Cloud, as GitHub is often out of reach there. Each deb must match the
  size and SHA-256 the list gives for it.
- **The device downloads little.** A refresh fetches the registry, about
  1.2 MB (less compressed). Icons download once each, about 45 KB, and
  are kept at 48 px; an icon downloads again only when its URL or the
  app's version changes. The same icon on M5's other server counts as
  the same URL.
  Screenshots come one at a time, when the user opens them, and are kept
  in a 4 MB cache.
- **No network at open.** The Store shows the list it has. It refreshes
  when the user asks, before each install, and with the daily update
  check when that is on.
  Every engine run then posts one notice, "3 app updates" with the first
  two names, that opens the Store, or removes it when none are left. Enter
  leaves it (`until=poster`). The same news keeps its time, so a dismissed
  notice stays dismissed.
- **apt installs.** `apt-get install ./app.deb` resolves dependencies from
  our sources: our repo, and Debian's `main` and `non-free`, for an app
  such as Fuse that needs `spectrum-roms`. A deb is deleted once installed.

### Every app M5 lists

The Store lists every app in M5's catalog. The engine leaves out only an
entry it can't read: see Left out, below. It does not judge what an app
does.

- **An app whose dependencies can't be met is listed.** Its install fails
  before anything changes, and the Store says it needs a package Gh0st OS
  lacks. apt's own words are in the engine's `state` (`detail`).
- **A name is only a name.** An app named like a Debian package, such as
  `loki`, is listed as a plain app. Before an install or Update all, the
  Store asks `apt-cache madison` about the names. If a system source has
  one, it asks "Replace Loki?" first: the install replaces the system
  package. A system update never puts it back over the app: the update
  engine keeps an app in the launcher's folder where it is
  (`updates.md`, Check). A Debian
  package installed under an app's name shows in the Store as that app,
  Installed.
- **An app may use tools it doesn't ask for.** Apps are written on stock
  Raspberry Pi OS, which has more installed. The image ships the small
  ones apps reach for (`gpg`, `alsa-utils`, `zstd`, `xz-utils`, `bzip2`;
  docs/image-build.md). Anything else the user installs from a terminal.

### What is checked, and what isn't

The registry comes over HTTPS from `raw.githubusercontent.com`, or from
M5's bucket in China, and redirects to plain HTTP are refused. Nothing
signs it: HTTPS is what keeps it unchanged on the way. With China's copy
the SHA-256s come from the server that has the debs, so they catch a
damaged download, not a changed server. Each deb must match M5's SHA-256
and size, and its control file must name the package and version the
catalog lists. Screenshots carry no hash: one must be a 320x170 PNG under
2 MB. Nothing vets an app. M5 merges version updates without review, and a
package's maintainer scripts run as root at install. Every app then runs
in its own sandbox (`isolation.md`).

The flags are M5's own permission words, as its registry gives them:
`service` (its `background_service`), `network`, `camera`, `microphone`,
`hardware`, `display` and `imu`. The app's page shows them.

## Reading M5's registry

`gh0st_core::registry` reads it. M5's registry is untrusted input:

- **Sources.** The registry from `raw.githubusercontent.com` (M5's own URL
  redirects to plain HTTP), or M5's China copy, which lists the same apps;
  `schema_version` 2 only. When China goes first, its copy is read alone
  and GitHub isn't asked. Otherwise the copy only adds each deb's URL
  there, taken when its SHA-256 matches GitHub's. Which goes first, and
  when the other stands in, is under Refresh.
- **Hosts.** Every URL must be HTTPS on a host of its registry's. GitHub's:
  M5's release for debs, `raw.githubusercontent.com/CardputerZero/` for
  art. China's: M5's OSS bucket for both.
- **Left out**, each logged with its reason: an entry without a valid
  package name, SHA-256, size or deb URL, a package listed twice (both
  entries), one that isn't a deb, one whose deb's file name says an
  architecture other than `arm64` or `all`, and one whose version isn't
  one. A deb whose own package or version differs from the registry's is
  listed, and the install refuses it.
- **Text.** Control characters go, fields are capped, markdown becomes
  plain paragraphs. A field in Chinese or Japanese is taken from M5's `en`
  locale when there is one.
- **The JSON reader** (`gh0st_core::json`) caps the input at 16 MB and the
  nesting at 32, and never indexes past the end. A mutation test feeds it
  broken registries.
- **A bad run changes nothing.** A registry that doesn't parse, lists no
  apps, or lists fewer than half the apps of the catalog on the device
  leaves the old catalog, about and icons as they are.

`os/store/mirror.py` turns the same registry into a signed catalog on our
Pages for engines that read that, by the same rules, plus the debs' own
facts. `gh0st_core::registry`'s tests read its fixture registry and check
the result against `testdata/`.

## Files

All in `/var/lib/gh0st/store`, written only by the engine, as root:

| File | What |
|---|---|
| `catalog` | the apps |
| `about` | each app's description and screenshots |
| `icons` | the icon pack |
| `icon-cache/` | each app's icon at 48 px, `<package>.<key>.png`, the key from its URL and version; empty when it wasn't a usable PNG |
| `state` | the last run: `refreshed`, `ended`, `op`, `outcome`, `packages`, `failed`, `detail` |

`/run/gh0st-store` holds `progress` (the update engine's format) and `job`,
what the helper asked for. Debs download to `/var/cache/gh0st/store`.

### The catalog

UTF-8, one record a line. Unknown keys are skipped, so an older device
reads a newer catalog. A bad `app` line fails the whole file.

```text
gh0st-store 1
date 1763870000
expires 1766462000
about <sha256> <bytes>
icons <sha256> <bytes>
app	<package>	<version>	<size>	<sha256>	<category>	<flags>	<title>	<summary>	<author>	<licence>	<url>	<cn-url>	<share>	<desktop>
```

`date` is when the engine built it. Past `expires`, 30 days later, the
engine won't install from it; the Store still lists and removes apps.
`about` and `icons` give the SHA-256 and size of the files beside it. The
engine writes the catalog, parses it back and only then moves it in.

`app` fields are tab-separated, always all 14: released engines need at
least 13. A catalog built from China's copy has the China URL in `url`
too. `flags` is a comma list of M5's words, or `-`; a word this
build doesn't know is skipped. `desktop` is the stem of the `.desktop`
file the deb installs. M5's registry doesn't name it, so it is empty, and
the stem comes from dpkg's file list (`/var/lib/dpkg/info/<package>.list`,
`gh0st_core::store::desktop_of`) once the app is installed: Enter opens
it, and a removal reads it first to take the app off the unsandboxed
list. An `app-pin` line reads as `app`, and fields past `desktop` are
ignored. `gh0st_core::store` reads and writes it.

`about` has one app a line: the package, its description with `\n` for a
paragraph, then `<sha256> <url>` for each screenshot, all tab-separated.
`-` in place of the hash means none to check, as with every screenshot
M5 lists.

`icons` is `gh0st-icons 1`, then `<package> <offset> <length>` lines, a
blank line, and the PNGs back to back.

## The engine and the helper

`gh0st store job` runs as root in `gh0st-store.service`, as the update
engine does. It takes the update engine's lock without waiting: when that
is held, the run ends as `locked`. The app never runs it itself.

| Helper verb | Password | Does |
|---|---|---|
| `store-refresh [--mirror auto\|github\|china]` | no | builds the catalog from M5's registry |
| `store-install [--mirror auto\|github\|china] PKG[=VER]...` | yes | installs or updates; with VER, only that version |
| `store-remove PKG` | yes | removes, refusing if apt would remove anything else |
| `store-upgrade [--mirror ...]` | yes | updates every app with a newer version |

The helper checks each name against Debian's grammar and the engine's
catalog, refuses while an engine runs, writes `job` and starts the unit.
The engine reads `job` once and deletes it. The password has the helper's
5-minute grace, so a run of installs asks once. Debian version order
(`gh0st_core::debver`) decides what is an update.

- **Refresh.** curl fetches M5's registry (HTTPS only, compressed) by the
  job's mirror:
  - China, or Auto in a Chinese time zone: the China copy, and GitHub's
    when that fails or lists nothing.
  - Auto elsewhere: GitHub's and the China copy (30 s at most, no retry:
    it is optional), and the China copy alone when GitHub's fails.
  - GitHub: GitHub's only.

  The daily check runs as root and doesn't read the user's setting: it
  uses Auto. The engine builds the catalog, `about` and the
  icon pack in a temporary folder. Icons the cache
  lacks download in one `curl --parallel` run, at most 2 MB each, and are
  shrunk to 48 px under a pixel cap (`gh0st_ui::image::shrink_png`). An
  icon that fails is left out, never the refresh. The catalog moves in
  last, so a failure leaves the old set whole. `about` and `icons` move
  only when they changed. `GH0ST_STORE_REGISTRY` and
  `GH0ST_STORE_CN_REGISTRY` point a test or host run at another URL or a
  file.
- **Install.** The catalog is refreshed first, as M5 deletes an app's
  deb once it publishes the next version. A failed refresh leaves the old
  catalog in use, but never an expired one, nor China's when the user
  chose GitHub. An app whose version moved
  from the one the user saw ends as `changed`, and the Store shows the new
  one. Each app is its own apt transaction: the deb downloads to
  `/var/cache/gh0st/store/<sha256>.part` (root only, resumed after a
  failure), must match the catalog's SHA-256 and, by `dpkg-deb -f`, its
  package and version. Then `apt-get -s install --no-remove ./<sha256>.deb`
  checks dependencies and space, and the real run follows. An app whose
  install would upgrade a Gh0st OS package waits: "Update Gh0st OS
  first", since Updates installs the system as a whole. When a
  dependency is missing, lists over a day old, or older than an apt source,
  are fetched again. The deb is deleted after.
- **Remove.** Only an app the catalog lists, and only when apt's simulation
  removes nothing else.
- `state` gains `ended`, so two runs that end alike still differ.

Tests: `crates/gh0st/tests/store_sim.rs` runs the engine with a fake curl
that serves a folder for M5's servers, and a fake dpkg-deb, apt-get and
apt-mark. Real installs were checked as root in the build container:
acidzero with its dependencies on empty lists in 23 s, zero-weather from the
China mirror, an unlisted app and a system package refused, a removal.

## The app

`crates/gh0st-store`, binary `gh0st-store`. `examples/mockups.rs` renders
every screen into `mockups/store`.

**Home.** Tiles, as home's grid: Updates with its count, My apps, All
apps, then a tile per category with its own icon. The menu's "Categories
as" turns them into a list with app counts (`gh0st.store.layout`). Enter
opens one. Find (6 or s, as on the home screen) searches every app by name,
share code, summary and author. With updates waiting, Find moves to 5 and
7 updates them all.

**A list.** Several apps on screen: icon, name, summary, and a tag for
Installed, Update, a percent or Queued. Left and Right step to the next
category.

**An app's page.** The icon, name, author, version and size, a pill for
Installed or Update, then a blue pill for each of M5's permission words. Under the screen sit what it can do: Shots, the main action
(Install, Update or Open, which Enter does too) and Delete, held. While it
works the main chip shows the percent. One chip goes on 6, two on 5 and 7,
three on 5, 6 and 7.

| Key | Home | A list | App page | Screenshot |
|---|---|---|---|---|
| Enter | open the tile | open the app's page | install, update or open | try again |
| Arrows | move | move; Left and Right, the category | scroll the description | the previous or next one |
| 5, 6, 7 | Find; Update all | Find; Update all | Shots, the main action, Delete | |
| s, u, r | find, update all, refresh | the same | | |
| Esc | hold to close | back home | back to the list | back to the page |

With a pointer, a press on a screenshot's left or right half shows the
previous or next one.

On an app's page the top bar names the app. The menu (8) has Find, Update
all, Refresh, Download from (Auto, GitHub, China; `gh0st.store.mirror`;
the list and its pictures too, from the next refresh) and Categories as.
Help opens with an About section that says the Store lists every app in
M5's catalog, read straight from M5, that each download must match M5's
SHA-256, that Gh0st doesn't review them, and that each runs in its own
sandbox. Auto picks China's mirror in a Chinese time zone, as M5's Store
does, with no network call.

An install runs in a system unit, so it carries on when the user leaves the
page or closes the app. Installs asked for meanwhile queue in the app. On
its first start the Store deletes M5's cache, `~/.cache/cardputerzero-appstore`,
which held every deb it downloaded, and says how much came back.

**Budgets.** A first frame from the cache in under 150 ms. No wakeups at
idle. Icons decode only for rows near the selection, 20 px, at most 24 kept.
One screenshot in memory. No CJK font. Titles are in English; M5's
`zh-CN` and `ja` text is not shown. PSS is measured against M5's Store
with `scripts/measure.sh` and recorded in `hardware-facts.md`.
