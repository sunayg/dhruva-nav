#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Make app/assets/sounds/notice.wav, the sound of a plugin notice.

Two sine tones of 0.15 s, 660 Hz then 880 Hz, 44.1 kHz mono, 16 bit, at
-18 dBFS (peak). A short fade at each end stops clicks. Self-made, CC0.
Run from the repository root: python3 scripts/make-notice-sound.py
"""

import math
import struct
import sys
import wave

RATE = 44100
TONE_S = 0.15
FREQS = (660.0, 880.0)
PEAK = 10 ** (-18 / 20)  # -18 dBFS
FADE_S = 0.005
OUT = "app/assets/sounds/notice.wav"


def tone(freq):
    n = round(RATE * TONE_S)
    fade = round(RATE * FADE_S)
    out = []
    for i in range(n):
        gain = min(1.0, i / fade, (n - 1 - i) / fade)
        v = math.sin(2 * math.pi * freq * i / RATE) * PEAK * gain
        out.append(round(v * 32767))
    return out


def main(path):
    samples = [s for f in FREQS for s in tone(f)]
    with wave.open(path, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(struct.pack("<%dh" % len(samples), *samples))


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else OUT)
