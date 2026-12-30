<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Dhruva privacy policy

Effective date: 2026-12-24

Dhruva is a free, open-source chart plotter. This page says what the
Dhruva app does with your information. The short answer: nothing leaves
your device, except the chart downloads you start yourself.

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
run the man overboard (MOB) alarm and other alarms. Your location is
never sent anywhere.

## What stays on your device

Your charts, marks, routes, tracks, settings and alarm state are stored
on your device only. You can export marks, routes and tracks as GPX files
yourself; Dhruva never does it for you. Uninstalling Dhruva deletes this
data.

Dhruva keeps its data out of Google cloud backup, even when backup is
turned on in your phone's settings. To move to a new phone, use
Android's direct phone-to-phone transfer (by cable or Wi-Fi, when you set
up the new phone), or copy the files yourself, for example by exporting
GPX files. A phone-to-phone transfer leaves out the anchor-watch safety
file, so an old watch never comes back on the new phone. On Android 11
and older, Android can't tell a transfer from a cloud backup, so the
transfer carries no Dhruva data; copy the files yourself there.

## The one network use: the chart downloader

Dhruva can download charts. This is the only time the app uses the
internet. It happens only when you tap for it: Refresh, opening a chart
pack's page (to check its size), Download, Resume, Check updates, or
Update.
Dhruva does not use the internet at start-up, on a timer or in the
background on its own. Alarms, the anchor watch, MOB, route following and
the chart work with no internet at all.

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
- **Internet** (`INTERNET`): the chart downloader only, as above. Granted
  at install; never asked.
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
