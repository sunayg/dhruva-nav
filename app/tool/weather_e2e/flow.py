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

import numpy as np
import standin
from cases import BISCAY, CHANNEL, GFS, IFS, MODELS, OCEAN, SOLENT, WHOLE, after, fill, get, ready, retry
from device import DATA, Missing, Press, changed, white
from sailor import Sailor
from standin import axis, fields

GET = Press(r"^(Get (?!another|one|it\b).*|Download)$")
AGE = r"(just now|\d+ (min|h|days?) old)"
WHICH = re.compile(r"^(?!\d+ harbours)\S.* · " + AGE)  # "GFS · 6 h old"
WHATS = ("Wind", "Gusts", "Waves", "Rain", "Pressure", "Current")
WHAT = re.compile(rf"^({'|'.join(WHATS)})\b")
SHORT = dict(zip(MODELS, ("ECMWF", "GFS", "ICON", "AIFS", "ARPEGE", "GDPS", "ECMWF fine", "ICON fine", "SMOC",
                          "RTOFS", "RTOFS fine")))
SEA = (0, 330, 860, 1000)  # The chart, clear of the buttons on it.
FLOW = []


def case(cid, title, start="channel"):
    """A case with the id of one in cases.py takes its place."""
    def add(f):
        FLOW.append((cid, title, start, False, f))
        return f
    return add


class FlowSailor(Sailor):
    def open_panel(self):
        """Get forecast, whether or not something is saved."""
        self.at_chart()
        self.d.tap("Menu")
        self.d.tap(self.row)
        time.sleep(1.5)
        n = self.in_panel("Get another") if self.d.find("Show on the chart") else None
        if n:
            self.d.tap_xy(*n.mid)
        if not self.d.see(re.compile("^(Get (?!another)|Too big)"), 10):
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
        """The model's row opens the list, in its place."""
        name = SHORT.get(title, title)
        row = re.compile(rf"^{name}\n")
        n = self.in_panel(re.compile(r"\n.*Detail"))
        if row.search(n.text):
            return
        self.d.tap_xy(*n.mid)
        time.sleep(1)
        n = self.in_panel(row)
        if not n:
            self.tap_in_panel("More models")
            time.sleep(1)
            n = self.in_panel(row)
        if not n:
            raise Missing(f"no model {title!r}: {self.d.words()}")
        self.d.tap_xy(*n.mid)
        time.sleep(1)

    def in_panel(self, what, down=None):
        """As the old one, but the panel may have closed by itself: a finger
        that scrolls on the bare chart would move it."""
        w = self.d.screen()
        n = self.d.find(what, w)
        if n:
            return super().in_panel(what, down) if self.d.find("Close", w) else n
        if not self.d.find("Close", w):
            self.menu_panel()
        return super().in_panel(what, down)

    @property
    def row(self):
        """The plugin's row in the menu, which may add the panel's title."""
        return re.compile("^" + re.escape(self.plugin) + "(: .*)?$")

    def menu_panel(self):
        self.at_chart()
        self.d.tap("Menu")
        self.d.tap(self.row)
        time.sleep(1.5)

    def pick(self, button, row):
        """One of the chart's two buttons, and a row of its panel."""
        self.at_chart()
        self.d.tap(button)
        time.sleep(1)
        self.tap_in_panel(row)
        self.at_chart()
        time.sleep(3)

    def download(self, yes=True):
        n = self.in_panel(GET)
        if not n or not n.on:
            return False
        self.d.sh("touch /data/local/tmp/mark")
        self.d.tap_xy(*n.mid)
        time.sleep(1)
        if yes and self.d.find(re.compile(r"MB\. ")):
            self.tap_in_panel(GET)
        return True

    BUSY = re.compile(r" of \d+|Downloading|Waiting for|Checking|Starting|Putting")

    def job(self):
        n = self.d.find(self.BUSY)
        return n and n.text

    BAD = re.compile(r"No internet|not answering|is busy|has a fault|damaged|web page|Can't reach|Up to date|"
                     r"nearly full|has stopped|Stopped|cancelled|kept|Internet off|connection|Resume")

    def wait_job(self, wait=120):
        """The panel closes by itself and the chip has the rest. A good end's
        chip goes after 4 s and any other stays, so quiet with a new forecast
        on the disk is a good end."""
        t, quiet = time.time(), None
        while time.time() - t < wait:
            w = [x.replace("\n", " ") for x in self.d.words()]
            if any(self.BUSY.search(x) for x in w):
                quiet = None
            else:
                bad = [x for x in w if self.BAD.search(x)]
                if bad:
                    return time.time() - t, bad
                quiet = quiet or time.time()
                if self.new_file():
                    return time.time() - t, ["Forecast ready"]
                if time.time() - quiet > 10:
                    return time.time() - t, ["(it says nothing)"]
            time.sleep(0.4)
        return None, []

    def new_file(self):
        return bool(self.d.sh(f"find {DATA}/files/plugins/*/data/datasets -name index.json "
                              "-newer /data/local/tmp/mark", check=False).strip())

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
                self.show(False)
            return
        if not a:
            self.show_again()
        what = name.split(" · ")[0]
        if not (self.buttons()[0] or "").startswith(what):
            self.d.tap(WHAT)
            time.sleep(1)
            self.tap_in_panel(re.compile(rf"^{what}(\n|$)"))
        self.at_chart()
        time.sleep(3)

    def show_again(self):
        self.show(True)

    def show(self, on):
        """The one switch, at the top of the plugin's panel."""
        self.menu_panel()
        n = self.in_panel("Show on the chart")
        s = next(x for x in self.d.screen() if x.checked is not None and x.box[1] < n.box[3] and x.box[3] > n.box[1])
        if s.checked != on:
            self.d.tap_xy(*s.mid)
        self.at_chart()

    def saved(self):
        """The rows of the saved forecasts."""
        self.at_chart()
        self.d.tap(WHICH)
        time.sleep(1)
        rows = [x.text.split("\n") for x in self.d.screen() if re.search(AGE, x.text)]
        self.at_chart()
        return rows


