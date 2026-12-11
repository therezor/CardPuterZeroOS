"""Tests for gh0st-app-check: python3 -m unittest discover -s skills/gh0st-app/tools/tests"""

import contextlib
import importlib.machinery
import importlib.util
import io
import json
import lzma
import os
import shutil
import struct
import tarfile
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
TOOL = os.path.join(HERE, "..", "gh0st-app-check")
FIXTURES = os.path.join(HERE, "fixtures")
STARTERS = os.path.join(HERE, "..", "..", "starter")

_loader = importlib.machinery.SourceFileLoader("gh0st_app_check", TOOL)
_spec = importlib.util.spec_from_loader(_loader.name, _loader)
check = importlib.util.module_from_spec(_spec)
_loader.exec_module(check)


def run(*args):
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        code = check.main(list(args) + ["--json"])
    return code, json.loads(out.getvalue())


def messages(result, level=None):
    return [f["where"] + "  " + f["message"] for f in result["findings"]
            if level is None or f["level"] == level]


def build_deb(src, path, modes=None):
    """A .deb from a fixture tree: DEBIAN/ is the control part."""
    modes = modes or {}

    def tar_of(root, only_debian):
        buf = io.BytesIO()
        with tarfile.open(fileobj=buf, mode="w") as t:
            for dirpath, dirnames, filenames in os.walk(root):
                rel_dir = os.path.relpath(dirpath, root)
                if only_debian != rel_dir.startswith("DEBIAN"):
                    if not only_debian and rel_dir == ".":
                        dirnames[:] = [d for d in dirnames if d != "DEBIAN"]
                    else:
                        continue
                dirnames[:] = [d for d in dirnames if only_debian or d != "DEBIAN"]
                for fn in filenames:
                    full = os.path.join(dirpath, fn)
                    rel = os.path.relpath(full, root)
                    name = "./" + (rel[len("DEBIAN/"):] if only_debian else rel)
                    info = t.gettarinfo(full, arcname=name)
                    info.mode = modes.get(rel, info.mode)
                    with open(full, "rb") as f:
                        t.addfile(info, f)
        return lzma.compress(buf.getvalue())

    members = [("debian-binary", b"2.0\n"),
               ("control.tar.xz", tar_of(src, True)),
               ("data.tar.xz", tar_of(src, False))]
    with open(path, "wb") as f:
        f.write(b"!<arch>\n")
        for name, data in members:
            head = "%-16s%-12s%-6s%-6s%-8s%-10s`\n" % (name, "0", "0", "0", "100644", len(data))
            f.write(head.encode())
            f.write(data)
            if len(data) & 1:
                f.write(b"\n")


def tiny_elf(needed, machine=183):
    strtab = b"\0" + b"".join(n.encode() + b"\0" for n in needed)
    offs, o = [], 1
    for n in needed:
        offs.append(o)
        o += len(n) + 1
    phoff, phnum = 64, 2
    dyn_off = phoff + 56 * phnum
    dyn = b"".join(struct.pack("<qQ", 1, x) for x in offs)
    str_off = dyn_off + len(dyn) + 32
    dyn += struct.pack("<qQ", 5, str_off) + struct.pack("<qQ", 0, 0)
    size = str_off + len(strtab)
    head = b"\x7fELF" + bytes([2, 1, 1]) + bytes(9)
    head += struct.pack("<HHIQQQIHHHHHH", 2, machine, 1, 0, phoff, 0, 0, 64, 56, phnum, 0, 0, 0)
    ph = struct.pack("<IIQQQQQQ", 1, 5, 0, 0, 0, size, size, 0x1000)
    ph += struct.pack("<IIQQQQQQ", 2, 6, dyn_off, dyn_off, dyn_off, len(dyn), len(dyn), 8)
    return head + ph + dyn + strtab


