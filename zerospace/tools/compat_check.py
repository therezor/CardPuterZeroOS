#!/usr/bin/env python3
"""Check a CardputerZero app against the rules of Gh0st OS.

Usage:  compat_check.py PATH [PATH ...]
PATH is an app folder, a .deb, or one .desktop file.

It reads the files and looks for things Gh0st OS treats differently from
the stock image. It does not run the app. Exit code 1 if any BREAK is found.

BREAK  the app will fail as written.
CHECK  the app may misbehave. Test it on the device.
INFO   good to know, nothing to fix.
"""
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile

SHELL_SYMBOLS = re.compile(r"[|&;<>$`\\]")
EXEC_PREFIXES = ("bash", "python3", "vim", "vi", "nano", "sh")
SKIP_DIRS = {".git", "node_modules", "__pycache__", "docs", "doc", "tests", "test", "testdata"}
TEXT_EXT = {".py", ".c", ".h", ".cpp", ".cc", ".hpp", ".rs", ".sh", ".desktop", ".service", ".conf", ""}
# Install-time scripts run as root through apt, outside any sandbox.
MAINTAINER = {"preinst", "postinst", "prerm", "postrm", "config", "rules", "control"}

# (id, severity, regex, message). Matched per line of runtime files.
RULES = [
    ("root", "BREAK", r"\b(sudo|pkexec|doas)\b",
     "No app gets root on Gh0st OS. sudo and pkexec fail. Do root work in a .deb postinst, or ask the user to use the Terminal."),
    ("apt", "BREAK", r"\bapt(-get)?\s+(install|update|upgrade|remove)\b",
     "apt needs root, so it fails inside an app. Declare the package in the .deb Depends line instead."),
    ("rootpath", "CHECK", r"(?<![A-Za-z0-9_.~])/root/",
     "Hard-coded /root. On Gh0st OS the app runs as the user (UID 1000) and root is locked. Use $HOME or the app's own folder."),
    ("systemctl", "CHECK", r"\bsystemctl\s+(?!--user)",
     "System units need root. Only 'systemctl --user' works from an app."),
    ("ssh", "CHECK", r"(\.ssh\b|id_rsa|id_ed25519|ssh-keygen|authorized_keys|\bssh\s+-)",
     "In the sandbox ~/.ssh is empty. Keep the app's key in its own folder (~/.config/<app>/), or turn Isolation off in Settings > Apps."),
    ("esc", "CHECK", r"(==\s*27\b|==\s*['\"]\\x1b['\"]|\bKEY_ESC\b|case\s+27\s*:|\bord\(['\"]\\x1b['\"]\))",
     "Gh0st's terminal opens its menu on an Esc tap. The app only gets Esc from Fn+Esc. Give 'back' a second key (Backspace or Ctrl+Q)."),
    ("size45", "CHECK", r"(\b(COLS|COLUMNS|WIDTH|SCREEN_W|W)\s*=\s*45\b|\b(ROWS|LINES|HEIGHT|SCREEN_H|H)\s*=\s*10\b|\b45\s*[x*]\s*10\b)",
     "Hard-coded 45x10 screen. Gh0st's terminal shows 53x12 (Fit) or an 80x24 grid you pan (Magnify). Read the size at run time."),
    ("color256", "INFO", r"(38;5;|48;5;|38;2;|48;2;)",
     "256-colour and RGB codes turned the stock terminal pink. Gh0st's terminal draws them. The 16 basic colours are safe on both."),
    ("input", "CHECK", r"(libevdev|/dev/js\d|joystick|gamepad|list_devices\()",
     "A sandboxed app gets one keyboard and no other input device. For a gamepad, add X-Gh0st-Permissions=keyboard to the .desktop file."),
    ("kbdev", "INFO", r"(platform-3f804000|cardputer-zero-internal|APPLAUNCH_LINUX_KEYBOARD_DEVICE|LV_LINUX_KEYBOARD_DEVICE)",
     "Reads the device keyboard by its usual path. Fine: a sandboxed app gets its own keyboard there, and the shell types into it while the app is in front."),
    ("stock", "CHECK", r"(M5CardputerZero-APPLaunch|applaunch-grid|gridhome|APPLaunch\.service|config/APPLaunch)",
     "Uses the stock or Grid Home launcher's own files. Gh0st OS has none of them. Only the .desktop folder and icons are shared."),
    ("pidesktop", "CHECK", r"(lightdm|fb-mirror|fbmirror|\.config/autostart|/etc/xdg/autostart|xdotool|startx|raspi-config)",
     "Gh0st's HDMI desktop is sway, started from the Desktop app. The Pi desktop's autostart and X11 tools are not there."),
    ("fbload", "CHECK", r"\bfb_load\b",
     "Gh0st has its own boot splash. fb_load is only a fallback and no longer holds the panel."),
    ("camera", "INFO", r"(rpicam|libcamera|picamera|/dev/video)",
     "Gh0st pins libcamera and replaces M5's Camera. The Camera switch in Settings > Apps turns the sensor off. Test on the device."),
    ("tailscale", "CHECK", r"\btailscale\b",
     "tailscale up and down need root, so they fail in a sandbox. Run them from the Terminal until Settings has a Tailscale page."),
    ("lockedhome", "CHECK", r"(\.bashrc|\.bash_profile|\.profile\b|\.local/bin|~/bin\b|\.inputrc)",
     "These paths are read-only inside the sandbox. Writing there fails."),
    ("server", "INFO", r"(0\.0\.0\.0|socketserver|http\.server|\.bind\()",
     "A server keeps the network by default. If the user turns Network off for the app, it only sees loopback."),
    ("fkeys", "INFO", r"(KEY_F\d|curses\.KEY_F)",
     "F1 to F12 and Alt reach apps in Gh0st's terminal (Fn+1 to Fn+0 are F1 to F10). Not measured on the device yet."),
]
FB_FIXED = re.compile(r"/dev/fb(_lcd|1)\b")
FB_ENV = "LV_LINUX_FBDEV_DEVICE"
# A line that runs something, as opposed to one that only mentions sudo in a message.
EXEC_HINT = re.compile(
    r"(subprocess|os\.system|os\.popen|\bpopen\s*\(|\bsystem\s*\(|\bexec[lv]p?e?\s*\(|"
    r"\[\s*['\"](sudo|pkexec|doas)['\"]|check_output|check_call|\.call\(|\.run\(|run_cmd|\brun\(|"
    r"^\s*(sudo|pkexec|doas)\b|\$\(\s*sudo|&&\s*sudo|;\s*sudo|\|\s*sudo)")