def boxes(r):
    """The areas asked for so far: {(south, north, west, east)}."""
    out = set()
    for _, url, _ in r.net.log:
        q = {k: float(v) for k, v in re.findall(r"(\w+)=(-?\d+(?:\.\d+)?)(?=&|$)", url)}
        for keys in (("bottomlat", "toplat", "leftlon", "rightlon"), ("latmin", "latmax", "lonmin", "lonmax")):
            if all(k in q for k in keys):
                out.add(tuple(q[k] for k in keys))
    return out


def seen_wind(r, box=SEA):
    """The share of `box` that the plugin's own drawing covers."""
    on = r.d.shot()
    r.s.switch("Wind", False)
    off = r.d.shot()
    r.s.show_again()
    time.sleep(3)
    return changed(off, on, box)


def later(r, hours):
    """The phone's clock and the servers' `hours` on, the app started anew."""
    import datetime as dt
    r.app.kill()
    now = int(r.d.sh("date +%s"))
    r.d.sh(f"settings put global auto_time 0; date @{now + int(hours * 3600)}")
    r.net.now += dt.timedelta(hours=hours)
    r.begin()


def back_to_now(r, was):
    r.app.kill()
    r.net.now = was
    r.d.sh(f"date @{int(time.time())}; settings put global auto_time 1")


def onwards(r, area=CHANNEL):
    said = get(r, area)
    r.check("it downloads", ready(said), said)
    r.s.at_chart()


@case("N0", "The first walk: update the installed build, then use it", start="fresh")
def n0(r):
    if not (r.now_app and r.now_plugin):
        return r.note("needs --now-app and --now-plugin")
    try:
        r.app.install(r.now_app)
        r.begin()
        r.install_plugin(r.now_plugin)
        old, new = Sailor(r.d, r.app, r.net, r.s.plugin), r.s
        old.boat_at(50.2, -1.5)
        old.zoom(2)
        old.recentre()
        r.s = old
        r.check("today's build has a forecast", ready(get(r, CHANNEL)))
        r.s = new
        r.s.at_chart()
        time.sleep(3)
        r.shot("1-before")
        r.app.update(r.apk)
        r.begin()
        r.shot("2-app-updated")
        r.note("chart after the app's update: " + " | ".join(x.replace("\n", " ") for x in r.d.words()))
        r.d.tap("Menu")
        time.sleep(1)
        r.shot("3-menu")
        if r.check("Weather is still in the menu", bool(r.d.find(r.s.row)), r.d.words()):
            r.d.tap(r.s.row)
            time.sleep(1.5)
            r.shot("4-old-plugin")
            r.check("it says that it needs an update",
                    any("needs an update to work with this version of Dhruva" in x for x in r.d.words()), r.d.words())
        r.install_plugin(r.plugin)
        r.shot("5-plugin-updated")
        r.s.at_chart()
        time.sleep(3)
        r.shot("6-chart")
        r.check("the forecast from before is on the chart", all(r.s.buttons()), r.d.words())
        r.s.menu_panel()
        r.shot("7-weather")
        r.note("Weather: " + " | ".join(x.replace("\n", " ") for x in r.d.words()))
        said = get(r, None, IFS)
        r.check("another forecast downloads", ready(said), said)
        r.s.at_chart()
        time.sleep(3)
        r.shot("8-ecmwf")
        r.check("ECMWF shows", (r.s.buttons()[1] or "").startswith("ECMWF"), r.s.buttons())
        r.d.tap(WHAT)
        time.sleep(1.5)
        r.shot("9-what")
        r.s.tap_in_panel(re.compile("^Waves"))
        r.s.at_chart()
        time.sleep(3)
        r.shot("10-waves")
        r.d.tap(WHICH)
        time.sleep(1.5)
        r.shot("11-which")
        r.s.tap_in_panel(re.compile("^GFS"))
        r.s.at_chart()
        r.s.switch("Wind")
        a = r.shot("12-gfs")
        for _ in range(4):
            r.d.tap("Next step")
        time.sleep(2)
        r.check("scrubbing changes the picture", changed(a, r.shot("13-later"), SEA) > 0.0003)
        # The old build did not keep what it asked for, so there is no Update.
        r.net.posted_h = 5 - 6
        said = get(r, None, GFS)
        r.check("a newer run comes", ready(said), said)
        time.sleep(3)
        r.shot("14-newer")
    finally:
        r.net.posted_h = 5
        r.app.install(r.apk)


@case("N1", "From the chart to wind in three taps")
def n1(r):
    before, taps = r.d.shot(), r.d.taps
    r.d.tap("Menu")
    r.d.tap(r.s.row)
    r.d.see(GET)
    r.shot("get")
    r.check("the panel says how big the area is", any(re.search(r"\d+ × \d+ nm", x) for x in r.d.words()), r.d.words())
    n = r.d.find(GET)
    r.check("the button is in sight without scrolling", n and n.box[3] < 2300, n and n.box)
    n = r.s.in_panel(GET)
    r.check("the button has the size", n and re.search(r"\d MB", n.text), n and n.text)
    r.check("man overboard is in sight", bool(r.d.find(re.compile("^Man overboard"))))
    r.s.tap_in_panel(GET)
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
    r.s.download()
    r.check("it downloads", ready(r.s.wait_job()[1]))
    first = next(iter(boxes(r)), None)
    r.s.open_panel()
    r.net.log.clear()
    # One shell line, so the press comes within a moment of the drag.
    n = r.s.in_panel(GET)
    r.d.sh(f"touch /data/local/tmp/mark; input swipe 700 500 300 500 200; input tap {n.mid[0]} {n.mid[1]}")
    said = r.s.wait_job()[1]
    r.check("it downloads after the move", ready(said), said)
    second = next(iter(boxes(r)), None)
    if r.check("both areas were asked for", first and second, (first, second)):
        wide = first[3] - first[2]
        # 400 px of a frame at most 1080 px wide, to the east.
        r.check("the area is the one after the move", second[2] - first[2] > 0.25 * wide, (first, second))
        r.check("and as wide", abs(second[3] - second[2] - wide) <= 0.5, (first, second))
    r.s.at_chart()
    time.sleep(3)
    r.shot("after")
    n = seen_wind(r, (430, 330, 860, 1000))
    r.check("the wind is on the part moved to", n > 0.0005, f"{n:.2%}")


