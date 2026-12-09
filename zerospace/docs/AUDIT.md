# Audit: Grid Home against Gh0st OS

Checked in the code of Gh0st OS v0.6.0 (commit d8f06cc), 2026-12-07.

| Grid Home feature | Gh0st OS | Evidence | Work |
|---|---|---|---|
| 4x2 grid, scrolls down | Has it | `theme.rs` `cols: 4, rows: 2`; `Layout` is Grid, List or Row | none |
| Search | Has it | S key on home (README) | none |
| Pin, move pins, hide | Has it | `apps.rs` `move_pin`, hidden apps in Settings > Apps | none |
| Folders | Has it, we lacked it | CHANGELOG v0.5.2 | none |
| F, Z, X, C to move | Has it | README keys table | none |
| Alt+Tab | Fn+K only. A Tab tap opens the switcher too | `run.rs` `on_key`, `open_switcher` | add Alt+Tab. The key event already carries `alt` |
| Lock screen, own picture | Has it | wallpapers: Aurora, Contour, own photo | none |
| PIN lock | No. The lock asks the account password | `config.rs` `LOCK_PASSWORD` | add a PIN mode. Wrong-try waits exist already |
| NOVA theme | Palettes are files | `design.md` custom colour schemes | done: `NOVA.palette` |
| Starfield, Orbit layout | No | `Layout` has no Orbit | later, cosmetic |
| Nothing-style font | No. Inter and Terminus, baked in | `theme.rs` `Fonts`, `build.rs` | later. A font means a build change |
| Space radar while scanning | No | none | later, cosmetic |
| Tailscale | No | no match in code or docs | port |
| Bluetooth auto-trust | On pairing only | `bluez.rs` `trust` | extend |
| Bluetooth auto-connect at boot | Audio devices only | `session/bluetooth.rs` needs "it plays sound" | extend to controllers, keyboards |
| Bluetooth hidden, device order | No | none | port |
| Wi-Fi priority, first at boot | No | `SavedWifi` page has no order | port |
| Microphone settings | Per-app switch only | `Sound` page: Output, Volume, Mute, System sounds | port as a Microphone page |
| Audio: codec level, test, restore | No | same | port |
| SSH on or off | Has it | `Privacy` page, SSH toggle | none |
| SSH keys only | No | no match | port |
| Private Wi-Fi address | Has it | `net.rs` `mac_label` | none |
| HDMI mirror of the small screen | Different: its own sway desktop | `docs/desktop.md` | low priority |
| fb_load stuck logo, dark boot logo | Not needed: own boot screen | v0.6.0 boot animation | none |
| Tab to search, hold Tab to lock | Tab tap opens the switcher, hold locks | `run.rs` | keep upstream's |

## Reading the table

"Has it" means the code shows the feature working the way Grid Home does.
"Port" means the feature is absent and worth bringing over. Cosmetic items go
last. Nothing here was run on a device: it is a read of the source.