WRITE_HINT = re.compile(r">|write|open\(|\btee\b|\bcp\b|\binstall\b|\bln\b|\bmv\b|append")
# Rules that only matter inside gh0st-term (Terminal=true).
TERMINAL_ONLY = {"esc", "size45"}
MESSAGE_ONLY = ("Only mentioned in text (a hint or message), not run. Check that the step it "
                "tells the user to take still works without root.")


class Report:
    def __init__(self):
        self.items = []  # (severity, rule, where, message)

    def add(self, sev, rule, where, msg):
        self.items.append((sev, rule, where, msg))


def parse_desktop(path):
    out = {}
    with open(path, encoding="utf-8", errors="replace") as f:
        for line in f:
            if "=" in line and not line.startswith("#"):
                k, v = line.split("=", 1)
                out.setdefault(k.strip(), v.strip())
    return out


def check_desktop(path, root, rep, label=None):
    d = parse_desktop(path)
    where = label or os.path.relpath(path, root)
    if d.get("Type") != "Application":
        rep.add("BREAK", "desktop", where, "Type must be Application, or the launcher drops the entry.")
    ex = d.get("Exec", "")
    first = ex.split()[0] if ex.split() else ""
    if SHELL_SYMBOLS.search(ex):
        rep.add("BREAK", "desktop", where, f"Exec has a shell symbol (| & ; < > $ \\ `): {ex!r}. Point it at a script instead.")
    if first and not (first.startswith("/") or first in EXEC_PREFIXES):
        rep.add("BREAK", "desktop", where, f"Exec must start with an absolute path or one of {', '.join(EXEC_PREFIXES)}: {first!r}.")
    icon = d.get("Icon", "")
    if not icon:
        rep.add("CHECK", "desktop", where, "No Icon. Gh0st shows a letter badge, and the stock launcher drops the entry.")
    elif not icon.startswith("gh0st:") and not icon.startswith("/"):
        want = os.path.join(root, "usr/share/APPLaunch", icon)
        loose = os.path.basename(icon)
        found = os.path.exists(want) or any(loose in fs for _, _, fs in os.walk(root))
        if not found:
            built = "usr/share/APPLaunch" in path.replace(os.sep, "/")
            rep.add("CHECK" if built else "INFO", "desktop", where,
                    f"Icon {icon!r} not found in this folder. Needs usr/share/APPLaunch/{icon}, a 100x100 PNG."
                    + ("" if built else " This is a source tree: scan the built .deb for a firm answer."))
    term = d.get("Terminal", "false").lower() == "true"
    if not term:
        rep.add("INFO", "desktop", where,
                "Terminal=false: a full-screen app. It gets its own virtual keyboard. Gamepads need X-Gh0st-Permissions=keyboard.")
    if term and d.get("Sysplause", "").lower() != "false":
        rep.add("INFO", "desktop", where, "Add Sysplause=false so the launcher returns at once when the app exits.")
    return d


