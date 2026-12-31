"""Drives a counting build of WebKit over pages as a person would, one
helper a page: `build.sh train`. The folder given gets a profile a page.

    train.py GH0ST_WEBD OUT [URL...]
"""
import mmap
import os
import shutil
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import time

PAGES = """
https://en.wikipedia.org/wiki/Raspberry_Pi
https://www.theguardian.com/international
https://www.bbc.co.uk/news
https://news.ycombinator.com/
https://github.com/raspberrypi/linux
https://developer.mozilla.org/en-US/docs/Web/CSS/flex
https://duckduckgo.com/?q=raspberry+pi
https://www.youtube.com/
""".split()
W, H, SLOTS = 320, 170, 3


class Page:
    def __init__(self, webd, out):
        self.out = out
        self.sock, theirs = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET)
        ring = os.memfd_create("ring")
        size = 64 + SLOTS * (16 + W * H * 2)
        os.ftruncate(ring, size)
        with mmap.mmap(ring, size) as m:
            m[:16] = struct.pack("<IIII", 0x47304352, 1, SLOTS, W * H)
        home = tempfile.mkdtemp()
        # Outside WebKit's sandbox, or the page's process has nowhere to
        # write its counts.
        env = dict(os.environ, GH0ST_WEBD_FD=str(theirs.fileno()), GH0ST_WEBD_RING=str(ring),
                   LLVM_PROFILE_FILE=f"{out}/%p.profraw", WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS="1")
        self.webd = subprocess.Popen([webd, f"{home}/data", f"{home}/cache"], env=env,
                                     pass_fds=(theirs.fileno(), ring))
        theirs.close()
        os.close(ring)
        self.send("hello", "2", str(W), str(H), "104")

    def send(self, *fields):
        self.sock.send("\t".join(fields).encode())

    def wait(self, secs, *start):
        """Reads what the helper says until it says START or SECS are over."""
        end = time.monotonic() + secs
        while (left := end - time.monotonic()) > 0:
            self.sock.settimeout(left)
            try:
                said = self.sock.recv(9000).decode().split("\t")
            except TimeoutError:
                return False
            if said == [""]:
                sys.exit("train: the helper ended")
            if start and tuple(said[:len(start)]) == start:
                return True
        return False

    def tell(self, times, *fields):
        for _ in range(times):
            self.send(*fields)
            self.wait(.5)

    def close(self):
        """Ends each process between two of its writes, so no file is cut."""
        for name in os.listdir(self.out):
            pid, _, kind = name.partition(".")
            if kind != "profraw":
                continue
            end = time.monotonic() + 20
            while time.monotonic() < end:
                if .4 < time.time() - os.stat(f"{self.out}/{name}").st_mtime < 1.2:
                    break
                time.sleep(.01)
            try:
                os.kill(int(pid), signal.SIGKILL)
            except ProcessLookupError:
                pass
        self.sock.close()
        self.webd.wait()


def train(webd, url, out):
    os.makedirs(out)
    page = Page(webd, out)
    page.send("open", url)
    done = page.wait(60, "load", "done")
    page.wait(4)
    page.tell(8, "scroll", "0", "60")
    page.tell(1, "look", "in", "60", "85")
    page.tell(8, "scroll", "0", "60")
    page.tell(3, "scroll", "60", "0")
    for x in range(40, 280, 60):
        page.tell(1, "click", str(x), "90")
    page.wait(3)
    page.tell(1, "look", "all", "60", "85")
    page.tell(6, "scroll", "0", "-60")
    page.wait(5)
    page.close()
    # A page's raw counts are more than a gigabyte. The merge keeps every
    # function: one that never ran is only then known as cold.
    raw = [f"{out}/{name}" for name in os.listdir(out)]
    subprocess.run(["llvm-profdata", "merge", "-o", f"{out}.profdata", *raw], check=True)
    shutil.rmtree(out)
    print(url, "loaded" if done else "did not finish loading", flush=True)


for i, url in enumerate(sys.argv[3:] or PAGES):
    train(sys.argv[1], url, f"{sys.argv[2]}/{i}")
