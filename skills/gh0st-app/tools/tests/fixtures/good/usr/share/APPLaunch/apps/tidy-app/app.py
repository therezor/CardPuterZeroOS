import os
import select
import signal

from PIL import ImageFont

FB = os.environ.get("LV_LINUX_FBDEV_DEVICE", "/dev/fb_lcd")
KEYS = os.environ.get("LV_LINUX_KEYBOARD_DEVICE", "/dev/input/cardputer-zero-internal")
STATE = os.path.join(os.path.expanduser("~"), ".local/share/tidy-app/state")


def load_font(size):
    try:
        return ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", size)
    except OSError:
        return ImageFont.load_default()


def main():
    signal.signal(signal.SIGTERM, lambda *_: os._exit(0))
    keys = os.open(KEYS, os.O_RDONLY | os.O_NONBLOCK)
    while True:
        select.select([keys], [], [])
        os.read(keys, 24 * 64)


if __name__ == "__main__":
    main()