def heredoc_desktops(path):
    """Desktop entries written by a build script, as (text, line number)."""
    try:
        with open(path, encoding="utf-8", errors="strict") as f:
            lines = f.read().splitlines()
    except (UnicodeDecodeError, OSError):
        return []
    out = []
    for i, line in enumerate(lines):
        if "[Desktop Entry]" in line and line.strip() != "[Desktop Entry]":
            # printf '%s\n' '[Desktop Entry]' 'Name=X' ... with \ continuations
            chunk, j = line, i
            while chunk.rstrip().endswith("\\") and j + 1 < len(lines):
                j += 1
                chunk += " " + lines[j]
            toks = re.findall(r"'([^']*)'|\"([^\"]*)\"", chunk)
            parts = [a or b for a, b in toks]
            block = [t for t in parts if t == "[Desktop Entry]" or re.match(r"^[A-Za-z][A-Za-z0-9-]*=", t)]
            if len(block) > 1:
                out.append(("\n".join(block) + "\n", i + 1))
            continue
        if line.strip() == "[Desktop Entry]":
            block = [line.strip()]
            for nxt in lines[i + 1:]:
                if re.match(r"^\s*[A-Za-z][A-Za-z0-9-]*(\[[^\]]+\])?=", nxt):
                    block.append(nxt.strip())
                else:
                    break
            out.append(("\n".join(block) + "\n", i + 1))
    return out


def scan_file(path, root, rep, state):
    base = os.path.basename(path)
    ext = os.path.splitext(base)[1].lower()
    if ext not in TEXT_EXT or base in MAINTAINER or base.endswith(".md"):
        return
    try:
        with open(path, encoding="utf-8", errors="strict") as f:
            lines = f.read().splitlines()
    except (UnicodeDecodeError, OSError):
        return
    where = os.path.relpath(path, root)
    compiled = state["compiled"]
    for n, line in enumerate(lines, 1):
        s = line.strip()
        if s.startswith("#") and ext in ("", ".py", ".sh"):
            continue
        for rid, sev, rx, msg in compiled:
            if rid in TERMINAL_ONLY and state["mode"] == "graphic":
                continue
            if rx.search(line):
                if rid in ("root", "apt") and not EXEC_HINT.search(line):
                    sev, msg = "CHECK", MESSAGE_ONLY
                if rid == "lockedhome" and not WRITE_HINT.search(line):
                    continue
                rep.add(sev, rid, f"{where}:{n}", msg)
        if FB_FIXED.search(line):
            state["fb_fixed"].append(f"{where}:{n}")
    if any(FB_ENV in l for l in lines):
        state["fb_env"] = True


