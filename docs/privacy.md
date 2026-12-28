<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Dhruva privacy policy

Effective date: 2026-12-28

Dhruva is an open-source chart plotter. This page says what the Dhruva
app does with your information. The short answer: nothing leaves your
device, except the chart downloads you start yourself, what a plugin you
allowed to use the internet sends, and, on Linux, what an AI app you let
in reads and sends on.

## What Dhruva collects

Nothing. Dhruva has:

- no personal data collection
- no accounts or sign-in
- no analytics or crash reporting
- no ads
- no tracking of any kind

The developers receive no data from the app.

## Location

Dhruva uses your device's location only on the device. It uses it to
draw the boat on the chart, to record tracks, to follow a route, and to
run the man overboard (MOB) alarm and other alarms. Dhruva itself never
sends your location anywhere. A plugin that you allow to read the position
and to use the internet can send it. If you let an AI app in (Settings ›
Connected apps) and allow it, that app can read where the boat is now, your
routes, marks and tracks, and may send them to its own service.

## AI apps (Linux only)

No AI app is let in until you say yes in Dhruva. Dhruva itself never
contacts an AI service.

A let-in app can ask Dhruva's MCP server, a program on your computer, for
these things. These are its look-ups:

- tide stations by name, tides and currents;
- downloaded weather. It downloads nothing. What is downloaded can hint at
  the area you downloaded it for;
- what the charts show around a point, and pictures of the chart;
- a route check, and distances and times along a route;
- your saved routes and marks, only if you allow "Routes and marks". Marks
  can show where the boat has been;
- your saved tracks, only if you allow "Position and tracks". This
  includes the track being recorded, whose last point is about where the
  boat is now;
- the live position and the alarm state, while Dhruva is open, only if you
  allow "Position and tracks": position, speed, course, progress along
  a followed route, the anchor watch, man overboard and any problem Dhruva
  reports. The man overboard position is not given;
- the tools of the plugins you switched on for that app, and their answers.

Answers can name chart folders and files that are missing or were
skipped.

**Plugins.** Each plugin is off for each app until you switch it on. Its
answers can then hold what the plugin has saved, which may include places
and routes it read before. A plugin that was ever allowed to read the
position or routes can be switched on only for an app you allow the same.
The app also chooses what it asks a plugin. If the app may read the
position and the plugin can use the internet: This app could tell it where
the boat is, and it can use the internet.

It can propose a route, marks, following a saved route, or a plugin's
download. For a download, the plugin uses the internet only after you
approve it, and contacts its own servers, which the proposal names. Dhruva
itself still sends nothing. A proposal changes nothing until you approve it
in Dhruva. It can't change the anchor watch, man overboard or settings,
stop following, or delete anything. What it does with what it reads is up
to that app and its service; see their policies.

An AI app on your other devices can ask too, over your own VPN. Nothing
listens for it until you turn on **Allow over a VPN**, which is off at first.
Then Dhruva's MCP server answers only on your VPN's own address, and only an
app with a key from Dhruva that you allowed. It keeps running when Dhruva is
closed, until you turn the switch off or restart this computer, unless you set
it up as a service yourself. It may stop when you log out. To be sure, turn
this off. What an allowed app reads goes to
that device, such as your phone, and from there may go to the app's own AI
service.

Dhruva stores a list of the connected apps on your computer: each app's
name, a hash of its key, what it may read, the plugins it may use and when
it was last used. It also stores the Allow over a VPN switch and, if you
picked a VPN, its name and this computer's address on it. If that list gets
damaged, the next app you let in starts a new one, and the old file stays
beside it as `connected_apps.json.damaged`, with what it held.

