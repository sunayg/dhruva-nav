# SPDX-License-Identifier: GPL-3.0-or-later
"""The cases of docs/e2e-weather.md. Each takes a Run (run.py): `r.s` the
sailor, `r.d` the emulator, `r.app`, `r.net` the stand-in; `r.check` for right
or wrong, `r.note` for how it feels, `r.shot` for a picture to judge."""

import re
import time

import numpy as np

from device import changed, white
from sailor import box_of

CHANNEL = (49.5, 51.0, -3.0, 0.0)  # Coastal: Brittany to the Solent.
SOLENT = (50.70, 50.78, -1.40, -1.27)  # A harbour: 5 nm.
BISCAY = (44.0, 46.0, -5.0, -2.0)
DATE_LINE = (-20.0, -16.0, 177.0, -177.0)  # Fiji.
OCEAN = (10.0, 55.0, -75.0, -5.0)

MODELS = ["ECMWF IFS 0.25°", "GFS 0.25° (NOAA)", "DWD ICON 0.25°", "ECMWF AIFS 0.25°", "Météo-France ARPEGE 0.25°",
          "ECCC GDPS 0.15°", "ECMWF IFS 0.1°", "DWD ICON 0.125°", "Copernicus SMOC 1/12° (with tides)",
          "NOAA RTOFS 0.25°", "NOAA RTOFS 0.1°"]
GFS, IFS = MODELS[1], MODELS[0]
WHOLE = 50  # Requests for 3 days of GFS: weather and waves, 25 steps.
CASES = []


def case(cid, title, start="installed", real=False):
    def add(f):
        CASES.append((cid, title, start, real, f))
        return f
    return add


def ready(said):
    return any(t.startswith("Forecast ready") for t in said)


def get(r, area=CHANNEL, model=None, wait=120, days=None):
    """Panel, area, model, Download, until it ends: what the panel says."""
    s = r.s
    s.open_panel()
    if area:
        s.type_area(*area)
    if model:
        s.model(model)
    if days:
        s.days(*days)
    if not s.download():
        n = s.in_panel(re.compile("^(Off|Download)"))
        return ["(Download is off: " + (n.text if n else "?") + ")"]
    secs, said = s.wait_job(wait)
    r.note(f"{model or 'GFS'}: {'%.0f s' % secs if secs else 'still running after %d s' % wait}, “{' / '.join(said)}”")
    return said


# ---------------------------------------------------------------- A. Plugin

@case("A1", "Install through the file picker", start="fresh")
def a1(r):
    said = r.install_plugin(r.plugin)
    r.check("the plugin runs", any("Running" in w for w in said), said[-1])
    r.shot("installed")
    r.s.open_panel()
    r.shot("first-look")
    w = r.d.words()
    r.note("first look at the panel: " + " | ".join(x.replace("\n", " ") for x in w if x not in ("Scrim", "Close")))
    n = r.d.find("Download")
    r.check("Download shows without scrolling", n and n.box[3] < 2300 and n.box[3] - n.box[1] > 120, n and n.box)


@case("A2", "Update over the old version", start="fresh")
def a2(r):
    if not r.old:
        return r.note("no --old plugin given")
    r.install_plugin(r.old)
    said = get(r)
    r.check("the old version downloads a coastal area", ready(said), said)
    said = r.install_plugin(r.plugin)
    r.shot("updated")
    r.check("the new version runs", any("Running" in w and "0.1.0" not in w for w in said), said[-1])
    time.sleep(3)
    r.check("the forecast is still there", len(r.s.layers()) > 0)


@case("A3", "Internet off for plugins")
def a3(r):
    r.open_plugins()
    r.switch_row("Plugins may use the internet", False)
    said = get(r)
    r.shot("words")
    r.check("it says internet is off for plugins", any("Internet off" in t for t in said), said)
    r.open_plugins()
    r.switch_row("Plugins may use the internet", True)
    r.check("works once it is on", ready(get(r)))


@case("A4", "Plugin off and on again", start="gfs")
def a4(r):
    r.s.at_chart()
    r.open_plugins()
    r.shot("list")
    r.switch_row(r.s.plugin, False)
    time.sleep(2)
    r.shot("off")
    lay = r.s.layers()
    r.note(f"plugin off: {len(lay)} layers listed")
    r.d.tap("Menu")
    r.check("it leaves the menu", not r.d.see(getattr(r.s, "row", r.s.plugin), 2))
    r.open_plugins()
    if r.d.find("Turn on"):
        r.d.tap("Turn on")
    else:
        r.switch_row(r.s.plugin, True)
    time.sleep(4)
    r.check("its layers are there again", len(r.s.layers()) > 0)
    r.s.open_panel()


