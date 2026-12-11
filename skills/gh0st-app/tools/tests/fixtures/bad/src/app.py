import subprocess
import time

import evdev
from PIL import ImageFont

fb = open("/dev/fb1", "wb")
kbd = evdev.InputDevice("/dev/input/event0")
kbd.grab()
font = ImageFont.truetype("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", 14)
save = open("/opt/bad/state", "w")
home = "/home/pi/bad"
subprocess.run(["ffmpeg", "-i", "x"])
while True:
    time.sleep(0.01)
