"""SDK v1 for Python: CardputerZero apps with the Gh0st OS look.

An app is a stack of pages. Subclass :class:`Page`, give it a ``title`` and
a ``draw``, and hand the first page to :func:`run`::

    import gh0st_app as g

    class Hello(g.Page):
        def title(self) -> str:
            return "Hello"

        def draw(self, ui: g.Ui) -> None:
            ui.heading("Hello, CardputerZero")
            ui.text("This page has the OS bars. Hold Esc to leave.")

    raise SystemExit(g.run(Hello(), app_id="hello"))

The library under it, ``libgh0st_app``, runs the event loop, maps the
keyboard, draws the OS bars and sends only the changed rows to the panel.
This module is pure Python over ctypes. ``docs/sdk-python.md`` is the guide.

Rules that follow from the loop:

- Hooks run on the loop's thread and must return quickly. Slow work goes in
  a job (:meth:`Cx.spawn`), never a thread or ``time.sleep``.
- The library reaps every child process. Use :meth:`Cx.spawn`, not
  ``subprocess``, whose ``wait`` would never see its child end.
- An exception that leaves a hook ends the app as SIGTERM would: every page
  stops, then :func:`run` raises it again.
"""

from __future__ import annotations

import ctypes
import ctypes.util
import enum
import os
import sys
from ctypes import (
    CFUNCTYPE,
    POINTER,
    Structure,
    c_bool,
    c_char_p,
    c_float,
    c_int,
    c_int32,
    c_int64,
    c_size_t,
    c_uint8,
    c_uint16,
    c_uint32,
    c_uint64,
    c_void_p,
)
from typing import Any, Callable, Iterable, NamedTuple, Optional, Sequence, Union, overload

__all__ = [
    "SDK", "run", "quit", "Page", "Ui", "Cx", "Bars", "Commands", "Key", "Step",
    "Answer", "JobEvent", "Pointer", "Action", "Edit", "Tone", "Sound", "Role",
    "Face", "Rect", "List", "Grid", "Field", "Scroll", "Row", "Item",
    "KeyHint", "Dialog", "Chip",
]

#: The SDK major this package speaks.
SDK = 1

# ---- The library ---------------------------------------------------------

_NAMES = ("libgh0st_app.so.1", "libgh0st_app.so", "libgh0st_app.dylib",
          "libgh0st_app_c.so", "libgh0st_app_c.dylib")
_SYSTEM = ("/usr/lib/aarch64-linux-gnu", "/usr/local/lib", "/usr/lib")


def _find() -> str:
    """``$GH0ST_APP_LIB``, then beside this package, then the system's."""
    env = os.environ.get("GH0ST_APP_LIB")
    if env:
        return env
    here = os.path.dirname(os.path.abspath(__file__))
    for d in (here, *_SYSTEM):
        for n in _NAMES:
            p = os.path.join(d, n)
            if os.path.exists(p):
                return p
    found = ctypes.util.find_library("gh0st_app")
    if found:
        return found
    raise ImportError(
        "libgh0st_app not found: set GH0ST_APP_LIB, or put libgh0st_app.so.1 "
        "beside the gh0st_app package")


class Str(Structure):
    """``gh0st_str``: UTF-8, a pointer and a length."""
    _fields_ = [("ptr", c_void_p), ("len", c_size_t)]


class _Rect(Structure):
    _fields_ = [("x", c_int32), ("y", c_int32), ("w", c_int32), ("h", c_int32)]


class _Key(Structure):
    _fields_ = [("kind", c_uint32), ("code", c_uint32)]


class _Step(Structure):
    _fields_ = [("kind", c_uint32), ("n", c_uint32)]


class _JobEvent(Structure):
    _fields_ = [("kind", c_uint32), ("has_code", c_bool), ("code", c_int32), ("line", Str)]


class _Pointer(Structure):
    _fields_ = [("kind", c_uint32), ("wheel", c_int32), ("x", c_int32), ("y", c_int32),
                ("has_raw", c_bool), ("raw", c_uint32), ("rect", _Rect),
                ("fraction", c_float), ("from_x", c_int32), ("from_y", c_int32),
                ("touch", c_bool)]


class _Action(Structure):
    _fields_ = [("kind", c_uint32), ("index", c_size_t), ("delta", c_int32)]


class _KeyHint(Structure):
    _fields_ = [("size", c_size_t), ("key", Str), ("label", Str), ("runs", c_bool),
                ("command", c_uint32)]


class _Row(Structure):
    _fields_ = [("size", c_size_t), ("kind", c_uint32), ("flags", c_uint32),
                ("label", Str), ("value", Str), ("icon", Str), ("note", Str),
                ("disabled", Str), ("tone", c_uint32), ("level", c_uint32)]


class _Item(Structure):
    _fields_ = [("size", c_size_t), ("label", Str), ("note", Str), ("icon", Str),
                ("letter", c_uint32), ("tint", c_uint32), ("count", c_uint32),
                ("tag", Str), ("tag_tone", c_uint32)]


class _Dialog(Structure):
    _fields_ = [("size", c_size_t), ("kind", c_uint32), ("flags", c_uint32),
                ("title", Str), ("line", Str), ("placeholder", Str), ("value", Str),
                ("yes", Str), ("no", Str), ("error", Str), ("also", Str)]


_P = c_void_p
_TEXT = CFUNCTYPE(None, _P, _P)
_CX = CFUNCTYPE(None, _P, _P)
_HOOKS = [
    ("size", c_size_t),
    ("destroy", CFUNCTYPE(None, _P)),
    ("title", _TEXT),
    ("draw", CFUNCTYPE(None, _P, _P)),
    ("icon", _TEXT),
    ("context", _TEXT),
    ("about", _TEXT),
    ("status", CFUNCTYPE(None, _P, _P, POINTER(c_uint32))),
    ("bars", CFUNCTYPE(None, _P, _P)),
    ("commands", CFUNCTYPE(None, _P, _P)),
    ("typing", CFUNCTYPE(c_bool, _P)),
    ("start", _CX),
    ("stop", _CX),
    ("covered", _CX),
    ("uncovered", _CX),
    ("front", CFUNCTYPE(None, _P, _P, c_bool)),
    ("key", CFUNCTYPE(None, _P, _P, POINTER(_Key))),
    ("back", CFUNCTYPE(c_bool, _P, _P)),
    ("command", CFUNCTYPE(None, _P, _P, c_uint32, POINTER(_Step))),
    ("answer", CFUNCTYPE(None, _P, _P, c_uint32, c_uint32, POINTER(Str))),
    ("timer", CFUNCTYPE(None, _P, _P, c_uint64)),
    ("job", CFUNCTYPE(None, _P, _P, c_uint64, POINTER(_JobEvent))),
    ("ready", CFUNCTYPE(None, _P, _P, c_uint64)),
    ("opened", CFUNCTYPE(None, _P, _P, POINTER(Str), c_size_t)),
    ("network_changed", _CX),
    ("low_memory", CFUNCTYPE(None, _P, _P, c_uint8)),
    ("locked", CFUNCTYPE(None, _P, _P, c_bool)),
    ("pointer", CFUNCTYPE(c_bool, _P, _P, POINTER(_Pointer))),
]


class _VTable(Structure):
    _fields_ = _HOOKS


