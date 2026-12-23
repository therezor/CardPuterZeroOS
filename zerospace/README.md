# ZeroSpace OS

A fork of [Gh0st OS](https://github.com/therezor/CardPuterZeroOS) for the
M5Stack CardputerZero, with the features of Grid Home / ZeroSpace Launcher
carried over and a check that our own apps run on it.

All our work is on the `zerospace` branch. `main` stays equal to upstream, so
upstream changes merge without a fight:

```sh
git remote add upstream https://github.com/therezor/CardPuterZeroOS.git
git fetch upstream && git checkout main && git merge upstream/main
git checkout zerospace && git merge main
```

Our files live in `zerospace/`, plus a few small, named changes to upstream
files. Each change is listed in `zerospace/docs/CHANGES.md`.

## What is here

| Path | What |
|---|---|
| `zerospace/docs/AUDIT.md` | Grid Home features against Gh0st OS, checked in the code |
| `zerospace/docs/APP_COMPAT.md` | How our apps fare on Gh0st OS, and what to fix |
| `zerospace/docs/CHANGES.md` | Every change to an upstream file |
| `zerospace/tools/compat_check.py` | Checks an app folder, a .deb or a .desktop file |
| `packaging/palettes/NOVA.palette` | The NOVA theme, teal and cream on brown |

## Check an app

```sh
python3 zerospace/tools/compat_check.py path/to/app-folder
python3 zerospace/tools/compat_check.py path/to/app_1.0.0_all.deb
python3 zerospace/tools/test_compat_check.py      # the checker's own tests
```

BREAK means it fails as written. CHECK means test it on the device. INFO needs
no action.

## Order of work

1. NOVA palette (done)
2. Tailscale page in Settings
3. Bluetooth auto-connect and order, Wi-Fi priority
4. Microphone and Audio pages
5. PIN lock and SSH keys only
6. Alt+Tab
7. Space look and the Space Grotesk font
8. Image: our apps preinstalled, built by GitHub Actions, with an Imager list