def check_deb(path, rep):
    if not shutil.which("dpkg-deb"):
        sys.exit("dpkg-deb not found: install dpkg, or unpack the .deb and pass the folder.")
    tmp = tempfile.mkdtemp(prefix="compat-")
    subprocess.run(["dpkg-deb", "-x", path, tmp], check=True)
    ctl = subprocess.run(["dpkg-deb", "-f", path], capture_output=True, text=True).stdout
    for line in ctl.splitlines():
        if line.startswith("Depends:") and re.search(r"applaunch-grid|gridlauncher|gridhome", line):
            rep.add("BREAK", "deb", os.path.basename(path),
                    "Depends on Grid Home or Grid Launcher. Gh0st OS is the launcher: drop this dependency.")
        if line.startswith("Depends:") and "applaunch" in line and "applaunch-grid" not in line:
            rep.add("INFO", "deb", os.path.basename(path), "Depends on applaunch: Gh0st provides it, so this installs.")
    for dirpath, _, files in os.walk(os.path.join(tmp, "usr/share/applications")):
        for f in files:
            rep.add("CHECK", "deb", os.path.basename(path),
                    "Installs into /usr/share/applications. Put the .desktop file in /usr/share/APPLaunch/applications.")
            break
    return tmp


def run(paths):
    rep = Report()
    state = {
        "compiled": [(r, s, re.compile(x), m) for r, s, x, m in RULES],
        "fb_fixed": [],
        "fb_env": False,
        "mode": "unknown",
    }
    cleanup = []
    for p in paths:
        root = p
        if p.endswith(".deb"):
            root = check_deb(p, rep)
            cleanup.append(root)
        elif p.endswith(".desktop"):
            check_desktop(p, os.path.dirname(p) or ".", rep)
            continue
        if not os.path.isdir(root):
            sys.exit(f"{p}: not a folder, .deb or .desktop file")
        walked = []
        for dirpath, dirs, files in os.walk(root):
            dirs[:] = [d for d in dirs if d not in SKIP_DIRS]
            walked += [os.path.join(dirpath, f) for f in files]
        # First pass: which kind of app is this? Terminal=true apps run in
        # gh0st-term, Terminal=false ones draw the panel themselves.
        terms = []
        for full in walked:
            if full.endswith(".desktop"):
                terms.append(check_desktop(full, root, rep).get("Terminal", "false").lower() == "true")
            elif full.endswith(".sh"):
                for text, n in heredoc_desktops(full):
                    tmp = tempfile.NamedTemporaryFile("w", suffix=".desktop", delete=False)
                    tmp.write(text)
                    tmp.close()
                    label = f"{os.path.relpath(full, root)}:{n}"
                    terms.append(check_desktop(tmp.name, root, rep, label).get("Terminal", "false").lower() == "true")
                    os.unlink(tmp.name)
        state["mode"] = "unknown" if not terms else ("term" if any(terms) else "graphic")
        for full in walked:
            scan_file(full, root, rep, state)
        if state["mode"] == "graphic":
            rep.add("INFO", "mode", os.path.basename(root.rstrip("/")) or ".", "Terminal=false app: Esc and the screen size are the app's own. "
                    "gh0st-term's Esc menu and 53x12 grid do not apply.")
    if state["fb_fixed"] and not state["fb_env"]:
        rep.add("CHECK", "fbpath", state["fb_fixed"][0],
                f"Hard-coded panel path ({len(state['fb_fixed'])} places) and no {FB_ENV}. "
                f"Read ${FB_ENV}: the shell sets it to the real panel.")
    for c in cleanup:
        shutil.rmtree(c, ignore_errors=True)
    return rep


def show(rep, as_json=False):
    order = {"BREAK": 0, "CHECK": 1, "INFO": 2}
    groups = {}
    for sev, rule, where, msg in rep.items:
        groups.setdefault((sev, rule, msg), []).append(where)
    if as_json:
        print(json.dumps([{"severity": s, "rule": r, "message": m, "where": w}
                          for (s, r, m), w in groups.items()], indent=1))
        return
    for (sev, rule, msg), wheres in sorted(groups.items(), key=lambda kv: (order[kv[0][0]], kv[0][1])):
        print(f"[{sev}] {rule}: {msg}")
        for w in wheres[:4]:
            print(f"        {w}")
        if len(wheres) > 4:
            print(f"        ... and {len(wheres) - 4} more")
    counts = {s: sum(1 for i in rep.items if i[0] == s) for s in order}
    print(f"\n{counts['BREAK']} BREAK, {counts['CHECK']} CHECK, {counts['INFO']} INFO")


def main(argv):
    args = [a for a in argv if not a.startswith("--")]
    if not args:
        print(__doc__)
        return 2
    rep = run(args)
    show(rep, "--json" in argv)
    return 1 if any(i[0] == "BREAK" for i in rep.items) else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