def _load() -> ctypes.CDLL:
    lib = ctypes.CDLL(_find())
    lib.gh0st_sdk_major.restype = c_uint32
    major = lib.gh0st_sdk_major()
    if major != SDK:
        raise ImportError(f"libgh0st_app is SDK v{major}; this package is SDK v{SDK}")
    sigs: dict[str, tuple[Any, list[Any]]] = {
        "gh0st_run_v": (c_int, [c_uint32, POINTER(_VTable), _P, c_int, POINTER(c_char_p)]),
        "gh0st_quit": (None, []),
        "gh0st_text_set": (None, [_P, Str]),
        "gh0st_bars_set": (None, [_P, c_uint32]),
        "gh0st_bars_over": (None, [_P]),
        "gh0st_bars_no_menu": (None, [_P]),
        "gh0st_bars_chip": (None, [_P, c_uint8, Str, Str, c_uint32]),
        "gh0st_bars_chip_runs": (None, [_P, c_uint8, Str, Str, c_uint32, c_uint32]),
        "gh0st_bars_hint": (None, [_P, Str, Str]),
        "gh0st_commands_group": (None, [_P, Str]),
        "gh0st_commands_action": (None, [_P, c_uint32, Str]),
        "gh0st_commands_toggle": (None, [_P, c_uint32, Str, c_bool]),
        "gh0st_commands_choice": (None, [_P, c_uint32, Str, Str]),
        "gh0st_commands_keys": (c_bool, [_P, Str]),
        "gh0st_commands_chip": (None, [_P, c_uint8, Str, Str]),
        "gh0st_commands_hint": (None, [_P, Str]),
        "gh0st_commands_mode": (None, [_P, Str, c_bool]),
        "gh0st_commands_keys_only": (None, [_P]),
        "gh0st_commands_repeats": (None, [_P]),
        "gh0st_commands_confirm": (None, [_P]),
        "gh0st_commands_closes": (None, [_P]),
        "gh0st_commands_opens": (None, [_P]),
        "gh0st_commands_enabled": (None, [_P, c_bool]),
        "gh0st_ui_heading": (None, [_P, Str]),
        "gh0st_ui_text": (None, [_P, Str]),
        "gh0st_ui_note": (None, [_P, Str]),
        "gh0st_ui_section": (None, [_P, Str]),
        "gh0st_ui_readout": (None, [_P, Str, Str]),
        "gh0st_ui_big": (None, [_P, Str]),
        "gh0st_ui_message": (None, [_P, Str, Str]),
        "gh0st_ui_space": (None, [_P, c_int32]),
        "gh0st_ui_progress": (None, [_P, Str, c_int32, c_uint8]),
        "gh0st_ui_keys": (None, [_P, POINTER(_KeyHint), c_size_t]),
        "gh0st_ui_notice": (None, [_P, Str, c_int32, Str, Str, POINTER(_KeyHint), c_size_t]),
        "gh0st_ui_list": (None, [_P, _P, POINTER(_Row), c_size_t]),
        "gh0st_ui_apps": (None, [_P, _P, POINTER(_Item), c_size_t]),
        "gh0st_ui_tiles": (None, [_P, _P, POINTER(_Item), c_size_t]),
        "gh0st_ui_field": (None, [_P, _P, Str, c_bool]),
        "gh0st_ui_scroll_text": (None, [_P, _P, Str]),
        "gh0st_ui_area": (_Rect, [_P]),
        "gh0st_ui_take": (_Rect, [_P, c_int32]),
        "gh0st_ui_color": (c_uint16, [_P, c_uint32]),
        "gh0st_ui_fill": (None, [_P, _Rect, c_uint16]),
        "gh0st_ui_round_rect": (None, [_P, _Rect, c_int32, c_uint16]),
        "gh0st_ui_draw_text": (c_int32, [_P, c_uint32, c_int32, c_int32, Str, c_uint16]),
        "gh0st_ui_measure": (c_int32, [_P, c_uint32, Str]),
        "gh0st_ui_blit565": (None, [_P, c_int32, c_int32, c_int32, c_int32, c_size_t, _P]),
        "gh0st_ui_hit": (None, [_P, _Rect, c_uint32]),
        "gh0st_list_new": (_P, [c_bool]),
        "gh0st_list_free": (None, [_P]),
        "gh0st_list_key": (c_bool, [_P, POINTER(_Key), POINTER(_Action)]),
        "gh0st_list_selected": (c_size_t, [_P]),
        "gh0st_list_select": (None, [_P, c_size_t]),
        "gh0st_list_set_len": (None, [_P, c_size_t]),
        "gh0st_grid_new": (_P, []),
        "gh0st_grid_free": (None, [_P]),
        "gh0st_grid_key": (c_bool, [_P, POINTER(_Key), POINTER(c_size_t)]),
        "gh0st_grid_selected": (c_size_t, [_P]),
        "gh0st_grid_select": (None, [_P, c_size_t]),
        "gh0st_field_new": (_P, [c_bool]),
        "gh0st_field_free": (None, [_P]),
        "gh0st_field_key": (c_uint32, [_P, POINTER(_Key)]),
        "gh0st_field_text": (Str, [_P]),
        "gh0st_field_set": (None, [_P, Str]),
        "gh0st_scroll_new": (_P, []),
        "gh0st_scroll_free": (None, [_P]),
        "gh0st_scroll_key": (c_bool, [_P, POINTER(_Key)]),
        "gh0st_scroll_reset": (None, [_P]),
        "gh0st_cx_push": (c_int, [_P, POINTER(_VTable), _P]),
        "gh0st_cx_back": (None, [_P]),
        "gh0st_cx_done": (None, [_P]),
        "gh0st_cx_quit": (None, [_P]),
        "gh0st_cx_redraw": (None, [_P]),
        "gh0st_cx_toast": (None, [_P, Str]),
        "gh0st_cx_toast_tone": (None, [_P, c_uint32, Str]),
        "gh0st_cx_notify": (None, [_P, Str]),
        "gh0st_cx_busy": (None, [_P, Str]),
        "gh0st_cx_idle": (None, [_P]),
        "gh0st_cx_show_keys": (None, [_P]),
        "gh0st_cx_in_front": (c_bool, [_P]),
        "gh0st_cx_keep_awake": (None, [_P, c_bool]),
        "gh0st_cx_hold_screen": (None, [_P, c_bool]),
        "gh0st_cx_ask": (c_int, [_P, c_uint32, POINTER(_Dialog)]),
        "gh0st_cx_asking": (c_bool, [_P]),
        "gh0st_cx_after": (c_uint64, [_P, c_uint64]),
        "gh0st_cx_every": (c_uint64, [_P, c_uint64]),
        "gh0st_cx_cancel": (None, [_P, c_uint64]),
        "gh0st_cx_to_next_minute": (c_uint64, [_P]),
        "gh0st_cx_spawn": (c_uint64, [_P, POINTER(Str), c_size_t]),
        "gh0st_cx_spawn_with_input": (c_uint64, [_P, POINTER(Str), c_size_t, _P, c_size_t]),
        "gh0st_cx_net_tool_on": (c_uint64, [_P, Str, c_bool, POINTER(Str), c_size_t]),
        "gh0st_cx_net_tool_folder": (Str, [_P]),
        "gh0st_cx_watch": (c_uint64, [_P, c_int]),
        "gh0st_cx_unwatch": (None, [_P, c_uint64]),
        "gh0st_cx_write": (None, [_P, c_uint64, _P, c_size_t]),
        "gh0st_cx_get_str": (c_bool, [_P, Str, POINTER(Str)]),
        "gh0st_cx_get_int": (c_bool, [_P, Str, POINTER(c_int64)]),
        "gh0st_cx_get_bool": (c_bool, [_P, Str, POINTER(c_bool)]),
        "gh0st_cx_set_str": (None, [_P, Str, Str]),
        "gh0st_cx_set_int": (None, [_P, Str, c_int64]),
        "gh0st_cx_set_bool": (None, [_P, Str, c_bool]),
        "gh0st_cx_remove": (None, [_P, Str]),
        "gh0st_cx_data_dir": (Str, [_P]),
        "gh0st_cx_post": (None, [_P, Str, Str, Str]),
        "gh0st_cx_unpost": (None, [_P, Str]),
        "gh0st_cx_open": (None, [_P, Str]),
        "gh0st_cx_open_file": (None, [_P, Str]),
        "gh0st_cx_copy": (c_bool, [_P, _P, c_size_t]),
        "gh0st_cx_paste": (c_bool, [_P, POINTER(Str)]),
        "gh0st_cx_sound": (None, [_P, c_uint32]),
    }
    for name, (res, args) in sigs.items():
        f = getattr(lib, name)
        f.restype = res
        f.argtypes = args
    return lib


_lib = _load()


def _bytes(text: Union[str, bytes, bytearray, None]) -> bytes:
    if text is None:
        return b""
    if isinstance(text, str):
        return text.encode("utf-8", "surrogateescape")
    return bytes(text)


