<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Weather

Weather is an optional plugin, not part of the app. It shows wind,
gusts, pressure, waves, rain and currents on the chart. Forecasts are
model output, not observations. Not for primary navigation.

## Get it

1. Download `org.dhruva.weather-<version>.dhruvaplugin` from the
   [Weather plugin releases](https://github.com/sunayg/dhruva-weather/releases).
2. **Settings → Plugins → Install a plugin**, and pick the file.
3. Read the permissions, then **Install**.

## Use it

The plugin puts its buttons on the chart, and its page is also under
**Menu**. From there you download a forecast for an area, open a GRIB file
you already have, and see what is kept on the device. To hide everything the
plugin shows, turn off **Show on the chart** at the top of that page; its
buttons on the chart go with it. To read the values at a place, press and hold the chart (with a
mouse, right click) and choose **Info**.

Forecasts come from NOAA, or from grib.bosun.io, a community server run
by a volunteer. **grib.bosun.io sees the area you ask for.** Dhruva never
sends your position.

The plugin's own guide has the models and their licences.

## A plugin's own screen

Every plugin keeps its settings in its own screen, the page it lists in the
**Menu**, and nowhere else.

- **Show on the chart** is at the top. It stays off after a restart. The
  page still opens from the Menu, so you can turn it on again.
- **Layers**, folded under the switch, sets each layer on or off and how
  strong it shows. Only plugins with layers have it.
- **Settings**, at the top of the page, opens the plugin's settings, if it
  has any.
- A plugin that stopped still opens from the Menu and says why. Turn off
  **Show on the chart** to hide what it drew.

**Settings → Plugins** is for the rest: what a plugin is, what it may do,
muting its notices, and installing, updating and removing it. A plugin with
no page in the Menu has its switch, layers and settings there.