@case("N3", "Across the date line, both servers")
def n3(r):
    for name in (GFS, IFS):
        r.app.load("channel")
        r.begin()
        r.s.boat_at(-18.0, 179.9)
        r.s.open_panel()
        r.s.model(name)
        r.shot(f"{SHORT[name]}-get")
        r.net.log.clear()
        r.s.download()
        said = r.s.wait_job()[1]
        r.check(f"{name}: it downloads", ready(said), said)
        got = boxes(r)
        # Asked for as one box over the line, or as one on each side.
        r.check(f"{name}: both sides are asked for", any(b[2] > b[3] or b[3] > 180 for b in got) or
                (any(b[2] > 0 for b in got) and any(b[3] < 0 for b in got)), got)
        r.check(f"{name}: nothing is unreadable", not any("Unreadable" in x for x in r.d.words()))
        r.s.at_chart()
        time.sleep(3)
        r.shot(f"{SHORT[name]}-wind")
        for side, box in (("west", (0, 330, 500, 1000)), ("east", (580, 330, 860, 1000))):
            n = seen_wind(r, box)
            r.check(f"{name}: wind shows {side} of the line", n > 0.001, f"{n:.2%}")


@case("N4", "The What button")
def n4(r):
    onwards(r)
    r.d.tap(WHAT)
    time.sleep(1)
    r.shot("what")
    w = r.d.words()
    r.note("What: " + " | ".join(x.replace("\n", " ") for x in w))
    r.check("the values say where they are", any(re.match("(At the boat|Middle of the chart), ", x) for x in w))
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


def update(r):
    r.d.tap(WHICH)
    time.sleep(1.5)
    r.d.sh("touch /data/local/tmp/mark")
    if not r.s.in_panel(re.compile("^Update")):
        r.shot("no-update")
        r.note("no Update: " + " | ".join(f"{x.cls} {x.scrolls} {x.box} {x.text!r}" for x in r.d.screen()))
    r.s.tap_in_panel(re.compile("^Update"))
    # Back up, to what it says: the panel stays where it was scrolled (issue 249).
    r.d.sh("input swipe 540 1400 540 1750 400")


@case("N6", "Update: a newer run, then a failed one")
def n6(r):
    onwards(r)
    r.net.posted_h = 5 - 6
    try:
        r.net.fault("silent", seconds=300)
        update(r)
        said = r.s.wait_job(200)[1]
        r.shot("failed")
        r.check("a silent server is named, and what still shows",
                any(re.search("not answering", x) for x in r.d.words() + said), said)
        r.check("the old forecast still shows", bool(r.s.layers()))
        r.net.reset()
        r.net.delay_s = 1
        r.s.at_chart()
        update(r)
        time.sleep(8)
        r.d.online(False)
        said = r.s.wait_job(60)[1]
        r.shot("cut")
        # Pressing Update may have scrolled what it says out of sight (sev 3).
        r.d.sh("input swipe 540 1400 540 1750 400")
        time.sleep(1)
        said = [x for x in r.d.words() if re.search("internet|reach|steps kept", x)]
        r.note("cut: " + " | ".join(x.replace("\n", " ") for x in r.d.words()))
        r.check("cut half way: it says so", any("nternet" in x or "reach" in x for x in said), said)
        r.check("cut half way: the old forecast still shows", bool(r.s.layers()))
        r.d.online(True)
        r.net.reset()
        r.s.at_chart()
        update(r)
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
    update(r)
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
    away = 41.0, -14.0  # Off Portugal, well clear of the first area.
    r.s.boat_at(*away)
    time.sleep(2)
    r.shot("outside")
    n = r.d.find(re.compile("^No forecast here"))
    if not r.check("it says so, and offers one", n is not None, r.d.words()):
        return
    r.d.tap_xy(*n.mid)
    r.check("Get forecast opens", bool(r.d.see(GET, 8)))
    r.net.log.clear()
    r.s.download()
    said = r.s.wait_job()[1]
    r.check("it downloads", ready(said), said)
    r.check("for this place", any(b[0] <= away[0] <= b[1] and b[2] <= away[1] <= b[3] for b in boxes(r)), boxes(r))
    r.s.at_chart()
    for name, place in (("the new area", away), ("the first area", (50.2, -1.5))):
        r.s.boat_at(*place)
        time.sleep(2)
        r.check(f"{name}: the button is gone", not r.d.find(re.compile("^No forecast here")))
        n = seen_wind(r)
        r.check(f"{name}: wind shows", n > 0.0005, f"{n:.2%}")
    # The dotted edges of both, to judge.
    r.s.boat_at(47.5, -2.5)
    r.s.zoom(-1)
    r.s.recentre()
    r.shot("both-edges")
    r.d.tap_xy(120, 300)
    time.sleep(2)
    r.shot("tapped-outside")
    r.check("a tap outside offers one too", bool(r.d.find(re.compile("^No forecast here"))), r.d.words())


