#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Runs the weather plugin's end-to-end test (docs/e2e-weather.md) on an
emulator of its own and writes report.md, results.json and the screenshots."""

import argparse
import json
import re
import sys
import time
import tomllib
import traceback
import zipfile
from pathlib import Path

import standin
from cases import CASES, CHANNEL, get, ready
from device import App, Device, Missing
from flow import FLOW, FlowSailor
from sailor import Sailor

HERE = Path(__file__).resolve().parent
APK = HERE.parents[1] / "build/app/outputs/flutter-apk/app-release.apk"
PORT = 8443


class Run:
    def __init__(self, dev, app, net, a, out):
        self.d, self.app, self.net, self.out = dev, app, net, out
        self.plugin, self.old = a.plugin, a.old
        self.flow, self.apk = a.flow, a.apk
        self.other, self.routing, self.draft = a.other, a.routing, a.draft_app
        self.now_app, self.now_plugin = a.now_app, a.now_plugin
        if self.routing:
            t = tomllib.loads(zipfile.ZipFile(self.routing).read("plugin.toml").decode())
            self.routing_id, self.routing_name = t["id"], t["name"]
        self.dp = int(re.search(r"(\d+)\D*$", dev.sh("wm density"))[1]) / 160
        self.s = (FlowSailor if a.flow else Sailor)(dev, app, net, a.name)
        self.cid, self.results, self.states = "", [], set()

    # What a case says.

    def check(self, what, ok, detail=""):
        ok = bool(ok)
        self.row["checks"].append({"what": what, "ok": ok, "detail": str(detail)[:600]})
        print(f"    {'ok  ' if ok else 'FAIL'} {what}" + ("" if ok else f"  [{str(detail)[:300]}]"), flush=True)
        return ok

    def note(self, text):
        self.row["notes"].append(text)
        print(f"         {text[:400]}", flush=True)

    def shot(self, name):
        img = self.d.shot()
        f = f"{self.cid}-{re.sub('[^A-Za-z0-9-]+', '', name)}.png"
        img.save(self.out / f)
        self.row["shots"].append(f)
        return img

    # Ways to start.

    def begin(self):
        """The app open, with the network as the case has it."""
        # A file list left open by a case that stopped would cover the app.
        self.d.sh("am force-stop com.google.android.documentsui")
        self.app.start()
        if not self.d.see("Menu", 30):
            raise Missing(f"the app did not open: {self.d.words()}")
        time.sleep(3)

    def state(self, name):
        """A saved start, made the first time it is asked for."""
        if name in self.states:
            self.app.load(name)
            self.boat()
            self.begin()
            return
        if name == "fresh":
            self.app.install(self.apk)
            self.begin()
        elif name == "installed":
            self.state("fresh")
            self.boat()
            self.install_plugin(self.plugin)
            if self.flow:
                # The view is the area, so it cannot be the whole world.
                self.s.boat_at(50.2, -1.5)
                self.s.zoom(2)
                self.s.recentre()
        elif name == "channel":
            self.state("installed")
            if not self.flow:
                self.s.boat_at(50.2, -1.5)
                self.s.zoom(2)
                self.s.recentre()
        elif name in ("gfs", "gfs-channel"):
            self.state("installed" if name == "gfs" else "channel")
            if not ready(get(self, CHANNEL)):
                raise Missing("the first forecast did not come")
            self.s.at_chart()
        elif name == "wind":
            self.state("gfs-channel")
            self.s.switch("Wind", True)
        time.sleep(1)
        self.app.save(name)
        self.states.add(name)
        self.begin()

    def boat(self):
        """The boat back in the Channel, wherever the last case took it."""
        self.d.adb("emu", "geo", "fix", "-1.5", "50.2")

    # Longer walks.

    def open_plugins(self):
        self.s.at_chart()
        self.d.tap("Menu")
        self.d.tap("Settings")
        self.d.tap(re.compile("^Plugins"))
        time.sleep(1)

    def switch_row(self, name, on):
        n = self.d.see(name)
        s = next((x for x in self.d.screen() if x.checked is not None and x.box[1] < n.box[3] and x.box[3] > n.box[1]))
        if s.checked != on:
            self.d.tap_xy(*s.mid)
            time.sleep(1)

    def install_plugin(self, file):
        """Settings, Plugins, Install, the system's file picker, Install."""
        # Also the files other cases put there: the list shows only a few.
        self.d.sh("rm -f /sdcard/Download/*.dhruvaplugin /sdcard/Download/passage.grb2 /sdcard/Download/test-boat.txt")
        self.d.adb("push", str(file), "/sdcard/Download/")
        # So that the file list knows what came and what went.
        self.d.sh("content call --uri content://media --method scan_volume --arg external_primary")
        self.open_plugins()
        self.d.tap("Install a plugin")
        time.sleep(2)
        if not self.d.find(Path(file).name):
            self.d.tap("Show roots")
            time.sleep(1)
            self.d.tap("Downloads", last=True)
            time.sleep(1.5)
        self.d.tap(Path(file).name)
        self.d.see(re.compile("^Install plugin|^Update"), 20)
        time.sleep(1)
        w = self.d.words()
        self.note("install page: " + " | ".join(x.replace("\n", " ") for x in w))
        n = self.d.scroll_to(re.compile("^(Install|Update)$"))
        if not n:
            raise Missing(f"no Install button: {self.d.words()}")
        self.d.tap_xy(*n.mid)
        self.d.see(re.compile("Running"), 20)
        time.sleep(1)
        return self.d.words()

    def show_wind(self, name, zoom=1):
        """Wind on, the chart on the boat, a picture."""
        self.s.at_chart()
        self.s.switch("Wind", False)
        self.s.recentre()
        if zoom:
            self.s.zoom(zoom)
            self.s.recentre()
        off = self.d.shot()
        self.s.switch("Wind", True)
        self.shot(name)
        seen = self.s.seen(off, (0, 330, 860, 1200))
        return self.check("the wind shows on the chart", seen > 0.002, f"{seen:.2%}")

    def keyboard_top(self):
        t = self.d.sh("dumpsys window InputMethod | grep -o 'touchable region=.*'", check=False)
        m = re.search(r"\((\d+),(\d+),(\d+),(\d+)\)", t)
        return int(m[2]) if m else None

    # One case.

    def go(self, cid, title, start, fn):
        print(f"{cid}  {title}", flush=True)
        self.cid = cid
        self.row = {"id": cid, "title": title, "checks": [], "notes": [], "shots": []}
        t, taps = time.time(), self.d.taps
        self.net.reset()
        try:
            self.state(start)
            self.net.reset()
            fn(self)
        except Exception as e:  # noqa: BLE001 - the next case goes on
            self.check("the case ran to its end", False, f"{type(e).__name__}: {e}")
            traceback.print_exc(limit=-3)
            try:
                self.shot("stopped")
            except Exception:  # noqa: BLE001
                pass
        finally:
            self.d.online(True)
        self.row |= {"seconds": round(time.time() - t), "taps": self.d.taps - taps}
        self.results.append(self.row)
        (self.out / "results.json").write_text(json.dumps(self.results, indent=1, ensure_ascii=False))

    def report(self):
        n = [c for r in self.results for c in r["checks"]]
        bad = [c for c in n if not c["ok"]]
        out = [f"# Weather end to end: {len(n) - len(bad)} of {len(n)} checks passed", ""]
        for r in self.results:
            ok = all(c["ok"] for c in r["checks"])
            out += [f"## {'✓' if ok else '✗'} {r['id']} {r['title']} ({r['seconds']} s)", ""]
            out += [f"- {'ok' if c['ok'] else '**FAIL**'} {c['what']}" + ("" if c["ok"] else f": {c['detail']}")
                    for c in r["checks"]]
            out += [f"- note: {t}" for t in r["notes"]]
            out += ["", " ".join(f"![{s}]({s})" for s in r["shots"]), ""]
        (self.out / "report.md").write_text("\n".join(out))
        print(f"{len(n) - len(bad)} of {len(n)} checks passed. {self.out / 'report.md'}")
        return not bad


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--plugin", type=Path)
    p.add_argument("--old", type=Path, help="an older version, for the update case")
    p.add_argument("--name", default="Weather", help="the plugin's name in the app's menu")
    p.add_argument("--apk", type=Path, default=APK)
    p.add_argument("--avd", default="dhruva-e2e")
    p.add_argument("--out", type=Path, default=Path.home() / ".cache/dhruva-scratch/weather-e2e/run")
    p.add_argument("--only", nargs="*", default=[], help="case ids, or a letter for a group")
    p.add_argument("--real", action="store_true", help="the cases on the real servers, and only those")
    p.add_argument("--attach", action="store_true", help="use the emulator that is already running")
    p.add_argument("--flow", action="store_true", help="the new weather flow: its own cases, and the shared ones")
    p.add_argument("--other", type=Path, help="with --flow: another plugin with chart buttons (Harbours)")
    p.add_argument("--routing", type=Path, help="with --flow: the Routing plugin of the draft release")
    p.add_argument("--draft-app", type=Path, help="with --flow: a folder with the draft release's x86_64 split APKs")
    p.add_argument("--now-app", type=Path, help="with --flow: the app people have now, built by build.sh")
    p.add_argument("--now-plugin", type=Path, help="with --flow: the weather plugin they have now")
    p.add_argument("--list", action="store_true")
    a = p.parse_args()
    # The old panel's own cases: corners, layer switches, its rows; and the
    # install and update that N1 and N0 walk through.
    old = {"A1", "A2", "B1", "B2", "B3", "B4", "B5", "B6", "B7", "B8", "B10", "B11", "C2", "F4", "F5", "F7", "G1", "G3"}
    anew = {c[0] for c in FLOW}
    cases = [c for c in CASES if c[0] not in old | anew] + FLOW if a.flow else CASES
    if a.list:
        for cid, title, _, real, _ in cases:
            print(f"{cid:4} {title}{'  (real servers)' if real else ''}")
        return 0
    if not a.plugin or not a.plugin.is_file() or not a.apk.is_file():
        p.error("needs --plugin <file.dhruvaplugin>, and the app from build.sh")
    a.out.mkdir(parents=True, exist_ok=True)
    todo = [c for c in cases if c[3] == a.real and (not a.only or c[0] in a.only or c[0][0] in a.only)]
    dev = Device()
    net = standin.start(a.out / "certs", PORT)
    if not a.attach:
        dev.boot(a.avd, a.out / "emulator.log")
    try:
        app = App(dev)
        run = Run(dev, app, net, a, a.out)
        app.use_standin(net.server_port, a.out / "certs/ca.der")
        start = app.start
        # Every start of the app has the stand-in, except on the real servers.
        app.start = lambda: (app.write_net(not a.real), start())
        for cid, title, state, _, fn in todo:
            run.go(cid, title, state, fn)
        return 0 if run.report() else 1
    finally:
        if not a.attach:
            dev.stop()


if __name__ == "__main__":
    sys.exit(main())
