import os
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import compat_check as cc  # noqa: E402


def make_app(files):
    root = tempfile.mkdtemp(prefix="app-")
    for rel, text in files.items():
        p = os.path.join(root, rel)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, "w") as f:
            f.write(text)
    return root


def rules(root):
    return {(i[0], i[1]) for i in cc.run([root]).items}


class Checker(unittest.TestCase):
    def test_bad_app_trips_rules(self):
        root = make_app({
            "usr/share/APPLaunch/applications/bad.desktop":
                "[Desktop Entry]\nName=Bad\nExec=cd /x; run\nType=Application\nTerminal=true\n",
            "usr/bin/bad": (
                "import curses\nCOLS = 45\nROWS = 10\n"
                "os.system('sudo apt install x')\nkey = 27\nif ch == 27: pass\n"
                "open('/home/u/.ssh/id_rsa')\nprint('\\x1b[38;5;200m')\n"
                "fb = open('/dev/fb_lcd', 'wb')\n"
            ),
        })
        got = rules(root)
        for want in [("BREAK", "root"), ("BREAK", "apt"), ("BREAK", "desktop"),
                     ("CHECK", "esc"), ("CHECK", "size45"), ("CHECK", "ssh"),
                     ("INFO", "color256"), ("CHECK", "fbpath")]:
            self.assertIn(want, got)

    def test_good_app_has_no_break_or_check(self):
        root = make_app({
            "usr/share/APPLaunch/applications/ok.desktop":
                "[Desktop Entry]\nName=Ok\nExec=/usr/bin/ok\nType=Application\n"
                "Terminal=true\nSysplause=false\nIcon=share/images/ok_100.png\n",
            "usr/share/APPLaunch/share/images/ok_100.png": "x",
            "usr/bin/ok": "import shutil\nsize = shutil.get_terminal_size()\n",
        })
        bad = [i for i in cc.run([root]).items if i[0] in ("BREAK", "CHECK")]
        self.assertEqual(bad, [])

    def test_exit_code(self):
        root = make_app({"run.sh": "sudo reboot\n"})
        r = subprocess.run([sys.executable, os.path.join(HERE, "compat_check.py"), root],
                           capture_output=True, text=True)
        self.assertEqual(r.returncode, 1)
        self.assertIn("[BREAK] root", r.stdout)


class Refinements(unittest.TestCase):
    def test_message_only_sudo_is_not_a_break(self):
        root = make_app({"run.py": 'print("Fix: sudo apt install alsa-utils")\n'})
        got = rules(root)
        self.assertIn(("CHECK", "root"), got)
        self.assertNotIn(("BREAK", "root"), got)

    def test_running_sudo_is_a_break(self):
        root = make_app({"run.py": 'subprocess.call(["sudo", "nmcli"])\n'})
        self.assertIn(("BREAK", "root"), rules(root))

    def test_full_screen_app_skips_terminal_rules(self):
        root = make_app({
            "usr/share/APPLaunch/applications/g.desktop":
                "[Desktop Entry]\nName=G\nExec=/usr/bin/g\nType=Application\nTerminal=false\n",
            "usr/bin/g": "if ch == 27: pass\nCOLS = 45\n",
        })
        got = rules(root)
        self.assertNotIn(("CHECK", "esc"), got)
        self.assertNotIn(("CHECK", "size45"), got)

    def test_root_path(self):
        root = make_app({"a.py": 'p = "/root/voice/whisper"\n'})
        self.assertIn(("CHECK", "rootpath"), rules(root))

    def test_keyboard_path_is_info_not_check(self):
        root = make_app({"a.py": 'K = "/dev/input/cardputer-zero-internal"\n'})
        got = rules(root)
        self.assertIn(("INFO", "kbdev"), got)
        self.assertNotIn(("CHECK", "input"), got)

    def test_desktop_inside_build_script(self):
        root = make_app({"build-deb.sh": "cat > x.desktop <<EOF\n[Desktop Entry]\nName=X\n"
                                         "Exec=/usr/bin/x; y\nType=Application\nEOF\n"})
        self.assertIn(("BREAK", "desktop"), rules(root))

    def test_desktop_written_by_printf(self):
        root = make_app({"build-deb.sh": "printf '%s\\n' '[Desktop Entry]' 'Name=T' 'Exec=/usr/bin/t' 'Terminal=true' \\\n"
                                         "  'Icon=share/images/t.png' 'Type=Application' > x.desktop\n",
                         "t.py": "if ch == 27: pass\n"})
        got = rules(root)
        self.assertIn(("CHECK", "esc"), got)

    def test_read_only_mention_of_profile_is_ignored(self):
        root = make_app({"a.py": 'NAMES = {"readme", ".profile", ".bashrc"}\n'})
        self.assertNotIn(("CHECK", "lockedhome"), rules(root))


if __name__ == "__main__":
    unittest.main()