@case("N10", "Zoomed far out")
def n10(r):
    r.s.zoom(-3)
    r.d.tap("Menu")
    r.d.tap(r.s.row)
    time.sleep(2)
    r.d.tap("10")  # As far out as the chart goes, three days still fit.
    time.sleep(2)
    r.shot("big")
    r.check("it says to zoom in", any("Too big: zoom in" in x for x in r.d.words()), r.d.words())
    r.d.tap("3")
    r.s.at_chart()
    r.s.zoom(3)
    r.s.recentre()
    onwards(r)
    r.s.zoom(-2)
    r.s.recentre()
    on = r.shot("far")
    r.s.switch("Wind", False)
    r.check("a small forecast still shows", changed(r.d.shot(), on, (0, 330, 860, 1000)) > 0.0001)


@case("N11", "Day, Dusk and Night, in both sizes")
def n11(r):
    onwards(r)
    for size in ("Comfortable", "Compact"):
        r.s.at_chart()
        for x in ("Menu", "Settings", re.compile("^Display"), size):
            r.d.tap(x)
        for mode in ("Day", "Dusk", "Night"):
            r.s.at_chart()
            r.d.tap("Menu")
            r.d.tap(mode)
            for what, go in (("chart", lambda: None), ("What", lambda: r.d.tap(WHAT)),
                             ("Which", lambda: r.d.tap(WHICH)), ("Get", r.s.open_panel)):
                r.s.at_chart()
                go()
                time.sleep(1.5)
                img = r.shot(f"{size}-{mode}-{what}")
                if mode == "Night":
                    # Red on black: green and blue stay low. Grey is a fault too.
                    w = white(img, (0, 130, 1080, 2330), 90)
                    r.check(f"{size}, Night, {what}: no white or grey", w == 0, f"{w} px")
            r.s.at_chart()
            least = 48 if size == "Comfortable" else 40
            small = [n.text for n in (r.d.find(WHAT), r.d.find(WHICH)) if n and n.box[3] - n.box[1] < least * r.dp - 2]
            r.check(f"{size}, {mode}: the buttons are {least} px or more", not small, small)


@case("N12", "The app with no plugins", start="fresh")
def n12(r):
    said = {"chart": r.d.words()}
    r.shot("chart")
    r.d.tap_xy(420, 700)
    time.sleep(1.5)
    said["a tap"] = r.d.words()
    r.s.at_chart()
    for page in ("Menu", "Charts"):
        r.d.tap(page)
        time.sleep(1)
        r.shot(page.lower())
        said[page] = r.d.words()
        r.s.at_chart()
    for where, w in said.items():
        bad = [x for x in w if re.search(r"(?i)weather|forecast|wind\b|routing|plugin|Next step", x)]
        r.check(f"{where}: nothing of a plugin", not bad, bad)


@case("N13", "Update from the draft release, with the old Routing", start="fresh")
def n13(r):
    if not (r.draft and r.old and r.routing):
        return r.note("needs --draft-app, --old and --routing")
    try:
        r.app.install_parts(r.draft)
        r.begin()
        r.install_plugin(r.old)
        r.install_plugin(r.routing)
        r.boat()
        r.s.boat_at(50.2, -1.5)
        r.s.zoom(2)
        r.s.recentre()
        name = make_route(r)
        add_boat(r)
        r.app.kill()
        kept = r.app.plugin_files(r.routing_id)
        r.app.update(r.apk)
        r.begin()
        r.shot("updated")
        r.d.tap("Menu")
        time.sleep(1)
        r.shot("menu")
        if r.check("Routing is still in the menu", bool(r.d.find(r.routing_name)), r.d.words()):
            r.d.tap(r.routing_name)
            time.sleep(1.5)
            r.shot("routing")
            r.check("it says what it needs", any("needs an update to work with this version of Dhruva" in x
                                                 for x in r.d.words()), r.d.words())
        now = r.app.plugin_files(r.routing_id)
        r.check("its boat is kept", kept and all(now.get(k) == v for k, v in kept.items()), (kept, now))
        r.s.at_chart()
        r.d.tap("Menu")
        r.d.tap("Routes")
        r.check("the saved route is there", bool(r.d.see(re.compile("^" + re.escape(name)), 5)), r.d.words())
        r.d.tap(re.compile("^" + re.escape(name)))
        r.d.tap("Follow")
        time.sleep(2)
        r.shot("following")
        r.check("it can be followed", any("BTW" in x for x in r.d.words()), r.d.words())
        r.install_plugin(r.plugin)
        said = get(r, None)
        r.check("the new Weather downloads beside it", ready(said), said)
    finally:
        # The other cases need the new app, clean.
        r.app.install(r.apk)


def picker(r):
    """Whether the system's file picker is up."""
    return bool(r.d.see("Show roots", 5) or r.d.find("Downloads"))


def choose(r, name):
    time.sleep(1.5)
    if not r.d.find(name):
        r.d.tap("Show roots")
        time.sleep(1)
        r.d.tap("Downloads", last=True)
        time.sleep(1.5)
    r.d.tap(name)
    time.sleep(3)


@case("N20", "Open a file")
def n20(r):
    run = r.net.newest()
    lats, lons = axis(49.5, 51, 0.25), axis(-3, 0, 0.25)
    f = r.out / "passage.grb2"
    f.write_bytes(b"".join(fields("gfs", run, h, lats, lons, {"wind"}) for h in range(0, 73, 3)))
    r.d.adb("push", str(f), "/sdcard/Download/")
    r.s.open_panel()
    r.d.sh("touch /data/local/tmp/mark")
    r.s.tap_in_panel(re.compile("^Open (a )?file"))
    up = picker(r)
    r.shot("pressed")
    # By design the app asks first, in a strip over the chart, by the plugin's name.
    asks = r.d.find(re.compile("asks for a file"))
    r.check("the app asks for the file, or shows the picker", up or asks, r.d.words())
    if not up:
        # The strip over the chart, with the panel still open.
        r.d.tap(re.compile("asks for a file"))
    choose(r, f.name)
    said = r.s.wait_job()[1]
    r.check("the file opens", ready(said), said)
    r.s.at_chart()
    time.sleep(3)
    r.shot("wind")