def _s(text: Union[str, bytes, None], keep: Optional[list] = None) -> Str:
    """A ``gh0st_str`` over ``text``. The bytes stay alive on the result,
    or in ``keep`` once the result is copied into a struct."""
    b = _bytes(text)
    s = Str(ctypes.cast(c_char_p(b), c_void_p).value, len(b))
    s._keep = b  # type: ignore[attr-defined]
    if keep is not None:
        keep.append(b)
    return s


def _text(s: Str) -> str:
    if not s.ptr or not s.len:
        return ""
    return ctypes.string_at(s.ptr, s.len).decode("utf-8", "replace")


def _raw(s: Str) -> bytes:
    if not s.ptr or not s.len:
        return b""
    return ctypes.string_at(s.ptr, s.len)


# ---- Values --------------------------------------------------------------

class Tone(enum.IntEnum):
    """What a toast, a tag or a status word says about itself."""
    INFO = 0
    OK = 1
    WARNING = 2
    CRITICAL = 3


class Sound(enum.IntEnum):
    """System sounds, for :meth:`Cx.sound`."""
    MOVE = 0
    SELECT = 1
    BACK = 2
    OPEN = 3
    CLOSE = 4
    LOCK = 5
    UNLOCK = 6
    ERROR = 7
    NOTICE = 8
    WARN = 9
    BOOT = 10
    SHUTTER = 11


class Role(enum.IntEnum):
    """Colour roles of the theme, for :meth:`Ui.color`."""
    BG = 0
    SURFACE = 1
    FG = 2
    MUTED = 3
    ACCENT = 4
    ACCENT_FG = 5
    BORDER = 6
    INFO = 7
    OK = 8
    WARNING = 9
    CRITICAL = 10
    SOFT = 11
    DISABLED = 12


class Face(enum.IntEnum):
    """The theme's faces, for :meth:`Ui.draw_text`."""
    SMALL = 0
    SMALL_BOLD = 1
    BODY = 2
    BODY_BOLD = 3
    TITLE = 4
    BIG = 5
    MONO = 6
    MONO_BOLD = 7


class Edit(enum.IntEnum):
    """What a key did to a :class:`Field`."""
    NONE = 0
    CHANGED = 1
    SUBMIT = 2
    #: A caret key: the text is the same.
    OTHER = 3


class Chip(enum.IntFlag):
    """How a chip looks, for :meth:`Bars.chip`."""
    NORMAL = 0
    DANGER = 1
    HOLD = 2
    ARMED = 4
    MAIN = 8
    ON = 16
    DISABLED = 32
    BUSY = 64


class Rect(NamedTuple):
    x: int
    y: int
    w: int
    h: int


def _rect(r: Sequence[int]) -> _Rect:
    return _Rect(*r)


class Key:
    """A key press, the keyboard's layers applied.

    Compare ``key.kind`` with the class's constants, or read ``char``,
    ``soft``, ``ctrl``: ``if key.char == "r"``.
    """
    NONE = 0
    UP = 1
    DOWN = 2
    LEFT = 3
    RIGHT = 4
    ENTER = 5
    BACK = 6
    TAB = 7
    BACKSPACE = 8
    DELETE = 9
    SOFT = 10
    CHAR = 11
    CTRL = 12
    ALT = 13
    OTHER = 14

    __slots__ = ("kind", "code")

    def __init__(self, kind: int, code: int = 0) -> None:
        self.kind = kind
        self.code = code

    @property
    def char(self) -> Optional[str]:
        """The character typed, if this key types one."""
        return chr(self.code) if self.kind == Key.CHAR else None

    @property
    def soft(self) -> Optional[int]:
        """The number key 5 to 7 under a chip, if it is one."""
        return self.code if self.kind == Key.SOFT else None

    @property
    def ctrl(self) -> Optional[str]:
        """The letter or digit held with Ctrl."""
        return chr(self.code) if self.kind == Key.CTRL else None

    def _c(self) -> _Key:
        return _Key(self.kind, self.code)

    def __eq__(self, other: object) -> bool:
        return isinstance(other, Key) and (self.kind, self.code) == (other.kind, other.code)

    def __hash__(self) -> int:
        return hash((self.kind, self.code))

    def __repr__(self) -> str:
        return f"Key({self.kind}, {self.code})"


class Step(NamedTuple):
    """How a command was used: RUN, PREV, NEXT, or NTH with ``n``."""
    kind: int
    n: int = 0

    OTHER = 0
    RUN = 1
    PREV = 2
    NEXT = 3
    NTH = 4


class Answer(NamedTuple):
    """How a dialog ended. ``text`` is the field's on YES."""
    kind: int
    text: str = ""

    OTHER = 0
    YES = 1
    NO = 2
    ALSO = 3

    @property
    def yes(self) -> bool:
        return self.kind == Answer.YES


class JobEvent(NamedTuple):
    """A line of a job's output, or its end with the exit code (None when
    a signal ended it or it couldn't start)."""
    kind: int
    line: str = ""
    code: Optional[int] = None

    OTHER = 0
    LINE = 1
    DONE = 2


class Pointer(NamedTuple):
    """A pointer event. ``spot`` is the page's own id under it, from
    :meth:`Ui.hit`."""
    kind: int
    x: int
    y: int
    spot: Optional[int]
    rect: Rect
    fraction: float
    wheel: int
    touch: bool

    OTHER = 0
    PRESS = 1
    RELEASE = 2
    MOVE = 3
    WHEEL = 4
    CANCEL = 5


class Action(NamedTuple):
    """What a key did to a :class:`List`: OPEN or CHANGE (``delta`` -1 or
    1) on row ``index``."""
    kind: int
    index: int
    delta: int = 0

    OTHER = 0
    OPEN = 1
    CHANGE = 2


# ---- Widget state --------------------------------------------------------

class _Owned:
    _free: Callable[[Any], None]

    def __init__(self, handle: Any) -> None:
        self._h = handle

    def __del__(self) -> None:
        h, self._h = getattr(self, "_h", None), None
        if h and _lib is not None:
            type(self)._free(h)


class List(_Owned):
    """A list's selection and scroll. Keep one on the page and draw it
    with :meth:`Ui.list`. ``stopping``: Up and Down stop at the ends."""
    _free = staticmethod(lambda h: _lib.gh0st_list_free(h))

    def __init__(self, stopping: bool = False) -> None:
        super().__init__(_lib.gh0st_list_new(stopping))

    def key(self, key: Key) -> Optional[Action]:
        a = _Action()
        k = key._c()
        if not _lib.gh0st_list_key(self._h, ctypes.byref(k), ctypes.byref(a)):
            return None
        return Action(a.kind, a.index, a.delta)

    @property
    def selected(self) -> int:
        return _lib.gh0st_list_selected(self._h)

    def select(self, i: int) -> None:
        _lib.gh0st_list_select(self._h, i)

    def set_len(self, n: int) -> None:
        """The row count, when rows change before the next frame."""
        _lib.gh0st_list_set_len(self._h, n)


class Grid(_Owned):
    """A grid's selection, for :meth:`Ui.tiles`."""
    _free = staticmethod(lambda h: _lib.gh0st_grid_free(h))

    def __init__(self) -> None:
        super().__init__(_lib.gh0st_grid_new())

    def key(self, key: Key) -> Optional[int]:
        """Moves on the arrows; the tile Enter opened."""
        i = c_size_t()
        k = key._c()
        if not _lib.gh0st_grid_key(self._h, ctypes.byref(k), ctypes.byref(i)):
            return None
        return i.value

    @property
    def selected(self) -> int:
        return _lib.gh0st_grid_selected(self._h)

    def select(self, i: int) -> None:
        _lib.gh0st_grid_select(self._h, i)