Dhruva's MCP server keeps its own folder (`~/.local/share/dhruvad`) on your
computer: a key for each app, a list of the last 50 look-ups of each app
(which tool, when, and whether it was allowed; no position and no question),
the proposals waiting for you or lately ended, and prepared copies of your
charts with your chart and tide settings. To answer about weather and plugins
while Dhruva is closed, it also keeps there copies of the plugins that are on
in Dhruva, with their settings and saved files. Those copies get no internet
and can't read the position or routes from Dhruva, but their saved files may
hold what a plugin read before. They are deleted when Dhruva's MCP server is
next asked something after no app is let in. While it serves over a VPN, it
also keeps there what it is doing and this computer's VPN address.
Uninstalling Dhruva leaves this folder; see
[What stays on your device](#what-stays-on-your-device).

## What stays on your device

Your charts, marks, routes, tracks, settings and alarm state are stored
on your device only. You can export marks, routes and tracks as GPX files
yourself; Dhruva never does it for you.

On Android, uninstalling Dhruva deletes this data. On Linux it does not. To
remove everything, turn off **Allow over a VPN** (and remove your own service,
if you made one), then delete the program and both data folders:
`~/.local/share/org.dhruvanav.dhruva` and `~/.local/share/dhruvad`.

Dhruva keeps its data out of Google cloud backup, even when backup is
turned on in your phone's settings. To move to a new phone, use
Android's direct phone-to-phone transfer (by cable or Wi-Fi, when you set
up the new phone), or copy the files yourself, for example by exporting
GPX files. A phone-to-phone transfer leaves out the anchor-watch safety
file, so an old watch never comes back on the new phone. On Android 11
and older, Android can't tell a transfer from a cloud backup, so the
transfer carries no Dhruva data; copy the files yourself there.

## Dhruva's own network use: the chart downloader

Dhruva can download free charts. Apart from plugins you allow to use the
internet, such as Weather, this is the only time the app uses the internet.
It happens only when you tap for it: Refresh list, opening a chart pack (to
check its size), Download, Resume, or Check for updates. Dhruva does not
use the internet at start-up, on a timer or in the background on its own.
Alarms, the anchor watch, MOB, route following and the chart work with no
internet at all.

When you use it, Dhruva contacts these servers:

- `raw.githubusercontent.com`: the project's list of chart sources
  (a file in the Dhruva GitHub repository, `data/chart-sources.json`).
  A copy of the list is built into the app, so the list is only fetched
  when you ask for a newer one.
- `ftp.gwdg.de`: OpenSeaMap chart files.
- `charts.noaa.gov`: NOAA chart files.
- `www.soest.hawaii.edu`: the GSHHG world base map.

A newer source list can name other servers. Dhruva only starts a request
to a server named in its source list, and only over HTTPS. If one of
these servers redirects a request, Dhruva follows the redirect to the
new address, which may be another server, but only over HTTPS.

Like any download, these servers can see your device's IP address, the
file you asked for, and the app name and version (the `User-Agent`
line). Dhruva sends no account, no position and no other data about you.
What these servers do with their logs is up to them; see their own
policies.

## Android permissions

These are all the permissions Dhruva declares on Android.

- **Precise location** (`ACCESS_FINE_LOCATION`): the boat's position from
  the device GPS, used only on the device. Asked when the app starts, if
  not yet given.
- **Approximate location** (`ACCESS_COARSE_LOCATION`): asked together with
  precise location; Android lets you give only this one.
- **Foreground service** (`FOREGROUND_SERVICE`): lets a running job carry
  on with the screen off. Granted at install; never asked.
- **Location foreground service** (`FOREGROUND_SERVICE_LOCATION`): keeps
  GPS running with the screen off while a man overboard (MOB) watch is
  active. Granted at install; it works only after location is allowed.
- **Notifications** (`POST_NOTIFICATIONS`): the MOB alarm with its Stop
  button, and the notice shown while a foreground service runs. Asked on
  Android 13 and later when a MOB watch starts, if not yet given.
- **Keep awake** (`WAKE_LOCK`): keeps the alarm running with the screen
  off. Granted at install; never asked.
- **Run at start-up** (`RECEIVE_BOOT_COMPLETED`): if the phone restarts
  during an active MOB, Dhruva sounds and asks you to tap to resume the
  watch. Granted at install; never asked.
- **Change audio settings** (`MODIFY_AUDIO_SETTINGS`): raises the alarm
  volume to full while the alarm sounds. Granted at install; never asked.
- **Internet** (`INTERNET`): the chart downloader, as above, and plugins
  you allow to use the internet. Granted at install; never asked.
- **Network state** (`ACCESS_NETWORK_STATE`): tells Wi-Fi from mobile
  data, so updates wait for Wi-Fi. Granted at install; never asked.
- **Data sync foreground service** (`FOREGROUND_SERVICE_DATA_SYNC`): lets
  a chart download carry on with the screen off, with a notification
  while it runs. Granted at install; never asked.

## Children

Dhruva collects no data, so it collects none from children.

## Changes to this policy

If this changes, the new version replaces this page and the effective
date changes. The page's history is public in the project's GitHub
repository.

## Contact

Questions or concerns: open an issue at
[github.com/sunayg/dhruva-nav/issues](https://github.com/sunayg/dhruva-nav/issues).