def add_boat(r):
    """A boat's speeds for Routing, through its own file button."""
    r.d.sh("printf 'TWA/TWS\\t6\\t12\\t20\\n45\\t4.0\\t6.0\\t6.4\\n90\\t5.4\\t7.0\\t7.6\\n150\\t4.0\\t6.4\\t7.4\\n' "
           "> /sdcard/Download/test-boat.txt")
    r.s.at_chart()
    r.d.tap("Menu")
    r.d.tap(r.routing_name)
    time.sleep(1.5)
    r.s.tap_in_panel("Choose file")
    # The draft's app asks in a strip behind the panel.
    if not picker(r):
        r.s.at_chart()
        r.d.tap(re.compile("asks for a file"))
    choose(r, "test-boat.txt")
    r.shot("boat")
    r.note("with a boat: " + " | ".join(x.replace("\n", " ") for x in r.d.words()))
    r.s.at_chart()


def make_route(r):
    """Two points off the boat, Done; its name in the list."""
    r.s.at_chart()
    r.d.tap("Menu")
    r.d.tap("New route")
    time.sleep(1)
    r.d.tap_xy(360, 640)
    time.sleep(0.6)
    r.d.tap_xy(560, 760)
    time.sleep(0.6)
    r.d.tap("Done")
    time.sleep(1.5)
    r.shot("route-made")
    r.s.at_chart()
    r.d.tap("Menu")
    r.d.tap("Routes")
    n = r.d.see(re.compile(r"\bnm · \d+ points"), 8)
    if not n:
        raise Missing(f"no route was saved: {r.d.words()}")
    name = n.text.split("\n")[0]
    r.s.at_chart()
    return name


def follow(r, name):
    r.d.tap("Menu")
    r.d.tap("Routes")
    if not r.d.find("Follow"):
        r.d.tap(re.compile("^" + re.escape(name)))
    r.d.tap("Follow")
    time.sleep(2)
    r.s.at_chart()


def others(r):
    """What the other plugin has on the chart, whatever its numbers are now."""
    r.s.at_chart()
    own = [WHAT, WHICH, re.compile("^No forecast here")]
    fixed = re.compile(r"^(Man overboard|Charts|Menu|Centre|Following|SOG|COG|POS|Previous|Next|Play|Pause)|"
                       r"Forecast time|\bnow$|°|^\d+(\n\d+)*$")
    return {re.sub(r"\d+", "#", x.replace("\n", " ")) for x in r.d.words()
            if not fixed.search(x) and not any(p.search(x) for p in own)}


HARBOURS = re.compile(r"^\d+ harbours")


def weather_there(r):
    """Weather's buttons, on the chart or, with two plugins there, under More."""
    r.s.at_chart()
    if r.d.find("More"):
        r.d.tap("More")
        time.sleep(1)
        r.shot("more")
    w = r.d.words()
    r.s.at_chart()
    return any(WHAT.search(x) or WHICH.search(x) for x in w)


@case("N14", "Another plugin with buttons beside it")
def n14(r):
    if not r.other:
        return r.note("needs --other, the Harbours sample")
    r.install_plugin(r.other)
    r.s.at_chart()
    time.sleep(2)
    theirs = others(r)
    r.check("the other plugin has its buttons", bool(theirs), r.d.words())
    onwards(r)
    r.shot("both")
    r.check("both sets of buttons are there", r.d.find(HARBOURS) and weather_there(r), r.d.words())
    w = [n for n in r.d.screen() if n.text and n.box[3] - n.box[1] < 300 and 130 < n.box[1] < 1800 and n.box[2] < 900]
    over = [(a.text, b.text) for i, a in enumerate(w) for b in w[i + 1:]
            if min(a.box[2], b.box[2]) - max(a.box[0], b.box[0]) > 4
            and min(a.box[3], b.box[3]) - max(a.box[1], b.box[1]) > 4]
    r.check("none lies over another", not over, over)
    r.s.switch("Wind", False)
    r.shot("weather-hidden")
    r.check("hiding Weather leaves the other's", bool(r.d.find(HARBOURS)), others(r))
    r.s.show_again()
    r.check("and Weather comes back", weather_there(r))
    r.app.save("both")
    r.states.add("both")
    r.begin()


@case("N15", "Off, removed, installed again")
def n15(r):
    beside = "both" in r.states
    if beside:
        r.app.load("both")
        r.begin()
    else:
        onwards(r)

    def rest(when):
        if beside:
            r.check(f"{when}: the other plugin's buttons stay", bool(r.d.find(HARBOURS)), others(r))

    r.open_plugins()
    r.switch_row(r.s.plugin, False)
    r.s.at_chart()
    time.sleep(2)
    r.shot("off")
    r.check("off: its buttons go", not weather_there(r), r.d.words())
    rest("off")
    r.open_plugins()
    r.d.tap(re.compile("^" + re.escape(r.s.plugin) + r"\nVersion"))
    n = r.d.scroll_to("Remove plugin")
    r.d.tap_xy(*n.mid)
    r.d.see(re.compile("^Remove .*\\?"))
    r.shot("ask")
    r.d.tap("Remove", last=True)
    time.sleep(3)
    r.s.at_chart()
    r.shot("removed")
    r.check("removed: its buttons go", not weather_there(r), r.d.words())
    rest("removed")
    r.d.tap("Menu")
    r.check("removed: it leaves the menu", not r.d.find(r.s.row))
    r.install_plugin(r.plugin)
    r.s.at_chart()
    r.check("again: it starts with nothing saved", not weather_there(r), r.d.words())
    onwards(r)
    r.check("again: wind shows", weather_there(r), r.d.words())
    rest("again")


