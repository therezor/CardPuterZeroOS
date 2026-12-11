"""Text input for an app that already runs a Gh0st Shell link event loop."""


class TextInput:
    """Track the current Unicode field without reading the keyboard or socket.

    Pass send(*fields), which returns False if sending would block.
    Process ordinary key packets separately. Call focus(True) anew for
    every editable Unicode field, and focus(False) for a private or
    ASCII-only field or when editing ends.
    """

    HELLO = ("hello", "5", "keys", "text-input-v1")

    def __init__(self, send):
        self._send = send
        self._offered = False
        self._generation = 0
        self._focus = 0
        self._sent = 0

    def hello(self, fields):
        """Process the Shell's hello. Older shells keep their usual input."""
        self._offered = bool(fields) and fields[0] == "hello" and all(
            capability in fields[2:] for capability in self.HELLO[2:]
        )
        self._sent = 0
        self.sync()

    def focus(self, accepts_text):
        if accepts_text:
            self._generation = self._generation % 0xFFFFFFFF + 1
            self._focus = self._generation
        else:
            self._focus = 0
        self.sync()

    def sync(self):
        """Retry a focus change on the next event if the link was busy."""
        if self._offered and self._focus != self._sent:
            if self._send("text-focus", str(self._focus)) is not False:
                self._sent = self._focus

    def commit(self, fields):
        """Return a commit for the current field, or None."""
        if (
            self._offered
            and self._focus
            and self._focus == self._sent
            and len(fields) == 3
            and fields[0] == "text-commit"
            and fields[1] == str(self._focus)
            and fields[2]
            and all(not (ord(char) < 32 or 127 <= ord(char) <= 159) for char in fields[2])
        ):
            return fields[2]
        return None