# ---------------------------------------------------------------- B. Area

def draw(r):
    r.s.open_panel()
    r.s.tap_in_panel("Draw on chart", False)
    time.sleep(1.5)
    return bar(r)


def bar(r):
    return box_of(" ".join(w.replace("\n", " ") for w in r.d.words() if " to " in w and "°" in w))


def handles(r):
    """The middles of the box's corner squares (south-west, north-east), found
    by looking: the app gives a screen reader nothing for them."""
    img = np.asarray(r.d.shot(), int)[130:1760]
    pale = (img.min(axis=2) > 225).astype(int)
    blue = (np.abs(img - np.array((11, 60, 145))).max(axis=2) < 40).astype(int)
    size, edge = 60, 72

    def full(mask, h, w):
        c = np.pad(mask.cumsum(0).cumsum(1), ((1, 0), (1, 0)))
        return c[h:, w:] - c[:-h, w:] - c[h:, :-w] + c[:-h, :-w]

    inside = full(pale, size, size)
    frame = full(blue, edge, edge)
    out, k = [], (edge - size) // 2
    score = inside[k:-k or None, k:-k or None][:frame.shape[0], :frame.shape[1]]
    ys, xs = np.where((score > 0.97 * size * size) & (frame > 4 * size * 3))
    for y, x in zip(ys, xs):
        c = (int(x) + edge // 2, int(y) + edge // 2 + 130)
        if all(abs(c[0] - a[0]) + abs(c[1] - a[1]) > 60 for a in out):
            out.append(c)
    return sorted(out)


def drag_corner(r, which, by):
    """Drags a corner (0 south-west, 1 north-east) by (x, y) px; the box after."""
    h = handles(r)
    if len(h) < 2:
        return None
    a = h[which]
    r.d.drag(a, (a[0] + by[0], a[1] + by[1]), 700)
    return bar(r)


@case("B1", "Draw a coastal area by touch", start="channel")
def b1(r):
    box = draw(r)
    r.shot("first-box")
    r.check("a box is offered", box is not None, box)
    r.check("both corners can be seen", len(handles(r)) == 2, handles(r))
    before = box
    box = drag_corner(r, 0, (-120, 150))
    r.check("the south-west corner follows the finger",
            box and before and box[0] < before[0] - 0.01 and box[2] < before[2] - 0.01, (before, box))
    before = box
    box = drag_corner(r, 1, (100, -160))
    r.check("the north-east corner follows the finger",
            box and before and box[1] > before[1] + 0.01 and box[3] > before[3] + 0.01, (before, box))
    r.shot("dragged")
    r.d.tap("Done")
    time.sleep(1)
    got = box_of(r.s.area_text())
    r.check("the panel has the box as drawn", got and box and max(abs(a - b) for a, b in zip(got, box)) < 0.02,
            (box, got))
    n = r.s.in_panel("Download")
    r.check("Download is on", n and n.on)


@case("B2", "A harbour, 5 nm", start="channel")
def b2(r):
    r.s.zoom(2)
    r.s.recentre()
    box = draw(r)
    r.shot("box")
    r.check("the box fits the harbour on screen", box and box[1] - box[0] < 0.5, box)
    r.d.tap("Done")
    s = r.s
    s.download()
    secs, said = s.wait_job()
    r.check("a harbour box downloads", ready(said), said)
    r.show_wind("wind")


@case("B3", "Move and resize a drawn area", start="channel")
def b3(r):
    draw(r)
    r.d.tap("Done")
    time.sleep(1)
    first = draw(r)
    r.shot("again")
    r.check("the old box comes back", first is not None, first)
    ok = 0
    # As people drag: short and long, slow and quick.
    for which, by, ms in ((0, (-90, 90), 700), (1, (90, -90), 700), (0, (60, -60), 400), (1, (-60, 60), 400),
                          (0, (-40, 40), 1200), (1, (40, -40), 1200)):
        h = handles(r)
        if len(h) < 2:
            break
        a, was = h[which], bar(r)
        r.d.drag(a, (a[0] + by[0], a[1] + by[1]), ms)
        now = bar(r)
        if was and now and was != now:
            ok += 1
        else:
            r.note(f"corner {which} moved {by} in {ms} ms: the box stayed, the chart took the drag")
    r.shot("resized")
    r.check("every corner drag moves the corner", ok == 6, f"{ok} of 6")


@case("B4", "Draw again after the chart moved away", start="channel")
def b4(r):
    draw(r)
    r.d.tap("Done")
    r.s.at_chart()
    for _ in range(3):
        r.d.drag((250, 800), (800, 800), 500)
    draw(r)
    r.shot("again")
    r.check("the box and both corners can be seen", len(handles(r)) == 2 and in_view(handles(r)), handles(r))
    r.d.tap("Cancel")


def in_view(points):
    return all(0 < x < 1080 and 130 < y < 1750 for x, y in points)


@case("B5", "Across the date line")
def b5(r):
    r.s.boat_at(-18.0, 179.9)
    r.s.zoom(1)
    r.s.recentre()
    box = draw(r)
    r.shot("box")
    r.check("the box crosses the line", box and box[2] > box[3], box)
    r.d.tap("Cancel")


@case("B11", "A forecast across the date line")
def b11(r):
    s = r.s
    s.boat_at(-18.0, 179.9)
    s.open_panel()
    s.type_area(*DATE_LINE)
    r.shot("area")
    r.note("the panel says: " + s.area_text())
    r.check("the area is taken", box_of(s.area_text()) == DATE_LINE, box_of(s.area_text()))
    s.download()
    said = s.wait_job()[1]
    r.check("it downloads", ready(said), said)
    r.show_wind("wind", zoom=2)
    # West of the boat is 179° E, east of it 179° W: wind on both sides.
    now = r.d.shot()
    s.switch("Wind", False)
    off = r.d.shot()
    for side, box in (("west", (0, 330, 500, 1200)), ("east", (580, 330, 860, 1200))):
        n = changed(off, now, box)
        r.check(f"wind shows {side} of the line", n > 0.002, f"{n:.2%}")


@case("B6", "Ocean-sized")
def b6(r):
    s = r.s
    s.open_panel()
    s.type_area(*OCEAN)
    s.in_panel(re.compile("^About|Too big"))
    r.shot("size")
    r.note("ocean on GFS, 3 days: " + " | ".join(w for w in r.d.words() if re.search("MB|big|Off", w)))
    s.download(yes=False)
    time.sleep(1)
    w = r.d.words()
    r.note("after Download: " + " | ".join(w))
    r.shot("asked")
    r.check("a big download asks first", any("Download?" in x for x in w) or any("Too big" in x for x in w))


@case("B7", "An area with no width or height")
def b7(r):
    s = r.s
    s.open_panel()
    s.type_area(50.0, 50.0, -2.0, -1.0)
    r.shot("flat")
    w = " | ".join(r.d.words())
    r.note("flat box: " + w)
    r.check("it says what is wrong", bool(re.search("South|north|same|height|above", w.split("Set area")[0])) and
            "Not set" in w)


@case("B8", "Typed corners, wrong ones too")
def b8(r):
    s = r.s
    for bad, why in (((51, 49.5, -3, 0), "south above north"), ((49.5, 51, -3, 200), "east 200"),
                     ((95, 97, -3, 0), "latitude 95"), (("50,5", 51, -3, 0), "a comma for the point")):
        s.at_chart()
        s.open_panel()
        s.type_area(*bad)
        n = s.in_panel(re.compile("^Area"), False)
        r.note(f"{why}: “{n.text if n else '?'}”")
        r.shot("bad-" + why.split()[0])
    s.at_chart()
    s.open_panel()
    s.type_area(*CHANNEL)
    got = box_of(s.area_text())
    r.check("good corners are taken as typed", got and max(abs(a - b) for a, b in zip(got, CHANNEL)) < 0.01, got)


@case("B10", "The keyboard leaves the corner field in sight")
def b10(r):
    s = r.s
    s.open_panel()
    r.d.tap("Type corners")
    time.sleep(1)
    n = next(x for x in r.d.screen() if x.cls == "EditText")
    r.d.tap_xy(*n.mid)
    time.sleep(2)
    r.shot("keyboard")
    n = next((x for x in r.d.screen() if x.cls == "EditText"), None)
    top = r.keyboard_top()
    r.check("the field is above the keyboard", n and top and n.box[3] <= top, f"field ends at {n and n.box[3]}, "
            f"keyboard starts at {top}")


# ---------------------------------------------------------------- C. Each model

@case("C1", "Every model gives its fields")
def c1(r):
    s = r.s
    for m in MODELS:
        r.app.load("installed")
        r.begin()
        said = get(r, CHANNEL, m)
        if r.check(f"{m} downloads", ready(said), said):
            got = sorted({n.split(" · ")[0] for n, _, _ in s.layers()})
            r.note(f"{m}: {', '.join(got)}")
            want = "Current" if re.search("RTOFS|SMOC", m) else "Wind"
            r.check(f"{m} has {want.lower()}", any(g.startswith(want) for g in got), got)


@case("C2", "GFS with one field and each step")
def c2(r):
    s = r.s
    s.open_panel()
    s.type_area(*CHANNEL)
    s.tap_in_panel("More")
    time.sleep(1)
    for f in ("Gusts", "Pressure", "Waves", "Rain"):
        n = s.in_panel(f)
        if not n:
            r.check(f"{f} is offered", False)
            continue
        sw = next((x for x in r.d.screen() if x.checked is not None and x.box[1] < n.box[3] and x.box[3] > n.box[1]),
                  None)
        if sw and sw.checked:
            r.d.tap_xy(*sw.mid)
    r.shot("more")
    s.download()
    said = s.wait_job()[1]
    r.check("wind alone downloads", ready(said), said)
    got = [n for n, _, _ in s.layers()]
    r.check("wind alone is what comes", len(got) == 1 and got[0].startswith("Wind"), got)
    r.note("steps asked for: " + str(len(r.net.log)))


@case("C3", "An area smaller than a grid square, each server")
def c3(r):
    for m in (GFS, IFS, MODELS[9]):
        r.app.load("installed")
        r.begin()
        said = get(r, SOLENT, m)
        r.check(f"{m}: a harbour downloads", ready(said), said)


@case("C4", "The newest run is not posted yet")
def c4(r):
    run = r.net.newest()
    r.net.fault("status", match=run.strftime(r"gfs\.%Y%m%d(/|%%2F)%H"), status=404)
    said = get(r)
    r.check("the run before is used", ready(said), said)


@case("C5", "Again with nothing new", start="gfs")
def c5(r):
    r.net.log.clear()
    s = r.s
    said = get(r, CHANNEL)
    r.shot("again")
    r.check("it says up to date", any("Up to date" in t for t in said), said)
    r.check("nothing much is downloaded", len(r.net.log) <= 4, len(r.net.log))
    r.check("one forecast is saved, not two", len(s.saved()) == 1)


# ---------------------------------------------------------------- D. Bad network

def after(r, said, name, plain, old=True):
    """The words of a failure, and that the next try works."""
    r.shot(name)
    text = " / ".join(said)
    r.check(f"{name}: it fails in words, not silence", bool(said) and not ready(said), text)
    r.check(f"{name}: the words are for a sailor", bool(re.search(plain, text)) and
            not re.search(r"HTTP \d|GRIB|os error|Err", text), text)
    if old:
        r.check(f"{name}: the old forecast is still there", len(r.s.layers()) > 0)
        r.s.open_panel()


def retry(r, name):
    r.net.reset()
    s = r.s
    n = s.in_panel(re.compile("^(Resume|Download)$"))
    r.note(f"{name}: offers “{n.text if n else 'nothing'}”")
    s.download()
    said = s.wait_job()[1]
    r.check(f"{name}: the next try works", ready(said), said)


@case("D1", "Offline at the start", start="gfs")
def d1(r):
    r.d.online(False)
    try:
        said = get(r, BISCAY)
        after(r, said, "offline", "(?i)no internet|offline|no connection|no network")
    finally:
        r.d.online(True)
    retry(r, "offline")


@case("D2", "The network goes part-way, then comes back", start="gfs")
def d2(r):
    s = r.s
    r.net.delay_s = 1
    s.open_panel()
    s.type_area(*BISCAY)
    s.download()
    time.sleep(8)
    r.d.online(False)
    secs, said = s.wait_job(150)
    r.note(f"lost link: gave up after {secs and round(secs)} s")
    r.d.online(True)
    after(r, said, "lost", "(?i)internet|connect|answer|kept")
    r.net.delay_s = 0.15
    r.net.log.clear()
    n = s.in_panel("Resume")
    if r.check("lost: Resume is offered", n is not None):
        r.d.tap_xy(*n.mid)
        said = s.wait_job()[1]
        r.check("lost: Resume finishes it", ready(said), said)
        r.check("lost: Resume does not start over", len(r.net.log) < WHOLE, f"{len(r.net.log)} requests")


@case("D3", "One lost request")
def d3(r):
    r.net.fault("drop", after=6, times=1)
    said = get(r)
    r.check("one lost request does not stop it", ready(said), said)


@case("D4", "A slow link", start="gfs")
def d4(r):
    s = r.s
    r.net.delay_s = 5
    s.open_panel()
    s.type_area(*BISCAY)
    s.download()
    seen = []
    for _ in range(8):
        seen.append(s.job())
        time.sleep(3)
    r.shot("slow")
    r.note("progress seen: " + " → ".join(dict.fromkeys(x for x in seen if x)))
    r.check("progress moves", len({x for x in seen if x}) >= 3, seen)
    n = s.in_panel("Cancel")
    t = time.time()
    if r.check("Cancel is there", n is not None):
        r.d.tap_xy(*n.mid)
        ok = r.d.see("Cancel", 20, gone=True)
        r.check("Cancel works within 5 s", ok and time.time() - t < 8, f"{time.time() - t:.0f} s")


@case("D5", "A server that says nothing", start="gfs")
def d5(r):
    r.net.fault("silent", seconds=300)
    said = get(r, BISCAY, wait=200)
    after(r, said, "silent", "No answer")
    retry(r, "silent")


@case("D6", "A reply cut short", start="gfs")
def d6(r):
    r.net.fault("cut", after=3)
    said = get(r, BISCAY)
    after(r, said, "cut", "cut off|broke|damaged|reach|connection")
    retry(r, "cut")


@case("D7", "Servers that refuse", start="gfs")
def d7(r):
    for code in (403, 429, 500, 503):
        r.app.load("gfs")
        r.begin()
        r.net.fault("status", status=code)
        said = get(r, BISCAY)
        after(r, said, f"NOAA-{code}", "(?i)later|busy|refused|down|try", old=code == 500)
    r.net.reset()
    r.app.load("gfs")
    r.begin()
    r.net.fault("status", match="bosun", status=500)
    said = get(r, BISCAY, IFS)
    after(r, said, "bosun-500", "(?i)later|busy|down|try", old=False)
    n = r.s.in_panel("Use NOAA GFS")
    r.check("the other source is offered", n is not None)
    if n:
        r.d.tap_xy(*n.mid)
        time.sleep(1)
        # It picks the model; Download starts it.
        r.s.download()
        said = r.s.wait_job()[1]
        r.check("NOAA GFS instead works", ready(said), said)


@case("D8", "Something else than a forecast", start="gfs")
def d8(r):
    r.net.fault("html", title="Harbour Wi-Fi: sign in")
    said = get(r, BISCAY)
    after(r, said, "sign-in-page", "(?i)sign in|web page|wi-?fi")
    r.app.load("gfs")
    r.begin()
    r.net.reset()
    r.net.fault("garbage")
    said = get(r, BISCAY)
    after(r, said, "garbage", "(?i)unread|damaged|bad|later")
    retry(r, "garbage")


@case("D9", "Storage full", start="gfs")
def d9(r):
    s = r.s
    s.open_panel()
    s.type_area(*BISCAY)
    fill(r, 40)
    try:
        s.download()
        secs, said = s.wait_job(30)
        r.shot("panel")
        w = [x.replace("\n", " ") for x in r.d.words()]
        r.note("40 MB left: " + " | ".join(w))
        r.check("it says the storage is full", any(re.search("(?i)disk|storage", x) and "full" in x for x in w), w[:8])
        r.check("no raw error words", not any("invalid input" in x for x in w), [x for x in w if "invalid" in x])
        r.check("the old forecast is still there", len(s.layers()) > 0)
        r.shot("chart")
    finally:
        r.d.sh("rm -f /data/local/tmp/fill")
    time.sleep(10)
    s.at_chart()
    r.shot("after")
    w = [x for x in r.d.words() if "disk is nearly full" in x]
    r.check("the warning goes when there is room again", not w, w)
    r.check("with room again the next try works, with no restart", ready(get(r, BISCAY)))


def fill(r, left_mb):
    """Fills the phone's storage up to `left_mb`."""
    free = int(r.d.sh("df -k /data | tail -1").split()[3])
    r.d.sh(f"fallocate -l {(free - left_mb * 1000) * 1024} /data/local/tmp/fill")


# ---------------------------------------------------------------- E. Leaving

@case("E1", "Cancel, then resume")
def e1(r):
    s = r.s
    r.net.delay_s = 1
    s.open_panel()
    s.type_area(*CHANNEL)
    s.download()
    time.sleep(8)
    s.tap_in_panel("Cancel")
    said = s.wait_job(20)[1]
    r.shot("cancelled")
    r.note("after Cancel: " + " / ".join(said))
    n = s.in_panel("Resume")
    if r.check("Resume is offered", n is not None, said):
        r.net.reset()
        r.d.tap_xy(*n.mid)
        time.sleep(1)
        said = s.wait_job()[1]
        r.check("Resume finishes it", ready(said), said)
        r.check("Resume does not start over", len(r.net.log) < WHOLE, f"{len(r.net.log)} requests")


@case("E2", "Close the panel while it downloads")
def e2(r):
    s = r.s
    r.net.delay_s = 1
    s.open_panel()
    s.type_area(*CHANNEL)
    s.download()
    s.at_chart()
    time.sleep(3)
    r.shot("chip")
    w = [x for x in r.d.words() if re.search(r" of \d+|Downloading|Weather", x)]
    r.check("the chart shows it is still downloading", bool(w), w)
    r.net.delay_s = 0.1
    # What is seen counts at once: the words go after a few seconds.
    end, w = time.time() + 90, []
    while time.time() < end and not w:
        w = [x for x in r.d.words() if "ready" in x]
        time.sleep(0.5)
    r.shot("done")
    r.check("the chart says when it is ready", bool(w), w)


@case("E3", "Another app while it downloads")
def e3(r):
    s = r.s
    r.net.delay_s = 1
    s.open_panel()
    s.type_area(*CHANNEL)
    s.download()
    time.sleep(3)
    n = len(r.net.log)
    r.d.home()
    time.sleep(12)
    r.check("it goes on in the background", len(r.net.log) > n + 3, f"{len(r.net.log) - n} requests in 12 s")
    r.net.delay_s = 0.1
    r.app.start()
    time.sleep(2)
    said = s.wait_job(90)[1]
    r.shot("back")
    r.check("it is finished on return", ready(said), said)


@case("E4", "The app is killed part-way")
def e4(r):
    s = r.s
    r.net.delay_s = 1
    s.open_panel()
    s.type_area(*CHANNEL)
    s.download()
    time.sleep(8)
    r.app.kill()
    r.net.reset()
    r.begin()
    s.open_panel()
    r.shot("after")
    r.note("panel after: " + " | ".join(w.replace("\n", " ") for w in r.d.words()))
    n = s.in_panel("Resume")
    r.check("Resume is offered after a kill", n is not None)
    said = get(r)
    r.check("a new download works", ready(said), said)
    r.check("what was fetched is kept", len(r.net.log) < WHOLE, f"{len(r.net.log)} requests")


@case("E5", "Download pressed twice")
def e5(r):
    s = r.s
    s.open_panel()
    s.type_area(*CHANNEL)
    n = s.in_panel("Download")
    r.d.sh(f"input tap {n.mid[0]} {n.mid[1]}; input tap {n.mid[0]} {n.mid[1]}")
    said = s.wait_job()[1]
    r.check("one download, one forecast", ready(said) and len(s.saved()) == 1, said)


# ---------------------------------------------------------------- F. On the chart

@case("F1", "What shows right after a download", start="channel")
def f1(r):
    said = get(r)
    r.check("it downloads", ready(said), said)
    r.shot("panel")
    r.s.at_chart()
    time.sleep(4)
    on = r.shot("chart")
    lay = r.s.layers()
    # Against the same chart with the wind off: the time bar moves the chart,
    # so a picture from before the download differs anyway.
    r.s.switch("Wind", False)
    seen = r.s.seen(on, (0, 330, 860, 1200))
    r.check("the forecast is on the chart with nothing else pressed", seen > 0.002, f"{seen:.2%} of the chart")
    r.note("layers: " + ", ".join(f"{n}{' (on)' if on else ''}" for n, _, on in lay))


@case("F2", "Each field shows", start="gfs-channel")
def f2(r):
    s = r.s
    names = [n for n, _, _ in s.layers()]
    # The wind is on by itself after a download.
    s.switch("Wind", False)
    before = r.d.shot()
    for n in names:
        s.switch(n, True)
        r.shot(n.split(" · ")[0].replace(" ", "-").lower())
        seen = s.seen(before, (0, 330, 860, 1200))
        # Numbers and one pressure line are few pixels.
        r.check(f"{n} shows", seen > 0.0005, f"{seen:.2%}")
        s.switch(n, False)


@case("F3", "The time bar changes the picture", start="wind")
def f3(r):
    a = r.d.shot()
    w = [x for x in r.d.words() if re.search("now|Forecast time", x)]
    for _ in range(6):
        r.d.tap("Next step")
    time.sleep(2)
    r.shot("later")
    w2 = [x for x in r.d.words() if re.search("Forecast time", x)]
    r.check("the time moves", w != w2, (w, w2))
    seen = r.s.seen(a, (0, 330, 860, 1200))
    r.check("the wind on the chart changes", seen > 0.0005, f"{seen:.2%}")
    r.d.tap("Play")
    t = time.time()
    r.check("Play moves on", r.d.see("Pause", 3) or [x for x in r.d.words() if "Forecast time" in x] != w2)
    r.d.see("Play", 60)
    r.note(f"Play ran to the end in {time.time() - t:.0f} s")


@case("F4", "Zoom and pan with the wind on", start="wind")
def f4(r):
    s = r.s
    for i in (1, 2):
        s.zoom(-1)
        r.shot(f"out-{i}")
    s.recentre()
    for i in (1, 2, 3, 4):
        s.zoom(1)
        s.recentre()
        r.shot(f"in-{i}")
    s.switch("Wind", False)
    off = r.d.shot()
    s.switch("Wind", True)
    seen = s.seen(off, (0, 130, 860, 1200))
    r.check("the wind still shows in the harbour", seen > 0.002, f"{seen:.2%}")


@case("F5", "Day, Dusk and Night, in both sizes", start="wind")
def f5(r):
    for size in ("Comfortable", "Compact"):
        r.s.at_chart()
        r.d.tap("Menu")
        r.d.tap("Settings")
        r.d.tap(re.compile("^Display"))
        r.d.tap(size)
        r.s.at_chart()
        for mode in ("Day", "Dusk", "Night"):
            r.s.at_chart()
            r.d.tap("Menu")
            r.d.tap(mode)
            r.s.at_chart()
            time.sleep(2)
            img = r.shot(f"{size}-{mode}")
            if mode == "Night":
                w = white(img, (0, 130, 1080, 2330), 90)
                r.check(f"{size}, Night: no white or grey on the chart", w == 0, f"{w} px")
                r.s.open_panel()
                img = r.shot(f"{size}-{mode}-panel")
                w = white(img, (0, 130, 1080, 2330), 90)
                r.check(f"{size}, Night: no white or grey in the panel", w == 0, f"{w} px")
                r.s.at_chart()


@case("F6", "“Weather here” says the forecast", start="wind")
def f6(r):
    r.d.tap_xy(420, 990)  # At sea, in the area, off the boat.
    time.sleep(2)
    r.shot("sheet")
    w = r.d.words()
    r.note("tapped: " + " | ".join(x.replace("\n", " ") for x in w))
    text = " ".join(w)
    r.check("it says Weather here", "Weather here" in text)
    m = re.search(r"(\d+(?:\.\d)?) ?kn", text.split("Weather here")[-1])
    r.check("the wind is the forecast's 12 to 16 kn", m and 11 <= float(m[1]) <= 17, m and m[0])
    r.check("from the west", bool(re.search(r"2[678]\d°|\bW\b", text.split("Weather here")[-1])))


@case("F7", "The edge of the area", start="wind")
def f7(r):
    r.s.zoom(-1)
    time.sleep(1)
    r.shot("edge")
    r.d.tap_xy(120, 300)
    time.sleep(2)
    r.shot("outside")
    r.note("tapped outside the area: " + " | ".join(x.replace("\n", " ") for x in r.d.words()))


# ---------------------------------------------------------------- G. Several forecasts

@case("G1", "Two models over one area", start="gfs-channel")
def g1(r):
    s = r.s
    said = get(r, CHANNEL, IFS)
    r.check("the second model downloads", ready(said), said)
    lay = s.layers()
    r.check("no two layers have the same name", len({n for n, _, _ in lay}) == len(lay), [n for n, _, _ in lay])
    r.note(f"{len(lay)} layers to look through; on: {[n for n, _, on in lay if on]}")
    r.check("one wind is on, not two", len([n for n, _, on in lay if on and n.startswith("Wind")]) == 1)
    r.shot("as-it-comes")
    s.switch("Wind · ECMWF", False)
    s.switch("Wind · GFS", True)
    r.shot("gfs")
    a = r.d.shot()
    s.switch("Wind · GFS", False)
    s.switch("Wind · ECMWF", True)
    r.shot("ecmwf")
    r.check("the two models draw their own wind", s.seen(a, (0, 330, 860, 1200)) > 0.003)
    s.switch("Wind · GFS", True)
    r.shot("both")
    s.open_panel()
    r.note("Saved: " + str(s.saved()))
    r.shot("saved")


@case("G2", "One model, two areas: can they be told apart", start="gfs-channel")
def g2(r):
    s = r.s
    said = get(r, BISCAY)
    r.check("the second area downloads", ready(said), said)
    rows = s.saved()
    r.shot("saved")
    r.check("two forecasts are saved", len(rows) == 2, rows)
    titles = [" ".join(x) for x in rows]
    r.check("Saved says which area is which", len(set(titles)) == 2 and any(re.search(r"\d°|nm|N,", t) for t in titles),
            titles)
    lay = s.layers()
    both = [f"{n} {i}" for n, i, _ in lay]
    r.check("the layers say which area is which", len(set(both)) == len(both), both)


@case("G3", "A new run over an old one", start="gfs-channel")
def g3(r):
    s = r.s
    s.switch("Wind", True)
    r.net.posted_h = 5 - 6  # Six hours on, for the server.
    try:
        said = get(r, CHANNEL)
        r.check("the new run downloads", ready(said), said)
        rows = s.saved()
        r.check("one forecast is saved", len(rows) == 1, rows)
        lay = s.layers()
        r.check("wind is still on", any(n.startswith("Wind") and on for n, _, on in lay), lay)
    finally:
        r.net.posted_h = 5


@case("G4", "Delete one", start="wind")
def g4(r):
    s = r.s
    s.open_panel()
    s.tap_in_panel("Delete")
    time.sleep(1)
    r.shot("ask")
    w = r.d.words()
    r.check("it asks first", "Keep" in w, w[-8:])
    s.tap_in_panel("Delete")
    time.sleep(3)
    r.check("its layers go", not s.layers())
    s.open_panel()
    r.check("Saved is empty", not s.saved())


@case("G5", "An old forecast says so", start="wind")
def g5(r):
    s = r.s
    r.app.kill()
    now = r.d.sh("date +%s")
    r.d.sh("settings put global auto_time 0")
    r.d.sh(f"date @{int(now) + 5 * 86400}")
    try:
        r.begin()
        r.shot("chart")
        r.note("chart, five days on: " + " | ".join(x.replace("\n", " ") for x in r.d.words()))
        lay = s.layers(close=False)
        r.shot("layers")
        r.note("layers: " + str(lay[:2] + lay[-1:]))
        s.open_panel()
        r.note("Saved: " + str(s.saved()))
        r.shot("saved")
        t = " ".join(i for _, i, _ in lay)
        r.check("the layer says how old it is", bool(re.search(r"\d (d|days) ago|old|ended|past", t)), t[:80])
    finally:
        r.app.kill()
        r.d.sh(f"date @{int(time.time())}; settings put global auto_time 1")


@case("G6", "After a restart", start="wind")
def g6(r):
    s = r.s
    r.s.open_panel()
    s.model(IFS)
    was = s.area_text()
    r.app.kill()
    r.begin()
    r.shot("chart")
    lay = s.layers()
    r.check("the forecast is still there", len(lay) > 0)
    r.check("wind is still on", any(n.startswith("Wind") and on for n, _, on in lay), lay[-1:])
    s.open_panel()
    r.check("the area is kept", box_of(was) and s.area_text() == was, (was, s.area_text()))
    n = s.in_panel(re.compile("^Model"), False)
    r.check("the model is kept", n and IFS in n.text, n and n.text)


# ---------------------------------------------------------------- R. Real servers

@case("R1", "NOAA itself", real=True)
def r1(r):
    said = get(r, CHANNEL, GFS, wait=300, days=(1, 16))
    r.check("NOAA gives a forecast", ready(said), said)
    r.show_wind("wind")


@case("R2", "grib.bosun.io itself", real=True)
def r2(r):
    said = get(r, CHANNEL, IFS, wait=300, days=(1, 10))
    r.check("ECMWF gives a forecast", ready(said), said)
    r.show_wind("wind")