@case("N16", "Gusts while a download runs")
def n16(r):
    onwards(r)
    r.net.fault("silent", seconds=25)
    r.s.boat_at(BISCAY[0] + 1, BISCAY[2] + 1.5)
    r.s.open_panel()
    r.s.download()
    time.sleep(3)
    r.s.boat_at(50.2, -1.5)
    r.d.tap(WHAT)
    # By the chart above the panel: reading the words takes seconds of its own.
    n, before = r.s.in_panel(re.compile("^Gusts")), r.d.shot()
    r.d.tap_xy(*n.mid)
    t, secs = time.time(), None
    while time.time() - t < 20 and secs is None:
        if r.s.seen(before, (0, 200, 1080, 850)) > 0.01:
            secs = time.time() - t
    r.s.at_chart()
    r.shot("gusts")
    a = r.s.buttons()[0]
    r.check("Gusts shows at once", secs is not None and secs < 4 and a and a.startswith("Gusts"), (a, secs))
    r.note(f"Gusts after {secs and round(secs, 1)} s")
    r.check("the download still runs", bool(r.s.job()), r.d.words())
    r.s.tap_in_panel("Cancel")
    r.net.reset()


@case("N17", "A safety strip up, then man overboard, with Get forecast open")
def n17(r):
    # The anchor watch is not offered on Android, so the strip is the one for
    # no GPS: they share their place above the chart.
    onwards(r)
    r.d.sh("settings put secure location_mode 0")
    try:
        r.check("the strip comes", bool(r.d.see(re.compile("^NO DEVICE GPS"), 20)), r.d.words())
        r.shot("strip")
        strip = r.d.find(re.compile("^NO DEVICE GPS"))
        for n in (r.d.find(WHAT), r.d.find(WHICH)):
            r.check("a chart button is clear of the strip", not n or not strip or n.box[1] >= strip.box[3],
                    (n, strip))
        r.s.open_panel()
        r.shot("strip-get")
        r.check("the strip stays over Get forecast", bool(r.d.find(re.compile("^NO DEVICE GPS"))), r.d.words())
    finally:
        r.d.sh("settings put secure location_mode 3")
    r.boat()
    r.s.open_panel()
    n = r.d.find(re.compile("^Man overboard"))
    if not r.check("man overboard is in the panel", n is not None):
        return
    x, y = map(int, n.mid)
    r.d.sh(f"input swipe {x} {y} {x} {y} 1500")
    r.check("the man overboard screen comes", bool(r.d.see("MAN OVERBOARD", 5)), r.d.words())
    r.shot("mob")
    r.check("Get forecast is gone", not r.d.find(GET))
    # The sound first; then the way back to the chart comes.
    r.d.tap("Silence")
    r.d.tap("Chart")
    time.sleep(2)
    r.shot("mob-chart")
    r.check("and stays gone on the chart", not r.d.find(GET), r.d.words())


@case("N18", "Around the active route")
def n18(r):
    name = make_route(r)
    follow(r, name)
    r.s.open_panel()
    r.shot("get")
    n, view = r.d.find("Around route"), r.d.find("This view")
    if not r.check("both choices are there", n and view, r.d.words()):
        return
    r.net.log.clear()
    r.s.download()
    said = r.s.wait_job()[1]
    r.check("around the route downloads", ready(said), said)
    route = boxes(r)
    r.s.open_panel()
    r.s.tap_in_panel("This view")
    r.net.log.clear()
    r.s.download()
    said = r.s.wait_job()[1]
    r.check("this view downloads", ready(said), said)
    seen = boxes(r)

    def size(b):
        return max(((x[1] - x[0]) * (x[3] - x[2]) for x in b), default=0)
    r.check("the route's area is the smaller one", 0 < size(route) < size(seen), (route, seen))
    r.s.at_chart()
    r.shot("both")


# ---------------------------------------- Cases of the old panel, made anew

@case("C1", "Every model gives its fields")
def c1(r):
    for m in MODELS:
        r.app.load("channel")
        r.begin()
        said = get(r, None, m)
        if r.check(f"{m} downloads", ready(said), said):
            r.s.at_chart()
            time.sleep(2)
            a, b = r.s.buttons()
            want = "Current" if re.search("RTOFS|SMOC", m) else "Wind"
            r.check(f"{m}: {want} shows by itself", a and a.startswith(want), a)
            r.check(f"{m}: its name is on the button", b and b.startswith(SHORT[m] + " ·"), b)
            r.shot(SHORT[m])


@case("C3", "A harbour, smaller than a grid square, each server")
def c3(r):
    for m in (GFS, IFS, MODELS[9]):
        r.app.load("channel")
        r.begin()
        r.s.boat_at(SOLENT[0] + 0.04, SOLENT[2] + 0.07)
        for _ in range(4):
            r.s.zoom(1)
            r.s.recentre()
        said = get(r, None, m)
        r.check(f"{m}: a harbour downloads", ready(said), said)
        r.s.at_chart()
        time.sleep(3)
        r.shot(SHORT[m])
        if m != MODELS[9]:
            n = seen_wind(r)
            r.check(f"{m}: wind shows in the harbour", n > 0.0003, f"{n:.2%}")