class Fixtures(unittest.TestCase):
    def test_good_is_clean(self):
        code, r = run(os.path.join(FIXTURES, "good"))
        self.assertEqual(code, 0, messages(r))
        self.assertEqual(r["errors"] + r["warnings"], 0, messages(r))

    def test_bad_hits_every_rule(self):
        code, r = run(os.path.join(FIXTURES, "bad"))
        self.assertEqual(code, 1)
        text = "\n".join(messages(r))
        for want in [
            "Description still says TODO", "Maintainer is the template's",
            "belong to the OS", "Installs from the network", "Downloads at install time",
            "Changes swap", "mask on other.service", "Writes into /etc",
            "setuid or setgid", "prerm doesn't disable bad-helper.service",
            "ships a sudoers file", "NOPASSWD", "fonts-noto-cjk is not in Depends",
            "Writes outside the home folder", "ffmpeg is not in Depends",
            "python3-evdev is not in Depends", "python3-pil is not in Depends",
            "Hardcoded /dev/fbN", "Hardcoded /dev/input/eventN", "Grabs the keyboard",
            "The service runs as root", "Icon is missing", "Exec contains |",
            "Exec starts with sudo", "Unknown permission 'root'",
            "avahi-daemon starts a service at boot", "no visible fallback",
            "Hardcoded home folder", "short sleep", "Starts at boot",
            "A timer wakes the device",
        ]:
            self.assertIn(want, text)

    def test_starters_fail_only_on_the_template_maintainer(self):
        for name in sorted(os.listdir(STARTERS)):
            code, r = run(os.path.join(STARTERS, name))
            errors = messages(r, "error")
            self.assertEqual(len(errors), 1, (name, errors))
            self.assertIn("Maintainer is the template's", errors[0])
            self.assertEqual(r["warnings"], 0, (name, messages(r)))


class FalseAlarms(unittest.TestCase):
    def app(self, d, depends, files):
        os.makedirs(os.path.join(d, "DEBIAN"))
        with open(os.path.join(d, "DEBIAN/control"), "w") as f:
            f.write("Package: quiet\nVersion: 1\nArchitecture: all\n"
                    "Maintainer: Ada <ada@example.org>\nDepends: %s\nDescription: x\n" % depends)
        for name, text in files.items():
            os.makedirs(os.path.dirname(os.path.join(d, name)) or d, exist_ok=True)
            with open(os.path.join(d, name), "w") as f:
                f.write(text)
        return run(d)

    def test_words_that_are_not_commands(self):
        with tempfile.TemporaryDirectory() as d:
            code, r = self.app(d, "python3", {"app.py": (
                'KINDS = {"xz": 1, "zip": 2}\n'
                'if field == "ssh":\n    print("zip files are fine")\n')})
            self.assertEqual(r["errors"] + r["warnings"], 0, messages(r))

    def test_a_command_the_app_runs(self):
        with tempfile.TemporaryDirectory() as d:
            code, r = self.app(d, "python3", {"app.py": 'subprocess.run(["zip", "-r", "a", "b"])\n'})
            self.assertIn("zip is not in Depends", "\n".join(messages(r, "warning")))

    def test_an_optional_import(self):
        with tempfile.TemporaryDirectory() as d:
            code, r = self.app(d, "python3", {"app.py": "try:\n    import numpy\nexcept ImportError:\n    numpy = None\n"})
            self.assertEqual(r["errors"], 0, messages(r))
            self.assertIn("python3-numpy", "\n".join(messages(r, "warning")))

    def test_build_scripts_need_no_python(self):
        with tempfile.TemporaryDirectory() as d:
            code, r = self.app(d, "libc6", {"scripts/gen.py": "import yaml\n", "main.c": "int main(){}\n"})
            self.assertEqual(r["errors"] + r["warnings"], 0, messages(r))

    def test_sudo_in_a_build_script_still_shows(self):
        with tempfile.TemporaryDirectory() as d:
            code, r = self.app(d, "libc6", {"scripts/run.sh": "#!/bin/sh\nsudo ./app\n", "main.c": "int main(){}\n"})
            self.assertIn("Runs sudo", "\n".join(messages(r, "warning")))

    def test_tls_off_and_raw_alsa(self):
        with tempfile.TemporaryDirectory() as d:
            code, r = self.app(d, "python3, python3-requests", {"app.py": (
                "import requests\nrequests.get(url, verify=False)\nDEV = 'hw:0,0'\n")})
            self.assertIn("TLS certificate checks", "\n".join(messages(r, "error")))
            self.assertIn("ALSA hw:", "\n".join(messages(r, "warning")))

    def test_a_font_through_its_parent_package(self):
        with tempfile.TemporaryDirectory() as d:
            code, r = self.app(d, "python3, python3-pil, fonts-dejavu-core", {"app.py": (
                "from PIL import ImageFont\n"
                "try:\n    f = ImageFont.truetype('/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf', 12)\n"
                "except OSError:\n    f = ImageFont.load_default()\n")})
            self.assertEqual(r["errors"] + r["warnings"], 0, messages(r))

    def test_the_skills_folder_inside_an_app(self):
        with tempfile.TemporaryDirectory() as d:
            app = os.path.join(d, "app")
            shutil.copytree(os.path.join(FIXTURES, "good"), app)
            shutil.copytree(os.path.join(HERE, "..", "..", ".."), os.path.join(app, "skills"),
                            ignore=shutil.ignore_patterns("__pycache__"))
            code, r = run(app)
            self.assertEqual(r["errors"] + r["warnings"], 0, messages(r))


