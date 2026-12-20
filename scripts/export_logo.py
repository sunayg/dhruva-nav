#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Write Dhruva's logo files: source SVGs, Android and Linux icons.

The mark is the Pole Star with the two pointer stars of the Big Dipper
lined up towards it, as sailors find Polaris in the night sky.

All shapes are made here, so every icon stays in step. PNGs are rendered
with headless Google Chrome and scaled down with Pillow.

Run from the repo root:  python3 scripts/export_logo.py
"""
import math
import os
import shutil
import subprocess
import tempfile

from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LOGO = os.path.join(ROOT, "assets", "logo")
RES = os.path.join(ROOT, "app", "android", "app", "src", "main", "res")
LINUX = os.path.join(ROOT, "app", "linux", "icons")

# Colours from app/lib/theme.dart.
MODES = {
    "day": ("#F4F4F0", "#0B3D91"),
    "dusk": ("#1A2226", "#E0C48A"),
    "night": ("#000000", "#B00000"),  # red on black, no white
}
LAUNCHER = "day"
SPDX_XML = "<!-- SPDX-License-Identifier: GPL-3.0-or-later -->\n"

# The mark in a 108-unit box (the Android adaptive icon grid).
# Star at (66, 44), pointers on the line through it.
STAR = (66.0, 44.0, 22.0, 5.5)  # centre x, y, ray, waist
DOTS = [(44.0, 68.0, 4.5), (33.0, 80.0, 4.5)]
MID = (58.25, 53.25)  # centre of the mark's bounding box


def mark_paths(scale, cx=54.0, cy=54.0):
    """Path data for the mark, scaled about its centre and moved to (cx, cy)."""

    def t(x, y):
        return cx + (x - MID[0]) * scale, cy + (y - MID[1]) * scale

    sx, sy, ray, waist = STAR
    pts = []
    for i in range(4):
        a = math.radians(-90 + 90 * i)
        pts.append(t(sx + ray * math.cos(a), sy + ray * math.sin(a)))
        b = a + math.radians(45)
        pts.append(t(sx + waist * math.cos(b), sy + waist * math.sin(b)))
    paths = ["M" + " L".join(f"{x:.2f},{y:.2f}" for x, y in pts) + " Z"]
    for dx, dy, r in DOTS:
        x, y = t(dx, dy)
        r *= scale
        paths.append(
            f"M{x - r:.2f},{y:.2f} A{r:.2f},{r:.2f} 0 1,0 {x + r:.2f},{y:.2f}"
            f" A{r:.2f},{r:.2f} 0 1,0 {x - r:.2f},{y:.2f} Z"
        )
    return paths


def svg(body, view="0 0 108 108", title="Dhruva"):
    return (
        '<?xml version="1.0" encoding="UTF-8"?>\n' + SPDX_XML
        + f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{view}">\n'
        f"  <title>{title}</title>\n{body}</svg>\n"
    )


def fill(paths, colour):
    return "".join(f'  <path fill="{colour}" d="{d}"/>\n' for d in paths)


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)


def render(svg_path, png_path, size, chrome):
    """Render an SVG to a square PNG with a clear background."""
    with tempfile.TemporaryDirectory() as tmp:
        big = os.path.join(tmp, "big.png")
        html = os.path.join(tmp, "page.html")
        write(
            html,
            "<html><body style='margin:0'>"
            f"<img src='file://{svg_path}' width=1024 height=1024></body></html>",
        )
        subprocess.run(
            [chrome, "--headless=new", "--disable-gpu", "--hide-scrollbars",
             "--default-background-color=00000000", "--window-size=1024,1024",
             f"--screenshot={big}", f"file://{html}"],
            check=True, capture_output=True,
        )
        img = Image.open(big).convert("RGBA").crop((0, 0, 1024, 1024))
        os.makedirs(os.path.dirname(png_path), exist_ok=True)
        img.resize((size, size), Image.LANCZOS).save(png_path, optimize=True)


def main():
    # Source SVGs.
    mark = mark_paths(1.0)
    write(os.path.join(LOGO, "dhruva-mark.svg"),
          svg(fill(mark, MODES["day"][1]), view="24 18 60 72"))
    for mode, (bg, fg) in MODES.items():
        tile = f'  <rect width="108" height="108" rx="24" fill="{bg}"/>\n'
        write(os.path.join(LOGO, f"dhruva-icon-{mode}.svg"),
              svg(tile + fill(mark, fg)))
    # Adaptive foreground: the mark kept inside the 66-unit safe circle.
    small = mark_paths(0.70)
    bg, fg = MODES[LAUNCHER]
    write(os.path.join(LOGO, "android-foreground.svg"), svg(fill(small, fg)))

    # Android adaptive icon (min API 26, so this is always used).
    vector = (
        '<?xml version="1.0" encoding="utf-8"?>\n' + SPDX_XML
        + '<vector xmlns:android="http://schemas.android.com/apk/res/android"\n'
        '    android:width="108dp" android:height="108dp"\n'
        '    android:viewportWidth="108" android:viewportHeight="108">\n'
        + "".join(
            f'    <path android:fillColor="{fg}"\n        android:pathData="{d}"/>\n'
            for d in small
        )
        + "</vector>\n"
    )
    write(os.path.join(RES, "drawable", "ic_launcher_foreground.xml"), vector)
    write(os.path.join(RES, "values", "ic_launcher_background.xml"),
          '<?xml version="1.0" encoding="utf-8"?>\n' + SPDX_XML
          + f'<resources>\n    <color name="ic_launcher_background">{bg}</color>\n'
          "</resources>\n")
    write(os.path.join(RES, "mipmap-anydpi-v26", "ic_launcher.xml"),
          '<?xml version="1.0" encoding="utf-8"?>\n' + SPDX_XML
          + '<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">\n'
          '    <background android:drawable="@color/ic_launcher_background"/>\n'
          '    <foreground android:drawable="@drawable/ic_launcher_foreground"/>\n'
          '    <monochrome android:drawable="@drawable/ic_launcher_foreground"/>\n'
          "</adaptive-icon>\n")

    chrome = shutil.which("google-chrome") or shutil.which("chromium")
    if not chrome:
        raise SystemExit("Need google-chrome or chromium to render PNGs.")
    day = os.path.join(LOGO, f"dhruva-icon-{LAUNCHER}.svg")
    # Legacy launcher PNGs (48 dp).
    for dpi, size in [("mdpi", 48), ("hdpi", 72), ("xhdpi", 96),
                      ("xxhdpi", 144), ("xxxhdpi", 192)]:
        render(day, os.path.join(RES, f"mipmap-{dpi}", "ic_launcher.png"), size, chrome)
    # Linux: hicolor sizes for the desktop file, 256 px for the window.
    for size in [48, 64, 128, 256, 512]:
        render(day, os.path.join(LINUX, "hicolor", f"{size}x{size}", "apps",
                                 "org.dhruvanav.dhruva.png"), size, chrome)
    scalable = os.path.join(LINUX, "hicolor", "scalable", "apps")
    os.makedirs(scalable, exist_ok=True)
    shutil.copy(day, os.path.join(scalable, "org.dhruvanav.dhruva.svg"))


if __name__ == "__main__":
    main()
