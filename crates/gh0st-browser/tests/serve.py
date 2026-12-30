"""Serves tests/pages for examples/live.rs, on 8000 and, as another site,
8001. /members asks for a login (me, pw), /report is a file to save, and
/slow one that takes its time. /asked is titled with what was asked for
under the places in COUNTED since the last time, /asked?media with the
videos alone, so two parts of the check can ask side by side."""
import base64
import functools
import http.server
import pathlib
import threading
import time

PAGES = pathlib.Path(__file__).parent / "pages"
COUNTED = ("/ads/", "/adsish/", "/font/", "/pic/", "/media/")
PICTURE = base64.b64decode(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==")
asked = set()
LOGIN = "Basic " + base64.b64encode(b"me:pw").decode()


class Handler(http.server.SimpleHTTPRequestHandler):
    def do_GET(self):
        path = self.path.partition("?")[0]
        if path == "/members":
            if self.headers.get("Authorization") != LOGIN:
                return self.say(401, b"", ("WWW-Authenticate", 'Basic realm="Members only"'))
            return self.say(200, b"<title>Members</title>in", ("Content-Type", "text/html"))
        if path == "/report":
            return self.say(200, b"x" * 5000, ("Content-Disposition", 'attachment; filename="a report.txt"'))
        if path == "/unknown":
            return self.say(200, b"\0\1\2", ("Content-Type", "application/x-gh0st"))
        if path == "/asked":
            mine = {n for n in asked if n.endswith(".mp4") == self.path.endswith("?media")}
            asked.difference_update(mine)
            names = " ".join(sorted(mine))
            return self.say(200, f"<title>asked {names}</title>".encode(), ("Content-Type", "text/html"))
        if path.startswith(COUNTED):
            asked.add(path.rsplit("/", 1)[1])
            if path.startswith("/media/"):
                return self.part((PAGES / path.rsplit("/", 1)[1]).read_bytes())
            kind = {"js": "text/javascript", "png": "image/png"}.get(path.rpartition(".")[2], "text/html")
            return self.say(200, PICTURE if kind == "image/png" else b"", ("Content-Type", kind),
                            ("Cache-Control", "no-store"))
        if path == "/slow":
            self.send_response(200)
            self.send_header("Content-Type", "application/x-gh0st")
            self.send_header("Content-Length", "1000000")
            self.end_headers()
            try:
                for _ in range(100):
                    self.wfile.write(b"x" * 10000)
                    time.sleep(0.1)
            except OSError:
                pass
            return None
        return super().do_GET()

    def part(self, body):
        """A video, or the part of it a player asks for."""
        first, _, last = self.headers.get("Range", "").removeprefix("bytes=").partition("-")
        kind = (("Content-Type", "video/mp4"), ("Accept-Ranges", "bytes"))
        if not first:
            return self.say(200, body, *kind)
        a, b = int(first), min(int(last or len(body)), len(body) - 1)
        return self.say(206, body[a : b + 1], *kind, ("Content-Range", f"bytes {a}-{b}/{len(body)}"))

    def say(self, code, body, *headers):
        self.send_response(code)
        for name, value in headers:
            self.send_header(name, value)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


class Server(http.server.ThreadingHTTPServer):
    def handle_error(self, *_):
        """A page that was left hangs up: no news."""


def serve(port):
    Server(("127.0.0.1", port), functools.partial(Handler, directory=PAGES)).serve_forever()


threading.Thread(target=serve, args=(8001,), daemon=True).start()
serve(8000)
