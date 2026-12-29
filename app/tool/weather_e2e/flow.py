# SPDX-License-Identifier: GPL-3.0-or-later
"""The new weather flow (docs/superpowers/specs/2026-12-29-weather-flow-design.md):
the chart's view is the area, two buttons on the chart pick what shows and
which forecast. `FlowSailor` does there what `Sailor` does in the old panel,
so the cases on networks, leaving and restarts run on both. The words are
those the plan fixes under "Copy, exactly".

Written before the build existed: check the words here first when a case
cannot find something."""

import re
import time

from cases import BISCAY, CHANNEL, IFS, OCEAN, get, ready
from device import Missing, changed, white
from sailor import Sailor

GET = re.compile(r"^Get forecast")
AGE = r"(just now|\d+ (min|h|days?) old)"
WHICH = re.compile(r"^\S.*,\s*" + AGE)  # "GFS, 6 h old"
WHATS = ("Wind", "Gusts", "Waves", "Rain", "Pressure", "Current")
WHAT = re.compile(rf"^({'|'.join(WHATS)})\b")
SHORT = {"ECMWF IFS 0.25°": "ECMWF", "GFS 0.25° (NOAA)": "GFS", "DWD ICON 0.25°": "ICON"}
FLOW = []


def case(cid, title, start="channel"):
    def add(f):
        FLOW.append((cid, title, start, False, f))
        return f
    return add


class FlowSailor(Sailor):
    def open_panel(self):
        """Get forecast, whether or not something is saved."""
        self.at_chart()
        self.d.tap("Menu")
        self.d.tap(self.plugin)
        time.sleep(1.5)
        n = self.d.find("Get another forecast")
        if n:
            self.d.tap_xy(*n.mid)
        if not self.d.see(re.compile("^(Get forecast|Too big)"), 10):
            raise Missing(f"Get forecast did not open: {self.d.words()[:20]}")

    def type_area(self, south, north, west, east, apply=True):
        """There is no typing: the chart goes there, and the panel opens."""
        if (south, north, west, east) == OCEAN:
            self.at_chart()
            self.zoom(-2)
        else:
            lon = (west + (east if east > west else east + 360)) / 2
            self.boat_at((south + north) / 2, lon - 360 if lon > 180 else lon)
        self.open_panel()

    def model(self, title):
        self.tap_in_panel(re.compile("^Model"))
        self.d.tap(re.compile("^" + SHORT.get(title, title)), last=True)
        time.sleep(1)

    def download(self, yes=True):
        n = self.in_panel(GET)
        if not n or not n.on:
            return False
        self.d.tap_xy(*n.mid)
        time.sleep(1)
        if yes and self.d.find(re.compile(r"MB\. ")):
            self.tap_in_panel(re.compile("^(Get forecast|Download)"))
        return True

    BUSY = re.compile(r" of \d+|Downloading|Checking|Starting|Putting")

    def job(self):
        n = self.d.find(self.BUSY)
        return n and n.text

    def wait_job(self, wait=120):
        """The panel closes by itself; the chip on the chart has the rest."""
        t, last = time.time(), []
        while time.time() - t < wait:
            w = self.d.words()
            if any("not running" in x for x in w):
                return time.time() - t, w
            if not any(self.BUSY.search(x) for x in w):
                last = self.chip(w)
                if last or self.d.find(WHICH):
                    return time.time() - t, last or ["Forecast ready"]
            time.sleep(0.4)
        return None, last

    def chip(self, w):
        """The lines under the plugin's name on the chart, with a success said
        the way the old panel did, for the shared cases."""
        out = [x.replace("\n", " ") for x in w
               if re.search(r"ready|No internet|answer|Storage|full|Stopped|kept|Up to date|busy|later|fail", x)]
        return ["Forecast ready: " + x if re.search(r"\bready\b", x) else x for x in out]

    def buttons(self):
        """The words on the What and Which buttons; None where there is none."""
        w = self.d.screen()
        a, b = self.d.find(WHAT, w), self.d.find(WHICH, w)
        return a and a.text.replace("\n", " "), b and b.text.replace("\n", " ")

    def layers(self, close=True):
        self.at_chart()
        a, b = self.buttons()
        return [(a, b, True)] if a and b else []

    def switch(self, name, on=True, nth=0):
        """Shows a quantity by the What button; `on=False` hides it all."""
        self.at_chart()
        a, _ = self.buttons()
        if not on:
            if a:
                self.d.tap(WHAT)
                self.tap_in_panel(re.compile("^Hide "))
                self.at_chart()
            return
        if not a:
            self.show_again()
        what = name.split(" · ")[0]
        if not (self.buttons()[0] or "").startswith(what):
            self.d.tap(WHAT)
            self.d.tap(re.compile("^" + what), last=True)
        self.at_chart()
        time.sleep(3)

    def show_again(self):
        self.d.tap("Menu")
        self.d.tap(self.plugin)
        time.sleep(1)
        n = self.in_panel("Show on the chart")
        s = next(x for x in self.d.screen() if x.checked is not None and x.box[1] < n.box[3] and x.box[3] > n.box[1])
        if not s.checked:
            self.d.tap_xy(*s.mid)
        self.at_chart()

    def saved(self):
        """The rows of the Which panel."""
        self.at_chart()
        self.d.tap(WHICH)
        time.sleep(1)
        rows = [x.text.split("\n") for x in self.d.screen() if re.search(AGE, x.text)]
        self.at_chart()
        return rows