@case("F2", "Each quantity, barbs and colours, pressure lines")
def f2(r):
    onwards(r)
    s = r.s
    s.switch("Wind", False)
    bare = r.d.shot()
    s.show_again()
    shots = {}
    for q in ("Wind", "Gusts", "Waves", "Rain", "Pressure"):
        s.switch(q)
        shots[q] = r.shot(q.lower())
        n = changed(bare, shots[q], SEA)
        r.check(f"{q} shows", n > 0.0005, f"{n:.2%}")
    s.switch("Wind")
    s.pick(WHAT, "Barbs")
    barbs = r.shot("wind-barbs")
    r.check("Barbs takes the colours off", changed(shots["Wind"], barbs, SEA) > 0.05)
    s.pick(WHAT, "Colours and barbs")
    r.check("Colours and barbs brings them back", changed(shots["Wind"], r.d.shot(), SEA) < 0.01)
    s.pick(WHAT, re.compile("^Pressure lines on top"))
    lines = r.shot("wind-pressure-lines")
    r.check("pressure lines come on top", changed(shots["Wind"], lines, SEA) > 0.0005)
    r.check("the button still says Wind", (s.buttons()[0] or "").startswith("Wind"))


@case("D5", "A server that says nothing", start="gfs")
def d5(r):
    r.net.fault("silent", seconds=300)
    r.s.type_area(*BISCAY)
    t = time.time()
    r.s.download()
    said = r.s.wait_job(150)[1]
    t = time.time() - t
    # 30 s of waiting, and what this test takes to press and to read.
    r.check("it gives up within a minute", t < 60, f"{t:.0f} s")
    after(r, said, "silent", "NOAA is not answering|GFS is not answering")
    retry(r, "silent")


@case("D7", "Servers that refuse", start="gfs")
def d7(r):
    busy, fault = "is busy. Try again in a few minutes", "has a fault. Try later, or another model"
    for host, model, codes in (("nomads", GFS, (403, 429, 500, 503)), ("bosun", IFS, (429, 500))):
        for code in codes:
            r.app.load("gfs")
            r.begin()
            r.net.reset()
            r.net.fault("status", match=host, status=code)
            said = get(r, BISCAY, model)
            after(r, said, f"{host}-{code}", re.escape(busy if code < 500 else fault))
    retry(r, "bosun-500")


@case("D9", "Storage full", start="gfs")
def d9(r):
    s = r.s
    s.open_panel()
    fill(r, 40)
    try:
        # The Get form closes; the strip over the chart says it.
        ok = r.d.see(re.compile("[Ss]topped"), 30)
        r.shot("panel")
        w = r.d.words()
        r.check("the screen says why", ok and any("nearly full" in x for x in w), w)
        r.check("nothing is left to press for a download", not r.d.find(GET), w)
        r.check("no raw error words", not any("invalid input" in x for x in w), w)
        s.at_chart()
        r.shot("chart")
        n = r.d.see(re.compile("disk is nearly full"), 3)
        r.check("the warning is not headed twice", n and "Plugins: Plugins" not in n.text, n and n.text)
        s.menu_panel()
        r.check("the menu leads to the reason", any("has stopped" in x for x in r.d.words()), r.d.words())
    finally:
        r.d.sh("rm -f /data/local/tmp/fill")
    r.check("the panel comes back by itself", bool(r.d.see(re.compile("^Get "), 30)), r.d.words())
    s.at_chart()
    r.check("the warning goes", bool(r.d.see(re.compile("disk is nearly full"), 10, gone=True)))
    r.check("the old forecast is still there", bool(s.layers()))
    r.check("a download works, with no restart", ready(get(r, BISCAY)))


@case("E4", "The app is killed part-way")
def e4(r):
    s = r.s
    r.net.delay_s = 1
    s.open_panel()
    s.download()
    time.sleep(8)
    asked, before = len(r.net.log), boxes(r)
    r.app.kill()
    r.net.reset()
    r.begin()
    # Elsewhere, so that the view cannot be what brings the area back.
    s.boat_at(BISCAY[0] + 1, BISCAY[2] + 1.5)
    s.menu_panel()
    r.shot("after")
    n = s.in_panel("Resume")
    if not r.check("Resume is offered after a kill", n is not None, r.d.words()):
        return
    r.d.sh("touch /data/local/tmp/mark")
    r.net.log.clear()
    r.d.tap_xy(*n.mid)
    said = s.wait_job()[1]
    r.check("Resume finishes it", ready(said), said)
    r.check("for the same area", boxes(r) and boxes(r) <= before, (before, boxes(r)))
    r.check("only what was missing", len(r.net.log) <= WHOLE - asked + 6, f"{len(r.net.log)} after {asked}")


@case("F6", "A tap on the sea says the forecast", start="wind")
def f6(r):
    r.d.tap_xy(420, 990)
    time.sleep(2)
    r.shot("sheet")
    text = " ".join(r.d.words())
    r.note("tapped: " + text.replace("\n", " "))
    r.check("it has the plugin's name", r.s.plugin in text and "Weather here" not in text)
    m = re.search(r"(\d+(?:\.\d)?) ?kn", text.split(r.s.plugin)[-1])
    r.check("the wind is the forecast's 12 to 16 kn", m and 11 <= float(m[1]) <= 17, m and m[0])
    r.check("from the west", bool(re.search(r"2[678]\d°|\bW\b", text.split(r.s.plugin)[-1])))


@case("G2", "One model, two areas")
def g2(r):
    onwards(r)
    r.check("the second area downloads", ready(get(r, BISCAY)))
    r.d.tap(WHICH)
    time.sleep(1)
    r.shot("which")
    r.check("one row, 2 areas", any("2 areas" in x for x in r.d.words()), r.d.words())
    r.s.tap_in_panel("Delete GFS")
    time.sleep(1)
    r.shot("ask")
    r.check("the question says 2 areas", any("Delete GFS, 2 areas?" in x for x in r.d.words()), r.d.words())


