# SPDX-License-Identifier: GPL-3.0-or-later
"""The emulator, used from outside as a person uses a phone: touches, the
words on the screen, screenshots, the network switch. Nothing here reaches
into the app, except `App` which starts it from a known state."""

import html
import io
import json
import os
import re
import subprocess
import time
from dataclasses import dataclass
from pathlib import Path

import numpy as np
from PIL import Image

SDK = Path(os.environ.get("ANDROID_HOME", Path.home() / "Android/Sdk"))
PKG = "org.dhruvanav.dhruva"
DATA = f"/data/data/{PKG}"
PORT = 5580


class Press:
    """A pattern that only something to press can match, not a heading."""
    def __init__(self, words):
        self.words = re.compile(words)

    def __repr__(self):
        return f"Press({self.words.pattern!r})"


class Missing(Exception):
    """Something the case needs is not on the screen."""


@dataclass
class Node:
    text: str
    box: tuple
    on: bool = True
    checked: bool | None = None
    scrolls: bool = False
    cls: str = ""

    @property
    def mid(self):
        return (self.box[0] + self.box[2]) // 2, (self.box[1] + self.box[3]) // 2


class Device:
    def __init__(self, serial=f"emulator-{PORT}"):
        self.serial, self.proc = serial, None
        self.taps = 0

    # The machine.

    def adb(self, *a, check=True, raw=False, timeout=120):
        r = subprocess.run([str(SDK / "platform-tools/adb"), "-s", self.serial, *a],
                           capture_output=True, timeout=timeout)
        if check and r.returncode:
            raise RuntimeError(f"adb {a[:3]}: {r.stderr.decode()[-400:] or r.stdout.decode()[-400:]}")
        return r.stdout if raw else r.stdout.decode(errors="replace").strip()

    def sh(self, cmd, **k):
        return self.adb("shell", cmd, **k)

    def boot(self, avd, log):
        listed = subprocess.run([str(SDK / "platform-tools/adb"), "devices"], capture_output=True, text=True).stdout
        if self.serial in listed:
            raise SystemExit(f"An emulator is already on port {PORT}; not starting a second.")
        self.proc = subprocess.Popen(
            [str(SDK / "emulator/emulator"), "-avd", avd, "-port", str(PORT), "-read-only", "-no-snapshot",
             "-no-window", "-no-audio", "-no-boot-anim", "-gpu", "swiftshader_indirect", "-memory", "3072",
             "-cores", "4", "-camera-back", "none"], stdout=open(log, "w"), stderr=subprocess.STDOUT)
        self.adb("wait-for-device", timeout=300)
        end = time.time() + 300
        while self.sh("getprop sys.boot_completed", check=False) != "1":
            if time.time() > end or self.proc.poll() is not None:
                raise SystemExit(f"The emulator did not boot; see {log}")
            time.sleep(2)
        self.adb("root")
        time.sleep(2)
        self.adb("wait-for-device")
        for s in ("window_animation_scale", "transition_animation_scale", "animator_duration_scale"):
            self.sh(f"settings put global {s} 0")

    def stop(self):
        if self.proc:
            self.adb("emu", "kill", check=False)
            try:
                self.proc.wait(60)
            except subprocess.TimeoutExpired:
                self.proc.kill()

    def online(self, on):
        """Aeroplane mode off or on."""
        self.sh(f"cmd connectivity airplane-mode {'disable' if on else 'enable'}")
        end = time.time() + 40
        while on and time.time() < end:
            if self.sh("ping -c1 -W1 10.0.2.2 >/dev/null 2>&1 && echo up", check=False) == "up":
                return
            time.sleep(1)

    # Eyes.

    def screen(self):
        """What is on the screen, as TalkBack would read it."""
        for _ in range(4):
            out = self.sh("uiautomator dump /sdcard/u.xml >/dev/null 2>&1; cat /sdcard/u.xml; rm -f /sdcard/u.xml",
                          check=False)
            if "<node" in out:
                break
            time.sleep(0.5)
        nodes = []
        for m in re.finditer(r"<node [^>]*>", out):
            def g(k):
                f = re.search(rf' {k}="([^"]*)"', m[0])
                return html.unescape(f[1]) if f else ""
            b = tuple(map(int, re.findall(r"-?\d+", g("bounds"))))
            text = g("text") or g("content-desc") or g("hint")
            tick = g("checked") == "true" if g("checkable") == "true" else None
            if text or tick is not None or g("scrollable") == "true" or "EditText" in g("class"):
                nodes.append(Node(text, b, g("enabled") == "true", tick, g("scrollable") == "true",
                                  g("class").split(".")[-1]))
        return nodes

    def words(self):
        return [n.text for n in self.screen() if n.text]

    def find(self, what, nodes=None, last=False):
        if isinstance(what, Press):
            nodes = [n for n in (self.screen() if nodes is None else nodes) if n.cls == "Button"]
            what = what.words
        return self._find(what, nodes, last)

    def _find(self, what, nodes=None, last=False):
        """The node whose first line, or whole text, is `what` (or a match
        of it, when it is a compiled pattern)."""
        nodes = self.screen() if nodes is None else nodes
        hit = [n for n in nodes if (what.search(n.text) if isinstance(what, re.Pattern)
                                    else n.text == what or n.text.split("\n")[0] == what)]
        return (hit[-1] if last else hit[0]) if hit else None

    def see(self, what, wait=10, gone=False):
        """Waits for it; None when it does not come (or go)."""
        end = time.time() + wait
        while True:
            n = self.find(what)
            if bool(n) != gone:
                return n or True
            if time.time() > end:
                return None
            time.sleep(0.3)

    def shot(self):
        return Image.open(io.BytesIO(self.adb("exec-out", "screencap", "-p", raw=True))).convert("RGB")

    # Fingers.

    def tap_xy(self, x, y):
        self.taps += 1
        self.sh(f"input tap {int(x)} {int(y)}")
        time.sleep(0.5)

    def tap(self, what, wait=10, last=False):
        n = self.see(what, wait)
        if not n:
            raise Missing(f"no {what!r} on the screen: {[t[:40] for t in self.words()][:25]}")
        if last:
            n = self.find(what, last=True) or n
        self.tap_xy(*n.mid)
        return n

    def drag(self, a, b, ms=600):
        """A finger down at `a`, held a moment, moved to `b`, held, lifted."""
        self.taps += 1
        steps = max(6, ms // 40)
        path = [(a[0] + (b[0] - a[0]) * i / steps, a[1] + (b[1] - a[1]) * i / steps) for i in range(1, steps + 1)]
        cmd = [f"input motionevent DOWN {a[0]:.0f} {a[1]:.0f}"]
        cmd += [f"input motionevent MOVE {x:.0f} {y:.0f}" for x, y in path]
        cmd += [f"input motionevent MOVE {b[0]:.0f} {b[1]:.0f}"] * 3 + [f"input motionevent UP {b[0]:.0f} {b[1]:.0f}"]
        self.sh("; ".join(cmd))
        time.sleep(0.6)

    def pinch(self, mid, start, end, ms=500):
        """Two fingers on a level line about `mid`, `start` px apart, moved to
        `end` px apart: the only way to send two is the touch screen's own
        event file."""
        if not getattr(self, "_touch", None):
            out = self.sh("getevent -p")
            self._touch = re.search(r"add device \d+: (\S+)\n\s+name:\s+\"virtio_input_multi_touch_1\"", out)[1]
            self._size = tuple(map(int, self.sh("wm size").split()[-1].split("x")))
        w, h = self._size
        ev = lambda t, c, v: f"sendevent {self._touch} {t} {c} {int(v)}"

        def at(gap):
            out = []
            for slot, x in ((0, mid[0] - gap / 2), (1, mid[0] + gap / 2)):
                out += [ev(3, 47, slot), ev(3, 53, x * 32767 / w), ev(3, 54, mid[1] * 32767 / h)]
            return out

        cmd = [ev(3, 47, 0), ev(3, 57, 100), ev(3, 58, 1024), ev(3, 47, 1), ev(3, 57, 101), ev(3, 58, 1024),
               *at(start), ev(0, 0, 0)]
        n = 12
        for i in range(1, n + 1):
            cmd += [*at(start + (end - start) * i / n), ev(0, 0, 0), f"sleep {ms / 1000 / n:.3f}"]
        cmd += ["sleep 0.2"]
        for slot in (0, 1):
            cmd += [ev(3, 47, slot), ev(3, 58, 0), ev(3, 57, -1)]
        cmd += [ev(0, 0, 0)]
        self.taps += 1
        self.sh("; ".join(cmd))
        time.sleep(0.8)

    def scroll_to(self, what, down=True, turns=12, area=None):
        """Scrolls the lowest scrolling list until `what` shows whole."""
        last = None
        for _ in range(turns):
            nodes = self.screen()
            lists = [n for n in nodes if n.scrolls and n.box[3] - n.box[1] > 200]
            # The time bar scrolls too, and comes last.
            lists = [n for n in lists if n.cls == "ScrollView"] or lists
            box = area or (lists[-1].box if lists else (0, 1000, 1080, 2200))
            n = self.find(what, nodes)
            # A row cut by the list's edge ends exactly there.
            if n and n.box[3] < box[3] - 2 and n.box[1] > box[1] + 2 and n.box[3] - n.box[1] > 8:
                return n
            now = [(x.text, x.box) for x in nodes]
            if now == last:
                return n
            last = now
            x, top, end = box[0] + 24, box[1] + (box[3] - box[1]) * 0.25, box[1] + (box[3] - box[1]) * 0.75
            a, b = (end, top) if down else (top, end)
            self.sh(f"input swipe {x} {a:.0f} {x} {b:.0f} 500")
            time.sleep(0.6)
        return self.find(what)

    def keyboard(self):
        return "mInputShown=true" in self.sh("dumpsys input_method | grep mInputShown", check=False)

    def type_into(self, node, text):
        """Types over what the field holds, and puts the keyboard away."""
        self.tap_xy(*node.mid)
        time.sleep(1)
        self.sh("input keycombination 113 29; input keyevent 67")
        self.sh(f"input text '{text}'")
        time.sleep(0.4)
        if self.keyboard():
            self.back()
            time.sleep(0.6)

    def back(self):
        self.taps += 1
        self.sh("input keyevent 4")
        time.sleep(0.6)

    def home(self):
        self.sh("input keyevent 3")
        time.sleep(1)


class App:
    """The app from a known state."""

    def __init__(self, dev: Device):
        self.d = dev

    def install(self, apk):
        self.d.adb("uninstall", PKG, check=False)
        self.d.adb("install", "-g", str(apk), timeout=300)

    def install_parts(self, folder):
        """An app in split files, such as an x86_64 set made from a bundle."""
        self.d.adb("uninstall", PKG, check=False)
        self.d.adb("install-multiple", "-g", *map(str, sorted(Path(folder).glob("*.apk"))), timeout=300)

    def update(self, apk):
        """Over the installed app, its data kept. `-d`: a test build has a
        lower version number than a release."""
        self.d.adb("install", "-r", "-d", "-g", str(apk), timeout=300)

    def use_standin(self, port, root_der):
        """The two servers' names lead to this machine's stand-in."""
        self.net = json.dumps({"ip": "10.0.2.2", "root_der_hex": Path(root_der).read_bytes().hex()})
        self.d.sh(f"iptables -t nat -A OUTPUT -d 10.0.2.2 -p tcp --dport 443 -j DNAT --to-destination 10.0.2.2:{port}")

    def write_net(self, on=True):
        f = f"{DATA}/files/e2e-net.json"
        if not on:
            self.d.sh(f"rm -f {f}")
            return
        self.d.sh(f"mkdir -p {DATA}/files; echo '{self.net}' > {f}; "
                  f"chown $(stat -c %u:%g {DATA}) {DATA}/files {f}; chcon $(stat -c %C {DATA}) {DATA}/files {f}")

    def start(self):
        self.d.sh(f"am start -W -n {PKG}/.MainActivity")

    def kill(self):
        self.d.sh(f"am force-stop {PKG}")

    def pid(self):
        return self.d.sh(f"pidof {PKG}", check=False)

    def save(self, name):
        """Keeps the app's data as it is now, to start cases from."""
        self.kill()
        self.d.sh(f"cd {DATA} && tar -cf /data/local/tmp/{name}.tar --exclude=./cache --exclude=./code_cache --exclude=./lib .")

    def load(self, name):
        """Puts it back. An app installed again is another user to Android,
        so the files get the owner and label its folder has now."""
        self.kill()
        self.d.sh(f"cd {DATA} && o=$(stat -c %u:%g .) && c=$(stat -c %C .) && "
                  f"find . -mindepth 1 -maxdepth 1 ! -name lib -exec rm -rf {{}} + ; "
                  f"tar -xf /data/local/tmp/{name}.tar && chown -R $o . && chcon -R $c .")

    def plugin_files(self, plugin):
        """Names and sizes in the plugin's folder (for storage checks)."""
        out = self.d.sh(f"cd {DATA}/files && find . -path '*{plugin}/data*' -type f -exec stat -c '%s %n' {{}} +", check=False)
        return {l.split(" ", 1)[1]: int(l.split(" ", 1)[0]) for l in out.splitlines() if " " in l and l[0].isdigit()}


# Pixels.

def changed(a, b, box, tolerance=24):
    """The share of `box` where two screenshots differ."""
    x = np.asarray(a.crop(box), int)
    y = np.asarray(b.crop(box), int)
    return float((np.abs(x - y).max(axis=2) > tolerance).mean())


def share(img, box, rgb, tolerance=20):
    x = np.asarray(img.crop(box), int)
    return float((np.abs(x - np.array(rgb)).max(axis=2) <= tolerance).mean())


def white(img, box=None, floor=200):
    x = np.asarray(img.crop(box) if box else img, int)
    return int((x.min(axis=2) >= floor).sum())