class Field(_Owned):
    """A line of text the user types. While it has focus, the page's
    ``typing`` returns True. ``masked``: dots, for a password."""
    _free = staticmethod(lambda h: _lib.gh0st_field_free(h))

    def __init__(self, masked: bool = False) -> None:
        super().__init__(_lib.gh0st_field_new(masked))

    def key(self, key: Key) -> Edit:
        k = key._c()
        return Edit(_lib.gh0st_field_key(self._h, ctypes.byref(k)))

    @property
    def text(self) -> str:
        return _text(_lib.gh0st_field_text(self._h))

    def set(self, text: str) -> None:
        """Replaces the text."""
        _lib.gh0st_field_set(self._h, _s(text))


class Scroll(_Owned):
    """Where a long text is scrolled to, for :meth:`Ui.scroll_text`."""
    _free = staticmethod(lambda h: _lib.gh0st_scroll_free(h))

    def __init__(self) -> None:
        super().__init__(_lib.gh0st_scroll_new())

    def key(self, key: Key) -> bool:
        """Up and Down move a line. False for other keys and at the ends."""
        k = key._c()
        return _lib.gh0st_scroll_key(self._h, ctypes.byref(k))

    def reset(self) -> None:
        _lib.gh0st_scroll_reset(self._h)


# ---- Drawing -------------------------------------------------------------

_ROW_ON, _ROW_DIM, _ROW_PLAIN, _ROW_BLANK = 1, 2, 4, 8
_ROW_DANGER, _ROW_ARMED, _ROW_MARKED = 16, 32, 64


class Row:
    """One row of a list. Build it with a constructor, and pass options as
    keywords: ``Row.toggle("Sounds", on, icon="volume-2")``.

    Options: ``value`` (a link's current value), ``icon`` (a Lucide
    name), ``note`` (a second line),
    ``disabled`` (why it can't be used now), ``dim``, ``plain``, ``blank``,
    ``danger``, ``armed``, ``marked``.
    """
    __slots__ = ("_kind", "_label", "_value", "_flags", "_tone", "_level", "_icon",
                 "_note", "_disabled")

    def __init__(self, kind: int, label: str, value: str = "", *, on: bool = False,
                 tone: Tone = Tone.INFO, level: int = 0, icon: str = "", note: str = "",
                 disabled: str = "", dim: bool = False, plain: bool = False,
                 blank: bool = False, danger: bool = False, armed: bool = False,
                 marked: bool = False) -> None:
        self._kind, self._label, self._value = kind, label, value
        self._tone, self._level = tone, level
        self._icon, self._note, self._disabled = icon, note, disabled
        self._flags = (on * _ROW_ON | dim * _ROW_DIM | plain * _ROW_PLAIN | blank * _ROW_BLANK
                      | danger * _ROW_DANGER | armed * _ROW_ARMED | marked * _ROW_MARKED)

    @classmethod
    def text(cls, label: str, **kw: Any) -> "Row":
        """A label alone."""
        return cls(0, label, **kw)

    @classmethod
    def link(cls, label: str, **kw: Any) -> "Row":
        """Opens something: a chevron, and the current value if given as
        ``value``."""
        return cls(1, label, **kw)

    @classmethod
    def info(cls, label: str, value: str, **kw: Any) -> "Row":
        """A value, read only."""
        return cls(2, label, value, **kw)

    @classmethod
    def toggle(cls, label: str, on: bool, **kw: Any) -> "Row":
        """A switch."""
        return cls(3, label, on=on, **kw)

    @classmethod
    def choice(cls, label: str, value: str, **kw: Any) -> "Row":
        """One of a few values, stepped with Left and Right."""
        return cls(4, label, value, **kw)

    @classmethod
    def level(cls, label: str, percent: int, **kw: Any) -> "Row":
        """A bar and a percent."""
        return cls(5, label, level=percent, **kw)

    @classmethod
    def pick(cls, label: str, picked: bool, **kw: Any) -> "Row":
        """A check on the one picked."""
        return cls(6, label, on=picked, **kw)

    @classmethod
    def tag(cls, label: str, word: str, tone: Tone, **kw: Any) -> "Row":
        """A count or a word in a tone."""
        return cls(7, label, word, tone=tone, **kw)

    @classmethod
    def signal(cls, label: str, bars: int, secure: bool, **kw: Any) -> "Row":
        """Signal bars, 0 to 4, and a lock."""
        return cls(8, label, on=secure, level=bars, **kw)

    def _c(self, keep: list) -> _Row:
        return _Row(ctypes.sizeof(_Row), self._kind, self._flags, _s(self._label, keep),
                    _s(self._value, keep), _s(self._icon, keep), _s(self._note, keep),
                    _s(self._disabled, keep), int(self._tone), max(0, int(self._level)))


class Item:
    """An app as home shows it, for :meth:`Ui.apps` and :meth:`Ui.tiles`.
    With no ``icon``, ``letter`` (or the label's first) on a tint.
    ``tag`` is a word and its tone: ``("Update", Tone.INFO)``."""
    __slots__ = ("label", "note", "icon", "letter", "tint", "count", "tag")

    def __init__(self, label: str, *, note: str = "", icon: str = "", letter: str = "",
                 tint: int = 0, count: int = 0,
                 tag: Optional[tuple[str, Tone]] = None) -> None:
        self.label, self.note, self.icon, self.letter = label, note, icon, letter
        self.tint, self.count, self.tag = tint, count, tag

    def _c(self, keep: list) -> _Item:
        word, tone = self.tag or ("", Tone.INFO)
        return _Item(ctypes.sizeof(_Item), _s(self.label, keep), _s(self.note, keep),
                     _s(self.icon, keep), ord(self.letter[0]) if self.letter else 0,
                     self.tint, self.count, _s(word, keep), int(tone))


class KeyHint(NamedTuple):
    """A key and what it does. ``runs``: a pointer press runs this
    command id."""
    key: str
    label: str
    runs: Optional[int] = None


def _hints(keys: Iterable[Union[KeyHint, tuple]], keep: list) -> Any:
    hs = [k if isinstance(k, KeyHint) else KeyHint(*k) for k in keys]
    arr = (_KeyHint * max(1, len(hs)))()
    for i, h in enumerate(hs):
        arr[i] = _KeyHint(ctypes.sizeof(_KeyHint), _s(h.key, keep), _s(h.label, keep),
                          h.runs is not None, h.runs or 0)
    return arr, len(hs)