def onwards(r, area=CHANNEL):
    said = get(r, area)
    r.check("it downloads", ready(said), said)
    r.s.at_chart()


@case("N1", "From the chart to wind in three taps")
def n1(r):
    before, taps = r.d.shot(), r.d.taps
    r.d.tap("Menu")
    r.d.tap(r.s.plugin)
    r.d.see(GET)
    r.shot("get")
    n = r.d.find(GET)
    r.check("the button has the size", n and re.search(r"\d MB", n.text), n and n.text)
    r.check("the button is in sight without scrolling", n and n.box[3] < 2300, n and n.box)
    r.check("man overboard is in sight", bool(r.d.find(re.compile("^Man overboard"))))
    r.d.tap(GET)
    said = r.s.wait_job()[1]
    r.check("three taps", r.d.taps - taps == 3, r.d.taps - taps)
    time.sleep(4)
    r.shot("wind")
    r.check("it downloads", ready(said), said)
    seen = changed(before, r.d.shot(), (0, 330, 860, 1100))
    r.check("the wind is on the chart", seen > 0.002, f"{seen:.2%}")
    a, b = r.s.buttons()
    r.check("the buttons say what and which", a and a.startswith("Wind") and b and b.startswith("GFS"), (a, b))
    r.check("all that was on screen has wind", all(
        changed(before, r.d.shot(), box) > 0.0005 for box in ((0, 330, 430, 700), (430, 330, 860, 700),
                                                              (0, 700, 430, 1000), (430, 700, 860, 1000))))


@case("N2", "Move the chart, then press Get at once")
def n2(r):
    r.s.open_panel()
    r.net.log.clear()
    # One shell line, so the press comes within a moment of the drag.
    n = r.d.find(GET)
    r.d.sh(f"input swipe 700 500 300 500 200; input tap {n.mid[0]} {n.mid[1]}")
    said = r.s.wait_job()[1]
    r.check("it downloads", ready(said), said)
    west = [float(m[1]) for u in (x[1] for x in r.net.log) if (m := re.search(r"leftlon=(-?[\d.]+)", u))]
    r.note(f"west edge asked for: {west[:1]}")
    time.sleep(3)
    r.shot("after")


@case("N3", "Near the date line")
def n3(r):
    r.s.boat_at(-18.0, 179.9)
    r.s.open_panel()
    r.shot("get")
    r.net.log.clear()
    r.s.download()
    said = r.s.wait_job()[1]
    r.check("it downloads", ready(said), said)
    edges = [re.search(r"leftlon=(-?[\d.]+)&rightlon=(-?[\d.]+)", x[1]) for x in r.net.log]
    got = {(float(m[1]), float(m[2])) for m in edges if m}
    r.check("both sides of the line are asked for", any(e >= 179 for _, e in got) and any(w < 0 for w, _ in got), got)
    r.check("nothing is unreadable", not any("Unreadable" in x for x in r.d.words()))
    r.s.at_chart()
    time.sleep(3)
    r.shot("wind")
    on = r.d.shot()
    r.s.switch("Wind", False)
    off = r.d.shot()
    for side, box in (("west", (0, 330, 500, 1000)), ("east", (580, 330, 860, 1000))):
        r.check(f"wind shows {side} of the boat", changed(off, on, box) > 0.001)


@case("N4", "The What button")
def n4(r):
    onwards(r)
    r.d.tap(WHAT)
    time.sleep(1)
    r.shot("what")
    w = r.d.words()
    r.note("What: " + " | ".join(x.replace("\n", " ") for x in w))
    r.check("the values say where they are", any(x in ("At the boat", "Mid-chart") for x in w))
    r.s.at_chart()
    base = None
    for q in ("Gusts", "Waves", "Rain", "Pressure", "Wind"):
        r.s.switch(q)
        img = r.shot(q.lower())
        r.check(f"{q}: the button says so", (r.s.buttons()[0] or "").startswith(q), r.s.buttons())
        if base:
            r.check(f"{q}: the chart changes", changed(base, img, (0, 330, 860, 1000)) > 0.0005)
        base = img