@case("G4", "Delete")
def g4(r):
    onwards(r)
    r.check("a second model downloads", ready(get(r, None, IFS)))
    for name, left in (("ECMWF", "GFS"), ("GFS", None)):
        r.s.at_chart()
        r.d.tap(WHICH)
        time.sleep(1)
        r.s.tap_in_panel(f"Delete {name}")
        time.sleep(1)
        r.shot(f"ask-{name}")
        r.check(f"{name}: it asks first", any(x.startswith(f"Delete {name}?") for x in r.d.words()), r.d.words())
        r.s.tap_in_panel(re.compile("^Delete( |$)(?!.*\\?)"))
        time.sleep(3)
        r.s.at_chart()
        r.shot(f"after-{name}")
        b = r.s.buttons()[1]
        r.check(f"{name} gone: {left or 'nothing'} shows", b.startswith(left) if left and b else b is left, b)
    r.check("the time bar goes too", not r.d.find("Next step"))


def ended(r, hours, line):
    """The clock `hours` on: the line at the time bar, then Update."""
    was = r.net.now
    try:
        later(r, hours)
        n = r.d.see(line, 5)
        r.shot("ended")
        if r.check("the chart says so with no touch", n is not None, r.d.words()):
            r.d.tap_xy(*n.mid)
            time.sleep(1.5)
            r.shot("panel")
            r.check("the line leads to Update", bool(r.d.find("Update GFS")), r.d.words())
            r.net.wind_until = None
            r.d.sh("touch /data/local/tmp/mark")
            r.s.tap_in_panel("Update GFS")
            said = r.s.wait_job()[1]
            r.check("the update comes", ready(said), said)
            r.s.at_chart()
            r.check("the line goes", bool(r.d.see(line, 8, gone=True)))
            n = seen_wind(r)
            r.check("wind shows again", n > 0.0005, f"{n:.2%}")
    finally:
        back_to_now(r, was)


@case("G5", "The forecast has run out")
def g5(r):
    onwards(r)
    ended(r, 5 * 24, re.compile(re.escape(r.s.plugin) + ": no data after "))


@case("G7", "Only the wind has run out")
def g7(r):
    # Waves and the rest go on to 72 h. Runs are 5 to 11 h old at the start.
    r.net.wind_until = 48
    try:
        onwards(r)
        r.s.pick(WHAT, re.compile("^Pressure lines on top"))
        ended(r, 54, re.compile(re.escape(r.s.plugin) + ": no wind data after "))
    finally:
        r.net.wind_until = None


@case("G6", "What shows is kept over a restart")
def g6(r):
    onwards(r)
    r.check("a second model downloads", ready(get(r, None, IFS)))
    for which, what in (("GFS", "Gusts"), ("ECMWF", "Waves")):
        r.s.pick(WHICH, re.compile("^" + which))
        r.s.switch(what)
        r.app.kill()
        r.begin()
        time.sleep(3)
        r.shot(f"{which}-{what}")
        a, b = r.s.buttons()
        r.check(f"{which} and {what} are back", a and a.startswith(what) and b and b.startswith(which), (a, b))


@case("G8", "An old forecast shows its age")
def g8(r):
    onwards(r)
    r.check("a second model downloads", ready(get(r, None, IFS)))
    was = r.net.now

    def ages():
        rows = {x[0]: x[1] for x in r.s.saved()}
        r.shot(f"rows-{len(r.row['shots'])}")
        return rows
    first = ages()
    try:
        later(r, 31)
        now = ages()
        hours = {k: [int(re.match(r"(\d+) h", x[k])[1]) for x in (first, now)] for k in first}
        r.check("both are 31 h older", all(b - a in (30, 31, 32) for a, b in hours.values()), (first, now))
        r.check("one of them made new", ready(get(r, None, GFS)))
        new = ages()
        r.check("the new one is young, the other keeps its age", int(new["GFS"].split()[0]) < 12 and
                new["ECMWF"].split(",")[0] == now["ECMWF"].split(",")[0], new)
    finally:
        back_to_now(r, was)


@case("C5", "Again with nothing new", start="gfs")
def c5(r):
    r.net.log.clear()
    update(r)
    said = r.s.wait_job()[1]
    r.shot("again")
    r.check("it says up to date", any("Up to date" in t for t in said), said)
    r.check("nothing much is downloaded", len(r.net.log) <= 4, len(r.net.log))
    r.check("one forecast is saved, not two", len(r.s.saved()) == 1)


@case("E5", "Get pressed twice")
def e5(r):
    r.s.open_panel()
    n = r.s.in_panel(GET)
    r.d.sh(f"touch /data/local/tmp/mark; input tap {n.mid[0]} {n.mid[1]}; input tap {n.mid[0]} {n.mid[1]}")
    said = r.s.wait_job()[1]
    r.check("one download, one forecast", ready(said) and len(r.s.saved()) == 1, said)


def turning(_model, lats, lons, hour):
    """Wind that turns 10° an hour, so that each step looks different."""
    a = np.full((len(lats), len(lons)), np.radians(hour * 10 % 360))
    return -8 * np.sin(a), -8 * np.cos(a)


@case("F3", "The time bar changes the picture")
def f3(r):
    was, standin.wind = standin.wind, turning
    try:
        onwards(r)
    finally:
        standin.wind = was
    time.sleep(3)

    def when():
        return next((x for x in r.d.words() if "Chart time" in x), None)
    a, w = r.d.shot(), when()
    for _ in range(6):
        r.d.tap("Next step")
    time.sleep(2)
    r.shot("later")
    r.check("the time moves", w != when(), (w, when()))
    seen = r.s.seen(a, SEA)
    r.check("the wind on the chart changes", seen > 0.0005, f"{seen:.2%}")
    r.d.tap("Play")
    # By the pictures: while it plays, the words cannot be read.
    time.sleep(2)
    a = r.d.shot()
    time.sleep(3)
    seen = r.s.seen(a, (0, 1820, 1080, 2070))
    r.check("Play moves the bar", seen > 0.002, f"{seen:.2%}")
    r.check("and the wind", r.s.seen(a, SEA) > 0.0005)