class Ui:
    """What ``draw`` draws with. Each call stacks below the last, inside
    the page's area. Valid only during ``draw``."""
    __slots__ = ("_h",)

    def __init__(self, handle: int) -> None:
        self._h = handle

    def heading(self, s: str) -> None:
        _lib.gh0st_ui_heading(self._h, _s(s))

    def text(self, s: str) -> None:
        """Body text, wrapped."""
        _lib.gh0st_ui_text(self._h, _s(s))

    def note(self, s: str) -> None:
        """Smaller grey text."""
        _lib.gh0st_ui_note(self._h, _s(s))

    def section(self, s: str) -> None:
        _lib.gh0st_ui_section(self._h, _s(s))

    def readout(self, label: str, value: str) -> None:
        _lib.gh0st_ui_readout(self._h, _s(label), _s(value))

    def big(self, s: str) -> None:
        """Large centred text: a number or a word."""
        _lib.gh0st_ui_big(self._h, _s(s))

    def message(self, icon: str, s: str) -> None:
        """An icon and a line, centred: an empty or waiting state."""
        _lib.gh0st_ui_message(self._h, _s(icon), _s(s))

    def space(self, px: int) -> None:
        _lib.gh0st_ui_space(self._h, px)

    def progress(self, label: str, percent: Optional[int], phase: int = 0) -> None:
        """A labelled bar, 0 to 100; None moves a segment at ``phase``."""
        _lib.gh0st_ui_progress(self._h, _s(label), -1 if percent is None else percent,
                               phase & 0xFF)

    def keys(self, keys: Iterable[Union[KeyHint, tuple]]) -> None:
        """Keys and what they do, centred: ``[("Enter", "open")]``."""
        keep: list = []
        arr, n = _hints(keys, keep)
        _lib.gh0st_ui_keys(self._h, arr, n)

    def notice(self, icon: str, tone: Optional[Tone], text: str, note: str,
               keys: Iterable[Union[KeyHint, tuple]] = ()) -> None:
        """An icon in a tone (None: the usual one), a line, a note and the
        keys that act."""
        keep: list = []
        arr, n = _hints(keys, keep)
        _lib.gh0st_ui_notice(self._h, _s(icon), -1 if tone is None else int(tone),
                             _s(text), _s(note), arr, n)

    def list(self, lst: List, rows: Sequence[Row]) -> None:
        """Rows with ``lst``'s selection, scrolled to keep it in view."""
        keep: list = []
        arr = (_Row * max(1, len(rows)))(*[r._c(keep) for r in rows])
        _lib.gh0st_ui_list(self._h, lst._h, arr, len(rows))

    def apps(self, lst: List, items: Sequence[Item]) -> None:
        keep: list = []
        arr = (_Item * max(1, len(items)))(*[i._c(keep) for i in items])
        _lib.gh0st_ui_apps(self._h, lst._h, arr, len(items))

    def tiles(self, grid: Grid, items: Sequence[Item]) -> None:
        keep: list = []
        arr = (_Item * max(1, len(items)))(*[i._c(keep) for i in items])
        _lib.gh0st_ui_tiles(self._h, grid._h, arr, len(items))

    def field(self, field: Field, placeholder: str, focused: bool) -> None:
        _lib.gh0st_ui_field(self._h, field._h, _s(placeholder), focused)

    def scroll_text(self, scroll: Scroll, text: str) -> None:
        _lib.gh0st_ui_scroll_text(self._h, scroll._h, _s(text))

    def area(self) -> Rect:
        """The page's rect in screen pixels."""
        r = _lib.gh0st_ui_area(self._h)
        return Rect(r.x, r.y, r.w, r.h)

    def take(self, h: int) -> Rect:
        """The next ``h`` rows of the flow, to draw by hand."""
        r = _lib.gh0st_ui_take(self._h, h)
        return Rect(r.x, r.y, r.w, r.h)

    def color(self, role: Role) -> int:
        """A colour of the theme, RGB565."""
        return _lib.gh0st_ui_color(self._h, int(role))

    def tint(self, n: int) -> int:
        """One of the palette's six tints."""
        return _lib.gh0st_ui_color(self._h, 16 + n % 6)

    def fill(self, rect: Sequence[int], color: int) -> None:
        _lib.gh0st_ui_fill(self._h, _rect(rect), color)

    def round_rect(self, rect: Sequence[int], radius: int, color: int) -> None:
        _lib.gh0st_ui_round_rect(self._h, _rect(rect), radius, color)

    def draw_text(self, face: Face, x: int, baseline: int, s: str, color: int) -> int:
        """Text on a baseline; the x after it."""
        return _lib.gh0st_ui_draw_text(self._h, int(face), x, baseline, _s(s), color)

    def measure(self, face: Face, s: str) -> int:
        return _lib.gh0st_ui_measure(self._h, int(face), _s(s))

    def blit565(self, x: int, y: int, w: int, h: int, stride: int, pixels: Any) -> None:
        """RGB565 pixels as they are, clipped: a writable buffer of
        ``stride * (h - 1) + w`` 16-bit pixels, or bytes."""
        if isinstance(pixels, (bytes, bytearray)):
            buf = (c_uint16 * (len(pixels) // 2)).from_buffer_copy(pixels)
        else:
            buf = (c_uint16 * (len(pixels))).from_buffer(pixels)
        if len(buf) < stride * (h - 1) + w:
            raise ValueError("too few pixels")
        _lib.gh0st_ui_blit565(self._h, x, y, w, h, stride, ctypes.addressof(buf))

    def hit(self, rect: Sequence[int], spot: int) -> None:
        """A spot of the page's own: a pointer press there comes to
        ``Page.pointer`` with this id."""
        _lib.gh0st_ui_hit(self._h, _rect(rect), spot)


# ---- Bars and commands ---------------------------------------------------

CommandFn = Callable[["Cx", Step], None]


class Bars:
    """The OS bars a page asks for, in ``Page.bars``. The default is the
    top bar and the action bar, with the menu on 8."""
    TOP = 0
    TOP_ONLY = 1
    ACTIONS = 2
    NONE = 3
    FULL = 4

    __slots__ = ("_h", "_page")

    def __init__(self, handle: int, page: "Page") -> None:
        self._h, self._page = handle, page

    def set(self, kind: int) -> "Bars":
        _lib.gh0st_bars_set(self._h, kind)
        return self

    def over(self) -> "Bars":
        """The action bar over the page, on a translucent strip."""
        _lib.gh0st_bars_over(self._h)
        return self

    def no_menu(self) -> "Bars":
        _lib.gh0st_bars_no_menu(self._h)
        return self

    def chip(self, key: int, icon: str, word: str, look: Chip = Chip.NORMAL) -> "Bars":
        """A chip over key 4 to 7. Its key comes to ``Page.key`` as
        ``key.soft``."""
        _lib.gh0st_bars_chip(self._h, key, _s(icon), _s(word), int(look))
        return self

    def chip_runs(self, key: int, icon: str, word: str, run: Union[int, CommandFn],
                  look: Chip = Chip.NORMAL) -> "Bars":
        """A chip that runs a command: an id for ``Page.command``, or a
        function ``fn(cx, step)``."""
        cid = self._page._command_id(run)
        _lib.gh0st_bars_chip_runs(self._h, key, _s(icon), _s(word), cid, int(look))
        return self

    def hint(self, key: str, label: str) -> "Bars":
        """A key hint shown while the page types: ``("Enter", "save")``."""
        _lib.gh0st_bars_hint(self._h, _s(key), _s(label))
        return self


class Commands:
    """The page's commands, in ``Page.commands``: menu rows, keys, Help and
    chips. Each takes a command id, which comes to ``Page.command``, or a
    function ``fn(cx, step)`` to run.

    Keyword options: ``keys`` ("n", "r t", "Ctrl+s", "1-9"), ``chip``
    (key, icon, word), ``hint``, ``mode`` (name, on), ``keys_only``,
    ``repeats``, ``confirm``, ``closes``, ``opens``, ``enabled``.
    """
    __slots__ = ("_h", "_page")

    def __init__(self, handle: int, page: "Page") -> None:
        self._h, self._page = handle, page

    def group(self, name: str) -> "Commands":
        _lib.gh0st_commands_group(self._h, _s(name))
        return self

    def action(self, run: Union[int, CommandFn], label: str, **opts: Any) -> "Commands":
        """Does something. From the menu, the menu closes first."""
        _lib.gh0st_commands_action(self._h, self._page._command_id(run), _s(label))
        return self._shape(opts)

    def toggle(self, run: Union[int, CommandFn], label: str, on: bool,
               **opts: Any) -> "Commands":
        """On or off, flipped in place."""
        _lib.gh0st_commands_toggle(self._h, self._page._command_id(run), _s(label), on)
        return self._shape(opts)

    def choice(self, run: Union[int, CommandFn], label: str, value: str,
               **opts: Any) -> "Commands":
        """One of a few values: Left and Right come as PREV and NEXT."""
        _lib.gh0st_commands_choice(self._h, self._page._command_id(run), _s(label),
                                   _s(value))
        return self._shape(opts)

    def _shape(self, o: dict) -> "Commands":
        h = self._h
        if "keys" in o and not _lib.gh0st_commands_keys(h, _s(o.pop("keys"))):
            raise ValueError("a key spec word names no key")
        if "chip" in o:
            key, icon, word = o.pop("chip")
            _lib.gh0st_commands_chip(h, key, _s(icon), _s(word))
        if "hint" in o:
            _lib.gh0st_commands_hint(h, _s(o.pop("hint")))
        if "mode" in o:
            name, on = o.pop("mode")
            _lib.gh0st_commands_mode(h, _s(name), on)
        for flag in ("keys_only", "repeats", "confirm", "closes", "opens"):
            if o.pop(flag, False):
                getattr(_lib, "gh0st_commands_" + flag)(h)
        if "enabled" in o:
            _lib.gh0st_commands_enabled(h, bool(o.pop("enabled")))
        if o:
            raise TypeError(f"unknown command options: {', '.join(o)}")
        return self


class Dialog:
    """A question over the page, for :meth:`Cx.ask`.

    Options: ``value`` (the field's text), ``line``, ``yes`` and ``no``
    (the words for Enter and Esc), ``error`` (what was wrong last time),
    ``also`` (a second answer that loses data), ``danger``, ``hold``.
    """
    __slots__ = ("kind", "title", "line", "placeholder", "opts")

    def __init__(self, kind: int, title: str = "", line: str = "", placeholder: str = "",
                 **opts: Any) -> None:
        self.kind, self.title, self.line, self.placeholder = kind, title, line, placeholder
        self.opts = opts

    @classmethod
    def confirm(cls, title: str, line: str, **opts: Any) -> "Dialog":
        """A question to read before deciding."""
        return cls(0, title, line, **opts)

    @classmethod
    def text(cls, title: str, placeholder: str, **opts: Any) -> "Dialog":
        """One line of text, up to 255 bytes."""
        return cls(1, title, opts.pop("line", ""), placeholder, **opts)

    @classmethod
    def password(cls, title: str, **opts: Any) -> "Dialog":
        return cls(2, title, opts.pop("line", ""), **opts)

    @classmethod
    def device_password(cls) -> "Dialog":
        """The user's own password: one card in every app."""
        return cls(3)

    def _c(self, keep: list) -> _Dialog:
        o = dict(self.opts)
        flags = (1 if o.pop("danger", False) else 0) | (3 if o.pop("hold", False) else 0)
        d = _Dialog(ctypes.sizeof(_Dialog), self.kind, flags, _s(self.title, keep),
                    _s(self.line, keep), _s(self.placeholder, keep))
        for f in ("value", "yes", "no", "error", "also"):
            if f in o:
                setattr(d, f, _s(o.pop(f), keep))
        if o:
            raise TypeError(f"unknown dialog options: {', '.join(o)}")
        return d


# ---- The app -------------------------------------------------------------

_NO_CODE = None


class Cx:
    """What a page asks of the app during an event. Valid only during the
    hook it came with."""
    __slots__ = ("_h", "_page")

    def __init__(self, handle: int, page: "Page") -> None:
        self._h, self._page = handle, page

    def push(self, page: "Page") -> None:
        """Opens ``page`` on top. It starts once this hook returns."""
        _lib.gh0st_cx_push(self._h, _vtable(type(page)), _adopt(page))

    def back(self) -> None:
        """Closes this page, as Esc would."""
        _lib.gh0st_cx_back(self._h)

    def done(self) -> None:
        """Closes this page, for a step that is done."""
        _lib.gh0st_cx_done(self._h)

    def quit(self) -> None:
        """Ends the app: every page stops, top first."""
        _lib.gh0st_cx_quit(self._h)

    def redraw(self) -> None:
        """Draws again after ``ready``, which draws only when asked."""
        _lib.gh0st_cx_redraw(self._h)

    @overload
    def toast(self, text: str, /) -> None: ...
    @overload
    def toast(self, tone: Tone, text: str, /) -> None: ...

    def toast(self, a: Union[str, Tone], b: Optional[str] = None, /) -> None:
        """A toast: ``toast(text)``, or ``toast(tone, text)`` in a tone."""
        if b is None:
            _lib.gh0st_cx_toast(self._h, _s(str(a)))
        else:
            _lib.gh0st_cx_toast_tone(self._h, int(a), _s(b))

    def notify(self, text: str) -> None:
        """A toast in the app, or the shell's over whatever is in front."""
        _lib.gh0st_cx_notify(self._h, _s(text))

    def busy(self, text: str) -> None:
        """Work the user waits for: after 0.3 s a card, and keys wait."""
        _lib.gh0st_cx_busy(self._h, _s(text))

    def idle(self) -> None:
        _lib.gh0st_cx_idle(self._h)

    def show_keys(self) -> None:
        """Opens Help."""
        _lib.gh0st_cx_show_keys(self._h)

    @property
    def in_front(self) -> bool:
        return _lib.gh0st_cx_in_front(self._h)

    def keep_awake(self, on: bool) -> None:
        """Keeps the screen on while the app is in front."""
        _lib.gh0st_cx_keep_awake(self._h, on)

    def hold_screen(self, hold: bool) -> None:
        _lib.gh0st_cx_hold_screen(self._h, hold)

    def sound(self, sound: Sound) -> None:
        _lib.gh0st_cx_sound(self._h, int(sound))

    @overload
    def ask(self, id: int, dialog: Dialog, /) -> None: ...
    @overload
    def ask(self, dialog: Dialog, then: Callable[["Cx", Answer], None], /) -> None: ...

    def ask(self, a: Union[int, Dialog], b: Any, /) -> None:
        """Opens a dialog. ``ask(id, dialog)``: its answer comes to
        ``Page.answer`` with ``id``. ``ask(dialog, then)``: to
        ``then(cx, answer)``."""
        if isinstance(a, Dialog):
            dialog, aid = a, self._page._answer_id(b)
        else:
            dialog, aid = b, int(a)
        keep: list = []
        d = dialog._c(keep)
        _lib.gh0st_cx_ask(self._h, aid, ctypes.byref(d))

    @property
    def asking(self) -> bool:
        return _lib.gh0st_cx_asking(self._h)

    def after(self, ms: int, fn: Optional[Callable[["Cx"], None]] = None) -> int:
        """A timer that fires once: ``fn(cx)``, or ``Page.timer``."""
        t = _lib.gh0st_cx_after(self._h, ms)
        if fn is not None and t:
            self._page._timers[t] = (fn, True)
        return t

    def every(self, ms: int, fn: Optional[Callable[["Cx"], None]] = None) -> int:
        """A timer that fires until cancelled. Each firing wakes the CPU:
        keep timers for things on screen."""
        t = _lib.gh0st_cx_every(self._h, ms)
        if fn is not None and t:
            self._page._timers[t] = (fn, False)
        return t

    def cancel(self, timer: int) -> None:
        self._page._timers.pop(timer, None)
        _lib.gh0st_cx_cancel(self._h, timer)

    def to_next_minute(self) -> int:
        """Milliseconds to the wall clock's next minute."""
        return _lib.gh0st_cx_to_next_minute(self._h)

    def spawn(self, argv: Sequence[str],
              fn: Optional[Callable[["Cx", JobEvent], None]] = None) -> int:
        """Runs a program, no shell, in the loop. Each line, then its end,
        comes to ``fn(cx, event)``; without it, to ``Page.job``. It gets
        SIGTERM when the page closes."""
        keep: list = []
        arr = (Str * max(1, len(argv)))(*[_s(a, keep) for a in argv])
        job = _lib.gh0st_cx_spawn(self._h, arr, len(argv))
        if job and fn is not None:
            self._page._jobs[job] = fn
        return job

    def spawn_with_input(self, argv: Sequence[str], input: Union[str, bytes]) -> int:
        """As :meth:`spawn` with no function, with ``input`` on its stdin,
        which then closes."""
        keep: list = []
        arr = (Str * max(1, len(argv)))(*[_s(a, keep) for a in argv])
        b = _bytes(input)
        return _lib.gh0st_cx_spawn_with_input(self._h, arr, len(argv),
                                              ctypes.cast(c_char_p(b), c_void_p), len(b))

    def net_tool(self, argv: Sequence[str], iface: Optional[str] = None,
                 monitor: bool = False,
                 fn: Optional[Callable[["Cx", JobEvent], None]] = None) -> int:
        """Runs a Network tool (docs/kali.md): a listed tool, in Kali, with
        CAP_NET_RAW and CAP_NET_ADMIN only. The app asks for it with
        ``X-Gh0st-Permissions=nettools`` and the user grants it. Lines and
        the end come as for :meth:`spawn`; the SDK asks for the password.
        A refusal is a line, then exit 210 (password), 211 (no grant), 212
        (not listed), 213 (no Kali), 214 (interface in use) or 215.
        ``iface`` readies that Wi-Fi interface first, in monitor mode with
        ``monitor``."""
        keep: list = []
        arr = (Str * max(1, len(argv)))(*[_s(a, keep) for a in argv])
        job = _lib.gh0st_cx_net_tool_on(self._h, _s(iface or "", keep), monitor,
                                        arr, len(argv))
        if job and fn is not None:
            self._page._jobs[job] = fn
        return job

    @property
    def net_tool_folder(self) -> str:
        """``~/.local/share/net-tools/<app>``: where a Network tool runs
        and writes its captures."""
        return os.fsdecode(_raw(_lib.gh0st_cx_net_tool_folder(self._h)))

    def watch(self, fd: int) -> int:
        """Joins an fd of the page's own to the loop: ``Page.ready`` when
        it is readable. Make it non-blocking."""
        return _lib.gh0st_cx_watch(self._h, fd)

    def unwatch(self, watch: int) -> None:
        _lib.gh0st_cx_unwatch(self._h, watch)

    def write(self, watch: int, data: Union[str, bytes]) -> None:
        """Writes without blocking; what doesn't fit waits its turn."""
        b = _bytes(data)
        _lib.gh0st_cx_write(self._h, watch, ctypes.cast(c_char_p(b), c_void_p), len(b))

    def get_str(self, key: str) -> Optional[str]:
        """A value of the shared settings. Start keys with the app's name
        and a dot."""
        out = Str()
        if not _lib.gh0st_cx_get_str(self._h, _s(key), ctypes.byref(out)):
            return None
        return _text(out)

    def get_int(self, key: str) -> Optional[int]:
        out = c_int64()
        return out.value if _lib.gh0st_cx_get_int(self._h, _s(key), ctypes.byref(out)) else None

    def get_bool(self, key: str) -> Optional[bool]:
        out = c_bool()
        return out.value if _lib.gh0st_cx_get_bool(self._h, _s(key), ctypes.byref(out)) else None

    def set_str(self, key: str, value: str) -> None:
        _lib.gh0st_cx_set_str(self._h, _s(key), _s(value))

    def set_int(self, key: str, value: int) -> None:
        _lib.gh0st_cx_set_int(self._h, _s(key), value)

    def set_bool(self, key: str, value: bool) -> None:
        _lib.gh0st_cx_set_bool(self._h, _s(key), value)

    def remove(self, key: str) -> None:
        _lib.gh0st_cx_remove(self._h, _s(key))

    @property
    def data_dir(self) -> str:
        """``~/.local/share/<app id>``, for the app's own files."""
        return os.fsdecode(_raw(_lib.gh0st_cx_data_dir(self._h)))

    def post(self, tag: str, title: str, body: str) -> None:
        """A notice that waits in the shell's list; the same tag replaces it."""
        _lib.gh0st_cx_post(self._h, _s(tag), _s(title), _s(body))

    def unpost(self, tag: str) -> None:
        _lib.gh0st_cx_unpost(self._h, _s(tag))

    def open(self, app: str) -> None:
        """Another app, by its desktop file stem or program."""
        _lib.gh0st_cx_open(self._h, _s(app))

    def open_file(self, path: str) -> None:
        _lib.gh0st_cx_open_file(self._h, _s(os.fsencode(path)))

    def copy(self, data: Union[str, bytes]) -> bool:
        b = _bytes(data)
        return _lib.gh0st_cx_copy(self._h, ctypes.cast(c_char_p(b), c_void_p), len(b))

    def paste(self) -> Optional[bytes]:
        """What was copied last, or None (nothing, or the app is behind)."""
        out = Str()
        return _raw(out) if _lib.gh0st_cx_paste(self._h, ctypes.byref(out)) else None


class Page:
    """A page. Override ``title`` and ``draw``; every other hook has a
    default. ``docs/lifecycle.md`` has the order they come in.

    Hooks that run for every frame (``title``, ``draw``, ``bars``,
    ``commands``, ``typing`` and the top bar's) change no state.
    """

    def title(self) -> str:
        """The page's name in the top bar."""
        return ""

    def draw(self, ui: Ui) -> None:
        """Draws in what the bars leave."""

    def icon(self) -> str:
        """A Lucide name for the top bar."""
        return ""

    def context(self) -> Optional[str]:
        """What follows the title, muted."""
        return None

    def about(self) -> str:
        """A few sentences Help shows first."""
        return ""

    def status(self) -> Optional[tuple[str, Tone]]:
        """One word in the top bar, in a tone: ("REC", Tone.CRITICAL)."""
        return None

    def bars(self, bars: Bars) -> None:
        """The OS bars and the chips."""

    def commands(self, c: Commands) -> None:
        """What the user can do: the menu, keys, Help and chips."""

    def typing(self) -> bool:
        """True while a text field has focus."""
        return False

    def start(self, cx: Cx) -> None:
        """The page has opened."""

    def stop(self, cx: Cx) -> None:
        """The page closes or the app quits. Save state here."""

    def covered(self, cx: Cx) -> None:
        """Help, the menu, a dialog or the busy card came over the page."""

    def uncovered(self, cx: Cx) -> None:
        """The page above this one closed."""

    def front(self, front: bool, cx: Cx) -> None:
        """The app came to the front, or went behind another."""

    def key(self, key: Key, cx: Cx) -> None:
        """A key press. Esc and 4 go to ``back``."""

    def back(self, cx: Cx) -> bool:
        """Esc or 4: return False to stay."""
        return True

    def command(self, id: int, step: Step, cx: Cx) -> None:
        """A command given by id ran."""

    def answer(self, id: int, answer: Answer, cx: Cx) -> None:
        """A dialog asked with ``id`` closed."""

    def timer(self, timer: int, cx: Cx) -> None:
        """A timer started without a function fired."""

    def job(self, job: int, event: JobEvent, cx: Cx) -> None:
        """A job started without functions printed a line or ended."""

    def ready(self, watch: int, cx: Cx) -> None:
        """A watched fd is readable."""

    def opened(self, paths: list[str], cx: Cx) -> None:
        """Files to open: the app's start, or the shell's."""

    def network_changed(self, cx: Cx) -> None:
        """A link or an address came or went."""

    def low_memory(self, level: int, cx: Cx) -> None:
        """Memory runs short: drop what can be built again."""

    def locked(self, locked: bool, cx: Cx) -> None:
        """The device locked or unlocked."""

    def pointer(self, e: Pointer, cx: Cx) -> bool:
        """A pointer event. Return True to take it."""
        return False

    # Routing for functions given in place of ids. A function's id is
    # kept by its code and its place among this hook's, so a lambda made
    # anew each frame keeps one id. One with no code, a partial or a
    # callable object, is kept by its place alone.
    _FIRST_FN = 0xF000_0000

    def _state(self) -> dict:
        st = self.__dict__.get("_gh0st")
        if st is None:
            st = {"ids": {}, "fns": {}, "seen": {}, "where": "", "timers": {}, "jobs": {},
                  "answers": {}, "next_answer": 0}
            self.__dict__["_gh0st"] = st
        return st

    @property
    def _timers(self) -> dict:
        return self._state()["timers"]

    @property
    def _jobs(self) -> dict:
        return self._state()["jobs"]

    def _command_id(self, run: Union[int, CommandFn]) -> int:
        if isinstance(run, int):
            return run
        st = self._state()
        code = getattr(getattr(run, "__func__", run), "__code__", None)
        where = st["where"]
        nth = st["seen"].get((where, code), 0)
        st["seen"][(where, code)] = nth + 1
        key = (where, code, nth)
        cid = st["ids"].get(key)
        if cid is None:
            cid = st["ids"][key] = Page._FIRST_FN + len(st["ids"])
        st["fns"][cid] = run
        return cid

    def _answer_id(self, fn: Callable[[Cx, Answer], None]) -> int:
        st = self._state()
        aid = 0xFFF0_0000 | (st["next_answer"] & 0xFFFFF)
        st["next_answer"] += 1
        st["answers"][aid] = fn
        return aid


# ---- Hooks ---------------------------------------------------------------

_pages: dict[int, Page] = {}
_next_handle = [1]
_failure: list[BaseException] = []


def _adopt(page: Page) -> int:
    h = _next_handle[0]
    _next_handle[0] += 1
    _pages[h] = page
    return h


def _fail(e: BaseException) -> None:
    if not _failure:
        _failure.append(e)
    _lib.gh0st_quit()


def _guard(default: Any = None) -> Callable:
    def wrap(fn: Callable) -> Callable:
        def hook(*args: Any) -> Any:
            try:
                return fn(*args)
            except BaseException as e:  # noqa: BLE001: nothing may reach C
                _fail(e)
                return default
        return hook
    return wrap


def _page(u: int) -> Page:
    return _pages[u]


@_guard()
def _destroy(u: int) -> None:
    _pages.pop(u, None)


def _text_hook(name: str) -> Callable:
    @_guard()
    def hook(u: int, out: int) -> None:
        v = getattr(_page(u), name)()
        if v is not None:
            _lib.gh0st_text_set(out, _s(v))
    return hook


def _count_from(p: Page, where: str) -> None:
    """Functions given in this hook count their places afresh."""
    st = p._state()
    st["where"] = where
    for k in [k for k in st["seen"] if k[0] == where]:
        del st["seen"][k]


@_guard()
def _draw(u: int, ui: int) -> None:
    _page(u).draw(Ui(ui))


@_guard()
def _status(u: int, out: int, tone: Any) -> None:
    s = _page(u).status()
    if s:
        _lib.gh0st_text_set(out, _s(s[0]))
        tone[0] = int(s[1])


@_guard()
def _bars(u: int, b: int) -> None:
    p = _page(u)
    _count_from(p, "bars")
    p.bars(Bars(b, p))


@_guard()
def _commands(u: int, c: int) -> None:
    p = _page(u)
    _count_from(p, "commands")
    p.commands(Commands(c, p))


@_guard(False)
def _typing(u: int) -> bool:
    return bool(_page(u).typing())


def _cx_hook(name: str) -> Callable:
    @_guard()
    def hook(u: int, c: int) -> None:
        p = _page(u)
        getattr(p, name)(Cx(c, p))
    return hook


@_guard()
def _front(u: int, c: int, front: bool) -> None:
    p = _page(u)
    p.front(front, Cx(c, p))


@_guard()
def _key(u: int, c: int, k: Any) -> None:
    p = _page(u)
    p.key(Key(k[0].kind, k[0].code), Cx(c, p))


@_guard(True)
def _back(u: int, c: int) -> bool:
    p = _page(u)
    return bool(p.back(Cx(c, p)))


@_guard()
def _command(u: int, c: int, cid: int, s: Any) -> None:
    p = _page(u)
    step = Step(s[0].kind, s[0].n)
    fn = p._state()["fns"].get(cid)
    if fn is not None:
        fn(Cx(c, p), step)
    else:
        p.command(cid, step, Cx(c, p))


@_guard()
def _answer(u: int, c: int, aid: int, kind: int, text: Any) -> None:
    p = _page(u)
    a = Answer(kind, _text(text[0]))
    fn = p._state()["answers"].pop(aid, None)
    if fn is not None:
        fn(Cx(c, p), a)
    else:
        p.answer(aid, a, Cx(c, p))


@_guard()
def _timer(u: int, c: int, t: int) -> None:
    p = _page(u)
    entry = p._timers.get(t)
    if entry is None:
        return p.timer(t, Cx(c, p))
    fn, once = entry
    if once:
        del p._timers[t]
    fn(Cx(c, p))


@_guard()
def _job(u: int, c: int, job: int, e: Any) -> None:
    p = _page(u)
    ev = e[0]
    event = JobEvent(ev.kind, _text(ev.line), ev.code if ev.has_code else None)
    fn = p._jobs.get(job)
    if fn is None:
        return p.job(job, event, Cx(c, p))
    if event.kind == JobEvent.DONE:
        del p._jobs[job]
    fn(Cx(c, p), event)


@_guard()
def _ready(u: int, c: int, w: int) -> None:
    p = _page(u)
    p.ready(w, Cx(c, p))


@_guard()
def _opened(u: int, c: int, paths: Any, n: int) -> None:
    p = _page(u)
    p.opened([os.fsdecode(_raw(paths[i])) for i in range(n)], Cx(c, p))


@_guard()
def _low_memory(u: int, c: int, level: int) -> None:
    p = _page(u)
    p.low_memory(level, Cx(c, p))


@_guard()
def _locked(u: int, c: int, on: bool) -> None:
    p = _page(u)
    p.locked(on, Cx(c, p))


@_guard(False)
def _pointer(u: int, c: int, e: Any) -> bool:
    p = _page(u)
    v = e[0]
    r = v.rect
    ev = Pointer(v.kind, v.x, v.y, v.raw if v.has_raw else None, Rect(r.x, r.y, r.w, r.h),
                 v.fraction, v.wheel, v.touch)
    return bool(p.pointer(ev, Cx(c, p)))


# Hooks that run for every frame go in a page's vtable only when its
# class overrides them: each crossing costs a Python call per frame.
_PER_FRAME = {
    "icon": _text_hook("icon"),
    "context": _text_hook("context"),
    "about": _text_hook("about"),
    "status": _status,
    "bars": _bars,
    "commands": _commands,
    "typing": _typing,
    "pointer": _pointer,
    "key": _key,
    "back": _back,
    "command": _command,
}
_ALWAYS = {
    "destroy": _destroy,
    "title": _text_hook("title"),
    "draw": _draw,
    "start": _cx_hook("start"),
    "stop": _cx_hook("stop"),
    "covered": _cx_hook("covered"),
    "uncovered": _cx_hook("uncovered"),
    "front": _front,
    "answer": _answer,
    "timer": _timer,
    "job": _job,
    "ready": _ready,
    "opened": _opened,
    "network_changed": _cx_hook("network_changed"),
    "low_memory": _low_memory,
    "locked": _locked,
}
# The ctypes callbacks themselves, alive as long as the module.
_FNS = {name: dict(_HOOKS)[name](fn) for name, fn in {**_ALWAYS, **_PER_FRAME}.items()}
_vtables: dict[type, _VTable] = {}

# A per-frame hook a page needs although its class doesn't override it:
# `command` routes functions given to Commands and Bars.
_NEEDS = {"command": ("commands", "bars")}


def _vtable(cls: type) -> Any:
    vt = _vtables.get(cls)
    if vt is None:
        vt = _VTable()
        vt.size = ctypes.sizeof(_VTable)
        for name in _ALWAYS:
            setattr(vt, name, _FNS[name])
        for name in _PER_FRAME:
            own = getattr(cls, name) is not getattr(Page, name)
            needed = any(getattr(cls, n) is not getattr(Page, n) for n in _NEEDS.get(name, ()))
            if own or needed:
                setattr(vt, name, _FNS[name])
        _vtables[cls] = vt
    return ctypes.byref(vt)


def quit() -> None:  # noqa: A001: the SDK's name for it
    """Ends the running app as SIGTERM would. Safe from any hook."""
    _lib.gh0st_quit()


def run(page: Page, app_id: Optional[str] = None,
        argv: Optional[Sequence[str]] = None) -> int:
    """Runs the app whose first page is ``page``, until it ends, and
    returns its exit code.

    ``app_id`` names ``Cx.data_dir`` and the app to the shell; the
    package's name is a good one. Without it, ``$GH0ST_APP_ID`` or the
    program's name, which for a script is ``python3``. ``argv`` defaults to
    ``sys.argv``: ``--sim DIR`` runs the app on a PC, keys from stdin and
    frames into DIR.
    """
    if app_id:
        os.environ.setdefault("GH0ST_APP_ID", app_id)
    args = list(sys.argv if argv is None else argv) or ["app"]
    raw = (c_char_p * len(args))(*[os.fsencode(a) for a in args])
    handle = _adopt(page)
    _failure.clear()
    r = _lib.gh0st_run_v(SDK, _vtable(type(page)), handle, len(args), raw)
    if r < 0:
        _pages.pop(handle, None)
        why = {-1: "the library is another SDK major", -2: "a bad page",
               -3: "an app already runs"}.get(r, str(r))
        raise RuntimeError(f"gh0st_app.run: {why}")
    if _failure:
        raise _failure.pop()
    return r