class Deb(unittest.TestCase):
    def test_good_deb_is_clean(self):
        with tempfile.TemporaryDirectory() as d:
            deb = os.path.join(d, "tidy-app_1.0.0_all.deb")
            build_deb(os.path.join(FIXTURES, "good"), deb)
            code, r = run(deb)
            self.assertEqual(r["errors"] + r["warnings"], 0, messages(r))

    def test_setuid_in_a_deb(self):
        with tempfile.TemporaryDirectory() as d:
            deb = os.path.join(d, "tidy-app_1.0.0_all.deb")
            build_deb(os.path.join(FIXTURES, "good"), deb,
                      {"usr/share/APPLaunch/bin/tidy-app": 0o4755})
            code, r = run(deb)
            self.assertEqual(code, 1)
            self.assertIn("setuid or setgid", "\n".join(messages(r, "error")))

    def test_names_m5_checks(self):
        with tempfile.TemporaryDirectory() as d:
            src = os.path.join(d, "src")
            shutil.copytree(os.path.join(FIXTURES, "good"), src)
            for rel in ("usr/bin/ls", "usr/share/APPLaunch/share/images/icon.png", "usr/bin/tidy_app-cli"):
                os.makedirs(os.path.dirname(os.path.join(src, rel)), exist_ok=True)
                open(os.path.join(src, rel), "w").close()
            deb = os.path.join(d, "tidy-app_1.0.0_all.deb")
            build_deb(src, deb)
            code, r = run(deb)
            errors, warnings = "\n".join(messages(r, "error")), "\n".join(messages(r, "warning"))
            self.assertIn("usr/bin/ls", errors)
            self.assertNotIn("tidy_app-cli", errors + warnings)
            self.assertIn("icon.png", warnings)

    def test_not_a_deb(self):
        with tempfile.TemporaryDirectory() as d:
            bad = os.path.join(d, "x.deb")
            with open(bad, "wb") as f:
                f.write(b"nope")
            with contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(check.main([bad]), 2)


class Elf(unittest.TestCase):
    def test_needed(self):
        machine, needed, interp = check.elf_info(tiny_elf(["libfreetype.so.6", "libc.so.6"]))
        self.assertEqual(machine, 183)
        self.assertEqual(needed, ["libfreetype.so.6", "libc.so.6"])
        self.assertFalse(interp)

    def test_undeclared_library(self):
        with tempfile.TemporaryDirectory() as d:
            for sub in ("DEBIAN", "usr/share/APPLaunch/bin"):
                os.makedirs(os.path.join(d, sub))
            with open(os.path.join(d, "DEBIAN/control"), "w") as f:
                f.write("Package: elfy\nVersion: 1\nArchitecture: arm64\n"
                        "Maintainer: Ada <ada@example.org>\nDepends: libc6\nDescription: x\n")
            with open(os.path.join(d, "usr/share/APPLaunch/bin/elfy"), "wb") as f:
                f.write(tiny_elf(["libfreetype.so.6", "libc.so.6"]))
            code, r = run(d)
            errors = "\n".join(messages(r, "error"))
            self.assertIn("libfreetype6 is not in Depends", errors)
            self.assertNotIn("libc6 is not", errors)

    def test_wrong_machine(self):
        with tempfile.TemporaryDirectory() as d:
            os.makedirs(os.path.join(d, "DEBIAN"))
            with open(os.path.join(d, "DEBIAN/control"), "w") as f:
                f.write("Package: elfy\nVersion: 1\nArchitecture: arm64\n"
                        "Maintainer: Ada <ada@example.org>\nDescription: x\n")
            with open(os.path.join(d, "elfy"), "wb") as f:
                f.write(tiny_elf([], machine=62))
            code, r = run(d)
            self.assertIn("not arm64", "\n".join(messages(r, "error")))


if __name__ == "__main__":
    unittest.main()
