<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

<p align="center"><img src="assets/logo/dhruva-icon-day.svg" width="112" alt="Dhruva logo: the Pole Star with the two pointer stars"></p>

# Dhruva

Dhruva is an open-source chart plotter for sailors. It shows your
charts and your boat, watches your anchor, marks a man overboard, and
follows routes. It runs on Linux computers and on Android phones and
tablets. Dhruva is Sanskrit for the pole star, the oldest reference
sailors steered by.

> **Not for primary navigation.** Dhruva is new software and has no
> certification of any kind. Always carry official charts and other means
> of navigation, and keep a proper watch. Never rely on Dhruva alone,
> least of all on its alarms.

<!-- TODO(screenshots): add 1–3 real screenshots of the Linux app with the
     simulator running, as small PNGs under docs/images/. No mock-ups. -->

## What it does (version 0.1)

- **Charts.** Raster charts (BSB/KAP), tile packs (MBTiles), official
  vector charts (S-57 ENC, with their update files), CM93 v2 chart sets,
  and land outlines from GSHHG and OpenCPN shapefile base maps. A world
  base map is built in, so the screen is never blank. Charts are grouped
  by folder on their own, and you can make your own groups.
- **Anchor watch.** Sounds an alarm if the anchor drags, if GPS is lost
  for 30 seconds, or if GPS accuracy is too poor to watch. It keeps
  watching with the screen off on Android and survives a restart.
- **Man overboard (MOB).** Hold the red button for 1 second. Dhruva marks
  the spot and shows bearing, distance and time since the fall.
- **Routes and route following.** Draw routes on the chart, then follow
  one with distance, bearing and cross-track error to the next waypoint.
- **Marks and tracks.** Drop marks on the chart; record your track.
- **GPX.** Import and export marks, routes and tracks.
- **Tides and currents.** Built-in tide and current stations
  (TICON and XTide data), predictions for any day, and your own XTide
  files.
- **Day, Dusk and Night colours.** At night every screen is red on black.
- **Two sizes.** Comfortable for touch screens, Compact for laptops. On a
  laptop or a tablet held sideways, the buttons and the menu are in a
  sidebar on the right instead.
- **Works offline.** No account, no internet needed, no AI. The alarms
  never depend on a network.

Dhruva does not yet read NMEA instruments, AIS or Signal K. It does not
read encrypted charts (oeSENC) or run OpenCPN plugins.

Writing a Dhruva plugin: see [docs/plugins/writing-a-plugin.md](docs/plugins/writing-a-plugin.md).

## Install

Download the files from the
[Releases page](https://github.com/sunayg/dhruva-nav/releases).

### Linux (64-bit PC, x86_64)

1. Download `dhruva-0.1.0-linux-x86_64.tar.gz`.
2. Unpack it: `tar -xzf dhruva-0.1.0-linux-x86_64.tar.gz`
3. Run `dhruva/dhruva`.

It runs on Ubuntu 22.04 (glibc 2.35) or newer, and other distributions of
that age. You need GTK 3, which most desktops have. For the alarm sound
Dhruva uses `pw-play` (PipeWire), `paplay` (PulseAudio) or
`gst-launch-1.0` (GStreamer); most desktops have one of them. If none is
found when you arm the anchor watch, Dhruva warns you on the chart. The position comes from the
system location service (GeoClue). Without a GPS you can still try
everything with the built-in simulator.

On a computer the alarm only sounds while Dhruva stays open. Do not close
it or let the computer sleep while the anchor watch is on.

### Android (8 or later, 64-bit only)

1. Download `dhruva-0.1.0-android-arm64.apk` on the phone or tablet.
2. Open it and allow the install when Android asks.

The APK is for 64-bit ARM devices (arm64), which is nearly every current
phone and tablet. Older 32-bit devices are not supported.

Official APKs are signed with the Dhruva release key. If you installed a
test build signed with a development (debug) key, Android makes you
uninstall it before installing an official APK, which deletes Dhruva's data
on the device. Export your marks, routes and tracks as GPX first.

## Getting charts

**Get charts** in Dhruva downloads free charts for you: OpenSeaMap,
NOAA ENC and a finer world base map. It uses the internet only when you
tap a button there; the alarms, MOB, route following and the chart all
work offline. See [Get charts](docs/user/charts.md#get-charts).

Dhruva also reads chart files you already have. Free sources include:

- **NOAA ENC** (United States waters, S-57 vector charts):
  [charts.noaa.gov/ENCs](https://charts.noaa.gov/ENCs/ENCs.shtml).
  Unzip the download into a chart folder as it is.
- **OpenCPN's list of chart sources**, with free charts from many
  countries: [opencpn.org chart sources](https://opencpn.org/OpenCPN/info/chartsource.html).
- **OpenSeaMap** (community charts): KAP bundles on the
  [OpenStreetMap wiki](https://wiki.openstreetmap.org/wiki/KAP-charts_from_OpenSeaMap)
  and MBTiles packs listed on the
  [MBTiles wiki page](https://wiki.openstreetmap.org/wiki/MBTiles). These
  downloads are several years old; check the date before you rely on them.

Not every chart source allows every use. Read the terms of the charts you
download.

## User guide

The [user guide](docs/user/README.md) explains every screen, starting with
the safety features.

## Build from source

You need [Rust](https://rustup.rs) (stable) and
[Flutter](https://docs.flutter.dev/get-started/install) (CI uses
3.50.3). On Linux you also need `clang cmake ninja-build pkg-config
libgtk-3-dev`.

```bash
git clone https://github.com/sunayg/dhruva-nav.git
cd dhruva-nav/app
flutter pub get
flutter run -d linux
```

The Linux build compiles the Rust engine for you. For an Android build and
the full set of checks, see [CONTRIBUTING.md](CONTRIBUTING.md).

To try the app without a GPS, start the simulator in Settings, or set
`DHRUVA_SIM=1` before you run it (it starts at the chart centre), or
`DHRUVA_SIM=lat,lon` to start at a place, e.g. `DHRUVA_SIM=50.8,-1.3`.

## Contributing

Bug reports and pull requests are welcome. Read
[CONTRIBUTING.md](CONTRIBUTING.md) first.

## Release

A person releases a version by pushing a tag such as `v0.2.0`; CI builds
the files into a draft GitHub Release for review. See
[How to release](docs/releasing.md).

## Licence

GPL-3.0-or-later. See `LICENSE`.

The built-in tide data has its own licences: see
`crates/dhruva-tides/data/README.md`.
