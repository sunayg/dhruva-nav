# SPDX-License-Identifier: GPL-3.0-or-later
"""What a sailor does in the weather plugin, in their words: open the panel,
set an area, download, look at the chart. The cases are made of these."""

import re
import time

from device import Missing, changed

MAP = (0, 130, 860, 1700)  # The chart, clear of the buttons and the strips.
LON = re.compile(r"(\d+)°(\d+\.\d+)′ ([NSEW])")


def box_of(text):
    """(south, north, west, east) from "18°54.00′ N to …"."""
    v = [(int(d) + float(m) / 60) * (-1 if h in "SW" else 1) for d, m, h in LON.findall(text)]
    return tuple(v[:4]) if len(v) >= 4 else None


class Sailor:
    def __init__(self, dev, app, net, plugin):
        self.d, self.app, self.net = dev, app, net
        # As the menu has it.
        self.plugin = plugin

    # The chart.

    def at_chart(self):
        """Back to the bare chart from wherever it is."""
        for _ in range(8):
            n = self.d.screen()
            if self.d.find("Menu", n) and not self.d.find("Scrim", n):
                return
            if self.d.find("Close", n):
                self.d.tap("Close")
            elif self.d.find("Menu", n) is None and self.d.find("Back", n):
                self.d.tap("Back")
            else:
                self.d.back()
        raise Missing(f"cannot get back to the chart: {self.d.words()[:20]}")

    def boat_at(self, lat, lon):
        """The boat (the phone's GPS) is here, and the chart is on it."""
        self.at_chart()
        for _ in range(3):
            self.d.adb("emu", "geo", "fix", str(lon), str(lat))
            time.sleep(1)
        n = self.d.find(re.compile("^(Centre on boat|Follow boat|Show boat|Not following|Following boat)"))
        if n and n.text != "Following boat":
            self.d.tap_xy(*n.mid)
        time.sleep(1.5)

    def zoom(self, steps):
        """Pinch in (+) or out (−); one step is about two zoom levels."""
        for _ in range(abs(steps)):
            # Above the buttons, so that both fingers are on the chart.
            self.d.pinch((540, 800), *((200, 800) if steps > 0 else (800, 200)))
        time.sleep(2)

    # The panel.

    def open_panel(self):
        self.at_chart()
        self.d.tap("Menu")
        self.d.tap(self.plugin)
        if not self.d.see("Get forecast", 10):
            raise Missing(f"the panel did not open: {self.d.words()[:20]}")

    def in_panel(self, what, down=None):
        """Scrolls the panel to it."""
        n = None
        if down is not False:
            n = self.d.scroll_to(what, True)
        return n or self.d.scroll_to(what, False)

    def tap_in_panel(self, what, down=None):
        n = self.in_panel(what, down)
        if not n:
            raise Missing(f"no {what!r} in the panel: {self.d.words()}")
        self.d.tap_xy(*n.mid)
        return n

    def area_text(self):
        n = self.in_panel(re.compile("^Area"), False)
        return n.text if n else ""

    def type_area(self, south, north, west, east, apply=True):
        self.in_panel("Get forecast", False)
        if not self.d.find("Set area"):
            self.d.tap("Type corners")
        for i, v in enumerate((south, north, west, east)):
            n = None
            for _ in range(4):
                boxes = [x for x in self.d.screen() if x.cls == "EditText"]
                if len(boxes) > i:
                    n = boxes[i]
                    break
                self.d.scroll_to(["South", "North", "West", "East"][i], True, 2)
            if not n:
                raise Missing("no corner fields")
            self.d.type_into(n, v)
        if apply:
            self.tap_in_panel("Set area")
            time.sleep(1)

    def model(self, title):
        self.in_panel(re.compile("^Model"), False)
        self.d.tap(re.compile("^Model"))
        n = self.d.see(title, 3) or self.d.scroll_to(title)
        if not n:
            raise Missing(f"no model {title!r}: {self.d.words()}")
        n = self.d.find(title, last=True) or n
        self.d.tap_xy(*n.mid)
        time.sleep(0.8)

    def days(self, n, longest):
        """The slider: a tap where `n` days is."""
        self.in_panel(re.compile("^Length"), None)
        bar = next(x for x in self.d.screen() if x.cls == "SeekBar")
        # The slider's track, from the first stop to the last, on the panel.
        x = 95 + (985 - 95) * (n - 1) / (longest - 1)
        self.d.tap_xy(x, bar.mid[1])
        t = self.d.find(re.compile("^Length"))
        return t and t.text.split("\n")[-1]

    def download(self, yes=True):
        """Presses Download, and Download again if it asks about the size."""
        n = self.in_panel("Download")
        if not n or not n.on:
            return False
        self.d.tap_xy(*n.mid)
        ask = self.d.find(re.compile("MB. Download"))
        if ask and yes:
            self.tap_in_panel("Download")
        return True

    def job(self):
        """The running job's words, None when none runs (the panel open)."""
        w = self.d.screen()
        n = self.d.find("Cancel", w)
        return n and next((x.text for x in w if re.search(r"Downloading| of \d+ |Checking|Starting|Putting", x.text)), "")

    def wait_job(self, wait=120):
        """Waits for the job to end. (seconds, what the panel says then)."""
        t = time.time()
        while time.time() - t < wait:
            w = self.d.screen()
            if not any("Busy" in x.text for x in w) and not self.d.find("Cancel", w):
                self.in_panel(re.compile("^Download"), None)
                return time.time() - t, self.said()
            time.sleep(0.5)
        return None, self.said()

    OWN = re.compile(r"^(Area|Model|Length|More|Step|Gusts|Pressure|Waves|Rain|Get forecast|Saved|Download|Open file|"
                     r"Draw on|Type corners|About |Close|Scrim|Weather|Man overboard|Off|Off:.*|Busy|Delete|\d+%|"
                     r"[\d.]+ of \d+ MB|0\.\d+° ·|1/12|\d\dZ|.*sees the area|South|North|West|East|Set area|Use route)")

    def said(self):
        """The panel's messages: what is not one of its own controls."""
        w = self.d.screen()
        end = self.d.find(re.compile("^(Download|Off)"), w)
        top = self.d.find(re.compile("sees the area"), w)
        out = []
        for x in w:
            if not x.text or self.OWN.match(x.text) or (end and x.box[1] >= end.box[1]) or \
                    (top and x.box[1] < top.box[1]):
                continue
            out.append(x.text.replace("\n", " "))
        return out

    def saved(self):
        """The rows under Saved: [title, info]. Two may read the same."""
        out, old = [], []
        self.in_panel("Get forecast", False)
        for _ in range(12):
            w = self.d.screen()
            t = [x.text for x in w if x.text]
            rows = []
            for i, x in enumerate(t):
                if re.search(r"(ago|now) · [\d.]+ MB", x):
                    rows.append(x.split("\n") if "\n" in x else [t[i - 1], x])
            # The rows still in sight from the last look are not new ones.
            same = next((k for k in range(min(len(old), len(rows)), 0, -1) if old[-k:] == rows[:k]), 0)
            out += rows[same:]
            old = rows
            now = [(x.text, x.box) for x in w]
            if now == getattr(self, "_seen", None):
                break
            self._seen = now
            self.d.sh("input swipe 24 2000 24 1700 500")
            time.sleep(0.6)
        return out

    # The layers.

    def open_layers(self):
        self.at_chart()
        self.d.tap("Charts")
        time.sleep(0.8)

    FIELD = re.compile(r"^(Wind|Gusts?|Pressure|Rain|Wave height|Wave direction|Wave period|Current)\b.* · ")

    def layers(self, close=True):
        """The forecast rows: {name: (words under it, on)}, in order."""
        self.open_layers()
        out, last = {}, None
        for _ in range(14):
            w = self.d.screen()
            sw = [x for x in w if x.checked is not None]
            for x in w:
                if self.FIELD.match(x.text):
                    y = [s for s in sw if s.box[1] < x.box[3] and s.box[3] > x.box[1]]
                    lines = x.text.split("\n")
                    if y and (lines[0], tuple(lines[1:])) not in out:
                        out[(lines[0], tuple(lines[1:]))] = y[0].checked
            now = [(x.text, x.box) for x in w]
            if now == last:
                break
            last = now
            self.d.sh("input swipe 24 2100 24 1500 500")
            time.sleep(0.6)
        if close:
            self.at_chart()
        return [(k[0], " ".join(k[1]), v) for k, v in out.items()]

    def switch(self, name, on=True, nth=0):
        """Turns a layer on or off by its name in the sheet."""
        self.open_layers()
        n = self.d.scroll_to(re.compile("^" + re.escape(name)))
        if not n:
            self.at_chart()
            raise Missing(f"no layer {name!r}")
        w = self.d.screen()
        rows = [x for x in w if x.text.startswith(name)]
        row = rows[min(nth, len(rows) - 1)]
        s = next((x for x in w if x.checked is not None and x.box[1] < row.box[3] and x.box[3] > row.box[1]), None)
        if s and s.checked != on:
            self.d.tap_xy(*s.mid)
        self.at_chart()
        time.sleep(3)

    def seen(self, before, box=MAP):
        """The share of the chart that is not as in `before`."""
        return changed(before, self.d.shot(), box)

    def recentre(self):
        """The chart back on the boat."""
        n = self.d.find("Centre on boat")
        if n:
            self.d.tap_xy(*n.mid)
            time.sleep(1.5)