@case("N5", "The Which button, two models")
def n5(r):
    onwards(r)
    r.check("a second model downloads", ready(get(r, None, IFS)))
    r.s.at_chart()
    a, b = r.s.buttons()
    r.check("the new model shows", b and b.startswith("ECMWF"), b)
    img = r.shot("ecmwf")
    rows = r.s.saved()
    r.check("one row for each model", len(rows) == 2, rows)
    r.d.tap(WHICH)
    time.sleep(1)
    r.shot("which")
    r.d.tap(re.compile("^GFS"), last=True)
    r.s.at_chart()
    time.sleep(3)
    r.check("a tap changes the forecast", (r.s.buttons()[1] or "").startswith("GFS"), r.s.buttons())
    r.check("and the picture", changed(img, r.shot("gfs"), (0, 330, 860, 1000)) > 0.002)


@case("N6", "Update: a newer run, then a failed one")
def n6(r):
    onwards(r)
    r.net.posted_h = 5 - 6
    try:
        r.net.fault("silent", seconds=300)
        r.d.tap(WHICH)
        r.s.tap_in_panel(re.compile("^Update"))
        said = r.s.wait_job(200)[1]
        r.shot("failed")
        r.check("a silent server is named, and what still shows",
                any(re.search("not answering", x) for x in r.d.words() + said), said)
        r.check("the old forecast still shows", bool(r.s.layers()))
        r.net.reset()
        r.s.at_chart()
        r.d.tap(WHICH)
        r.s.tap_in_panel(re.compile("^Update"))
        said = r.s.wait_job()[1]
        r.check("the update comes", ready(said), said)
        r.check("one forecast is saved", len(r.s.saved()) == 1, r.s.saved())
    finally:
        r.net.posted_h = 5


@case("N7", "No internet, with a forecast and without")
def n7(r):
    r.d.online(False)
    said = get(r, None)
    r.shot("none")
    r.check("with none saved it says no internet", any("No internet" in x for x in said), said)
    r.d.online(True)
    onwards(r)
    r.d.online(False)
    r.d.tap(WHICH)
    r.s.tap_in_panel(re.compile("^Update"))
    said = r.s.wait_job()[1]
    r.shot("one")
    r.check("it says what still shows", any(re.search("No internet.*Still showing", x) for x in said), said)
    r.check("and it does", bool(r.s.layers()))


@case("N8", "Hide, show again, and the switch agrees")
def n8(r):
    onwards(r)
    r.s.switch("Wind", False)
    r.shot("hidden")
    r.check("the buttons go", r.s.buttons() == (None, None), r.s.buttons())
    r.check("the time bar goes", not r.d.find("Next step"))
    r.app.kill()
    r.begin()
    r.check("still hidden after a restart", r.s.buttons() == (None, None))
    r.s.show_again()
    r.check("shown again", all(r.s.buttons()), r.s.buttons())


@case("N9", "Outside the forecast")
def n9(r):
    onwards(r)
    r.s.boat_at(BISCAY[0] + 1, BISCAY[2] + 1.5)
    time.sleep(2)
    r.shot("outside")
    n = r.d.find(re.compile("^No forecast here"))
    if r.check("it says so, and offers one", n is not None, r.d.words()):
        r.d.tap_xy(*n.mid)
        r.check("Get forecast opens", bool(r.d.see(GET, 8)))


@case("N10", "Zoomed far out")
def n10(r):
    r.s.zoom(-2)
    r.d.tap("Menu")
    r.d.tap(r.s.plugin)
    time.sleep(2)
    r.shot("big")
    r.check("it says to zoom in", any("Too big: zoom in" in x for x in r.d.words()), r.d.words())
    r.s.at_chart()
    r.s.zoom(2)
    r.s.recentre()
    onwards(r)
    r.s.zoom(-2)
    r.s.recentre()
    on = r.shot("far")
    r.s.switch("Wind", False)
    r.check("a small forecast still shows", changed(r.d.shot(), on, (0, 330, 860, 1000)) > 0.0001)


@case("N11", "Night, in both sizes")
def n11(r):
    onwards(r)
    for size in ("Comfortable", "Compact"):
        r.s.at_chart()
        for x in ("Menu", "Settings", re.compile("^Display"), size):
            r.d.tap(x)
        r.s.at_chart()
        r.d.tap("Menu")
        r.d.tap("Night")
        for what, go in (("chart", lambda: None), ("What", lambda: r.d.tap(WHAT)), ("Which", lambda: r.d.tap(WHICH)),
                         ("Get", r.s.open_panel)):
            r.s.at_chart()
            go()
            time.sleep(1.5)
            img = r.shot(f"{size}-{what}")
            # Red on black: green and blue stay low. Grey is a fault too.
            w = white(img, (0, 130, 1080, 2330), 90)
            r.check(f"{size}, {what}: no white or grey", w == 0, f"{w} px")
